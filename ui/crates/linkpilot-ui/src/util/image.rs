//! Base64/PNG data helpers and runtime tray icon generation.

use cpui::Bitmap;

/// Standard base64 decoder (RFC 4648 alphabet, optional whitespace ignored).
pub fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    fn value(byte: u8) -> Option<u8> {
        match byte {
            b'A'..=b'Z' => Some(byte - b'A'),
            b'a'..=b'z' => Some(byte - b'a' + 26),
            b'0'..=b'9' => Some(byte - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let cleaned: Vec<u8> = input
        .bytes()
        .filter(|byte| !byte.is_ascii_whitespace())
        .collect();
    if !cleaned.len().is_multiple_of(4) {
        return Err(format!(
            "base64 length {} is not a multiple of 4",
            cleaned.len()
        ));
    }
    let mut out = Vec::with_capacity(cleaned.len() / 4 * 3);
    for (chunk_index, chunk) in cleaned.as_chunks::<4>().0.iter().enumerate() {
        let last = chunk_index + 1 == cleaned.len() / 4;
        let pad = chunk.iter().filter(|byte| **byte == b'=').count();
        if pad > 0 && (!last || pad > 2) {
            return Err("invalid base64 padding".into());
        }
        if pad == 1 && chunk[3] != b'=' || pad == 2 && (chunk[2] != b'=' || chunk[3] != b'=') {
            return Err("invalid base64 padding".into());
        }
        let a = value(chunk[0]).ok_or("invalid base64 character")? as u32;
        let b = value(chunk[1]).ok_or("invalid base64 character")? as u32;
        let c = if chunk[2] == b'=' {
            0
        } else {
            value(chunk[2]).ok_or("invalid base64 character")? as u32
        };
        let d = if chunk[3] == b'=' {
            0
        } else {
            value(chunk[3]).ok_or("invalid base64 character")? as u32
        };
        let triple = (a << 18) | (b << 12) | (c << 6) | d;
        out.push((triple >> 16) as u8);
        if pad < 2 {
            out.push((triple >> 8) as u8);
        }
        if pad < 1 {
            out.push(triple as u8);
        }
    }
    Ok(out)
}

/// Decodes a `data:image/png;base64,...` URL into a CPUI bitmap.
///
/// CPUI 0.4.0 only decodes PNG natively (`Bitmap::from_png`); JPEG, WebP and
/// BMP wallpapers stay represented by metadata and a tinted placeholder card.
#[allow(dead_code)]
pub fn decode_png_data_url(url: &str) -> Result<Bitmap, String> {
    let trimmed = url.trim();
    let Some((header, payload)) = trimmed.split_once(',') else {
        return Err("not a data URL".into());
    };
    let header_lower = header.to_ascii_lowercase();
    if !header_lower.starts_with("data:") || !header_lower.ends_with(";base64") {
        return Err("not a base64 data URL".into());
    }
    if !header_lower.starts_with("data:image/png") {
        let mime = header_lower
            .trim_start_matches("data:")
            .trim_end_matches(";base64");
        return Err(format!("unsupported preview mime {mime}"));
    }
    let bytes = base64_decode(payload)?;
    Bitmap::from_png(&bytes).map_err(|error| format!("PNG decode failed: {error:?}"))
}

/// Returns a human-readable MIME label for an appearance background source.
pub fn background_mime(url: &str) -> String {
    if let Some(rest) = url.strip_prefix("data:") {
        if let Some((header, _)) = rest.split_once(',') {
            return header.trim_end_matches(";base64").to_string();
        }
    }
    if url.starts_with("/linkpilot/appearance/background") {
        return "stored-background".into();
    }
    "unknown".into()
}

/// Runtime-generated 64x64 tray icon (blue rounded square with a white "H").
pub fn tray_icon() -> Option<Bitmap> {
    const SIZE: usize = 64;
    let mut rgba = vec![0u8; SIZE * SIZE * 4];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            let inside = rounded_square(fx, fy, 2.0, 60.0, 14.0);
            if !inside {
                continue;
            }
            let in_h = (15.0..23.0).contains(&fx) && (14.0..50.0).contains(&fy)
                || (41.0..49.0).contains(&fx) && (14.0..50.0).contains(&fy)
                || (21.0..43.0).contains(&fx) && (27.0..36.0).contains(&fy);
            let index = (y * SIZE + x) * 4;
            if in_h {
                rgba[index] = 0xf8;
                rgba[index + 1] = 0xfa;
                rgba[index + 2] = 0xfc;
                rgba[index + 3] = 0xff;
            } else {
                let t = y as f32 / SIZE as f32;
                rgba[index] = (0x25 as f32 * (1.0 - t) + 0x1d as f32 * t) as u8;
                rgba[index + 1] = (0x63 as f32 * (1.0 - t) + 0x4e as f32 * t) as u8;
                rgba[index + 2] = (0xeb as f32 * (1.0 - t) + 0xd8 as f32 * t) as u8;
                rgba[index + 3] = 0xff;
            }
        }
    }
    Bitmap::from_rgba(SIZE as u32, SIZE as u32, rgba)
}

fn rounded_square(x: f32, y: f32, left: f32, right: f32, radius: f32) -> bool {
    if x < left || x > right || y < left || y > right {
        return false;
    }
    let cx = x.clamp(left + radius, right - radius);
    let cy = y.clamp(left + radius, right - radius);
    let dx = x - cx;
    let dy = y - cy;
    dx * dx + dy * dy <= radius * radius
}
