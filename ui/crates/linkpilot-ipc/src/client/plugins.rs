//! Plugin management RPC helpers (`plugins.*`).

use super::*;

impl BackendClient {
    pub fn plugins_list(&self) -> Result<Vec<PluginInfo>, IpcError> {
        let result: PluginListResult = self.phase1("plugins.list", json!({}), None)?;
        Ok(result.plugins)
    }

    pub fn plugins_inspect(&self, id: &str) -> Result<PluginInfo, IpcError> {
        let id = id.trim();
        validate_plugin_id(id).map_err(IpcError::Validation)?;
        self.phase1("plugins.inspect", json!({"id": id}), None)
    }

    pub fn plugins_install(&self, source: &str) -> Result<PluginInfo, IpcError> {
        validate_path(source).map_err(IpcError::Validation)?;
        self.phase1(
            "plugins.install",
            json!({"source": source.trim()}),
            Some(Duration::from_secs(60)),
        )
    }

    pub fn plugins_enable(&self, id: &str) -> Result<PluginInfo, IpcError> {
        let id = id.trim();
        validate_plugin_id(id).map_err(IpcError::Validation)?;
        self.phase1(
            "plugins.enable",
            json!({"id": id}),
            Some(Duration::from_secs(30)),
        )
    }

    pub fn plugins_disable(&self, id: &str) -> Result<PluginInfo, IpcError> {
        let id = id.trim();
        validate_plugin_id(id).map_err(IpcError::Validation)?;
        self.phase1(
            "plugins.disable",
            json!({"id": id}),
            Some(Duration::from_secs(30)),
        )
    }

    pub fn plugins_configure(&self, id: &str, config: &Value) -> Result<PluginInfo, IpcError> {
        let id = id.trim();
        validate_plugin_id(id).map_err(IpcError::Validation)?;
        validate_plugin_config(config).map_err(IpcError::Validation)?;
        self.phase1(
            "plugins.configure",
            json!({"id": id, "config": config}),
            Some(Duration::from_secs(30)),
        )
    }

    pub fn plugins_uninstall(&self, id: &str) -> Result<(), IpcError> {
        let id = id.trim();
        validate_plugin_id(id).map_err(IpcError::Validation)?;
        let _: Value = self.request("plugins.uninstall", json!({"id": id}), None)?;
        Ok(())
    }

    pub fn plugins_preview_rules(
        &self,
        id: &str,
        outbound: &str,
    ) -> Result<PluginRoutingPreview, IpcError> {
        let id = id.trim();
        validate_plugin_id(id).map_err(IpcError::Validation)?;
        validate_plugin_outbound(outbound).map_err(IpcError::Validation)?;
        self.phase1(
            "plugins.previewRules",
            json!({"id": id, "outbound": outbound.trim()}),
            Some(Duration::from_secs(30)),
        )
    }

    pub fn plugins_apply_rules(
        &self,
        id: &str,
        outbound: &str,
    ) -> Result<PluginRoutingApplyResult, IpcError> {
        let id = id.trim();
        validate_plugin_id(id).map_err(IpcError::Validation)?;
        validate_plugin_outbound(outbound).map_err(IpcError::Validation)?;
        self.phase1(
            "plugins.applyRules",
            json!({"id": id, "outbound": outbound.trim()}),
            Some(Duration::from_secs(30)),
        )
    }

    pub fn plugins_preview_config(&self, id: &str) -> Result<PluginConfigPreview, IpcError> {
        let id = id.trim();
        validate_plugin_id(id).map_err(IpcError::Validation)?;
        self.phase1(
            "plugins.previewConfig",
            json!({"id": id}),
            Some(Duration::from_secs(30)),
        )
    }

    pub fn plugins_preview_url_rewrite(
        &self,
        url: &str,
    ) -> Result<PluginURLRewritePreview, IpcError> {
        validate_plugin_url_rewrite_input(url).map_err(IpcError::Validation)?;
        self.phase1(
            "plugins.previewUrlRewrite",
            json!({"url": url.trim()}),
            Some(Duration::from_secs(30)),
        )
    }

    pub fn plugins_apply_config(
        &self,
        id: &str,
        force: bool,
    ) -> Result<PluginConfigApplyResult, IpcError> {
        let id = id.trim();
        validate_plugin_id(id).map_err(IpcError::Validation)?;
        self.phase1(
            "plugins.applyConfig",
            json!({"id": id, "force": force}),
            Some(Duration::from_secs(30)),
        )
    }

    pub fn plugins_restore_config(
        &self,
        id: &str,
        target: Option<&str>,
        force: bool,
    ) -> Result<PluginConfigRestoreResult, IpcError> {
        let id = id.trim();
        validate_plugin_id(id).map_err(IpcError::Validation)?;
        let target = target.unwrap_or("").trim();
        validate_plugin_config_target(target).map_err(IpcError::Validation)?;
        self.phase1(
            "plugins.restoreConfig",
            json!({"id": id, "target": target, "force": force}),
            Some(Duration::from_secs(30)),
        )
    }

    pub fn plugins_logs(&self, id: &str, tail_bytes: Option<usize>) -> Result<String, IpcError> {
        let id = id.trim();
        validate_plugin_id(id).map_err(IpcError::Validation)?;
        let tail = validate_plugin_log_tail(tail_bytes).map_err(IpcError::Validation)?;
        let result: PluginLogsResult = self.phase1(
            "plugins.logs",
            json!({"id": id, "tail_bytes": tail}),
            Some(Duration::from_secs(20)),
        )?;
        Ok(result.log)
    }

    pub fn plugins_trusted_keys(&self) -> Result<Vec<PluginTrustedKey>, IpcError> {
        let result: PluginTrustedKeysResult =
            self.phase1("plugins.trustedKeys", json!({}), None)?;
        Ok(result.keys)
    }

    pub fn plugins_trust_key(
        &self,
        key_id: &str,
        public_key: &str,
        comment: &str,
    ) -> Result<Vec<PluginTrustedKey>, IpcError> {
        let key_id = key_id.trim();
        validate_plugin_key_id(key_id).map_err(IpcError::Validation)?;
        validate_plugin_public_key(public_key).map_err(IpcError::Validation)?;
        let result: PluginTrustedKeysResult = self.phase1(
            "plugins.trustKey",
            json!({
                "key_id": key_id,
                "public_key": public_key.trim(),
                "comment": comment.trim(),
            }),
            Some(Duration::from_secs(20)),
        )?;
        Ok(result.keys)
    }

    pub fn plugins_untrust_key(&self, key_id: &str) -> Result<Vec<PluginTrustedKey>, IpcError> {
        let key_id = key_id.trim();
        validate_plugin_key_id(key_id).map_err(IpcError::Validation)?;
        let result: PluginTrustedKeysResult = self.phase1(
            "plugins.untrustKey",
            json!({"key_id": key_id}),
            Some(Duration::from_secs(20)),
        )?;
        Ok(result.keys)
    }
}
