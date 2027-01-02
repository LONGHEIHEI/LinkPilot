//! Channel polling, timer/reply handling and backend event application.

use super::*;

impl UiApp {
    pub(crate) fn poll_messages(&mut self) {
        while let Ok(message) = self.rx.try_recv() {
            self.handle_message(message);
        }
    }

    pub(crate) fn handle_message(&mut self, message: Msg) {
        match message {
            Msg::Reply {
                kind,
                elapsed_ms,
                result,
            } => self.handle_reply(kind, elapsed_ms, result),
            Msg::Done {
                tag,
                elapsed_ms,
                result,
            } => {
                let _ = elapsed_ms;
                self.mutating = self.mutating.saturating_sub(1);
                if tag.engine_busy().is_some() {
                    self.engine_busy = None;
                }
                self.handle_done(tag, result);
            }
            Msg::Event(event) => self.handle_event(event),
            Msg::Timer(key) => self.handle_timer(key),
            Msg::Closed { code, stderr_tail } => {
                if self.backend_closed.is_none() {
                    let mut text = format!(
                        "{} (code {})",
                        tr(self.lang, "后端已退出", "Backend exited"),
                        code.map(|value| value.to_string())
                            .unwrap_or_else(|| "?".into())
                    );
                    if !stderr_tail.is_empty() {
                        text.push_str(" · stderr: ");
                        text.push_str(&truncate_chars(
                            &stderr_tail.replace(['\r', '\n'], " "),
                            240,
                        ));
                    }
                    self.backend_closed = Some(text.clone());
                    self.queue.clear();
                    self.mutating = 0;
                    self.engine_busy = None;
                    self.overview_poll.cancel();
                    self.push_toast(text, ToastKind::Error);
                }
            }
        }
    }

    pub(crate) fn handle_timer(&mut self, key: String) {
        let mut parts = key.split('|');
        match parts.next() {
            Some("routing-validate") => {
                let Some(id) = parts.next() else { return };
                let Some(token) = parts.next().and_then(|value| value.parse::<u64>().ok()) else {
                    return;
                };
                self.routing_validate_draft(id, token);
            }
            Some("routing-autosave") => {
                let Some(generation) = parts.next().and_then(|value| value.parse::<u64>().ok())
                else {
                    return;
                };
                if generation != self.routing_ui.autosave_generation {
                    return;
                }
                if !self.routing_ui.loaded || !self.routing_ui.pending_save {
                    return;
                }
                if (self.routing_ui.save_active.is_some() || self.routing_ui.save_pending.is_some())
                    && self.routing_ui.submitted_revision == self.routing_ui.edit_revision
                {
                    return;
                }
                self.routing_request_save(RoutingSaveKind::Manual { show_toast: false });
            }
            Some("routing-tools-drafts") => {
                let Some(generation) = parts.next().and_then(|value| value.parse::<u64>().ok())
                else {
                    return;
                };
                if generation != self.routing_tools_ui.drafts_generation {
                    return;
                }
                self.routing_tools_refresh_drafts();
            }
            Some("routing-tools-simulate") => {
                let Some(generation) = parts.next().and_then(|value| value.parse::<u64>().ok())
                else {
                    return;
                };
                if generation != self.routing_tools_ui.sim_generation {
                    return;
                }
                self.routing_tools_run_simulation();
            }
            Some("rulesets-entries") => {
                let Some(seq) = parts.next().and_then(|value| value.parse::<u64>().ok()) else {
                    return;
                };
                if seq != self.rulesets_ui.entries_seq || self.rulesets_ui.selected_id.is_empty() {
                    return;
                }
                let id = self.rulesets_ui.selected_id.clone();
                self.start_op(OpTag::RuleSetsEntries {
                    id,
                    query: self.rulesets_ui.query.clone(),
                    offset: self.rulesets_ui.page.saturating_mul(100),
                    limit: 100,
                    seq,
                });
            }
            Some("connections-poll") => {
                let Some(generation) = parts.next().and_then(|value| value.parse::<u64>().ok())
                else {
                    return;
                };
                if generation != self.connections_ui.poll_generation {
                    return;
                }
                if self.window_activity().is_paused() {
                    return;
                }
                if self.page == Page::Connections && self.connections_ui.live && self.connected() {
                    self.load_connections(false);
                } else if self.page == Page::Traffic && self.connected() {
                    self.load_traffic_stats(false);
                    self.start_load(LoadKind::Engine);
                }
            }
            Some("dns-records-poll") => {
                let Some(generation) = parts.next().and_then(|value| value.parse::<u64>().ok())
                else {
                    return;
                };
                if generation != self.dns_records_ui.poll_generation {
                    return;
                }
                if self.window_activity().is_paused() {
                    return;
                }
                if self.page == Page::Dns && self.connected() {
                    if self.dns_records_ui.clearing {
                        self.dns_records_schedule_poll();
                    } else {
                        self.load_dns_records(false);
                    }
                }
            }
            Some("overview-poll") => {
                let Some(generation) = parts.next().and_then(|value| value.parse::<u64>().ok())
                else {
                    return;
                };
                self.overview_poll_tick(generation);
            }
            _ => {}
        }
    }

    pub(crate) fn handle_reply(
        &mut self,
        kind: LoadKind,
        _elapsed_ms: u64,
        result: Result<Value, IpcError>,
    ) {
        self.inflight.remove(&kind);
        match kind {
            LoadKind::Settings => match decode_reply::<SettingsSnapshot>(result) {
                Ok(snapshot) => self.apply_settings_snapshot(snapshot),
                Err(error) => {
                    self.settings = None;
                    self.settings_err = Some(error);
                }
            },
            LoadKind::Autostart => match decode_reply::<AutostartStatus>(result) {
                Ok(status) => {
                    self.autostart = Some(status);
                    self.autostart_err = None;
                }
                Err(error) => {
                    self.autostart = None;
                    self.autostart_err = Some(error);
                }
            },
            LoadKind::Engine => {
                match result {
                    Ok(value) => match serde_json::from_value::<EngineSnapshot>(value) {
                        Ok(snapshot) => {
                            if self.routing_ui.routing_engine_request.is_none()
                                || self.routing_ui.routing_engine_request
                                    == Some(self.routing_ui.load_request)
                            {
                                self.apply_routing_engine(&snapshot);
                            }
                            self.routing_ui.routing_engine_request = None;
                            self.engine = Some(snapshot);
                            self.engine_err = None;
                            self.engine_unavailable = false;
                            self.sync_scheduling_from_persisted();
                        }
                        Err(error) => {
                            self.engine = None;
                            self.engine_unavailable = false;
                            self.engine_err = Some(format!("decode engine.snapshot: {error}"));
                        }
                    },
                    Err(error) => {
                        self.engine = None;
                        self.engine_unavailable = error.is_engine_unavailable();
                        self.engine_err = Some(describe_error(&error));
                    }
                }
                self.overview_schedule_poll();
            }
            LoadKind::Tray => match decode_reply::<TraySnapshot>(result) {
                Ok(tray) => {
                    self.tray_status = Some(tray);
                }
                Err(_) => {
                    self.tray_status = None;
                }
            },
            LoadKind::Adapters => match decode_reply::<Vec<AdapterView>>(result) {
                Ok(adapters) => {
                    if self.adopt_adapters_snapshot(adapters) {
                        for adapter in &self.adapters {
                            if adapter.selected {
                                self.diag_selected.insert(adapter.id.clone());
                            }
                        }
                        if self.mtu_adapter_id.is_empty() {
                            let visible = visible_adapters(
                                &self.adapters,
                                self.hide_virtual_adapters_enabled(),
                            );
                            if let Some(first) = visible
                                .iter()
                                .find(|item| item.selected)
                                .or_else(|| visible.first())
                            {
                                self.mtu_adapter_id = first.id.clone();
                            }
                        }
                    }
                }
                Err(error) => self.handle_adapters_load_error(error),
            },
            LoadKind::Connections => {
                let ui = &mut self.connections_ui;
                ui.request_active = false;
                ui.loading = false;
                ui.refreshing = false;
                match decode_reply::<ConnectionListSnapshot>(result) {
                    Ok(snapshot) => {
                        ui.snapshot = snapshot;
                        ui.has_snapshot = true;
                        ui.load_error = false;
                        ui.load_error_detail.clear();
                        ui.load_error_announced = false;
                    }
                    Err(error) => {
                        ui.load_error = true;
                        ui.load_error_detail = error.clone();
                        let announce = !ui.load_error_announced;
                        ui.load_error_announced = true;
                        if announce {
                            let lang = self.lang;
                            self.push_toast(
                                format!(
                                    "{} · {}",
                                    tr(
                                        lang,
                                        "无法读取活动连接",
                                        "Unable to load active connections"
                                    ),
                                    error,
                                ),
                                ToastKind::Error,
                            );
                        }
                    }
                }
                self.connections_schedule_poll();
            }
            LoadKind::TrafficStats => {
                let mut announce_error = None;
                {
                    let ui = &mut self.connections_ui.stats;
                    ui.request_active = false;
                    ui.loading = false;
                    ui.refreshing = false;
                    match decode_reply::<TrafficStatsSnapshot>(result) {
                        Ok(snapshot) => {
                            ui.snapshot = snapshot;
                            ui.has_snapshot = true;
                            ui.error.clear();
                            ui.error_announced = false;
                        }
                        Err(error) => {
                            ui.error = error.clone();
                            if !ui.error_announced {
                                ui.error_announced = true;
                                announce_error = Some(error);
                            }
                        }
                    }
                }
                if let Some(error) = announce_error {
                    let lang = self.lang;
                    self.push_toast(
                        format!(
                            "{} · {}",
                            tr(
                                lang,
                                "无法读取流量统计",
                                "Unable to load traffic statistics"
                            ),
                            error,
                        ),
                        ToastKind::Error,
                    );
                }
                self.connections_schedule_poll();
            }
            LoadKind::DnsRecords => {
                let discard = self.dns_records_ui.discard_next_reply;
                self.dns_records_ui.discard_next_reply = false;
                let history_query = self.dns_history_query.clone();
                let history_type = self.dns_history_type;
                let history_outcome = self.dns_history_outcome;
                let mut announce_error = None;
                let mut clamped_reload = false;
                {
                    let ui = &mut self.dns_records_ui;
                    ui.request_active = false;
                    ui.loading = false;
                    ui.refreshing = false;
                    if !discard {
                        match decode_reply::<DNSRecordsSnapshot>(result) {
                            Ok(snapshot) => {
                                let page_info = dns_records_page_info(
                                    &snapshot,
                                    ui.page,
                                    design::DNS_RECORDS_PAGE_SIZE,
                                    &history_query,
                                    history_type,
                                    history_outcome,
                                );
                                if page_info.page != ui.page {
                                    ui.page = page_info.page;
                                    clamped_reload = true;
                                }
                                ui.snapshot = snapshot;
                                ui.has_snapshot = true;
                                ui.load_error.clear();
                                ui.load_error_announced = false;
                            }
                            Err(error) => {
                                ui.load_error = error.clone();
                                if !ui.load_error_announced {
                                    ui.load_error_announced = true;
                                    announce_error = Some(error);
                                }
                            }
                        }
                    }
                }
                if let Some(error) = announce_error {
                    let lang = self.lang;
                    self.push_toast(
                        format!(
                            "{} · {}",
                            tr(
                                lang,
                                "无法读取 DNS 解析记录",
                                "Unable to load DNS resolution history"
                            ),
                            error,
                        ),
                        ToastKind::Error,
                    );
                }
                if discard || clamped_reload {
                    self.load_dns_records(false);
                } else {
                    self.dns_records_schedule_poll();
                }
            }
            LoadKind::DnsStatus => {
                let mut announce_error = None;
                {
                    let ui = &mut self.dns_status_ui;
                    ui.request_active = false;
                    ui.loading = false;
                    ui.refreshing = false;
                    match decode_reply::<DNSStatusSnapshot>(result) {
                        Ok(snapshot) => {
                            ui.snapshot = snapshot;
                            ui.has_snapshot = true;
                            ui.error.clear();
                            ui.error_announced = false;
                        }
                        Err(error) => {
                            ui.error = error.clone();
                            if !ui.error_announced {
                                ui.error_announced = true;
                                announce_error = Some(error);
                            }
                        }
                    }
                }
                if announce_error.is_some() {
                    let lang = self.lang;
                    self.push_toast(
                        tr(
                            lang,
                            "无法读取 DNS 观测，请重试",
                            "Unable to load DNS observability; try again",
                        )
                        .to_string(),
                        ToastKind::Error,
                    );
                }
            }
            LoadKind::Blocked => match decode_reply::<BlockedDomainSnapshot>(result) {
                Ok(snapshot) => {
                    self.blocked = Some(snapshot);
                    self.blocked_err = None;
                }
                Err(error) => {
                    self.blocked = None;
                    self.blocked_err = Some(error);
                }
            },
            LoadKind::Routing => {
                self.routing_ui.loading = false;
                match decode_reply::<RoutingSnapshot>(result) {
                    Ok(snapshot) => self.apply_routing_loaded(snapshot),
                    Err(error) => {
                        let quiet = self.routing_ui.load_quiet;
                        self.routing_ui.load_quiet = false;
                        if !quiet {
                            let lang = self.lang;
                            self.push_toast(
                                format!(
                                    "{} · {}",
                                    tr(lang, "无法读取分流规则", "Unable to load routing rules"),
                                    error,
                                ),
                                ToastKind::Error,
                            );
                        }
                    }
                }
            }
            LoadKind::RuleSets => self.rulesets_apply_list(result, true),
            LoadKind::Diagnostics => match decode_reply::<DiagnosticSnapshot>(result) {
                Ok(snapshot) => {
                    self.diagnostics = Some(snapshot);
                    self.diagnostics_err = None;
                }
                Err(error) => {
                    self.diagnostics_err = Some(error);
                }
            },
            LoadKind::NetworkCheck => {
                let network = &mut self.diagnostics_ui.network_check;
                match decode_reply::<NetworkDiagnosis>(result) {
                    Ok(diagnosis) => {
                        network.diagnosis = Some(diagnosis);
                        network.error = None;
                    }
                    Err(error) => {
                        network.error = Some(error);
                    }
                }
            }
            LoadKind::Tun => match decode_reply::<Option<TunPreflightSnapshot>>(result) {
                Ok(snapshot) => {
                    self.tun = snapshot;
                    self.tun_err = None;
                }
                Err(error) => {
                    self.tun_err = Some(error);
                }
            },
            LoadKind::Logs => match decode_reply::<SupportLogSnapshot>(result) {
                Ok(snapshot) => {
                    self.logs = Some(snapshot);
                    self.logs_err = None;
                }
                Err(error) => {
                    self.logs = None;
                    self.logs_err = Some(error);
                }
            },
            LoadKind::About => match decode_reply::<SystemAbout>(result) {
                Ok(about) => {
                    self.about = Some(about);
                    self.about_err = None;
                }
                Err(error) => {
                    self.about = None;
                    self.about_err = Some(error);
                }
            },
            LoadKind::Updater => match decode_reply::<UpdateProgress>(result) {
                Ok(progress) => {
                    self.update_progress = Some(progress);
                }
                Err(error) => {
                    self.update_err = Some(error);
                }
            },
            LoadKind::UpdateHistory => match decode_reply::<UpdateHistorySnapshot>(result) {
                Ok(snapshot) => {
                    self.update_history = Some(snapshot);
                    self.update_history_err = None;
                }
                Err(error) => {
                    self.update_history_err = Some(error);
                }
            },
            LoadKind::UpdateBackups => match decode_reply::<UpdateBackupSnapshot>(result) {
                Ok(snapshot) => {
                    self.update_backups = Some(snapshot);
                    self.update_backups_err = None;
                }
                Err(error) => {
                    self.update_backups_err = Some(error);
                }
            },
            LoadKind::UpdatePartials => match decode_reply::<UpdatePartialSnapshot>(result) {
                Ok(snapshot) => {
                    self.update_partials = Some(snapshot);
                    self.update_partials_err = None;
                }
                Err(error) => {
                    self.update_partials_err = Some(error);
                }
            },
            LoadKind::UpdateRecovery => match decode_reply::<UpdateRecoverySnapshot>(result) {
                Ok(snapshot) => {
                    self.update_recovery = Some(snapshot);
                    self.update_recovery_err = None;
                }
                Err(error) => {
                    self.update_recovery_err = Some(error);
                }
            },
            LoadKind::Appearance => match decode_reply::<String>(result) {
                Ok(payload) => match self.apply_appearance_payload(&payload) {
                    Ok(()) => self.appearance_err = None,
                    Err(error) => self.appearance_err = Some(error),
                },
                Err(error) => {
                    self.appearance = None;
                    self.appearance_err = Some(error);
                }
            },
            LoadKind::Plugins => self.plugins_apply_list(result),
            LoadKind::PluginTrustedKeys => self.plugins_apply_keys(result),
            LoadKind::PluginRepositories => self.plugins_apply_repositories(result),
            LoadKind::PluginCatalog => self.plugins_apply_catalog(result),
        }
    }

    pub(crate) fn handle_event(&mut self, event: EventNotification) {
        // `logs.changed` is an internal refresh signal for the support-log
        // viewer, not a user-facing diagnostic event. Refresh without adding
        // a row so it cannot crowd out meaningful events.
        if event.topic == "logs.changed" {
            self.request_logs_refresh();
            return;
        }
        if event.topic == "logs.entry" {
            let entry = serde_json::from_value::<LogEntryEvent>(event.data.clone())
                .ok()
                .map(|entry| log_entry_event_entry(event.seq, &event.emitted_at, &entry))
                .unwrap_or_else(|| notification_event_entry(&event));
            self.events.push_front(entry);
        } else {
            self.events.push_front(notification_event_entry(&event));
        }
        while self.events.len() > MAX_RECENT_EVENTS {
            self.events.pop_back();
        }
        let data = event.data.clone();
        match event.topic.as_str() {
            "blockedDomains.changed" => {
                match serde_json::from_value::<BlockedDomainSnapshot>(data) {
                    Ok(snapshot) => {
                        self.blocked = Some(snapshot);
                        self.blocked_err = None;
                    }
                    Err(error) => {
                        self.blocked_err = Some(format!("decode blockedDomains.changed: {error}"));
                    }
                }
            }
            "settings.changed" => {
                if let Ok(snapshot) = serde_json::from_value::<SettingsSnapshot>(data) {
                    self.apply_settings_snapshot(snapshot);
                }
            }
            "routing.changed" => {
                if let Ok(snapshot) = serde_json::from_value::<RoutingSnapshot>(data) {
                    self.routing_ui.restart_required = snapshot.restart_required;
                    self.routing_ui.restart_reason =
                        snapshot.restart_reason.clone().unwrap_or_default();
                    if self.routing_ui.pending_save || self.routing_ui.saving {
                        let lang = self.lang;
                        self.push_toast(
                            format!("{} · {}",
                            tr(lang, "AI 已更新配置", "AI updated the configuration"),
                            tr(
                                lang,
                                "当前仍有本地编辑，请先核对最新规则，避免覆盖 AI 的修改。",
                                "Local edits are pending. Review the latest rules before overwriting AI changes.",
                            ),
                        ), ToastKind::Warning);
                    } else if self.page == Page::Routing {
                        self.apply_routing_loaded(snapshot);
                    }
                }
            }
            "ruleSets.changed" => match serde_json::from_value::<Vec<RuleSet>>(data.clone()) {
                Ok(_) => self.rulesets_apply_list(Ok(data), false),
                Err(_) => self.load_rulesets(),
            },
            "appearance.changed" => {
                if let Some(payload) = data.get("payload").and_then(Value::as_str) {
                    if let Err(error) = self.apply_appearance_payload(payload) {
                        self.appearance_err = Some(error);
                    }
                } else {
                    self.start_load(LoadKind::Appearance);
                }
            }
            "diagnostics.progress" | "diagnostics.result" => {
                if let Ok(snapshot) = serde_json::from_value::<DiagnosticSnapshot>(data) {
                    self.diagnostics = Some(snapshot);
                    self.diagnostics_err = None;
                }
            }
            "updater.progress" => {
                if let Ok(progress) = serde_json::from_value::<UpdateProgress>(data) {
                    self.update_progress = Some(progress);
                }
            }
            "engine.status" => {
                if let Ok(tray) = serde_json::from_value::<TraySnapshot>(data) {
                    if !tray.phase.is_empty() {
                        self.routing_ui.engine_phase = tray.phase.clone();
                    }
                    if !tray.mode.is_empty() {
                        self.routing_ui.engine_mode = tray.mode.clone();
                    }
                    if let Some(engine) = self.engine.as_mut() {
                        if !tray.phase.is_empty() {
                            engine.phase = tray.phase.clone();
                        }
                        if !tray.mode.is_empty() {
                            engine.mode = tray.mode.clone();
                        }
                    }
                    self.tray_status = Some(tray);
                }
            }
            _ => {}
        }
    }
}
