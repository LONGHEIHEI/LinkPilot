//! Routing, blocked-domain and rule-set RPC helpers.

use super::*;

impl BackendClient {
    // Blocked domains.

    pub fn blocked_domains_add(&self, adapter: &str, domain: &str) -> Result<(), IpcError> {
        let _: Value = self.request(
            "blockedDomains.add",
            json!({"adapter": adapter, "domain": domain}),
            None,
        )?;
        Ok(())
    }

    pub fn blocked_domains_replace_runtime(&self, entries: &[Value]) -> Result<(), IpcError> {
        let _: Value = self.request(
            "blockedDomains.replaceRuntime",
            json!({"entries": entries}),
            Some(Duration::from_secs(20)),
        )?;
        Ok(())
    }

    // Routing / rule sets.

    pub fn routing_save(
        &self,
        rules: &[RoutingRule],
        order: &[String],
        revision: Option<&str>,
    ) -> Result<RoutingSnapshot, IpcError> {
        let mut params = json!({"rules": rules, "order": order});
        if let Some(revision) = revision {
            params["revision"] = json!(revision);
        }
        self.phase1("routing.save", params, Some(Duration::from_secs(20)))
    }

    pub fn routing_validate(
        &self,
        rule: &RoutingRule,
        existing: &[RoutingRule],
    ) -> Result<Value, IpcError> {
        self.phase1_ok(
            "routing.validate",
            json!({"rule": rule, "existing": existing}),
            None,
        )
    }

    /// Evaluates saved routing rules and rule sets for a test connection
    /// without starting the engine. Empty optional fields are omitted.
    pub fn routing_test_match(
        &self,
        domain: &str,
        ip: &str,
        process_name: &str,
        port: Option<u16>,
    ) -> Result<RoutingTestMatchResult, IpcError> {
        validate_routing_test_input(domain, ip, process_name, port)
            .map_err(IpcError::Validation)?;
        let mut params = serde_json::Map::new();
        let domain = domain.trim();
        if !domain.is_empty() {
            params.insert("domain".into(), json!(domain));
        }
        let ip = ip.trim();
        if !ip.is_empty() {
            params.insert("ip".into(), json!(ip));
        }
        let process_name = process_name.trim();
        if !process_name.is_empty() {
            params.insert("process_name".into(), json!(process_name));
        }
        if let Some(port) = port {
            params.insert("port".into(), json!(port));
        }
        self.phase1(
            "routing.testMatch",
            Value::Object(params),
            Some(Duration::from_secs(20)),
        )
    }

    /// Read-only conflict and priority analysis for a draft or saved routing
    /// configuration. Omitting `config` analyzes the saved setting.
    pub fn routing_analyze(
        &self,
        config: Option<&RoutingConfigInput>,
    ) -> Result<RoutingAnalyzeResult, IpcError> {
        if let Some(config) = config {
            validate_routing_config_input(config).map_err(IpcError::Validation)?;
        }
        let params = match config {
            Some(config) => json!({"config": config}),
            None => json!({}),
        };
        self.phase1("routing.analyze", params, Some(Duration::from_secs(20)))
    }

    /// Simulates routing for one connection input against a draft or saved
    /// configuration, returning the decision, normalized input and trace steps.
    pub fn routing_simulate(
        &self,
        config: Option<&RoutingConfigInput>,
        domain: &str,
        ip: &str,
        process_name: &str,
        port: Option<u16>,
    ) -> Result<RoutingSimulateResult, IpcError> {
        if let Some(config) = config {
            validate_routing_config_input(config).map_err(IpcError::Validation)?;
        }
        validate_routing_simulate_input(domain, ip, process_name, port)
            .map_err(IpcError::Validation)?;
        let mut input = serde_json::Map::new();
        let domain = domain.trim();
        if !domain.is_empty() {
            input.insert("domain".into(), json!(domain));
        }
        let ip = ip.trim();
        if !ip.is_empty() {
            input.insert("ip".into(), json!(ip));
        }
        let process_name = process_name.trim();
        if !process_name.is_empty() {
            input.insert("process_name".into(), json!(process_name));
        }
        if let Some(port) = port {
            input.insert("port".into(), json!(port));
        }
        let mut params = serde_json::Map::new();
        params.insert("input".into(), Value::Object(input));
        if let Some(config) = config {
            params.insert("config".into(), json!(config));
        }
        self.phase1(
            "routing.simulate",
            Value::Object(params),
            Some(Duration::from_secs(20)),
        )
    }

    /// Compares two routing configurations (before defaults to the saved
    /// setting) without persisting anything.
    pub fn routing_diff(
        &self,
        before: Option<&RoutingDiffConfigInput>,
        after: &RoutingDiffConfigInput,
    ) -> Result<RoutingDiffResult, IpcError> {
        validate_routing_diff_config(after).map_err(IpcError::Validation)?;
        validate_routing_diff_input(before, after).map_err(IpcError::Validation)?;
        let params = match before {
            Some(before) => json!({"before": before, "after": after}),
            None => json!({"after": after}),
        };
        self.phase1("routing.diff", params, Some(Duration::from_secs(20)))
    }

    pub fn routing_list_processes(&self) -> Result<Vec<String>, IpcError> {
        self.phase1(
            "routing.listProcesses",
            json!({}),
            Some(Duration::from_secs(20)),
        )
    }

    pub fn routing_preview_batch(
        &self,
        match_type: &str,
        values: &[String],
        outbound: &str,
        existing: &[RoutingRule],
    ) -> Result<Value, IpcError> {
        self.phase1(
            "routing.previewBatch",
            json!({
                "match_type": match_type,
                "values": values,
                "outbound": outbound,
                "existing": existing,
            }),
            Some(Duration::from_secs(20)),
        )
    }

    pub fn routing_list_process_choices(&self) -> Result<Vec<Value>, IpcError> {
        self.phase1(
            "routing.listProcessChoices",
            json!({}),
            Some(Duration::from_secs(20)),
        )
    }

    pub fn routing_import(&self, path: &str) -> Result<RoutingSnapshot, IpcError> {
        validate_path(path).map_err(IpcError::Validation)?;
        self.phase1(
            "routing.import",
            json!({"path": path.trim()}),
            Some(Duration::from_secs(30)),
        )
    }

    pub fn routing_export(
        &self,
        rules: &[RoutingRule],
        order: &[String],
        path: &str,
    ) -> Result<String, IpcError> {
        validate_path(path).map_err(IpcError::Validation)?;
        let result: Value = self.request(
            "routing.export",
            json!({"rules": rules, "order": order, "path": path.trim()}),
            Some(Duration::from_secs(30)),
        )?;
        result
            .get("path")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| IpcError::Protocol("routing.export result missing path".into()))
    }

    pub fn rulesets_list(&self) -> Result<Vec<Value>, IpcError> {
        self.phase1("ruleSets.list", json!({}), None)
    }

    pub fn rulesets_entries(
        &self,
        id: &str,
        query: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Value, IpcError> {
        self.phase1_ok(
            "ruleSets.entries",
            json!({"id": id, "query": query, "offset": offset, "limit": limit}),
            Some(Duration::from_secs(20)),
        )
    }

    pub fn rulesets_save(&self, sets: &[Value]) -> Result<Vec<Value>, IpcError> {
        self.phase1(
            "ruleSets.save",
            json!({"sets": sets}),
            Some(Duration::from_secs(30)),
        )
    }

    pub fn rulesets_update(&self, id: &str) -> Result<Vec<Value>, IpcError> {
        self.phase1(
            "ruleSets.update",
            json!({"id": id}),
            Some(Duration::from_secs(30)),
        )
    }

    // Diagnostics.
}
