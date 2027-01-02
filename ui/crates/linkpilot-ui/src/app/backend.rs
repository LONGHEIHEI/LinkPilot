//! Backend request encoding/dispatch and shell themes.

use super::*;

pub(crate) fn light_theme() -> Theme {
    design::base_theme(false)
}

pub(crate) fn dark_theme() -> Theme {
    design::base_theme(true)
}

pub(crate) fn enc<T: Serialize>(
    label: &str,
    result: Result<T, IpcError>,
) -> Result<Value, IpcError> {
    result.and_then(|value| {
        serde_json::to_value(value)
            .map_err(|error| IpcError::Protocol(format!("serialize {label}: {error}")))
    })
}

pub(crate) fn enc_unit(label: &str, result: Result<(), IpcError>) -> Result<Value, IpcError> {
    result.map(|_| json!({})).map_err(|error| {
        if matches!(error, IpcError::Protocol(_)) {
            IpcError::Protocol(format!("{label}: {error}"))
        } else {
            error
        }
    })
}

pub(crate) fn fetch_dns_records_page(
    client: &BackendClient,
    query: &DNSRecordsQuery,
) -> Result<Value, IpcError> {
    enc("dns.records", client.dns_records_page(query))
}

pub(crate) fn fetch(client: &BackendClient, kind: LoadKind) -> Result<Value, IpcError> {
    match kind {
        LoadKind::Settings => enc("settings.snapshot", client.settings_snapshot()),
        LoadKind::Autostart => enc("autostart.get", client.autostart_get()),
        LoadKind::Engine => enc(
            "engine.snapshot",
            client.engine_snapshot_timeout(Duration::from_secs(16)),
        ),
        LoadKind::Tray => client.engine_tray_status(),
        LoadKind::Adapters => enc("adapter.list", client.adapter_list()),
        LoadKind::Connections => client.engine_connections(),
        LoadKind::TrafficStats => enc("engine.trafficStats", client.engine_traffic_stats()),
        LoadKind::DnsRecords => enc("dns.records", client.dns_records()),
        LoadKind::DnsStatus => enc("dns.status", client.dns_status()),
        LoadKind::Blocked => enc("blockedDomains.list", client.blocked_domains_list()),
        LoadKind::Routing => enc("routing.snapshot", client.routing_snapshot()),
        LoadKind::RuleSets => enc("ruleSets.list", client.rulesets_list()),
        LoadKind::Diagnostics => client.diagnostics_latest(),
        LoadKind::NetworkCheck => enc("network.diagnose", client.network_diagnose(None)),
        LoadKind::Tun => client.tun_latest(),
        LoadKind::Logs => client.diagnostics_logs(),
        LoadKind::About => enc("system.about", client.system_about()),
        LoadKind::Updater => client.updater_progress(),
        LoadKind::UpdateHistory => enc("updater.history", client.updater_history()),
        LoadKind::UpdateBackups => enc("updater.backups", client.updater_backups()),
        LoadKind::UpdatePartials => enc("updater.partials", client.updater_partials()),
        LoadKind::UpdateRecovery => enc("updater.recoveryStatus", client.updater_recovery_status()),
        LoadKind::Appearance => enc("appearance.snapshot", client.appearance_snapshot()),
        LoadKind::Plugins => enc("plugins.list", client.plugins_list()),
        LoadKind::PluginTrustedKeys => enc("plugins.trustedKeys", client.plugins_trusted_keys()),
        LoadKind::PluginRepositories => enc("plugins.repositories", client.plugins_repositories()),
        LoadKind::PluginCatalog => enc("plugins.catalog", client.plugins_catalog(false)),
    }
}

pub(crate) fn run_op(client: &BackendClient, tag: &OpTag) -> Result<Value, IpcError> {
    match tag {
        OpTag::SettingsUpdate { settings, fields } => {
            let refs: Vec<&str> = fields.iter().map(String::as_str).collect();
            enc("settings.update", client.settings_update(settings, &refs))
        }
        OpTag::SettingsSetAutostart(enabled) => enc(
            "settings.setAutostart",
            client.settings_set_autostart(*enabled),
        ),
        OpTag::SettingsSetAutoStartEngine(enabled) => enc(
            "settings.setAutoStartEngine",
            client.settings_set_auto_start_engine(*enabled),
        ),
        OpTag::EngineStart { mode } => enc("engine.start", client.engine_start(mode.as_deref())),
        OpTag::EngineStop => enc("engine.stop", client.engine_stop()),
        OpTag::EngineRestart => enc("engine.restart", client.engine_restart()),
        OpTag::EngineSaveScheduling {
            mode,
            strategy,
            adapters,
        } => enc(
            "engine.saveScheduling",
            client.engine_save_scheduling(mode, strategy.as_deref(), adapters),
        ),
        OpTag::AdapterRefresh => enc("adapter.refresh", client.adapter_refresh()),
        OpTag::BlockedAdd { adapter, domain } => enc_unit(
            "blockedDomains.add",
            client.blocked_domains_add(adapter, domain),
        ),
        OpTag::BlockedRemove { adapter, domain } => enc_unit(
            "blockedDomains.remove",
            client.blocked_domains_remove(adapter, domain),
        ),
        OpTag::BlockedClear => enc_unit("blockedDomains.clear", client.blocked_domains_clear()),
        OpTag::RoutingSave {
            rules,
            order,
            revision,
            ..
        } => enc(
            "routing.save",
            client.routing_save(rules, order, revision.as_deref()),
        ),
        OpTag::RoutingValidate {
            rule,
            existing,
            draft_id,
            sequence,
            is_new,
        } => {
            let mut value = client.routing_validate(rule, existing)?;
            if let Some(map) = value.as_object_mut() {
                map.insert("draft_id".into(), json!(draft_id));
                map.insert("sequence".into(), json!(sequence));
                map.insert("is_new".into(), json!(is_new));
            }
            Ok(value)
        }
        OpTag::RoutingTestMatch {
            domain,
            ip,
            process_name,
            port,
        } => enc(
            "routing.testMatch",
            client.routing_test_match(domain, ip, process_name, *port),
        ),
        OpTag::RoutingAnalyze { config, .. } => {
            enc("routing.analyze", client.routing_analyze(Some(config)))
        }
        OpTag::RoutingSimulate {
            config,
            domain,
            ip,
            process_name,
            port,
            ..
        } => enc(
            "routing.simulate",
            client.routing_simulate(Some(config), domain, ip, process_name, *port),
        ),
        OpTag::RoutingDiff { before, after, .. } => {
            enc("routing.diff", client.routing_diff(Some(before), after))
        }
        OpTag::RoutingListProcessChoices => client.routing_list_process_choices().map(Value::Array),
        OpTag::RoutingMeta { .. } => enc("routing.snapshot", client.routing_snapshot()),
        OpTag::RoutingPreviewBatch {
            match_type,
            values,
            outbound,
            existing,
            request,
        } => {
            let mut value = client.routing_preview_batch(match_type, values, outbound, existing)?;
            if let Some(map) = value.as_object_mut() {
                map.insert("request".into(), json!(request));
            }
            Ok(value)
        }
        OpTag::RoutingImport { path } => enc("routing.import", client.routing_import(path)),
        OpTag::RoutingExport { rules, order, path } => {
            enc("routing.export", client.routing_export(rules, order, path))
        }
        OpTag::RoutingCheckOutbounds => enc("routing.snapshot", client.routing_snapshot()),
        OpTag::ConnectionsQuickOpen { selection, request } => {
            let snapshot = client.routing_snapshot()?;
            let mut value = serde_json::to_value(snapshot).map_err(|error| {
                IpcError::Protocol(format!("serialize routing.snapshot: {error}"))
            })?;
            if let Some(map) = value.as_object_mut() {
                map.insert("request".into(), json!(request));
                map.insert(
                    "connection".into(),
                    serde_json::to_value(&selection.connection).unwrap_or(Value::Null),
                );
                map.insert(
                    "selection".into(),
                    serde_json::to_value(selection).unwrap_or(Value::Null),
                );
            }
            Ok(value)
        }
        OpTag::ConnectionsQuickPreview {
            selection,
            outbound,
            existing,
            request,
        } => {
            let values = [selection.value.clone()];
            let mut value =
                client.routing_preview_batch(&selection.match_type, &values, outbound, existing)?;
            if let Some(map) = value.as_object_mut() {
                map.insert("request".into(), json!(request));
            }
            Ok(value)
        }
        OpTag::ConnectionsQuickSave {
            selection,
            outbound,
            confirmed_existing,
            ..
        } => {
            let latest = client.routing_snapshot()?;
            let latest_rules = latest.rules.clone();
            let preview_value = client.routing_preview_batch(
                &selection.match_type,
                std::slice::from_ref(&selection.value),
                outbound,
                &latest_rules,
            )?;
            let preview: RoutingBatchPreview = serde_json::from_value(preview_value.clone())
                .map_err(|error| {
                    IpcError::Protocol(format!("decode routing.previewBatch: {error}"))
                })?;
            let Some(item) = preview.items.first().cloned() else {
                return Ok(json!({
                    "kind": "invalid",
                    "message": "The rule value is invalid",
                    "snapshot": latest,
                    "preview": preview,
                }));
            };
            if item.status == "invalid" {
                return Ok(json!({
                    "kind": "invalid",
                    "message": if item.message.is_empty() { "The rule value is invalid".to_string() } else { item.message.clone() },
                    "snapshot": latest,
                    "preview": preview,
                }));
            }
            if item.status == "duplicate" {
                return Ok(json!({
                    "kind": "duplicate",
                    "snapshot": latest,
                    "preview": preview,
                }));
            }
            if item.status == "conflict"
                && confirmed_existing.as_deref() != Some(item.existing_outbound.as_str())
            {
                return Ok(json!({
                    "kind": "changed",
                    "snapshot": latest,
                    "preview": preview,
                }));
            }
            let Some(rule) = item.rule.clone() else {
                return Ok(json!({
                    "kind": "invalid",
                    "message": "The rule value is invalid",
                    "snapshot": latest,
                    "preview": preview,
                }));
            };
            let identity = pages::routing_rule_identity(&rule.match_type, &rule.value);
            let mut next_rules = latest_rules;
            if item.status == "conflict" {
                next_rules.retain(|existing_rule| {
                    pages::routing_rule_identity(&existing_rule.match_type, &existing_rule.value)
                        != identity
                });
            }
            next_rules.push(rule);
            let order = pages::normalize_match_order(&latest.match_order);
            let order_list: Vec<String> = order.split(',').map(|part| part.to_string()).collect();
            let saved = client.routing_save(&next_rules, &order_list, Some(&latest.revision))?;
            let was_conflict = item.status == "conflict";
            let saved_value = serde_json::to_value(saved)
                .map_err(|error| IpcError::Protocol(format!("serialize routing.save: {error}")))?;
            Ok(json!({
                "kind": "saved",
                "was_conflict": was_conflict,
                "saved": saved_value,
                "outbound": outbound,
                "match_type": selection.match_type,
                "value": selection.value,
            }))
        }
        OpTag::RuleSetsEntries {
            id,
            query,
            offset,
            limit,
            seq,
        } => {
            let mut value = client.rulesets_entries(id, query, *offset, *limit)?;
            if let Some(map) = value.as_object_mut() {
                map.insert("seq".into(), json!(seq));
                map.insert("id".into(), json!(id));
            }
            Ok(value)
        }
        OpTag::RuleSetsSave { sets, .. } => enc("ruleSets.save", client.rulesets_save(sets)),
        OpTag::RuleSetsUpdate { id } => enc("ruleSets.update", client.rulesets_update(id)),
        OpTag::DiagnosticsRun { adapter_ids } => client.diagnostics_run(adapter_ids),
        OpTag::DiagnosticsCancel => client.diagnostics_cancel(),
        OpTag::DiagnosticsExportLogs { path } => enc(
            "diagnostics.exportLogs",
            client.diagnostics_export_logs(path),
        ),
        OpTag::DiagnosticsOpenLogDir => enc_unit(
            "diagnostics.openLogDirectory",
            client.diagnostics_open_log_directory(),
        ),
        OpTag::MtuCurrent { adapter_id } => client.mtu_current(adapter_id),
        OpTag::MtuDetect { adapter_id, target } => client.mtu_detect(adapter_id, target),
        OpTag::MtuCancel => client.mtu_cancel(),
        OpTag::MtuApply { adapter_id } => client.mtu_apply(adapter_id),
        OpTag::MtuRestore { adapter_id } => client.mtu_restore(adapter_id),
        OpTag::TunPreflight { adapter_ids } => client.tun_preflight(adapter_ids),
        OpTag::WfpRepair => client.wfp_repair(),
        OpTag::NetworkRepair { actions } => enc(
            "network.repair",
            client.network_repair(actions, true, false),
        ),
        OpTag::DnsClearCache => client.dns_clear_cache(),
        OpTag::DnsClearRecords => enc("dns.clearRecords", client.dns_clear_records()),
        OpTag::DnsCacheEntries { request } => {
            let mut value = enc("dns.cacheEntries", client.dns_cache_entries())?;
            if let Some(map) = value.as_object_mut() {
                map.insert("request".into(), json!(request));
            }
            Ok(value)
        }
        OpTag::DnsDeleteCacheEntry { id, .. } => {
            let deleted = client.dns_delete_cache_entry(id)?;
            Ok(json!({ "id": id, "deleted": deleted }))
        }
        OpTag::DnsExportRecords {
            path,
            format,
            records,
        } => enc(
            "dns.exportRecords",
            client.dns_export_records(path, format, records),
        ),
        OpTag::DnsExportRecordsPage {
            path,
            format,
            query,
        } => {
            let snapshot = client.dns_records_page(query)?;
            enc(
                "dns.exportRecords",
                client.dns_export_records(path, format, &snapshot.records),
            )
        }
        OpTag::EngineExportTrafficStats { path, format, rows } => enc(
            "engine.exportTrafficStats",
            client.engine_export_traffic_stats(path, format, rows),
        ),
        OpTag::DnsTestResolve { domain } => enc("dns.testResolve", client.dns_test_resolve(domain)),
        OpTag::AppearanceUpdate { payload } => {
            enc("appearance.update", client.appearance_update(payload))
        }
        OpTag::AppearanceImportWallpaper { path, payload } => enc(
            "appearance.importWallpaper",
            client.appearance_import_wallpaper(path, payload.as_deref()),
        ),
        OpTag::UpdaterCheck => client.updater_check(),
        OpTag::UpdaterDownload {
            release,
            skip_health_check,
        } => enc(
            "updater.download",
            client.updater_download_with_options(
                release,
                &UpdateDownloadOptions {
                    skip_health_check: *skip_health_check,
                    restart: false,
                },
            ),
        ),
        OpTag::UpdaterHealthCheck { release } => enc(
            "updater.healthCheck",
            client.updater_health_check(release.as_ref()),
        ),
        OpTag::UpdaterClearHistory => enc("updater.clearHistory", client.updater_clear_history()),
        OpTag::UpdaterRestoreBackup { id } => {
            enc("updater.restoreBackup", client.updater_restore_backup(id))
        }
        OpTag::UpdaterDeleteBackup { id } => {
            enc_unit("updater.deleteBackup", client.updater_delete_backup(id))
        }
        OpTag::UpdaterLaunchInstaller { path } => enc_unit(
            "updater.launchInstaller",
            client.updater_launch_installer(path),
        ),
        OpTag::HostOpenDirectory { path } => {
            enc_unit("host.openDirectory", client.host_open_directory(path))
        }
        OpTag::HostOpenUrl { url } => enc_unit("host.openURL", client.host_open_url(url)),
        OpTag::McpStatus => enc("mcp.status", client.mcp_status()),
        OpTag::McpEnable { port, read_only } => {
            enc("mcp.enable", client.mcp_enable(*port, *read_only))
        }
        OpTag::McpDisable => enc_unit("mcp.disable", client.mcp_disable()),
        OpTag::McpPending => enc("mcp.pending", client.mcp_pending()),
        OpTag::McpDecide { id, allow } => enc_unit("mcp.decide", client.mcp_decide(id, *allow)),
        OpTag::PluginInstall { source } => enc("plugins.install", client.plugins_install(source)),
        OpTag::PluginEnable { id } => enc("plugins.enable", client.plugins_enable(id)),
        OpTag::PluginDisable { id } => enc("plugins.disable", client.plugins_disable(id)),
        OpTag::PluginConfigure { id, config } => {
            enc("plugins.configure", client.plugins_configure(id, config))
        }
        OpTag::PluginUninstall { id } => enc(
            "plugins.uninstall",
            client.plugins_uninstall_with_restore(id, false),
        ),
        OpTag::PluginUninstallRestore { id } => enc(
            "plugins.uninstall",
            client.plugins_uninstall_with_restore(id, true),
        ),
        OpTag::PluginPreviewRules {
            id,
            outbound,
            request,
        } => {
            let preview = client.plugins_preview_rules(id, outbound)?;
            let existing = client
                .routing_snapshot()
                .map(|snapshot| snapshot.rules)
                .unwrap_or_default();
            let mut value = serde_json::to_value(preview).map_err(|error| {
                IpcError::Protocol(format!("serialize plugins.previewRules: {error}"))
            })?;
            if let Some(map) = value.as_object_mut() {
                map.insert("request".into(), json!(request));
                map.insert(
                    "existing_rules".into(),
                    serde_json::to_value(existing).unwrap_or_else(|_| json!([])),
                );
            }
            Ok(value)
        }
        OpTag::PluginApplyRules { id, outbound } => enc(
            "plugins.applyRules",
            client.plugins_apply_rules(id, outbound),
        ),
        OpTag::PluginPreviewConfig { id, .. } => {
            enc("plugins.previewConfig", client.plugins_preview_config(id))
        }
        OpTag::PluginPreviewURLRewrite { url, request } => {
            let preview = client.plugins_preview_url_rewrite(url)?;
            let mut value = serde_json::to_value(preview).map_err(|error| {
                IpcError::Protocol(format!("serialize plugins.previewUrlRewrite: {error}"))
            })?;
            if let Some(map) = value.as_object_mut() {
                map.insert("request".into(), json!(request));
            }
            Ok(value)
        }
        OpTag::PluginApplyConfig { id, force } => enc(
            "plugins.applyConfig",
            client.plugins_apply_config(id, *force),
        ),
        OpTag::PluginRestoreConfig { id, target, force } => enc(
            "plugins.restoreConfig",
            client.plugins_restore_config(id, target.as_deref(), *force),
        ),
        OpTag::PluginLogs { id, tail_bytes, .. } => {
            enc("plugins.logs", client.plugins_logs(id, *tail_bytes))
        }
        OpTag::PluginTrustKey {
            key_id,
            public_key,
            comment,
        } => enc(
            "plugins.trustKey",
            client.plugins_trust_key(key_id, public_key, comment),
        ),
        OpTag::PluginUntrustKey { key_id } => {
            enc("plugins.untrustKey", client.plugins_untrust_key(key_id))
        }
        OpTag::PluginRepositoryAdd { url, id, name } => enc(
            "plugins.repositoryAdd",
            client.plugins_repository_add(url, id, name),
        ),
        OpTag::PluginRepositoryRemove { id } => enc(
            "plugins.repositoryRemove",
            client.plugins_repository_remove(id),
        ),
        OpTag::PluginRefreshRepositories { id } => enc(
            "plugins.refreshRepositories",
            client.plugins_refresh_repositories(id.as_deref()),
        ),
        OpTag::PluginCatalog { refresh, .. } => {
            enc("plugins.catalog", client.plugins_catalog(*refresh))
        }
        OpTag::PluginInstallFromRepository { id, version } => enc(
            "plugins.installFromRepository",
            client.plugins_install_from_repository(id, version.as_deref()),
        ),
        OpTag::PluginUpgradeFromRepository { id } => enc(
            "plugins.upgradeFromRepository",
            client.plugins_upgrade_from_repository(id),
        ),
        OpTag::PluginCheckUpdates => enc("plugins.checkUpdates", client.plugins_check_updates()),
        OpTag::PluginPreviewUninstall { id } => enc(
            "plugins.previewUninstall",
            client.plugins_preview_uninstall(id),
        ),
    }
}
