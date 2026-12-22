//! Appearance validation, preset metadata and form edit synchronization.

use serde_json::{json, Value};

use crate::apply_appearance_form_to_base;
use crate::util::*;

pub(crate) const APPEARANCE_MAX_BYTES: usize = 28 << 20;
pub(crate) const WALLPAPER_MAX_BYTES: usize = 20 << 20;

pub(super) const ALLOWED_MATERIALS: [&str; 5] =
    ["mica", "mica-alt", "acrylic", "transparent", "solid"];
pub(super) const ALLOWED_PANEL_MATERIALS: [&str; 2] = ["blur", "solid"];
pub(super) const ALLOWED_ACCENTS: [&str; 7] = [
    "system",
    "linkpilot",
    "cyan",
    "purple",
    "orange",
    "green",
    "custom",
];
pub(super) const ALLOWED_BACKGROUNDS: [&str; 5] =
    ["system", "builtin", "local", "solid", "gradient"];
pub(super) const ALLOWED_PRESETS: [&str; 3] = ["windows-mica", "fluent-solid", "pure-performance"];

pub(super) const APPEARANCE_PRESET_OPTIONS: [(&str, &str, &str); 3] = [
    ("windows-mica", "Windows Mica", "Windows Mica"),
    ("fluent-solid", "Fluent Solid", "Fluent Solid"),
    ("pure-performance", "纯性能", "Pure Performance"),
];
pub(super) const APPEARANCE_MATERIAL_OPTIONS: [(&str, &str, &str); 5] = [
    ("mica", "Mica", "Mica"),
    ("mica-alt", "Mica Alt", "Mica Alt"),
    ("acrylic", "Acrylic", "Acrylic"),
    ("transparent", "透明桌面", "Transparent"),
    ("solid", "纯色回退", "Solid / opaque"),
];
pub(super) const APPEARANCE_PANEL_OPTIONS: [(&str, &str, &str); 2] =
    [("blur", "模糊", "Blur"), ("solid", "纯色", "Solid")];
pub(super) const APPEARANCE_ACCENT_OPTIONS: [(&str, &str, &str); 7] = [
    ("system", "跟随系统", "System"),
    ("linkpilot", "LinkPilot 蓝", "LinkPilot blue"),
    ("cyan", "青色", "Cyan"),
    ("purple", "紫色", "Purple"),
    ("orange", "橙色", "Orange"),
    ("green", "绿色", "Green"),
    ("custom", "自定义", "Custom"),
];
pub(super) const APPEARANCE_BACKGROUND_OPTIONS: [(&str, &str, &str); 5] = [
    ("system", "跟随系统", "System"),
    ("builtin", "内置背景", "Built-in"),
    ("local", "本地壁纸", "Local wallpaper"),
    ("solid", "纯色", "Solid color"),
    ("gradient", "渐变", "Gradient"),
];

// ---------------------------------------------------------------------------
// Appearance validation helpers
// ---------------------------------------------------------------------------

pub(crate) fn validate_hex_color(value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    let Some(hex) = trimmed.strip_prefix('#') else {
        return Err("accent color must use #RRGGBB format".into());
    };
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("accent color must use #RRGGBB format".into());
    }
    Ok(format!("#{}", hex.to_ascii_uppercase()))
}

pub(crate) fn appearance_preset_fields(
    preset: &str,
) -> Option<(&'static str, &'static str, &'static str)> {
    match preset {
        "windows-mica" => Some(("mica", "blur", "system")),
        "fluent-solid" => Some(("solid", "blur", "system")),
        "pure-performance" => Some(("solid", "solid", "solid")),
        _ => None,
    }
}

pub(crate) fn validate_appearance_json(text: &str) -> Result<Value, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("appearance JSON is required".into());
    }
    let value: Value = serde_json::from_str(trimmed)
        .map_err(|error| format!("appearance JSON is invalid: {error}"))?;
    let Some(map) = value.as_object() else {
        return Err("appearance payload must be a JSON object".into());
    };
    if map.is_empty() {
        return Err("appearance payload must be a non-empty JSON object".into());
    }
    let bytes = serde_json::to_string(&value)
        .map(|serialized| serialized.len())
        .unwrap_or(usize::MAX);
    if bytes > APPEARANCE_MAX_BYTES {
        return Err(format!(
            "appearance payload exceeds {} MiB",
            APPEARANCE_MAX_BYTES >> 20
        ));
    }
    Ok(value)
}

fn detect_background_magic(content: &[u8]) -> Option<&'static str> {
    if content.len() >= 8 && content[..8] == *b"\x89PNG\r\n\x1a\n" {
        Some("image/png")
    } else if content.len() >= 3 && content[..3] == [0xff, 0xd8, 0xff] {
        Some("image/jpeg")
    } else if content.len() >= 26 && content.starts_with(b"BM") {
        Some("image/bmp")
    } else if content.len() >= 30 && content[..4] == *b"RIFF" && content[8..12] == *b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

pub(crate) fn validate_background_data_url(url: &str) -> Result<(), String> {
    let Some((header, payload)) = url.split_once(',') else {
        return Err("local background must be a base64 data URL".into());
    };
    let header_lower = header.trim().to_ascii_lowercase();
    if !header_lower.starts_with("data:") || !header_lower.ends_with(";base64") {
        return Err("local background must be a base64 data URL".into());
    }
    let bytes = base64_decode(payload)?;
    if bytes.is_empty() || bytes.len() > WALLPAPER_MAX_BYTES {
        return Err(format!(
            "background image is empty or exceeds {} MiB",
            WALLPAPER_MAX_BYTES >> 20
        ));
    }
    detect_background_magic(&bytes).ok_or_else(|| {
        "unsupported background image format (PNG, JPEG, BMP or WebP)".to_string()
    })?;
    Ok(())
}

fn check_appearance_enum(base: &Value, key: &str, allowed: &[&str]) -> Result<(), String> {
    match base.get(key) {
        None => Ok(()),
        Some(Value::String(value)) if allowed.contains(&value.as_str()) => Ok(()),
        Some(_) => Err(format!("invalid appearance value for {key}")),
    }
}

fn validate_appearance_number(base: &Value, key: &str, min: f64, max: f64) -> Result<(), String> {
    match base.get(key) {
        None => Ok(()),
        Some(Value::Number(number)) => match number.as_f64() {
            Some(value) if value.is_finite() && value >= min && value <= max => Ok(()),
            _ => Err(format!(
                "invalid appearance value for {key} (expected {min}..{max})"
            )),
        },
        Some(_) => Err(format!(
            "invalid appearance value for {key} (expected number {min}..{max})"
        )),
    }
}

pub(crate) fn appearance_panel_opacity(base: &Value) -> f32 {
    if let Some(value) = base.get("panelOpacity").and_then(Value::as_f64) {
        return (value as f32).clamp(0.0, 100.0);
    }
    if let Some(value) = base.get("surfaceOpacity").and_then(Value::as_f64) {
        let percent = if value <= 1.0 { value * 100.0 } else { value };
        return (percent as f32).clamp(0.0, 100.0);
    }
    50.0
}

pub(crate) fn appearance_panel_blur(base: &Value) -> f32 {
    base.get("panelBlur")
        .or_else(|| base.get("blurRadius"))
        .and_then(Value::as_f64)
        .map(|value| (value as f32).clamp(0.0, 48.0))
        .unwrap_or(20.0)
}

pub(crate) fn set_appearance_number(base: &mut Value, key: &str, value: f64, alias: Option<&str>) {
    if let Some(map) = base.as_object_mut() {
        map.insert(key.into(), json!(value));
        if let Some(alias) = alias {
            map.remove(alias);
        }
    }
}

pub(crate) fn validate_appearance_base(
    base: &Value,
    has_stored_background: bool,
) -> Result<(), String> {
    let Some(map) = base.as_object() else {
        return Err("appearance payload must be a JSON object".into());
    };
    if map.is_empty() {
        return Err("appearance payload must be a non-empty JSON object".into());
    }
    let bytes = serde_json::to_string(base)
        .map(|serialized| serialized.len())
        .unwrap_or(usize::MAX);
    if bytes > APPEARANCE_MAX_BYTES {
        return Err(format!(
            "appearance payload exceeds {} MiB",
            APPEARANCE_MAX_BYTES >> 20
        ));
    }
    check_appearance_enum(base, "presetId", &ALLOWED_PRESETS)?;
    check_appearance_enum(base, "material", &ALLOWED_MATERIALS)?;
    check_appearance_enum(base, "panelMaterial", &ALLOWED_PANEL_MATERIALS)?;
    check_appearance_enum(base, "accentPreset", &ALLOWED_ACCENTS)?;
    check_appearance_enum(base, "backgroundSource", &ALLOWED_BACKGROUNDS)?;
    validate_appearance_number(base, "panelOpacity", 0.0, 100.0)?;
    validate_appearance_number(base, "surfaceOpacity", 0.0, 100.0)?;
    validate_appearance_number(base, "panelBlur", 0.0, 64.0)?;
    validate_appearance_number(base, "blurRadius", 0.0, 64.0)?;
    validate_appearance_number(base, "backgroundOverlay", 0.0, 100.0)?;
    validate_appearance_number(base, "backgroundBlur", 0.0, 64.0)?;
    validate_appearance_number(base, "backgroundBrightness", 50.0, 150.0)?;
    validate_appearance_number(base, "backgroundSaturation", 0.0, 200.0)?;
    validate_appearance_number(base, "backgroundContrast", 50.0, 150.0)?;
    validate_appearance_number(base, "radius", 0.0, 32.0)?;

    let accent = base
        .get("accentPreset")
        .and_then(Value::as_str)
        .unwrap_or("");
    match base.get("customAccent") {
        Some(Value::String(value)) => {
            validate_hex_color(value)?;
        }
        Some(_) => return Err("customAccent must be a #RRGGBB string".into()),
        None if accent == "custom" => {
            return Err("custom accent requires customAccent in #RRGGBB format".into());
        }
        None => {}
    }

    if base.get("backgroundSource").and_then(Value::as_str) == Some("local") {
        let url = base
            .get("localBackgroundUrl")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if url.starts_with("data:") {
            validate_background_data_url(url)?;
        } else if !has_stored_background {
            return Err("local background needs an image data URL or a stored background".into());
        }
    }
    Ok(())
}

pub(super) fn pretty_appearance_json(base: &Value) -> String {
    serde_json::to_string_pretty(base).unwrap_or_else(|_| base.to_string())
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_form_edit(
    base: &mut Value,
    preset: &str,
    material: &str,
    panel_material: &str,
    accent: &str,
    custom_accent: &str,
    background: &str,
    editor: &mut String,
    editor_dirty: bool,
    dirty: &mut bool,
) {
    *base = apply_appearance_form_to_base(
        base,
        preset,
        material,
        panel_material,
        accent,
        custom_accent,
        background,
    );
    if !editor_dirty {
        *editor = pretty_appearance_json(base);
    }
    *dirty = true;
}
