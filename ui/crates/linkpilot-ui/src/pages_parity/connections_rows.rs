//! Grouped connection row and process-group renderers.

use std::collections::HashSet;

use cpui::{IconName, Tone, Ui};

use crate::design::*;
use crate::models::*;
use crate::pages::*;
use crate::util::*;

use super::connections::{connection_match_type_label, CONNECTION_CHILD_INDENT};
use super::connections_stats::{traffic_attribution_label, traffic_attribution_tooltip};

/// Localized "Created …" label for a connection timestamp; Go emits RFC3339
/// with optional fractional seconds and offsets, and missing/invalid values
/// fall back to the localized dash placeholder through `format_local_time_ms`.
pub(super) fn connection_created_label(lang: Lang, started_at: &str) -> String {
    let started_ms = parse_rfc3339_seconds(started_at).map(|seconds| seconds * 1000);
    let started_label = format_local_time_ms(started_ms, lang);
    format_created_at_label(lang, &started_label)
}

pub(super) fn connection_row(
    ui: &mut Ui<'_>,
    lang: Lang,
    connection: &ConnectionView,
    now: i64,
    quick_add: &mut Option<(ConnectionView, &'static str, String)>,
    indent: f32,
) {
    let t = ui.theme();
    let up_color = traffic_up_color(&t);
    let down_color = traffic_down_color(&t);
    let raw_identity = connection_identity_raw(connection);
    let rule_label = connection
        .rule_attribution
        .as_ref()
        .map(|attr| traffic_attribution_label(lang, attr))
        .unwrap_or_default();
    let rule_tooltip = connection
        .rule_attribution
        .as_ref()
        .map(|attr| traffic_attribution_tooltip(lang, attr))
        .unwrap_or_default();
    let identity = if raw_identity.is_empty() {
        tr(lang, "未识别连接", "Unidentified connection").to_string()
    } else {
        raw_identity.clone()
    };
    let source = connection_identity_source(connection, lang);
    let destination = connection_destination_primary(connection);
    let secondary = connection_destination_secondary(connection);
    let policy = connection_policy_label(connection, lang);
    let policy_tone = match connection.outbound.as_str() {
        "direct" => Tone::Success,
        _ => Tone::Accent,
    };
    let egress = if connection.adapter.trim().is_empty() {
        tr(lang, "出口待建立", "Egress pending").to_string()
    } else if lang == Lang::Zh {
        format!("实际出口：{}", connection.adapter)
    } else {
        format!("Actual egress: {}", connection.adapter)
    };
    let (_, response) = ui
        .row()
        .w_fill()
        .items_center()
        .gap(10)
        .px(8)
        .pl(8.0 + indent)
        .py(7)
        .rounded(ROW_RADIUS)
        .hover(move |style| style.bg(t.muted.alpha(0.55)))
        .children_with_response(|ui| {
            ui.column().w(180.0).gap(1).children(|ui| {
                ui.text(identity.clone())
                    .font_semibold()
                    .truncate()
                    .tooltip(identity.clone());
                ui.text(source.clone()).text_sm().muted().truncate();
            });
            ui.column().w_fill().gap(1).children(|ui| {
                ui.text(destination.clone())
                    .font_medium()
                    .truncate()
                    .tooltip(destination.clone());
                ui.text(secondary.clone()).text_sm().muted().truncate();
            });
            ui.column().w(170.0).gap(2).children(|ui| {
                tag(ui, &policy, policy_tone);
                if !rule_label.is_empty() {
                    ui.text(rule_label.clone())
                        .text_sm()
                        .font_medium()
                        .truncate()
                        .tooltip(rule_tooltip.clone());
                }
                ui.text(egress.clone())
                    .text_sm()
                    .muted()
                    .truncate()
                    .tooltip(egress.clone());
            });
            ui.column().w(110.0).gap(1).children(|ui| {
                ui.row().items_center().gap(4).children(|ui| {
                    ui.icon(IconName::ArrowUp).size(12).text_color(up_color);
                    ui.text(format_connection_bytes(connection.bytes_up))
                        .text_sm()
                        .tabular_nums(true)
                        .text_color(up_color);
                });
                ui.row().items_center().gap(4).children(|ui| {
                    ui.icon(IconName::ArrowDown).size(12).text_color(down_color);
                    ui.text(format_connection_bytes(connection.bytes_down))
                        .text_sm()
                        .tabular_nums(true)
                        .text_color(down_color);
                });
            });
            ui.column().w(210.0).gap(1).children(|ui| {
                ui.text(format_connection_duration(&connection.started_at, now))
                    .font_medium()
                    .tabular_nums(true);
                ui.text(connection_created_label(lang, &connection.started_at))
                    .text_sm()
                    .muted()
                    .tabular_nums(true);
            });
        });
    ui.tooltip(
        &response,
        tr(
            lang,
            "右键可快速添加分流规则",
            "Right-click to quickly add a routing rule",
        ),
    );
    let candidates = connection_rule_candidates(connection);
    if !candidates.is_empty() {
        ui.context_menu(&response).children(|ui| {
            ui.menu_label(tr(lang, "快速添加分流规则", "Quick add routing rule"));
            for (match_type, value) in candidates {
                let icon = match match_type {
                    "process" => IconName::Modules,
                    "domain" => IconName::Globe,
                    _ => IconName::Plug,
                };
                let label = format!(
                    "{}{}",
                    tr(lang, "按", "Add by "),
                    connection_match_type_label(lang, match_type)
                );
                if ui
                    .menu_item(label)
                    .icon(icon)
                    .description(value.clone())
                    .clicked()
                {
                    *quick_add = Some((connection.clone(), match_type, value));
                }
            }
        });
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_process_group(
    ui: &mut Ui<'_>,
    lang: Lang,
    group: &ProcessConnectionGroup,
    group_key: &str,
    expanded: &mut HashSet<String>,
    toggled: &mut Option<String>,
    now: i64,
    quick_add: &mut Option<(ConnectionView, &'static str, String)>,
) {
    if group.connections.len() == 1 {
        connection_row(ui, lang, &group.connections[0], now, quick_add, 0.0);
        return;
    }
    let is_expanded = expanded.contains(group_key);
    let t = ui.theme();
    let up_color = traffic_up_color(&t);
    let down_color = traffic_down_color(&t);
    let process = if group.summary.process.trim().is_empty() {
        tr(lang, "未识别连接", "Unidentified connection").to_string()
    } else {
        group.summary.process.clone()
    };
    let mut distinct_targets: Vec<String> = Vec::new();
    let mut protocols: Vec<String> = Vec::new();
    let mut policy_labels: Vec<String> = Vec::new();
    let mut adapters: Vec<String> = Vec::new();
    let mut policy_tones: Vec<Tone> = Vec::new();
    for connection in &group.connections {
        for value in [
            connection_destination_primary(connection),
            connection.remote_ip.clone(),
            connection.target.clone(),
        ] {
            if !value.trim().is_empty() && value != "-" && !distinct_targets.contains(&value) {
                distinct_targets.push(value);
            }
        }
        let protocol = connection.protocol.trim().to_uppercase();
        if !protocol.is_empty() && !protocols.contains(&protocol) {
            protocols.push(protocol);
        }
        let label = connection_policy_label(connection, lang);
        if !policy_labels.contains(&label) {
            policy_labels.push(label);
            policy_tones.push(match connection.outbound.as_str() {
                "direct" => Tone::Success,
                _ => Tone::Accent,
            });
        }
        if !connection.adapter.trim().is_empty() && !adapters.contains(&connection.adapter) {
            adapters.push(connection.adapter.clone());
        }
    }
    let (_, response) = ui
        .row()
        .w_fill()
        .items_center()
        .gap(10)
        .px(8)
        .py(7)
        .rounded(ROW_RADIUS)
        .hover(move |style| style.bg(t.muted.alpha(0.55)))
        .children_with_response(|ui| {
            ui.row().w(180.0).items_center().gap(6).children(|ui| {
                ui.icon(if is_expanded {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .size(14);
                ui.icon(IconName::Modules).size(14);
                ui.column().gap(1).children(|ui| {
                    ui.text(process.clone())
                        .font_semibold()
                        .truncate()
                        .tooltip(process.clone());
                    ui.text(format!(
                        "{} {} · {}",
                        group.connections.len(),
                        tr(lang, "条连接", "connections"),
                        if is_expanded {
                            tr(lang, "点击收起", "Collapse")
                        } else {
                            tr(lang, "点击展开", "Expand")
                        }
                    ))
                    .text_sm()
                    .muted();
                });
            });
            ui.column().w_fill().gap(1).children(|ui| {
                ui.text(format!(
                    "{} {}",
                    distinct_targets.len(),
                    tr(lang, "个目标", "destinations")
                ))
                .font_medium();
                ui.text(protocols.join(" / ")).text_sm().muted();
            });
            ui.column().w(170.0).gap(2).children(|ui| {
                if policy_labels.len() == 1 {
                    tag(ui, &policy_labels[0], policy_tones[0]);
                } else {
                    tag(
                        ui,
                        &format!(
                            "{} {}",
                            policy_labels.len(),
                            tr(lang, "种出口策略", "egress policies")
                        ),
                        Tone::Accent,
                    );
                }
                let adapter_text = if adapters.is_empty() {
                    tr(lang, "出口待建立", "Egress pending").to_string()
                } else {
                    adapters.join(" / ")
                };
                ui.text(adapter_text.clone())
                    .text_sm()
                    .muted()
                    .truncate()
                    .tooltip(adapter_text);
            });
            ui.column().w(110.0).gap(1).children(|ui| {
                ui.row().items_center().gap(4).children(|ui| {
                    ui.icon(IconName::ArrowUp).size(12).text_color(up_color);
                    ui.text(format_connection_bytes(group.summary.bytes_up))
                        .text_sm()
                        .tabular_nums(true)
                        .text_color(up_color);
                });
                ui.row().items_center().gap(4).children(|ui| {
                    ui.icon(IconName::ArrowDown).size(12).text_color(down_color);
                    ui.text(format_connection_bytes(group.summary.bytes_down))
                        .text_sm()
                        .tabular_nums(true)
                        .text_color(down_color);
                });
            });
            ui.column().w(210.0).gap(1).children(|ui| {
                ui.text(format_connection_duration(&group.summary.started_at, now))
                    .font_medium()
                    .tabular_nums(true);
                ui.text(connection_created_label(lang, &group.summary.started_at))
                    .text_sm()
                    .muted()
                    .tabular_nums(true)
                    .tooltip(tr(
                        lang,
                        "最长连接的创建时间",
                        "Created time of the longest connection",
                    ));
            });
        });
    if response.clicked() {
        *toggled = Some(group_key.to_string());
    }
    if is_expanded {
        for connection in &group.connections {
            connection_row(
                ui,
                lang,
                connection,
                now,
                quick_add,
                CONNECTION_CHILD_INDENT,
            );
        }
    }
}
