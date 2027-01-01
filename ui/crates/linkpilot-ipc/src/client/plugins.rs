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

    /// Uninstalls a plugin and optionally restores applied config targets.
    /// A restore failure is reported with `uninstalled = false` and
    /// `failed_targets` rather than as an RPC error.
    pub fn plugins_uninstall_with_restore(
        &self,
        id: &str,
        restore_config: bool,
    ) -> Result<PluginUninstallResult, IpcError> {
        let id = id.trim();
        validate_plugin_id(id).map_err(IpcError::Validation)?;
        self.phase1(
            "plugins.uninstall",
            json!({"id": id, "restore_config": restore_config}),
            Some(Duration::from_secs(60)),
        )
    }

    pub fn plugins_repositories(&self) -> Result<Vec<PluginRepositoryInfo>, IpcError> {
        let result: PluginRepositoriesResult =
            self.phase1("plugins.repositories", json!({}), None)?;
        Ok(result.repositories)
    }

    pub fn plugins_repository_add(
        &self,
        url: &str,
        id: &str,
        name: &str,
    ) -> Result<Vec<PluginRepositoryInfo>, IpcError> {
        validate_plugin_repository_url(url).map_err(IpcError::Validation)?;
        let id = id.trim();
        if !id.is_empty() {
            validate_plugin_repository_id(id).map_err(IpcError::Validation)?;
        }
        validate_plugin_repository_name(name).map_err(IpcError::Validation)?;
        let result: PluginRepositoriesResult = self.phase1(
            "plugins.repositoryAdd",
            json!({
                "url": url.trim(),
                "id": id,
                "name": name.trim(),
            }),
            Some(Duration::from_secs(60)),
        )?;
        Ok(result.repositories)
    }

    pub fn plugins_repository_remove(
        &self,
        id: &str,
    ) -> Result<Vec<PluginRepositoryInfo>, IpcError> {
        let id = id.trim();
        validate_plugin_repository_id(id).map_err(IpcError::Validation)?;
        let result: PluginRepositoriesResult = self.phase1(
            "plugins.repositoryRemove",
            json!({"id": id}),
            Some(Duration::from_secs(20)),
        )?;
        Ok(result.repositories)
    }

    pub fn plugins_refresh_repositories(
        &self,
        id: Option<&str>,
    ) -> Result<PluginRepositoryRefreshResult, IpcError> {
        let id = id.unwrap_or("").trim();
        if !id.is_empty() {
            validate_plugin_repository_id(id).map_err(IpcError::Validation)?;
        }
        self.phase1(
            "plugins.refreshRepositories",
            json!({"id": id}),
            Some(Duration::from_secs(120)),
        )
    }

    pub fn plugins_catalog(&self, refresh: bool) -> Result<PluginCatalog, IpcError> {
        self.phase1(
            "plugins.catalog",
            json!({"refresh": refresh}),
            Some(Duration::from_secs(120)),
        )
    }

    pub fn plugins_install_from_repository(
        &self,
        id: &str,
        version: Option<&str>,
    ) -> Result<PluginRepositoryInstallResult, IpcError> {
        let id = id.trim();
        validate_plugin_id(id).map_err(IpcError::Validation)?;
        let version = version.unwrap_or("").trim();
        if !version.is_empty() {
            validate_plugin_version(version).map_err(IpcError::Validation)?;
        }
        self.phase1(
            "plugins.installFromRepository",
            json!({"id": id, "version": version}),
            Some(Duration::from_secs(120)),
        )
    }

    pub fn plugins_upgrade_from_repository(
        &self,
        id: &str,
    ) -> Result<PluginRepositoryInstallResult, IpcError> {
        let id = id.trim();
        validate_plugin_id(id).map_err(IpcError::Validation)?;
        self.phase1(
            "plugins.upgradeFromRepository",
            json!({"id": id}),
            Some(Duration::from_secs(120)),
        )
    }

    pub fn plugins_check_updates(&self) -> Result<Vec<PluginUpdateInfo>, IpcError> {
        let result: PluginUpdatesResult = self.phase1(
            "plugins.checkUpdates",
            json!({}),
            Some(Duration::from_secs(60)),
        )?;
        Ok(result.updates)
    }

    pub fn plugins_preview_uninstall(&self, id: &str) -> Result<PluginUninstallPreview, IpcError> {
        let id = id.trim();
        validate_plugin_id(id).map_err(IpcError::Validation)?;
        self.phase1(
            "plugins.previewUninstall",
            json!({"id": id}),
            Some(Duration::from_secs(20)),
        )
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
