//! Diagnostics page renderer and actions.

use crate::design::{tag_selectable, RECENT_EVENTS_PAGE_SIZE};

use super::*;

impl UiApp {
    pub(crate) fn diagnostics_view(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;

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
                    status_text_tip(ui, tone, &localize_runtime_state(lang, &state), &state);
                    if let Some(snapshot) = self.diagnostics.clone() {
                        if has_timestamp(&snapshot.started_at) {
                            ui.text(format!(
                                "{}: {}",
                                tr(lang, "开始时间", "Started"),
                                truncate_chars(&snapshot.started_at, 24)
                            ))
                            .text_sm()
                            .muted()
                            .selectable();
                        }
                        if !snapshot.target_ip.is_empty() {
                            ui.text(format!(
                                "{}: {}",
                                tr(lang, "目标", "Target"),
                                snapshot.target_ip
                            ))
                            .text_sm()
                            .mono()
                            .muted()
                            .selectable();
                        }
                    }
                });
            if let Some(error) = self.diagnostics_err.clone() {
                alert_error(ui, lang, "诊断读取失败", "Diagnostics failed", &error);
            }
            ui.separator();
            let adapters = self.adapters.clone();
            let hide_virtual = self.hide_virtual_adapters_enabled();
            let visible = visible_adapters(&adapters, hide_virtual);
            if adapters.is_empty() {
                ui.row()
                    .w_fill()
                    .gap(10)
                    .items_center()
                    .flex_wrap()
                    .children(|ui| {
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
                    if visible.is_empty() {
                        ui.text(tr(
                            lang,
                            "虚拟网卡已在设置中隐藏",
                            "Virtual adapters are hidden in Settings",
                        ))
                        .text_sm()
                        .muted();
                    }
                    for adapter in &visible {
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
            let selected_ids: Vec<String> = visible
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
                    .muted()
                    .selectable();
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
                    .muted()
                    .selectable();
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
                            let raw_status = if result.status.is_empty() {
                                "unknown"
                            } else {
                                &result.status
                            };
                            status_text_tip(
                                ui,
                                status_tone,
                                &localize_runtime_state(lang, raw_status),
                                raw_status,
                            );
                            ui.text(format!("#{}", result.adapter_id))
                                .text_sm()
                                .mono()
                                .muted()
                                .selectable();
                            if !result.address.is_empty() {
                                ui.text(result.address.clone())
                                    .text_sm()
                                    .mono()
                                    .muted()
                                    .selectable();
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
                                    .muted()
                                    .selectable();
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
                            let tcp_raw = if result.bound_tcp_ok { "ok" } else { "fail" };
                            status_text_tip(
                                ui,
                                if result.bound_tcp_ok {
                                    Tone::Success
                                } else {
                                    Tone::Warning
                                },
                                &format!(
                                    "{}: {}",
                                    tr(lang, "绑定 TCP 连通性", "Bound TCP"),
                                    localize_runtime_state(lang, tcp_raw)
                                ),
                                &format!(
                                    "{}: {}",
                                    tr(lang, "绑定 TCP 连通性", "Bound TCP"),
                                    tcp_raw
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
                                .muted()
                                .selectable();
                            }
                            if has_timestamp(&result.completed_at) {
                                ui.text(format!(
                                    "{}: {}",
                                    tr(lang, "完成时间", "Completed"),
                                    truncate_chars(&result.completed_at, 24)
                                ))
                                .text_sm()
                                .muted()
                                .selectable();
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
                                row.text(check.key.clone()).mono().selectable();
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
                                row.text(check.mode.clone()).selectable();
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
                        .ghost()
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
            form_row(ui, |ui| {
                ui.column().gap(6).w(440.0).children(|ui| {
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
                        .muted()
                        .tooltip(logs.path.clone())
                        .selectable();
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
                            row.text(truncate_chars(&session.id, 20))
                                .mono()
                                .selectable();
                            row.text(if session.mode.is_empty() {
                                "—".to_string()
                            } else {
                                session.mode.clone()
                            })
                            .selectable();
                            row.text(format_local_clock_time(&session.started_at, lang))
                                .tooltip(session.started_at.clone())
                                .selectable();
                            row.text(format_local_clock_time(&session.ended_at, lang))
                                .tooltip(session.ended_at.clone())
                                .selectable();
                            row.text(if session.adapters.is_empty() {
                                "—".to_string()
                            } else {
                                session.adapters.join(", ")
                            })
                            .selectable();
                            row.text(format_bytes(session.bytes)).selectable();
                            row.text(truncate_chars(&session.reason, 36)).selectable();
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
                                        .muted()
                                        .selectable();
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
                loading_row(ui, lang, self.animations_enabled());
            }
        });

        let mut events_page_request: Option<usize> = None;
        group_surface(ui, |ui| {
            ui.row().w_fill().items_center().gap(8).children(|ui| {
                ui.heading(tr(lang, "最近事件", "Recent events"));
                ui.text(format!("{} / {}", self.events.len(), MAX_RECENT_EVENTS))
                    .text_sm()
                    .tabular_nums(true)
                    .muted()
                    .selectable();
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
                    self.diagnostics_ui.events_page = 0;
                }
            });
            if self.events.is_empty() {
                ui.text(tr(
                    lang,
                    "尚未收到后端事件。",
                    "No backend events received yet.",
                ))
                .text_sm()
                .muted()
                .selectable();
            } else {
                let bounds = page_bounds(
                    self.events.len(),
                    self.diagnostics_ui.events_page,
                    RECENT_EVENTS_PAGE_SIZE,
                );
                for entry in self
                    .events
                    .iter()
                    .skip(bounds.start)
                    .take(RECENT_EVENTS_PAGE_SIZE)
                {
                    render_recent_event_row(ui, lang, entry);
                }
                let range_label = match lang {
                    Lang::Zh => format!(
                        "显示 {}–{} / {} 条",
                        bounds.start + 1,
                        bounds.end,
                        bounds.total
                    ),
                    Lang::En => {
                        format!("{}–{} of {}", bounds.start + 1, bounds.end, bounds.total)
                    }
                };
                let page_label = match lang {
                    Lang::Zh => format!("第 {} / {} 页", bounds.page + 1, bounds.pages.max(1)),
                    Lang::En => format!("Page {} of {}", bounds.page + 1, bounds.pages.max(1)),
                };
                let mut page_bound = bounds.page;
                ui.row()
                    .w_fill()
                    .items_center()
                    .gap(8)
                    .flex_wrap()
                    .pt(6)
                    .children(|ui| {
                        ui.text(range_label).text_sm().muted().selectable();
                        ui.text(page_label).text_sm().muted().selectable();
                        ui.spacer();
                        if bounds.pages > 1 {
                            ui.pagination(&mut page_bound, bounds.pages).siblings(2);
                        }
                    });
                if page_bound != bounds.page {
                    events_page_request = Some(page_bound);
                }
            }
        });
        if let Some(page) = events_page_request {
            self.diagnostics_ui.events_page = page;
        }
    }
}

fn event_level_tone(level: EventLevel) -> Tone {
    match level {
        EventLevel::Info => Tone::Neutral,
        EventLevel::Success => Tone::Success,
        EventLevel::Warning => Tone::Warning,
        EventLevel::Error => Tone::Danger,
    }
}

fn render_recent_event_row(ui: &mut Ui<'_>, lang: Lang, entry: &EventLogEntry) {
    let detail = event_entry_tooltip(lang, entry);
    let aria_label = event_entry_aria_label(lang, entry);
    ui.row().w_fill().gap(8).items_start().children(|ui| {
        ui.text(format!("#{}", entry.seq))
            .text_sm()
            .mono()
            .muted()
            .selectable();
        ui.column().gap(2).w_fill().children(|ui| {
            ui.row()
                .w_fill()
                .gap(8)
                .items_center()
                .flex_wrap()
                .children(|ui| {
                    tag_selectable(ui, entry.level.label(lang), event_level_tone(entry.level));
                    ui.text(event_source_label(lang, &entry.source))
                        .text_sm()
                        .font_semibold()
                        .selectable();
                    ui.text(entry.kind.clone())
                        .mono()
                        .text_sm()
                        .muted()
                        .selectable();
                    ui.text(event_display_time(&entry.emitted_at, lang))
                        .text_sm()
                        .muted()
                        .selectable();
                });
            if !entry.message.is_empty() {
                ui.text(truncate_chars(&entry.message, 180))
                    .text_sm()
                    .muted()
                    .tooltip(detail.clone())
                    .aria_label(aria_label)
                    .aria_description(detail)
                    .selectable();
            }
        });
    });
}
