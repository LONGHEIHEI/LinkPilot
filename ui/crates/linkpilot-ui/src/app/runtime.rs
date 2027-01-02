//! UiApp construction, backend lifecycle, page loading and shared operation plumbing.

use super::*;

/// Resolves the startup page and, for legacy aliases, the matching tab inside
/// the merged Settings or Diagnostics page.
pub(crate) fn initial_page_and_tab(raw: Option<&str>) -> (Page, SettingsTab, DiagnosticsTab) {
    let page = raw.and_then(Page::parse).unwrap_or(Page::Overview);
    let settings_tab = raw
        .and_then(SettingsTab::from_page_alias)
        .unwrap_or_default();
    let diagnostics_tab = raw
        .and_then(DiagnosticsTab::from_page_alias)
        .unwrap_or_default();
    (page, settings_tab, diagnostics_tab)
}

impl UiApp {
    pub(crate) fn new(instance: Option<SingleInstance>, instance_error: Option<String>) -> Self {
        let page_env = linkpilot_ipc::env_var_string("UI_PAGE");
        let (page, settings_tab, diagnostics_tab) = initial_page_and_tab(page_env.as_deref());
        let dark = linkpilot_ipc::env_var_string("UI_DARK")
            .map(|value| parse_dark_env(&value))
            .unwrap_or(false);
        let (lang, lang_user_set) = linkpilot_ipc::env_var_string("UI_LANG")
            .map(|value| parse_lang_env(&value))
            .unwrap_or((Lang::Zh, false));
        let (tx, rx) = mpsc::channel();
        Self {
            lang,
            lang_user_set,
            dark,
            applied_lang: None,
            applied_theme_key: None,
            applied_dwm_key: None,
            dwm_report: None,
            background_cache_key: None,
            background_bitmap: None,
            background_notice: None,
            appearance_visual_cache: None,
            page,
            last_loaded_page: None,
            overview_poll: OverviewPollState::default(),
            throttle: BackgroundThrottle::default(),
            logs_refresh_pending: false,
            compact_nav: false,
            started: false,
            waker: None,
            tx,
            rx,
            client: None,
            handshake: None,
            backend_pid: None,
            backend_error: None,
            backend_not_found: None,
            backend_closed: None,
            connect_ms: None,
            inflight: HashSet::new(),
            mutating: 0,
            engine_busy: None,
            queue: WriteQueue::new(),
            instance,
            instance_error,
            tray: None,
            tray_tried: false,
            tray_error: None,
            tray_menu_sig: 0,
            quitting: false,
            hide_pending: false,
            tray_status: None,
            settings: None,
            settings_err: None,
            settings_draft: None,
            socks_port_text: String::new(),
            http_port_text: String::new(),
            update_channel_text: String::new(),
            dns_servers_text: String::new(),
            doh_servers_text: String::new(),
            dot_servers_text: String::new(),
            dns_adapter_id_text: String::new(),
            local_doh_port_text: String::new(),
            autostart: None,
            autostart_err: None,
            engine: None,
            engine_err: None,
            engine_unavailable: false,
            scheduling: SchedulingState::default(),
            engine_start_mode_draft: None,
            adapters: Vec::new(),
            adapters_err: None,
            connections_ui: ConnectionsUi::default(),
            traffic_ui: TrafficUi::default(),
            dns_records_ui: DnsRecordsUi::default(),
            dns_status_ui: DnsStatusUi::default(),
            dns_test_ui: DnsTestUi::default(),
            dns_ui: DnsUi::default(),
            settings_ui: SettingsUi {
                active_tab: settings_tab,
            },
            diagnostics_ui: DiagnosticsUi {
                active_tab: diagnostics_tab,
                events_page: 0,
                network_check: NetworkCheckUi::default(),
            },
            blocked: None,
            blocked_err: None,
            blocked_filter: String::new(),
            blocked_adapter_draft: String::new(),
            blocked_domain_draft: String::new(),
            blocked_page: 0,
            routing_ui: RoutingUi::default(),
            routing_test_ui: RoutingTestUi::default(),
            routing_tools_ui: RoutingToolsUi::default(),
            rulesets_ui: RulesetsUi::default(),
            plugins_ui: PluginsUi::default(),
            diagnostics: None,
            diagnostics_err: None,
            diag_selected: HashSet::new(),
            logs: None,
            logs_err: None,
            logs_export_path: String::new(),
            logs_open_err: None,
            mtu_current: None,
            mtu_result: None,
            mtu_err: None,
            mtu_adapter_id: String::new(),
            mtu_target: "1.1.1.1".into(),
            mtu_apply_msg: None,
            tun: None,
            tun_err: None,
            wfp_result: None,
            wfp_err: None,
            dns_cache_busy: false,
            dns_domain_rule_domain: String::new(),
            dns_domain_rule_server: String::new(),
            dns_domain_rule_address_family: "auto".into(),
            dns_domain_rule_err: None,
            dns_rewrite_pattern: String::new(),
            dns_rewrite_targets: String::new(),
            dns_rewrite_err: None,
            dns_rewrite_rule_target_inputs: Vec::new(),
            dns_history_query: String::new(),
            dns_history_type: DnsRecordTypeFilter::All,
            dns_history_outcome: DnsOutcomeFilter::All,
            dns_cache_ui: DnsCacheUi::default(),
            dns_export_ui: DnsExportUi::default(),
            traffic_export_ui: TrafficExportUi::default(),
            appearance: None,
            appearance_err: None,
            appearance_base: json!({}),
            appearance_editor: String::new(),
            appearance_editor_dirty: false,
            appearance_local_error: None,
            appearance_dirty: false,
            appearance_preset: "windows-mica".into(),
            appearance_material: "mica".into(),
            appearance_panel_material: "blur".into(),
            appearance_accent: "linkpilot".into(),
            appearance_custom_accent: "#0F6FD1".into(),
            appearance_background: "system".into(),
            appearance_wallpaper_path: String::new(),
            appearance_preview: None,
            mcp_status: None,
            mcp_err: None,
            mcp_port: "17653".into(),
            mcp_read_only: true,
            mcp_token: None,
            mcp_pending: Vec::new(),
            mcp_pending_loaded: false,
            mcp_pending_err: None,
            about: None,
            about_err: None,
            update_result: None,
            update_release_raw: None,
            update_err: None,
            update_progress: None,
            update_downloaded_path: None,
            update_download_result: None,
            update_health: None,
            update_health_err: None,
            update_history: None,
            update_history_err: None,
            update_backups: None,
            update_backups_err: None,
            update_partials: None,
            update_partials_err: None,
            update_recovery: None,
            update_recovery_err: None,
            update_backup_pending: None,
            events: VecDeque::new(),
            toasts: Vec::new(),
        }
    }

    pub(crate) fn connected(&self) -> bool {
        self.client.is_some() && self.backend_error.is_none() && self.backend_closed.is_none()
    }

    pub(crate) fn push_toast(&mut self, message: impl Into<String>, kind: ToastKind) {
        self.toasts.push((message.into(), kind));
    }

    pub(crate) fn ok_toast(&mut self, zh: &'static str, en: &'static str) {
        let message = tr(self.lang, zh, en).to_string();
        self.push_toast(message, ToastKind::Success);
    }

    pub(crate) fn info_toast(&mut self, zh: &'static str, en: &'static str) {
        let message = tr(self.lang, zh, en).to_string();
        self.push_toast(message, ToastKind::Warning);
    }

    pub(crate) fn toast_error(&mut self, message: impl Into<String>) {
        self.push_toast(message, ToastKind::Error);
    }

    pub(crate) fn reset_backend_state(&mut self) {
        self.handshake = None;
        self.backend_pid = None;
        self.backend_error = None;
        self.backend_not_found = None;
        self.backend_closed = None;
        self.connect_ms = None;
        self.inflight.clear();
        self.mutating = 0;
        self.engine_busy = None;
        self.queue.clear();
        self.tray_status = None;
        self.settings = None;
        self.settings_err = None;
        self.settings_draft = None;
        self.autostart = None;
        self.autostart_err = None;
        self.engine = None;
        self.engine_err = None;
        self.engine_unavailable = false;
        self.scheduling = SchedulingState::default();
        self.engine_start_mode_draft = None;
        self.adapters.clear();
        self.adapters_err = None;
        self.connections_ui = ConnectionsUi::default();
        self.traffic_ui = TrafficUi::default();
        self.traffic_export_ui = TrafficExportUi::default();
        self.dns_records_ui = DnsRecordsUi::default();
        self.dns_status_ui = DnsStatusUi::default();
        self.dns_test_ui = DnsTestUi::default();
        self.dns_ui = DnsUi::default();
        self.settings_ui = SettingsUi::default();
        self.diagnostics_ui = DiagnosticsUi::default();
        self.blocked = None;
        self.blocked_err = None;
        self.routing_ui = RoutingUi::default();
        self.routing_test_ui = RoutingTestUi::default();
        self.routing_tools_reset();
        self.rulesets_ui = RulesetsUi::default();
        self.plugins_ui = PluginsUi::default();
        self.diagnostics = None;
        self.diagnostics_err = None;
        self.logs = None;
        self.logs_err = None;
        self.mtu_current = None;
        self.mtu_result = None;
        self.mtu_err = None;
        self.tun = None;
        self.tun_err = None;
        self.wfp_result = None;
        self.wfp_err = None;
        self.dns_cache_busy = false;
        self.dns_domain_rule_domain.clear();
        self.dns_domain_rule_server.clear();
        self.dns_domain_rule_address_family = "auto".into();
        self.dns_domain_rule_err = None;
        self.dns_rewrite_pattern.clear();
        self.dns_rewrite_targets.clear();
        self.dns_rewrite_err = None;
        self.dns_rewrite_rule_target_inputs.clear();
        self.dns_history_query.clear();
        self.dns_history_type = DnsRecordTypeFilter::All;
        self.dns_history_outcome = DnsOutcomeFilter::All;
        self.dns_cache_ui = DnsCacheUi::default();
        self.dns_export_ui = DnsExportUi::default();
        self.appearance = None;
        self.appearance_err = None;
        self.appearance_preview = None;
        self.clear_appearance_render_cache();
        self.mcp_status = None;
        self.mcp_err = None;
        self.mcp_token = None;
        self.mcp_pending.clear();
        self.mcp_pending_loaded = false;
        self.mcp_pending_err = None;
        self.about = None;
        self.about_err = None;
        self.update_result = None;
        self.update_release_raw = None;
        self.update_err = None;
        self.update_progress = None;
        self.update_downloaded_path = None;
        self.update_download_result = None;
        self.update_health = None;
        self.update_health_err = None;
        self.update_history = None;
        self.update_history_err = None;
        self.update_backups = None;
        self.update_backups_err = None;
        self.update_partials = None;
        self.update_partials_err = None;
        self.update_recovery = None;
        self.update_recovery_err = None;
        self.update_backup_pending = None;
        self.events.clear();
        self.diagnostics_ui.events_page = 0;
        self.last_loaded_page = None;
        self.overview_poll.cancel();
        self.logs_refresh_pending = false;
    }

    pub(crate) fn spawn_backend(&mut self, waker: Waker) {
        let config = match BackendConfig::from_env() {
            Ok(config) => config,
            Err(error) => {
                self.backend_not_found = match &error {
                    IpcError::BackendNotFound { searched } => Some(searched.clone()),
                    _ => None,
                };
                self.backend_error = Some(describe_error(&error));
                return;
            }
        };
        let started = Instant::now();
        match BackendClient::spawn(config) {
            Ok((client, events)) => {
                self.waker = Some(waker.clone());
                self.connect_ms = Some(started.elapsed().as_millis() as u64);
                self.handshake = Some(client.handshake().clone());
                self.backend_pid = Some(client.pid());
                self.backend_error = None;
                self.backend_not_found = None;
                self.backend_closed = None;
                self.client = Some(client);
                let tx = self.tx.clone();
                let event_waker = waker.clone();
                let _ = thread::Builder::new()
                    .name("linkpilot-backend-events".into())
                    .spawn(move || {
                        for event in events {
                            let (message, closed) = match event {
                                BackendEvent::Event(event) => (Msg::Event(event), false),
                                BackendEvent::Closed { code, stderr_tail } => {
                                    (Msg::Closed { code, stderr_tail }, true)
                                }
                            };
                            let _ = tx.send(message);
                            event_waker.wake();
                            if closed {
                                break;
                            }
                        }
                    });
                self.refresh_all();
            }
            Err(error) => {
                self.backend_not_found = match &error {
                    IpcError::BackendNotFound { searched } => Some(searched.clone()),
                    _ => None,
                };
                self.backend_error = Some(describe_error(&error));
            }
        }
    }

    pub(crate) fn shutdown_backend_sync(&mut self) {
        self.queue.clear();
        if let Some(client) = self.client.take() {
            client.shutdown();
        }
    }

    pub(crate) fn restart_backend(&mut self) {
        let Some(waker) = self.waker.clone() else {
            return;
        };
        self.quit_backend_async();
        self.reset_backend_state();
        self.spawn_backend(waker);
    }

    pub(crate) fn quit_backend_async(&mut self) {
        if let Some(old) = self.client.take() {
            let _ = thread::Builder::new()
                .name("linkpilot-backend-stop".into())
                .spawn(move || old.shutdown());
        }
    }

    pub(crate) fn refresh_all(&mut self) {
        // Load only the data shared by every page at startup. Page-specific
        // snapshots (autostart, blocked domains, routing, rule sets, ...) are
        // requested lazily by `load_page` when the user opens that page.
        for kind in STARTUP_LOADS {
            self.start_load(kind);
        }
    }

    pub(crate) fn load_page(&mut self, page: Page) {
        match page {
            Page::Overview => {
                self.overview_on_page_enter();
                self.start_load(LoadKind::Engine);
                self.start_load(LoadKind::Tray);
                self.start_load(LoadKind::Adapters);
                self.load_traffic_stats(false);
            }
            Page::Connections => {
                self.connections_on_page_enter();
            }
            Page::Traffic => {
                self.start_load(LoadKind::Engine);
                self.traffic_on_page_enter();
            }
            Page::Blocked => self.start_load(LoadKind::Blocked),
            Page::Routing => {
                self.load_routing(false);
            }
            Page::RuleSets => {
                self.load_rulesets();
                self.rulesets_refresh_meta();
                self.start_load(LoadKind::Engine);
            }
            Page::Dns => {
                self.start_load(LoadKind::Settings);
                self.start_load(LoadKind::Engine);
                self.start_load(LoadKind::Adapters);
                self.dns_records_on_page_enter();
                self.dns_status_on_page_enter();
                self.rulesets_refresh_meta();
            }
            Page::Diagnostics => {
                self.load_diagnostics_tab(self.diagnostics_ui.active_tab);
            }
            Page::Plugins => {
                self.load_plugins();
            }
            Page::Settings => {
                self.start_load(LoadKind::Settings);
                self.start_load(LoadKind::Autostart);
                self.load_settings_tab(self.settings_ui.active_tab);
            }
        }
    }

    /// Lazily loads the snapshot owned by a merged Diagnostics tab. Switching
    /// tabs only triggers the newly shown snapshot; ongoing work stays in
    /// `UiApp` and keeps receiving replies.
    pub(crate) fn load_diagnostics_tab(&mut self, tab: DiagnosticsTab) {
        match tab {
            DiagnosticsTab::Diagnostics => {
                self.start_load(LoadKind::Diagnostics);
                self.start_load(LoadKind::NetworkCheck);
                self.start_load(LoadKind::Logs);
            }
            DiagnosticsTab::Health => {
                self.start_load(LoadKind::Adapters);
                self.start_load(LoadKind::Engine);
                self.start_load(LoadKind::Tun);
            }
            DiagnosticsTab::Mtu => self.start_load(LoadKind::Adapters),
        }
    }

    /// Lazily loads the snapshot owned by a Settings tab. General shares the
    /// Settings/Autostart loads triggered on page entry; Appearance and About
    /// only fetch their data once their tab is first shown.
    pub(crate) fn load_settings_tab(&mut self, tab: SettingsTab) {
        match tab {
            SettingsTab::General => {}
            SettingsTab::Appearance => {
                let appearance_loaded = self.appearance.is_some()
                    || self
                        .appearance_base
                        .as_object()
                        .map(|map| !map.is_empty())
                        .unwrap_or(false);
                if !appearance_loaded {
                    self.start_load(LoadKind::Appearance);
                }
            }
            SettingsTab::About => {
                if self.about.is_none() {
                    self.start_load(LoadKind::About);
                }
                if self.update_progress.is_none() && self.update_err.is_none() {
                    self.start_load(LoadKind::Updater);
                }
                if self.update_history.is_none() && self.update_history_err.is_none() {
                    self.start_load(LoadKind::UpdateHistory);
                }
                if self.update_backups.is_none() && self.update_backups_err.is_none() {
                    self.start_load(LoadKind::UpdateBackups);
                }
                if self.update_partials.is_none() && self.update_partials_err.is_none() {
                    self.start_load(LoadKind::UpdatePartials);
                }
                if self.update_recovery.is_none() && self.update_recovery_err.is_none() {
                    self.start_load(LoadKind::UpdateRecovery);
                }
            }
            SettingsTab::Mcp => {
                self.start_op(OpTag::McpStatus);
                self.start_op(OpTag::McpPending);
            }
        }
    }

    pub(crate) fn overview_poll_active(&self) -> bool {
        overview_poll_allowed(self.page, self.connected())
    }

    pub(crate) fn overview_on_page_enter(&mut self) {
        // The initial LoadKind::Engine load kicked off by `load_page` schedules
        // the first refresh timer when its reply arrives.
        self.overview_poll.cancel();
    }

    pub(crate) fn overview_on_page_leave(&mut self) {
        self.overview_poll.cancel();
    }

    pub(crate) fn overview_schedule_poll(&mut self) {
        if !self.overview_poll_active() {
            self.overview_poll.cancel();
            return;
        }
        let Some(delay) = self.poll_delay(OVERVIEW_SPEED_POLL_INTERVAL) else {
            self.overview_poll.cancel();
            return;
        };
        let Some(generation) = self.overview_poll.schedule() else {
            return;
        };
        self.start_timer(format!("overview-poll|{generation}"), delay);
    }

    pub(crate) fn overview_poll_tick(&mut self, generation: u64) -> bool {
        if !self.overview_poll.timer_fired(generation) {
            return false;
        }
        if !self.overview_poll_active() || self.window_activity().is_paused() {
            self.overview_poll.cancel();
            return false;
        }
        if self.inflight.contains(&LoadKind::Engine) {
            // The in-flight Engine reply schedules the next timer.
            return false;
        }
        self.start_load(LoadKind::Engine);
        if !self.inflight.contains(&LoadKind::Engine) {
            self.overview_schedule_poll();
            return false;
        }
        true
    }

    pub(crate) fn start_load(&mut self, kind: LoadKind) {
        if !self.connected() {
            return;
        }
        let (Some(client), Some(waker)) = (self.client.clone(), self.waker.clone()) else {
            return;
        };
        if !self.inflight.insert(kind) {
            return;
        }
        let dns_query = (kind == LoadKind::DnsRecords).then(|| self.dns_records_query());
        let tx = self.tx.clone();
        let _ = thread::Builder::new()
            .name(format!("linkpilot-ipc-{}", kind.label()))
            .spawn(move || {
                let started = Instant::now();
                let result = match dns_query.as_ref() {
                    Some(query) => fetch_dns_records_page(&client, query),
                    None => fetch(&client, kind),
                };
                let elapsed_ms = started.elapsed().as_millis() as u64;
                let _ = tx.send(Msg::Reply {
                    kind,
                    elapsed_ms,
                    result,
                });
                waker.wake();
            });
    }

    pub(crate) fn start_timer(&mut self, key: String, delay: Duration) {
        let Some(waker) = self.waker.clone() else {
            return;
        };
        let tx = self.tx.clone();
        let _ = thread::Builder::new()
            .name("linkpilot-ui-timer".into())
            .spawn(move || {
                thread::sleep(delay);
                let _ = tx.send(Msg::Timer(key));
                waker.wake();
            });
    }

    pub(crate) fn start_op(&mut self, tag: OpTag) {
        if !self.connected() {
            return;
        }
        let (Some(client), Some(waker)) = (self.client.clone(), self.waker.clone()) else {
            return;
        };
        let engine_busy = tag.engine_busy();
        if engine_busy.is_some() {
            if self.engine_busy.is_some() {
                return;
            }
            self.engine_busy = engine_busy;
        }
        self.mutating += 1;
        let label = tag.label();
        let tx = self.tx.clone();
        let _ = thread::Builder::new()
            .name(format!("linkpilot-op-{label}"))
            .spawn(move || {
                let started = Instant::now();
                let result = run_op(&client, &tag);
                let elapsed_ms = started.elapsed().as_millis() as u64;
                let _ = tx.send(Msg::Done {
                    tag,
                    elapsed_ms,
                    result,
                });
                waker.wake();
            });
    }

    /// Starts a fresh read-only network self-check, clearing transient repair
    /// notices so the new diagnosis is shown without stale outcomes.
    pub(crate) fn run_network_check(&mut self) {
        let network = &mut self.diagnostics_ui.network_check;
        network.error = None;
        network.repair_error = None;
        network.repair_result = None;
        network.repair_confirm_open = false;
        self.start_load(LoadKind::NetworkCheck);
    }

    pub(crate) fn sync_texts_from_draft(&mut self) {
        let Some(draft) = self.settings_draft.clone() else {
            return;
        };
        self.socks_port_text = draft.socks_port.to_string();
        self.http_port_text = draft.http_port.to_string();
        self.update_channel_text = draft.update_channel.clone().unwrap_or_default();
        self.dns_servers_text = normalize_list(&draft.dns_servers).join(", ");
        self.doh_servers_text = normalize_list(&draft.doh_servers).join(", ");
        self.dot_servers_text = normalize_list(&draft.dot_servers).join(", ");
        self.dns_adapter_id_text = draft.dns_adapter_id.clone().unwrap_or_default();
        self.local_doh_port_text = draft.local_doh_port.to_string();
        self.dns_ui.local_doh_consent_open = false;
        self.dns_domain_rule_domain.clear();
        self.dns_domain_rule_server.clear();
        self.dns_domain_rule_address_family = "auto".into();
        self.dns_domain_rule_err = None;
        self.dns_rewrite_pattern.clear();
        self.dns_rewrite_targets.clear();
        self.dns_rewrite_err = None;
        self.dns_rewrite_rule_target_inputs.clear();
    }

    pub(crate) fn sync_settings_texts_to_draft(&mut self) -> Result<(), String> {
        let Some(draft) = self.settings_draft.as_mut() else {
            return Err("settings snapshot is not loaded".into());
        };
        let socks: u16 = self
            .socks_port_text
            .trim()
            .parse()
            .map_err(|_| "SOCKS port must be a number between 1 and 65534".to_string())?;
        let http: u16 = self
            .http_port_text
            .trim()
            .parse()
            .map_err(|_| "HTTP port must be a number between 1 and 65534".to_string())?;
        if !(1..=65534).contains(&socks) {
            return Err("SOCKS port must be between 1 and 65534".into());
        }
        if !(1..=65534).contains(&http) {
            return Err("HTTP port must be between 1 and 65534".into());
        }
        if socks == http {
            return Err("SOCKS and HTTP ports must be different".into());
        }
        let channel = self.update_channel_text.trim();
        let update_channel = if channel.is_empty() {
            None
        } else {
            Some(channel.to_string())
        };
        let list = |text: &str| -> Option<Vec<String>> {
            let items = parse_csv(text);
            if items.is_empty() {
                None
            } else {
                Some(items)
            }
        };
        let dns_servers = list(&self.dns_servers_text);
        let doh_servers = list(&self.doh_servers_text);
        let dot_servers = list(&self.dot_servers_text);
        let adapter = self.dns_adapter_id_text.trim();
        let dns_adapter_id = if adapter.is_empty() {
            None
        } else {
            Some(adapter.to_string())
        };
        let local_doh_port: u16 = self
            .local_doh_port_text
            .trim()
            .parse()
            .map_err(|_| "Local DoH port must be a number between 1 and 65534".to_string())?;
        draft.socks_port = socks;
        draft.http_port = http;
        draft.update_channel = update_channel;
        draft.dns_servers = dns_servers;
        draft.doh_servers = doh_servers;
        draft.dot_servers = dot_servers;
        draft.dns_adapter_id = dns_adapter_id;
        draft.local_doh_port = local_doh_port;
        crate::pages_prefs::validate_settings_draft(draft)
    }

    pub(crate) fn apply_settings_snapshot(&mut self, snapshot: SettingsSnapshot) {
        self.merge_settings_snapshot(snapshot, None);
    }

    /// Applies the reply to a settings save while keeping edits made after
    /// that request was submitted. The saved fields are replaced by the
    /// backend's normalized values unless the draft changed after submission,
    /// so canonicalized input (trimmed DNS lists, normalized rules/rewrites,
    /// derived `dns_hosts`) does not leave the page permanently dirty or
    /// send stale draft values on the next save.
    pub(crate) fn apply_settings_snapshot_after_save(
        &mut self,
        snapshot: SettingsSnapshot,
        submitted: &AppSettings,
        saved_fields: &[String],
    ) {
        self.merge_settings_snapshot(snapshot, Some((submitted, saved_fields)));
    }

    fn merge_settings_snapshot(
        &mut self,
        snapshot: SettingsSnapshot,
        completed_save: Option<(&AppSettings, &[String])>,
    ) {
        if !self.lang_user_set {
            let language = snapshot.settings.language.to_ascii_lowercase();
            if language.starts_with("zh") {
                self.lang = Lang::Zh;
            } else if language.starts_with("en") {
                self.lang = Lang::En;
            }
        }
        let old_settings = self
            .settings
            .as_ref()
            .map(|current| current.settings.clone());
        let incoming = snapshot.settings.clone();
        let dirty = match (&old_settings, &self.settings_draft) {
            (Some(old), Some(draft)) => settings_dirty_fields(old, draft),
            _ => Vec::new(),
        };
        if old_settings.is_none() {
            self.settings_draft = Some(incoming.clone());
            self.sync_texts_from_draft();
        } else if let Some(draft) = self.settings_draft.as_mut() {
            let settled_saved_fields: Vec<&str> = match completed_save {
                Some((submitted, fields)) => {
                    let edited_after_submit = settings_dirty_fields(submitted, draft);
                    fields
                        .iter()
                        .map(String::as_str)
                        .filter(|field| !edited_after_submit.contains(field))
                        .collect()
                }
                None => Vec::new(),
            };
            let should_copy =
                |field: &str| !dirty.contains(&field) || settled_saved_fields.contains(&field);
            for field in SETTINGS_FIELDS {
                if should_copy(field) {
                    copy_settings_field(draft, &incoming, field);
                }
            }
            let merged = draft.clone();
            let submitted = completed_save.map(|(submitted, _)| submitted);
            let socks_text_matches = submitted.is_none_or(|submitted| {
                self.socks_port_text.trim() == submitted.socks_port.to_string()
            });
            let http_text_matches = submitted.is_none_or(|submitted| {
                self.http_port_text.trim() == submitted.http_port.to_string()
            });
            let update_channel_text_matches = submitted.is_none_or(|submitted| {
                self.update_channel_text.trim()
                    == submitted.update_channel.clone().unwrap_or_default()
            });
            let dns_servers_text_matches = submitted.is_none_or(|submitted| {
                self.dns_servers_text == normalize_list(&submitted.dns_servers).join(", ")
            });
            let doh_servers_text_matches = submitted.is_none_or(|submitted| {
                self.doh_servers_text == normalize_list(&submitted.doh_servers).join(", ")
            });
            let dot_servers_text_matches = submitted.is_none_or(|submitted| {
                self.dot_servers_text == normalize_list(&submitted.dot_servers).join(", ")
            });
            let dns_adapter_text_matches = submitted.is_none_or(|submitted| {
                self.dns_adapter_id_text.trim()
                    == submitted.dns_adapter_id.clone().unwrap_or_default()
            });
            let local_doh_port_text_matches = submitted.is_none_or(|submitted| {
                self.local_doh_port_text.trim() == submitted.local_doh_port.to_string()
            });
            // Only update text boxes that still reflect the submitted draft;
            // otherwise an in-flight edit would be overwritten.
            if should_copy("socks_port") && socks_text_matches {
                self.socks_port_text = merged.socks_port.to_string();
            }
            if should_copy("http_port") && http_text_matches {
                self.http_port_text = merged.http_port.to_string();
            }
            if should_copy("update_channel") && update_channel_text_matches {
                self.update_channel_text = merged.update_channel.clone().unwrap_or_default();
            }
            if should_copy("dns_servers") && dns_servers_text_matches {
                self.dns_servers_text = normalize_list(&merged.dns_servers).join(", ");
            }
            if should_copy("doh_servers") && doh_servers_text_matches {
                self.doh_servers_text = normalize_list(&merged.doh_servers).join(", ");
            }
            if should_copy("dot_servers") && dot_servers_text_matches {
                self.dot_servers_text = normalize_list(&merged.dot_servers).join(", ");
            }
            if should_copy("dns_adapter_id") && dns_adapter_text_matches {
                self.dns_adapter_id_text = merged.dns_adapter_id.clone().unwrap_or_default();
            }
            if should_copy("local_doh_port") && local_doh_port_text_matches {
                self.local_doh_port_text = merged.local_doh_port.to_string();
            }
        } else {
            self.settings_draft = Some(incoming.clone());
            self.sync_texts_from_draft();
        }
        self.settings = Some(snapshot);
        self.settings_err = None;
        self.sync_scheduling_from_persisted();
    }
}
