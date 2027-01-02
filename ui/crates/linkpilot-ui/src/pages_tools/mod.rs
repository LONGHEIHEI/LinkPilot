//! Tool pages: Diagnostics, Health (TUN/WFP), MTU and MCP server.
//!
//! Every page renders from the same Phase 1 backend snapshots used by the
//! other pages and submits mutations through `UiApp::start_op` so validation,
//! confirmations and write queues stay consistent across the shell.

use cpui::{IconName, TableColumn, Tone, Ui};

use crate::design::{
    button_group, danger_button_theme, disabled_button_theme, empty_state, excerpt, form_row,
    group_surface, health_tun_columns, info_tip, meta_pair, notice, notice_auto,
    notice_with_detail, page_header_with, split_row, status_text, status_text_tip,
    SUMMARY_MAX_CHARS,
};
use crate::pages::{alert_error, field_label, loading_row};
use crate::util::*;
use crate::{DiagnosticsTab, LoadKind, OpTag, UiApp};

mod diagnostics;
mod health;
mod mcp;
mod mtu;
mod network_check;

const DIAGNOSTICS_TABS: [DiagnosticsTab; 3] = [
    DiagnosticsTab::Diagnostics,
    DiagnosticsTab::Health,
    DiagnosticsTab::Mtu,
];

fn diagnostics_tab_label(lang: Lang, tab: DiagnosticsTab) -> &'static str {
    match tab {
        DiagnosticsTab::Diagnostics => tr(lang, "诊断", "Diagnostics"),
        DiagnosticsTab::Health => tr(lang, "健康检查", "Health"),
        DiagnosticsTab::Mtu => "MTU",
    }
}

impl UiApp {
    /// Merged diagnostics entry: one header and line tab bar over the
    /// existing Diagnostics, Health (TUN/WFP) and MTU views. Each view keeps
    /// its own snapshot state, so switching tabs never discards running work
    /// or results.
    pub(crate) fn page_diagnostics(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let page = self.page;
        let active_tab = self.diagnostics_ui.active_tab;
        let recheck_ids: Vec<String> = self
            .adapters
            .iter()
            .filter(|adapter| adapter.selected)
            .map(|adapter| adapter.id.clone())
            .collect();
        page_header_with(ui, lang, page, |ui| match active_tab {
            DiagnosticsTab::Diagnostics => {
                if ui
                    .button(tr(lang, "刷新", "Refresh"))
                    .ghost()
                    .icon(IconName::Refresh)
                    .clicked()
                {
                    self.start_load(LoadKind::Diagnostics);
                    self.run_network_check();
                    self.start_load(LoadKind::Logs);
                    self.start_load(LoadKind::Adapters);
                }
            }
            DiagnosticsTab::Health => {
                if ui
                    .button(tr(lang, "重新预检", "Re-run preflight"))
                    .primary()
                    .icon(IconName::ShieldCheck)
                    .clicked()
                {
                    self.start_load(LoadKind::Adapters);
                    self.start_load(LoadKind::Engine);
                    self.start_op(OpTag::TunPreflight {
                        adapter_ids: recheck_ids.clone(),
                    });
                }
            }
            DiagnosticsTab::Mtu => {
                if ui
                    .button(tr(lang, "刷新网卡", "Refresh adapters"))
                    .ghost()
                    .icon(IconName::Refresh)
                    .clicked()
                {
                    self.start_load(LoadKind::Adapters);
                }
            }
        });
        let mut active_tab = self.diagnostics_ui.active_tab;
        let diagnostics_tabs: Vec<(DiagnosticsTab, String)> = DIAGNOSTICS_TABS
            .iter()
            .map(|tab| (*tab, diagnostics_tab_label(lang, *tab).to_string()))
            .collect();
        ui.row()
            .w_fill()
            .items_center()
            .gap(12)
            .flex_wrap()
            .children(|ui| {
                if ui.tabs(&mut active_tab, &diagnostics_tabs).line().changed() {
                    self.diagnostics_ui.active_tab = active_tab;
                    self.load_diagnostics_tab(active_tab);
                }
            });
        match self.diagnostics_ui.active_tab {
            DiagnosticsTab::Diagnostics => self.diagnostics_view(ui),
            DiagnosticsTab::Health => self.health_view(ui),
            DiagnosticsTab::Mtu => self.mtu_view(ui),
        }
    }
}

/// Local pre-validation for MTU probe targets.
pub(crate) fn validate_mtu_target(value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err("MTU probe target is required".into());
    }
    if trimmed.len() > 253 {
        return Err("MTU probe target is too long".into());
    }
    if trimmed
        .chars()
        .any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return Err("MTU probe target must not contain whitespace or control characters".into());
    }
    if trimmed.contains("://") || trimmed.contains('/') {
        return Err("enter an IPv4 address or hostname such as 1.1.1.1".into());
    }
    Ok(trimmed.to_string())
}

/// Validates the MCP listen port accepted by `mcp.enable`.
pub(crate) fn validate_mcp_port(text: &str) -> Result<i32, String> {
    let port: i32 = text
        .trim()
        .parse()
        .map_err(|_| "MCP port must be a number between 1024 and 65535".to_string())?;
    if !(1024..=65535).contains(&port) {
        return Err("MCP port must be between 1024 and 65535".into());
    }
    Ok(port)
}

fn check_tone(level: &str) -> Tone {
    match level {
        "pass" => Tone::Success,
        "warn" => Tone::Warning,
        "danger" | "error" => Tone::Danger,
        _ => Tone::Neutral,
    }
}

#[cfg(test)]
mod tests;
