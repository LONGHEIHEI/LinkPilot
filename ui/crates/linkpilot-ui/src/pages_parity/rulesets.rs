//! Rule Sets panel renderer and delete confirmation dialog.

use cpui::{IconName, TableColumn, Tone, Ui};

use super::routing::routing_outbound_options;
use crate::design::*;
use crate::models::*;
use crate::pages::*;
use crate::util::*;
use crate::UiApp;

impl UiApp {
    pub(crate) fn page_rulesets(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let mut refresh_clicked = false;
        page_header_with(ui, lang, Page::RuleSets, |ui| {
            if ui
                .button(tr(lang, "刷新", "Refresh"))
                .ghost()
                .icon(IconName::Refresh)
                .clicked()
            {
                refresh_clicked = true;
            }
        });
        if refresh_clicked {
            self.load_rulesets();
        }
        self.rule_sets_panel(ui, false);
    }

    pub(crate) fn rule_sets_panel(&mut self, ui: &mut Ui<'_>, show_heading: bool) {
        let lang = self.lang;
        let sets = self.rulesets_ui.sets.clone();
        let loading = self.rulesets_ui.loading;
        let load_failed = self.rulesets_ui.load_failed;
        let load_error = self.rulesets_ui.load_error.clone();
        let busy_id = self.rulesets_ui.busy_id.clone();
        let notice_value = self.rulesets_ui.notice.clone();
        let outbounds = self.routing_ui.outbounds.clone();
        let mut draft_name = self.rulesets_ui.draft_name.clone();
        let mut draft_url = self.rulesets_ui.draft_url.clone();
        let mut draft_outbound = self.rulesets_ui.draft_outbound.clone();
        let mut draft_priority = self.rulesets_ui.draft_priority.clone();
        let selected_id = self.rulesets_ui.selected_id.clone();
        let mut query = self.rulesets_ui.query.clone();
        let page = self.rulesets_ui.page;
        let content = self.rulesets_ui.content.clone();
        let content_error = self.rulesets_ui.content_error.clone();
        let content_loading = self.rulesets_ui.content_loading;
        let delete_target = self.rulesets_ui.delete_target.clone();
        let delete_error = self.rulesets_ui.delete_error.clone();

        let mut refresh_clicked = false;
        let mut add_clicked = false;
        let mut choose_id: Option<String> = None;
        let mut update_id: Option<String> = None;
        let mut toggle_id: Option<String> = None;
        let mut delete_set: Option<RuleSet> = None;
        let mut query_intent: Option<String> = None;
        let mut page_intent: Option<usize> = None;

        if show_heading {
            section_header(ui, tr(lang, "订阅管理", "Subscription management"));
        }
        if let Some((ok, message)) = &notice_value {
            notice(
                ui,
                if *ok { Tone::Success } else { Tone::Danger },
                None,
                message,
            );
        }

        let priority_valid = ruleset_priority_valid(&draft_priority);
        let outbound_options = routing_outbound_options(lang, &outbounds, Some(&draft_outbound));
        group_surface(ui, |ui| {
            ui.row().items_center().gap(6).children(|ui| {
                ui.text(tr(lang, "添加订阅", "Add subscription"))
                    .text_size(14.0)
                    .font_semibold()
                    .selectable();
                info_tip(
                    ui,
                    tr(lang, "规则集说明", "Rule set info"),
                    tr(
                        lang,
                        "内容与优先级更新、停用和删除会热加载；新增或修改出口后需重启加速。启用尚未加载的规则集也需重启。仅在 TUN 模式下生效。",
                        "Content, priority, disabling and deletion changes hot-reload. Adding, rebinding or enabling a list not yet loaded requires a restart. Rule sets apply in TUN mode only.",
                    ),
                );
            });
            let disabled = loading
                || load_failed
                || !priority_valid
                || !busy_id.is_empty()
                || draft_name.trim().is_empty()
                || draft_url.trim().is_empty();
            form_row(ui, |ui| {
                ui.column().gap(6).w(170.0).children(|ui| {
                    field_label(ui, tr(lang, "名称", "Name"));
                    ui.text_input(&mut draft_name)
                        .placeholder(tr(lang, "例如 Steam", "e.g. Steam"))
                        .aria_label(tr(lang, "名称", "Name"))
                        .w_fill();
                });
                ui.column().gap(6).w_fill().min_w(240.0).children(|ui| {
                    field_label(ui, tr(lang, "订阅地址", "Subscription URL"));
                    ui.text_input(&mut draft_url)
                        .placeholder(tr(
                            lang,
                            "https://... （sing-box 源 JSON 或 Clash 负载 YAML）",
                            "https://... (sing-box source JSON or Clash payload YAML)",
                        ))
                        .aria_label(tr(lang, "订阅地址", "Subscription URL"))
                        .mono()
                        .w_fill();
                });
                ui.column().gap(6).w(160.0).children(|ui| {
                    field_label(ui, tr(lang, "出口通道", "Egress"));
                    ui.select(&mut draft_outbound, &outbound_options)
                        .aria_label(tr(lang, "出口通道", "Egress"))
                        .w_fill();
                });
                ui.column().gap(6).w(110.0).children(|ui| {
                    field_label(ui, tr(lang, "优先级", "Priority"));
                    ui.text_input(&mut draft_priority)
                        .placeholder("0–999")
                        .aria_label(tr(lang, "优先级", "Priority"))
                        .w_fill();
                    if !priority_valid {
                        let danger = ui.theme().danger;
                        ui.text(tr(
                            lang,
                            "请输入 0–999 的整数",
                            "Enter an integer from 0 to 999",
                        ))
                        .text_sm()
                        .text_color(danger)
                        .selectable();
                    }
                });
                button_group(ui, |ui| {
                    let add_rule_clicked = if disabled {
                        ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                            ui.button(tr(lang, "添加规则集", "Add rule set"))
                                .primary()
                                .icon(IconName::Plus)
                                .loading(busy_id == "draft")
                                .disabled(true)
                                .clicked()
                        })
                    } else {
                        ui.button(tr(lang, "添加规则集", "Add rule set"))
                            .primary()
                            .icon(IconName::Plus)
                            .loading(busy_id == "draft")
                            .clicked()
                    };
                    if add_rule_clicked {
                        add_clicked = true;
                    }
                });
            });
        });

        ui.row().w_fill().items_center().gap(8).children(|ui| {
            ui.text(tr(lang, "已添加的订阅", "Your subscriptions"))
                .text_size(14.0)
                .font_semibold()
                .selectable();
            ui.text(if lang == Lang::Zh {
                format!("{} 个订阅", sets.len())
            } else {
                format!("{} subscriptions", sets.len())
            })
            .text_sm()
            .muted()
            .selectable();
        });

        if loading {
            ui.row().w_fill().items_center().gap(8).p(8).children(|ui| {
                loading_spinner(ui, self.animations_enabled());
                ui.text(tr(lang, "正在读取规则集...", "Loading rule sets..."))
                    .text_sm()
                    .muted()
                    .selectable();
            });
        } else if load_failed {
            notice(ui, Tone::Danger, None, &load_error);
            if ui
                .button(tr(lang, "重新读取规则集", "Retry loading rule sets"))
                .outline()
                .icon(IconName::Refresh)
                .clicked()
            {
                refresh_clicked = true;
            }
        } else if !sets.is_empty() {
            group_surface(ui, |ui| {
                for (index, set) in sets.iter().enumerate() {
                    if index > 0 {
                        ui.separator();
                    }
                    let is_selected = selected_id == set.id;
                    ui.column().w_fill().gap(6).children(|ui| {
                        ui.row()
                            .w_fill()
                            .items_start()
                            .gap(10)
                            .flex_wrap()
                            .children(|ui| {
                                ui.column().w_fill().min_w(220.0).gap(2).children(|ui| {
                                    ui.row().items_center().gap(6).flex_wrap().children(|ui| {
                                        ui.text(set.name.clone()).font_semibold().selectable();
                                        if set.disabled {
                                            tag_selectable(
                                                ui,
                                                tr(lang, "已禁用", "Disabled"),
                                                Tone::Neutral,
                                            );
                                        } else {
                                            tag_selectable(
                                                ui,
                                                tr(lang, "已启用", "Enabled"),
                                                Tone::Success,
                                            );
                                        }
                                    });
                                    ui.text(set.url.clone())
                                        .text_sm()
                                        .mono()
                                        .muted()
                                        .truncate()
                                        .tooltip(set.url.clone())
                                        .selectable();
                                    let mut meta = if lang == Lang::Zh {
                                        format!(
                                            "{} · 优先级 {}",
                                            routing_outbound_display(
                                                lang,
                                                &set.outbound,
                                                &outbounds
                                            ),
                                            set.priority
                                        )
                                    } else {
                                        format!(
                                            "{} · Priority {}",
                                            routing_outbound_display(
                                                lang,
                                                &set.outbound,
                                                &outbounds
                                            ),
                                            set.priority
                                        )
                                    };
                                    if let Some(count) = set.entry_count {
                                        let format = if set.format.trim().is_empty() {
                                            "—"
                                        } else {
                                            set.format.trim()
                                        };
                                        if lang == Lang::Zh {
                                            meta.push_str(&format!(" · {} 条 · {}", count, format));
                                        } else {
                                            meta.push_str(&format!(
                                                " · {} entries · {}",
                                                count, format
                                            ));
                                        }
                                    } else {
                                        meta.push_str(&if lang == Lang::Zh {
                                            " · 尚未获取".to_string()
                                        } else {
                                            " · Not fetched yet".to_string()
                                        });
                                    }
                                    if set.ignored_count > 0 {
                                        if lang == Lang::Zh {
                                            meta.push_str(&format!(
                                                " · 忽略 {} 条",
                                                set.ignored_count
                                            ));
                                        } else {
                                            meta.push_str(&format!(
                                                " · {} ignored",
                                                set.ignored_count
                                            ));
                                        }
                                    }
                                    if set.updated_at != 0 {
                                        meta.push_str(&format!(
                                            " · {}",
                                            format_ruleset_time(set.updated_at, lang)
                                        ));
                                    }
                                    ui.text(meta).text_sm().muted().selectable();
                                    if !set.last_error.trim().is_empty() {
                                        let danger = ui.theme().danger;
                                        ui.text(truncate_chars(&set.last_error, 96))
                                            .text_sm()
                                            .text_color(danger)
                                            .tooltip(set.last_error.clone())
                                            .selectable();
                                    }
                                });
                                button_group(ui, |ui| {
                                    if ui
                                        .button(if is_selected {
                                            tr(lang, "收起内容", "Hide contents")
                                        } else {
                                            tr(lang, "查看内容", "View contents")
                                        })
                                        .ghost()
                                        .icon(if is_selected {
                                            IconName::ChevronDown
                                        } else {
                                            IconName::ChevronRight
                                        })
                                        .clicked()
                                    {
                                        choose_id = Some(set.id.clone());
                                    }
                                    if ui
                                        .button(tr(lang, "立即更新", "Update now"))
                                        .outline()
                                        .icon(IconName::Refresh)
                                        .loading(busy_id == set.id)
                                        .disabled(!busy_id.is_empty())
                                        .clicked()
                                    {
                                        update_id = Some(set.id.clone());
                                    }
                                    if ui
                                        .button(if set.disabled {
                                            tr(lang, "启用", "Enable")
                                        } else {
                                            tr(lang, "禁用", "Disable")
                                        })
                                        .outline()
                                        .disabled(!busy_id.is_empty())
                                        .clicked()
                                    {
                                        toggle_id = Some(set.id.clone());
                                    }
                                    if ui
                                        .button(tr(lang, "删除", "Delete"))
                                        .outline()
                                        .icon(IconName::Trash)
                                        .disabled(!busy_id.is_empty())
                                        .clicked()
                                    {
                                        delete_set = Some(set.clone());
                                    }
                                });
                            });
                        if is_selected {
                            ui.separator();
                            ui.row()
                                .w_fill()
                                .items_center()
                                .gap(8)
                                .flex_wrap()
                                .children(|ui| {
                                    tag_selectable(
                                        ui,
                                        if set.disabled {
                                            tr(lang, "已禁用", "Disabled")
                                        } else {
                                            tr(lang, "已启用", "Enabled")
                                        },
                                        if set.disabled {
                                            Tone::Neutral
                                        } else {
                                            Tone::Success
                                        },
                                    );
                                    if ui
                                        .text_input(&mut query)
                                        .placeholder(tr(
                                            lang,
                                            "搜索域名或 IP",
                                            "Search domains or IPs",
                                        ))
                                        .aria_label(tr(
                                            lang,
                                            "搜索规则集内容",
                                            "Search rule set contents",
                                        ))
                                        .icon(IconName::Search)
                                        .clearable()
                                        .w(260.0)
                                        .changed()
                                    {
                                        query_intent = Some(query.clone());
                                    }
                                    if let Some(content) = &content {
                                        ui.text(if lang == Lang::Zh {
                                            format!("{} 条匹配", content.total)
                                        } else {
                                            format!("{} matches", content.total)
                                        })
                                        .text_sm()
                                        .muted()
                                        .selectable();
                                    }
                                });
                            if content_loading {
                                ui.row().items_center().gap(8).children(|ui| {
                                    loading_spinner(ui, self.animations_enabled());
                                    ui.text(tr(lang, "正在读取规则内容", "Loading rule contents"))
                                        .text_sm()
                                        .muted()
                                        .selectable();
                                });
                            } else if !content_error.is_empty() {
                                notice(ui, Tone::Danger, None, &content_error);
                            } else if content
                                .as_ref()
                                .map(|value| !value.downloaded)
                                .unwrap_or(true)
                            {
                                ui.text(tr(lang, "尚无本地规则", "No local rules yet"))
                                    .text_sm()
                                    .muted()
                                    .tooltip(tr(
                                        lang,
                                        "点击「立即更新」下载规则内容后即可查看。",
                                        "Choose Update now to download and view the rules.",
                                    ))
                                    .selectable();
                            } else if let Some(content) = &content {
                                if content.entries.is_empty() {
                                    ui.text(tr(lang, "没有匹配的规则。", "No matching rules."))
                                        .text_sm()
                                        .muted()
                                        .selectable();
                                } else {
                                    let columns = [
                                        TableColumn::new(tr(lang, "匹配类型", "Match type"))
                                            .w(170.0),
                                        TableColumn::new(tr(lang, "匹配内容", "Match value"))
                                            .w_fill(),
                                    ];
                                    let height = ((content.entries.len() as f32) * 36.0 + 44.0)
                                        .clamp(120.0, 320.0);
                                    ui.table(&columns, content.entries.len())
                                        .row_height(36.0)
                                        .h(height)
                                        .show(|row, index| {
                                            let entry = &content.entries[index];
                                            row.text(ruleset_kind_label(lang, &entry.kind))
                                                .selectable();
                                            row.text(entry.value.clone()).mono().selectable();
                                        });
                                    if content.total > 100 {
                                        let total_pages =
                                            ((content.total as usize).saturating_add(99)) / 100;
                                        let current = page.min(total_pages.saturating_sub(1));
                                        let mut new_page = current;
                                        ui.row()
                                            .w_fill()
                                            .items_center()
                                            .justify_center()
                                            .gap(8)
                                            .children(|ui| {
                                                if ui
                                                    .button(tr(lang, "上一页", "Previous"))
                                                    .outline()
                                                    .disabled(current == 0 || content_loading)
                                                    .clicked()
                                                {
                                                    new_page = current.saturating_sub(1);
                                                }
                                                ui.text(format!(
                                                    "{} / {}",
                                                    current + 1,
                                                    total_pages
                                                ))
                                                .text_sm()
                                                .muted()
                                                .selectable();
                                                if ui
                                                    .button(tr(lang, "下一页", "Next"))
                                                    .outline()
                                                    .disabled(
                                                        (current + 1) * 100
                                                            >= content.total as usize
                                                            || content_loading,
                                                    )
                                                    .clicked()
                                                {
                                                    new_page = current + 1;
                                                }
                                            });
                                        if new_page != page {
                                            page_intent = Some(new_page);
                                        }
                                    }
                                }
                            }
                        }
                    });
                }
            });
        } else {
            empty_state(
                ui,
                IconName::Layers,
                tr(lang, "尚未添加订阅", "No subscriptions yet"),
                tr(
                    lang,
                    "填写上方订阅地址并点击添加订阅。",
                    "Fill in a subscription URL above and click Add subscription.",
                ),
            );
        }

        self.rulesets_ui.draft_name = draft_name;
        self.rulesets_ui.draft_url = draft_url;
        self.rulesets_ui.draft_outbound = draft_outbound;
        self.rulesets_ui.draft_priority = draft_priority;
        if refresh_clicked {
            self.load_rulesets();
        }
        if add_clicked {
            self.rulesets_add_subscription();
        }
        if let Some(id) = choose_id {
            self.rulesets_choose(&id);
        }
        if let Some(id) = update_id {
            self.rulesets_update(&id);
        }
        if let Some(id) = toggle_id {
            self.rulesets_toggle(&id);
        }
        if let Some(set) = delete_set {
            self.rulesets_open_delete(&set);
        }
        if let Some(next) = query_intent {
            self.rulesets_set_query(next);
        }
        if let Some(next) = page_intent {
            self.rulesets_set_page(next);
        }

        self.ruleset_delete_dialog(ui, &delete_target, &delete_error);
    }

    fn ruleset_delete_dialog(
        &mut self,
        ui: &mut Ui<'_>,
        delete_target: &Option<RuleSet>,
        delete_error: &str,
    ) {
        const KEY: &str = "ruleset-delete";
        let Some(target) = delete_target else {
            ui.close_dialog(KEY);
            return;
        };
        let lang = self.lang;
        let busy = !self.rulesets_ui.busy_id.is_empty();
        let mut cancel = false;
        let mut confirm = false;
        ui.open_dialog(KEY);
        let body = if lang == Lang::Zh {
            format!(
                "删除规则集“{}”？将清空正在使用的匹配内容，重启加速后彻底移除引用。",
                target.name
            )
        } else {
            format!(
                "Delete rule set \"{}\"? Its active matches will be cleared; restart aggregation to remove its reference.",
                target.name
            )
        };
        ui.with_theme(dialog_theme(&ui.theme()), |ui| {
            ui.dialog(KEY)
                .title(tr(lang, "删除规则集？", "Delete rule set?"))
                .children(|ui| {
                    ui.text(body).text_sm().selectable();
                    if !delete_error.is_empty() {
                        notice(ui, Tone::Danger, None, delete_error);
                    }
                    ui.row().w_fill().justify_end().gap(8).pt(6).children(|ui| {
                        if ui
                            .button(tr(lang, "取消", "Cancel"))
                            .outline()
                            .disabled(busy)
                            .clicked()
                        {
                            cancel = true;
                        }
                        if ui
                            .button(tr(lang, "确认删除", "Delete subscription"))
                            .danger()
                            .disabled(busy)
                            .clicked()
                        {
                            confirm = true;
                        }
                    });
                });
        });
        if ui.dialog_dismissed(KEY) {
            if !busy {
                self.rulesets_ui.delete_target = None;
                self.rulesets_ui.delete_error.clear();
            }
            return;
        }
        if cancel {
            self.rulesets_ui.delete_target = None;
            self.rulesets_ui.delete_error.clear();
        } else if confirm {
            self.rulesets_remove_target();
        }
    }
}
