//! HypoMux parity renderers for Connections, Routing and Rule Sets.
//!
//! State and mutations live in the root `UiApp`; these renderers snapshot what
//! they need, collect user intents while drawing, and apply them after the
//! closures release their borrows.

use std::collections::HashSet;

use cpui::{IconName, TableColumn, Tone, Ui};
use linkpilot_ipc::Outbound;

use crate::design::*;
use crate::models::*;
use crate::pages::*;
use crate::util::*;
use crate::{ConnectionSortKey, DraftRoutingRule, UiApp};

/// Left inset for expanded child connection rows below a flush group header.
pub(crate) const CONNECTION_CHILD_INDENT: f32 = 20.0;

fn connection_match_type_label(lang: Lang, match_type: &str) -> &'static str {
    match match_type {
        "process" => tr(lang, "进程", "Process"),
        "domain" => tr(lang, "域名", "Domain"),
        _ => "IP",
    }
}

fn connection_sort_label(lang: Lang, key: ConnectionSortKey) -> &'static str {
    match key {
        ConnectionSortKey::Process => tr(lang, "进程", "Process"),
        ConnectionSortKey::Destination => tr(lang, "目标", "Destination"),
        ConnectionSortKey::Policy => tr(lang, "出口策略", "Egress policy"),
        ConnectionSortKey::Traffic => tr(lang, "流量", "Traffic"),
        ConnectionSortKey::Duration => tr(lang, "时长", "Duration"),
    }
}

fn connection_outbound_options(lang: Lang, has_adapter: bool) -> Vec<(String, String)> {
    let mut options = vec![
        (
            "all".to_string(),
            tr(lang, "全部出口", "All egress").to_string(),
        ),
        (
            "aggregation".to_string(),
            tr(lang, "多网卡聚合", "Aggregated").to_string(),
        ),
        ("direct".to_string(), tr(lang, "直连", "Direct").to_string()),
    ];
    if has_adapter {
        options.push((
            "adapter".to_string(),
            tr(lang, "单网卡分流", "Single-NIC routing").to_string(),
        ));
    }
    options
}

impl UiApp {
    pub(crate) fn page_connections(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let snapshot = self.connections_ui.snapshot.clone();
        let has_snapshot = self.connections_ui.has_snapshot;
        let load_error = self.connections_ui.load_error;
        let loading = self.connections_ui.loading;
        let refreshing = self.connections_ui.refreshing;
        let live = self.connections_ui.live;
        let query = self.connections_ui.query.clone();
        let page = self.connections_ui.page;
        let group_processes = self.connections_ui.group_processes;
        let mut expanded = self.connections_ui.expanded_processes.clone();
        let outbound_filter = self.connections_ui.outbound_filter.clone();
        let adapter_filter = self.connections_ui.adapter_filter.clone();
        let sort = self.connections_ui.sort;
        let now = now_ms();
        let total = snapshot.connections.len();
        let grouped_by_adapter = !adapter_filter.trim().is_empty();
        let filtered = select_connections(
            &snapshot.connections,
            &query,
            &outbound_filter,
            &adapter_filter,
            sort,
        );
        let filtered_count = filtered.len();
        let pages = filtered_count.div_ceil(PAGE_SIZE_CONNECTIONS);
        let current_page = page.min(pages.saturating_sub(1));
        if self.connections_ui.page != current_page {
            self.connections_ui.page = current_page;
        }
        let page_start = current_page * PAGE_SIZE_CONNECTIONS;
        let page_items: Vec<ConnectionView> = filtered
            .iter()
            .skip(page_start)
            .take(PAGE_SIZE_CONNECTIONS)
            .cloned()
            .collect();
        let has_adapter_connections = snapshot
            .connections
            .iter()
            .any(|connection| connection.outbound == "adapter");

        let mut new_query = query.clone();
        let mut new_live = live;
        let mut refresh_clicked = false;
        page_header_with(ui, lang, Page::Connections, |ui| {
            ui.text_input(&mut new_query)
                .placeholder(tr(
                    lang,
                    "搜索进程、域名、IP 或网卡",
                    "Search process, domain, IP, or adapter",
                ))
                .icon(IconName::Search)
                .clearable()
                .w(260.0)
                .aria_label(tr(lang, "搜索活动连接", "Search active connections"));
            ui.switch(&mut new_live, tr(lang, "实时刷新", "Live"));
            if ui
                .button(tr(lang, "刷新", "Refresh"))
                .outline()
                .icon(IconName::Refresh)
                .loading(refreshing)
                .disabled(refreshing)
                .clicked()
            {
                refresh_clicked = true;
            }
        });
        if new_query != self.connections_ui.query {
            self.connections_ui.query = new_query;
            self.connections_ui.page = 0;
        }
        if new_live != self.connections_ui.live {
            self.connections_ui.live = new_live;
            if new_live {
                self.load_connections(false);
            }
        }
        if refresh_clicked {
            self.load_connections(true);
        }

        let engine_running = snapshot.phase == "running";
        let mut total_up: i64 = 0;
        let mut total_down: i64 = 0;
        for connection in &snapshot.connections {
            total_up = total_up.saturating_add(connection.bytes_up);
            total_down = total_down.saturating_add(connection.bytes_down);
        }
        let sampled = parse_rfc3339_seconds(&snapshot.sampled_at).map(|seconds| seconds * 1000);
        group_surface(ui, |ui| {
            let t = ui.theme();
            let up_color = traffic_up_color(&t);
            let down_color = traffic_down_color(&t);
            ui.row()
                .w_fill()
                .items_center()
                .gap(14)
                .flex_wrap()
                .children(|ui| {
                    if !has_snapshot {
                        tag(
                            ui,
                            tr(lang, "引擎状态未知", "Engine status unknown"),
                            Tone::Neutral,
                        );
                    } else if engine_running {
                        tag(ui, tr(lang, "聚合运行中", "Engine running"), Tone::Success);
                    } else {
                        tag(ui, tr(lang, "聚合未运行", "Engine stopped"), Tone::Accent);
                    }
                    ui.row().items_center().gap(6).children(|ui| {
                        ui.icon(IconName::Plug).size(14);
                        ui.text(if has_snapshot {
                            total.to_string()
                        } else {
                            "—".to_string()
                        })
                        .font_semibold()
                        .tabular_nums(true);
                        ui.text(tr(lang, "条活动连接", "active")).text_sm().muted();
                    });
                    ui.row().items_center().gap(6).children(|ui| {
                        ui.icon(IconName::ArrowUp).size(14).text_color(up_color);
                        ui.text(format_connection_bytes(total_up))
                            .font_semibold()
                            .tabular_nums(true)
                            .text_color(up_color);
                        ui.text(tr(lang, "上行", "Up"))
                            .text_sm()
                            .text_color(up_color);
                    });
                    ui.row().items_center().gap(6).children(|ui| {
                        ui.icon(IconName::ArrowDown).size(14).text_color(down_color);
                        ui.text(format_connection_bytes(total_down))
                            .font_semibold()
                            .tabular_nums(true)
                            .text_color(down_color);
                        ui.text(tr(lang, "下行", "Down"))
                            .text_sm()
                            .text_color(down_color);
                    });
                    ui.text(if has_snapshot {
                        format!(
                            "{} {}",
                            tr(lang, "采样于", "Sampled"),
                            format_local_time_ms(sampled, lang)
                        )
                    } else {
                        tr(lang, "等待 Core 遥测", "Waiting for Core telemetry").to_string()
                    })
                    .text_sm()
                    .muted();
                });
        });

        if load_error {
            let message = if has_snapshot {
                tr(
                    lang,
                    "无法刷新活动连接；下方保留最近一次成功采样，数据可能已过期。点击“刷新”重试。",
                    "Unable to refresh connections; showing the last successful sample, which may be stale. Select Refresh to retry.",
                )
            } else {
                tr(
                    lang,
                    "无法读取活动连接，暂时无法确认引擎状态。点击“刷新”重试。",
                    "Unable to load connections or confirm engine status. Select Refresh to retry.",
                )
            };
            notice(ui, Tone::Warning, None, message);
        }

        let mut new_group_processes = group_processes;
        let mut collapse_all = false;
        let mut clear_adapter = false;
        let mut new_outbound_filter = outbound_filter.clone();
        let mut new_page = current_page;
        let sort_label = connection_sort_label(lang, sort.key);
        let sort_summary = format!(
            "{} · {} {}",
            sort_label,
            if sort.ascending {
                tr(lang, "升序", "Ascending")
            } else {
                tr(lang, "降序", "Descending")
            },
            if sort.ascending { "↑" } else { "↓" }
        );
        group_surface(ui, |ui| {
            ui.row()
                .w_fill()
                .items_center()
                .gap(12)
                .flex_wrap()
                .children(|ui| {
                    ui.row().items_center().gap(6).children(|ui| {
                        ui.icon(IconName::Filter).size(14);
                        ui.text(format!(
                            "{} {} / {}",
                            tr(lang, "显示", "Showing"),
                            filtered_count,
                            total
                        ))
                        .text_sm()
                        .font_medium();
                        ui.text(sort_summary.clone()).text_sm().muted();
                    });
                    ui.switch(
                        &mut new_group_processes,
                        tr(lang, "合并同名进程", "Group by process"),
                    );
                    if group_processes
                        && filtered_count > 0
                        && ui
                            .button(tr(lang, "全部收起", "Collapse all"))
                            .ghost()
                            .clicked()
                    {
                        collapse_all = true;
                    }
                    if grouped_by_adapter {
                        ui.row().items_center().gap(6).children(|ui| {
                            field_label(ui, tr(lang, "适配器", "Adapter"));
                            tag(ui, adapter_filter.trim(), Tone::Accent);
                            if ui
                                .button(tr(lang, "清除", "Clear"))
                                .ghost()
                                .aria_label(format!(
                                    "{} {}",
                                    tr(lang, "清除适配器筛选", "Clear adapter filter"),
                                    adapter_filter.trim()
                                ))
                                .clicked()
                            {
                                clear_adapter = true;
                            }
                        });
                    }
                    ui.row().items_center().gap(6).children(|ui| {
                        field_label(ui, tr(lang, "出口策略", "Egress"));
                        let options = connection_outbound_options(lang, has_adapter_connections);
                        if ui
                            .select(&mut new_outbound_filter, &options)
                            .aria_label(tr(lang, "按出口策略筛选", "Filter by egress policy"))
                            .changed()
                        {}
                    });
                });
        });
        if new_group_processes != group_processes {
            self.connections_ui.group_processes = new_group_processes;
        }
        if collapse_all {
            expanded.clear();
            self.connections_ui.expanded_processes.clear();
        }
        if clear_adapter {
            self.connections_ui.adapter_filter.clear();
            self.connections_ui.page = 0;
        }
        if new_outbound_filter != self.connections_ui.outbound_filter {
            self.connections_ui.outbound_filter = new_outbound_filter;
            self.connections_ui.page = 0;
        }
        if new_page != self.connections_ui.page {
            self.connections_ui.page = new_page;
        }

        let mut toggled_group: Option<String> = None;
        let mut quick_add: Option<(ConnectionView, &'static str, String)> = None;
        let mut sort_click: Option<ConnectionSortKey> = None;

        if loading {
            ui.row()
                .w_fill()
                .items_center()
                .gap(8)
                .p(12)
                .children(|ui| {
                    ui.spinner();
                    ui.text(tr(lang, "正在读取实时连接", "Loading live connections"))
                        .text_sm()
                        .muted();
                });
        } else if !has_snapshot {
            empty_state(
                ui,
                IconName::Plug,
                tr(lang, "活动连接暂不可用", "Active connections unavailable"),
                tr(
                    lang,
                    "请刷新重试；读取失败不代表引擎已停止。",
                    "Refresh to retry; a failed read does not mean the engine has stopped.",
                ),
            );
        } else if !engine_running {
            empty_state(
                ui,
                IconName::Plug,
                tr(
                    lang,
                    "聚合引擎尚未运行",
                    "The aggregation engine is not running",
                ),
                tr(
                    lang,
                    "启动聚合后，这里会实时显示本次会话正在处理的连接。",
                    "Start aggregation to see the connections handled in this session.",
                ),
            );
        } else if filtered_count == 0 {
            if connection_has_view_filter(&query, &outbound_filter, grouped_by_adapter) {
                empty_state(
                    ui,
                    IconName::Filter,
                    tr(
                        lang,
                        "没有符合当前筛选的连接",
                        "No connections match the current filters",
                    ),
                    tr(
                        lang,
                        "可以更换出口策略或清空搜索内容。",
                        "Choose another egress policy or clear the search query.",
                    ),
                );
            } else {
                empty_state(
                    ui,
                    IconName::Plug,
                    tr(lang, "当前没有活动连接", "No active connections"),
                    tr(
                        lang,
                        "短连接可能只会短暂出现；实时刷新会保留最新状态。",
                        "Short-lived flows may appear briefly; live refresh keeps the view current.",
                    ),
                );
            }
        } else {
            group_surface(ui, |ui| {
                let columns = [
                    TableColumn::new(tr(lang, "进程", "Process")).w(180.0),
                    TableColumn::new(tr(lang, "目标", "Destination")).w_fill(),
                    TableColumn::new(tr(lang, "出口策略", "Egress policy")).w(170.0),
                    TableColumn::new(tr(lang, "流量", "Traffic")).w(160.0),
                    TableColumn::new(tr(lang, "时长", "Duration")).w(140.0),
                ];
                let _ = columns;
                ui.row()
                    .w_fill()
                    .items_center()
                    .gap(8)
                    .px(8)
                    .children(|ui| {
                        for key in [
                            ConnectionSortKey::Process,
                            ConnectionSortKey::Destination,
                            ConnectionSortKey::Policy,
                            ConnectionSortKey::Traffic,
                            ConnectionSortKey::Duration,
                        ] {
                            let label = connection_sort_label(lang, key);
                            let active = sort.key == key;
                            let arrow = if active {
                                if sort.ascending {
                                    "↑"
                                } else {
                                    "↓"
                                }
                            } else {
                                "↕"
                            };
                            let width = match key {
                                ConnectionSortKey::Process => 180.0,
                                ConnectionSortKey::Destination => 0.0,
                                ConnectionSortKey::Policy => 170.0,
                                ConnectionSortKey::Traffic => 160.0,
                                ConnectionSortKey::Duration => 140.0,
                            };
                            let mut button = ui.button(format!("{label} {arrow}")).ghost();
                            if width > 0.0 {
                                button = button.w(width);
                            } else {
                                button = button.w_fill();
                            }
                            if button
                                .aria_label(format!("{} {}", tr(lang, "按", "Sort by"), label))
                                .tooltip(format!(
                                    "{} {}{}",
                                    tr(lang, "按", "Sort "),
                                    label,
                                    if active && sort.ascending {
                                        tr(lang, " 升序排序", " ascending")
                                    } else if active {
                                        tr(lang, " 降序排序", " descending")
                                    } else {
                                        tr(lang, " 排序", "")
                                    }
                                ))
                                .clicked()
                            {
                                sort_click = Some(key);
                            }
                        }
                    });
                if grouped_by_adapter {
                    for group in group_connections_by_adapter(&page_items, &[]) {
                        let adapter_name = if group.adapter.trim().is_empty() {
                            tr(lang, "出口待分配", "Egress pending").to_string()
                        } else {
                            group.adapter.clone()
                        };
                        ui.row()
                            .w_fill()
                            .items_center()
                            .justify_between()
                            .gap(8)
                            .p(8)
                            .children(|ui| {
                                ui.row().items_center().gap(6).children(|ui| {
                                    ui.icon(IconName::Plug).size(14);
                                    ui.text(adapter_name.clone()).font_semibold();
                                    ui.text(format!(
                                        "{} {}",
                                        group.connections.len(),
                                        tr(lang, "条连接", "connections")
                                    ))
                                    .text_sm()
                                    .muted();
                                });
                                ui.row().items_center().gap(10).children(|ui| {
                                    let t = ui.theme();
                                    let down_color = traffic_down_color(&t);
                                    let up_color = traffic_up_color(&t);
                                    ui.row().items_center().gap(4).children(|ui| {
                                        ui.icon(IconName::ArrowDown)
                                            .size(13)
                                            .text_color(down_color);
                                        ui.text(format!(
                                            "{}/s",
                                            format_connection_bytes(
                                                group.download_bps.round() as i64
                                            )
                                        ))
                                        .text_sm()
                                        .tabular_nums(true)
                                        .text_color(down_color);
                                    });
                                    ui.row().items_center().gap(4).children(|ui| {
                                        ui.icon(IconName::ArrowUp).size(13).text_color(up_color);
                                        ui.text(format!(
                                            "{}/s",
                                            format_connection_bytes(group.upload_bps.round() as i64)
                                        ))
                                        .text_sm()
                                        .tabular_nums(true)
                                        .text_color(up_color);
                                    });
                                });
                            });
                        if group_processes {
                            let scope = group.adapter.clone();
                            for process_group in
                                group_connections_by_process(&group.connections, sort)
                            {
                                let group_key = format!("{}/{}", scope, process_group.key);
                                render_process_group(
                                    ui,
                                    lang,
                                    &process_group,
                                    &group_key,
                                    &mut expanded,
                                    &mut toggled_group,
                                    now,
                                    &mut quick_add,
                                );
                            }
                        } else {
                            for connection in &group.connections {
                                connection_row(
                                    ui,
                                    lang,
                                    connection,
                                    now,
                                    &mut quick_add,
                                    CONNECTION_CHILD_INDENT,
                                );
                            }
                        }
                    }
                } else if group_processes {
                    for process_group in group_connections_by_process(&page_items, sort) {
                        let group_key = process_group.key.clone();
                        render_process_group(
                            ui,
                            lang,
                            &process_group,
                            &group_key,
                            &mut expanded,
                            &mut toggled_group,
                            now,
                            &mut quick_add,
                        );
                    }
                } else {
                    for connection in &page_items {
                        connection_row(ui, lang, connection, now, &mut quick_add, 0.0);
                    }
                }
                if pages > 1 {
                    let mut page_bound = current_page;
                    ui.row().w_fill().justify_center().pt(6).children(|ui| {
                        ui.pagination(&mut page_bound, pages).siblings(2).simple();
                    });
                    new_page = page_bound;
                }
            });
        }

        if let Some(key) = sort_click {
            self.connections_sort_by(key);
        }
        if let Some(key) = toggled_group {
            if self.connections_ui.expanded_processes.contains(&key) {
                self.connections_ui.expanded_processes.remove(&key);
            } else {
                self.connections_ui.expanded_processes.insert(key);
            }
        }
        if new_page != self.connections_ui.page {
            self.connections_ui.page = new_page;
        }
        if let Some((connection, match_type, value)) = quick_add {
            self.open_quick_rule(connection, match_type, &value);
        }
        self.connections_quick_rule_dialog(ui);
    }

    fn connections_quick_rule_dialog(&mut self, ui: &mut Ui<'_>) {
        const KEY: &str = "connections-quick-rule";
        let open = self.connections_ui.quick_rule_open;
        let quick = self.connections_ui.quick_rule.clone();
        let (Some(quick), true) = (quick, open) else {
            ui.close_dialog(KEY);
            return;
        };
        let lang = self.lang;
        ui.open_dialog(KEY);
        let mut new_outbound = quick.outbound.clone();
        let mut preview_outbound: Option<String> = None;
        let mut close = false;
        let mut save = false;
        let _ = ui
            .dialog(KEY)
            .title(tr(lang, "添加分流规则", "Add routing rule"))
            .children(|ui| {
                let outbounds = &quick.snapshot.outbounds;
                if !quick.save_error.is_empty() {
                    notice(ui, Tone::Danger, None, &quick.save_error);
                }
                ui.row().items_center().gap(8).children(|ui| {
                    tag(
                        ui,
                        connection_match_type_label(lang, &quick.selection.match_type),
                        Tone::Accent,
                    );
                    ui.text(quick.selection.value.clone()).font_semibold();
                });
                field_label(ui, tr(lang, "出口策略", "Egress policy"));
                let mut options: Vec<(String, String)> = outbounds
                    .iter()
                    .map(|outbound| {
                        (
                            outbound.id.clone(),
                            quick_outbound_label(lang, &outbound.id, outbounds),
                        )
                    })
                    .collect();
                for builtin in ["aggregation", "direct", "reject"] {
                    if !options.iter().any(|(id, _)| id == builtin) {
                        options.push((
                            builtin.to_string(),
                            quick_outbound_label(lang, builtin, outbounds),
                        ));
                    }
                }
                if !new_outbound.is_empty()
                    && !options.iter().any(|(id, _)| id == &new_outbound)
                {
                    options.push((
                        new_outbound.clone(),
                        quick_outbound_label(lang, &new_outbound, outbounds),
                    ));
                }
                let disabled = quick.loading || quick.saving;
                if ui
                    .select(&mut new_outbound, &options)
                    .w_fill()
                    .disabled(disabled)
                    .changed()
                    && new_outbound != quick.outbound
                {
                    preview_outbound = Some(new_outbound.clone());
                }
                if quick.loading {
                    ui.row().items_center().gap(8).children(|ui| {
                        ui.spinner();
                        ui.text(tr(lang, "正在检查规则", "Checking rule"))
                            .text_sm()
                            .muted();
                    });
                } else if let Some(preview) = &quick.preview {
                    if preview.conflict_count > 0 {
                        let existing = preview
                            .items
                            .first()
                            .map(|item| {
                                quick_outbound_label(lang, &item.existing_outbound, outbounds)
                            })
                            .unwrap_or_default();
                        let message = if lang == Lang::Zh {
                            format!(
                                "已有相同{}规则指向{}；保存时只更新这一条。",
                                connection_match_type_label(lang, &quick.selection.match_type),
                                existing
                            )
                        } else {
                            format!(
                                "An identical {} rule currently uses {}; only that rule will be updated.",
                                connection_match_type_label(lang, &quick.selection.match_type)
                                    .to_lowercase(),
                                existing
                            )
                        };
                        notice(ui, Tone::Warning, None, &message);
                    } else if preview.duplicate_count > 0 {
                        notice(
                            ui,
                            Tone::Accent,
                            None,
                            tr(
                                lang,
                                "这条规则和出口已经存在，不会重复添加。",
                                "This rule and egress already exist; no duplicate will be added.",
                            ),
                        );
                    } else if preview.invalid_count > 0 {
                        let message = preview
                            .items
                            .first()
                            .map(|item| item.message.clone())
                            .unwrap_or_default();
                        notice(ui, Tone::Danger, None, &message);
                    }
                }
                ui.row().w_fill().justify_end().gap(8).pt(6).children(|ui| {
                    if ui
                        .button(tr(lang, "取消", "Cancel"))
                        .outline()
                        .disabled(quick.saving)
                        .clicked()
                    {
                        close = true;
                    }
                    let conflict = quick
                        .preview
                        .as_ref()
                        .map(|preview| preview.conflict_count > 0)
                        .unwrap_or(false);
                    let invalid = quick
                        .preview
                        .as_ref()
                        .map(|preview| preview.invalid_count > 0)
                        .unwrap_or(false);
                    let duplicate = quick
                        .preview
                        .as_ref()
                        .map(|preview| preview.duplicate_count > 0)
                        .unwrap_or(false);
                    let label = if conflict {
                        tr(lang, "更新规则", "Update rule")
                    } else {
                        tr(lang, "添加规则", "Add rule")
                    };
                    if ui
                        .button(label)
                        .primary()
                        .icon(IconName::Plus)
                        .loading(quick.saving)
                        .disabled(
                            quick.loading
                                || quick.saving
                                || quick.outbound.is_empty()
                                || invalid
                                || duplicate,
                        )
                        .tooltip(tr(
                            lang,
                            "保存后热更新；已有连接保持原路径，新连接使用新规则。",
                            "Rules hot-reload on save; existing connections keep their path, new connections use the new rule.",
                        ))
                        .clicked()
                    {
                        save = true;
                    }
                });
            });
        let dismissed = ui.dialog_dismissed(KEY);
        if dismissed {
            if !quick.saving {
                self.close_quick_rule();
            }
            return;
        }
        if close {
            self.close_quick_rule();
        } else if let Some(outbound) = preview_outbound {
            self.open_quick_rule_preview(&outbound);
        } else if save {
            self.save_quick_rule();
        }
    }
}

fn connection_row(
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
    let started_ms = parse_rfc3339_seconds(&connection.started_at).map(|s| s * 1000);
    let started_label = format_local_time_ms(started_ms, lang);
    let (_, response) = ui
        .row()
        .w_fill()
        .items_center()
        .gap(10)
        .px(8)
        .pl(8.0 + indent)
        .py(7)
        .rounded(8.0)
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
                ui.text(egress.clone())
                    .text_sm()
                    .muted()
                    .truncate()
                    .tooltip(egress.clone());
            });
            ui.column().w(160.0).gap(1).children(|ui| {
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
            ui.column().w(140.0).gap(1).children(|ui| {
                ui.text(format_connection_duration(&connection.started_at, now))
                    .font_medium()
                    .tabular_nums(true);
                ui.text(started_label.clone()).text_sm().muted();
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
fn render_process_group(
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
        .rounded(8.0)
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
            ui.column().w(160.0).gap(1).children(|ui| {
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
            ui.column().w(140.0).gap(1).children(|ui| {
                ui.text(format_connection_duration(&group.summary.started_at, now))
                    .font_medium()
                    .tabular_nums(true);
                ui.text(tr(lang, "最长连接", "Longest")).text_sm().muted();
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

fn routing_outbound_options(
    lang: Lang,
    outbounds: &[Outbound],
    include_current: Option<&str>,
) -> Vec<(String, String)> {
    let mut options: Vec<(String, String)> = outbounds
        .iter()
        .map(|outbound| {
            (
                outbound.id.clone(),
                routing_outbound_label(lang, &outbound.id, outbounds),
            )
        })
        .collect();
    for builtin in ["aggregation", "direct", "reject"] {
        if !options.iter().any(|(id, _)| id == builtin) {
            options.push((
                builtin.to_string(),
                routing_outbound_label(lang, builtin, outbounds),
            ));
        }
    }
    if let Some(current) = include_current {
        if !current.is_empty() && !options.iter().any(|(id, _)| id == current) {
            options.push((
                current.to_string(),
                routing_outbound_label(lang, current, outbounds),
            ));
        }
    }
    options
}

impl UiApp {
    pub(crate) fn page_routing(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let loading = self.routing_ui.loading;
        let saving = self.routing_ui.saving;
        let checking = self.routing_ui.checking_outbounds;
        let saved_at = self.routing_ui.saved_at.clone();
        let pending_save = self.routing_ui.pending_save;
        let engine_phase = self.routing_ui.engine_phase.clone();
        let engine_mode = self.routing_ui.engine_mode.clone();
        let restart_required = self.routing_ui.restart_required;
        let restart_reason = self.routing_ui.restart_reason.clone();
        let view_sets = self.routing_ui.view_sets;
        let mut reload_clicked = false;
        let mut save_clicked = false;
        let status_text_value = if saving {
            tr(lang, "正在保存…", "Saving…").to_string()
        } else if pending_save {
            tr(lang, "有未保存更改", "Unsaved changes").to_string()
        } else if !saved_at.is_empty() {
            if lang == Lang::Zh {
                format!("已保存 {saved_at}")
            } else {
                format!("Saved {saved_at}")
            }
        } else {
            tr(lang, "读取当前配置", "Loading current configuration").to_string()
        };
        page_header_with(ui, lang, Page::Routing, |ui| {
            if !view_sets {
                if ui
                    .button(tr(lang, "重新载入", "Reload"))
                    .outline()
                    .disabled(saving || loading)
                    .clicked()
                {
                    reload_clicked = true;
                }
                ui.text(status_text_value.clone()).text_sm().muted();
                let save_label = tr(lang, "保存更改", "Save changes");
                let save_disabled = saving || !pending_save;
                if pending_save {
                    if ui
                        .button(save_label)
                        .icon(IconName::Save)
                        .loading(saving)
                        .primary()
                        .disabled(save_disabled)
                        .clicked()
                    {
                        save_clicked = true;
                    }
                } else if ui
                    .button(save_label)
                    .icon(IconName::Save)
                    .loading(saving)
                    .outline()
                    .disabled(save_disabled)
                    .clicked()
                {
                    save_clicked = true;
                }
            }
        });
        if reload_clicked {
            self.routing_reload();
        }
        if save_clicked {
            self.routing_save_manual();
        }

        let mut view = view_sets;
        let view_tabs = vec![
            (false, tr(lang, "手动规则", "Manual rules").to_string()),
            (
                true,
                tr(lang, "规则集订阅", "Rule set subscriptions").to_string(),
            ),
        ];
        let mut view_changed = false;
        ui.tabs(&mut view, &view_tabs).line().changed();
        if view != view_sets {
            self.routing_ui.view_sets = view;
            view_changed = true;
        }
        let active_view = if view_changed { view } else { view_sets };

        if engine_mode != "tun" {
            notice(
                ui,
                Tone::Accent,
                None,
                tr(
                    lang,
                    "分流规则仅由 TUN 模式加载；当前系统代理流量不会根据这些规则切换出口或拒绝连接。",
                    "Routing rules are loaded only in TUN mode; current system-proxy traffic is not routed or blocked by these rules.",
                ),
            );
        } else if (engine_phase == "running" || engine_phase == "degraded") && restart_required {
            let message = if restart_reason == "enable_fakeip" {
                tr(
                    lang,
                    "规则已保存，但域名分流所需的 DNS 配置尚未启用；请重启聚合以完整生效。",
                    "Rules are saved, but the DNS configuration required for domain routing is not active; restart aggregation for full effect.",
                )
            } else {
                tr(
                    lang,
                    "规则已保存，但当前 TUN 配置无法完整加载这项更改；请重启聚合。",
                    "Rules are saved, but the current TUN configuration cannot load this change completely; restart aggregation.",
                )
            };
            notice(ui, Tone::Warning, None, message);
        }

        if active_view {
            self.rule_sets_panel(ui, true);
            return;
        }

        let rules = self.routing_ui.rules.clone();
        let outbounds = self.routing_ui.outbounds.clone();
        let selected = self.routing_ui.selected.clone();
        let filter = self.routing_ui.filter.clone();
        let mut active_type = self.routing_ui.active_type.clone();
        let mut new_value = self.routing_ui.new_value.clone();
        let mut new_outbound = self.routing_ui.new_outbound.clone();
        let mut match_order = self.routing_ui.match_order.clone();
        let batch_applying = self.routing_ui.batch_applying;

        let type_tabs: Vec<(String, String)> = ["process", "domain", "ip"]
            .iter()
            .map(|kind| {
                let count = rules
                    .iter()
                    .filter(|draft| draft.rule.match_type == *kind)
                    .count();
                (
                    kind.to_string(),
                    format!("{} · {}", routing_tab_label(lang, kind), count),
                )
            })
            .collect();
        let mut type_tab_changed = false;
        ui.row()
            .w_fill()
            .items_center()
            .justify_between()
            .gap(12)
            .flex_wrap()
            .children(|ui| {
                if ui.tabs(&mut active_type, &type_tabs).line().changed() {
                    type_tab_changed = true;
                }
                ui.row().items_center().gap(8).flex_wrap().children(|ui| {
                    field_label(ui, tr(lang, "匹配顺序", "Match order"));
                    let options: Vec<(String, String)> = MATCH_ORDERS
                        .iter()
                        .map(|order| (order.to_string(), routing_order_display(lang, order)))
                        .collect();
                    ui.select(&mut match_order, &options)
                        .aria_label(tr(lang, "匹配顺序", "Match order"))
                        .disabled(loading || saving || batch_applying)
                        .tooltip(tr(
                            lang,
                            "同时命中多类规则时，按从左到右的顺序优先匹配。",
                            "When multiple rule types match, the leftmost type wins.",
                        ))
                        .changed();
                });
            });
        if type_tab_changed && active_type != self.routing_ui.active_type {
            self.routing_ui.active_type = active_type.clone();
            self.routing_ui.selected.clear();
        }
        let active_type = self.routing_ui.active_type.clone();
        if match_order != self.routing_ui.match_order {
            self.routing_set_match_order(&match_order);
        }

        let outbound_options = routing_outbound_options(lang, &outbounds, Some(&new_outbound));
        if !outbound_options.iter().any(|(id, _)| id == &new_outbound) {
            new_outbound = outbound_options
                .first()
                .map(|(id, _)| id.clone())
                .unwrap_or_else(|| "direct".into());
        }
        let mut add_clicked = false;
        let mut batch_clicked = false;
        let mut processes_clicked = false;
        form_row(ui, |ui| {
            if ui
                .text_input(&mut new_value)
                .placeholder(routing_placeholder(lang, &active_type))
                .aria_label(tr(lang, "新规则匹配值", "New rule match value"))
                .clearable()
                .w_fill()
                .submitted()
                && !new_value.trim().is_empty()
            {
                add_clicked = true;
            }
            ui.select(&mut new_outbound, &outbound_options)
                .aria_label(tr(lang, "新规则出口", "New rule egress"))
                .w(200.0);
            if ui
                .button(tr(lang, "添加规则", "Add Rule"))
                .primary()
                .icon(IconName::Plus)
                .disabled(new_value.trim().is_empty())
                .clicked()
            {
                add_clicked = true;
            }
            if ui
                .button(tr(lang, "批量添加", "Batch add"))
                .outline()
                .icon(IconName::Plus)
                .clicked()
            {
                batch_clicked = true;
            }
            if active_type == "process"
                && ui
                    .button(tr(lang, "选择运行中进程", "Select Running Process"))
                    .outline()
                    .icon(IconName::Modules)
                    .clicked()
            {
                processes_clicked = true;
            }
        });
        self.routing_ui.new_value = new_value.clone();
        self.routing_ui.new_outbound = new_outbound.clone();
        if add_clicked {
            self.routing_add_rule();
        }
        if batch_clicked {
            self.routing_open_batch();
        }
        if processes_clicked {
            self.routing_open_processes();
        }

        let mut new_filter = filter.clone();
        let mut disable_clicked = false;
        let mut delete_clicked = false;
        let mut import_clicked = false;
        let mut export_clicked = false;
        let active_total = rules
            .iter()
            .filter(|draft| draft.rule.match_type == active_type)
            .count();
        let active_rules: Vec<DraftRoutingRule> = rules
            .iter()
            .filter(|draft| draft.rule.match_type == active_type)
            .filter(|draft| {
                let needle = filter.trim();
                if needle.is_empty() {
                    return true;
                }
                contains_ignore_case(&draft.rule.value, needle)
                    || contains_ignore_case(
                        &routing_outbound_label(lang, &draft.rule.outbound, &outbounds),
                        needle,
                    )
            })
            .cloned()
            .collect();
        let shown_count = active_rules.len();
        ui.row()
            .w_fill()
            .items_center()
            .gap(8)
            .flex_wrap()
            .children(|ui| {
                ui.text_input(&mut new_filter)
                    .placeholder(tr(lang, "筛选当前类型", "Filter current type"))
                    .aria_label(tr(lang, "筛选当前类型规则", "Filter current rules"))
                    .icon(IconName::Search)
                    .clearable()
                    .w(230.0);
                ui.text(if lang == Lang::Zh {
                    format!("{} 条显示 · {} 条总计", shown_count, active_total)
                } else {
                    format!("{} shown · {} total", shown_count, active_total)
                })
                .text_sm()
                .muted();
                ui.spacer();
                if ui
                    .button(if checking {
                        tr(lang, "正在检查出口…", "Checking egress…")
                    } else {
                        tr(lang, "一键禁用无效规则", "Disable unavailable rules")
                    })
                    .outline()
                    .disabled(loading || checking)
                    .clicked()
                {
                    disable_clicked = true;
                }
                if ui
                    .button(format!(
                        "{}{})",
                        tr(lang, "删除选中 (", "Delete selected ("),
                        selected.len()
                    ))
                    .outline()
                    .icon(IconName::Trash)
                    .disabled(selected.is_empty())
                    .clicked()
                {
                    delete_clicked = true;
                }
                if ui
                    .button(tr(lang, "导入备份", "Import backup"))
                    .outline()
                    .icon(IconName::Download)
                    .clicked()
                {
                    import_clicked = true;
                }
                if ui
                    .button(tr(lang, "导出 / 分享", "Export / Share"))
                    .outline()
                    .icon(IconName::Upload)
                    .clicked()
                {
                    export_clicked = true;
                }
            });
        if new_filter != self.routing_ui.filter {
            self.routing_ui.filter = new_filter;
        }
        if disable_clicked {
            self.routing_disable_unavailable();
        }
        if delete_clicked {
            self.routing_ui.delete_open = true;
        }
        if import_clicked {
            self.routing_ui.import_path_open = true;
        }
        if export_clicked {
            self.routing_ui.export_path_open = true;
        }

        if loading {
            ui.row()
                .w_fill()
                .items_center()
                .gap(8)
                .p(12)
                .children(|ui| {
                    ui.spinner();
                    ui.text(tr(
                        lang,
                        "正在读取真实规则配置",
                        "Loading routing configuration",
                    ))
                    .text_sm()
                    .muted();
                });
        } else if active_rules.is_empty() {
            if !filter.trim().is_empty() {
                empty_state(
                    ui,
                    IconName::Filter,
                    tr(lang, "没有匹配筛选条件的规则", "No rules match the filter"),
                    tr(
                        lang,
                        "清除筛选后查看全部规则。",
                        "Clear the filter to see every rule.",
                    ),
                );
            } else {
                let title = if lang == Lang::Zh {
                    format!("尚未添加{}", routing_tab_label(lang, &active_type))
                } else {
                    format!(
                        "No {} have been added",
                        routing_tab_label(lang, &active_type)
                    )
                };
                let description = if lang == Lang::Zh {
                    format!(
                        "使用上方输入框添加第一条规则，{}。",
                        routing_placeholder(lang, &active_type)
                    )
                } else {
                    format!(
                        "Use the field above to add the first rule. {}.",
                        routing_placeholder(lang, &active_type)
                    )
                };
                empty_state(ui, IconName::Globe, &title, &description);
                ui.row().w_fill().justify_center().children(|ui| {
                    let _ = ui
                        .button(tr(lang, "添加第一条规则", "Add first rule"))
                        .primary()
                        .icon(IconName::Plus)
                        .clicked();
                });
            }
        } else {
            let mut select_all = !selected.is_empty()
                && active_rules
                    .iter()
                    .all(|draft| selected.contains(&draft.id));
            let partial = !selected.is_empty() && !select_all;
            let mut select_all_changed = false;
            ui.row().w_fill().items_center().gap(6).children(|ui| {
                if ui
                    .checkbox(
                        &mut select_all,
                        tr(lang, "全选当前规则", "Select all current rules"),
                    )
                    .indeterminate(partial)
                    .changed()
                {
                    select_all_changed = true;
                }
            });
            if select_all_changed {
                if select_all {
                    for draft in &active_rules {
                        self.routing_ui.selected.insert(draft.id.clone());
                    }
                } else {
                    for draft in &active_rules {
                        self.routing_ui.selected.remove(&draft.id);
                    }
                }
            }
            let columns = [
                TableColumn::new(tr(lang, "选择", "Select")).w(56.0),
                TableColumn::new(tr(lang, "启用", "Enabled")).w(72.0),
                TableColumn::new(tr(lang, "匹配值", "Match value")).w_fill(),
                TableColumn::new(tr(lang, "出口通道", "Outbound")).w(180.0),
                TableColumn::new(tr(lang, "状态", "Status")).w(180.0),
            ];
            enum RuleEdit {
                Selected(String, bool),
                Enabled(String, bool),
                Value(String, String),
                Outbound(String, String),
            }
            let mut edits: Vec<RuleEdit> = Vec::new();
            let height = ((active_rules.len() as f32) * 44.0 + 44.0).clamp(120.0, 440.0);
            group_surface(ui, |ui| {
                ui.table(&columns, active_rules.len())
                    .row_height(44.0)
                    .h(height)
                    .show(|row, index| {
                        let draft = &active_rules[index];
                        let id = draft.id.clone();
                        let mut checked = selected.contains(&id);
                        if row.cell(|ui| {
                            ui.checkbox(&mut checked, "")
                                .aria_label(format!(
                                    "{} {}",
                                    tr(lang, "选择", "Select"),
                                    draft.rule.value
                                ))
                                .changed()
                        }) {
                            edits.push(RuleEdit::Selected(id.clone(), checked));
                        }
                        let mut enabled = !draft.rule.disabled;
                        if row.cell(|ui| {
                            ui.switch(&mut enabled, "")
                                .aria_label(format!(
                                    "{} {}",
                                    tr(lang, "启用", "Enable"),
                                    draft.rule.value
                                ))
                                .changed()
                        }) {
                            edits.push(RuleEdit::Enabled(id.clone(), enabled));
                        }
                        let mut value = draft.rule.value.clone();
                        if row.cell(|ui| {
                            ui.text_input(&mut value)
                                .w_fill()
                                .aria_label(tr(lang, "规则匹配值", "Rule match value"))
                                .changed()
                        }) {
                            edits.push(RuleEdit::Value(id.clone(), value));
                        }
                        let mut outbound = draft.rule.outbound.clone();
                        let row_options =
                            routing_outbound_options(lang, &outbounds, Some(&outbound));
                        if row.cell(|ui| {
                            ui.select(&mut outbound, &row_options)
                                .w_fill()
                                .aria_label(format!(
                                    "{}: {}",
                                    tr(lang, "出口", "Egress"),
                                    draft.rule.value
                                ))
                                .changed()
                        }) {
                            edits.push(RuleEdit::Outbound(id.clone(), outbound));
                        }
                        row.cell(|ui| {
                            if draft.validating {
                                ui.row().items_center().gap(6).children(|ui| {
                                    ui.spinner();
                                    ui.text(tr(lang, "校验中", "Validating")).text_sm().muted();
                                });
                            } else if let Some(error) = &draft.error {
                                let t = ui.theme();
                                ui.row().items_center().gap(4).children(|ui| {
                                    ui.icon(IconName::Error).size(13).text_color(t.danger);
                                    ui.text(truncate_chars(error, 32))
                                        .text_sm()
                                        .text_color(t.danger)
                                        .truncate()
                                        .tooltip(error.clone());
                                });
                            } else if draft.rule.disabled {
                                status_text(ui, Tone::Neutral, tr(lang, "已禁用", "Disabled"));
                            } else {
                                let success = crate::design::tone_color(&ui.theme(), Tone::Success);
                                ui.row().items_center().gap(4).children(|ui| {
                                    ui.icon(IconName::Check).size(13).text_color(success);
                                    ui.text(tr(lang, "有效", "Valid")).text_sm();
                                });
                            }
                        });
                    });
            });
            for edit in edits {
                match edit {
                    RuleEdit::Selected(id, selected_now) => {
                        if selected_now {
                            self.routing_ui.selected.insert(id);
                        } else {
                            self.routing_ui.selected.remove(&id);
                        }
                    }
                    RuleEdit::Enabled(id, enabled) => {
                        self.routing_update_rule(&id, |rule| rule.disabled = !enabled);
                    }
                    RuleEdit::Value(id, value) => {
                        self.routing_update_rule(&id, |rule| rule.value = value);
                    }
                    RuleEdit::Outbound(id, outbound) => {
                        self.routing_update_rule(&id, |rule| rule.outbound = outbound);
                    }
                }
            }
        }

        self.routing_dialogs(ui);
    }

    fn routing_dialogs(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let delete_open = self.routing_ui.delete_open;
        if delete_open {
            ui.open_dialog("routing-delete");
        }
        let selected_count = self.routing_ui.selected.len();
        let delete_description = if lang == Lang::Zh {
            format!("将删除 {selected_count} 条规则。保存后不能从当前列表恢复。")
        } else {
            format!(
                "{selected_count} rules will be deleted and cannot be restored from this list after saving."
            )
        };
        if ui
            .alert_dialog(
                "routing-delete",
                tr(lang, "删除选中的规则？", "Delete selected rules?"),
            )
            .description(delete_description)
            .confirm(tr(lang, "确认删除", "Delete"))
            .cancel(tr(lang, "取消", "Cancel"))
            .danger()
            .confirmed()
        {
            self.routing_delete_selected();
        } else if delete_open && ui.dialog_dismissed("routing-delete") {
            self.routing_ui.delete_open = false;
        }

        let reload_open = self.routing_ui.reload_open;
        if reload_open {
            ui.open_dialog("routing-reload");
        }
        if ui
            .alert_dialog(
                "routing-reload",
                tr(lang, "重新载入分流规则？", "Reload routing rules?"),
            )
            .description(tr(
                lang,
                "重新载入会丢弃当前未保存的规则编辑，是否继续？",
                "Reloading discards unsaved rule edits. Continue?",
            ))
            .confirm(tr(lang, "重新载入", "Reload"))
            .cancel(tr(lang, "取消", "Cancel"))
            .danger()
            .confirmed()
        {
            self.routing_ui.reload_open = false;
            self.load_routing(false);
        } else if reload_open && ui.dialog_dismissed("routing-reload") {
            self.routing_ui.reload_open = false;
        }

        self.routing_process_dialog(ui);
        self.routing_batch_dialog(ui);
        self.routing_import_preview_dialog(ui);
        self.routing_path_dialog(ui, true);
        self.routing_path_dialog(ui, false);
    }

    fn routing_process_dialog(&mut self, ui: &mut Ui<'_>) {
        const KEY: &str = "routing-process";
        let open = self.routing_ui.process_open;
        if !open {
            ui.close_dialog(KEY);
            return;
        }
        let lang = self.lang;
        let loading = self.routing_ui.process_loading;
        let processes = self.routing_ui.processes.clone();
        let mut search = self.routing_ui.process_search.clone();
        let new_value = self.routing_ui.new_value.clone();
        let mut choose_value: Option<String> = None;
        let mut add_process: Option<String> = None;
        let mut close = false;
        ui.open_dialog(KEY);
        let _ = ui
            .dialog(KEY)
            .title(tr(lang, "选择运行中进程", "Select Running Process"))
            .children(|ui| {
                ui.text_input(&mut search)
                    .placeholder(tr(lang, "搜索进程名", "Search process name"))
                    .aria_label(tr(lang, "搜索运行中进程", "Search running processes"))
                    .icon(IconName::Search)
                    .clearable()
                    .w_fill();
                if loading {
                    ui.row().items_center().gap(8).children(|ui| {
                        ui.spinner();
                        ui.text(tr(lang, "正在读取进程...", "Loading processes..."))
                            .text_sm()
                            .muted();
                    });
                } else {
                    let needle = search.trim().to_lowercase();
                    let filtered: Vec<&RunningProcess> = processes
                        .iter()
                        .filter(|process| {
                            needle.is_empty() || process.name.to_lowercase().contains(&needle)
                        })
                        .collect();
                    if filtered.is_empty() {
                        ui.text(tr(lang, "没有匹配的进程", "No matching processes"))
                            .text_sm()
                            .muted();
                    } else {
                        let t = ui.theme();
                        ui.column().w_fill().gap(2).max_h(280.0).children(|ui| {
                            for process in filtered {
                                let selected = process.name == new_value;
                                let bg = if selected {
                                    t.accent.alpha(0.14)
                                } else {
                                    t.muted.alpha(0.0)
                                };
                                let (_, response) = ui
                                    .row()
                                    .w_fill()
                                    .items_center()
                                    .gap(8)
                                    .px(8)
                                    .py(6)
                                    .rounded(7.0)
                                    .bg(bg)
                                    .hover(move |style| style.bg(t.muted.alpha(0.55)))
                                    .children_with_response(|ui| {
                                        ui.icon(IconName::Modules).size(14);
                                        ui.text(process.name.clone()).font_medium();
                                    });
                                if response.double_clicked() {
                                    add_process = Some(process.name.clone());
                                } else if response.clicked() {
                                    choose_value = Some(process.name.clone());
                                }
                            }
                        });
                    }
                }
                ui.row().w_fill().justify_end().gap(8).pt(6).children(|ui| {
                    if ui.button(tr(lang, "取消", "Cancel")).outline().clicked() {
                        close = true;
                    }
                    if ui
                        .button(tr(lang, "添加进程规则", "Add process rule"))
                        .primary()
                        .disabled(new_value.is_empty())
                        .clicked()
                    {
                        add_process = Some(new_value.clone());
                    }
                });
            });
        if search != self.routing_ui.process_search {
            self.routing_ui.process_search = search;
        }
        if ui.dialog_dismissed(KEY) {
            self.routing_ui.process_open = false;
            return;
        }
        if close {
            self.routing_ui.process_open = false;
        } else if let Some(name) = add_process {
            self.routing_add_process(name);
        } else if let Some(value) = choose_value {
            self.routing_choose_process_value(&value);
        }
    }

    fn routing_batch_dialog(&mut self, ui: &mut Ui<'_>) {
        const KEY: &str = "routing-batch";
        let open = self.routing_ui.batch_open;
        if !open {
            ui.close_dialog(KEY);
            return;
        }
        let lang = self.lang;
        let outbounds = self.routing_ui.outbounds.clone();
        let mut batch_type = self.routing_ui.batch_type.clone();
        let mut batch_outbound = self.routing_ui.batch_outbound.clone();
        let mut batch_text = self.routing_ui.batch_text.clone();
        let mut replace_conflicts = self.routing_ui.replace_batch_conflicts;
        let preview = self.routing_ui.batch_preview.clone();
        let checking = self.routing_ui.batch_checking;
        let applying = self.routing_ui.batch_applying;
        let mut close = false;
        let mut preview_clicked = false;
        let mut confirm_clicked = false;
        let type_options: Vec<(String, String)> = ["process", "domain", "ip"]
            .iter()
            .map(|kind| (kind.to_string(), routing_tab_label(lang, kind).to_string()))
            .collect();
        let outbound_options = routing_outbound_options(lang, &outbounds, Some(&batch_outbound));
        let count = parse_routing_batch_values(&batch_text, &batch_type).len();
        ui.open_dialog(KEY);
        let _ = ui
            .dialog(KEY)
            .title(tr(lang, "批量添加分流规则", "Batch add routing rules"))
            .children(|ui| {
                form_row(ui, |ui| {
                    ui.column().gap(4).w(190.0).children(|ui| {
                        field_label(ui, tr(lang, "规则类型", "Rule type"));
                        if ui
                            .select(&mut batch_type, &type_options)
                            .w_fill()
                            .changed()
                        {
                            self.routing_ui.batch_preview = None;
                        }
                    });
                    ui.column().gap(4).w(220.0).children(|ui| {
                        field_label(ui, tr(lang, "出口策略", "Egress policy"));
                        if ui
                            .select(&mut batch_outbound, &outbound_options)
                            .w_fill()
                            .changed()
                        {
                            self.routing_ui.batch_preview = None;
                        }
                    });
                });
                let placeholder = match batch_type.as_str() {
                    "domain" => "example.com\ncdn.example.com",
                    "ip" => "192.0.2.10\n198.51.100.0/24",
                    _ => "browser.exe\ngame.exe",
                };
                let batch_input_hint = if batch_type == "process" {
                    tr(
                        lang,
                        "每行一个进程名；空格与标点完整保留，也可用 Tab 分隔。",
                        "One process per line; spaces and punctuation are preserved. Tabs also separate values.",
                    )
                } else {
                    tr(
                        lang,
                        "每行一项；也可用逗号、分号、空格或 Tab 分隔，单次最多 2000 条。",
                        "One value per line, or separate with commas, semicolons, spaces or tabs; up to 2,000 values per batch.",
                    )
                };
                if ui
                    .textarea(&mut batch_text)
                    .placeholder(placeholder)
                    .tooltip(batch_input_hint)
                    .w_fill()
                    .multiline(6)
                    .changed()
                {
                    self.routing_ui.batch_preview = None;
                }
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    field_label(ui, tr(lang, "匹配值", "Match values"));
                    ui.text(if lang == Lang::Zh {
                        format!("已识别 {count} 项")
                    } else if count == 1 {
                        "1 value".to_string()
                    } else {
                        format!("{count} values")
                    })
                    .text_sm()
                    .muted();
                });
                if let Some(preview) = &preview {
                    ui.row().w_fill().items_center().gap(6).flex_wrap().children(|ui| {
                        tag(
                            ui,
                            &if lang == Lang::Zh {
                                format!("新增 {}", preview.add_count)
                            } else {
                                format!("{} new", preview.add_count)
                            },
                            Tone::Success,
                        );
                        tag(
                            ui,
                            &if lang == Lang::Zh {
                                format!("重复 {}", preview.duplicate_count)
                            } else {
                                format!("{} duplicates", preview.duplicate_count)
                            },
                            Tone::Accent,
                        );
                        tag(
                            ui,
                            &if lang == Lang::Zh {
                                format!("冲突 {}", preview.conflict_count)
                            } else {
                                format!("{} conflicts", preview.conflict_count)
                            },
                            Tone::Warning,
                        );
                        if preview.invalid_count > 0 {
                            tag(
                                ui,
                                &if lang == Lang::Zh {
                                    format!("无效 {}", preview.invalid_count)
                                } else {
                                    format!("{} invalid", preview.invalid_count)
                                },
                                Tone::Danger,
                            );
                        } else {
                            tag(
                                ui,
                                &if lang == Lang::Zh {
                                    "无效 0".to_string()
                                } else {
                                    "0 invalid".to_string()
                                },
                                Tone::Neutral,
                            );
                        }
                    });
                    ui.checkbox(
                        &mut replace_conflicts,
                        tr(
                            lang,
                            "将冲突规则更新为本次选择的出口",
                            "Update conflicting rules to the selected egress",
                        ),
                    );
                    if preview.invalid_count > 0 {
                        notice(
                            ui,
                            Tone::Danger,
                            None,
                            tr(
                                lang,
                                "请修正无效项后重新检查，当前不会保存任何更改。",
                                "Fix invalid values and check again; no changes will be saved yet.",
                            ),
                        );
                    }
                    let issues: Vec<&RoutingBatchItem> = preview
                        .items
                        .iter()
                        .filter(|item| item.status == "invalid" || item.status == "conflict")
                        .take(40)
                        .collect();
                    if !issues.is_empty() {
                        ui.column().w_fill().gap(4).children(|ui| {
                            for item in issues {
                                ui.row().items_center().gap(6).children(|ui| {
                                    ui.text(item.input.clone()).mono().font_medium();
                                    let detail = if item.status == "conflict" {
                                        if lang == Lang::Zh {
                                            format!(
                                                "当前出口：{}",
                                                routing_outbound_label(
                                                    lang,
                                                    &item.existing_outbound,
                                                    &outbounds
                                                )
                                            )
                                        } else {
                                            format!(
                                                "Current egress: {}",
                                                routing_outbound_label(
                                                    lang,
                                                    &item.existing_outbound,
                                                    &outbounds
                                                )
                                            )
                                        }
                                    } else {
                                        item.message.clone()
                                    };
                                    ui.text(detail).text_sm().muted();
                                });
                            }
                        });
                    }
                }
                ui.row().w_fill().justify_end().gap(8).pt(6).children(|ui| {
                    if ui
                        .button(tr(lang, "取消", "Cancel"))
                        .outline()
                        .disabled(applying)
                        .clicked()
                    {
                        close = true;
                    }
                    if let Some(preview) = &preview {
                        let add_total = preview.add_count
                            + if replace_conflicts {
                                preview.conflict_count
                            } else {
                                0
                            };
                        let label = if lang == Lang::Zh {
                            format!("添加 {add_total} 条规则")
                        } else {
                            format!("Add {add_total} rules")
                        };
                        if ui
                            .button(label)
                            .primary()
                            .icon(IconName::Plus)
                            .loading(applying)
                            .disabled(
                                preview.invalid_count > 0
                                    || applying
                                    || (preview.add_count == 0
                                        && (!replace_conflicts || preview.conflict_count == 0)),
                            )
                            .clicked()
                        {
                            confirm_clicked = true;
                        }
                    } else {
                        let label = if count > 0 {
                            if lang == Lang::Zh {
                                format!("预览 {count} 条")
                            } else {
                                format!("Preview {count}")
                            }
                        } else {
                            tr(lang, "检查并预览", "Check and preview").to_string()
                        };
                        if ui
                            .button(label)
                            .primary()
                            .icon(IconName::Check)
                            .loading(checking)
                            .disabled(checking || applying || batch_text.trim().is_empty())
                            .clicked()
                        {
                            preview_clicked = true;
                        }
                    }
                });
            });
        self.routing_ui.batch_type = batch_type;
        self.routing_ui.batch_outbound = batch_outbound;
        self.routing_ui.batch_text = batch_text;
        self.routing_ui.replace_batch_conflicts = replace_conflicts;
        if ui.dialog_dismissed(KEY) {
            if !applying {
                self.routing_ui.batch_open = false;
            }
            return;
        }
        if close {
            self.routing_ui.batch_open = false;
        } else if confirm_clicked {
            self.routing_confirm_batch();
        } else if preview_clicked {
            self.routing_preview_batch();
        }
    }

    fn routing_import_preview_dialog(&mut self, ui: &mut Ui<'_>) {
        const KEY: &str = "routing-import-preview";
        let open = self.routing_ui.import_preview_open;
        let preview = self.routing_ui.import_preview.clone();
        let (Some(preview), true) = (preview, open) else {
            ui.close_dialog(KEY);
            return;
        };
        let lang = self.lang;
        let imported = preview.rules.len();
        let current = self.routing_ui.rules.len();
        let mut cancel = false;
        let mut confirm = false;
        ui.open_dialog(KEY);
        let _ = ui
            .dialog(KEY)
            .title(tr(
                lang,
                "替换当前分流规则？",
                "Replace current routing rules?",
            ))
            .children(|ui| {
                ui.text(if lang == Lang::Zh {
                    format!(
                        "文件已通过格式、版本和全部规则校验。确认后将用 {imported} 条规则原子替换当前 {current} 条规则。"
                    )
                } else {
                    format!(
                        "The file passed format, version, and rule validation. Confirm to atomically replace the current {current} rules with {imported} imported rules."
                    )
                })
                .text_sm();
                ui.row().w_fill().justify_end().gap(8).pt(6).children(|ui| {
                    if ui
                        .button(tr(lang, "取消", "Cancel"))
                        .outline()
                        .clicked()
                    {
                        cancel = true;
                    }
                    if ui
                        .button(tr(lang, "确认导入", "Import and replace"))
                        .primary()
                        .clicked()
                    {
                        confirm = true;
                    }
                });
            });
        if ui.dialog_dismissed(KEY) {
            self.routing_ui.import_preview_open = false;
            return;
        }
        if cancel {
            self.routing_ui.import_preview_open = false;
        } else if confirm {
            self.routing_confirm_import();
        }
    }

    fn routing_path_dialog(&mut self, ui: &mut Ui<'_>, import: bool) {
        let key = if import {
            "routing-import-path"
        } else {
            "routing-export-path"
        };
        let open = if import {
            self.routing_ui.import_path_open
        } else {
            self.routing_ui.export_path_open
        };
        if !open {
            ui.close_dialog(key);
            return;
        }
        let lang = self.lang;
        let pending = if import {
            self.routing_ui.import_pending
        } else {
            self.routing_ui.export_pending
        };
        let mut path = if import {
            self.routing_ui.import_path.clone()
        } else {
            self.routing_ui.export_path.clone()
        };
        let mut cancel = false;
        let mut submit = false;
        ui.open_dialog(key);
        let _ = ui
            .dialog(key)
            .title(if import {
                tr(lang, "导入分流规则", "Import split rules")
            } else {
                tr(lang, "导出分流规则", "Export split rules")
            })
            .children(|ui| {
                ui.text_input(&mut path)
                    .mono()
                    .clearable()
                    .w_fill()
                    .aria_label(tr(lang, "文件路径", "File path"));
                ui.row().w_fill().justify_end().gap(8).pt(6).children(|ui| {
                    if ui
                        .button(tr(lang, "取消", "Cancel"))
                        .outline()
                        .disabled(pending)
                        .clicked()
                    {
                        cancel = true;
                    }
                    if ui
                        .button(if import {
                            tr(lang, "导入", "Import")
                        } else {
                            tr(lang, "导出", "Export")
                        })
                        .primary()
                        .loading(pending)
                        .disabled(pending)
                        .clicked()
                    {
                        submit = true;
                    }
                });
            });
        if import {
            self.routing_ui.import_path = path.clone();
        } else {
            self.routing_ui.export_path = path.clone();
        }
        if ui.dialog_dismissed(key) {
            if !pending {
                if import {
                    self.routing_ui.import_path_open = false;
                } else {
                    self.routing_ui.export_path_open = false;
                }
            }
            return;
        }
        if cancel {
            if import {
                self.routing_ui.import_path_open = false;
            } else {
                self.routing_ui.export_path_open = false;
            }
        } else if submit {
            let trimmed = path.trim().to_string();
            if let Err(error) = linkpilot_ipc::validate_path(&trimmed) {
                self.toast_error(error);
            } else if import {
                self.routing_start_import(&trimmed);
            } else {
                self.routing_start_export(&trimmed);
            }
        }
    }

    pub(crate) fn page_rulesets(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let mut refresh_clicked = false;
        page_header_with(ui, lang, Page::RuleSets, |ui| {
            if ui
                .button(tr(lang, "刷新", "Refresh"))
                .outline()
                .icon(IconName::Refresh)
                .clicked()
            {
                refresh_clicked = true;
            }
        });
        if refresh_clicked {
            self.load_rulesets();
        }
        self.rule_sets_panel(ui, false);
    }

    pub(crate) fn rule_sets_panel(&mut self, ui: &mut Ui<'_>, show_heading: bool) {
        let lang = self.lang;
        let sets = self.rulesets_ui.sets.clone();
        let loading = self.rulesets_ui.loading;
        let load_failed = self.rulesets_ui.load_failed;
        let load_error = self.rulesets_ui.load_error.clone();
        let busy_id = self.rulesets_ui.busy_id.clone();
        let notice_value = self.rulesets_ui.notice.clone();
        let outbounds = self.routing_ui.outbounds.clone();
        let mut draft_name = self.rulesets_ui.draft_name.clone();
        let mut draft_url = self.rulesets_ui.draft_url.clone();
        let mut draft_outbound = self.rulesets_ui.draft_outbound.clone();
        let mut draft_priority = self.rulesets_ui.draft_priority.clone();
        let selected_id = self.rulesets_ui.selected_id.clone();
        let mut query = self.rulesets_ui.query.clone();
        let page = self.rulesets_ui.page;
        let content = self.rulesets_ui.content.clone();
        let content_error = self.rulesets_ui.content_error.clone();
        let content_loading = self.rulesets_ui.content_loading;
        let delete_target = self.rulesets_ui.delete_target.clone();
        let delete_error = self.rulesets_ui.delete_error.clone();

        let mut refresh_clicked = false;
        let mut add_clicked = false;
        let mut choose_id: Option<String> = None;
        let mut update_id: Option<String> = None;
        let mut toggle_id: Option<String> = None;
        let mut delete_set: Option<RuleSet> = None;
        let mut query_intent: Option<String> = None;
        let mut page_intent: Option<usize> = None;

        if show_heading {
            section_header(ui, tr(lang, "订阅管理", "Subscription management"));
        }
        if let Some((ok, message)) = &notice_value {
            notice(
                ui,
                if *ok { Tone::Success } else { Tone::Danger },
                None,
                message,
            );
        }

        let priority_valid = ruleset_priority_valid(&draft_priority);
        let outbound_options = routing_outbound_options(lang, &outbounds, Some(&draft_outbound));
        group_surface(ui, |ui| {
            ui.row().items_center().gap(6).children(|ui| {
                ui.text(tr(lang, "添加订阅", "Add subscription"))
                    .text_size(14.0)
                    .font_semibold();
                info_tip(
                    ui,
                    tr(lang, "规则集说明", "Rule set info"),
                    tr(
                        lang,
                        "内容与优先级更新、停用和删除会热加载；新增或修改出口后需重启加速。启用尚未加载的规则集也需重启。仅在 TUN 模式下生效。",
                        "Content, priority, disabling and deletion changes hot-reload. Adding, rebinding or enabling a list not yet loaded requires a restart. Rule sets apply in TUN mode only.",
                    ),
                );
            });
            form_row(ui, |ui| {
                ui.column().gap(4).w(190.0).children(|ui| {
                    field_label(ui, tr(lang, "名称", "Name"));
                    ui.text_input(&mut draft_name)
                        .placeholder(tr(lang, "例如 Steam", "e.g. Steam"))
                        .aria_label(tr(lang, "名称", "Name"))
                        .w_fill();
                });
                ui.column().gap(4).w_fill().min_w(260.0).children(|ui| {
                    field_label(ui, tr(lang, "订阅地址", "Subscription URL"));
                    ui.text_input(&mut draft_url)
                        .placeholder(tr(
                            lang,
                            "https://... （sing-box 源 JSON 或 Clash 负载 YAML）",
                            "https://... (sing-box source JSON or Clash payload YAML)",
                        ))
                        .aria_label(tr(lang, "订阅地址", "Subscription URL"))
                        .mono()
                        .w_fill();
                });
                ui.column().gap(4).w(190.0).children(|ui| {
                    field_label(ui, tr(lang, "出口通道", "Egress"));
                    ui.select(&mut draft_outbound, &outbound_options)
                        .aria_label(tr(lang, "出口通道", "Egress"))
                        .w_fill();
                });
                ui.column().gap(4).w(120.0).children(|ui| {
                    field_label(ui, tr(lang, "优先级", "Priority"));
                    ui.text_input(&mut draft_priority)
                        .placeholder("0–999")
                        .aria_label(tr(lang, "优先级", "Priority"))
                        .w_fill();
                    if !priority_valid {
                        let danger = ui.theme().danger;
                        ui.text(tr(
                            lang,
                            "请输入 0–999 的整数",
                            "Enter an integer from 0 to 999",
                        ))
                        .text_sm()
                        .text_color(danger);
                    }
                });
            });
            let disabled = loading
                || load_failed
                || !priority_valid
                || !busy_id.is_empty()
                || draft_name.trim().is_empty()
                || draft_url.trim().is_empty();
            action_row_end(ui, |ui| {
                button_group(ui, |ui| {
                    if ui
                        .button(tr(lang, "添加规则集", "Add rule set"))
                        .primary()
                        .icon(IconName::Plus)
                        .loading(busy_id == "draft")
                        .disabled(disabled)
                        .clicked()
                    {
                        add_clicked = true;
                    }
                });
            });
        });

        ui.row().w_fill().items_center().gap(8).children(|ui| {
            ui.text(tr(lang, "已添加的订阅", "Your subscriptions"))
                .text_size(14.0)
                .font_semibold();
            ui.text(if lang == Lang::Zh {
                format!("{} 个订阅", sets.len())
            } else {
                format!("{} subscriptions", sets.len())
            })
            .text_sm()
            .muted();
        });

        if loading {
            ui.row().w_fill().items_center().gap(8).p(8).children(|ui| {
                ui.spinner();
                ui.text(tr(lang, "正在读取规则集...", "Loading rule sets..."))
                    .text_sm()
                    .muted();
            });
        } else if load_failed {
            notice(ui, Tone::Danger, None, &load_error);
            if ui
                .button(tr(lang, "重新读取规则集", "Retry loading rule sets"))
                .outline()
                .icon(IconName::Refresh)
                .clicked()
            {
                refresh_clicked = true;
            }
        } else if !sets.is_empty() {
            group_surface(ui, |ui| {
                for (index, set) in sets.iter().enumerate() {
                    if index > 0 {
                        ui.separator();
                    }
                    let is_selected = selected_id == set.id;
                    ui.column().w_fill().gap(6).children(|ui| {
                        ui.row()
                            .w_fill()
                            .items_start()
                            .gap(10)
                            .flex_wrap()
                            .children(|ui| {
                                ui.column().w_fill().min_w(220.0).gap(2).children(|ui| {
                                    ui.row().items_center().gap(6).flex_wrap().children(|ui| {
                                        ui.text(set.name.clone()).font_semibold();
                                        if set.disabled {
                                            tag(ui, tr(lang, "已禁用", "Disabled"), Tone::Neutral);
                                        } else {
                                            tag(ui, tr(lang, "已启用", "Enabled"), Tone::Success);
                                        }
                                    });
                                    ui.text(set.url.clone())
                                        .text_sm()
                                        .mono()
                                        .muted()
                                        .truncate()
                                        .tooltip(set.url.clone());
                                    let mut meta = if lang == Lang::Zh {
                                        format!(
                                            "{} · 优先级 {}",
                                            ruleset_outbound_label(lang, &set.outbound, &outbounds),
                                            set.priority
                                        )
                                    } else {
                                        format!(
                                            "{} · Priority {}",
                                            ruleset_outbound_label(lang, &set.outbound, &outbounds),
                                            set.priority
                                        )
                                    };
                                    if let Some(count) = set.entry_count {
                                        let format = if set.format.trim().is_empty() {
                                            "—"
                                        } else {
                                            set.format.trim()
                                        };
                                        if lang == Lang::Zh {
                                            meta.push_str(&format!(" · {} 条 · {}", count, format));
                                        } else {
                                            meta.push_str(&format!(
                                                " · {} entries · {}",
                                                count, format
                                            ));
                                        }
                                    } else {
                                        meta.push_str(&if lang == Lang::Zh {
                                            " · 尚未获取".to_string()
                                        } else {
                                            " · Not fetched yet".to_string()
                                        });
                                    }
                                    if set.ignored_count > 0 {
                                        if lang == Lang::Zh {
                                            meta.push_str(&format!(
                                                " · 忽略 {} 条",
                                                set.ignored_count
                                            ));
                                        } else {
                                            meta.push_str(&format!(
                                                " · {} ignored",
                                                set.ignored_count
                                            ));
                                        }
                                    }
                                    if set.updated_at != 0 {
                                        meta.push_str(&format!(
                                            " · {}",
                                            format_ruleset_time(set.updated_at, lang)
                                        ));
                                    }
                                    ui.text(meta).text_sm().muted();
                                    if !set.last_error.trim().is_empty() {
                                        let danger = ui.theme().danger;
                                        ui.text(truncate_chars(&set.last_error, 96))
                                            .text_sm()
                                            .text_color(danger)
                                            .tooltip(set.last_error.clone());
                                    }
                                });
                                button_group(ui, |ui| {
                                    if ui
                                        .button(if is_selected {
                                            tr(lang, "收起内容", "Hide contents")
                                        } else {
                                            tr(lang, "查看内容", "View contents")
                                        })
                                        .ghost()
                                        .icon(if is_selected {
                                            IconName::ChevronDown
                                        } else {
                                            IconName::ChevronRight
                                        })
                                        .clicked()
                                    {
                                        choose_id = Some(set.id.clone());
                                    }
                                    if ui
                                        .button(tr(lang, "立即更新", "Update now"))
                                        .outline()
                                        .icon(IconName::Refresh)
                                        .loading(busy_id == set.id)
                                        .disabled(!busy_id.is_empty())
                                        .clicked()
                                    {
                                        update_id = Some(set.id.clone());
                                    }
                                    if ui
                                        .button(if set.disabled {
                                            tr(lang, "启用", "Enable")
                                        } else {
                                            tr(lang, "禁用", "Disable")
                                        })
                                        .outline()
                                        .disabled(!busy_id.is_empty())
                                        .clicked()
                                    {
                                        toggle_id = Some(set.id.clone());
                                    }
                                    if ui
                                        .button(tr(lang, "删除", "Delete"))
                                        .outline()
                                        .icon(IconName::Trash)
                                        .disabled(!busy_id.is_empty())
                                        .clicked()
                                    {
                                        delete_set = Some(set.clone());
                                    }
                                });
                            });
                        if is_selected {
                            ui.separator();
                            ui.row()
                                .w_fill()
                                .items_center()
                                .gap(8)
                                .flex_wrap()
                                .children(|ui| {
                                    tag(
                                        ui,
                                        if set.disabled {
                                            tr(lang, "已禁用", "Disabled")
                                        } else {
                                            tr(lang, "已启用", "Enabled")
                                        },
                                        if set.disabled {
                                            Tone::Neutral
                                        } else {
                                            Tone::Success
                                        },
                                    );
                                    if ui
                                        .text_input(&mut query)
                                        .placeholder(tr(
                                            lang,
                                            "搜索域名或 IP",
                                            "Search domains or IPs",
                                        ))
                                        .aria_label(tr(
                                            lang,
                                            "搜索规则集内容",
                                            "Search rule set contents",
                                        ))
                                        .icon(IconName::Search)
                                        .clearable()
                                        .w(260.0)
                                        .changed()
                                    {
                                        query_intent = Some(query.clone());
                                    }
                                    if let Some(content) = &content {
                                        ui.text(if lang == Lang::Zh {
                                            format!("{} 条匹配", content.total)
                                        } else {
                                            format!("{} matches", content.total)
                                        })
                                        .text_sm()
                                        .muted();
                                    }
                                });
                            if content_loading {
                                ui.row().items_center().gap(8).children(|ui| {
                                    ui.spinner();
                                    ui.text(tr(lang, "正在读取规则内容", "Loading rule contents"))
                                        .text_sm()
                                        .muted();
                                });
                            } else if !content_error.is_empty() {
                                notice(ui, Tone::Danger, None, &content_error);
                            } else if content
                                .as_ref()
                                .map(|value| !value.downloaded)
                                .unwrap_or(true)
                            {
                                ui.text(tr(lang, "尚无本地规则", "No local rules yet"))
                                    .text_sm()
                                    .muted()
                                    .tooltip(tr(
                                        lang,
                                        "点击「立即更新」下载规则内容后即可查看。",
                                        "Choose Update now to download and view the rules.",
                                    ));
                            } else if let Some(content) = &content {
                                if content.entries.is_empty() {
                                    ui.text(tr(lang, "没有匹配的规则。", "No matching rules."))
                                        .text_sm()
                                        .muted();
                                } else {
                                    let columns = [
                                        TableColumn::new(tr(lang, "匹配类型", "Match type"))
                                            .w(170.0),
                                        TableColumn::new(tr(lang, "匹配内容", "Match value"))
                                            .w_fill(),
                                    ];
                                    let height = ((content.entries.len() as f32) * 36.0 + 44.0)
                                        .clamp(120.0, 320.0);
                                    ui.table(&columns, content.entries.len())
                                        .row_height(36.0)
                                        .h(height)
                                        .show(|row, index| {
                                            let entry = &content.entries[index];
                                            row.text(ruleset_kind_label(lang, &entry.kind));
                                            row.text(entry.value.clone()).mono().selectable();
                                        });
                                    if content.total > 100 {
                                        let total_pages =
                                            ((content.total as usize).saturating_add(99)) / 100;
                                        let current = page.min(total_pages.saturating_sub(1));
                                        let mut new_page = current;
                                        ui.row()
                                            .w_fill()
                                            .items_center()
                                            .justify_center()
                                            .gap(8)
                                            .children(|ui| {
                                                if ui
                                                    .button(tr(lang, "上一页", "Previous"))
                                                    .outline()
                                                    .disabled(current == 0 || content_loading)
                                                    .clicked()
                                                {
                                                    new_page = current.saturating_sub(1);
                                                }
                                                ui.text(format!(
                                                    "{} / {}",
                                                    current + 1,
                                                    total_pages
                                                ))
                                                .text_sm()
                                                .muted();
                                                if ui
                                                    .button(tr(lang, "下一页", "Next"))
                                                    .outline()
                                                    .disabled(
                                                        (current + 1) * 100
                                                            >= content.total as usize
                                                            || content_loading,
                                                    )
                                                    .clicked()
                                                {
                                                    new_page = current + 1;
                                                }
                                            });
                                        if new_page != page {
                                            page_intent = Some(new_page);
                                        }
                                    }
                                }
                            }
                        }
                    });
                }
            });
        }

        self.rulesets_ui.draft_name = draft_name;
        self.rulesets_ui.draft_url = draft_url;
        self.rulesets_ui.draft_outbound = draft_outbound;
        self.rulesets_ui.draft_priority = draft_priority;
        if refresh_clicked {
            self.load_rulesets();
        }
        if add_clicked {
            self.rulesets_add_subscription();
        }
        if let Some(id) = choose_id {
            self.rulesets_choose(&id);
        }
        if let Some(id) = update_id {
            self.rulesets_update(&id);
        }
        if let Some(id) = toggle_id {
            self.rulesets_toggle(&id);
        }
        if let Some(set) = delete_set {
            self.rulesets_open_delete(&set);
        }
        if let Some(next) = query_intent {
            self.rulesets_set_query(next);
        }
        if let Some(next) = page_intent {
            self.rulesets_set_page(next);
        }

        self.ruleset_delete_dialog(ui, &delete_target, &delete_error);
    }

    fn ruleset_delete_dialog(
        &mut self,
        ui: &mut Ui<'_>,
        delete_target: &Option<RuleSet>,
        delete_error: &str,
    ) {
        const KEY: &str = "ruleset-delete";
        let Some(target) = delete_target else {
            ui.close_dialog(KEY);
            return;
        };
        let lang = self.lang;
        let busy = !self.rulesets_ui.busy_id.is_empty();
        let mut cancel = false;
        let mut confirm = false;
        ui.open_dialog(KEY);
        let body = if lang == Lang::Zh {
            format!(
                "删除规则集“{}”？将清空正在使用的匹配内容，重启加速后彻底移除引用。",
                target.name
            )
        } else {
            format!(
                "Delete rule set \"{}\"? Its active matches will be cleared; restart aggregation to remove its reference.",
                target.name
            )
        };
        let _ = ui
            .dialog(KEY)
            .title(tr(lang, "删除规则集？", "Delete rule set?"))
            .children(|ui| {
                ui.text(body).text_sm();
                if !delete_error.is_empty() {
                    notice(ui, Tone::Danger, None, delete_error);
                }
                ui.row().w_fill().justify_end().gap(8).pt(6).children(|ui| {
                    if ui
                        .button(tr(lang, "取消", "Cancel"))
                        .outline()
                        .disabled(busy)
                        .clicked()
                    {
                        cancel = true;
                    }
                    if ui
                        .button(tr(lang, "确认删除", "Delete subscription"))
                        .danger()
                        .disabled(busy)
                        .clicked()
                    {
                        confirm = true;
                    }
                });
            });
        if ui.dialog_dismissed(KEY) {
            if !busy {
                self.rulesets_ui.delete_target = None;
                self.rulesets_ui.delete_error.clear();
            }
            return;
        }
        if cancel {
            self.rulesets_ui.delete_target = None;
            self.rulesets_ui.delete_error.clear();
        } else if confirm {
            self.rulesets_remove_target();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routing_tabs_and_match_order_share_one_wrapping_row() {
        let src = include_str!("pages_parity.rs");
        let routing = src
            .split("pub(crate) fn page_routing(")
            .nth(1)
            .expect("page_routing exists")
            .split("let outbound_options = routing_outbound_options")
            .next()
            .expect("add-rule form follows tabs/order row");
        let header = routing
            .split("let mut type_tab_changed = false;")
            .nth(1)
            .expect("combined tab/order row exists")
            .split("if match_order != self.routing_ui.match_order")
            .next()
            .expect("match order wiring follows row");
        let normalized = header.split_whitespace().collect::<Vec<_>>().join(" ");
        // Type tabs stay on the left and the match-order group (label,
        // select, tooltip) sits on the right of the same wrapping row.
        assert!(normalized.contains(
            "ui.row() .w_fill() .items_center() .justify_between() .gap(12) .flex_wrap() .children(|ui| { if ui.tabs(&mut active_type, &type_tabs).line().changed() { type_tab_changed = true; } ui.row().items_center().gap(8).flex_wrap().children(|ui| {"
        ));
        assert_eq!(header.matches("ui.tabs(").count(), 1);
        let tabs = header
            .find("ui.tabs(&mut active_type, &type_tabs).line()")
            .expect("type tabs");
        let order_label = header
            .find("field_label(ui, tr(lang, \"匹配顺序\", \"Match order\"))")
            .expect("match order label");
        let order_select = header
            .find("ui.select(&mut match_order, &options)")
            .expect("match order select");
        let order_tooltip = header
            .find("同时命中多类规则时，按从左到右的顺序优先匹配。")
            .expect("match order tooltip");
        assert!(tabs < order_label && order_label < order_select && order_select < order_tooltip);
        assert!(!header.contains("tr(lang, \"从左到右优先\", \"Leftmost first\")"));
        assert_eq!(
            header
                .matches("field_label(ui, tr(lang, \"匹配顺序\", \"Match order\"))")
                .count(),
            1
        );
        // Accessibility label and disabled state are preserved before the tooltip.
        assert!(normalized.contains(
            "ui.select(&mut match_order, &options) .aria_label(tr(lang, \"匹配顺序\", \"Match order\")) .disabled(loading || saving || batch_applying) .tooltip(tr("
        ));
        assert!(normalized.contains("\"When multiple rule types match, the leftmost type wins.\""));
        assert!(normalized.contains(".changed();"));
        // Tab switching still updates the active type and clears selection.
        assert!(normalized.contains(
            "if type_tab_changed && active_type != self.routing_ui.active_type { self.routing_ui.active_type = active_type.clone(); self.routing_ui.selected.clear(); }"
        ));
        // Match-order changes still flow through the existing setter.
        let tail = routing
            .split("if match_order != self.routing_ui.match_order")
            .nth(1)
            .expect("match order wiring exists");
        assert!(tail.contains("self.routing_set_match_order(&match_order);"));
    }

    #[test]
    fn connections_group_children_indent_below_flush_header() {
        let src = include_str!("pages_parity.rs");
        assert!((12.0..=28.0).contains(&CONNECTION_CHILD_INDENT));
        let row = src
            .split("fn connection_row(")
            .nth(1)
            .expect("connection_row exists")
            .split("#[allow(clippy::too_many_arguments)]")
            .next()
            .expect("process group renderer follows connection row");
        assert!(row.contains(".px(8)"));
        assert!(row.contains(".pl(8.0 + indent)"));
        assert!(!row.contains("connection_row("));
        let render = src
            .split("fn render_process_group(")
            .nth(1)
            .expect("render_process_group exists")
            .split("fn routing_outbound_options(")
            .next()
            .expect("routing outbound helper follows process group");
        let header = render
            .split("if response.clicked() {")
            .next()
            .expect("group header precedes toggle");
        assert!(header.contains(".px(8)"));
        assert!(!header.contains(".pl("));
        assert!(!header.contains("CONNECTION_CHILD_INDENT"));
        let expanded = render
            .rsplit("if is_expanded {")
            .next()
            .expect("expanded branch exists");
        assert!(expanded.contains("CONNECTION_CHILD_INDENT"));
        let connections = src
            .split("pub(crate) fn page_connections(")
            .nth(1)
            .expect("page_connections exists")
            .split("fn connections_quick_rule_dialog(")
            .next()
            .expect("quick rule dialog follows connections page");
        let adapter_children = connections
            .split("for connection in &group.connections {")
            .nth(1)
            .expect("adapter group child rows exist");
        assert!(adapter_children.contains("CONNECTION_CHILD_INDENT"));
        // Ungrouped top-level connection rows stay flush.
        assert!(
            connections.contains("connection_row(ui, lang, connection, now, &mut quick_add, 0.0);")
        );
    }

    #[test]
    fn connections_use_up_down_labels_and_distinct_direction_colors() {
        let src = include_str!("pages_parity.rs");
        assert!(!src.contains("tr(lang, \"上传\", \"uploaded\")"));
        assert!(!src.contains("tr(lang, \"下载\", \"downloaded\")"));
        assert!(src.contains("tr(lang, \"上行\", \"Up\")"));
        assert!(src.contains("tr(lang, \"下行\", \"Down\")"));
        assert!(src.contains("traffic_up_color(&t)"));
        assert!(src.contains("traffic_down_color(&t)"));
        let connections = src
            .split("pub(crate) fn page_connections(")
            .nth(1)
            .expect("page_connections exists")
            .split("fn connections_quick_rule_dialog(")
            .next()
            .expect("quick rule dialog follows connections page");
        assert!(connections.contains("let up_color = traffic_up_color(&t);"));
        assert!(connections.contains("let down_color = traffic_down_color(&t);"));
        let summary = connections
            .split("let mut total_up: i64 = 0;")
            .nth(1)
            .expect("connections summary totals exist")
            .split("if load_error {")
            .next()
            .expect("summary precedes load error");
        assert_eq!(summary.matches("text_color(up_color)").count(), 3);
        assert_eq!(summary.matches("text_color(down_color)").count(), 3);
        let up_value = summary
            .split("format_connection_bytes(total_up))")
            .nth(1)
            .expect("summary up total text exists")
            .split(';')
            .next()
            .expect("summary up total text chain ends");
        assert!(up_value.contains(".text_color(up_color)"));
        let down_value = summary
            .split("format_connection_bytes(total_down))")
            .nth(1)
            .expect("summary down total text exists")
            .split(';')
            .next()
            .expect("summary down total text chain ends");
        assert!(down_value.contains(".text_color(down_color)"));
        let adapter_group = connections
            .split("for group in group_connections_by_adapter(&page_items, &[]) {")
            .nth(1)
            .expect("adapter-grouped connections exist")
            .split("if group_processes {")
            .next()
            .expect("adapter group speeds precede children");
        assert_eq!(adapter_group.matches("text_color(up_color)").count(), 2);
        assert_eq!(adapter_group.matches("text_color(down_color)").count(), 2);
        let row = src
            .split("fn connection_row(")
            .nth(1)
            .expect("connection_row exists")
            .split("#[allow(clippy::too_many_arguments)]")
            .next()
            .expect("process group renderer follows connection row");
        assert!(row.contains("let up_color = traffic_up_color(&t);"));
        assert!(row.contains("let down_color = traffic_down_color(&t);"));
        assert_eq!(row.matches("text_color(up_color)").count(), 2);
        assert_eq!(row.matches("text_color(down_color)").count(), 2);
        let render = src
            .split("fn render_process_group(")
            .nth(1)
            .expect("render_process_group exists")
            .split("fn routing_outbound_options(")
            .next()
            .expect("routing outbound helper follows process group");
        assert!(render.contains("let up_color = traffic_up_color(&t);"));
        assert!(render.contains("let down_color = traffic_down_color(&t);"));
        assert_eq!(render.matches("text_color(up_color)").count(), 2);
        assert_eq!(render.matches("text_color(down_color)").count(), 2);
    }

    #[test]
    fn parity_pages_keep_main_titles_without_explanatory_copy() {
        let src = include_str!("pages_parity.rs");
        let production = src.split("#[cfg(test)]").next().expect("production code");
        assert!(!production.contains("page_header_with_copy"));
        for removed in [
            "当前加速会话的实时网络流",
            "Live network flows in this acceleration session",
            "按进程查看目标域名、远端 IP、实际出口网卡、分流策略与会话流量。",
            "Inspect destination domains, remote IPs, actual egress adapters, routing policy, and session traffic by process.",
            "高级分流规则",
            "Advanced Split Rules",
            "决定每类流量从哪条链路离开",
            "Choose the exit path for each type of traffic",
            "按进程、域名或 IP 指定出口；同时命中多类规则时，按所选匹配顺序处理。",
            "Choose an egress by process, domain or IP. When multiple types match, the selected order decides which takes precedence.",
            "规则保存后会自动热更新；已有连接保持当前路径，新连接使用新规则。",
            "Saved rules are hot-reloaded automatically. Existing connections keep their current path; new connections use the updated rules.",
            "订阅类似 Clash / sing-box 的域名分类列表，把一整类网络一键指定到某个出口，无需逐条填写域名。",
            "Subscribe to Clash / sing-box style domain category lists and route a whole category through one outbound without typing domains one by one.",
            "已下载并解析的条目；实际出口还受手动规则和优先级影响。",
            "Downloaded entries; manual rules and priorities also affect routing.",
            "tr(lang, \"从左到右优先\", \"Leftmost first\")",
            "来自当前活动连接",
            "From the active connection",
            "保存后自动热更新；已有连接保持当前路径，新连接使用新规则。",
            "Rules hot-reload after saving; existing connections keep their path and new connections use the new rule.",
            "每行输入一个进程名，名称中的空格与标点会完整保留。",
            "Enter one process per line; spaces and punctuation are preserved.",
            "每行输入一项，也支持逗号、分号或空格分隔。",
            "Enter one value per line, or separate values with commas, semicolons, or spaces.",
            "进程名中的空格和标点会保留；请使用换行或 Tab 分隔。",
            "Spaces and punctuation in process names are preserved; use line breaks or tabs as separators.",
            "域名和 IP 也可使用空格或 Tab 分隔；单次最多 2000 条。",
            "Domains and IPs may also be separated by spaces or tabs; up to 2,000 values per batch.",
            "还没有规则集；在下方添加订阅地址即可按类别分流。",
            "No rule sets yet; add a subscription below to route by category.",
            "订阅地址已保存，尚无本地规则内容。点击「立即更新」下载后即可查看。",
            "Subscription saved, but no local rules are available. Choose Update now to download them.",
        ] {
            assert!(
                !production.contains(removed),
                "pages_parity.rs still renders {removed}"
            );
        }
        assert!(production.contains("page_header_with(ui, lang, Page::Connections"));
        assert!(production.contains("page_header_with(ui, lang, Page::Routing"));
        assert!(production.contains("page_header_with(ui, lang, Page::RuleSets"));
        assert!(production
            .contains("section_header(ui, tr(lang, \"订阅管理\", \"Subscription management\"));"));
        assert!(production.contains("保存后热更新；已有连接保持原路径，新连接使用新规则。"));
        assert!(production.contains("Rules hot-reload on save; existing connections keep their path, new connections use the new rule."));
        assert!(production.contains("每行一个进程名；空格与标点完整保留，也可用 Tab 分隔。"));
        assert!(production.contains("尚无本地规则"));
        assert!(production.contains("No local rules yet"));
    }
}
