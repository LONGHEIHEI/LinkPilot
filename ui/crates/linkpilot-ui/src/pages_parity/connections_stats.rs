//! Connections statistics view: session/day totals, rankings and recent
//! closed connections from `engine.trafficStats`.

use cpui::{Align, Color, IconName, Tone, Ui};
use linkpilot_ipc::{
    Outbound, TrafficClosedConnection, TrafficRankItem, TrafficRuleAttribution, TrafficRuleMetrics,
    TrafficRuleStat, TrafficTotals,
};

use crate::design::*;
use crate::util::*;
use crate::{TrafficRuleScope, TrafficRuleSort, UiApp};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TrafficRankKind {
    Domain,
    Process,
    Outbound,
    Rule,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ClosedConnectionsPage {
    pub page: usize,
    pub pages: usize,
    pub start: usize,
    pub end: usize,
}

/// Clamped client-side pagination bounds for the recent closed list.
pub(crate) fn closed_connections_page_bounds(total: usize, page: usize) -> ClosedConnectionsPage {
    if total == 0 {
        return ClosedConnectionsPage {
            page: 0,
            pages: 0,
            start: 0,
            end: 0,
        };
    }
    let pages = total.div_ceil(CONNECTIONS_STATS_CLOSED_PAGE_SIZE).max(1);
    let page = page.min(pages - 1);
    let start = page.saturating_mul(CONNECTIONS_STATS_CLOSED_PAGE_SIZE);
    let end = start
        .saturating_add(CONNECTIONS_STATS_CLOSED_PAGE_SIZE)
        .min(total);
    ClosedConnectionsPage {
        page,
        pages,
        start,
        end,
    }
}

/// Shared phase tag tone/label used by the Connections statistics view and the
/// first-level Traffic page live tab.
pub(crate) fn traffic_phase_display(lang: Lang, phase: &str) -> (Tone, String) {
    match phase.trim() {
        "running" => (
            Tone::Success,
            tr(lang, "聚合运行中", "Engine running").to_string(),
        ),
        "stopped" => (
            Tone::Accent,
            tr(lang, "聚合未运行", "Engine stopped").to_string(),
        ),
        "" => (
            Tone::Neutral,
            tr(lang, "引擎状态未知", "Engine status unknown").to_string(),
        ),
        other => (Tone::Neutral, other.to_string()),
    }
}

/// Localized outbound label used by statistics rankings and closed rows.
pub(crate) fn traffic_outbound_label(lang: Lang, outbound: &str, detail: &str) -> String {
    let outbound = outbound.trim();
    let detail = detail.trim();
    let base = match outbound {
        "aggregation" => tr(lang, "多网卡聚合", "Multi-NIC Aggregation").to_string(),
        "direct" => tr(lang, "直连", "Direct").to_string(),
        "adapter" => tr(lang, "单网卡分流", "Single-NIC routing").to_string(),
        "" => tr(lang, "未知出口", "Unknown egress").to_string(),
        other => other.to_string(),
    };
    if detail.is_empty() || detail == outbound || detail == base {
        if outbound.is_empty() && !detail.is_empty() {
            detail.to_string()
        } else {
            base
        }
    } else if outbound.is_empty() {
        detail.to_string()
    } else {
        format!("{} · {}", base, detail)
    }
}

/// Localized matched-rule label for closed connection rows and rule ranks.
pub(crate) fn traffic_rule_label(lang: Lang, matched_by: &str, matched_rule: &str) -> String {
    let by = matched_by.trim();
    let rule = matched_rule.trim();
    match by {
        "default" => tr(lang, "默认规则", "Default rule").to_string(),
        "rule" => {
            if rule.is_empty() {
                tr(lang, "规则", "Rule").to_string()
            } else {
                format!("{} {}", tr(lang, "规则", "Rule"), rule)
            }
        }
        "rule_set" => {
            if rule.is_empty() {
                tr(lang, "规则集", "Rule set").to_string()
            } else {
                format!("{} {}", tr(lang, "规则集", "Rule set"), rule)
            }
        }
        "" => {
            if rule.is_empty() {
                tr(lang, "默认规则", "Default rule").to_string()
            } else {
                rule.to_string()
            }
        }
        other => {
            if rule.is_empty() {
                other.to_string()
            } else {
                format!("{} {}", other, rule)
            }
        }
    }
}

/// Localized rule-set display label shared by rule statistics and connection
/// attribution so both match the Rule Sets page naming.
fn traffic_rule_set_label(lang: Lang, name: &str, id: &str) -> String {
    let name = name.trim();
    let display = if !name.is_empty() { name } else { id.trim() };
    if display.is_empty() {
        return tr(lang, "规则集", "Rule set").to_string();
    }
    match lang {
        Lang::Zh => format!("规则集「{display}」"),
        Lang::En => format!("Rule set \"{display}\""),
    }
}

/// Metrics for the selected rule-hit scope (session or today).
pub(crate) fn traffic_rule_metrics(
    stat: &TrafficRuleStat,
    scope: TrafficRuleScope,
) -> &TrafficRuleMetrics {
    match scope {
        TrafficRuleScope::Session => &stat.session,
        TrafficRuleScope::Today => &stat.today,
    }
}

/// Total bytes for one rule metric, tolerating a missing precomputed total.
pub(crate) fn traffic_rule_metric_total(metrics: &TrafficRuleMetrics) -> i64 {
    metrics
        .total_bytes
        .max(metrics.upload_bytes.saturating_add(metrics.download_bytes))
}

/// Primary localized label for one configured manual rule, rule set or the
/// default egress.
pub(crate) fn traffic_rule_stat_primary(lang: Lang, stat: &TrafficRuleStat) -> String {
    match stat.kind.trim() {
        "manual_rule" => {
            let index = stat.rule_index.max(0);
            if index > 0 {
                match lang {
                    Lang::Zh => format!("手动规则 #{index}"),
                    Lang::En => format!("Manual rule #{index}"),
                }
            } else if !stat.description.trim().is_empty() {
                stat.description.trim().to_string()
            } else {
                tr(lang, "手动规则", "Manual rule").to_string()
            }
        }
        "rule_set" => traffic_rule_set_label(lang, &stat.rule_set_name, &stat.rule_set_id),
        "default" => tr(lang, "默认规则", "Default rule").to_string(),
        _ => {
            let description = stat.description.trim();
            if description.is_empty() {
                tr(lang, "规则", "Rule").to_string()
            } else {
                description.to_string()
            }
        }
    }
}

/// Secondary line for one rule-hit row: matched value and resolved egress.
pub(crate) fn traffic_rule_stat_detail(
    lang: Lang,
    stat: &TrafficRuleStat,
    outbounds: &[Outbound],
) -> String {
    let outbound = routing_outbound_display(lang, &stat.outbound, outbounds);
    match stat.kind.trim() {
        "manual_rule" => {
            let value = stat.value.trim();
            if value.is_empty() {
                outbound
            } else {
                let kind = routing_match_kind_label(lang, &stat.match_type);
                format!("{kind} {value} · {outbound}")
            }
        }
        _ => outbound,
    }
}

/// Config/hit badge for a rule row: disabled and unavailable rules keep their
/// state, while an enabled rule without hits is explicitly marked as unhit.
pub(crate) fn traffic_rule_stat_status_label(
    lang: Lang,
    stat: &TrafficRuleStat,
    scope: TrafficRuleScope,
) -> String {
    match stat.status.trim() {
        "disabled" => tr(lang, "已禁用", "Disabled").to_string(),
        "unavailable" => {
            let reason = stat.status_reason.trim();
            if reason.is_empty() {
                tr(lang, "不可用", "Unavailable").to_string()
            } else {
                format!(
                    "{} · {}",
                    tr(lang, "不可用", "Unavailable"),
                    routing_test_issue_reason_label(lang, reason)
                )
            }
        }
        _ if traffic_rule_metrics(stat, scope).hits <= 0 => {
            tr(lang, "未命中", "No hits").to_string()
        }
        _ => String::new(),
    }
}

pub(crate) fn traffic_rule_stat_status_tone(stat: &TrafficRuleStat) -> Tone {
    match stat.status.trim() {
        "unavailable" => Tone::Warning,
        _ => Tone::Neutral,
    }
}

/// Returns rule-stat indices sorted by the selected metric descending while
/// preserving configured catalog order for ties.
pub(crate) fn traffic_rule_stat_order(
    stats: &[TrafficRuleStat],
    scope: TrafficRuleScope,
    sort: TrafficRuleSort,
) -> Vec<usize> {
    let mut indices: Vec<usize> = (0..stats.len()).collect();
    indices.sort_by(|&left, &right| {
        let left_metrics = traffic_rule_metrics(&stats[left], scope);
        let right_metrics = traffic_rule_metrics(&stats[right], scope);
        let left_total = traffic_rule_metric_total(left_metrics);
        let right_total = traffic_rule_metric_total(right_metrics);
        let by_metric = match sort {
            TrafficRuleSort::Hits => right_metrics.hits.cmp(&left_metrics.hits),
            TrafficRuleSort::Traffic => right_total.cmp(&left_total),
        };
        by_metric
            .then_with(|| right_total.cmp(&left_total))
            .then_with(|| right_metrics.hits.cmp(&left_metrics.hits))
            .then_with(|| left.cmp(&right))
    });
    indices
}

/// Primary label for a structured connection attribution.
pub(crate) fn traffic_attribution_label(lang: Lang, attr: &TrafficRuleAttribution) -> String {
    match attr.matched_by.trim() {
        "rule" => {
            let index = attr.rule_index.max(0);
            if index > 0 {
                match lang {
                    Lang::Zh => format!("手动规则 #{index}"),
                    Lang::En => format!("Manual rule #{index}"),
                }
            } else if !attr.description.trim().is_empty() {
                attr.description.trim().to_string()
            } else {
                tr(lang, "手动规则", "Manual rule").to_string()
            }
        }
        "rule_set" => traffic_rule_set_label(lang, &attr.rule_set_name, &attr.rule_set_id),
        "default" => tr(lang, "默认规则", "Default rule").to_string(),
        "" => String::new(),
        _ => {
            let description = attr.description.trim();
            if description.is_empty() {
                attr.matched_by.trim().to_string()
            } else {
                description.to_string()
            }
        }
    }
}

/// Secondary attribution line: matched rule value or rule-set hit entry plus
/// the resolved outbound.
pub(crate) fn traffic_attribution_detail(
    lang: Lang,
    attr: &TrafficRuleAttribution,
    outbounds: &[Outbound],
) -> String {
    let outbound = routing_outbound_display(lang, &attr.outbound, outbounds);
    match attr.matched_by.trim() {
        "rule" => {
            let value = attr.value.trim();
            if value.is_empty() {
                outbound
            } else {
                let kind = routing_match_kind_label(lang, &attr.match_type);
                format!("{kind} {value} · {outbound}")
            }
        }
        "rule_set" => {
            let value = attr.rule_set_entry_value.trim();
            if value.is_empty() {
                outbound
            } else {
                let kind = attr.rule_set_entry_kind.trim();
                let kind_label = if kind.is_empty() {
                    tr(lang, "命中条目", "Entry").to_string()
                } else {
                    routing_test_entry_kind_label(lang, kind)
                };
                format!("{kind_label} {value} · {outbound}")
            }
        }
        _ => outbound,
    }
}

/// Tooltip lines for an active connection's structured attribution.
pub(crate) fn traffic_attribution_tooltip(lang: Lang, attr: &TrafficRuleAttribution) -> String {
    let mut lines = Vec::new();
    let label = traffic_attribution_label(lang, attr);
    if !label.is_empty() {
        lines.push(label);
    }
    match attr.matched_by.trim() {
        "rule" => {
            let description = attr.description.trim();
            let value = attr.value.trim();
            if !value.is_empty() {
                lines.push(format!(
                    "{} {}",
                    routing_match_kind_label(lang, &attr.match_type),
                    value
                ));
            }
            if !description.is_empty() && !lines.iter().any(|line| line == description) {
                lines.push(description.to_string());
            }
        }
        "rule_set" => {
            let value = attr.rule_set_entry_value.trim();
            if !value.is_empty() {
                let kind = attr.rule_set_entry_kind.trim();
                let kind_label = if kind.is_empty() {
                    tr(lang, "命中条目", "Entry").to_string()
                } else {
                    routing_test_entry_kind_label(lang, kind)
                };
                lines.push(format!("{kind_label} {value}"));
            }
        }
        _ => {}
    }
    lines.join("\n")
}

/// Rule label for a closed connection row: prefer structured attribution and
/// fall back to legacy matched_by/matched_rule metadata.
pub(crate) fn traffic_closed_rule_label(
    lang: Lang,
    connection: &TrafficClosedConnection,
) -> String {
    match connection.rule_attribution.as_ref() {
        Some(attr) => {
            let label = traffic_attribution_label(lang, attr);
            if !label.is_empty() {
                return label;
            }
            traffic_rule_label(lang, &connection.matched_by, &connection.matched_rule)
        }
        None => traffic_rule_label(lang, &connection.matched_by, &connection.matched_rule),
    }
}

/// Primary label for one ranking row. Rules show their technical label when
/// present and fall back to the localized kind/default label.
pub(crate) fn traffic_rank_primary(
    lang: Lang,
    kind: TrafficRankKind,
    item: &TrafficRankItem,
) -> String {
    match kind {
        TrafficRankKind::Domain => {
            let key = item.key.trim();
            if key.is_empty() {
                tr(lang, "未知域名", "Unknown domain").to_string()
            } else {
                key.to_string()
            }
        }
        TrafficRankKind::Process => {
            let key = item.key.trim();
            if key.is_empty() {
                tr(lang, "未知进程", "Unknown process").to_string()
            } else {
                key.to_string()
            }
        }
        TrafficRankKind::Outbound => traffic_outbound_label(lang, &item.key, &item.detail),
        TrafficRankKind::Rule => {
            let label = item.label.trim();
            if !label.is_empty() {
                label.to_string()
            } else {
                traffic_rule_label(lang, &item.key, "")
            }
        }
    }
}

/// Secondary label for a ranking row; rule rows keep the kind context when the
/// primary label is the technical rule text.
pub(crate) fn traffic_rank_detail(
    lang: Lang,
    kind: TrafficRankKind,
    item: &TrafficRankItem,
) -> String {
    if kind == TrafficRankKind::Rule && !item.label.trim().is_empty() {
        match item.key.trim() {
            "rule_set" => tr(lang, "规则集", "Rule set").to_string(),
            "rule" => tr(lang, "规则", "Rule").to_string(),
            _ => String::new(),
        }
    } else {
        String::new()
    }
}

pub(crate) fn traffic_rank_total(item: &TrafficRankItem) -> i64 {
    if item.total_bytes > 0 {
        item.total_bytes
    } else {
        item.upload_bytes.saturating_add(item.download_bytes)
    }
}

pub(crate) fn traffic_rank_tooltip(
    lang: Lang,
    kind: TrafficRankKind,
    item: &TrafficRankItem,
    primary: &str,
    detail: &str,
) -> String {
    let mut lines = Vec::new();
    if detail.is_empty() {
        lines.push(primary.to_string());
    } else {
        lines.push(format!("{} · {}", primary, detail));
    }
    if kind == TrafficRankKind::Rule {
        let full = traffic_rule_label(lang, &item.key, &item.label);
        if !full.is_empty() && full != primary {
            lines.push(full);
        }
    }
    lines.push(format!(
        "{} {}",
        item.connections,
        tr(lang, "条连接", "connections")
    ));
    lines.push(format!(
        "{} {} · {} {} · {} {}",
        tr(lang, "上行", "Up"),
        format_connection_bytes(item.upload_bytes),
        tr(lang, "下行", "Down"),
        format_connection_bytes(item.download_bytes),
        tr(lang, "合计", "Total"),
        format_connection_bytes(traffic_rank_total(item))
    ));
    lines.join("\n")
}

/// Closed connection timing: (duration, local time range, full datetime range).
pub(crate) fn traffic_closed_time_range(
    connection: &TrafficClosedConnection,
    lang: Lang,
) -> (String, String, String) {
    let started_seconds = parse_rfc3339_seconds(&connection.started_at);
    let ended_seconds = parse_rfc3339_seconds(&connection.ended_at);
    let started_ms = started_seconds.map(|seconds| seconds * 1000);
    let ended_ms = ended_seconds.map(|seconds| seconds * 1000);
    let duration = if connection.duration_ms > 0 {
        format_duration_ms(connection.duration_ms)
    } else if let (Some(started), Some(ended)) = (started_ms, ended_ms) {
        format_duration_ms((ended - started).max(0))
    } else {
        "—".to_string()
    };
    let range = if started_ms.is_some() || ended_ms.is_some() {
        format!(
            "{} → {}",
            format_local_time_ms(started_ms, lang),
            format_local_time_ms(ended_ms, lang)
        )
    } else {
        "—".to_string()
    };
    let full = if started_seconds.is_none() && ended_seconds.is_none() {
        "—".to_string()
    } else {
        let started = started_seconds
            .map(|seconds| format_local_datetime(seconds, lang))
            .unwrap_or_else(|| "—".into());
        let ended = ended_seconds
            .map(|seconds| format_local_datetime(seconds, lang))
            .unwrap_or_else(|| "—".into());
        format!("{} → {}", started, ended)
    };
    (duration, range, full)
}

/// Closed connection destination: primary domain/target/IP plus the secondary
/// remote address or target when it differs from the primary.
pub(crate) fn traffic_closed_destination(
    lang: Lang,
    connection: &TrafficClosedConnection,
) -> (String, String) {
    let domain = connection.domain.trim();
    let target = connection.target.trim();
    let ip = connection.remote_ip.trim();
    let port = connection.remote_port.trim();
    let remote = if !ip.is_empty() && !port.is_empty() {
        format!("{}:{}", ip, port)
    } else if !ip.is_empty() {
        ip.to_string()
    } else {
        String::new()
    };
    let primary = if !domain.is_empty() {
        domain.to_string()
    } else if !target.is_empty() {
        target.to_string()
    } else if !ip.is_empty() {
        ip.to_string()
    } else {
        tr(lang, "未知目标", "Unknown destination").to_string()
    };
    let secondary = if !domain.is_empty() {
        if !remote.is_empty() {
            remote
        } else if !target.is_empty() && target != domain {
            target.to_string()
        } else {
            String::new()
        }
    } else if !target.is_empty() {
        if !remote.is_empty() && remote != target && !target.contains(ip) {
            remote
        } else {
            String::new()
        }
    } else {
        String::new()
    };
    (primary, secondary)
}

pub(crate) fn traffic_closed_client_label(connection: &TrafficClosedConnection) -> String {
    let protocol = connection.protocol.trim().to_uppercase();
    let client = connection.client.trim();
    match (protocol.is_empty(), client.is_empty()) {
        (true, true) => String::new(),
        (false, true) => protocol,
        (true, false) => client.to_string(),
        (false, false) => format!("{} · {}", protocol, client),
    }
}

pub(crate) fn connections_totals_block(
    ui: &mut Ui<'_>,
    lang: Lang,
    title: &str,
    totals: &TrafficTotals,
) {
    let t = ui.theme();
    let up_color = traffic_up_color(&t);
    let down_color = traffic_down_color(&t);
    ui.column().w_fill().gap(6).children(|ui| {
        field_label(ui, title);
        ui.row()
            .w_fill()
            .gap(16)
            .items_end()
            .flex_wrap()
            .children(|ui| {
                metric_cell(
                    ui,
                    MetricCell {
                        icon: Some((IconName::ArrowDown, 13.0)),
                        icon_gap: 5.0,
                        label: tr(lang, "下行", "Down"),
                        value: &format_connection_bytes(totals.download_bytes),
                        value_size: CONNECTIONS_STATS_TOTAL_VALUE_SIZE,
                        color: down_color,
                    },
                );
                metric_cell(
                    ui,
                    MetricCell {
                        icon: Some((IconName::ArrowUp, 13.0)),
                        icon_gap: 5.0,
                        label: tr(lang, "上行", "Up"),
                        value: &format_connection_bytes(totals.upload_bytes),
                        value_size: CONNECTIONS_STATS_TOTAL_VALUE_SIZE,
                        color: up_color,
                    },
                );
                metric_cell(
                    ui,
                    MetricCell {
                        icon: None,
                        icon_gap: 5.0,
                        label: tr(lang, "合计", "Total"),
                        value: &format_connection_bytes(
                            totals
                                .total_bytes
                                .max(totals.upload_bytes.saturating_add(totals.download_bytes)),
                        ),
                        value_size: CONNECTIONS_STATS_TOTAL_VALUE_SIZE,
                        color: t.foreground,
                    },
                );
            });
    });
}

pub(crate) fn connections_rank_group(
    ui: &mut Ui<'_>,
    lang: Lang,
    title: &str,
    kind: TrafficRankKind,
    items: &[TrafficRankItem],
) {
    let t = ui.theme();
    let up_color = traffic_up_color(&t);
    let down_color = traffic_down_color(&t);
    ui.text(title.to_string())
        .text_size(CONNECTIONS_STATS_GROUP_TITLE_SIZE)
        .font_semibold()
        .text_color(t.foreground)
        .selectable();
    ui.row().w_fill().items_center().gap(8).children(|ui| {
        ui.text(tr(lang, "项目", "Item"))
            .w_fill()
            .text_sm()
            .muted()
            .selectable();
        for label in [
            tr(lang, "上行", "Up"),
            tr(lang, "下行", "Down"),
            tr(lang, "合计", "Total"),
        ] {
            ui.text(label)
                .w(CONNECTIONS_STATS_RANK_METRIC_WIDTH)
                .text_sm()
                .muted()
                .text_align(Align::End)
                .truncate()
                .selectable();
        }
    });
    if items.is_empty() {
        ui.text(tr(lang, "暂无数据", "No data"))
            .text_sm()
            .muted()
            .selectable();
        return;
    }
    for item in items {
        let primary = traffic_rank_primary(lang, kind, item);
        let detail = traffic_rank_detail(lang, kind, item);
        let tooltip = traffic_rank_tooltip(lang, kind, item, &primary, &detail);
        let total_bytes = traffic_rank_total(item);
        let (_, response) = ui
            .row()
            .w_fill()
            .items_center()
            .gap(8)
            .px(4)
            .py(4)
            .rounded(NOTICE_RADIUS)
            .hover(move |style| style.bg(t.muted.alpha(0.45)))
            .children_with_response(|ui| {
                ui.column().w_fill().gap(1).children(|ui| {
                    ui.text(primary).font_medium().truncate();
                    if !detail.is_empty() {
                        ui.text(detail).text_sm().muted().truncate();
                    }
                });
                ui.text(format_connection_bytes(item.upload_bytes))
                    .w(CONNECTIONS_STATS_RANK_METRIC_WIDTH)
                    .text_sm()
                    .tabular_nums(true)
                    .text_color(up_color)
                    .text_align(Align::End)
                    .truncate();
                ui.text(format_connection_bytes(item.download_bytes))
                    .w(CONNECTIONS_STATS_RANK_METRIC_WIDTH)
                    .text_sm()
                    .tabular_nums(true)
                    .text_color(down_color)
                    .text_align(Align::End)
                    .truncate();
                ui.text(format_connection_bytes(total_bytes))
                    .w(CONNECTIONS_STATS_RANK_METRIC_WIDTH)
                    .text_sm()
                    .font_medium()
                    .tabular_nums(true)
                    .text_color(t.foreground)
                    .text_align(Align::End)
                    .truncate();
            });
        ui.tooltip(&response, tooltip);
    }
}

fn connections_rule_group(
    ui: &mut Ui<'_>,
    lang: Lang,
    stats: &[TrafficRuleStat],
    scope: TrafficRuleScope,
    sort: TrafficRuleSort,
    outbounds: &[Outbound],
) {
    let t = ui.theme();
    let up_color = traffic_up_color(&t);
    let down_color = traffic_down_color(&t);
    ui.row().w_fill().items_center().gap(8).children(|ui| {
        ui.text(tr(lang, "项目", "Item"))
            .w_fill()
            .text_sm()
            .muted()
            .selectable();
        for label in [
            tr(lang, "命中", "Hits"),
            tr(lang, "上行", "Up"),
            tr(lang, "下行", "Down"),
            tr(lang, "合计", "Total"),
        ] {
            ui.text(label)
                .w(CONNECTIONS_STATS_RANK_METRIC_WIDTH)
                .text_sm()
                .muted()
                .text_align(Align::End)
                .truncate()
                .selectable();
        }
    });
    if stats.is_empty() {
        ui.text(tr(lang, "暂无规则", "No rules configured"))
            .text_sm()
            .muted()
            .selectable();
        return;
    }
    for index in traffic_rule_stat_order(stats, scope, sort) {
        let stat = &stats[index];
        let metrics = traffic_rule_metrics(stat, scope);
        let total = traffic_rule_metric_total(metrics);
        let primary = traffic_rule_stat_primary(lang, stat);
        let detail = traffic_rule_stat_detail(lang, stat, outbounds);
        let status_label = traffic_rule_stat_status_label(lang, stat, scope);
        let mut tooltip_lines = vec![if detail.is_empty() {
            primary.clone()
        } else {
            format!("{} · {}", primary, detail)
        }];
        let description = stat.description.trim();
        if !description.is_empty() && description != primary && description != detail {
            tooltip_lines.push(description.to_string());
        }
        if !status_label.is_empty() {
            tooltip_lines.push(status_label.clone());
        }
        tooltip_lines.push(format!(
            "{} {} · {} {} · {} {} · {} {}",
            tr(lang, "命中", "Hits"),
            metrics.hits,
            tr(lang, "上行", "Up"),
            format_connection_bytes(metrics.upload_bytes),
            tr(lang, "下行", "Down"),
            format_connection_bytes(metrics.download_bytes),
            tr(lang, "合计", "Total"),
            format_connection_bytes(total)
        ));
        let tooltip = tooltip_lines.join("\n");
        let (_, response) = ui
            .row()
            .w_fill()
            .items_center()
            .gap(8)
            .px(4)
            .py(4)
            .rounded(NOTICE_RADIUS)
            .hover(move |style| style.bg(t.muted.alpha(0.45)))
            .children_with_response(|ui| {
                ui.column().w_fill().gap(1).children(|ui| {
                    ui.row().w_fill().items_center().gap(6).children(|ui| {
                        ui.text(primary.clone()).font_medium().truncate();
                    });
                    if !detail.is_empty() || !status_label.is_empty() {
                        ui.row()
                            .w_fill()
                            .items_center()
                            .gap(6)
                            .flex_wrap()
                            .children(|ui| {
                                if !detail.is_empty() {
                                    ui.text(detail.clone()).text_sm().muted().truncate();
                                }
                                if !status_label.is_empty() {
                                    tag(ui, &status_label, traffic_rule_stat_status_tone(stat));
                                }
                            });
                    }
                });
                ui.text(metrics.hits.to_string())
                    .w(CONNECTIONS_STATS_RANK_METRIC_WIDTH)
                    .text_sm()
                    .font_medium()
                    .tabular_nums(true)
                    .text_color(t.foreground)
                    .text_align(Align::End)
                    .truncate();
                ui.text(format_connection_bytes(metrics.upload_bytes))
                    .w(CONNECTIONS_STATS_RANK_METRIC_WIDTH)
                    .text_sm()
                    .tabular_nums(true)
                    .text_color(up_color)
                    .text_align(Align::End)
                    .truncate();
                ui.text(format_connection_bytes(metrics.download_bytes))
                    .w(CONNECTIONS_STATS_RANK_METRIC_WIDTH)
                    .text_sm()
                    .tabular_nums(true)
                    .text_color(down_color)
                    .text_align(Align::End)
                    .truncate();
                ui.text(format_connection_bytes(total))
                    .w(CONNECTIONS_STATS_RANK_METRIC_WIDTH)
                    .text_sm()
                    .font_medium()
                    .tabular_nums(true)
                    .text_color(t.foreground)
                    .text_align(Align::End)
                    .truncate();
            });
        ui.tooltip(&response, tooltip);
    }
}

pub(crate) fn connections_closed_row(
    ui: &mut Ui<'_>,
    lang: Lang,
    connection: &TrafficClosedConnection,
    outbounds: &[Outbound],
    up_color: Color,
    down_color: Color,
) {
    let t = ui.theme();
    let process = if connection.process.trim().is_empty() {
        tr(lang, "未知进程", "Unknown process").to_string()
    } else {
        connection.process.trim().to_string()
    };
    let client_line = traffic_closed_client_label(connection);
    let (destination, destination_secondary) = traffic_closed_destination(lang, connection);
    let outbound_detail = if connection.outbound_detail.trim().is_empty()
        && connection.outbound.trim() == "adapter"
    {
        connection.adapter.as_str()
    } else {
        connection.outbound_detail.as_str()
    };
    let outbound = traffic_outbound_label(lang, &connection.outbound, outbound_detail);
    let rule = traffic_closed_rule_label(lang, connection);
    let policy = if outbound == rule || outbound.is_empty() {
        rule.clone()
    } else {
        format!("{} · {}", outbound, rule)
    };
    let (duration, range, full_time) = traffic_closed_time_range(connection, lang);
    let mut tooltip_lines = vec![if destination_secondary.is_empty() {
        destination.clone()
    } else {
        format!("{} · {}", destination, destination_secondary)
    }];
    tooltip_lines.push(if client_line.is_empty() {
        process.clone()
    } else {
        format!("{} · {}", process, client_line)
    });
    tooltip_lines.push(policy.clone());
    if let Some(attr) = connection.rule_attribution.as_ref() {
        let detail = traffic_attribution_detail(lang, attr, outbounds);
        if !detail.is_empty() && !policy.contains(&detail) {
            tooltip_lines.push(detail);
        }
    }
    tooltip_lines.push(format!("{}: {}", tr(lang, "时长", "Duration"), duration));
    if full_time != "—" {
        tooltip_lines.push(format!("{}: {}", tr(lang, "时间", "Time"), full_time));
    }
    tooltip_lines.push(format!(
        "{} {} · {} {}",
        tr(lang, "上行", "Up"),
        format_connection_bytes(connection.bytes_up),
        tr(lang, "下行", "Down"),
        format_connection_bytes(connection.bytes_down)
    ));
    let tooltip = tooltip_lines.join("\n");
    let (_, response) = ui
        .row()
        .w_fill()
        .items_center()
        .gap(10)
        .px(4)
        .py(5)
        .rounded(NOTICE_RADIUS)
        .hover(move |style| style.bg(t.muted.alpha(0.45)))
        .children_with_response(|ui| {
            ui.column()
                .w(CONNECTIONS_STATS_CLOSED_PROCESS_WIDTH)
                .gap(1)
                .children(|ui| {
                    ui.text(process.clone())
                        .font_medium()
                        .truncate()
                        .tooltip(process.clone());
                    if !client_line.is_empty() {
                        ui.text(client_line.clone())
                            .text_sm()
                            .muted()
                            .truncate()
                            .tooltip(client_line.clone());
                    }
                });
            ui.column().w_fill().gap(1).children(|ui| {
                ui.text(destination.clone())
                    .font_medium()
                    .truncate()
                    .tooltip(destination.clone());
                ui.text(policy.clone())
                    .text_sm()
                    .muted()
                    .truncate()
                    .tooltip(policy.clone());
            });
            ui.row()
                .w(CONNECTIONS_STATS_CLOSED_BYTES_WIDTH)
                .items_center()
                .justify_end()
                .gap(8)
                .children(|ui| {
                    ui.text(format!(
                        "↑ {}",
                        format_connection_bytes(connection.bytes_up)
                    ))
                    .text_sm()
                    .tabular_nums(true)
                    .text_color(up_color);
                    ui.text(format!(
                        "↓ {}",
                        format_connection_bytes(connection.bytes_down)
                    ))
                    .text_sm()
                    .tabular_nums(true)
                    .text_color(down_color);
                });
            ui.column()
                .w(CONNECTIONS_STATS_CLOSED_TIME_WIDTH)
                .items_end()
                .gap(1)
                .children(|ui| {
                    ui.text(duration.clone())
                        .font_medium()
                        .tabular_nums(true)
                        .tooltip(duration.clone());
                    ui.text(range.clone())
                        .text_sm()
                        .muted()
                        .tabular_nums(true)
                        .truncate()
                        .tooltip(range.clone());
                });
        });
    ui.tooltip(&response, tooltip);
}

impl UiApp {
    pub(crate) fn connections_statistics_view(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let (snapshot, has_snapshot, loading, load_error, current_page, rule_scope, rule_sort) = {
            let stats = &self.connections_ui.stats;
            (
                stats.snapshot.clone(),
                stats.has_snapshot,
                stats.loading,
                !stats.error.is_empty(),
                stats.page,
                stats.rule_scope,
                stats.rule_sort,
            )
        };
        let outbounds = self.routing_ui.outbounds.clone();
        let columns = connections_stats_columns(ui.available_width());

        if !has_snapshot {
            if load_error {
                notice(
                    ui,
                    Tone::Warning,
                    None,
                    tr(
                        lang,
                        "无法读取流量统计。点击“刷新”重试。",
                        "Unable to load traffic statistics. Select Refresh to retry.",
                    ),
                );
            }
            if loading {
                loading_row(ui, lang, self.animations_enabled());
            } else {
                empty_state(
                    ui,
                    IconName::Plug,
                    tr(lang, "流量统计暂不可用", "Traffic statistics unavailable"),
                    tr(
                        lang,
                        "请刷新重试；读取失败不代表引擎已停止。",
                        "Refresh to retry; a failed read does not mean the engine has stopped.",
                    ),
                );
            }
            return;
        }
        if load_error {
            notice(
                ui,
                Tone::Warning,
                None,
                tr(
                    lang,
                    "无法刷新流量统计；下方保留最近一次成功采样，数据可能已过期。点击“刷新”重试。",
                    "Unable to refresh traffic statistics; showing the last successful sample, which may be stale. Select Refresh to retry.",
                ),
            );
        }

        let sampled = parse_rfc3339_seconds(&snapshot.sampled_at).map(|seconds| seconds * 1000);
        let (phase_tone, phase_label) = traffic_phase_display(lang, &snapshot.phase);
        group_surface(ui, |ui| {
            ui.row()
                .w_fill()
                .items_center()
                .gap(12)
                .flex_wrap()
                .children(|ui| {
                    tag_selectable(ui, &phase_label, phase_tone);
                    ui.row().items_center().gap(6).children(|ui| {
                        ui.icon(IconName::Plug).size(14);
                        ui.text(snapshot.active_connections.max(0).to_string())
                            .font_semibold()
                            .tabular_nums(true)
                            .selectable();
                        ui.text(tr(lang, "条活动连接", "active"))
                            .text_sm()
                            .muted()
                            .selectable();
                    });
                    ui.text(if snapshot.sampled_at.trim().is_empty() {
                        tr(lang, "等待 Core 遥测", "Waiting for Core telemetry").to_string()
                    } else {
                        format!(
                            "{} {}",
                            tr(lang, "采样于", "Sampled"),
                            format_local_time_ms(sampled, lang)
                        )
                    })
                    .text_sm()
                    .muted()
                    .selectable();
                });
            ui.grid_cols(2).w_fill().gap(14).children(|ui| {
                connections_totals_block(
                    ui,
                    lang,
                    tr(lang, "本次会话", "Session"),
                    &snapshot.session,
                );
                connections_totals_block(ui, lang, tr(lang, "今日累计", "Today"), &snapshot.today);
            });
        });

        let mut new_rule_scope = rule_scope;
        let mut new_rule_sort = rule_sort;
        group_surface(ui, |ui| {
            let t = ui.theme();
            ui.row()
                .w_fill()
                .items_center()
                .justify_between()
                .gap(12)
                .flex_wrap()
                .children(|ui| {
                    ui.row().items_center().gap(6).children(|ui| {
                        ui.icon(IconName::ListOrdered)
                            .size(15)
                            .text_color(t.muted_foreground);
                        ui.text(tr(lang, "规则命中", "Rule hits"))
                            .text_size(CONNECTIONS_STATS_GROUP_TITLE_SIZE)
                            .font_semibold()
                            .text_color(t.foreground)
                            .selectable();
                    });
                    ui.row().items_center().gap(8).flex_wrap().children(|ui| {
                        ui.segmented(&mut new_rule_scope)
                            .aria_label(tr(lang, "统计范围", "Hit scope"))
                            .children(|group| {
                                group.item(
                                    TrafficRuleScope::Session,
                                    tr(lang, "本次会话", "Session"),
                                );
                                group.item(TrafficRuleScope::Today, tr(lang, "今日累计", "Today"));
                            });
                        ui.segmented(&mut new_rule_sort)
                            .aria_label(tr(lang, "规则命中排序", "Sort rule hits"))
                            .children(|group| {
                                group.item(TrafficRuleSort::Hits, tr(lang, "按命中", "Hits"));
                                group.item(TrafficRuleSort::Traffic, tr(lang, "按流量", "Traffic"));
                            });
                    });
                });
            connections_rule_group(
                ui,
                lang,
                &snapshot.rule_stats,
                new_rule_scope,
                new_rule_sort,
                &outbounds,
            );
        });
        if new_rule_scope != self.connections_ui.stats.rule_scope {
            self.connections_ui.stats.rule_scope = new_rule_scope;
        }
        if new_rule_sort != self.connections_ui.stats.rule_sort {
            self.connections_ui.stats.rule_sort = new_rule_sort;
        }

        let rank_groups = [
            (
                tr(lang, "域名排行", "Top domains"),
                TrafficRankKind::Domain,
                snapshot.top_domains.as_slice(),
            ),
            (
                tr(lang, "进程排行", "Top processes"),
                TrafficRankKind::Process,
                snapshot.top_processes.as_slice(),
            ),
            (
                tr(lang, "出口排行", "Top egress"),
                TrafficRankKind::Outbound,
                snapshot.top_outbounds.as_slice(),
            ),
            (
                tr(lang, "规则排行", "Top rules"),
                TrafficRankKind::Rule,
                snapshot.top_rules.as_slice(),
            ),
        ];
        ui.grid_cols(columns).w_fill().gap(10).children(|ui| {
            for (title, kind, items) in rank_groups {
                group_surface(ui, |ui| {
                    connections_rank_group(ui, lang, title, kind, items);
                });
            }
        });

        let bounds = closed_connections_page_bounds(snapshot.recent_closed.len(), current_page);
        let mut new_page = bounds.page;
        group_surface(ui, |ui| {
            let t = ui.theme();
            let up_color = traffic_up_color(&t);
            let down_color = traffic_down_color(&t);
            ui.row().w_fill().items_center().gap(8).children(|ui| {
                ui.icon(IconName::History)
                    .size(15)
                    .text_color(t.muted_foreground);
                ui.text(tr(lang, "最近关闭的连接", "Recent closed connections"))
                    .text_size(CONNECTIONS_STATS_GROUP_TITLE_SIZE)
                    .font_semibold()
                    .text_color(t.foreground)
                    .selectable();
                ui.spacer();
                ui.text(format!(
                    "{} {}",
                    snapshot.recent_closed.len(),
                    tr(lang, "条记录", "records")
                ))
                .text_sm()
                .muted()
                .selectable();
            });
            if snapshot.recent_closed.is_empty() {
                ui.text(tr(lang, "暂无已关闭连接", "No closed connections yet"))
                    .text_sm()
                    .muted()
                    .selectable();
            } else {
                for connection in &snapshot.recent_closed[bounds.start..bounds.end] {
                    connections_closed_row(ui, lang, connection, &outbounds, up_color, down_color);
                }
                if bounds.pages > 1 {
                    let mut page_bound = bounds.page;
                    ui.row().w_fill().justify_center().pt(6).children(|ui| {
                        ui.pagination(&mut page_bound, bounds.pages)
                            .siblings(2)
                            .simple();
                    });
                    new_page = page_bound;
                }
            }
        });
        if new_page != self.connections_ui.stats.page {
            self.connections_ui.stats.page = new_page;
        }
    }
}
