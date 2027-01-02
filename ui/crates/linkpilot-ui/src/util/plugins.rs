//! Pure plugin config-schema parsing/validation and routing-rule diff helpers.
//!
//! These helpers deliberately mirror the small JSON-Schema subset accepted by
//! `desktop/internal/plugins/schema.go` so the CPUI form validates locally with
//! the same rules as the headless backend without duplicating the network or
//! routing domain logic.

use std::collections::HashMap;

use linkpilot_ipc::{
    validate_plugin_config, PluginInfo, PluginRoutingRule, RoutingRule, PLUGIN_CONFIG_MAX_BYTES,
};
use serde_json::{Map, Value};

use super::tr;
use super::Lang;

/// One supported `config_schema` control kind.
#[derive(Clone, Debug, PartialEq)]
pub enum PluginConfigFieldKind {
    Boolean,
    String {
        options: Vec<String>,
        min_length: Option<usize>,
        max_length: Option<usize>,
    },
    Integer {
        minimum: Option<f64>,
        maximum: Option<f64>,
    },
    Number {
        minimum: Option<f64>,
        maximum: Option<f64>,
    },
    StringArray {
        item_min_length: Option<usize>,
        item_max_length: Option<usize>,
        min_items: Option<usize>,
        max_items: Option<usize>,
    },
}

/// One rendered plugin configuration field.
#[derive(Clone, Debug, PartialEq)]
pub struct PluginConfigField {
    pub key: String,
    pub title: String,
    pub description: String,
    pub required: bool,
    pub default: Option<Value>,
    pub kind: PluginConfigFieldKind,
}

/// Parsed subset of a plugin `config_schema` object.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PluginConfigSchema {
    pub fields: Vec<PluginConfigField>,
}

fn schema_usize(value: Option<&Value>) -> Option<usize> {
    value
        .and_then(Value::as_u64)
        .map(|number| number.min(usize::MAX as u64) as usize)
}

fn schema_f64(value: Option<&Value>) -> Option<f64> {
    value
        .and_then(Value::as_f64)
        .filter(|number| number.is_finite())
}

fn schema_strings(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(ToString::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// Parses the supported scalar/string-array fields from a plugin schema.
/// Unsupported schema kinds are skipped; their existing base config values are
/// preserved verbatim when the form is saved.
pub fn plugin_config_schema(schema: Option<&Value>) -> PluginConfigSchema {
    let mut parsed = PluginConfigSchema::default();
    let Some(root) = schema.and_then(Value::as_object) else {
        return parsed;
    };
    if root.get("type").and_then(Value::as_str) != Some("object") {
        return parsed;
    }
    let required = schema_strings(root.get("required"));
    let Some(properties) = root.get("properties").and_then(Value::as_object) else {
        return parsed;
    };
    for (key, property) in properties {
        let Some(property) = property.as_object() else {
            continue;
        };
        let kind = match property.get("type").and_then(Value::as_str) {
            Some("boolean") => PluginConfigFieldKind::Boolean,
            Some("string") => PluginConfigFieldKind::String {
                options: schema_strings(property.get("enum")),
                min_length: schema_usize(property.get("minLength")),
                max_length: schema_usize(property.get("maxLength")),
            },
            Some("integer") => PluginConfigFieldKind::Integer {
                minimum: schema_f64(property.get("minimum")),
                maximum: schema_f64(property.get("maximum")),
            },
            Some("number") => PluginConfigFieldKind::Number {
                minimum: schema_f64(property.get("minimum")),
                maximum: schema_f64(property.get("maximum")),
            },
            Some("array")
                if property
                    .get("items")
                    .and_then(Value::as_object)
                    .and_then(|items| items.get("type"))
                    .and_then(Value::as_str)
                    == Some("string") =>
            {
                let items = property.get("items").and_then(Value::as_object);
                PluginConfigFieldKind::StringArray {
                    item_min_length: schema_usize(items.and_then(|items| items.get("minLength"))),
                    item_max_length: schema_usize(items.and_then(|items| items.get("maxLength"))),
                    min_items: schema_usize(property.get("minItems")),
                    max_items: schema_usize(property.get("maxItems")),
                }
            }
            _ => continue,
        };
        let title = property
            .get("title")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|title| !title.is_empty())
            .unwrap_or(key)
            .to_string();
        let description = property
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        parsed.fields.push(PluginConfigField {
            key: key.clone(),
            title,
            description,
            required: required.iter().any(|item| item == key),
            default: property.get("default").cloned(),
            kind,
        });
    }
    parsed
}

fn value_to_draft(kind: &PluginConfigFieldKind, value: Option<&Value>) -> String {
    match kind {
        PluginConfigFieldKind::Boolean => {
            if value.and_then(Value::as_bool).unwrap_or(false) {
                "true".into()
            } else {
                "false".into()
            }
        }
        PluginConfigFieldKind::String { .. } => value
            .and_then(Value::as_str)
            .map(ToString::to_string)
            .unwrap_or_default(),
        PluginConfigFieldKind::Integer { .. } | PluginConfigFieldKind::Number { .. } => match value
        {
            Some(Value::Number(number)) => number.to_string(),
            Some(Value::String(text)) => text.clone(),
            _ => String::new(),
        },
        PluginConfigFieldKind::StringArray { .. } => value
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default(),
    }
}

/// Builds editable draft strings for every rendered field, preferring the
/// installed config and falling back to the schema default.
pub fn plugin_config_draft(
    schema: &PluginConfigSchema,
    config: &HashMap<String, Value>,
) -> HashMap<String, String> {
    let mut draft = HashMap::new();
    for field in &schema.fields {
        let value = config.get(&field.key).or(field.default.as_ref());
        draft.insert(field.key.clone(), value_to_draft(&field.kind, value));
    }
    draft
}

fn char_limit_error(
    lang: Lang,
    label: &str,
    value: &str,
    min: Option<usize>,
    max: Option<usize>,
) -> Option<String> {
    let length = value.chars().count();
    if let Some(max) = max {
        if length > max {
            return Some(if lang == Lang::Zh {
                format!("{label} 长度不能超过 {max} 个字符")
            } else {
                format!("{label} must be at most {max} characters")
            });
        }
    }
    if let Some(min) = min {
        if length < min {
            return Some(if lang == Lang::Zh {
                format!("{label} 长度不能少于 {min} 个字符")
            } else {
                format!("{label} must be at least {min} characters")
            });
        }
    }
    None
}

fn parse_number_text(lang: Lang, title: &str, text: &str, integer: bool) -> Result<f64, String> {
    let trimmed = text.trim();
    let parsed = trimmed
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite());
    let Some(parsed) = parsed else {
        return Err(if lang == Lang::Zh {
            format!("{title} 必须是{}", if integer { "整数" } else { "数字" })
        } else {
            format!(
                "{title} must be {}",
                if integer { "an integer" } else { "a number" }
            )
        });
    };
    if integer && parsed.trunc() != parsed {
        return Err(if lang == Lang::Zh {
            format!("{title} 必须是整数")
        } else {
            format!("{title} must be an integer")
        });
    }
    Ok(parsed)
}

fn required_error(lang: Lang, title: &str) -> String {
    if lang == Lang::Zh {
        format!("{title} 是必填项")
    } else {
        format!("{title} is required")
    }
}

/// Validates draft strings and serializes them into a JSON config object.
/// Existing keys not covered by the rendered schema subset are preserved.
pub fn plugin_config_from_draft(
    base: &HashMap<String, Value>,
    schema: &PluginConfigSchema,
    draft: &HashMap<String, String>,
    lang: Lang,
) -> Result<Value, String> {
    let mut map: Map<String, Value> = base
        .iter()
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    for field in &schema.fields {
        let text = draft.get(&field.key).map(String::as_str).unwrap_or("");
        match &field.kind {
            PluginConfigFieldKind::Boolean => {
                let value = matches!(text.trim(), "true" | "1");
                map.insert(field.key.clone(), Value::Bool(value));
            }
            PluginConfigFieldKind::String {
                options,
                min_length,
                max_length,
            } => {
                let value = text.trim();
                if value.is_empty() && !field.required {
                    map.remove(&field.key);
                    continue;
                }
                if let Some(error) =
                    char_limit_error(lang, &field.title, value, *min_length, *max_length)
                {
                    return Err(error);
                }
                if !options.is_empty() && !options.iter().any(|option| option == value) {
                    return Err(if lang == Lang::Zh {
                        format!("{} 的取值不在允许范围内", field.title)
                    } else {
                        format!("{} is not an allowed value", field.title)
                    });
                }
                map.insert(field.key.clone(), Value::String(value.to_string()));
            }
            PluginConfigFieldKind::Integer { minimum, maximum } => {
                let value = text.trim();
                if value.is_empty() {
                    if field.required {
                        return Err(required_error(lang, &field.title));
                    }
                    map.remove(&field.key);
                    continue;
                }
                let parsed = parse_number_text(lang, &field.title, value, true)?;
                if let Some(minimum) = minimum {
                    if parsed < *minimum {
                        return Err(if lang == Lang::Zh {
                            format!("{} 不能小于 {}", field.title, minimum)
                        } else {
                            format!("{} must be at least {}", field.title, minimum)
                        });
                    }
                }
                if let Some(maximum) = maximum {
                    if parsed > *maximum {
                        return Err(if lang == Lang::Zh {
                            format!("{} 不能大于 {}", field.title, maximum)
                        } else {
                            format!("{} must be at most {}", field.title, maximum)
                        });
                    }
                }
                let number = match value.parse::<i64>() {
                    Ok(integer) => Value::Number(integer.into()),
                    Err(_) => Value::Number(
                        serde_json::Number::from_f64(parsed)
                            .ok_or_else(|| required_error(lang, &field.title))?,
                    ),
                };
                map.insert(field.key.clone(), number);
            }
            PluginConfigFieldKind::Number { minimum, maximum } => {
                let value = text.trim();
                if value.is_empty() {
                    if field.required {
                        return Err(required_error(lang, &field.title));
                    }
                    map.remove(&field.key);
                    continue;
                }
                let parsed = parse_number_text(lang, &field.title, value, false)?;
                if let Some(minimum) = minimum {
                    if parsed < *minimum {
                        return Err(if lang == Lang::Zh {
                            format!("{} 不能小于 {}", field.title, minimum)
                        } else {
                            format!("{} must be at least {}", field.title, minimum)
                        });
                    }
                }
                if let Some(maximum) = maximum {
                    if parsed > *maximum {
                        return Err(if lang == Lang::Zh {
                            format!("{} 不能大于 {}", field.title, maximum)
                        } else {
                            format!("{} must be at most {}", field.title, maximum)
                        });
                    }
                }
                let number = Value::Number(
                    serde_json::Number::from_f64(parsed)
                        .ok_or_else(|| required_error(lang, &field.title))?,
                );
                map.insert(field.key.clone(), number);
            }
            PluginConfigFieldKind::StringArray {
                item_min_length,
                item_max_length,
                min_items,
                max_items,
            } => {
                let items: Vec<&str> = text
                    .lines()
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .collect();
                if items.is_empty() && !field.required {
                    map.remove(&field.key);
                    continue;
                }
                if let Some(min_items) = min_items {
                    if items.len() < *min_items {
                        return Err(if lang == Lang::Zh {
                            format!("{} 至少需要 {} 项", field.title, min_items)
                        } else {
                            format!("{} needs at least {} items", field.title, min_items)
                        });
                    }
                }
                if let Some(max_items) = max_items {
                    if items.len() > *max_items {
                        return Err(if lang == Lang::Zh {
                            format!("{} 最多允许 {} 项", field.title, max_items)
                        } else {
                            format!("{} allows at most {} items", field.title, max_items)
                        });
                    }
                }
                for item in &items {
                    if let Some(error) = char_limit_error(
                        lang,
                        &field.title,
                        item,
                        *item_min_length,
                        *item_max_length,
                    ) {
                        return Err(error);
                    }
                }
                map.insert(
                    field.key.clone(),
                    Value::Array(
                        items
                            .into_iter()
                            .map(|item| Value::String(item.to_string()))
                            .collect(),
                    ),
                );
            }
        }
    }
    let value = Value::Object(map);
    validate_plugin_config(&value).map_err(|error| {
        if error.contains("1 MiB") {
            if lang == Lang::Zh {
                format!("配置超过 {} 字节上限", PLUGIN_CONFIG_MAX_BYTES)
            } else {
                format!("config exceeds the {PLUGIN_CONFIG_MAX_BYTES}-byte limit")
            }
        } else {
            error
        }
    })?;
    Ok(value)
}

/// Whether the installed manifest declares the declarative `routing.rules` hook.
pub fn plugin_has_routing_rules(info: &PluginInfo) -> bool {
    info.manifest
        .capabilities
        .iter()
        .any(|capability| capability.name == "routing.rules")
}

/// Whether the installed manifest declares the `config.files` hook.
pub fn plugin_has_config_files(info: &PluginInfo) -> bool {
    info.manifest
        .capabilities
        .iter()
        .any(|capability| capability.name == "config.files")
}

/// Localized label for a `config.files` preview target status.
pub fn plugin_config_file_status_label(lang: Lang, status: &str) -> String {
    match status.trim() {
        "pending" => tr(lang, "待应用", "Pending").to_string(),
        "applied" => tr(lang, "已应用", "Applied").to_string(),
        "drifted" => tr(lang, "已被修改", "Modified").to_string(),
        other => other.to_string(),
    }
}

/// Tone for a `config.files` preview target status.
pub fn plugin_config_file_status_tone(status: &str) -> cpui::Tone {
    match status.trim() {
        "applied" => cpui::Tone::Success,
        "drifted" => cpui::Tone::Warning,
        _ => cpui::Tone::Neutral,
    }
}

/// Counts how a plugin's previewed rules would merge into the saved routing
/// rules. Existing rules win: same match and outbound is a duplicate, same
/// match with a different outbound is a conflict.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PluginRuleDiff {
    pub add: usize,
    pub duplicate: usize,
    pub conflict: usize,
}

fn normalized_rule_identity(match_type: &str, value: &str) -> (String, String) {
    (
        match_type.trim().to_ascii_lowercase(),
        value.trim().to_ascii_lowercase(),
    )
}

/// Computes add/duplicate/conflict counts for a preview against current rules.
pub fn plugin_rule_diff(
    plugin_rules: &[PluginRoutingRule],
    existing_rules: &[RoutingRule],
) -> PluginRuleDiff {
    let mut diff = PluginRuleDiff::default();
    for rule in plugin_rules {
        let identity = normalized_rule_identity(&rule.match_type, &rule.value);
        let existing = existing_rules
            .iter()
            .find(|saved| normalized_rule_identity(&saved.match_type, &saved.value) == identity);
        match existing {
            None => diff.add += 1,
            Some(saved) if saved.outbound == rule.outbound => diff.duplicate += 1,
            Some(_) => diff.conflict += 1,
        }
    }
    diff
}

/// Status tone classification for plugin rows.
pub fn plugin_status_tone(status: &str, enabled: bool, last_error: &str) -> cpui::Tone {
    let status = status.trim();
    if !last_error.trim().is_empty() || matches!(status, "crashed" | "failed" | "error") {
        cpui::Tone::Danger
    } else if !enabled || matches!(status, "disabled" | "stopped" | "idle") {
        cpui::Tone::Neutral
    } else if matches!(status, "starting" | "stopping" | "restarting" | "degraded") {
        cpui::Tone::Warning
    } else {
        cpui::Tone::Success
    }
}

/// Builds the comma-separated capability names for detail rows.
pub fn plugin_capabilities_label(lang: Lang, info: &PluginInfo) -> String {
    let names: Vec<&str> = info
        .manifest
        .capabilities
        .iter()
        .map(|capability| capability.name.as_str())
        .filter(|name| !name.is_empty())
        .collect();
    if names.is_empty() {
        tr(lang, "无", "None").to_string()
    } else {
        names.join(", ")
    }
}

/// Localized status label for a plugin row/detail header. A non-empty
/// `last_error` or a crashed/failed status always wins so failures stay
/// visible even when the plugin still reports enabled.
pub fn plugin_status_label(lang: Lang, info: &PluginInfo) -> String {
    if !info.last_error.trim().is_empty() {
        return tr(lang, "出错", "Error").to_string();
    }
    match info.status.trim() {
        "running" => tr(lang, "运行中", "Running").to_string(),
        "starting" => tr(lang, "启动中", "Starting").to_string(),
        "stopping" => tr(lang, "停止中", "Stopping").to_string(),
        "restarting" => tr(lang, "重启中", "Restarting").to_string(),
        "degraded" => tr(lang, "降级运行", "Degraded").to_string(),
        "crashed" => tr(lang, "已崩溃", "Crashed").to_string(),
        "failed" | "error" => tr(lang, "出错", "Error").to_string(),
        "idle" => tr(lang, "空闲", "Idle").to_string(),
        "disabled" | "stopped" => tr(lang, "已停用", "Disabled").to_string(),
        "" => {
            if info.enabled {
                tr(lang, "已启用", "Enabled").to_string()
            } else {
                tr(lang, "已停用", "Disabled").to_string()
            }
        }
        other => other.to_string(),
    }
}

/// Parses a plugin's stored config as an object for `base` preservation.
pub fn plugin_config_base(config: &HashMap<String, Value>) -> HashMap<String, Value> {
    config
        .iter()
        .filter(|(_, value)| !value.is_null())
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

/// Encodes a JSON value as text for tests/inspection.
#[cfg(test)]
pub fn plugin_config_json_text(config: &Value) -> String {
    serde_json::to_string(config).unwrap_or_else(|_| serde_json::json!({}).to_string())
}
