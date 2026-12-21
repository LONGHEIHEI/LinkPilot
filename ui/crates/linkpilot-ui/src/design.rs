//! Apple/macOS HIG design tokens and reusable CPUI components.
//!
//! All shell chrome and page surfaces derive their colors, radii, type and
//! spacing from the active CPUI `Theme`. Grouped surfaces stay single-layered
//! with a quiet hairline, a subtle theme-derived vertical gradient, one soft
//! static ambient shadow and a 12–16 px card radius. In-group feedback is a
//! flat notice row, empty states use a plain icon, and toolbar danger/disabled
//! actions stay restrained until the final confirmation dialog.

use cpui::{Color, Gradient, IconName, Style, Theme, Tone, Ui};

use crate::appearance::{build_theme, AppearanceVisual};
use crate::dwm::WindowMaterial;
use crate::util::{tr, Lang, Page};

/// Shell layout tokens (logical pixels).
pub(crate) const TITLE_BAR_HEIGHT: f32 = 38.0;
pub(crate) const TITLE_BAR_BUTTON: f32 = 30.0;
pub(crate) const SIDEBAR_WIDTH: f32 = 214.0;
pub(crate) const SIDEBAR_COMPACT_WIDTH: f32 = 58.0;
pub(crate) const SIDEBAR_PADDING: f32 = 8.0;
pub(crate) const CONTENT_PADDING: f32 = 22.0;
pub(crate) const CONTENT_GAP: f32 = 14.0;
pub(crate) const PAGE_HEADER_TITLE: f32 = 28.0;
pub(crate) const PAGE_HEADER_SUBTITLE: f32 = 13.0;
pub(crate) const STAT_TILE_MIN_WIDTH: f32 = 156.0;
pub(crate) const STAT_VALUE_SIZE: f32 = 24.0;
pub(crate) const KV_LABEL_WIDTH: f32 = 190.0;
pub(crate) const KV_COMPACT_LABEL_WIDTH: f32 = 96.0;
pub(crate) const OVERVIEW_TWO_COLUMN_MIN_WIDTH: f32 = 900.0;
pub(crate) const OVERVIEW_COLUMN_GAP: f32 = 12.0;
pub(crate) const OVERVIEW_SLIDER_TWO_COL_WIDTH: f32 = 112.0;
pub(crate) const OVERVIEW_SLIDER_SINGLE_COL_WIDTH: f32 = 180.0;
pub(crate) const OVERVIEW_HERO_PADDING: f32 = 16.0;
pub(crate) const OVERVIEW_HERO_GAP: f32 = 12.0;
pub(crate) const OVERVIEW_SPEED_VALUE_SIZE: f32 = 30.0;
pub(crate) const OVERVIEW_STATS_FIVE_COLUMN_MIN_WIDTH: f32 = 760.0;
pub(crate) const OVERVIEW_STATS_THREE_COLUMN_MIN_WIDTH: f32 = 480.0;
pub(crate) const OVERVIEW_SIDE_COLUMNS: u32 = 2;
pub(crate) const NOTICE_RADIUS: f32 = 6.0;
pub(crate) const GROUP_PADDING: f32 = 14.0;
pub(crate) const CONTROL_HEIGHT: f32 = 30.0;
pub(crate) const ACTION_GAP: f32 = 8.0;
pub(crate) const ACTION_HEIGHT: f32 = 32.0;
pub(crate) const FORM_ROW_GAP: f32 = 10.0;
pub(crate) const BUTTON_GROUP_GAP: f32 = 8.0;
pub(crate) const ABOUT_QR_SIZE: f32 = 104.0;
pub(crate) const ABOUT_QR_GAP: f32 = 12.0;
pub(crate) const HEALTH_TUN_THREE_COLUMN_MIN_WIDTH: f32 = 900.0;
pub(crate) const APPEARANCE_MATERIAL_WIDE_MIN_WIDTH: f32 = 900.0;
pub(crate) const SETTINGS_SWITCH_THREE_COLUMN_MIN_WIDTH: f32 = 960.0;
pub(crate) const DETAIL_POPOVER_WIDTH: f32 = 440.0;
pub(crate) const SUMMARY_MAX_CHARS: usize = 96;

/// High-contrast QR modules stay fixed so codes scan reliably on every theme.
pub(crate) const QR_LIGHT: u32 = 0xffffff;
pub(crate) const QR_DARK: u32 = 0x09090b;
pub(crate) const QR_RADIUS: f32 = 12.0;

/// Baseline Apple grouped theme used before appearance settings arrive.
/// Matches the default appearance preset so startup does not flash a
/// different palette.
pub(crate) fn base_theme(dark: bool) -> Theme {
    let accent = Color::hex(crate::appearance::resolve_accent_rgb("linkpilot", ""));
    let base = if dark { Theme::dark() } else { Theme::light() };
    crate::appearance::apple_palette(base, accent)
        .with_radius(10.0)
        .with_font_size(14.0)
}

/// Semantic color from the active theme.
pub(crate) fn tone_color(theme: &Theme, tone: Tone) -> Color {
    match tone {
        Tone::Neutral => theme.muted_foreground,
        Tone::Accent => theme.accent,
        Tone::Success => theme.success,
        Tone::Warning => theme.warning,
        Tone::Danger => theme.danger,
    }
}

fn tone_icon(tone: Tone) -> IconName {
    match tone {
        Tone::Neutral | Tone::Accent => IconName::Info,
        Tone::Success => IconName::Success,
        Tone::Warning => IconName::Warning,
        Tone::Danger => IconName::Error,
    }
}

/// Very subtle stroke used for shell hairline separators.
pub(crate) fn chrome_hairline(theme: &Theme) -> Color {
    theme.border.alpha(0.55)
}

/// Grouped surface stroke: a quiet hairline in both modes so cards stay legible
/// over grouped backgrounds, wallpapers and translucent backdrops.
pub(crate) fn surface_stroke(theme: &Theme) -> Color {
    theme
        .border
        .alpha(if theme.is_dark() { 0.50 } else { 0.62 })
}

/// Ambient shadow for grouped surfaces: single soft static shadow derived
/// from the theme shadow token, restrained in both modes.
pub(crate) const SURFACE_SHADOW_BLUR: f32 = 14.0;
pub(crate) const SURFACE_SHADOW_OFFSET: f32 = 2.0;
pub(crate) fn surface_shadow(theme: &Theme) -> Color {
    theme
        .shadow
        .alpha(if theme.is_dark() { 0.22 } else { 0.06 })
}

fn surface_tint(theme: &Theme, tint: Color, amount: f32) -> Color {
    theme.surface.mix(tint, amount).alpha(theme.surface.a)
}

/// Vertical gradient stops for grouped surfaces derived from the active
/// theme: light cards are nearly white at the top with a whisper of grouped
/// background tint toward the bottom; dark cards lift slightly at the top and
/// settle darker toward the bottom. Alpha follows the active surface so
/// translucent blur cards stay translucent.
pub(crate) fn surface_gradient_stops(theme: &Theme) -> (Color, Color) {
    if theme.is_dark() {
        (
            surface_tint(theme, Color::hex(0xFFFFFF), 0.03),
            surface_tint(theme, theme.background, 0.30),
        )
    } else {
        (
            surface_tint(theme, Color::hex(0xFFFFFF), 0.35),
            surface_tint(theme, theme.background, 0.35),
        )
    }
}

/// Subtle top-to-bottom gradient painted over the grouped surface.
pub(crate) fn surface_gradient(theme: &Theme) -> Gradient {
    let (top, bottom) = surface_gradient_stops(theme);
    Gradient::linear(180.0, top, bottom)
}

/// Scoped theme for toolbar/in-group destructive actions. Danger stays
/// restrained (light red tint + readable red text); the final confirmation
/// dialog keeps the default solid danger theme.
pub(crate) fn danger_button_theme(theme: &Theme) -> Theme {
    let dark = theme.is_dark();
    let base = if dark {
        Color::hex(0x2C2C2E)
    } else {
        Color::hex(0xFFFFFF)
    };
    let mut scoped = *theme;
    scoped.danger = base.mix(theme.danger, if dark { 0.17 } else { 0.09 });
    scoped.danger_hover = base.mix(theme.danger, if dark { 0.25 } else { 0.15 });
    scoped.danger_active = base.mix(theme.danger, if dark { 0.33 } else { 0.21 });
    scoped.danger_foreground = if dark {
        Color::hex(0xFF7A70)
    } else {
        Color::hex(0xA50E16)
    };
    scoped
}

/// Scoped theme for disabled action buttons: uniform neutral semi-transparent
/// fill with secondary text instead of a faded accent/red button.
pub(crate) fn disabled_button_theme(theme: &Theme) -> Theme {
    let mut scoped = *theme;
    let neutral_fill = theme
        .muted
        .mix(
            theme.muted_foreground,
            if theme.is_dark() { 0.10 } else { 0.05 },
        )
        .alpha(if theme.is_dark() { 0.82 } else { 0.72 });
    scoped.accent = neutral_fill;
    scoped.accent_hover = neutral_fill;
    scoped.accent_active = neutral_fill;
    scoped.accent_foreground = theme.muted_foreground;
    scoped.danger = neutral_fill;
    scoped.danger_hover = neutral_fill;
    scoped.danger_active = neutral_fill;
    scoped.danger_foreground = theme.muted_foreground;
    scoped.secondary = neutral_fill;
    scoped.secondary_foreground = theme.muted_foreground;
    // Ghost/outline variants paint with `foreground`; mute them as well so a
    // disabled Discard/Retry never reads as an active action.
    scoped.foreground = theme.muted_foreground;
    scoped.disabled_opacity = 1.0;
    scoped
}

/// Navigation group label used as a restrained eyebrow above page titles and
/// in the sidebar.
pub(crate) fn page_group(page: Page, lang: Lang) -> &'static str {
    match page {
        Page::Overview | Page::Connections | Page::Blocked | Page::Routing | Page::RuleSets => {
            tr(lang, "工作台", "Workspace")
        }
        Page::Dns | Page::Diagnostics | Page::Health | Page::Mtu | Page::Mcp => {
            tr(lang, "网络与工具", "Network & Tools")
        }
        Page::Settings | Page::Appearance | Page::About => tr(lang, "应用", "Application"),
    }
}

/// Equal column count for the Overview panel grid at an available page content
/// width: two 50/50 columns when wide, one ordered stack when narrow.
pub(crate) fn overview_columns(available_width: f32) -> u32 {
    if available_width >= OVERVIEW_TWO_COLUMN_MIN_WIDTH {
        2
    } else {
        1
    }
}

/// Page content width inside the shell for a logical window width, mirroring
/// the sidebar, divider and scroll padding used by the root layout.
#[cfg(test)]
pub(crate) fn overview_page_content_width(window_width: f32, compact_nav: bool) -> f32 {
    let sidebar = if compact_nav {
        SIDEBAR_COMPACT_WIDTH
    } else {
        SIDEBAR_WIDTH
    };
    (window_width - sidebar - 1.0 - CONTENT_PADDING * 2.0).max(0.0)
}

/// Adapter weight slider width chosen from the active Overview column count so
/// half-width panels keep room for adapter names and metadata.
pub(crate) fn overview_adapter_slider_width(columns: u32) -> f32 {
    if columns >= 2 {
        OVERVIEW_SLIDER_TWO_COL_WIDTH
    } else {
        OVERVIEW_SLIDER_SINGLE_COL_WIDTH
    }
}

/// Tray + Runtime row column count below the full-width Scheduling panel: two
/// balanced columns beside a wide window and a single stack when narrow.
pub(crate) fn overview_side_columns(columns: u32) -> u32 {
    if columns >= 2 {
        OVERVIEW_SIDE_COLUMNS
    } else {
        1
    }
}

/// Quick metric row column count inside the Overview hero surface: five across
/// on a wide content area, three on a compact window and two at narrow widths.
pub(crate) fn overview_stat_columns(available_width: f32) -> u32 {
    if available_width >= OVERVIEW_STATS_FIVE_COLUMN_MIN_WIDTH {
        5
    } else if available_width >= OVERVIEW_STATS_THREE_COLUMN_MIN_WIDTH {
        3
    } else {
        2
    }
}

/// TUN preflight status grid column count: three columns at the wide content
/// width, two compact columns at the narrow window width.
pub(crate) fn health_tun_columns(available_width: f32) -> u32 {
    if available_width >= HEALTH_TUN_THREE_COLUMN_MIN_WIDTH {
        3
    } else {
        2
    }
}

/// Settings switch grid column count: three columns at the wide content width
/// so long English switch labels fit, two compact columns at narrow widths.
pub(crate) fn settings_switch_columns(available_width: f32) -> u32 {
    if available_width >= SETTINGS_SWITCH_THREE_COLUMN_MIN_WIDTH {
        3
    } else {
        2
    }
}

/// Appearance material controls column count: six columns on a wide window so
/// the material selects and sliders share two balanced rows; three columns on a
/// narrow window so sliders keep a full column each.
pub(crate) fn appearance_material_columns(available_width: f32) -> u32 {
    if available_width >= APPEARANCE_MATERIAL_WIDE_MIN_WIDTH {
        6
    } else {
        3
    }
}

/// Available width for the About link text beside the fixed QR canvas. Keeping
/// the text column capped prevents a long URL from pushing the QR to a new row.
pub(crate) fn about_qr_text_width(content_width: f32) -> f32 {
    (content_width - ABOUT_QR_SIZE - ABOUT_QR_GAP).max(140.0)
}

/// Page header with explicit kicker/title copy. Used by pages whose Wails
/// layout uses a descriptive kicker and title instead of the navigation label.
pub(crate) fn page_header_with_copy(
    ui: &mut Ui<'_>,
    lang: Lang,
    page: Page,
    kicker: &str,
    title: &str,
    subtitle: &str,
    actions: impl FnOnce(&mut Ui<'_>),
) {
    let t = ui.theme();
    ui.row()
        .w_fill()
        .items_end()
        .gap(16)
        .flex_wrap()
        .children(|ui| {
            ui.column().w_fill().gap(1).children(|ui| {
                ui.row().items_center().gap(5).children(|ui| {
                    ui.icon(page.icon()).size(13).text_color(t.muted_foreground);
                    ui.text(kicker.to_string())
                        .text_size(11.0)
                        .font_semibold()
                        .letter_spacing(0.6)
                        .text_color(t.muted_foreground);
                });
                ui.text(title.to_string())
                    .text_size(PAGE_HEADER_TITLE)
                    .font_semibold()
                    .line_height(34.0)
                    .text_color(t.foreground);
                ui.text(subtitle.to_string())
                    .text_size(PAGE_HEADER_SUBTITLE)
                    .text_color(t.muted_foreground);
            });
            ui.row()
                .min_h(CONTROL_HEIGHT)
                .items_center()
                .gap(8)
                .flex_wrap()
                .children(actions);
        });
    let _ = lang;
}

/// Page header with right-aligned primary page actions.
pub(crate) fn page_header_with(
    ui: &mut Ui<'_>,
    lang: Lang,
    page: Page,
    subtitle: &str,
    actions: impl FnOnce(&mut Ui<'_>),
) {
    let t = ui.theme();
    ui.row()
        .w_fill()
        .items_end()
        .gap(16)
        .flex_wrap()
        .children(|ui| {
            ui.column().w_fill().gap(1).children(|ui| {
                ui.row().items_center().gap(5).children(|ui| {
                    ui.icon(page.icon()).size(13).text_color(t.muted_foreground);
                    ui.text(page_group(page, lang))
                        .text_size(11.0)
                        .font_semibold()
                        .letter_spacing(0.6)
                        .text_color(t.muted_foreground);
                });
                ui.text(page.label(lang))
                    .text_size(PAGE_HEADER_TITLE)
                    .font_semibold()
                    .line_height(34.0)
                    .text_color(t.foreground);
                ui.text(subtitle.to_string())
                    .text_size(PAGE_HEADER_SUBTITLE)
                    .text_color(t.muted_foreground);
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
    ui.row()
        .w_fill()
        .gap(FORM_ROW_GAP)
        .items_end()
        .flex_wrap()
        .children(f)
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
pub(crate) fn section_header(ui: &mut Ui<'_>, title: &str, hint: Option<&str>) {
    let t = ui.theme();
    ui.column().w_fill().gap(1).children(|ui| {
        ui.text(title.to_string())
            .text_size(12.0)
            .font_semibold()
            .letter_spacing(0.3)
            .text_color(t.muted_foreground);
        if let Some(hint) = hint {
            ui.text(hint.to_string()).text_sm().muted();
        }
    });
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
fn group_surface_style(theme: &Theme) -> Style {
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
/// becomes an opaque accent-tinted capsule fill and `radius_sm` becomes half
/// the row height. Both light/dark variants remain readable over wallpapers
/// and DWM backdrops.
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
    chrome.radius_sm = (theme.row_height * 0.5).round();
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
            .text_color(t.muted_foreground);
    });
}

/// Plain secondary meta pair (`Label  Value`) for one-line metadata rows.
pub(crate) fn meta_pair(ui: &mut Ui<'_>, label: &str, value: &str) {
    let t = ui.theme();
    ui.row().items_center().gap(4).children(|ui| {
        ui.text(label.to_string()).text_sm().muted();
        ui.text(value.to_string())
            .text_sm()
            .font_medium()
            .tabular_nums(true)
            .text_color(t.muted_foreground);
    });
}

/// Flat metric inside an Overview grouped surface: tiny semantic dot + label,
/// 24 px semibold tabular value, optional caption. No circular info icon or
/// nested card.
pub(crate) fn stat_tile(
    ui: &mut Ui<'_>,
    label: &str,
    value: String,
    tone: Tone,
    hint: Option<&str>,
) {
    let t = ui.theme();
    ui.column()
        .p(1)
        .gap(3)
        .min_w(STAT_TILE_MIN_WIDTH)
        .children(|ui| {
            ui.row().items_center().gap(5).children(|ui| {
                status_dot(ui, tone);
                ui.text(label.to_string()).text_sm().muted();
            });
            ui.text(value)
                .text_size(STAT_VALUE_SIZE)
                .font_semibold()
                .tabular_nums(true)
                .text_color(t.foreground);
            if let Some(hint) = hint {
                ui.text(hint.to_string()).text_sm().muted().truncate();
            }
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
                        .text_color(t.foreground);
                }
                ui.text(message.to_string())
                    .text_sm()
                    .text_color(if title.is_some() {
                        t.muted_foreground
                    } else {
                        t.foreground
                    });
            });
        });
}

/// Flat notice row with a short summary and a Details popover holding the full
/// long text, keeping raw errors/logs off the page surface.
pub(crate) fn notice_with_detail(
    ui: &mut Ui<'_>,
    lang: Lang,
    tone: Tone,
    title: Option<&str>,
    summary: &str,
    detail: &str,
) {
    let t = ui.theme();
    let color = tone_color(&t, tone);
    let tint = color.alpha(if t.is_dark() { 0.12 } else { 0.075 });
    let details_label = tr(lang, "详情", "Details");
    let details_tip = tr(lang, "查看完整详情", "View full details");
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
                        .text_color(t.foreground);
                }
                ui.text(summary.to_string())
                    .text_sm()
                    .text_color(if title.is_some() {
                        t.muted_foreground
                    } else {
                        t.foreground
                    });
            });
            let trigger = ui
                .button(details_label)
                .ghost()
                .tooltip(details_tip)
                .aria_label(details_tip)
                .response();
            ui.popover(&trigger).w(DETAIL_POPOVER_WIDTH).children(|ui| {
                ui.text(details_tip).text_sm().font_semibold();
                ui.text(detail.to_string()).text_sm().selectable();
            });
        });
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

pub(crate) fn alert_error(
    ui: &mut Ui<'_>,
    lang: Lang,
    title_zh: &'static str,
    title_en: &'static str,
    error: &str,
) {
    let title = tr(lang, title_zh, title_en);
    let summary = tr(lang, "展开详情查看原因。", "Open Details for the cause.");
    notice_with_detail(ui, lang, Tone::Danger, Some(title), summary, error);
}

pub(crate) fn loading_row(ui: &mut Ui<'_>, lang: Lang) {
    ui.row().w_fill().gap(8).items_center().p(4).children(|ui| {
        ui.spinner();
        ui.text(tr(lang, "正在加载…", "Loading…")).text_sm().muted();
    });
}

pub(crate) fn field_label(ui: &mut Ui<'_>, text: &str) {
    ui.text(text.to_string()).text_sm().muted().font_medium();
}

/// Plain empty state without CPUI's rounded 40×40 icon tile: a quiet inline
/// icon next to/above the title and description.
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
                .text_color(t.foreground);
            ui.text(description.to_string())
                .text_sm()
                .text_color(t.muted_foreground);
        });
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
                    .bg(color);
            });
        ui.text(label.to_string())
            .text_size(11.0)
            .text_color(t.muted_foreground);
    });
}

/// Approximate appearance preview driven by the unsaved draft settings.
/// Native DWM compositing and wallpaper blur are not reproduced. The preview
/// is a single-layer strip of control, status and swatch samples directly on
/// the group surface; there is no nested mock card, and long notes or token
/// values live behind the info tooltip and collapsible details.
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
    let typography_sample = tr(
        lang,
        "界面字体 Aa · 正文与说明文字 · 等宽路径 C:\\LinkPilot",
        "Interface Aa · body and caption text · mono path C:\\LinkPilot",
    );
    let radius_note = tr(lang, "圆角", "radius");
    let spacing_note = tr(lang, "间距", "spacing");
    let font_note = tr(lang, "字号", "font");
    let primary_label = tr(lang, "主操作", "Primary");
    let secondary_label = tr(lang, "次操作", "Secondary");
    let details_label = tr(lang, "预览详情", "Preview details");
    group_surface(ui, |ui| {
        ui.row()
            .w_fill()
            .items_center()
            .gap(8)
            .flex_wrap()
            .children(|ui| {
                ui.text(tr(lang, "外观预览", "Appearance preview"))
                    .text_size(15.0)
                    .font_semibold()
                    .text_color(t.foreground);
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
                .muted();
                info_tip(ui, details_label, preview_note);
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
                            .text_color(t.accent_foreground);
                    });
                ui.row()
                    .px(11)
                    .py(5)
                    .rounded_md()
                    .bg(t.secondary)
                    .children(|ui| {
                        ui.text(secondary_label)
                            .text_size(12.0)
                            .text_color(t.secondary_foreground);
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
        ui.collapsible(details_label).children(|ui| {
            ui.text(preview_note).text_sm().muted();
            ui.text(typography_sample)
                .text_sm()
                .text_color(t.foreground);
            ui.text(format!(
                "{} {:.0} · {} {:.1} · {} {:.0} · #{:06X}",
                radius_note,
                t.radius,
                spacing_note,
                t.spacing,
                font_note,
                t.font_size,
                visual.accent_rgb
            ))
            .text_sm()
            .mono()
            .muted();
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_theme_uses_apple_grouped_tokens() {
        for dark in [false, true] {
            let theme = base_theme(dark);
            assert_eq!(
                theme.accent,
                Color::hex(crate::appearance::resolve_accent_rgb("linkpilot", ""))
            );
            assert_eq!(theme.radius, 10.0);
            assert_eq!(theme.font_size, 14.0);
            assert!(theme.motion > 0.0);
            assert_ne!(theme.foreground, theme.muted_foreground);
            assert_ne!(theme.accent, theme.danger);
        }
        let light = base_theme(false);
        let dark = base_theme(true);
        assert_eq!(light.background, Color::hex(0xF2F2F7));
        assert_eq!(light.surface, Color::hex(0xFFFFFF));
        assert_eq!(dark.background, Color::hex(0x1C1C1E));
        assert_eq!(dark.surface, Color::hex(0x2C2C2E));
        assert!(light.background.r > dark.background.r);
        assert!(dark.background.r < 0.3);
    }

    #[test]
    fn grouped_surfaces_use_restrained_radii_and_compact_tokens() {
        assert_eq!(group_radius(4.0), 12.0);
        assert_eq!(group_radius(8.0), 12.0);
        assert_eq!(group_radius(10.0), 14.5);
        assert_eq!(group_radius(14.0), 16.0);
        assert_eq!(group_radius(30.0), 16.0);
        assert_eq!(TITLE_BAR_HEIGHT, 38.0);
        assert_eq!(TITLE_BAR_BUTTON, 30.0);
        assert_eq!(CONTROL_HEIGHT, 30.0);
        assert!((28.0..=30.0).contains(&PAGE_HEADER_TITLE));
        assert_eq!(PAGE_HEADER_SUBTITLE, 13.0);
        assert!((24.0..=26.0).contains(&STAT_VALUE_SIZE));
        assert_eq!(GROUP_PADDING, 14.0);
        assert_eq!(STAT_TILE_MIN_WIDTH, 156.0);
        assert_eq!(KV_COMPACT_LABEL_WIDTH, 96.0);
        const { assert!(KV_COMPACT_LABEL_WIDTH < KV_LABEL_WIDTH) };
    }

    #[test]
    fn overview_breakpoint_uses_two_columns_at_1280_and_stacks_at_940() {
        let wide = overview_page_content_width(1280.0, false);
        let narrow = overview_page_content_width(940.0, false);
        assert!((wide - 1021.0).abs() < 0.01);
        assert!((narrow - 681.0).abs() < 0.01);
        assert_eq!(overview_columns(wide), 2);
        assert_eq!(overview_columns(narrow), 1);
        assert_eq!(overview_columns(OVERVIEW_TWO_COLUMN_MIN_WIDTH), 2);
        assert_eq!(overview_columns(OVERVIEW_TWO_COLUMN_MIN_WIDTH - 0.01), 1);
        assert_eq!(
            overview_columns(overview_page_content_width(1280.0, true)),
            2
        );
        assert_eq!(
            overview_columns(overview_page_content_width(940.0, true)),
            1
        );
        assert_eq!(
            overview_adapter_slider_width(2),
            OVERVIEW_SLIDER_TWO_COL_WIDTH
        );
        assert_eq!(
            overview_adapter_slider_width(1),
            OVERVIEW_SLIDER_SINGLE_COL_WIDTH
        );
        const { assert!(OVERVIEW_SLIDER_TWO_COL_WIDTH < OVERVIEW_SLIDER_SINGLE_COL_WIDTH) };

        assert_eq!(overview_side_columns(2), OVERVIEW_SIDE_COLUMNS);
        assert_eq!(overview_side_columns(1), 1);
        const { assert!(OVERVIEW_SIDE_COLUMNS >= 2) };
        assert_eq!(
            overview_stat_columns(OVERVIEW_STATS_FIVE_COLUMN_MIN_WIDTH),
            5
        );
        assert_eq!(
            overview_stat_columns(OVERVIEW_STATS_FIVE_COLUMN_MIN_WIDTH - 0.01),
            3
        );
        assert_eq!(
            overview_stat_columns(OVERVIEW_STATS_THREE_COLUMN_MIN_WIDTH),
            3
        );
        assert_eq!(
            overview_stat_columns(OVERVIEW_STATS_THREE_COLUMN_MIN_WIDTH - 0.01),
            2
        );
        const { assert!(OVERVIEW_STATS_THREE_COLUMN_MIN_WIDTH < OVERVIEW_STATS_FIVE_COLUMN_MIN_WIDTH) };

        let src = include_str!("pages.rs");
        let overview = src
            .split("fn page_overview(")
            .nth(1)
            .expect("page_overview exists")
            .split("fn page_blocked(")
            .next()
            .expect("page_blocked follows page_overview");
        assert!(overview.contains("overview_columns(ui.available_width())"));
        assert!(overview.contains("overview_side_columns(columns)"));
        assert!(overview.contains("overview_stat_columns(ui.available_width())"));
        assert!(overview.contains("ui.grid_cols(side_columns)"));
        assert!(overview.contains("ui.grid_cols(stat_columns)"));
        assert!(!overview.contains("ui.grid_cols(columns)"));
        assert!(overview.contains(".items_stretch()"));
        assert!(overview.contains("overview_adapter_slider_width(columns)"));
        assert!(!overview.contains(".col_span("));
        let scheduling_row = overview
            .find("\"调度与网卡\", \"Scheduling & adapters\"")
            .expect("scheduling panel");
        let side_grid = overview
            .find("ui.grid_cols(side_columns)")
            .expect("tray and runtime side grid");
        let tray_panel = overview.find("\"托盘与关闭行为\"").expect("tray panel");
        let runtime_panel = overview
            .find("\"运行环境\", \"Runtime\"")
            .expect("runtime panel");
        assert!(
            scheduling_row < side_grid && side_grid < tray_panel && tray_panel < runtime_panel,
            "scheduling must own a full-width row above the tray/runtime grid"
        );
        assert!(overview.contains("overview_speed_strip(ui, lang, &speed)"));
        assert!(overview.contains("kv_compact("));
        assert!(overview.contains(concat!("Engine unavailable", ".")));
        assert!(!overview.contains(concat!(".w(", "360.0)")));
        assert!(!overview.contains(concat!(".min_w(", "300.0)")));
        let engine = overview.find("\"引擎\", \"Engine\"").expect("engine panel");
        let scheduling = overview
            .find("\"调度与网卡\", \"Scheduling & adapters\"")
            .expect("scheduling panel");
        let tray = overview.find("\"托盘与关闭行为\"").expect("tray panel");
        let runtime = overview
            .find("\"运行环境\", \"Runtime\"")
            .expect("runtime panel");
        assert!(
            engine < scheduling && scheduling < tray && tray < runtime,
            "overview panels must stack in the agreed order"
        );
    }

    #[test]
    fn grouped_surfaces_have_quiet_hairlines_gradient_and_shadow() {
        for (dark, stroke_range, shadow_range) in [
            (false, 0.50..=0.65, 0.05..=0.07),
            (true, 0.45..=0.60, 0.18..=0.26),
        ] {
            let theme = base_theme(dark);
            let stroke = surface_stroke(&theme);
            assert!(
                stroke_range.contains(&stroke.a),
                "dark={dark}: stroke alpha {} is outside the quiet hairline range",
                stroke.a
            );
            assert!(stroke.a > 0.0);
            assert!(stroke.a < theme.border.a);

            let (top, bottom) = surface_gradient_stops(&theme);
            assert_ne!(top, bottom, "dark={dark}: card gradient should be visible");
            assert_eq!(top.a, theme.surface.a);
            assert_eq!(bottom.a, theme.surface.a);
            let top_luma = (top.r + top.g + top.b) / 3.0;
            let bottom_luma = (bottom.r + bottom.g + bottom.b) / 3.0;
            assert!(
                top_luma > bottom_luma,
                "dark={dark}: card gradient should darken top-to-bottom"
            );

            // Gradient endpoints must re-derive from active theme surface/background.
            let mut custom = theme;
            custom.surface = Color::hex(0x336699);
            custom.background = Color::hex(0x112233);
            assert_ne!(surface_gradient(&custom), surface_gradient(&theme));
            let (custom_top, custom_bottom) = surface_gradient_stops(&custom);
            assert_ne!(custom_top, top);
            assert_ne!(custom_bottom, bottom);

            let style = group_surface_style(&theme);
            assert_eq!(style.background, Some(theme.surface));
            assert_eq!(style.gradient, Some(surface_gradient(&theme)));
            assert_eq!(style.border, Some((1.0, stroke)));
            assert_eq!(style.radius.to_array(), [group_radius(theme.radius); 4]);
            assert!((12.0..=16.0).contains(&group_radius(theme.radius)));
            let shadow = style.shadow.expect("grouped surface has one outer shadow");
            assert!((12.0..=18.0).contains(&shadow.blur));
            assert!((2.0..=3.0).contains(&shadow.offset));
            assert_eq!(shadow.color, surface_shadow(&theme));
            assert!(shadow_range.contains(&shadow.color.a));
            assert_eq!(style.shadow_offset_x, 0.0);
            assert_eq!(style.shadow_spread, 0.0);

            // Layout tokens stay compact: padding and child gap unchanged.
            assert_eq!(style.padding.left, GROUP_PADDING);
            assert_eq!(style.padding.top, GROUP_PADDING);
            assert_eq!(style.gap, 10.0);
        }
        let light = base_theme(false);
        let dark = base_theme(true);
        assert!(chrome_hairline(&light).a < light.border.a);
        assert!(chrome_hairline(&dark).a < dark.border.a);

        // Centralized application: grouped surfaces route through the helpers.
        let src = include_str!("design.rs");
        let style_src = src
            .split("fn group_surface_style")
            .nth(1)
            .expect("group_surface_style exists")
            .split("pub(crate) fn group_surface<")
            .next()
            .expect("group_surface follows group_surface_style");
        assert!(style_src.contains(".bg(theme.surface)"));
        assert!(style_src.contains(".bg_gradient(surface_gradient(theme))"));
        assert!(style_src.contains(".border(1, surface_stroke(theme))"));
        assert!(style_src.contains(".rounded(group_radius(theme.radius))"));
        assert_eq!(style_src.matches(".shadow(").count(), 1);
        assert!(!src.contains(concat!(
            ".bg_gradient(Gradient::linear(",
            "180.0, Color::hex"
        )));
    }

    #[test]
    fn toolbar_danger_is_restrained_and_confirmation_theme_stays_solid() {
        for dark in [false, true] {
            let theme = base_theme(dark);
            let scoped = danger_button_theme(&theme);
            assert_ne!(scoped.danger, theme.danger);
            // Tint is much closer to a neutral surface than solid danger red.
            let tint_distance = (scoped.danger.r - scoped.surface.r).abs()
                + (scoped.danger.g - scoped.surface.g).abs()
                + (scoped.danger.b - scoped.surface.b).abs();
            let solid_distance = (theme.danger.r - theme.surface.r).abs()
                + (theme.danger.g - theme.surface.g).abs()
                + (theme.danger.b - theme.surface.b).abs();
            assert!(tint_distance < solid_distance);
            assert!(scoped.danger.a > 0.75);
            assert_ne!(scoped.danger_foreground, theme.danger_foreground);
            // Readable text on the tint.
            assert!((scoped.danger_foreground.r - scoped.danger.r).abs() > 0.08);
        }
    }

    #[test]
    fn disabled_buttons_use_uniform_neutral_fill_and_secondary_text() {
        for dark in [false, true] {
            let theme = base_theme(dark);
            let scoped = disabled_button_theme(&theme);
            assert_eq!(scoped.accent, scoped.danger);
            assert_eq!(scoped.accent, scoped.secondary);
            assert_eq!(scoped.accent_foreground, theme.muted_foreground);
            assert_eq!(scoped.danger_foreground, theme.muted_foreground);
            assert_eq!(scoped.foreground, theme.muted_foreground);
            assert_eq!(scoped.disabled_opacity, 1.0);
            assert!(scoped.accent.a < 0.95);
            assert_ne!(scoped.accent, theme.accent);
            assert_ne!(scoped.danger, theme.danger);
            assert_ne!(scoped.accent, theme.danger);
        }
    }

    fn composite_over(fg: Color, bg: Color) -> Color {
        let a = fg.a.clamp(0.0, 1.0);
        Color {
            r: fg.r * a + bg.r * (1.0 - a),
            g: fg.g * a + bg.g * (1.0 - a),
            b: fg.b * a + bg.b * (1.0 - a),
            a: 1.0,
        }
    }

    fn relative_luminance(color: Color) -> f32 {
        fn channel(c: f32) -> f32 {
            let c = c.clamp(0.0, 1.0);
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b)
    }

    fn contrast_ratio(fg: Color, bg: Color) -> f32 {
        let fg = relative_luminance(fg);
        let bg = relative_luminance(bg);
        (fg.max(bg) + 0.05) / (fg.min(bg) + 0.05)
    }

    #[test]
    fn text_and_restrained_danger_meet_contrast_targets() {
        for dark in [false, true] {
            let theme = base_theme(dark);
            let foreground = contrast_ratio(theme.foreground, theme.surface);
            assert!(
                foreground >= 7.0,
                "dark={dark}: primary text contrast {foreground:.2} is too low"
            );
            let muted_surface = contrast_ratio(theme.muted_foreground, theme.surface);
            assert!(
                muted_surface >= 4.5,
                "dark={dark}: muted text on surface contrast {muted_surface:.2} is too low"
            );
            let muted_background = contrast_ratio(theme.muted_foreground, theme.background);
            assert!(
                muted_background >= 4.5,
                "dark={dark}: muted text on background contrast {muted_background:.2} is too low"
            );
            let scoped = danger_button_theme(&theme);
            let danger_bg = composite_over(scoped.danger, theme.surface);
            let danger_fg = composite_over(scoped.danger_foreground, danger_bg);
            let danger = contrast_ratio(danger_fg, danger_bg);
            assert!(
                danger >= 4.5,
                "dark={dark}: restrained danger text contrast {danger:.2} is too low"
            );
            let disabled = disabled_button_theme(&theme);
            let disabled_bg = composite_over(disabled.accent, theme.surface);
            let disabled_fg = composite_over(disabled.accent_foreground, disabled_bg);
            let disabled_ratio = contrast_ratio(disabled_fg, disabled_bg);
            assert!(
                disabled_ratio >= 3.0,
                "dark={dark}: disabled action text contrast {disabled_ratio:.2} is too low"
            );
        }
    }

    #[test]
    fn shell_and_pages_use_phase5_layout_helpers() {
        let main = include_str!("main.rs");
        let title = main
            .split(concat!("fn ", "title_bar"))
            .nth(1)
            .expect("title_bar exists")
            .split(concat!("fn ", "sidebar"))
            .next()
            .expect("sidebar follows title_bar");
        assert!(title.contains(concat!("TITLE_BAR_", "BUTTON")));
        assert!(title.contains(concat!("chrome_", "hairline")));
        assert!(
            !title.contains(concat!("page.", "label")),
            "title bar should not repeat the current page name"
        );
        assert!(
            !title.contains(concat!("page.", "icon")),
            "title bar should not repeat the current page icon"
        );
        for (name, source) in [
            ("pages.rs", include_str!("pages.rs")),
            ("pages_parity.rs", include_str!("pages_parity.rs")),
            ("pages_tools.rs", include_str!("pages_tools.rs")),
            ("pages_prefs.rs", include_str!("pages_prefs.rs")),
        ] {
            for widget in [
                concat!("ui.", "badge("),
                concat!("ui.", "empty("),
                concat!("ui.", "alert("),
                concat!("ui.", "card("),
            ] {
                assert!(!source.contains(widget), "{name} still uses {widget}");
            }
            assert!(
                source.contains("page_header_with("),
                "{name} should use page_header_with for page titles"
            );
        }
        assert!(include_str!("pages_tools.rs").contains("status_text("));
        assert!(include_str!("pages.rs").contains("meta_pair("));
        assert!(include_str!("pages_prefs.rs").contains("notice("));
    }

    #[test]
    fn compact_action_tokens_and_detail_helpers() {
        assert_eq!(ACTION_GAP, 8.0);
        assert_eq!(ACTION_HEIGHT, 32.0);
        assert_eq!(DETAIL_POPOVER_WIDTH, 440.0);
        assert_eq!(SUMMARY_MAX_CHARS, 96);
        assert_eq!(excerpt("  short   text  ", SUMMARY_MAX_CHARS), "short text");
        let long = "a".repeat(SUMMARY_MAX_CHARS + 20);
        let cut = excerpt(&long, SUMMARY_MAX_CHARS);
        assert_eq!(cut.chars().count(), SUMMARY_MAX_CHARS + 1);
        assert!(cut.ends_with('…'));
        let src = include_str!("design.rs");
        for helper in [
            concat!("fn ", "action_row"),
            concat!("fn ", "action_row_end"),
            concat!("fn ", "info_tip"),
            concat!("fn ", "notice_with_detail"),
            concat!("fn ", "notice_auto"),
        ] {
            assert!(src.contains(helper), "design.rs is missing {helper}");
        }
    }

    #[test]
    fn ui_buttons_stay_default_height_with_accessible_icon_labels() {
        for (name, source) in [
            ("main.rs", include_str!("main.rs")),
            ("util.rs", include_str!("util.rs")),
            ("pages.rs", include_str!("pages.rs")),
            ("pages_parity.rs", include_str!("pages_parity.rs")),
            ("pages_tools.rs", include_str!("pages_tools.rs")),
            ("pages_prefs.rs", include_str!("pages_prefs.rs")),
        ] {
            assert!(
                !source.contains(".small()"),
                "{name} still shrinks action buttons below the 32px control height"
            );
        }
        let util = include_str!("util.rs");
        assert!(util.contains(".aria_label(tooltip)"));
        let main = include_str!("main.rs");
        assert!(main.contains(".aria_label(label)"));
        assert!(main.contains(".aria_label(max_label)"));
        assert!(main.contains(".aria_label(page.nav_label(lang))"));
        assert!(include_str!("pages_tools.rs").contains("notice_with_detail("));
        assert!(include_str!("pages_tools.rs").contains("collapsible("));
        assert!(include_str!("pages_prefs.rs").contains("notice_with_detail("));
        assert!(include_str!("pages_prefs.rs").contains("info_tip("));
        assert!(include_str!("pages.rs").contains("notice_with_detail("));
        assert!(include_str!("pages.rs").contains("collapsible("));
    }

    #[test]
    fn cpui_shell_is_mcp_only_without_legacy_ai_surfaces() {
        let ui_sources = [
            ("main.rs", include_str!("main.rs")),
            ("pages.rs", include_str!("pages.rs")),
            ("pages_tools.rs", include_str!("pages_tools.rs")),
            ("pages_prefs.rs", include_str!("pages_prefs.rs")),
            ("util.rs", include_str!("util.rs")),
        ];
        for (name, source) in ui_sources {
            for legacy in [
                "AI 助手",
                "AI Assistant",
                "AI conversation",
                "AI provider",
                "AI 配置",
                "AI 对话",
                "ai.config",
                "ai.saveConfig",
                "ai.models",
                "ai.snapshot",
                "ai.send",
                "ai.cancel",
                "ai.decide",
                "ai.clearHistory",
                "ai.testConnection",
                "ai.mcpStatus",
                "ai.enableMcp",
                "ai.disableMcp",
                "Page::Ai",
                "page_ai",
                "ai_enabled",
                "AIConfig",
                "AISnapshot",
                "AIModel",
                "AIMCPStatus",
            ] {
                assert!(
                    !source.contains(legacy),
                    "{name} still exposes legacy AI surface {legacy}"
                );
            }
        }
        let main = include_str!("main.rs");
        for op in [
            "mcp.status",
            "mcp.enable",
            "mcp.disable",
            "mcp.pending",
            "mcp.decide",
        ] {
            assert!(main.contains(op), "main.rs is missing {op}");
        }
        assert!(!main.contains("\"ai."));
        let tools = include_str!("pages_tools.rs");
        for marker in [
            "fn page_mcp",
            "OpTag::McpEnable",
            "OpTag::McpDisable",
            "OpTag::McpPending",
            "OpTag::McpDecide",
            "summarize_mcp_arguments(",
            "format_mcp_timestamp(",
        ] {
            assert!(tools.contains(marker), "pages_tools.rs is missing {marker}");
        }
        let util = include_str!("util.rs");
        assert!(util.contains("Page::Mcp => \"mcp\""));
        assert!(util.contains("\"mcp\" | \"ai\" | \"assistant\""));
        for field in ["\"default_outbound\"", "\"close_to_tray\""] {
            assert!(main.contains(field), "main.rs settings are missing {field}");
        }
    }

    #[test]
    fn notice_is_flat_and_has_no_alert_card() {
        assert_eq!(NOTICE_RADIUS, 6.0);
        let src = include_str!("design.rs");
        assert!(src.contains("pub(crate) fn notice("));
        assert!(!src.contains(concat!("ui.", "alert(")));
        assert!(!src.contains(concat!("ui.", "empty(")));
    }

    #[test]
    fn sidebar_theme_is_translucent_with_capsule_selection() {
        for dark in [false, true] {
            let theme = base_theme(dark);
            let chrome = sidebar_theme(&theme);
            assert!(chrome.surface.a < theme.surface.a);
            assert!((0.55..=0.86).contains(&chrome.surface.a));
            assert_eq!(chrome.radius_sm, (theme.row_height * 0.5).round());
            assert!(chrome.radius_sm >= theme.row_height * 0.5 - 0.01);
            assert!(chrome.muted.a > 0.99);
            let plain = if dark {
                Color::hex(0x2C2C2E)
            } else {
                Color::hex(0xFFFFFF)
            };
            assert_ne!(
                (chrome.muted.r, chrome.muted.g, chrome.muted.b),
                (plain.r, plain.g, plain.b)
            );
            assert_eq!(chrome.accent, theme.accent);
        }
    }

    #[test]
    fn pages_avoid_nested_card_widgets_and_shadows() {
        for (name, source) in [
            ("pages.rs", include_str!("pages.rs")),
            ("pages_parity.rs", include_str!("pages_parity.rs")),
            ("pages_prefs.rs", include_str!("pages_prefs.rs")),
            ("pages_tools.rs", include_str!("pages_tools.rs")),
            ("main.rs", include_str!("main.rs")),
        ] {
            assert!(!source.contains("ui.card()"), "{name} still uses ui.card()");
            for shadow in [".shadow_sm()", ".shadow_md()", ".shadow_lg()"] {
                assert!(
                    !source.contains(shadow),
                    "{name} still applies {shadow} on grouped page regions"
                );
            }
        }
        assert!(include_str!("design.rs").contains("fn group_surface"));
    }

    #[test]
    fn page_groups_cover_every_page() {
        for page in Page::ALL {
            for lang in [Lang::Zh, Lang::En] {
                assert!(!page_group(page, lang).is_empty());
            }
            assert!(!page.label(Lang::Zh).is_empty());
            assert!(!page.label(Lang::En).is_empty());
        }
        assert_eq!(page_group(Page::Dns, Lang::Zh), "网络与工具");
        assert_eq!(page_group(Page::Dns, Lang::En), "Network & Tools");
    }

    #[test]
    fn qr_constants_keep_contrast() {
        let light = Color::hex(QR_LIGHT);
        let dark = Color::hex(QR_DARK);
        assert!(light.r > 0.99 && light.g > 0.99 && light.b > 0.99);
        assert!(dark.r < 0.06 && dark.g < 0.06 && dark.b < 0.06);
    }

    #[test]
    fn appearance_preview_is_single_layer_with_collapsed_details() {
        let src = include_str!("design.rs");
        let preview = src
            .split(concat!("fn ", "appearance_preview_card"))
            .nth(1)
            .expect("appearance_preview_card exists")
            .split("#[cfg(test)]")
            .next()
            .expect("tests follow preview");
        assert!(preview.contains(concat!("ui.", "collapsible(")));
        assert!(preview.contains(concat!("info_", "tip(")));
        assert!(preview.contains(concat!("swatch(", "ui")));
        assert!(
            !preview.contains(concat!("Engine & ", "connections")),
            "preview should not render a nested mock card"
        );
        assert!(
            !preview.contains(concat!(".bg(t.", "background)")),
            "preview should not paint a nested canvas card"
        );
        assert!(
            !src.contains(concat!("PREVIEW_", "WIDTH")),
            "nested preview canvas constants should be removed"
        );
    }

    #[test]
    fn appearance_preview_visual_theme_reflects_draft() {
        let visual = AppearanceVisual::from_value(
            &serde_json::json!({
                "accentPreset": "custom",
                "customAccent": "#112233",
                "radius": 14,
                "mode": "dark"
            }),
            None,
        );
        let theme = build_theme(&visual, true, WindowMaterial::Opaque, false);
        assert_eq!(theme.accent, Color::hex(0x112233));
        assert_eq!(theme.radius, 14.0);
    }

    #[test]
    fn responsive_grid_and_form_helpers_cover_wide_and_narrow_widths() {
        assert_eq!(health_tun_columns(1021.0), 3);
        assert_eq!(health_tun_columns(681.0), 2);
        assert_eq!(health_tun_columns(HEALTH_TUN_THREE_COLUMN_MIN_WIDTH), 3);
        assert_eq!(
            health_tun_columns(HEALTH_TUN_THREE_COLUMN_MIN_WIDTH - 0.01),
            2
        );
        assert_eq!(appearance_material_columns(993.0), 6);
        assert_eq!(appearance_material_columns(653.0), 3);
        assert_eq!(
            appearance_material_columns(APPEARANCE_MATERIAL_WIDE_MIN_WIDTH),
            6
        );
        assert_eq!(
            appearance_material_columns(APPEARANCE_MATERIAL_WIDE_MIN_WIDTH - 0.01),
            3
        );
        assert_eq!(settings_switch_columns(993.0), 3);
        assert_eq!(settings_switch_columns(653.0), 2);
        assert_eq!(
            settings_switch_columns(SETTINGS_SWITCH_THREE_COLUMN_MIN_WIDTH),
            3
        );
        assert_eq!(
            settings_switch_columns(SETTINGS_SWITCH_THREE_COLUMN_MIN_WIDTH - 0.01),
            2
        );
        assert!((96.0..=112.0).contains(&ABOUT_QR_SIZE));
        assert_eq!(about_qr_text_width(993.0), 993.0 - 104.0 - 12.0);
        assert_eq!(about_qr_text_width(250.0), 140.0);
        let src = include_str!("design.rs");
        for helper in [
            concat!("fn ", "form_row"),
            concat!("fn ", "button_group"),
            concat!("fn ", "split_row"),
        ] {
            assert!(src.contains(helper), "design.rs is missing {helper}");
        }
        assert_eq!(FORM_ROW_GAP, 10.0);
        assert_eq!(BUTTON_GROUP_GAP, 8.0);
    }

    #[test]
    fn polished_pages_use_responsive_helpers() {
        let tools = include_str!("pages_tools.rs");
        assert!(tools.contains("health_tun_columns(ui.available_width())"));
        assert!(tools.contains("ui.grid_cols(columns)"));
        assert!(tools.contains("form_row(ui"));
        assert!(tools.contains("split_row(ui"));
        assert!(tools.contains("button_group(ui"));
        let prefs = include_str!("pages_prefs.rs");
        assert!(prefs.contains("appearance_material_columns(ui.available_width())"));
        assert!(prefs.contains("settings_switch_columns(ui.available_width())"));
        assert!(prefs.contains("about_qr_text_width(ui.available_width())"));
        assert!(prefs.contains("ABOUT_QR_SIZE"));
        assert!(prefs.contains(".col_span(2)"));
        let pages = include_str!("pages.rs");
        assert!(pages.contains("overview_columns(ui.available_width())"));
        let parity = include_str!("pages_parity.rs");
        assert!(parity.contains("form_row(ui"));
        assert!(parity.contains("button_group(ui"));
    }

    #[test]
    fn about_page_has_no_desktop_pet() {
        let prefs = include_str!("pages_prefs.rs");
        for banned in ["桌面宠物", "Desktop pet", "Live2D", "live2d"] {
            assert!(
                !prefs.contains(banned),
                "pages_prefs.rs should not mention {banned}"
            );
        }
    }
}
