//! Routing editor actions, batch preview, process picker and import/export handlers.

use super::*;

impl UiApp {
    pub(crate) fn routing_finish_save(&mut self, result: Result<Value, IpcError>) {
        let Some(job) = self.routing_ui.save_active.take() else {
            self.routing_ui.saving = false;
            return;
        };
        let is_current = job.revision == self.routing_ui.save_counter;
        let lang = self.lang;
        if is_current {
            match decode_reply::<RoutingSnapshot>(result) {
                Ok(snapshot) => {
                    self.routing_ui.backend_revision = Some(snapshot.revision.clone());
                    let edits_match = job.submitted_edit_revision == self.routing_ui.edit_revision;
                    if edits_match {
                        match &job.kind {
                            RoutingSaveKind::Manual { .. } => {
                                let reconciled = pages::reconcile_routing_drafts(
                                    &snapshot.rules,
                                    job.submitted.clone(),
                                );
                                let r = &mut self.routing_ui;
                                r.rules = reconciled;
                                r.outbounds = snapshot.outbounds.clone();
                                r.restart_required = snapshot.restart_required;
                                r.restart_reason =
                                    snapshot.restart_reason.clone().unwrap_or_default();
                                r.pending_save = false;
                                r.saved_at = local_hm();
                                if job.show_toast {
                                    let (message, tone) = self.routing_apply_message(&snapshot);
                                    self.push_toast(
                                        format!(
                                            "{} · {}",
                                            tr(lang, "规则已保存", "Rules saved"),
                                            message
                                        ),
                                        tone,
                                    );
                                }
                            }
                            RoutingSaveKind::Import { .. } => {
                                let reconciled = pages::reconcile_routing_drafts(
                                    &snapshot.rules,
                                    job.submitted.clone(),
                                );
                                let r = &mut self.routing_ui;
                                r.rules = reconciled;
                                r.outbounds = snapshot.outbounds.clone();
                                r.match_order = pages::normalize_match_order(&snapshot.match_order);
                                r.restart_required = snapshot.restart_required;
                                r.restart_reason =
                                    snapshot.restart_reason.clone().unwrap_or_default();
                                r.import_preview_open = false;
                                r.import_preview = None;
                                r.selected.clear();
                                r.pending_save = false;
                                let (message, tone) = self.routing_apply_message(&snapshot);
                                self.push_toast(
                                    format!(
                                        "{} · {}",
                                        tr(lang, "导入完成", "Import complete"),
                                        message
                                    ),
                                    tone,
                                );
                            }
                            RoutingSaveKind::Batch { batch_type, .. } => {
                                let reconciled = pages::reconcile_routing_drafts(
                                    &snapshot.rules,
                                    job.submitted.clone(),
                                );
                                let r = &mut self.routing_ui;
                                r.rules = reconciled;
                                r.outbounds = snapshot.outbounds.clone();
                                r.match_order = pages::normalize_match_order(&snapshot.match_order);
                                r.restart_required = snapshot.restart_required;
                                r.restart_reason =
                                    snapshot.restart_reason.clone().unwrap_or_default();
                                r.saved_at = local_hm();
                                r.pending_save = false;
                                r.selected.clear();
                                r.active_type = batch_type.clone();
                                r.batch_open = false;
                                r.batch_preview = None;
                                let (message, tone) = self.routing_apply_message(&snapshot);
                                self.push_toast(
                                    format!(
                                        "{} · {}",
                                        tr(lang, "批量添加完成", "Batch added"),
                                        message
                                    ),
                                    tone,
                                );
                            }
                        }
                        let reconciled_saved =
                            pages::reconcile_routing_drafts(&snapshot.rules, job.submitted.clone());
                        self.routing_tools_set_baseline_from_saved(
                            &reconciled_saved,
                            &snapshot.match_order,
                        );
                        self.routing_tools_drafts_changed();
                    }
                }
                Err(error) => {
                    let detail = error;
                    let edits_match = job.submitted_edit_revision == self.routing_ui.edit_revision;
                    match &job.kind {
                        RoutingSaveKind::Manual { .. } => {
                            self.push_toast(
                                format!("{} · {}", tr(lang, "保存失败", "Save failed"), detail),
                                ToastKind::Error,
                            );
                        }
                        RoutingSaveKind::Import {
                            previous,
                            previous_order,
                            ..
                        } => {
                            if edits_match {
                                self.routing_ui.match_order = previous_order.clone();
                                self.routing_apply_rules(previous.clone(), true);
                                self.push_toast(
                                    format!(
                                        "{} · {}",
                                        tr(lang, "导入失败", "Import failed"),
                                        detail
                                    ),
                                    ToastKind::Error,
                                );
                            }
                        }
                        RoutingSaveKind::Batch {
                            previous,
                            previous_order,
                            ..
                        } => {
                            if edits_match {
                                self.routing_ui.match_order = previous_order.clone();
                                self.routing_apply_rules(previous.clone(), true);
                                self.push_toast(
                                    format!(
                                        "{} · {}",
                                        tr(lang, "批量保存失败", "Batch save failed"),
                                        detail
                                    ),
                                    ToastKind::Error,
                                );
                            }
                        }
                    }
                }
            }
            if matches!(job.kind, RoutingSaveKind::Batch { .. }) {
                self.routing_ui.batch_applying = false;
            }
        } else if let Ok(snapshot) = decode_reply::<RoutingSnapshot>(result) {
            self.routing_ui.backend_revision = Some(snapshot.revision);
        }
        if let Some(next) = self.routing_ui.save_pending.take() {
            let revision = self
                .routing_ui
                .backend_revision
                .clone()
                .filter(|value| !value.is_empty());
            let tag = OpTag::RoutingSave {
                rules: next.rules.clone(),
                order: next.order.clone(),
                revision,
            };
            self.routing_ui.save_active = Some(next);
            self.routing_ui.saving = true;
            self.start_op(tag);
        } else if is_current {
            self.routing_ui.saving = false;
        }
    }

    pub(crate) fn routing_add_rule_from(&mut self, value: String, match_type: &str) {
        if self.routing_ui.add_pending {
            return;
        }
        let rule = RoutingRule {
            match_type: match_type.to_string(),
            value: value.clone(),
            outbound: self.routing_ui.new_outbound.clone(),
            disabled: false,
            priority: 0,
        };
        let id = pages::new_routing_draft_id();
        let candidate = DraftRoutingRule {
            id: id.clone(),
            rule: rule.clone(),
            validating: true,
            error: None,
            dirty: true,
        };
        let existing = pages::serialize_routing_rules(&self.routing_ui.rules);
        let sequence = self.routing_ui.add_sequence + 1;
        {
            let r = &mut self.routing_ui;
            r.add_sequence = sequence;
            r.add_pending = true;
            r.add_id = id.clone();
            r.add_value = value;
            r.add_outbound = r.new_outbound.clone();
            r.add_candidate = Some(candidate);
        }
        self.start_op(OpTag::RoutingValidate {
            rule,
            existing,
            draft_id: id,
            sequence,
            is_new: true,
        });
    }

    pub(crate) fn routing_add_rule(&mut self) {
        let value = self.routing_ui.new_value.clone();
        let match_type = self.routing_ui.active_type.clone();
        self.routing_add_rule_from(value, &match_type);
    }

    pub(crate) fn routing_set_match_order(&mut self, order: &str) {
        let normalized = pages::normalize_match_order_str(order);
        let kinds: Vec<String> = normalized.split(',').map(str::to_string).collect();
        {
            let r = &mut self.routing_ui;
            r.match_order = normalized;
            for draft in &mut r.rules {
                let index = kinds
                    .iter()
                    .position(|kind| kind == &draft.rule.match_type)
                    .map(|index| index as i32)
                    .unwrap_or(-1);
                draft.rule.priority = 2 - index;
            }
            r.edit_revision += 1;
            r.pending_save = true;
        }
        self.schedule_routing_autosave();
        self.routing_tools_drafts_changed();
        self.routing_request_save(RoutingSaveKind::Manual { show_toast: true });
    }

    pub(crate) fn routing_save_manual(&mut self) {
        self.routing_request_save(RoutingSaveKind::Manual { show_toast: true });
    }

    pub(crate) fn routing_reload(&mut self) {
        if self.routing_ui.saving || self.routing_ui.loading {
            return;
        }
        if self.routing_ui.pending_save {
            self.routing_ui.reload_open = true;
        } else {
            self.load_routing(false);
        }
    }

    pub(crate) fn routing_delete_selected(&mut self) {
        let ids: HashSet<String> = self.routing_ui.selected.clone();
        for id in &ids {
            self.routing_ui.validation_tokens.remove(id);
        }
        let next: Vec<DraftRoutingRule> = self
            .routing_ui
            .rules
            .iter()
            .filter(|draft| !ids.contains(&draft.id))
            .cloned()
            .map(|mut draft| {
                draft.dirty = true;
                draft
            })
            .collect();
        self.routing_ui.selected.clear();
        self.routing_ui.delete_open = false;
        self.routing_apply_rules(next, true);
    }

    pub(crate) fn routing_open_batch(&mut self) {
        let r = &mut self.routing_ui;
        r.batch_type = r.active_type.clone();
        r.batch_outbound = r.new_outbound.clone();
        r.batch_text.clear();
        r.batch_preview = None;
        r.replace_batch_conflicts = false;
        r.batch_checking = false;
        r.batch_request += 1;
        r.batch_open = true;
    }

    pub(crate) fn routing_preview_batch(&mut self) {
        let lang = self.lang;
        let match_type = self.routing_ui.batch_type.clone();
        let outbound = self.routing_ui.batch_outbound.clone();
        let values = pages::parse_routing_batch_values(&self.routing_ui.batch_text, &match_type);
        if values.is_empty() {
            self.push_toast(
                format!(
                    "{} · {}",
                    tr(lang, "没有可检查的内容", "Nothing to check"),
                    tr(
                        lang,
                        "请先输入至少一个匹配值。",
                        "Enter at least one match value."
                    )
                ),
                ToastKind::Error,
            );
            return;
        }
        if values.len() > pages::ROUTING_BATCH_MAX_VALUES {
            let detail = tr(
                lang,
                "单次最多添加 {max} 条，当前识别到 {count} 条。",
                "A batch can contain up to {max} values; {count} were found.",
            )
            .replace("{max}", &pages::ROUTING_BATCH_MAX_VALUES.to_string())
            .replace("{count}", &values.len().to_string());
            self.push_toast(
                format!(
                    "{} · {}",
                    tr(lang, "批量内容过多", "Batch is too large"),
                    detail
                ),
                ToastKind::Error,
            );
            return;
        }
        let existing = pages::serialize_routing_rules(&self.routing_ui.rules);
        let request = {
            let r = &mut self.routing_ui;
            r.batch_request += 1;
            r.batch_checking = true;
            r.batch_request
        };
        self.start_op(OpTag::RoutingPreviewBatch {
            match_type,
            values,
            outbound,
            existing,
            request,
        });
    }

    pub(crate) fn routing_confirm_batch(&mut self) {
        let lang = self.lang;
        let Some(preview) = self.routing_ui.batch_preview.clone() else {
            return;
        };
        if preview.invalid_count > 0 {
            return;
        }
        let replace_conflicts = self.routing_ui.replace_batch_conflicts;
        let accepted = preview
            .items
            .iter()
            .filter(|item| item.status == "add" || (replace_conflicts && item.status == "conflict"))
            .count();
        if accepted == 0 {
            self.push_toast(
                format!(
                    "{} · {}",
                    tr(lang, "没有需要添加的规则", "No rules to add"),
                    tr(
                        lang,
                        "输入内容均已存在或被跳过。",
                        "All values already exist or were skipped."
                    )
                ),
                ToastKind::Warning,
            );
            return;
        }
        if let Some(invalid) = self.routing_ui.rules.iter().find(|draft| {
            draft.validating || draft.error.is_some() || draft.rule.value.trim().is_empty()
        }) {
            let detail = invalid.error.clone().unwrap_or_else(|| {
                tr(
                    lang,
                    "请先完成当前列表中的规则校验。",
                    "Finish validating the current rules first.",
                )
                .to_string()
            });
            self.push_toast(
                format!(
                    "{} · {}",
                    tr(lang, "暂时不能批量保存", "Cannot save the batch yet"),
                    detail
                ),
                ToastKind::Error,
            );
            return;
        }
        if !self.connected() {
            return;
        }
        self.routing_ui.autosave_generation += 1;
        let previous = self.routing_ui.rules.clone();
        let next = pages::routing_batch_merge(&previous, &preview, replace_conflicts);
        let batch_type = self.routing_ui.batch_type.clone();
        self.routing_apply_rules(next.clone(), true);
        self.routing_ui.pending_save = false;
        self.routing_ui.autosave_generation += 1;
        let edit_revision = self.routing_ui.edit_revision;
        let rules = pages::serialize_routing_rules(&next);
        let order_str = pages::normalize_match_order_str(&self.routing_ui.match_order);
        let order: Vec<String> = order_str.split(',').map(str::to_string).collect();
        let previous_order = order_str.clone();
        self.routing_ui.batch_applying = true;
        self.routing_enqueue_save(
            rules,
            order,
            next,
            edit_revision,
            RoutingSaveKind::Batch {
                previous,
                previous_order,
                batch_type,
            },
            false,
        );
    }

    pub(crate) fn routing_disable_unavailable(&mut self) {
        if self.routing_ui.loading || self.routing_ui.checking_outbounds {
            return;
        }
        self.routing_ui.checking_outbounds = true;
        self.start_op(OpTag::RoutingCheckOutbounds);
    }

    pub(crate) fn routing_check_outbounds_done(&mut self, result: Result<Value, IpcError>) {
        self.routing_ui.checking_outbounds = false;
        let lang = self.lang;
        match decode_reply::<RoutingSnapshot>(result) {
            Ok(snapshot) => {
                self.routing_ui.outbounds = snapshot.outbounds.clone();
                let available: HashSet<String> = snapshot
                    .outbounds
                    .iter()
                    .map(|item| item.id.clone())
                    .collect();
                let targets: Vec<String> = self
                    .routing_ui
                    .rules
                    .iter()
                    .filter(|draft| {
                        !draft.rule.disabled
                            && draft.rule.outbound.starts_with("nic_")
                            && !available.contains(&draft.rule.outbound)
                    })
                    .map(|draft| draft.id.clone())
                    .collect();
                let count = targets.len();
                for id in targets {
                    self.routing_update_rule(&id, |rule| rule.disabled = true);
                }
                let detail = if count > 0 {
                    tr(
                        lang,
                        "已禁用 {count} 条失效出口规则，校验完成后自动保存。可随时重新启用。",
                        "Disabled {count} unavailable-egress rules; changes save after validation. You can enable them again.",
                    )
                    .replace("{count}", &count.to_string())
                } else {
                    tr(
                        lang,
                        "没有需要禁用的失效出口规则。",
                        "No unavailable-egress rules need disabling.",
                    )
                    .to_string()
                };
                self.push_toast(
                    format!(
                        "{} · {}",
                        tr(lang, "出口检查完成", "Egress check complete"),
                        detail
                    ),
                    ToastKind::Warning,
                );
            }
            Err(error) => {
                self.push_toast(
                    format!(
                        "{} · {}",
                        tr(lang, "出口检查失败", "Egress check failed"),
                        error
                    ),
                    ToastKind::Error,
                );
            }
        }
    }

    pub(crate) fn routing_open_processes(&mut self) {
        let r = &mut self.routing_ui;
        r.process_open = true;
        r.process_loading = true;
        r.process_search.clear();
        self.start_op(OpTag::RoutingListProcessChoices);
    }

    pub(crate) fn routing_processes_done(&mut self, result: Result<Value, IpcError>) {
        self.routing_ui.process_loading = false;
        let lang = self.lang;
        match decode_reply::<Vec<RunningProcess>>(result) {
            Ok(processes) => self.routing_ui.processes = processes,
            Err(error) => {
                self.routing_ui.processes.clear();
                self.push_toast(
                    format!(
                        "{} · {}",
                        tr(lang, "无法读取进程", "Unable to list processes"),
                        error
                    ),
                    ToastKind::Error,
                );
            }
        }
    }

    pub(crate) fn routing_choose_process_value(&mut self, name: &str) {
        self.routing_ui.new_value = name.to_string();
    }

    pub(crate) fn routing_add_process(&mut self, name: String) {
        self.routing_ui.active_type = "process".into();
        self.routing_ui.process_open = false;
        self.routing_add_rule_from(name, "process");
    }

    pub(crate) fn routing_start_import(&mut self, path: &str) {
        let path = path.trim();
        if path.is_empty() || self.routing_ui.import_pending {
            return;
        }
        self.routing_ui.import_pending = true;
        self.start_op(OpTag::RoutingImport {
            path: path.to_string(),
        });
    }

    pub(crate) fn routing_confirm_import(&mut self) {
        let Some(preview) = self.routing_ui.import_preview.clone() else {
            return;
        };
        if !self.connected() {
            return;
        }
        self.routing_ui.autosave_generation += 1;
        let previous = self.routing_ui.rules.clone();
        let imported = pages::make_routing_drafts(&preview.rules);
        self.routing_apply_rules(imported.clone(), true);
        self.routing_ui.pending_save = false;
        self.routing_ui.autosave_generation += 1;
        let edit_revision = self.routing_ui.edit_revision;
        let rules = preview.rules.clone();
        let order_str = pages::normalize_match_order(&preview.match_order);
        let order: Vec<String> = order_str.split(',').map(str::to_string).collect();
        let previous_order = pages::normalize_match_order_str(&self.routing_ui.match_order);
        self.routing_enqueue_save(
            rules,
            order,
            imported.clone(),
            edit_revision,
            RoutingSaveKind::Import {
                previous,
                previous_order,
            },
            false,
        );
    }

    pub(crate) fn routing_start_export(&mut self, path: &str) {
        let path = path.trim();
        if path.is_empty() || self.routing_ui.export_pending {
            return;
        }
        if !self.connected() {
            return;
        }
        self.routing_ui.export_pending = true;
        let rules = pages::serialize_routing_rules(&self.routing_ui.rules);
        let order_str = pages::normalize_match_order_str(&self.routing_ui.match_order);
        let order: Vec<String> = order_str.split(',').map(str::to_string).collect();
        self.start_op(OpTag::RoutingExport {
            rules,
            order,
            path: path.to_string(),
        });
    }
}
