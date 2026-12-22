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
