//! Focused state/operation tests for plugin management.

use super::*;

fn plugin_json(id: &str, name: &str, enabled: bool, status: &str) -> Value {
    json!({
        "manifest": {
            "schema_version": 1,
            "id": id,
            "name": name,
            "version": "1.0.0",
            "description": "A test plugin",
            "author": "LinkPilot",
            "license": "",
            "homepage": "",
            "host_api": ">=1.0.0 <2.0.0",
            "runtime": {"type": "executable", "command": "plugin"},
            "capabilities": [
                {
                    "name": "routing.rules",
                    "kind": "hook",
                    "method": "hooks/routing.rules",
                    "timeout_ms": 5000
                }
            ],
            "permissions": [],
            "config_schema": {
                "type": "object",
                "properties": {
                    "enabled_demo": {"type": "boolean", "default": true},
                    "api_token": {"type": "string", "maxLength": 64},
                    "timeout_seconds": {"type": "integer", "default": 30},
                    "ratio": {"type": "number", "default": 0.5},
                    "mode": {
                        "type": "string",
                        "enum": ["strict", "balanced"],
                        "default": "strict"
                    },
                    "extra_domains": {
                        "type": "array",
                        "items": {"type": "string"},
                        "default": []
                    }
                }
            }
        },
        "enabled": enabled,
        "config": {},
        "digest": "digest",
        "installed_at": "2026-01-01T00:00:00Z",
        "key_id": "",
        "status": status,
        "last_error": "",
        "pid": 0,
        "restarts": 0,
        "signed": false
    })
}

fn plugin_with_config(id: &str, name: &str, config: Value) -> Value {
    let mut value = plugin_json(id, name, true, "running");
    value["config"] = config;
    value
}

fn key_json(key_id: &str) -> Value {
    json!({
        "key_id": key_id,
        "public_key": "test-public-key",
        "comment": "test",
        "added_at": "2026-01-01T00:00:00Z"
    })
}

fn loaded_app() -> UiApp {
    let mut app = UiApp::new(None, None);
    app.plugins_apply_list(Ok(json!([
        plugin_json("linkpilot.alpha", "Alpha", false, "disabled"),
        plugin_json("linkpilot.beta", "Beta", true, "running"),
    ])));
    app
}

#[test]
fn plugin_list_and_keys_populate_selection_and_config_draft() {
    let mut app = UiApp::new(None, None);
    app.plugins_ui.loading = true;
    app.plugins_ui.keys_loading = true;
    app.plugins_ui.action_error = "stale".into();

    app.plugins_apply_list(Ok(json!([
        plugin_json("linkpilot.alpha", "Alpha", false, "disabled"),
        plugin_json("linkpilot.beta", "Beta", true, "running"),
    ])));
    assert!(!app.plugins_ui.loading);
    assert!(app.plugins_ui.loaded_once);
    assert_eq!(app.plugins_ui.plugins.len(), 2);
    assert_eq!(app.plugins_ui.selected_id, "linkpilot.alpha");
    assert_eq!(app.plugins_ui.config_for_id, "linkpilot.alpha");
    assert!(app.plugins_ui.load_error.is_empty());
    assert!(app.plugins_ui.action_error.is_empty());
    assert_eq!(
        app.plugins_ui
            .config_draft
            .get("enabled_demo")
            .map(String::as_str),
        Some("true")
    );
    assert_eq!(
        app.plugins_ui
            .config_draft
            .get("timeout_seconds")
            .map(String::as_str),
        Some("30")
    );
    assert_eq!(
        app.plugins_ui.config_draft.get("mode").map(String::as_str),
        Some("strict")
    );
    assert_eq!(
        app.plugins_ui.config_draft.get("ratio").map(String::as_str),
        Some("0.5")
    );
    assert_eq!(
        app.plugins_ui
            .config_draft
            .get("api_token")
            .map(String::as_str),
        Some("")
    );

    app.plugins_apply_keys(Ok(json!(
        [key_json("release-key"), key_json("backup-key"),]
    )));
    assert!(!app.plugins_ui.keys_loading);
    assert!(app.plugins_ui.keys_loaded_once);
    assert_eq!(app.plugins_ui.keys.len(), 2);
    assert_eq!(app.plugins_ui.keys[0].key_id, "release-key");
    assert!(app.plugins_ui.keys_error.is_empty());

    app.plugins_ui.loading = true;
    app.plugins_apply_list(Err(IpcError::Protocol("list boom".into())));
    assert!(!app.plugins_ui.loading);
    assert!(app.plugins_ui.load_error.contains("list boom"));
    assert_eq!(app.plugins_ui.plugins.len(), 2);

    app.plugins_ui.keys_loading = true;
    app.plugins_apply_keys(Err(IpcError::Protocol("keys boom".into())));
    assert!(!app.plugins_ui.keys_loading);
    assert!(app.plugins_ui.keys_error.contains("keys boom"));
    assert_eq!(app.plugins_ui.keys.len(), 2);
}

#[test]
fn plugin_selection_resets_preview_logs_and_syncs_config_only_on_change() {
    let mut app = loaded_app();
    app.plugins_ui.selected_id = "linkpilot.alpha".into();
    app.plugins_ui.config_for_id = "linkpilot.alpha".into();
    app.plugins_ui
        .config_draft
        .insert("api_token".into(), "draft".into());
    app.plugins_ui.preview = Some(PluginRoutingPreview {
        plugin_id: "linkpilot.alpha".into(),
        outbound: "direct".into(),
        rules: Vec::new(),
    });
    app.plugins_ui.preview_diff = PluginRuleDiff {
        add: 1,
        duplicate: 2,
        conflict: 3,
    };
    app.plugins_ui.preview_for_id = "linkpilot.alpha".into();
    app.plugins_ui.preview_outbound = "direct".into();
    app.plugins_ui.preview_error = "old preview error".into();
    app.plugins_ui.apply_result = Some(PluginRoutingApplyResult::default());
    app.plugins_ui.apply_error = "old apply error".into();
    app.plugins_ui.apply_target = Some(("linkpilot.alpha".into(), "Alpha".into()));
    app.plugins_ui.logs = "old logs".into();
    app.plugins_ui.logs_for_id = "linkpilot.alpha".into();
    app.plugins_ui.logs_error = "old logs error".into();

    app.plugins_select("linkpilot.alpha");
    assert_eq!(
        app.plugins_ui
            .config_draft
            .get("api_token")
            .map(String::as_str),
        Some("draft"),
        "reselecting the same plugin must not discard unsaved draft input"
    );
    assert!(app.plugins_ui.preview.is_some());

    app.plugins_select("linkpilot.beta");
    assert_eq!(app.plugins_ui.selected_id, "linkpilot.beta");
    assert_eq!(app.plugins_ui.config_for_id, "linkpilot.beta");
    assert!(app.plugins_ui.preview.is_none());
    assert_eq!(app.plugins_ui.preview_diff, PluginRuleDiff::default());
    assert!(app.plugins_ui.preview_for_id.is_empty());
    assert!(app.plugins_ui.preview_outbound.is_empty());
    assert!(app.plugins_ui.preview_error.is_empty());
    assert!(app.plugins_ui.apply_result.is_none());
    assert!(app.plugins_ui.apply_error.is_empty());
    assert!(app.plugins_ui.apply_target.is_none());
    assert!(app.plugins_ui.logs.is_empty());
    assert!(app.plugins_ui.logs_for_id.is_empty());
    assert!(app.plugins_ui.logs_error.is_empty());
    assert_eq!(
        app.plugins_ui
            .config_draft
            .get("api_token")
            .map(String::as_str),
        Some("")
    );
}

#[test]
fn plugin_list_refresh_drops_removed_selection_and_syncs_new_first_plugin() {
    let mut app = loaded_app();
    app.plugins_ui.selected_id = "linkpilot.alpha".into();
    app.plugins_ui.preview = Some(PluginRoutingPreview::default());
    app.plugins_ui.preview_diff = PluginRuleDiff {
        add: 4,
        duplicate: 0,
        conflict: 0,
    };
    app.plugins_ui.preview_for_id = "linkpilot.alpha".into();
    app.plugins_ui.preview_outbound = "direct".into();
    app.plugins_ui.apply_result = Some(PluginRoutingApplyResult::default());
    app.plugins_ui.logs = "old".into();
    app.plugins_ui.logs_for_id = "linkpilot.alpha".into();
    app.plugins_ui
        .config_draft
        .insert("api_token".into(), "draft".into());

    // Alpha was uninstalled elsewhere: fall back to the first remaining plugin.
    app.plugins_apply_list(Ok(json!([
        plugin_json("linkpilot.gamma", "Gamma", true, "running"),
        plugin_json("linkpilot.beta", "Beta", true, "running"),
    ])));
    assert_eq!(app.plugins_ui.selected_id, "linkpilot.gamma");
    assert_eq!(app.plugins_ui.config_for_id, "linkpilot.gamma");
    assert!(app.plugins_ui.preview.is_none());
    assert_eq!(app.plugins_ui.preview_diff, PluginRuleDiff::default());
    assert!(app.plugins_ui.preview_for_id.is_empty());
    assert!(app.plugins_ui.preview_outbound.is_empty());
    assert!(app.plugins_ui.apply_result.is_none());
    assert!(app.plugins_ui.logs.is_empty());
    assert!(app.plugins_ui.logs_for_id.is_empty());
    assert_eq!(
        app.plugins_ui
            .config_draft
            .get("api_token")
            .map(String::as_str),
        Some("")
    );

    app.plugins_apply_list(Ok(json!([])));
    assert!(app.plugins_ui.selected_id.is_empty());
    assert!(app.plugins_ui.config_for_id.is_empty());
    assert!(app.plugins_ui.config_draft.is_empty());
    assert!(app.plugin_selected().is_none());
}

#[test]
fn plugin_preview_computes_rule_diff_and_ignores_stale_replies() {
    let mut app = loaded_app();
    app.plugins_ui.preview_request = 7;
    app.plugins_ui.preview_loading = true;
    app.plugins_handle_preview(
        "linkpilot.beta",
        "direct",
        6,
        Ok(json!({
            "plugin_id": "linkpilot.beta",
            "outbound": "direct",
            "rules": []
        })),
    );
    assert!(app.plugins_ui.preview_loading);
    assert!(app.plugins_ui.preview.is_none());

    app.plugins_ui.apply_result = Some(PluginRoutingApplyResult::default());
    app.plugins_ui.apply_target = Some(("linkpilot.beta".into(), "Beta".into()));
    app.handle_done(
        OpTag::PluginPreviewRules {
            id: "linkpilot.beta".into(),
            outbound: "direct".into(),
            request: 7,
        },
        Ok(json!({
            "plugin_id": "linkpilot.beta",
            "outbound": "direct",
            "rules": [
                {"match_type": "domain", "value": "new.example", "outbound": "direct"},
                {"match_type": "domain", "value": "dup.example", "outbound": "direct"},
                {"match_type": "domain", "value": "split.example", "outbound": "direct"}
            ],
            "existing_rules": [
                {"match_type": "domain", "value": "dup.example", "outbound": "direct"},
                {"match_type": "domain", "value": "split.example", "outbound": "aggregation"}
            ],
            "request": 7
        })),
    );
    assert!(!app.plugins_ui.preview_loading);
    assert_eq!(
        app.plugins_ui.preview.as_ref().map(|p| p.rules.len()),
        Some(3)
    );
    assert_eq!(
        app.plugins_ui.preview_diff,
        PluginRuleDiff {
            add: 1,
            duplicate: 1,
            conflict: 1,
        }
    );
    assert_eq!(app.plugins_ui.preview_for_id, "linkpilot.beta");
    assert_eq!(app.plugins_ui.preview_outbound, "direct");
    assert!(app.plugins_ui.preview_error.is_empty());
    assert!(app.plugins_ui.apply_result.is_none());
    assert!(app.plugins_ui.apply_target.is_none());

    app.plugins_handle_preview(
        "linkpilot.beta",
        "direct",
        7,
        Ok(json!({"plugin_id": "linkpilot.beta", "outbound": "direct", "rules": "bad"})),
    );
    assert!(app.plugins_ui.preview.is_none());
    assert_eq!(app.plugins_ui.preview_diff, PluginRuleDiff::default());
    assert!(app
        .plugins_ui
        .preview_error
        .contains("decode plugins.previewRules"));

    app.plugins_handle_preview(
        "linkpilot.beta",
        "direct",
        7,
        Err(IpcError::Protocol("preview boom".into())),
    );
    assert!(app.plugins_ui.preview.is_none());
    assert_eq!(app.plugins_ui.preview_diff, PluginRuleDiff::default());
    assert!(app.plugins_ui.preview_error.contains("preview boom"));
    assert!(!app.plugins_ui.preview_loading);
}

#[test]
fn plugin_apply_rules_updates_routing_snapshot_and_respects_pending_edits() {
    let snapshot = |revision: &str, value: &str| {
        json!({
            "revision": revision,
            "match_order": [],
            "rules": [{"match_type": "domain", "value": value, "outbound": "aggregation"}],
            "outbounds": [],
            "restart_required": false
        })
    };
    let apply_reply = |revision: &str, value: &str, added: i32, duplicate: i32, conflict: i32| {
        json!({
            "plugin_id": "linkpilot.beta",
            "outbound": "aggregation",
            "added": added,
            "duplicate": duplicate,
            "conflict": conflict,
            "rules": [{"match_type": "domain", "value": value, "outbound": "aggregation"}],
            "snapshot": snapshot(revision, value)
        })
    };

    let mut app = loaded_app();
    app.plugins_ui.applying = true;
    app.plugins_ui.apply_target = Some(("linkpilot.beta".into(), "Beta".into()));
    app.handle_done(
        OpTag::PluginApplyRules {
            id: "linkpilot.beta".into(),
            outbound: "aggregation".into(),
        },
        Ok(apply_reply("r2", "new.example", 1, 1, 0)),
    );
    assert!(!app.plugins_ui.applying);
    assert!(app.plugins_ui.apply_target.is_none());
    assert!(app.plugins_ui.apply_error.is_empty());
    let applied = app.plugins_ui.apply_result.as_ref().expect("apply result");
    assert_eq!(
        (applied.added, applied.duplicate, applied.conflict),
        (1, 1, 0)
    );
    assert_eq!(app.routing_ui.backend_revision.as_deref(), Some("r2"));
    assert_eq!(app.routing_ui.rules.len(), 1);
    assert_eq!(app.routing_ui.rules[0].rule.value, "new.example");
    assert!(!app.routing_ui.pending_save);
    assert!(app.routing_ui.loaded);
    assert_eq!(
        app.toasts.last().map(|(_, kind)| *kind),
        Some(ToastKind::Success)
    );

    // Pending local routing edits must be preserved instead of overwritten.
    app.routing_ui.pending_save = true;
    app.plugins_ui.applying = true;
    app.plugins_ui.apply_target = Some(("linkpilot.beta".into(), "Beta".into()));
    app.handle_done(
        OpTag::PluginApplyRules {
            id: "linkpilot.beta".into(),
            outbound: "aggregation".into(),
        },
        Ok(apply_reply("r3", "remote.example", 2, 0, 1)),
    );
    assert!(!app.plugins_ui.applying);
    assert!(app.plugins_ui.apply_target.is_none());
    assert_eq!(app.routing_ui.backend_revision.as_deref(), Some("r2"));
    assert_eq!(app.routing_ui.rules[0].rule.value, "new.example");
    assert!(app.routing_ui.pending_save);
    let applied = app.plugins_ui.apply_result.as_ref().expect("apply result");
    assert_eq!(applied.added, 2);
    assert_eq!(applied.conflict, 1);
    assert!(app
        .toasts
        .iter()
        .any(|(_, kind)| *kind == ToastKind::Warning));

    // Failures keep the existing routing snapshot and surface a localized detail.
    app.plugins_ui.applying = true;
    app.plugins_ui.apply_target = Some(("linkpilot.beta".into(), "Beta".into()));
    app.handle_done(
        OpTag::PluginApplyRules {
            id: "linkpilot.beta".into(),
            outbound: "aggregation".into(),
        },
        Err(IpcError::Protocol("apply boom".into())),
    );
    assert!(!app.plugins_ui.applying);
    assert!(app.plugins_ui.apply_target.is_none());
    assert!(app.plugins_ui.apply_error.contains("apply boom"));
    assert_eq!(
        app.plugins_ui
            .apply_result
            .as_ref()
            .map(|result| result.added),
        Some(2)
    );
    assert_eq!(
        app.toasts.last().map(|(_, kind)| *kind),
        Some(ToastKind::Error)
    );
}

#[test]
fn plugin_install_enable_disable_configure_handlers_update_state() {
    let mut app = UiApp::new(None, None);
    app.plugins_ui.install_path = "C:/plugins/demo".into();
    app.plugins_ui.installing = true;
    app.plugins_ui.install_error = "stale".into();
    app.handle_done(
        OpTag::PluginInstall {
            source: "C:/plugins/demo".into(),
        },
        Ok(plugin_json("linkpilot.demo", "Demo", false, "disabled")),
    );
    assert!(!app.plugins_ui.installing);
    assert!(app.plugins_ui.install_path.is_empty());
    assert!(app.plugins_ui.install_error.is_empty());
    assert_eq!(app.plugins_ui.plugins.len(), 1);
    assert_eq!(app.plugins_ui.selected_id, "linkpilot.demo");
    assert_eq!(app.plugins_ui.config_for_id, "linkpilot.demo");
    assert_eq!(
        app.plugins_ui.config_draft.get("mode").map(String::as_str),
        Some("strict")
    );
    assert_eq!(
        app.toasts.last().map(|(_, kind)| *kind),
        Some(ToastKind::Success)
    );

    app.plugins_ui.install_path = "C:/plugins/demo2".into();
    app.plugins_ui.installing = true;
    app.handle_done(
        OpTag::PluginInstall {
            source: "C:/plugins/demo2".into(),
        },
        Err(IpcError::Protocol("install boom".into())),
    );
    assert!(!app.plugins_ui.installing);
    assert_eq!(app.plugins_ui.install_path, "C:/plugins/demo2");
    assert!(app.plugins_ui.install_error.contains("install boom"));
    assert_eq!(app.plugins_ui.plugins.len(), 1);
    assert_eq!(
        app.toasts.last().map(|(_, kind)| *kind),
        Some(ToastKind::Error)
    );

    app.plugins_ui.busy_id = "linkpilot.demo".into();
    app.plugins_ui.action_error = "stale".into();
    app.handle_done(
        OpTag::PluginEnable {
            id: "linkpilot.demo".into(),
        },
        Ok(plugin_json("linkpilot.demo", "Demo", true, "running")),
    );
    assert!(app.plugins_ui.busy_id.is_empty());
    assert!(app.plugins_ui.action_error.is_empty());
    assert!(app.plugins_ui.plugins[0].enabled);
    assert_eq!(app.plugins_ui.plugins[0].status, "running");

    app.plugins_ui.busy_id = "linkpilot.demo".into();
    app.handle_done(
        OpTag::PluginEnable {
            id: "linkpilot.demo".into(),
        },
        Err(IpcError::Protocol("enable boom".into())),
    );
    assert!(app.plugins_ui.busy_id.is_empty());
    assert!(app.plugins_ui.action_error.contains("enable boom"));
    assert!(app.plugins_ui.plugins[0].enabled);

    app.plugins_ui.busy_id = "linkpilot.demo".into();
    app.plugins_ui.action_error.clear();
    app.handle_done(
        OpTag::PluginDisable {
            id: "linkpilot.demo".into(),
        },
        Ok(plugin_json("linkpilot.demo", "Demo", false, "disabled")),
    );
    assert!(app.plugins_ui.busy_id.is_empty());
    assert!(app.plugins_ui.action_error.is_empty());
    assert!(!app.plugins_ui.plugins[0].enabled);
    assert_eq!(app.plugins_ui.plugins[0].status, "disabled");

    app.plugins_ui.busy_id = "linkpilot.demo".into();
    app.handle_done(
        OpTag::PluginDisable {
            id: "linkpilot.demo".into(),
        },
        Err(IpcError::Protocol("disable boom".into())),
    );
    assert!(app.plugins_ui.busy_id.is_empty());
    assert!(app.plugins_ui.action_error.contains("disable boom"));

    app.plugins_ui.config_saving = true;
    app.plugins_ui.config_error = "stale".into();
    app.handle_done(
        OpTag::PluginConfigure {
            id: "linkpilot.demo".into(),
            config: json!({"api_token": "tok", "timeout_seconds": 45}),
        },
        Ok(plugin_with_config(
            "linkpilot.demo",
            "Demo",
            json!({"api_token": "tok", "timeout_seconds": 45}),
        )),
    );
    assert!(!app.plugins_ui.config_saving);
    assert!(app.plugins_ui.config_error.is_empty());
    assert_eq!(
        app.plugins_ui
            .config_draft
            .get("api_token")
            .map(String::as_str),
        Some("tok")
    );
    assert_eq!(
        app.plugins_ui
            .config_draft
            .get("timeout_seconds")
            .map(String::as_str),
        Some("45")
    );

    app.plugins_ui.config_saving = true;
    app.handle_done(
        OpTag::PluginConfigure {
            id: "linkpilot.demo".into(),
            config: json!({"api_token": "bad"}),
        },
        Err(IpcError::Protocol("config boom".into())),
    );
    assert!(!app.plugins_ui.config_saving);
    assert!(app.plugins_ui.config_error.contains("config boom"));
    assert_eq!(
        app.plugins_ui
            .config_draft
            .get("api_token")
            .map(String::as_str),
        Some("tok")
    );
}

#[test]
fn plugin_logs_keys_and_disconnected_actions_manage_state() {
    let mut app = loaded_app();
    app.plugins_ui.logs_request = 3;
    app.plugins_ui.logs_loading = true;
    app.handle_done(
        OpTag::PluginLogs {
            id: "linkpilot.beta".into(),
            tail_bytes: Some(1024),
            request: 2,
        },
        Ok(json!("stale log")),
    );
    assert!(app.plugins_ui.logs_loading);
    assert!(app.plugins_ui.logs.is_empty());

    app.handle_done(
        OpTag::PluginLogs {
            id: "linkpilot.beta".into(),
            tail_bytes: Some(1024),
            request: 3,
        },
        Ok(json!("line one\nline two")),
    );
    assert!(!app.plugins_ui.logs_loading);
    assert_eq!(app.plugins_ui.logs, "line one\nline two");
    assert_eq!(app.plugins_ui.logs_for_id, "linkpilot.beta");
    assert!(app.plugins_ui.logs_error.is_empty());

    app.plugins_ui.logs_request = 4;
    app.plugins_ui.logs_loading = true;
    app.handle_done(
        OpTag::PluginLogs {
            id: "linkpilot.beta".into(),
            tail_bytes: None,
            request: 4,
        },
        Err(IpcError::Protocol("logs boom".into())),
    );
    assert!(!app.plugins_ui.logs_loading);
    assert!(app.plugins_ui.logs.is_empty());
    assert_eq!(app.plugins_ui.logs_for_id, "linkpilot.beta");
    assert!(app.plugins_ui.logs_error.contains("logs boom"));

    app.plugins_ui.key_id_draft = " release ".into();
    app.plugins_ui.public_key_draft = " AAAA ".into();
    app.plugins_ui.key_comment_draft = "note".into();
    app.plugins_ui.key_trusting = true;
    app.handle_done(
        OpTag::PluginTrustKey {
            key_id: "release".into(),
            public_key: "AAAA".into(),
            comment: "note".into(),
        },
        Ok(json!([key_json("release")])),
    );
    assert!(!app.plugins_ui.key_trusting);
    assert_eq!(app.plugins_ui.keys.len(), 1);
    assert_eq!(app.plugins_ui.keys[0].key_id, "release");
    assert!(app.plugins_ui.key_error.is_empty());
    assert!(app.plugins_ui.key_id_draft.is_empty());
    assert!(app.plugins_ui.public_key_draft.is_empty());
    assert!(app.plugins_ui.key_comment_draft.is_empty());

    app.plugins_ui.key_id_draft = "keep".into();
    app.plugins_ui.key_trusting = true;
    app.handle_done(
        OpTag::PluginTrustKey {
            key_id: "keep".into(),
            public_key: "AAAA".into(),
            comment: String::new(),
        },
        Err(IpcError::Protocol("trust boom".into())),
    );
    assert!(!app.plugins_ui.key_trusting);
    assert!(app.plugins_ui.key_error.contains("trust boom"));
    assert_eq!(app.plugins_ui.key_id_draft, "keep");
    assert_eq!(app.plugins_ui.keys.len(), 1);

    app.plugins_ui.untrust_busy_key = "release".into();
    app.plugins_ui.untrust_target = Some(("release".into(), "release".into()));
    app.handle_done(
        OpTag::PluginUntrustKey {
            key_id: "release".into(),
        },
        Ok(json!([])),
    );
    assert!(app.plugins_ui.untrust_busy_key.is_empty());
    assert!(app.plugins_ui.untrust_target.is_none());
    assert!(app.plugins_ui.keys.is_empty());
    assert!(app.plugins_ui.key_error.is_empty());

    app.plugins_apply_keys(Ok(json!([key_json("release")])));
    app.plugins_ui.untrust_busy_key = "release".into();
    app.plugins_ui.untrust_target = Some(("release".into(), "release".into()));
    app.handle_done(
        OpTag::PluginUntrustKey {
            key_id: "release".into(),
        },
        Err(IpcError::Protocol("untrust boom".into())),
    );
    assert!(app.plugins_ui.untrust_busy_key.is_empty());
    assert!(app.plugins_ui.untrust_target.is_none());
    assert!(app.plugins_ui.key_error.contains("untrust boom"));
    assert_eq!(app.plugins_ui.keys.len(), 1);

    // With no backend client every start helper fails early without toggling
    // busy flags or queueing operations.
    let mut disconnected = UiApp::new(None, None);
    disconnected.plugins_install_start("C:/plugins/demo".into());
    assert!(!disconnected.plugins_ui.installing);
    disconnected.plugins_enable_start("linkpilot.beta".into());
    assert!(disconnected.plugins_ui.busy_id.is_empty());
    disconnected.plugins_disable_start("linkpilot.beta".into());
    assert!(disconnected.plugins_ui.busy_id.is_empty());
    disconnected.plugins_configure_start("linkpilot.beta".into(), json!({}));
    assert!(!disconnected.plugins_ui.config_saving);
    disconnected.plugins_apply_start("linkpilot.beta".into(), "direct".into());
    assert!(!disconnected.plugins_ui.applying);
    disconnected.plugins_trust_start("k".into(), "AAAA".into(), String::new());
    assert!(!disconnected.plugins_ui.key_trusting);
    disconnected.plugins_untrust_start("k".into());
    assert!(disconnected.plugins_ui.untrust_busy_key.is_empty());
    disconnected.plugins_uninstall_start("linkpilot.beta".into());
    assert!(disconnected.plugins_ui.busy_id.is_empty());
    disconnected.plugins_start_preview("linkpilot.beta".into(), "direct".into());
    assert!(!disconnected.plugins_ui.preview_loading);
    disconnected.plugins_start_logs("linkpilot.beta".into());
    assert!(!disconnected.plugins_ui.logs_loading);
    assert!(!disconnected.toasts.is_empty());
    assert!(disconnected
        .toasts
        .iter()
        .all(|(_, kind)| *kind == ToastKind::Error));
}

#[test]
fn plugin_uninstall_clears_target_on_success_and_keeps_it_on_error() {
    let mut app = loaded_app();
    app.plugins_ui.selected_id = "linkpilot.alpha".into();
    app.plugins_ui.config_for_id = "linkpilot.alpha".into();
    app.plugins_ui.uninstall_target = Some(("linkpilot.alpha".into(), "Alpha".into()));
    app.plugins_ui.busy_id = "linkpilot.alpha".into();
    app.plugins_ui.plugins[0]
        .config
        .insert("api_token".into(), Value::String("alpha-token".into()));
    app.plugins_ui.uninstall_error = "stale".into();
    app.plugins_ui.action_error = "stale".into();

    app.handle_done(
        OpTag::PluginUninstall {
            id: "linkpilot.alpha".into(),
        },
        Ok(json!({"id": "linkpilot.alpha", "uninstalled": true})),
    );
    assert!(app.plugins_ui.busy_id.is_empty());
    assert!(app.plugins_ui.uninstall_target.is_none());
    assert!(app.plugins_ui.uninstall_error.is_empty());
    assert!(app.plugins_ui.action_error.is_empty());
    assert_eq!(app.plugins_ui.plugins.len(), 1);
    assert_eq!(app.plugins_ui.selected_id, "linkpilot.beta");
    assert_eq!(app.plugins_ui.config_for_id, "linkpilot.beta");
    assert_eq!(
        app.plugins_ui
            .config_draft
            .get("api_token")
            .map(String::as_str),
        Some("")
    );

    app.plugins_ui.uninstall_target = Some(("linkpilot.beta".into(), "Beta".into()));
    app.plugins_ui.busy_id = "linkpilot.beta".into();
    app.handle_done(
        OpTag::PluginUninstall {
            id: "linkpilot.beta".into(),
        },
        Err(IpcError::Protocol("uninstall boom".into())),
    );
    assert!(app.plugins_ui.busy_id.is_empty());
    assert_eq!(
        app.plugins_ui.uninstall_target,
        Some(("linkpilot.beta".into(), "Beta".into()))
    );
    assert!(app.plugins_ui.uninstall_error.contains("uninstall boom"));
    assert_eq!(app.plugins_ui.plugins.len(), 1);
    assert_eq!(app.plugins_ui.selected_id, "linkpilot.beta");

    app.handle_done(
        OpTag::PluginUninstall {
            id: "linkpilot.beta".into(),
        },
        Ok(json!({"id": "linkpilot.beta", "uninstalled": true})),
    );
    assert!(app.plugins_ui.plugins.is_empty());
    assert!(app.plugins_ui.selected_id.is_empty());
    assert!(app.plugins_ui.config_for_id.is_empty());
    assert!(app.plugins_ui.config_draft.is_empty());
    assert!(app.plugins_ui.uninstall_target.is_none());
    assert!(app.plugin_selected().is_none());
}

#[test]
fn plugin_config_preview_apply_restore_handlers_update_state() {
    let mut app = loaded_app();
    app.plugins_ui.files_request = 5;
    app.plugins_ui.files_preview_loading = true;
    app.handle_done(
        OpTag::PluginPreviewConfig {
            id: "linkpilot.beta".into(),
            request: 4,
        },
        Ok(json!({
            "plugin_id": "linkpilot.beta",
            "files": [{
                "target": "npmrc",
                "display_path": "~/.npmrc",
                "content": "registry=https://registry.npmmirror.com/\n",
                "exists": true,
                "applied": false,
                "status": "pending",
                "differs_from_current": true,
                "backup_available": false
            }]
        })),
    );
    assert!(app.plugins_ui.files_preview_loading);
    assert!(app.plugins_ui.files_preview.is_none());

    app.handle_done(
        OpTag::PluginPreviewConfig {
            id: "linkpilot.beta".into(),
            request: 5,
        },
        Ok(json!({
            "plugin_id": "linkpilot.beta",
            "files": [{
                "target": "npmrc",
                "display_path": "~/.npmrc",
                "content": "registry=https://registry.npmmirror.com/\n",
                "exists": true,
                "applied": false,
                "status": "pending",
                "differs_from_current": true,
                "backup_available": false
            }]
        })),
    );
    assert!(!app.plugins_ui.files_preview_loading);
    assert_eq!(app.plugins_ui.files_for_id, "linkpilot.beta");
    let preview = app
        .plugins_ui
        .files_preview
        .as_ref()
        .expect("config preview");
    assert_eq!(preview.files.len(), 1);
    assert_eq!(preview.files[0].display_path, "~/.npmrc");
    assert!(app.plugins_ui.files_preview_error.is_empty());

    // Apply completes, closes its dialog, resets force, keeps the result
    // notice, and asks for a fresh preview to update statuses.
    app.plugins_ui.files_applying = true;
    app.plugins_ui.files_apply_force = true;
    app.plugins_ui.files_apply_target = Some(PluginConfigDialogTarget {
        id: "linkpilot.beta".into(),
        name: "Beta".into(),
        ..Default::default()
    });
    app.handle_done(
        OpTag::PluginApplyConfig {
            id: "linkpilot.beta".into(),
            force: false,
        },
        Ok(json!({
            "plugin_id": "linkpilot.beta",
            "files": [{
                "target": "npmrc",
                "display_path": "~/.npmrc",
                "changed": true,
                "backup_created": true
            }]
        })),
    );
    assert!(!app.plugins_ui.files_applying);
    assert!(app.plugins_ui.files_apply_target.is_none());
    assert!(!app.plugins_ui.files_apply_force);
    assert!(app.plugins_ui.files_action_error.is_empty());
    let applied = app
        .plugins_ui
        .files_apply_result
        .as_ref()
        .expect("apply result");
    assert_eq!(applied.files.len(), 1);
    assert!(applied.files[0].changed && applied.files[0].backup_created);
    assert_eq!(
        app.toasts.last().map(|(_, kind)| *kind),
        Some(ToastKind::Success)
    );
    assert!(app.plugins_ui.files_preview.is_none());

    // Apply failures keep the notice state and surface the error.
    app.plugins_ui.files_applying = true;
    app.plugins_ui.files_apply_target = Some(PluginConfigDialogTarget {
        id: "linkpilot.beta".into(),
        name: "Beta".into(),
        ..Default::default()
    });
    app.handle_done(
        OpTag::PluginApplyConfig {
            id: "linkpilot.beta".into(),
            force: false,
        },
        Err(IpcError::Protocol("apply config boom".into())),
    );
    assert!(!app.plugins_ui.files_applying);
    assert!(app.plugins_ui.files_apply_target.is_none());
    assert!(app
        .plugins_ui
        .files_action_error
        .contains("apply config boom"));
    assert!(app.plugins_ui.files_apply_result.is_some());
    assert_eq!(
        app.toasts.last().map(|(_, kind)| *kind),
        Some(ToastKind::Error)
    );

    // Restore replaces the apply notice and clears dialog state.
    app.plugins_ui.files_restoring = true;
    app.plugins_ui.files_restore_force = true;
    app.plugins_ui.files_restore_target = Some(PluginConfigDialogTarget {
        id: "linkpilot.beta".into(),
        name: "Beta".into(),
        target: "npmrc".into(),
        display: "~/.npmrc".into(),
    });
    app.handle_done(
        OpTag::PluginRestoreConfig {
            id: "linkpilot.beta".into(),
            target: Some("npmrc".into()),
            force: true,
        },
        Ok(json!({
            "plugin_id": "linkpilot.beta",
            "files": [{
                "target": "npmrc",
                "display_path": "~/.npmrc",
                "restored": true,
                "restored_original": true,
                "removed_file": false
            }]
        })),
    );
    assert!(!app.plugins_ui.files_restoring);
    assert!(app.plugins_ui.files_restore_target.is_none());
    assert!(!app.plugins_ui.files_restore_force);
    assert!(app.plugins_ui.files_apply_result.is_none());
    let restored = app
        .plugins_ui
        .files_restore_result
        .as_ref()
        .expect("restore result");
    assert!(restored.files[0].restored_original);
    assert!(app.plugins_ui.files_action_error.is_empty());
    assert_eq!(
        app.toasts.last().map(|(_, kind)| *kind),
        Some(ToastKind::Success)
    );

    // Preview failures clear stale preview content and keep the error.
    app.plugins_ui.files_request = 9;
    app.plugins_ui.files_preview_loading = true;
    app.handle_done(
        OpTag::PluginPreviewConfig {
            id: "linkpilot.beta".into(),
            request: 9,
        },
        Err(IpcError::Protocol("preview config boom".into())),
    );
    assert!(!app.plugins_ui.files_preview_loading);
    assert!(app.plugins_ui.files_preview.is_none());
    assert_eq!(app.plugins_ui.files_for_id, "linkpilot.beta");
    assert!(app
        .plugins_ui
        .files_preview_error
        .contains("preview config boom"));

    // Selection changes and config saves invalidate stale config.files state.
    app.plugins_ui.files_preview = Some(PluginConfigPreview {
        plugin_id: "linkpilot.beta".into(),
        files: Vec::new(),
    });
    app.plugins_ui.files_apply_result = Some(PluginConfigApplyResult::default());
    app.plugins_ui.files_apply_force = true;
    let request_before_reset = app.plugins_ui.files_request;
    app.plugins_select("linkpilot.beta");
    assert!(app.plugins_ui.files_preview.is_none());
    assert!(app.plugins_ui.files_for_id.is_empty());
    assert!(app.plugins_ui.files_apply_result.is_none());
    assert!(!app.plugins_ui.files_apply_force);
    assert!(app.plugins_ui.files_request > request_before_reset);

    app.plugins_ui.files_preview = Some(PluginConfigPreview {
        plugin_id: "linkpilot.alpha".into(),
        files: Vec::new(),
    });
    app.plugins_ui.files_for_id = "linkpilot.alpha".into();
    app.plugins_ui.config_saving = true;
    app.handle_done(
        OpTag::PluginConfigure {
            id: "linkpilot.alpha".into(),
            config: json!({}),
        },
        Ok(plugin_with_config("linkpilot.alpha", "Alpha", json!({}))),
    );
    assert!(app.plugins_ui.files_preview.is_none());
    assert!(app.plugins_ui.files_for_id.is_empty());

    // Disconnected starts fail early without toggling busy flags.
    let mut disconnected = UiApp::new(None, None);
    disconnected.plugins_start_preview_config("linkpilot.beta".into());
    assert!(!disconnected.plugins_ui.files_preview_loading);
    disconnected.plugins_apply_config_start("linkpilot.beta".into(), true);
    assert!(!disconnected.plugins_ui.files_applying);
    disconnected.plugins_restore_config_start("linkpilot.beta".into(), None, true);
    assert!(!disconnected.plugins_ui.files_restoring);
}

#[test]
fn plugin_url_rewrite_preview_tracks_loading_result_and_stale_replies() {
    let mut app = loaded_app();
    app.plugins_ui.url_preview_request = 3;
    app.plugins_ui.url_preview_loading = true;
    app.plugins_handle_preview_url_rewrite(
        2,
        Ok(json!({"url": "https://github.com/o/r/archive/main.zip", "rewrites": []})),
    );
    assert!(app.plugins_ui.url_preview_loading);
    assert!(app.plugins_ui.url_preview.is_none());

    let tag = OpTag::PluginPreviewURLRewrite {
        url: "https://github.com/o/r/archive/main.zip".into(),
        request: 3,
    };
    assert_eq!(tag.label(), "plugins.previewUrlRewrite");
    app.handle_done(
        tag,
        Ok(json!({
            "url": "https://github.com/o/r/archive/main.zip",
            "rewrites": [{
                "plugin_id": "linkpilot.beta",
                "plugin_name": "Beta",
                "id": "github-archive",
                "category": "archives",
                "label": "GitHub archive",
                "description": "via trusted prefix",
                "accelerated_url": "https://proxy.example/https://github.com/o/r/archive/main.zip"
            }],
            "request": 3
        })),
    );
    assert!(!app.plugins_ui.url_preview_loading);
    let preview = app
        .plugins_ui
        .url_preview
        .as_ref()
        .expect("url rewrite preview");
    assert_eq!(preview.url, "https://github.com/o/r/archive/main.zip");
    assert_eq!(preview.rewrites.len(), 1);
    assert_eq!(preview.rewrites[0].plugin_name, "Beta");
    assert_eq!(
        preview.rewrites[0].accelerated_url,
        "https://proxy.example/https://github.com/o/r/archive/main.zip"
    );
    assert!(app.plugins_ui.url_preview_error.is_empty());

    // Malformed replies clear stale results and surface the decode error.
    app.plugins_ui.url_preview_request = 4;
    app.plugins_ui.url_preview_loading = true;
    app.handle_done(
        OpTag::PluginPreviewURLRewrite {
            url: "https://example.com/a".into(),
            request: 4,
        },
        Ok(json!({"url": "https://example.com/a", "rewrites": "bad"})),
    );
    assert!(!app.plugins_ui.url_preview_loading);
    assert!(app.plugins_ui.url_preview.is_none());
    assert!(!app.plugins_ui.url_preview_error.is_empty());

    // Backend errors are reported without leaving stale results.
    app.plugins_ui.url_preview_request = 5;
    app.plugins_ui.url_preview_loading = true;
    app.handle_done(
        OpTag::PluginPreviewURLRewrite {
            url: "https://example.com/a".into(),
            request: 5,
        },
        Err(IpcError::Protocol("rewrite boom".into())),
    );
    assert!(!app.plugins_ui.url_preview_loading);
    assert!(app.plugins_ui.url_preview.is_none());
    assert!(app.plugins_ui.url_preview_error.contains("rewrite boom"));

    let mut disconnected = UiApp::new(None, None);
    disconnected.plugins_ui.url_input = "https://github.com/o/r/archive/main.zip".into();
    disconnected.plugins_start_preview_url_rewrite();
    assert!(!disconnected.plugins_ui.url_preview_loading);
    assert!(!disconnected.toasts.is_empty());
}

#[test]
fn plugin_config_file_helper_recognizes_config_files_capability() {
    let mut plugin = plugin_json("linkpilot.files", "Files", true, "running");
    plugin["manifest"]["capabilities"] = json!([
        {
            "name": "config.files",
            "kind": "hook",
            "method": "hooks/config.files",
            "timeout_ms": 5000
        }
    ]);
    let info: PluginInfo = decode_reply::<PluginInfo>(Ok(plugin)).expect("plugin info");
    assert!(plugin_has_config_files(&info));
    let plain: PluginInfo =
        decode_reply::<PluginInfo>(Ok(plugin_json("linkpilot.plain", "Plain", true, "running")))
            .expect("plugin info");
    assert!(!plugin_has_config_files(&plain));
}

fn repository_json(id: &str, url: &str, name: &str, official: bool) -> Value {
    json!({
        "id": id,
        "url": url,
        "name": name,
        "official": official,
        "added_at": "2026-01-01T00:00:00Z",
        "cached": true,
        "fetched_at": "2026-01-02T00:00:00Z",
        "updated_at": "2026-01-01T00:00:00Z",
        "plugin_count": 2
    })
}

fn catalog_plugin_json(id: &str, installed: bool, upgrade_available: bool) -> Value {
    json!({
        "id": id,
        "name": "Catalog Plugin",
        "description": "From repository",
        "homepage": "https://example.com/plugin",
        "repository_id": "official",
        "repository_name": "Official",
        "installed": installed,
        "installed_version": if installed { "1.0.0" } else { "" },
        "latest_version": "1.1.0",
        "upgrade_available": upgrade_available,
        "upgrade_reason": if upgrade_available { "" } else { "no_newer_version" },
        "versions": [
            {
                "version": "1.1.0",
                "host_api": ">=1.2.0",
                "published_at": "2026-01-02T00:00:00Z",
                "changelog": "New",
                "yanked": false,
                "compatible": true,
                "available": true,
                "signed": true,
                "key_id": "release",
                "packages": [
                    {
                        "os": "windows",
                        "arch": "x86_64",
                        "url": "https://example.com/plugin.zip",
                        "sha256": "aa",
                        "size_bytes": 10,
                        "signed": true,
                        "key_id": "release"
                    }
                ]
            },
            {
                "version": "1.0.0",
                "host_api": ">=1.2.0",
                "published_at": "2026-01-01T00:00:00Z",
                "changelog": "Old",
                "yanked": false,
                "compatible": true,
                "available": true,
                "signed": false,
                "key_id": "",
                "packages": []
            }
        ]
    })
}

#[test]
fn plugin_repositories_catalog_and_updates_handlers_update_state() {
    let mut app = loaded_app();

    app.plugins_apply_repositories(Ok(json!([
        repository_json(
            "official",
            "https://example.com/official.json",
            "Official",
            true
        ),
        repository_json("third", "https://example.com/third.json", "Third", false),
    ])));
    assert!(!app.plugins_ui.repos_loading);
    assert!(app.plugins_ui.repos_loaded_once);
    assert_eq!(app.plugins_ui.repositories.len(), 2);
    assert!(app.plugins_ui.repos_error.is_empty());

    app.plugins_ui.repos_loading = true;
    app.plugins_apply_repositories(Err(IpcError::Protocol("repos boom".into())));
    assert!(!app.plugins_ui.repos_loading);
    assert!(app.plugins_ui.repos_error.contains("repos boom"));
    assert_eq!(app.plugins_ui.repositories.len(), 2);

    app.plugins_ui.catalog_loading = true;
    app.plugins_ui.catalog_refreshing = true;
    app.plugins_ui
        .catalog_versions
        .insert("stale.plugin".into(), "9.9.9".into());
    app.handle_done(
        OpTag::PluginCatalog {
            refresh: true,
            request: 0,
        },
        Ok(json!({
            "repositories": [
                repository_json("official", "https://example.com/official.json", "Official", true)
            ],
            "plugins": [
                catalog_plugin_json("linkpilot.alpha", true, true),
                catalog_plugin_json("linkpilot.gamma", false, false)
            ],
            "warnings": ["third repository offline"]
        })),
    );
    assert!(!app.plugins_ui.catalog_loading);
    assert!(!app.plugins_ui.catalog_refreshing);
    assert!(app.plugins_ui.catalog_loaded_once);
    assert!(app.plugins_ui.catalog_error.is_empty());
    assert_eq!(app.plugins_ui.repositories.len(), 1);
    assert_eq!(app.plugins_ui.catalog_plugins.len(), 2);
    assert_eq!(
        app.plugins_ui.catalog_warnings,
        vec!["third repository offline"]
    );
    assert_eq!(
        app.plugins_ui
            .catalog_versions
            .get("linkpilot.alpha")
            .map(String::as_str),
        Some("1.1.0")
    );
    assert_eq!(
        app.plugins_ui
            .catalog_versions
            .get("linkpilot.gamma")
            .map(String::as_str),
        Some("1.1.0")
    );
    assert!(!app.plugins_ui.catalog_versions.contains_key("stale.plugin"));

    app.plugins_ui.catalog_loading = true;
    app.plugins_apply_catalog(Err(IpcError::Protocol("catalog boom".into())));
    assert!(!app.plugins_ui.catalog_loading);
    assert!(app.plugins_ui.catalog_error.contains("catalog boom"));
    assert_eq!(app.plugins_ui.catalog_plugins.len(), 2);

    app.plugins_ui.repo_busy = true;
    app.plugins_ui.repo_url_draft = " https://example.com/new.json ".into();
    app.plugins_ui.repo_id_draft = "third".into();
    app.plugins_ui.repo_name_draft = "Third".into();
    app.handle_done(
        OpTag::PluginRepositoryAdd {
            url: "https://example.com/new.json".into(),
            id: "third".into(),
            name: "Third".into(),
        },
        Ok(json!([
            repository_json(
                "official",
                "https://example.com/official.json",
                "Official",
                true
            ),
            repository_json("third", "https://example.com/new.json", "Third", false)
        ])),
    );
    assert!(!app.plugins_ui.repo_busy);
    assert!(app.plugins_ui.repo_error.is_empty());
    assert!(app.plugins_ui.repo_url_draft.is_empty());
    assert!(app.plugins_ui.repo_id_draft.is_empty());
    assert!(app.plugins_ui.repo_name_draft.is_empty());
    assert_eq!(app.plugins_ui.repositories.len(), 2);

    app.plugins_ui.repo_busy = true;
    app.plugins_ui.repo_url_draft = "http://insecure.example.com/index.json".into();
    app.handle_done(
        OpTag::PluginRepositoryAdd {
            url: "http://insecure.example.com/index.json".into(),
            id: String::new(),
            name: String::new(),
        },
        Err(IpcError::Protocol("repository URL must use https".into())),
    );
    assert!(!app.plugins_ui.repo_busy);
    assert!(app.plugins_ui.repo_error.contains("must use https"));
    assert_eq!(
        app.plugins_ui.repo_url_draft,
        "http://insecure.example.com/index.json"
    );
    assert_eq!(app.plugins_ui.repositories.len(), 2);

    app.plugins_ui.repo_removing_id = "third".into();
    app.handle_done(
        OpTag::PluginRepositoryRemove { id: "third".into() },
        Ok(json!([repository_json(
            "official",
            "https://example.com/official.json",
            "Official",
            true
        )])),
    );
    assert!(app.plugins_ui.repo_removing_id.is_empty());
    assert!(app.plugins_ui.repo_error.is_empty());
    assert_eq!(app.plugins_ui.repositories.len(), 1);

    app.plugins_ui.repo_refreshing = true;
    app.handle_done(
        OpTag::PluginRefreshRepositories { id: None },
        Ok(json!({
            "repositories": [
                repository_json("official", "https://example.com/official.json", "Official", true)
            ],
            "warnings": ["offline, using cached catalog"]
        })),
    );
    assert!(!app.plugins_ui.repo_refreshing);
    assert_eq!(
        app.plugins_ui.repos_warnings,
        vec!["offline, using cached catalog"]
    );
    assert!(app.plugins_ui.repos_error.is_empty());

    app.plugins_ui.repo_install_busy_id = "linkpilot.gamma".into();
    app.handle_done(
        OpTag::PluginInstallFromRepository {
            id: "linkpilot.gamma".into(),
            version: Some("1.1.0".into()),
        },
        Ok(json!({
            "plugin": plugin_json("linkpilot.gamma", "Gamma", false, "disabled"),
            "repository_id": "official",
            "repository_name": "Official",
            "version": "1.1.0",
            "sha256": "aa",
            "key_id": "release",
            "upgraded": false,
            "previous_version": ""
        })),
    );
    assert!(app.plugins_ui.repo_install_busy_id.is_empty());
    assert!(app.plugins_ui.repo_install_error.is_empty());
    assert!(app
        .plugins_ui
        .plugins
        .iter()
        .any(|plugin| plugin.manifest.id == "linkpilot.gamma"));
    assert_eq!(app.plugins_ui.selected_id, "linkpilot.gamma");

    let mut upgraded = plugin_json("linkpilot.beta", "Beta", true, "running");
    upgraded["manifest"]["version"] = json!("1.1.0");
    app.plugins_ui.repo_install_busy_id = "linkpilot.beta".into();
    app.handle_done(
        OpTag::PluginUpgradeFromRepository {
            id: "linkpilot.beta".into(),
        },
        Ok(json!({
            "plugin": upgraded,
            "repository_id": "official",
            "repository_name": "Official",
            "version": "1.1.0",
            "sha256": "bb",
            "key_id": "release",
            "upgraded": true,
            "previous_version": "1.0.0"
        })),
    );
    assert!(app.plugins_ui.repo_install_busy_id.is_empty());
    assert!(app.plugins_ui.repo_install_error.is_empty());
    let beta = app
        .plugins_ui
        .plugins
        .iter()
        .find(|plugin| plugin.manifest.id == "linkpilot.beta")
        .expect("beta remains installed");
    assert_eq!(beta.manifest.version, "1.1.0");

    app.plugins_ui.updates_loading = true;
    app.handle_done(
        OpTag::PluginCheckUpdates,
        Ok(json!([
            {
                "plugin_id": "linkpilot.alpha",
                "name": "Alpha",
                "installed_version": "1.0.0",
                "latest_version": "1.1.0",
                "upgrade_version": "1.1.0",
                "repository_id": "official",
                "repository_name": "Official",
                "upgradeable": true,
                "reason": ""
            },
            {
                "plugin_id": "linkpilot.beta",
                "name": "Beta",
                "installed_version": "1.1.0",
                "latest_version": "1.1.0",
                "upgrade_version": "",
                "repository_id": "official",
                "repository_name": "Official",
                "upgradeable": false,
                "reason": "no_newer_version"
            }
        ])),
    );
    assert!(!app.plugins_ui.updates_loading);
    assert!(app.plugins_ui.updates_loaded_once);
    assert!(app.plugins_ui.updates_error.is_empty());
    assert_eq!(app.plugins_ui.updates.len(), 2);
    assert!(app.plugins_ui.updates[0].upgradeable);
    assert_eq!(app.plugins_ui.updates[1].reason, "no_newer_version");

    app.plugins_ui.updates_loading = true;
    app.plugins_ui.updates_error.clear();
    app.handle_done(
        OpTag::PluginCheckUpdates,
        Err(IpcError::Protocol("updates boom".into())),
    );
    assert!(!app.plugins_ui.updates_loading);
    assert!(app.plugins_ui.updates_error.contains("updates boom"));
    assert_eq!(app.plugins_ui.updates.len(), 2);
}

#[test]
fn plugin_uninstall_preview_and_restore_handlers_manage_dialog_state() {
    let mut app = loaded_app();

    app.plugins_ui.uninstall_preview_for_id = "linkpilot.alpha".into();
    app.plugins_ui.uninstall_preview_loading = true;
    app.handle_done(
        OpTag::PluginPreviewUninstall {
            id: "linkpilot.alpha".into(),
        },
        Ok(json!({
            "plugin_id": "linkpilot.alpha",
            "targets": [
                {
                    "target": "npmrc",
                    "display_path": "~/.npmrc",
                    "applied": true,
                    "status": "applied",
                    "backup_available": true,
                    "restorable": true,
                    "managed_block": true,
                    "reason": ""
                },
                {
                    "target": "gitconfig",
                    "display_path": "~/.gitconfig",
                    "applied": false,
                    "status": "missing",
                    "backup_available": false,
                    "restorable": false,
                    "managed_block": false,
                    "reason": "not applied"
                }
            ],
            "restorable": true
        })),
    );
    assert!(!app.plugins_ui.uninstall_preview_loading);
    assert!(app.plugins_ui.uninstall_preview_error.is_empty());
    let preview = app
        .plugins_ui
        .uninstall_preview
        .as_ref()
        .expect("preview stored");
    assert_eq!(preview.plugin_id, "linkpilot.alpha");
    assert!(preview.restorable);
    assert_eq!(preview.targets.len(), 2);
    assert!(preview.targets[0].restorable);
    assert!(preview.targets[0].managed_block);

    app.plugins_ui.uninstall_preview_for_id = "linkpilot.beta".into();
    app.plugins_ui.uninstall_preview_loading = true;
    app.handle_done(
        OpTag::PluginPreviewUninstall {
            id: "linkpilot.alpha".into(),
        },
        Ok(json!({"plugin_id": "linkpilot.alpha", "targets": [], "restorable": false})),
    );
    assert!(app.plugins_ui.uninstall_preview_loading);
    assert_eq!(app.plugins_ui.uninstall_preview_for_id, "linkpilot.beta");

    app.handle_done(
        OpTag::PluginPreviewUninstall {
            id: "linkpilot.beta".into(),
        },
        Err(IpcError::Protocol("preview boom".into())),
    );
    assert!(!app.plugins_ui.uninstall_preview_loading);
    assert!(app
        .plugins_ui
        .uninstall_preview_error
        .contains("preview boom"));
    assert!(app.plugins_ui.uninstall_preview.is_none());

    app.plugins_ui.uninstall_target = Some(("linkpilot.alpha".into(), "Alpha".into()));
    app.plugins_ui.busy_id = "linkpilot.alpha".into();
    app.plugins_ui.uninstall_restore_config = true;
    app.handle_done(
        OpTag::PluginUninstallRestore {
            id: "linkpilot.alpha".into(),
        },
        Ok(json!({
            "id": "linkpilot.alpha",
            "uninstalled": true,
            "restored_targets": [
                {
                    "target": "npmrc",
                    "display_path": "~/.npmrc",
                    "restored": true,
                    "restored_original": true,
                    "removed_file": false
                }
            ],
            "failed_targets": []
        })),
    );
    assert!(app.plugins_ui.busy_id.is_empty());
    assert!(app.plugins_ui.uninstall_target.is_none());
    assert!(!app.plugins_ui.uninstall_restore_config);
    assert!(app.plugins_ui.uninstall_error.is_empty());
    assert_eq!(app.plugins_ui.plugins.len(), 1);
    let result = app
        .plugins_ui
        .uninstall_result
        .as_ref()
        .expect("uninstall result stored");
    assert!(result.uninstalled);
    assert_eq!(result.restored_targets.len(), 1);
    assert!(result.restored_targets[0].restored_original);

    app.plugins_ui.uninstall_target = Some(("linkpilot.beta".into(), "Beta".into()));
    app.plugins_ui.busy_id = "linkpilot.beta".into();
    app.plugins_ui.uninstall_restore_config = true;
    app.handle_done(
        OpTag::PluginUninstallRestore {
            id: "linkpilot.beta".into(),
        },
        Ok(json!({
            "id": "linkpilot.beta",
            "uninstalled": false,
            "restored_targets": [],
            "failed_targets": [
                {
                    "target": "npmrc",
                    "display_path": "~/.npmrc",
                    "reason": "permission denied"
                }
            ]
        })),
    );
    assert!(app.plugins_ui.busy_id.is_empty());
    assert_eq!(
        app.plugins_ui.uninstall_target,
        Some(("linkpilot.beta".into(), "Beta".into()))
    );
    assert!(app.plugins_ui.uninstall_error.contains("permission denied"));
    assert_eq!(app.plugins_ui.plugins.len(), 1);
    let failed = app
        .plugins_ui
        .uninstall_result
        .as_ref()
        .expect("failed uninstall result stored");
    assert!(!failed.uninstalled);
    assert_eq!(failed.failed_targets.len(), 1);
    assert_eq!(failed.failed_targets[0].target, "npmrc");
}
