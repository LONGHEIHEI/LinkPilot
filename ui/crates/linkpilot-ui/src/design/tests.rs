//! Unit tests for design tokens, theme mapping and layout helpers.

use super::*;
use crate::appearance::{build_theme, AppearanceVisual};
use crate::dwm::WindowMaterial;
use crate::util::{Lang, Page};
use cpui::{Color, Tone};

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
fn overview_surface_helpers_derive_theme_aware_tints() {
    for dark in [false, true] {
        let theme = base_theme(dark);
        let (top, bottom) = surface_gradient_stops(&theme);
        let _hero = hero_surface_gradient(&theme);
        assert_ne!(top, bottom);
        assert!(hero_stroke(&theme).a > 0.0 && hero_stroke(&theme).a < theme.accent.a);
        assert!(hero_shadow(&theme).a > 0.0);
        assert!(metric_strip_bg(&theme).a > 0.0);
        assert!(metric_strip_stroke(&theme).a > 0.0);
        assert!(metric_divider(&theme).a > 0.0);
        assert!(scheduling_shadow(&theme).a > 0.0);
        assert_ne!(adapter_row_bg(&theme, true), adapter_row_bg(&theme, false));
        assert_ne!(
            adapter_row_border(&theme, true),
            adapter_row_border(&theme, false)
        );
        assert!(chip_bg(&theme).a > 0.0);
        for tone in [
            Tone::Neutral,
            Tone::Accent,
            Tone::Success,
            Tone::Warning,
            Tone::Danger,
        ] {
            let halo = status_halo(&theme, tone);
            assert!(halo.a > 0.0 && halo.a < 1.0);
        }
        // Hero is the strongest ambient shadow; scheduling stays restrained.
        assert!(hero_shadow(&theme).a > scheduling_shadow(&theme).a);
    }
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
    assert_eq!(FORM_CONTROL_HEIGHT, 32.0);
    assert_eq!(ROW_RADIUS, 8.0);
    assert_eq!(STATUS_RING_RADIUS, 9.0);
    assert_eq!(LIST_ITEM_RADIUS, 7.0);
    assert!((28.0..=30.0).contains(&PAGE_HEADER_TITLE));
    assert!((24.0..=26.0).contains(&STAT_VALUE_SIZE));
    assert_eq!(GROUP_PADDING, 14.0);
}

#[test]
fn shared_pager_row_owns_pagination_layout_and_range_copy() {
    let src = crate::test_sources::design_source().replace("\r\n", "\n");
    let pager = src
        .split("pub(crate) fn pager_row(")
        .nth(1)
        .expect("pager_row exists")
        .split("\n}\n")
        .next()
        .expect("pager_row body terminates");
    let flat = pager.split_whitespace().collect::<Vec<_>>().join(" ");
    for marker in [
        "ui.row() .w_fill() .items_center() .gap(8) .flex_wrap() .pt(6)",
        "ui.spacer();",
        "ui.pagination(page, pages).siblings(2).simple();",
        "\"显示 {start}–{end} / {total} 条 · 第 {current_page} / {total_pages} 页\"",
        "\"{start}–{end} of {total} · Page {current_page} of {total_pages}\"",
        ".tabular_nums(true) .muted() .selectable()",
    ] {
        assert!(flat.contains(marker), "pager_row missing {marker}");
    }
    assert_eq!(pager.matches("ui.pagination(").count(), 1);
    assert!(pager.contains("if pages > 1 {"));
    assert!(pager.contains("ui.spacer();"));
    let spacer = pager.find("ui.spacer();").expect("right-aligned spacer");
    let pager_control = pager
        .find("ui.pagination(page, pages)")
        .expect("pagination control");
    assert!(
        spacer < pager_control,
        "range info stays left and pager pins to the right edge"
    );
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
    assert_eq!(connections_stats_columns(wide), 2);
    assert_eq!(connections_stats_columns(narrow), 1);
    assert_eq!(
        connections_stats_columns(CONNECTIONS_STATS_RANK_TWO_COLUMN_MIN_WIDTH),
        2
    );
    assert_eq!(
        connections_stats_columns(CONNECTIONS_STATS_RANK_TWO_COLUMN_MIN_WIDTH - 0.01),
        1
    );
    assert_eq!(dns_observability_metric_columns(wide), 5);
    assert_eq!(dns_observability_metric_columns(narrow), 3);
    assert_eq!(
        dns_observability_metric_columns(DNS_OBSERVABILITY_METRIC_WIDE_MIN_WIDTH),
        5
    );
    assert_eq!(
        dns_observability_metric_columns(DNS_OBSERVABILITY_METRIC_WIDE_MIN_WIDTH - 0.01),
        3
    );

    let src = crate::test_sources::pages_source();
    let overview = src
        .split("fn page_overview(")
        .nth(1)
        .expect("page_overview exists")
        .split("fn page_blocked(")
        .next()
        .expect("page_blocked follows page_overview");
    assert!(overview.contains("overview_columns(ui.available_width())"));
    assert!(!overview.contains("overview_side_columns("));
    assert!(!overview.contains("overview_stat_columns("));
    assert!(!overview.contains("ui.grid_cols("));
    // Only the metrics strip stretches its cells; the hero uses top-aligned
    // columns and the page itself stays single-column with no grid.
    assert_eq!(overview.matches(".items_stretch()").count(), 1);
    assert!(overview.contains("ui.row().w_fill().items_stretch().children(|ui| {"));
    assert!(overview.contains("overview_adapter_slider_width(columns)"));
    assert!(!overview.contains(".col_span("));
    // The hero switches between two columns and a stacked layout using the
    // shared breakpoint, shows speed cells in both layouts and draws the
    // empty chart placeholder instead of leaving a blank area.
    assert!(overview.contains("let wide = ui.available_width() >= OVERVIEW_TWO_COLUMN_MIN_WIDTH;"));
    let overview_flat = overview.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(overview_flat
        .contains("overview_speed_cells( ui, lang, &speed, 24.0, OVERVIEW_SPEED_VALUE_SIZE, )"));
    assert!(overview_flat.contains(
        "overview_speed_cells( ui, lang, &speed, 20.0, OVERVIEW_SPEED_VALUE_SIZE_COMPACT, )"
    ));
    assert!(overview.contains("OVERVIEW_HERO_PADDING_TOP_COMPACT"));
    assert!(overview.contains("OVERVIEW_HERO_PADDING_X"));
    assert!(overview.contains("OVERVIEW_HERO_PADDING_BOTTOM"));
    assert!(overview.contains("OVERVIEW_HERO_MIN_H"));
    assert!(overview.contains("OVERVIEW_SCHEDULING_LIST_MIN_H"));
    assert!(!overview.contains("overview_speed_strip"));
    assert!(src.contains("暂无速率数据"));
    // The tray/close-behavior and runtime cards are gone from Overview.
    for removed in [
        "\"托盘与关闭行为\"",
        "\"Tray & close behavior\"",
        "\"运行环境\"",
        "\"Runtime\"",
        "托盘行为说明",
        "Tray behavior",
        "LoadKind::Ping",
        "truncate_chars(&handshake.config_path",
    ] {
        assert!(
            !overview.contains(removed),
            "removed Overview card token: {removed}"
        );
    }
    assert!(!overview.contains("kv_compact("));
    assert!(overview.contains(concat!("Engine unavailable", ".")));
    assert!(!overview.contains(concat!(".w(", "360.0)")));
    assert!(!overview.contains(concat!(".min_w(", "300.0)")));
    let engine = overview.find("// Hero surface").expect("engine hero panel");
    assert!(overview.contains("overview_metrics_strip(ui, lang)"));
    assert!(!overview.contains("ui.heading(tr(lang, \"引擎\", \"Engine\"))"));
    let stats = overview
        .find("// Full-width quick metrics card")
        .expect("quick stats card");
    let scheduling = overview
        .find("\"调度与网卡\", \"Scheduling & adapters\"")
        .expect("scheduling panel");
    assert!(
        engine < stats && stats < scheduling,
        "overview stack must be engine, quick stats, then scheduling with no removed cards"
    );
    // Overview redesign v3 tokens keep their documented values; card insets
    // were stepped down slightly so content sits closer to card edges while
    // keeping the asymmetric hero rhythm (tighter top, lighter bottom).
    assert_eq!(OVERVIEW_HERO_PADDING_TOP, 10.0);
    assert_eq!(OVERVIEW_HERO_PADDING_X, 18.0);
    assert_eq!(OVERVIEW_HERO_PADDING_BOTTOM, 14.0);
    assert_eq!(OVERVIEW_HERO_PADDING_TOP_COMPACT, 10.0);
    assert_eq!(OVERVIEW_HERO_PADDING_X_COMPACT, 14.0);
    assert_eq!(OVERVIEW_HERO_PADDING_BOTTOM_COMPACT, 12.0);
    assert_eq!(OVERVIEW_HERO_GAP, 16.0);
    assert_eq!(OVERVIEW_HERO_GAP_COMPACT, 12.0);
    assert_eq!(OVERVIEW_HERO_COLUMN_GAP, 28.0);
    assert_eq!(OVERVIEW_HERO_MIN_H, 170.0);
    assert_eq!(OVERVIEW_HERO_RADIUS, 18.0);
    assert_eq!(OVERVIEW_HERO_SHADOW_BLUR, 24.0);
    assert_eq!(OVERVIEW_HERO_SHADOW_OFFSET, 8.0);
    assert_eq!(OVERVIEW_STATUS_SIZE, 26.0);
    assert_eq!(OVERVIEW_STATUS_SIZE_COMPACT, 22.0);
    assert_eq!(OVERVIEW_STATUS_LINE_HEIGHT, 32.0);
    assert_eq!(OVERVIEW_STATUS_LINE_HEIGHT_COMPACT, 28.0);
    assert_eq!(OVERVIEW_STATUS_MODE_SIZE, 15.0);
    assert_eq!(OVERVIEW_STATUS_SUBINFO_GAP, 12.0);
    assert_eq!(OVERVIEW_ENGINE_BUTTON_MIN_WIDTH, 88.0);
    assert_eq!(OVERVIEW_ENGINE_BUTTON_ICON, 16.0);
    assert_eq!(OVERVIEW_START_MODE_WIDTH, 196.0);
    assert_eq!(OVERVIEW_SPEED_COLUMN_WIDTH, 300.0);
    assert_eq!(OVERVIEW_SPEED_VALUE_SIZE, 30.0);
    assert_eq!(OVERVIEW_SPEED_VALUE_SIZE_COMPACT, 24.0);
    assert_eq!(OVERVIEW_SPEED_LABEL_SIZE, 12.0);
    assert_eq!(OVERVIEW_SPEED_UNIT_SIZE, 13.0);
    assert_eq!(OVERVIEW_SPEED_CHART_WIDTH, 300.0);
    assert_eq!(OVERVIEW_SPEED_CHART_WIDTH_COMPACT, 240.0);
    assert_eq!(OVERVIEW_SPEED_CHART_HEIGHT, 64.0);
    assert_eq!(OVERVIEW_SPEED_CHART_HEIGHT_COMPACT, 52.0);
    assert_eq!(OVERVIEW_METRIC_PADDING_X, 18.0);
    assert_eq!(OVERVIEW_METRIC_PADDING_Y, 16.0);
    assert_eq!(OVERVIEW_METRIC_RADIUS, 14.0);
    assert_eq!(OVERVIEW_METRIC_VALUE_SIZE, 30.0);
    assert_eq!(OVERVIEW_METRIC_SUFFIX_SIZE, 14.0);
    assert_eq!(OVERVIEW_METRIC_DIVIDER_H, 40.0);
    assert_eq!(OVERVIEW_CARD_TITLE_SIZE, 16.0);
    assert_eq!(OVERVIEW_SCHEDULING_PADDING, 18.0);
    assert_eq!(OVERVIEW_SCHEDULING_GAP, 12.0);
    assert_eq!(OVERVIEW_SCHEDULING_RADIUS, 16.0);
    assert_eq!(OVERVIEW_SCHEDULING_LIST_MIN_H, 196.0);
    assert_eq!(OVERVIEW_ADAPTER_ROW_PADDING_X, 14.0);
    assert_eq!(OVERVIEW_ADAPTER_ROW_PADDING_Y, 12.0);
    assert_eq!(OVERVIEW_ADAPTER_ROW_RADIUS, 12.0);
    assert_eq!(OVERVIEW_ADAPTER_ROW_GAP, 8.0);
    assert_eq!(OVERVIEW_SLIDER_TWO_COL_WIDTH, 120.0);
    assert_eq!(OVERVIEW_SLIDER_SINGLE_COL_WIDTH, 180.0);
    assert_eq!(OVERVIEW_WEIGHT_VALUE_WIDTH, 30.0);
    assert_eq!(OVERVIEW_WEIGHT_VALUE_SIZE, 13.0);
    assert_eq!(OVERVIEW_CHIP_H, 24.0);
    assert_eq!(OVERVIEW_CHIP_RADIUS, 8.0);
    assert_eq!(OVERVIEW_SURFACE_GAP, 14.0);
    assert_eq!(OVERVIEW_SPEED_CHART_TOP_GAP, 8.0);
    assert!(!crate::test_sources::design_source().contains("OVERVIEW_TRAFFIC_PADDING"));
    assert_eq!(OVERVIEW_STRATEGY_SELECT_WIDTH, 184.0);
    assert_eq!(OVERVIEW_EMPTY_ICON_TILE, 44.0);
}

#[test]
fn stat_strip_tiles_fill_equally_and_divider_uses_hairline() {
    let src = crate::test_sources::design_source();
    let tile = src
        .split("pub(crate) fn stat_tile(")
        .nth(1)
        .expect("stat_tile exists")
        .split("pub(crate) fn stat_strip_divider(")
        .next()
        .expect("divider follows stat_tile");
    let tile_flat = tile.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(tile_flat.contains(
        "ui.column() .w_fill() .items_start() .px(OVERVIEW_METRIC_PADDING_X) .py(OVERVIEW_METRIC_PADDING_Y) .gap(4)"
    ));
    assert!(!tile.contains(".min_w("));
    assert!(!tile.contains(".min_h("));
    assert!(!tile.contains(".rounded("));
    assert!(!tile.contains(".justify_center()"));
    assert!(!tile.contains(".items_center()"));
    assert!(!tile.contains(".text_align(Align::Center)"));
    assert!(!tile.contains("status_dot("));
    assert!(!tile.contains("tone"));
    assert!(tile_flat.contains(
        "ui.text(label.to_string()) .text_size(OVERVIEW_METRIC_LABEL_SIZE) .font_medium() .text_color(t.muted_foreground) .line_height(OVERVIEW_METRIC_LABEL_LINE_HEIGHT) .truncate()"
    ));
    assert!(tile_flat.contains("let (number, suffix) = split_stat_value(&value);"));
    assert!(tile_flat.contains("ui.row().w_fill().items_baseline().gap(3).children(|ui| {"));
    assert!(tile_flat.contains(
        "ui.text(number.to_string()) .text_size(OVERVIEW_METRIC_VALUE_SIZE) .font_semibold() .tabular_nums(true) .text_color(t.foreground) .line_height(OVERVIEW_METRIC_VALUE_LINE_HEIGHT) .truncate()"
    ));
    assert!(tile_flat.contains(
        "if let Some(suffix) = suffix { ui.text(suffix) .text_size(OVERVIEW_METRIC_SUFFIX_SIZE) .font_medium() .text_color(t.muted_foreground) .line_height(OVERVIEW_METRIC_VALUE_LINE_HEIGHT);"
    ));
    assert_eq!(tile.matches(".truncate()").count(), 2);
    assert_eq!(split_stat_value("0 B"), ("0", Some("B".to_string())));
    assert_eq!(split_stat_value("1/1"), ("1", Some("/1".to_string())));
    assert_eq!(split_stat_value("1.0 KB"), ("1.0", Some("KB".to_string())));
    assert_eq!(split_stat_value("—"), ("—", None));
    assert_eq!(split_stat_value("42"), ("42", None));
    let divider = src
        .split("pub(crate) fn stat_strip_divider(")
        .nth(1)
        .expect("stat_strip_divider exists")
        .split("pub(crate) fn notice(")
        .next()
        .expect("notice follows divider");
    assert!(divider.contains("metric_divider(&ui.theme())"));
    assert!(divider.contains(".w(1)"));
    assert!(divider.contains(".h(OVERVIEW_METRIC_DIVIDER_H)"));
    assert!(divider.contains(".rounded_full()"));
    assert!(divider.contains(".bg(color)"));
    assert!(divider.contains(".self_center()"));
    let theme = base_theme(false);
    let hairline = metric_divider(&theme);
    assert!(hairline.a > 0.0 && hairline.a < theme.border_strong.a);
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
    let src = crate::test_sources::design_source();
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
    let main = crate::test_sources::main_source();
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
        ("pages.rs", crate::test_sources::pages_source()),
        (
            "pages_parity.rs",
            crate::test_sources::pages_parity_source(),
        ),
        ("pages_tools.rs", crate::test_sources::pages_tools_source()),
        ("pages_prefs.rs", crate::test_sources::pages_prefs_source()),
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
    assert!(crate::test_sources::pages_tools_source().contains("status_text("));
    assert!(crate::test_sources::pages_source().contains("meta_pair("));
    assert!(crate::test_sources::pages_prefs_source().contains("notice("));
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
    let src = crate::test_sources::design_source();
    for helper in [
        concat!("fn ", "action_row"),
        concat!("fn ", "action_row_end"),
        concat!("fn ", "info_tip"),
        concat!("fn ", "notice_with_detail"),
        concat!("fn ", "notice_with_detail_action"),
        concat!("fn ", "alert_error_action"),
        concat!("fn ", "notice_auto"),
    ] {
        assert!(src.contains(helper), "design.rs is missing {helper}");
    }
}

#[test]
fn ui_buttons_stay_default_height_with_accessible_icon_labels() {
    for (name, source) in [
        ("main.rs", crate::test_sources::main_source()),
        ("util.rs", crate::test_sources::util_source()),
        ("pages.rs", crate::test_sources::pages_source()),
        (
            "pages_parity.rs",
            crate::test_sources::pages_parity_source(),
        ),
        ("pages_tools.rs", crate::test_sources::pages_tools_source()),
        ("pages_prefs.rs", crate::test_sources::pages_prefs_source()),
    ] {
        assert!(
            !source.contains(".small()"),
            "{name} still shrinks action buttons below the 32px control height"
        );
    }
    let util = crate::test_sources::util_source();
    assert!(util.contains(".aria_label(tooltip)"));
    let main = crate::test_sources::main_source();
    assert!(main.contains(".aria_label(label)"));
    assert!(main.contains(".aria_label(max_label)"));
    assert!(main.contains(".aria_label(page.nav_label(lang))"));
    assert!(crate::test_sources::pages_tools_source().contains("notice_with_detail("));
    assert!(crate::test_sources::pages_tools_source().contains("collapsible("));
    assert!(crate::test_sources::pages_prefs_source().contains("notice_with_detail("));
    assert!(crate::test_sources::pages_prefs_source().contains("info_tip("));
    assert!(crate::test_sources::pages_source().contains("notice_with_detail("));
}

#[test]
fn cpui_shell_is_mcp_only_without_legacy_ai_surfaces() {
    let ui_sources = [
        ("main.rs", crate::test_sources::main_source()),
        ("pages.rs", crate::test_sources::pages_source()),
        ("pages_tools.rs", crate::test_sources::pages_tools_source()),
        ("pages_prefs.rs", crate::test_sources::pages_prefs_source()),
        ("util.rs", crate::test_sources::util_source()),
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
    let main = crate::test_sources::main_source();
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
    let tools = crate::test_sources::pages_tools_source();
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
    let util = crate::test_sources::util_source();
    assert!(util.contains("\"mcp\" | \"ai\""));
    assert!(util.contains("| \"assistant\" => Some(Page::Settings)"));
    for field in ["\"default_outbound\"", "\"close_to_tray\""] {
        assert!(main.contains(field), "main.rs settings are missing {field}");
    }
}

#[test]
fn notice_is_flat_and_has_no_alert_card() {
    assert_eq!(NOTICE_RADIUS, 6.0);
    let src = crate::test_sources::design_source();
    assert!(src.contains("pub(crate) fn notice("));
    assert!(!src.contains(concat!("ui.", "alert(")));
    assert!(!src.contains(concat!("ui.", "empty(")));
}

#[test]
fn sidebar_theme_is_translucent_with_capsule_selection() {
    assert_eq!(SIDEBAR_ITEM_HEIGHT, 44.0);
    let design = crate::test_sources::design_source();
    let theme_src = design
        .split("pub(crate) fn sidebar_theme(")
        .nth(1)
        .expect("sidebar_theme exists")
        .split("pub(crate) fn status_dot(")
        .next()
        .expect("status_dot follows sidebar_theme");
    assert!(theme_src.contains("chrome.row_height = SIDEBAR_ITEM_HEIGHT;"));
    assert!(theme_src.contains("chrome.radius_sm = (SIDEBAR_ITEM_HEIGHT * 0.5).round();"));
    for dark in [false, true] {
        let theme = base_theme(dark);
        let chrome = sidebar_theme(&theme);
        assert!(SIDEBAR_ITEM_HEIGHT > theme.row_height);
        assert!(chrome.surface.a < theme.surface.a);
        assert!((0.55..=0.86).contains(&chrome.surface.a));
        assert_eq!(chrome.row_height, SIDEBAR_ITEM_HEIGHT);
        assert_eq!(chrome.radius_sm, (SIDEBAR_ITEM_HEIGHT * 0.5).round());
        assert!(chrome.radius_sm >= SIDEBAR_ITEM_HEIGHT * 0.5 - 0.01);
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
        ("pages.rs", crate::test_sources::pages_source()),
        (
            "pages_parity.rs",
            crate::test_sources::pages_parity_source(),
        ),
        ("pages_prefs.rs", crate::test_sources::pages_prefs_source()),
        ("pages_tools.rs", crate::test_sources::pages_tools_source()),
        ("main.rs", crate::test_sources::main_source()),
    ] {
        assert!(!source.contains("ui.card()"), "{name} still uses ui.card()");
        for shadow in [".shadow_sm()", ".shadow_md()", ".shadow_lg()"] {
            assert!(
                !source.contains(shadow),
                "{name} still applies {shadow} on grouped page regions"
            );
        }
    }
    assert!(crate::test_sources::design_source().contains("fn group_surface"));
}

#[test]
fn pages_have_localized_labels() {
    for page in Page::ALL {
        assert!(!page.label(Lang::Zh).is_empty());
        assert!(!page.label(Lang::En).is_empty());
    }
    assert_eq!(Page::Dns.label(Lang::Zh), "域名解析");
    assert_eq!(Page::Connections.label(Lang::En), "Active Connections");
}

#[test]
fn page_header_shows_only_main_title_and_actions() {
    let src = crate::test_sources::design_source();
    let header = src
        .split("pub(crate) fn page_header_with(")
        .nth(1)
        .expect("page_header_with exists")
        .split("/// Quiet text badge")
        .next()
        .expect("next helper follows page header");
    assert!(!header.contains("ui.icon("));
    assert!(!header.contains("page.icon()"));
    assert!(header.contains("ui.text(page.label(lang))"));
    assert!(header.contains("PAGE_HEADER_TITLE"));
    assert!(!header.contains("page_group"));
    assert!(!header.contains("PAGE_HEADER_SUBTITLE"));
    assert!(!header.contains("subtitle"));
    let production = src.split("#[cfg(test)]").next().expect("production code");
    assert!(!production.contains("page_header_with_copy"));
    assert!(!production.contains("PAGE_HEADER_SUBTITLE"));
    assert!(!production.contains("fn page_group"));
}

#[test]
fn empty_state_keeps_title_visible_and_description_in_tooltip() {
    let src = crate::test_sources::design_source();
    let helper = src
        .split("pub(crate) fn empty_state(")
        .nth(1)
        .expect("empty_state exists")
        .split("fn swatch(")
        .next()
        .expect("next helper follows empty_state");
    assert!(helper.contains("ui.text(title.to_string())"));
    assert!(helper.contains(".tooltip(description.to_string())"));
    assert!(!helper.contains("ui.text(description.to_string())"));
}

#[test]
fn traffic_direction_colors_are_theme_aware_and_distinct() {
    for dark in [false, true] {
        let theme = base_theme(dark);
        let up = traffic_up_color(&theme);
        let down = traffic_down_color(&theme);
        assert_ne!(up, down);
        assert_eq!(up, theme.accent);
        assert_eq!(down, theme.success);
    }
    let light = base_theme(false);
    let dark = base_theme(true);
    assert_ne!(traffic_down_color(&light), traffic_down_color(&dark));
    let mut custom = base_theme(false);
    custom.accent = Color::hex(0xAA3377);
    assert_eq!(traffic_up_color(&custom), Color::hex(0xAA3377));
    assert_ne!(traffic_up_color(&custom), traffic_down_color(&custom));
    custom.accent = custom.success;
    assert_ne!(traffic_up_color(&custom), traffic_down_color(&custom));
}

#[test]
fn appearance_preview_is_single_layer_without_preview_details() {
    let src = crate::test_sources::design_source();
    let preview = src
        .split(concat!("fn ", "appearance_preview_card"))
        .nth(1)
        .expect("appearance_preview_card exists")
        .split("#[cfg(test)]")
        .next()
        .expect("tests follow preview");
    assert!(!preview.contains(concat!("ui.", "collapsible(")));
    assert!(!preview.contains(concat!("预览", "详情")));
    assert!(!preview.contains(concat!("Preview ", "details")));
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
    let src = crate::test_sources::design_source();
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
fn wide_dialogs_cap_to_window_and_dns_cache_list_grows_responsively() {
    assert_eq!(WIDE_DIALOG_WIDTH, 820.0);
    assert_eq!(WIDE_DIALOG_MARGIN, 24.0);
    assert_eq!(WIDE_DIALOG_PADDING, 20.0);
    assert_eq!(WIDE_DIALOG_GAP, 16.0);
    assert_eq!(DNS_CACHE_LIST_MAX_HEIGHT, 500.0);
    assert_eq!(DNS_CACHE_SOURCE_WIDTH, 170.0);
    assert_eq!(DNS_CACHE_TTL_WIDTH, 64.0);
    assert_eq!(wide_dialog_width(1280.0), WIDE_DIALOG_WIDTH);
    assert_eq!(wide_dialog_width(940.0), WIDE_DIALOG_WIDTH);
    assert_eq!(wide_dialog_width(700.0), 652.0);
    assert_eq!(wide_dialog_width(40.0), 0.0);
    assert_eq!(wide_dialog_max_height(820.0), 772.0);
    assert_eq!(wide_dialog_max_height(20.0), 0.0);
    assert_eq!(dns_cache_list_max_height(820.0), DNS_CACHE_LIST_MAX_HEIGHT);
    assert_eq!(dns_cache_list_max_height(700.0), 422.0);
    assert_eq!(dns_cache_list_max_height(620.0), 342.0);
    assert_eq!(dns_cache_list_max_height(300.0), DNS_CACHE_LIST_MIN_HEIGHT);

    let src = crate::test_sources::design_source();
    let helper = src
        .split("pub(crate) fn wide_dialog<R>(")
        .nth(1)
        .expect("wide_dialog exists")
        .split("fn swatch(")
        .next()
        .expect("wide_dialog body");
    for marker in [
        "wide_dialog_width(window_width)",
        "wide_dialog_max_height(window_height)",
        "Place::Fill",
        "Place::Center",
        "take_key(Key::Escape)",
        "children_with_response",
        ".clicked()",
        "IconName::Close",
        "aria_label(close_label)",
        "tooltip(close_label)",
        "max_h((max_height - 2.0).max(0.0))",
        "WIDE_DIALOG_PADDING",
        "WIDE_DIALOG_GAP",
        "shadow(40, 16, shadow)",
        "t.scrim",
        "t.surface",
        "t.border",
        "t.radius_lg",
        "(result, dismissed)",
    ] {
        assert!(helper.contains(marker), "wide_dialog missing {marker}");
    }
    assert!(
        !helper.contains(".dialog("),
        "wide_dialog should reuse CPUI overlay primitives instead of the fixed-width dialog"
    );
}

#[test]
fn polished_pages_use_responsive_helpers() {
    let tools = crate::test_sources::pages_tools_source();
    assert!(tools.contains("health_tun_columns(ui.available_width())"));
    assert!(tools.contains("ui.grid_cols(columns)"));
    assert!(tools.contains("form_row(ui"));
    assert!(tools.contains("split_row(ui"));
    assert!(tools.contains("button_group(ui"));
    let prefs = crate::test_sources::pages_prefs_source();
    assert!(prefs.contains("appearance_material_columns(ui.available_width())"));
    assert!(prefs.contains("settings_switch_columns(ui.available_width())"));
    assert!(prefs.contains(".col_span(2)"));
    let pages = crate::test_sources::pages_source();
    assert!(pages.contains("overview_columns(ui.available_width())"));
    let parity = crate::test_sources::pages_parity_source();
    assert!(parity.contains("form_row(ui"));
    assert!(parity.contains("button_group(ui"));
}

#[test]
fn about_page_has_no_desktop_pet() {
    let prefs = crate::test_sources::pages_prefs_source();
    for banned in ["桌面宠物", "Desktop pet", "Live2D", "live2d"] {
        assert!(
            !prefs.contains(banned),
            "pages_prefs.rs should not mention {banned}"
        );
    }
}

#[test]
fn about_page_removes_official_website_entry() {
    let prefs = crate::test_sources::pages_prefs_source();
    for banned in ["官方网站", "\"Website\"", "about.website"] {
        assert!(
            !prefs.contains(banned),
            "pages_prefs.rs should not contain the official website entry: {banned}"
        );
    }
    assert!(prefs.contains("about.repository"));
    assert!(prefs.contains("about.releases"));
}

#[test]
fn about_page_removes_latest_release_qr_block() {
    let prefs = crate::test_sources::pages_prefs_source();
    for banned in [
        "最新发布",
        "Latest release",
        "draw_qr",
        "about_qr_text_width",
        "ABOUT_QR_SIZE",
    ] {
        assert!(
            !prefs.contains(banned),
            "pages_prefs.rs should not contain the removed latest-release QR block: {banned}"
        );
    }
}
