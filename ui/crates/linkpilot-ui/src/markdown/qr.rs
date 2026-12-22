//! QR code drawing and summary helper.

use cpui::{Color, Rect, Ui};
use qrcode::QrCode;

/// Summary of a generated QR code for badges and tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QrSummary {
    pub modules: usize,
    pub dark_modules: usize,
    pub bytes: usize,
}

/// Draws `text` as a QR code on a CPUI canvas of `side` logical pixels.
///
/// Returns module statistics on success; empty or oversized input yields an
/// error string that the caller can show in an alert.
pub fn draw_qr(ui: &mut Ui<'_>, text: &str, side: f32) -> Result<QrSummary, String> {
    if text.trim().is_empty() {
        return Err("QR input is empty".into());
    }
    let code = QrCode::new(text.as_bytes()).map_err(|error| format!("qrcode error: {error:?}"))?;
    let width = code.width();
    let colors = code.to_colors();
    let dark_modules = colors
        .iter()
        .filter(|color| matches!(color, qrcode::Color::Dark))
        .count();
    ui.canvas(side, side).paint(|p| {
        let (w, h) = p.size();
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let pixel_side = w.min(h);
        let padding = pixel_side * 0.07;
        let module = (pixel_side - padding * 2.0) / width as f32;
        let qr_light = Color::hex(crate::design::QR_LIGHT);
        let qr_dark = Color::hex(crate::design::QR_DARK);
        p.rounded(
            Rect::new(0.0, 0.0, w, h),
            crate::design::QR_RADIUS,
            qr_light,
        );
        let dark = qr_dark;
        for (index, color) in colors.iter().enumerate() {
            if !matches!(color, qrcode::Color::Dark) {
                continue;
            }
            let x = index % width;
            let y = index / width;
            let rect = Rect::new(
                padding + x as f32 * module,
                padding + y as f32 * module,
                module + 0.25,
                module + 0.25,
            );
            p.rect(rect, dark);
        }
    });
    Ok(QrSummary {
        modules: width,
        dark_modules,
        bytes: text.len(),
    })
}
