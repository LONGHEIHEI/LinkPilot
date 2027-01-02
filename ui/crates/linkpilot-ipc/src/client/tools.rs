//! Diagnostics, MTU, TUN/WFP and DNS RPC helpers.

use super::*;

impl BackendClient {
    // Diagnostics.

    pub fn diagnostics_latest(&self) -> Result<Value, IpcError> {
        self.phase1_ok("diagnostics.latest", json!({}), None)
    }

    pub fn diagnostics_run(&self, adapter_ids: &[String]) -> Result<Value, IpcError> {
        self.request(
            "diagnostics.run",
            json!({"adapter_ids": adapter_ids}),
            Some(Duration::from_secs(90)),
        )
    }

    pub fn diagnostics_cancel(&self) -> Result<Value, IpcError> {
        self.phase1_ok("diagnostics.cancel", json!({}), None)
    }

    pub fn diagnostics_logs(&self) -> Result<Value, IpcError> {
        self.phase1_ok("diagnostics.logs", json!({}), None)
    }

    pub fn diagnostics_export_logs(&self, path: &str) -> Result<String, IpcError> {
        validate_path(path).map_err(IpcError::Validation)?;
        let result: Value =
            self.request("diagnostics.exportLogs", json!({"path": path.trim()}), None)?;
        result
            .get("path")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| IpcError::Protocol("diagnostics.exportLogs result missing path".into()))
    }

    pub fn diagnostics_open_log_directory(&self) -> Result<(), IpcError> {
        let _: Value = self.request("diagnostics.openLogDirectory", json!({}), None)?;
        Ok(())
    }

    // Network self-check.

    /// Runs the read-only network self-check. `scope` is optional; an empty or
    /// missing value means `all`, and `local` / `connectivity` narrow the checks.
    pub fn network_diagnose(&self, scope: Option<&str>) -> Result<NetworkDiagnosis, IpcError> {
        let scope = validate_network_scope(scope.unwrap_or("")).map_err(IpcError::Validation)?;
        self.phase1(
            "network.diagnose",
            json!({"scope": scope}),
            Some(Duration::from_secs(30)),
        )
    }

    /// Runs allowlisted repair actions (`tun.cleanup_stale`,
    /// `system_proxy.restore`). Empty `actions` defaults to the full allowlist;
    /// non-dry-run repairs require `confirm = true`.
    pub fn network_repair(
        &self,
        actions: &[String],
        confirm: bool,
        dry_run: bool,
    ) -> Result<NetworkRepairResult, IpcError> {
        let actions = validate_network_repair_actions(actions, confirm, dry_run)
            .map_err(IpcError::Validation)?;
        self.phase1(
            "network.repair",
            json!({"actions": actions, "confirm": confirm, "dry_run": dry_run}),
            Some(Duration::from_secs(120)),
        )
    }

    // MTU / TUN / WFP.

    pub fn mtu_current(&self, adapter_id: &str) -> Result<Value, IpcError> {
        self.phase1_ok(
            "mtu.current",
            json!({"adapter_id": adapter_id}),
            Some(Duration::from_secs(20)),
        )
    }

    pub fn mtu_detect(&self, adapter_id: &str, target: &str) -> Result<Value, IpcError> {
        self.request(
            "mtu.detect",
            json!({"adapter_id": adapter_id, "target": target}),
            Some(Duration::from_secs(60)),
        )
    }

    pub fn mtu_cancel(&self) -> Result<Value, IpcError> {
        self.phase1_ok("mtu.cancel", json!({}), None)
    }

    pub fn mtu_apply(&self, adapter_id: &str) -> Result<Value, IpcError> {
        self.phase1_ok(
            "mtu.apply",
            json!({"adapter_id": adapter_id}),
            Some(Duration::from_secs(20)),
        )
    }

    pub fn mtu_restore(&self, adapter_id: &str) -> Result<Value, IpcError> {
        self.phase1_ok(
            "mtu.restore",
            json!({"adapter_id": adapter_id}),
            Some(Duration::from_secs(20)),
        )
    }

    pub fn tun_preflight(&self, adapter_ids: &[String]) -> Result<Value, IpcError> {
        self.phase1_ok(
            "tun.preflight",
            json!({"adapter_ids": adapter_ids}),
            Some(Duration::from_secs(30)),
        )
    }

    pub fn tun_latest(&self) -> Result<Value, IpcError> {
        self.phase1_ok("tun.latest", json!({}), None)
    }

    pub fn wfp_repair(&self) -> Result<Value, IpcError> {
        self.phase1_ok("wfp.repair", json!({}), Some(Duration::from_secs(30)))
    }

    pub fn dns_clear_cache(&self) -> Result<Value, IpcError> {
        self.phase1_ok("dns.clearCache", json!({}), Some(Duration::from_secs(10)))
    }

    pub fn dns_cache_entries(&self) -> Result<DNSCacheSnapshot, IpcError> {
        self.phase1("dns.cacheEntries", json!({}), Some(Duration::from_secs(20)))
    }

    pub fn dns_delete_cache_entry(&self, id: &str) -> Result<bool, IpcError> {
        validate_dns_cache_entry_id(id).map_err(IpcError::Validation)?;
        let result: DNSDeleteCacheEntryResult = self.phase1(
            "dns.deleteCacheEntry",
            json!({"id": id.trim()}),
            Some(Duration::from_secs(10)),
        )?;
        Ok(result.deleted)
    }

    pub fn engine_export_traffic_stats(
        &self,
        path: &str,
        format: &str,
        rows: &[TrafficClosedConnection],
    ) -> Result<String, IpcError> {
        validate_path(path).map_err(IpcError::Validation)?;
        validate_traffic_export(format, rows.len()).map_err(IpcError::Validation)?;
        let format = format.trim().to_ascii_lowercase();
        let result: Value = self.request(
            "engine.exportTrafficStats",
            json!({"path": path.trim(), "format": format, "rows": rows}),
            Some(Duration::from_secs(20)),
        )?;
        result
            .get("path")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| {
                IpcError::Protocol("engine.exportTrafficStats result missing path".into())
            })
    }

    pub fn dns_export_records(
        &self,
        path: &str,
        format: &str,
        records: &[DNSRecord],
    ) -> Result<String, IpcError> {
        validate_path(path).map_err(IpcError::Validation)?;
        validate_dns_export(format, records.len()).map_err(IpcError::Validation)?;
        let format = format.trim().to_ascii_lowercase();
        let result: Value = self.request(
            "dns.exportRecords",
            json!({"path": path.trim(), "format": format, "records": records}),
            Some(Duration::from_secs(20)),
        )?;
        result
            .get("path")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| IpcError::Protocol("dns.exportRecords result missing path".into()))
    }

    pub fn dns_records(&self) -> Result<DNSRecordsSnapshot, IpcError> {
        self.phase1("dns.records", json!({}), Some(Duration::from_secs(20)))
    }

    /// Requests one filtered page of DNS resolution history. Use `limit: 0`
    /// for the legacy unbounded read.
    pub fn dns_records_page(
        &self,
        query: &DNSRecordsQuery,
    ) -> Result<DNSRecordsSnapshot, IpcError> {
        validate_dns_records_query(
            query.limit,
            &query.query,
            &query.record_type,
            &query.outcome,
        )
        .map_err(IpcError::Validation)?;
        self.phase1(
            "dns.records",
            json!({
                "limit": query.limit,
                "offset": query.offset,
                "query": query.query.trim(),
                "record_type": query.record_type.trim().to_ascii_lowercase(),
                "outcome": query.outcome.trim().to_ascii_lowercase(),
            }),
            Some(Duration::from_secs(20)),
        )
    }

    /// Reads the resolver observability snapshot. A stopped engine returns a
    /// snapshot with `status = None` rather than an error.
    pub fn dns_status(&self) -> Result<DNSStatusSnapshot, IpcError> {
        self.phase1("dns.status", json!({}), Some(Duration::from_secs(10)))
    }

    pub fn dns_clear_records(&self) -> Result<DNSClearRecordsResult, IpcError> {
        self.phase1("dns.clearRecords", json!({}), Some(Duration::from_secs(10)))
    }

    pub fn dns_test_resolve(&self, domain: &str) -> Result<DNSTestResolveResult, IpcError> {
        let domain = domain.trim();
        if domain.is_empty() {
            return Err(IpcError::Validation("domain is required".into()));
        }
        if domain.len() > 253 || domain.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(IpcError::Validation("domain is invalid".into()));
        }
        self.phase1(
            "dns.testResolve",
            json!({"domain": domain}),
            Some(Duration::from_secs(16)),
        )
    }

    // Appearance.

    pub fn appearance_snapshot(&self) -> Result<String, IpcError> {
        let result: Value = self.request("appearance.snapshot", json!({}), None)?;
        result
            .get("payload")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| IpcError::Protocol("appearance.snapshot result missing payload".into()))
    }

    pub fn appearance_update(&self, payload: &str) -> Result<String, IpcError> {
        let result: Value = self.request(
            "appearance.update",
            json!({"payload": payload}),
            Some(Duration::from_secs(20)),
        )?;
        result
            .get("payload")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| IpcError::Protocol("appearance.update result missing payload".into()))
    }

    pub fn appearance_import_wallpaper(
        &self,
        path: &str,
        payload: Option<&str>,
    ) -> Result<String, IpcError> {
        validate_path(path).map_err(IpcError::Validation)?;
        let mut params = json!({"path": path.trim()});
        if let Some(payload) = payload {
            params["payload"] = json!(payload);
        }
        let result: Value = self.request(
            "appearance.importWallpaper",
            params,
            Some(Duration::from_secs(30)),
        )?;
        result
            .get("payload")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| {
                IpcError::Protocol("appearance.importWallpaper result missing payload".into())
            })
    }

    // Updater.
}
