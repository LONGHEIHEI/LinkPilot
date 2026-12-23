//! Base64/PNG data helpers and the embedded LinkPilot tray/window icon.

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

/// Embedded 64x64 LinkPilot icon shared by the window icon and the system tray.
///
/// The PNG is the multi-size master (`icon-64.png`) with transparent rounded
/// corners baked in, so no runtime drawing or scaling is required.
pub fn tray_icon() -> Option<Bitmap> {
    const ICON_PNG: &[u8] = include_bytes!("../../assets/icon-64.png");
    Bitmap::from_png(ICON_PNG).ok()
}
