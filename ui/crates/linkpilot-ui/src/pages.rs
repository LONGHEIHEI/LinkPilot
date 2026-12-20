//! Page renderers: Overview, Connections, Blocked Domains, Routing, Rule Sets.
//!
//! Every page renders from state loaded over the Phase 1 backend and submits
//! mutations through `UiApp::start_op`, keeping input handling and writes in
//! the same places so the real vertical slice is exercised end to end.

use cpui::{IconName, TableColumn, Tone, Ui};
use linkpilot_ipc::{BlockedDomainEntry, RoutingRule};
use serde_json::{json, Value};

use crate::design::{
    action_row, action_row_end, danger_button_theme, disabled_button_theme, empty_state,
    group_surface, group_surface_with, info_tip, meta_pair, notice, notice_with_detail,
    overview_adapter_slider_width, overview_columns, page_header_with, stat_tile, status_text,
    OVERVIEW_COLUMN_GAP,
};
pub(crate) use crate::design::{alert_error, field_label, loading_row};
use crate::models::*;
use crate::util::*;
use crate::{LoadKind, OpTag, UiApp};

pub(crate) const PAGE_SIZE_CONNECTIONS: usize = 25;
pub(crate) const PAGE_SIZE_BLOCKED: usize = 20;
pub(crate) const PAGE_SIZE_RULES: usize = 12;
pub(crate) const PAGE_SIZE_ENTRIES: usize = 40;

pub(crate) const STRATEGIES: [(&str, &str, &str); 4] = [
    ("round-robin", "轮询", "Round robin"),
    ("weighted", "加权", "Weighted"),
    ("adaptive-throughput", "自适应吞吐", "Adaptive throughput"),
    ("latency-first", "延迟优先", "Latency first"),
];

pub(crate) const MATCH_TYPES: [(&str, &str, &str); 3] = [
    ("domain", "域名", "Domain"),
    ("ip", "IP / CIDR", "IP / CIDR"),
    ("process", "进程", "Process"),
];

/// Local pre-validation mirroring the backend rule validator: required value,
/// allowed match type, and no whitespace in values or outbound ids.
pub(crate) fn validate_routing_draft(
    match_type: &str,
    value: &str,
    outbound: &str,
) -> Result<(), String> {
    if !MATCH_TYPES.iter().any(|(id, _, _)| *id == match_type) {
        return Err(format!("unsupported match type: {match_type}"));
    }
    let value = value.trim();
    if value.is_empty() {
        return Err("rule value is required".into());
    }
    if value.chars().any(char::is_whitespace) {
        return Err("rule value must not contain whitespace".into());
    }
    if match_type == "ip" {
        let (address, prefix) = match value.split_once('/') {
            Some((address, prefix)) => (address, Some(prefix)),
            None => (value, None),
        };
        if address.is_empty() {
            return Err("IP address is empty".into());
        }
        if let Some(prefix) = prefix {
            let port_like = prefix
                .parse::<u8>()
                .map_err(|_| "CIDR prefix is invalid".to_string())?;
            let max = if address.contains(':') { 128 } else { 32 };
            if port_like > max {
                return Err(format!("CIDR prefix must be <= {max}"));
            }
        }
    }
    let outbound = outbound.trim();
    if outbound.is_empty() {
        return Err("outbound is required".into());
    }
    if outbound.chars().any(char::is_whitespace) {
        return Err("outbound must not contain whitespace".into());
    }
    Ok(())
}

pub(crate) fn ruleset_to_value(set: &RuleSet) -> Value {
    json!({
        "id": set.id,
        "name": set.name,
        "url": set.url,
        "outbound": set.outbound,
        "priority": set.priority,
        "disabled": set.disabled,
    })
}

impl UiApp {
    pub(crate) fn render_page(&mut self, ui: &mut Ui<'_>) {
        match self.page {
            Page::Overview => self.page_overview(ui),
            Page::Connections => self.page_connections(ui),
            Page::Blocked => self.page_blocked(ui),
            Page::Routing => self.page_routing(ui),
            Page::RuleSets => self.page_rulesets(ui),
            Page::Diagnostics => self.page_diagnostics(ui),
            Page::Health => self.page_health(ui),
            Page::Mtu => self.page_mtu(ui),
            Page::Nat => self.page_nat(ui),
            Page::Ai => self.page_ai(ui),
            Page::Settings => self.page_settings(ui),
            Page::Appearance => self.page_appearance(ui),
            Page::About => self.page_about(ui),
        }
    }

    fn page_overview(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let page = self.page;
        page_header_with(
            ui,
            lang,
            page,
            tr(
                lang,
                "引擎状态、调度与连接概览",
                "Engine status, scheduling and connections",
            ),
            |ui| {
                if ui
                    .button(tr(lang, "刷新", "Refresh"))
                    .ghost()
                    .icon(IconName::Refresh)
                    .clicked()
                {
                    self.start_load(LoadKind::Engine);
                    self.start_load(LoadKind::Tray);
                    self.start_load(LoadKind::Adapters);
                }
            },
        );
        let phase = self
            .engine
            .as_ref()
            .map(|engine| engine.phase.clone())
            .or_else(|| self.tray_status.as_ref().map(|tray| tray.phase.clone()))
            .unwrap_or_else(|| "unknown".into());
        let mode = self
            .engine
            .as_ref()
            .map(|engine| engine.mode.clone())
            .or_else(|| {
                self.settings
                    .as_ref()
                    .map(|snapshot| snapshot.settings.mode.clone())
            })
            .unwrap_or_else(|| "tun".into());
        let strategy = self
            .engine
            .as_ref()
            .and_then(|engine| engine.strategy.clone())
            .or_else(|| {
                self.settings
                    .as_ref()
                    .and_then(|snapshot| snapshot.settings.strategy.clone())
            })
            .unwrap_or_else(|| "round-robin".into());

        // Quick stats row.
        let phase_tone = if phase == "running" {
            Tone::Success
        } else if phase == "starting" || phase == "stopping" {
            Tone::Warning
        } else {
            Tone::Neutral
        };
        group_surface(ui, |ui| {
            ui.flow().w_fill().gap(10).children(|ui| {
                let connections = self.connections.as_ref().map(|c| c.connections.len());
                let blocked = self.blocked.as_ref().map(|b| b.entries.len());
                let selected = self
                    .adapters
                    .iter()
                    .filter(|adapter| adapter.selected)
                    .count();
                stat_tile(
                    ui,
                    tr(lang, "引擎阶段", "Engine phase"),
                    phase.clone(),
                    phase_tone,
                    None,
                );
                stat_tile(
                    ui,
                    tr(lang, "运行模式", "Run mode"),
                    if mode == "tun" {
                        "TUN".into()
                    } else {
                        "Proxy".into()
                    },
                    Tone::Accent,
                    None,
                );
                stat_tile(
                    ui,
                    tr(lang, "已选网卡", "Selected adapters"),
                    format!("{selected}/{}", self.adapters.len()),
                    if selected > 0 {
                        Tone::Success
                    } else {
                        Tone::Neutral
                    },
                    None,
                );
                stat_tile(
                    ui,
                    tr(lang, "拦截域名", "Blocked domains"),
                    blocked.map(|n| n.to_string()).unwrap_or_else(|| "—".into()),
                    Tone::Neutral,
                    None,
                );
                stat_tile(
                    ui,
                    tr(lang, "连接", "Connections"),
                    connections
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| "—".into()),
                    Tone::Neutral,
                    None,
                );
            });
        });

        let columns = overview_columns(ui.available_width());
        let adapter_slider_width = overview_adapter_slider_width(columns);
        ui.grid_cols(columns)
            .w_fill()
            .gap(OVERVIEW_COLUMN_GAP)
            .items_stretch()
            .children(|ui| {
                group_surface_with(ui, |style| style.h_fill(), |ui| {
                    ui.row().w_fill().items_center().gap(8).children(|ui| {
                        ui.heading(tr(lang, "引擎", "Engine"));
                        let (tone, phase_text) = if phase == "running" {
                            (Tone::Success, phase.clone())
                        } else if phase == "starting" || phase == "stopping" {
                            (Tone::Warning, phase.clone())
                        } else {
                            (Tone::Neutral, phase.clone())
                        };
                        status_text(ui, tone, &phase_text);
                        ui.spacer();
                        if let Some(engine) = &self.engine {
                            ui.row().gap(8).items_center().flex_wrap().children(|ui| {
                                status_text(
                                    ui,
                                    if engine.core_connected {
                                        Tone::Success
                                    } else {
                                        Tone::Neutral
                                    },
                                    if engine.core_connected {
                                        "core ok"
                                    } else {
                                        "core offline"
                                    },
                                );
                                if engine.core_elevated {
                                    let t = ui.theme();
                                    ui.text(tr(lang, "管理员", "elevated"))
                                        .text_sm()
                                        .font_medium()
                                        .text_color(t.accent);
                                }
                                if let Some(version) = &engine.core_version {
                                    ui.text(version.clone()).text_sm().mono().muted();
                                }
                            });
                        }
                    });
                    if let Some(error) = self.engine_err.clone() {
                        if self.engine_unavailable {
                            notice_with_detail(
                                ui,
                                lang,
                                Tone::Warning,
                                None,
                                tr(lang, "引擎暂不可用。", "Engine unavailable."),
                                &error,
                            );
                        } else {
                            alert_error(
                                ui,
                                lang,
                                "引擎状态读取失败",
                                "Engine snapshot failed",
                                &error,
                            );
                        }
                    }
                    let mut start_mode = if mode == "proxy" {
                        "proxy".to_string()
                    } else {
                        "tun".to_string()
                    };
                    ui.row()
                        .w_fill()
                        .gap(8)
                        .items_end()
                        .flex_wrap()
                        .children(|ui| {
                            ui.column().gap(4).children(|ui| {
                                field_label(ui, tr(lang, "启动模式", "Start mode"));
                                let options = [
                                    (
                                        "tun".to_string(),
                                        tr(lang, "TUN 模式", "TUN mode").to_string(),
                                    ),
                                    (
                                        "proxy".to_string(),
                                        tr(lang, "系统代理模式", "Proxy mode").to_string(),
                                    ),
                                ];
                                let _ = ui.select(&mut start_mode, &options).w(160);
                            });
                            if ui
                                .button(tr(lang, "启动引擎", "Start engine"))
                                .primary()
                                .icon(IconName::Play)
                                .clicked()
                            {
                                self.start_op(OpTag::EngineStart {
                                    mode: Some(start_mode.clone()),
                                });
                            }
                            let stop_clicked = if phase != "running" {
                                ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                                    ui.button(tr(lang, "停止引擎", "Stop engine"))
                                        .primary()
                                        .icon(IconName::Stop)
                                        .disabled(true)
                                        .clicked()
                                })
                            } else {
                                ui.with_theme(danger_button_theme(&ui.theme()), |ui| {
                                    ui.button(tr(lang, "停止引擎", "Stop engine"))
                                        .danger()
                                        .icon(IconName::Stop)
                                        .clicked()
                                })
                            };
                            if stop_clicked {
                                ui.open_dialog("confirm-engine-stop");
                            }
                        });
            if ui
                .alert_dialog(
                    "confirm-engine-stop",
                    tr(lang, "停止引擎？", "Stop the engine?"),
                )
                .description(tr(
                    lang,
                    "正在进行的连接将通过引擎中断，系统代理与 TUN 路由会被还原。",
                    "Active connections will drop, and system proxy / TUN routes will be restored.",
                ))
                .confirm(tr(lang, "停止", "Stop"))
                .cancel(tr(lang, "取消", "Cancel"))
                .danger()
                .confirmed()
            {
                self.start_op(OpTag::EngineStop);
            }
                    if let Some(engine) = self.engine.clone() {
                        ui.separator();
                        ui.column().w_fill().gap(6).children(|ui| {
                            ui.row()
                                .w_fill()
                                .gap(12)
                                .items_center()
                                .flex_wrap()
                                .children(|ui| {
                                    meta_pair(
                                        ui,
                                        tr(lang, "下载", "Download"),
                                        &format_bps(engine.download_bps),
                                    );
                                    meta_pair(
                                        ui,
                                        tr(lang, "上传", "Upload"),
                                        &format_bps(engine.upload_bps),
                                    );
                                    meta_pair(
                                        ui,
                                        tr(lang, "会话流量", "Session bytes"),
                                        &format_bytes(engine.session_bytes),
                                    );
                                    meta_pair(
                                        ui,
                                        tr(lang, "连接数", "Connections"),
                                        &engine.connections.to_string(),
                                    );
                                });
                            ui.column().w_fill().gap(4).children(|ui| {
                                kv_compact(
                                    ui,
                                    tr(lang, "策略", "Strategy"),
                                    engine.strategy.clone().unwrap_or(strategy.clone()),
                                );
                                kv_compact(
                                    ui,
                                    tr(lang, "TCP 配置", "TCP profile"),
                                    engine.tcp_profile.clone().unwrap_or_else(|| "—".into()),
                                );
                                if engine.ipv4_only_fallback {
                                    ui.text(tr(
                                        lang,
                                        "IPv4-only 回退已启用",
                                        "IPv4-only fallback active",
                                    ))
                                    .text_sm()
                                    .muted();
                                }
                                if let Some(reason) = &engine.reason {
                                    if !reason.is_empty() {
                                        ui.collapsible(tr(lang, "状态详情", "Status details"))
                                            .children(|ui| {
                                                ui.text(reason.clone())
                                                    .text_sm()
                                                    .muted()
                                                    .selectable();
                                            });
                                    }
                                }
                                kv_compact(
                                    ui,
                                    tr(lang, "采样时间", "Sampled at"),
                                    engine.sampled_at.clone(),
                                );
                            });
                        });
                    }
                });

                group_surface_with(ui, |style| style.h_fill(), |ui| {
            ui.row().w_fill().items_center().gap(8).children(|ui| {
                ui.heading(tr(lang, "调度与网卡", "Scheduling & adapters"));
                info_tip(
                    ui,
                    tr(lang, "调度说明", "Scheduling details"),
                    tr(
                        lang,
                        "修改先保留为草稿，保存后写入后端。",
                        "Edits stay in a local draft until saved.",
                    ),
                );
                ui.spacer();
                if ui
                    .button(tr(lang, "刷新网卡", "Refresh adapters"))
                    .ghost()
                    .icon(IconName::Refresh)
                    .clicked()
                {
                    self.start_op(OpTag::AdapterRefresh);
                }
            });
            let mut strategy_index = STRATEGIES
                .iter()
                .position(|(id, _, _)| *id == strategy)
                .unwrap_or(0);
            let strategy_options: Vec<(usize, &str)> = STRATEGIES
                .iter()
                .enumerate()
                .map(|(index, (_, zh, en))| (index, tr(lang, zh, en)))
                .collect();
            let weighted = strategy == "weighted";
            let weighted_color = {
                let t = ui.theme();
                if weighted {
                    t.accent
                } else {
                    t.muted_foreground
                }
            };
            ui.row().w_fill().gap(8).items_end().flex_wrap().children(|ui| {
                ui.column().gap(4).children(|ui| {
                    field_label(ui, tr(lang, "负载均衡策略", "Scheduling strategy"));
                    let _ = ui.select(&mut strategy_index, &strategy_options).w(200);
                });
                ui.text(tr(
                    lang,
                    "加权（按活跃网卡权重）",
                    "Weighted (per-adapter weights)",
                ))
                .text_sm()
                .text_color(weighted_color)
                .tooltip(tr(
                    lang,
                    "加权策略按当前活跃网卡的权重分配流量。",
                    "Weighted strategy distributes traffic by the weights of active adapters.",
                ));
            });
            ui.separator();
            if self.adapters.is_empty() {
                if let Some(error) = self.adapters_err.clone() {
                    alert_error(ui, lang, "网卡列表读取失败", "Adapter list failed", &error);
                } else {
                    empty_state(
                        ui,
                        IconName::Wifi,
                        tr(lang, "没有可用网卡", "No adapters found"),
                        tr(
                            lang,
                            "点击“刷新网卡”重新枚举系统网络适配器。",
                            "Use Refresh adapters to enumerate system interfaces.",
                        ),
                    );
                }
            } else {
                let mut weight_updates: Vec<(usize, i32)> = Vec::new();
                for (index, adapter) in self.adapters.iter_mut().enumerate() {
                    if index > 0 {
                        ui.separator();
                    }
                    ui.row()
                        .w_fill()
                        .gap(8)
                        .py(3)
                        .items_center()
                        .children(|ui| {
                            let mut selected = adapter.selected;
                            if ui.checkbox(&mut selected, "").changed() {
                                adapter.selected = selected;
                            }
                            ui.column().gap(1).w_fill().children(|ui| {
                                ui.row().gap(8).items_center().flex_wrap().children(|ui| {
                                    ui.text(adapter.name.clone()).font_medium();
                                    ui.text(format!(
                                        "{} · if {} · metric {}",
                                        adapter.kind, adapter.if_index, adapter.metric
                                    ))
                                    .text_sm()
                                    .muted();
                                    if adapter.is_virtual {
                                        ui.text(tr(lang, "虚拟", "virtual")).text_sm().muted();
                                    }
                                    if !adapter.operational {
                                        status_text(ui, Tone::Warning, tr(lang, "未连接", "down"));
                                    }
                                });
                                ui.text(adapter.description.clone())
                                    .text_sm()
                                    .muted()
                                    .truncate();
                            });
                            let mut weight = adapter.weight.clamp(1, 100);
                            let slider = ui
                                .slider(&mut weight, 1..=100)
                                .w(adapter_slider_width)
                                .disabled(!weighted || !adapter.selected);
                            if slider.changed() && weight != adapter.weight {
                                weight_updates.push((index, weight));
                            }
                            ui.text(format!("{weight}"))
                                .w(28)
                                .text_sm()
                                .tabular_nums(true)
                                .muted();
                        });
                }
                for (index, weight) in weight_updates {
                    if let Some(adapter) = self.adapters.get_mut(index) {
                        adapter.weight = weight;
                    }
                }
                ui.separator();
                action_row(ui, |ui| {
                    if ui
                        .button(tr(lang, "保存调度", "Save scheduling"))
                        .primary()
                        .icon(IconName::Save)
                        .clicked()
                    {
                        let strategy_id = STRATEGIES[strategy_index].0.to_string();
                        let mut mode_value = mode.clone();
                        if mode_value != "proxy" && mode_value != "tun" {
                            mode_value = "tun".into();
                        }
                        let adapters = self.adapters.clone();
                        self.start_op(OpTag::EngineSaveScheduling {
                            mode: mode_value,
                            strategy: Some(strategy_id),
                            adapters,
                        });
                    }
                    if ui
                        .button(tr(lang, "保存网卡选择", "Save adapter selection"))
                        .clicked()
                    {
                        let strategy_id = STRATEGIES[strategy_index].0.to_string();
                        let weighted_flag = strategy_id == "weighted";
                        let mut mode_value = mode.clone();
                        if mode_value != "proxy" && mode_value != "tun" {
                            mode_value = "tun".into();
                        }
                        let adapters = self.adapters.clone();
                        self.start_op(OpTag::AdapterSaveSelection {
                            mode: mode_value,
                            weighted: weighted_flag,
                            strategy: Some(strategy_id),
                            adapters,
                        });
                    }
                });
            }
        });

                group_surface_with(ui, |style| style.h_fill(), |ui| {
                    ui.heading(tr(lang, "托盘与关闭行为", "Tray & close behavior"));
                    let close_to_tray = self
                        .settings
                        .as_ref()
                        .map(|snapshot| snapshot.settings.close_to_tray)
                        .unwrap_or(false);
                    ui.row().gap(12).items_center().flex_wrap().children(|ui| {
                        status_text(
                            ui,
                            if self.tray.is_some() {
                                Tone::Success
                            } else if self.tray_error.is_some() {
                                Tone::Danger
                            } else {
                                Tone::Neutral
                            },
                            if self.tray.is_some() {
                                tr(lang, "原生托盘已启用", "Native tray active")
                            } else if self.tray_error.is_some() {
                                tr(lang, "托盘不可用", "Tray unavailable")
                            } else {
                                tr(lang, "托盘初始化中", "Tray initializing")
                            },
                        );
                        if close_to_tray && self.tray.is_some() {
                            let t = ui.theme();
                            ui.text(tr(lang, "关闭到托盘", "Close to tray"))
                                .text_sm()
                                .font_medium()
                                .text_color(t.accent);
                        }
                    });
                    if let Some(error) = &self.tray_error {
                        notice_with_detail(
                            ui,
                            lang,
                            Tone::Warning,
                            Some(tr(lang, "托盘错误", "Tray error")),
                            tr(lang, "展开详情查看原因。", "Open Details for the cause."),
                            error,
                        );
                    }
                    if let Some(tray) = &self.tray_status {
                        ui.column().w_fill().gap(4).children(|ui| {
                            kv_compact(ui, tr(lang, "托盘阶段", "Tray phase"), tray.phase.clone());
                            kv_compact(ui, tr(lang, "托盘模式", "Tray mode"), tray.mode.clone());
                        });
                    } else if let Some(error) = &self.tray_status_err {
                        notice_with_detail(
                            ui,
                            lang,
                            Tone::Warning,
                            Some(tr(lang, "托盘状态错误", "Tray status error")),
                            tr(lang, "展开详情查看原因。", "Open Details for the cause."),
                            error,
                        );
                    }
                    ui.collapsible(tr(lang, "托盘行为说明", "Tray behavior")).children(|ui| {
                        ui.text(tr(
                            lang,
                            "CPUI 主窗口无边框；托盘使用系统原生命令菜单（显示/启动/停止/退出），不模拟圆角弹出面板。",
                            "The CPUI window is borderless; the tray uses a native system command menu (show/start/stop/quit) instead of a simulated rounded popup.",
                        ))
                        .text_sm()
                        .muted();
                    });
                });

                group_surface_with(ui, |style| style.h_fill(), |ui| {
                    ui.heading(tr(lang, "运行环境", "Runtime"));
                    if let Some(handshake) = &self.handshake {
                        ui.column().w_fill().gap(4).children(|ui| {
                            kv_compact(
                                ui,
                                tr(lang, "后端版本", "Backend"),
                                handshake.backend_version.clone(),
                            );
                            kv_compact(
                                ui,
                                tr(lang, "协议版本", "Protocol"),
                                handshake.protocol_version,
                            );
                            kv_compact(ui, tr(lang, "Go 版本", "Go"), handshake.go_version.clone());
                            kv_compact(
                                ui,
                                tr(lang, "平台", "Platform"),
                                format!("{} / {}", handshake.os, handshake.arch),
                            );
                            kv_compact(
                                ui,
                                tr(lang, "配置路径", "Config path"),
                                truncate_chars(&handshake.config_path, 44),
                            );
                            kv_compact(ui, tr(lang, "PID", "PID"), handshake.pid);
                        });
                    } else {
                        loading_row(ui, lang);
                    }
                    ui.row().w_fill().gap(8).items_center().flex_wrap().children(|ui| {
                        if ui.button(tr(lang, "Ping", "Ping")).clicked() {
                            self.start_load(LoadKind::Ping);
                        }
                        if let Some(ms) = self.latencies.get(&LoadKind::Ping) {
                            let t = ui.theme();
                            ui.text(format!("{ms} ms"))
                                .text_sm()
                                .font_medium()
                                .text_color(t.success);
                        }
                        ui.text(format!("{} RPC", self.request_count))
                            .text_sm()
                            .muted();
                    });
                });
            });
    }

    fn page_connections(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let page = self.page;
        page_header_with(
            ui,
            lang,
            page,
            tr(
                lang,
                "查看活动连接，按进程、目标或出站过滤",
                "Live connections filtered by process, target or outbound",
            ),
            |ui| {
                if ui
                    .button(tr(lang, "刷新", "Refresh"))
                    .primary()
                    .icon(IconName::Refresh)
                    .clicked()
                {
                    self.connections_page = 0;
                    self.start_load(LoadKind::Connections);
                    self.start_load(LoadKind::Engine);
                }
            },
        );
        ui.row().w_fill().gap(10).items_center().children(|ui| {
            ui.text_input(&mut self.connections_filter)
                .placeholder(tr(
                    lang,
                    "过滤进程 / 域名 / 目标 / 出站",
                    "Filter process / domain / target / outbound",
                ))
                .icon(IconName::Search)
                .clearable()
                .w_fill();
        });
        if let Some(error) = self.connections_err.clone() {
            alert_error(
                ui,
                lang,
                "连接列表读取失败",
                "Connection list failed",
                &error,
            );
            return;
        }
        let Some(snapshot) = self.connections.clone() else {
            loading_row(ui, lang);
            return;
        };
        ui.row()
            .w_fill()
            .gap(14)
            .items_center()
            .flex_wrap()
            .children(|ui| {
                meta_pair(ui, tr(lang, "阶段", "phase"), &snapshot.phase);
                meta_pair(ui, tr(lang, "模式", "mode"), &snapshot.mode);
                meta_pair(ui, tr(lang, "采样", "sampled"), &snapshot.sampled_at);
                ui.spacer();
                ui.text(format!(
                    "{} {}",
                    snapshot.connections.len(),
                    tr(lang, "条连接", "connections")
                ))
                .text_sm()
                .muted();
            });
        let filtered: Vec<&ConnectionView> = snapshot
            .connections
            .iter()
            .filter(|conn| {
                self.connections_filter.trim().is_empty()
                    || [
                        conn.process.as_str(),
                        conn.protocol.as_str(),
                        conn.client.as_str(),
                        conn.target.as_str(),
                        conn.domain.as_str(),
                        conn.remote_ip.as_str(),
                        conn.outbound.as_str(),
                        conn.adapter.as_str(),
                    ]
                    .iter()
                    .any(|field| contains_ignore_case(field, &self.connections_filter))
            })
            .collect();
        if filtered.is_empty() {
            empty_state(
                ui,
                IconName::Plug,
                tr(lang, "没有匹配的连接", "No matching connections"),
                tr(
                    lang,
                    if snapshot.connections.is_empty() {
                        "引擎未运行或当前没有活动连接。"
                    } else {
                        "调整过滤条件以查看其他连接。"
                    },
                    if snapshot.connections.is_empty() {
                        "The engine is stopped or has no active connections."
                    } else {
                        "Adjust the filter to see other connections."
                    },
                ),
            );
            return;
        }
        let pages = filtered.len().div_ceil(PAGE_SIZE_CONNECTIONS);
        if self.connections_page >= pages {
            self.connections_page = pages.saturating_sub(1);
        }
        let start = self.connections_page * PAGE_SIZE_CONNECTIONS;
        let rows: Vec<&ConnectionView> = filtered
            .into_iter()
            .skip(start)
            .take(PAGE_SIZE_CONNECTIONS)
            .collect();
        let columns = [
            TableColumn::new(tr(lang, "进程", "Process")).w(120),
            TableColumn::new(tr(lang, "协议", "Proto")).w(60),
            TableColumn::new(tr(lang, "目标", "Target")).w_fill(),
            TableColumn::new(tr(lang, "出站", "Outbound")).w(120),
            TableColumn::new(tr(lang, "网卡", "Adapter")).w(90),
            TableColumn::new(tr(lang, "流量", "Traffic")).w(120),
        ];
        group_surface(ui, |ui| {
            let response =
                ui.table(&columns, rows.len())
                    .row_height(44.0)
                    .h(430)
                    .show(|row, index| {
                        let conn = rows[index];
                        row.text(if conn.process.is_empty() {
                            "—"
                        } else {
                            &conn.process
                        });
                        row.text(if conn.protocol.is_empty() {
                            "—"
                        } else {
                            &conn.protocol
                        });
                        let target = if !conn.domain.is_empty() {
                            format!("{}:{} ({})", conn.domain, conn.remote_port, conn.remote_ip)
                        } else if !conn.target.is_empty() {
                            conn.target.clone()
                        } else {
                            format!("{}:{}", conn.remote_ip, conn.remote_port)
                        };
                        row.text(target).selectable();
                        row.text(if conn.outbound_detail.is_empty() {
                            if conn.outbound.is_empty() {
                                "—"
                            } else {
                                &conn.outbound
                            }
                        } else {
                            &conn.outbound_detail
                        });
                        row.text(if conn.adapter.is_empty() {
                            "—"
                        } else {
                            &conn.adapter
                        });
                        row.cell(|ui| {
                            ui.text(format!(
                                "↑ {} ↓ {}",
                                format_bytes(conn.bytes_up),
                                format_bytes(conn.bytes_down)
                            ))
                            .text_sm()
                            .mono();
                        });
                        let _ = index;
                    });
            let _ = response;
            if pages > 1 {
                ui.row().w_fill().justify_end().children(|ui| {
                    ui.pagination(&mut self.connections_page, pages)
                        .siblings(2)
                        .simple();
                });
            }
        });
    }

    fn page_blocked(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let page = self.page;
        page_header_with(
            ui,
            lang,
            page,
            tr(
                lang,
                "按网卡维护运行时拦截域名",
                "Runtime blocked domains by adapter",
            ),
            |ui| {
                if ui
                    .button(tr(lang, "刷新", "Refresh"))
                    .icon(IconName::Refresh)
                    .clicked()
                {
                    self.start_load(LoadKind::Blocked);
                }
                let empty = self
                    .blocked
                    .as_ref()
                    .map(|snapshot| snapshot.entries.is_empty())
                    .unwrap_or(true);
                let clear_clicked = if empty {
                    ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                        ui.button(tr(lang, "清空全部", "Clear all"))
                            .primary()
                            .disabled(true)
                            .clicked()
                    })
                } else {
                    ui.with_theme(danger_button_theme(&ui.theme()), |ui| {
                        ui.button(tr(lang, "清空全部", "Clear all"))
                            .danger()
                            .icon(IconName::Trash)
                            .clicked()
                    })
                };
                if clear_clicked {
                    ui.open_dialog("confirm-blocked-clear");
                }
            },
        );
        if let Some(error) = self.blocked_err.clone() {
            alert_error(
                ui,
                lang,
                "拦截域名读取失败",
                "Blocked domains failed",
                &error,
            );
        }
        if let Some(snapshot) = self.blocked.clone() {
            ui.row().gap(14).items_center().flex_wrap().children(|ui| {
                status_text(
                    ui,
                    if snapshot.enabled {
                        Tone::Success
                    } else {
                        Tone::Neutral
                    },
                    if snapshot.enabled {
                        tr(lang, "拦截已启用", "Blocking enabled")
                    } else {
                        tr(lang, "拦截未启用", "Blocking disabled")
                    },
                );
                status_text(
                    ui,
                    if snapshot.use_expiry {
                        Tone::Warning
                    } else {
                        Tone::Neutral
                    },
                    if snapshot.use_expiry {
                        tr(lang, "使用过期时间", "Expiry enabled")
                    } else {
                        tr(lang, "永久有效", "No expiry")
                    },
                );
                ui.spacer();
                meta_pair(
                    ui,
                    tr(lang, "条目", "entries"),
                    &snapshot.entries.len().to_string(),
                );
            });
        }
        if ui
            .alert_dialog("confirm-blocked-clear", tr(lang, "清空全部拦截域名？", "Clear all blocked domains?"))
            .description(tr(
                lang,
                "所有网卡上的运行时拦截条目都会被移除，此操作不可撤销。",
                "Every runtime blocked entry on all adapters will be removed. This cannot be undone.",
            ))
            .confirm(tr(lang, "清空", "Clear all"))
            .cancel(tr(lang, "取消", "Cancel"))
            .danger()
            .confirmed()
        {
            self.start_op(OpTag::BlockedClear);
        }

        // Add form.
        let adapter_choices: Vec<String> = {
            let mut ids: Vec<String> = self
                .adapters
                .iter()
                .filter(|adapter| !adapter.id.is_empty())
                .map(|adapter| adapter.id.clone())
                .collect();
            if let Some(snapshot) = &self.blocked {
                for entry in &snapshot.entries {
                    if !ids.contains(&entry.adapter) {
                        ids.push(entry.adapter.clone());
                    }
                }
            }
            ids
        };
        if self.blocked_adapter_draft.is_empty() {
            if let Some(adapter) = self
                .adapters
                .iter()
                .find(|adapter| adapter.selected)
                .or_else(|| self.adapters.first())
            {
                self.blocked_adapter_draft = adapter.id.clone();
            }
        }
        group_surface(ui, |ui| {
            ui.heading(tr(lang, "添加拦截域名", "Add blocked domain"));
            ui.row()
                .w_fill()
                .gap(10)
                .items_end()
                .flex_wrap()
                .children(|ui| {
                    ui.column().gap(4).children(|ui| {
                        field_label(ui, tr(lang, "网卡", "Adapter"));
                        if adapter_choices.is_empty() {
                            ui.text(tr(lang, "无可用网卡", "No adapters"))
                                .muted()
                                .w(220.0);
                        } else {
                            let options: Vec<(String, String)> = adapter_choices
                                .iter()
                                .map(|id| (id.clone(), id.clone()))
                                .collect();
                            let mut current = self.blocked_adapter_draft.clone();
                            if ui.select(&mut current, &options).w(240).changed() {
                                self.blocked_adapter_draft = current;
                            }
                        }
                    });
                    ui.column().gap(4).w(260.0).children(|ui| {
                        field_label(ui, tr(lang, "域名", "Domain"));
                        ui.text_input(&mut self.blocked_domain_draft)
                            .placeholder("example.com")
                            .icon(IconName::Globe)
                            .clearable()
                            .tooltip(tr(
                                lang,
                                "仅接受裸主机名（例如 example.com），不接受协议、路径或空格。",
                                "Enter a bare hostname only (for example example.com); schemes, paths and spaces are rejected.",
                            ))
                            .w_fill();
                    });
                    if ui
                        .button(tr(lang, "添加", "Add"))
                        .primary()
                        .icon(IconName::Plus)
                        .clicked()
                    {
                        if self.blocked_adapter_draft.trim().is_empty() {
                            self.toast_error(tr(lang, "请选择网卡", "Select an adapter first"));
                        } else {
                            match validate_domain_input(&self.blocked_domain_draft) {
                                Ok(domain) => {
                                    let adapter = self.blocked_adapter_draft.clone();
                                    self.blocked_domain_draft.clear();
                                    self.start_op(OpTag::BlockedAdd { adapter, domain });
                                }
                                Err(error) => self.toast_error(error),
                            }
                        }
                    }
                });
            ui.text(tr(
                lang,
                "仅接受裸主机名（例如 example.com）。",
                "Bare hostnames only (for example example.com).",
            ))
            .text_sm()
            .muted();
        });

        ui.row().w_fill().gap(10).items_center().children(|ui| {
            ui.text_input(&mut self.blocked_filter)
                .placeholder(tr(lang, "过滤网卡或域名", "Filter adapter or domain"))
                .icon(IconName::Search)
                .clearable()
                .w_fill();
        });

        let Some(snapshot) = self.blocked.clone() else {
            loading_row(ui, lang);
            return;
        };
        let filtered: Vec<&BlockedDomainEntry> = snapshot
            .entries
            .iter()
            .filter(|entry| {
                self.blocked_filter.trim().is_empty()
                    || contains_ignore_case(&entry.adapter, &self.blocked_filter)
                    || contains_ignore_case(&entry.domain, &self.blocked_filter)
            })
            .collect();
        if filtered.is_empty() {
            empty_state(
                ui,
                IconName::Shield,
                tr(lang, "拦截列表为空", "No blocked domains"),
                tr(
                    lang,
                    if snapshot.entries.is_empty() {
                        "使用上方表单添加域名，或调整过滤条件。"
                    } else {
                        "调整过滤条件以查看其他条目。"
                    },
                    if snapshot.entries.is_empty() {
                        "Add a domain with the form above or change the filter."
                    } else {
                        "Adjust the filter to see other entries."
                    },
                ),
            );
            return;
        }
        let pages = filtered.len().div_ceil(PAGE_SIZE_BLOCKED);
        if self.blocked_page >= pages {
            self.blocked_page = pages.saturating_sub(1);
        }
        let start = self.blocked_page * PAGE_SIZE_BLOCKED;
        let rows: Vec<BlockedDomainEntry> = filtered
            .into_iter()
            .skip(start)
            .take(PAGE_SIZE_BLOCKED)
            .cloned()
            .collect();
        let columns = [
            TableColumn::new(tr(lang, "网卡", "Adapter")).w(150),
            TableColumn::new(tr(lang, "域名", "Domain")).w_fill(),
            TableColumn::new(tr(lang, "剩余", "Remaining")).w(90),
            TableColumn::new(tr(lang, "到期时间", "Expires")).w(150),
            TableColumn::new(tr(lang, "操作", "Actions")).w(120),
        ];
        group_surface(ui, |ui| {
            let mut remove: Option<(String, String)> = None;
            ui.table(&columns, rows.len())
                .row_height(44.0)
                .h(430)
                .show(|row, index| {
                    let entry = &rows[index];
                    row.text(entry.adapter.clone());
                    row.text(entry.domain.clone()).selectable();
                    row.text(format_remaining(entry, lang));
                    row.text(entry.expires_at.clone());
                    row.cell(|ui| {
                        if ui.with_theme(danger_button_theme(&ui.theme()), |ui| {
                            ui.button(tr(lang, "移除", "Remove"))
                                .danger()
                                .icon(IconName::Trash)
                                .clicked()
                        }) {
                            remove = Some((entry.adapter.clone(), entry.domain.clone()));
                        }
                    });
                });
            if let Some((adapter, domain)) = remove {
                self.start_op(OpTag::BlockedRemove { adapter, domain });
            }
            if pages > 1 {
                ui.row().w_fill().justify_end().children(|ui| {
                    ui.pagination(&mut self.blocked_page, pages)
                        .siblings(2)
                        .simple();
                });
            }
        });
    }

    fn page_routing(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let page = self.page;
        page_header_with(
            ui,
            lang,
            page,
            tr(
                lang,
                "编辑有序路由规则，支持校验与导入导出",
                "Edit ordered routing rules, validate and import/export",
            ),
            |ui| {
                if ui
                    .button(tr(lang, "刷新", "Refresh"))
                    .ghost()
                    .icon(IconName::Refresh)
                    .clicked()
                {
                    self.start_load(LoadKind::Routing);
                }
                if ui
                    .button(tr(lang, "保存", "Save"))
                    .primary()
                    .icon(IconName::Save)
                    .clicked()
                {
                    self.begin_routing_save();
                }
            },
        );
        if let Some(error) = self.routing_err.clone() {
            alert_error(
                ui,
                lang,
                "路由快照读取失败",
                "Routing snapshot failed",
                &error,
            );
        }
        let Some(snapshot) = self.routing.clone() else {
            loading_row(ui, lang);
            return;
        };
        ui.row()
            .w_fill()
            .gap(14)
            .items_center()
            .flex_wrap()
            .children(|ui| {
                meta_pair(ui, "rev", &truncate_chars(&snapshot.revision, 12));
                meta_pair(
                    ui,
                    tr(lang, "出站数", "outbounds"),
                    &snapshot.outbounds.len().to_string(),
                );
                meta_pair(
                    ui,
                    tr(lang, "规则数", "rules"),
                    &self.routing_draft_rules.len().to_string(),
                );
                if self.routing_draft_is_dirty() {
                    status_text(ui, Tone::Warning, tr(lang, "草稿未保存", "Unsaved draft"));
                }
                ui.spacer();
                if !snapshot.match_order.is_empty() {
                    ui.text(format!(
                        "{}: {}",
                        tr(lang, "匹配顺序", "Match order"),
                        snapshot.match_order.join(" → ")
                    ))
                    .text_sm()
                    .muted();
                }
            });
        if snapshot.restart_required {
            notice(
                ui,
                Tone::Warning,
                Some(tr(lang, "需要重启引擎", "Engine restart required")),
                &snapshot.restart_reason.clone().unwrap_or_else(|| {
                    tr(
                        lang,
                        "规则已保存，重启引擎后生效。",
                        "Rules saved; restart the engine to apply.",
                    )
                    .into()
                }),
            );
        }

        // Add / edit rule form.
        let editing = self
            .routing_edit_index
            .filter(|index| *index < self.routing_draft_rules.len());
        let match_types: Vec<(String, String)> = MATCH_TYPES
            .iter()
            .map(|(id, zh, en)| (id.to_string(), tr(lang, zh, en).to_string()))
            .collect();
        let outbound_options: Vec<(String, String)> = if snapshot.outbounds.is_empty() {
            vec![("direct".to_string(), "direct".to_string())]
        } else {
            snapshot
                .outbounds
                .iter()
                .map(|outbound| {
                    let label = if outbound.label.is_empty() {
                        outbound.id.clone()
                    } else {
                        outbound.label.clone()
                    };
                    (outbound.id.clone(), label)
                })
                .collect()
        };
        if !outbound_options
            .iter()
            .any(|(id, _)| id == &self.routing_new_outbound)
        {
            self.routing_new_outbound = outbound_options[0].0.clone();
        }
        let mut match_type_value = self.routing_new_match_type.clone();
        let mut outbound_value = self.routing_new_outbound.clone();
        let mut priority_value: i32 = self.routing_new_priority.trim().parse().unwrap_or(0);
        group_surface(ui, |ui| {
            ui.row().items_center().children(|ui| {
                ui.heading(if editing.is_some() {
                    tr(lang, "编辑规则", "Edit rule")
                } else {
                    tr(lang, "添加规则", "Add rule")
                });
                ui.spacer();
                if editing.is_some() {
                    status_text(
                        ui,
                        Tone::Warning,
                        tr(lang, "正在编辑已有规则", "editing existing rule"),
                    );
                }
            });
            ui.row()
                .w_fill()
                .gap(10)
                .items_end()
                .flex_wrap()
                .children(|ui| {
                    ui.column().gap(4).children(|ui| {
                        field_label(ui, tr(lang, "匹配类型", "Match type"));
                        if ui
                            .select(&mut match_type_value, &match_types)
                            .w(140)
                            .changed()
                        {
                            self.routing_new_match_type = match_type_value.clone();
                        }
                    });
                    ui.column().gap(4).w(280.0).children(|ui| {
                        field_label(ui, tr(lang, "匹配值", "Value"));
                        ui.text_input(&mut self.routing_new_value)
                            .placeholder(match self.routing_new_match_type.as_str() {
                                "domain" => "example.com",
                                "ip" => "1.1.1.1/32",
                                _ => "chrome.exe",
                            })
                            .clearable()
                            .w_fill();
                    });
                    ui.column().gap(4).children(|ui| {
                        field_label(ui, tr(lang, "出站", "Outbound"));
                        if ui
                            .select(&mut outbound_value, &outbound_options)
                            .w(200)
                            .changed()
                        {
                            self.routing_new_outbound = outbound_value.clone();
                        }
                    });
                    ui.column().gap(4).children(|ui| {
                        field_label(ui, tr(lang, "优先级", "Priority"));
                        if ui
                            .number_input(&mut priority_value, -1000..=1000)
                            .w(110)
                            .changed()
                        {
                            self.routing_new_priority = priority_value.to_string();
                        }
                    });
                });
            action_row_end(ui, |ui| {
                if ui
                    .button(tr(lang, "添加", "Add"))
                    .primary()
                    .icon(IconName::Plus)
                    .clicked()
                {
                    match validate_routing_draft(
                        &self.routing_new_match_type,
                        &self.routing_new_value,
                        &self.routing_new_outbound,
                    ) {
                        Ok(()) => {
                            let rule = RoutingRule {
                                disabled: false,
                                priority: self.routing_new_priority.trim().parse().unwrap_or(0),
                                match_type: self.routing_new_match_type.clone(),
                                value: self.routing_new_value.trim().to_string(),
                                outbound: self.routing_new_outbound.clone(),
                            };
                            if let Some(index) = editing {
                                if let Some(slot) = self.routing_draft_rules.get_mut(index) {
                                    slot.priority = rule.priority;
                                    slot.match_type = rule.match_type;
                                    slot.value = rule.value;
                                    slot.outbound = rule.outbound;
                                }
                                self.routing_edit_index = None;
                                self.ok_toast("规则已更新到草稿", "Rule updated in draft");
                            } else {
                                self.routing_draft_rules.push(rule);
                                self.ok_toast("规则已加入草稿", "Rule added to draft");
                            }
                            self.routing_new_value.clear();
                            self.routing_new_priority = "0".into();
                            self.routing_validate_msg = None;
                        }
                        Err(error) => self.toast_error(error),
                    }
                }
                if ui
                    .button(tr(lang, "校验", "Validate"))
                    .icon(IconName::Check)
                    .clicked()
                {
                    match validate_routing_draft(
                        &self.routing_new_match_type,
                        &self.routing_new_value,
                        &self.routing_new_outbound,
                    ) {
                        Ok(()) => {
                            let rule = RoutingRule {
                                disabled: false,
                                priority: self.routing_new_priority.trim().parse().unwrap_or(0),
                                match_type: self.routing_new_match_type.clone(),
                                value: self.routing_new_value.trim().to_string(),
                                outbound: self.routing_new_outbound.clone(),
                            };
                            let existing: Vec<RoutingRule> = self
                                .routing_draft_rules
                                .iter()
                                .enumerate()
                                .filter(|(index, _)| Some(*index) != editing)
                                .map(|(_, rule)| rule.clone())
                                .collect();
                            self.start_op(OpTag::RoutingValidate { rule, existing });
                        }
                        Err(error) => self.toast_error(error),
                    }
                }
                if editing.is_some()
                    && ui
                        .button(tr(lang, "取消编辑", "Cancel edit"))
                        .ghost()
                        .clicked()
                {
                    self.routing_edit_index = None;
                }
            });
            if let Some(message) = self.routing_validate_msg.clone() {
                notice_with_detail(
                    ui,
                    lang,
                    Tone::Neutral,
                    Some(tr(lang, "校验结果", "Validation result")),
                    &crate::design::excerpt(&message, crate::design::SUMMARY_MAX_CHARS),
                    &message,
                );
            }
        });

        // Import / export row.
        group_surface(ui, |ui| {
            ui.heading(tr(lang, "导入与导出", "Import & export"));
            ui.row()
                .w_fill()
                .gap(10)
                .items_end()
                .flex_wrap()
                .children(|ui| {
                    ui.column().gap(4).w(360.0).children(|ui| {
                        field_label(ui, tr(lang, "导入路径", "Import path"));
                        ui.text_input(&mut self.routing_import_path)
                            .placeholder(tr(lang, "JSON 备份路径", "JSON backup path"))
                            .mono()
                            .w_fill();
                    });
                    if ui
                        .button(tr(lang, "导入", "Import"))
                        .icon(IconName::Upload)
                        .clicked()
                    {
                        match linkpilot_ipc::validate_path(self.routing_import_path.trim()) {
                            Ok(()) => {
                                if self.routing_draft_is_dirty() {
                                    ui.open_dialog("confirm-routing-import");
                                } else {
                                    let path = self.routing_import_path.trim().to_string();
                                    self.start_op(OpTag::RoutingImport { path });
                                }
                            }
                            Err(error) => self.toast_error(error),
                        }
                    }
                    ui.column().gap(4).w(360.0).children(|ui| {
                        field_label(ui, tr(lang, "导出路径", "Export path"));
                        ui.text_input(&mut self.routing_export_path)
                            .placeholder(tr(
                                lang,
                                "留空则由后端选择",
                                "Leave empty for backend default",
                            ))
                            .mono()
                            .w_fill();
                    });
                    if ui
                        .button(tr(lang, "导出", "Export"))
                        .icon(IconName::Download)
                        .clicked()
                    {
                        let trimmed = self.routing_export_path.trim().to_string();
                        if !trimmed.is_empty() {
                            if let Err(error) = linkpilot_ipc::validate_path(&trimmed) {
                                self.toast_error(error);
                            } else {
                                self.start_op(OpTag::RoutingExport {
                                    rules: self.routing_draft_rules.clone(),
                                    order: self.routing_draft_order.clone(),
                                    path: trimmed,
                                });
                            }
                        } else {
                            self.start_op(OpTag::RoutingExport {
                                rules: self.routing_draft_rules.clone(),
                                order: self.routing_draft_order.clone(),
                                path: String::new(),
                            });
                        }
                    }
                });
            if ui
                .alert_dialog(
                    "confirm-routing-import",
                    tr(lang, "导入会覆盖未保存的路由草稿？", "Import will replace the unsaved routing draft?"),
                )
                .description(tr(
                    lang,
                    "当前草稿尚未保存，导入后的规则会替换内存中的草稿。",
                    "Your current draft has unsaved edits; imported rules replace the in-memory draft.",
                ))
                .confirm(tr(lang, "继续导入", "Import anyway"))
                .cancel(tr(lang, "取消", "Cancel"))
                .danger()
                .confirmed()
            {
                let path = self.routing_import_path.trim().to_string();
                self.start_op(OpTag::RoutingImport { path });
            }
        });

        // Process picker row.
        ui.row()
            .w_fill()
            .gap(10)
            .items_center()
            .flex_wrap()
            .children(|ui| {
                if ui
                    .button(tr(lang, "列出运行进程", "List running processes"))
                    .icon(IconName::List)
                    .clicked()
                {
                    self.start_op(OpTag::RoutingListProcesses);
                }
                ui.text(format!(
                    "{} {}",
                    self.routing_processes.len(),
                    tr(lang, "个进程可用", "processes available")
                ))
                .text_sm()
                .muted();
                if let Some(first) = self.routing_processes.first() {
                    if ui.button(format!("+ {first}")).ghost().clicked() {
                        self.routing_new_match_type = "process".into();
                        self.routing_new_value = first.clone();
                    }
                }
            });

        // Rules table.
        ui.text_input(&mut self.routing_filter)
            .placeholder(tr(lang, "过滤匹配值或出站", "Filter value or outbound"))
            .icon(IconName::Search)
            .clearable()
            .w_fill();
        let filter = self.routing_filter.trim().to_string();
        let indexed: Vec<(usize, RoutingRule)> = self
            .routing_draft_rules
            .iter()
            .enumerate()
            .filter(|(_, rule)| {
                filter.is_empty()
                    || contains_ignore_case(&rule.value, &filter)
                    || contains_ignore_case(&rule.outbound, &filter)
                    || contains_ignore_case(&rule.match_type, &filter)
            })
            .map(|(index, rule)| (index, rule.clone()))
            .collect();
        if indexed.is_empty() {
            empty_state(
                ui,
                IconName::Globe,
                tr(lang, "没有路由规则", "No routing rules"),
                tr(
                    lang,
                    "使用上方表单添加第一条规则，或调整过滤条件。",
                    "Add the first rule using the form above or adjust the filter.",
                ),
            );
            return;
        }
        let pages = indexed.len().div_ceil(PAGE_SIZE_RULES);
        if self.routing_page >= pages {
            self.routing_page = pages.saturating_sub(1);
        }
        let start = self.routing_page * PAGE_SIZE_RULES;
        let rows: Vec<(usize, RoutingRule)> = indexed
            .into_iter()
            .skip(start)
            .take(PAGE_SIZE_RULES)
            .collect();
        let columns = [
            TableColumn::new(tr(lang, "匹配类型", "Match type")).w(90),
            TableColumn::new(tr(lang, "匹配值", "Value")).w_fill(),
            TableColumn::new(tr(lang, "出站", "Outbound")).w(100),
            TableColumn::new(tr(lang, "优先级", "Priority")).w(56),
            TableColumn::new(tr(lang, "启用", "Enabled")).w(48),
            TableColumn::new(tr(lang, "操作", "Actions")).w(236),
        ];
        enum RuleAction {
            Edit(usize),
            Delete(usize),
            Duplicate(usize),
            MoveUp(usize),
            MoveDown(usize),
            Toggle(usize),
        }
        let mut action: Option<RuleAction> = None;
        group_surface(ui, |ui| {
            ui.table(&columns, rows.len())
                .row_height(44.0)
                .h(430)
                .show(|row, index| {
                    let (real_index, rule) = &rows[index];
                    let real_index = *real_index;
                    row.text(rule.match_type.clone());
                    row.text(rule.value.clone()).selectable();
                    row.text(rule.outbound.clone());
                    row.text(rule.priority.to_string());
                    row.cell(|ui| {
                        status_text(
                            ui,
                            if rule.disabled {
                                Tone::Neutral
                            } else {
                                Tone::Success
                            },
                            if rule.disabled {
                                tr(lang, "停用", "off")
                            } else {
                                tr(lang, "启用", "on")
                            },
                        );
                    });
                    row.cell(|ui| {
                        ui.row().gap(4).children(|ui| {
                            if icon_button(ui, IconName::Edit, tr(lang, "编辑", "Edit")) {
                                action = Some(RuleAction::Edit(real_index));
                            }
                            if icon_button(ui, IconName::Copy, tr(lang, "复制", "Duplicate")) {
                                action = Some(RuleAction::Duplicate(real_index));
                            }
                            if icon_button(ui, IconName::ArrowUp, tr(lang, "上移", "Move up")) {
                                action = Some(RuleAction::MoveUp(real_index));
                            }
                            if icon_button(ui, IconName::ArrowDown, tr(lang, "下移", "Move down"))
                            {
                                action = Some(RuleAction::MoveDown(real_index));
                            }
                            if icon_button(
                                ui,
                                IconName::Power,
                                tr(lang, "切换启用", "Toggle enabled"),
                            ) {
                                action = Some(RuleAction::Toggle(real_index));
                            }
                            if icon_button(ui, IconName::Trash, tr(lang, "删除", "Delete")) {
                                action = Some(RuleAction::Delete(real_index));
                            }
                        });
                    });
                });
            if pages > 1 {
                ui.row().w_fill().justify_end().children(|ui| {
                    ui.pagination(&mut self.routing_page, pages)
                        .siblings(2)
                        .simple();
                });
            }
        });
        if let Some(action) = action {
            match action {
                RuleAction::Edit(index) => {
                    if let Some(rule) = self.routing_draft_rules.get(index).cloned() {
                        self.routing_edit_index = Some(index);
                        self.routing_new_match_type = rule.match_type;
                        self.routing_new_value = rule.value;
                        self.routing_new_outbound = rule.outbound;
                        self.routing_new_priority = rule.priority.to_string();
                    }
                }
                RuleAction::Delete(index) => {
                    if index < self.routing_draft_rules.len() {
                        self.routing_draft_rules.remove(index);
                        self.routing_edit_index = None;
                    }
                }
                RuleAction::Duplicate(index) => {
                    if let Some(rule) = self.routing_draft_rules.get(index).cloned() {
                        self.routing_draft_rules.insert(index + 1, rule);
                    }
                }
                RuleAction::MoveUp(index) => {
                    if index > 0 && index < self.routing_draft_rules.len() {
                        self.routing_draft_rules.swap(index, index - 1);
                        self.routing_edit_index = None;
                    }
                }
                RuleAction::MoveDown(index) => {
                    if index + 1 < self.routing_draft_rules.len() {
                        self.routing_draft_rules.swap(index, index + 1);
                        self.routing_edit_index = None;
                    }
                }
                RuleAction::Toggle(index) => {
                    if let Some(rule) = self.routing_draft_rules.get_mut(index) {
                        rule.disabled = !rule.disabled;
                    }
                }
            }
        }
    }

    fn page_rulesets(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let page = self.page;
        page_header_with(
            ui,
            lang,
            page,
            tr(
                lang,
                "管理规则集订阅、来源绑定与条目",
                "Manage rule-set subscriptions, sources and entries",
            ),
            |ui| {
                if ui
                    .button(tr(lang, "刷新", "Refresh"))
                    .ghost()
                    .icon(IconName::Refresh)
                    .clicked()
                {
                    self.start_load(LoadKind::RuleSets);
                }
                if ui
                    .button(tr(lang, "保存全部", "Save all"))
                    .primary()
                    .icon(IconName::Save)
                    .clicked()
                {
                    let sets: Vec<Value> = self.rulesets.iter().map(ruleset_to_value).collect();
                    self.start_op(OpTag::RuleSetsSave { sets });
                }
            },
        );
        if let Some(error) = self.rulesets_err.clone() {
            alert_error(ui, lang, "规则集读取失败", "Rule sets failed", &error);
        }
        ui.row()
            .w_fill()
            .gap(12)
            .items_center()
            .flex_wrap()
            .children(|ui| {
                meta_pair(
                    ui,
                    tr(lang, "规则集", "Rule sets"),
                    &format!("{} / 16", self.rulesets.len()),
                );
            });

        // Add rule-set form.
        let mut priority_value: i32 = self.ruleset_new_priority.trim().parse().unwrap_or(0);
        group_surface(ui, |ui| {
            ui.heading(tr(lang, "添加规则集", "Add rule set"));
            ui.row()
                .w_fill()
                .gap(10)
                .items_end()
                .flex_wrap()
                .children(|ui| {
                    ui.column().gap(4).w(200.0).children(|ui| {
                        field_label(ui, tr(lang, "名称", "Name"));
                        ui.text_input(&mut self.ruleset_new_name)
                            .placeholder(tr(lang, "例如：广告域名", "e.g. Ad domains"))
                            .clearable()
                            .w_fill();
                    });
                    ui.column().gap(4).w(360.0).children(|ui| {
                        field_label(ui, tr(lang, "来源 URL（HTTPS）", "Source URL (HTTPS)"));
                        ui.text_input(&mut self.ruleset_new_url)
                            .placeholder("https://example.com/list.json")
                            .mono()
                            .clearable()
                            .w_fill();
                    });
                    ui.column().gap(4).w(150.0).children(|ui| {
                        field_label(ui, tr(lang, "出站", "Outbound"));
                        ui.text_input(&mut self.ruleset_new_outbound)
                            .placeholder("direct")
                            .clearable()
                            .w_fill();
                    });
                    ui.column().gap(4).children(|ui| {
                        field_label(ui, tr(lang, "优先级", "Priority"));
                        if ui
                            .number_input(&mut priority_value, 0..=999)
                            .w(110)
                            .changed()
                        {
                            self.ruleset_new_priority = priority_value.to_string();
                        }
                    });
                    let mut disabled = self.ruleset_new_disabled;
                    if ui
                        .checkbox(&mut disabled, tr(lang, "停用", "Disabled"))
                        .changed()
                    {
                        self.ruleset_new_disabled = disabled;
                    }
                    if ui
                        .button(tr(lang, "添加", "Add"))
                        .primary()
                        .icon(IconName::Plus)
                        .clicked()
                    {
                        match validate_ruleset_draft(
                            &self.ruleset_new_name,
                            &self.ruleset_new_url,
                            &self.ruleset_new_outbound,
                            priority_value,
                        ) {
                            Ok(()) => {
                                let millis = std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .map(|d| d.as_millis())
                                    .unwrap_or(0);
                                let set = RuleSet {
                                    id: format!("rs-{millis:x}"),
                                    name: self.ruleset_new_name.trim().to_string(),
                                    url: self.ruleset_new_url.trim().to_string(),
                                    outbound: self.ruleset_new_outbound.trim().to_string(),
                                    priority: priority_value,
                                    disabled: self.ruleset_new_disabled,
                                    ..RuleSet::default()
                                };
                                self.rulesets.push(set);
                                let sets: Vec<Value> =
                                    self.rulesets.iter().map(ruleset_to_value).collect();
                                self.ruleset_new_name.clear();
                                self.ruleset_new_url.clear();
                                self.ruleset_new_priority = "0".into();
                                self.ruleset_new_disabled = false;
                                self.start_op(OpTag::RuleSetsSave { sets });
                            }
                            Err(error) => self.toast_error(error),
                        }
                    }
                });
            ui.text(tr(
                lang,
                "最多 16 个；HTTPS 来源，出站需为有效 outbound id。",
                "Up to 16; HTTPS sources, with a declared outbound id.",
            ))
            .text_sm()
            .muted();
        });

        if !self.rulesets_loaded {
            loading_row(ui, lang);
            return;
        }
        if self.rulesets.is_empty() {
            empty_state(
                ui,
                IconName::List,
                tr(lang, "还没有规则集", "No rule sets yet"),
                tr(
                    lang,
                    "使用上方表单添加规则集订阅，或检查过滤条件。",
                    "Add a rule-set subscription with the form above.",
                ),
            );
            return;
        }

        enum RuleSetAction {
            Save,
            Update(String),
            Remove(String),
            ShowEntries(String),
        }
        let mut action: Option<RuleSetAction> = None;
        let count = self.rulesets.len();
        group_surface(ui, |ui| {
            for index in 0..count {
                if index > 0 {
                    ui.separator();
                }
                let id = self.rulesets[index].id.clone();
                let mut name = self.rulesets[index].name.clone();
                let mut url = self.rulesets[index].url.clone();
                let mut outbound = self.rulesets[index].outbound.clone();
                let mut priority = self.rulesets[index].priority;
                let mut disabled = self.rulesets[index].disabled;
                let updated_at = self.rulesets[index].updated_at;
                let entry_count = self.rulesets[index].entry_count;
                let ignored_count = self.rulesets[index].ignored_count;
                let last_error = self.rulesets[index].last_error.clone();
                let format = self.rulesets[index].format.clone();
                let etag = self.rulesets[index].etag.clone();
                let last_modified = self.rulesets[index].last_modified.clone();
                let digest = self.rulesets[index].content_sha256.clone();
                ui.row()
                    .w_fill()
                    .items_center()
                    .gap(8)
                    .flex_wrap()
                    .children(|ui| {
                        ui.text(format!("#{id}")).text_sm().mono().muted();
                        status_text(
                            ui,
                            if disabled {
                                Tone::Neutral
                            } else {
                                Tone::Success
                            },
                            if disabled {
                                tr(lang, "已停用", "disabled")
                            } else {
                                tr(lang, "启用中", "enabled")
                            },
                        );
                        if !format.is_empty() {
                            ui.text(format.clone()).text_sm().mono().muted();
                        }
                        meta_pair(ui, tr(lang, "条目", "entries"), &entry_count.to_string());
                        if ignored_count > 0 {
                            let t = ui.theme();
                            ui.text(format!("{}: {ignored_count}", tr(lang, "忽略", "ignored")))
                                .text_sm()
                                .text_color(t.warning);
                        }
                        ui.spacer();
                        if ui
                            .button(tr(lang, "查看条目", "Entries"))
                            .icon(IconName::List)
                            .clicked()
                        {
                            action = Some(RuleSetAction::ShowEntries(id.clone()));
                        }
                        if ui
                            .button(tr(lang, "更新订阅", "Update"))
                            .icon(IconName::Refresh)
                            .clicked()
                        {
                            action = Some(RuleSetAction::Update(id.clone()));
                        }
                        if ui.with_theme(danger_button_theme(&ui.theme()), |ui| {
                            ui.button(tr(lang, "删除", "Delete"))
                                .danger()
                                .icon(IconName::Trash)
                                .clicked()
                        }) {
                            ui.open_dialog(("confirm-ruleset-remove", id.clone()));
                        }
                        if ui
                            .button(tr(lang, "保存", "Save"))
                            .primary()
                            .icon(IconName::Save)
                            .clicked()
                        {
                            action = Some(RuleSetAction::Save);
                        }
                    });
                if !last_error.is_empty() {
                    notice_with_detail(
                        ui,
                        lang,
                        Tone::Warning,
                        Some(tr(lang, "最近一次更新失败", "Last update failed")),
                        tr(lang, "展开详情查看原因。", "Open Details for the cause."),
                        &last_error,
                    );
                }
                ui.row()
                    .w_fill()
                    .gap(10)
                    .items_end()
                    .flex_wrap()
                    .children(|ui| {
                        ui.column().gap(4).w(220.0).children(|ui| {
                            field_label(ui, tr(lang, "名称", "Name"));
                            ui.text_input(&mut name).w_fill();
                        });
                        ui.column().gap(4).w(400.0).children(|ui| {
                            field_label(ui, tr(lang, "来源 URL", "Source URL"));
                            ui.text_input(&mut url).mono().w_fill();
                        });
                        ui.column().gap(4).w(150.0).children(|ui| {
                            field_label(ui, tr(lang, "出站", "Outbound"));
                            ui.text_input(&mut outbound).w_fill();
                        });
                        ui.column().gap(4).children(|ui| {
                            field_label(ui, tr(lang, "优先级", "Priority"));
                            ui.number_input(&mut priority, 0..=999).w(110);
                        });
                        ui.checkbox(&mut disabled, tr(lang, "停用", "Disabled"));
                    });
                if updated_at > 0
                    || !etag.is_empty()
                    || !last_modified.is_empty()
                    || !digest.is_empty()
                {
                    ui.collapsible(tr(lang, "技术元数据", "Technical metadata"))
                        .children(|ui| {
                            if updated_at > 0 {
                                ui.text(format!(
                                    "{}: {}",
                                    tr(lang, "更新时间", "Updated"),
                                    format_timestamp(updated_at)
                                ))
                                .text_sm()
                                .muted();
                            }
                            if !etag.is_empty() {
                                ui.text(format!("ETag: {}", truncate_chars(&etag, 24)))
                                    .text_sm()
                                    .mono()
                                    .muted();
                            }
                            if !last_modified.is_empty() {
                                ui.text(format!(
                                    "Last-Modified: {}",
                                    truncate_chars(&last_modified, 40)
                                ))
                                .text_sm()
                                .mono()
                                .muted();
                            }
                            if !digest.is_empty() {
                                ui.text(format!("sha256: {}", truncate_chars(&digest, 20)))
                                    .text_sm()
                                    .mono()
                                    .muted();
                            }
                        });
                }
                if ui
                    .alert_dialog(
                        ("confirm-ruleset-remove", id.clone()),
                        tr(lang, "删除这个规则集？", "Delete this rule set?"),
                    )
                    .description(tr(
                        lang,
                        "规则集会从设置中移除，相关订阅缓存也会失效。",
                        "The rule set is removed from settings and its cached subscription becomes stale.",
                    ))
                    .confirm(tr(lang, "删除", "Delete"))
                    .cancel(tr(lang, "取消", "Cancel"))
                    .danger()
                    .confirmed()
                {
                    action = Some(RuleSetAction::Remove(id.clone()));
                }
                if let Some(set) = self.rulesets.get_mut(index) {
                    set.name = name;
                    set.url = url;
                    set.outbound = outbound;
                    set.priority = priority;
                    set.disabled = disabled;
                }
            }
        });
        match action {
            Some(RuleSetAction::Save) => {
                let sets: Vec<Value> = self.rulesets.iter().map(ruleset_to_value).collect();
                self.start_op(OpTag::RuleSetsSave { sets });
            }
            Some(RuleSetAction::Update(id)) => {
                self.rule_entries = None;
                self.start_op(OpTag::RuleSetsUpdate { id });
            }
            Some(RuleSetAction::Remove(id)) => {
                self.rulesets.retain(|set| set.id != id);
                if self.rule_entries_id == id {
                    self.rule_entries = None;
                    self.rule_entries_id.clear();
                }
                let sets: Vec<Value> = self.rulesets.iter().map(ruleset_to_value).collect();
                self.start_op(OpTag::RuleSetsSave { sets });
            }
            Some(RuleSetAction::ShowEntries(id)) => {
                self.rule_entries = None;
                self.rule_entries_query.clear();
                self.rule_entries_offset = 0;
                self.start_op(OpTag::RuleSetsEntries {
                    id,
                    query: String::new(),
                    offset: 0,
                    limit: PAGE_SIZE_ENTRIES,
                });
            }
            None => {}
        }

        // Entries browser for the selected rule set.
        if !self.rule_entries_id.is_empty() {
            let active_id = self.rule_entries_id.clone();
            group_surface(ui, |ui| {
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    ui.heading(format!(
                        "{}: {active_id}",
                        tr(lang, "规则集条目", "Rule set entries")
                    ));
                    ui.spacer();
                    if ui.button(tr(lang, "关闭", "Close")).ghost().clicked() {
                        self.rule_entries = None;
                        self.rule_entries_id.clear();
                    }
                });
                let submitted = ui
                    .text_input(&mut self.rule_entries_query)
                    .placeholder(tr(
                        lang,
                        "过滤条目（回车应用）",
                        "Filter entries (Enter to apply)",
                    ))
                    .icon(IconName::Search)
                    .clearable()
                    .w_fill()
                    .submitted();
                if submitted {
                    self.rule_entries_offset = 0;
                    self.start_op(OpTag::RuleSetsEntries {
                        id: active_id.clone(),
                        query: self.rule_entries_query.clone(),
                        offset: 0,
                        limit: PAGE_SIZE_ENTRIES,
                    });
                }
                if let Some(error) = self.rule_entries_err.clone() {
                    alert_error(ui, lang, "条目读取失败", "Entries failed", &error);
                }
                let Some(entries) = self.rule_entries.clone() else {
                    loading_row(ui, lang);
                    return;
                };
                ui.row().gap(14).items_center().flex_wrap().children(|ui| {
                    meta_pair(
                        ui,
                        tr(lang, "已显示", "shown"),
                        &format!("{} / {}", entries.entries.len(), entries.total),
                    );
                    if entries.downloaded {
                        status_text(ui, Tone::Neutral, tr(lang, "来自缓存", "from cache"));
                    } else {
                        status_text(ui, Tone::Accent, tr(lang, "实时抓取", "fetched live"));
                    }
                });
                if entries.entries.is_empty() {
                    empty_state(
                        ui,
                        IconName::List,
                        tr(lang, "没有匹配条目", "No matching entries"),
                        tr(
                            lang,
                            "调整过滤条件，或刷新规则集后重试。",
                            "Adjust the filter or refresh the rule set and try again.",
                        ),
                    );
                } else {
                    let columns = [
                        TableColumn::new(tr(lang, "类型", "Kind")).w(120),
                        TableColumn::new(tr(lang, "值", "Value")).w_fill(),
                    ];
                    let rows = entries.entries.clone();
                    ui.table(&columns, rows.len())
                        .row_height(40.0)
                        .h(320)
                        .show(|row, index| {
                            let entry = &rows[index];
                            row.text(entry.kind.clone());
                            row.text(entry.value.clone()).selectable();
                        });
                }
                let total = entries.total.max(0) as usize;
                let pages = total.div_ceil(PAGE_SIZE_ENTRIES);
                let current = self.rule_entries_offset / PAGE_SIZE_ENTRIES;
                let mut next_page = current;
                if pages > 1
                    && ui
                        .pagination(&mut next_page, pages)
                        .siblings(2)
                        .simple()
                        .changed()
                {
                    let offset = next_page * PAGE_SIZE_ENTRIES;
                    self.start_op(OpTag::RuleSetsEntries {
                        id: active_id,
                        query: self.rule_entries_query.clone(),
                        offset,
                        limit: PAGE_SIZE_ENTRIES,
                    });
                }
            });
        }
    }
}

/// Local validation mirroring the backend rule-set validator.
pub(crate) fn validate_ruleset_draft(
    name: &str,
    url: &str,
    outbound: &str,
    priority: i32,
) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 64 {
        return Err("rule set name must be 1..=64 characters".into());
    }
    let url = url.trim();
    if url.is_empty()
        || !url.starts_with("https://")
        || url.contains(' ')
        || url.contains('@')
        || url.contains('#')
    {
        return Err("rule set source must be an HTTPS URL without credentials or fragment".into());
    }
    let outbound = outbound.trim();
    if outbound.is_empty() || outbound.chars().any(char::is_whitespace) {
        return Err("outbound is required and must not contain whitespace".into());
    }
    if !(0..=999).contains(&priority) {
        return Err("priority must be between 0 and 999".into());
    }
    Ok(())
}
