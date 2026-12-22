//! Unit tests for appearance parsing, theme derivation and wallpaper rendering.

use super::*;
use crate::dwm::WindowMaterial;
use cpui::{Color, Theme};
use serde_json::Value;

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
    assert_eq!(visual.accent_rgb, 0x0F6FD1);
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
    assert_eq!(resolve_accent_rgb("custom", "not-a-color"), 0x0F6FD1);
    assert_eq!(resolve_accent_rgb("missing", ""), 0x0F6FD1);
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
fn default_accent_uses_white_primary_foreground() {
    let visual = AppearanceVisual::from_value(&serde_json::json!({}), None);
    assert_eq!(visual.accent_rgb, 0x0F6FD1);
    for dark in [false, true] {
        let theme = build_theme(&visual, dark, WindowMaterial::Opaque, false);
        assert_eq!(theme.accent, Color::hex(0x0F6FD1));
        assert_rgb(theme.accent_foreground, 0xFFFFFF);
        assert!(contrast(theme.accent, theme.accent_foreground) >= 4.5);
    }
    let palette = apple_palette(Theme::light(), Color::hex(0x0F6FD1));
    assert_rgb(palette.accent_foreground, 0xFFFFFF);
    let palette = apple_palette(Theme::dark(), Color::hex(0x0F6FD1));
    assert_rgb(palette.accent_foreground, 0xFFFFFF);
}

#[test]
fn apple_palette_uses_grouped_surfaces_and_readable_semantic_tones() {
    let accent = Color::hex(0x0F6FD1);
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
