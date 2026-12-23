//! Connections/DNS-history loading, polling and quick rule handlers.

use super::*;

impl UiApp {
    // ---- Connections -----------------------------------------------------

    pub(crate) fn load_connections(&mut self, manual: bool) {
        if !self.connected() || self.connections_ui.request_active {
            return;
        }
        if self.inflight.contains(&LoadKind::Connections) {
            return;
        }
        self.connections_ui.request_active = true;
        if manual {
            self.connections_ui.refreshing = true;
        } else if !self.connections_ui.has_snapshot {
            self.connections_ui.loading = true;
        }
        self.start_load(LoadKind::Connections);
    }

    pub(crate) fn load_traffic_stats(&mut self, manual: bool) {
        if !self.connected() || self.connections_ui.stats.request_active {
            return;
        }
        if self.inflight.contains(&LoadKind::TrafficStats) {
            return;
        }
        let stats = &mut self.connections_ui.stats;
        stats.request_active = true;
        if manual {
            stats.refreshing = true;
        } else if !stats.has_snapshot {
            stats.loading = true;
        }
        self.start_load(LoadKind::TrafficStats);
    }

    pub(crate) fn connections_reload_current(&mut self, manual: bool) {
        match self.connections_ui.view {
            ConnectionsView::Active => self.load_connections(manual),
            ConnectionsView::Statistics => self.load_traffic_stats(manual),
        }
    }

    pub(crate) fn connections_set_view(&mut self, view: ConnectionsView) {
        if self.connections_ui.view == view {
            return;
        }
        self.connections_ui.view = view;
        self.connections_ui.poll_generation += 1;
        self.connections_ui.context_menu_id = None;
        match view {
            ConnectionsView::Active => {
                self.connections_ui.loading = !self.connections_ui.has_snapshot;
            }
            ConnectionsView::Statistics => {
                self.connections_ui.stats.loading = !self.connections_ui.stats.has_snapshot;
            }
        }
        self.connections_reload_current(false);
    }

    pub(crate) fn connections_schedule_poll(&mut self) {
        let generation = {
            let ui = &mut self.connections_ui;
            ui.poll_generation += 1;
            ui.poll_generation
        };
        let polling = match self.page {
            Page::Connections => self.connections_ui.live,
            Page::Traffic => true,
            _ => false,
        };
        if !polling || !self.connected() {
            return;
        }
        let Some(delay) = self.poll_delay(CONNECTIONS_POLL_INTERVAL) else {
            return;
        };
        self.start_timer(format!("connections-poll|{generation}"), delay);
    }

    pub(crate) fn connections_on_page_enter(&mut self) {
        let ui = &mut self.connections_ui;
        ui.poll_generation += 1;
        match ui.view {
            ConnectionsView::Active => ui.loading = !ui.has_snapshot,
            ConnectionsView::Statistics => ui.stats.loading = !ui.stats.has_snapshot,
        }
        if ui.outbound_filter == "adapter"
            && !ui
                .snapshot
                .connections
                .iter()
                .any(|item| item.outbound == "adapter")
        {
            ui.outbound_filter = "all".into();
        }
        self.connections_reload_current(false);
    }

    pub(crate) fn connections_on_page_leave(&mut self) {
        self.connections_ui.poll_generation += 1;
        self.connections_ui.context_menu_id = None;
    }

    // ---- DNS resolution history -----------------------------------------

    pub(crate) fn dns_records_query(&self) -> DNSRecordsQuery {
        DNSRecordsQuery {
            limit: design::DNS_RECORDS_PAGE_SIZE,
            offset: self
                .dns_records_ui
                .page
                .saturating_mul(design::DNS_RECORDS_PAGE_SIZE),
            query: self.dns_history_query.trim().to_string(),
            record_type: dns_record_type_filter_param(self.dns_history_type).to_string(),
            outcome: dns_outcome_filter_param(self.dns_history_outcome).to_string(),
        }
    }

    pub(crate) fn dns_export_query_for_scope(&self) -> DNSRecordsQuery {
        let all = self.dns_export_ui.scope == "all";
        DNSRecordsQuery {
            limit: linkpilot_ipc::MAX_DNS_EXPORT_RECORDS,
            offset: 0,
            query: if all {
                String::new()
            } else {
                self.dns_history_query.trim().to_string()
            },
            record_type: if all {
                "all".to_string()
            } else {
                dns_record_type_filter_param(self.dns_history_type).to_string()
            },
            outcome: if all {
                "all".to_string()
            } else {
                dns_outcome_filter_param(self.dns_history_outcome).to_string()
            },
        }
    }

    pub(crate) fn load_dns_records(&mut self, manual: bool) {
        if manual {
            self.dns_records_ui.page = 0;
        }
        if !self.connected() || self.dns_records_ui.clearing {
            return;
        }
        if self.dns_records_ui.request_active || self.inflight.contains(&LoadKind::DnsRecords) {
            if manual {
                self.dns_records_ui.discard_next_reply = true;
            }
            return;
        }
        self.dns_records_ui.request_active = true;
        if manual {
            self.dns_records_ui.refreshing = true;
        } else if !self.dns_records_ui.has_snapshot {
            self.dns_records_ui.loading = true;
        }
        self.start_load(LoadKind::DnsRecords);
    }

    fn dns_records_reload_with_current_query(&mut self) {
        if !self.connected() || self.dns_records_ui.clearing {
            return;
        }
        if self.dns_records_ui.request_active || self.inflight.contains(&LoadKind::DnsRecords) {
            self.dns_records_ui.discard_next_reply = true;
        } else {
            self.load_dns_records(false);
        }
    }

    pub(crate) fn dns_records_set_page(&mut self, page: usize) {
        if page == self.dns_records_ui.page {
            return;
        }
        self.dns_records_ui.page = page;
        self.dns_records_reload_with_current_query();
    }

    pub(crate) fn dns_records_filters_changed(&mut self) {
        self.dns_records_ui.page = 0;
        self.dns_records_reload_with_current_query();
    }

    pub(crate) fn dns_records_schedule_poll(&mut self) {
        let generation = {
            let ui = &mut self.dns_records_ui;
            ui.poll_generation += 1;
            ui.poll_generation
        };
        if self.page != Page::Dns || !self.connected() {
            return;
        }
        let Some(delay) = self.poll_delay(DNS_RECORDS_POLL_INTERVAL) else {
            return;
        };
        self.start_timer(format!("dns-records-poll|{generation}"), delay);
    }

    pub(crate) fn dns_records_on_page_enter(&mut self) {
        let ui = &mut self.dns_records_ui;
        ui.poll_generation += 1;
        ui.loading = !ui.has_snapshot;
        self.load_dns_records(false);
    }

    pub(crate) fn dns_records_on_page_leave(&mut self) {
        self.dns_records_ui.poll_generation += 1;
    }

    pub(crate) fn clear_dns_records(&mut self) {
        if !self.connected() || self.dns_records_ui.clearing {
            return;
        }
        self.dns_records_ui.clearing = true;
        self.dns_records_ui.clear_error = None;
        self.start_op(OpTag::DnsClearRecords);
    }

    // ---- DNS cache inspection / deletion & history export ---------------

    pub(crate) fn open_dns_cache(&mut self) {
        if !self.connected() {
            self.dns_cache_ui.open = true;
            self.dns_cache_ui.loading = false;
            self.dns_cache_ui.refreshing = false;
            self.dns_cache_ui.delete_error = None;
            if !self.dns_cache_ui.has_snapshot {
                self.dns_cache_ui.error =
                    tr(self.lang, "后端未连接", "Backend is not connected").to_string();
            }
            return;
        }
        self.dns_cache_ui.open = true;
        self.dns_cache_ui.delete_error = None;
        self.load_dns_cache(true);
    }

    pub(crate) fn close_dns_cache(&mut self) {
        let ui = &mut self.dns_cache_ui;
        ui.open = false;
        ui.request = ui.request.wrapping_add(1);
        ui.loading = false;
        ui.refreshing = false;
    }

    pub(crate) fn load_dns_cache(&mut self, manual: bool) {
        if !self.connected() {
            let ui = &mut self.dns_cache_ui;
            ui.loading = false;
            ui.refreshing = false;
            return;
        }
        let request = {
            let ui = &mut self.dns_cache_ui;
            ui.request = ui.request.wrapping_add(1);
            if !ui.has_snapshot {
                ui.loading = true;
            }
            if manual {
                ui.refreshing = true;
            }
            ui.request
        };
        self.start_op(OpTag::DnsCacheEntries { request });
    }

    pub(crate) fn dns_cache_entries_done(&mut self, request: u64, result: Result<Value, IpcError>) {
        if request != self.dns_cache_ui.request {
            return;
        }
        let ui = &mut self.dns_cache_ui;
        ui.loading = false;
        ui.refreshing = false;
        match decode_reply::<DNSCacheSnapshot>(result) {
            Ok(snapshot) => {
                ui.snapshot = snapshot;
                ui.has_snapshot = true;
                ui.error.clear();
            }
            Err(error) => {
                ui.error = error;
            }
        }
    }

    pub(crate) fn delete_dns_cache_entry(&mut self, id: &str) {
        let id = id.trim();
        if id.is_empty() || !self.dns_cache_ui.deleting_id.is_empty() {
            return;
        }
        if let Err(error) = linkpilot_ipc::validate_dns_cache_entry_id(id) {
            self.toast_error(error);
            return;
        }
        self.dns_cache_ui.deleting_id = id.to_string();
        self.dns_cache_ui.delete_error = None;
        let request = self.dns_cache_ui.request;
        self.start_op(OpTag::DnsDeleteCacheEntry {
            id: id.to_string(),
            request,
        });
    }

    pub(crate) fn dns_delete_cache_entry_done(
        &mut self,
        id: &str,
        request: u64,
        result: Result<Value, IpcError>,
    ) {
        let lang = self.lang;
        let decoded = decode_reply::<DNSDeleteCacheEntryResult>(result);
        let outcome: u8;
        let mut error_text = String::new();
        {
            let ui = &mut self.dns_cache_ui;
            if ui.deleting_id == id {
                ui.deleting_id.clear();
            }
            match &decoded {
                Ok(reply) if reply.deleted => {
                    outcome = 1;
                    ui.delete_error = None;
                    if request == ui.request {
                        if let Some(index) =
                            ui.snapshot.entries.iter().position(|entry| entry.id == id)
                        {
                            ui.snapshot.entries.remove(index);
                        }
                        let remaining = ui.snapshot.entries.len() as i32;
                        if ui.snapshot.total > remaining {
                            ui.snapshot.total -= 1;
                        }
                        if ui.snapshot.total < remaining {
                            ui.snapshot.total = remaining;
                        }
                    }
                }
                Ok(_) => {
                    outcome = 2;
                    ui.delete_error = Some(
                        tr(lang, "缓存条目已不存在", "The cache entry no longer exists")
                            .to_string(),
                    );
                }
                Err(error) => {
                    outcome = 3;
                    error_text = error.clone();
                    ui.delete_error = Some(error.clone());
                }
            }
        }
        if outcome == 1 {
            self.ok_toast("已删除缓存条目", "Cache entry removed");
        } else if outcome == 2 {
            self.info_toast("缓存条目已不存在", "The cache entry no longer exists");
            self.load_dns_cache(true);
        } else {
            let prefix = tr(lang, "删除缓存条目失败", "Failed to remove cache entry");
            self.toast_error(prefix.to_string() + " · " + &error_text);
        }
    }

    pub(crate) fn open_dns_export(&mut self) {
        if self.dns_export_ui.pending {
            return;
        }
        let config_dir = self
            .settings
            .as_ref()
            .map(|snapshot| dns_export_config_dir(&snapshot.config_path))
            .unwrap_or_default();
        let format = if self.dns_export_ui.format == "csv" {
            "csv"
        } else {
            "json"
        };
        let now_seconds = now_ms() / 1000;
        self.dns_export_ui = DnsExportUi {
            open: true,
            format: format.to_string(),
            scope: "filtered".to_string(),
            path: dns_export_default_path(&config_dir, format, now_seconds),
            pending: false,
            error: None,
        };
    }

    pub(crate) fn close_dns_export(&mut self) {
        if self.dns_export_ui.pending {
            return;
        }
        self.dns_export_ui.open = false;
        self.dns_export_ui.error = None;
    }

    pub(crate) fn dns_export_records_for_scope(&self) -> Vec<DNSRecord> {
        let records = &self.dns_records_ui.snapshot.records;
        if self.dns_export_ui.scope == "all" {
            records.clone()
        } else {
            filter_dns_records(
                records,
                &self.dns_history_query,
                self.dns_history_type,
                self.dns_history_outcome,
            )
        }
    }

    pub(crate) fn start_dns_export(&mut self) {
        if self.dns_export_ui.pending {
            return;
        }
        let path = self.dns_export_ui.path.trim().to_string();
        let format = self.dns_export_ui.format.trim().to_ascii_lowercase();
        let paged = dns_snapshot_has_page_metadata(&self.dns_records_ui.snapshot);
        let records = self.dns_export_records_for_scope();
        let count = if paged {
            let info = dns_records_page_info(
                &self.dns_records_ui.snapshot,
                self.dns_records_ui.page,
                design::DNS_RECORDS_PAGE_SIZE,
                &self.dns_history_query,
                self.dns_history_type,
                self.dns_history_outcome,
            );
            if self.dns_export_ui.scope == "all" {
                info.total
            } else {
                info.filtered_total
            }
        } else {
            records.len()
        };
        let validation = linkpilot_ipc::validate_path(&path)
            .and_then(|_| linkpilot_ipc::validate_dns_export(&format, count));
        if let Err(error) = validation {
            self.dns_export_ui.error = Some(error.clone());
            let lang = self.lang;
            self.push_toast(
                tr(lang, "导出失败", "Export failed").to_string() + " · " + &error,
                ToastKind::Error,
            );
            return;
        }
        self.dns_export_ui.path = path.clone();
        self.dns_export_ui.format = format.clone();
        self.dns_export_ui.pending = true;
        self.dns_export_ui.error = None;
        if paged {
            let query = self.dns_export_query_for_scope();
            self.start_op(OpTag::DnsExportRecordsPage {
                path,
                format,
                query,
            });
        } else {
            self.start_op(OpTag::DnsExportRecords {
                path,
                format,
                records,
            });
        }
    }

    /// Starts one resolver test lookup with the same client-side domain
    /// validation the IPC client enforces.
    pub(crate) fn start_dns_test_resolve(&mut self) {
        if self.dns_test_ui.loading {
            return;
        }
        let domain = self.dns_test_ui.domain.trim().to_string();
        if domain.is_empty() {
            self.dns_test_ui.result = None;
            self.dns_test_ui.error = tr(
                self.lang,
                "请输入要测试解析的域名",
                "Enter a domain to test",
            )
            .to_string();
            return;
        }
        if domain.len() > 253 || domain.chars().any(|c| c.is_whitespace() || c.is_control()) {
            self.dns_test_ui.result = None;
            self.dns_test_ui.error =
                tr(self.lang, "域名格式无效", "Invalid domain name").to_string();
            return;
        }
        self.dns_test_ui.error.clear();
        if !self.connected() {
            return;
        }
        self.dns_test_ui.loading = true;
        self.dns_test_ui.result = None;
        self.dns_test_ui.error.clear();
        self.start_op(OpTag::DnsTestResolve { domain });
    }

    /// Validates the routing test dialog fields and starts one saved-config
    /// match evaluation. Works while the engine is stopped.
    pub(crate) fn start_routing_test_match(&mut self) {
        if self.routing_test_ui.loading {
            return;
        }
        let parsed = parse_routing_test_fields(
            self.lang,
            &self.routing_test_ui.domain,
            &self.routing_test_ui.ip,
            &self.routing_test_ui.process_name,
            &self.routing_test_ui.port,
        );
        let (domain, ip, process_name, port) = match parsed {
            Ok(values) => values,
            Err(message) => {
                self.routing_test_ui.result = None;
                self.routing_test_ui.error = message;
                return;
            }
        };
        self.routing_test_ui.error.clear();
        if !self.connected() {
            return;
        }
        self.routing_test_ui.loading = true;
        self.routing_test_ui.result = None;
        self.routing_test_ui.error.clear();
        self.start_op(OpTag::RoutingTestMatch {
            domain,
            ip,
            process_name,
            port,
        });
    }

    pub(crate) fn connections_sort_by(&mut self, key: ConnectionSortKey) {
        let default_ascending = match key {
            ConnectionSortKey::Process => true,
            ConnectionSortKey::Destination => true,
            ConnectionSortKey::Policy => true,
            ConnectionSortKey::Traffic => false,
            ConnectionSortKey::Duration => false,
            ConnectionSortKey::Created => false,
        };
        let ui = &mut self.connections_ui;
        if ui.sort.key == key {
            ui.sort.ascending = !ui.sort.ascending;
        } else {
            ui.sort.key = key;
            ui.sort.ascending = default_ascending;
        }
    }

    pub(crate) fn open_quick_rule(
        &mut self,
        connection: ConnectionView,
        match_type: &str,
        value: &str,
    ) {
        if value.trim().is_empty() {
            return;
        }
        let selection = QuickRuleSelection {
            connection_id: connection.id,
            connection,
            match_type: match_type.to_string(),
            value: value.trim().to_string(),
        };
        let request = {
            let ui = &mut self.connections_ui;
            ui.quick_rule_request += 1;
            ui.context_menu_id = None;
            ui.quick_rule_open = true;
            ui.quick_rule = Some(QuickRuleUi {
                selection: selection.clone(),
                snapshot: RoutingSnapshot::default(),
                outbound: String::new(),
                preview: None,
                loading: true,
                saving: false,
                save_error: String::new(),
                request: ui.quick_rule_request,
            });
            ui.quick_rule_request
        };
        self.start_op(OpTag::ConnectionsQuickOpen { selection, request });
    }

    pub(crate) fn request_quick_preview(
        &mut self,
        selection: QuickRuleSelection,
        outbound: String,
        existing: Vec<RoutingRule>,
        request: u64,
    ) {
        self.start_op(OpTag::ConnectionsQuickPreview {
            selection,
            outbound,
            existing,
            request,
        });
    }

    pub(crate) fn open_quick_rule_preview(&mut self, outbound: &str) {
        let Some(quick) = self.connections_ui.quick_rule.clone() else {
            return;
        };
        let request = {
            let ui = &mut self.connections_ui;
            ui.quick_rule_request += 1;
            ui.quick_rule_request
        };
        if let Some(current) = self.connections_ui.quick_rule.as_mut() {
            current.request = request;
            current.outbound = outbound.to_string();
            current.preview = None;
            current.loading = true;
            current.save_error.clear();
        }
        let existing = quick.snapshot.rules.clone();
        self.request_quick_preview(quick.selection, outbound.to_string(), existing, request);
    }

    pub(crate) fn close_quick_rule(&mut self) {
        let ui = &mut self.connections_ui;
        ui.quick_rule_request += 1;
        ui.quick_rule_open = false;
        ui.quick_rule = None;
    }

    pub(crate) fn save_quick_rule(&mut self) {
        let Some(quick) = self.connections_ui.quick_rule.clone() else {
            return;
        };
        if quick.outbound.is_empty()
            || quick.loading
            || quick.saving
            || quick.request != self.connections_ui.quick_rule_request
        {
            return;
        }
        let confirmed = quick
            .preview
            .as_ref()
            .and_then(|preview| preview.items.first())
            .filter(|item| item.status == "conflict")
            .map(|item| item.existing_outbound.clone());
        if let Some(current) = self.connections_ui.quick_rule.as_mut() {
            current.saving = true;
            current.save_error.clear();
        }
        let phase = self.connections_ui.snapshot.phase.clone();
        let mode = self.connections_ui.snapshot.mode.clone();
        self.start_op(OpTag::ConnectionsQuickSave {
            selection: quick.selection,
            outbound: quick.outbound,
            confirmed_existing: confirmed,
            phase,
            mode,
        });
    }

    pub(crate) fn connections_quick_open_done(
        &mut self,
        request: u64,
        result: Result<Value, IpcError>,
    ) {
        if request != self.connections_ui.quick_rule_request {
            return;
        }
        let lang = self.lang;
        match decode_reply::<RoutingSnapshot>(result) {
            Ok(snapshot) => {
                let Some(selection) = self
                    .connections_ui
                    .quick_rule
                    .as_ref()
                    .map(|quick| quick.selection.clone())
                else {
                    return;
                };
                let outbound = pages::preferred_connection_rule_outbound(
                    &selection.connection,
                    &snapshot.outbounds,
                );
                let existing = snapshot.rules.clone();
                if let Some(quick) = self.connections_ui.quick_rule.as_mut() {
                    quick.snapshot = snapshot;
                    quick.outbound = outbound.clone();
                    if outbound.is_empty() {
                        quick.loading = false;
                    }
                }
                if !outbound.is_empty() {
                    self.request_quick_preview(selection, outbound, existing, request);
                }
            }
            Err(error) => {
                if let Some(quick) = self.connections_ui.quick_rule.as_mut() {
                    quick.loading = false;
                }
                self.connections_ui.quick_rule_open = false;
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

    pub(crate) fn connections_quick_preview_done(
        &mut self,
        request: u64,
        result: Result<Value, IpcError>,
    ) {
        if request != self.connections_ui.quick_rule_request {
            return;
        }
        let lang = self.lang;
        match decode_reply::<RoutingBatchPreview>(result) {
            Ok(preview) => {
                if let Some(quick) = self.connections_ui.quick_rule.as_mut() {
                    quick.preview = Some(preview);
                    quick.loading = false;
                }
            }
            Err(error) => {
                if let Some(quick) = self.connections_ui.quick_rule.as_mut() {
                    quick.preview = None;
                    quick.loading = false;
                }
                self.push_toast(
                    format!(
                        "{} · {}",
                        tr(lang, "无法检查分流规则", "Unable to check routing rule"),
                        error
                    ),
                    ToastKind::Error,
                );
            }
        }
    }

    pub(crate) fn connections_quick_save_done(
        &mut self,
        selection: QuickRuleSelection,
        _outbound: String,
        phase: String,
        mode: String,
        result: Result<Value, IpcError>,
    ) {
        let lang = self.lang;
        let matches = self
            .connections_ui
            .quick_rule
            .as_ref()
            .map(|quick| quick.selection.same(&selection))
            .unwrap_or(false);
        match result {
            Ok(value) => {
                let kind = value
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                match kind.as_str() {
                    "saved" => {
                        self.connections_ui.quick_rule_open = false;
                        self.connections_ui.quick_rule = None;
                        let saved: RoutingSnapshot = serde_json::from_value(
                            value.get("saved").cloned().unwrap_or(Value::Null),
                        )
                        .unwrap_or_default();
                        let was_conflict = value
                            .get("was_conflict")
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                        let outbound = value
                            .get("outbound")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string();
                        let match_type = value
                            .get("match_type")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string();
                        let rule_value = value
                            .get("value")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string();
                        let type_label = pages::routing_short_type_label(lang, &match_type);
                        let outbound_label =
                            pages::quick_outbound_label(lang, &outbound, &saved.outbounds);
                        let saved_rule = if lang == Lang::Zh {
                            format!("{} {} 已指向{}", type_label, rule_value, outbound_label)
                        } else {
                            format!("{} {} now uses {}", type_label, rule_value, outbound_label)
                        };
                        let state = pages::routing_apply_state(&saved, &phase, &mode);
                        let apply_message = match state {
                            "hot_reloaded" => tr(
                                lang,
                                "{saved}；新连接立即生效。",
                                "{saved}; new connections take effect immediately.",
                            )
                            .replace("{saved}", &saved_rule),
                            "restart_required" => {
                                if saved.restart_reason.as_deref() == Some("enable_fakeip") {
                                    tr(
                                        lang,
                                        "{saved}；请重启聚合以启用域名分流所需的 DNS 配置。",
                                        "{saved}; restart aggregation to enable the DNS configuration required for domain routing.",
                                    )
                                    .replace("{saved}", &saved_rule)
                                } else {
                                    tr(
                                        lang,
                                        "{saved}；请重启聚合以完整加载这项更改。",
                                        "{saved}; restart aggregation to load this change completely.",
                                    )
                                    .replace("{saved}", &saved_rule)
                                }
                            }
                            "inactive_mode" => tr(
                                lang,
                                "{saved}；分流规则仅由 TUN 模式加载，当前系统代理流量不会切换出口。",
                                "{saved}; routing rules are loaded only in TUN mode, so current system-proxy traffic will not switch egress.",
                            )
                            .replace("{saved}", &saved_rule),
                            _ => tr(
                                lang,
                                "{saved}；将在下次启动 TUN 模式时生效。",
                                "{saved}; it will take effect the next time TUN mode starts.",
                            )
                            .replace("{saved}", &saved_rule),
                        };
                        let title = if was_conflict {
                            tr(lang, "分流规则已更新", "Routing rule updated")
                        } else {
                            tr(lang, "分流规则已添加", "Routing rule added")
                        };
                        let tone = if state == "hot_reloaded" {
                            ToastKind::Success
                        } else {
                            ToastKind::Warning
                        };
                        self.push_toast(format!("{} · {}", title, apply_message), tone);
                    }
                    "duplicate" => {
                        self.connections_ui.quick_rule_open = false;
                        self.connections_ui.quick_rule = None;
                        self.push_toast(
                            format!(
                                "{} · {}",
                                tr(lang, "规则已经存在", "Rule already exists"),
                                tr(
                                    lang,
                                    "没有修改现有规则。",
                                    "Existing rules were left unchanged."
                                )
                            ),
                            ToastKind::Warning,
                        );
                    }
                    "changed" => {
                        let snapshot: RoutingSnapshot = serde_json::from_value(
                            value.get("snapshot").cloned().unwrap_or(Value::Null),
                        )
                        .unwrap_or_default();
                        let preview: RoutingBatchPreview = serde_json::from_value(
                            value.get("preview").cloned().unwrap_or(Value::Null),
                        )
                        .unwrap_or_default();
                        if let Some(quick) = self.connections_ui.quick_rule.as_mut() {
                            quick.snapshot = snapshot;
                            quick.preview = Some(preview);
                            quick.saving = false;
                        }
                        self.push_toast(
                            format!(
                                "{} · {}",
                                tr(lang, "现有规则已变化", "Existing rule changed"),
                                tr(
                                    lang,
                                    "请查看最新冲突后再次确认更新。",
                                    "Review the latest conflict before confirming the update."
                                )
                            ),
                            ToastKind::Warning,
                        );
                    }
                    "invalid" => {
                        let raw = value
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string();
                        let detail = if raw.is_empty() {
                            tr(lang, "规则内容无效", "The rule value is invalid").to_string()
                        } else {
                            raw
                        };
                        let preview = value.get("preview").cloned().and_then(|value| {
                            serde_json::from_value::<RoutingBatchPreview>(value).ok()
                        });
                        if matches {
                            if let Some(quick) = self.connections_ui.quick_rule.as_mut() {
                                quick.preview = preview;
                                quick.saving = false;
                                quick.save_error = detail.clone();
                            }
                        }
                        self.push_toast(
                            format!(
                                "{} · {}",
                                tr(lang, "无法保存分流规则", "Unable to save routing rule"),
                                detail
                            ),
                            ToastKind::Error,
                        );
                    }
                    _ => {
                        if let Some(quick) = self.connections_ui.quick_rule.as_mut() {
                            quick.saving = false;
                        }
                    }
                }
            }
            Err(error) => {
                let detail = describe_error(&error);
                if matches {
                    if let Some(quick) = self.connections_ui.quick_rule.as_mut() {
                        quick.saving = false;
                        quick.save_error = detail.clone();
                    }
                }
                self.push_toast(
                    format!(
                        "{} · {}",
                        tr(lang, "无法保存分流规则", "Unable to save routing rule"),
                        detail
                    ),
                    ToastKind::Error,
                );
            }
        }
    }
}
