//! MTU page renderer and actions.

use super::*;
use crate::design::dialog_theme;

impl UiApp {
    pub(crate) fn page_mtu(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let page = self.page;
        page_header_with(ui, lang, page, |ui| {
            if ui
                .button(tr(lang, "刷新网卡", "Refresh adapters"))
                .ghost()
                .icon(IconName::Refresh)
                .clicked()
            {
                self.start_load(LoadKind::Adapters);
            }
        });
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
        let adapter_options: Vec<(String, String)> =
            visible_adapters(&adapters, self.hide_virtual_adapters_enabled())
                .iter()
                .map(|adapter| {
                    (
                        adapter.id.clone(),
                        format!("{} ({})", adapter.name, adapter.address),
                    )
                })
                .collect();
        let mut adapter_options = adapter_options;
        // Keep a current hidden adapter selectable until the user switches away
        // so an existing MTU action does not silently retarget another NIC.
        if !adapter_options
            .iter()
            .any(|(id, _)| id == &self.mtu_adapter_id)
        {
            if let Some(adapter) = adapters
                .iter()
                .find(|adapter| adapter.id == self.mtu_adapter_id)
            {
                adapter_options.push((
                    adapter.id.clone(),
                    format!("{} ({})", adapter.name, adapter.address),
                ));
            }
        }
        if adapter_options.is_empty() {
            if let Some(error) = self.adapters_err.clone() {
                alert_error(ui, lang, "网卡列表读取失败", "Adapter list failed", &error);
            } else {
                empty_state(
                    ui,
                    IconName::Wifi,
                    tr(lang, "没有可用网卡", "No adapters found"),
                    tr(
                        lang,
                        "所有网卡已在设置中隐藏，请关闭“隐藏虚拟网卡”或刷新网卡。",
                        "All adapters are hidden in Settings. Turn off “Hide virtual adapters” or refresh adapters.",
                    ),
                );
            }
            return;
        }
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
            form_row(ui, |ui| {
                ui.column().gap(6).w(300.0).children(|ui| {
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
                ui.column().gap(6).w(180.0).children(|ui| {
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
                            .muted()
                            .selectable();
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
                if ui.with_theme(dialog_theme(&ui.theme()), |ui| {
                    ui.alert_dialog(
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
                }) {
                    self.mtu_apply_msg = None;
                    self.start_op(OpTag::MtuApply {
                        adapter_id: apply_id,
                    });
                }
                if ui.with_theme(dialog_theme(&ui.theme()), |ui| {
                    ui.alert_dialog(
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
                }) {
                    self.mtu_apply_msg = None;
                    self.start_op(OpTag::MtuRestore {
                        adapter_id: restore_id,
                    });
                }
            });
        }
    }
}
