//! Appearance visual model, CPUI theme derivation and CPU wallpaper pipeline.
//!
//! Pure functions here are unit-tested without a window or backend: parsing
//! Wails-compatible appearance JSON, accent/material/opacity mapping, cover /
//! contain / fill scaling, brightness/contrast/saturation, overlay tint, CPU
//! box blur and opaque compositing. The shell caches the resulting `Bitmap`
//! keyed by appearance revision + window size + blur parameters so the CPU
//! work happens once per save or resize, never per frame.

use std::path::Path;

use cpui::{Bitmap, Color, Theme};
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

// ---------------------------------------------------------------------------
// Pure image pipeline
// ---------------------------------------------------------------------------

/// Decoded non-premultiplied RGBA image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Decodes PNG (through CPUI) or uncompressed 24/32-bit BMP into RGBA.
/// JPEG/WebP are validated and stored by the Go backend but are not decoded by
/// the CPU shell; they return an explicit limitation message.
pub fn decode_image(bytes: &[u8]) -> Result<DecodedImage, String> {
    if bytes.is_empty() {
        return Err("壁纸文件为空".into());
    }
    if bytes.len() > 20 << 20 {
        return Err("壁纸文件超过 20 MiB 限制".into());
    }
    if bytes.len() >= 8 && bytes[..8] == *b"\x89PNG\r\n\x1a\n" {
        let bitmap = Bitmap::from_png(bytes).map_err(|error| format!("PNG 解码失败：{error:?}"))?;
        let (width, height) = bitmap.size();
        return Ok(DecodedImage {
            width,
            height,
            rgba: bitmap.rgba().to_vec(),
        });
    }
    if bytes.len() >= 2 && &bytes[..2] == b"BM" {
        return decode_bmp(bytes);
    }
    if bytes.len() >= 3 && bytes[..3] == [0xff, 0xd8, 0xff] {
        return Err(
            "JPEG 壁纸已由后端保存；CPU 渲染器暂不内置 JPEG 解码，请改用 PNG 或 BMP 作为本地预览"
                .into(),
        );
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Err(
            "WebP 壁纸已由后端保存；CPU 渲染器暂不内置 WebP 解码，请改用 PNG 或 BMP 作为本地预览"
                .into(),
        );
    }
    Err("不支持的壁纸图片格式（支持 PNG/BMP 预览；后端接受 PNG/JPEG/BMP/WebP）".into())
}

fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes([
        *bytes.get(offset)?,
        *bytes.get(offset + 1)?,
    ]))
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes([
        *bytes.get(offset)?,
        *bytes.get(offset + 1)?,
        *bytes.get(offset + 2)?,
        *bytes.get(offset + 3)?,
    ]))
}

fn read_i32(bytes: &[u8], offset: usize) -> Option<i32> {
    read_u32(bytes, offset).map(|value| value as i32)
}

/// Minimal BMP reader for BI_RGB 24/32-bit uncompressed images.
pub fn decode_bmp(bytes: &[u8]) -> Result<DecodedImage, String> {
    if bytes.len() < 54 || &bytes[..2] != b"BM" {
        return Err("BMP 文件头无效".into());
    }
    let pixel_offset = read_u32(bytes, 10).ok_or("BMP 文件头损坏")? as usize;
    let dib_size = read_u32(bytes, 14).ok_or("BMP 文件头损坏")? as usize;
    if dib_size < 40 {
        return Err("BMP 仅支持 BITMAPINFOHEADER 或更新版本".into());
    }
    let width = read_i32(bytes, 18).ok_or("BMP 文件头损坏")?;
    let raw_height = read_i32(bytes, 22).ok_or("BMP 文件头损坏")?;
    let planes = read_u16(bytes, 26).ok_or("BMP 文件头损坏")?;
    let bpp = read_u16(bytes, 28).ok_or("BMP 文件头损坏")?;
    let compression = read_u32(bytes, 30).ok_or("BMP 文件头损坏")?;
    if planes != 1 || (bpp != 24 && bpp != 32) {
        return Err("BMP 仅支持 24/32 位无压缩图像".into());
    }
    if compression != 0 {
        return Err("BMP 仅支持 BI_RGB 无压缩图像".into());
    }
    if width <= 0 || raw_height == 0 || width > 16384 || raw_height.unsigned_abs() > 16384 {
        return Err("BMP 尺寸无效或超过 16384×16384".into());
    }
    let w = width as usize;
    let h = raw_height.unsigned_abs() as usize;
    let top_down = raw_height < 0;
    let bytes_per_pixel = (bpp / 8) as usize;
    let stride = (w * bytes_per_pixel + 3) & !3;
    let needed = pixel_offset
        .checked_add(stride.checked_mul(h).ok_or("BMP 尺寸溢出")?)
        .ok_or("BMP 尺寸溢出")?;
    if needed > bytes.len() {
        return Err("BMP 像素数据不完整".into());
    }
    let mut rgba = vec![255u8; w * h * 4];
    let mut has_alpha = false;
    for y in 0..h {
        let src_row = if top_down { y } else { h - 1 - y };
        let row_start = pixel_offset + src_row * stride;
        let dst_row = y * w * 4;
        for x in 0..w {
            let src = row_start + x * bytes_per_pixel;
            let dst = dst_row + x * 4;
            rgba[dst] = bytes[src + 2];
            rgba[dst + 1] = bytes[src + 1];
            rgba[dst + 2] = bytes[src];
            if bytes_per_pixel == 4 {
                let alpha = bytes[src + 3];
                rgba[dst + 3] = alpha;
                if alpha != 0 {
                    has_alpha = true;
                }
            }
        }
    }
    if bytes_per_pixel == 4 && !has_alpha {
        for pixel in rgba.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
    }
    Ok(DecodedImage {
        width: w as u32,
        height: h as u32,
        rgba,
    })
}

fn sample_bilinear(pixels: &[u8], sw: usize, sh: usize, x: f32, y: f32) -> [u8; 4] {
    let x = x.clamp(0.0, (sw.saturating_sub(1)) as f32);
    let y = y.clamp(0.0, (sh.saturating_sub(1)) as f32);
    let x0 = x.floor() as usize;
    let y0 = y.floor() as usize;
    let x1 = (x0 + 1).min(sw.saturating_sub(1));
    let y1 = (y0 + 1).min(sh.saturating_sub(1));
    let tx = x - x0 as f32;
    let ty = y - y0 as f32;
    let idx = |cx: usize, cy: usize| (cy * sw + cx) * 4;
    let p00 = idx(x0, y0);
    let p10 = idx(x1, y0);
    let p01 = idx(x0, y1);
    let p11 = idx(x1, y1);
    let mut out = [0u8; 4];
    for channel in 0..4 {
        let top = pixels[p00 + channel] as f32 * (1.0 - tx) + pixels[p10 + channel] as f32 * tx;
        let bottom = pixels[p01 + channel] as f32 * (1.0 - tx) + pixels[p11 + channel] as f32 * tx;
        out[channel] = (top * (1.0 - ty) + bottom * ty).round().clamp(0.0, 255.0) as u8;
    }
    out
}

/// Resamples `pixels` (sw×sh RGBA) into dw×dh according to scale mode.
/// `Contain` letterboxes with `fill_rgb`.
#[allow(clippy::too_many_arguments)]
pub fn resample_wallpaper(
    pixels: &[u8],
    sw: u32,
    sh: u32,
    dw: u32,
    dh: u32,
    scale: BackgroundScale,
    alignment: BackgroundAlignment,
    fill_rgb: [u8; 3],
) -> Vec<u8> {
    let (sw, sh, dw, dh) = (sw as usize, sh as usize, dw as usize, dh as usize);
    let mut out = vec![0u8; dw * dh * 4];
    if sw == 0 || sh == 0 || dw == 0 || dh == 0 || pixels.len() != sw * sh * 4 {
        return out;
    }
    let (align_x, align_y) = alignment.factors();
    if scale == BackgroundScale::Contain {
        let scale_factor = (dw as f32 / sw as f32).min(dh as f32 / sh as f32);
        let fit_w = (sw as f32 * scale_factor).max(1.0);
        let fit_h = (sh as f32 * scale_factor).max(1.0);
        let offset_x = ((dw as f32 - fit_w) * align_x).floor() as i32;
        let offset_y = ((dh as f32 - fit_h) * align_y).floor() as i32;
        for y in 0..dh {
            for x in 0..dw {
                let dst = (y * dw + x) * 4;
                let lx = x as f32 - offset_x as f32;
                let ly = y as f32 - offset_y as f32;
                if lx < 0.0 || ly < 0.0 || lx >= fit_w || ly >= fit_h {
                    out[dst] = fill_rgb[0];
                    out[dst + 1] = fill_rgb[1];
                    out[dst + 2] = fill_rgb[2];
                    out[dst + 3] = 255;
                } else {
                    let sx = (lx / fit_w) * sw as f32 - 0.5;
                    let sy = (ly / fit_h) * sh as f32 - 0.5;
                    out[dst..dst + 4].copy_from_slice(&sample_bilinear(pixels, sw, sh, sx, sy));
                }
            }
        }
        return out;
    }
    let (visible_w, visible_h) = match scale {
        BackgroundScale::Fill => (sw as f32, sh as f32),
        BackgroundScale::Cover | BackgroundScale::Contain => {
            let ratio = (dw as f32 / sw as f32).max(dh as f32 / sh as f32);
            (dw as f32 / ratio, dh as f32 / ratio)
        }
    };
    let sx0 = (sw as f32 - visible_w) * align_x;
    let sy0 = (sh as f32 - visible_h) * align_y;
    for y in 0..dh {
        for x in 0..dw {
            let sx = sx0 + (x as f32 + 0.5) / dw as f32 * visible_w - 0.5;
            let sy = sy0 + (y as f32 + 0.5) / dh as f32 * visible_h - 0.5;
            let dst = (y * dw + x) * 4;
            out[dst..dst + 4].copy_from_slice(&sample_bilinear(pixels, sw, sh, sx, sy));
        }
    }
    out
}

/// Composites RGBA pixels over an opaque RGB base, returning all alpha = 255.
pub fn composite_over(pixels: &mut [u8], base_rgb: [u8; 3]) {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let alpha = pixel[3] as f32 / 255.0;
        for channel in 0..3 {
            let value = pixel[channel] as f32 * alpha + base_rgb[channel] as f32 * (1.0 - alpha);
            pixel[channel] = value.round().clamp(0.0, 255.0) as u8;
        }
        pixel[3] = 255;
    }
}

/// Applies brightness, contrast and saturation percentages in place.
pub fn adjust_pixels(
    pixels: &mut [u8],
    brightness_pct: f32,
    contrast_pct: f32,
    saturation_pct: f32,
) {
    let brightness = if brightness_pct.is_finite() {
        brightness_pct / 100.0
    } else {
        1.0
    };
    let contrast = if contrast_pct.is_finite() {
        contrast_pct / 100.0
    } else {
        1.0
    };
    let saturation = if saturation_pct.is_finite() {
        saturation_pct / 100.0
    } else {
        1.0
    };
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let mut rgb = [
            pixel[0] as f32 / 255.0,
            pixel[1] as f32 / 255.0,
            pixel[2] as f32 / 255.0,
        ];
        for value in &mut rgb {
            *value = ((*value * brightness - 0.5) * contrast + 0.5).clamp(0.0, 1.0);
        }
        let luma = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
        for value in &mut rgb {
            *value = (luma + (*value - luma) * saturation).clamp(0.0, 1.0);
        }
        for channel in 0..3 {
            pixel[channel] = (rgb[channel] * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
}

/// Blends RGB toward a tint color by `fraction` (0..1). Alpha is untouched.
pub fn apply_overlay_tint(pixels: &mut [u8], tint_rgb: [u8; 3], fraction: f32) {
    let fraction = if fraction.is_finite() {
        fraction.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if fraction == 0.0 {
        return;
    }
    for pixel in pixels.as_chunks_mut::<4>().0 {
        for channel in 0..3 {
            let value =
                pixel[channel] as f32 * (1.0 - fraction) + tint_rgb[channel] as f32 * fraction;
            pixel[channel] = value.round().clamp(0.0, 255.0) as u8;
        }
    }
}

/// Separable box blur with clamped edges (O(width*height) independent of radius).
pub fn box_blur_rgba(pixels: &[u8], width: u32, height: u32, radius: u32) -> Vec<u8> {
    let (w, h) = (width as usize, height as usize);
    if radius == 0 || w == 0 || h == 0 || pixels.len() != w * h * 4 {
        return pixels.to_vec();
    }
    let r = radius.min(64) as isize;
    let window = (r * 2 + 1) as i64;
    let mut temp = vec![0u8; w * h * 4];
    // Horizontal pass.
    for y in 0..h {
        let row = y * w * 4;
        let mut sum = [0i64; 4];
        for offset in -r..=r {
            let x = offset.clamp(0, w as isize - 1) as usize;
            for channel in 0..4 {
                sum[channel] += pixels[row + x * 4 + channel] as i64;
            }
        }
        for x in 0..w {
            for channel in 0..4 {
                temp[row + x * 4 + channel] = (sum[channel] / window) as u8;
            }
            let out_x = (x as isize - r).clamp(0, w as isize - 1) as usize;
            let in_x = (x as isize + r + 1).clamp(0, w as isize - 1) as usize;
            for channel in 0..4 {
                sum[channel] += pixels[row + in_x * 4 + channel] as i64
                    - pixels[row + out_x * 4 + channel] as i64;
            }
        }
    }
    // Vertical pass.
    let mut out = vec![0u8; w * h * 4];
    for x in 0..w {
        let mut sum = [0i64; 4];
        for offset in -r..=r {
            let y = offset.clamp(0, h as isize - 1) as usize;
            for channel in 0..4 {
                sum[channel] += temp[(y * w + x) * 4 + channel] as i64;
            }
        }
        for y in 0..h {
            let dst = (y * w + x) * 4;
            for channel in 0..4 {
                out[dst + channel] = (sum[channel] / window) as u8;
            }
            let out_y = (y as isize - r).clamp(0, h as isize - 1) as usize;
            let in_y = (y as isize + r + 1).clamp(0, h as isize - 1) as usize;
            for channel in 0..4 {
                sum[channel] += temp[(in_y * w + x) * 4 + channel] as i64
                    - temp[(out_y * w + x) * 4 + channel] as i64;
            }
        }
    }
    out
}

/// Full CPU wallpaper pipeline for a decoded image: scale/crop, opaque
/// composite, brightness/contrast/saturation, overlay tint and frost blur.
#[allow(clippy::too_many_arguments)]
pub fn render_wallpaper(
    image: &DecodedImage,
    dw: u32,
    dh: u32,
    visual: &AppearanceVisual,
    dark: bool,
    scale_factor: f32,
) -> Vec<u8> {
    let base_rgb = theme_base_rgb(dark);
    let mut pixels = resample_wallpaper(
        &image.rgba,
        image.width,
        image.height,
        dw,
        dh,
        visual.background_scale,
        visual.background_alignment,
        base_rgb,
    );
    composite_over(&mut pixels, base_rgb);
    adjust_pixels(
        &mut pixels,
        visual.background_brightness,
        visual.background_contrast,
        visual.background_saturation,
    );
    apply_overlay_tint(&mut pixels, base_rgb, visual.background_overlay / 100.0);
    let blur = visual.effective_wallpaper_blur_px(scale_factor);
    if blur > 0 {
        pixels = box_blur_rgba(&pixels, dw, dh, blur);
    }
    pixels
}

fn mix_rgb(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        (a[0] as f32 * (1.0 - t) + b[0] as f32 * t).round() as u8,
        (a[1] as f32 * (1.0 - t) + b[1] as f32 * t).round() as u8,
        (a[2] as f32 * (1.0 - t) + b[2] as f32 * t).round() as u8,
    ]
}

fn rgb_tuple(value: u32) -> [u8; 3] {
    [
        ((value >> 16) & 0xff) as u8,
        ((value >> 8) & 0xff) as u8,
        (value & 0xff) as u8,
    ]
}

fn gradient_pixel(colors: &[u32], t: f32) -> [u8; 3] {
    if colors.is_empty() {
        return [0x25, 0x63, 0xeb];
    }
    if colors.len() == 1 {
        return rgb_tuple(colors[0]);
    }
    let scaled = t.clamp(0.0, 1.0) * (colors.len() - 1) as f32;
    let index = scaled.floor() as usize;
    let local = scaled - index as f32;
    let a = rgb_tuple(colors[index.min(colors.len() - 1)]);
    let b = rgb_tuple(colors[(index + 1).min(colors.len() - 1)]);
    mix_rgb(a, b, local)
}

/// Procedural opaque wallpapers for system/builtin/solid/gradient sources and
/// the local-format fallback.
pub fn procedural_wallpaper(visual: &AppearanceVisual, dw: u32, dh: u32, dark: bool) -> Vec<u8> {
    let (w, h) = (dw as usize, dh as usize);
    let base = theme_base_rgb(dark);
    let accent = rgb_tuple(visual.accent_rgb);
    let accent_mixed = mix_rgb(base, accent, 0.14);
    let mut pixels = vec![255u8; w * h * 4];
    match visual.background_source {
        BackgroundSource::Solid => {
            let solid = rgb_tuple(visual.solid_background_rgb);
            for pixel in pixels.as_chunks_mut::<4>().0 {
                pixel[..3].copy_from_slice(&solid);
            }
        }
        BackgroundSource::Gradient => {
            for y in 0..h {
                for x in 0..w {
                    let t = (x as f32 / w.max(1) as f32 + y as f32 / h.max(1) as f32) * 0.5;
                    let color = gradient_pixel(&visual.gradient_colors, t);
                    let dst = (y * w + x) * 4;
                    pixels[dst..dst + 3].copy_from_slice(&color);
                }
            }
        }
        BackgroundSource::Builtin | BackgroundSource::System | BackgroundSource::Local => {
            let bloom = visual.builtin_background == "soft-bloom"
                || matches!(
                    visual.background_source,
                    BackgroundSource::System | BackgroundSource::Local
                );
            let cx1 = w as f32 * 0.22;
            let cy1 = h as f32 * 0.18;
            let cx2 = w as f32 * 0.82;
            let cy2 = h as f32 * 0.84;
            let max_dist = ((w * w + h * h) as f32).sqrt().max(1.0);
            for y in 0..h {
                for x in 0..w {
                    let fx = x as f32;
                    let fy = y as f32;
                    let color = if bloom {
                        let d1 = ((fx - cx1).powi(2) + (fy - cy1).powi(2)).sqrt() / max_dist;
                        let d2 = ((fx - cx2).powi(2) + (fy - cy2).powi(2)).sqrt() / max_dist;
                        let glow1 = (1.0 - d1 * 2.2).clamp(0.0, 1.0) * 0.22;
                        let glow2 = (1.0 - d2 * 2.2).clamp(0.0, 1.0) * 0.16;
                        let with_accent = mix_rgb(base, accent_mixed, glow1);
                        mix_rgb(with_accent, accent, glow2)
                    } else {
                        // soft-dots: subtle regular dot grid over the base color.
                        let spacing = 42.0f32;
                        let dx = (fx % spacing) - spacing * 0.5;
                        let dy = (fy % spacing) - spacing * 0.5;
                        let inside = (dx * dx + dy * dy).sqrt() <= 2.4;
                        if inside {
                            mix_rgb(base, accent, 0.18)
                        } else {
                            let t = fx / w as f32 * 0.4 + fy / h as f32 * 0.6;
                            mix_rgb(base, accent_mixed, t * 0.35)
                        }
                    };
                    let dst = (y * w + x) * 4;
                    pixels[dst..dst + 3].copy_from_slice(&color);
                }
            }
        }
    }
    pixels
}

/// Resolves a local wallpaper file path from the stored appearance payload.
/// Returns `Ok(None)` when the path is absent/empty or the file does not
/// exist, and an explanatory error for unreadable/oversized files.
pub fn read_local_wallpaper_file(path: &str) -> Result<Option<Vec<u8>>, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let resolved = Path::new(trimmed);
    let metadata = match std::fs::metadata(resolved) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("读取本地壁纸失败：{error}")),
    };
    if !metadata.is_file() {
        return Err("本地壁纸路径不是普通文件".into());
    }
    if metadata.len() == 0 || metadata.len() > 20 << 20 {
        return Err("本地壁纸为空或超过 20 MiB".into());
    }
    std::fs::read(resolved)
        .map(Some)
        .map_err(|error| format!("读取本地壁纸失败：{error}"))
}

/// Decodes a `data:image/...;base64,...` wallpaper URL into bytes.
pub fn decode_data_url_bytes(url: &str) -> Result<Vec<u8>, String> {
    let trimmed = url.trim();
    let Some((header, payload)) = trimmed.split_once(',') else {
        return Err("本地壁纸不是有效的 data URL".into());
    };
    let header = header.trim().to_ascii_lowercase();
    if !header.starts_with("data:") || !header.ends_with(";base64") {
        return Err("本地壁纸必须使用 base64 data URL".into());
    }
    crate::util::base64_decode(payload)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_rgb(actual: Color, expected: u32) {
        let expected = Color::hex(expected);
        assert!(
            (actual.r - expected.r).abs() < 1e-4
                && (actual.g - expected.g).abs() < 1e-4
                && (actual.b - expected.b).abs() < 1e-4,
            "expected #{expected:?}, got #{actual:?}"
        );
    }

    fn channel(value: f32) -> f32 {
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    }

    fn luminance(color: Color) -> f32 {
        0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b)
    }

    fn contrast(a: Color, b: Color) -> f32 {
        let (la, lb) = (luminance(a), luminance(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }

    fn test_visual(update: impl FnOnce(&mut Value)) -> AppearanceVisual {
        let mut value = serde_json::json!({
            "presetId": "windows-mica",
            "mode": "system",
            "material": "mica",
            "panelMaterial": "blur",
            "accentPreset": "linkpilot",
            "backgroundSource": "system",
            "panelOpacity": 50,
            "panelBlur": 20,
            "backgroundOverlay": 26,
            "backgroundScale": "cover",
            "backgroundAlignment": "center",
            "radius": 8
        });
        update(&mut value);
        AppearanceVisual::from_value(&value, None)
    }

    #[test]
    fn parses_defaults_aliases_and_unknown_values() {
        let visual = AppearanceVisual::from_value(&serde_json::json!({}), None);
        assert_eq!(visual.material, WindowMaterial::Mica);
        assert_eq!(visual.panel_material, PanelMaterial::Blur);
        assert_eq!(visual.panel_opacity, 0.5);
        assert_eq!(visual.panel_blur, 20.0);
        assert_eq!(visual.accent_rgb, 0x1677D2);
        assert_eq!(visual.background_source, BackgroundSource::System);
        assert_eq!(visual.background_scale, BackgroundScale::Cover);
        assert!((visual.background_overlay - 26.0).abs() < f32::EPSILON);

        let aliased = AppearanceVisual::from_value(
            &serde_json::json!({
                "material": "unknown",
                "surfaceOpacity": 0.8,
                "blurRadius": 12,
                "accentPreset": "custom",
                "customAccent": "#112233",
                "backgroundSource": "local",
                "localBackgroundPath": " C:\\wall.png ",
                "localBackgroundUrl": "data:image/png;base64,AAA",
                "backgroundScale": "contain",
                "backgroundAlignment": "bottom",
                "mode": "dark",
                "panelMaterial": "silly"
            }),
            Some("abc123"),
        );
        assert_eq!(aliased.material, WindowMaterial::Opaque);
        assert_eq!(aliased.panel_material, PanelMaterial::Blur);
        assert!((aliased.panel_opacity - 0.8).abs() < 1e-6);
        assert_eq!(aliased.panel_blur, 12.0);
        assert_eq!(aliased.accent_rgb, 0x112233);
        assert_eq!(aliased.background_source, BackgroundSource::Local);
        assert_eq!(aliased.wallpaper_path.as_deref(), Some("C:\\wall.png"));
        assert_eq!(aliased.wallpaper_sha.as_deref(), Some("abc123"));
        assert_eq!(aliased.background_scale, BackgroundScale::Contain);
        assert_eq!(aliased.background_alignment, BackgroundAlignment::Bottom);
        assert_eq!(aliased.mode, AppearanceMode::Dark);
        assert!(aliased.effective_dark(false));
    }

    #[test]
    fn resolves_accents_and_gradients() {
        assert_eq!(resolve_accent_rgb("cyan", ""), 0x087E8B);
        assert_eq!(resolve_accent_rgb("custom", "#abcdef"), 0xABCDEF);
        assert_eq!(resolve_accent_rgb("custom", "not-a-color"), 0x1677D2);
        assert_eq!(resolve_accent_rgb("missing", ""), 0x1677D2);
        assert_eq!(
            parse_gradient_colors("linear-gradient(135deg, #CBD8E2 0%, #E9E3DA 52%, #c7d9e4 100%)"),
            vec![0xCBD8E2, 0xE9E3DA, 0xC7D9E4]
        );
        assert!(parse_gradient_colors("no colors").is_empty());
    }

    #[test]
    fn panel_opacity_clamps_for_readability_and_solid_is_opaque() {
        assert_eq!(
            effective_panel_alpha(PanelMaterial::Solid, 0.1, true, false),
            1.0
        );
        assert_eq!(
            effective_panel_alpha(PanelMaterial::Blur, 0.2, true, false),
            0.62
        );
        assert_eq!(
            effective_panel_alpha(PanelMaterial::Blur, 0.2, false, true),
            0.58
        );
        assert_eq!(
            effective_panel_alpha(PanelMaterial::Blur, 0.2, false, false),
            0.78
        );
        assert_eq!(
            effective_panel_alpha(PanelMaterial::Blur, 0.94, true, false),
            0.94
        );
        assert_eq!(
            effective_panel_alpha(PanelMaterial::Blur, 1.0, true, false),
            0.96
        );
    }

    #[test]
    fn theme_applies_accent_material_opacity_and_fallback() {
        let visual = test_visual(|value| {
            value["accentPreset"] = serde_json::json!("green");
            value["panelOpacity"] = serde_json::json!(94);
            value["radius"] = serde_json::json!(12);
            value["mode"] = serde_json::json!("dark");
            value["motion"] = serde_json::json!("reduced");
        });
        let light = build_theme(&visual, false, WindowMaterial::Mica, true);
        let dark = build_theme(&visual, true, WindowMaterial::Mica, true);
        assert_eq!(light.accent, Color::hex(0x2E7D59));
        assert_eq!(dark.accent, Color::hex(0x2E7D59));
        assert_eq!(light.radius, 12.0);
        assert_eq!(light.motion, 0.0);
        assert!((light.surface.a - 0.94).abs() < 1e-5);
        assert!((dark.surface.a - 0.94).abs() < 1e-5);
        assert!(light.background.a > 0.99);
        // The blur-panel path keeps Apple HIG colors rather than reverting to
        // CPUI's raw base palette.
        assert_rgb(light.background, 0xF2F2F7);
        assert_rgb(light.surface, 0xFFFFFF);
        assert_rgb(light.muted, 0xE5E5EA);
        assert_rgb(dark.background, 0x1C1C1E);
        assert_rgb(dark.surface, 0x2C2C2E);
        assert_rgb(dark.muted, 0x3A3A3C);

        let translucent = build_theme(&visual, false, WindowMaterial::Mica, false);
        assert!((translucent.background.a - 0.02).abs() < 1e-5);
        let fallback = build_theme(&visual, false, WindowMaterial::Opaque, false);
        assert!(fallback.background.a > 0.99);
        let solid_panel = test_visual(|value| {
            value["panelMaterial"] = serde_json::json!("solid");
        });
        let solid = build_theme(&solid_panel, false, WindowMaterial::Opaque, true);
        assert_eq!(solid.surface.a, 1.0);
    }

    #[test]
    fn apple_palette_uses_grouped_surfaces_and_readable_semantic_tones() {
        let accent = Color::hex(0x1677D2);
        let light = apple_palette(Theme::light(), accent);
        assert_rgb(light.background, 0xF2F2F7);
        assert_rgb(light.surface, 0xFFFFFF);
        assert_rgb(light.muted, 0xE5E5EA);
        assert_rgb(light.muted_foreground, 0x6E6E73);
        assert_rgb(light.foreground, 0x1D1D1F);
        assert_rgb(light.border, 0xD8D8DD);
        assert_eq!(light.accent, accent);
        assert!(light.secondary.a > 0.99);
        assert_ne!(light.secondary, light.surface);

        let dark = apple_palette(Theme::dark(), accent);
        assert_rgb(dark.background, 0x1C1C1E);
        assert_rgb(dark.surface, 0x2C2C2E);
        assert_rgb(dark.muted, 0x3A3A3C);
        assert_rgb(dark.muted_foreground, 0x98989D);
        assert_rgb(dark.foreground, 0xF5F5F7);
        assert_rgb(dark.border, 0x3E3E42);
        assert_eq!(dark.accent, accent);
        assert!(dark.secondary.a > 0.99);
        assert_ne!(dark.secondary, dark.surface);

        for palette in [light, dark] {
            assert!(contrast(palette.foreground, palette.background) >= 7.0);
            for (fill, text) in [
                (palette.accent, palette.accent_foreground),
                (palette.success, palette.success_foreground),
                (palette.warning, palette.warning_foreground),
                (palette.danger, palette.danger_foreground),
            ] {
                assert!(
                    contrast(fill, text) >= 4.5,
                    "semantic color pair is not AA readable"
                );
            }
            assert!(contrast(palette.muted_foreground, palette.surface) >= 4.5);
        }

        assert_eq!(theme_base_rgb(false), [0xF2, 0xF2, 0xF7]);
        assert_eq!(theme_base_rgb(true), [0x1C, 0x1C, 0x1E]);
    }

    #[test]
    fn cover_contain_and_fill_preserve_dimensions_and_letterbox() {
        // 2x1 checker image: red, blue.
        let image = vec![255, 0, 0, 255, 0, 0, 255, 255];
        let cover = resample_wallpaper(
            &image,
            2,
            1,
            4,
            4,
            BackgroundScale::Cover,
            BackgroundAlignment::Center,
            [0, 0, 0],
        );
        assert_eq!(cover.len(), 4 * 4 * 4);
        // Center columns average red and blue; all pixels opaque.
        assert!(cover.as_chunks::<4>().0.iter().all(|px| px[3] == 255));
        let fill = resample_wallpaper(
            &image,
            2,
            1,
            4,
            2,
            BackgroundScale::Fill,
            BackgroundAlignment::Center,
            [0, 0, 0],
        );
        assert_eq!(&fill[0..4], &[255, 0, 0, 255]);
        assert_eq!(&fill[3 * 4..4 * 4], &[0, 0, 255, 255]);
        let contain = resample_wallpaper(
            &image,
            2,
            1,
            2,
            4,
            BackgroundScale::Contain,
            BackgroundAlignment::Center,
            [10, 20, 30],
        );
        assert_eq!(&contain[0..4], &[10, 20, 30, 255]);
        assert_eq!(&contain[(3 * 2) * 4..(3 * 2) * 4 + 4], &[10, 20, 30, 255]);
        // Middle row holds the image.
        assert_eq!(&contain[8..12], &[255, 0, 0, 255]);
        let left = resample_wallpaper(
            &image,
            2,
            1,
            4,
            4,
            BackgroundScale::Cover,
            BackgroundAlignment::Left,
            [0, 0, 0],
        );
        assert_eq!(&left[0..4], &[255, 0, 0, 255]);
        // Right edge samples the interpolated red/blue seam of the left crop.
        assert_eq!(&left[3 * 4..4 * 4], &[159, 0, 96, 255]);
    }

    #[test]
    fn adjustment_overlay_and_blur_are_pure_and_deterministic() {
        let mut pixels = vec![100, 150, 200, 255, 10, 20, 30, 255];
        adjust_pixels(&mut pixels, 110.0, 100.0, 0.0);
        let first = pixels[0];
        // Zero saturation produces equal gray channels.
        assert_eq!(pixels[0], pixels[1]);
        assert_eq!(pixels[1], pixels[2]);
        assert!(first > 0);
        let mut tinted = vec![100, 100, 100, 255];
        apply_overlay_tint(&mut tinted, [0, 0, 0], 0.25);
        assert_eq!(tinted[0], 75);
        assert_eq!(tinted[3], 255);

        let blurred = box_blur_rgba(
            &[
                255, 0, 0, 255, 255, 0, 0, 255, 0, 255, 0, 255, 0, 255, 0, 255,
            ],
            2,
            2,
            1,
        );
        assert_eq!(blurred.len(), 16);
        assert!(blurred[0] > 100 && blurred[0] < 200);
        assert!(blurred[1] > 50 && blurred[1] < 120);
        assert_eq!(box_blur_rgba(&[1, 2, 3, 4], 1, 1, 0), vec![1, 2, 3, 4]);
    }

    #[test]
    fn render_wallpaper_composites_frost_and_opacity() {
        let visual = test_visual(|value| {
            value["panelOpacity"] = serde_json::json!(100);
            value["panelMaterial"] = serde_json::json!("solid");
            value["backgroundOverlay"] = serde_json::json!(0);
            value["backgroundBrightness"] = serde_json::json!(100);
            value["backgroundSaturation"] = serde_json::json!(100);
            value["backgroundContrast"] = serde_json::json!(100);
            value["backgroundBlur"] = serde_json::json!(0);
        });
        let image = DecodedImage {
            width: 1,
            height: 1,
            rgba: vec![10, 20, 30, 128],
        };
        let out = render_wallpaper(&image, 2, 2, &visual, false, 1.0);
        assert_eq!(out.len(), 16);
        assert!(out.as_chunks::<4>().0.iter().all(|px| px[3] == 255));
        assert!(out[0] > 10 && out[0] < 255);
        assert_eq!(visual.effective_wallpaper_blur_px(1.0), 0);
        let blurred = test_visual(|value| {
            value["panelMaterial"] = serde_json::json!("blur");
            value["panelBlur"] = serde_json::json!(20);
            value["backgroundBlur"] = serde_json::json!(4);
        });
        assert_eq!(blurred.effective_wallpaper_blur_px(1.0), 17);
        assert_eq!(blurred.effective_wallpaper_blur_px(2.0), 34);
    }

    #[test]
    fn procedural_backgrounds_are_opaque_and_handle_sources() {
        let visual = test_visual(|value| {
            value["backgroundSource"] = serde_json::json!("solid");
            value["solidBackground"] = serde_json::json!("#112233");
        });
        let solid = procedural_wallpaper(&visual, 4, 3, false);
        assert_eq!(solid.len(), 4 * 3 * 4);
        assert_eq!(&solid[0..4], &[0x11, 0x22, 0x33, 255]);
        let gradient = test_visual(|value| {
            value["backgroundSource"] = serde_json::json!("gradient");
            value["gradientBackground"] =
                serde_json::json!("linear-gradient(135deg, #000000 0%, #FFFFFF 100%)");
        });
        let pixels = procedural_wallpaper(&gradient, 3, 3, false);
        assert!(pixels[0] < pixels[(2 * 3 + 2) * 4]);
        let dots = test_visual(|value| {
            value["backgroundSource"] = serde_json::json!("builtin");
            value["builtinBackground"] = serde_json::json!("soft-dots");
        });
        let builtin = procedural_wallpaper(&dots, 64, 64, true);
        assert!(builtin.as_chunks::<4>().0.iter().all(|px| px[3] == 255));
        let bloom = test_visual(|value| {
            value["backgroundSource"] = serde_json::json!("builtin");
            value["builtinBackground"] = serde_json::json!("soft-bloom");
        });
        let bloomed = procedural_wallpaper(&bloom, 32, 32, false);
        assert!(bloomed.as_chunks::<4>().0.iter().all(|px| px[3] == 255));
    }

    #[test]
    fn decodes_bmp_and_rejects_unsupported_formats() {
        // 1x1 24-bit BMP, bottom-up.
        let mut bmp = Vec::new();
        bmp.extend_from_slice(b"BM");
        bmp.extend_from_slice(&58u32.to_le_bytes());
        bmp.extend_from_slice(&0u16.to_le_bytes());
        bmp.extend_from_slice(&0u16.to_le_bytes());
        bmp.extend_from_slice(&54u32.to_le_bytes());
        bmp.extend_from_slice(&40u32.to_le_bytes());
        bmp.extend_from_slice(&1i32.to_le_bytes());
        bmp.extend_from_slice(&1i32.to_le_bytes());
        bmp.extend_from_slice(&1u16.to_le_bytes());
        bmp.extend_from_slice(&24u16.to_le_bytes());
        bmp.extend_from_slice(&0u32.to_le_bytes());
        bmp.extend_from_slice(&4u32.to_le_bytes());
        bmp.extend_from_slice(&2835i32.to_le_bytes());
        bmp.extend_from_slice(&2835i32.to_le_bytes());
        bmp.extend_from_slice(&0u32.to_le_bytes());
        bmp.extend_from_slice(&0u32.to_le_bytes());
        bmp.extend_from_slice(&[0x30, 0x20, 0x10, 0x00]);
        let decoded = decode_image(&bmp).unwrap();
        assert_eq!((decoded.width, decoded.height), (1, 1));
        assert_eq!(decoded.rgba, vec![0x10, 0x20, 0x30, 255]);
        assert!(decode_image(&[0xff, 0xd8, 0xff, 0xe0])
            .unwrap_err()
            .contains("JPEG"));
        assert!(decode_image(b"not an image").is_err());
        assert!(read_local_wallpaper_file("").unwrap().is_none());
        assert!(
            read_local_wallpaper_file("Z:\\definitely-missing\\wall.png")
                .unwrap()
                .is_none()
        );
        assert!(
            decode_data_url_bytes("data:image/png;base64,AAAA")
                .unwrap()
                .len()
                == 3
        );
    }
}
