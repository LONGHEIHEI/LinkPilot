//! Image decoding, resampling, color adjustments and blur primitives.

use cpui::Bitmap;

use super::model::{BackgroundAlignment, BackgroundScale};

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
