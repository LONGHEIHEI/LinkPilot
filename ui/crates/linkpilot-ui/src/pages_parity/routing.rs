//! Routing page renderer and routing outbound helpers.

use cpui::{IconName, TableColumn, Tone, Ui};
use linkpilot_ipc::Outbound;

use crate::design::*;
use crate::pages::*;
use crate::util::*;
use crate::{DraftRoutingRule, UiApp};

pub(super) fn routing_outbound_options(
    lang: Lang,
    outbounds: &[Outbound],
    include_current: Option<&str>,
) -> Vec<(String, String)> {
    let mut options: Vec<(String, String)> = outbounds
        .iter()
        .map(|outbound| {
            (
                outbound.id.clone(),
                routing_outbound_display(lang, &outbound.id, outbounds),
            )
        })
        .collect();
    for builtin in ["aggregation", "direct", "reject"] {
        if !options.iter().any(|(id, _)| id == builtin) {
            options.push((
                builtin.to_string(),
                routing_outbound_display(lang, builtin, outbounds),
            ));
        }
    }
    if let Some(current) = include_current {
        if !current.is_empty() && !options.iter().any(|(id, _)| id == current) {
            options.push((
                current.to_string(),
                routing_outbound_display(lang, current, outbounds),
            ));
        }
    }
    options
}

impl UiApp {
    pub(crate) fn page_routing(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let loading = self.routing_ui.loading;
        let saving = self.routing_ui.saving;
        let checking = self.routing_ui.checking_outbounds;
        let saved_at = self.routing_ui.saved_at.clone();
        let pending_save = self.routing_ui.pending_save;
        let engine_phase = self.routing_ui.engine_phase.clone();
        let engine_mode = self.routing_ui.engine_mode.clone();
        let restart_required = self.routing_ui.restart_required;
        let restart_reason = self.routing_ui.restart_reason.clone();
        let view_sets = self.routing_ui.view_sets;
        let mut reload_clicked = false;
        let mut save_clicked = false;
        let mut test_clicked = false;
        let status_text_value = if saving {
            tr(lang, "正在保存…", "Saving…").to_string()
        } else if pending_save {
            tr(lang, "有未保存更改", "Unsaved changes").to_string()
        } else if !saved_at.is_empty() {
            if lang == Lang::Zh {
                format!("已保存 {saved_at}")
            } else {
                format!("Saved {saved_at}")
            }
        } else {
            tr(lang, "读取当前配置", "Loading current configuration").to_string()
        };
        page_header_with(ui, lang, Page::Routing, |ui| {
            if ui
                .button(tr(lang, "测试匹配", "Test match"))
                .icon(IconName::Search)
                .ghost()
                .tooltip(tr(
                    lang,
                    "用已保存的分流规则和规则集测试一个连接会命中什么规则",
                    "Test which saved routing rule or rule set a connection matches",
                ))
                .clicked()
            {
                test_clicked = true;
            }
            if !view_sets {
                if ui
                    .button(tr(lang, "重新载入", "Reload"))
                    .ghost()
                    .disabled(saving || loading)
                    .clicked()
                {
                    reload_clicked = true;
                }
                ui.text(status_text_value.clone())
                    .text_sm()
                    .muted()
                    .selectable();
                let save_label = tr(lang, "保存更改", "Save changes");
                let save_disabled = saving || !pending_save;
                if pending_save {
                    if ui
                        .button(save_label)
                        .icon(IconName::Save)
                        .loading(saving)
                        .primary()
                        .disabled(save_disabled)
                        .clicked()
                    {
                        save_clicked = true;
                    }
                } else {
                    let save_clicked_disabled =
                        ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                            ui.button(save_label)
                                .icon(IconName::Save)
                                .loading(saving)
                                .ghost()
                                .disabled(save_disabled)
                                .clicked()
                        });
                    if save_clicked_disabled {
                        save_clicked = true;
                    }
                }
            }
        });
        if reload_clicked {
            self.routing_reload();
        }
        if save_clicked {
            self.routing_save_manual();
        }
        if test_clicked {
            self.routing_test_ui.open = true;
        }

        let mut view = view_sets;
        let view_tabs = vec![
            (false, tr(lang, "手动规则", "Manual rules").to_string()),
            (
                true,
                tr(lang, "规则集订阅", "Rule set subscriptions").to_string(),
            ),
        ];
        let mut view_changed = false;
        ui.row()
            .w_fill()
            .items_center()
            .justify_between()
            .gap(12)
            .flex_wrap()
            .children(|ui| {
                ui.tabs(&mut view, &view_tabs).line().changed();
                if engine_mode != "tun" {
                    ui.row().items_center().gap(6).children(|ui| {
                        status_text(
                            ui,
                            Tone::Warning,
                            tr(lang, "仅 TUN 模式生效", "TUN mode only"),
                        );
                        info_tip(
                            ui,
                            tr(lang, "分流规则生效范围", "Routing rule scope"),
                            tr(
                                lang,
                                "分流规则仅由 TUN 模式加载；当前系统代理流量不会根据这些规则切换出口或拒绝连接。",
                                "Routing rules are loaded only in TUN mode; current system-proxy traffic is not routed or blocked by these rules.",
                            ),
                        );
                    });
                }
            });
        if view != view_sets {
            self.routing_ui.view_sets = view;
            view_changed = true;
        }
        let active_view = if view_changed { view } else { view_sets };

        if engine_mode == "tun"
            && (engine_phase == "running" || engine_phase == "degraded")
            && restart_required
        {
            let message = if restart_reason == "enable_fakeip" {
                tr(
                    lang,
                    "规则已保存，但域名分流所需的 DNS 配置尚未启用；请重启聚合以完整生效。",
                    "Rules are saved, but the DNS configuration required for domain routing is not active; restart aggregation for full effect.",
                )
            } else {
                tr(
                    lang,
                    "规则已保存，但当前 TUN 配置无法完整加载这项更改；请重启聚合。",
                    "Rules are saved, but the current TUN configuration cannot load this change completely; restart aggregation.",
                )
            };
            notice(ui, Tone::Warning, None, message);
        }

        if active_view {
            self.rule_sets_panel(ui, true);
            self.routing_test_match_dialog(ui);
            return;
        }

        let rules = self.routing_ui.rules.clone();
        let outbounds = self.routing_ui.outbounds.clone();
        let selected = self.routing_ui.selected.clone();
        let filter = self.routing_ui.filter.clone();
        let mut active_type = self.routing_ui.active_type.clone();
        let mut new_value = self.routing_ui.new_value.clone();
        let mut new_outbound = self.routing_ui.new_outbound.clone();
        let mut match_order = self.routing_ui.match_order.clone();
        let batch_applying = self.routing_ui.batch_applying;

        let type_tabs: Vec<(String, String)> = ["process", "domain", "ip"]
            .iter()
            .map(|kind| {
                let count = rules
                    .iter()
                    .filter(|draft| draft.rule.match_type == *kind)
                    .count();
                (
                    kind.to_string(),
                    format!("{} · {}", routing_tab_label(lang, kind), count),
                )
            })
            .collect();
        let mut type_tab_changed = false;
        ui.row()
            .w_fill()
            .items_center()
            .justify_between()
            .gap(12)
            .flex_wrap()
            .children(|ui| {
                if ui.tabs(&mut active_type, &type_tabs).line().changed() {
                    type_tab_changed = true;
                }
                ui.row().items_center().gap(8).flex_wrap().children(|ui| {
                    field_label(ui, tr(lang, "匹配顺序", "Match order"));
                    let options: Vec<(String, String)> = MATCH_ORDERS
                        .iter()
                        .map(|order| (order.to_string(), routing_match_order_display(lang, order)))
                        .collect();
                    ui.select(&mut match_order, &options)
                        .aria_label(tr(lang, "匹配顺序", "Match order"))
                        .disabled(loading || saving || batch_applying)
                        .tooltip(tr(
                            lang,
                            "同时命中多类规则时，按从左到右的顺序优先匹配。",
                            "When multiple rule types match, the leftmost type wins.",
                        ))
                        .changed();
                });
            });
        if type_tab_changed && active_type != self.routing_ui.active_type {
            self.routing_ui.active_type = active_type.clone();
            self.routing_ui.selected.clear();
        }
        let active_type = self.routing_ui.active_type.clone();
        if match_order != self.routing_ui.match_order {
            self.routing_set_match_order(&match_order);
        }

        let outbound_options = routing_outbound_options(lang, &outbounds, Some(&new_outbound));
        if !outbound_options.iter().any(|(id, _)| id == &new_outbound) {
            new_outbound = outbound_options
                .first()
                .map(|(id, _)| id.clone())
                .unwrap_or_else(|| "direct".into());
        }
        let mut add_clicked = false;
        let mut batch_clicked = false;
        let mut processes_clicked = false;
        form_row(ui, |ui| {
            if ui
                .text_input(&mut new_value)
                .placeholder(routing_placeholder(lang, &active_type))
                .aria_label(tr(lang, "新规则匹配值", "New rule match value"))
                .clearable()
                .w_fill()
                .submitted()
                && !new_value.trim().is_empty()
            {
                add_clicked = true;
            }
            ui.select(&mut new_outbound, &outbound_options)
                .aria_label(tr(lang, "新规则出口", "New rule egress"))
                .w(200.0);
            if ui
                .button(tr(lang, "添加规则", "Add Rule"))
                .primary()
                .icon(IconName::Plus)
                .disabled(new_value.trim().is_empty())
                .clicked()
            {
                add_clicked = true;
            }
            if ui
                .button(tr(lang, "批量添加", "Batch add"))
                .outline()
                .icon(IconName::Plus)
                .clicked()
            {
                batch_clicked = true;
            }
            if active_type == "process"
                && ui
                    .button(tr(lang, "选择运行中进程", "Select Running Process"))
                    .outline()
                    .icon(IconName::Modules)
                    .clicked()
            {
                processes_clicked = true;
            }
        });
        self.routing_ui.new_value = new_value.clone();
        self.routing_ui.new_outbound = new_outbound.clone();
        if add_clicked {
            self.routing_add_rule();
        }
        if batch_clicked {
            self.routing_open_batch();
        }
        if processes_clicked {
            self.routing_open_processes();
        }

        let mut new_filter = filter.clone();
        let mut disable_clicked = false;
        let mut delete_clicked = false;
        let mut import_clicked = false;
        let mut export_clicked = false;
        let active_total = rules
            .iter()
            .filter(|draft| draft.rule.match_type == active_type)
            .count();
        let active_rules: Vec<DraftRoutingRule> = rules
            .iter()
            .filter(|draft| draft.rule.match_type == active_type)
            .filter(|draft| {
                let needle = filter.trim();
                if needle.is_empty() {
                    return true;
                }
                contains_ignore_case(&draft.rule.value, needle)
                    || contains_ignore_case(
                        &routing_outbound_display(lang, &draft.rule.outbound, &outbounds),
                        needle,
                    )
            })
            .cloned()
            .collect();
        let shown_count = active_rules.len();
        ui.row()
            .w_fill()
            .items_center()
            .gap(8)
            .flex_wrap()
            .children(|ui| {
                ui.text_input(&mut new_filter)
                    .placeholder(tr(lang, "筛选当前类型", "Filter current type"))
                    .aria_label(tr(lang, "筛选当前类型规则", "Filter current rules"))
                    .icon(IconName::Search)
                    .clearable()
                    .w(230.0);
                ui.text(if lang == Lang::Zh {
                    format!("{} 条显示 · {} 条总计", shown_count, active_total)
                } else {
                    format!("{} shown · {} total", shown_count, active_total)
                })
                .text_sm()
                .muted()
                .selectable();
                ui.spacer();
                if ui
                    .button(if checking {
                        tr(lang, "正在检查出口…", "Checking egress…")
                    } else {
                        tr(lang, "一键禁用无效规则", "Disable unavailable rules")
                    })
                    .outline()
                    .disabled(loading || checking)
                    .clicked()
                {
                    disable_clicked = true;
                }
                if ui
                    .button(format!(
                        "{}{})",
                        tr(lang, "删除选中 (", "Delete selected ("),
                        selected.len()
                    ))
                    .outline()
                    .icon(IconName::Trash)
                    .disabled(selected.is_empty())
                    .clicked()
                {
                    delete_clicked = true;
                }
                if ui
                    .button(tr(lang, "导入备份", "Import backup"))
                    .outline()
                    .icon(IconName::Download)
                    .clicked()
                {
                    import_clicked = true;
                }
                if ui
                    .button(tr(lang, "导出 / 分享", "Export / Share"))
                    .outline()
                    .icon(IconName::Upload)
                    .clicked()
                {
                    export_clicked = true;
                }
            });
        if new_filter != self.routing_ui.filter {
            self.routing_ui.filter = new_filter;
        }
        if disable_clicked {
            self.routing_disable_unavailable();
        }
        if delete_clicked {
            self.routing_ui.delete_open = true;
        }
        if import_clicked {
            self.routing_ui.import_path_open = true;
        }
        if export_clicked {
            self.routing_ui.export_path_open = true;
        }

        if loading {
            ui.row()
                .w_fill()
                .items_center()
                .gap(8)
                .p(12)
                .children(|ui| {
                    loading_spinner(ui, self.animations_enabled());
                    ui.text(tr(
                        lang,
                        "正在读取真实规则配置",
                        "Loading routing configuration",
                    ))
                    .text_sm()
                    .muted()
                    .selectable();
                });
        } else if active_rules.is_empty() {
            if !filter.trim().is_empty() {
                empty_state(
                    ui,
                    IconName::Filter,
                    tr(lang, "没有匹配筛选条件的规则", "No rules match the filter"),
                    tr(
                        lang,
                        "清除筛选后查看全部规则。",
                        "Clear the filter to see every rule.",
                    ),
                );
            } else {
                let title = if lang == Lang::Zh {
                    format!("尚未添加{}", routing_tab_label(lang, &active_type))
                } else {
                    format!(
                        "No {} have been added",
                        routing_tab_label(lang, &active_type)
                    )
                };
                let description = if lang == Lang::Zh {
                    format!(
                        "使用上方输入框添加第一条规则，{}。",
                        routing_placeholder(lang, &active_type)
                    )
                } else {
                    format!(
                        "Use the field above to add the first rule. {}.",
                        routing_placeholder(lang, &active_type)
                    )
                };
                empty_state(ui, IconName::Globe, &title, &description);
                let add_first_clicked = ui.row().w_fill().justify_center().children(|ui| {
                    ui.button(tr(lang, "添加第一条规则", "Add first rule"))
                        .primary()
                        .icon(IconName::Plus)
                        .clicked()
                });
                if add_first_clicked {
                    self.routing_add_rule();
                }
            }
        } else {
            let mut select_all = !selected.is_empty()
                && active_rules
                    .iter()
                    .all(|draft| selected.contains(&draft.id));
            let partial = !selected.is_empty() && !select_all;
            let mut select_all_changed = false;
            ui.row().w_fill().items_center().gap(6).children(|ui| {
                if ui
                    .checkbox(
                        &mut select_all,
                        tr(lang, "全选当前规则", "Select all current rules"),
                    )
                    .indeterminate(partial)
                    .changed()
                {
                    select_all_changed = true;
                }
            });
            if select_all_changed {
                if select_all {
                    for draft in &active_rules {
                        self.routing_ui.selected.insert(draft.id.clone());
                    }
                } else {
                    for draft in &active_rules {
                        self.routing_ui.selected.remove(&draft.id);
                    }
                }
            }
            let columns = [
                TableColumn::new(tr(lang, "选择", "Select")).w(56.0),
                TableColumn::new(tr(lang, "启用", "Enabled")).w(72.0),
                TableColumn::new(tr(lang, "匹配值", "Match value")).w_fill(),
                TableColumn::new(tr(lang, "出口通道", "Outbound")).w(180.0),
                TableColumn::new(tr(lang, "状态", "Status")).w(180.0),
            ];
            enum RuleEdit {
                Selected(String, bool),
                Enabled(String, bool),
                Value(String, String),
                Outbound(String, String),
            }
            let mut edits: Vec<RuleEdit> = Vec::new();
            let height = ((active_rules.len() as f32) * 44.0 + 44.0).clamp(120.0, 440.0);
            group_surface(ui, |ui| {
                ui.table(&columns, active_rules.len())
                    .row_height(44.0)
                    .h(height)
                    .show(|row, index| {
                        let draft = &active_rules[index];
                        let id = draft.id.clone();
                        let mut checked = selected.contains(&id);
                        if row.cell(|ui| {
                            ui.checkbox(&mut checked, "")
                                .aria_label(format!(
                                    "{} {}",
                                    tr(lang, "选择", "Select"),
                                    draft.rule.value
                                ))
                                .changed()
                        }) {
                            edits.push(RuleEdit::Selected(id.clone(), checked));
                        }
                        let mut enabled = !draft.rule.disabled;
                        if row.cell(|ui| {
                            ui.switch(&mut enabled, "")
                                .aria_label(format!(
                                    "{} {}",
                                    tr(lang, "启用", "Enable"),
                                    draft.rule.value
                                ))
                                .changed()
                        }) {
                            edits.push(RuleEdit::Enabled(id.clone(), enabled));
                        }
                        let mut value = draft.rule.value.clone();
                        if row.cell(|ui| {
                            ui.text_input(&mut value)
                                .w_fill()
                                .aria_label(tr(lang, "规则匹配值", "Rule match value"))
                                .changed()
                        }) {
                            edits.push(RuleEdit::Value(id.clone(), value));
                        }
                        let mut outbound = draft.rule.outbound.clone();
                        let row_options =
                            routing_outbound_options(lang, &outbounds, Some(&outbound));
                        if row.cell(|ui| {
                            ui.select(&mut outbound, &row_options)
                                .w_fill()
                                .aria_label(format!(
                                    "{}: {}",
                                    tr(lang, "出口", "Egress"),
                                    draft.rule.value
                                ))
                                .changed()
                        }) {
                            edits.push(RuleEdit::Outbound(id.clone(), outbound));
                        }
                        row.cell(|ui| {
                            if draft.validating {
                                ui.row().items_center().gap(6).children(|ui| {
                                    loading_spinner(ui, self.animations_enabled());
                                    ui.text(tr(lang, "校验中", "Validating"))
                                        .text_sm()
                                        .muted()
                                        .selectable();
                                });
                            } else if let Some(error) = &draft.error {
                                let t = ui.theme();
                                ui.row().items_center().gap(4).children(|ui| {
                                    ui.icon(IconName::Error).size(13).text_color(t.danger);
                                    ui.text(truncate_chars(error, 32))
                                        .text_sm()
                                        .text_color(t.danger)
                                        .truncate()
                                        .tooltip(error.clone())
                                        .selectable();
                                });
                            } else if draft.rule.disabled {
                                status_text(ui, Tone::Neutral, tr(lang, "已禁用", "Disabled"));
                            } else {
                                let success = crate::design::tone_color(&ui.theme(), Tone::Success);
                                ui.row().items_center().gap(4).children(|ui| {
                                    ui.icon(IconName::Check).size(13).text_color(success);
                                    ui.text(tr(lang, "有效", "Valid")).text_sm().selectable();
                                });
                            }
                        });
                    });
            });
            for edit in edits {
                match edit {
                    RuleEdit::Selected(id, selected_now) => {
                        if selected_now {
                            self.routing_ui.selected.insert(id);
                        } else {
                            self.routing_ui.selected.remove(&id);
                        }
                    }
                    RuleEdit::Enabled(id, enabled) => {
                        self.routing_update_rule(&id, |rule| rule.disabled = !enabled);
                    }
                    RuleEdit::Value(id, value) => {
                        self.routing_update_rule(&id, |rule| rule.value = value);
                    }
                    RuleEdit::Outbound(id, outbound) => {
                        self.routing_update_rule(&id, |rule| rule.outbound = outbound);
                    }
                }
            }
        }

        self.routing_dialogs(ui);
    }
}
