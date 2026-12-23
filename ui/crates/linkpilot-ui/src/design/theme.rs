//! Theme derivation and semantic color helpers.

use cpui::{Color, Gradient, IconName, Theme, Tone};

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

/// Theme-aware accent for upstream (上行 / Up) traffic values and labels.
pub(crate) fn traffic_up_color(theme: &Theme) -> Color {
    theme.accent
}

/// Theme-aware accent for downstream (下行 / Down) traffic values and labels.
/// Falls back to the warning accent only if a custom accent collides with the
/// success token so the two directions always stay visually distinct.
pub(crate) fn traffic_down_color(theme: &Theme) -> Color {
    if theme.accent == theme.success {
        theme.warning
    } else {
        theme.success
    }
}

pub(crate) fn tone_icon(tone: Tone) -> IconName {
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

/// Focal Overview hero surface: an accent-tinted top glow fading through a
/// lighter midpoint into the plain card surface, preserving surface alpha for
/// translucent blur panels.
pub(crate) fn hero_surface_gradient(theme: &Theme) -> Gradient {
    let dark = theme.is_dark();
    let top = surface_tint(theme, theme.accent, if dark { 0.16 } else { 0.085 });
    let mid = surface_tint(theme, theme.accent, if dark { 0.07 } else { 0.035 });
    Gradient::linear(180.0, top, theme.surface)
        .via(mid)
        .via_at(0.50)
}

/// Accent-tinted hairline border around the Overview hero.
pub(crate) fn hero_stroke(theme: &Theme) -> Color {
    theme
        .accent
        .alpha(if theme.is_dark() { 0.42 } else { 0.24 })
}

/// Strongest ambient shadow in the page hierarchy, reserved for the hero.
pub(crate) fn hero_shadow(theme: &Theme) -> Color {
    theme
        .shadow
        .alpha(if theme.is_dark() { 0.36 } else { 0.10 })
}

/// Quiet flat inset track used by the Overview metrics strip.
pub(crate) fn metric_strip_bg(theme: &Theme) -> Color {
    theme
        .surface
        .mix(theme.background, if theme.is_dark() { 0.35 } else { 0.55 })
        .alpha(theme.surface.a)
}

/// Hairline stroke around the Overview metrics strip.
pub(crate) fn metric_strip_stroke(theme: &Theme) -> Color {
    theme
        .border
        .alpha(if theme.is_dark() { 0.45 } else { 0.55 })
}

/// Vertical divider between metrics inside the Overview strip.
pub(crate) fn metric_divider(theme: &Theme) -> Color {
    theme
        .border_strong
        .alpha(if theme.is_dark() { 0.55 } else { 0.60 })
}

/// Restrained neutral work-surface shadow for the Overview scheduling card.
pub(crate) fn scheduling_shadow(theme: &Theme) -> Color {
    theme
        .shadow
        .alpha(if theme.is_dark() { 0.20 } else { 0.05 })
}

/// Adapter row fill: selected rows pick up a light accent tint while
/// unselected rows stay quietly translucent over the card surface.
pub(crate) fn adapter_row_bg(theme: &Theme, selected: bool) -> Color {
    let dark = theme.is_dark();
    if selected {
        theme
            .surface
            .mix(theme.accent, if dark { 0.16 } else { 0.055 })
            .alpha(theme.surface.a)
    } else {
        theme.background.alpha(if dark { 0.40 } else { 0.45 })
    }
}

/// Adapter row hairline: accent-tinted when selected, quiet hairline otherwise.
pub(crate) fn adapter_row_border(theme: &Theme, selected: bool) -> Color {
    let dark = theme.is_dark();
    if selected {
        theme.accent.alpha(if dark { 0.42 } else { 0.22 })
    } else {
        theme.border.alpha(if dark { 0.55 } else { 0.50 })
    }
}

/// Quiet translucent chip background for Overview hero metadata.
pub(crate) fn chip_bg(theme: &Theme) -> Color {
    theme
        .background
        .alpha(if theme.is_dark() { 0.55 } else { 0.70 })
}

/// Soft semantic halo painted behind the hero status dot.
pub(crate) fn status_halo(theme: &Theme, tone: Tone) -> Color {
    let color = if tone == Tone::Neutral {
        theme.muted_foreground
    } else {
        tone_color(theme, tone)
    };
    color.alpha(if theme.is_dark() { 0.22 } else { 0.16 })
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

/// Scoped theme for form rows: CPUI derives medium control height from
/// `control_height`, so scoping it to `FORM_CONTROL_HEIGHT` keeps select,
/// input and button controls in the same row exactly the same height without
/// changing the global 30 px control size used by headers and tabs.
pub(crate) fn form_control_theme(theme: &Theme) -> Theme {
    let mut scoped = *theme;
    scoped.control_height = crate::design::FORM_CONTROL_HEIGHT;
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

/// Scoped theme for modal and confirmation dialogs: panels paint with an
/// opaque surface so the page underneath never shows through, while borders,
/// shadows, radii, the scrim and all other tokens stay unchanged.
pub(crate) fn dialog_theme(theme: &Theme) -> Theme {
    let mut scoped = *theme;
    scoped.surface = theme.surface.alpha(1.0);
    scoped
}
