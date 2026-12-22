//! Wallpaper rendering pipeline and local/data-URL wallpaper loading.

use std::path::Path;

use super::image::{
    adjust_pixels, apply_overlay_tint, box_blur_rgba, composite_over, resample_wallpaper,
    DecodedImage,
};
use super::model::{AppearanceVisual, BackgroundSource};
use super::theme::theme_base_rgb;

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
