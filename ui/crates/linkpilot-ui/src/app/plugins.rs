//! Plugin management state transitions, loads and operation completions.

use super::*;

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
        }
        self.start_load(LoadKind::Plugins);
        self.start_load(LoadKind::PluginTrustedKeys);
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
        self.plugins_ui.action_error.clear();
        self.start_op(OpTag::PluginUninstall { id });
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
        match result {
            Ok(_) => {
                let ui = &mut self.plugins_ui;
                ui.uninstall_target = None;
                ui.uninstall_error.clear();
                ui.action_error.clear();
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
                }
                if !ui.selected_id.is_empty() {
                    self.plugins_sync_config_draft();
                }
                self.ok_toast("插件已卸载", "Plugin uninstalled");
            }
            Err(error) => {
                let message = describe_error(&error);
                self.plugins_ui.uninstall_error = message.clone();
                self.toast_error(message);
            }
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
}
