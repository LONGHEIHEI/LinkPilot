//! Routing snapshot loading, validation, autosave and save pipeline.

use super::*;

impl UiApp {
    pub(crate) fn load_routing(&mut self, quiet: bool) {
        if !self.connected() {
            return;
        }
        let request = {
            let r = &mut self.routing_ui;
            r.load_request += 1;
            r.load_revision = r.edit_revision;
            r.load_quiet = quiet;
            if !quiet {
                r.loading = true;
            }
            r.load_request
        };
        self.routing_ui.routing_engine_request = Some(request);
        self.start_load(LoadKind::Engine);
        self.start_op(OpTag::RoutingMeta {
            request: Some(request),
            quiet,
        });
    }

    pub(crate) fn routing_meta_done(
        &mut self,
        request: Option<u64>,
        quiet: bool,
        result: Result<Value, IpcError>,
    ) {
        if let Some(request) = request {
            if request != self.routing_ui.load_request {
                return;
            }
            match decode_reply::<RoutingSnapshot>(result) {
                Ok(snapshot) => self.apply_routing_loaded(snapshot),
                Err(error) => {
                    self.routing_ui.loading = false;
                    self.routing_ui.load_quiet = false;
                    if !quiet {
                        let lang = self.lang;
                        self.push_toast(
                            format!(
                                "{} · {}",
                                tr(lang, "无法读取分流规则", "Unable to load routing rules"),
                                error
                            ),
                            ToastKind::Error,
                        );
                    }
                }
            }
            return;
        }
        match decode_reply::<RoutingSnapshot>(result) {
            Ok(snapshot) => {
                let r = &mut self.routing_ui;
                r.restart_required = snapshot.restart_required;
                r.restart_reason = snapshot.restart_reason.unwrap_or_default();
                r.outbounds = snapshot.outbounds;
            }
            Err(error) => {
                let lang = self.lang;
                self.push_toast(
                    format!(
                        "{} · {}",
                        tr(lang, "无法刷新生效状态", "Unable to refresh apply status"),
                        error
                    ),
                    ToastKind::Warning,
                );
            }
        }
    }

    pub(crate) fn apply_routing_loaded(&mut self, snapshot: RoutingSnapshot) {
        let quiet = self.routing_ui.load_quiet;
        let load_revision = self.routing_ui.load_revision;
        if quiet && load_revision != self.routing_ui.edit_revision {
            self.routing_ui.load_quiet = false;
            return;
        }
        let available: HashSet<String> = snapshot
            .outbounds
            .iter()
            .map(|item| item.id.clone())
            .collect();
        let previous = std::mem::take(&mut self.routing_ui.rules);
        let mut rules = pages::reconcile_routing_drafts(&snapshot.rules, previous);
        let lang = self.lang;
        for draft in &mut rules {
            if !draft.rule.disabled && !available.contains(&draft.rule.outbound) {
                let raw = draft.rule.outbound.trim_start_matches("nic_");
                draft.error = Some(
                    tr(
                        lang,
                        "出口 {raw} 未启用或当前不可用",
                        "Outbound {raw} is disabled or unavailable",
                    )
                    .replace("{raw}", raw),
                );
            }
        }
        let r = &mut self.routing_ui;
        r.rules = rules;
        r.outbounds = snapshot.outbounds;
        r.match_order = pages::normalize_match_order(&snapshot.match_order);
        r.restart_required = snapshot.restart_required;
        r.restart_reason = snapshot.restart_reason.unwrap_or_default();
        r.backend_revision = Some(snapshot.revision);
        r.pending_save = false;
        r.saved_at = local_hm();
        r.loaded = true;
        r.loading = false;
        r.load_quiet = false;
        self.routing_tools_ui.baseline = Some(Self::routing_tools_baseline_from_drafts(
            &self.routing_ui.rules,
            &self.routing_ui.match_order,
        ));
        self.routing_tools_drafts_changed();
    }

    pub(crate) fn apply_routing_engine(&mut self, engine: &EngineSnapshot) {
        let r = &mut self.routing_ui;
        r.engine_phase = engine.phase.clone();
        r.engine_mode = engine.mode.clone();
    }

    /// True when the engine is actively running TUN (including degraded) and
    /// therefore has a loaded sing-box configuration.
    pub(crate) fn engine_tun_running(&self) -> bool {
        let phase = self.engine_phase().trim();
        if phase != "running" && phase != "degraded" {
            return false;
        }
        let mode = self
            .engine
            .as_ref()
            .map(|engine| engine.mode.trim())
            .filter(|mode| !mode.is_empty())
            .unwrap_or_else(|| self.routing_ui.engine_mode.trim());
        mode.eq_ignore_ascii_case("tun")
    }

    /// Returns the backend restart reason when a running TUN has a pending
    /// DNS configuration change that requires a restart to take effect.
    pub(crate) fn dns_tun_restart_reason(&self) -> Option<&str> {
        if !self.engine_tun_running() || !self.routing_ui.restart_required {
            return None;
        }
        let reason = self.routing_ui.restart_reason.trim();
        if matches!(
            reason,
            "dns_mode_changed"
                | "dns_policy_changed"
                | "dns_egress_changed"
                | "dns_domain_rules_changed"
                | "dns_rewrites_changed"
                | "enable_fakeip"
        ) {
            Some(reason)
        } else {
            None
        }
    }

    pub(crate) fn routing_other_rules(&self, exclude_id: &str) -> Vec<RoutingRule> {
        self.routing_ui
            .rules
            .iter()
            .filter(|draft| draft.id != exclude_id)
            .map(|draft| pages::serialize_routing_rule(&draft.rule))
            .collect()
    }

    pub(crate) fn routing_apply_rules(&mut self, rules: Vec<DraftRoutingRule>, mark_dirty: bool) {
        self.routing_ui.rules = rules;
        if mark_dirty {
            self.routing_ui.edit_revision += 1;
            self.routing_ui.pending_save = true;
            self.schedule_routing_autosave();
        }
        self.routing_tools_drafts_changed();
    }

    pub(crate) fn schedule_routing_autosave(&mut self) {
        let r = &mut self.routing_ui;
        r.autosave_generation += 1;
        let generation = r.autosave_generation;
        if !r.loaded || !r.pending_save {
            return;
        }
        if r.rules
            .iter()
            .any(|draft| draft.validating || draft.error.is_some())
        {
            return;
        }
        self.start_timer(
            format!("routing-autosave|{generation}"),
            Duration::from_millis(700),
        );
    }

    pub(crate) fn routing_update_rule(&mut self, id: &str, patch: impl FnOnce(&mut RoutingRule)) {
        let token = {
            let r = &mut self.routing_ui;
            let Some(draft) = r.rules.iter_mut().find(|item| item.id == id) else {
                return;
            };
            patch(&mut draft.rule);
            draft.validating = true;
            draft.error = None;
            draft.dirty = true;
            let next = r.validation_sequences.get(id).copied().unwrap_or(0) + 1;
            r.validation_sequences.insert(id.to_string(), next);
            r.validation_tokens.insert(id.to_string(), next);
            r.edit_revision += 1;
            r.pending_save = true;
            next
        };
        self.schedule_routing_autosave();
        let key = format!("routing-validate|{id}|{token}");
        self.start_timer(key, Duration::from_millis(180));
        self.routing_tools_drafts_changed();
    }

    pub(crate) fn routing_validate_draft(&mut self, id: &str, token: u64) {
        if self.routing_ui.validation_tokens.get(id).copied() != Some(token) {
            return;
        }
        let Some(draft) = self
            .routing_ui
            .rules
            .iter()
            .find(|item| item.id == id)
            .cloned()
        else {
            return;
        };
        let sequence = {
            let r = &mut self.routing_ui;
            let next = r.validation_sequences.get(id).copied().unwrap_or(0) + 1;
            r.validation_sequences.insert(id.to_string(), next);
            next
        };
        let lang = self.lang;
        if let Some(message) = pages::routing_priority_error(lang, draft.rule.priority) {
            if self.routing_ui.validation_sequences.get(id).copied() == Some(sequence) {
                if let Some(item) = self.routing_ui.rules.iter_mut().find(|item| item.id == id) {
                    item.validating = false;
                    item.error = Some(message);
                    item.dirty = true;
                }
                self.schedule_routing_autosave();
            }
            return;
        }
        let existing = self.routing_other_rules(id);
        self.start_op(OpTag::RoutingValidate {
            rule: draft.rule,
            existing,
            draft_id: id.to_string(),
            sequence,
            is_new: false,
        });
    }

    pub(crate) fn routing_validation_done(
        &mut self,
        draft_id: String,
        sequence: u64,
        is_new: bool,
        result: Result<Value, IpcError>,
    ) {
        let lang = self.lang;
        if is_new {
            let expected = self.routing_ui.add_sequence;
            let candidate = self.routing_ui.add_candidate.take();
            self.routing_ui.add_pending = false;
            if sequence != expected {
                return;
            }
            match result {
                Ok(value) => {
                    let valid = value.get("valid").and_then(Value::as_bool).unwrap_or(false);
                    let duplicate = value
                        .get("duplicate")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let message = value
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    if !valid {
                        let title = if duplicate {
                            tr(lang, "规则已存在", "Rule already exists")
                        } else {
                            tr(lang, "规则格式无效", "Invalid rule format")
                        };
                        let detail = if message.is_empty() {
                            tr(lang, "请检查匹配值", "Check the match value").to_string()
                        } else {
                            message.to_string()
                        };
                        self.push_toast(format!("{} · {}", title, detail), ToastKind::Error);
                        return;
                    }
                    let Some(mut draft) = candidate else {
                        return;
                    };
                    if let Some(patch) = value.get("rule") {
                        pages::apply_routing_rule_patch(&mut draft.rule, patch);
                    }
                    draft.validating = false;
                    draft.error = None;
                    draft.dirty = true;
                    let mut next = self.routing_ui.rules.clone();
                    next.push(draft);
                    let add_value = self.routing_ui.add_value.clone();
                    self.routing_apply_rules(next, true);
                    if self.routing_ui.new_value == add_value {
                        self.routing_ui.new_value.clear();
                    }
                }
                Err(error) => {
                    let detail = error;
                    self.push_toast(
                        format!(
                            "{} · {}",
                            tr(lang, "添加规则失败", "Unable to add rule"),
                            detail
                        ),
                        ToastKind::Error,
                    );
                }
            }
            return;
        }
        if self.routing_ui.validation_sequences.get(&draft_id).copied() != Some(sequence) {
            return;
        }
        match result {
            Ok(value) => {
                let valid = value.get("valid").and_then(Value::as_bool).unwrap_or(false);
                let message = value
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let patch = value.get("rule").cloned();
                if let Some(item) = self
                    .routing_ui
                    .rules
                    .iter_mut()
                    .find(|item| item.id == draft_id)
                {
                    if let Some(patch) = patch.as_ref() {
                        pages::apply_routing_rule_patch(&mut item.rule, patch);
                    }
                    item.validating = false;
                    item.error = if valid || message.is_empty() {
                        None
                    } else {
                        Some(message)
                    };
                    item.dirty = true;
                }
            }
            Err(error) => {
                let detail = error;
                if let Some(item) = self
                    .routing_ui
                    .rules
                    .iter_mut()
                    .find(|item| item.id == draft_id)
                {
                    item.validating = false;
                    item.error = Some(detail.to_string());
                    item.dirty = true;
                }
            }
        }
        self.schedule_routing_autosave();
        self.routing_tools_drafts_changed();
    }

    pub(crate) fn routing_request_save(&mut self, kind: RoutingSaveKind) {
        let show_toast = matches!(kind, RoutingSaveKind::Manual { show_toast: true });
        if show_toast {
            self.routing_ui.autosave_generation += 1;
        }
        let lang = self.lang;
        if let Some(invalid) = self.routing_ui.rules.iter().find(|draft| {
            draft.validating || draft.error.is_some() || draft.rule.value.trim().is_empty()
        }) {
            if show_toast {
                let title = tr(lang, "尚未保存", "Not saved");
                let detail = invalid.error.clone().unwrap_or_else(|| {
                    tr(
                        lang,
                        "请等待规则校验完成",
                        "Please wait for rule validation to finish",
                    )
                    .to_string()
                });
                self.push_toast(format!("{} · {}", title, detail), ToastKind::Error);
            }
            return;
        }
        if !self.connected() {
            return;
        }
        let rules = pages::serialize_routing_rules(&self.routing_ui.rules);
        let order_str = pages::normalize_match_order_str(&self.routing_ui.match_order);
        let order: Vec<String> = order_str.split(',').map(str::to_string).collect();
        let edit_revision = self.routing_ui.edit_revision;
        let submitted = self.routing_ui.rules.clone();
        self.routing_ui.submitted_revision = edit_revision;
        self.routing_enqueue_save(rules, order, submitted, edit_revision, kind, show_toast);
    }

    pub(crate) fn routing_enqueue_save(
        &mut self,
        rules: Vec<RoutingRule>,
        order: Vec<String>,
        submitted: Vec<DraftRoutingRule>,
        submitted_edit_revision: u64,
        kind: RoutingSaveKind,
        show_toast: bool,
    ) {
        let revision = {
            let r = &mut self.routing_ui;
            r.save_counter += 1;
            r.saving = true;
            r.save_counter
        };
        let job = RoutingSaveJob {
            rules,
            order,
            submitted,
            submitted_edit_revision,
            revision,
            kind,
            show_toast,
        };
        if self.routing_ui.save_active.is_some() {
            self.routing_ui.save_pending = Some(job);
            return;
        }
        let tag = OpTag::RoutingSave {
            rules: job.rules.clone(),
            order: job.order.clone(),
            revision: self
                .routing_ui
                .backend_revision
                .clone()
                .filter(|value| !value.is_empty()),
        };
        self.routing_ui.save_active = Some(job);
        self.start_op(tag);
    }

    pub(crate) fn routing_apply_message(&self, snapshot: &RoutingSnapshot) -> (String, ToastKind) {
        let lang = self.lang;
        let state = pages::routing_apply_state(
            snapshot,
            &self.routing_ui.engine_phase,
            &self.routing_ui.engine_mode,
        );
        let reason = snapshot.restart_reason.as_deref().unwrap_or("");
        match state {
            "hot_reloaded" => (
                tr(
                    lang,
                    "已有连接保持当前路径，新连接立即使用新规则。",
                    "Existing connections keep their current path; new connections use the updated rules immediately.",
                )
                .to_string(),
                ToastKind::Success,
            ),
            "restart_required" => {
                let message = if reason == "enable_fakeip" {
                    tr(
                        lang,
                        "规则已保存。请重启聚合以启用域名分流所需的 DNS 配置。",
                        "Rules were saved. Restart aggregation to enable the DNS configuration required for domain routing.",
                    )
                } else {
                    tr(
                        lang,
                        "规则已保存。请重启聚合以完整加载这项更改。",
                        "Rules were saved. Restart aggregation to load this change completely.",
                    )
                };
                (message.to_string(), ToastKind::Warning)
            }
            "inactive_mode" => (
                tr(
                    lang,
                    "规则已保存，但仅由 TUN 模式加载；当前系统代理流量不会切换出口。",
                    "Rules were saved but are loaded only in TUN mode; current system-proxy traffic will not switch egress.",
                )
                .to_string(),
                ToastKind::Warning,
            ),
            _ => (
                tr(
                    lang,
                    "规则已保存，将在下次启动 TUN 模式时生效。",
                    "Rules were saved and will take effect the next time TUN mode starts.",
                )
                .to_string(),
                ToastKind::Warning,
            ),
        }
    }
}
