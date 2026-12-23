//! Reusable CPUI page/group/action components and feedback surfaces.

use cpui::{Color, IconName, Key, Place, Style, Theme, Tone, Ui};

use crate::appearance::{build_theme, AppearanceVisual};
use crate::dwm::WindowMaterial;
use crate::util::{tr, Lang, Page};

use super::layout::*;
use super::theme::*;
use super::tokens::*;

/// Main-title-only page header with right-aligned page actions.
pub(crate) fn page_header_with(
    ui: &mut Ui<'_>,
    lang: Lang,
    page: Page,
    actions: impl FnOnce(&mut Ui<'_>),
) {
    let t = ui.theme();
    ui.row()
        .w_fill()
        .items_end()
        .gap(16)
        .flex_wrap()
        .children(|ui| {
            ui.row().w_fill().items_center().children(|ui| {
                ui.text(page.label(lang))
                    .text_size(PAGE_HEADER_TITLE)
                    .font_semibold()
                    .line_height(34.0)
                    .text_color(t.foreground)
                    .selectable();
            });
            ui.row()
                .min_h(CONTROL_HEIGHT)
                .items_center()
                .gap(8)
                .flex_wrap()
                .children(actions);
        });
}

/// Quiet text badge: muted capsule with secondary text (never a coloured pill
/// alert). Used for status/type/egress tags in non-interactive summaries.
pub(crate) fn tag_selectable(ui: &mut Ui<'_>, label: &str, tone: Tone) {
    let t = ui.theme();
    let color = tone_color(&t, tone);
    ui.row()
        .items_center()
        .gap(4)
        .px(7)
        .py(2)
        .rounded_full()
        .bg(color.alpha(if t.is_dark() { 0.18 } else { 0.12 }))
        .children(|ui| {
            ui.text(label.to_string())
                .text_size(11.0)
                .font_medium()
                .text_color(color)
                .selectable();
        });
}

/// Quiet text badge: muted capsule with secondary text (never a coloured pill
/// alert). Used for status/type/egress tags in list rows.
pub(crate) fn tag(ui: &mut Ui<'_>, label: &str, tone: Tone) {
    let t = ui.theme();
    let color = tone_color(&t, tone);
    ui.row()
        .items_center()
        .gap(4)
        .px(7)
        .py(2)
        .rounded_full()
        .bg(color.alpha(if t.is_dark() { 0.18 } else { 0.12 }))
        .children(|ui| {
            ui.text(label.to_string())
                .text_size(11.0)
                .font_medium()
                .text_color(color);
        });
}

/// One-line excerpt for notices; full text belongs in a details popover.
pub(crate) fn excerpt(text: &str, max_chars: usize) -> String {
    let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.chars().count() <= max_chars {
        return normalized;
    }
    let mut out: String = normalized.chars().take(max_chars).collect();
    out.push('…');
    out
}

fn action_row_with<R>(ui: &mut Ui<'_>, end: bool, f: impl FnOnce(&mut Ui<'_>) -> R) -> R {
    let mut row = ui
        .row()
        .w_fill()
        .min_h(ACTION_HEIGHT)
        .items_center()
        .gap(ACTION_GAP)
        .flex_wrap();
    if end {
        row = row.justify_end();
    }
    row.children(f)
}

/// Horizontal compact action group: 32 px controls, 8 px gap, wrapping only
/// when narrow.
pub(crate) fn action_row<R>(ui: &mut Ui<'_>, f: impl FnOnce(&mut Ui<'_>) -> R) -> R {
    action_row_with(ui, false, f)
}

pub(crate) fn action_row_end<R>(ui: &mut Ui<'_>, f: impl FnOnce(&mut Ui<'_>) -> R) -> R {
    action_row_with(ui, true, f)
}

/// Wrapping form row whose fields keep compact fixed widths and let flexible
/// fields fill the line; wrapped fields stay left-aligned as whole columns.
pub(crate) fn form_row<R>(ui: &mut Ui<'_>, f: impl FnOnce(&mut Ui<'_>) -> R) -> R {
    let theme = form_control_theme(&ui.theme());
    ui.with_theme(theme, |ui| {
        ui.row()
            .w_fill()
            .gap(FORM_ROW_GAP)
            .items_end()
            .flex_wrap()
            .children(f)
    })
}

/// Compact horizontal action group that wraps as one unit only at the parent
/// row boundary, never splitting individual buttons across lines.
pub(crate) fn button_group<R>(ui: &mut Ui<'_>, f: impl FnOnce(&mut Ui<'_>) -> R) -> R {
    ui.row().items_center().gap(BUTTON_GROUP_GAP).children(f)
}

/// Split row with a flexible leading note and a trailing compact action group
/// held to the right edge; when it wraps, the group stays intact on its own
/// right-aligned line.
pub(crate) fn split_row<R>(ui: &mut Ui<'_>, f: impl FnOnce(&mut Ui<'_>) -> R) -> R {
    ui.row()
        .w_fill()
        .gap(FORM_ROW_GAP)
        .items_center()
        .justify_end()
        .flex_wrap()
        .children(f)
}

/// Accessible icon-only help button. The explanation lives in the tooltip and
/// assistive description instead of on the page.
pub(crate) fn info_tip(ui: &mut Ui<'_>, label: &str, detail: &str) {
    let _ = ui
        .button("")
        .icon(IconName::Info)
        .icon_only()
        .ghost()
        .tooltip(detail)
        .aria_label(label)
        .aria_description(detail);
}

/// Small spaced section title used above grouped inset surfaces.
pub(crate) fn section_header(ui: &mut Ui<'_>, title: &str) {
    let t = ui.theme();
    ui.text(title.to_string())
        .text_size(12.0)
        .font_semibold()
        .letter_spacing(0.3)
        .text_color(t.muted_foreground)
        .selectable();
}

/// Grouped inset radius derived from the user's control radius, restrained to
/// the Apple 12–16 px card range (~14.5 px for the default 10 px control radius).
pub(crate) fn group_radius(radius: f32) -> f32 {
    (radius * 1.45).clamp(12.0, 16.0)
}

/// Base grouped surface style shared by `group_surface_with`: one surface
/// layer per page region with a subtle theme-derived gradient, a quiet
/// hairline, a 12–16 px corner radius, 14 px padding and a single soft static
/// ambient shadow.
pub(crate) fn group_surface_style(theme: &Theme) -> Style {
    Style::column()
        .w_fill()
        .p(GROUP_PADDING)
        .gap(10)
        .bg(theme.surface)
        .bg_gradient(surface_gradient(theme))
        .border(1, surface_stroke(theme))
        .rounded(group_radius(theme.radius))
        .shadow(
            SURFACE_SHADOW_BLUR,
            SURFACE_SHADOW_OFFSET,
            surface_shadow(theme),
        )
}

/// Apple-style grouped inset surface. One surface layer per page region with
/// a subtle gradient, quiet hairline, 12–16 px corner radius, 14 px padding
/// and one restrained static shadow.
pub(crate) fn group_surface<R>(ui: &mut Ui<'_>, f: impl FnOnce(&mut Ui<'_>) -> R) -> R {
    group_surface_with(ui, |style| style, f)
}

/// Grouped surface variant with extra width/layout constraints for split
/// columns. The configured width overrides the default fill sizing.
pub(crate) fn group_surface_with<R>(
    ui: &mut Ui<'_>,
    configure: impl FnOnce(Style) -> Style,
    f: impl FnOnce(&mut Ui<'_>) -> R,
) -> R {
    let style = group_surface_style(&ui.theme());
    ui.container(configure(style)).children(f)
}

/// Fraction of the surface alpha kept by the translucent sidebar and unified
/// title bar.
pub(crate) const CHROME_SURFACE_FACTOR: f32 = 0.78;

/// Scoped theme for the translucent sidebar and unified title bar. The
/// sidebar item style paints its hover/selected row with `muted`, so `muted`
/// becomes an opaque accent-tinted capsule fill, `row_height` becomes the
/// taller sidebar item height and `radius_sm` becomes half the row height.
/// Both light/dark variants remain readable over wallpapers and DWM backdrops.
pub(crate) fn sidebar_theme(theme: &Theme) -> Theme {
    let dark = theme.is_dark();
    let opaque_surface = if dark {
        Color::hex(0x2C2C2E)
    } else {
        Color::hex(0xFFFFFF)
    };
    let mut chrome = *theme;
    chrome.surface = theme
        .surface
        .alpha((theme.surface.a * CHROME_SURFACE_FACTOR).clamp(0.55, 0.86));
    chrome.muted = opaque_surface.mix(theme.accent, if dark { 0.30 } else { 0.16 });
    chrome.row_height = SIDEBAR_ITEM_HEIGHT;
    chrome.radius_sm = (SIDEBAR_ITEM_HEIGHT * 0.5).round();
    chrome
}

/// Small semantic dot used instead of a pill for in-row status.
pub(crate) fn status_dot(ui: &mut Ui<'_>, tone: Tone) {
    let color = tone_color(&ui.theme(), tone);
    ui.column().w(7).h(7).rounded_full().bg(color);
}

/// Inline dot + short status text (plain text, no pill background).
pub(crate) fn status_text(ui: &mut Ui<'_>, tone: Tone, text: &str) {
    let t = ui.theme();
    ui.row().items_center().gap(5).children(|ui| {
        status_dot(ui, tone);
        ui.text(text.to_string())
            .text_sm()
            .text_color(t.muted_foreground)
            .selectable();
    });
}

/// Inline dot + short status text carrying the raw backend value in a tooltip
/// when the visible label is localized.
pub(crate) fn status_text_tip(ui: &mut Ui<'_>, tone: Tone, text: &str, raw: &str) {
    let t = ui.theme();
    ui.row().items_center().gap(5).children(|ui| {
        status_dot(ui, tone);
        ui.text(text.to_string())
            .text_sm()
            .text_color(t.muted_foreground)
            .tooltip(raw.to_string())
            .selectable();
    });
}

/// Plain secondary meta pair (`Label  Value`) for one-line metadata rows.
pub(crate) fn meta_pair(ui: &mut Ui<'_>, label: &str, value: &str) {
    let t = ui.theme();
    ui.row().items_center().gap(4).children(|ui| {
        ui.text(label.to_string()).text_sm().muted().selectable();
        ui.text(value.to_string())
            .text_sm()
            .font_medium()
            .tabular_nums(true)
            .text_color(t.muted_foreground)
            .selectable();
    });
}

/// Splits an Overview metric value into its emphasized number and a quieter
/// unit or denominator suffix. Em-dashes and plain numbers stay whole.
pub(crate) fn split_stat_value(value: &str) -> (&str, Option<String>) {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed == "—" {
        return (value, None);
    }
    if let Some((number, denominator)) = trimmed.split_once('/') {
        if !number.is_empty() && !denominator.is_empty() {
            return (number, Some(format!("/{denominator}")));
        }
    }
    if let Some((number, unit)) = trimmed.rsplit_once(' ') {
        if !number.is_empty() && unit.ends_with('B') {
            return (number, Some(unit.to_string()));
        }
    }
    (value, None)
}

/// Flat compact metric inside an Overview grouped strip: left-aligned label
/// above a 30 px semibold tabular value with a quieter unit/denominator
/// suffix. Fills an equal share of its row and never nests another card.
pub(crate) fn stat_tile(ui: &mut Ui<'_>, label: &str, value: String) {
    let t = ui.theme();
    let (number, suffix) = split_stat_value(&value);
    ui.column()
        .w_fill()
        .items_start()
        .px(OVERVIEW_METRIC_PADDING_X)
        .py(OVERVIEW_METRIC_PADDING_Y)
        .gap(4)
        .children(|ui| {
            ui.text(label.to_string())
                .text_size(OVERVIEW_METRIC_LABEL_SIZE)
                .font_medium()
                .text_color(t.muted_foreground)
                .line_height(OVERVIEW_METRIC_LABEL_LINE_HEIGHT)
                .truncate()
                .selectable();
            ui.row().w_fill().items_baseline().gap(3).children(|ui| {
                ui.text(number.to_string())
                    .text_size(OVERVIEW_METRIC_VALUE_SIZE)
                    .font_semibold()
                    .tabular_nums(true)
                    .text_color(t.foreground)
                    .line_height(OVERVIEW_METRIC_VALUE_LINE_HEIGHT)
                    .truncate()
                    .selectable();
                if let Some(suffix) = suffix {
                    ui.text(suffix)
                        .text_size(OVERVIEW_METRIC_SUFFIX_SIZE)
                        .font_medium()
                        .text_color(t.muted_foreground)
                        .line_height(OVERVIEW_METRIC_VALUE_LINE_HEIGHT);
                }
            });
        });
}

/// Subtle vertical hairline between adjacent compact metrics in a horizontal
/// Overview strip.
pub(crate) fn stat_strip_divider(ui: &mut Ui<'_>) {
    let color = metric_divider(&ui.theme());
    ui.column()
        .w(1)
        .h(OVERVIEW_METRIC_DIVIDER_H)
        .rounded_full()
        .bg(color)
        .self_center();
}

/// Unified paginated footer: optional range summary on the left and a compact
/// `siblings(2).simple()` pager pinned to the right edge with a single
/// localized format shared by every paginated list.
pub(crate) fn pager_row(
    ui: &mut Ui<'_>,
    lang: Lang,
    page: &mut usize,
    pages: usize,
    info: Option<(usize, usize, usize)>,
) {
    let current_page = (*page).saturating_add(1);
    let total_pages = pages.max(1);
    ui.row()
        .w_fill()
        .items_center()
        .gap(8)
        .flex_wrap()
        .pt(6)
        .children(|ui| {
            if let Some((start, end, total)) = info {
                let label = match lang {
                    Lang::Zh => format!(
                        "显示 {start}–{end} / {total} 条 · 第 {current_page} / {total_pages} 页"
                    ),
                    Lang::En => {
                        format!("{start}–{end} of {total} · Page {current_page} of {total_pages}")
                    }
                };
                ui.text(label)
                    .text_sm()
                    .tabular_nums(true)
                    .muted()
                    .selectable();
            }
            ui.spacer();
            if pages > 1 {
                ui.pagination(page, pages).siblings(2).simple();
            }
        });
}

/// Flat semantic metric cell: optional leading icon plus a medium label above a
/// semibold tabular value, with one color across icon, label and value. Used by
/// live speed strips and traffic totals; callers own the surrounding row.
pub(crate) struct MetricCell<'a> {
    pub icon: Option<(IconName, f32)>,
    pub icon_gap: f32,
    pub label: &'a str,
    pub value: &'a str,
    pub value_size: f32,
    pub color: Color,
}

pub(crate) fn metric_cell(ui: &mut Ui<'_>, cell: MetricCell<'_>) {
    let MetricCell {
        icon,
        icon_gap,
        label,
        value,
        value_size,
        color,
    } = cell;
    ui.column().gap(2).children(|ui| {
        ui.row().items_center().gap(icon_gap).children(|ui| {
            if let Some((icon, size)) = icon {
                ui.icon(icon).size(size).text_color(color);
            }
            ui.text(label.to_string())
                .text_sm()
                .font_medium()
                .text_color(color)
                .selectable();
        });
        ui.text(value.to_string())
            .text_size(value_size)
            .font_semibold()
            .tabular_nums(true)
            .text_color(color)
            .selectable();
    });
}

/// Flat in-group notice row: semantic icon, thin left accent, light tint and
/// secondary text; no rounded coloured alert card.
pub(crate) fn notice(ui: &mut Ui<'_>, tone: Tone, title: Option<&str>, message: &str) {
    let t = ui.theme();
    let color = tone_color(&t, tone);
    let tint = color.alpha(if t.is_dark() { 0.12 } else { 0.075 });
    ui.row()
        .w_fill()
        .items_start()
        .gap(8)
        .p(8)
        .rounded(NOTICE_RADIUS)
        .bg(tint)
        .children(|ui| {
            ui.column().w(2).h(18).rounded_full().bg(color.alpha(0.9));
            ui.icon(tone_icon(tone)).size(15).text_color(color);
            ui.column().w_fill().gap(1).children(|ui| {
                if let Some(title) = title {
                    ui.text(title.to_string())
                        .text_sm()
                        .font_semibold()
                        .text_color(t.foreground)
                        .selectable();
                }
                ui.text(message.to_string())
                    .text_sm()
                    .text_color(if title.is_some() {
                        t.muted_foreground
                    } else {
                        t.foreground
                    })
                    .selectable();
            });
        });
}

/// Flat notice row with a short summary and a Details popover holding the full
/// long text, keeping raw errors/logs off the page surface. An optional
/// trailing text action reuses the same row for recoverable failures.
fn notice_with_detail_action(
    ui: &mut Ui<'_>,
    lang: Lang,
    tone: Tone,
    title: Option<&str>,
    summary: &str,
    detail: &str,
    action: Option<(&str, bool)>,
) -> bool {
    let t = ui.theme();
    let color = tone_color(&t, tone);
    let tint = color.alpha(if t.is_dark() { 0.12 } else { 0.075 });
    let details_label = tr(lang, "详情", "Details");
    let details_tip = tr(lang, "查看完整详情", "View full details");
    let mut action_clicked = false;
    ui.row()
        .w_fill()
        .items_start()
        .gap(8)
        .p(8)
        .rounded(NOTICE_RADIUS)
        .bg(tint)
        .children(|ui| {
            ui.column().w(2).h(18).rounded_full().bg(color.alpha(0.9));
            ui.icon(tone_icon(tone)).size(15).text_color(color);
            ui.column().w_fill().gap(1).children(|ui| {
                if let Some(title) = title {
                    ui.text(title.to_string())
                        .text_sm()
                        .font_semibold()
                        .text_color(t.foreground)
                        .selectable();
                }
                ui.text(summary.to_string())
                    .text_sm()
                    .text_color(if title.is_some() {
                        t.muted_foreground
                    } else {
                        t.foreground
                    })
                    .selectable();
            });
            let trigger = ui
                .button(details_label)
                .ghost()
                .tooltip(details_tip)
                .aria_label(details_tip)
                .response();
            ui.popover(&trigger).w(DETAIL_POPOVER_WIDTH).children(|ui| {
                ui.text(details_tip).text_sm().font_semibold().selectable();
                ui.text(detail.to_string()).text_sm().selectable();
            });
            if let Some((label, busy)) = action {
                action_clicked = ui
                    .button(label)
                    .ghost()
                    .tooltip(label)
                    .aria_label(label)
                    .loading(busy)
                    .disabled(busy)
                    .clicked();
            }
        });
    action_clicked
}

pub(crate) fn notice_with_detail(
    ui: &mut Ui<'_>,
    lang: Lang,
    tone: Tone,
    title: Option<&str>,
    summary: &str,
    detail: &str,
) {
    let _ = notice_with_detail_action(ui, lang, tone, title, summary, detail, None);
}

/// Uses a plain flat notice for short text and adds a Details popover only when
/// the backend text is long.
pub(crate) fn notice_auto(
    ui: &mut Ui<'_>,
    lang: Lang,
    tone: Tone,
    title: Option<&str>,
    detail: &str,
) {
    if detail.chars().count() <= SUMMARY_MAX_CHARS {
        notice(ui, tone, title, detail);
    } else {
        let summary = excerpt(detail, SUMMARY_MAX_CHARS);
        notice_with_detail(ui, lang, tone, title, &summary, detail);
    }
}

fn alert_error_inner(
    ui: &mut Ui<'_>,
    lang: Lang,
    title_zh: &'static str,
    title_en: &'static str,
    error: &str,
    action: Option<(&str, bool)>,
) -> bool {
    let title = tr(lang, title_zh, title_en);
    let summary = tr(lang, "展开详情查看原因。", "Open Details for the cause.");
    notice_with_detail_action(ui, lang, Tone::Danger, Some(title), summary, error, action)
}

pub(crate) fn alert_error(
    ui: &mut Ui<'_>,
    lang: Lang,
    title_zh: &'static str,
    title_en: &'static str,
    error: &str,
) {
    let _ = alert_error_inner(ui, lang, title_zh, title_en, error, None);
}

/// Danger alert with a trailing text action (for example Retry); returns
/// whether that action was clicked. The button is disabled while `action_busy`.
pub(crate) fn alert_error_action(
    ui: &mut Ui<'_>,
    lang: Lang,
    title_zh: &'static str,
    title_en: &'static str,
    error: &str,
    action_label: &str,
    action_busy: bool,
) -> bool {
    alert_error_inner(
        ui,
        lang,
        title_zh,
        title_en,
        error,
        Some((action_label, action_busy)),
    )
}

pub(crate) fn loading_spinner(ui: &mut Ui<'_>, animate: bool) {
    if animate {
        ui.spinner();
    } else {
        let color = ui.theme().muted_foreground;
        static_loading_spinner(ui, color);
    }
}

/// Static progress indicator matching the spinner's size and spokes. It draws
/// without requesting a repaint, so background windows stay idle, while still
/// exposing a ProgressIndicator role for assistive technology.
pub(crate) fn static_loading_spinner(ui: &mut Ui<'_>, color: Color) {
    let size = ui.theme().font_size + 2.0;
    ui.canvas(size, size)
        .pointer_events_none()
        .aria_role(cpui::accesskit::Role::ProgressIndicator)
        .paint(|p| {
            let center = size / 2.0;
            for index in 0..8 {
                let angle = index as f32 / 8.0 * std::f32::consts::TAU;
                let (sin, cos) = angle.sin_cos();
                let at = |radius: f32| (center + radius * cos, center + radius * sin);
                let alpha = 1.0 - index as f32 / 8.0 * 0.85;
                p.line(
                    at(size * 0.22),
                    at(size * 0.45),
                    size * 0.1,
                    color.alpha(alpha),
                );
            }
        });
}

pub(crate) fn loading_row(ui: &mut Ui<'_>, lang: Lang, animate: bool) {
    ui.row().w_fill().gap(8).items_center().p(4).children(|ui| {
        loading_spinner(ui, animate);
        ui.text(tr(lang, "正在加载…", "Loading…"))
            .text_sm()
            .muted()
            .selectable();
    });
}

pub(crate) fn field_label(ui: &mut Ui<'_>, text: &str) {
    ui.text(text.to_string())
        .text_sm()
        .muted()
        .font_medium()
        .line_height(16.0)
        .selectable();
}

/// Quiet label/value cell for read-only summaries (DNS overview, match test
/// results). Long values truncate with the full detail behind a tooltip.
pub(crate) fn summary_cell(ui: &mut Ui<'_>, label: &str, value: &str, detail: &str) {
    ui.column().gap(2).w_fill().children(|ui| {
        ui.text(label.to_string()).text_sm().muted().selectable();
        ui.text(value.to_string())
            .font_medium()
            .truncate()
            .tooltip(detail.to_string())
            .selectable();
    });
}

/// Plain empty state without CPUI's rounded 40×40 icon tile: a quiet inline
/// icon above the title. Any extra explanation stays behind the title tooltip
/// so pages keep only their main title and functional data/controls visible.
pub(crate) fn empty_state(ui: &mut Ui<'_>, icon: IconName, title: &str, description: &str) {
    let t = ui.theme();
    ui.column()
        .w_fill()
        .items_center()
        .justify_center()
        .gap(4)
        .p(20)
        .children(|ui| {
            ui.icon(icon)
                .size(24)
                .text_color(t.muted_foreground.alpha(0.8));
            ui.text(title.to_string())
                .text_size(14.0)
                .font_semibold()
                .text_color(t.foreground)
                .tooltip(description.to_string())
                .selectable();
        });
}

/// Centered wide modal panel shared by data-heavy dialogs. CPUI 0.4.0's
/// built-in `Dialog` has a fixed 512 px width and no sizing hook, so this
/// reuses CPUI's public overlay/scroll primitives with the same scrim, surface,
/// border, radius and modal shadow, capped to the window minus safe margins.
/// Returns the body result and whether the dialog chrome was dismissed by the
/// header close button, Escape or a scrim click.
///
/// CPUI 0.4.0 keeps modal focus trapping and the `Role::Dialog` accessibility
/// node on its private `modal` path, so this public-primitive fallback does not
/// reproduce native focus containment or the dialog role.
pub(crate) fn wide_dialog<R>(
    ui: &mut Ui<'_>,
    key: &'static str,
    title: &str,
    close_label: &str,
    body: impl FnOnce(&mut Ui<'_>) -> R,
) -> (R, bool) {
    let t = dialog_theme(&ui.theme());
    let (window_width, window_height) = ui.window_size();
    let width = wide_dialog_width(window_width);
    let max_height = wide_dialog_max_height(window_height);
    let shadow = t.shadow.alpha((t.shadow.a * 2.5).min(1.0));
    ui.key(key, |ui| {
        let mut dismissed = ui.take_key(Key::Escape);
        let (_, scrim) = ui
            .overlay(Place::Fill)
            .bg(t.scrim)
            .children_with_response(|_| {});
        if scrim.clicked() {
            dismissed = true;
        }
        let result = ui
            .overlay(Place::Center)
            .w(width)
            .bg(t.surface)
            .border(1, t.border)
            .rounded(t.radius_lg)
            .shadow(40, 16, shadow)
            .children(|ui| {
                ui.with_theme(t, |ui| {
                    ui.scroll()
                        .w_fill()
                        .max_h((max_height - 2.0).max(0.0))
                        .p(WIDE_DIALOG_PADDING)
                        .gap(WIDE_DIALOG_GAP)
                        .children(|ui| {
                            ui.row().w_fill().items_center().gap(8).children(|ui| {
                                ui.text(title.to_string())
                                    .text_size((t.font_size + t.font_size_heading) / 2.0)
                                    .font_semibold()
                                    .w_fill()
                                    .truncate()
                                    .selectable();
                                let close = ui
                                    .button("")
                                    .icon(IconName::Close)
                                    .icon_only()
                                    .ghost()
                                    .aria_label(close_label)
                                    .tooltip(close_label)
                                    .clicked();
                                if close {
                                    dismissed = true;
                                }
                            });
                            body(ui)
                        })
                })
            });
        (result, dismissed)
    })
}

fn swatch(ui: &mut Ui<'_>, label: &str, color: Color, selected: bool) {
    let t = ui.theme();
    ui.column().items_center().gap(4).children(|ui| {
        ui.row()
            .w(34)
            .h(34)
            .items_center()
            .justify_center()
            .rounded_full()
            .border(
                if selected { 2.0 } else { 1.0 },
                if selected {
                    t.foreground
                } else {
                    t.border_strong.alpha(0.5)
                },
            )
            .children(|ui| {
                ui.column()
                    .w(if selected { 24 } else { 26 })
                    .h(if selected { 24 } else { 26 })
                    .rounded_full()
                    .bg(color)
                    .border(1, t.border_strong.alpha(0.6));
            });
        ui.text(label.to_string())
            .text_size(11.0)
            .text_color(t.muted_foreground)
            .selectable();
    });
}

/// Approximate appearance preview driven by the unsaved draft settings.
/// Native DWM compositing and wallpaper blur are not reproduced. The preview
/// is a single-layer strip of control, status and swatch samples directly on
/// the group surface; there is no nested mock card, and the long note lives
/// behind the info tooltip.
pub(crate) fn appearance_preview_card(
    ui: &mut Ui<'_>,
    lang: Lang,
    visual: &AppearanceVisual,
    dark: bool,
) {
    let t = build_theme(visual, dark, WindowMaterial::Opaque, false);
    let preview_note = tr(
        lang,
        "近似预览：展示强调色、语义色、圆角与控件状态；DWM 材质合成与壁纸模糊仍以实际窗口为准。",
        "Approximate preview of accent, semantic tones, radii and control states; native DWM compositing and wallpaper blur still follow the real window.",
    );
    let primary_label = tr(lang, "主操作", "Primary");
    let secondary_label = tr(lang, "次操作", "Secondary");
    let preview_label = tr(lang, "外观预览", "Appearance preview");
    group_surface(ui, |ui| {
        ui.row()
            .w_fill()
            .items_center()
            .gap(8)
            .flex_wrap()
            .children(|ui| {
                ui.text(preview_label)
                    .text_size(15.0)
                    .font_semibold()
                    .text_color(t.foreground)
                    .selectable();
                ui.text(format!(
                    "{} · {}",
                    if dark {
                        tr(lang, "深色", "Dark")
                    } else {
                        tr(lang, "浅色", "Light")
                    },
                    visual.material.as_str()
                ))
                .text_sm()
                .mono()
                .muted()
                .selectable();
                info_tip(ui, preview_label, preview_note);
            });
        // Single-layer strip: control samples sit directly on the group surface.
        ui.row()
            .w_fill()
            .gap(10)
            .items_center()
            .flex_wrap()
            .children(|ui| {
                ui.row()
                    .px(11)
                    .py(5)
                    .rounded_md()
                    .bg(t.accent)
                    .children(|ui| {
                        ui.text(primary_label)
                            .text_size(12.0)
                            .font_medium()
                            .text_color(t.accent_foreground)
                            .selectable();
                    });
                ui.row()
                    .px(11)
                    .py(5)
                    .rounded_md()
                    .bg(t.secondary)
                    .children(|ui| {
                        ui.text(secondary_label)
                            .text_size(12.0)
                            .text_color(t.secondary_foreground)
                            .selectable();
                    });
                status_text(ui, Tone::Success, tr(lang, "运行中", "Running"));
                status_text(ui, Tone::Warning, tr(lang, "注意", "Warning"));
                status_text(ui, Tone::Danger, tr(lang, "错误", "Error"));
            });
        ui.row()
            .w_fill()
            .gap(14)
            .items_center()
            .flex_wrap()
            .children(|ui| {
                swatch(ui, tr(lang, "强调色", "Accent"), t.accent, true);
                swatch(ui, tr(lang, "成功", "Success"), t.success, false);
                swatch(ui, tr(lang, "警告", "Warning"), t.warning, false);
                swatch(ui, tr(lang, "危险", "Danger"), t.danger, false);
                swatch(ui, tr(lang, "表面", "Surface"), t.surface, false);
                swatch(ui, tr(lang, "边框", "Border"), t.border_strong, false);
            });
    });
}
