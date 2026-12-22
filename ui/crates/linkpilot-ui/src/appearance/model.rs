//! Appearance form/visual model parsing and derived appearance fields.

use serde_json::Value;

use crate::dwm::WindowMaterial;

pub const APPEARANCE_PRESETS: [(&str, u32); 6] = [
    ("system", 0x0F6CBD),
    ("linkpilot", 0x1677D2),
    ("cyan", 0x087E8B),
    ("purple", 0x7455C3),
    ("orange", 0xB95C18),
    ("green", 0x2E7D59),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppearanceMode {
    System,
    Light,
    Dark,
}

impl AppearanceMode {
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "light" => Self::Light,
            "dark" => Self::Dark,
            _ => Self::System,
        }
    }

    pub fn resolve_dark(self, manual_dark: bool) -> bool {
        match self {
            Self::Light => false,
            Self::Dark => true,
            Self::System => manual_dark,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelMaterial {
    Blur,
    Solid,
}

impl PanelMaterial {
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "solid" | "opaque" => Self::Solid,
            _ => Self::Blur,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Blur => "blur",
            Self::Solid => "solid",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackgroundSource {
    System,
    Builtin,
    Local,
    Solid,
    Gradient,
}

impl BackgroundSource {
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "builtin" => Self::Builtin,
            "local" => Self::Local,
            "solid" => Self::Solid,
            "gradient" => Self::Gradient,
            _ => Self::System,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Builtin => "builtin",
            Self::Local => "local",
            Self::Solid => "solid",
            Self::Gradient => "gradient",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackgroundScale {
    Cover,
    Contain,
    Fill,
}

impl BackgroundScale {
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "contain" => Self::Contain,
            "fill" => Self::Fill,
            _ => Self::Cover,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackgroundAlignment {
    Center,
    Top,
    Bottom,
    Left,
    Right,
}

impl BackgroundAlignment {
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "top" => Self::Top,
            "bottom" => Self::Bottom,
            "left" => Self::Left,
            "right" => Self::Right,
            _ => Self::Center,
        }
    }

    pub fn factors(self) -> (f32, f32) {
        match self {
            Self::Center => (0.5, 0.5),
            Self::Top => (0.5, 0.0),
            Self::Bottom => (0.5, 1.0),
            Self::Left => (0.0, 0.5),
            Self::Right => (1.0, 0.5),
        }
    }
}

/// Fully resolved visual settings used to build themes, DWM plans and the
/// cached wallpaper bitmap.
#[derive(Clone, Debug, PartialEq)]
pub struct AppearanceVisual {
    pub mode: AppearanceMode,
    pub material: WindowMaterial,
    pub panel_material: PanelMaterial,
    /// 0..1 fraction from `panelOpacity` (Wails 0-100). Aliases
    /// `surfaceOpacity` accepted.
    pub panel_opacity: f32,
    /// CSS-like blur radius in logical pixels from `panelBlur`/`blurRadius`.
    pub panel_blur: f32,
    pub panel_saturation: f32,
    pub accent_rgb: u32,
    pub accent_preset: String,
    pub custom_accent: String,
    pub background_source: BackgroundSource,
    pub builtin_background: String,
    pub solid_background_rgb: u32,
    pub gradient_colors: Vec<u32>,
    pub background_overlay: f32,
    pub background_blur: f32,
    pub background_brightness: f32,
    pub background_saturation: f32,
    pub background_contrast: f32,
    pub background_scale: BackgroundScale,
    pub background_alignment: BackgroundAlignment,
    pub radius: f32,
    pub motion: String,
    pub wallpaper_path: Option<String>,
    pub wallpaper_url: Option<String>,
    pub wallpaper_sha: Option<String>,
}

fn json_number(value: &Value, key: &str) -> Option<f32> {
    match value.get(key) {
        Some(Value::Number(number)) => number.as_f64().map(|n| n as f32),
        Some(Value::String(text)) => text.trim().parse::<f32>().ok(),
        _ => None,
    }
}

fn json_string(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(|text| text.trim().to_string())
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.filter(|text| !text.is_empty())
}

/// Compact cache-key token for a local background URL. Data URLs can be many
/// megabytes; never clone or hash the whole payload in the per-frame key.
pub fn background_url_token(url: &str) -> String {
    let trimmed = url.trim();
    if trimmed.starts_with("data:") {
        let bytes = trimmed.as_bytes();
        let head = &bytes[..bytes.len().min(64)];
        let tail = &bytes[bytes.len().saturating_sub(24)..];
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        for byte in head.iter().chain(tail.iter()) {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        format!("data-url[{}:{hash:016x}]", bytes.len())
    } else {
        trimmed.to_string()
    }
}

/// Parses `#RRGGBB` into a 24-bit RGB value.
pub fn parse_hex_color(value: &str) -> Option<u32> {
    let trimmed = value.trim();
    let hex = trimmed.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok()
}

/// Resolves the accent color from a Wails preset id and custom hex value.
pub fn resolve_accent_rgb(preset: &str, custom: &str) -> u32 {
    let key = preset.trim().to_ascii_lowercase();
    if key == "custom" {
        return parse_hex_color(custom).unwrap_or(0x1677D2);
    }
    APPEARANCE_PRESETS
        .iter()
        .find(|(name, _)| *name == key)
        .map(|(_, rgb)| *rgb)
        .unwrap_or(0x1677D2)
}

/// Extracts every `#RRGGBB` color token from a CSS gradient string.
pub fn parse_gradient_colors(text: &str) -> Vec<u32> {
    let bytes = text.as_bytes();
    let mut colors = Vec::new();
    let mut index = 0usize;
    while index + 7 <= bytes.len() {
        if bytes[index] == b'#' {
            let candidate = &text[index + 1..index + 7];
            if candidate.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                if let Ok(rgb) = u32::from_str_radix(candidate, 16) {
                    colors.push(rgb);
                }
                index += 7;
                continue;
            }
        }
        index += 1;
    }
    colors
}

impl AppearanceVisual {
    /// Parses the persisted appearance settings object. Missing or malformed
    /// fields fall back to Wails' default appearance preset values.
    pub fn from_value(value: &Value, background_sha: Option<&str>) -> Self {
        let accent_preset =
            json_string(value, "accentPreset").unwrap_or_else(|| "linkpilot".into());
        let custom_accent = json_string(value, "customAccent").unwrap_or_else(|| "#1677D2".into());
        let accent_rgb = resolve_accent_rgb(&accent_preset, &custom_accent);
        let material =
            WindowMaterial::parse(&json_string(value, "material").unwrap_or_else(|| "mica".into()));
        let panel_material = PanelMaterial::parse(
            &json_string(value, "panelMaterial").unwrap_or_else(|| "blur".into()),
        );
        let panel_opacity = if let Some(raw) = json_number(value, "panelOpacity") {
            (raw / 100.0).clamp(0.0, 1.0)
        } else if let Some(raw) = json_number(value, "surfaceOpacity") {
            if raw <= 1.0 {
                raw.clamp(0.0, 1.0)
            } else {
                (raw / 100.0).clamp(0.0, 1.0)
            }
        } else {
            0.50
        };
        let panel_blur = json_number(value, "panelBlur")
            .or_else(|| json_number(value, "blurRadius"))
            .unwrap_or(20.0)
            .clamp(0.0, 64.0);
        let gradient_colors = json_string(value, "gradientBackground")
            .map(|text| parse_gradient_colors(&text))
            .filter(|colors| colors.len() >= 2)
            .unwrap_or_else(|| vec![0xCBD8E2, 0xE9E3DA, 0xC7D9E4]);
        Self {
            mode: AppearanceMode::parse(
                &json_string(value, "mode").unwrap_or_else(|| "system".into()),
            ),
            material,
            panel_material,
            panel_opacity,
            panel_blur,
            panel_saturation: json_number(value, "panelSaturation")
                .unwrap_or(118.0)
                .clamp(0.0, 200.0),
            accent_rgb,
            accent_preset,
            custom_accent,
            background_source: BackgroundSource::parse(
                &json_string(value, "backgroundSource").unwrap_or_else(|| "system".into()),
            ),
            builtin_background: json_string(value, "builtinBackground")
                .unwrap_or_else(|| "soft-dots".into()),
            solid_background_rgb: json_string(value, "solidBackground")
                .and_then(|text| parse_hex_color(&text))
                .unwrap_or(0xDCE4EA),
            gradient_colors,
            background_overlay: json_number(value, "backgroundOverlay")
                .unwrap_or(26.0)
                .clamp(0.0, 100.0),
            background_blur: json_number(value, "backgroundBlur")
                .unwrap_or(0.0)
                .clamp(0.0, 64.0),
            background_brightness: json_number(value, "backgroundBrightness")
                .unwrap_or(100.0)
                .clamp(50.0, 150.0),
            background_saturation: json_number(value, "backgroundSaturation")
                .unwrap_or(94.0)
                .clamp(0.0, 200.0),
            background_contrast: json_number(value, "backgroundContrast")
                .unwrap_or(100.0)
                .clamp(50.0, 150.0),
            background_scale: BackgroundScale::parse(
                &json_string(value, "backgroundScale").unwrap_or_else(|| "cover".into()),
            ),
            background_alignment: BackgroundAlignment::parse(
                &json_string(value, "backgroundAlignment").unwrap_or_else(|| "center".into()),
            ),
            radius: json_number(value, "radius").unwrap_or(8.0).clamp(0.0, 32.0),
            motion: json_string(value, "motion").unwrap_or_else(|| "standard".into()),
            wallpaper_path: non_empty(json_string(value, "localBackgroundPath")),
            wallpaper_url: non_empty(json_string(value, "localBackgroundUrl"))
                .map(|url| background_url_token(&url)),
            wallpaper_sha: background_sha
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(str::to_string),
        }
    }

    /// Whether the selected background is rendered from image / procedural
    /// pixels behind the UI (as opposed to relying only on the DWM backdrop).
    pub fn has_wallpaper_layer(&self) -> bool {
        !matches!(self.background_source, BackgroundSource::System)
    }

    pub fn effective_dark(&self, manual_dark: bool) -> bool {
        self.mode.resolve_dark(manual_dark)
    }

    /// Effective wallpaper blur in physical pixels for the CPU frost
    /// approximation. Panel blur also blurs the wallpaper backdrop because
    /// CPUI 0.4.0 has no per-panel GPU backdrop blur pass.
    pub fn effective_wallpaper_blur_px(&self, scale_factor: f32) -> u32 {
        let scale = if scale_factor.is_finite() {
            scale_factor.clamp(0.75, 2.5)
        } else {
            1.0
        };
        let logical = match self.panel_material {
            PanelMaterial::Blur => (self.panel_blur * 0.65 + self.background_blur).clamp(0.0, 48.0),
            PanelMaterial::Solid => self.background_blur.clamp(0.0, 48.0),
        };
        (logical * scale).round().clamp(0.0, 64.0) as u32
    }

    /// Cache key for the rendered wallpaper bitmap.
    pub fn background_key(
        &self,
        width: u32,
        height: u32,
        dark: bool,
        effective_material: WindowMaterial,
    ) -> String {
        format!(
            "{width}x{height}|dark={dark}|effective={}|{:?}",
            effective_material.as_str(),
            self
        )
    }
}
