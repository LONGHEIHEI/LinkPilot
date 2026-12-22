//! Page renderers: Overview, Connections, Blocked Domains, Routing, Rule Sets.
//!
//! Every page renders from state loaded over the Phase 1 backend and submits
//! mutations through `UiApp::start_op`, keeping input handling and writes in
//! the same places so the real vertical slice is exercised end to end.

use std::cmp::Ordering;
use std::collections::{HashMap, VecDeque};

use cpui::{IconName, TableColumn, Tone, Ui};
use linkpilot_ipc::{BlockedDomainEntry, EngineSnapshot, Outbound, RoutingRule, RoutingSnapshot};
use serde_json::{json, Value};

use crate::design::{
    action_row, danger_button_theme, disabled_button_theme, empty_state, group_surface,
    group_surface_with, info_tip, meta_pair, notice_with_detail, overview_adapter_slider_width,
    overview_columns, overview_side_columns, overview_stat_columns, page_header_with, stat_tile,
    status_text, tag, tone_color, OVERVIEW_COLUMN_GAP, OVERVIEW_HERO_GAP, OVERVIEW_HERO_PADDING,
    OVERVIEW_SPEED_VALUE_SIZE,
};
pub(crate) use crate::design::{alert_error, field_label, loading_row};
use crate::models::*;
use crate::util::*;
use crate::{
    ConnectionSort, ConnectionSortKey, DraftRoutingRule, EngineBusy, LoadKind, OpTag, UiApp,
};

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

// ---------------------------------------------------------------------------
// Pure connections helpers (mirroring Wails connectionView/Groups/Sort)
// ---------------------------------------------------------------------------

fn natural_compare(left: &str, right: &str) -> Ordering {
    let left = left.to_lowercase();
    let right = right.to_lowercase();
    let mut a = left.chars().peekable();
    let mut b = right.chars().peekable();
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(ca), Some(cb)) => {
                if ca.is_ascii_digit() && cb.is_ascii_digit() {
                    let mut na = String::new();
                    while let Some(c) = a.peek().copied().filter(|c| c.is_ascii_digit()) {
                        na.push(c);
                        a.next();
                    }
                    let mut nb = String::new();
                    while let Some(c) = b.peek().copied().filter(|c| c.is_ascii_digit()) {
                        nb.push(c);
                        b.next();
                    }
                    let ta = na.trim_start_matches('0');
                    let tb = nb.trim_start_matches('0');
                    let ord = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
                    if ord != Ordering::Equal {
                        return ord;
                    }
                } else {
                    a.next();
                    b.next();
                    let ord = ca.cmp(&cb);
                    if ord != Ordering::Equal {
                        return ord;
                    }
                }
            }
        }
    }
}

fn connection_process_key(connection: &ConnectionView) -> String {
    [
        connection.process.as_str(),
        connection.domain.as_str(),
        connection.remote_ip.as_str(),
        connection.target.as_str(),
    ]
    .into_iter()
    .find(|value| !value.is_empty())
    .unwrap_or("")
    .to_string()
}

fn connection_destination_key(connection: &ConnectionView) -> String {
    [
        connection.domain.as_str(),
        connection.remote_ip.as_str(),
        connection.target.as_str(),
    ]
    .into_iter()
    .find(|value| !value.is_empty())
    .unwrap_or("")
    .to_string()
}

fn connection_policy_key(connection: &ConnectionView) -> String {
    [
        connection.outbound.as_str(),
        connection.outbound_detail.as_str(),
        connection.adapter.as_str(),
    ]
    .into_iter()
    .filter(|value| !value.is_empty())
    .collect::<Vec<_>>()
    .join(" ")
}

fn connection_traffic_key(connection: &ConnectionView) -> i64 {
    connection.bytes_up.saturating_add(connection.bytes_down)
}

fn connection_duration_key(connection: &ConnectionView) -> i64 {
    match parse_rfc3339_seconds(&connection.started_at) {
        Some(seconds) => -seconds,
        None => i64::MAX,
    }
}

fn compare_connections(
    left: &ConnectionView,
    right: &ConnectionView,
    sort: ConnectionSort,
) -> Ordering {
    let ordering = match sort.key {
        ConnectionSortKey::Process => natural_compare(
            &connection_process_key(left),
            &connection_process_key(right),
        ),
        ConnectionSortKey::Destination => natural_compare(
            &connection_destination_key(left),
            &connection_destination_key(right),
        ),
        ConnectionSortKey::Policy => {
            natural_compare(&connection_policy_key(left), &connection_policy_key(right))
        }
        ConnectionSortKey::Traffic => {
            connection_traffic_key(left).cmp(&connection_traffic_key(right))
        }
        ConnectionSortKey::Duration => {
            connection_duration_key(left).cmp(&connection_duration_key(right))
        }
    };
    if sort.ascending {
        ordering
    } else {
        ordering.reverse()
    }
}

pub(crate) fn sort_connections(
    connections: &[ConnectionView],
    sort: ConnectionSort,
) -> Vec<ConnectionView> {
    let mut out = connections.to_vec();
    out.sort_by(|left, right| compare_connections(left, right, sort));
    out
}

pub(crate) fn select_connections(
    connections: &[ConnectionView],
    query: &str,
    outbound_filter: &str,
    adapter_filter: &str,
    sort: ConnectionSort,
) -> Vec<ConnectionView> {
    let needle = query.trim().to_lowercase();
    let adapter = adapter_filter.trim();
    let filtered: Vec<ConnectionView> = connections
        .iter()
        .filter(|connection| outbound_filter == "all" || connection.outbound == outbound_filter)
        .filter(|connection| adapter.is_empty() || connection.adapter == adapter)
        .filter(|connection| {
            if needle.is_empty() {
                return true;
            }
            [
                connection.process.as_str(),
                connection.domain.as_str(),
                connection.remote_ip.as_str(),
                connection.remote_port.as_str(),
                connection.target.as_str(),
                connection.adapter.as_str(),
                connection.outbound.as_str(),
                connection.outbound_detail.as_str(),
                connection.protocol.as_str(),
            ]
            .iter()
            .any(|value| value.to_lowercase().contains(&needle))
        })
        .cloned()
        .collect();
    sort_connections(&filtered, sort)
}

#[derive(Clone, Debug)]
pub(crate) struct ProcessConnectionGroup {
    pub key: String,
    pub summary: ConnectionView,
    pub connections: Vec<ConnectionView>,
}

pub(crate) fn group_connections_by_process(
    connections: &[ConnectionView],
    sort: ConnectionSort,
) -> Vec<ProcessConnectionGroup> {
    let mut order: Vec<String> = Vec::new();
    let mut groups: HashMap<String, ProcessConnectionGroup> = HashMap::new();
    for connection in connections {
        let process = connection.process.trim();
        let key = if process.is_empty() {
            format!("connection:{}", connection.id)
        } else {
            format!("process:{}", process.to_lowercase())
        };
        if let Some(group) = groups.get_mut(&key) {
            group.connections.push(connection.clone());
            group.summary.bytes_up = group.summary.bytes_up.saturating_add(connection.bytes_up);
            group.summary.bytes_down = group
                .summary
                .bytes_down
                .saturating_add(connection.bytes_down);
            if let (Some(current), Some(candidate)) = (
                parse_rfc3339_seconds(&group.summary.started_at),
                parse_rfc3339_seconds(&connection.started_at),
            ) {
                if candidate < current {
                    group.summary.started_at = connection.started_at.clone();
                }
            }
        } else {
            let mut summary = connection.clone();
            summary.process = process.to_string();
            order.push(key.clone());
            groups.insert(
                key.clone(),
                ProcessConnectionGroup {
                    key,
                    summary,
                    connections: vec![connection.clone()],
                },
            );
        }
    }
    let mut out: Vec<ProcessConnectionGroup> = order
        .into_iter()
        .filter_map(|key| groups.remove(&key))
        .collect();
    out.sort_by(|left, right| compare_connections(&left.summary, &right.summary, sort));
    out
}

#[derive(Clone, Debug)]
pub(crate) struct AdapterConnectionGroup {
    pub adapter: String,
    pub download_bps: f64,
    pub upload_bps: f64,
    pub connections: Vec<ConnectionView>,
}

pub(crate) fn group_connections_by_adapter(
    connections: &[ConnectionView],
    adapters: &[(String, f64, f64)],
) -> Vec<AdapterConnectionGroup> {
    let throughput: HashMap<&str, (f64, f64)> = adapters
        .iter()
        .map(|(name, download, upload)| (name.as_str(), (*download, *upload)))
        .collect();
    let mut order: Vec<String> = Vec::new();
    let mut groups: HashMap<String, AdapterConnectionGroup> = HashMap::new();
    for connection in connections {
        let adapter = connection.adapter.trim().to_string();
        if let Some(group) = groups.get_mut(&adapter) {
            group.connections.push(connection.clone());
        } else {
            let (download_bps, upload_bps) = throughput
                .get(adapter.as_str())
                .copied()
                .unwrap_or((0.0, 0.0));
            order.push(adapter.clone());
            groups.insert(
                adapter.clone(),
                AdapterConnectionGroup {
                    adapter,
                    download_bps,
                    upload_bps,
                    connections: vec![connection.clone()],
                },
            );
        }
    }
    let mut out: Vec<AdapterConnectionGroup> = order
        .into_iter()
        .filter_map(|key| groups.remove(&key))
        .collect();
    out.sort_by(|left, right| {
        let left_total = left.download_bps + left.upload_bps;
        let right_total = right.download_bps + right.upload_bps;
        right_total
            .partial_cmp(&left_total)
            .unwrap_or(Ordering::Equal)
    });
    out
}

pub(crate) fn connection_policy_label(connection: &ConnectionView, lang: Lang) -> String {
    if connection.outbound == "direct" {
        return tr(lang, "直连", "Direct").to_string();
    }
    if connection.outbound == "adapter" {
        let detail = if !connection.outbound_detail.is_empty() {
            connection.outbound_detail.as_str()
        } else if !connection.adapter.is_empty() {
            connection.adapter.as_str()
        } else {
            "—"
        };
        return tr(lang, "单网卡分流 · {detail}", "Single-NIC route · {detail}")
            .replace("{detail}", detail);
    }
    tr(lang, "多网卡聚合", "Aggregated").to_string()
}

pub(crate) fn connection_identity_raw(connection: &ConnectionView) -> String {
    [
        connection.process.as_str(),
        connection.domain.as_str(),
        connection.remote_ip.as_str(),
        connection.target.as_str(),
    ]
    .into_iter()
    .find(|value| !value.is_empty())
    .unwrap_or("")
    .to_string()
}

pub(crate) fn connection_identity_source(connection: &ConnectionView, lang: Lang) -> String {
    if !connection.process.is_empty() {
        let client = if connection.client.is_empty() {
            "—"
        } else {
            connection.client.as_str()
        };
        return format!("{} · {}", connection.protocol.to_uppercase(), client);
    }
    if !connection.domain.is_empty() {
        return tr(lang, "按目标域名显示", "Shown by destination domain").to_string();
    }
    if !connection.remote_ip.is_empty() || !connection.target.is_empty() {
        return tr(lang, "按远端 IP 显示", "Shown by remote IP").to_string();
    }
    tr(lang, "未识别连接", "Unidentified connection").to_string()
}

pub(crate) fn connection_destination_primary(connection: &ConnectionView) -> String {
    [
        connection.domain.as_str(),
        connection.remote_ip.as_str(),
        connection.target.as_str(),
    ]
    .into_iter()
    .find(|value| !value.is_empty())
    .unwrap_or("—")
    .to_string()
}

pub(crate) fn connection_destination_secondary(connection: &ConnectionView) -> String {
    if !connection.remote_ip.is_empty() && !connection.domain.is_empty() {
        format!("{}:{}", connection.remote_ip, connection.remote_port)
    } else if !connection.target.is_empty() {
        connection.target.clone()
    } else {
        "—".to_string()
    }
}

pub(crate) fn connection_rule_candidates(
    connection: &ConnectionView,
) -> Vec<(&'static str, String)> {
    [
        ("process", connection.process.trim()),
        ("domain", connection.domain.trim()),
        ("ip", connection.remote_ip.trim()),
    ]
    .into_iter()
    .filter(|(_, value)| !value.is_empty())
    .map(|(kind, value)| (kind, value.to_string()))
    .collect()
}

pub(crate) fn preferred_connection_rule_outbound(
    connection: &ConnectionView,
    outbounds: &[Outbound],
) -> String {
    if outbounds
        .iter()
        .any(|outbound| outbound.id == connection.outbound)
    {
        return connection.outbound.clone();
    }
    if connection.outbound == "adapter" {
        let adapter_names: Vec<String> =
            [connection.outbound_detail.trim(), connection.adapter.trim()]
                .into_iter()
                .filter(|value| !value.is_empty())
                .map(str::to_lowercase)
                .collect();
        if let Some(found) = outbounds.iter().find(|outbound| {
            let label = outbound.label.trim().to_lowercase();
            let id = outbound
                .id
                .strip_prefix("nic_")
                .unwrap_or(&outbound.id)
                .trim()
                .to_lowercase();
            adapter_names
                .iter()
                .any(|name| name == &label || name == &id)
        }) {
            return found.id.clone();
        }
    }
    if outbounds
        .iter()
        .any(|outbound| outbound.id == "aggregation")
    {
        return "aggregation".to_string();
    }
    outbounds
        .first()
        .map(|outbound| outbound.id.clone())
        .unwrap_or_default()
}

pub(crate) fn connection_has_view_filter(
    query: &str,
    outbound_filter: &str,
    grouped_by_adapter: bool,
) -> bool {
    !query.trim().is_empty() || outbound_filter != "all" || grouped_by_adapter
}

// ---------------------------------------------------------------------------
// Pure rule-set helpers
// ---------------------------------------------------------------------------

pub(crate) fn ruleset_kind_label(lang: Lang, kind: &str) -> String {
    match kind {
        "domain" => tr(lang, "完整域名", "Domain").to_string(),
        "domain_suffix" => tr(lang, "域名后缀", "Domain suffix").to_string(),
        "domain_keyword" => tr(lang, "域名关键词", "Domain keyword").to_string(),
        "domain_regex" => tr(lang, "域名正则", "Domain regex").to_string(),
        "ip_cidr" => "IP / CIDR".to_string(),
        other => other.to_string(),
    }
}

pub(crate) fn ruleset_outbound_label(lang: Lang, id: &str, outbounds: &[Outbound]) -> String {
    routing_outbound_label(lang, id, outbounds)
}

pub(crate) fn ruleset_priority_valid(text: &str) -> bool {
    if text.is_empty() || !text.chars().all(|c| c.is_ascii_digit()) {
        return false;
    }
    text.parse::<u32>()
        .map(|value| value <= 999)
        .unwrap_or(false)
}

pub(crate) fn format_ruleset_time(seconds: i64, lang: Lang) -> String {
    if seconds == 0 {
        String::new()
    } else {
        format_local_datetime(seconds, lang)
    }
}

/// Picks the raw Overview engine phase from the snapshot, falling back to the
/// tray snapshot only when the engine phase is genuinely missing. Empty values
/// are treated as missing so stale blank fields never mask a usable fallback.
pub(crate) fn overview_engine_raw_phase<'a>(
    engine_phase: Option<&'a str>,
    tray_phase: Option<&'a str>,
) -> &'a str {
    engine_phase
        .map(str::trim)
        .filter(|phase| !phase.is_empty())
        .or_else(|| tray_phase.map(str::trim).filter(|phase| !phase.is_empty()))
        .unwrap_or("")
}

/// Maps an Overview engine phase to its display tone and label. Internal or
/// missing phases become a localized unavailable state instead of exposing the
/// raw backend token; genuine phases keep their existing wording and tones.
pub(crate) fn overview_engine_phase_display(lang: Lang, phase: &str) -> (Tone, String) {
    match phase.trim() {
        "" | "unknown" => (Tone::Warning, tr(lang, "不可用", "Unavailable").to_string()),
        "running" => (Tone::Success, "running".to_string()),
        "starting" | "stopping" => (Tone::Warning, phase.trim().to_string()),
        other => (Tone::Neutral, other.to_string()),
    }
}

/// Formatted live throughput readout for the Overview Engine card.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OverviewSpeedDisplay {
    pub available: bool,
    pub download: String,
    pub upload: String,
    pub status: String,
}

/// Builds the Overview Download/Upload readout. A missing engine snapshot is
/// rendered as an explicit localized unavailable state with em-dash values so
/// safe preview never shows fake zero throughput as if it were live data.
pub(crate) fn overview_speed_display(
    lang: Lang,
    engine: Option<&EngineSnapshot>,
) -> OverviewSpeedDisplay {
    match engine {
        Some(engine) => OverviewSpeedDisplay {
            available: true,
            download: format_bps(engine.download_bps),
            upload: format_bps(engine.upload_bps),
            status: tr(lang, "实时速率", "Live speed").to_string(),
        },
        None => OverviewSpeedDisplay {
            available: false,
            download: "—".to_string(),
            upload: "—".to_string(),
            status: tr(lang, "实时速率不可用", "Live speed unavailable").to_string(),
        },
    }
}

fn overview_speed_metric(
    ui: &mut Ui<'_>,
    icon: IconName,
    label: &str,
    value: &str,
    available: bool,
    tone: Tone,
) {
    let t = ui.theme();
    ui.column().gap(2).children(|ui| {
        ui.row().items_center().gap(6).children(|ui| {
            ui.icon(icon).size(15).text_color(tone_color(&t, tone));
            ui.text(label.to_string()).text_sm().font_medium().muted();
        });
        ui.text(value.to_string())
            .text_size(OVERVIEW_SPEED_VALUE_SIZE)
            .font_semibold()
            .tabular_nums(true)
            .text_color(if available {
                t.foreground
            } else {
                t.muted_foreground
            });
    });
}

fn overview_speed_strip(ui: &mut Ui<'_>, lang: Lang, speed: &OverviewSpeedDisplay) {
    let tone = if speed.available {
        Tone::Accent
    } else {
        Tone::Neutral
    };
    ui.row()
        .w_fill()
        .items_end()
        .justify_between()
        .gap(20)
        .flex_wrap()
        .children(|ui| {
            ui.row().items_end().gap(28).flex_wrap().children(|ui| {
                overview_speed_metric(
                    ui,
                    IconName::ArrowDown,
                    tr(lang, "下载", "Download"),
                    &speed.download,
                    speed.available,
                    tone,
                );
                overview_speed_metric(
                    ui,
                    IconName::ArrowUp,
                    tr(lang, "上传", "Upload"),
                    &speed.upload,
                    speed.available,
                    tone,
                );
            });
            status_text(
                ui,
                if speed.available {
                    Tone::Success
                } else {
                    Tone::Warning
                },
                &speed.status,
            );
        });
}

impl UiApp {
    pub(crate) fn render_page(&mut self, ui: &mut Ui<'_>) {
        match self.page {
            Page::Overview => self.page_overview(ui),
            Page::Connections => self.page_connections(ui),
            Page::Blocked => self.page_blocked(ui),
            Page::Routing => self.page_routing(ui),
            Page::RuleSets => self.page_rulesets(ui),
            Page::Dns => self.page_dns(ui),
            Page::Diagnostics => self.page_diagnostics(ui),
            Page::Health => self.page_health(ui),
            Page::Mtu => self.page_mtu(ui),
            Page::Mcp => self.page_mcp(ui),
            Page::Settings => self.page_settings(ui),
            Page::Appearance => self.page_appearance(ui),
            Page::About => self.page_about(ui),
        }
    }

    fn page_overview(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let page = self.page;
        page_header_with(
            ui,
            lang,
            page,
            tr(
                lang,
                "引擎状态、调度与连接概览",
                "Engine status, scheduling and connections",
            ),
            |ui| {
                if ui
                    .button(tr(lang, "刷新", "Refresh"))
                    .ghost()
                    .icon(IconName::Refresh)
                    .clicked()
                {
                    self.start_load(LoadKind::Engine);
                    self.start_load(LoadKind::Tray);
                    self.start_load(LoadKind::Adapters);
                }
            },
        );
        let phase = overview_engine_raw_phase(
            self.engine.as_ref().map(|engine| engine.phase.as_str()),
            self.tray_status.as_ref().map(|tray| tray.phase.as_str()),
        )
        .to_string();
        let (phase_tone, phase_label) = overview_engine_phase_display(lang, &phase);
        let mode = self
            .engine
            .as_ref()
            .map(|engine| engine.mode.clone())
            .or_else(|| {
                self.settings
                    .as_ref()
                    .map(|snapshot| snapshot.settings.mode.clone())
            })
            .unwrap_or_else(|| "tun".into());
        let strategy = self
            .engine
            .as_ref()
            .and_then(|engine| engine.strategy.clone())
            .or_else(|| {
                self.settings
                    .as_ref()
                    .and_then(|snapshot| snapshot.settings.strategy.clone())
            })
            .unwrap_or_else(|| "round-robin".into());
        let speed = overview_speed_display(lang, self.engine.as_ref());

        // Hero surface: engine summary, actions, live speed and quick metrics.
        group_surface_with(
            ui,
            |style| style.p(OVERVIEW_HERO_PADDING).gap(OVERVIEW_HERO_GAP),
            |ui| {
                ui.row()
                    .w_fill()
                    .items_center()
                    .justify_between()
                    .gap(12)
                    .flex_wrap()
                    .children(|ui| {
                        ui.column().gap(4).children(|ui| {
                            ui.row().items_center().gap(8).flex_wrap().children(|ui| {
                                ui.heading(tr(lang, "引擎", "Engine"));
                                status_text(ui, phase_tone, &phase_label);
                            });
                            if let Some(engine) = &self.engine {
                                ui.row().gap(10).items_center().flex_wrap().children(|ui| {
                                    status_text(
                                        ui,
                                        if engine.core_connected {
                                            Tone::Success
                                        } else {
                                            Tone::Neutral
                                        },
                                        if engine.core_connected {
                                            "core ok"
                                        } else {
                                            "core offline"
                                        },
                                    );
                                    if engine.core_elevated {
                                        let t = ui.theme();
                                        ui.text(tr(lang, "管理员", "elevated"))
                                            .text_sm()
                                            .font_medium()
                                            .text_color(t.accent);
                                    }
                                    if let Some(version) = &engine.core_version {
                                        ui.text(version.clone()).text_sm().mono().muted();
                                    }
                                });
                            }
                        });
                        let engine_busy = self.engine_busy;
                        let busy = engine_busy.is_some();
                        let restart_available =
                            matches!(phase.as_str(), "running" | "degraded") && !busy;
                        let mut start_mode = if mode == "proxy" {
                            "proxy".to_string()
                        } else {
                            "tun".to_string()
                        };
                        ui.row().gap(8).items_center().flex_wrap().children(|ui| {
                            ui.row().items_center().gap(8).children(|ui| {
                                field_label(ui, tr(lang, "启动模式", "Start mode"));
                                let options = [
                                    (
                                        "tun".to_string(),
                                        tr(lang, "TUN 模式", "TUN mode").to_string(),
                                    ),
                                    (
                                        "proxy".to_string(),
                                        tr(lang, "系统代理模式", "Proxy mode").to_string(),
                                    ),
                                ];
                                let _ = ui.select(&mut start_mode, &options).w(160);
                            });
                            let start_label = tr(lang, "启动引擎", "Start engine");
                            if ui
                                .button(start_label)
                                .primary()
                                .icon(IconName::Play)
                                .icon_only()
                                .tooltip(start_label)
                                .aria_label(start_label)
                                .loading(engine_busy == Some(EngineBusy::Start))
                                .disabled(busy)
                                .clicked()
                            {
                                self.start_op(OpTag::EngineStart {
                                    mode: Some(start_mode.clone()),
                                });
                            }
                            let stop_label = tr(lang, "停止引擎", "Stop engine");
                            let stop_clicked = if phase != "running" || busy {
                                ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                                    ui.button(stop_label)
                                        .primary()
                                        .icon(IconName::Stop)
                                        .icon_only()
                                        .tooltip(stop_label)
                                        .aria_label(stop_label)
                                        .loading(engine_busy == Some(EngineBusy::Stop))
                                        .disabled(true)
                                        .clicked()
                                })
                            } else {
                                ui.with_theme(danger_button_theme(&ui.theme()), |ui| {
                                    ui.button(stop_label)
                                        .danger()
                                        .icon(IconName::Stop)
                                        .icon_only()
                                        .tooltip(stop_label)
                                        .aria_label(stop_label)
                                        .clicked()
                                })
                            };
                            if stop_clicked {
                                ui.open_dialog("confirm-engine-stop");
                            }
                            let restart_label = tr(lang, "重启引擎", "Restart engine");
                            if ui
                                .button(restart_label)
                                .icon(IconName::RotateCcw)
                                .icon_only()
                                .tooltip(restart_label)
                                .aria_label(restart_label)
                                .loading(engine_busy == Some(EngineBusy::Restart))
                                .disabled(!restart_available)
                                .clicked()
                            {
                                self.start_op(OpTag::EngineRestart);
                            }
                        });
                    });
                overview_speed_strip(ui, lang, &speed);
                if let Some(engine) = self.engine.clone() {
                    ui.row()
                        .w_fill()
                        .gap(16)
                        .items_center()
                        .flex_wrap()
                        .children(|ui| {
                            meta_pair(
                                ui,
                                tr(lang, "会话流量", "Session bytes"),
                                &format_bytes(engine.session_bytes),
                            );
                            meta_pair(
                                ui,
                                tr(lang, "连接数", "Connections"),
                                &engine.connections.to_string(),
                            );
                            meta_pair(
                                ui,
                                tr(lang, "策略", "Strategy"),
                                &engine.strategy.clone().unwrap_or(strategy.clone()),
                            );
                            meta_pair(
                                ui,
                                tr(lang, "TCP 配置", "TCP profile"),
                                &engine.tcp_profile.clone().unwrap_or_else(|| "—".into()),
                            );
                            meta_pair(ui, tr(lang, "采样时间", "Sampled at"), &engine.sampled_at);
                        });
                    if engine.ipv4_only_fallback {
                        ui.text(tr(
                            lang,
                            "IPv4-only 回退已启用",
                            "IPv4-only fallback active",
                        ))
                        .text_sm()
                        .muted();
                    }
                    if let Some(reason) = &engine.reason {
                        if !reason.is_empty() {
                            ui.collapsible(tr(lang, "状态详情", "Status details"))
                                .children(|ui| {
                                    ui.text(reason.clone()).text_sm().muted().selectable();
                                });
                        }
                    }
                }
                if let Some(error) = self.engine_err.clone() {
                    if self.engine_unavailable {
                        notice_with_detail(
                            ui,
                            lang,
                            Tone::Warning,
                            None,
                            tr(lang, "引擎暂不可用。", "Engine unavailable."),
                            &error,
                        );
                    } else {
                        alert_error(
                            ui,
                            lang,
                            "引擎状态读取失败",
                            "Engine snapshot failed",
                            &error,
                        );
                    }
                }
                if ui
                    .alert_dialog(
                        "confirm-engine-stop",
                        tr(lang, "停止引擎？", "Stop the engine?"),
                    )
                    .description(tr(
                        lang,
                        "正在进行的连接将通过引擎中断，系统代理与 TUN 路由会被还原。",
                        "Active connections will drop, and system proxy / TUN routes will be restored.",
                    ))
                    .confirm(tr(lang, "停止", "Stop"))
                    .cancel(tr(lang, "取消", "Cancel"))
                    .danger()
                    .confirmed()
                {
                    self.start_op(OpTag::EngineStop);
                }
                ui.separator();
                let stat_columns = overview_stat_columns(ui.available_width());
                ui.grid_cols(stat_columns).w_fill().gap(10).children(|ui| {
                    let connections = if self.connections_ui.has_snapshot {
                        Some(self.connections_ui.snapshot.connections.len())
                    } else {
                        None
                    };
                    let blocked = self.blocked.as_ref().map(|b| b.entries.len());
                    let selected = self
                        .adapters
                        .iter()
                        .filter(|adapter| adapter.selected)
                        .count();
                    stat_tile(
                        ui,
                        tr(lang, "引擎阶段", "Engine phase"),
                        phase_label.clone(),
                        phase_tone,
                        None,
                    );
                    stat_tile(
                        ui,
                        tr(lang, "运行模式", "Run mode"),
                        if mode == "tun" {
                            "TUN".into()
                        } else {
                            "Proxy".into()
                        },
                        Tone::Accent,
                        None,
                    );
                    stat_tile(
                        ui,
                        tr(lang, "已选网卡", "Selected adapters"),
                        format!("{selected}/{}", self.adapters.len()),
                        if selected > 0 {
                            Tone::Success
                        } else {
                            Tone::Neutral
                        },
                        None,
                    );
                    stat_tile(
                        ui,
                        tr(lang, "拦截域名", "Blocked domains"),
                        blocked.map(|n| n.to_string()).unwrap_or_else(|| "—".into()),
                        Tone::Neutral,
                        None,
                    );
                    stat_tile(
                        ui,
                        tr(lang, "连接", "Connections"),
                        connections
                            .map(|n| n.to_string())
                            .unwrap_or_else(|| "—".into()),
                        Tone::Neutral,
                        None,
                    );
                });
            },
        );

        let columns = overview_columns(ui.available_width());
        let adapter_slider_width = overview_adapter_slider_width(columns);
        let side_columns = overview_side_columns(columns);
        ui.column()
            .w_fill()
            .gap(OVERVIEW_COLUMN_GAP)
            .children(|ui| {
                group_surface(ui, |ui| {
            let mut strategy_index = STRATEGIES
                .iter()
                .position(|(id, _, _)| *id == strategy)
                .unwrap_or(0);
            let strategy_options: Vec<(usize, &str)> = STRATEGIES
                .iter()
                .enumerate()
                .map(|(index, (_, zh, en))| (index, tr(lang, zh, en)))
                .collect();
            let weighted = strategy == "weighted";
            let weighted_color = {
                let t = ui.theme();
                if weighted {
                    t.accent
                } else {
                    t.muted_foreground
                }
            };
            // Header row: title/hint on the left, policy selector and refresh on the right.
            ui.row()
                .w_fill()
                .gap(12)
                .items_center()
                .justify_between()
                .flex_wrap()
                .children(|ui| {
                    ui.row().items_center().gap(8).flex_wrap().children(|ui| {
                        ui.heading(tr(lang, "调度与网卡", "Scheduling & adapters"));
                        info_tip(
                            ui,
                            tr(lang, "调度说明", "Scheduling details"),
                            tr(
                                lang,
                                "修改先保留为草稿，保存后写入后端。",
                                "Edits stay in a local draft until saved.",
                            ),
                        );
                    });
                    ui.row()
                        .items_center()
                        .gap(8)
                        .flex_wrap()
                        .children(|ui| {
                            ui.row().items_center().gap(8).flex_wrap().children(|ui| {
                                field_label(
                                    ui,
                                    tr(lang, "负载均衡策略", "Scheduling strategy"),
                                );
                                let _ =
                                    ui.select(&mut strategy_index, &strategy_options).w(200);
                                ui.text(tr(
                                    lang,
                                    "加权（按活跃网卡权重）",
                                    "Weighted (per-adapter weights)",
                                ))
                                .text_sm()
                                .text_color(weighted_color)
                                .tooltip(tr(
                                    lang,
                                    "加权策略按当前活跃网卡的权重分配流量。",
                                    "Weighted strategy distributes traffic by the weights of active adapters.",
                                ));
                            });
                            if ui
                                .button(tr(lang, "刷新网卡", "Refresh adapters"))
                                .ghost()
                                .icon(IconName::Refresh)
                                .clicked()
                            {
                                self.start_op(OpTag::AdapterRefresh);
                            }
                        });
                });
            ui.separator();
            if self.adapters.is_empty() {
                if let Some(error) = self.adapters_err.clone() {
                    alert_error(ui, lang, "网卡列表读取失败", "Adapter list failed", &error);
                } else {
                    empty_state(
                        ui,
                        IconName::Wifi,
                        tr(lang, "没有可用网卡", "No adapters found"),
                        tr(
                            lang,
                            "点击“刷新网卡”重新枚举系统网络适配器。",
                            "Use Refresh adapters to enumerate system interfaces.",
                        ),
                    );
                }
            } else {
                let mut weight_updates: Vec<(usize, i32)> = Vec::new();
                ui.column().w_fill().gap(0).children(|ui| {
                    for (index, adapter) in self.adapters.iter_mut().enumerate() {
                        if index > 0 {
                            ui.separator();
                        }
                        ui.row()
                            .w_fill()
                            .gap(8)
                            .py(6)
                            .items_center()
                            .children(|ui| {
                                let mut selected = adapter.selected;
                                if ui.checkbox(&mut selected, "").changed() {
                                    adapter.selected = selected;
                                }
                                ui.row().w_fill().items_center().gap(8).children(|ui| {
                                    ui.text(adapter.name.clone())
                                        .font_medium()
                                        .truncate()
                                        .layout_priority(2.0);
                                    ui.text(format!(
                                        "{} · if {} · metric {}",
                                        adapter.kind, adapter.if_index, adapter.metric
                                    ))
                                    .text_sm()
                                    .muted()
                                    .truncate()
                                    .layout_priority(1.0);
                                    if adapter.is_virtual {
                                        ui.text(tr(lang, "虚拟", "virtual"))
                                            .text_sm()
                                            .muted()
                                            .truncate()
                                            .layout_priority(1.0);
                                    }
                                    if !adapter.operational {
                                        status_text(
                                            ui,
                                            Tone::Warning,
                                            tr(lang, "未连接", "down"),
                                        );
                                    }
                                    ui.text(adapter.description.clone())
                                        .text_sm()
                                        .muted()
                                        .truncate()
                                        .layout_priority(0.0);
                                });
                                let mut weight = adapter.weight.clamp(1, 100);
                                let slider = ui
                                    .slider(&mut weight, 1..=100)
                                    .w(adapter_slider_width)
                                    .disabled(!weighted || !adapter.selected);
                                if slider.changed() && weight != adapter.weight {
                                    weight_updates.push((index, weight));
                                }
                                ui.text(format!("{weight}"))
                                    .w(28)
                                    .text_sm()
                                    .tabular_nums(true)
                                    .muted();
                            });
                    }
                });
                for (index, weight) in weight_updates {
                    if let Some(adapter) = self.adapters.get_mut(index) {
                        adapter.weight = weight;
                    }
                }
                ui.separator();
                action_row(ui, |ui| {
                    if ui
                        .button(tr(lang, "保存调度", "Save scheduling"))
                        .primary()
                        .icon(IconName::Save)
                        .clicked()
                    {
                        let strategy_id = STRATEGIES[strategy_index].0.to_string();
                        let mut mode_value = mode.clone();
                        if mode_value != "proxy" && mode_value != "tun" {
                            mode_value = "tun".into();
                        }
                        let adapters = self.adapters.clone();
                        self.start_op(OpTag::EngineSaveScheduling {
                            mode: mode_value,
                            strategy: Some(strategy_id),
                            adapters,
                        });
                    }
                    if ui
                        .button(tr(lang, "保存网卡选择", "Save adapter selection"))
                        .clicked()
                    {
                        let strategy_id = STRATEGIES[strategy_index].0.to_string();
                        let weighted_flag = strategy_id == "weighted";
                        let mut mode_value = mode.clone();
                        if mode_value != "proxy" && mode_value != "tun" {
                            mode_value = "tun".into();
                        }
                        let adapters = self.adapters.clone();
                        self.start_op(OpTag::AdapterSaveSelection {
                            mode: mode_value,
                            weighted: weighted_flag,
                            strategy: Some(strategy_id),
                            adapters,
                        });
                    }
                });
            }
                });

                ui.grid_cols(side_columns)
                    .w_fill()
                    .gap(OVERVIEW_COLUMN_GAP)
                    .items_stretch()
                    .children(|ui| {
                        group_surface_with(ui, |style| style.h_fill(), |ui| {
                            let close_to_tray = self
                                .settings
                                .as_ref()
                                .map(|snapshot| snapshot.settings.close_to_tray)
                                .unwrap_or(false);
                            ui.row()
                                .w_fill()
                                .items_center()
                                .justify_between()
                                .gap(8)
                                .flex_wrap()
                                .children(|ui| {
                                    ui.heading(tr(
                                        lang,
                                        "托盘与关闭行为",
                                        "Tray & close behavior",
                                    ));
                                    ui.row()
                                        .items_center()
                                        .gap(8)
                                        .flex_wrap()
                                        .children(|ui| {
                                            status_text(
                                                ui,
                                                if self.tray.is_some() {
                                                    Tone::Success
                                                } else if self.tray_error.is_some() {
                                                    Tone::Danger
                                                } else {
                                                    Tone::Neutral
                                                },
                                                if self.tray.is_some() {
                                                    tr(lang, "原生托盘已启用", "Native tray active")
                                                } else if self.tray_error.is_some() {
                                                    tr(lang, "托盘不可用", "Tray unavailable")
                                                } else {
                                                    tr(lang, "托盘初始化中", "Tray initializing")
                                                },
                                            );
                                            if close_to_tray && self.tray.is_some() {
                                                tag(
                                                    ui,
                                                    tr(lang, "关闭到托盘", "Close to tray"),
                                                    Tone::Accent,
                                                );
                                            }
                                        });
                                });
                    if let Some(error) = &self.tray_error {
                        notice_with_detail(
                            ui,
                            lang,
                            Tone::Warning,
                            Some(tr(lang, "托盘错误", "Tray error")),
                            tr(lang, "展开详情查看原因。", "Open Details for the cause."),
                            error,
                        );
                    }
                    if let Some(tray) = &self.tray_status {
                        let (_, tray_phase_label) =
                            overview_engine_phase_display(lang, &tray.phase);
                        ui.column().w_fill().gap(4).children(|ui| {
                            kv_compact(
                                ui,
                                tr(lang, "托盘阶段", "Tray phase"),
                                tray_phase_label,
                            );
                            kv_compact(ui, tr(lang, "托盘模式", "Tray mode"), tray.mode.clone());
                        });
                    } else if let Some(error) = &self.tray_status_err {
                        notice_with_detail(
                            ui,
                            lang,
                            Tone::Warning,
                            Some(tr(lang, "托盘状态错误", "Tray status error")),
                            tr(lang, "展开详情查看原因。", "Open Details for the cause."),
                            error,
                        );
                    }
                    ui.collapsible(tr(lang, "托盘行为说明", "Tray behavior")).children(|ui| {
                        ui.text(tr(
                            lang,
                            "CPUI 主窗口无边框；托盘使用系统原生命令菜单（显示/启动/停止/退出），不模拟圆角弹出面板。",
                            "The CPUI window is borderless; the tray uses a native system command menu (show/start/stop/quit) instead of a simulated rounded popup.",
                        ))
                        .text_sm()
                        .muted();
                    });
                });

                group_surface_with(ui, |style| style.h_fill(), |ui| {
                    ui.row()
                        .w_fill()
                        .items_center()
                        .justify_between()
                        .gap(8)
                        .flex_wrap()
                        .children(|ui| {
                            ui.heading(tr(lang, "运行环境", "Runtime"));
                            ui.row()
                                .items_center()
                                .gap(8)
                                .flex_wrap()
                                .children(|ui| {
                                    if ui.button(tr(lang, "Ping", "Ping")).clicked() {
                                        self.start_load(LoadKind::Ping);
                                    }
                                    if let Some(ms) = self.latencies.get(&LoadKind::Ping) {
                                        let t = ui.theme();
                                        ui.text(format!("{ms} ms"))
                                            .text_sm()
                                            .font_medium()
                                            .text_color(t.success);
                                    }
                                    ui.text(format!("{} RPC", self.request_count))
                                        .text_sm()
                                        .muted();
                                });
                        });
                    if let Some(handshake) = &self.handshake {
                        ui.column().w_fill().gap(4).children(|ui| {
                            kv_compact(
                                ui,
                                tr(lang, "后端版本", "Backend"),
                                handshake.backend_version.clone(),
                            );
                            kv_compact(
                                ui,
                                tr(lang, "协议版本", "Protocol"),
                                handshake.protocol_version,
                            );
                            kv_compact(
                                ui,
                                tr(lang, "Go 版本", "Go"),
                                handshake.go_version.clone(),
                            );
                            kv_compact(
                                ui,
                                tr(lang, "平台", "Platform"),
                                format!("{} / {}", handshake.os, handshake.arch),
                            );
                            kv_compact(
                                ui,
                                tr(lang, "配置路径", "Config path"),
                                truncate_chars(&handshake.config_path, 36),
                            );
                            kv_compact(ui, tr(lang, "PID", "PID"), handshake.pid);
                        });
                    } else {
                        loading_row(ui, lang);
                    }
                });
                    });
            });
    }

    fn page_blocked(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let page = self.page;
        page_header_with(
            ui,
            lang,
            page,
            tr(
                lang,
                "按网卡维护运行时拦截域名",
                "Runtime blocked domains by adapter",
            ),
            |ui| {
                if ui
                    .button(tr(lang, "刷新", "Refresh"))
                    .icon(IconName::Refresh)
                    .clicked()
                {
                    self.start_load(LoadKind::Blocked);
                }
                let empty = self
                    .blocked
                    .as_ref()
                    .map(|snapshot| snapshot.entries.is_empty())
                    .unwrap_or(true);
                let clear_clicked = if empty {
                    ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                        ui.button(tr(lang, "清空全部", "Clear all"))
                            .primary()
                            .disabled(true)
                            .clicked()
                    })
                } else {
                    ui.with_theme(danger_button_theme(&ui.theme()), |ui| {
                        ui.button(tr(lang, "清空全部", "Clear all"))
                            .danger()
                            .icon(IconName::Trash)
                            .clicked()
                    })
                };
                if clear_clicked {
                    ui.open_dialog("confirm-blocked-clear");
                }
            },
        );
        if let Some(error) = self.blocked_err.clone() {
            alert_error(
                ui,
                lang,
                "拦截域名读取失败",
                "Blocked domains failed",
                &error,
            );
        }
        if let Some(snapshot) = self.blocked.clone() {
            ui.row().gap(14).items_center().flex_wrap().children(|ui| {
                status_text(
                    ui,
                    if snapshot.enabled {
                        Tone::Success
                    } else {
                        Tone::Neutral
                    },
                    if snapshot.enabled {
                        tr(lang, "拦截已启用", "Blocking enabled")
                    } else {
                        tr(lang, "拦截未启用", "Blocking disabled")
                    },
                );
                status_text(
                    ui,
                    if snapshot.use_expiry {
                        Tone::Warning
                    } else {
                        Tone::Neutral
                    },
                    if snapshot.use_expiry {
                        tr(lang, "使用过期时间", "Expiry enabled")
                    } else {
                        tr(lang, "永久有效", "No expiry")
                    },
                );
                ui.spacer();
                meta_pair(
                    ui,
                    tr(lang, "条目", "entries"),
                    &snapshot.entries.len().to_string(),
                );
            });
        }
        if ui
            .alert_dialog("confirm-blocked-clear", tr(lang, "清空全部拦截域名？", "Clear all blocked domains?"))
            .description(tr(
                lang,
                "所有网卡上的运行时拦截条目都会被移除，此操作不可撤销。",
                "Every runtime blocked entry on all adapters will be removed. This cannot be undone.",
            ))
            .confirm(tr(lang, "清空", "Clear all"))
            .cancel(tr(lang, "取消", "Cancel"))
            .danger()
            .confirmed()
        {
            self.start_op(OpTag::BlockedClear);
        }

        // Add form.
        let adapter_choices: Vec<String> = {
            let mut ids: Vec<String> = self
                .adapters
                .iter()
                .filter(|adapter| !adapter.id.is_empty())
                .map(|adapter| adapter.id.clone())
                .collect();
            if let Some(snapshot) = &self.blocked {
                for entry in &snapshot.entries {
                    if !ids.contains(&entry.adapter) {
                        ids.push(entry.adapter.clone());
                    }
                }
            }
            ids
        };
        if self.blocked_adapter_draft.is_empty() {
            if let Some(adapter) = self
                .adapters
                .iter()
                .find(|adapter| adapter.selected)
                .or_else(|| self.adapters.first())
            {
                self.blocked_adapter_draft = adapter.id.clone();
            }
        }
        group_surface(ui, |ui| {
            ui.heading(tr(lang, "添加拦截域名", "Add blocked domain"));
            ui.row()
                .w_fill()
                .gap(10)
                .items_end()
                .flex_wrap()
                .children(|ui| {
                    ui.column().gap(4).children(|ui| {
                        field_label(ui, tr(lang, "网卡", "Adapter"));
                        if adapter_choices.is_empty() {
                            ui.text(tr(lang, "无可用网卡", "No adapters"))
                                .muted()
                                .w(220.0);
                        } else {
                            let options: Vec<(String, String)> = adapter_choices
                                .iter()
                                .map(|id| (id.clone(), id.clone()))
                                .collect();
                            let mut current = self.blocked_adapter_draft.clone();
                            if ui.select(&mut current, &options).w(240).changed() {
                                self.blocked_adapter_draft = current;
                            }
                        }
                    });
                    ui.column().gap(4).w(260.0).children(|ui| {
                        field_label(ui, tr(lang, "域名", "Domain"));
                        ui.text_input(&mut self.blocked_domain_draft)
                            .placeholder("example.com")
                            .icon(IconName::Globe)
                            .clearable()
                            .tooltip(tr(
                                lang,
                                "仅接受裸主机名（例如 example.com），不接受协议、路径或空格。",
                                "Enter a bare hostname only (for example example.com); schemes, paths and spaces are rejected.",
                            ))
                            .w_fill();
                    });
                    if ui
                        .button(tr(lang, "添加", "Add"))
                        .primary()
                        .icon(IconName::Plus)
                        .clicked()
                    {
                        if self.blocked_adapter_draft.trim().is_empty() {
                            self.toast_error(tr(lang, "请选择网卡", "Select an adapter first"));
                        } else {
                            match validate_domain_input(&self.blocked_domain_draft) {
                                Ok(domain) => {
                                    let adapter = self.blocked_adapter_draft.clone();
                                    self.blocked_domain_draft.clear();
                                    self.start_op(OpTag::BlockedAdd { adapter, domain });
                                }
                                Err(error) => self.toast_error(error),
                            }
                        }
                    }
                });
            ui.text(tr(
                lang,
                "仅接受裸主机名（例如 example.com）。",
                "Bare hostnames only (for example example.com).",
            ))
            .text_sm()
            .muted();
        });

        ui.row().w_fill().gap(10).items_center().children(|ui| {
            ui.text_input(&mut self.blocked_filter)
                .placeholder(tr(lang, "过滤网卡或域名", "Filter adapter or domain"))
                .icon(IconName::Search)
                .clearable()
                .w_fill();
        });

        let Some(snapshot) = self.blocked.clone() else {
            loading_row(ui, lang);
            return;
        };
        let filtered: Vec<&BlockedDomainEntry> = snapshot
            .entries
            .iter()
            .filter(|entry| {
                self.blocked_filter.trim().is_empty()
                    || contains_ignore_case(&entry.adapter, &self.blocked_filter)
                    || contains_ignore_case(&entry.domain, &self.blocked_filter)
            })
            .collect();
        if filtered.is_empty() {
            empty_state(
                ui,
                IconName::Shield,
                tr(lang, "拦截列表为空", "No blocked domains"),
                tr(
                    lang,
                    if snapshot.entries.is_empty() {
                        "使用上方表单添加域名，或调整过滤条件。"
                    } else {
                        "调整过滤条件以查看其他条目。"
                    },
                    if snapshot.entries.is_empty() {
                        "Add a domain with the form above or change the filter."
                    } else {
                        "Adjust the filter to see other entries."
                    },
                ),
            );
            return;
        }
        let pages = filtered.len().div_ceil(PAGE_SIZE_BLOCKED);
        if self.blocked_page >= pages {
            self.blocked_page = pages.saturating_sub(1);
        }
        let start = self.blocked_page * PAGE_SIZE_BLOCKED;
        let rows: Vec<BlockedDomainEntry> = filtered
            .into_iter()
            .skip(start)
            .take(PAGE_SIZE_BLOCKED)
            .cloned()
            .collect();
        let columns = [
            TableColumn::new(tr(lang, "网卡", "Adapter")).w(150),
            TableColumn::new(tr(lang, "域名", "Domain")).w_fill(),
            TableColumn::new(tr(lang, "剩余", "Remaining")).w(90),
            TableColumn::new(tr(lang, "到期时间", "Expires")).w(150),
            TableColumn::new(tr(lang, "操作", "Actions")).w(120),
        ];
        group_surface(ui, |ui| {
            let mut remove: Option<(String, String)> = None;
            ui.table(&columns, rows.len())
                .row_height(44.0)
                .h(430)
                .show(|row, index| {
                    let entry = &rows[index];
                    row.text(entry.adapter.clone());
                    row.text(entry.domain.clone()).selectable();
                    row.text(format_remaining(entry, lang));
                    row.text(entry.expires_at.clone());
                    row.cell(|ui| {
                        if ui.with_theme(danger_button_theme(&ui.theme()), |ui| {
                            ui.button(tr(lang, "移除", "Remove"))
                                .danger()
                                .icon(IconName::Trash)
                                .clicked()
                        }) {
                            remove = Some((entry.adapter.clone(), entry.domain.clone()));
                        }
                    });
                });
            if let Some((adapter, domain)) = remove {
                self.start_op(OpTag::BlockedRemove { adapter, domain });
            }
            if pages > 1 {
                ui.row().w_fill().justify_end().children(|ui| {
                    ui.pagination(&mut self.blocked_page, pages)
                        .siblings(2)
                        .simple();
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overview_engine_phase_maps_missing_and_unknown_to_localized_unavailable() {
        for (lang, expected) in [(Lang::Zh, "不可用"), (Lang::En, "Unavailable")] {
            for phase in ["", "  ", "unknown", " unknown "] {
                let (tone, label) = overview_engine_phase_display(lang, phase);
                assert_eq!(tone, Tone::Warning);
                assert_eq!(label, expected);
                assert_ne!(label, "unknown");
                assert!(!label.trim().is_empty());
            }
        }
        assert_eq!(overview_engine_raw_phase(None, None), "");
        assert_eq!(overview_engine_raw_phase(Some(""), Some("  ")), "");
        let (tone, label) =
            overview_engine_phase_display(Lang::Zh, overview_engine_raw_phase(None, None));
        assert_eq!(tone, Tone::Warning);
        assert_eq!(label, "不可用");
        let (_, label) =
            overview_engine_phase_display(Lang::En, overview_engine_raw_phase(Some(""), None));
        assert_eq!(label, "Unavailable");
    }

    #[test]
    fn overview_engine_phase_preserves_real_states_and_tray_fallback() {
        for (phase, tone, label) in [
            ("running", Tone::Success, "running"),
            ("starting", Tone::Warning, "starting"),
            ("stopping", Tone::Warning, "stopping"),
            ("stopped", Tone::Neutral, "stopped"),
            ("degraded", Tone::Neutral, "degraded"),
        ] {
            let (actual_tone, actual_label) = overview_engine_phase_display(Lang::Zh, phase);
            assert_eq!(actual_tone, tone);
            assert_eq!(actual_label, label);
        }
        assert_eq!(
            overview_engine_raw_phase(Some("running"), Some("stopped")),
            "running"
        );
        assert_eq!(
            overview_engine_raw_phase(Some(""), Some("starting")),
            "starting"
        );
        assert_eq!(
            overview_engine_raw_phase(Some("unknown"), Some("running")),
            "unknown",
            "a real engine snapshot keeps precedence over tray fallback"
        );
        assert_eq!(
            overview_engine_phase_display(
                Lang::En,
                overview_engine_raw_phase(Some("unknown"), Some("running")),
            ),
            (Tone::Warning, "Unavailable".to_string())
        );
    }

    #[test]
    fn overview_unavailable_state_keeps_failure_reason_available() {
        let mut app = UiApp::new(None, None);
        app.engine = None;
        app.tray_status = None;
        app.engine_unavailable = true;
        app.engine_err = Some("engine binary not found at C:/missing/engine".into());

        let raw = overview_engine_raw_phase(
            app.engine.as_ref().map(|engine| engine.phase.as_str()),
            app.tray_status.as_ref().map(|tray| tray.phase.as_str()),
        );
        assert_eq!(raw, "");
        assert_eq!(overview_engine_phase_display(Lang::Zh, raw).1, "不可用");
        assert_eq!(
            overview_engine_phase_display(Lang::En, raw).1,
            "Unavailable"
        );
        assert!(app.engine_unavailable);
        assert_eq!(
            app.engine_err.as_deref(),
            Some("engine binary not found at C:/missing/engine")
        );

        app.tray_status = Some(TraySnapshot {
            phase: "unknown".into(),
            mode: "tun".into(),
        });
        let raw = overview_engine_raw_phase(
            app.engine.as_ref().map(|engine| engine.phase.as_str()),
            app.tray_status.as_ref().map(|tray| tray.phase.as_str()),
        );
        assert_eq!(raw, "unknown");
        assert_eq!(
            overview_engine_phase_display(Lang::En, raw).1,
            "Unavailable"
        );
    }

    #[test]
    fn overview_wires_localized_phase_and_warning_detail() {
        let src = include_str!("pages.rs");
        let overview = src
            .split("fn page_overview(")
            .nth(1)
            .expect("page_overview exists")
            .split("fn page_blocked(")
            .next()
            .expect("page_blocked follows page_overview");
        assert!(overview.contains("overview_engine_raw_phase("));
        assert!(overview.contains("overview_engine_phase_display(lang, &phase)"));
        assert!(overview.contains("phase_label.clone()"));
        assert!(overview.contains("status_text(ui, phase_tone, &phase_label)"));
        assert!(overview.contains("self.engine_err.clone()"));
        assert!(overview.contains("if self.engine_unavailable"));
        assert!(overview.contains("notice_with_detail("));
        assert!(overview.contains("tr(lang, \"引擎暂不可用。\", \"Engine unavailable.\")"));
        assert!(overview.contains("&error,"));
        assert!(!overview.contains("\"unknown\".into()"));
    }

    #[test]
    fn overview_speed_display_formats_live_download_and_upload() {
        let engine = EngineSnapshot {
            download_bps: 2.0 * 1024.0,
            upload_bps: 512.0,
            ..EngineSnapshot::default()
        };
        let en = overview_speed_display(Lang::En, Some(&engine));
        assert!(en.available);
        assert_eq!(en.download, "2.0 KiB/s");
        assert_eq!(en.upload, "512.0 B/s");
        assert_eq!(en.status, "Live speed");

        let zh = overview_speed_display(Lang::Zh, Some(&engine));
        assert!(zh.available);
        assert_eq!(zh.download, "2.0 KiB/s");
        assert_eq!(zh.upload, "512.0 B/s");
        assert_eq!(zh.status, "实时速率");

        let fast = EngineSnapshot {
            download_bps: 5.0 * 1024.0 * 1024.0,
            upload_bps: 1.5 * 1024.0 * 1024.0,
            ..EngineSnapshot::default()
        };
        let fast = overview_speed_display(Lang::En, Some(&fast));
        assert_eq!(fast.download, "5.0 MiB/s");
        assert_eq!(fast.upload, "1.5 MiB/s");
    }

    #[test]
    fn overview_speed_display_uses_unavailable_fallback_without_fake_zeros() {
        for (lang, status) in [
            (Lang::Zh, "实时速率不可用"),
            (Lang::En, "Live speed unavailable"),
        ] {
            let display = overview_speed_display(lang, None);
            assert!(!display.available);
            assert_eq!(display.download, "—");
            assert_eq!(display.upload, "—");
            assert_eq!(display.status, status);
            assert!(!display.download.contains("0 B/s"));
            assert!(!display.upload.contains("0 B/s"));
        }
    }

    #[test]
    fn overview_wires_preserved_controls_and_actions() {
        let src = include_str!("pages.rs");
        let overview = src
            .split("fn page_overview(")
            .nth(1)
            .expect("page_overview exists")
            .split("fn page_blocked(")
            .next()
            .expect("page_blocked follows page_overview");
        // Page-level refresh keeps reloading all overview snapshots.
        assert!(overview.contains("self.start_load(LoadKind::Engine);"));
        assert!(overview.contains("self.start_load(LoadKind::Tray);"));
        assert!(overview.contains("self.start_load(LoadKind::Adapters);"));
        // Engine start mode select, start action and stop confirmation dialog.
        assert!(overview.contains("tr(lang, \"启动模式\", \"Start mode\")"));
        assert!(overview.contains("ui.select(&mut start_mode, &options).w(160)"));
        assert!(overview.contains("OpTag::EngineStart"));
        assert!(overview.contains("OpTag::EngineRestart"));
        assert!(overview.contains("ui.open_dialog(\"confirm-engine-stop\")"));
        assert!(overview.contains("alert_dialog("));
        assert!(overview.contains("self.start_op(OpTag::EngineStop);"));
        // Engine controls are compact icon-only buttons with accessible labels.
        assert_eq!(overview.matches(".icon_only()").count(), 4);
        for label in ["start_label", "stop_label", "restart_label"] {
            assert!(overview.contains(&format!(".tooltip({label})")));
            assert!(overview.contains(&format!(".aria_label({label})")));
        }
        assert!(overview.contains("tr(lang, \"重启引擎\", \"Restart engine\")"));
        assert!(overview.contains("matches!(phase.as_str(), \"running\" | \"degraded\")"));
        assert!(overview.contains("self.engine_busy"));
        assert!(overview.contains("EngineBusy::Start"));
        assert!(overview.contains("EngineBusy::Stop"));
        assert!(overview.contains("EngineBusy::Restart"));
        // Scheduling strategy, weighted toggle and adapter rows.
        assert!(overview.contains("tr(lang, \"负载均衡策略\", \"Scheduling strategy\")"));
        assert!(overview.contains("ui.select(&mut strategy_index, &strategy_options).w(200)"));
        assert!(overview.contains("let weighted = strategy == \"weighted\";"));
        assert!(overview.contains("ui.checkbox(&mut selected, \"\")"));
        assert!(overview.contains(".slider(&mut weight, 1..=100)"));
        assert!(overview.contains(".w(adapter_slider_width)"));
        assert!(overview.contains(".disabled(!weighted || !adapter.selected)"));
        assert!(overview.contains("OpTag::AdapterRefresh"));
        assert!(overview.contains("OpTag::EngineSaveScheduling"));
        assert!(overview.contains("OpTag::AdapterSaveSelection"));
        // Tray and runtime details remain present and collapsible.
        assert!(overview.contains("ui.collapsible(tr(lang, \"托盘行为说明\", \"Tray behavior\"))"));
        assert!(overview.contains("tag("));
        assert!(overview.contains("tr(lang, \"关闭到托盘\", \"Close to tray\")"));
        assert!(overview.contains("self.start_load(LoadKind::Ping)"));
        assert!(overview.contains("truncate_chars(&handshake.config_path, 36)"));
        // Hero quick stats keep localized labels and safe placeholders.
        assert!(overview.contains("tr(lang, \"引擎阶段\", \"Engine phase\")"));
        assert!(overview.contains("tr(lang, \"运行模式\", \"Run mode\")"));
        assert!(overview.contains("tr(lang, \"已选网卡\", \"Selected adapters\")"));
        assert!(overview.contains("tr(lang, \"拦截域名\", \"Blocked domains\")"));
        assert!(overview.contains("tr(lang, \"连接\", \"Connections\")"));
    }

    #[test]
    fn overview_scheduling_header_aligns_policy_and_refresh_on_right() {
        let src = include_str!("pages.rs");
        let overview = src
            .split("fn page_overview(")
            .nth(1)
            .expect("page_overview exists")
            .split("fn page_blocked(")
            .next()
            .expect("page_blocked follows page_overview");
        let header = overview
            .split(
                "// Header row: title/hint on the left, policy selector and refresh on the right.",
            )
            .nth(1)
            .expect("scheduling header row exists")
            .split("ui.separator();")
            .next()
            .expect("header is followed by a separator");
        // The header row splits title/hint left from controls right and wraps
        // cleanly when the window gets too narrow for one line.
        assert!(header.contains(".justify_between()"));
        assert!(header.contains(".flex_wrap()"));
        assert!(header.contains("ui.heading(tr(lang, \"调度与网卡\", \"Scheduling & adapters\"))"));
        assert!(header.contains("tr(lang, \"调度说明\", \"Scheduling details\")"));
        // The policy label, strategy selector, weighted hint and refresh action
        // share that header row's right-aligned control group.
        assert!(header.contains("tr(lang, \"负载均衡策略\", \"Scheduling strategy\")"));
        assert!(header.contains("ui.select(&mut strategy_index, &strategy_options).w(200)"));
        assert!(header.contains("加权（按活跃网卡权重）"));
        assert!(header.contains("Weighted (per-adapter weights)"));
        assert!(header.contains("tr(lang, \"刷新网卡\", \"Refresh adapters\")"));
        assert!(header.contains("self.start_op(OpTag::AdapterRefresh);"));
        assert!(!header.contains("ui.column().gap(4)"));
        let heading = header.find("调度与网卡").expect("heading");
        let policy = header.find("负载均衡策略").expect("policy label");
        let select = header
            .find("ui.select(&mut strategy_index, &strategy_options)")
            .expect("strategy select");
        let hint = header
            .find("加权（按活跃网卡权重）")
            .expect("weighted hint");
        let refresh = header.find("刷新网卡").expect("refresh button");
        assert!(heading < policy && policy < select && select < hint && hint < refresh);
    }

    #[test]
    fn overview_adapter_row_keeps_identity_on_one_line() {
        let src = include_str!("pages.rs");
        let overview = src
            .split("fn page_overview(")
            .nth(1)
            .expect("page_overview exists")
            .split("fn page_blocked(")
            .next()
            .expect("page_blocked follows page_overview");
        let adapter_row = overview
            .split("for (index, adapter) in self.adapters.iter_mut().enumerate()")
            .nth(1)
            .expect("adapter rows exist")
            .split("let mut weight = adapter.weight.clamp(1, 100);")
            .next()
            .expect("weight control follows adapter identity");
        // Name, metadata and description share one compact horizontal row
        // instead of stacking the subtitle lines below the title.
        assert!(adapter_row.contains("ui.row().w_fill().items_center().gap(8).children(|ui| {"));
        assert!(!adapter_row.contains("ui.column()"));
        assert!(!adapter_row.contains(".flex_wrap()"));
        assert_eq!(adapter_row.matches(".truncate()").count(), 4);
        assert!(adapter_row.contains("ui.text(adapter.name.clone())"));
        assert!(adapter_row.contains(".layout_priority(2.0);"));
        assert!(adapter_row.contains("adapter.kind, adapter.if_index, adapter.metric"));
        assert!(adapter_row.contains(".layout_priority(1.0);"));
        assert!(adapter_row.contains("ui.text(adapter.description.clone())"));
        assert!(adapter_row.contains(".layout_priority(0.0);"));
        let name = adapter_row.find("adapter.name.clone()").expect("name");
        let meta = adapter_row
            .find("adapter.kind, adapter.if_index, adapter.metric")
            .expect("metadata");
        let description = adapter_row
            .find("adapter.description.clone()")
            .expect("description");
        assert!(name < meta && meta < description);
        // Selection and weight controls stay on the same row after the text.
        assert!(overview.contains("if ui.checkbox(&mut selected, \"\").changed()"));
        assert!(overview.contains(".slider(&mut weight, 1..=100)"));
        assert!(overview.contains(".disabled(!weighted || !adapter.selected)"));
    }

    #[test]
    fn overview_hero_keeps_start_mode_label_inline_with_controls() {
        let src = include_str!("pages.rs");
        let overview = src
            .split("fn page_overview(")
            .nth(1)
            .expect("page_overview exists")
            .split("fn page_blocked(")
            .next()
            .expect("page_blocked follows page_overview");
        let hero = overview
            .split("// Hero surface")
            .nth(1)
            .expect("hero surface exists")
            .split("overview_speed_strip(ui, lang, &speed)")
            .next()
            .expect("speed strip follows hero top row");
        let hero_summary = hero
            .split("let mut start_mode =")
            .next()
            .expect("start mode follows engine summary");
        // The two-line engine summary centers against the compact control row.
        let hero_row = hero_summary
            .split("ui.column().gap(4)")
            .next()
            .expect("summary column follows hero row");
        let hero_row = hero_row.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(hero_row.contains(".w_fill() .items_center() .justify_between()"));
        assert!(!hero_row.contains(".items_start()"));
        assert!(!hero_row.contains(".items_end()"));
        // The Start mode label sits inline to the left of the select instead of
        // stacking above it; the label/select pair wraps as one unit with the
        // Start/Stop buttons.
        let start_mode = hero
            .split("let mut start_mode =")
            .nth(1)
            .expect("start mode group exists");
        assert!(start_mode.contains("ui.row().gap(8).items_center().flex_wrap()"));
        assert!(!start_mode.contains("ui.column().gap(4)"));
        let label_start = start_mode
            .find("ui.row().items_center().gap(8).children(|ui| {")
            .expect("inline label row");
        let label = start_mode
            .find("tr(lang, \"启动模式\", \"Start mode\")")
            .expect("start mode label");
        let select = start_mode
            .find("ui.select(&mut start_mode, &options).w(160)")
            .expect("start mode select");
        let start = start_mode
            .find("tr(lang, \"启动引擎\", \"Start engine\")")
            .expect("start engine button");
        let stop = start_mode
            .find("tr(lang, \"停止引擎\", \"Stop engine\")")
            .expect("stop engine button");
        let restart = start_mode
            .find("tr(lang, \"重启引擎\", \"Restart engine\")")
            .expect("restart engine button");
        assert!(label_start < label && label < select && select < start && start < stop);
        assert!(stop < restart);
    }

    #[test]
    fn overview_wires_speed_strip_into_engine_card() {
        let src = include_str!("pages.rs");
        let overview = src
            .split("fn page_overview(")
            .nth(1)
            .expect("page_overview exists")
            .split("fn page_blocked(")
            .next()
            .expect("page_blocked follows page_overview");
        assert!(overview.contains("overview_speed_display(lang, self.engine.as_ref())"));
        assert!(overview.contains("overview_speed_strip(ui, lang, &speed)"));
        assert!(src.contains("tr(lang, \"下载\", \"Download\")"));
        assert!(src.contains("tr(lang, \"上传\", \"Upload\")"));
    }
}
