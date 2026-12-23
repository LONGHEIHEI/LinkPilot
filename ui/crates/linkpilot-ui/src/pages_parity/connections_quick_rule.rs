//! Connections quick-rule dialog for routing rules derived from live flows.

use cpui::{IconName, Tone, Ui};

use crate::design::*;
use crate::pages::*;
use crate::util::*;
use crate::UiApp;

use super::connections::connection_match_type_label;

impl UiApp {
    pub(super) fn connections_quick_rule_dialog(&mut self, ui: &mut Ui<'_>) {
        const KEY: &str = "connections-quick-rule";
        let open = self.connections_ui.quick_rule_open;
        let quick = self.connections_ui.quick_rule.clone();
        let (Some(quick), true) = (quick, open) else {
            ui.close_dialog(KEY);
            return;
        };
        let lang = self.lang;
        ui.open_dialog(KEY);
        let mut new_outbound = quick.outbound.clone();
        let mut preview_outbound: Option<String> = None;
        let mut close = false;
        let mut save = false;
        ui.with_theme(dialog_theme(&ui.theme()), |ui| {
            ui.dialog(KEY)
            .title(tr(lang, "添加分流规则", "Add routing rule"))
            .children(|ui| {
                let outbounds = &quick.snapshot.outbounds;
                if !quick.save_error.is_empty() {
                    notice(ui, Tone::Danger, None, &quick.save_error);
                }
                ui.row().items_center().gap(8).children(|ui| {
                    tag_selectable(
                        ui,
                        connection_match_type_label(lang, &quick.selection.match_type),
                        Tone::Accent,
                    );
                    ui.text(quick.selection.value.clone())
                        .font_semibold()
                        .selectable();
                });
                field_label(ui, tr(lang, "出口策略", "Egress policy"));
                let mut options: Vec<(String, String)> = outbounds
                    .iter()
                    .map(|outbound| {
                        (
                            outbound.id.clone(),
                            quick_outbound_label(lang, &outbound.id, outbounds),
                        )
                    })
                    .collect();
                for builtin in ["aggregation", "direct", "reject"] {
                    if !options.iter().any(|(id, _)| id == builtin) {
                        options.push((
                            builtin.to_string(),
                            quick_outbound_label(lang, builtin, outbounds),
                        ));
                    }
                }
                if !new_outbound.is_empty()
                    && !options.iter().any(|(id, _)| id == &new_outbound)
                {
                    options.push((
                        new_outbound.clone(),
                        quick_outbound_label(lang, &new_outbound, outbounds),
                    ));
                }
                let disabled = quick.loading || quick.saving;
                if ui
                    .select(&mut new_outbound, &options)
                    .w_fill()
                    .disabled(disabled)
                    .changed()
                    && new_outbound != quick.outbound
                {
                    preview_outbound = Some(new_outbound.clone());
                }
                if quick.loading {
                    ui.row().items_center().gap(8).children(|ui| {
                        loading_spinner(ui, self.animations_enabled());
                        ui.text(tr(lang, "正在检查规则", "Checking rule"))
                            .text_sm()
                            .muted()
                            .selectable();
                    });
                } else if let Some(preview) = &quick.preview {
                    if preview.conflict_count > 0 {
                        let existing = preview
                            .items
                            .first()
                            .map(|item| {
                                quick_outbound_label(lang, &item.existing_outbound, outbounds)
                            })
                            .unwrap_or_default();
                        let message = if lang == Lang::Zh {
                            format!(
                                "已有相同{}规则指向{}；保存时只更新这一条。",
                                connection_match_type_label(lang, &quick.selection.match_type),
                                existing
                            )
                        } else {
                            format!(
                                "An identical {} rule currently uses {}; only that rule will be updated.",
                                connection_match_type_label(lang, &quick.selection.match_type)
                                    .to_lowercase(),
                                existing
                            )
                        };
                        notice(ui, Tone::Warning, None, &message);
                    } else if preview.duplicate_count > 0 {
                        notice(
                            ui,
                            Tone::Accent,
                            None,
                            tr(
                                lang,
                                "这条规则和出口已经存在，不会重复添加。",
                                "This rule and egress already exist; no duplicate will be added.",
                            ),
                        );
                    } else if preview.invalid_count > 0 {
                        let message = preview
                            .items
                            .first()
                            .map(|item| item.message.clone())
                            .unwrap_or_default();
                        notice(ui, Tone::Danger, None, &message);
                    }
                }
                ui.row().w_fill().justify_end().gap(8).pt(6).children(|ui| {
                    if ui
                        .button(tr(lang, "取消", "Cancel"))
                        .outline()
                        .disabled(quick.saving)
                        .clicked()
                    {
                        close = true;
                    }
                    let conflict = quick
                        .preview
                        .as_ref()
                        .map(|preview| preview.conflict_count > 0)
                        .unwrap_or(false);
                    let invalid = quick
                        .preview
                        .as_ref()
                        .map(|preview| preview.invalid_count > 0)
                        .unwrap_or(false);
                    let duplicate = quick
                        .preview
                        .as_ref()
                        .map(|preview| preview.duplicate_count > 0)
                        .unwrap_or(false);
                    let label = if conflict {
                        tr(lang, "更新规则", "Update rule")
                    } else {
                        tr(lang, "添加规则", "Add rule")
                    };
                    if ui
                        .button(label)
                        .primary()
                        .icon(IconName::Plus)
                        .loading(quick.saving)
                        .disabled(
                            quick.loading
                                || quick.saving
                                || quick.outbound.is_empty()
                                || invalid
                                || duplicate,
                        )
                        .tooltip(tr(
                            lang,
                            "保存后热更新；已有连接保持原路径，新连接使用新规则。",
                            "Rules hot-reload on save; existing connections keep their path, new connections use the new rule.",
                        ))
                        .clicked()
                    {
                        save = true;
                    }
                });
            });
        });
        let dismissed = ui.dialog_dismissed(KEY);
        if dismissed {
            if !quick.saving {
                self.close_quick_rule();
            }
            return;
        }
        if close {
            self.close_quick_rule();
        } else if let Some(outbound) = preview_outbound {
            self.open_quick_rule_preview(&outbound);
        } else if save {
            self.save_quick_rule();
        }
    }
}
