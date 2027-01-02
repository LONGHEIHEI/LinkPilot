//! Read-only network self-check panel and conservative repair flow.
//!
//! The panel renders the backend diagnosis as grouped checks, keeps details
//! behind per-check collapsibles, and only offers repair when the diagnosis
//! reports a safe, allowlisted action. Repair always goes through a
//! confirmation dialog that restates the planned actions and safety scope.

use cpui::{IconName, Tone, Ui};
use linkpilot_ipc::{NetworkCheck, NetworkDiagnosis, NetworkRepairResult};

use crate::design::{
    alert_error_action, button_group, danger_button_theme, dialog_theme, disabled_button_theme,
    field_label, group_surface, loading_row, notice, status_text, status_text_tip, tag_selectable,
};
use crate::pages::alert_error;
use crate::util::*;
use crate::{LoadKind, OpTag, UiApp};

const REPAIR_DIALOG_KEY: &str = "confirm-network-repair";

pub(super) fn network_status_tone(status: &str) -> Tone {
    match status {
        "ok" | "completed" => Tone::Success,
        "warn" | "planned" => Tone::Warning,
        "error" | "failed" => Tone::Danger,
        _ => Tone::Neutral,
    }
}

pub(super) fn network_status_label(lang: Lang, status: &str) -> String {
    match status {
        "ok" => tr(lang, "正常", "OK").to_string(),
        "warn" => tr(lang, "警告", "Warning").to_string(),
        "error" => tr(lang, "错误", "Error").to_string(),
        "skipped" => tr(lang, "已跳过", "Skipped").to_string(),
        "planned" => tr(lang, "计划执行", "Planned").to_string(),
        "completed" => tr(lang, "已完成", "Completed").to_string(),
        "failed" => tr(lang, "失败", "Failed").to_string(),
        "" => tr(lang, "未知", "Unknown").to_string(),
        other => other.to_string(),
    }
}

pub(super) fn network_category_label(lang: Lang, category: &str) -> String {
    match category {
        "runtime" => tr(lang, "运行时", "Runtime").to_string(),
        "tun" => "TUN".to_string(),
        "proxy" => tr(lang, "系统代理", "System proxy").to_string(),
        "dns" => "DNS".to_string(),
        "connectivity" => tr(lang, "连通性", "Connectivity").to_string(),
        "" => tr(lang, "其他", "Other").to_string(),
        other => other.to_string(),
    }
}

pub(super) fn network_repair_action_label(lang: Lang, action: &str) -> &'static str {
    match action {
        "tun.cleanup_stale" => tr(
            lang,
            "清理残留 LinkPilot TUN 状态",
            "Clean stale LinkPilot TUN state",
        ),
        "system_proxy.restore" => tr(
            lang,
            "恢复残留的 LinkPilot 系统代理",
            "Restore stale LinkPilot system proxy",
        ),
        _ => tr(lang, "未知修复动作", "Unknown repair action"),
    }
}

pub(super) fn localized_pair<'a>(lang: Lang, zh: &'a str, en: &'a str) -> &'a str {
    if lang == Lang::Zh {
        if zh.is_empty() {
            en
        } else {
            zh
        }
    } else if en.is_empty() {
        zh
    } else {
        en
    }
}

fn check_title<'a>(lang: Lang, check: &'a NetworkCheck) -> &'a str {
    localized_pair(lang, &check.title, &check.title_en)
}

fn check_summary<'a>(lang: Lang, check: &'a NetworkCheck) -> &'a str {
    localized_pair(lang, &check.summary, &check.summary_en)
}

fn check_details<'a>(lang: Lang, check: &'a NetworkCheck) -> &'a [String] {
    if lang == Lang::Zh {
        if check.details.is_empty() {
            &check.details_en
        } else {
            &check.details
        }
    } else if check.details_en.is_empty() {
        &check.details
    } else {
        &check.details_en
    }
}

impl UiApp {
    pub(crate) fn network_check_panel(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let state = self.diagnostics_ui.network_check.clone();
        let loading = self.inflight.contains(&LoadKind::NetworkCheck) || state.repairing;
        let animate = self.animations_enabled();
        let mut run_clicked = false;
        let mut retry_clicked = false;
        let mut open_repair = false;

        group_surface(ui, |ui| {
            ui.row()
                .w_fill()
                .items_center()
                .gap(8)
                .flex_wrap()
                .children(|ui| {
                    ui.heading(tr(lang, "网络自检", "Network self-check"));
                    if let Some(diagnosis) = state.diagnosis.as_ref() {
                        let tone = network_status_tone(&diagnosis.overall);
                        let label = network_status_label(lang, &diagnosis.overall);
                        status_text_tip(ui, tone, &label, &diagnosis.overall);
                        if !diagnosis.generated_at.is_empty() {
                            ui.text(format!(
                                "{}: {}",
                                tr(lang, "检查时间", "Checked"),
                                format_local_timestamp(&diagnosis.generated_at, lang)
                            ))
                            .text_sm()
                            .muted()
                            .tooltip(diagnosis.generated_at.clone())
                            .selectable();
                        }
                    }
                    ui.spacer();
                    let run_label = tr(lang, "运行自检", "Run self-check");
                    let clicked = if loading {
                        ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                            ui.button(run_label)
                                .primary()
                                .icon(IconName::ShieldCheck)
                                .loading(true)
                                .disabled(true)
                                .clicked()
                        })
                    } else {
                        ui.button(run_label)
                            .primary()
                            .icon(IconName::ShieldCheck)
                            .clicked()
                    };
                    if clicked {
                        run_clicked = true;
                    }
                });

            if let Some(error) = state.error.as_ref() {
                if alert_error_action(
                    ui,
                    lang,
                    "网络自检失败",
                    "Network self-check failed",
                    error,
                    tr(lang, "重试", "Retry"),
                    loading,
                ) {
                    retry_clicked = true;
                }
            }

            let Some(diagnosis) = state.diagnosis.as_ref() else {
                if state.error.is_none() {
                    loading_row(ui, lang, animate);
                }
                return;
            };

            ui.separator();
            render_diagnosis_checks(ui, lang, diagnosis);

            if diagnosis.repairable && !diagnosis.available_repairs.is_empty() {
                ui.separator();
                ui.row()
                    .w_fill()
                    .items_center()
                    .gap(8)
                    .flex_wrap()
                    .children(|ui| {
                        ui.text(tr(
                            lang,
                            "检测到可安全清理的 LinkPilot 残留状态",
                            "Safe-to-clean LinkPilot stale state detected",
                        ))
                        .text_sm()
                        .muted()
                        .selectable();
                        ui.spacer();
                        let clicked = if state.repairing {
                            ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                                ui.button(tr(lang, "修复残留状态", "Repair stale state"))
                                    .danger()
                                    .icon(IconName::Wrench)
                                    .loading(true)
                                    .disabled(true)
                                    .clicked()
                            })
                        } else {
                            ui.with_theme(danger_button_theme(&ui.theme()), |ui| {
                                ui.button(tr(lang, "修复残留状态", "Repair stale state"))
                                    .danger()
                                    .icon(IconName::Wrench)
                                    .clicked()
                            })
                        };
                        if clicked {
                            open_repair = true;
                        }
                    });
            }

            if let Some(error) = state.repair_error.as_ref() {
                alert_error(ui, lang, "网络修复失败", "Network repair failed", error);
            }
            if let Some(result) = state.repair_result.as_ref() {
                render_repair_result(ui, lang, result);
            }
        });

        if open_repair {
            self.diagnostics_ui.network_check.repair_confirm_open = true;
        }
        if run_clicked || retry_clicked {
            self.run_network_check();
        }
        self.network_repair_dialog(ui);
    }

    fn network_repair_dialog(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let state = self.diagnostics_ui.network_check.clone();
        let actions = state
            .diagnosis
            .as_ref()
            .filter(|diagnosis| diagnosis.repairable)
            .map(|diagnosis| diagnosis.available_repairs.clone())
            .unwrap_or_default();
        let open = state.repair_confirm_open && !state.repairing && !actions.is_empty();
        if !open {
            ui.close_dialog(REPAIR_DIALOG_KEY);
            if self.diagnostics_ui.network_check.repair_confirm_open {
                self.diagnostics_ui.network_check.repair_confirm_open = false;
            }
            return;
        }
        ui.open_dialog(REPAIR_DIALOG_KEY);
        let mut confirm = false;
        let mut close = false;
        ui.with_theme(dialog_theme(&ui.theme()), |ui| {
            ui.dialog(REPAIR_DIALOG_KEY)
                .title(tr(
                    lang,
                    "修复 LinkPilot 残留网络状态？",
                    "Repair stale LinkPilot network state?",
                ))
                .children(|ui| {
                    ui.column().gap(4).w_fill().children(|ui| {
                        field_label(ui, tr(lang, "计划修复动作", "Planned actions"));
                        for action in &actions {
                            ui.row().items_center().gap(6).children(|ui| {
                                let t = ui.theme();
                                ui.icon(IconName::Wrench)
                                    .size(13)
                                    .text_color(t.warning);
                                ui.text(network_repair_action_label(lang, action))
                                    .text_sm()
                                    .selectable();
                            });
                        }
                    });
                    ui.column().gap(4).w_fill().children(|ui| {
                        field_label(ui, tr(lang, "安全范围", "Safety scope"));
                        for line in [
                            tr(
                                lang,
                                "仅在网络引擎已停止且对应状态不再活跃时执行。",
                                "Runs only while the network engine is stopped and the matching state is inactive.",
                            ),
                            tr(
                                lang,
                                "只处理 LinkPilot 所有的 TUN 适配器、路由和系统代理端点，不会修改其他软件或系统 DNS 设置。",
                                "Touches only LinkPilot-owned TUN adapters, routes and system proxy endpoints; other software and system DNS settings stay unchanged.",
                            ),
                            tr(
                                lang,
                                "本地 DoH 与 Chrome 策略只检查、不修复；操作结果会写入本地审计日志。",
                                "Local DoH and Chrome policy are check-only; outcomes are written to the local audit log.",
                            ),
                        ] {
                            ui.text(line).text_sm().muted().selectable();
                        }
                    });
                    ui.row()
                        .w_fill()
                        .justify_end()
                        .gap(8)
                        .pt(6)
                        .children(|ui| {
                            button_group(ui, |ui| {
                                if ui
                                    .button(tr(lang, "取消", "Cancel"))
                                    .outline()
                                    .clicked()
                                {
                                    close = true;
                                }
                                if ui.with_theme(danger_button_theme(&ui.theme()), |ui| {
                                    ui.button(tr(lang, "确认修复", "Repair"))
                                        .danger()
                                        .icon(IconName::Wrench)
                                        .clicked()
                                }) {
                                    confirm = true;
                                }
                            });
                        });
                });
        });
        if ui.dialog_dismissed(REPAIR_DIALOG_KEY) {
            close = true;
        }
        if confirm {
            self.diagnostics_ui.network_check.repair_confirm_open = false;
            self.diagnostics_ui.network_check.repair_error = None;
            self.diagnostics_ui.network_check.repair_result = None;
            if self.connected() {
                self.diagnostics_ui.network_check.repairing = true;
                self.start_op(OpTag::NetworkRepair { actions });
            } else {
                self.diagnostics_ui.network_check.repair_error = Some(
                    tr(
                        lang,
                        "后端未连接，无法执行修复",
                        "Backend is not connected; repair was not started",
                    )
                    .to_string(),
                );
            }
        } else if close {
            self.diagnostics_ui.network_check.repair_confirm_open = false;
        }
    }
}

fn render_diagnosis_checks(ui: &mut Ui<'_>, lang: Lang, diagnosis: &NetworkDiagnosis) {
    if diagnosis.checks.is_empty() {
        ui.text(tr(lang, "没有可显示的自检项", "No self-check items to show"))
            .text_sm()
            .muted()
            .selectable();
        return;
    }
    let mut categories: Vec<&str> = Vec::new();
    for check in &diagnosis.checks {
        let category = check.category.as_str();
        if !categories.contains(&category) {
            categories.push(category);
        }
    }
    for (category_index, category) in categories.iter().enumerate() {
        if category_index > 0 {
            ui.separator();
        }
        let checks: Vec<&NetworkCheck> = diagnosis
            .checks
            .iter()
            .filter(|check| check.category == *category)
            .collect();
        ui.row().w_fill().items_center().gap(6).children(|ui| {
            ui.text(network_category_label(lang, category))
                .text_sm()
                .font_semibold()
                .selectable();
            ui.text(checks.len().to_string())
                .text_sm()
                .muted()
                .selectable();
        });
        for (index, check) in checks.iter().enumerate() {
            if index > 0 {
                ui.separator();
            }
            let tone = network_status_tone(&check.status);
            let status_label = network_status_label(lang, &check.status);
            ui.column().gap(4).w_fill().children(|ui| {
                ui.row()
                    .w_fill()
                    .items_center()
                    .gap(8)
                    .flex_wrap()
                    .children(|ui| {
                        status_text_tip(ui, tone, &status_label, &check.status);
                        ui.text(check_title(lang, check))
                            .font_semibold()
                            .selectable();
                        if check.repairable {
                            tag_selectable(ui, tr(lang, "可修复", "Repairable"), Tone::Warning);
                        }
                        ui.spacer();
                        if check.duration_ms > 0 {
                            ui.text(format!("{} ms", check.duration_ms))
                                .text_sm()
                                .muted()
                                .selectable();
                        }
                    });
                let summary = check_summary(lang, check);
                if !summary.is_empty() {
                    ui.text(summary.to_string())
                        .text_sm()
                        .muted()
                        .selectable();
                }
                let details = check_details(lang, check);
                if !details.is_empty() {
                    ui.collapsible(tr(lang, "检查详情", "Check details")).children(|ui| {
                        for line in details {
                            ui.text(line.clone()).text_sm().muted().selectable();
                        }
                    });
                }
            });
        }
    }
}

fn render_repair_result(ui: &mut Ui<'_>, lang: Lang, result: &NetworkRepairResult) {
    ui.separator();
    let title = if result.dry_run {
        tr(lang, "修复演练结果", "Repair dry-run result")
    } else if result.ok {
        tr(lang, "修复结果", "Repair result")
    } else {
        tr(lang, "修复未全部完成", "Repair incomplete")
    };
    let tone = if result.ok {
        Tone::Success
    } else {
        Tone::Warning
    };
    ui.row()
        .w_fill()
        .items_center()
        .gap(8)
        .flex_wrap()
        .children(|ui| {
            status_text(ui, tone, tr(lang, "修复结果", "Repair result"));
            ui.text(title.to_string())
                .font_semibold()
                .selectable();
            ui.text(format!(
                "{}: {}",
                tr(lang, "计划动作", "Planned actions"),
                result.planned_actions.len()
            ))
            .text_sm()
            .muted()
            .selectable();
            if result.audit_logged {
                ui.text(tr(lang, "已记录审计日志", "Audit logged"))
                    .text_sm()
                    .muted()
                    .selectable();
            }
        });
    let error_text = localized_pair(lang, &result.error, &result.error_en);
    if !error_text.is_empty() {
        notice(ui, tone, None, error_text);
    }
    for (index, action_result) in result.results.iter().enumerate() {
        if index > 0 {
            ui.separator();
        }
        let action_tone = network_status_tone(&action_result.status);
        let status_label = network_status_label(lang, &action_result.status);
        ui.column().gap(3).w_fill().children(|ui| {
            ui.row()
                .w_fill()
                .items_center()
                .gap(8)
                .flex_wrap()
                .children(|ui| {
                    status_text_tip(ui, action_tone, &status_label, &action_result.status);
                    ui.text(localized_pair(
                        lang,
                        &action_result.title,
                        &action_result.title_en,
                    ))
                    .font_semibold()
                    .selectable();
                    ui.text(action_result.id.clone())
                        .text_sm()
                        .mono()
                        .muted()
                        .selectable();
                    ui.spacer();
                    if action_result.duration_ms > 0 {
                        ui.text(format!("{} ms", action_result.duration_ms))
                            .text_sm()
                            .muted()
                            .selectable();
                    }
                });
            let message = localized_pair(lang, &action_result.message, &action_result.message_en);
            if !message.is_empty() {
                ui.text(message.to_string())
                    .text_sm()
                    .muted()
                    .selectable();
            }
            if !action_result.error.is_empty() {
                let t = ui.theme();
                ui.text(action_result.error.clone())
                    .text_sm()
                    .mono()
                    .text_color(t.danger)
                    .selectable();
            }
        });
    }
}
