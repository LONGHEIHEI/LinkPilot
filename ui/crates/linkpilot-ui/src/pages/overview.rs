//! Overview engine/speed helpers and Overview page renderer.

use cpui::{
    ButtonVariant, Color, ColorStop, FillRule, GradientShape, IconName, LineCap, LineJoin, Path,
    Rect, StrokeStyle, Style, Theme, Tone, Ui,
};
use linkpilot_ipc::{AdapterView, EngineSnapshot, TrafficRatePoint};

use super::STRATEGIES;
use crate::design::*;
use crate::util::*;
use crate::{EngineBusy, LoadKind, OpTag, UiApp};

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

/// Resolves the Overview scheduling strategy from an optional local draft,
/// falling back to the persisted value and finally to round-robin when either
/// value is not one of the backend-supported strategies.
pub(crate) fn overview_strategy_selection<'a>(saved: &'a str, draft: Option<&'a str>) -> &'a str {
    let known = |value: &str| STRATEGIES.iter().any(|(id, _, _)| *id == value);
    draft.filter(|value| known(value)).unwrap_or_else(|| {
        if known(saved) {
            saved
        } else {
            STRATEGIES[0].0
        }
    })
}

pub(crate) fn overview_strategy_index(strategy: &str) -> usize {
    STRATEGIES
        .iter()
        .position(|(id, _, _)| *id == strategy)
        .unwrap_or(0)
}

/// Localized display label for a scheduling strategy id; unknown ids pass
/// through unchanged so backend data is never hidden.
pub(crate) fn overview_strategy_label(lang: Lang, strategy: &str) -> String {
    STRATEGIES
        .iter()
        .find(|(id, _, _)| *id == strategy)
        .map(|(_, zh, en)| tr(lang, zh, en).to_string())
        .unwrap_or_else(|| strategy.to_string())
}

/// Resolves the Overview engine start mode from an optional local draft,
/// falling back to the persisted value and finally to TUN when either value
/// is not one of the engine-supported start modes.
pub(crate) fn overview_start_mode_selection(mode: &str, draft: Option<&str>) -> &'static str {
    let known = |value: &str| matches!(value, "tun" | "proxy");
    if let Some(draft) = draft.filter(|value| known(value)) {
        return if draft == "proxy" { "proxy" } else { "tun" };
    }
    if mode == "proxy" {
        "proxy"
    } else {
        "tun"
    }
}

/// Maps an Overview engine phase to its display tone and localized label.
/// Missing or internal phases become a localized unavailable state; known
/// phases get semantic tones and wording while unknown phases pass through.
pub(crate) fn overview_engine_phase_display(lang: Lang, phase: &str) -> (Tone, String) {
    match phase.trim() {
        "" | "unknown" => (Tone::Warning, tr(lang, "不可用", "Unavailable").to_string()),
        "running" => (Tone::Success, tr(lang, "运行中", "Running").to_string()),
        "starting" => (Tone::Warning, tr(lang, "启动中", "Starting").to_string()),
        "stopping" => (Tone::Warning, tr(lang, "停止中", "Stopping").to_string()),
        "degraded" => (Tone::Warning, tr(lang, "降级运行", "Degraded").to_string()),
        "stopped" => (Tone::Neutral, tr(lang, "已停止", "Stopped").to_string()),
        "failed" => (Tone::Danger, tr(lang, "失败", "Failed").to_string()),
        other => (Tone::Neutral, other.to_string()),
    }
}

/// Formatted live throughput readout for the Overview Engine card.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OverviewSpeedDisplay {
    pub available: bool,
    pub download: String,
    pub upload: String,
}

/// Builds the Overview Download/Upload readout. A missing engine snapshot is
/// rendered as an explicit unavailable state with em-dash values so safe
/// preview never shows fake zero throughput as if it were live data.
pub(crate) fn overview_speed_display(engine: Option<&EngineSnapshot>) -> OverviewSpeedDisplay {
    match engine {
        Some(engine) => OverviewSpeedDisplay {
            available: true,
            download: format_bps(engine.download_bps),
            upload: format_bps(engine.upload_bps),
        },
        None => OverviewSpeedDisplay {
            available: false,
            download: "—".to_string(),
            upload: "—".to_string(),
        },
    }
}

pub(crate) fn overview_speed_colors(theme: &Theme, available: bool) -> (Color, Color) {
    if available {
        (traffic_down_color(theme), traffic_up_color(theme))
    } else {
        (theme.muted_foreground, theme.muted_foreground)
    }
}

/// Formatted live upload/download speed pair for one Overview adapter row.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OverviewAdapterSpeedDisplay {
    pub available: bool,
    pub download: String,
    pub upload: String,
}

/// Resolves per-adapter throughput from the running engine snapshot. Missing
/// snapshots, non-running phases, unmatched adapters and unavailable samples
/// render explicit em-dash values instead of fake zero traffic.
pub(crate) fn overview_adapter_speed_display(
    engine: Option<&EngineSnapshot>,
    adapter_name: &str,
) -> OverviewAdapterSpeedDisplay {
    let runtime = engine
        .filter(|engine| engine.phase.trim() == "running")
        .and_then(|engine| {
            engine
                .adapters
                .iter()
                .find(|adapter| adapter.id == adapter_name)
        })
        .filter(|adapter| adapter.rate_available);
    match runtime {
        Some(adapter) => OverviewAdapterSpeedDisplay {
            available: true,
            download: format_bps(adapter.download_bps),
            upload: format_bps(adapter.upload_bps),
        },
        None => OverviewAdapterSpeedDisplay {
            available: false,
            download: "—".to_string(),
            upload: "—".to_string(),
        },
    }
}

/// Normalized recent throughput curve for the Overview hero. X runs across
/// the sample window 0..1 and Y is each series value divided by the shared
/// maximum, clamped to 0..1.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct OverviewSpeedChart {
    pub max_bps: f32,
    pub download: Vec<(f32, f32)>,
    pub upload: Vec<(f32, f32)>,
}

impl OverviewSpeedChart {
    pub(crate) fn is_empty(&self) -> bool {
        self.download.is_empty() && self.upload.is_empty()
    }
}

fn overview_chart_bps(value: f64) -> f32 {
    if value.is_finite() && value > 0.0 {
        value.min(f32::MAX as f64) as f32
    } else {
        0.0
    }
}

/// Builds the bounded Overview speed chart from the recent rate history,
/// keeping the newest points and sanitizing non-finite or negative samples.
pub(crate) fn overview_speed_chart(history: &[TrafficRatePoint]) -> OverviewSpeedChart {
    let start = history.len().saturating_sub(OVERVIEW_RATE_HISTORY_MAX);
    let points = &history[start..];
    let max_bps = points
        .iter()
        .map(|point| {
            overview_chart_bps(point.download_bps).max(overview_chart_bps(point.upload_bps))
        })
        .fold(0.0_f32, f32::max);
    let last_index = points.len().saturating_sub(1);
    let x_at = |index: usize| {
        if last_index == 0 {
            0.0
        } else {
            index as f32 / last_index as f32
        }
    };
    let y_at = |value: f32| {
        if max_bps > 0.0 {
            (value / max_bps).clamp(0.0, 1.0)
        } else {
            0.0
        }
    };
    let download = points
        .iter()
        .enumerate()
        .map(|(index, point)| (x_at(index), y_at(overview_chart_bps(point.download_bps))))
        .collect();
    let upload = points
        .iter()
        .enumerate()
        .map(|(index, point)| (x_at(index), y_at(overview_chart_bps(point.upload_bps))))
        .collect();
    OverviewSpeedChart {
        max_bps,
        download,
        upload,
    }
}

fn overview_chart_series_points(series: &[(f32, f32)]) -> Vec<(f32, f32)> {
    if series.len() == 1 {
        vec![(0.0, series[0].1), (1.0, series[0].1)]
    } else {
        series.to_vec()
    }
}

fn overview_speed_detail(lang: Lang, speed: &OverviewSpeedDisplay) -> String {
    if speed.available {
        format!(
            "{} {} · {} {}",
            tr(lang, "下行", "Down"),
            speed.download,
            tr(lang, "上行", "Up"),
            speed.upload
        )
    } else {
        tr(lang, "暂无速率数据", "No speed data yet").to_string()
    }
}

fn render_overview_speed_chart(
    ui: &mut Ui<'_>,
    lang: Lang,
    chart: &OverviewSpeedChart,
    speed: &OverviewSpeedDisplay,
    chart_width: f32,
    chart_height: f32,
) {
    let t = ui.theme();
    let detail = overview_speed_detail(lang, speed);
    if chart.is_empty() || chart.max_bps <= 0.0 {
        let baseline_color = t.border.alpha(0.45);
        ui.stack().w(chart_width).h(chart_height).children(|ui| {
            let response = ui
                .canvas(chart_width, chart_height)
                .aria_label(tr(lang, "近期速率曲线", "Recent throughput curve"))
                .paint(|p| {
                    let (width, height) = p.size();
                    if width <= 0.0 || height <= 0.0 {
                        return;
                    }
                    let baseline_y = (height - 3.0).max(3.0);
                    p.line((0.0, baseline_y), (width, baseline_y), 1.0, baseline_color);
                });
            ui.tooltip(&response, detail);
            ui.container(
                Style::default()
                    .w_fill()
                    .h_fill()
                    .items_center()
                    .justify_center(),
            )
            .children(|ui| {
                ui.text(tr(lang, "暂无速率数据", "No speed data yet"))
                    .text_size(12.0)
                    .text_color(t.muted_foreground.alpha(0.8));
            });
        });
        return;
    }
    let response = ui
        .canvas(chart_width, chart_height)
        .aria_label(tr(lang, "近期速率曲线", "Recent throughput curve"))
        .paint(|p| {
            let (width, height) = p.size();
            if width <= 0.0 || height <= 0.0 {
                return;
            }
            let plot_top = 3.0_f32;
            let baseline_y = (height - 3.0).max(plot_top);
            let plot_height = (baseline_y - plot_top).max(1.0);
            let baseline_color = t.border.alpha(0.5);
            p.line((0.0, baseline_y), (width, baseline_y), 1.0, baseline_color);
            for (series, color) in [
                (&chart.upload, traffic_up_color(&t)),
                (&chart.download, traffic_down_color(&t)),
            ] {
                if series.is_empty() {
                    continue;
                }
                let points = overview_chart_series_points(series);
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
                    ColorStop::new(color.alpha(0.20), 0.0),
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
    ui.tooltip(&response, detail);
}

/// Reserves extra top inset above the hero speed chart so the curve sits lower
/// than the readout row without moving the refresh button or card padding.
fn overview_speed_chart_slot(
    ui: &mut Ui<'_>,
    lang: Lang,
    chart: &OverviewSpeedChart,
    speed: &OverviewSpeedDisplay,
    chart_width: f32,
    chart_height: f32,
) {
    ui.column()
        .items_end()
        .pt(OVERVIEW_SPEED_CHART_TOP_GAP)
        .children(|ui| {
            render_overview_speed_chart(ui, lang, chart, speed, chart_width, chart_height);
        });
}

struct OverviewSpeedCell<'a> {
    icon: IconName,
    label: &'a str,
    value: &'a str,
    color: Color,
    available: bool,
    value_size: f32,
}

/// Splits a formatted speed value such as `"1.2 MB/s"` into its number and
/// muted unit; em-dashes and unit-less values stay whole.
pub(crate) fn overview_speed_value_parts(value: &str) -> (&str, Option<&str>) {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed == "—" {
        return (value, None);
    }
    match trimmed.rsplit_once(' ') {
        Some((number, unit)) if !number.is_empty() && !unit.is_empty() => (number, Some(unit)),
        _ => (trimmed, None),
    }
}

fn overview_speed_cell(ui: &mut Ui<'_>, cell: OverviewSpeedCell<'_>) {
    let t = ui.theme();
    let label_color = if cell.available {
        cell.color
    } else {
        t.muted_foreground
    };
    let value_color = if cell.available {
        t.foreground
    } else {
        t.muted_foreground
    };
    let (number, unit) = overview_speed_value_parts(cell.value);
    let value_line_height = if cell.value_size >= OVERVIEW_SPEED_VALUE_SIZE {
        OVERVIEW_SPEED_VALUE_LINE_HEIGHT
    } else {
        OVERVIEW_SPEED_VALUE_LINE_HEIGHT_COMPACT
    };
    ui.column().gap(2).items_start().children(|ui| {
        ui.row().items_center().gap(6).children(|ui| {
            ui.icon(cell.icon).size(15.0).text_color(label_color);
            ui.text(cell.label.to_string())
                .text_size(OVERVIEW_SPEED_LABEL_SIZE)
                .font_medium()
                .text_color(label_color)
                .selectable();
        });
        ui.row().items_baseline().gap(3).children(|ui| {
            #[rustfmt::skip]
            let number_text = ui.text(number.to_string())
                .text_size(cell.value_size)
                .font_semibold()
                .tabular_nums(true)
                .line_height(value_line_height)
                .text_color(value_color);
            number_text.selectable();
            if let Some(unit) = unit {
                ui.text(unit.to_string())
                    .text_size(OVERVIEW_SPEED_UNIT_SIZE)
                    .font_medium()
                    .text_color(t.muted_foreground);
            }
        });
    });
}

fn overview_speed_cells(
    ui: &mut Ui<'_>,
    lang: Lang,
    speed: &OverviewSpeedDisplay,
    gap: f32,
    value_size: f32,
) {
    let t = ui.theme();
    let (down_color, up_color) = overview_speed_colors(&t, speed.available);
    ui.row().items_start().gap(gap).children(|ui| {
        overview_speed_cell(
            ui,
            OverviewSpeedCell {
                icon: IconName::ArrowDown,
                label: tr(lang, "下行", "Down"),
                value: &speed.download,
                color: down_color,
                available: speed.available,
                value_size,
            },
        );
        overview_speed_cell(
            ui,
            OverviewSpeedCell {
                icon: IconName::ArrowUp,
                label: tr(lang, "上行", "Up"),
                value: &speed.upload,
                color: up_color,
                available: speed.available,
                value_size,
            },
        );
    });
}

fn overview_meta_chip(ui: &mut Ui<'_>, label: &str, value: &str, tooltip: Option<&str>) {
    let t = ui.theme();
    let (_, response) = ui
        .container(
            Style::row()
                .items_center()
                .h(OVERVIEW_CHIP_H)
                .px(OVERVIEW_CHIP_PADDING_X)
                .gap(OVERVIEW_CHIP_GAP)
                .rounded(OVERVIEW_CHIP_RADIUS)
                .bg(chip_bg(&t)),
        )
        .children_with_response(|ui| {
            ui.text(label.to_string())
                .text_size(OVERVIEW_CHIP_LABEL_SIZE)
                .text_color(t.muted_foreground);
            ui.text(value.to_string())
                .text_size(OVERVIEW_CHIP_VALUE_SIZE)
                .font_medium()
                .text_color(t.foreground);
        });
    if let Some(tooltip) = tooltip {
        ui.tooltip(&response, tooltip.to_string());
    }
}

fn overview_meta_warning(ui: &mut Ui<'_>, text: &str) {
    let t = ui.theme();
    ui.row().items_center().gap(5).children(|ui| {
        status_dot(ui, Tone::Warning);
        ui.text(text.to_string())
            .text_size(OVERVIEW_CHIP_VALUE_SIZE)
            .font_medium()
            .text_color(t.warning)
            .selectable();
    });
}

fn overview_status_ring(ui: &mut Ui<'_>, tone: Tone) {
    let t = ui.theme();
    let dot = if tone == Tone::Neutral {
        t.muted_foreground
    } else {
        tone_color(&t, tone)
    };
    let halo = status_halo(&t, tone);
    ui.container(
        Style::default()
            .w(18)
            .h(18)
            .rounded(STATUS_RING_RADIUS)
            .bg(halo)
            .items_center()
            .justify_center(),
    )
    .children(|ui| {
        ui.column().w(8).h(8).rounded_full().bg(dot);
    });
}

struct OverviewStatusTitle<'a> {
    lang: Lang,
    phase: &'a str,
    phase_tone: Tone,
    phase_label: &'a str,
    mode: &'a str,
    wide: bool,
}

fn overview_adapter_empty(ui: &mut Ui<'_>, lang: Lang, wide: bool, hidden_count: usize) {
    let t = ui.theme();
    let title = if hidden_count > 0 {
        tr(
            lang,
            "当前活动网卡均已隐藏",
            "All active adapters are hidden",
        )
    } else {
        tr(lang, "没有可用网卡", "No adapters found")
    };
    let description = if hidden_count > 0 {
        tr(
            lang,
            "请在设置中关闭“隐藏虚拟网卡”以查看和选择。",
            "Turn off “Hide virtual adapters” in Settings to view and select adapters.",
        )
    } else {
        tr(
            lang,
            "点击“刷新网卡”重新枚举系统网络适配器。",
            "Use Refresh adapters to enumerate system interfaces.",
        )
    };
    ui.column()
        .w_fill()
        .items_center()
        .justify_center()
        .gap(OVERVIEW_EMPTY_GAP)
        .p(OVERVIEW_EMPTY_PADDING)
        .min_h(if wide {
            OVERVIEW_SCHEDULING_LIST_MIN_H
        } else {
            0.0
        })
        .children(|ui| {
            ui.container(
                Style::default()
                    .w(OVERVIEW_EMPTY_ICON_TILE)
                    .h(OVERVIEW_EMPTY_ICON_TILE)
                    .rounded(OVERVIEW_EMPTY_ICON_TILE / 2.0)
                    .bg(t.muted.alpha(if t.is_dark() { 0.60 } else { 0.55 }))
                    .items_center()
                    .justify_center(),
            )
            .children(|ui| {
                ui.icon(IconName::Wifi)
                    .size(OVERVIEW_EMPTY_ICON_SIZE)
                    .text_color(t.muted_foreground);
            });
            ui.text(title)
                .text_size(OVERVIEW_EMPTY_TITLE_SIZE)
                .font_semibold()
                .text_color(t.foreground)
                .tooltip(description.to_string())
                .selectable();
        });
}

struct OverviewEngineButton<'a> {
    icon: IconName,
    short_label: &'a str,
    label: &'a str,
    variant: ButtonVariant,
    loading: bool,
    disabled: bool,
    animate: bool,
}

fn overview_engine_button(ui: &mut Ui<'_>, button: OverviewEngineButton<'_>) -> bool {
    let theme = ui.theme();
    let foreground = match button.variant {
        ButtonVariant::Primary => theme.accent_foreground,
        ButtonVariant::Danger => theme.danger_foreground,
        ButtonVariant::Secondary => theme.secondary_foreground,
        ButtonVariant::Outline | ButtonVariant::Ghost | ButtonVariant::Link => theme.foreground,
    };
    let opacity = if button.disabled && !button.loading {
        theme.disabled_opacity
    } else {
        1.0
    };
    ui.stack()
        .min_w(OVERVIEW_ENGINE_BUTTON_MIN_WIDTH)
        .justify_center()
        .items_center()
        .children(|ui| {
            let clicked = ui
                .button("")
                .w_fill()
                .variant(button.variant)
                .tooltip(button.label)
                .aria_label(button.label)
                .disabled(button.disabled)
                .clicked();
            ui.container(Style::default().opacity(opacity))
                .text_color(foreground)
                .children(|ui| {
                    ui.row()
                        .items_center()
                        .justify_center()
                        .gap(6)
                        .children(|ui| {
                            if button.loading {
                                if button.animate {
                                    ui.spinner().size(14.0);
                                } else {
                                    static_loading_spinner(ui, foreground);
                                }
                            } else {
                                ui.icon(button.icon).size(OVERVIEW_ENGINE_BUTTON_ICON);
                            }
                            ui.text(button.short_label.to_string())
                                .text_size(13.0)
                                .font_medium();
                        });
                });
            clicked
        })
}

fn push_unique_address(target: &mut Vec<String>, value: &str) {
    let trimmed = value.trim();
    if !trimmed.is_empty() && !target.iter().any(|existing| existing == trimmed) {
        target.push(trimmed.to_string());
    }
}

/// Compact adapter IP summary for the second row of each adapter item. Prefers
/// the full read-only IPv4/IPv6 lists from the backend and falls back to the
/// legacy single-address fields for older backends and mock data.
pub(crate) fn adapter_ip_display(lang: Lang, adapter: &AdapterView) -> String {
    let mut ipv4 = Vec::new();
    let mut ipv6 = Vec::new();
    for address in &adapter.ipv4_addresses {
        push_unique_address(&mut ipv4, address);
    }
    for address in &adapter.ipv6_addresses {
        push_unique_address(&mut ipv6, address);
    }
    if ipv4.is_empty() {
        push_unique_address(&mut ipv4, &adapter.address);
    }
    if ipv6.is_empty() {
        if let Some(source) = &adapter.source_ipv6 {
            push_unique_address(&mut ipv6, source);
        }
    }
    let mut parts = Vec::new();
    if !ipv4.is_empty() {
        parts.push(format!("IPv4 {}", ipv4.join(", ")));
    }
    if !ipv6.is_empty() {
        parts.push(format!("IPv6 {}", ipv6.join(", ")));
    }
    if parts.is_empty() {
        tr(lang, "无 IP 地址", "No IP address").to_string()
    } else {
        parts.join(" · ")
    }
}

impl UiApp {
    pub(crate) fn render_page(&mut self, ui: &mut Ui<'_>) {
        match self.page {
            Page::Overview => self.page_overview(ui),
            Page::Connections => self.page_connections(ui),
            Page::Traffic => self.page_traffic(ui),
            Page::Blocked => self.page_blocked(ui),
            Page::Routing => self.page_routing(ui),
            Page::RuleSets => self.page_rulesets(ui),
            Page::Dns => self.page_dns(ui),
            Page::Diagnostics => self.page_diagnostics(ui),
            Page::Plugins => self.page_plugins(ui),
            Page::Settings => self.page_settings(ui),
        }
    }

    fn page_overview(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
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
        ui.column()
            .w_fill()
            .gap(OVERVIEW_SURFACE_GAP)
            .children(|ui| {
                self.overview_engine_surface(ui, lang, &mode, &strategy);
                self.overview_metrics_strip(ui, lang);
                self.overview_scheduling_surface(ui, lang, &mode, &strategy);
            });
    }

    /// Page-level refresh hosted on the first Overview card. Keeps the
    /// original snapshot reload, icon, tooltip/ARIA "刷新 / Refresh" label and
    /// generous 30 px icon-only ghost hit area while staying visually quiet.
    fn overview_refresh_button(&mut self, ui: &mut Ui<'_>, lang: Lang) {
        let label = tr(lang, "刷新", "Refresh");
        if ui
            .button(label)
            .ghost()
            .icon(IconName::Refresh)
            .icon_only()
            .tooltip(label)
            .aria_label(label)
            .clicked()
        {
            self.start_load(LoadKind::Engine);
            self.start_load(LoadKind::Tray);
            self.start_load(LoadKind::Adapters);
            self.load_traffic_stats(false);
        }
    }

    fn overview_engine_surface(&mut self, ui: &mut Ui<'_>, lang: Lang, mode: &str, strategy: &str) {
        let phase = overview_engine_raw_phase(
            self.engine.as_ref().map(|engine| engine.phase.as_str()),
            self.tray_status.as_ref().map(|tray| tray.phase.as_str()),
        )
        .to_string();
        let (phase_tone, phase_label) = overview_engine_phase_display(lang, &phase);
        let speed = overview_speed_display(self.engine.as_ref());
        let rate_chart = overview_speed_chart(
            self.engine
                .as_ref()
                .map(|engine| engine.rate_history.as_slice())
                .unwrap_or(&[]),
        );
        let wide = ui.available_width() >= OVERVIEW_TWO_COLUMN_MIN_WIDTH;
        let t = ui.theme();
        // Hero surface: engine status and controls on the left, live speed on
        // the right in wide layouts and in a band when stacked.
        let (hero_pad_top, hero_pad_x, hero_pad_bottom) = if wide {
            (
                OVERVIEW_HERO_PADDING_TOP,
                OVERVIEW_HERO_PADDING_X,
                OVERVIEW_HERO_PADDING_BOTTOM,
            )
        } else {
            (
                OVERVIEW_HERO_PADDING_TOP_COMPACT,
                OVERVIEW_HERO_PADDING_X_COMPACT,
                OVERVIEW_HERO_PADDING_BOTTOM_COMPACT,
            )
        };
        group_surface_with(
            ui,
            |style| {
                let style = style
                    .px(hero_pad_x)
                    .pt(hero_pad_top)
                    .pb(hero_pad_bottom)
                    .gap(if wide {
                        OVERVIEW_HERO_GAP
                    } else {
                        OVERVIEW_HERO_GAP_COMPACT
                    })
                    .bg_gradient(hero_surface_gradient(&t))
                    .border(1, hero_stroke(&t))
                    .rounded(OVERVIEW_HERO_RADIUS)
                    .shadow(
                        OVERVIEW_HERO_SHADOW_BLUR,
                        OVERVIEW_HERO_SHADOW_OFFSET,
                        hero_shadow(&t),
                    );
                if wide {
                    style.min_h(OVERVIEW_HERO_MIN_H)
                } else {
                    style
                }
            },
            |ui| {
                if wide {
                    ui.row()
                        .w_fill()
                        .items_start()
                        .gap(OVERVIEW_HERO_COLUMN_GAP)
                        .children(|ui| {
                            ui.column().w_fill().gap(OVERVIEW_HERO_GAP).children(|ui| {
                                ui.column().gap(OVERVIEW_STATUS_SUBINFO_GAP).children(|ui| {
                                    self.overview_engine_status_title(
                                        ui,
                                        OverviewStatusTitle {
                                            lang,
                                            phase: &phase,
                                            phase_tone,
                                            phase_label: &phase_label,
                                            mode,
                                            wide,
                                        },
                                    );
                                    self.overview_engine_subinfo(ui, lang);
                                });
                                self.overview_engine_controls(ui, lang, &phase, mode);
                                self.overview_engine_meta(ui, lang, strategy);
                            });
                            ui.column()
                                .w(OVERVIEW_SPEED_COLUMN_WIDTH)
                                .items_end()
                                .gap(10)
                                .children(|ui| {
                                    ui.row()
                                        .w_fill()
                                        .items_start()
                                        .justify_end()
                                        .gap(12)
                                        .children(|ui| {
                                            overview_speed_cells(
                                                ui,
                                                lang,
                                                &speed,
                                                24.0,
                                                OVERVIEW_SPEED_VALUE_SIZE,
                                            );
                                            self.overview_refresh_button(ui, lang);
                                        });
                                    overview_speed_chart_slot(
                                        ui,
                                        lang,
                                        &rate_chart,
                                        &speed,
                                        OVERVIEW_SPEED_CHART_WIDTH,
                                        OVERVIEW_SPEED_CHART_HEIGHT,
                                    );
                                });
                        });
                } else {
                    // Narrow layout: stack status, speed band, controls and meta.
                    ui.row().w_fill().items_start().gap(12).children(|ui| {
                        ui.column()
                            .w_fill()
                            .gap(OVERVIEW_STATUS_SUBINFO_GAP)
                            .children(|ui| {
                                self.overview_engine_status_title(
                                    ui,
                                    OverviewStatusTitle {
                                        lang,
                                        phase: &phase,
                                        phase_tone,
                                        phase_label: &phase_label,
                                        mode,
                                        wide,
                                    },
                                );
                                self.overview_engine_subinfo(ui, lang);
                            });
                        self.overview_refresh_button(ui, lang);
                    });
                    ui.row()
                        .w_fill()
                        .items_end()
                        .justify_between()
                        .gap(16)
                        .children(|ui| {
                            overview_speed_cells(
                                ui,
                                lang,
                                &speed,
                                20.0,
                                OVERVIEW_SPEED_VALUE_SIZE_COMPACT,
                            );
                            overview_speed_chart_slot(
                                ui,
                                lang,
                                &rate_chart,
                                &speed,
                                OVERVIEW_SPEED_CHART_WIDTH_COMPACT,
                                OVERVIEW_SPEED_CHART_HEIGHT_COMPACT,
                            );
                        });
                    self.overview_engine_controls(ui, lang, &phase, mode);
                    self.overview_engine_meta(ui, lang, strategy);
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
                if ui.with_theme(dialog_theme(&ui.theme()), |ui| {
                    ui.alert_dialog(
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
                }) {
                    self.start_op(OpTag::EngineStop);
                }
            },
        );
    }

    fn overview_engine_status_title(&self, ui: &mut Ui<'_>, title: OverviewStatusTitle<'_>) {
        let OverviewStatusTitle {
            lang,
            phase,
            phase_tone,
            phase_label,
            mode,
            wide,
        } = title;
        let loading = self.engine.is_none() && self.engine_err.is_none();
        let t = ui.theme();
        let (tone, label, color) = if loading {
            (
                Tone::Neutral,
                tr(lang, "读取中…", "Loading…").to_string(),
                t.muted_foreground,
            )
        } else {
            let color = match phase_tone {
                Tone::Neutral => t.foreground,
                other => tone_color(&t, other),
            };
            (phase_tone, phase_label.to_string(), color)
        };
        let mode_copy = if mode == "proxy" {
            tr(lang, "· 系统代理", "· System Proxy")
        } else {
            tr(lang, "· TUN 模式", "· TUN mode")
        };
        ui.row().gap(10).items_center().flex_wrap().children(|ui| {
            overview_status_ring(ui, tone);
            ui.text(label)
                .text_size(if wide {
                    OVERVIEW_STATUS_SIZE
                } else {
                    OVERVIEW_STATUS_SIZE_COMPACT
                })
                .font_semibold()
                .line_height(if wide {
                    OVERVIEW_STATUS_LINE_HEIGHT
                } else {
                    OVERVIEW_STATUS_LINE_HEIGHT_COMPACT
                })
                .text_color(color)
                .when(!loading && !phase.trim().is_empty(), |title| {
                    title.tooltip(phase.to_string())
                })
                .selectable();
            ui.text(mode_copy.to_string())
                .text_size(OVERVIEW_STATUS_MODE_SIZE)
                .font_medium()
                .text_color(t.muted_foreground)
                .selectable();
        });
    }

    fn overview_engine_subinfo(&self, ui: &mut Ui<'_>, lang: Lang) {
        if self.engine.is_none() && self.engine_err.is_none() {
            let placeholder = ui.text("—").text_sm().muted();
            placeholder.selectable();
            return;
        }
        if let Some(engine) = &self.engine {
            ui.row().gap(10).items_center().flex_wrap().children(|ui| {
                let (tone, core_raw, core_label) = if engine.core_connected {
                    (
                        Tone::Success,
                        "core ok",
                        tr(lang, "内核已连接", "Core connected"),
                    )
                } else {
                    (
                        Tone::Warning,
                        "core offline",
                        tr(lang, "内核离线", "Core offline"),
                    )
                };
                status_text_tip(ui, tone, core_label, core_raw);
                if engine.core_elevated {
                    let t = ui.theme();
                    ui.text(tr(lang, "管理员", "Administrator"))
                        .text_sm()
                        .font_medium()
                        .text_color(t.accent)
                        .selectable();
                }
                if let Some(version) = &engine.core_version {
                    let version_text = ui.text(version.clone()).text_sm().mono().muted();
                    version_text.selectable();
                }
            });
        }
    }

    fn overview_engine_controls(&mut self, ui: &mut Ui<'_>, lang: Lang, phase: &str, mode: &str) {
        let mut start_mode =
            overview_start_mode_selection(mode, self.engine_start_mode_draft.as_deref());
        let mode_label = tr(lang, "启动模式", "Start mode");
        let engine_busy = self.engine_busy;
        let busy = engine_busy.is_some();
        let restart_available = matches!(phase, "running" | "degraded") && !busy;
        ui.with_theme(form_control_theme(&ui.theme()), |ui| {
            ui.row()
                .w_fill()
                .gap(10)
                .items_center()
                .flex_wrap()
                .children(|ui| {
                    let mode_changed = ui.column().w(OVERVIEW_START_MODE_WIDTH).children(|ui| {
                        ui.segmented(&mut start_mode)
                            .w_fill()
                            .aria_label(mode_label)
                            .children(|group| {
                                group.item("tun", tr(lang, "TUN 模式", "TUN mode"));
                                group.item("proxy", tr(lang, "系统代理", "System Proxy"));
                            })
                    });
                    if mode_changed {
                        self.engine_start_mode_draft = Some(start_mode.to_string());
                    }
                    button_group(ui, |ui| {
                        let start_label = tr(lang, "启动引擎", "Start engine");
                        if overview_engine_button(
                            ui,
                            OverviewEngineButton {
                                icon: IconName::Play,
                                short_label: tr(lang, "启动", "Start"),
                                label: start_label,
                                variant: ButtonVariant::Primary,
                                loading: engine_busy == Some(EngineBusy::Start),
                                disabled: busy,
                                animate: self.animations_enabled(),
                            },
                        ) {
                            self.start_op(OpTag::EngineStart {
                                mode: Some(start_mode.to_string()),
                            });
                        }
                        let stop_label = tr(lang, "停止引擎", "Stop engine");
                        let stop_clicked = if phase != "running" || busy {
                            ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                                overview_engine_button(
                                    ui,
                                    OverviewEngineButton {
                                        icon: IconName::Stop,
                                        short_label: tr(lang, "停止", "Stop"),
                                        label: stop_label,
                                        variant: ButtonVariant::Primary,
                                        loading: engine_busy == Some(EngineBusy::Stop),
                                        disabled: true,
                                        animate: self.animations_enabled(),
                                    },
                                )
                            })
                        } else {
                            ui.with_theme(danger_button_theme(&ui.theme()), |ui| {
                                overview_engine_button(
                                    ui,
                                    OverviewEngineButton {
                                        icon: IconName::Stop,
                                        short_label: tr(lang, "停止", "Stop"),
                                        label: stop_label,
                                        variant: ButtonVariant::Danger,
                                        loading: false,
                                        disabled: false,
                                        animate: self.animations_enabled(),
                                    },
                                )
                            })
                        };
                        if stop_clicked {
                            ui.open_dialog("confirm-engine-stop");
                        }
                        let restart_label = tr(lang, "重启引擎", "Restart engine");
                        let restart_clicked = if restart_available {
                            overview_engine_button(
                                ui,
                                OverviewEngineButton {
                                    icon: IconName::RotateCcw,
                                    short_label: tr(lang, "重启", "Restart"),
                                    label: restart_label,
                                    variant: ButtonVariant::Secondary,
                                    loading: engine_busy == Some(EngineBusy::Restart),
                                    disabled: false,
                                    animate: self.animations_enabled(),
                                },
                            )
                        } else {
                            ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                                overview_engine_button(
                                    ui,
                                    OverviewEngineButton {
                                        icon: IconName::RotateCcw,
                                        short_label: tr(lang, "重启", "Restart"),
                                        label: restart_label,
                                        variant: ButtonVariant::Secondary,
                                        loading: engine_busy == Some(EngineBusy::Restart),
                                        disabled: true,
                                        animate: self.animations_enabled(),
                                    },
                                )
                            })
                        };
                        if restart_clicked {
                            self.start_op(OpTag::EngineRestart);
                        }
                    });
                });
        });
    }

    fn overview_engine_meta(&self, ui: &mut Ui<'_>, lang: Lang, strategy: &str) {
        if let Some(engine) = &self.engine {
            let raw_strategy = engine.strategy.as_deref().unwrap_or(strategy);
            let strategy_label = overview_strategy_label(lang, raw_strategy);
            let tcp_profile = engine.tcp_profile.as_deref().unwrap_or("—");
            ui.row()
                .w_fill()
                .gap(8)
                .items_center()
                .flex_wrap()
                .children(|ui| {
                    overview_meta_chip(
                        ui,
                        tr(lang, "策略", "Strategy"),
                        &strategy_label,
                        Some(raw_strategy),
                    );
                    overview_meta_chip(ui, tr(lang, "TCP 配置", "TCP profile"), tcp_profile, None);
                    if engine.ipv4_only_fallback {
                        overview_meta_warning(
                            ui,
                            tr(lang, "IPv4-only 回退已启用", "IPv4-only fallback active"),
                        );
                    }
                });
        }
    }

    fn overview_metrics_strip(&self, ui: &mut Ui<'_>, lang: Lang) {
        let stats = if self.connections_ui.stats.has_snapshot {
            Some(&self.connections_ui.stats.snapshot)
        } else {
            None
        };
        let blocked = self.blocked.as_ref().map(|b| b.entries.len());
        let visible = visible_adapters(&self.adapters, self.hide_virtual_adapters_enabled());
        let selected = visible.iter().filter(|adapter| adapter.selected).count();
        let stat_items = [
            (
                tr(lang, "今日累计", "Today"),
                stats
                    .map(|snapshot| {
                        format_connection_bytes(traffic_totals_total_bytes(&snapshot.today))
                    })
                    .unwrap_or_else(|| "—".into()),
            ),
            (
                tr(lang, "本次会话", "Session"),
                stats
                    .map(|snapshot| {
                        format_connection_bytes(traffic_totals_total_bytes(&snapshot.session))
                    })
                    .unwrap_or_else(|| "—".into()),
            ),
            (
                tr(lang, "活动连接", "Active connections"),
                stats
                    .map(|snapshot| snapshot.active_connections.max(0).to_string())
                    .unwrap_or_else(|| "—".into()),
            ),
            (
                tr(lang, "拦截域名", "Blocked domains"),
                blocked.map(|n| n.to_string()).unwrap_or_else(|| "—".into()),
            ),
            (
                tr(lang, "已选网卡", "Selected adapters"),
                format!("{selected}/{}", visible.len()),
            ),
        ];
        // Full-width quick metrics card: five compact items in one horizontal
        // row on a quiet flat inset track, separated by subtle vertical hairlines.
        let t = ui.theme();
        ui.container(
            Style::column()
                .w_fill()
                .p(0)
                .bg(metric_strip_bg(&t))
                .border(1, metric_strip_stroke(&t))
                .rounded(OVERVIEW_METRIC_RADIUS),
        )
        .children(|ui| {
            ui.row().w_fill().items_stretch().children(|ui| {
                for (index, (label, value)) in stat_items.into_iter().enumerate() {
                    if index > 0 {
                        stat_strip_divider(ui);
                    }
                    stat_tile(ui, label, value);
                }
            });
        });
    }

    fn overview_scheduling_surface(
        &mut self,
        ui: &mut Ui<'_>,
        lang: Lang,
        _mode: &str,
        strategy: &str,
    ) {
        let columns = overview_columns(ui.available_width());
        let wide = columns >= 2;
        let adapter_slider_width = overview_adapter_slider_width(columns);
        let t = ui.theme();
        let hide_virtual = self.hide_virtual_adapters_enabled();
        let hidden_count = hidden_adapter_count(&self.adapters, hide_virtual);
        let hidden_selected_count = hidden_selected_adapter_count(&self.adapters, hide_virtual);
        let visible_indices = visible_adapter_indices(&self.adapters, hide_virtual);
        let saving = self.scheduling.inflight.is_some();
        let animate = self.animations_enabled();
        let scheduling_error = self.scheduling.error.clone();
        let scheduling_applied = self.scheduling.applied;
        let strategy_override = self.scheduling.strategy.clone();
        let mut selected_strategy =
            overview_strategy_selection(strategy, strategy_override.as_deref()).to_string();
        let mut strategy_changed = false;
        let mut adapters_changed = false;
        let mut weight_committed = false;
        let mut retry_clicked = false;
        let mut weight_updates: Vec<(usize, i32)> = Vec::new();
        ui.container(
            Style::column()
                .w_fill()
                .p(OVERVIEW_SCHEDULING_PADDING)
                .gap(OVERVIEW_SCHEDULING_GAP)
                .bg(t.surface)
                .bg_gradient(surface_gradient(&t))
                .border(1, surface_stroke(&t))
                .rounded(OVERVIEW_SCHEDULING_RADIUS)
                .shadow(
                    OVERVIEW_SCHEDULING_SHADOW_BLUR,
                    OVERVIEW_SCHEDULING_SHADOW_OFFSET,
                    scheduling_shadow(&t),
                ),
        )
        .children(|ui| {
            let mut strategy_index = overview_strategy_index(&selected_strategy);
            let strategy_options: Vec<(usize, &str)> = STRATEGIES
                .iter()
                .enumerate()
                .map(|(index, (_, zh, en))| (index, tr(lang, zh, en)))
                .collect();
            // Header row: title on the left, policy selector and refresh on the right.
            ui.row()
                .w_fill()
                .gap(12)
                .items_center()
                .justify_between()
                .flex_wrap()
                .children(|ui| {
                    ui.row().items_center().gap(8).flex_wrap().children(|ui| {
                        ui.text(tr(lang, "调度与网卡", "Scheduling & adapters"))
                            .text_size(OVERVIEW_CARD_TITLE_SIZE)
                            .font_semibold()
                            .line_height(OVERVIEW_CARD_TITLE_LINE_HEIGHT)
                            .text_color(t.foreground)
                            .selectable();
                        info_tip(
                            ui,
                            tr(lang, "调度说明", "Scheduling details"),
                            tr(
                                lang,
                                "修改策略、网卡勾选或权重后立即保存并应用。",
                                "Changes to strategy, adapter selection or weights save and apply immediately.",
                            ),
                        );
                        if hidden_count > 0 {
                            let hint = match lang {
                                Lang::Zh if hidden_selected_count > 0 => format!(
                                    "已隐藏 {hidden_count} 张虚拟网卡 · {hidden_selected_count} 张已选"
                                ),
                                Lang::Zh => format!("已隐藏 {hidden_count} 张虚拟网卡"),
                                Lang::En if hidden_selected_count > 0 => format!(
                                    "{hidden_count} virtual hidden · {hidden_selected_count} selected"
                                ),
                                Lang::En => format!("{hidden_count} virtual hidden"),
                            };
                            let tooltip = match lang {
                                Lang::Zh if hidden_selected_count > 0 => format!(
                                    "已隐藏 {hidden_count} 张虚拟网卡，其中 {hidden_selected_count} 张已选中。可在设置中关闭“隐藏虚拟网卡”以显示。"
                                ),
                                Lang::Zh => format!(
                                    "已隐藏 {hidden_count} 张虚拟网卡。可在设置中关闭“隐藏虚拟网卡”以显示。"
                                ),
                                Lang::En if hidden_selected_count > 0 => format!(
                                    "{hidden_count} virtual adapter(s) hidden, including {hidden_selected_count} selected. Turn off “Hide virtual adapters” in Settings to show them."
                                ),
                                Lang::En => format!(
                                    "{hidden_count} virtual adapter(s) hidden. Turn off “Hide virtual adapters” in Settings to show them."
                                ),
                            };
                            ui.text(hint)
                                .text_size(OVERVIEW_ADAPTER_META_SIZE)
                                .text_color(t.muted_foreground)
                                .tooltip(tooltip);
                        }
                    });
                    // Take the remaining width so the control group stays right
                    // aligned both on the title line and on its own wrapped line.
                    ui.row().w_fill().justify_end().children(|ui| {
                        ui.with_theme(form_control_theme(&ui.theme()), |ui| {
                            ui.row().items_center().gap(8).flex_wrap().children(|ui| {
                                field_label(
                                    ui,
                                    tr(lang, "负载均衡策略", "Scheduling strategy"),
                                );
                                if ui
                                    .select(&mut strategy_index, &strategy_options)
                                    .w(OVERVIEW_STRATEGY_SELECT_WIDTH)
                                    .disabled(saving)
                                    .tooltip(tr(
                                        lang,
                                        "选择调度策略；加权策略按当前活跃网卡的权重分配流量。",
                                        "Choose the scheduling strategy; weighted distributes traffic by the weights of active adapters.",
                                    ))
                                    .changed()
                                {
                                    selected_strategy = STRATEGIES[strategy_index].0.to_string();
                                    strategy_changed = true;
                                }
                                if !saving
                                    && ui
                                        .button(tr(lang, "刷新网卡", "Refresh adapters"))
                                        .ghost()
                                        .icon(IconName::Refresh)
                                        .disabled(saving)
                                        .clicked()
                                {
                                    self.start_op(OpTag::AdapterRefresh);
                                }
                            });
                        });
                    });
                });
            ui.separator();
            let weighted = selected_strategy == "weighted";
            if self.adapters.is_empty() || visible_indices.is_empty() {
                if let Some(error) = self.adapters_err.clone() {
                    alert_error(ui, lang, "网卡列表读取失败", "Adapter list failed", &error);
                } else {
                    overview_adapter_empty(ui, lang, wide, hidden_count);
                }
            } else {
                ui.column()
                    .w_fill()
                    .gap(OVERVIEW_ADAPTER_ROW_GAP)
                    .min_h(if wide {
                        OVERVIEW_SCHEDULING_LIST_MIN_H
                    } else {
                        0.0
                    })
                    .children(|ui| {
                        for index in visible_indices.iter().copied() {
                            let Some(adapter) = self.adapters.get_mut(index) else {
                                continue;
                            };
                            let selected = adapter.selected;
                            let speed = overview_adapter_speed_display(self.engine.as_ref(), &adapter.name);
                            let row_bg = adapter_row_bg(&t, selected);
                            let row_border = adapter_row_border(&t, selected);
                            ui.container(
                                Style::row()
                                    .w_fill()
                                    .items_center()
                                    .gap(12)
                                    .px(OVERVIEW_ADAPTER_ROW_PADDING_X)
                                    .py(OVERVIEW_ADAPTER_ROW_PADDING_Y)
                                    .rounded(OVERVIEW_ADAPTER_ROW_RADIUS)
                                    .bg(row_bg)
                                    .border(1, row_border),
                            )
                            .children(|ui| {
                                let mut selected = adapter.selected;
                                if ui
                                    .checkbox(&mut selected, "")
                                    .disabled(saving)
                                    .changed()
                                {
                                    adapter.selected = selected;
                                    adapters_changed = true;
                                }
                                let ip_info = adapter_ip_display(lang, adapter);
                                let ip_tooltip = ip_info.clone();
                                let meta_line = if adapter.description.trim().is_empty() {
                                    format!(
                                        "{} · if {} · metric {}",
                                        adapter.kind, adapter.if_index, adapter.metric
                                    )
                                } else {
                                    format!(
                                        "{} · if {} · metric {} · {}",
                                        adapter.kind,
                                        adapter.if_index,
                                        adapter.metric,
                                        adapter.description
                                    )
                                };
                                ui.column().w_fill().gap(2).children(|ui| {
                                    ui.row().items_center().gap(8).flex_wrap().children(|ui| {
                                        ui.text(adapter.name.clone())
                                            .text_size(OVERVIEW_ADAPTER_NAME_SIZE)
                                            .font_medium()
                                            .line_height(OVERVIEW_ADAPTER_NAME_LINE_HEIGHT)
                                            .truncate()
                                            .selectable()
                                            .layout_priority(2.0);
                                        if adapter.is_virtual {
                                            tag(ui, tr(lang, "虚拟", "virtual"), Tone::Neutral);
                                        }
                                        if !adapter.operational {
                                            status_text(
                                                ui,
                                                Tone::Warning,
                                                tr(lang, "未连接", "down"),
                                            );
                                        }
                                    });
                                    ui.text(ip_info)
                                        .w_fill()
                                        .text_size(OVERVIEW_ADAPTER_META_SIZE)
                                        .mono()
                                        .text_color(t.muted_foreground)
                                        .line_height(OVERVIEW_ADAPTER_META_LINE_HEIGHT)
                                        .truncate()
                                        .tooltip(ip_tooltip)
                                        .selectable();
                                    ui.text(meta_line.clone())
                                        .w_fill()
                                        .text_size(OVERVIEW_ADAPTER_META_SIZE)
                                        .text_color(t.muted_foreground)
                                        .line_height(OVERVIEW_ADAPTER_META_LINE_HEIGHT)
                                        .truncate()
                                        .tooltip(meta_line)
                                        .selectable();
                                });
                                let (_, speed_response) = ui
                                    .container(
                                        Style::column()
                                            .w(OVERVIEW_ADAPTER_SPEED_WIDTH)
                                            .items_end()
                                            .gap(0),
                                    )
                                    .children_with_response(|ui| {
                                        let (down_color, up_color) =
                                            overview_speed_colors(&t, speed.available);
                                        ui.text(format!("↑ {}", speed.upload))
                                            .text_size(OVERVIEW_ADAPTER_SPEED_SIZE)
                                            .mono()
                                            .tabular_nums(true)
                                            .line_height(OVERVIEW_ADAPTER_SPEED_LINE_HEIGHT)
                                            .text_color(up_color);
                                        ui.text(format!("↓ {}", speed.download))
                                            .text_size(OVERVIEW_ADAPTER_SPEED_SIZE)
                                            .mono()
                                            .tabular_nums(true)
                                            .line_height(OVERVIEW_ADAPTER_SPEED_LINE_HEIGHT)
                                            .text_color(down_color);
                                    });
                                ui.tooltip(
                                    &speed_response,
                                    tr(
                                        lang,
                                        "当前网卡实时上行/下行速率，约每秒刷新",
                                        "Current adapter upload/download rate, refreshed about once per second",
                                    ),
                                );
                                let mut weight = adapter.weight.clamp(1, 100);
                                let slider_disabled = saving || !weighted || !adapter.selected;
                                let weight_active = weighted && selected;
                                ui.row().items_center().gap(8).children(|ui| {
                                    let slider_response = ui
                                        .slider(&mut weight, 1..=100)
                                        .w(adapter_slider_width)
                                        .disabled(slider_disabled)
                                        .tooltip(tr(
                                            lang,
                                            "权重 1–100，仅加权策略启用",
                                            "Weight 1–100, used by weighted strategy",
                                        ))
                                        .response();
                                    if !slider_disabled && slider_response.changed() {
                                        adapter.weight = weight;
                                    }
                                    if !slider_disabled
                                        && ((slider_response.changed()
                                            && !slider_response.pressed())
                                            || slider_response.released())
                                    {
                                        weight_committed = true;
                                        weight_updates.push((index, weight));
                                    }
                                    ui.column()
                                        .w(OVERVIEW_WEIGHT_VALUE_WIDTH)
                                        .items_end()
                                        .children(|ui| {
                                            ui.text(weight.to_string())
                                                .text_size(OVERVIEW_WEIGHT_VALUE_SIZE)
                                                .font_semibold()
                                                .tabular_nums(true)
                                                .text_color(if weight_active {
                                                    t.accent
                                                } else {
                                                    t.muted_foreground
                                                });
                                        });
                                });
                            });
                        }
                    });
                for (index, weight) in weight_updates {
                    if let Some(adapter) = self.adapters.get_mut(index) {
                        adapter.weight = weight;
                    }
                }
            }
            ui.separator();
            if let Some(error) = scheduling_error {
                let retry_label = tr(lang, "重试", "Retry");
                if alert_error_action(
                    ui,
                    lang,
                    "调度设置保存失败",
                    "Scheduling save failed",
                    &error,
                    retry_label,
                    saving,
                ) {
                    retry_clicked = true;
                }
            } else {
                ui.row()
                    .w_fill()
                    .items_center()
                    .gap(8)
                    .flex_wrap()
                    .children(|ui| {
                        if saving {
                            loading_spinner(ui, animate);
                            ui.text(tr(lang, "正在保存并应用…", "Saving and applying…"))
                                .text_sm()
                                .text_color(t.muted_foreground)
                                .selectable();
                        } else if scheduling_applied {
                            status_text(ui, Tone::Success, tr(lang, "已生效", "Applied"));
                        } else {
                            ui.text(tr(
                                lang,
                                "修改立即保存并生效",
                                "Changes save and apply immediately",
                            ))
                            .text_sm()
                            .text_color(t.muted_foreground)
                            .selectable();
                        }
                    });
            }
        });
        if retry_clicked {
            self.retry_scheduling_save();
        } else if strategy_changed || adapters_changed || weight_committed {
            self.clear_scheduling_feedback_for_edit();
            if strategy_changed {
                self.scheduling.strategy = Some(selected_strategy.clone());
            }
            self.request_scheduling_save();
        }
    }
}
