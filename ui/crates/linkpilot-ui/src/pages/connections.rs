//! Pure connections helpers (mirroring Wails connectionView/Groups/Sort).

use std::cmp::Ordering;
use std::collections::HashMap;

use linkpilot_ipc::Outbound;

use crate::models::*;
use crate::util::*;
use crate::{ConnectionSort, ConnectionSortKey};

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

fn connection_created_key(connection: &ConnectionView) -> Option<i64> {
    parse_rfc3339_seconds(&connection.started_at)
}

fn compare_connections(
    left: &ConnectionView,
    right: &ConnectionView,
    sort: ConnectionSort,
) -> Ordering {
    if sort.key == ConnectionSortKey::Created {
        let left_key = connection_created_key(left);
        let right_key = connection_created_key(right);
        return match (left_key, right_key) {
            (Some(a), Some(b)) => {
                let by_time = if sort.ascending { a.cmp(&b) } else { b.cmp(&a) };
                by_time.then_with(|| {
                    if sort.ascending {
                        left.id.cmp(&right.id)
                    } else {
                        right.id.cmp(&left.id)
                    }
                })
            }
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        };
    }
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
        ConnectionSortKey::Created => unreachable!("created sort handled above"),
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

fn group_newest_started(group: &ProcessConnectionGroup) -> Option<i64> {
    group
        .connections
        .iter()
        .filter_map(connection_created_key)
        .max()
}

fn compare_process_groups(
    left: &ProcessConnectionGroup,
    right: &ProcessConnectionGroup,
    sort: ConnectionSort,
) -> Ordering {
    if sort.key == ConnectionSortKey::Created {
        return match (group_newest_started(left), group_newest_started(right)) {
            (Some(a), Some(b)) => {
                if sort.ascending {
                    a.cmp(&b)
                } else {
                    b.cmp(&a)
                }
            }
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        };
    }
    compare_connections(&left.summary, &right.summary, sort)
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
    for group in &mut out {
        group
            .connections
            .sort_by(|left, right| compare_connections(left, right, sort));
    }
    out.sort_by(|left, right| compare_process_groups(left, right, sort));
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

pub(crate) fn format_created_at_label(lang: Lang, started_label: &str) -> String {
    format!("{} {}", tr(lang, "创建于", "Created"), started_label)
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
