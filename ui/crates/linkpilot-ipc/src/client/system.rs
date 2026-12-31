//! Updater, host integration, system info and MCP RPC helpers.

use super::*;

impl BackendClient {
    // Updater.

    pub fn updater_check(&self) -> Result<Value, IpcError> {
        self.phase1_ok("updater.check", json!({}), Some(Duration::from_secs(30)))
    }

    pub fn updater_download(&self, release: &Value) -> Result<String, IpcError> {
        let result =
            self.updater_download_with_options(release, &UpdateDownloadOptions::default())?;
        Ok(result.path)
    }

    pub fn updater_download_with_options(
        &self,
        release: &Value,
        options: &UpdateDownloadOptions,
    ) -> Result<UpdateDownloadResult, IpcError> {
        let tag = release
            .get("tag_name")
            .and_then(Value::as_str)
            .unwrap_or("");
        validate_update_release_tag(tag).map_err(IpcError::Validation)?;
        let result: UpdateDownloadResult = self.phase1(
            "updater.download",
            json!({
                "release": release,
                "skip_health_check": options.skip_health_check,
                "restart": options.restart,
            }),
            Some(Duration::from_secs(120)),
        )?;
        if result.path.trim().is_empty() {
            return Err(IpcError::Protocol(
                "updater.download result missing path".into(),
            ));
        }
        Ok(result)
    }

    pub fn updater_launch_installer(&self, path: &str) -> Result<(), IpcError> {
        validate_path(path).map_err(IpcError::Validation)?;
        let _: Value = self.request(
            "updater.launchInstaller",
            json!({"path": path.trim()}),
            Some(Duration::from_secs(20)),
        )?;
        Ok(())
    }

    pub fn updater_progress(&self) -> Result<Value, IpcError> {
        self.phase1_ok("updater.progress", json!({}), None)
    }

    pub fn updater_health_check(
        &self,
        release: Option<&Value>,
    ) -> Result<UpdateHealthCheckResult, IpcError> {
        let params = match release {
            Some(release) => json!({"release": release}),
            None => json!({}),
        };
        self.phase1("updater.healthCheck", params, Some(Duration::from_secs(30)))
    }

    pub fn updater_history(&self) -> Result<UpdateHistorySnapshot, IpcError> {
        self.phase1("updater.history", json!({}), None)
    }

    pub fn updater_clear_history(&self) -> Result<UpdateHistorySnapshot, IpcError> {
        self.phase1("updater.clearHistory", json!({}), None)
    }

    pub fn updater_backups(&self) -> Result<UpdateBackupSnapshot, IpcError> {
        self.phase1("updater.backups", json!({}), None)
    }

    pub fn updater_restore_backup(&self, id: &str) -> Result<UpdateRestoreResult, IpcError> {
        validate_update_backup_id(id).map_err(IpcError::Validation)?;
        self.phase1("updater.restoreBackup", json!({"id": id.trim()}), None)
    }

    pub fn updater_delete_backup(&self, id: &str) -> Result<(), IpcError> {
        validate_update_backup_id(id).map_err(IpcError::Validation)?;
        let _: Value = self.phase1_ok("updater.deleteBackup", json!({"id": id.trim()}), None)?;
        Ok(())
    }

    pub fn updater_partials(&self) -> Result<UpdatePartialSnapshot, IpcError> {
        self.phase1("updater.partials", json!({}), None)
    }

    pub fn updater_recovery_status(&self) -> Result<UpdateRecoverySnapshot, IpcError> {
        self.phase1("updater.recoveryStatus", json!({}), None)
    }

    // Host / system.

    pub fn host_open_directory(&self, path: &str) -> Result<(), IpcError> {
        validate_directory_path(path).map_err(IpcError::Validation)?;
        let _: Value = self.request("host.openDirectory", json!({"path": path.trim()}), None)?;
        Ok(())
    }

    pub fn host_open_url(&self, url: &str) -> Result<(), IpcError> {
        validate_url(url).map_err(IpcError::Validation)?;
        let _: Value = self.request("host.openURL", json!({"url": url.trim()}), None)?;
        Ok(())
    }

    pub fn host_quit(&self) -> Result<(), IpcError> {
        let _: Value = self.request("host.quit", json!({}), None)?;
        Ok(())
    }

    pub fn system_about(&self) -> Result<SystemAbout, IpcError> {
        self.phase1("system.about", json!({}), None)
    }

    // MCP server (no AI assistant surface).

    pub fn mcp_status(&self) -> Result<MCPStatus, IpcError> {
        self.phase1("mcp.status", json!({}), None)
    }

    pub fn mcp_enable(&self, port: i32, read_only: bool) -> Result<MCPConnection, IpcError> {
        self.phase1(
            "mcp.enable",
            json!({"port": port, "read_only": read_only}),
            None,
        )
    }

    pub fn mcp_disable(&self) -> Result<(), IpcError> {
        let _: Value = self.phase1("mcp.disable", json!({}), None)?;
        Ok(())
    }

    pub fn mcp_pending(&self) -> Result<MCPPendingSnapshot, IpcError> {
        self.phase1("mcp.pending", json!({}), None)
    }

    pub fn mcp_decide(&self, id: &str, allow: bool) -> Result<(), IpcError> {
        let _: Value = self.phase1("mcp.decide", json!({"id": id, "allow": allow}), None)?;
        Ok(())
    }
}
