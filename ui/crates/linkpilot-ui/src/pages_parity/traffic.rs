//! First-level Traffic page: fixed KPI strip, live rankings, trend chart,
//! filterable closed-connection details and the traffic export dialog.

use cpui::{
    Color, ColorStop, FillRule, GradientShape, IconName, LineCap, LineJoin, Path, Rect,
    StrokeStyle, Tone, Ui,
};
use linkpilot_ipc::{Outbound, TrafficRatePoint, TrafficStatsSnapshot};

use super::connections_stats::{
    closed_connections_page_bounds, connections_closed_row, connections_rank_group,
    connections_totals_block, traffic_phase_display, TrafficRankKind,
};
use crate::design::*;
use crate::util::*;
use crate::{LoadKind, UiApp};

const TRAFFIC_DETAIL_SORT_KEYS: [TrafficDetailSortKey; 7] = [
    TrafficDetailSortKey::EndedAt,
    TrafficDetailSortKey::Process,
    TrafficDetailSortKey::Domain,
    TrafficDetailSortKey::Outbound,
    TrafficDetailSortKey::Adapter,
    TrafficDetailSortKey::Duration,
    TrafficDetailSortKey::Traffic,
];

fn traffic_kpi_cell(
    ui: &mut Ui<'_>,
    label: &str,
    value: &str,
    detail: Option<String>,
    color: Color,
) {
    let t = ui.theme();
    ui.column().gap(2).children(|ui| {
        ui.text(label.to_string())
            .text_sm()
            .font_medium()
            .text_color(t.muted_foreground)
            .selectable();
        ui.text(value.to_string())
            .text_size(CONNECTIONS_STATS_TOTAL_VALUE_SIZE)
            .font_semibold()
            .tabular_nums(true)
            .text_color(color)
            .truncate()
            .selectable();
        if let Some(detail) = detail {
            ui.text(detail).text_sm().muted().truncate().selectable();
        }
    });
}

fn traffic_kpi_speed_cell(ui: &mut Ui<'_>, label: &str, speed: Option<(f64, f64)>) {
    let t = ui.theme();
    ui.column().gap(2).children(|ui| {
        ui.text(label.to_string())
            .text_sm()
            .font_medium()
            .text_color(t.muted_foreground)
            .selectable();
        match speed {
            Some((down, up)) => {
                ui.row().items_baseline().gap(8).flex_wrap().children(|ui| {
                    ui.text(format!("↓ {}", format_bps(down)))
                        .text_size(CONNECTIONS_STATS_TOTAL_VALUE_SIZE)
                        .font_semibold()
                        .tabular_nums(true)
                        .text_color(traffic_down_color(&t))
                        .selectable();
                    ui.text(format!("↑ {}", format_bps(up)))
                        .text_size(CONNECTIONS_STATS_TOTAL_VALUE_SIZE)
                        .font_semibold()
                        .tabular_nums(true)
                        .text_color(traffic_up_color(&t))
                        .selectable();
                });
            }
            None => {
                ui.text("—".to_string())
                    .text_size(CONNECTIONS_STATS_TOTAL_VALUE_SIZE)
                    .font_semibold()
                    .text_color(t.muted_foreground)
                    .selectable();
            }
        }
    });
}

fn traffic_totals_detail(lang: Lang, totals: &linkpilot_ipc::TrafficTotals) -> String {
    format!(
        "{} {} · {} {}",
        tr(lang, "下行", "Down"),
        format_connection_bytes(totals.download_bytes),
        tr(lang, "上行", "Up"),
        format_connection_bytes(totals.upload_bytes),
    )
}

fn traffic_kpi_strip(
    ui: &mut Ui<'_>,
    lang: Lang,
    snapshot: &TrafficStatsSnapshot,
    current_speed: Option<(f64, f64)>,
    history: &[TrafficRatePoint],
) {
    let t = ui.theme();
    let neutral = t.foreground;
    let columns =
        ((ui.available_width() / TRAFFIC_KPI_MIN_COLUMN_WIDTH).floor() as u32).clamp(1, 5);
    let peak = traffic_history_peak(history);
    let (_, phase_label) = traffic_phase_display(lang, &snapshot.phase);
    group_surface(ui, |ui| {
        ui.grid_cols(columns).w_fill().gap(12).children(|ui| {
            traffic_kpi_speed_cell(ui, tr(lang, "当前速率", "Current speed"), current_speed);
            traffic_kpi_cell(
                ui,
                tr(lang, "本次会话", "Session"),
                &format_connection_bytes(traffic_totals_total_bytes(&snapshot.session)),
                Some(traffic_totals_detail(lang, &snapshot.session)),
                neutral,
            );
            traffic_kpi_cell(
                ui,
                tr(lang, "今日累计", "Today"),
                &format_connection_bytes(traffic_totals_total_bytes(&snapshot.today)),
                Some(traffic_totals_detail(lang, &snapshot.today)),
                neutral,
            );
            traffic_kpi_cell(
                ui,
                tr(lang, "活动连接", "Active connections"),
                &snapshot.active_connections.max(0).to_string(),
                Some(phase_label.clone()),
                neutral,
            );
            traffic_kpi_speed_cell(ui, tr(lang, "速率峰值", "Peak speed"), peak);
        });
    });
}

fn traffic_filter_options(
    lang: Lang,
    all_zh: &'static str,
    all_en: &'static str,
    values: &[String],
) -> Vec<(String, String)> {
    let mut options = vec![(String::new(), tr(lang, all_zh, all_en).to_string())];
    for value in values {
        options.push((value.clone(), value.clone()));
    }
    options
}

fn traffic_trend_chart_view(ui: &mut Ui<'_>, lang: Lang, chart: &TrafficTrendChart, detail: &str) {
    let t = ui.theme();
    let up_color = traffic_up_color(&t);
    let down_color = traffic_down_color(&t);
    let width = ui.available_width().max(1.0);
    let height = TRAFFIC_TREND_CHART_HEIGHT;
    let response = ui
        .canvas(width, height)
        .aria_label(tr(lang, "流量趋势曲线", "Traffic trend curve"))
        .paint(|p| {
            let (width, height) = p.size();
            if width <= 0.0 || height <= 0.0 {
                return;
            }
            let plot_top = 3.0_f32;
            let baseline_y = (height - 3.0).max(plot_top);
            let plot_height = (baseline_y - plot_top).max(1.0);
            p.line(
                (0.0, baseline_y),
                (width, baseline_y),
                1.0,
                t.border.alpha(0.5),
            );
            for (series, color) in [(&chart.upload, up_color), (&chart.download, down_color)] {
                if series.is_empty() {
                    continue;
                }
                let points: Vec<(f32, f32)> = if series.len() == 1 {
                    vec![(0.0, series[0].1), (1.0, series[0].1)]
                } else {
                    series.clone()
                };
                let coords: Vec<(f32, f32)> = points
                    .iter()
                    .map(|(x, y)| {
                        (
                            x.clamp(0.0, 1.0) * width,
                            baseline_y - y.clamp(0.0, 1.0) * plot_height,
                        )
                    })
                    .collect();
                let first = coords[0];
                let last = coords[coords.len() - 1];
                let mut line = Path::new();
                line.move_to(first.0, first.1);
                for &(x, y) in coords.iter().skip(1) {
                    line.line_to(x, y);
                }
                let mut area = Path::new();
                area.move_to(first.0, baseline_y);
                for &(x, y) in &coords {
                    area.line_to(x, y);
                }
                area.line_to(last.0, baseline_y).close();
                let stops = [
                    ColorStop::new(color.alpha(0.18), 0.0),
                    ColorStop::new(color.alpha(0.0), 1.0),
                ];
                p.fill_path_gradient(
                    &area,
                    FillRule::NonZero,
                    GradientShape::Linear(180.0),
                    &stops,
                    Rect::new(0.0, 0.0, width, height),
                );
                p.stroke_path(
                    &line,
                    StrokeStyle::new(2.0)
                        .cap(LineCap::Round)
                        .join(LineJoin::Round),
                    color,
                );
            }
        });
    ui.tooltip(&response, detail.to_string());
}

impl UiApp {
    pub(crate) fn page_traffic(&mut self, ui: &mut Ui<'_>) {
        self.traffic_export_dialog(ui);
        let lang = self.lang;
        let (has_snapshot, loading, refreshing, load_error, snapshot) = {
            let stats = &self.connections_ui.stats;
            (
                stats.has_snapshot,
                stats.loading,
                stats.refreshing,
                !stats.error.is_empty(),
                stats.snapshot.clone(),
            )
        };
        let mut refresh_clicked = false;
        page_header_with(ui, lang, Page::Traffic, |ui| {
            button_group(ui, |ui| {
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
        });
        if refresh_clicked {
            self.load_traffic_stats(true);
            self.start_load(LoadKind::Engine);
        }

        let tab = self.traffic_ui.tab;
        let tabs = vec![
            (TrafficTab::Live, tr(lang, "实时", "Live").to_string()),
            (TrafficTab::Trend, tr(lang, "趋势", "Trend").to_string()),
            (TrafficTab::Details, tr(lang, "明细", "Details").to_string()),
        ];
        let mut new_tab = tab;
        ui.tabs(&mut new_tab, &tabs).line();
        if new_tab != tab {
            self.traffic_ui.tab = new_tab;
        }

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

        let engine = self.engine.clone();
        let current_speed = engine
            .as_ref()
            .map(|engine| (engine.download_bps, engine.upload_bps))
            .or_else(|| {
                snapshot
                    .rate_history
                    .last()
                    .map(|point| (point.download_bps, point.upload_bps))
            });
        let history: Vec<TrafficRatePoint> = if !snapshot.rate_history.is_empty() {
            snapshot.rate_history.clone()
        } else {
            engine
                .as_ref()
                .map(|engine| engine.rate_history.clone())
                .unwrap_or_default()
        };

        traffic_kpi_strip(ui, lang, &snapshot, current_speed, &history);

        match tab {
            TrafficTab::Live => self.traffic_live_tab(ui, lang, &snapshot, current_speed),
            TrafficTab::Trend => self.traffic_trend_tab(ui, lang, &snapshot, &history),
            TrafficTab::Details => self.traffic_details_tab(ui, lang, &snapshot),
        }
    }

    fn traffic_live_tab(
        &mut self,
        ui: &mut Ui<'_>,
        lang: Lang,
        snapshot: &TrafficStatsSnapshot,
        current_speed: Option<(f64, f64)>,
    ) {
        let t = ui.theme();
        let up_color = traffic_up_color(&t);
        let down_color = traffic_down_color(&t);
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
            ui.row()
                .w_fill()
                .gap(16)
                .items_end()
                .flex_wrap()
                .children(|ui| {
                    let (down_text, up_text) = match current_speed {
                        Some((down, up)) => (format_bps(down), format_bps(up)),
                        None => ("—".to_string(), "—".to_string()),
                    };
                    let color_available = current_speed.is_some();
                    metric_cell(
                        ui,
                        MetricCell {
                            icon: Some((IconName::ArrowDown, 13.0)),
                            icon_gap: 5.0,
                            label: tr(lang, "下行", "Down"),
                            value: &down_text,
                            value_size: CONNECTIONS_STATS_TOTAL_VALUE_SIZE,
                            color: if color_available {
                                down_color
                            } else {
                                t.muted_foreground
                            },
                        },
                    );
                    metric_cell(
                        ui,
                        MetricCell {
                            icon: Some((IconName::ArrowUp, 13.0)),
                            icon_gap: 5.0,
                            label: tr(lang, "上行", "Up"),
                            value: &up_text,
                            value_size: CONNECTIONS_STATS_TOTAL_VALUE_SIZE,
                            color: if color_available {
                                up_color
                            } else {
                                t.muted_foreground
                            },
                        },
                    );
                });
        });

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
        let expanded = self.traffic_ui.ranks_expanded;
        let limit = if expanded {
            usize::MAX
        } else {
            TRAFFIC_RANK_DEFAULT_LIMIT
        };
        let has_more = rank_groups
            .iter()
            .any(|(_, _, items)| items.len() > TRAFFIC_RANK_DEFAULT_LIMIT);
        let columns = connections_stats_columns(ui.available_width());
        ui.grid_cols(columns).w_fill().gap(10).children(|ui| {
            for (title, kind, items) in rank_groups {
                let visible = if items.len() > limit {
                    &items[..limit]
                } else {
                    items
                };
                group_surface(ui, |ui| {
                    connections_rank_group(ui, lang, title, kind, visible);
                });
            }
        });
        if has_more {
            let mut toggle_clicked = false;
            let label = if expanded {
                tr(lang, "仅显示前 10 项", "Show top 10")
            } else {
                tr(lang, "展开全部排行", "Show all rankings")
            };
            button_group(ui, |ui| {
                if ui
                    .button(label)
                    .ghost()
                    .icon(if expanded {
                        IconName::ChevronRight
                    } else {
                        IconName::ChevronDown
                    })
                    .aria_label(label)
                    .clicked()
                {
                    toggle_clicked = true;
                }
            });
            if toggle_clicked {
                self.traffic_ui.ranks_expanded = !expanded;
            }
        }
    }

    fn traffic_trend_tab(
        &mut self,
        ui: &mut Ui<'_>,
        lang: Lang,
        snapshot: &TrafficStatsSnapshot,
        history: &[TrafficRatePoint],
    ) {
        let range = self.traffic_ui.trend_range;
        let mut new_range = range;
        ui.row()
            .w_fill()
            .items_center()
            .gap(8)
            .flex_wrap()
            .children(|ui| {
                field_label(ui, tr(lang, "时间范围", "Range"));
                ui.segmented(&mut new_range)
                    .aria_label(tr(lang, "趋势时间范围", "Trend range"))
                    .children(|group| {
                        for option in [
                            TrafficTrendRange::FiveMinutes,
                            TrafficTrendRange::Hour,
                            TrafficTrendRange::Day,
                            TrafficTrendRange::Week,
                        ] {
                            group.item(option, option.label(lang));
                        }
                    });
            });
        if new_range != range {
            self.traffic_ui.trend_range = new_range;
        }
        let range = self.traffic_ui.trend_range;
        let summary = traffic_trend_summary(history, range);
        if summary.points.is_empty() {
            group_surface(ui, |ui| {
                empty_state(
                    ui,
                    IconName::History,
                    tr(lang, "暂无趋势数据", "No trend history yet"),
                    tr(
                        lang,
                        "引擎运行并记录速率样本后，这里会显示上行与下行曲线。",
                        "Start the engine to record throughput samples; upload and download curves will appear here.",
                    ),
                );
            });
            return;
        }
        if summary.limited {
            let span = format_duration_seconds(summary.span_seconds);
            notice(
                ui,
                Tone::Neutral,
                None,
                &format!(
                    "后端仅保留约 2 分钟（120 个 1 秒采样），无法覆盖所选时间范围；下方显示实际可用的 {span} 数据。",
                    span = span
                ),
            );
        }
        let detail = format!(
            "{} {} · {} {}",
            tr(lang, "下行峰值", "Down peak"),
            format_bps(summary.download_peak_bps),
            tr(lang, "上行峰值", "Up peak"),
            format_bps(summary.upload_peak_bps),
        );
        let chart = traffic_trend_chart(&summary);
        let t = ui.theme();
        let down_color = traffic_down_color(&t);
        let up_color = traffic_up_color(&t);
        group_surface(ui, |ui| {
            ui.row()
                .w_fill()
                .items_center()
                .gap(10)
                .flex_wrap()
                .children(|ui| {
                    field_label(ui, tr(lang, "速率曲线", "Throughput curve"));
                    ui.spacer();
                    ui.row().items_center().gap(5).children(|ui| {
                        ui.icon(IconName::ArrowDown).size(13).text_color(down_color);
                        ui.text(tr(lang, "下行", "Down"))
                            .text_sm()
                            .muted()
                            .selectable();
                    });
                    ui.row().items_center().gap(5).children(|ui| {
                        ui.icon(IconName::ArrowUp).size(13).text_color(up_color);
                        ui.text(tr(lang, "上行", "Up"))
                            .text_sm()
                            .muted()
                            .selectable();
                    });
                });
            ui.grid_cols(2).w_fill().gap(12).children(|ui| {
                summary_cell(
                    ui,
                    tr(lang, "下行峰值", "Down peak"),
                    &format_bps(summary.download_peak_bps),
                    &format_bps(summary.download_peak_bps),
                );
                summary_cell(
                    ui,
                    tr(lang, "上行峰值", "Up peak"),
                    &format_bps(summary.upload_peak_bps),
                    &format_bps(summary.upload_peak_bps),
                );
                summary_cell(
                    ui,
                    tr(lang, "下行平均", "Down average"),
                    &format_bps(summary.download_average_bps),
                    &format_bps(summary.download_average_bps),
                );
                summary_cell(
                    ui,
                    tr(lang, "上行平均", "Up average"),
                    &format_bps(summary.upload_average_bps),
                    &format_bps(summary.upload_average_bps),
                );
            });
            traffic_trend_chart_view(ui, lang, &chart, &detail);
        });
        group_surface(ui, |ui| {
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
    }

    fn traffic_details_tab(
        &mut self,
        ui: &mut Ui<'_>,
        lang: Lang,
        snapshot: &TrafficStatsSnapshot,
    ) {
        let filter_values = traffic_closed_filter_values(&snapshot.recent_closed);
        let mut query = self.traffic_ui.detail_query.clone();
        let mut process = self.traffic_ui.detail_process.clone();
        let mut domain = self.traffic_ui.detail_domain.clone();
        let mut outbound = self.traffic_ui.detail_outbound.clone();
        let mut adapter = self.traffic_ui.detail_adapter.clone();
        let mut sort_key = self.traffic_ui.detail_sort_key;
        let mut ascending = self.traffic_ui.detail_sort_ascending;
        let mut page = self.traffic_ui.detail_page;
        let mut open_export = false;
        let process_options =
            traffic_filter_options(lang, "全部进程", "All processes", &filter_values.processes);
        let domain_options =
            traffic_filter_options(lang, "全部域名", "All domains", &filter_values.domains);
        let outbound_options =
            traffic_filter_options(lang, "全部出口", "All egress", &filter_values.outbounds);
        let adapter_options =
            traffic_filter_options(lang, "全部网卡", "All adapters", &filter_values.adapters);
        let sort_options: Vec<(usize, &str)> = TRAFFIC_DETAIL_SORT_KEYS
            .iter()
            .enumerate()
            .map(|(index, key)| (index, key.label(lang)))
            .collect();
        let mut sort_index = TRAFFIC_DETAIL_SORT_KEYS
            .iter()
            .position(|key| *key == sort_key)
            .unwrap_or(0);
        group_surface(ui, |ui| {
            form_row(ui, |ui| {
                ui.text_input(&mut query)
                    .placeholder(tr(
                        lang,
                        "搜索进程、域名、目标或出口",
                        "Search process, domain, target, or egress",
                    ))
                    .icon(IconName::Search)
                    .clearable()
                    .w(TRAFFIC_DETAIL_SEARCH_WIDTH)
                    .aria_label(tr(lang, "搜索流量明细", "Search traffic details"));
                ui.select(&mut process, &process_options)
                    .w(TRAFFIC_DETAIL_FILTER_WIDTH)
                    .aria_label(tr(lang, "按进程筛选", "Filter by process"))
                    .changed();
                ui.select(&mut domain, &domain_options)
                    .w(TRAFFIC_DETAIL_FILTER_WIDTH)
                    .aria_label(tr(lang, "按域名筛选", "Filter by domain"))
                    .changed();
                ui.select(&mut outbound, &outbound_options)
                    .w(TRAFFIC_DETAIL_FILTER_WIDTH)
                    .aria_label(tr(lang, "按出口筛选", "Filter by egress"))
                    .changed();
                ui.select(&mut adapter, &adapter_options)
                    .w(TRAFFIC_DETAIL_FILTER_WIDTH)
                    .aria_label(tr(lang, "按网卡筛选", "Filter by adapter"))
                    .changed();
                ui.select(&mut sort_index, &sort_options)
                    .w(TRAFFIC_DETAIL_SORT_WIDTH)
                    .aria_label(tr(lang, "排序字段", "Sort by"))
                    .changed();
                let arrow = if ascending { "↑" } else { "↓" };
                let direction_label = if ascending {
                    tr(lang, "升序", "Ascending")
                } else {
                    tr(lang, "降序", "Descending")
                };
                if ui
                    .button(arrow)
                    .outline()
                    .aria_label(format!(
                        "{} {}",
                        tr(lang, "排序方向", "Sort direction"),
                        direction_label
                    ))
                    .tooltip(direction_label.to_string())
                    .clicked()
                {
                    ascending = !ascending;
                }
            });
        });
        if let Some(key) = TRAFFIC_DETAIL_SORT_KEYS.get(sort_index) {
            sort_key = *key;
        }
        let filters_changed = query != self.traffic_ui.detail_query
            || process != self.traffic_ui.detail_process
            || domain != self.traffic_ui.detail_domain
            || outbound != self.traffic_ui.detail_outbound
            || adapter != self.traffic_ui.detail_adapter;
        let sort_changed = sort_key != self.traffic_ui.detail_sort_key
            || ascending != self.traffic_ui.detail_sort_ascending;
        self.traffic_ui.detail_query = query.clone();
        self.traffic_ui.detail_process = process.clone();
        self.traffic_ui.detail_domain = domain.clone();
        self.traffic_ui.detail_outbound = outbound.clone();
        self.traffic_ui.detail_adapter = adapter.clone();
        self.traffic_ui.detail_sort_key = sort_key;
        self.traffic_ui.detail_sort_ascending = ascending;
        if filters_changed || sort_changed {
            page = 0;
            self.traffic_ui.detail_page = 0;
        }

        let mut filtered = filter_traffic_closed_rows(
            &snapshot.recent_closed,
            &query,
            &process,
            &domain,
            &outbound,
            &adapter,
        );
        sort_traffic_closed_rows(&mut filtered, sort_key, ascending);
        let filtered_count = filtered.len();
        let total_count = snapshot.recent_closed.len();
        let matched_label = match lang {
            Lang::Zh => format!("显示 {} / {} 条", filtered_count, total_count),
            Lang::En => format!("{} of {} rows", filtered_count, total_count),
        };
        let outbounds: Vec<Outbound> = self.routing_ui.outbounds.clone();
        let t = ui.theme();
        let up_color = traffic_up_color(&t);
        let down_color = traffic_down_color(&t);
        group_surface(ui, |ui| {
            ui.row()
                .w_fill()
                .items_center()
                .gap(8)
                .flex_wrap()
                .children(|ui| {
                    ui.text(matched_label).text_sm().muted().selectable();
                    ui.spacer();
                    button_group(ui, |ui| {
                        if ui
                            .button(tr(lang, "导出", "Export"))
                            .outline()
                            .icon(IconName::Download)
                            .aria_label(tr(lang, "导出流量明细", "Export traffic details"))
                            .disabled(total_count == 0)
                            .clicked()
                        {
                            open_export = true;
                        }
                    });
                });
            if total_count == 0 {
                empty_state(
                    ui,
                    IconName::History,
                    tr(lang, "暂无已关闭连接", "No closed connections yet"),
                    tr(
                        lang,
                        "引擎记录已关闭连接后，可在这里搜索、筛选和导出。",
                        "Closed connections will appear here for search, filtering and export once the engine records them.",
                    ),
                );
            } else if filtered_count == 0 {
                empty_state(
                    ui,
                    IconName::Search,
                    tr(lang, "没有匹配的连接", "No matching connections"),
                    tr(
                        lang,
                        "调整关键词或进程、域名、出口、网卡筛选条件。",
                        "Adjust the keyword or process, domain, egress and adapter filters.",
                    ),
                );
            } else {
                let bounds = closed_connections_page_bounds(filtered_count, page);
                let mut page_bound = bounds.page;
                for connection in &filtered[bounds.start..bounds.end] {
                    connections_closed_row(ui, lang, connection, &outbounds, up_color, down_color);
                }
                if bounds.pages > 1 {
                    ui.row().w_fill().justify_center().pt(6).children(|ui| {
                        ui.pagination(&mut page_bound, bounds.pages)
                            .siblings(2)
                            .simple();
                    });
                }
                page = page_bound;
            }
        });
        self.traffic_ui.detail_page = page;
        if open_export {
            self.open_traffic_export();
        }
    }

    fn traffic_export_dialog(&mut self, ui: &mut Ui<'_>) {
        const KEY: &str = "traffic-export";
        if !self.traffic_export_ui.open {
            return;
        }
        let lang = self.lang;
        let pending = self.traffic_export_ui.pending;
        let mut format = self.traffic_export_ui.format.clone();
        let mut scope = self.traffic_export_ui.scope.clone();
        let mut path = self.traffic_export_ui.path.clone();
        let error = self.traffic_export_ui.error.clone();
        let total = self.connections_ui.stats.snapshot.recent_closed.len();
        let filtered_count = if scope == "filtered" {
            self.traffic_detail_filtered_rows().len()
        } else {
            total
        };
        let mut close = false;
        let mut submit = false;
        let format_label = tr(lang, "导出格式", "Export format");
        let scope_label = tr(lang, "导出范围", "Export scope");
        let filtered_label =
            tr(lang, "当前筛选", "Filtered").to_string() + " (" + &filtered_count.to_string() + ")";
        let all_label =
            tr(lang, "全部记录", "All rows").to_string() + " (" + &total.to_string() + ")";
        let ((), dismissed) = wide_dialog(
            ui,
            KEY,
            tr(lang, "导出流量明细", "Export traffic details"),
            tr(lang, "关闭", "Close"),
            |ui| {
                ui.grid_cols(2).w_fill().gap(8).children(|ui| {
                    ui.column().gap(6).children(|ui| {
                        field_label(ui, format_label);
                        ui.segmented(&mut format)
                            .aria_label(format_label)
                            .children(|group| {
                                group.item("json".to_string(), "JSON");
                                group.item("csv".to_string(), "CSV");
                            });
                    });
                    ui.column().gap(6).children(|ui| {
                        field_label(ui, scope_label);
                        ui.segmented(&mut scope)
                            .w_fill()
                            .aria_label(scope_label)
                            .children(|group| {
                                group.item("filtered".to_string(), filtered_label.clone());
                                group.item("all".to_string(), all_label.clone());
                            });
                    });
                });
                ui.column().gap(4).w_fill().children(|ui| {
                    field_label(ui, tr(lang, "导出路径", "Export path"));
                    ui.text_input(&mut path)
                        .placeholder("traffic-stats.json")
                        .mono()
                        .clearable()
                        .aria_label(tr(lang, "导出文件路径", "Export file path"))
                        .w_fill();
                });
                ui.text(tr(
                    lang,
                    "单次最多导出 300 条记录；路径缺少扩展名时会按所选格式补全。",
                    "Exports up to 300 rows at once; a missing extension follows the chosen format.",
                ))
                .text_sm()
                .muted()
                .selectable();
                if let Some(message) = error.clone() {
                    alert_error(
                        ui,
                        lang,
                        "导出流量明细失败",
                        "Failed to export traffic details",
                        &message,
                    );
                }
                ui.row().w_fill().justify_end().gap(8).pt(6).children(|ui| {
                    button_group(ui, |ui| {
                        if ui
                            .button(tr(lang, "取消", "Cancel"))
                            .outline()
                            .disabled(pending)
                            .clicked()
                        {
                            close = true;
                        }
                        if ui
                            .button(tr(lang, "导出", "Export"))
                            .primary()
                            .icon(IconName::Download)
                            .loading(pending)
                            .disabled(pending || path.trim().is_empty())
                            .clicked()
                        {
                            submit = true;
                        }
                    });
                });
            },
        );
        if format != "json" && format != "csv" {
            format = "json".into();
        }
        if format != self.traffic_export_ui.format {
            let updated = traffic_export_path_with_format(&path, &format);
            if !updated.is_empty() {
                path = updated;
            }
        }
        self.traffic_export_ui.format = format;
        self.traffic_export_ui.scope = scope;
        self.traffic_export_ui.path = path;
        if dismissed || close {
            self.close_traffic_export();
            return;
        }
        if submit {
            self.start_traffic_export();
        }
    }
}
