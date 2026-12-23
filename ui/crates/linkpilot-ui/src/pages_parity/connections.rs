//! Connections page renderer and quick-rule entry points.

use cpui::{IconName, TableColumn, Tone, Ui};

use super::connections_rows::{connection_row, render_process_group};
use crate::design::*;
use crate::models::*;
use crate::pages::*;
use crate::util::*;
use crate::{ConnectionSortKey, ConnectionsView, UiApp};
pub(crate) const CONNECTION_CHILD_INDENT: f32 = 20.0;

pub(super) fn connection_match_type_label(lang: Lang, match_type: &str) -> &'static str {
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
        let view = self.connections_ui.view;
        let active_view = view == ConnectionsView::Active;
        let snapshot = self.connections_ui.snapshot.clone();
        let has_snapshot = self.connections_ui.has_snapshot;
        let load_error = self.connections_ui.load_error;
        let loading = self.connections_ui.loading;
        let refreshing = if active_view {
            self.connections_ui.refreshing
        } else {
            self.connections_ui.stats.refreshing
        };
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
            if active_view {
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
            }
            ui.switch(&mut new_live, tr(lang, "实时刷新", "Live"));
            if ui
                .button(tr(lang, "刷新", "Refresh"))
                .ghost()
                .icon(IconName::Refresh)
                .loading(refreshing)
                .disabled(refreshing)
                .clicked()
            {
                refresh_clicked = true;
            }
        });
        let mut new_view = view;
        let view_tabs = vec![
            (
                ConnectionsView::Active,
                tr(lang, "活动连接", "Active").to_string(),
            ),
            (
                ConnectionsView::Statistics,
                tr(lang, "流量统计", "Statistics").to_string(),
            ),
        ];
        ui.tabs(&mut new_view, &view_tabs).line();
        if new_query != self.connections_ui.query {
            self.connections_ui.query = new_query;
            self.connections_ui.page = 0;
        }
        if new_live != self.connections_ui.live {
            self.connections_ui.live = new_live;
            if new_live {
                self.connections_reload_current(false);
            }
        }
        if refresh_clicked {
            self.connections_reload_current(true);
        }
        if new_view != view {
            self.connections_set_view(new_view);
            return;
        }
        if !active_view {
            self.connections_statistics_view(ui);
            return;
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
                        tag_selectable(
                            ui,
                            tr(lang, "引擎状态未知", "Engine status unknown"),
                            Tone::Neutral,
                        );
                    } else if engine_running {
                        tag_selectable(ui, tr(lang, "聚合运行中", "Engine running"), Tone::Success);
                    } else {
                        tag_selectable(ui, tr(lang, "聚合未运行", "Engine stopped"), Tone::Accent);
                    }
                    ui.row().items_center().gap(6).children(|ui| {
                        ui.icon(IconName::Plug).size(14);
                        ui.text(if has_snapshot {
                            total.to_string()
                        } else {
                            "—".to_string()
                        })
                        .font_semibold()
                        .tabular_nums(true)
                        .selectable();
                        ui.text(tr(lang, "条活动连接", "active"))
                            .text_sm()
                            .muted()
                            .selectable();
                    });
                    ui.row().items_center().gap(6).children(|ui| {
                        ui.icon(IconName::ArrowUp).size(14).text_color(up_color);
                        ui.text(format_connection_bytes(total_up))
                            .font_semibold()
                            .tabular_nums(true)
                            .text_color(up_color)
                            .selectable();
                        ui.text(tr(lang, "上行", "Up"))
                            .text_sm()
                            .text_color(up_color)
                            .selectable();
                    });
                    ui.row().items_center().gap(6).children(|ui| {
                        ui.icon(IconName::ArrowDown).size(14).text_color(down_color);
                        ui.text(format_connection_bytes(total_down))
                            .font_semibold()
                            .tabular_nums(true)
                            .text_color(down_color)
                            .selectable();
                        ui.text(tr(lang, "下行", "Down"))
                            .text_sm()
                            .text_color(down_color)
                            .selectable();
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
                    .muted()
                    .selectable();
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
                        .font_medium()
                        .selectable();
                        ui.text(sort_summary.clone()).text_sm().muted().selectable();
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
                            tag_selectable(ui, adapter_filter.trim(), Tone::Accent);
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
                    loading_spinner(ui, self.animations_enabled());
                    ui.text(tr(lang, "正在读取实时连接", "Loading live connections"))
                        .text_sm()
                        .muted()
                        .selectable();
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
                                    ui.text(adapter_name.clone()).font_semibold().selectable();
                                    ui.text(format!(
                                        "{} {}",
                                        group.connections.len(),
                                        tr(lang, "条连接", "connections")
                                    ))
                                    .text_sm()
                                    .muted()
                                    .selectable();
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
                                        .text_color(down_color)
                                        .selectable();
                                    });
                                    ui.row().items_center().gap(4).children(|ui| {
                                        ui.icon(IconName::ArrowUp).size(13).text_color(up_color);
                                        ui.text(format!(
                                            "{}/s",
                                            format_connection_bytes(group.upload_bps.round() as i64)
                                        ))
                                        .text_sm()
                                        .tabular_nums(true)
                                        .text_color(up_color)
                                        .selectable();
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
}
