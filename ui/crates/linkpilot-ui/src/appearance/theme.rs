//! CPUI theme derivation from resolved appearance values.

use cpui::{Color, Theme};

use crate::dwm::WindowMaterial;

use super::model::{AppearanceVisual, PanelMaterial};

/// Effective panel opacity: solid panels are opaque; blurred panels get a
/// readable floor over busy wallpapers while respecting user opacity up to
/// 0.96.
pub fn effective_panel_alpha(
    panel_material: PanelMaterial,
    panel_opacity: f32,
    wallpaper_active: bool,
    translucent_dwm: bool,
) -> f32 {
    match panel_material {
        PanelMaterial::Solid => 1.0,
        PanelMaterial::Blur => {
            let floor = if wallpaper_active {
                0.62
            } else if translucent_dwm {
                0.58
            } else {
                0.78
            };
            panel_opacity.clamp(0.0, 1.0).max(floor).min(0.96)
        }
    }
}

/// Applies the Apple/macOS HIG grouped palette to a CPUI base theme while
/// preserving the user's accent. Light mode uses a system-grouped background
/// with white inset surfaces; dark mode uses elevated graphite surfaces.
/// Semantic colors keep badge, alert and destructive controls readable.
pub(crate) fn apple_palette(base: Theme, accent: Color) -> Theme {
    let dark = base.is_dark();
    let background = if dark {
        Color::hex(0x1C1C1E)
    } else {
        Color::hex(0xF2F2F7)
    };
    let foreground = if dark {
        Color::hex(0xF5F5F7)
    } else {
        Color::hex(0x1D1D1F)
    };
    let surface = if dark {
        Color::hex(0x2C2C2E)
    } else {
        Color::hex(0xFFFFFF)
    };
    let muted = if dark {
        Color::hex(0x3A3A3C)
    } else {
        Color::hex(0xE5E5EA)
    };
    let muted_foreground = if dark {
        Color::hex(0x98989D)
    } else {
        Color::hex(0x6E6E73)
    };
    // Opaque near-hairlines keep the existing translucent-panel alpha rules
    // exact while still reading as subtle separators on grouped surfaces.
    let border = if dark {
        Color::hex(0x3E3E42)
    } else {
        Color::hex(0xD8D8DD)
    };
    let border_strong = if dark {
        Color::hex(0x58585D)
    } else {
        Color::hex(0xC6C6CC)
    };
    let secondary = if dark {
        Color::hex(0x3A3A3C).mix(accent, 0.22)
    } else {
        Color::hex(0xE9E9EE).mix(accent, 0.12)
    };
    let danger = if dark {
        Color::hex(0xFF453A)
    } else {
        Color::hex(0xD70015)
    };
    let danger_foreground = if dark {
        Color::hex(0x000000)
    } else {
        Color::hex(0xFFFFFF)
    };
    let (danger_hover, danger_active) = if dark {
        (
            danger.mix(Color::hex(0xFFFFFF), 0.14),
            danger.mix(Color::hex(0x000000), 0.14),
        )
    } else {
        (
            danger.mix(Color::hex(0x000000), 0.12),
            danger.mix(Color::hex(0x000000), 0.24),
        )
    };
    let success = if dark {
        Color::hex(0x30D158)
    } else {
        Color::hex(0x1F7A34)
    };
    let success_foreground = if dark {
        Color::hex(0x062E12)
    } else {
        Color::hex(0xFFFFFF)
    };
    let warning = if dark {
        Color::hex(0xFF9F0A)
    } else {
        Color::hex(0xB25000)
    };
    let warning_foreground = if dark {
        Color::hex(0x2E1B00)
    } else {
        Color::hex(0xFFFFFF)
    };
    let palette = Theme {
        background,
        foreground,
        surface,
        muted,
        muted_foreground,
        border,
        border_strong,
        secondary,
        secondary_foreground: foreground,
        danger,
        danger_hover,
        danger_active,
        danger_foreground,
        success,
        success_foreground,
        warning,
        warning_foreground,
        ring: accent.alpha(if dark { 0.48 } else { 0.32 }),
        shadow: Color::hex(0x000000).alpha(if dark { 0.32 } else { 0.08 }),
        scrim: Color::hex(0x000000).alpha(if dark { 0.55 } else { 0.28 }),
        tooltip: if dark {
            Color::hex(0xF5F5F7)
        } else {
            Color::hex(0x1D1D1F)
        },
        tooltip_foreground: if dark {
            Color::hex(0x1D1D1F)
        } else {
            Color::hex(0xF5F5F7)
        },
        selection: accent.alpha(if dark { 0.36 } else { 0.22 }),
        control_height: crate::design::CONTROL_HEIGHT,
        control_height_sm: crate::design::TITLE_BAR_BUTTON - 2.0,
        ..base
    };
    palette.with_accent(accent)
}

/// Builds the CPUI light/dark themes from the appearance settings.
pub fn build_theme(
    visual: &AppearanceVisual,
    dark: bool,
    effective_material: WindowMaterial,
    wallpaper_active: bool,
) -> Theme {
    let base = if dark { Theme::dark() } else { Theme::light() };
    let accent = Color::hex(visual.accent_rgb);
    let palette = apple_palette(base, accent);
    let mut theme = palette.with_radius(visual.radius).with_font_size(14.0);
    if matches!(visual.motion.as_str(), "off" | "reduced") {
        theme.motion = 0.0;
    }
    let translucent_dwm = effective_material.is_translucent() && !wallpaper_active;
    if translucent_dwm {
        // A tiny non-zero alpha keeps hit-testing on every pixel while DWM
        // paints the requested backdrop behind the client area.
        theme.background = palette.background.alpha(0.02);
    } else {
        theme.background = palette.background;
    }
    let alpha = effective_panel_alpha(
        visual.panel_material,
        visual.panel_opacity,
        wallpaper_active,
        translucent_dwm,
    );
    if visual.panel_material == PanelMaterial::Blur {
        theme.surface = palette.surface.alpha(alpha);
        theme.muted = palette.muted.alpha((alpha * 0.78).clamp(0.35, 0.9));
        theme.border = palette.border.alpha(0.58);
        theme.border_strong = palette.border_strong.alpha(0.72);
        theme.secondary = palette.secondary.alpha((alpha * 0.85).clamp(0.4, 0.95));
        // Re-derive accent-derived colors after alpha adjustments.
        theme = theme.with_accent(accent);
    }
    theme
}

/// Background color (RGB) used as the opaque base beneath wallpapers and for
/// fallback gradients.
pub fn theme_base_rgb(dark: bool) -> [u8; 3] {
    if dark {
        [0x1C, 0x1C, 0x1E]
    } else {
        [0xF2, 0xF2, 0xF7]
    }
}
