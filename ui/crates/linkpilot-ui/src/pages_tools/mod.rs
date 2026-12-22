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
use crate::{LoadKind, OpTag, UiApp};

mod diagnostics;
mod health;
mod mcp;
mod mtu;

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
