//! Shared CPUI key/value rows and icon buttons.

use cpui::{IconName, Ui};

/// Formats bytes-per-second with two significant units, kept next to util helpers.
pub fn kv(ui: &mut Ui<'_>, label: &str, value: impl std::fmt::Display) {
    ui.row().w_fill().gap(12).items_start().children(|ui| {
        ui.text(label)
            .muted()
            .w(crate::design::KV_LABEL_WIDTH)
            .selectable();
        ui.text(value).w_fill().selectable();
    });
}

pub fn kv_mono(ui: &mut Ui<'_>, label: &str, value: impl std::fmt::Display) {
    ui.row().w_fill().gap(12).items_start().children(|ui| {
        ui.text(label)
            .muted()
            .w(crate::design::KV_LABEL_WIDTH)
            .selectable();
        ui.text(value).mono().text_sm().w_fill().selectable();
    });
}

#[allow(dead_code)]
pub fn icon_button(ui: &mut Ui<'_>, icon: IconName, tooltip: &str) -> bool {
    ui.button("")
        .icon(icon)
        .icon_only()
        .ghost()
        .tab_stop(false)
        .tooltip(tooltip)
        .aria_label(tooltip)
        .clicked()
}
