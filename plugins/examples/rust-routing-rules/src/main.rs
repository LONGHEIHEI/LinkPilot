//! Command rust-routing-rules is the Rust example plugin for LinkPilot.
//!
//! It implements the `routing.rules` hook and returns domain rules for common
//! developer package registries and CDNs: crates.io/rustup, npm/jsDelivr and
//! the Go module proxy. The plugin is read-only: it never mutates LinkPilot
//! routing state itself. The host validates every returned rule with its
//! canonical routing parser and only applies rules when the user explicitly
//! asks to preview/merge.

use linkpilot_plugin_sdk::{
    serve_or_exit, HookParams, HostClient, InitializeParams, JsonObject, JsonValue, Plugin,
    PluginError,
};
use std::collections::BTreeSet;

const HOOK_ROUTING_RULES: &str = "routing.rules";
const MAX_RULES: usize = 128;

const CRATES_DOMAINS: &[&str] = &[
    "crates.io",
    "docs.rs",
    "index.crates.io",
    "static.crates.io",
];
const NPM_DOMAINS: &[&str] = &[
    "cdn.jsdelivr.net",
    "esm.sh",
    "registry.npmjs.org",
    "registry.yarnpkg.com",
    "unpkg.com",
];
const GO_DOMAINS: &[&str] = &["proxy.golang.org", "sum.golang.org"];

struct RustRoutingRules;

impl Plugin for RustRoutingRules {
    fn initialize(&self, host: &HostClient, params: &InitializeParams) -> Result<(), PluginError> {
        if params.plugin.id.is_empty() {
            return Err(PluginError::new("缺少插件 ID"));
        }
        // Exercise the host reverse method. A log failure should not stop the
        // plugin from serving routing rules.
        let _ = host.log("info", "rust-routing-rules 已初始化");
        Ok(())
    }

    fn handle(
        &self,
        _host: &HostClient,
        hook: &str,
        params: &HookParams,
    ) -> Result<JsonValue, PluginError> {
        handle_request(hook, params)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Config {
    include_crates: bool,
    include_npm: bool,
    include_go: bool,
    extra_domains: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            include_crates: true,
            include_npm: true,
            include_go: true,
            extra_domains: Vec::new(),
        }
    }
}

impl Config {
    fn from_object(object: &JsonObject) -> Result<Self, PluginError> {
        let mut config = Self::default();
        config.include_crates = bool_field(object, "include_crates", true)?;
        config.include_npm = bool_field(object, "include_npm", true)?;
        config.include_go = bool_field(object, "include_go", true)?;
        match object.get("extra_domains") {
            None | Some(JsonValue::Null) => {}
            Some(JsonValue::Array(items)) => {
                for item in items {
                    let domain = item.as_str().ok_or_else(|| {
                        PluginError::new("配置项 extra_domains 的元素必须是字符串")
                    })?;
                    config.extra_domains.push(domain.to_string());
                }
            }
            Some(_) => {
                return Err(PluginError::new("配置项 extra_domains 必须是字符串数组"));
            }
        }
        Ok(config)
    }
}

fn bool_field(object: &JsonObject, key: &str, default: bool) -> Result<bool, PluginError> {
    match object.get(key) {
        None | Some(JsonValue::Null) => Ok(default),
        Some(JsonValue::Bool(value)) => Ok(*value),
        Some(_) => Err(PluginError::new(format!("配置项 {key} 必须是布尔值"))),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Rule {
    match_type: &'static str,
    value: String,
}

fn add_domain(domains: &mut BTreeSet<String>, input: &str) -> Result<(), PluginError> {
    let trimmed = input.trim().to_lowercase();
    let normalized = trimmed.strip_suffix('.').unwrap_or(&trimmed);
    if normalized.is_empty() {
        return Ok(());
    }
    if normalized
        .chars()
        .any(|ch| matches!(ch, ' ' | '/' | '\\' | ':' | '\0' | '?' | '#' | '@'))
    {
        return Err(PluginError::new(format!("附加域名格式无效：{normalized}")));
    }
    if domains.contains(normalized) {
        return Ok(());
    }
    if domains.len() >= MAX_RULES {
        return Err(PluginError::new("规则数量超过 128 条上限"));
    }
    domains.insert(normalized.to_string());
    Ok(())
}

fn build_rules(config: &Config) -> Result<Vec<Rule>, PluginError> {
    let mut domains = BTreeSet::new();
    if config.include_crates {
        for domain in CRATES_DOMAINS {
            add_domain(&mut domains, domain)?;
        }
    }
    if config.include_npm {
        for domain in NPM_DOMAINS {
            add_domain(&mut domains, domain)?;
        }
    }
    if config.include_go {
        for domain in GO_DOMAINS {
            add_domain(&mut domains, domain)?;
        }
    }
    for domain in &config.extra_domains {
        add_domain(&mut domains, domain)?;
    }
    Ok(domains
        .into_iter()
        .map(|value| Rule {
            match_type: "domain",
            value,
        })
        .collect())
}

fn rules_output(rules: Vec<Rule>) -> JsonValue {
    let items = rules
        .into_iter()
        .map(|rule| {
            JsonValue::object([
                ("match_type", JsonValue::from(rule.match_type)),
                ("value", JsonValue::from(rule.value)),
            ])
        })
        .collect();
    JsonValue::object([("rules", JsonValue::Array(items))])
}

fn handle_request(hook: &str, params: &HookParams) -> Result<JsonValue, PluginError> {
    if hook != HOOK_ROUTING_RULES {
        return Err(PluginError::new(format!("不支持的钩子：{hook}")));
    }
    let config = Config::from_object(&params.config)?;
    Ok(rules_output(build_rules(&config)?))
}

fn main() {
    serve_or_exit(RustRoutingRules);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params_for(entries: Vec<(&str, JsonValue)>) -> HookParams {
        let mut config = JsonObject::new();
        for (key, value) in entries {
            config.insert(key.to_string(), value);
        }
        HookParams {
            config,
            context: JsonValue::object([]),
        }
    }

    fn rule_values(output: &JsonValue) -> Vec<String> {
        output
            .get("rules")
            .and_then(JsonValue::as_array)
            .expect("rules array")
            .iter()
            .map(|rule| {
                assert_eq!(
                    rule.get("match_type").and_then(JsonValue::as_str),
                    Some("domain")
                );
                rule.get("value")
                    .and_then(JsonValue::as_str)
                    .expect("rule value")
                    .to_string()
            })
            .collect()
    }

    #[test]
    fn defaults_include_all_groups_sorted() {
        let output = handle_request("routing.rules", &HookParams::default()).unwrap();
        let values = rule_values(&output);
        assert_eq!(values.len(), 11);
        let mut sorted = values.clone();
        sorted.sort();
        assert_eq!(values, sorted);
        for expected in [
            "crates.io",
            "static.crates.io",
            "registry.npmjs.org",
            "cdn.jsdelivr.net",
            "proxy.golang.org",
        ] {
            assert!(values.iter().any(|value| value == expected), "{expected}");
        }
    }

    #[test]
    fn filters_groups_and_normalizes_extra_domains() {
        let params = params_for(vec![
            ("include_crates", JsonValue::from(false)),
            ("include_npm", JsonValue::from(false)),
            ("include_go", JsonValue::from(false)),
            (
                "extra_domains",
                JsonValue::Array(vec![
                    JsonValue::from(" Registry.Example.COM. "),
                    JsonValue::from("registry.example.com"),
                    JsonValue::from(""),
                ]),
            ),
        ]);
        let output = handle_request("routing.rules", &params).unwrap();
        assert_eq!(rule_values(&output), vec!["registry.example.com"]);
    }

    #[test]
    fn rejects_invalid_extra_domain() {
        let params = params_for(vec![(
            "extra_domains",
            JsonValue::Array(vec![JsonValue::from("https://bad.example/path")]),
        )]);
        let error = handle_request("routing.rules", &params).unwrap_err();
        assert!(error.message().contains("附加域名格式无效"));
    }

    #[test]
    fn rejects_too_many_extra_domains() {
        let extras: Vec<JsonValue> = (0..129)
            .map(|index| JsonValue::from(format!("host{index}.example")))
            .collect();
        let params = params_for(vec![("extra_domains", JsonValue::Array(extras))]);
        let error = handle_request("routing.rules", &params).unwrap_err();
        assert!(error.message().contains("128"));
    }

    #[test]
    fn rejects_unknown_hook_and_invalid_config_types() {
        let error = handle_request("routing.other", &HookParams::default()).unwrap_err();
        assert!(error.message().contains("不支持的钩子"));

        let params = params_for(vec![("include_crates", JsonValue::from("yes"))]);
        let error = handle_request("routing.rules", &params).unwrap_err();
        assert!(error.message().contains("include_crates"));

        let params = params_for(vec![("extra_domains", JsonValue::from("crates.io"))]);
        let error = handle_request("routing.rules", &params).unwrap_err();
        assert!(error.message().contains("extra_domains"));
    }
}
