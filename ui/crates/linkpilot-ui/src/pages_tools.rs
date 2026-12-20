//! Tool pages: Diagnostics, Health (TUN/WFP), MTU, NAT Detection and AI Assistant.
//!
//! Every page renders from the same Phase 1 backend snapshots used by the
//! other pages and submits mutations through `UiApp::start_op` so validation,
//! confirmations and write queues stay consistent across the shell.

use cpui::{IconName, TableColumn, Tone, Ui};

use crate::design::{
    button_group, danger_button_theme, disabled_button_theme, empty_state, excerpt, form_row,
    group_surface, health_tun_columns, info_tip, meta_pair, notice, notice_auto,
    notice_with_detail, page_header_with, split_row, status_text, SUMMARY_MAX_CHARS,
};
use crate::pages::{alert_error, field_label, loading_row};
use crate::util::*;
use crate::{LoadKind, OpTag, UiApp};

pub(crate) const AI_PROTOCOLS: [(&str, &str, &str); 3] = [
    (
        "openai",
        "OpenAI Chat Completions",
        "OpenAI Chat Completions",
    ),
    ("anthropic", "Anthropic Messages", "Anthropic Messages"),
    ("responses", "OpenAI Responses", "OpenAI Responses"),
];

pub(crate) const AI_AUTH_MODES: [(&str, &str, &str); 3] = [
    ("", "自动", "Auto"),
    ("bearer", "Bearer", "Bearer"),
    ("x-api-key", "x-api-key", "x-api-key"),
];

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

/// Local pre-validation for custom STUN server input, mirroring the backend's
/// host[:port] (IPv4/hostname, optional STUN scheme, IPv4 only) rules.
pub(crate) fn validate_nat_server_input(
    name: &str,
    address: &str,
) -> Result<(String, String), String> {
    let name_trim = name.trim();
    if name_trim.chars().count() > 40 {
        return Err("STUN server name must be at most 40 characters".into());
    }
    if name_trim.chars().any(char::is_control) {
        return Err("STUN server name must not contain control characters".into());
    }
    let addr = address.trim();
    if addr.is_empty() {
        return Err("STUN server address is required".into());
    }
    if addr.len() > 255 {
        return Err("STUN server address is too long".into());
    }
    if addr.chars().any(|ch| ch.is_whitespace() || ch.is_control()) {
        return Err("STUN server address must not contain whitespace".into());
    }
    let lower = addr.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("stun://")
        .or_else(|| lower.strip_prefix("stun:"))
        .unwrap_or(&lower);
    if rest.is_empty() {
        return Err("STUN server address is required".into());
    }
    if rest
        .chars()
        .any(|ch| matches!(ch, '/' | '?' | '#' | '@' | '[' | ']'))
    {
        return Err("STUN server must be an IPv4 address or hostname with optional port".into());
    }
    if let Some((host, port_text)) = rest.rsplit_once(':') {
        if host.is_empty() || host.contains(':') {
            return Err(
                "STUN server must be an IPv4 address or hostname with optional port".into(),
            );
        }
        if port_text.is_empty() {
            return Err("STUN port must be between 1 and 65535".into());
        }
        if !port_text.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err("STUN port must be a number".into());
        }
        let port: u32 = port_text
            .parse()
            .map_err(|_| "STUN port must be between 1 and 65535".to_string())?;
        if !(1..=65535).contains(&port) {
            return Err("STUN port must be between 1 and 65535".into());
        }
    }
    Ok((name_trim.to_string(), addr.to_string()))
}

/// Builds the `config` object sent to `ai.saveConfig` / `ai.models` after
/// mirroring the backend's URL and protocol validation.
pub(crate) fn build_ai_config(
    protocol: &str,
    auth_mode: &str,
    base_url: &str,
    model: &str,
) -> Result<serde_json::Value, String> {
    if !AI_PROTOCOLS.iter().any(|(id, _, _)| *id == protocol) {
        return Err(format!("unsupported AI protocol: {protocol}"));
    }
    let auth = if auth_mode == "auto" { "" } else { auth_mode };
    if !AI_AUTH_MODES.iter().any(|(id, _, _)| *id == auth) {
        return Err(format!("unsupported AI auth mode: {auth_mode}"));
    }
    let base = base_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err("base URL is required".into());
    }
    if base.len() > 2048 {
        return Err("base URL is too long".into());
    }
    if base.chars().any(|ch| ch.is_whitespace() || ch.is_control()) {
        return Err("base URL must not contain whitespace or control characters".into());
    }
    if base.contains('?') || base.contains('#') {
        return Err("base URL must not contain a query or fragment".into());
    }
    let lower = base.to_ascii_lowercase();
    let (scheme_https, rest) = if let Some(rest) = lower.strip_prefix("https://") {
        (true, rest)
    } else if let Some(rest) = lower.strip_prefix("http://") {
        (false, rest)
    } else {
        return Err("base URL must start with https:// (or http:// for localhost)".into());
    };
    let authority = rest.split('/').next().unwrap_or_default();
    if authority.is_empty() {
        return Err("base URL must include a host".into());
    }
    if authority.contains('@') {
        return Err("base URL must not contain credentials".into());
    }
    let origin = base
        .split_once("://")
        .map(|(_, remainder)| remainder.split('/').next().unwrap_or_default())
        .unwrap_or_default();
    let hostname = if let Some(after_bracket) = origin.strip_prefix('[') {
        after_bracket
            .split_once(']')
            .map(|(inside, _)| inside)
            .unwrap_or_default()
    } else if let Some((host, port_text)) = origin.rsplit_once(':') {
        if port_text.is_empty()
            || !port_text.bytes().all(|byte| byte.is_ascii_digit())
            || port_text
                .parse::<u32>()
                .map(|p| p == 0 || p > 65535)
                .unwrap_or(true)
        {
            return Err("base URL port must be between 1 and 65535".into());
        }
        host
    } else {
        origin
    };
    if hostname.is_empty() {
        return Err("base URL must include a host".into());
    }
    let local = hostname.eq_ignore_ascii_case("localhost")
        || hostname == "::1"
        || hostname == "0:0:0:0:0:0:0:1"
        || hostname
            .strip_prefix("127.")
            .map(|tail| !tail.is_empty() && tail.split('.').all(|part| part.parse::<u8>().is_ok()))
            .unwrap_or(false);
    if !scheme_https && !local {
        return Err("base URL must use HTTPS; HTTP is only allowed for localhost".into());
    }
    let model = model.trim();
    if model.is_empty() {
        return Err("model is required".into());
    }
    if model.len() > 200 {
        return Err("model must be at most 200 characters".into());
    }
    Ok(serde_json::json!({
        "protocol": protocol,
        "auth_mode": auth,
        "base_url": base,
        "model": model,
    }))
}

/// Validates the MCP listen port accepted by `ai.enableMcp`.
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

enum NatAction {
    Select(String),
    Remove(String),
    Reset,
}

fn check_tone(level: &str) -> Tone {
    match level {
        "pass" => Tone::Success,
        "warn" => Tone::Warning,
        "danger" | "error" => Tone::Danger,
        _ => Tone::Neutral,
    }
}

fn nat_state_tone(state: &str) -> Tone {
    match state {
        "completed" => Tone::Success,
        "running" | "inconclusive" => Tone::Warning,
        "error" => Tone::Danger,
        _ => Tone::Neutral,
    }
}

fn ai_state_tone(state: &str) -> Tone {
    match state {
        "completed" => Tone::Success,
        "waiting" | "running" => Tone::Warning,
        "error" => Tone::Danger,
        _ => Tone::Neutral,
    }
}

impl UiApp {
    fn submit_ai_config(&mut self, fetch_models: bool) {
        // `ai.models` ignores the model field (the backend substitutes a
        // discovery placeholder), so an empty model must not block listing.
        let model = if fetch_models && self.ai_model.trim().is_empty() {
            "model-discovery"
        } else {
            self.ai_model.as_str()
        };
        let config = match build_ai_config(
            &self.ai_protocol,
            &self.ai_auth_mode,
            &self.ai_base_url,
            model,
        ) {
            Ok(config) => config,
            Err(error) => {
                self.ai_config_err = Some(error.clone());
                self.toast_error(error);
                return;
            }
        };
        let key_text = self.ai_key_draft.trim().to_string();
        let key = if key_text.is_empty() {
            None
        } else {
            Some(key_text)
        };
        let clear_key = self.ai_clear_key && key.is_none();
        let tag = if fetch_models {
            OpTag::AiModels {
                config,
                key,
                clear_key,
            }
        } else {
            OpTag::AiSaveConfig {
                config,
                key,
                clear_key,
            }
        };
        self.ai_config_err = None;
        if fetch_models {
            self.ai_models_err = None;
        }
        self.start_op(tag);
    }

    pub(crate) fn page_diagnostics(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let page = self.page;
        page_header_with(
            ui,
            lang,
            page,
            tr(
                lang,
                "运行网络探测、查看结果与支持日志",
                "Run network probes, inspect results and support logs",
            ),
            |ui| {
                if ui
                    .button(tr(lang, "刷新", "Refresh"))
                    .ghost()
                    .icon(IconName::Refresh)
                    .clicked()
                {
                    self.start_load(LoadKind::Diagnostics);
                    self.start_load(LoadKind::Logs);
                    self.start_load(LoadKind::Adapters);
                }
            },
        );

        group_surface(ui, |ui| {
            ui.row()
                .w_fill()
                .items_center()
                .gap(10)
                .flex_wrap()
                .children(|ui| {
                    ui.heading(tr(lang, "网络诊断", "Network diagnostics"));
                    let state = self
                        .diagnostics
                        .as_ref()
                        .map(|snapshot| snapshot.state.clone())
                        .unwrap_or_else(|| "idle".into());
                    let tone = if state == "running" {
                        Tone::Warning
                    } else if state == "completed" {
                        Tone::Success
                    } else if state == "error" {
                        Tone::Danger
                    } else {
                        Tone::Neutral
                    };
                    status_text(ui, tone, &state);
                    if let Some(snapshot) = self.diagnostics.clone() {
                        if has_timestamp(&snapshot.started_at) {
                            ui.text(format!(
                                "{}: {}",
                                tr(lang, "开始时间", "Started"),
                                truncate_chars(&snapshot.started_at, 24)
                            ))
                            .text_sm()
                            .muted();
                        }
                        if !snapshot.target_ip.is_empty() {
                            ui.text(format!(
                                "{}: {}",
                                tr(lang, "目标", "Target"),
                                snapshot.target_ip
                            ))
                            .text_sm()
                            .mono()
                            .muted();
                        }
                    }
                });
            if let Some(error) = self.diagnostics_err.clone() {
                alert_error(ui, lang, "诊断读取失败", "Diagnostics failed", &error);
            }
            ui.separator();
            let adapters = self.adapters.clone();
            if adapters.is_empty() {
                ui.row()
                    .w_fill()
                    .gap(10)
                    .items_center()
                    .flex_wrap()
                    .children(|ui| {
                        ui.text(tr(lang, "尚未加载网卡列表。", "Adapter list not loaded."))
                            .text_sm()
                            .muted();
                        if ui
                            .button(tr(lang, "刷新网卡", "Refresh adapters"))
                            .clicked()
                        {
                            self.start_load(LoadKind::Adapters);
                        }
                    });
            } else {
                let mut updates: Vec<(String, bool)> = Vec::new();
                ui.row().w_fill().gap(12).flex_wrap().children(|ui| {
                    field_label(ui, tr(lang, "探测网卡", "Probe adapters"));
                    for adapter in &adapters {
                        let mut checked = self.diag_selected.contains(&adapter.id);
                        if ui
                            .checkbox(
                                &mut checked,
                                format!("{} ({})", adapter.name, adapter.address),
                            )
                            .changed()
                        {
                            updates.push((adapter.id.clone(), checked));
                        }
                    }
                });
                for (id, checked) in updates {
                    if checked {
                        self.diag_selected.insert(id);
                    } else {
                        self.diag_selected.remove(&id);
                    }
                }
            }
            let selected_ids: Vec<String> = adapters
                .iter()
                .filter(|adapter| self.diag_selected.contains(&adapter.id))
                .map(|adapter| adapter.id.clone())
                .collect();
            let running = self
                .diagnostics
                .as_ref()
                .map(|snapshot| snapshot.state == "running")
                .unwrap_or(false);
            let have_adapters = !adapters.is_empty();
            let selected_count = selected_ids.len();
            ui.row()
                .w_fill()
                .gap(8)
                .items_center()
                .flex_wrap()
                .children(|ui| {
                    let run_clicked = if running || !have_adapters {
                        ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                            ui.button(tr(lang, "开始诊断", "Run diagnostics"))
                                .primary()
                                .icon(IconName::Play)
                                .disabled(true)
                                .clicked()
                        })
                    } else {
                        ui.button(tr(lang, "开始诊断", "Run diagnostics"))
                            .primary()
                            .icon(IconName::Play)
                            .clicked()
                    };
                    if run_clicked {
                        if selected_ids.is_empty() {
                            self.toast_error(tr(
                                lang,
                                "请至少选择一个探测网卡",
                                "Select at least one adapter to probe",
                            ));
                        } else {
                            self.diagnostics_err = None;
                            self.start_op(OpTag::DiagnosticsRun {
                                adapter_ids: selected_ids.clone(),
                            });
                        }
                    }
                    let cancel_clicked = if running {
                        ui.with_theme(danger_button_theme(&ui.theme()), |ui| {
                            ui.button(tr(lang, "取消诊断", "Cancel diagnostics"))
                                .danger()
                                .icon(IconName::Stop)
                                .clicked()
                        })
                    } else {
                        ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                            ui.button(tr(lang, "取消诊断", "Cancel diagnostics"))
                                .icon(IconName::Stop)
                                .disabled(true)
                                .clicked()
                        })
                    };
                    if cancel_clicked {
                        self.start_op(OpTag::DiagnosticsCancel);
                    }
                    ui.text(format!(
                        "{}: {}",
                        tr(lang, "已选网卡", "Selected adapters"),
                        selected_count
                    ))
                    .text_sm()
                    .muted();
                });
            if let Some(snapshot) = self.diagnostics.clone() {
                if snapshot.total > 0 {
                    let fraction =
                        (snapshot.completed.max(0) as f64 / snapshot.total as f64).clamp(0.0, 1.0);
                    ui.progress(fraction);
                    ui.text(format!(
                        "{}: {} / {}",
                        tr(lang, "进度", "Progress"),
                        snapshot.completed,
                        snapshot.total
                    ))
                    .text_sm()
                    .tabular_nums(true)
                    .muted();
                }
                if !snapshot.error.is_empty() {
                    alert_error(ui, lang, "诊断失败", "Diagnostics error", &snapshot.error);
                }
            }
        });

        let results = self
            .diagnostics
            .as_ref()
            .map(|snapshot| snapshot.results.clone())
            .unwrap_or_default();
        if results.is_empty() {
            empty_state(
                ui,
                IconName::Wifi,
                tr(lang, "暂无诊断结果", "No diagnostic results yet"),
                tr(
                    lang,
                    "选择网卡并运行诊断后显示延迟、丢包与路由结果。",
                    "Run diagnostics on adapters to see latency, loss and route checks.",
                ),
            );
        } else {
            group_surface(ui, |ui| {
                for (result_index, result) in results.iter().enumerate() {
                    if result_index > 0 {
                        ui.separator();
                    }
                    ui.row()
                        .w_fill()
                        .items_center()
                        .gap(8)
                        .flex_wrap()
                        .children(|ui| {
                            ui.heading(if result.name.is_empty() {
                                result.adapter_id.clone()
                            } else {
                                result.name.clone()
                            });
                            let status_tone = if result.status == "available" {
                                Tone::Success
                            } else if result.status == "limited" {
                                Tone::Warning
                            } else {
                                Tone::Neutral
                            };
                            status_text(
                                ui,
                                status_tone,
                                if result.status.is_empty() {
                                    "unknown"
                                } else {
                                    &result.status
                                },
                            );
                            ui.text(format!("#{}", result.adapter_id))
                                .text_sm()
                                .mono()
                                .muted();
                            if !result.address.is_empty() {
                                ui.text(result.address.clone()).text_sm().mono().muted();
                            }
                        });
                    ui.row()
                        .w_fill()
                        .gap(14)
                        .items_center()
                        .flex_wrap()
                        .children(|ui| {
                            if result.loss_rate >= 0 {
                                meta_pair(
                                    ui,
                                    tr(lang, "丢包", "Loss"),
                                    &format!("{}%", result.loss_rate),
                                );
                            } else {
                                ui.text(tr(lang, "无 ICMP 测量", "No ICMP measurement"))
                                    .text_sm()
                                    .muted();
                            }
                            if result.avg_latency_ms >= 0 {
                                meta_pair(
                                    ui,
                                    tr(lang, "平均延迟", "Avg latency"),
                                    &format!("{} ms", result.avg_latency_ms),
                                );
                            }
                            if result.jitter_ms >= 0 {
                                meta_pair(
                                    ui,
                                    tr(lang, "抖动", "Jitter"),
                                    &format!("{} ms", result.jitter_ms),
                                );
                            }
                            meta_pair(
                                ui,
                                tr(lang, "收发", "Sent/recv"),
                                &format!("{}/{}", result.sent, result.received),
                            );
                            status_text(
                                ui,
                                if result.bound_tcp_ok {
                                    Tone::Success
                                } else {
                                    Tone::Warning
                                },
                                &format!(
                                    "{}: {}",
                                    tr(lang, "绑定 TCP 连通性", "Bound TCP"),
                                    if result.bound_tcp_ok { "ok" } else { "fail" }
                                ),
                            );
                            if !result.target_ip.is_empty() {
                                ui.text(format!(
                                    "{}: {}",
                                    tr(lang, "目标", "Target"),
                                    result.target_ip
                                ))
                                .text_sm()
                                .mono()
                                .muted();
                            }
                            if has_timestamp(&result.completed_at) {
                                ui.text(format!(
                                    "{}: {}",
                                    tr(lang, "完成时间", "Completed"),
                                    truncate_chars(&result.completed_at, 24)
                                ))
                                .text_sm()
                                .muted();
                            }
                        });
                    if !result.note.is_empty() || !result.bound_tcp_detail.is_empty() {
                        ui.collapsible(tr(lang, "探测详情", "Probe details"))
                            .children(|ui| {
                                if !result.note.is_empty() {
                                    ui.text(result.note.clone()).text_sm().muted().selectable();
                                }
                                if !result.bound_tcp_detail.is_empty() {
                                    ui.text(format!("TCP: {}", result.bound_tcp_detail))
                                        .text_sm()
                                        .mono()
                                        .muted()
                                        .selectable();
                                }
                            });
                    }
                    if !result.checks.is_empty() {
                        let columns = [
                            TableColumn::new(tr(lang, "检查项", "Check")).w(180),
                            TableColumn::new(tr(lang, "级别", "Level")).w(90),
                            TableColumn::new(tr(lang, "详情", "Detail")).w_fill(),
                            TableColumn::new(tr(lang, "模式", "Mode")).w(90),
                        ];
                        let height = (result.checks.len() as f32 * 30.0 + 40.0).clamp(90.0, 260.0);
                        ui.table(&columns, result.checks.len())
                            .h(height)
                            .show(|row, index| {
                                let check = &result.checks[index];
                                row.text(check.key.clone()).mono();
                                row.cell(|ui| {
                                    status_text(
                                        ui,
                                        check_tone(&check.level),
                                        if check.level.is_empty() {
                                            "info"
                                        } else {
                                            &check.level
                                        },
                                    );
                                });
                                row.text(excerpt(&check.detail, 120))
                                    .tooltip(check.detail.clone())
                                    .selectable();
                                row.text(check.mode.clone());
                            });
                    }
                }
            });
        }

        // Exportable log directory.
        group_surface(ui, |ui| {
            ui.row()
                .w_fill()
                .items_center()
                .gap(8)
                .flex_wrap()
                .children(|ui| {
                    ui.heading(tr(lang, "支持日志", "Support logs"));
                    ui.spacer();
                    if ui
                        .button(tr(lang, "刷新日志", "Refresh logs"))
                        .ghost()
                        .icon(IconName::Refresh)
                        .clicked()
                    {
                        self.start_load(LoadKind::Logs);
                    }
                    if ui
                        .button(tr(lang, "打开日志目录", "Open log directory"))
                        .icon(IconName::FolderOpen)
                        .clicked()
                    {
                        self.start_op(OpTag::DiagnosticsOpenLogDir);
                    }
                });
            if let Some(error) = self.logs_err.clone() {
                alert_error(ui, lang, "日志读取失败", "Logs failed", &error);
            }
            if let Some(error) = self.logs_open_err.clone() {
                alert_error(ui, lang, "导出路径无效", "Invalid export path", &error);
            }
            ui.row()
                .w_fill()
                .gap(10)
                .items_end()
                .flex_wrap()
                .children(|ui| {
                    ui.column().gap(4).w(440.0).children(|ui| {
                        field_label(ui, tr(lang, "导出到文件", "Export to file"));
                        ui.text_input(&mut self.logs_export_path)
                            .placeholder("C:\\logs\\linkpilot-support.log")
                            .mono()
                            .clearable()
                            .w_fill();
                    });
                    if ui
                        .button(tr(lang, "导出日志", "Export logs"))
                        .primary()
                        .icon(IconName::Download)
                        .clicked()
                    {
                        let path = self.logs_export_path.trim().to_string();
                        match linkpilot_ipc::validate_path(&path) {
                            Ok(()) => {
                                self.logs_open_err = None;
                                self.start_op(OpTag::DiagnosticsExportLogs { path });
                            }
                            Err(error) => {
                                self.logs_open_err = Some(error.clone());
                                self.toast_error(error);
                            }
                        }
                    }
                });
            if let Some(logs) = self.logs.clone() {
                ui.row()
                    .w_fill()
                    .gap(14)
                    .items_center()
                    .flex_wrap()
                    .children(|ui| {
                        ui.text(format!(
                            "{}: {}",
                            tr(lang, "目录", "Directory"),
                            truncate_chars(&logs.path, 56)
                        ))
                        .text_sm()
                        .mono()
                        .muted();
                        meta_pair(
                            ui,
                            tr(lang, "会话上限", "Max sessions"),
                            &logs.max_sessions.to_string(),
                        );
                        meta_pair(
                            ui,
                            tr(lang, "容量上限", "Max bytes"),
                            &format_bytes(logs.max_bytes),
                        );
                    });
                if logs.sessions.is_empty() {
                    empty_state(
                        ui,
                        IconName::FileText,
                        tr(lang, "暂无日志会话", "No log sessions yet"),
                        tr(
                            lang,
                            "捕获开始后会在此显示支持日志。",
                            "Captured sessions appear here after support logging starts.",
                        ),
                    );
                } else {
                    let sessions = logs.sessions.clone();
                    let columns = [
                        TableColumn::new(tr(lang, "会话 ID", "Session ID")).w(110),
                        TableColumn::new(tr(lang, "模式", "Mode")).w(60),
                        TableColumn::new(tr(lang, "开始", "Started")).w(105),
                        TableColumn::new(tr(lang, "结束", "Ended")).w(105),
                        TableColumn::new(tr(lang, "网卡", "Adapters")).w_fill(),
                        TableColumn::new(tr(lang, "大小", "Bytes")).w(65),
                        TableColumn::new(tr(lang, "原因", "Reason")).w(120),
                    ];
                    let height = (sessions.len() as f32 * 30.0 + 40.0).clamp(100.0, 280.0);
                    ui.table(&columns, sessions.len())
                        .h(height)
                        .show(|row, index| {
                            let session = &sessions[index];
                            row.text(truncate_chars(&session.id, 20)).mono();
                            row.text(if session.mode.is_empty() {
                                "—".to_string()
                            } else {
                                session.mode.clone()
                            });
                            row.text(truncate_chars(&session.started_at, 20));
                            row.text(truncate_chars(&session.ended_at, 20));
                            row.text(if session.adapters.is_empty() {
                                "—".to_string()
                            } else {
                                session.adapters.join(", ")
                            });
                            row.text(format_bytes(session.bytes));
                            row.text(truncate_chars(&session.reason, 36));
                        });
                    if let Some(latest) = sessions.last() {
                        let tail_start = latest
                            .text
                            .char_indices()
                            .rev()
                            .nth(3000)
                            .map(|(index, _)| index)
                            .unwrap_or(0);
                        let excerpt = latest.text[tail_start..].to_string();
                        ui.collapsible(tr(lang, "查看最近日志摘录", "Show latest log excerpt"))
                            .children(|ui| {
                                if excerpt.trim().is_empty() {
                                    ui.text(tr(lang, "日志为空", "Log is empty"))
                                        .text_sm()
                                        .muted();
                                } else {
                                    let t = ui.theme();
                                    ui.row().w_fill().items_start().gap(8).children(|ui| {
                                        ui.column().w(2).h(18).rounded_full().bg(t.border_strong);
                                        ui.text(excerpt.clone())
                                            .mono()
                                            .text_sm()
                                            .selectable()
                                            .w_fill();
                                    });
                                }
                            });
                    }
                }
            } else if self.logs_err.is_none() {
                loading_row(ui, lang);
            }
        });

        group_surface(ui, |ui| {
            ui.row().w_fill().items_center().gap(8).children(|ui| {
                ui.heading(tr(lang, "最近事件", "Recent events"));
                ui.text(format!("{} / 100", self.events.len()))
                    .text_sm()
                    .tabular_nums(true)
                    .muted();
                ui.spacer();
                let cleared = if self.events.is_empty() {
                    ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                        ui.button(tr(lang, "清空列表", "Clear list"))
                            .ghost()
                            .disabled(true)
                            .clicked()
                    })
                } else {
                    ui.button(tr(lang, "清空列表", "Clear list"))
                        .ghost()
                        .clicked()
                };
                if cleared {
                    self.events.clear();
                }
            });
            if self.events.is_empty() {
                ui.text(tr(
                    lang,
                    "尚未收到后端事件。",
                    "No backend events received yet.",
                ))
                .text_sm()
                .muted();
            } else {
                for entry in self.events.iter() {
                    ui.row().w_fill().gap(8).items_start().children(|ui| {
                        ui.text(format!("#{}", entry.seq)).text_sm().mono().muted();
                        ui.column().gap(1).w_fill().children(|ui| {
                            ui.row().gap(8).items_center().children(|ui| {
                                ui.text(entry.topic.clone())
                                    .mono()
                                    .text_sm()
                                    .font_semibold();
                                ui.text(truncate_chars(&entry.emitted_at, 24))
                                    .text_sm()
                                    .muted();
                            });
                            if !entry.summary.is_empty() {
                                ui.text(truncate_chars(&entry.summary, 160))
                                    .text_sm()
                                    .muted()
                                    .mono();
                            }
                        });
                    });
                }
            }
        });
    }

    pub(crate) fn page_health(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let selected_ids: Vec<String> = self
            .adapters
            .iter()
            .filter(|adapter| adapter.selected)
            .map(|adapter| adapter.id.clone())
            .collect();
        let page = self.page;
        let recheck_ids = selected_ids.clone();
        page_header_with(
            ui,
            lang,
            page,
            tr(
                lang,
                "检查 TUN 预检、WFP 状态并执行修复",
                "Inspect TUN preflight, WFP readiness and repairs",
            ),
            |ui| {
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
            },
        );
        if let Some(error) = self.engine_err.clone() {
            alert_error(
                ui,
                lang,
                "引擎状态读取失败",
                "Engine snapshot failed",
                &error,
            );
        }
        if let Some(error) = self.adapters_err.clone() {
            alert_error(ui, lang, "网卡列表读取失败", "Adapter list failed", &error);
        }
        if let Some(error) = self.tun_err.clone() {
            alert_error(ui, lang, "TUN 预检失败", "TUN preflight failed", &error);
        }

        group_surface(ui, |ui| {
            if let Some(tun) = self.tun.clone() {
                ui.row()
                    .w_fill()
                    .items_center()
                    .gap(8)
                    .flex_wrap()
                    .children(|ui| {
                        ui.heading(tr(lang, "TUN 预检", "TUN preflight"));
                        let tone = if tun.ready {
                            Tone::Success
                        } else {
                            Tone::Warning
                        };
                        status_text(ui, tone, if tun.ready { "ready" } else { "not ready" });
                        if has_timestamp(&tun.checked_at) {
                            ui.text(format!(
                                "{}: {}",
                                tr(lang, "检查时间", "Checked"),
                                truncate_chars(&tun.checked_at, 24)
                            ))
                            .text_sm()
                            .muted();
                        }
                    });
                ui.separator();
                let columns = health_tun_columns(ui.available_width());
                ui.grid_cols(columns).w_fill().gap(8).children(|ui| {
                    let checks = [
                        (tr(lang, "管理员权限", "Elevated"), tun.host_elevated),
                        (
                            tr(lang, "权限代理可用", "Privilege broker"),
                            tun.privilege_broker_available,
                        ),
                        (
                            tr(lang, "引擎可用", "Engine available"),
                            tun.engine_available,
                        ),
                        (
                            tr(lang, "sing-box 可用", "sing-box available"),
                            tun.sing_box_available,
                        ),
                        (tr(lang, "WFP 就绪", "WFP ready"), tun.wfp_ready),
                        (
                            tr(lang, "请求严格路由", "Strict route requested"),
                            tun.strict_route_requested,
                        ),
                        (
                            tr(lang, "生效严格路由", "Effective strict route"),
                            tun.effective_strict_route,
                        ),
                    ];
                    for (label, ok) in checks {
                        let t = ui.theme();
                        let color = if ok { t.success } else { t.warning };
                        ui.row()
                            .w_fill()
                            .min_h(28)
                            .items_center()
                            .gap(6)
                            .py(2)
                            .children(|ui| {
                                ui.icon(if ok {
                                    IconName::Success
                                } else {
                                    IconName::Warning
                                })
                                .size(14)
                                .text_color(color);
                                ui.text(label.to_string()).text_sm();
                                ui.text(if ok {
                                    tr(lang, "是", "yes")
                                } else {
                                    tr(lang, "否", "no")
                                })
                                .text_sm()
                                .muted();
                            });
                    }
                });
                if !tun.selected_adapter_ids.is_empty() {
                    ui.row()
                        .w_fill()
                        .gap(6)
                        .flex_wrap()
                        .items_center()
                        .children(|ui| {
                            field_label(ui, tr(lang, "预检网卡", "Preflight adapters"));
                            ui.text(tun.selected_adapter_ids.join(", "))
                                .text_sm()
                                .mono()
                                .muted();
                        });
                }
                if !tun.wfp_detail.is_empty() {
                    ui.collapsible(tr(lang, "WFP 详情", "WFP details"))
                        .children(|ui| {
                            ui.text(tun.wfp_detail.clone())
                                .text_sm()
                                .muted()
                                .selectable();
                        });
                }
                if !tun.foreign_tun.is_empty() {
                    notice_with_detail(
                        ui,
                        lang,
                        Tone::Warning,
                        Some(tr(
                            lang,
                            "检测到外部 TUN 适配器",
                            "Foreign TUN adapter detected",
                        )),
                        &excerpt(&tun.foreign_tun, SUMMARY_MAX_CHARS),
                        &tun.foreign_tun,
                    );
                }
                if !tun.shared_gateway_risks.is_empty() {
                    let risks = tun.shared_gateway_risks.join("\n");
                    notice_with_detail(
                        ui,
                        lang,
                        Tone::Warning,
                        Some(tr(lang, "共享网关风险", "Shared gateway risks")),
                        &excerpt(&risks, SUMMARY_MAX_CHARS),
                        &risks,
                    );
                }
                if !tun.network_risks.is_empty() {
                    let risks = tun.network_risks.join("\n");
                    notice_with_detail(
                        ui,
                        lang,
                        Tone::Warning,
                        Some(tr(lang, "网络风险", "Network risks")),
                        &excerpt(&risks, SUMMARY_MAX_CHARS),
                        &risks,
                    );
                }
                if !tun.issues.is_empty() {
                    let issues = tun.issues.clone();
                    let columns = [
                        TableColumn::new(tr(lang, "级别", "Level")).w(90),
                        TableColumn::new(tr(lang, "代码", "Code")).w(150),
                        TableColumn::new(tr(lang, "标题", "Title")).w(220),
                        TableColumn::new(tr(lang, "详情", "Detail")).w_fill(),
                    ];
                    let height = (issues.len() as f32 * 30.0 + 40.0).clamp(90.0, 260.0);
                    ui.table(&columns, issues.len())
                        .h(height)
                        .show(|row, index| {
                            let issue = &issues[index];
                            row.cell(|ui| {
                                status_text(
                                    ui,
                                    check_tone(&issue.level),
                                    if issue.level.is_empty() {
                                        "info"
                                    } else {
                                        &issue.level
                                    },
                                );
                            });
                            row.text(issue.code.clone()).mono();
                            row.text(issue.title.clone());
                            row.text(excerpt(&issue.detail, 120))
                                .tooltip(issue.detail.clone())
                                .selectable();
                        });
                }
            } else {
                loading_row(ui, lang);
            }
            ui.separator();
            ui.row()
                .w_fill()
                .items_center()
                .gap(8)
                .flex_wrap()
                .children(|ui| {
                    let t = ui.theme();
                    ui.text(tr(lang, "WFP 修复", "WFP repair"))
                        .text_sm()
                        .font_semibold()
                        .text_color(t.foreground);
                    ui.text(tr(lang, "需要管理员权限", "Requires administrator rights"))
                        .text_sm()
                        .muted();
                    info_tip(
                        ui,
                        tr(lang, "修复说明", "Repair details"),
                        tr(
                            lang,
                            "修复操作会尝试重新启动基础筛选引擎并安装/修复 LinkPilot 的 WFP 规则，可能短暂影响其他使用 WFP 的网络软件。",
                            "Repair attempts to restart the Base Filtering Engine and install or repair LinkPilot WFP rules, which may briefly affect other WFP-based network software.",
                        ),
                    );
                    ui.spacer();
                    if ui.with_theme(danger_button_theme(&ui.theme()), |ui| {
                        ui.button(tr(lang, "修复 WFP", "Repair WFP"))
                            .danger()
                            .icon(IconName::Wrench)
                            .clicked()
                    }) {
                        ui.open_dialog("confirm-wfp-repair");
                    }
                });
            if let Some(error) = self.wfp_err.clone() {
                alert_error(ui, lang, "WFP 修复失败", "WFP repair failed", &error);
            }
            if ui
                .alert_dialog(
                    "confirm-wfp-repair",
                    tr(
                        lang,
                        "修复 Windows 过滤平台 (WFP)？",
                        "Repair Windows Filtering Platform (WFP)?",
                    ),
                )
                .description(tr(
                    lang,
                    "此操作会修改系统筛选引擎与 LinkPilot 的 WFP 规则，可能短暂影响其他使用 WFP 的网络软件。",
                    "This changes the Base Filtering Engine and LinkPilot WFP filters, and may briefly affect other WFP-based network software.",
                ))
                .confirm(tr(lang, "确认修复", "Repair"))
                .cancel(tr(lang, "取消", "Cancel"))
                .danger()
                .confirmed()
            {
                self.wfp_err = None;
                self.start_op(OpTag::WfpRepair);
            }
            if let Some(repair) = self.wfp_result.clone() {
                ui.separator();
                ui.row()
                    .w_fill()
                    .gap(14)
                    .items_center()
                    .flex_wrap()
                    .children(|ui| {
                        let flags = [
                            (tr(lang, "已提权", "Elevated"), repair.elevated),
                            (tr(lang, "BFE 运行中", "BFE running"), repair.bfe_running),
                            (tr(lang, "引擎就绪", "Engine ready"), repair.engine_ready),
                            (
                                tr(lang, "尝试修复", "Repair attempted"),
                                repair.repair_attempted,
                            ),
                        ];
                        for (label, ok) in flags {
                            status_text(
                                ui,
                                if ok { Tone::Success } else { Tone::Warning },
                                &format!(
                                    "{}: {}",
                                    label,
                                    if ok {
                                        tr(lang, "是", "yes")
                                    } else {
                                        tr(lang, "否", "no")
                                    }
                                ),
                            );
                        }
                        status_text(
                            ui,
                            if repair.repaired {
                                Tone::Success
                            } else {
                                Tone::Warning
                            },
                            if repair.repaired {
                                "repaired"
                            } else {
                                "not repaired"
                            },
                        );
                    });
                if !repair.detail.is_empty() {
                    ui.collapsible(tr(lang, "修复详情", "Repair details"))
                        .children(|ui| {
                            ui.text(repair.detail.clone())
                                .text_sm()
                                .muted()
                                .selectable();
                        });
                }
            }
        });
    }

    pub(crate) fn page_mtu(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let page = self.page;
        page_header_with(
            ui,
            lang,
            page,
            tr(
                lang,
                "探测路径 MTU，应用到网卡或恢复原始值",
                "Probe path MTU, apply it or restore the original value",
            ),
            |ui| {
                if ui
                    .button(tr(lang, "刷新网卡", "Refresh adapters"))
                    .ghost()
                    .icon(IconName::Refresh)
                    .clicked()
                {
                    self.start_load(LoadKind::Adapters);
                }
            },
        );
        let adapters = self.adapters.clone();
        if adapters.is_empty() {
            if let Some(error) = self.adapters_err.clone() {
                alert_error(ui, lang, "网卡列表读取失败", "Adapter list failed", &error);
            } else {
                empty_state(
                    ui,
                    IconName::Wifi,
                    tr(lang, "没有可用网卡", "No adapters found"),
                    tr(
                        lang,
                        "刷新网卡后再读取或探测 MTU。",
                        "Refresh adapters before reading or probing MTU.",
                    ),
                );
            }
            return;
        }
        let adapter_options: Vec<(String, String)> = adapters
            .iter()
            .map(|adapter| {
                (
                    adapter.id.clone(),
                    format!("{} ({})", adapter.name, adapter.address),
                )
            })
            .collect();
        if !adapter_options
            .iter()
            .any(|(id, _)| id == &self.mtu_adapter_id)
        {
            self.mtu_adapter_id = adapter_options[0].0.clone();
        }
        if let Some(error) = self.mtu_err.clone() {
            alert_error(ui, lang, "MTU 操作失败", "MTU operation failed", &error);
        }
        if let Some(message) = self.mtu_apply_msg.clone() {
            notice_auto(
                ui,
                lang,
                Tone::Success,
                Some(tr(lang, "MTU 状态", "MTU status")),
                &message,
            );
        }
        group_surface(ui, |ui| {
            ui.row()
                .w_fill()
                .gap(10)
                .items_end()
                .flex_wrap()
                .children(|ui| {
                    ui.column().gap(4).w(300.0).children(|ui| {
                        field_label(ui, tr(lang, "网卡", "Adapter"));
                        let mut adapter_value = self.mtu_adapter_id.clone();
                        if ui
                            .select(&mut adapter_value, &adapter_options)
                            .w_fill()
                            .changed()
                        {
                            self.mtu_adapter_id = adapter_value;
                            self.mtu_current = None;
                            self.mtu_result = None;
                            self.mtu_apply_msg = None;
                        }
                    });
                    ui.column().gap(4).w(180.0).children(|ui| {
                        field_label(ui, tr(lang, "探测目标", "Probe target"));
                        ui.text_input(&mut self.mtu_target)
                            .placeholder("1.1.1.1")
                            .mono()
                            .clearable()
                            .w_fill();
                    });
                    if ui
                        .button(tr(lang, "读取当前 MTU", "Read current MTU"))
                        .icon(IconName::Download)
                        .clicked()
                    {
                        self.mtu_err = None;
                        self.start_op(OpTag::MtuCurrent {
                            adapter_id: self.mtu_adapter_id.clone(),
                        });
                    }
                    if ui
                        .button(tr(lang, "探测 MTU", "Detect MTU"))
                        .primary()
                        .icon(IconName::Wifi)
                        .clicked()
                    {
                        match validate_mtu_target(&self.mtu_target) {
                            Ok(target) => {
                                self.mtu_err = None;
                                self.start_op(OpTag::MtuDetect {
                                    adapter_id: self.mtu_adapter_id.clone(),
                                    target,
                                });
                            }
                            Err(error) => self.toast_error(error),
                        }
                    }
                    if ui
                        .button(tr(lang, "取消探测", "Cancel detection"))
                        .ghost()
                        .icon(IconName::Stop)
                        .clicked()
                    {
                        self.start_op(OpTag::MtuCancel);
                    }
                });
        });

        if let Some(info) = self.mtu_current.clone() {
            group_surface(ui, |ui| {
                ui.row()
                    .w_fill()
                    .items_center()
                    .gap(8)
                    .flex_wrap()
                    .children(|ui| {
                        ui.heading(tr(lang, "当前 MTU", "Current MTU"));
                        status_text(
                            ui,
                            if info.current != info.original {
                                Tone::Warning
                            } else {
                                Tone::Success
                            },
                            if info.current != info.original {
                                tr(lang, "已修改", "modified")
                            } else {
                                tr(lang, "原始值", "original")
                            },
                        );
                        ui.row().gap(14).items_center().flex_wrap().children(|ui| {
                            meta_pair(ui, tr(lang, "当前", "Current"), &info.current.to_string());
                            meta_pair(ui, tr(lang, "原始", "Original"), &info.original.to_string());
                        });
                    });
                kv(
                    ui,
                    tr(lang, "网卡", "Adapter"),
                    format!("{} ({})", info.adapter_id, info.address),
                );
                if !info.guid.is_empty() {
                    kv_mono(ui, "GUID", info.guid.clone());
                }
                kv(ui, tr(lang, "接口索引", "If index"), info.if_index);
            });
        }

        if let Some(result) = self.mtu_result.clone() {
            group_surface(ui, |ui| {
                ui.row()
                    .w_fill()
                    .items_center()
                    .gap(8)
                    .flex_wrap()
                    .children(|ui| {
                        ui.heading(tr(lang, "探测结果", "Detection result"));
                        status_text(
                            ui,
                            if result.recommended > 0 {
                                Tone::Success
                            } else {
                                Tone::Warning
                            },
                            &format!(
                                "{}: {}",
                                tr(lang, "建议 MTU", "Recommended"),
                                result.recommended
                            ),
                        );
                        if result.at_limit {
                            status_text(ui, Tone::Warning, tr(lang, "达到上限", "At limit"));
                        }
                        if !result.tested_at.is_empty() {
                            ui.text(format!(
                                "{}: {}",
                                tr(lang, "测试时间", "Tested"),
                                truncate_chars(&result.tested_at, 24)
                            ))
                            .text_sm()
                            .muted();
                        }
                    });
                kv(ui, tr(lang, "目标", "Target"), result.target.clone());
                if result.at_limit {
                    notice(
                        ui,
                        Tone::Warning,
                        Some(tr(lang, "达到探测上限", "Probe limit reached")),
                        tr(
                            lang,
                            "探测在测试上限处停止，实际路径 MTU 可能更高。",
                            "The probe stopped at its upper bound; the real path MTU may be higher.",
                        ),
                    );
                }
                let apply_adapter = if result.info.adapter_id.is_empty() {
                    self.mtu_adapter_id.clone()
                } else {
                    result.info.adapter_id.clone()
                };
                let restore_adapter = self
                    .mtu_current
                    .as_ref()
                    .map(|info| info.adapter_id.clone())
                    .filter(|id| !id.is_empty())
                    .unwrap_or_else(|| apply_adapter.clone());
                let recommended = result.recommended;
                let apply_id = apply_adapter.clone();
                let restore_id = restore_adapter.clone();
                let apply_enabled = recommended > 0 && !apply_adapter.is_empty();
                crate::design::action_row(ui, |ui| {
                    let apply_clicked = if apply_enabled {
                        ui.button(tr(lang, "应用建议 MTU", "Apply recommended MTU"))
                            .primary()
                            .icon(IconName::Check)
                            .clicked()
                    } else {
                        ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                            ui.button(tr(lang, "应用建议 MTU", "Apply recommended MTU"))
                                .primary()
                                .icon(IconName::Check)
                                .disabled(true)
                                .clicked()
                        })
                    };
                    if apply_clicked {
                        ui.open_dialog("confirm-mtu-apply");
                    }
                    let restore_clicked = if restore_adapter.is_empty() {
                        ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                            ui.button(tr(lang, "恢复原始 MTU", "Restore original MTU"))
                                .icon(IconName::RotateCcw)
                                .disabled(true)
                                .clicked()
                        })
                    } else {
                        ui.with_theme(danger_button_theme(&ui.theme()), |ui| {
                            ui.button(tr(lang, "恢复原始 MTU", "Restore original MTU"))
                                .danger()
                                .icon(IconName::RotateCcw)
                                .clicked()
                        })
                    };
                    if restore_clicked {
                        ui.open_dialog("confirm-mtu-restore");
                    }
                });
                if ui
                    .alert_dialog(
                        "confirm-mtu-apply",
                        tr(lang, "应用建议 MTU？", "Apply the recommended MTU?"),
                    )
                    .description(format!(
                        "{}: {} -> {} ({}). {}",
                        tr(lang, "网卡", "Adapter"),
                        apply_adapter,
                        recommended,
                        tr(lang, "需要管理员权限", "requires elevation"),
                        tr(
                            lang,
                            "此操作会修改系统网卡的 MTU 设置。",
                            "This changes the system adapter's MTU setting."
                        )
                    ))
                    .confirm(tr(lang, "应用", "Apply"))
                    .cancel(tr(lang, "取消", "Cancel"))
                    .danger()
                    .confirmed()
                {
                    self.mtu_apply_msg = None;
                    self.start_op(OpTag::MtuApply {
                        adapter_id: apply_id,
                    });
                }
                if ui
                    .alert_dialog(
                        "confirm-mtu-restore",
                        tr(
                            lang,
                            "恢复网卡原始 MTU？",
                            "Restore the adapter's original MTU?",
                        ),
                    )
                    .description(format!(
                        "{}: {} ({}). {}",
                        tr(lang, "网卡", "Adapter"),
                        restore_adapter,
                        tr(
                            lang,
                            "恢复后端记录的原始值",
                            "restores the original value recorded by the backend"
                        ),
                        tr(
                            lang,
                            "此操作会修改系统网卡的 MTU 设置。",
                            "This changes the system adapter's MTU setting."
                        )
                    ))
                    .confirm(tr(lang, "恢复", "Restore"))
                    .cancel(tr(lang, "取消", "Cancel"))
                    .danger()
                    .confirmed()
                {
                    self.mtu_apply_msg = None;
                    self.start_op(OpTag::MtuRestore {
                        adapter_id: restore_id,
                    });
                }
            });
        }
    }

    pub(crate) fn page_nat(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let page = self.page;
        page_header_with(
            ui,
            lang,
            page,
            tr(
                lang,
                "检测 NAT 类型，管理 STUN 服务器与防火墙",
                "Detect NAT type, manage STUN servers and firewall",
            ),
            |ui| {
                if ui
                    .button(tr(lang, "刷新", "Refresh"))
                    .ghost()
                    .icon(IconName::Refresh)
                    .clicked()
                {
                    self.start_load(LoadKind::Adapters);
                    self.start_load(LoadKind::Nat);
                    self.start_op(OpTag::NatServers);
                    self.start_op(OpTag::NatFirewallState);
                }
            },
        );
        let adapters = self.adapters.clone();
        if adapters.is_empty() {
            if let Some(error) = self.adapters_err.clone() {
                alert_error(ui, lang, "网卡列表读取失败", "Adapter list failed", &error);
            }
            ui.row()
                .w_fill()
                .gap(10)
                .items_center()
                .flex_wrap()
                .children(|ui| {
                    ui.text(tr(
                        lang,
                        "尚未加载网卡列表，无法检测 NAT。",
                        "Adapter list not loaded; NAT detection needs an adapter.",
                    ))
                    .text_sm()
                    .muted();
                    if ui
                        .button(tr(lang, "刷新网卡", "Refresh adapters"))
                        .clicked()
                    {
                        self.start_load(LoadKind::Adapters);
                    }
                });
        } else {
            let adapter_options: Vec<(String, String)> = adapters
                .iter()
                .map(|adapter| {
                    (
                        adapter.id.clone(),
                        format!("{} ({})", adapter.name, adapter.address),
                    )
                })
                .collect();
            if !adapter_options
                .iter()
                .any(|(id, _)| id == &self.nat_adapter_id)
            {
                self.nat_adapter_id = adapter_options[0].0.clone();
            }
            let servers = self.nat_servers.clone();
            let server_options: Vec<(String, String)> = servers
                .as_ref()
                .map(|snapshot| {
                    snapshot
                        .servers
                        .iter()
                        .map(|server| {
                            (
                                server.id.clone(),
                                format!("{} — {}", server.name, server.address),
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            let selected_server_id = servers
                .as_ref()
                .map(|snapshot| snapshot.selected_id.clone())
                .unwrap_or_default();
            let running = self
                .nat
                .as_ref()
                .map(|snapshot| snapshot.state == "running")
                .unwrap_or(false);
            group_surface(ui, |ui| {
                ui.row()
                    .w_fill()
                    .items_center()
                    .gap(8)
                    .flex_wrap()
                    .children(|ui| {
                        ui.heading(tr(lang, "NAT 检测", "NAT detection"));
                        if let Some(nat) = self.nat.clone() {
                            if !nat.state.is_empty() {
                                status_text(ui, nat_state_tone(&nat.state), &nat.state);
                            }
                        }
                    });
                if let Some(error) = self.nat_err.clone() {
                    alert_error(ui, lang, "NAT 检测失败", "NAT detection failed", &error);
                }
                ui.row()
                    .w_fill()
                    .gap(10)
                    .items_end()
                    .flex_wrap()
                    .children(|ui| {
                        ui.column().gap(4).w(300.0).children(|ui| {
                            field_label(ui, tr(lang, "检测网卡", "Adapter"));
                            let mut adapter_value = self.nat_adapter_id.clone();
                            if ui
                                .select(&mut adapter_value, &adapter_options)
                                .w_fill()
                                .changed()
                            {
                                self.nat_adapter_id = adapter_value;
                            }
                        });
                        ui.column().gap(4).w(320.0).children(|ui| {
                            field_label(ui, tr(lang, "STUN 服务器", "STUN server"));
                            if server_options.is_empty() {
                                ui.text(tr(
                                    lang,
                                    "将使用后端默认服务器",
                                    "Backend default will be used",
                                ))
                                .text_sm()
                                .muted();
                            } else {
                                let mut server_value = selected_server_id.clone();
                                if ui
                                    .select(&mut server_value, &server_options)
                                    .w_fill()
                                    .changed()
                                {
                                    self.start_op(OpTag::NatSelectServer { id: server_value });
                                }
                            }
                        });
                        let run_clicked = if running || self.nat_adapter_id.is_empty() {
                            ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                                ui.button(tr(lang, "开始检测", "Run detection"))
                                    .primary()
                                    .icon(IconName::Play)
                                    .disabled(true)
                                    .clicked()
                            })
                        } else {
                            ui.button(tr(lang, "开始检测", "Run detection"))
                                .primary()
                                .icon(IconName::Play)
                                .clicked()
                        };
                        if run_clicked {
                            let server_id = if selected_server_id.is_empty() {
                                None
                            } else {
                                Some(selected_server_id.clone())
                            };
                            self.nat_err = None;
                            self.start_op(OpTag::NatRun {
                                adapter_id: self.nat_adapter_id.clone(),
                                server_id,
                            });
                        }
                        let cancel_clicked = if running {
                            ui.with_theme(danger_button_theme(&ui.theme()), |ui| {
                                ui.button(tr(lang, "取消检测", "Cancel detection"))
                                    .danger()
                                    .icon(IconName::Stop)
                                    .clicked()
                            })
                        } else {
                            ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                                ui.button(tr(lang, "取消检测", "Cancel detection"))
                                    .icon(IconName::Stop)
                                    .disabled(true)
                                    .clicked()
                            })
                        };
                        if cancel_clicked {
                            self.start_op(OpTag::NatCancel);
                        }
                    });
                if let Some(nat) = self.nat.clone() {
                    if nat_has_result(&nat) {
                        ui.separator();
                        ui.row()
                            .w_fill()
                            .items_center()
                            .gap(8)
                            .flex_wrap()
                            .children(|ui| {
                                ui.heading(if nat.name.is_empty() {
                                    nat.adapter_id.clone()
                                } else {
                                    nat.name.clone()
                                });
                                if !nat.nat_type.is_empty() {
                                    status_text(
                                        ui,
                                        nat_state_tone(if nat.nat_type == "full_cone" {
                                            "completed"
                                        } else if nat.nat_type == "inconclusive" {
                                            "inconclusive"
                                        } else {
                                            ""
                                        }),
                                        &nat.nat_type,
                                    );
                                }
                                if !nat.mapping_behavior.is_empty() {
                                    meta_pair(
                                        ui,
                                        tr(lang, "映射行为", "Mapping"),
                                        &nat.mapping_behavior,
                                    );
                                }
                                if !nat.filtering_behavior.is_empty() {
                                    meta_pair(
                                        ui,
                                        tr(lang, "过滤行为", "Filtering"),
                                        &nat.filtering_behavior,
                                    );
                                }
                                if nat.host_firewall_limited {
                                    status_text(
                                        ui,
                                        Tone::Warning,
                                        tr(lang, "可能受主机防火墙限制", "Host firewall may limit"),
                                    );
                                }
                            });
                        ui.row()
                            .w_fill()
                            .gap(14)
                            .flex_wrap()
                            .items_center()
                            .children(|ui| {
                                if !nat.address.is_empty() {
                                    meta_pair(
                                        ui,
                                        tr(lang, "网卡", "Adapter"),
                                        &format!("{} ({})", nat.adapter_id, nat.address),
                                    );
                                }
                                if !nat.public_endpoint.is_empty() {
                                    meta_pair(
                                        ui,
                                        tr(lang, "公网端点", "Public endpoint"),
                                        &nat.public_endpoint,
                                    );
                                }
                                if !nat.server.is_empty() {
                                    meta_pair(ui, "server", &nat.server);
                                }
                                if nat.duration_ms > 0 {
                                    meta_pair(
                                        ui,
                                        tr(lang, "耗时", "Duration"),
                                        &format!("{} ms", nat.duration_ms),
                                    );
                                }
                            });
                        if !nat.detail.is_empty() {
                            ui.collapsible(tr(lang, "检测详情", "Detection details"))
                                .children(|ui| {
                                    ui.text(nat.detail.clone()).text_sm().muted().selectable();
                                });
                        }
                        if nat.host_firewall_limited {
                            notice(
                            ui,
                            Tone::Warning,
                            Some(tr(lang, "检测结果可能不准确", "Result may be limited")),
                            tr(
                                lang,
                                "Windows 防火墙可能拦截了 STUN 响应；放行后重试。",
                                "Windows Firewall may block STUN responses; allow it and retry.",
                            ),
                        );
                        }
                        if has_timestamp(&nat.started_at) || has_timestamp(&nat.completed_at) {
                            ui.row().w_fill().gap(8).flex_wrap().children(|ui| {
                                if has_timestamp(&nat.started_at) {
                                    ui.text(format!(
                                        "{}: {}",
                                        tr(lang, "开始", "Started"),
                                        truncate_chars(&nat.started_at, 24)
                                    ))
                                    .text_sm()
                                    .muted();
                                }
                                if has_timestamp(&nat.completed_at) {
                                    ui.text(format!(
                                        "{}: {}",
                                        tr(lang, "完成", "Completed"),
                                        truncate_chars(&nat.completed_at, 24)
                                    ))
                                    .text_sm()
                                    .muted();
                                }
                            });
                        }
                        if !nat.attempts.is_empty() {
                            let attempts = nat.attempts.clone();
                            let columns = [
                                TableColumn::new(tr(lang, "服务器", "Server")).w(200),
                                TableColumn::new(tr(lang, "解析地址", "Resolved")).w(160),
                                TableColumn::new(tr(lang, "结果", "Code")).w(100),
                                TableColumn::new(tr(lang, "详情", "Detail")).w_fill(),
                                TableColumn::new(tr(lang, "耗时", "MS")).w(80),
                            ];
                            let height = (attempts.len() as f32 * 40.0 + 40.0).clamp(90.0, 260.0);
                            ui.table(&columns, attempts.len())
                                .row_height(40.0)
                                .h(height)
                                .show(|row, index| {
                                    let attempt = &attempts[index];
                                    row.text(attempt.server.clone()).mono();
                                    row.text(attempt.resolved.clone()).mono();
                                    row.text(attempt.code.clone());
                                    row.text(excerpt(&attempt.detail, 80))
                                        .tooltip(attempt.detail.clone())
                                        .selectable();
                                    row.text(attempt.duration_ms.to_string());
                                });
                        }
                    }
                } else if self.nat_err.is_none() {
                    loading_row(ui, lang);
                }
            });

            // STUN server management.
            let mut action: Option<NatAction> = None;
            group_surface(ui, |ui| {
                ui.row()
                    .w_fill()
                    .items_center()
                    .gap(8)
                    .flex_wrap()
                    .children(|ui| {
                        ui.heading(tr(lang, "STUN 服务器", "STUN servers"));
                        ui.spacer();
                        if ui
                            .button(tr(lang, "刷新服务器", "Refresh servers"))
                            .ghost()
                            .icon(IconName::Refresh)
                            .clicked()
                        {
                            self.start_op(OpTag::NatServers);
                        }
                        if ui.with_theme(danger_button_theme(&ui.theme()), |ui| {
                            ui.button(tr(lang, "重置默认", "Reset defaults"))
                                .danger()
                                .icon(IconName::RotateCcw)
                                .clicked()
                        }) {
                            ui.open_dialog("confirm-nat-reset");
                        }
                    });
                if let Some(error) = self.nat_servers_err.clone() {
                    alert_error(
                        ui,
                        lang,
                        "STUN 服务器读取失败",
                        "STUN servers failed",
                        &error,
                    );
                }
                if let Some(snapshot) = self.nat_servers.clone() {
                    if snapshot.servers.is_empty() {
                        empty_state(
                            ui,
                            IconName::Globe,
                            tr(lang, "暂无 STUN 服务器", "No STUN servers"),
                            tr(
                                lang,
                                "添加一个自定义 STUN 服务器，或重置为内置默认列表。",
                                "Add a custom STUN server or reset the built-in defaults.",
                            ),
                        );
                    } else {
                        let servers = snapshot.servers.clone();
                        let selected_id = snapshot.selected_id.clone();
                        let columns = [
                            TableColumn::new(tr(lang, "名称", "Name")).w(140),
                            TableColumn::new(tr(lang, "地址", "Address")).w_fill(),
                            TableColumn::new(tr(lang, "来源", "Source")).w(80),
                            TableColumn::new(tr(lang, "已选", "Selected")).w(80),
                            TableColumn::new(tr(lang, "操作", "Actions")).w(140),
                        ];
                        let height = (servers.len() as f32 * 40.0 + 40.0).clamp(90.0, 260.0);
                        ui.table(&columns, servers.len())
                            .row_height(40.0)
                            .h(height)
                            .show(|row, index| {
                                let server = &servers[index];
                                row.text(server.name.clone());
                                row.text(server.address.clone()).mono().selectable();
                                row.cell(|ui| {
                                    status_text(
                                        ui,
                                        if server.built_in {
                                            Tone::Neutral
                                        } else {
                                            Tone::Accent
                                        },
                                        if server.built_in {
                                            tr(lang, "内置", "built-in")
                                        } else {
                                            tr(lang, "自定义", "custom")
                                        },
                                    );
                                });
                                row.cell(|ui| {
                                    if server.id == selected_id {
                                        status_text(ui, Tone::Accent, tr(lang, "已选", "selected"));
                                    }
                                });
                                row.cell(|ui| {
                                    ui.row().gap(4).children(|ui| {
                                        if server.id != selected_id
                                            && icon_button(
                                                ui,
                                                IconName::Check,
                                                tr(lang, "选择服务器", "Select server"),
                                            )
                                        {
                                            action = Some(NatAction::Select(server.id.clone()));
                                        }
                                        if icon_button(
                                            ui,
                                            IconName::Trash,
                                            tr(lang, "移除服务器", "Remove server"),
                                        ) {
                                            ui.open_dialog((
                                                "confirm-nat-remove",
                                                server.id.clone(),
                                            ));
                                        }
                                    });
                                });
                            });
                        for server in &servers {
                            if ui
                                .alert_dialog(
                                    ("confirm-nat-remove", server.id.clone()),
                                    tr(lang, "移除这个 STUN 服务器？", "Remove this STUN server?"),
                                )
                                .description(format!(
                                    "{} ({}) {}",
                                    server.name,
                                    server.address,
                                    tr(
                                        lang,
                                        "将从自定义服务器列表中移除。",
                                        "will be removed from the STUN server list."
                                    )
                                ))
                                .confirm(tr(lang, "移除", "Remove"))
                                .cancel(tr(lang, "取消", "Cancel"))
                                .danger()
                                .confirmed()
                            {
                                action = Some(NatAction::Remove(server.id.clone()));
                            }
                        }
                    }
                } else if self.nat_servers_err.is_none() {
                    loading_row(ui, lang);
                }
                if ui
                    .alert_dialog(
                        "confirm-nat-reset",
                        tr(
                            lang,
                            "重置 STUN 服务器列表？",
                            "Reset the STUN server list?",
                        ),
                    )
                    .description(tr(
                        lang,
                        "自定义服务器会被移除，列表恢复为内置默认值。",
                        "Custom servers are removed and the list returns to the built-in defaults.",
                    ))
                    .confirm(tr(lang, "重置", "Reset"))
                    .cancel(tr(lang, "取消", "Cancel"))
                    .danger()
                    .confirmed()
                {
                    action = Some(NatAction::Reset);
                }
                ui.separator();
                ui.row()
                    .w_fill()
                    .gap(10)
                    .items_end()
                    .flex_wrap()
                    .children(|ui| {
                        ui.column().gap(4).w(180.0).children(|ui| {
                            field_label(ui, tr(lang, "名称（可选）", "Name (optional)"));
                            ui.text_input(&mut self.nat_new_name)
                                .placeholder("My STUN")
                                .clearable()
                                .w_fill();
                        });
                        ui.column().gap(4).w(340.0).children(|ui| {
                            field_label(ui, tr(lang, "地址 host[:port]", "Address host[:port]"));
                            ui.text_input(&mut self.nat_new_address)
                                .placeholder("stun.l.google.com:19302")
                                .mono()
                                .clearable()
                                .w_fill();
                        });
                        if ui
                            .button(tr(lang, "添加服务器", "Add server"))
                            .primary()
                            .icon(IconName::Plus)
                            .clicked()
                        {
                            match validate_nat_server_input(
                                &self.nat_new_name,
                                &self.nat_new_address,
                            ) {
                                Ok((name, address)) => {
                                    self.nat_servers_err = None;
                                    self.start_op(OpTag::NatAddServer { name, address });
                                }
                                Err(error) => self.toast_error(error),
                            }
                        }
                    });
            });
            match action {
                Some(NatAction::Select(id)) => {
                    self.nat_servers_err = None;
                    self.start_op(OpTag::NatSelectServer { id });
                }
                Some(NatAction::Remove(id)) => {
                    self.nat_servers_err = None;
                    self.start_op(OpTag::NatRemoveServer { id });
                }
                Some(NatAction::Reset) => {
                    self.nat_servers_err = None;
                    self.start_op(OpTag::NatResetServers);
                }
                None => {}
            }

            // Firewall allowance.
            group_surface(ui, |ui| {
                ui.row()
                    .w_fill()
                    .items_center()
                    .gap(8)
                    .flex_wrap()
                    .children(|ui| {
                        ui.heading(tr(lang, "Windows 防火墙", "Windows Firewall"));
                        ui.spacer();
                        if ui
                            .button(tr(lang, "刷新状态", "Refresh state"))
                            .ghost()
                            .icon(IconName::Refresh)
                            .clicked()
                        {
                            self.start_op(OpTag::NatFirewallState);
                        }
                    });
                if let Some(error) = self.nat_firewall_err.clone() {
                    alert_error(
                        ui,
                        lang,
                        "防火墙状态读取失败",
                        "Firewall state failed",
                        &error,
                    );
                }
                match self.nat_firewall.clone() {
                    Some(state) => {
                        ui.row()
                            .w_fill()
                            .gap(14)
                            .flex_wrap()
                            .items_center()
                            .children(|ui| {
                                status_text(
                                    ui,
                                    if state.supported {
                                        Tone::Success
                                    } else {
                                        Tone::Neutral
                                    },
                                    &format!("supported: {}", state.supported),
                                );
                                status_text(
                                    ui,
                                    if state.enabled {
                                        Tone::Warning
                                    } else {
                                        Tone::Neutral
                                    },
                                    &format!("enabled: {}", state.enabled),
                                );
                                status_text(
                                    ui,
                                    if state.allowed {
                                        Tone::Success
                                    } else {
                                        Tone::Warning
                                    },
                                    &format!("allowed: {}", state.allowed),
                                );
                            });
                        if !state.detail.is_empty() {
                            ui.collapsible(tr(lang, "防火墙状态详情", "Firewall state details"))
                                .children(|ui| {
                                    ui.text(state.detail.clone()).text_sm().muted().selectable();
                                });
                        }
                        if !state.supported {
                            ui.text(tr(
                                lang,
                                "当前系统不支持自动管理防火墙规则。",
                                "Automatic firewall rules are unsupported on this system.",
                            ))
                            .text_sm()
                            .muted();
                        } else if state.enabled && !state.allowed {
                            ui.row()
                                .w_fill()
                                .gap(10)
                                .items_center()
                                .flex_wrap()
                                .children(|ui| {
                                    if ui
                                        .button(tr(
                                            lang,
                                            "允许 LinkPilot 防火墙流量",
                                            "Allow LinkPilot firewall traffic",
                                        ))
                                        .primary()
                                        .icon(IconName::ShieldCheck)
                                        .clicked()
                                    {
                                        ui.open_dialog("confirm-nat-firewall");
                                    }
                                    ui.text(tr(
                                        lang,
                                        "需要管理员权限",
                                        "Requires administrator rights",
                                    ))
                                    .text_sm()
                                    .muted();
                                    info_tip(
                                        ui,
                                        tr(lang, "防火墙说明", "Firewall details"),
                                        tr(
                                            lang,
                                            "仅放行 LinkPilot 入站流量，用于接收 NAT 检测的 STUN 响应。",
                                            "Allows LinkPilot inbound traffic only, so NAT detection can receive STUN responses.",
                                        ),
                                    );
                                });
                        }
                    }
                    None => {
                        if self.nat_firewall_err.is_none() {
                            loading_row(ui, lang);
                        }
                    }
                }
                if ui
                    .alert_dialog(
                        "confirm-nat-firewall",
                        tr(lang, "允许 LinkPilot 通过防火墙？", "Allow LinkPilot through the firewall?"),
                    )
                    .description(tr(
                        lang,
                        "将创建/启用 LinkPilot 的 Windows 防火墙入站允许规则，用于接收 NAT 检测的 STUN 响应。",
                        "Creates/enables a Windows Firewall inbound allow rule for LinkPilot so NAT detection can receive STUN responses.",
                    ))
                    .confirm(tr(lang, "允许", "Allow"))
                    .cancel(tr(lang, "取消", "Cancel"))
                    .danger()
                    .confirmed()
                {
                    self.nat_firewall_err = None;
                    self.start_op(OpTag::NatAllowFirewall);
                }
            });
        }
    }

    pub(crate) fn page_ai(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let page = self.page;
        page_header_with(
            ui,
            lang,
            page,
            tr(
                lang,
                "配置 AI 提供商、审批与 MCP",
                "Configure the AI provider, approvals and MCP",
            ),
            |ui| {
                if ui
                    .button(tr(lang, "重新读取", "Reload"))
                    .ghost()
                    .icon(IconName::Refresh)
                    .clicked()
                {
                    self.start_op(OpTag::AiConfig);
                }
            },
        );

        // Provider configuration.
        group_surface(ui, |ui| {
            ui.row()
                .w_fill()
                .items_center()
                .gap(8)
                .flex_wrap()
                .children(|ui| {
                    ui.heading(tr(lang, "AI 提供商", "AI provider"));
                    if let Some(config) = self.ai_config.clone() {
                        status_text(
                            ui,
                            if config.has_key {
                                Tone::Success
                            } else {
                                Tone::Neutral
                            },
                            if config.has_key {
                                tr(lang, "已保存密钥", "key stored")
                            } else {
                                tr(lang, "未保存密钥", "no key")
                            },
                        );
                        if !config.base_url.is_empty() {
                            ui.text(truncate_chars(&config.base_url, 48))
                                .text_sm()
                                .mono()
                                .muted();
                        }
                        if !config.model.is_empty() {
                            meta_pair(ui, tr(lang, "模型", "Model"), &config.model);
                        }
                    }
                });
            if let Some(error) = self.ai_config_err.clone() {
                alert_error(ui, lang, "AI 配置错误", "AI configuration error", &error);
            }
            let protocol_options: Vec<(String, String)> = AI_PROTOCOLS
                .iter()
                .map(|(id, zh, en)| (id.to_string(), tr(lang, zh, en).to_string()))
                .collect();
            let auth_options: Vec<(String, String)> = AI_AUTH_MODES
                .iter()
                .map(|(id, zh, en)| (id.to_string(), tr(lang, zh, en).to_string()))
                .collect();
            let mut protocol_value = self.ai_protocol.clone();
            let mut auth_value = self.ai_auth_mode.clone();
            if auth_value == "auto" {
                auth_value.clear();
            }
            if !protocol_options.iter().any(|(id, _)| id == &protocol_value) {
                protocol_value = protocol_options[0].0.clone();
                self.ai_protocol = protocol_value.clone();
            }
            if !auth_options.iter().any(|(id, _)| id == &auth_value) {
                auth_value.clear();
                self.ai_auth_mode.clear();
            }
            form_row(ui, |ui| {
                ui.column().gap(4).w(220.0).children(|ui| {
                    field_label(ui, tr(lang, "协议", "Protocol"));
                    if ui
                        .select(&mut protocol_value, &protocol_options)
                        .w_fill()
                        .changed()
                    {
                        self.ai_protocol = protocol_value.clone();
                    }
                });
                ui.column().gap(4).w(200.0).children(|ui| {
                    field_label(ui, tr(lang, "鉴权方式", "Auth mode"));
                    if ui.select(&mut auth_value, &auth_options).w_fill().changed() {
                        self.ai_auth_mode = auth_value.clone();
                    }
                });
                ui.column().gap(4).w_fill().min_w(280.0).children(|ui| {
                    field_label(ui, tr(lang, "API Base URL", "API base URL"));
                    ui.text_input(&mut self.ai_base_url)
                        .placeholder("https://api.openai.com/v1")
                        .mono()
                        .clearable()
                        .w_fill();
                });
            });
            let has_config = self.ai_config.is_some();
            let has_key = self
                .ai_config
                .as_ref()
                .map(|config| config.has_key)
                .unwrap_or(false);
            form_row(ui, |ui| {
                ui.column().gap(4).w(220.0).children(|ui| {
                    field_label(ui, tr(lang, "模型", "Model"));
                    ui.text_input(&mut self.ai_model)
                        .placeholder("gpt-4o-mini")
                        .mono()
                        .clearable()
                        .w_fill();
                });
                ui.column().gap(4).w_fill().min_w(260.0).children(|ui| {
                    field_label(
                        ui,
                        tr(
                            lang,
                            "API 密钥（留空保持已保存密钥）",
                            "API key (leave empty to keep saved key)",
                        ),
                    );
                    let changed = ui
                        .text_input(&mut self.ai_key_draft)
                        .password()
                        .revealable()
                        .placeholder(if has_key {
                            tr(
                                lang,
                                "已保存密钥；输入新密钥以替换",
                                "A key is stored; type a new key to replace it",
                            )
                        } else {
                            tr(lang, "输入 API 密钥", "Enter an API key")
                        })
                        .clearable()
                        .w_fill()
                        .changed();
                    if changed && !self.ai_key_draft.trim().is_empty() {
                        self.ai_clear_key = false;
                    }
                });
                if has_key {
                    let mut clear_key = self.ai_clear_key;
                    if ui
                        .checkbox(
                            &mut clear_key,
                            tr(lang, "清除已保存的密钥", "Clear saved key"),
                        )
                        .changed()
                    {
                        self.ai_clear_key = clear_key;
                        if clear_key {
                            self.ai_key_draft.clear();
                        }
                    }
                }
            });
            split_row(ui, |ui| {
                ui.text(tr(
                    lang,
                    "密钥不回显；测试使用已保存配置。",
                    "Keys are never echoed; tests use saved settings.",
                ))
                .text_sm()
                .muted()
                .w_fill();
                button_group(ui, |ui| {
                    if ui
                        .button(tr(lang, "保存配置", "Save config"))
                        .primary()
                        .icon(IconName::Save)
                        .clicked()
                    {
                        self.submit_ai_config(false);
                    }
                    if ui
                        .button(tr(lang, "获取模型列表", "Fetch models"))
                        .icon(IconName::List)
                        .clicked()
                    {
                        self.submit_ai_config(true);
                    }
                    let test_clicked = if has_config {
                        ui.button(tr(lang, "测试已保存连接", "Test saved connection"))
                            .icon(IconName::Zap)
                            .clicked()
                    } else {
                        ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                            ui.button(tr(lang, "测试已保存连接", "Test saved connection"))
                                .icon(IconName::Zap)
                                .disabled(true)
                                .clicked()
                        })
                    };
                    if test_clicked {
                        self.ai_test_result = None;
                        self.start_op(OpTag::AiTestConnection);
                    }
                });
            });
            if let Some(error) = self.ai_models_err.clone() {
                alert_error(ui, lang, "模型列表获取失败", "Model list failed", &error);
            }
            if !self.ai_models.is_empty() {
                let models = self.ai_models.clone();
                let current_model = self.ai_model.clone();
                ui.row()
                    .w_fill()
                    .gap(6)
                    .items_center()
                    .flex_wrap()
                    .children(|ui| {
                        field_label(
                            ui,
                            tr(
                                lang,
                                "可用模型（点击填入）",
                                "Available models (click to use)",
                            ),
                        );
                        for model in &models {
                            let label = if model.name.is_empty() || model.name == model.id {
                                model.id.clone()
                            } else {
                                format!("{} ({})", model.name, model.id)
                            };
                            let clicked = if model.id == current_model {
                                ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                                    ui.button(label).outline().disabled(true).clicked()
                                })
                            } else {
                                ui.button(label).outline().clicked()
                            };
                            if clicked {
                                self.ai_model = model.id.clone();
                            }
                        }
                    });
            }
            if let Some(result) = self.ai_test_result.clone() {
                notice_auto(
                    ui,
                    lang,
                    Tone::Accent,
                    Some(tr(lang, "连接测试结果", "Connection test result")),
                    &result,
                );
            }
            if !self.ai_auto_loaded {
                loading_row(ui, lang);
            }
        });

        // Conversation.
        group_surface(ui, |ui| {
            let snapshot = self.ai_snapshot.clone();
            let running = snapshot.as_ref().map(|s| s.running).unwrap_or(false);
            ui.row()
                .w_fill()
                .items_center()
                .gap(8)
                .flex_wrap()
                .children(|ui| {
                    ui.heading(tr(lang, "AI 对话", "AI conversation"));
                    if let Some(snapshot) = &snapshot {
                        status_text(
                            ui,
                            if snapshot.running {
                                Tone::Warning
                            } else {
                                Tone::Neutral
                            },
                            if snapshot.running {
                                tr(lang, "生成中", "running")
                            } else {
                                tr(lang, "空闲", "idle")
                            },
                        );
                        meta_pair(
                            ui,
                            tr(lang, "消息", "Messages"),
                            &snapshot.entries.len().to_string(),
                        );
                        if snapshot.pending > 0 {
                            status_text(
                                ui,
                                Tone::Warning,
                                &format!("pending: {}", snapshot.pending),
                            );
                        }
                        meta_pair(ui, tr(lang, "版本", "Rev"), &snapshot.revision.to_string());
                    }
                    ui.spacer();
                    if ui
                        .button(tr(lang, "刷新对话", "Refresh conversation"))
                        .ghost()
                        .icon(IconName::Refresh)
                        .clicked()
                    {
                        self.start_op(OpTag::AiSnapshot { entries_version: 0 });
                    }
                    if ui.with_theme(danger_button_theme(&ui.theme()), |ui| {
                        ui.button(tr(lang, "清空历史", "Clear history"))
                            .danger()
                            .icon(IconName::Trash)
                            .clicked()
                    }) {
                        ui.open_dialog("confirm-ai-clear");
                    }
                });
            if let Some(error) = self.ai_err.clone() {
                alert_error(ui, lang, "AI 对话错误", "AI conversation error", &error);
            }
            if let Some(snapshot) = &self.ai_snapshot {
                if !snapshot.error.is_empty() {
                    notice_with_detail(
                        ui,
                        lang,
                        Tone::Danger,
                        Some(tr(lang, "AI 服务错误", "AI service error")),
                        tr(lang, "展开详情查看原因。", "Open Details for the cause."),
                        &snapshot.error,
                    );
                }
            }
            if let Some(snapshot) = snapshot {
                if snapshot.entries.is_empty() {
                    empty_state(
                        ui,
                        IconName::MessageSquare,
                        tr(lang, "还没有对话记录", "No conversation yet"),
                        tr(
                            lang,
                            "在下方输入消息开始；工具调用在此审批。",
                            "Type below to start; approve tool calls here.",
                        ),
                    );
                } else {
                    for (index, entry) in snapshot.entries.iter().enumerate() {
                        if index > 0 {
                            ui.separator();
                        }
                        ui.column().w_fill().gap(4).children(|ui| {
                            ui.row()
                                .w_fill()
                                .items_center()
                                .gap(6)
                                .flex_wrap()
                                .children(|ui| {
                                    let role_label = match entry.role.as_str() {
                                        "user" => tr(lang, "用户", "user"),
                                        "assistant" => tr(lang, "助手", "assistant"),
                                        "tool" => tr(lang, "工具", "tool"),
                                        "notice" => tr(lang, "提示", "notice"),
                                        other => other,
                                    };
                                    status_text(
                                        ui,
                                        match entry.role.as_str() {
                                            "user" | "tool" => Tone::Accent,
                                            "notice" => Tone::Warning,
                                            _ => Tone::Neutral,
                                        },
                                        role_label,
                                    );
                                    if !entry.state.is_empty() {
                                        status_text(ui, ai_state_tone(&entry.state), &entry.state);
                                    }
                                    if !entry.tool.is_empty() {
                                        ui.text(format!("tool: {}", entry.tool))
                                            .text_sm()
                                            .mono()
                                            .muted();
                                    }
                                    if !entry.source.is_empty() {
                                        ui.text(format!("source: {}", entry.source))
                                            .text_sm()
                                            .muted();
                                    }
                                    if !entry.at.is_empty() {
                                        ui.text(truncate_chars(&entry.at, 24)).text_sm().muted();
                                    }
                                    ui.spacer();
                                    if entry.role == "tool" && entry.state == "waiting" {
                                        ui.row().gap(8).items_center().children(|ui| {
                                            if ui
                                                .button(tr(lang, "允许", "Allow"))
                                                .primary()
                                                .icon(IconName::Check)
                                                .clicked()
                                            {
                                                self.start_op(OpTag::AiDecide {
                                                    id: entry.id.clone(),
                                                    allow: true,
                                                });
                                            }
                                            let deny_clicked = ui.with_theme(
                                                danger_button_theme(&ui.theme()),
                                                |ui| {
                                                    ui.button(tr(lang, "拒绝", "Deny"))
                                                        .danger()
                                                        .icon(IconName::Close)
                                                        .clicked()
                                                },
                                            );
                                            if deny_clicked {
                                                self.start_op(OpTag::AiDecide {
                                                    id: entry.id.clone(),
                                                    allow: false,
                                                });
                                            }
                                        });
                                    }
                                });
                            if !entry.text.is_empty() {
                                ui.text(entry.text.clone()).w_fill().selectable();
                            }
                            if !entry.arguments.is_empty() || !entry.context.is_empty() {
                                ui.collapsible(tr(lang, "调用参数与上下文", "Arguments & context"))
                                    .children(|ui| {
                                        if !entry.arguments.is_empty() {
                                            ui.text(format!("args: {}", entry.arguments))
                                                .text_sm()
                                                .mono()
                                                .muted()
                                                .selectable();
                                        }
                                        if !entry.context.is_empty() {
                                            ui.text(format!("context: {}", entry.context))
                                                .text_sm()
                                                .muted()
                                                .selectable();
                                        }
                                    });
                            }
                        });
                    }
                }
            } else if self.ai_err.is_none() {
                loading_row(ui, lang);
            }
            ui.separator();
            ui.row().w_fill().gap(10).items_end().children(|ui| {
                ui.text_input(&mut self.ai_input)
                    .multiline(4)
                    .placeholder(tr(lang, "输入消息…", "Type a message…"))
                    .w_fill();
                ui.row().gap(8).items_center().children(|ui| {
                    let send_clicked = if running {
                        ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                            ui.button(tr(lang, "发送", "Send"))
                                .primary()
                                .icon(IconName::Send)
                                .disabled(true)
                                .clicked()
                        })
                    } else {
                        ui.button(tr(lang, "发送", "Send"))
                            .primary()
                            .icon(IconName::Send)
                            .clicked()
                    };
                    if send_clicked {
                        let text = self.ai_input.trim().to_string();
                        if text.is_empty() {
                            self.toast_error(tr(
                                lang,
                                "输入的消息不能为空",
                                "Message text is required",
                            ));
                        } else {
                            self.ai_err = None;
                            self.start_op(OpTag::AiSend {
                                text,
                                context: None,
                            });
                        }
                    }
                    let stop_clicked = if running {
                        ui.with_theme(danger_button_theme(&ui.theme()), |ui| {
                            ui.button(tr(lang, "停止生成", "Stop"))
                                .danger()
                                .icon(IconName::Stop)
                                .clicked()
                        })
                    } else {
                        ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                            ui.button(tr(lang, "停止生成", "Stop"))
                                .icon(IconName::Stop)
                                .disabled(true)
                                .clicked()
                        })
                    };
                    if stop_clicked {
                        self.start_op(OpTag::AiCancel);
                    }
                });
            });
            if ui
                .alert_dialog(
                    "confirm-ai-clear",
                    tr(lang, "清空 AI 对话历史？", "Clear AI conversation history?"),
                )
                .description(tr(
                    lang,
                    "所有对话消息与工具调用记录都会被清除，此操作不可撤销。",
                    "All conversation messages and tool call records will be removed. This cannot be undone.",
                ))
                .confirm(tr(lang, "清空", "Clear"))
                .cancel(tr(lang, "取消", "Cancel"))
                .danger()
                .confirmed()
            {
                self.ai_err = None;
                self.start_op(OpTag::AiClearHistory);
            }
        });

        // MCP server.
        group_surface(ui, |ui| {
            let status = self.ai_mcp_status.clone();
            ui.row()
                .w_fill()
                .items_center()
                .gap(8)
                .flex_wrap()
                .children(|ui| {
                    ui.heading(tr(lang, "MCP 服务", "MCP server"));
                    if let Some(status) = &status {
                        status_text(
                            ui,
                            if status.enabled {
                                Tone::Success
                            } else {
                                Tone::Neutral
                            },
                            if status.enabled {
                                tr(lang, "已启用", "enabled")
                            } else {
                                tr(lang, "已停用", "disabled")
                            },
                        );
                        if status.enabled && status.read_only {
                            status_text(ui, Tone::Accent, tr(lang, "只读", "read-only"));
                        }
                    }
                    ui.spacer();
                    if ui
                        .button(tr(lang, "刷新状态", "Refresh status"))
                        .ghost()
                        .icon(IconName::Refresh)
                        .clicked()
                    {
                        self.start_op(OpTag::AiMcpStatus);
                    }
                });
            if let Some(error) = self.ai_mcp_err.clone() {
                alert_error(ui, lang, "MCP 服务错误", "MCP service error", &error);
            }
            match status.as_ref() {
                Some(status) => {
                    if status.enabled && !status.url.is_empty() {
                        kv_mono(ui, tr(lang, "服务 URL", "Server URL"), status.url.clone());
                    }
                    if let Some(token) = self.ai_mcp_token.clone() {
                        ui.row().w_fill().gap(8).items_center().children(|ui| {
                            field_label(ui, tr(lang, "访问令牌", "Access token"));
                            ui.text(token).mono().text_sm().selectable().w_fill();
                        });
                    }
                }
                None => {
                    if self.ai_mcp_err.is_none() {
                        loading_row(ui, lang);
                    }
                }
            }
            ui.row()
                .w_fill()
                .gap(10)
                .items_end()
                .flex_wrap()
                .children(|ui| {
                    ui.column().gap(4).w(160.0).children(|ui| {
                        field_label(ui, tr(lang, "监听端口 (1024-65535)", "Port (1024-65535)"));
                        ui.text_input(&mut self.ai_mcp_port)
                            .placeholder("17653")
                            .mono()
                            .clearable()
                            .w_fill();
                    });
                    let mut read_only = self.ai_mcp_read_only;
                    if ui
                        .checkbox(&mut read_only, tr(lang, "只读模式", "Read-only mode"))
                        .changed()
                    {
                        self.ai_mcp_read_only = read_only;
                    }
                    let enabled = status.as_ref().map(|s| s.enabled).unwrap_or(false);
                    let enable_clicked = if enabled {
                        ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                            ui.button(tr(lang, "启用 MCP", "Enable MCP"))
                                .primary()
                                .icon(IconName::Play)
                                .disabled(true)
                                .clicked()
                        })
                    } else {
                        ui.button(tr(lang, "启用 MCP", "Enable MCP"))
                            .primary()
                            .icon(IconName::Play)
                            .clicked()
                    };
                    if enable_clicked {
                        match validate_mcp_port(&self.ai_mcp_port) {
                            Ok(port) => {
                                self.ai_mcp_err = None;
                                self.start_op(OpTag::AiEnableMcp {
                                    port,
                                    read_only: self.ai_mcp_read_only,
                                });
                            }
                            Err(error) => {
                                self.ai_mcp_err = Some(error.clone());
                                self.toast_error(error);
                            }
                        }
                    }
                    let disable_clicked = if enabled {
                        ui.with_theme(danger_button_theme(&ui.theme()), |ui| {
                            ui.button(tr(lang, "停用 MCP", "Disable MCP"))
                                .danger()
                                .icon(IconName::Stop)
                                .clicked()
                        })
                    } else {
                        ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                            ui.button(tr(lang, "停用 MCP", "Disable MCP"))
                                .icon(IconName::Stop)
                                .disabled(true)
                                .clicked()
                        })
                    };
                    if disable_clicked {
                        self.ai_mcp_err = None;
                        self.start_op(OpTag::AiDisableMcp);
                    }
                });
            ui.text(tr(
                lang,
                "启用后令牌显示在本页；停用会清除令牌与端口。",
                "Token appears here after enabling; disabling clears it and the port.",
            ))
            .text_sm()
            .muted();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mtu_target_validation_trims_and_rejects_bad_input() {
        assert_eq!(validate_mtu_target("  1.1.1.1 ").unwrap(), "1.1.1.1");
        assert_eq!(validate_mtu_target("example.com").unwrap(), "example.com");
        assert!(validate_mtu_target("").is_err());
        assert!(validate_mtu_target("   ").is_err());
        assert!(validate_mtu_target("https://1.1.1.1").is_err());
        assert!(validate_mtu_target("1.1.1.1/path").is_err());
        assert!(validate_mtu_target("1.1.1.1 extra").is_err());
        assert!(validate_mtu_target("a\nb").is_err());
        assert!(validate_mtu_target(&"a".repeat(254)).is_err());
        assert!(validate_mtu_target(&"a".repeat(253)).is_ok());
    }

    #[test]
    fn nat_server_input_validation() {
        assert_eq!(
            validate_nat_server_input("  My STUN ", " stun.example.com:3478 ").unwrap(),
            ("My STUN".to_string(), "stun.example.com:3478".to_string())
        );
        assert_eq!(
            validate_nat_server_input("", "stun://1.2.3.4").unwrap(),
            (String::new(), "stun://1.2.3.4".to_string())
        );
        assert_eq!(
            validate_nat_server_input("x", "1.2.3.4:19302").unwrap().1,
            "1.2.3.4:19302"
        );
        assert_eq!(
            validate_nat_server_input("x", "STUN:1.2.3.4").unwrap().0,
            "x"
        );
        assert!(validate_nat_server_input(&"n".repeat(41), "1.2.3.4").is_err());
        assert!(validate_nat_server_input("bad\u{7}name", "1.2.3.4").is_err());
        assert!(validate_nat_server_input("x", "").is_err());
        assert!(validate_nat_server_input("x", "stun://").is_err());
        assert!(validate_nat_server_input("x", "1.2.3.4 extra").is_err());
        assert!(validate_nat_server_input("x", "1.2.3.4:0").is_err());
        assert!(validate_nat_server_input("x", "1.2.3.4:65536").is_err());
        assert!(validate_nat_server_input("x", "1.2.3.4:99999").is_err());
        assert!(validate_nat_server_input("x", "1.2.3.4:").is_err());
        assert!(validate_nat_server_input("x", "1.2.3.4:abc").is_err());
        assert!(validate_nat_server_input("x", "[2001:db8::1]:3478").is_err());
        assert!(validate_nat_server_input("x", "2001:db8::1").is_err());
        assert!(validate_nat_server_input("x", "stun.example.com/path").is_err());
        assert!(validate_nat_server_input("x", "user@stun.example.com").is_err());
        assert!(validate_nat_server_input("x", "stun.example.com?x=1").is_err());
        assert!(validate_nat_server_input("x", "stun.example.com#frag").is_err());
        assert!(validate_nat_server_input("x", &"a".repeat(256)).is_err());
    }

    #[test]
    fn ai_config_validation_builds_payload() {
        let config =
            build_ai_config("openai", "auto", "  https://relay.example/v1/ ", " gpt-4o ").unwrap();
        assert_eq!(config["protocol"], "openai");
        assert_eq!(config["auth_mode"], "");
        assert_eq!(config["base_url"], "https://relay.example/v1");
        assert_eq!(config["model"], "gpt-4o");

        let anthropic =
            build_ai_config("anthropic", "x-api-key", "https://api.example", "claude").unwrap();
        assert_eq!(anthropic["auth_mode"], "x-api-key");

        assert!(build_ai_config("chat", "", "https://api.example", "m").is_err());
        assert!(build_ai_config("openai", "basic", "https://api.example", "m").is_err());
        assert!(build_ai_config("openai", "bearer", "", "m").is_err());
        assert!(build_ai_config("openai", "bearer", "ftp://api.example", "m").is_err());
        assert!(build_ai_config("openai", "bearer", "http://api.example", "m").is_err());
        assert!(build_ai_config("openai", "bearer", "https://u:p@api.example", "m").is_err());
        assert!(build_ai_config("openai", "bearer", "https://api.example?x=1", "m").is_err());
        assert!(build_ai_config("openai", "bearer", "https://api.example#x", "m").is_err());
        assert!(build_ai_config("openai", "bearer", "https://api.example:70000", "m").is_err());
        assert!(build_ai_config("openai", "bearer", "https://api.example:0", "m").is_err());
        assert!(build_ai_config("openai", "bearer", "https://api.example", "").is_err());
        assert!(
            build_ai_config("openai", "bearer", "https://api.example", &"m".repeat(201)).is_err()
        );
        assert!(build_ai_config(
            "openai",
            "bearer",
            &format!("https://{}", "a".repeat(2049)),
            "m"
        )
        .is_err());

        // HTTP is only honored for loopback hosts.
        for local in [
            "http://localhost:11434/v1",
            "http://127.0.0.1:8080",
            "http://127.1.2.3",
            "http://[::1]:11434/v1",
        ] {
            let config = build_ai_config("openai", "bearer", local, "m").unwrap();
            assert_eq!(config["base_url"], local);
        }
        assert!(build_ai_config("openai", "bearer", "http://localhost.evil.example", "m").is_err());
        assert!(build_ai_config("openai", "bearer", "http://127.0.0.1.evil.example", "m").is_err());
    }

    #[test]
    fn mcp_port_validation() {
        assert_eq!(validate_mcp_port("1024").unwrap(), 1024);
        assert_eq!(validate_mcp_port(" 17653 ").unwrap(), 17653);
        assert_eq!(validate_mcp_port("65535").unwrap(), 65535);
        assert!(validate_mcp_port("1023").is_err());
        assert!(validate_mcp_port("65536").is_err());
        assert!(validate_mcp_port("0").is_err());
        assert!(validate_mcp_port("-1").is_err());
        assert!(validate_mcp_port("abc").is_err());
        assert!(validate_mcp_port("").is_err());
    }
}
