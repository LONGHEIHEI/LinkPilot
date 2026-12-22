//! Routing draft/validation helpers and pure rule-set matching logic.

use std::collections::{HashMap, VecDeque};

use linkpilot_ipc::{Outbound, RoutingRule, RoutingSnapshot};
use serde_json::{json, Value};

use crate::models::*;
use crate::util::*;
use crate::DraftRoutingRule;

pub(crate) const PAGE_SIZE_CONNECTIONS: usize = 25;
pub(crate) const PAGE_SIZE_BLOCKED: usize = 20;
pub(crate) const ROUTING_BATCH_MAX_VALUES: usize = 2000;

pub(crate) const MATCH_ORDERS: [&str; 6] = [
    "process,domain,ip",
    "process,ip,domain",
    "domain,process,ip",
    "domain,ip,process",
    "ip,process,domain",
    "ip,domain,process",
];

pub(crate) const STRATEGIES: [(&str, &str, &str); 4] = [
    ("round-robin", "轮询", "Round robin"),
    ("weighted", "加权", "Weighted"),
    ("adaptive-throughput", "自适应吞吐", "Adaptive throughput"),
    ("latency-first", "延迟优先", "Latency first"),
];

#[allow(dead_code)]
pub(crate) const MATCH_TYPES: [(&str, &str, &str); 3] = [
    ("domain", "域名", "Domain"),
    ("ip", "IP / CIDR", "IP / CIDR"),
    ("process", "进程", "Process"),
];

/// Local pre-validation mirroring the backend rule validator: required value,
/// allowed match type, and no whitespace in values or outbound ids.
#[allow(dead_code)]
pub(crate) fn validate_routing_draft(
    match_type: &str,
    value: &str,
    outbound: &str,
) -> Result<(), String> {
    if !MATCH_TYPES.iter().any(|(id, _, _)| *id == match_type) {
        return Err(format!("unsupported match type: {match_type}"));
    }
    let value = value.trim();
    if value.is_empty() {
        return Err("rule value is required".into());
    }
    if value.chars().any(char::is_whitespace) {
        return Err("rule value must not contain whitespace".into());
    }
    if match_type == "ip" {
        let (address, prefix) = match value.split_once('/') {
            Some((address, prefix)) => (address, Some(prefix)),
            None => (value, None),
        };
        if address.is_empty() {
            return Err("IP address is empty".into());
        }
        if let Some(prefix) = prefix {
            let port_like = prefix
                .parse::<u8>()
                .map_err(|_| "CIDR prefix is invalid".to_string())?;
            let max = if address.contains(':') { 128 } else { 32 };
            if port_like > max {
                return Err(format!("CIDR prefix must be <= {max}"));
            }
        }
    }
    let outbound = outbound.trim();
    if outbound.is_empty() {
        return Err("outbound is required".into());
    }
    if outbound.chars().any(char::is_whitespace) {
        return Err("outbound must not contain whitespace".into());
    }
    Ok(())
}

pub(crate) fn ruleset_to_value(set: &RuleSet) -> Value {
    json!({
        "id": set.id,
        "name": set.name,
        "url": set.url,
        "outbound": set.outbound,
        "priority": set.priority,
        "disabled": set.disabled,
        "updated_at": set.updated_at,
        "etag": set.etag,
        "last_modified": set.last_modified,
        "content_sha256": set.content_sha256,
        "format": set.format,
        "entry_count": set.entry_count,
        "ignored_count": set.ignored_count,
        "last_error": set.last_error,
    })
}

// ---------------------------------------------------------------------------
// Pure routing helpers (mirroring the Wails Routing page logic)
// ---------------------------------------------------------------------------

pub(crate) fn routing_rule_identity(match_type: &str, value: &str) -> String {
    format!("{match_type}\u{0000}{}", value.to_lowercase())
}

pub(crate) fn normalize_match_order_str(order: &str) -> String {
    if MATCH_ORDERS.contains(&order) {
        order.to_string()
    } else {
        MATCH_ORDERS[0].to_string()
    }
}

pub(crate) fn normalize_match_order(order: &[String]) -> String {
    normalize_match_order_str(&order.join(","))
}

pub(crate) fn new_routing_draft_id() -> String {
    format!("rule-{}", crate::new_ui_id())
}

pub(crate) fn make_routing_drafts(rules: &[RoutingRule]) -> Vec<DraftRoutingRule> {
    rules
        .iter()
        .map(|rule| DraftRoutingRule {
            id: new_routing_draft_id(),
            rule: rule.clone(),
            validating: false,
            error: None,
            dirty: false,
        })
        .collect()
}

pub(crate) fn serialize_routing_rule(rule: &RoutingRule) -> RoutingRule {
    RoutingRule {
        match_type: rule.match_type.clone(),
        value: rule.value.clone(),
        outbound: rule.outbound.clone(),
        disabled: rule.disabled,
        priority: rule.priority,
    }
}

pub(crate) fn serialize_routing_rules(rules: &[DraftRoutingRule]) -> Vec<RoutingRule> {
    rules
        .iter()
        .map(|draft| serialize_routing_rule(&draft.rule))
        .collect()
}

/// Reconciles backend-saved rules with the submitted drafts, preserving the
/// submitted draft ids for matching identities and the saved order/content.
pub(crate) fn reconcile_routing_drafts(
    saved: &[RoutingRule],
    submitted: Vec<DraftRoutingRule>,
) -> Vec<DraftRoutingRule> {
    let mut available: HashMap<String, VecDeque<DraftRoutingRule>> = HashMap::new();
    for draft in submitted {
        let key = routing_rule_identity(&draft.rule.match_type, &draft.rule.value);
        available.entry(key).or_default().push_back(draft);
    }
    saved
        .iter()
        .map(|rule| {
            let key = routing_rule_identity(&rule.match_type, &rule.value);
            let id = available
                .get_mut(&key)
                .and_then(|queue| queue.pop_front())
                .map(|draft| draft.id)
                .unwrap_or_else(new_routing_draft_id);
            DraftRoutingRule {
                id,
                rule: rule.clone(),
                validating: false,
                error: None,
                dirty: false,
            }
        })
        .collect()
}

pub(crate) fn routing_apply_state(
    snapshot: &RoutingSnapshot,
    phase: &str,
    mode: &str,
) -> &'static str {
    if mode != "tun" {
        "inactive_mode"
    } else if phase != "running" && phase != "degraded" {
        "next_tun_start"
    } else if snapshot.restart_required {
        "restart_required"
    } else {
        "hot_reloaded"
    }
}

// Keep the lifetime explicit for callers that only compare the returned state.

pub(crate) fn parse_routing_batch_values(input: &str, match_type: &str) -> Vec<String> {
    let split: Vec<&str> = if match_type == "process" {
        input.split(['\r', '\n', '\t']).collect()
    } else {
        input
            .split(|c: char| c.is_whitespace() || matches!(c, ',' | '，' | ';' | '；'))
            .collect()
    };
    split
        .into_iter()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .collect()
}

/// Validation result rule patch merged into the draft like JS `{...item, ...result.rule}`:
/// only keys present in the raw JSON object override the current draft fields.
pub(crate) fn apply_routing_rule_patch(rule: &mut RoutingRule, patch: &Value) {
    let Some(map) = patch.as_object() else {
        return;
    };
    if let Some(value) = map.get("match_type").and_then(Value::as_str) {
        rule.match_type = value.to_string();
    }
    if let Some(value) = map.get("value").and_then(Value::as_str) {
        rule.value = value.to_string();
    }
    if let Some(value) = map.get("outbound").and_then(Value::as_str) {
        rule.outbound = value.to_string();
    }
    if let Some(value) = map.get("disabled").and_then(Value::as_bool) {
        rule.disabled = value;
    }
    if let Some(value) = map.get("priority").and_then(Value::as_i64) {
        rule.priority = value as i32;
    }
}

pub(crate) fn routing_priority_error(lang: Lang, priority: i32) -> Option<String> {
    if (0..=999).contains(&priority) {
        None
    } else {
        Some(
            tr(
                lang,
                "优先级必须是 0–999 的整数",
                "Priority must be an integer from 0 to 999",
            )
            .to_string(),
        )
    }
}

pub(crate) fn routing_tab_label(lang: Lang, match_type: &str) -> &'static str {
    match match_type {
        "process" => tr(lang, "进程规则", "Process Rules"),
        "domain" => tr(lang, "域名规则", "Domain Rules"),
        "ip" => tr(lang, "IP 规则", "IP Rules"),
        _ => "",
    }
}

pub(crate) fn routing_placeholder(lang: Lang, match_type: &str) -> &'static str {
    match match_type {
        "process" => tr(lang, "例如 cs2.exe", "e.g. cs2.exe"),
        "domain" => tr(
            lang,
            "例如 example.com（包含子域名）",
            "e.g. example.com (includes subdomains)",
        ),
        "ip" => tr(
            lang,
            "例如 203.0.113.8 或 203.0.113.0/24",
            "e.g. 203.0.113.8 or 203.0.113.0/24",
        ),
        _ => "",
    }
}

pub(crate) fn routing_short_type_label(lang: Lang, match_type: &str) -> &'static str {
    match match_type {
        "process" => tr(lang, "进程", "Process"),
        "domain" => tr(lang, "域名", "Domain"),
        "ip" => "IP",
        _ => "",
    }
}

pub(crate) fn routing_outbound_label(lang: Lang, id: &str, outbounds: &[Outbound]) -> String {
    match id {
        "aggregation" => return tr(lang, "多卡聚合叠加", "Multi-NIC Aggregation").to_string(),
        "direct" => return tr(lang, "直连", "Direct").to_string(),
        "reject" => return tr(lang, "拒绝连接", "Reject connection").to_string(),
        _ => {}
    }
    if let Some(outbound) = outbounds.iter().find(|outbound| outbound.id == id) {
        return outbound.label.clone();
    }
    id.strip_prefix("nic_").unwrap_or(id).to_string()
}

/// Outbound names used by the Connections quick-rule dialog.
pub(crate) fn quick_outbound_label(lang: Lang, id: &str, outbounds: &[Outbound]) -> String {
    match id {
        "aggregation" => return tr(lang, "多网卡聚合", "Aggregated").to_string(),
        "direct" => return tr(lang, "直连 / 绕过", "Direct / bypass").to_string(),
        _ => {}
    }
    if let Some(outbound) = outbounds.iter().find(|outbound| outbound.id == id) {
        return outbound.label.clone();
    }
    id.strip_prefix("nic_").unwrap_or(id).to_string()
}

pub(crate) fn routing_order_display(lang: Lang, order: &str) -> String {
    order
        .split(',')
        .map(|kind| match kind {
            "ip" => "IP".to_string(),
            "domain" => tr(lang, "域名", "Domain").to_string(),
            "process" => tr(lang, "进程", "Process").to_string(),
            other => other.to_string(),
        })
        .collect::<Vec<_>>()
        .join(" → ")
}

/// Merges accepted batch preview items into the current draft rules.
pub(crate) fn routing_batch_merge(
    previous: &[DraftRoutingRule],
    preview: &RoutingBatchPreview,
    replace_conflicts: bool,
) -> Vec<DraftRoutingRule> {
    let accepted: Vec<&RoutingBatchItem> = preview
        .items
        .iter()
        .filter(|item| item.status == "add" || (replace_conflicts && item.status == "conflict"))
        .collect();
    let replacement_keys: std::collections::HashSet<String> = accepted
        .iter()
        .filter(|item| item.status == "conflict")
        .filter_map(|item| item.rule.as_ref())
        .map(|rule| routing_rule_identity(&rule.match_type, &rule.value))
        .collect();
    let mut previous_by_identity: HashMap<String, &DraftRoutingRule> = HashMap::new();
    for rule in previous {
        previous_by_identity.insert(
            routing_rule_identity(&rule.rule.match_type, &rule.rule.value),
            rule,
        );
    }
    let mut next: Vec<DraftRoutingRule> = previous
        .iter()
        .filter(|rule| {
            !replacement_keys.contains(&routing_rule_identity(
                &rule.rule.match_type,
                &rule.rule.value,
            ))
        })
        .cloned()
        .collect();
    for item in accepted {
        let Some(rule) = item.rule.as_ref() else {
            continue;
        };
        let key = routing_rule_identity(&rule.match_type, &rule.value);
        if let Some(existing) = previous_by_identity.get(&key) {
            next.push(DraftRoutingRule {
                id: existing.id.clone(),
                rule: RoutingRule {
                    disabled: existing.rule.disabled,
                    priority: existing.rule.priority,
                    match_type: rule.match_type.clone(),
                    value: rule.value.clone(),
                    outbound: rule.outbound.clone(),
                },
                validating: false,
                error: None,
                dirty: true,
            });
        } else {
            next.push(DraftRoutingRule {
                id: new_routing_draft_id(),
                rule: rule.clone(),
                validating: false,
                error: None,
                dirty: true,
            });
        }
    }
    next
}
