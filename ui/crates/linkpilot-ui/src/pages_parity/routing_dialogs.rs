//! Routing dialogs for rule creation, batch paste, import preview and path selection.

use cpui::{IconName, Tone, Ui};
use linkpilot_ipc::{Outbound, RoutingTestMatchResult};

use crate::design::*;
use crate::models::*;
use crate::pages::*;
use crate::util::*;
use crate::UiApp;

use super::routing::routing_outbound_options;

impl UiApp {
    pub(super) fn routing_dialogs(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let delete_open = self.routing_ui.delete_open;
        if delete_open {
            ui.open_dialog("routing-delete");
        }
        let selected_count = self.routing_ui.selected.len();
        let delete_description = if lang == Lang::Zh {
            format!("将删除 {selected_count} 条规则。保存后不能从当前列表恢复。")
        } else {
            format!(
                "{selected_count} rules will be deleted and cannot be restored from this list after saving."
            )
        };
        if ui.with_theme(dialog_theme(&ui.theme()), |ui| {
            ui.alert_dialog(
                "routing-delete",
                tr(lang, "删除选中的规则？", "Delete selected rules?"),
            )
            .description(delete_description)
            .confirm(tr(lang, "确认删除", "Delete"))
            .cancel(tr(lang, "取消", "Cancel"))
            .danger()
            .confirmed()
        }) {
            self.routing_delete_selected();
        } else if delete_open && ui.dialog_dismissed("routing-delete") {
            self.routing_ui.delete_open = false;
        }

        let reload_open = self.routing_ui.reload_open;
        if reload_open {
            ui.open_dialog("routing-reload");
        }
        if ui.with_theme(dialog_theme(&ui.theme()), |ui| {
            ui.alert_dialog(
                "routing-reload",
                tr(lang, "重新载入分流规则？", "Reload routing rules?"),
            )
            .description(tr(
                lang,
                "重新载入会丢弃当前未保存的规则编辑，是否继续？",
                "Reloading discards unsaved rule edits. Continue?",
            ))
            .confirm(tr(lang, "重新载入", "Reload"))
            .cancel(tr(lang, "取消", "Cancel"))
            .danger()
            .confirmed()
        }) {
            self.routing_ui.reload_open = false;
            self.load_routing(false);
        } else if reload_open && ui.dialog_dismissed("routing-reload") {
            self.routing_ui.reload_open = false;
        }

        self.routing_process_dialog(ui);
        self.routing_batch_dialog(ui);
        self.routing_test_match_dialog(ui);
        self.routing_import_preview_dialog(ui);
        self.routing_path_dialog(ui, true);
        self.routing_path_dialog(ui, false);
    }

    pub(super) fn routing_test_match_dialog(&mut self, ui: &mut Ui<'_>) {
        const KEY: &str = "routing-test-match";
        let open = self.routing_test_ui.open;
        if !open {
            ui.close_dialog(KEY);
            return;
        }
        let lang = self.lang;
        let loading = self.routing_test_ui.loading;
        let result = self.routing_test_ui.result.clone();
        let error = self.routing_test_ui.error.clone();
        let outbounds = self.routing_ui.outbounds.clone();
        let mut domain = self.routing_test_ui.domain.clone();
        let mut ip = self.routing_test_ui.ip.clone();
        let mut process_name = self.routing_test_ui.process_name.clone();
        let mut port = self.routing_test_ui.port.clone();
        let mut run = false;
        let mut close = false;
        ui.open_dialog(KEY);
        ui.with_theme(dialog_theme(&ui.theme()), |ui| {
            ui.dialog(KEY)
            .title(tr(lang, "测试匹配", "Test Match"))
            .children(|ui| {
                ui.text(tr(
                    lang,
                    "使用已保存的分流规则、规则集和匹配顺序评估连接；引擎未运行时也可测试，未保存的编辑不会参与匹配。端口仅用于说明，当前规则不按端口匹配。",
                    "Evaluates a connection against saved routing rules, rule sets and match order; works while the engine is stopped, and unsaved edits are ignored. Port is informational only because rules do not match on port.",
                ))
                .text_sm()
                .muted()
                .w_fill()
                .selectable();
                ui.grid_cols(2).w_fill().gap(8).children(|ui| {
                    ui.column().gap(4).children(|ui| {
                        field_label(ui, tr(lang, "域名（可选）", "Domain (optional)"));
                        ui.text_input(&mut domain)
                            .placeholder("example.com")
                            .mono()
                            .clearable()
                            .aria_label(tr(lang, "测试域名", "Test domain"))
                            .w_fill();
                    });
                    ui.column().gap(4).children(|ui| {
                        field_label(ui, tr(lang, "IP（可选）", "IP (optional)"));
                        ui.text_input(&mut ip)
                            .placeholder("203.0.113.7")
                            .mono()
                            .clearable()
                            .aria_label(tr(lang, "测试 IP", "Test IP"))
                            .w_fill();
                    });
                    ui.column().gap(4).children(|ui| {
                        field_label(ui, tr(lang, "进程名（可选）", "Process name (optional)"));
                        ui.text_input(&mut process_name)
                            .placeholder("chrome.exe")
                            .mono()
                            .clearable()
                            .aria_label(tr(lang, "测试进程名", "Test process name"))
                            .w_fill();
                    });
                    ui.column().gap(4).children(|ui| {
                        field_label(ui, tr(lang, "端口（可选）", "Port (optional)"));
                        ui.text_input(&mut port)
                            .placeholder("443")
                            .mono()
                            .clearable()
                            .aria_label(tr(lang, "测试端口", "Test port"))
                            .w_fill();
                    });
                });
                ui.text(tr(
                    lang,
                    "至少填写域名、IP 或进程名之一。",
                    "Enter at least one of domain, IP or process name.",
                ))
                .text_sm()
                .muted()
                .selectable();
                if loading {
                    ui.row().items_center().gap(8).children(|ui| {
                        loading_spinner(ui, self.animations_enabled());
                        ui.text(tr(lang, "正在匹配...", "Matching..."))
                            .text_sm()
                            .muted()
                            .selectable();
                    });
                } else if let Some(result) = result.as_ref() {
                    routing_test_match_result_view(ui, lang, result, &outbounds);
                }
                if !error.is_empty() {
                    alert_error(
                        ui,
                        lang,
                        "测试匹配失败",
                        "Test match failed",
                        &error,
                    );
                }
                ui.row().w_fill().justify_end().gap(8).pt(6).children(|ui| {
                    if ui.button(tr(lang, "关闭", "Close")).outline().clicked() {
                        close = true;
                    }
                    if ui
                        .button(tr(lang, "测试", "Test"))
                        .primary()
                        .icon(IconName::Search)
                        .loading(loading)
                        .disabled(loading)
                        .clicked()
                    {
                        run = true;
                    }
                });
            });
        });
        if domain != self.routing_test_ui.domain {
            self.routing_test_ui.domain = domain;
        }
        if ip != self.routing_test_ui.ip {
            self.routing_test_ui.ip = ip;
        }
        if process_name != self.routing_test_ui.process_name {
            self.routing_test_ui.process_name = process_name;
        }
        if port != self.routing_test_ui.port {
            self.routing_test_ui.port = port;
        }
        if ui.dialog_dismissed(KEY) {
            self.routing_test_ui.open = false;
            return;
        }
        if close {
            self.routing_test_ui.open = false;
        } else if run {
            self.start_routing_test_match();
        }
    }

    fn routing_process_dialog(&mut self, ui: &mut Ui<'_>) {
        const KEY: &str = "routing-process";
        let open = self.routing_ui.process_open;
        if !open {
            ui.close_dialog(KEY);
            return;
        }
        let lang = self.lang;
        let loading = self.routing_ui.process_loading;
        let processes = self.routing_ui.processes.clone();
        let mut search = self.routing_ui.process_search.clone();
        let new_value = self.routing_ui.new_value.clone();
        let mut choose_value: Option<String> = None;
        let mut add_process: Option<String> = None;
        let mut close = false;
        ui.open_dialog(KEY);
        ui.with_theme(dialog_theme(&ui.theme()), |ui| {
            ui.dialog(KEY)
                .title(tr(lang, "选择运行中进程", "Select Running Process"))
                .children(|ui| {
                    ui.text_input(&mut search)
                        .placeholder(tr(lang, "搜索进程名", "Search process name"))
                        .aria_label(tr(lang, "搜索运行中进程", "Search running processes"))
                        .icon(IconName::Search)
                        .clearable()
                        .w_fill();
                    if loading {
                        ui.row().items_center().gap(8).children(|ui| {
                            loading_spinner(ui, self.animations_enabled());
                            ui.text(tr(lang, "正在读取进程...", "Loading processes..."))
                                .text_sm()
                                .muted()
                                .selectable();
                        });
                    } else {
                        let needle = search.trim().to_lowercase();
                        let filtered: Vec<&RunningProcess> = processes
                            .iter()
                            .filter(|process| {
                                needle.is_empty() || process.name.to_lowercase().contains(&needle)
                            })
                            .collect();
                        if filtered.is_empty() {
                            ui.text(tr(lang, "没有匹配的进程", "No matching processes"))
                                .text_sm()
                                .muted()
                                .selectable();
                        } else {
                            let t = ui.theme();
                            ui.column().w_fill().gap(2).max_h(280.0).children(|ui| {
                                for process in filtered {
                                    let selected = process.name == new_value;
                                    let bg = if selected {
                                        t.accent.alpha(0.14)
                                    } else {
                                        t.muted.alpha(0.0)
                                    };
                                    let (_, response) = ui
                                        .row()
                                        .w_fill()
                                        .items_center()
                                        .gap(8)
                                        .px(8)
                                        .py(6)
                                        .rounded(LIST_ITEM_RADIUS)
                                        .bg(bg)
                                        .hover(move |style| style.bg(t.muted.alpha(0.55)))
                                        .children_with_response(|ui| {
                                            ui.icon(IconName::Modules).size(14);
                                            ui.text(process.name.clone()).font_medium();
                                        });
                                    if response.double_clicked() {
                                        add_process = Some(process.name.clone());
                                    } else if response.clicked() {
                                        choose_value = Some(process.name.clone());
                                    }
                                }
                            });
                        }
                    }
                    ui.row().w_fill().justify_end().gap(8).pt(6).children(|ui| {
                        if ui.button(tr(lang, "取消", "Cancel")).outline().clicked() {
                            close = true;
                        }
                        if ui
                            .button(tr(lang, "添加进程规则", "Add process rule"))
                            .primary()
                            .disabled(new_value.is_empty())
                            .clicked()
                        {
                            add_process = Some(new_value.clone());
                        }
                    });
                });
        });
        if search != self.routing_ui.process_search {
            self.routing_ui.process_search = search;
        }
        if ui.dialog_dismissed(KEY) {
            self.routing_ui.process_open = false;
            return;
        }
        if close {
            self.routing_ui.process_open = false;
        } else if let Some(name) = add_process {
            self.routing_add_process(name);
        } else if let Some(value) = choose_value {
            self.routing_choose_process_value(&value);
        }
    }

    fn routing_batch_dialog(&mut self, ui: &mut Ui<'_>) {
        const KEY: &str = "routing-batch";
        let open = self.routing_ui.batch_open;
        if !open {
            ui.close_dialog(KEY);
            return;
        }
        let lang = self.lang;
        let outbounds = self.routing_ui.outbounds.clone();
        let mut batch_type = self.routing_ui.batch_type.clone();
        let mut batch_outbound = self.routing_ui.batch_outbound.clone();
        let mut batch_text = self.routing_ui.batch_text.clone();
        let mut replace_conflicts = self.routing_ui.replace_batch_conflicts;
        let preview = self.routing_ui.batch_preview.clone();
        let checking = self.routing_ui.batch_checking;
        let applying = self.routing_ui.batch_applying;
        let mut close = false;
        let mut preview_clicked = false;
        let mut confirm_clicked = false;
        let type_options: Vec<(String, String)> = ["process", "domain", "ip"]
            .iter()
            .map(|kind| (kind.to_string(), routing_tab_label(lang, kind).to_string()))
            .collect();
        let outbound_options = routing_outbound_options(lang, &outbounds, Some(&batch_outbound));
        let count = parse_routing_batch_values(&batch_text, &batch_type).len();
        ui.open_dialog(KEY);
        ui.with_theme(dialog_theme(&ui.theme()), |ui| {
            ui.dialog(KEY)
            .title(tr(lang, "批量添加分流规则", "Batch add routing rules"))
            .children(|ui| {
                form_row(ui, |ui| {
                    ui.column().gap(4).w(190.0).children(|ui| {
                        field_label(ui, tr(lang, "规则类型", "Rule type"));
                        if ui
                            .select(&mut batch_type, &type_options)
                            .w_fill()
                            .changed()
                        {
                            self.routing_ui.batch_preview = None;
                        }
                    });
                    ui.column().gap(4).w(220.0).children(|ui| {
                        field_label(ui, tr(lang, "出口策略", "Egress policy"));
                        if ui
                            .select(&mut batch_outbound, &outbound_options)
                            .w_fill()
                            .changed()
                        {
                            self.routing_ui.batch_preview = None;
                        }
                    });
                });
                let placeholder = match batch_type.as_str() {
                    "domain" => "example.com\ncdn.example.com",
                    "ip" => "192.0.2.10\n198.51.100.0/24",
                    _ => "browser.exe\ngame.exe",
                };
                let batch_input_hint = if batch_type == "process" {
                    tr(
                        lang,
                        "每行一个进程名；空格与标点完整保留，也可用 Tab 分隔。",
                        "One process per line; spaces and punctuation are preserved. Tabs also separate values.",
                    )
                } else {
                    tr(
                        lang,
                        "每行一项；也可用逗号、分号、空格或 Tab 分隔，单次最多 2000 条。",
                        "One value per line, or separate with commas, semicolons, spaces or tabs; up to 2,000 values per batch.",
                    )
                };
                if ui
                    .textarea(&mut batch_text)
                    .placeholder(placeholder)
                    .tooltip(batch_input_hint)
                    .w_fill()
                    .multiline(6)
                    .changed()
                {
                    self.routing_ui.batch_preview = None;
                }
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    field_label(ui, tr(lang, "匹配值", "Match values"));
                    ui.text(if lang == Lang::Zh {
                        format!("已识别 {count} 项")
                    } else if count == 1 {
                        "1 value".to_string()
                    } else {
                        format!("{count} values")
                    })
                    .text_sm()
                    .muted()
                    .selectable();
                });
                if let Some(preview) = &preview {
                    ui.row().w_fill().items_center().gap(6).flex_wrap().children(|ui| {
                        tag_selectable(
                            ui,
                            &if lang == Lang::Zh {
                                format!("新增 {}", preview.add_count)
                            } else {
                                format!("{} new", preview.add_count)
                            },
                            Tone::Success,
                        );
                        tag_selectable(
                            ui,
                            &if lang == Lang::Zh {
                                format!("重复 {}", preview.duplicate_count)
                            } else {
                                format!("{} duplicates", preview.duplicate_count)
                            },
                            Tone::Accent,
                        );
                        tag_selectable(
                            ui,
                            &if lang == Lang::Zh {
                                format!("冲突 {}", preview.conflict_count)
                            } else {
                                format!("{} conflicts", preview.conflict_count)
                            },
                            Tone::Warning,
                        );
                        if preview.invalid_count > 0 {
                            tag_selectable(
                                ui,
                                &if lang == Lang::Zh {
                                    format!("无效 {}", preview.invalid_count)
                                } else {
                                    format!("{} invalid", preview.invalid_count)
                                },
                                Tone::Danger,
                            );
                        } else {
                            tag_selectable(
                                ui,
                                &if lang == Lang::Zh {
                                    "无效 0".to_string()
                                } else {
                                    "0 invalid".to_string()
                                },
                                Tone::Neutral,
                            );
                        }
                    });
                    ui.checkbox(
                        &mut replace_conflicts,
                        tr(
                            lang,
                            "将冲突规则更新为本次选择的出口",
                            "Update conflicting rules to the selected egress",
                        ),
                    );
                    if preview.invalid_count > 0 {
                        notice(
                            ui,
                            Tone::Danger,
                            None,
                            tr(
                                lang,
                                "请修正无效项后重新检查，当前不会保存任何更改。",
                                "Fix invalid values and check again; no changes will be saved yet.",
                            ),
                        );
                    }
                    let issues: Vec<&RoutingBatchItem> = preview
                        .items
                        .iter()
                        .filter(|item| item.status == "invalid" || item.status == "conflict")
                        .take(40)
                        .collect();
                    if !issues.is_empty() {
                        ui.column().w_fill().gap(4).children(|ui| {
                            for item in issues {
                                ui.row().items_center().gap(6).children(|ui| {
                                    ui.text(item.input.clone())
                                        .mono()
                                        .font_medium()
                                        .selectable();
                                    let detail = if item.status == "conflict" {
                                        if lang == Lang::Zh {
                                            format!(
                                                "当前出口：{}",
                                                routing_outbound_display(
                                                    lang,
                                                    &item.existing_outbound,
                                                    &outbounds
                                                )
                                            )
                                        } else {
                                            format!(
                                                "Current egress: {}",
                                                routing_outbound_display(
                                                    lang,
                                                    &item.existing_outbound,
                                                    &outbounds
                                                )
                                            )
                                        }
                                    } else {
                                        item.message.clone()
                                    };
                                    ui.text(detail).text_sm().muted().selectable();
                                });
                            }
                        });
                    }
                }
                ui.row().w_fill().justify_end().gap(8).pt(6).children(|ui| {
                    if ui
                        .button(tr(lang, "取消", "Cancel"))
                        .outline()
                        .disabled(applying)
                        .clicked()
                    {
                        close = true;
                    }
                    if let Some(preview) = &preview {
                        let add_total = preview.add_count
                            + if replace_conflicts {
                                preview.conflict_count
                            } else {
                                0
                            };
                        let label = if lang == Lang::Zh {
                            format!("添加 {add_total} 条规则")
                        } else {
                            format!("Add {add_total} rules")
                        };
                        if ui
                            .button(label)
                            .primary()
                            .icon(IconName::Plus)
                            .loading(applying)
                            .disabled(
                                preview.invalid_count > 0
                                    || applying
                                    || (preview.add_count == 0
                                        && (!replace_conflicts || preview.conflict_count == 0)),
                            )
                            .clicked()
                        {
                            confirm_clicked = true;
                        }
                    } else {
                        let label = if count > 0 {
                            if lang == Lang::Zh {
                                format!("预览 {count} 条")
                            } else {
                                format!("Preview {count}")
                            }
                        } else {
                            tr(lang, "检查并预览", "Check and preview").to_string()
                        };
                        if ui
                            .button(label)
                            .primary()
                            .icon(IconName::Check)
                            .loading(checking)
                            .disabled(checking || applying || batch_text.trim().is_empty())
                            .clicked()
                        {
                            preview_clicked = true;
                        }
                    }
                });
            });
        });
        self.routing_ui.batch_type = batch_type;
        self.routing_ui.batch_outbound = batch_outbound;
        self.routing_ui.batch_text = batch_text;
        self.routing_ui.replace_batch_conflicts = replace_conflicts;
        if ui.dialog_dismissed(KEY) {
            if !applying {
                self.routing_ui.batch_open = false;
            }
            return;
        }
        if close {
            self.routing_ui.batch_open = false;
        } else if confirm_clicked {
            self.routing_confirm_batch();
        } else if preview_clicked {
            self.routing_preview_batch();
        }
    }

    fn routing_import_preview_dialog(&mut self, ui: &mut Ui<'_>) {
        const KEY: &str = "routing-import-preview";
        let open = self.routing_ui.import_preview_open;
        let preview = self.routing_ui.import_preview.clone();
        let (Some(preview), true) = (preview, open) else {
            ui.close_dialog(KEY);
            return;
        };
        let lang = self.lang;
        let imported = preview.rules.len();
        let current = self.routing_ui.rules.len();
        let mut cancel = false;
        let mut confirm = false;
        ui.open_dialog(KEY);
        ui.with_theme(dialog_theme(&ui.theme()), |ui| {
            ui.dialog(KEY)
            .title(tr(
                lang,
                "替换当前分流规则？",
                "Replace current routing rules?",
            ))
            .children(|ui| {
                ui.text(if lang == Lang::Zh {
                    format!(
                        "文件已通过格式、版本和全部规则校验。确认后将用 {imported} 条规则原子替换当前 {current} 条规则。"
                    )
                } else {
                    format!(
                        "The file passed format, version, and rule validation. Confirm to atomically replace the current {current} rules with {imported} imported rules."
                    )
                })
                .text_sm()
                .selectable();
                ui.row().w_fill().justify_end().gap(8).pt(6).children(|ui| {
                    if ui
                        .button(tr(lang, "取消", "Cancel"))
                        .outline()
                        .clicked()
                    {
                        cancel = true;
                    }
                    if ui
                        .button(tr(lang, "确认导入", "Import and replace"))
                        .primary()
                        .clicked()
                    {
                        confirm = true;
                    }
                });
            });
        });
        if ui.dialog_dismissed(KEY) {
            self.routing_ui.import_preview_open = false;
            return;
        }
        if cancel {
            self.routing_ui.import_preview_open = false;
        } else if confirm {
            self.routing_confirm_import();
        }
    }

    fn routing_path_dialog(&mut self, ui: &mut Ui<'_>, import: bool) {
        let key = if import {
            "routing-import-path"
        } else {
            "routing-export-path"
        };
        let open = if import {
            self.routing_ui.import_path_open
        } else {
            self.routing_ui.export_path_open
        };
        if !open {
            ui.close_dialog(key);
            return;
        }
        let lang = self.lang;
        let pending = if import {
            self.routing_ui.import_pending
        } else {
            self.routing_ui.export_pending
        };
        let mut path = if import {
            self.routing_ui.import_path.clone()
        } else {
            self.routing_ui.export_path.clone()
        };
        let mut cancel = false;
        let mut submit = false;
        ui.open_dialog(key);
        ui.with_theme(dialog_theme(&ui.theme()), |ui| {
            ui.dialog(key)
                .title(if import {
                    tr(lang, "导入分流规则", "Import split rules")
                } else {
                    tr(lang, "导出分流规则", "Export split rules")
                })
                .children(|ui| {
                    ui.text_input(&mut path)
                        .mono()
                        .clearable()
                        .w_fill()
                        .aria_label(tr(lang, "文件路径", "File path"));
                    ui.row().w_fill().justify_end().gap(8).pt(6).children(|ui| {
                        if ui
                            .button(tr(lang, "取消", "Cancel"))
                            .outline()
                            .disabled(pending)
                            .clicked()
                        {
                            cancel = true;
                        }
                        if ui
                            .button(if import {
                                tr(lang, "导入", "Import")
                            } else {
                                tr(lang, "导出", "Export")
                            })
                            .primary()
                            .loading(pending)
                            .disabled(pending)
                            .clicked()
                        {
                            submit = true;
                        }
                    });
                });
        });
        if import {
            self.routing_ui.import_path = path.clone();
        } else {
            self.routing_ui.export_path = path.clone();
        }
        if ui.dialog_dismissed(key) {
            if !pending {
                if import {
                    self.routing_ui.import_path_open = false;
                } else {
                    self.routing_ui.export_path_open = false;
                }
            }
            return;
        }
        if cancel {
            if import {
                self.routing_ui.import_path_open = false;
            } else {
                self.routing_ui.export_path_open = false;
            }
        } else if submit {
            let trimmed = path.trim().to_string();
            if let Err(error) = linkpilot_ipc::validate_path(&trimmed) {
                self.toast_error(error);
            } else if import {
                self.routing_start_import(&trimmed);
            } else {
                self.routing_start_export(&trimmed);
            }
        }
    }
}

pub(super) fn routing_test_match_result_view(
    ui: &mut Ui<'_>,
    lang: Lang,
    result: &RoutingTestMatchResult,
    outbounds: &[Outbound],
) {
    let t = ui.theme();
    let outbound = routing_outbound_display(lang, &result.outbound, outbounds);
    let default_outbound = routing_outbound_display(lang, &result.default_outbound, outbounds);
    let source = routing_test_source_label(lang, result);
    let reason = routing_test_reason_label(lang, result, outbounds);
    let order = routing_test_order_display(lang, &result.match_order);
    ui.row()
        .w_fill()
        .items_center()
        .gap(8)
        .flex_wrap()
        .children(|ui| {
            ui.icon(if result.matched {
                IconName::Check
            } else {
                IconName::Info
            })
            .size(14)
            .text_color(if result.matched {
                tone_color(&t, Tone::Success)
            } else {
                t.muted_foreground
            });
            ui.text(outbound.clone())
                .font_semibold()
                .truncate()
                .selectable();
            if result.matched {
                tag_selectable(ui, tr(lang, "已命中规则", "Rule matched"), Tone::Accent);
            } else {
                tag_selectable(
                    ui,
                    tr(lang, "使用默认出站", "Default fallback"),
                    Tone::Neutral,
                );
            }
            if result.port_ignored {
                tag_selectable(
                    ui,
                    tr(lang, "端口不参与匹配", "Port ignored"),
                    Tone::Neutral,
                );
            }
        });
    ui.grid_cols(2).w_fill().gap(8).children(|ui| {
        summary_cell(
            ui,
            tr(lang, "最终出站", "Final outbound"),
            &outbound,
            &outbound,
        );
        summary_cell(ui, tr(lang, "命中来源", "Matched source"), &source, &source);
        summary_cell(
            ui,
            tr(lang, "默认出站", "Default outbound"),
            &default_outbound,
            &default_outbound,
        );
        summary_cell(ui, tr(lang, "匹配顺序", "Match order"), &order, &order);
    });
    let raw_reason = result.reason.trim();
    let reason_tooltip = if raw_reason.is_empty() {
        reason.clone()
    } else {
        format!("{reason}\n{raw_reason}")
    };
    ui.text(reason)
        .text_sm()
        .muted()
        .w_fill()
        .tooltip(reason_tooltip)
        .selectable();
    if !result.unavailable_rule_sets.is_empty() {
        let lines: Vec<String> = result
            .unavailable_rule_sets
            .iter()
            .map(|issue| {
                let name = if issue.name.trim().is_empty() {
                    issue.id.trim()
                } else {
                    issue.name.trim()
                };
                format!(
                    "{}: {}",
                    name,
                    routing_test_issue_reason_label(lang, &issue.reason)
                )
            })
            .collect();
        notice(
            ui,
            Tone::Warning,
            Some(tr(
                lang,
                "部分规则集未参与匹配",
                "Some rule sets were not evaluated",
            )),
            &lines.join("\n"),
        );
    }
}
