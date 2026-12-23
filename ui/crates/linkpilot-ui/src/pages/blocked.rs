//! Blocked Domains page renderer.

use cpui::{IconName, Style, TableColumn, Tone, Ui};
use linkpilot_ipc::BlockedDomainEntry;

use super::PAGE_SIZE_BLOCKED;
use crate::design::*;
use crate::util::*;
use crate::{LoadKind, OpTag, UiApp};

impl UiApp {
    pub(crate) fn page_blocked(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let page = self.page;
        page_header_with(ui, lang, page, |ui| {
            if ui
                .button(tr(lang, "刷新", "Refresh"))
                .ghost()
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
                        .icon(IconName::Trash)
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
        });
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
        if ui.with_theme(dialog_theme(&ui.theme()), |ui| {
            ui.alert_dialog("confirm-blocked-clear", tr(lang, "清空全部拦截域名？", "Clear all blocked domains?"))
            .description(tr(
                lang,
                "所有网卡上的运行时拦截条目都会被移除，此操作不可撤销。",
                "Every runtime blocked entry on all adapters will be removed. This cannot be undone.",
            ))
            .confirm(tr(lang, "清空", "Clear all"))
            .cancel(tr(lang, "取消", "Cancel"))
            .danger()
            .confirmed()
        }) {
            self.start_op(OpTag::BlockedClear);
        }

        // Add form.
        let visible = visible_adapters(&self.adapters, self.hide_virtual_adapters_enabled());
        let adapter_choices: Vec<String> = {
            let mut ids: Vec<String> = visible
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
        if self.blocked_adapter_draft.is_empty()
            || !adapter_choices.contains(&self.blocked_adapter_draft)
        {
            self.blocked_adapter_draft = visible
                .iter()
                .find(|adapter| adapter.selected)
                .or_else(|| visible.first())
                .map(|adapter| adapter.id.clone())
                .unwrap_or_default();
        }
        group_surface(ui, |ui| {
            ui.heading(tr(lang, "添加拦截域名", "Add blocked domain"));
            form_row(ui, |ui| {
                ui.column().gap(6).children(|ui| {
                    field_label(ui, tr(lang, "网卡", "Adapter"));
                    if adapter_choices.is_empty() {
                        let t = ui.theme();
                        ui.container(
                            Style::row()
                                .items_center()
                                .w(220.0)
                                .h(FORM_CONTROL_HEIGHT)
                                .px(10)
                                .border(1, t.border)
                                .rounded(t.radius),
                        )
                        .children(|ui| {
                            ui.text(tr(lang, "无可用网卡", "No adapters"))
                                .text_sm()
                                .text_color(t.muted_foreground)
                                .selectable();
                        });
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
                ui.column().gap(6).w(260.0).children(|ui| {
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
        });

        ui.row().w_fill().gap(10).items_center().children(|ui| {
            ui.text_input(&mut self.blocked_filter)
                .placeholder(tr(lang, "过滤网卡或域名", "Filter adapter or domain"))
                .icon(IconName::Search)
                .clearable()
                .w(280.0);
        });

        let Some(snapshot) = self.blocked.clone() else {
            loading_row(ui, lang, self.animations_enabled());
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
        let filtered_count = filtered.len();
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
                    row.text(entry.adapter.clone()).selectable();
                    row.text(entry.domain.clone()).selectable();
                    row.text(format_remaining(entry, lang)).selectable();
                    row.text(format_local_timestamp(&entry.expires_at, lang))
                        .tooltip(entry.expires_at.clone())
                        .selectable();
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
                pager_row(
                    ui,
                    lang,
                    &mut self.blocked_page,
                    pages,
                    Some((start + 1, start + rows.len(), filtered_count)),
                );
            }
        });
    }
}
