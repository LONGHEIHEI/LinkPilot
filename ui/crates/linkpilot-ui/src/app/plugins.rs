//! Plugin management state transitions, loads and operation completions.

use super::*;
use linkpilot_ipc::{
    validate_plugin_repository_id, validate_plugin_repository_name, validate_plugin_repository_url,
    validate_plugin_url_rewrite_input,
};

fn plugins_reset_config_files(ui: &mut PluginsUi) {
    ui.files_request = ui.files_request.wrapping_add(1);
    ui.files_preview = None;
    ui.files_for_id.clear();
    ui.files_preview_loading = false;
    ui.files_preview_error.clear();
    ui.files_apply_result = None;
    ui.files_restore_result = None;
    ui.files_action_error.clear();
    ui.files_applying = false;
    ui.files_restoring = false;
    ui.files_apply_target = None;
    ui.files_apply_force = false;
    ui.files_restore_target = None;
    ui.files_restore_force = false;
}

impl UiApp {
    pub(crate) fn load_plugins(&mut self) {
        if !self.connected() {
            return;
        }
        {
            let ui = &mut self.plugins_ui;
            ui.loading = true;
            ui.load_error.clear();
            ui.keys_loading = true;
            ui.keys_error.clear();
            ui.repos_loading = true;
            ui.repos_error.clear();
            ui.catalog_loading = true;
            ui.catalog_error.clear();
        }
        self.start_load(LoadKind::Plugins);
        self.start_load(LoadKind::PluginTrustedKeys);
        self.start_load(LoadKind::PluginRepositories);
        self.start_load(LoadKind::PluginCatalog);
    }

    pub(crate) fn plugins_apply_list(&mut self, result: Result<Value, IpcError>) {
        self.plugins_ui.loading = false;
        self.plugins_ui.loaded_once = true;
        match decode_reply::<Vec<PluginInfo>>(result) {
            Ok(plugins) => {
                let ui = &mut self.plugins_ui;
                ui.plugins = plugins;
                ui.load_error.clear();
                ui.action_error.clear();
                if !ui
                    .plugins
                    .iter()
                    .any(|plugin| plugin.manifest.id == ui.selected_id)
                {
                    ui.selected_id = ui
                        .plugins
                        .first()
                        .map(|plugin| plugin.manifest.id.clone())
                        .unwrap_or_default();
                    ui.preview = None;
                    ui.preview_diff = PluginRuleDiff::default();
                    ui.preview_for_id.clear();
                    ui.preview_outbound.clear();
                    ui.preview_error.clear();
                    ui.apply_result = None;
                    ui.apply_error.clear();
                    ui.logs.clear();
                    ui.logs_for_id.clear();
                    ui.logs_error.clear();
                    plugins_reset_config_files(ui);
                }
                self.plugins_sync_config_draft();
            }
            Err(error) => {
                self.plugins_ui.load_error = error;
            }
        }
    }

    pub(crate) fn plugins_apply_keys(&mut self, result: Result<Value, IpcError>) {
        self.plugins_ui.keys_loading = false;
        self.plugins_ui.keys_loaded_once = true;
        match decode_reply::<Vec<PluginTrustedKey>>(result) {
            Ok(keys) => {
                self.plugins_ui.keys = keys;
                self.plugins_ui.keys_error.clear();
            }
            Err(error) => {
                self.plugins_ui.keys_error = error;
            }
        }
    }

    pub(crate) fn plugin_selected(&self) -> Option<PluginInfo> {
        let id = &self.plugins_ui.selected_id;
        self.plugins_ui
            .plugins
            .iter()
            .find(|plugin| plugin.manifest.id == *id)
            .cloned()
    }

    pub(crate) fn plugins_select(&mut self, id: &str) {
        let changed = self.plugins_ui.selected_id != id;
        self.plugins_ui.selected_id = id.to_string();
        if changed {
            let ui = &mut self.plugins_ui;
            ui.preview = None;
            ui.preview_diff = PluginRuleDiff::default();
            ui.preview_for_id.clear();
            ui.preview_outbound.clear();
            ui.preview_error.clear();
            ui.apply_result = None;
            ui.apply_error.clear();
            ui.apply_target = None;
            ui.logs.clear();
            ui.logs_for_id.clear();
            ui.logs_error.clear();
            plugins_reset_config_files(ui);
        }
        if changed || self.plugins_ui.config_for_id != id {
            self.plugins_sync_config_draft();
        }
    }

    fn plugins_sync_config_draft(&mut self) {
        let id = self.plugins_ui.selected_id.clone();
        let Some(info) = self
            .plugins_ui
            .plugins
            .iter()
            .find(|plugin| plugin.manifest.id == id)
            .cloned()
        else {
            let ui = &mut self.plugins_ui;
            ui.config_draft.clear();
            ui.config_for_id.clear();
            ui.config_error.clear();
            return;
        };
        let schema = plugin_config_schema(info.manifest.config_schema.as_ref());
        let draft = plugin_config_draft(&schema, &info.config);
        let ui = &mut self.plugins_ui;
        ui.config_for_id = id;
        ui.config_draft = draft;
        ui.config_error.clear();
    }

    /// Stores a returned plugin record, updates selection, and refreshes the
    /// generated config draft only when the selection/config changed.
    fn plugins_store_info(&mut self, info: PluginInfo) {
        let id = info.manifest.id.clone();
        let Some(index) = self
            .plugins_ui
            .plugins
            .iter()
            .position(|plugin| plugin.manifest.id == id)
        else {
            self.plugins_ui.plugins.push(info);
            self.plugins_ui.selected_id = id.clone();
            self.plugins_sync_config_draft();
            return;
        };
        self.plugins_ui.plugins[index] = info;
        let changed = self.plugins_ui.selected_id != id;
        self.plugins_ui.selected_id = id.clone();
        if changed {
            let ui = &mut self.plugins_ui;
            ui.preview = None;
            ui.preview_diff = PluginRuleDiff::default();
            ui.preview_for_id.clear();
            ui.preview_outbound.clear();
            ui.preview_error.clear();
            ui.apply_result = None;
            ui.apply_error.clear();
            ui.apply_target = None;
            ui.logs.clear();
            ui.logs_for_id.clear();
            ui.logs_error.clear();
            plugins_reset_config_files(ui);
        }
        if changed || self.plugins_ui.config_for_id != id {
            self.plugins_sync_config_draft();
        }
    }

    pub(crate) fn plugins_start_preview(&mut self, id: String, outbound: String) {
        if !self.connected() {
            self.plugins_ui.preview_loading = false;
            return;
        }
        let request = {
            let ui = &mut self.plugins_ui;
            ui.preview_request = ui.preview_request.wrapping_add(1);
            ui.preview_loading = true;
            ui.preview = None;
            ui.preview_diff = PluginRuleDiff::default();
            ui.preview_for_id = id.clone();
            ui.preview_outbound = outbound.clone();
            ui.preview_error.clear();
            ui.apply_result = None;
            ui.apply_error.clear();
            ui.apply_target = None;
            ui.preview_request
        };
        self.start_op(OpTag::PluginPreviewRules {
            id,
            outbound,
            request,
        });
    }

    pub(crate) fn plugins_start_preview_url_rewrite(&mut self) {
        if !self.plugins_require_connected() || self.plugins_ui.url_preview_loading {
            return;
        }
        let url = self.plugins_ui.url_input.trim().to_string();
        if let Err(error) = validate_plugin_url_rewrite_input(&url) {
            let ui = &mut self.plugins_ui;
            ui.url_preview = None;
            ui.url_preview_error = error.clone();
            self.toast_error(error);
            return;
        }
        let request = {
            let ui = &mut self.plugins_ui;
            ui.url_preview_request = ui.url_preview_request.wrapping_add(1);
            ui.url_preview_loading = true;
            ui.url_preview = None;
            ui.url_preview_error.clear();
            ui.url_preview_request
        };
        self.start_op(OpTag::PluginPreviewURLRewrite { url, request });
    }

    pub(crate) fn plugins_start_logs(&mut self, id: String) {
        if !self.connected() {
            self.plugins_ui.logs_loading = false;
            return;
        }
        let request = {
            let ui = &mut self.plugins_ui;
            ui.logs_request = ui.logs_request.wrapping_add(1);
            ui.logs_loading = true;
            ui.logs_for_id = id.clone();
            ui.logs_error.clear();
            ui.logs.clear();
            ui.logs_request
        };
        self.start_op(OpTag::PluginLogs {
            id,
            tail_bytes: None,
            request,
        });
    }

    fn plugins_require_connected(&mut self) -> bool {
        if self.connected() {
            return true;
        }
        let message = tr(self.lang, "后端未连接", "Backend is not connected").to_string();
        self.toast_error(message);
        false
    }

    pub(crate) fn plugins_install_start(&mut self, source: String) {
        if !self.plugins_require_connected() {
            return;
        }
        {
            let ui = &mut self.plugins_ui;
            ui.installing = true;
            ui.install_error.clear();
            ui.action_error.clear();
        }
        self.start_op(OpTag::PluginInstall { source });
    }

    pub(crate) fn plugins_enable_start(&mut self, id: String) {
        if !self.plugins_require_connected() || !self.plugins_ui.busy_id.is_empty() {
            return;
        }
        self.plugins_ui.busy_id = id.clone();
        self.plugins_ui.action_error.clear();
        self.start_op(OpTag::PluginEnable { id });
    }

    pub(crate) fn plugins_disable_start(&mut self, id: String) {
        if !self.plugins_require_connected() || !self.plugins_ui.busy_id.is_empty() {
            return;
        }
        self.plugins_ui.busy_id = id.clone();
        self.plugins_ui.action_error.clear();
        self.start_op(OpTag::PluginDisable { id });
    }

    pub(crate) fn plugins_configure_start(&mut self, id: String, config: Value) {
        if !self.plugins_require_connected() {
            return;
        }
        self.plugins_ui.config_saving = true;
        self.plugins_ui.config_error.clear();
        self.start_op(OpTag::PluginConfigure { id, config });
    }

    pub(crate) fn plugins_apply_start(&mut self, id: String, outbound: String) {
        if !self.plugins_require_connected() || self.plugins_ui.applying {
            return;
        }
        self.plugins_ui.applying = true;
        self.plugins_ui.apply_error.clear();
        self.start_op(OpTag::PluginApplyRules { id, outbound });
    }

    pub(crate) fn plugins_trust_start(
        &mut self,
        key_id: String,
        public_key: String,
        comment: String,
    ) {
        if !self.plugins_require_connected() || self.plugins_ui.key_trusting {
            return;
        }
        self.plugins_ui.key_trusting = true;
        self.plugins_ui.key_error.clear();
        self.start_op(OpTag::PluginTrustKey {
            key_id,
            public_key,
            comment,
        });
    }

    pub(crate) fn plugins_untrust_start(&mut self, key_id: String) {
        if !self.plugins_require_connected() || !self.plugins_ui.untrust_busy_key.is_empty() {
            return;
        }
        self.plugins_ui.untrust_busy_key = key_id.clone();
        self.plugins_ui.key_error.clear();
        self.start_op(OpTag::PluginUntrustKey { key_id });
    }

    pub(crate) fn plugins_uninstall_start(&mut self, id: String) {
        if !self.plugins_require_connected() || !self.plugins_ui.busy_id.is_empty() {
            return;
        }
        self.plugins_ui.busy_id = id.clone();
        self.plugins_ui.uninstall_error.clear();
        self.plugins_ui.uninstall_result = None;
        self.plugins_ui.action_error.clear();
        let restore = self.plugins_ui.uninstall_restore_config;
        if restore {
            self.start_op(OpTag::PluginUninstallRestore { id });
        } else {
            self.start_op(OpTag::PluginUninstall { id });
        }
    }

    pub(crate) fn plugins_handle_install(&mut self, result: Result<Value, IpcError>) {
        self.plugins_ui.installing = false;
        match decode_reply::<PluginInfo>(result) {
            Ok(info) => {
                let name = info.manifest.name.clone();
                self.plugins_ui.install_path.clear();
                self.plugins_ui.install_error.clear();
                self.plugins_ui.action_error.clear();
                self.plugins_store_info(info);
                self.plugins_sync_config_draft();
                let lang = self.lang;
                self.push_toast(
                    if lang == Lang::Zh {
                        format!("已安装插件 {}", name)
                    } else {
                        format!("Plugin {} installed", name)
                    },
                    ToastKind::Success,
                );
            }
            Err(error) => {
                self.plugins_ui.install_error = error.clone();
                self.toast_error(error);
            }
        }
    }

    pub(crate) fn plugins_handle_enable(&mut self, result: Result<Value, IpcError>) {
        self.plugins_ui.busy_id.clear();
        match decode_reply::<PluginInfo>(result) {
            Ok(info) => {
                self.plugins_ui.action_error.clear();
                self.plugins_store_info(info);
                self.ok_toast("插件已启用", "Plugin enabled");
            }
            Err(error) => {
                self.plugins_ui.action_error = error.clone();
                self.toast_error(error);
            }
        }
    }

    pub(crate) fn plugins_handle_disable(&mut self, result: Result<Value, IpcError>) {
        self.plugins_ui.busy_id.clear();
        match decode_reply::<PluginInfo>(result) {
            Ok(info) => {
                self.plugins_ui.action_error.clear();
                self.plugins_store_info(info);
                self.ok_toast("插件已停用", "Plugin disabled");
            }
            Err(error) => {
                self.plugins_ui.action_error = error.clone();
                self.toast_error(error);
            }
        }
    }

    pub(crate) fn plugins_handle_configure(&mut self, result: Result<Value, IpcError>) {
        self.plugins_ui.config_saving = false;
        match decode_reply::<PluginInfo>(result) {
            Ok(info) => {
                self.plugins_ui.config_error.clear();
                self.plugins_ui.action_error.clear();
                self.plugins_store_info(info);
                // Config changes alter the proposed config.files output, so any
                // earlier preview/result for this plugin is stale.
                plugins_reset_config_files(&mut self.plugins_ui);
                self.plugins_sync_config_draft();
                self.ok_toast("插件配置已保存", "Plugin configuration saved");
            }
            Err(error) => {
                self.plugins_ui.config_error = error.clone();
                self.toast_error(error);
            }
        }
    }

    pub(crate) fn plugins_handle_uninstall(&mut self, id: &str, result: Result<Value, IpcError>) {
        self.plugins_ui.busy_id.clear();
        let outcome = match result {
            Ok(value) => match serde_json::from_value::<PluginUninstallResult>(value) {
                Ok(outcome) => outcome,
                Err(error) => {
                    let message = format!("decode plugins.uninstall: {error}");
                    self.plugins_ui.uninstall_error = message.clone();
                    self.toast_error(message);
                    return;
                }
            },
            Err(error) => {
                let message = describe_error(&error);
                self.plugins_ui.uninstall_error = message.clone();
                self.toast_error(message);
                return;
            }
        };
        if !outcome.uninstalled {
            let summary = if outcome.failed_targets.is_empty() {
                "配置恢复失败，插件保持安装状态；请修复后重试。".to_string()
            } else {
                format!(
                    "配置恢复失败，插件保持安装状态：{}",
                    outcome
                        .failed_targets
                        .iter()
                        .map(|failure| {
                            if failure.display_path.trim().is_empty() {
                                format!("{}: {}", failure.target, failure.reason)
                            } else {
                                format!(
                                    "{} ({}): {}",
                                    failure.target, failure.display_path, failure.reason
                                )
                            }
                        })
                        .collect::<Vec<_>>()
                        .join("; ")
                )
            };
            self.plugins_ui.uninstall_error = summary.clone();
            self.plugins_ui.uninstall_result = Some(outcome);
            self.toast_error(summary);
            return;
        }
        let restored = outcome.restored_targets.len();
        let ui = &mut self.plugins_ui;
        ui.uninstall_target = None;
        ui.uninstall_error.clear();
        ui.action_error.clear();
        ui.uninstall_preview = None;
        ui.uninstall_preview_for_id.clear();
        ui.uninstall_preview_loading = false;
        ui.uninstall_preview_error.clear();
        ui.uninstall_restore_config = false;
        ui.uninstall_result = Some(outcome);
        ui.plugins.retain(|plugin| plugin.manifest.id != id);
        if ui.selected_id == id {
            ui.selected_id = ui
                .plugins
                .first()
                .map(|plugin| plugin.manifest.id.clone())
                .unwrap_or_default();
            ui.preview = None;
            ui.preview_diff = PluginRuleDiff::default();
            ui.preview_for_id.clear();
            ui.preview_outbound.clear();
            ui.preview_error.clear();
            ui.apply_result = None;
            ui.apply_error.clear();
            ui.logs.clear();
            ui.logs_for_id.clear();
            ui.logs_error.clear();
            ui.config_draft.clear();
            ui.config_for_id.clear();
            ui.config_error.clear();
            plugins_reset_config_files(ui);
        }
        if !ui.selected_id.is_empty() {
            self.plugins_sync_config_draft();
        }
        let lang = self.lang;
        if restored > 0 {
            self.push_toast(
                if lang == Lang::Zh {
                    format!("插件已卸载，已恢复 {} 个配置目标", restored)
                } else {
                    format!("Plugin uninstalled; restored {restored} config targets")
                },
                ToastKind::Success,
            );
        } else {
            self.ok_toast("插件已卸载", "Plugin uninstalled");
        }
        self.plugins_request_catalog(false);
        if self.plugins_ui.updates_loaded_once {
            self.plugins_check_updates_start();
        }
    }

    pub(crate) fn plugins_handle_preview(
        &mut self,
        id: &str,
        outbound: &str,
        request: u64,
        result: Result<Value, IpcError>,
    ) {
        if request != self.plugins_ui.preview_request {
            return;
        }
        self.plugins_ui.preview_loading = false;
        match result {
            Ok(value) => {
                let existing: Vec<RoutingRule> = value
                    .get("existing_rules")
                    .cloned()
                    .and_then(|rules| serde_json::from_value(rules).ok())
                    .unwrap_or_default();
                match serde_json::from_value::<PluginRoutingPreview>(value) {
                    Ok(preview) => {
                        let diff = plugin_rule_diff(&preview.rules, &existing);
                        let ui = &mut self.plugins_ui;
                        ui.preview = Some(preview);
                        ui.preview_diff = diff;
                        ui.preview_for_id = id.to_string();
                        ui.preview_outbound = outbound.to_string();
                        ui.preview_error.clear();
                        ui.apply_result = None;
                        ui.apply_error.clear();
                        ui.apply_target = None;
                    }
                    Err(error) => {
                        self.plugins_ui.preview = None;
                        self.plugins_ui.preview_diff = PluginRuleDiff::default();
                        self.plugins_ui.preview_error =
                            format!("decode plugins.previewRules: {error}");
                    }
                }
            }
            Err(error) => {
                self.plugins_ui.preview = None;
                self.plugins_ui.preview_diff = PluginRuleDiff::default();
                self.plugins_ui.preview_error = describe_error(&error);
            }
        }
    }

    pub(crate) fn plugins_handle_apply(&mut self, result: Result<Value, IpcError>) {
        self.plugins_ui.applying = false;
        self.plugins_ui.apply_target = None;
        match decode_reply::<PluginRoutingApplyResult>(result) {
            Ok(applied) => {
                let lang = self.lang;
                let added = applied.added;
                let duplicate = applied.duplicate;
                let conflict = applied.conflict;
                let snapshot = applied.snapshot.clone();
                let local_pending = self.routing_ui.pending_save || self.routing_ui.saving;
                let ui = &mut self.plugins_ui;
                ui.apply_result = Some(applied);
                ui.apply_error.clear();
                if !local_pending {
                    self.apply_routing_loaded(snapshot);
                }
                if local_pending {
                    self.push_toast(
                        tr(
                            lang,
                            "插件规则已合并，但当前有未保存的本地分流编辑，请刷新路由页核对。",
                            "Plugin rules merged, but local routing edits are pending; refresh Routing to review.",
                        ),
                        ToastKind::Warning,
                    );
                }
                self.push_toast(
                    if lang == Lang::Zh {
                        format!(
                            "插件规则合并完成：新增 {}，重复 {}，冲突 {}",
                            added, duplicate, conflict
                        )
                    } else {
                        format!(
                            "Plugin rules merged: {} added, {} duplicate, {} conflict",
                            added, duplicate, conflict
                        )
                    },
                    if conflict > 0 {
                        ToastKind::Warning
                    } else {
                        ToastKind::Success
                    },
                );
            }
            Err(error) => {
                self.plugins_ui.apply_error = error.clone();
                self.toast_error(error);
            }
        }
    }

    pub(crate) fn plugins_handle_logs(
        &mut self,
        id: &str,
        request: u64,
        result: Result<Value, IpcError>,
    ) {
        if request != self.plugins_ui.logs_request {
            return;
        }
        self.plugins_ui.logs_loading = false;
        match decode_reply::<String>(result) {
            Ok(log) => {
                let ui = &mut self.plugins_ui;
                ui.logs = log;
                ui.logs_for_id = id.to_string();
                ui.logs_error.clear();
            }
            Err(error) => {
                let ui = &mut self.plugins_ui;
                ui.logs.clear();
                ui.logs_for_id = id.to_string();
                ui.logs_error = error;
            }
        }
    }

    pub(crate) fn plugins_handle_trust(&mut self, result: Result<Value, IpcError>) {
        self.plugins_ui.key_trusting = false;
        match decode_reply::<Vec<PluginTrustedKey>>(result) {
            Ok(keys) => {
                let ui = &mut self.plugins_ui;
                ui.keys = keys;
                ui.keys_error.clear();
                ui.key_error.clear();
                ui.key_id_draft.clear();
                ui.public_key_draft.clear();
                ui.key_comment_draft.clear();
                self.ok_toast("信任密钥已保存", "Trusted key saved");
            }
            Err(error) => {
                self.plugins_ui.key_error = error.clone();
                self.toast_error(error);
            }
        }
    }

    pub(crate) fn plugins_handle_untrust(&mut self, key_id: &str, result: Result<Value, IpcError>) {
        self.plugins_ui.untrust_busy_key.clear();
        self.plugins_ui.untrust_target = None;
        match decode_reply::<Vec<PluginTrustedKey>>(result) {
            Ok(keys) => {
                let ui = &mut self.plugins_ui;
                ui.keys = keys;
                ui.keys_error.clear();
                ui.key_error.clear();
                ui.untrust_target = None;
                let _ = key_id;
                self.ok_toast("已取消信任该密钥", "Key removed from trusted keys");
            }
            Err(error) => {
                self.plugins_ui.key_error = error.clone();
                self.toast_error(error);
            }
        }
    }

    fn plugins_request_config_preview(&mut self, id: String, reset_results: bool) {
        if !self.connected() {
            self.plugins_ui.files_preview_loading = false;
            return;
        }
        let request = {
            let ui = &mut self.plugins_ui;
            ui.files_request = ui.files_request.wrapping_add(1);
            ui.files_preview_loading = true;
            ui.files_preview = None;
            ui.files_for_id = id.clone();
            ui.files_preview_error.clear();
            if reset_results {
                ui.files_apply_result = None;
                ui.files_restore_result = None;
                ui.files_action_error.clear();
            }
            ui.files_request
        };
        self.start_op(OpTag::PluginPreviewConfig { id, request });
    }

    pub(crate) fn plugins_start_preview_config(&mut self, id: String) {
        self.plugins_request_config_preview(id, true);
    }

    pub(crate) fn plugins_apply_config_start(&mut self, id: String, force: bool) {
        if !self.plugins_require_connected()
            || self.plugins_ui.files_applying
            || self.plugins_ui.files_restoring
        {
            return;
        }
        self.plugins_ui.files_applying = true;
        self.plugins_ui.files_action_error.clear();
        self.start_op(OpTag::PluginApplyConfig { id, force });
    }

    pub(crate) fn plugins_restore_config_start(
        &mut self,
        id: String,
        target: Option<String>,
        force: bool,
    ) {
        if !self.plugins_require_connected()
            || self.plugins_ui.files_applying
            || self.plugins_ui.files_restoring
        {
            return;
        }
        self.plugins_ui.files_restoring = true;
        self.plugins_ui.files_action_error.clear();
        self.start_op(OpTag::PluginRestoreConfig { id, target, force });
    }

    /// Refreshes preview statuses after an apply/restore without discarding
    /// the just-produced result notice. Disabled or uninstalled plugins cannot
    /// run the hook, so their stale preview is dropped instead.
    fn plugins_refresh_config_preview(&mut self, id: &str) {
        let enabled = self
            .plugins_ui
            .plugins
            .iter()
            .any(|plugin| plugin.manifest.id == id && plugin.enabled);
        if enabled && self.connected() {
            self.plugins_request_config_preview(id.to_string(), false);
        } else if self.plugins_ui.files_for_id == id {
            self.plugins_ui.files_preview = None;
        }
    }

    pub(crate) fn plugins_handle_preview_config(
        &mut self,
        id: &str,
        request: u64,
        result: Result<Value, IpcError>,
    ) {
        if request != self.plugins_ui.files_request {
            return;
        }
        self.plugins_ui.files_preview_loading = false;
        match decode_reply::<PluginConfigPreview>(result) {
            Ok(preview) => {
                let ui = &mut self.plugins_ui;
                ui.files_preview = Some(preview);
                ui.files_for_id = id.to_string();
                ui.files_preview_error.clear();
            }
            Err(error) => {
                let ui = &mut self.plugins_ui;
                ui.files_preview = None;
                ui.files_for_id = id.to_string();
                ui.files_preview_error = error;
            }
        }
    }

    pub(crate) fn plugins_handle_preview_url_rewrite(
        &mut self,
        request: u64,
        result: Result<Value, IpcError>,
    ) {
        if request != self.plugins_ui.url_preview_request {
            return;
        }
        self.plugins_ui.url_preview_loading = false;
        match decode_reply::<PluginURLRewritePreview>(result) {
            Ok(preview) => {
                let ui = &mut self.plugins_ui;
                ui.url_preview = Some(preview);
                ui.url_preview_error.clear();
            }
            Err(error) => {
                let ui = &mut self.plugins_ui;
                ui.url_preview = None;
                ui.url_preview_error = error;
            }
        }
    }

    pub(crate) fn plugins_handle_apply_config(
        &mut self,
        id: &str,
        result: Result<Value, IpcError>,
    ) {
        self.plugins_ui.files_applying = false;
        self.plugins_ui.files_apply_target = None;
        self.plugins_ui.files_apply_force = false;
        match decode_reply::<PluginConfigApplyResult>(result) {
            Ok(applied) => {
                let changed = applied.files.iter().filter(|file| file.changed).count();
                let backups = applied
                    .files
                    .iter()
                    .filter(|file| file.backup_created)
                    .count();
                self.plugins_ui.files_apply_result = Some(applied);
                self.plugins_ui.files_restore_result = None;
                self.plugins_ui.files_action_error.clear();
                let lang = self.lang;
                self.push_toast(
                    if lang == Lang::Zh {
                        format!(
                            "配置文件已应用：更新 {} 个，新建备份 {} 个",
                            changed, backups
                        )
                    } else {
                        format!(
                            "Config files applied: {changed} updated, {backups} backups created"
                        )
                    },
                    ToastKind::Success,
                );
                self.plugins_refresh_config_preview(id);
            }
            Err(error) => {
                self.plugins_ui.files_action_error = error.clone();
                self.toast_error(error);
            }
        }
    }

    pub(crate) fn plugins_handle_restore_config(
        &mut self,
        id: &str,
        result: Result<Value, IpcError>,
    ) {
        self.plugins_ui.files_restoring = false;
        self.plugins_ui.files_restore_target = None;
        self.plugins_ui.files_restore_force = false;
        match decode_reply::<PluginConfigRestoreResult>(result) {
            Ok(restored) => {
                let originals = restored
                    .files
                    .iter()
                    .filter(|file| file.restored_original)
                    .count();
                let removed = restored
                    .files
                    .iter()
                    .filter(|file| file.removed_file)
                    .count();
                self.plugins_ui.files_restore_result = Some(restored);
                self.plugins_ui.files_apply_result = None;
                self.plugins_ui.files_action_error.clear();
                let lang = self.lang;
                self.push_toast(
                    if lang == Lang::Zh {
                        format!(
                            "配置文件已恢复：还原原始文件 {} 个，移除插件生成文件 {} 个",
                            originals, removed
                        )
                    } else {
                        format!(
                            "Config files restored: {originals} originals restored, {removed} plugin-created files removed"
                        )
                    },
                    ToastKind::Success,
                );
                self.plugins_refresh_config_preview(id);
            }
            Err(error) => {
                self.plugins_ui.files_action_error = error.clone();
                self.toast_error(error);
            }
        }
    }

    // ---- Repository catalogs, upgrades and restore-aware uninstall --------

    pub(crate) fn plugins_apply_repositories(&mut self, result: Result<Value, IpcError>) {
        self.plugins_ui.repos_loading = false;
        self.plugins_ui.repos_loaded_once = true;
        match decode_reply::<Vec<PluginRepositoryInfo>>(result) {
            Ok(repositories) => {
                self.plugins_ui.repositories = repositories;
                self.plugins_ui.repos_error.clear();
            }
            Err(error) => {
                self.plugins_ui.repos_error = error;
            }
        }
    }

    pub(crate) fn plugins_apply_catalog(&mut self, result: Result<Value, IpcError>) {
        self.plugins_ui.catalog_loading = false;
        self.plugins_ui.catalog_refreshing = false;
        self.plugins_ui.catalog_loaded_once = true;
        match decode_reply::<PluginCatalog>(result) {
            Ok(catalog) => {
                let ui = &mut self.plugins_ui;
                ui.repositories = catalog.repositories;
                ui.catalog_warnings = catalog.warnings;
                ui.catalog_plugins = catalog.plugins;
                ui.catalog_error.clear();
                ui.repos_loaded_once = true;
                let ids: HashSet<String> = ui
                    .catalog_plugins
                    .iter()
                    .map(|plugin| plugin.id.clone())
                    .collect();
                ui.catalog_versions.retain(|id, _| ids.contains(id));
                for plugin in &ui.catalog_plugins {
                    ui.catalog_versions
                        .entry(plugin.id.clone())
                        .or_insert_with(|| plugin.latest_version.clone());
                }
            }
            Err(error) => {
                self.plugins_ui.catalog_error = error;
            }
        }
    }

    pub(crate) fn plugins_request_catalog(&mut self, refresh: bool) {
        if !self.connected() {
            self.plugins_ui.catalog_loading = false;
            self.plugins_ui.catalog_refreshing = false;
            return;
        }
        self.plugins_ui.catalog_loading = true;
        self.plugins_ui.catalog_error.clear();
        self.plugins_ui.catalog_refreshing = refresh;
        self.start_op(OpTag::PluginCatalog {
            refresh,
            request: 0,
        });
    }

    pub(crate) fn plugins_handle_catalog(
        &mut self,
        _request: u64,
        result: Result<Value, IpcError>,
    ) {
        self.plugins_apply_catalog(result);
    }

    pub(crate) fn plugins_repository_add_start(&mut self) {
        if !self.plugins_require_connected() || self.plugins_ui.repo_busy {
            return;
        }
        let url = self.plugins_ui.repo_url_draft.trim().to_string();
        let id = self.plugins_ui.repo_id_draft.trim().to_string();
        let name = self.plugins_ui.repo_name_draft.trim().to_string();
        let validation = validate_plugin_repository_url(&url).and_then(|()| {
            if id.is_empty() {
                Ok(())
            } else {
                validate_plugin_repository_id(&id)
            }
        });
        let validation = validation.and_then(|()| validate_plugin_repository_name(&name));
        if let Err(error) = validation {
            self.plugins_ui.repo_error = error.clone();
            self.toast_error(error);
            return;
        }
        self.plugins_ui.repo_busy = true;
        self.plugins_ui.repo_error.clear();
        self.plugins_ui.action_error.clear();
        self.start_op(OpTag::PluginRepositoryAdd { url, id, name });
    }

    pub(crate) fn plugins_handle_repository_add(&mut self, result: Result<Value, IpcError>) {
        self.plugins_ui.repo_busy = false;
        match decode_reply::<Vec<PluginRepositoryInfo>>(result) {
            Ok(repositories) => {
                let ui = &mut self.plugins_ui;
                ui.repositories = repositories;
                ui.repos_loaded_once = true;
                ui.repo_url_draft.clear();
                ui.repo_id_draft.clear();
                ui.repo_name_draft.clear();
                ui.repo_error.clear();
                ui.repos_error.clear();
                self.ok_toast("仓库已添加", "Repository added");
                self.plugins_request_catalog(false);
            }
            Err(error) => {
                self.plugins_ui.repo_error = error.clone();
                self.toast_error(error);
            }
        }
    }

    pub(crate) fn plugins_repository_remove_start(&mut self, id: String) {
        if !self.plugins_require_connected() || !self.plugins_ui.repo_removing_id.is_empty() {
            return;
        }
        self.plugins_ui.repo_removing_id = id.clone();
        self.plugins_ui.repo_error.clear();
        self.plugins_ui.action_error.clear();
        self.start_op(OpTag::PluginRepositoryRemove { id });
    }

    pub(crate) fn plugins_handle_repository_remove(
        &mut self,
        id: &str,
        result: Result<Value, IpcError>,
    ) {
        self.plugins_ui.repo_removing_id.clear();
        let _ = id;
        match decode_reply::<Vec<PluginRepositoryInfo>>(result) {
            Ok(repositories) => {
                self.plugins_ui.repositories = repositories;
                self.plugins_ui.repos_loaded_once = true;
                self.plugins_ui.repo_error.clear();
                self.ok_toast("仓库已移除", "Repository removed");
                self.plugins_request_catalog(false);
            }
            Err(error) => {
                self.plugins_ui.repo_error = error.clone();
                self.toast_error(error);
            }
        }
    }

    pub(crate) fn plugins_refresh_repositories_start(&mut self) {
        if !self.plugins_require_connected() || self.plugins_ui.repo_refreshing {
            return;
        }
        let ui = &mut self.plugins_ui;
        ui.repo_refreshing = true;
        ui.catalog_refreshing = true;
        ui.repo_error.clear();
        ui.repos_warnings.clear();
        self.start_op(OpTag::PluginRefreshRepositories { id: None });
    }

    pub(crate) fn plugins_handle_refresh_repositories(&mut self, result: Result<Value, IpcError>) {
        self.plugins_ui.repo_refreshing = false;
        match decode_reply::<PluginRepositoryRefreshResult>(result) {
            Ok(refresh) => {
                let warnings = refresh.warnings.len();
                {
                    let ui = &mut self.plugins_ui;
                    ui.repositories = refresh.repositories;
                    ui.repos_loaded_once = true;
                    ui.repos_warnings = refresh.warnings;
                    ui.repos_error.clear();
                    ui.catalog_loading = true;
                    ui.catalog_refreshing = true;
                }
                if warnings > 0 {
                    self.push_toast(
                        if self.lang == Lang::Zh {
                            format!("仓库刷新完成，{} 个仓库刷新失败并沿用缓存", warnings)
                        } else {
                            format!("Repositories refreshed; {warnings} kept using cached catalogs")
                        },
                        ToastKind::Warning,
                    );
                } else {
                    self.ok_toast("仓库已刷新", "Repositories refreshed");
                }
                self.plugins_request_catalog(false);
            }
            Err(error) => {
                self.plugins_ui.catalog_loading = false;
                self.plugins_ui.catalog_refreshing = false;
                self.plugins_ui.repo_error = error.clone();
                self.toast_error(error);
            }
        }
    }

    pub(crate) fn plugins_install_from_repository_start(
        &mut self,
        id: String,
        version: Option<String>,
    ) {
        if !self.plugins_require_connected() || !self.plugins_ui.repo_install_busy_id.is_empty() {
            return;
        }
        self.plugins_ui.repo_install_busy_id = id.clone();
        self.plugins_ui.repo_install_error.clear();
        self.plugins_ui.action_error.clear();
        self.start_op(OpTag::PluginInstallFromRepository { id, version });
    }

    pub(crate) fn plugins_handle_install_from_repository(
        &mut self,
        id: &str,
        result: Result<Value, IpcError>,
    ) {
        let _ = id;
        self.plugins_ui.repo_install_busy_id.clear();
        match decode_reply::<PluginRepositoryInstallResult>(result) {
            Ok(installed) => {
                let name = installed.plugin.manifest.name.clone();
                let version = installed.version.clone();
                self.plugins_ui.repo_install_error.clear();
                self.plugins_ui.action_error.clear();
                self.plugins_store_info(installed.plugin);
                self.plugins_sync_config_draft();
                let lang = self.lang;
                self.push_toast(
                    if lang == Lang::Zh {
                        format!("已从仓库安装插件 {} v{}", name, version)
                    } else {
                        format!("Plugin {name} v{version} installed from repository")
                    },
                    ToastKind::Success,
                );
                self.plugins_request_catalog(false);
                if self.plugins_ui.updates_loaded_once {
                    self.plugins_check_updates_start();
                }
            }
            Err(error) => {
                self.plugins_ui.repo_install_error = error.clone();
                self.toast_error(error);
            }
        }
    }

    pub(crate) fn plugins_upgrade_from_repository_start(&mut self, id: String) {
        if !self.plugins_require_connected() || !self.plugins_ui.repo_install_busy_id.is_empty() {
            return;
        }
        self.plugins_ui.repo_install_busy_id = id.clone();
        self.plugins_ui.repo_install_error.clear();
        self.plugins_ui.action_error.clear();
        self.start_op(OpTag::PluginUpgradeFromRepository { id });
    }

    pub(crate) fn plugins_handle_upgrade_from_repository(
        &mut self,
        id: &str,
        result: Result<Value, IpcError>,
    ) {
        let _ = id;
        self.plugins_ui.repo_install_busy_id.clear();
        match decode_reply::<PluginRepositoryInstallResult>(result) {
            Ok(upgraded) => {
                let name = upgraded.plugin.manifest.name.clone();
                let version = upgraded.version.clone();
                let previous = upgraded.previous_version.clone();
                self.plugins_ui.repo_install_error.clear();
                self.plugins_ui.action_error.clear();
                self.plugins_store_info(upgraded.plugin);
                self.plugins_sync_config_draft();
                {
                    let ui = &mut self.plugins_ui;
                    ui.preview = None;
                    ui.preview_diff = PluginRuleDiff::default();
                    ui.preview_for_id.clear();
                    ui.preview_outbound.clear();
                    ui.preview_error.clear();
                    ui.apply_result = None;
                    ui.apply_error.clear();
                    plugins_reset_config_files(ui);
                }
                let lang = self.lang;
                self.push_toast(
                    if lang == Lang::Zh {
                        if previous.trim().is_empty() {
                            format!("插件 {} 已升级到 v{}", name, version)
                        } else {
                            format!("插件 {} 已从 v{} 升级到 v{}", name, previous, version)
                        }
                    } else if previous.trim().is_empty() {
                        format!("Plugin {name} upgraded to v{version}")
                    } else {
                        format!("Plugin {name} upgraded from v{previous} to v{version}")
                    },
                    ToastKind::Success,
                );
                self.plugins_request_catalog(false);
                if self.plugins_ui.updates_loaded_once {
                    self.plugins_check_updates_start();
                }
            }
            Err(error) => {
                self.plugins_ui.repo_install_error = error.clone();
                self.toast_error(error);
            }
        }
    }

    pub(crate) fn plugins_check_updates_start(&mut self) {
        if !self.plugins_require_connected() || self.plugins_ui.updates_loading {
            return;
        }
        self.plugins_ui.updates_loading = true;
        self.plugins_ui.updates_error.clear();
        self.start_op(OpTag::PluginCheckUpdates);
    }

    pub(crate) fn plugins_handle_check_updates(&mut self, result: Result<Value, IpcError>) {
        self.plugins_ui.updates_loading = false;
        self.plugins_ui.updates_loaded_once = true;
        match decode_reply::<Vec<PluginUpdateInfo>>(result) {
            Ok(updates) => {
                self.plugins_ui.updates = updates;
                self.plugins_ui.updates_error.clear();
            }
            Err(error) => {
                self.plugins_ui.updates_error = error;
            }
        }
    }

    pub(crate) fn plugins_start_preview_uninstall(&mut self, id: String) {
        let ui = &mut self.plugins_ui;
        ui.uninstall_preview = None;
        ui.uninstall_preview_for_id = id.clone();
        ui.uninstall_preview_loading = true;
        ui.uninstall_preview_error.clear();
        ui.uninstall_restore_config = false;
        ui.uninstall_result = None;
        if !self.connected() {
            self.plugins_ui.uninstall_preview_loading = false;
            return;
        }
        self.start_op(OpTag::PluginPreviewUninstall { id });
    }

    pub(crate) fn plugins_handle_preview_uninstall(
        &mut self,
        id: &str,
        result: Result<Value, IpcError>,
    ) {
        if self.plugins_ui.uninstall_preview_for_id != id {
            return;
        }
        self.plugins_ui.uninstall_preview_loading = false;
        match decode_reply::<PluginUninstallPreview>(result) {
            Ok(preview) => {
                self.plugins_ui.uninstall_preview = Some(preview);
                self.plugins_ui.uninstall_preview_error.clear();
            }
            Err(error) => {
                self.plugins_ui.uninstall_preview = None;
                self.plugins_ui.uninstall_preview_error = error;
            }
        }
    }
}
