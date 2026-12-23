//! Health page renderer and actions.

use super::*;
use crate::design::dialog_theme;

impl UiApp {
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
        page_header_with(ui, lang, page, |ui| {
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
        });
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
                        let tun_raw = if tun.ready { "ready" } else { "not ready" };
                        status_text_tip(ui, tone, &localize_runtime_state(lang, tun_raw), tun_raw);
                        if has_timestamp(&tun.checked_at) {
                            ui.text(format!(
                                "{}: {}",
                                tr(lang, "检查时间", "Checked"),
                                truncate_chars(&tun.checked_at, 24)
                            ))
                            .text_sm()
                            .muted()
                            .selectable();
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
                                ui.text(label.to_string()).text_sm().selectable();
                                ui.text(if ok {
                                    tr(lang, "是", "yes")
                                } else {
                                    tr(lang, "否", "no")
                                })
                                .text_sm()
                                .muted()
                                .selectable();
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
                                .muted()
                                .selectable();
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
                            row.text(issue.code.clone()).mono().selectable();
                            row.text(issue.title.clone()).selectable();
                            row.text(excerpt(&issue.detail, 120))
                                .tooltip(issue.detail.clone())
                                .selectable();
                        });
                }
            } else {
                loading_row(ui, lang, self.animations_enabled());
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
                        .text_color(t.foreground)
                        .selectable();
                    ui.text(tr(lang, "需要管理员权限", "Requires administrator rights"))
                        .text_sm()
                        .muted()
                        .selectable();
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
            if ui.with_theme(dialog_theme(&ui.theme()), |ui| {
                ui.alert_dialog(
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
            }) {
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
                        let repair_raw = if repair.repaired {
                            "repaired"
                        } else {
                            "not repaired"
                        };
                        status_text_tip(
                            ui,
                            if repair.repaired {
                                Tone::Success
                            } else {
                                Tone::Warning
                            },
                            &localize_runtime_state(lang, repair_raw),
                            repair_raw,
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
}
