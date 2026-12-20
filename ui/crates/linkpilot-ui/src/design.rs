//! Unified Fluent-style design tokens and reusable CPUI components.
//!
//! All shell chrome and page surfaces derive their colors, radii, type and
//! spacing from the active CPUI `Theme` (which `appearance::build_theme`
//! derives from the user's appearance settings). These helpers keep layout
//! metrics and composite components in one place so light/dark, accents,
//! reduced motion and 940×620 / 1280×820 layouts stay consistent.

use cpui::{BaseColor, Color, IconName, Theme, Tone, Ui};

use crate::appearance::{build_theme, AppearanceVisual};
use crate::dwm::WindowMaterial;
use crate::util::{tr, Lang, Page};

/// Shell layout tokens (logical pixels).
pub(crate) const TITLE_BAR_HEIGHT: f32 = 44.0;
pub(crate) const SIDEBAR_WIDTH: f32 = 214.0;
pub(crate) const SIDEBAR_COMPACT_WIDTH: f32 = 58.0;
pub(crate) const SIDEBAR_PADDING: f32 = 8.0;
pub(crate) const CONTENT_PADDING: f32 = 22.0;
pub(crate) const CONTENT_GAP: f32 = 14.0;
pub(crate) const PAGE_HEADER_ICON: f32 = 44.0;
pub(crate) const STAT_TILE_MIN_WIDTH: f32 = 160.0;
pub(crate) const KV_LABEL_WIDTH: f32 = 190.0;
pub(crate) const PREVIEW_WIDTH: f32 = 320.0;
pub(crate) const PREVIEW_HEIGHT: f32 = 180.0;

/// High-contrast QR modules stay fixed so codes scan reliably on every theme.
pub(crate) const QR_LIGHT: u32 = 0xffffff;
pub(crate) const QR_DARK: u32 = 0x09090b;
pub(crate) const QR_RADIUS: f32 = 12.0;

/// Baseline Fluent theme used before appearance settings arrive. Matches the
/// default appearance preset so startup does not flash a different palette.
pub(crate) fn base_theme(dark: bool) -> Theme {
    let accent = crate::appearance::resolve_accent_rgb("linkpilot", "");
    let base = if dark { Theme::dark() } else { Theme::light() };
    base.with_base_color(BaseColor::Slate)
        .with_accent(Color::hex(accent))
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

/// Unified page header: accent icon tile, title, subtitle and group chip.
pub(crate) fn page_header(ui: &mut Ui<'_>, lang: Lang, page: Page, subtitle: &str) {
    let t = ui.theme();
    ui.row().w_fill().gap(14).items_center().children(|ui| {
        ui.row()
            .w(PAGE_HEADER_ICON)
            .h(PAGE_HEADER_ICON)
            .items_center()
            .justify_center()
            .rounded_lg()
            .bg(t.accent.alpha(0.12))
            .border(1, t.accent.alpha(0.22))
            .children(|ui| {
                ui.icon(page.icon()).size(22).text_color(t.accent);
            });
        ui.column().w_fill().gap(2).children(|ui| {
            ui.row()
                .w_fill()
                .items_center()
                .gap(8)
                .flex_wrap()
                .children(|ui| {
                    ui.text(page.label(lang)).text_size(21.0).font_semibold();
                    ui.badge(page_group(page, lang)).tone(Tone::Neutral);
                });
            ui.text(subtitle.to_string()).text_sm().muted();
        });
    });
}

/// Card section heading with a subtle accent marker and optional hint.
pub(crate) fn section_header(ui: &mut Ui<'_>, title: &str, hint: Option<&str>) {
    let accent = ui.theme().accent;
    ui.row().w_fill().gap(8).items_start().children(|ui| {
        ui.column().w(3).h(16).rounded_full().bg(accent.alpha(0.75));
        ui.column().w_fill().gap(2).children(|ui| {
            ui.text(title.to_string()).font_semibold();
            if let Some(hint) = hint {
                ui.text(hint.to_string()).text_sm().muted();
            }
        });
    });
}

/// Compact metric tile with semantic icon tone and tabular figures.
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
        .p(14)
        .gap(4)
        .min_w(STAT_TILE_MIN_WIDTH)
        .rounded_lg()
        .bg(t.surface)
        .border(1, t.border)
        .shadow_sm()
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
    ui.row()
        .w_fill()
        .gap(10)
        .items_center()
        .p(12)
        .rounded_md()
        .bg_muted()
        .children(|ui| {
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
/// Native DWM compositing and wallpaper blur are not reproduced; this card
/// previews palette, accent, surfaces, semantic tones and control states.
pub(crate) fn appearance_preview_card(
    ui: &mut Ui<'_>,
    lang: Lang,
    visual: &AppearanceVisual,
    dark: bool,
) {
    let t = build_theme(visual, dark, WindowMaterial::Opaque, false);
    ui.card().w_fill().children(|ui| {
        ui.row().w_fill().items_center().gap(8).flex_wrap().children(|ui| {
            ui.heading(tr(lang, "外观预览卡片", "Appearance preview card"));
            ui.badge(if dark {
                tr(lang, "深色", "Dark")
            } else {
                tr(lang, "浅色", "Light")
            })
            .tone(Tone::Accent);
            ui.badge(format!("#{:06X}", visual.accent_rgb)).tone(Tone::Neutral);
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
                    .rounded_lg()
                    .bg(t.background)
                    .border(1, t.border)
                    .shadow_md()
                    .children(|ui| {
                        ui.row()
                            .w_fill()
                            .h(30)
                            .px(10)
                            .gap(6)
                            .items_center()
                            .bg(t.surface)
                            .children(|ui| {
                                ui.column()
                                    .w(10)
                                    .h(10)
                                    .rounded_full()
                                    .bg(t.accent);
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
                                            ui.column()
                                                .w(8)
                                                .h(8)
                                                .rounded_full()
                                                .bg(t.accent);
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
                            ui.column()
                                .w_fill()
                                .fill()
                                .p(12)
                                .gap(8)
                                .children(|ui| {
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
                                        ui.row()
                                            .px(10)
                                            .py(4)
                                            .rounded_md()
                                            .bg(t.accent)
                                            .children(|ui| {
                                                ui.text(tr(lang, "主操作", "Primary"))
                                                    .text_sm()
                                                    .font_medium()
                                                    .text_color(t.accent_foreground);
                                            });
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
                    ui.row().w_fill().items_center().gap(8).flex_wrap().children(|ui| {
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
    fn base_theme_uses_unified_fluent_tokens() {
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
        assert!(light.background.r > dark.background.r);
        assert!(dark.background.r < 0.3);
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
