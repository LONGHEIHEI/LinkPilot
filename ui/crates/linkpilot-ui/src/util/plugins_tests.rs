//! Focused tests for plugin config-schema, routing diff and status helpers.

use super::*;
use cpui::Tone;
use linkpilot_ipc::{
    PluginCapability, PluginInfo, PluginManifest, PluginRoutingRule, RoutingRule,
    PLUGIN_CONFIG_MAX_BYTES,
};
use serde_json::{json, Value};
use std::collections::HashMap;

fn field<'a>(schema: &'a PluginConfigSchema, key: &str) -> &'a PluginConfigField {
    schema
        .fields
        .iter()
        .find(|field| field.key == key)
        .unwrap_or_else(|| panic!("missing parsed field {key}"))
}

fn config_map(value: Value) -> HashMap<String, Value> {
    let object = value.as_object().expect("config object");
    object
        .iter()
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

fn full_schema() -> Value {
    json!({
        "type": "object",
        "required": ["api_token", "timeout_seconds"],
        "properties": {
            "enabled_demo": {"type": "boolean", "title": " Enabled? ", "default": true},
            "api_token": {"type": "string", "description": "token text", "minLength": 2, "maxLength": 8},
            "mode": {"type": "string", "enum": ["strict", "balanced"]},
            "timeout_seconds": {"type": "integer", "minimum": 1, "maximum": 120, "default": 30},
            "ratio": {"type": "number", "minimum": 0, "maximum": 1},
            "extra_domains": {
                "type": "array",
                "items": {"type": "string", "minLength": 1, "maxLength": 20},
                "minItems": 1,
                "maxItems": 3
            },
            "nested": {"type": "object"},
            "bad_array": {"type": "array", "items": {"type": "integer"}}
        }
    })
}

fn plugin_info(capabilities: Vec<PluginCapability>) -> PluginInfo {
    PluginInfo {
        manifest: PluginManifest {
            id: "linkpilot.test-plugin".into(),
            name: "Test Plugin".into(),
            capabilities,
            ..PluginManifest::default()
        },
        enabled: true,
        ..PluginInfo::default()
    }
}

#[test]
fn schema_parses_supported_fields_and_skips_unsupported_kinds() {
    let schema = plugin_config_schema(Some(&full_schema()));
    assert_eq!(schema.fields.len(), 6);
    assert!(!schema.fields.iter().any(|field| field.key == "nested"));
    assert!(!schema.fields.iter().any(|field| field.key == "bad_array"));

    let enabled = field(&schema, "enabled_demo");
    assert!(!enabled.required);
    assert_eq!(enabled.title, "Enabled?");
    assert_eq!(enabled.default, Some(json!(true)));
    assert_eq!(enabled.kind, PluginConfigFieldKind::Boolean);

    let token = field(&schema, "api_token");
    assert!(token.required);
    assert_eq!(token.description, "token text");
    assert_eq!(
        token.kind,
        PluginConfigFieldKind::String {
            options: Vec::new(),
            min_length: Some(2),
            max_length: Some(8),
        }
    );

    let mode = field(&schema, "mode");
    assert_eq!(
        mode.kind,
        PluginConfigFieldKind::String {
            options: vec!["strict".into(), "balanced".into()],
            min_length: None,
            max_length: None,
        }
    );

    let timeout = field(&schema, "timeout_seconds");
    assert!(timeout.required);
    assert_eq!(
        timeout.kind,
        PluginConfigFieldKind::Integer {
            minimum: Some(1.0),
            maximum: Some(120.0),
        }
    );
    assert_eq!(
        field(&schema, "ratio").kind,
        PluginConfigFieldKind::Number {
            minimum: Some(0.0),
            maximum: Some(1.0),
        }
    );
    assert_eq!(
        field(&schema, "extra_domains").kind,
        PluginConfigFieldKind::StringArray {
            item_min_length: Some(1),
            item_max_length: Some(20),
            min_items: Some(1),
            max_items: Some(3),
        }
    );

    assert!(plugin_config_schema(None).fields.is_empty());
    assert!(plugin_config_schema(Some(&json!({"type": "string"})))
        .fields
        .is_empty());
    assert!(plugin_config_schema(Some(&json!({"type": "object"})))
        .fields
        .is_empty());
}

#[test]
fn draft_uses_config_then_defaults_and_roundtrips_typed_values() {
    let schema = plugin_config_schema(Some(&full_schema()));
    let config = config_map(json!({
        "enabled_demo": false,
        "api_token": " abc ",
        "mode": "balanced",
        "timeout_seconds": 45,
        "ratio": 0.5,
        "extra_domains": ["a", "b"],
        "unsupported": {"keep": true},
        "gone": null
    }));
    let base = plugin_config_base(&config);
    assert!(!base.contains_key("gone"));
    assert!(base.contains_key("unsupported"));

    let mut draft = plugin_config_draft(&schema, &config);
    assert_eq!(draft.get("enabled_demo").map(String::as_str), Some("false"));
    assert_eq!(draft.get("api_token").map(String::as_str), Some(" abc "));
    assert_eq!(draft.get("extra_domains").map(String::as_str), Some("a\nb"));
    assert_eq!(draft.get("timeout_seconds").map(String::as_str), Some("45"));
    assert_eq!(draft.get("ratio").map(String::as_str), Some("0.5"));
    assert!(!draft.contains_key("unsupported"));

    draft.insert("enabled_demo".into(), "true".into());
    draft.insert("api_token".into(), " token ".into());
    draft.insert("mode".into(), "strict".into());
    draft.insert("timeout_seconds".into(), "15".into());
    draft.insert("ratio".into(), "0.25".into());
    draft.insert("extra_domains".into(), " x \n\n y ".into());

    let saved = plugin_config_from_draft(&base, &schema, &draft, Lang::En).expect("valid draft");
    assert_eq!(saved["enabled_demo"], json!(true));
    assert_eq!(saved["api_token"], json!("token"));
    assert_eq!(saved["mode"], json!("strict"));
    assert_eq!(saved["timeout_seconds"], json!(15));
    assert_eq!(saved["ratio"], json!(0.25));
    assert_eq!(saved["extra_domains"], json!(["x", "y"]));
    assert_eq!(saved["unsupported"], json!({"keep": true}));
    assert!(saved.get("gone").is_none());

    // Missing config values fall back to schema defaults for the draft.
    let defaults = plugin_config_draft(&schema, &HashMap::new());
    assert_eq!(
        defaults.get("enabled_demo").map(String::as_str),
        Some("true")
    );
    assert_eq!(
        defaults.get("timeout_seconds").map(String::as_str),
        Some("30")
    );
    assert_eq!(defaults.get("api_token").map(String::as_str), Some(""));
    assert_eq!(defaults.get("extra_domains").map(String::as_str), Some(""));
}

#[test]
fn draft_validation_reports_localized_errors_and_omits_empty_optional_fields() {
    let schema = plugin_config_schema(Some(&json!({
        "type": "object",
        "required": ["count", "domains", "required_text"],
        "properties": {
            "count": {"type": "integer", "minimum": 1, "maximum": 10},
            "ratio": {"type": "number", "minimum": 0, "maximum": 1},
            "mode": {"type": "string", "enum": ["strict", "balanced"]},
            "token": {"type": "string", "minLength": 3, "maxLength": 5},
            "required_text": {"type": "string"},
            "note": {"type": "string"},
            "optional_count": {"type": "integer"},
            "enabled_demo": {"type": "boolean"},
            "domains": {
                "type": "array",
                "items": {"type": "string", "minLength": 2, "maxLength": 4},
                "minItems": 1,
                "maxItems": 2
            },
            "optional_tags": {"type": "array", "items": {"type": "string"}}
        }
    })));

    let draft = |pairs: &[(&str, &str)]| -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
    };
    let validate = |pairs: &[(&str, &str)], lang: Lang| {
        plugin_config_from_draft(&HashMap::new(), &schema, &draft(pairs), lang)
    };

    let err = validate(&[("domains", "aa")], Lang::Zh).unwrap_err();
    assert!(err.contains("count 是必填项"), "unexpected error: {err}");
    let err = validate(&[("domains", "aa")], Lang::En).unwrap_err();
    assert!(err.contains("count is required"), "unexpected error: {err}");

    let err = validate(&[("count", "abc"), ("domains", "aa")], Lang::En).unwrap_err();
    assert!(
        err.contains("count must be an integer"),
        "unexpected: {err}"
    );
    let err = validate(&[("count", "1.5"), ("domains", "aa")], Lang::Zh).unwrap_err();
    assert!(err.contains("count 必须是整数"), "unexpected: {err}");
    let err = validate(&[("count", "0"), ("domains", "aa")], Lang::En).unwrap_err();
    assert!(
        err.contains("count must be at least 1"),
        "unexpected: {err}"
    );
    let err = validate(&[("count", "11"), ("domains", "aa")], Lang::Zh).unwrap_err();
    assert!(err.contains("count 不能大于 10"), "unexpected: {err}");

    let err = validate(
        &[("count", "1"), ("domains", "aa"), ("ratio", "x")],
        Lang::En,
    )
    .unwrap_err();
    assert!(err.contains("ratio must be a number"), "unexpected: {err}");
    let err = validate(
        &[("count", "1"), ("domains", "aa"), ("ratio", "-0.1")],
        Lang::En,
    )
    .unwrap_err();
    assert!(
        err.contains("ratio must be at least 0"),
        "unexpected: {err}"
    );
    let err = validate(
        &[("count", "1"), ("domains", "aa"), ("ratio", "1.1")],
        Lang::Zh,
    )
    .unwrap_err();
    assert!(err.contains("ratio 不能大于 1"), "unexpected: {err}");

    let err = validate(
        &[("count", "1"), ("domains", "aa"), ("mode", "other")],
        Lang::Zh,
    )
    .unwrap_err();
    assert!(
        err.contains("mode 的取值不在允许范围内"),
        "unexpected: {err}"
    );
    let err = validate(
        &[("count", "1"), ("domains", "aa"), ("token", "ab")],
        Lang::En,
    )
    .unwrap_err();
    assert!(
        err.contains("token must be at least 3 characters"),
        "unexpected: {err}"
    );
    let err = validate(
        &[("count", "1"), ("domains", "aa"), ("token", "abcdef")],
        Lang::Zh,
    )
    .unwrap_err();
    assert!(
        err.contains("token 长度不能超过 5 个字符"),
        "unexpected: {err}"
    );

    let err = validate(&[("count", "1"), ("domains", "")], Lang::En).unwrap_err();
    assert!(
        err.contains("domains needs at least 1 items"),
        "unexpected: {err}"
    );
    let err = validate(&[("count", "1"), ("domains", "a")], Lang::En).unwrap_err();
    assert!(
        err.contains("domains must be at least 2 characters"),
        "unexpected: {err}"
    );
    let err = validate(&[("count", "1"), ("domains", "aaaaa")], Lang::En).unwrap_err();
    assert!(
        err.contains("domains must be at most 4 characters"),
        "unexpected: {err}"
    );
    let err = validate(&[("count", "1"), ("domains", "aa\nbb\ncc")], Lang::Zh).unwrap_err();
    assert!(err.contains("domains 最多允许 2 项"), "unexpected: {err}");

    // Optional empty fields are omitted; required strings stay present (the
    // backend schema accepts an empty required string without minLength).
    let saved = validate(
        &[
            ("count", "2"),
            ("domains", "aa"),
            ("note", "   "),
            ("optional_count", ""),
            ("optional_tags", " \n "),
        ],
        Lang::En,
    )
    .expect("valid required fields");
    assert_eq!(saved["count"], json!(2));
    assert_eq!(saved["domains"], json!(["aa"]));
    assert_eq!(saved.get("required_text"), Some(&json!("")));
    assert!(saved.get("note").is_none());
    assert!(saved.get("optional_count").is_none());
    assert!(saved.get("optional_tags").is_none());
    // Boolean controls always submit a concrete value, defaulting unchecked to false.
    assert_eq!(saved.get("enabled_demo"), Some(&json!(false)));

    let saved = validate(
        &[
            ("count", "3"),
            ("domains", "cc"),
            ("enabled_demo", "1"),
            ("mode", "balanced"),
            ("token", "abcd"),
            ("ratio", "1"),
        ],
        Lang::En,
    )
    .expect("valid typed values");
    assert_eq!(saved["enabled_demo"], json!(true));
    assert_eq!(saved["mode"], json!("balanced"));
    assert_eq!(saved["token"], json!("abcd"));
    assert_eq!(saved["ratio"], json!(1.0));

    let false_bool = validate(
        &[("count", "3"), ("domains", "cc"), ("enabled_demo", "")],
        Lang::En,
    )
    .expect("boolean false");
    assert_eq!(false_bool["enabled_demo"], json!(false));
}

#[test]
fn oversized_config_is_rejected_with_localized_size_errors() {
    let schema = PluginConfigSchema::default();
    let mut base = HashMap::new();
    base.insert(
        "blob".to_string(),
        Value::String("x".repeat(PLUGIN_CONFIG_MAX_BYTES + 1)),
    );
    let draft = HashMap::new();

    let zh = plugin_config_from_draft(&base, &schema, &draft, Lang::Zh).unwrap_err();
    assert!(zh.contains("配置超过"), "unexpected: {zh}");
    assert!(
        zh.contains(&PLUGIN_CONFIG_MAX_BYTES.to_string()),
        "unexpected: {zh}"
    );

    let en = plugin_config_from_draft(&base, &schema, &draft, Lang::En).unwrap_err();
    assert!(en.contains("config exceeds"), "unexpected: {en}");
    assert!(
        en.contains(&PLUGIN_CONFIG_MAX_BYTES.to_string()),
        "unexpected: {en}"
    );
}

#[test]
fn rule_diff_counts_added_duplicates_and_conflicts_case_insensitively() {
    let plugin_rules = vec![
        PluginRoutingRule {
            match_type: "domain".into(),
            value: "Example.COM".into(),
            outbound: "direct".into(),
        },
        PluginRoutingRule {
            match_type: "ip".into(),
            value: "10.0.0.0/8".into(),
            outbound: "direct".into(),
        },
        PluginRoutingRule {
            match_type: "domain".into(),
            value: "new.example".into(),
            outbound: "direct".into(),
        },
    ];
    let existing = vec![
        RoutingRule {
            match_type: "domain".into(),
            value: "example.com".into(),
            outbound: "direct".into(),
            ..RoutingRule::default()
        },
        RoutingRule {
            match_type: "ip".into(),
            value: "10.0.0.0/8".into(),
            outbound: "reject".into(),
            ..RoutingRule::default()
        },
    ];
    assert_eq!(
        plugin_rule_diff(&plugin_rules, &existing),
        PluginRuleDiff {
            add: 1,
            duplicate: 1,
            conflict: 1,
        }
    );
    assert_eq!(
        plugin_rule_diff(&plugin_rules, &[]),
        PluginRuleDiff {
            add: 3,
            duplicate: 0,
            conflict: 0,
        }
    );
    assert_eq!(plugin_rule_diff(&[], &existing), PluginRuleDiff::default());
}

#[test]
fn status_tone_and_label_cover_runtime_states() {
    assert_eq!(plugin_status_tone("running", true, ""), Tone::Success);
    assert_eq!(plugin_status_tone("", true, ""), Tone::Success);
    assert_eq!(plugin_status_tone("disabled", true, ""), Tone::Neutral);
    assert_eq!(plugin_status_tone("stopped", true, ""), Tone::Neutral);
    assert_eq!(plugin_status_tone("idle", true, ""), Tone::Neutral);
    assert_eq!(plugin_status_tone("running", false, ""), Tone::Neutral);
    assert_eq!(plugin_status_tone("starting", true, ""), Tone::Warning);
    assert_eq!(plugin_status_tone("stopping", true, ""), Tone::Warning);
    assert_eq!(plugin_status_tone("restarting", true, ""), Tone::Warning);
    assert_eq!(plugin_status_tone("degraded", true, ""), Tone::Warning);
    assert_eq!(plugin_status_tone("crashed", true, ""), Tone::Danger);
    assert_eq!(plugin_status_tone("failed", true, ""), Tone::Danger);
    assert_eq!(plugin_status_tone("error", true, ""), Tone::Danger);
    assert_eq!(plugin_status_tone("running", true, "boom"), Tone::Danger);

    let mut info = PluginInfo {
        enabled: true,
        status: "running".into(),
        ..PluginInfo::default()
    };
    assert_eq!(plugin_status_label(Lang::Zh, &info), "运行中");
    assert_eq!(plugin_status_label(Lang::En, &info), "Running");

    info.status = "crashed".into();
    assert_eq!(plugin_status_label(Lang::En, &info), "Crashed");
    info.last_error = "process exited".into();
    assert_eq!(plugin_status_label(Lang::Zh, &info), "出错");
    info.last_error.clear();

    for (status, zh, en) in [
        ("starting", "启动中", "Starting"),
        ("stopping", "停止中", "Stopping"),
        ("restarting", "重启中", "Restarting"),
        ("degraded", "降级运行", "Degraded"),
        ("disabled", "已停用", "Disabled"),
        ("stopped", "已停用", "Disabled"),
        ("idle", "空闲", "Idle"),
        ("failed", "出错", "Error"),
        ("error", "出错", "Error"),
    ] {
        info.status = status.into();
        assert_eq!(plugin_status_label(Lang::Zh, &info), zh);
        assert_eq!(plugin_status_label(Lang::En, &info), en);
    }
    info.status = String::new();
    info.enabled = true;
    assert_eq!(plugin_status_label(Lang::Zh, &info), "已启用");
    assert_eq!(plugin_status_label(Lang::En, &info), "Enabled");
    info.enabled = false;
    assert_eq!(plugin_status_label(Lang::Zh, &info), "已停用");
    assert_eq!(plugin_status_label(Lang::En, &info), "Disabled");
    info.status = "custom".into();
    assert_eq!(plugin_status_label(Lang::En, &info), "custom");
}

#[test]
fn capabilities_label_routing_detection_and_config_json_text() {
    let empty = plugin_info(Vec::new());
    assert_eq!(plugin_capabilities_label(Lang::Zh, &empty), "无");
    assert_eq!(plugin_capabilities_label(Lang::En, &empty), "None");
    assert!(!plugin_has_routing_rules(&empty));

    let capability = |name: &str| PluginCapability {
        name: name.into(),
        kind: "hook".into(),
        method: "hooks/routing.rules".into(),
        timeout_ms: 5000,
    };
    let info = plugin_info(vec![capability("routing.rules"), capability("storage")]);
    assert_eq!(
        plugin_capabilities_label(Lang::En, &info),
        "routing.rules, storage"
    );
    assert!(plugin_has_routing_rules(&info));

    let other = plugin_info(vec![capability("other")]);
    assert!(!plugin_has_routing_rules(&other));

    assert_eq!(
        plugin_config_json_text(&json!({"a": 1, "b": true})),
        "{\"a\":1,\"b\":true}"
    );
}

#[test]
fn config_files_detection_status_labels_and_tones() {
    let capability = |name: &str| PluginCapability {
        name: name.into(),
        kind: "hook".into(),
        method: format!("hooks/{name}"),
        timeout_ms: 5000,
    };
    let plain = plugin_info(vec![capability("routing.rules")]);
    assert!(!plugin_has_config_files(&plain));
    let with_files = plugin_info(vec![capability("config.files")]);
    assert!(plugin_has_config_files(&with_files));
    assert!(!plugin_has_routing_rules(&with_files));

    assert_eq!(
        plugin_config_file_status_label(Lang::Zh, "pending"),
        "待应用"
    );
    assert_eq!(
        plugin_config_file_status_label(Lang::En, "pending"),
        "Pending"
    );
    assert_eq!(
        plugin_config_file_status_label(Lang::En, "applied"),
        "Applied"
    );
    assert_eq!(
        plugin_config_file_status_label(Lang::En, "drifted"),
        "Modified"
    );
    assert_eq!(plugin_config_file_status_label(Lang::En, "other"), "other");
    assert_eq!(plugin_config_file_status_tone("applied"), Tone::Success);
    assert_eq!(plugin_config_file_status_tone("drifted"), Tone::Warning);
    assert_eq!(plugin_config_file_status_tone("pending"), Tone::Neutral);
}
