//! Apple/macOS HIG design tokens and reusable CPUI components.
//!
//! All shell chrome and page surfaces derive their colors, radii, type and
//! spacing from the active CPUI `Theme` (which `appearance::build_theme`
//! derives from the user's appearance settings). Grouped inset surfaces,
//! small spaced section titles, hairlines, tabular figures and restrained
//! radii keep light/dark, accents, reduced motion and 940×620 / 1280×820
//! layouts consistent.

use cpui::{Color, IconName, Style, Theme, Tone, Ui};

use crate::appearance::{build_theme, AppearanceVisual};
use crate::dwm::WindowMaterial;
use crate::util::{tr, Lang, Page};

/// Shell layout tokens (logical pixels).
pub(crate) const TITLE_BAR_HEIGHT: f32 = 38.0;
pub(crate) const SIDEBAR_WIDTH: f32 = 214.0;
pub(crate) const SIDEBAR_COMPACT_WIDTH: f32 = 58.0;
pub(crate) const SIDEBAR_PADDING: f32 = 8.0;
pub(crate) const CONTENT_PADDING: f32 = 22.0;
pub(crate) const CONTENT_GAP: f32 = 14.0;
pub(crate) const PAGE_HEADER_ICON: f32 = 24.0;
pub(crate) const STAT_TILE_MIN_WIDTH: f32 = 160.0;
pub(crate) const KV_LABEL_WIDTH: f32 = 190.0;
pub(crate) const PREVIEW_WIDTH: f32 = 320.0;
pub(crate) const PREVIEW_HEIGHT: f32 = 180.0;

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

/// Navigation group label used in the sidebar and page header chip.
pub(crate) fn page_group(page: Page, lang: Lang) -> &'static str {
    match page {
        Page::Overview | Page::Connections | Page::Blocked | Page::Routing | Page::RuleSets => {
            tr(lang, "工作台", "Workspace")
        }
        Page::Diagnostics | Page::Health | Page::Mtu | Page::Nat | Page::Ai => {
            tr(lang, "网络与工具", "Network & Tools")
        }
        Page::Settings | Page::Appearance | Page::About => tr(lang, "应用", "Application"),
    }
}

/// Unified compact page header: accent icon, semibold title, secondary group
/// label and a muted subtitle, without a nested tile or pill.
pub(crate) fn page_header(ui: &mut Ui<'_>, lang: Lang, page: Page, subtitle: &str) {
    let t = ui.theme();
    ui.row().w_fill().gap(10).items_start().children(|ui| {
        ui.icon(page.icon())
            .size(PAGE_HEADER_ICON)
            .text_color(t.accent);
        ui.column().w_fill().gap(2).children(|ui| {
            ui.row()
                .w_fill()
                .items_center()
                .gap(8)
                .flex_wrap()
                .children(|ui| {
                    ui.text(page.label(lang))
                        .text_size(22.0)
                        .font_semibold()
                        .text_color(t.foreground);
                    ui.text(page_group(page, lang))
                        .text_sm()
                        .font_medium()
                        .text_color(t.muted_foreground);
                });
            ui.text(subtitle.to_string()).text_sm().muted();
        });
    });
}

/// Small spaced section title used above grouped inset surfaces.
pub(crate) fn section_header(ui: &mut Ui<'_>, title: &str, hint: Option<&str>) {
    let t = ui.theme();
    ui.column().w_fill().gap(1).children(|ui| {
        ui.text(title.to_string())
            .text_sm()
            .font_semibold()
            .text_color(t.muted_foreground);
        if let Some(hint) = hint {
            ui.text(hint.to_string()).text_sm().muted();
        }
    });
}

/// Grouped inset radius derived from the user's control radius, restrained to
/// the Apple 10–12 px surface range.
pub(crate) fn group_radius(radius: f32) -> f32 {
    (radius * 1.35).clamp(10.0, 12.0)
}

/// Apple-style grouped inset surface. One surface layer per page region with
/// a hairline border, 10–12 px corner radius and no shadow.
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
    let t = ui.theme();
    let style = Style::column()
        .w_fill()
        .p(14)
        .gap(10)
        .bg(t.surface)
        .border(1, t.border)
        .rounded(group_radius(t.radius));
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

/// Flat metric inside an Overview grouped surface, using semantic icon tone
/// and tabular figures without its own nested card background or border.
pub(crate) fn stat_tile(
    ui: &mut Ui<'_>,
    label: &str,
    value: String,
    tone: Tone,
    hint: Option<&str>,
) {
    let t = ui.theme();
    let color = tone_color(&t, tone);
    ui.column()
        .p(2)
        .gap(4)
        .min_w(STAT_TILE_MIN_WIDTH)
        .children(|ui| {
            ui.row().items_center().gap(6).children(|ui| {
                ui.icon(tone_icon(tone)).size(14).text_color(color);
                ui.text(label.to_string()).text_sm().muted();
            });
            ui.text(value)
                .text_size(22.0)
                .font_semibold()
                .tabular_nums(true)
                .text_color(t.foreground);
            if let Some(hint) = hint {
                ui.text(hint.to_string()).text_sm().muted().truncate();
            }
        });
}

pub(crate) fn alert_error(
    ui: &mut Ui<'_>,
    lang: Lang,
    title_zh: &'static str,
    title_en: &'static str,
    error: &str,
) {
    ui.alert(error.to_string())
        .title(tr(lang, title_zh, title_en))
        .danger();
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

pub(crate) fn empty_state(ui: &mut Ui<'_>, icon: IconName, title: &str, description: &str) {
    ui.empty(title.to_string())
        .icon(icon)
        .description(description.to_string());
}

fn swatch(ui: &mut Ui<'_>, label: &str, color: Color) {
    let t = ui.theme();
    ui.column().gap(4).children(|ui| {
        ui.column()
            .w(42)
            .h(28)
            .rounded_md()
            .bg(color)
            .border(1, t.border_strong.alpha(0.55));
        ui.text(label.to_string()).text_sm().muted();
    });
}

/// Approximate appearance preview driven by the unsaved draft settings.
/// Native DWM compositing and wallpaper blur are not reproduced; this single
/// grouped surface previews palette, accent, semantic tones and control states.
pub(crate) fn appearance_preview_card(
    ui: &mut Ui<'_>,
    lang: Lang,
    visual: &AppearanceVisual,
    dark: bool,
) {
    let t = build_theme(visual, dark, WindowMaterial::Opaque, false);
    group_surface(ui, |ui| {
        ui.row()
            .w_fill()
            .items_center()
            .gap(8)
            .flex_wrap()
            .children(|ui| {
                ui.heading(tr(lang, "外观预览", "Appearance preview"));
                ui.badge(if dark {
                    tr(lang, "深色", "Dark")
                } else {
                    tr(lang, "浅色", "Light")
                })
                .tone(Tone::Accent);
                ui.badge(format!("#{:06X}", visual.accent_rgb))
                    .tone(Tone::Neutral);
                ui.badge(format!(
                    "{} · {:.0}px",
                    visual.material.as_str(),
                    visual.radius
                ))
                .tone(Tone::Neutral);
            });
        ui.text(tr(
            lang,
            "近似预览：展示强调色、语义色、圆角与控件状态；DWM 材质合成与壁纸模糊仍以实际窗口为准。",
            "Approximate preview of accent, semantic tones, radii and control states; native DWM compositing and wallpaper blur still follow the real window.",
        ))
        .text_sm()
        .muted();
        ui.row()
            .w_fill()
            .gap(14)
            .items_start()
            .flex_wrap()
            .children(|ui| {
                ui.column()
                    .w(PREVIEW_WIDTH)
                    .h(PREVIEW_HEIGHT)
                    .rounded(10)
                    .bg(t.background)
                    .children(|ui| {
                        ui.row()
                            .w_fill()
                            .h(30)
                            .px(10)
                            .gap(6)
                            .items_center()
                            .bg(t.surface)
                            .children(|ui| {
                                ui.column().w(10).h(10).rounded_full().bg(t.accent);
                                ui.text("LinkPilot")
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(t.foreground);
                                ui.spacer();
                                for _ in 0..3 {
                                    ui.column()
                                        .w(8)
                                        .h(8)
                                        .rounded_full()
                                        .bg(t.muted_foreground.alpha(0.45));
                                }
                            });
                        ui.row().w_fill().fill().children(|ui| {
                            ui.column()
                                .w(86)
                                .h_fill()
                                .p(8)
                                .gap(6)
                                .bg(t.surface)
                                .children(|ui| {
                                    ui.row()
                                        .w_fill()
                                        .p(6)
                                        .gap(6)
                                        .items_center()
                                        .rounded_md()
                                        .bg(t.accent.alpha(0.16))
                                        .children(|ui| {
                                            ui.column().w(8).h(8).rounded_full().bg(t.accent);
                                            ui.column()
                                                .w(38)
                                                .h(6)
                                                .rounded_full()
                                                .bg(t.accent.alpha(0.7));
                                        });
                                    for width in [48.0f32, 40.0, 44.0] {
                                        ui.column()
                                            .w(width)
                                            .h(6)
                                            .rounded_full()
                                            .bg(t.muted_foreground.alpha(0.35));
                                    }
                                });
                            ui.column().w_fill().fill().p(12).gap(8).children(|ui| {
                                ui.text(tr(lang, "引擎与连接", "Engine & connections"))
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(t.foreground);
                                for width in [150.0f32, 120.0] {
                                    ui.column()
                                        .w(width)
                                        .h(6)
                                        .rounded_full()
                                        .bg(t.muted_foreground.alpha(0.3));
                                }
                                ui.row().gap(6).items_center().children(|ui| {
                                    ui.row().px(10).py(4).rounded_md().bg(t.accent).children(
                                        |ui| {
                                            ui.text(tr(lang, "主操作", "Primary"))
                                                .text_sm()
                                                .font_medium()
                                                .text_color(t.accent_foreground);
                                        },
                                    );
                                    ui.row()
                                        .px(10)
                                        .py(4)
                                        .rounded_md()
                                        .border(1, t.border_strong)
                                        .children(|ui| {
                                            ui.text(tr(lang, "次操作", "Outline"))
                                                .text_sm()
                                                .text_color(t.foreground);
                                        });
                                });
                                ui.row().gap(6).flex_wrap().children(|ui| {
                                    ui.badge(tr(lang, "运行中", "Running")).success();
                                    ui.badge(tr(lang, "注意", "Warning")).warning();
                                    ui.badge(tr(lang, "错误", "Error")).danger();
                                });
                            });
                        });
                    });
                ui.column().w_fill().min_w(280.0).gap(10).children(|ui| {
                    ui.row().w_fill().gap(8).flex_wrap().children(|ui| {
                        swatch(ui, tr(lang, "强调色", "Accent"), t.accent);
                        swatch(ui, tr(lang, "成功", "Success"), t.success);
                        swatch(ui, tr(lang, "警告", "Warning"), t.warning);
                        swatch(ui, tr(lang, "危险", "Danger"), t.danger);
                        swatch(ui, tr(lang, "表面", "Surface"), t.surface);
                        swatch(ui, tr(lang, "边框", "Border"), t.border_strong);
                    });
                    ui.separator();
                    ui.text(tr(
                        lang,
                        "界面字体 Aa · 正文与说明文字 · 等宽路径 C:\\LinkPilot",
                        "Interface Aa · body and caption text · mono path C:\\LinkPilot",
                    ))
                    .text_sm()
                    .text_color(t.foreground);
                    ui.row()
                        .w_fill()
                        .items_center()
                        .gap(8)
                        .flex_wrap()
                        .children(|ui| {
                            ui.badge(tr(lang, "焦点环", "Focus ring")).primary();
                            ui.text(format!(
                                "{} {:.0} · {} {:.1} · {} {:.0}",
                                tr(lang, "圆角", "radius"),
                                t.radius,
                                tr(lang, "间距", "spacing"),
                                t.spacing,
                                tr(lang, "字号", "font"),
                                t.font_size
                            ))
                            .text_sm()
                            .mono()
                            .muted();
                        });
                });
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
        assert_eq!(group_radius(4.0), 10.0);
        assert!((group_radius(8.0) - 10.8).abs() < 1e-4);
        assert_eq!(group_radius(10.0), 12.0);
        assert_eq!(group_radius(14.0), 12.0);
        assert_eq!(TITLE_BAR_HEIGHT, 38.0);
        assert_eq!(PAGE_HEADER_ICON, 24.0);
        assert_eq!(STAT_TILE_MIN_WIDTH, 160.0);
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
    }

    #[test]
    fn qr_constants_keep_contrast() {
        let light = Color::hex(QR_LIGHT);
        let dark = Color::hex(QR_DARK);
        assert!(light.r > 0.99 && light.g > 0.99 && light.b > 0.99);
        assert!(dark.r < 0.06 && dark.g < 0.06 && dark.b < 0.06);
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
}
