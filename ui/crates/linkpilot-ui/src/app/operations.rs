//! Write-queue completion and operation result handling.

use super::*;
use crate::design::{excerpt, SUMMARY_MAX_CHARS};

impl UiApp {
    pub(crate) fn finish_queue_key(&mut self) {
        if let Some(next) = self.queue.complete() {
            self.start_queued_save(&next);
        }
    }

    pub(crate) fn handle_done(&mut self, tag: OpTag, result: Result<Value, IpcError>) {
        match tag {
            OpTag::SettingsUpdate {
                settings, fields, ..
            } => {
                match decode_reply::<SettingsSnapshot>(result) {
                    Ok(snapshot) => {
                        let hot_applied = snapshot.hot_applied;
                        let restart_required = snapshot.restart_required;
                        let lang = self.lang;
                        self.apply_settings_snapshot_after_save(snapshot, &settings, &fields);
                        if restart_required {
                            self.push_toast(
                                tr(
                                    lang,
                                    "DNS 设置已保存，请重启 TUN 使新配置生效",
                                    "DNS settings saved; restart TUN to apply them",
                                ),
                                ToastKind::Warning,
                            );
                            self.rulesets_refresh_meta();
                        } else if hot_applied {
                            self.push_toast(
                                tr(lang, "DNS 设置已生效", "DNS settings applied"),
                                ToastKind::Success,
                            );
                        } else {
                            self.ok_toast("设置已保存", "Settings saved");
                        }
                    }
                    Err(error) => self.toast_error(error),
                }
                self.finish_queue_key();
            }
            OpTag::SettingsSetAutostart(enabled) => {
                match decode_reply::<SettingsSnapshot>(result) {
                    Ok(snapshot) => {
                        self.apply_settings_snapshot(snapshot);
                        self.ok_toast("开机自启动设置已保存", "Autostart setting saved");
                        self.start_load(LoadKind::Autostart);
                    }
                    Err(error) => self.toast_error(error),
                }
                let _ = enabled;
            }
            OpTag::SettingsSetAutoStartEngine(enabled) => {
                match decode_reply::<SettingsSnapshot>(result) {
                    Ok(snapshot) => {
                        self.apply_settings_snapshot(snapshot);
                        self.ok_toast("引擎自启动设置已保存", "Engine autostart setting saved");
                        self.start_load(LoadKind::Autostart);
                    }
                    Err(error) => self.toast_error(error),
                }
                let _ = enabled;
            }
            OpTag::EngineStart { .. } => match decode_reply::<EngineSnapshot>(result) {
                Ok(snapshot) => {
                    let phase = snapshot.phase.clone();
                    self.apply_routing_engine(&snapshot);
                    self.engine = Some(snapshot);
                    self.engine_err = None;
                    self.engine_unavailable = false;
                    self.engine_start_mode_draft = None;
                    self.sync_scheduling_from_persisted();
                    self.ok_toast("引擎启动请求已提交", "Engine start requested");
                    self.push_toast(format!("engine phase: {phase}"), ToastKind::Success);
                    self.start_load(LoadKind::Tray);
                    self.rulesets_refresh_meta();
                }
                Err(error) => self.toast_error(error),
            },
            OpTag::EngineStop => match decode_reply::<EngineSnapshot>(result) {
                Ok(snapshot) => {
                    let phase = snapshot.phase.clone();
                    self.apply_routing_engine(&snapshot);
                    self.engine = Some(snapshot);
                    self.engine_err = None;
                    self.engine_unavailable = false;
                    self.sync_scheduling_from_persisted();
                    self.ok_toast("引擎已停止", "Engine stopped");
                    self.push_toast(format!("engine phase: {phase}"), ToastKind::Success);
                    self.start_load(LoadKind::Tray);
                }
                Err(error) => self.toast_error(error),
            },
            OpTag::EngineRestart => match decode_reply::<EngineSnapshot>(result) {
                Ok(snapshot) => {
                    let phase = snapshot.phase.clone();
                    self.apply_routing_engine(&snapshot);
                    self.engine = Some(snapshot);
                    self.engine_err = None;
                    self.engine_unavailable = false;
                    self.sync_scheduling_from_persisted();
                    self.ok_toast("引擎已重启", "Engine restarted");
                    self.push_toast(format!("engine phase: {phase}"), ToastKind::Success);
                    self.start_load(LoadKind::Tray);
                    self.rulesets_refresh_meta();
                }
                Err(error) => self.toast_error(error),
            },
            OpTag::EngineSaveScheduling { .. } => {
                self.finish_scheduling_save(decode_reply::<Vec<AdapterView>>(result));
            }
            OpTag::AdapterRefresh => match decode_reply::<Vec<AdapterView>>(result) {
                Ok(adapters) => {
                    if self.adopt_adapters_snapshot(adapters) {
                        self.ok_toast("网卡列表已刷新", "Adapters refreshed");
                    }
                }
                Err(error) => self.toast_error(error),
            },
            OpTag::BlockedAdd { adapter, domain } => match result {
                Ok(_) => {
                    self.ok_toast("已添加拦截域名", "Blocked domain added");
                    self.push_toast(format!("{adapter} · {domain}"), ToastKind::Success);
                    self.start_load(LoadKind::Blocked);
                }
                Err(error) => self.toast_error(describe_error(&error)),
            },
            OpTag::BlockedRemove { adapter, domain } => match result {
                Ok(_) => {
                    self.ok_toast("已移除拦截域名", "Blocked domain removed");
                    self.push_toast(format!("{adapter} · {domain}"), ToastKind::Success);
                    self.start_load(LoadKind::Blocked);
                }
                Err(error) => self.toast_error(describe_error(&error)),
            },
            OpTag::BlockedClear => match result {
                Ok(_) => {
                    self.ok_toast("已清空全部拦截域名", "All blocked domains cleared");
                    self.start_load(LoadKind::Blocked);
                }
                Err(error) => self.toast_error(describe_error(&error)),
            },
            OpTag::RoutingSave { .. } => self.routing_finish_save(result),
            OpTag::RoutingValidate {
                draft_id,
                sequence,
                is_new,
                ..
            } => self.routing_validation_done(draft_id, sequence, is_new, result),
            OpTag::RoutingTestMatch { .. } => {
                self.routing_test_ui.loading = false;
                match decode_reply::<RoutingTestMatchResult>(result) {
                    Ok(match_result) => {
                        self.routing_test_ui.error.clear();
                        self.routing_test_ui.result = Some(match_result);
                    }
                    Err(error) => {
                        self.routing_test_ui.result = None;
                        self.routing_test_ui.error = error;
                    }
                }
            }
            OpTag::RoutingAnalyze { request, .. } => {
                self.routing_tools_analyze_done(request, result)
            }
            OpTag::RoutingSimulate { request, .. } => {
                self.routing_tools_simulate_done(request, result)
            }
            OpTag::RoutingDiff { request, .. } => self.routing_tools_diff_done(request, result),
            OpTag::RoutingListProcessChoices => self.routing_processes_done(result),
            OpTag::RoutingMeta { request, quiet } => self.routing_meta_done(request, quiet, result),
            OpTag::RoutingPreviewBatch { request, .. } => {
                if request == self.routing_ui.batch_request {
                    self.routing_ui.batch_checking = false;
                    match decode_reply::<RoutingBatchPreview>(result) {
                        Ok(preview) => {
                            self.routing_ui.batch_preview = Some(preview);
                            self.routing_ui.replace_batch_conflicts = false;
                        }
                        Err(error) => {
                            self.routing_ui.batch_preview = None;
                            let lang = self.lang;
                            self.push_toast(
                                format!(
                                    "{} · {}",
                                    tr(lang, "批量检查失败", "Batch check failed"),
                                    error,
                                ),
                                ToastKind::Error,
                            );
                        }
                    }
                }
            }
            OpTag::RoutingImport { .. } => match decode_reply::<RoutingSnapshot>(result) {
                Ok(snapshot) => {
                    self.routing_ui.import_pending = false;
                    self.routing_ui.import_path_open = false;
                    self.routing_ui.import_preview = Some(snapshot);
                    self.routing_ui.import_preview_open = true;
                }
                Err(error) => {
                    self.routing_ui.import_pending = false;
                    self.routing_ui.import_preview = None;
                    self.routing_ui.import_preview_open = false;
                    let lang = self.lang;
                    self.push_toast(
                        format!("{} · {}", tr(lang, "导入失败", "Import failed"), error,),
                        ToastKind::Error,
                    );
                }
            },
            OpTag::RoutingExport { .. } => match decode_reply::<String>(result) {
                Ok(path) => {
                    self.routing_ui.export_pending = false;
                    self.routing_ui.export_path_open = false;
                    let lang = self.lang;
                    self.push_toast(
                        format!("{} · {}", tr(lang, "导出完成", "Export complete"), path,),
                        ToastKind::Success,
                    );
                }
                Err(error) => {
                    self.routing_ui.export_pending = false;
                    let lang = self.lang;
                    self.push_toast(
                        format!("{} · {}", tr(lang, "导出失败", "Export failed"), error,),
                        ToastKind::Error,
                    );
                }
            },
            OpTag::RoutingCheckOutbounds => self.routing_check_outbounds_done(result),
            OpTag::ConnectionsQuickOpen { request, .. } => {
                self.connections_quick_open_done(request, result)
            }
            OpTag::ConnectionsQuickPreview { request, .. } => {
                self.connections_quick_preview_done(request, result)
            }
            OpTag::ConnectionsQuickSave {
                selection,
                outbound,
                phase,
                mode,
                ..
            } => self.connections_quick_save_done(selection, outbound, phase, mode, result),
            OpTag::RuleSetsEntries { id, seq, .. } => self.rulesets_entries_done(id, seq, result),
            OpTag::RuleSetsSave { kind, .. } => self.rulesets_save_done(kind, result),
            OpTag::RuleSetsUpdate { id } => self.rulesets_update_done(id, result),
            OpTag::DiagnosticsRun { .. } => match decode_reply::<DiagnosticSnapshot>(result) {
                Ok(snapshot) => {
                    self.diagnostics = Some(snapshot);
                    self.diagnostics_err = None;
                    self.ok_toast("网络诊断已完成", "Diagnostics completed");
                    self.start_load(LoadKind::Logs);
                }
                Err(error) => {
                    self.diagnostics_err = Some(error.clone());
                    self.toast_error(error);
                    self.start_load(LoadKind::Diagnostics);
                }
            },
            OpTag::DiagnosticsCancel => {
                match decode_reply::<DiagnosticSnapshot>(result.clone()) {
                    Ok(snapshot) => {
                        self.diagnostics = Some(snapshot);
                        self.diagnostics_err = None;
                    }
                    Err(error) => self.toast_error(error),
                }
                if result.is_ok() {
                    self.ok_toast("诊断已取消", "Diagnostics cancelled");
                }
            }
            OpTag::DiagnosticsExportLogs { .. } => match decode_reply::<String>(result) {
                Ok(path) => {
                    self.ok_toast("日志已导出", "Logs exported");
                    self.push_toast(path, ToastKind::Success);
                }
                Err(error) => self.toast_error(error),
            },
            OpTag::DiagnosticsOpenLogDir => match result {
                Ok(_) => self.ok_toast("已打开日志目录", "Log directory opened"),
                Err(error) => self.toast_error(describe_error(&error)),
            },
            OpTag::MtuCurrent { .. } => match decode_reply::<MTUInfo>(result) {
                Ok(info) => {
                    self.mtu_current = Some(info);
                    self.mtu_err = None;
                }
                Err(error) => {
                    self.mtu_err = Some(error.clone());
                    self.toast_error(error);
                }
            },
            OpTag::MtuDetect { .. } => match decode_reply::<MTUResult>(result) {
                Ok(mtu) => {
                    self.mtu_current = Some(mtu.info.clone());
                    self.mtu_result = Some(mtu);
                    self.mtu_err = None;
                    self.ok_toast("MTU 探测已完成", "MTU detection completed");
                }
                Err(error) => {
                    self.mtu_err = Some(error.clone());
                    self.toast_error(error);
                }
            },
            OpTag::MtuCancel => match result {
                Ok(_) => self.ok_toast("MTU 探测已取消", "MTU detection cancelled"),
                Err(error) => self.toast_error(describe_error(&error)),
            },
            OpTag::MtuApply { .. } => match decode_reply::<MTUInfo>(result) {
                Ok(info) => {
                    self.mtu_current = Some(info.clone());
                    self.mtu_apply_msg = Some(format!("MTU applied: {}", info.current));
                    self.mtu_err = None;
                    self.ok_toast("MTU 已应用", "MTU applied");
                }
                Err(error) => self.toast_error(error),
            },
            OpTag::MtuRestore { .. } => match decode_reply::<MTUInfo>(result) {
                Ok(info) => {
                    self.mtu_current = Some(info.clone());
                    self.mtu_apply_msg = Some(format!("MTU restored: {}", info.current));
                    self.mtu_err = None;
                    self.ok_toast("MTU 已恢复", "MTU restored");
                }
                Err(error) => self.toast_error(error),
            },
            OpTag::TunPreflight { .. } => match decode_reply::<TunPreflightSnapshot>(result) {
                Ok(snapshot) => {
                    self.tun = Some(snapshot);
                    self.tun_err = None;
                }
                Err(error) => {
                    self.tun_err = Some(error.clone());
                }
            },
            OpTag::WfpRepair => match decode_reply::<WFPRepairResult>(result) {
                Ok(repair) => {
                    let repaired = repair.repaired;
                    self.wfp_result = Some(repair);
                    self.wfp_err = None;
                    if repaired {
                        self.ok_toast("WFP 修复成功", "WFP repaired");
                    } else {
                        self.info_toast("WFP 修复未完成", "WFP repair did not complete");
                    }
                }
                Err(error) => {
                    self.wfp_err = Some(error.clone());
                    self.toast_error(error);
                }
            },
            OpTag::NetworkRepair { .. } => {
                let network = &mut self.diagnostics_ui.network_check;
                network.repairing = false;
                network.repair_confirm_open = false;
                match decode_reply::<NetworkRepairResult>(result) {
                    Ok(repair) => {
                        let diagnosis = repair.diagnosis.clone();
                        let ok = repair.ok;
                        network.repair_result = Some(repair);
                        network.repair_error = None;
                        network.diagnosis = Some(diagnosis);
                        network.error = None;
                        if ok {
                            self.ok_toast("网络修复已完成", "Network repair completed");
                        } else {
                            self.info_toast("网络修复未全部完成", "Network repair incomplete");
                        }
                    }
                    Err(error) => {
                        network.repair_error = Some(error.clone());
                        self.toast_error(error);
                    }
                }
            }
            OpTag::DnsClearCache => {
                self.dns_cache_busy = false;
                match decode_reply::<DNSCacheClearResult>(result) {
                    Ok(cleared) => {
                        if cleared.persistent_pending {
                            self.info_toast(
                                "DNS 缓存已清除；持久缓存将在 TUN 停止后清理",
                                "DNS cache cleared; persistent cache will be removed after TUN stops",
                            );
                        } else {
                            self.ok_toast("DNS 缓存已清除", "DNS cache cleared");
                        }
                    }
                    Err(error) => {
                        self.toast_error(error);
                    }
                }
            }
            OpTag::DnsClearRecords => {
                self.dns_records_ui.clearing = false;
                match decode_reply::<DNSClearRecordsResult>(result) {
                    Ok(cleared) => {
                        self.dns_records_ui.clear_error = None;
                        self.dns_records_ui.snapshot.records.clear();
                        self.dns_records_ui.snapshot.total = 0;
                        self.dns_records_ui.snapshot.filtered_total = 0;
                        self.dns_records_ui.snapshot.offset = 0;
                        self.dns_records_ui.snapshot.limit = 0;
                        self.dns_records_ui.page = 0;
                        if self.inflight.contains(&LoadKind::DnsRecords) {
                            self.dns_records_ui.discard_next_reply = true;
                        } else {
                            self.load_dns_records(false);
                        }
                        if cleared.cleared_records > 0 {
                            let message = match self.lang {
                                Lang::Zh => {
                                    format!("已清空 {} 条解析记录", cleared.cleared_records)
                                }
                                Lang::En => {
                                    format!("Cleared {} DNS records", cleared.cleared_records)
                                }
                            };
                            self.push_toast(message, ToastKind::Success);
                        } else {
                            self.info_toast("没有可清空的解析记录", "No DNS records to clear");
                        }
                    }
                    Err(error) => {
                        self.dns_records_ui.clear_error = Some(error.clone());
                        self.dns_records_schedule_poll();
                        self.toast_error(error);
                    }
                }
            }
            OpTag::DnsCacheEntries { request } => self.dns_cache_entries_done(request, result),
            OpTag::DnsDeleteCacheEntry { id, request } => {
                self.dns_delete_cache_entry_done(&id, request, result)
            }
            OpTag::DnsExportRecords { .. } | OpTag::DnsExportRecordsPage { .. } => {
                self.dns_export_ui.pending = false;
                match decode_reply::<String>(result) {
                    Ok(path) => {
                        self.dns_export_ui.open = false;
                        self.dns_export_ui.error = None;
                        self.ok_toast("解析记录已导出", "DNS records exported");
                        self.push_toast(path, ToastKind::Success);
                    }
                    Err(error) => {
                        self.dns_export_ui.error = Some(error.clone());
                        let lang = self.lang;
                        self.push_toast(
                            tr(lang, "导出失败", "Export failed").to_string() + " · " + &error,
                            ToastKind::Error,
                        );
                    }
                }
            }
            OpTag::EngineExportTrafficStats { .. } => {
                self.traffic_export_ui.pending = false;
                match decode_reply::<String>(result) {
                    Ok(path) => {
                        self.traffic_export_ui.open = false;
                        self.traffic_export_ui.error = None;
                        self.ok_toast("流量统计已导出", "Traffic stats exported");
                        self.push_toast(path, ToastKind::Success);
                    }
                    Err(error) => {
                        self.traffic_export_ui.error = Some(error.clone());
                        let lang = self.lang;
                        self.push_toast(
                            tr(lang, "导出失败", "Export failed").to_string() + " · " + &error,
                            ToastKind::Error,
                        );
                    }
                }
            }
            OpTag::DnsTestResolve { .. } => {
                self.dns_test_ui.loading = false;
                match decode_reply::<DNSTestResolveResult>(result) {
                    Ok(test) => {
                        self.dns_test_ui.error.clear();
                        let recorded = test.recorded;
                        self.dns_test_ui.result = Some(test);
                        if recorded {
                            // Make the new resolution record visible immediately.
                            if self.inflight.contains(&LoadKind::DnsRecords) {
                                self.dns_records_ui.discard_next_reply = true;
                            } else {
                                self.load_dns_records(false);
                            }
                        }
                    }
                    Err(error) => {
                        self.dns_test_ui.result = None;
                        self.dns_test_ui.error = error;
                    }
                }
            }
            OpTag::AppearanceUpdate { .. } => {
                match decode_reply::<String>(result) {
                    Ok(payload) => match self.apply_appearance_payload(&payload) {
                        Ok(()) => {
                            self.appearance_err = None;
                            self.ok_toast("外观设置已保存", "Appearance saved");
                        }
                        Err(error) => self.toast_error(error),
                    },
                    Err(error) => self.toast_error(error),
                }
                self.finish_queue_key();
            }
            OpTag::AppearanceImportWallpaper { .. } => match decode_reply::<String>(result) {
                Ok(payload) => match self.apply_appearance_payload(&payload) {
                    Ok(()) => {
                        self.appearance_err = None;
                        self.ok_toast("壁纸已导入", "Wallpaper imported");
                    }
                    Err(error) => self.toast_error(error),
                },
                Err(error) => self.toast_error(error),
            },
            OpTag::UpdaterCheck => {
                let release_raw = result
                    .as_ref()
                    .ok()
                    .and_then(|value| value.get("release").cloned());
                match decode_reply::<UpdateCheckResult>(result) {
                    Ok(check) => {
                        let available = check.available;
                        self.update_result = Some(check);
                        self.update_release_raw = release_raw;
                        self.update_err = None;
                        if available {
                            self.ok_toast("发现新版本", "Update available");
                        } else {
                            self.info_toast("当前已是最新版本", "Already up to date");
                        }
                    }
                    Err(error) => {
                        self.update_err = Some(error.clone());
                        self.toast_error(error);
                    }
                }
            }
            OpTag::UpdaterDownload { .. } => match decode_reply::<UpdateDownloadResult>(result) {
                Ok(download) => {
                    let path = download.path.clone();
                    let resumed = download.resumed || download.from_partial;
                    self.update_downloaded_path = Some(path.clone());
                    self.update_download_result = Some(download);
                    self.update_err = None;
                    self.ok_toast("LinkPilot 安装包已下载", "LinkPilot installer downloaded");
                    if resumed {
                        self.ok_toast("已从断点续传下载", "Resumed partial download");
                    }
                    self.push_toast(path, ToastKind::Success);
                    self.start_load(LoadKind::UpdateHistory);
                    self.start_load(LoadKind::UpdatePartials);
                    self.start_load(LoadKind::UpdateRecovery);
                }
                Err(error) => {
                    self.update_err = Some(error.clone());
                    self.toast_error(error);
                    self.start_load(LoadKind::UpdateHistory);
                    self.start_load(LoadKind::UpdatePartials);
                    self.start_load(LoadKind::UpdateRecovery);
                }
            },
            OpTag::UpdaterHealthCheck { .. } => {
                match decode_reply::<UpdateHealthCheckResult>(result) {
                    Ok(health) => {
                        let ok = health.ok;
                        let failed_message = health.message.clone();
                        self.update_health = Some(health);
                        self.update_health_err = None;
                        if ok {
                            self.ok_toast("更新前检查通过", "Pre-update health check passed");
                        } else {
                            self.push_toast(
                                tr(
                                    self.lang,
                                    "更新前检查未通过，可重试或跳过检查后下载",
                                    "Pre-update health check failed; retry or download anyway",
                                )
                                .to_string(),
                                ToastKind::Warning,
                            );
                            if !failed_message.trim().is_empty() {
                                self.push_toast(
                                    excerpt(&failed_message, SUMMARY_MAX_CHARS),
                                    ToastKind::Warning,
                                );
                            }
                        }
                    }
                    Err(error) => {
                        self.update_health = None;
                        self.update_health_err = Some(error.clone());
                        self.toast_error(error);
                    }
                }
            }
            OpTag::UpdaterClearHistory => match decode_reply::<UpdateHistorySnapshot>(result) {
                Ok(snapshot) => {
                    self.update_history = Some(snapshot);
                    self.update_history_err = None;
                    self.ok_toast("更新历史已清除", "Update history cleared");
                }
                Err(error) => {
                    self.update_history_err = Some(error.clone());
                    self.toast_error(error);
                }
            },
            OpTag::UpdaterRestoreBackup { .. } => {
                match decode_reply::<UpdateRestoreResult>(result) {
                    Ok(restored) => {
                        self.ok_toast("已恢复备份配置", "Backup configuration restored");
                        self.push_toast(
                            format!(
                                "{}: {}",
                                tr(self.lang, "已恢复文件", "Restored files"),
                                restored.restored_files.len()
                            ),
                            ToastKind::Success,
                        );
                        if restored.restored_settings {
                            self.start_load(LoadKind::Settings);
                        }
                        self.start_load(LoadKind::UpdateBackups);
                    }
                    Err(error) => self.toast_error(error),
                }
            }
            OpTag::UpdaterDeleteBackup { .. } => match result {
                Ok(_) => {
                    self.ok_toast("备份已删除", "Backup deleted");
                    self.start_load(LoadKind::UpdateBackups);
                }
                Err(error) => self.toast_error(describe_error(&error)),
            },
            OpTag::UpdaterLaunchInstaller { .. } => match result {
                Ok(_) => self.ok_toast(
                    "正在启动 LinkPilot 安装程序",
                    "Launching LinkPilot installer",
                ),
                Err(error) => self.toast_error(describe_error(&error)),
            },
            OpTag::HostOpenDirectory { .. } | OpTag::HostOpenUrl { .. } => match result {
                Ok(_) => self.ok_toast("已打开", "Opened"),
                Err(error) => self.toast_error(describe_error(&error)),
            },
            OpTag::McpStatus => match decode_reply::<MCPStatus>(result) {
                Ok(status) => {
                    self.mcp_status = Some(status);
                    self.mcp_err = None;
                }
                Err(error) => {
                    self.mcp_err = Some(error);
                }
            },
            OpTag::McpEnable { .. } => match decode_reply::<MCPConnection>(result) {
                Ok(connection) => {
                    self.mcp_status = Some(connection.status);
                    self.mcp_token = Some(connection.token);
                    self.mcp_err = None;
                    self.ok_toast("MCP 服务已启用", "MCP server enabled");
                    self.start_op(OpTag::McpPending);
                }
                Err(error) => {
                    self.mcp_err = Some(error.clone());
                    self.toast_error(error);
                }
            },
            OpTag::McpDisable => match result {
                Ok(_) => {
                    if let Some(status) = self.mcp_status.as_mut() {
                        status.enabled = false;
                        status.url.clear();
                    }
                    self.mcp_token = None;
                    self.mcp_pending.clear();
                    self.mcp_pending_loaded = false;
                    self.mcp_pending_err = None;
                    self.ok_toast("MCP 服务已停用", "MCP server disabled");
                    self.start_op(OpTag::McpStatus);
                    self.start_op(OpTag::McpPending);
                }
                Err(error) => {
                    let text = describe_error(&error);
                    self.mcp_err = Some(text.clone());
                    self.toast_error(text);
                }
            },
            OpTag::McpPending => match decode_reply::<MCPPendingSnapshot>(result) {
                Ok(snapshot) => {
                    self.mcp_pending = snapshot.pending;
                    self.mcp_pending_loaded = true;
                    self.mcp_pending_err = None;
                }
                Err(error) => {
                    self.mcp_pending_err = Some(error);
                }
            },
            OpTag::McpDecide { id, allow } => match result {
                Ok(_) => {
                    self.ok_toast(
                        if allow {
                            "已允许 MCP 操作"
                        } else {
                            "已拒绝 MCP 操作"
                        },
                        if allow {
                            "MCP operation approved"
                        } else {
                            "MCP operation denied"
                        },
                    );
                    self.push_toast(format!("{id}: {allow}"), ToastKind::Success);
                    self.start_op(OpTag::McpPending);
                    self.start_op(OpTag::McpStatus);
                }
                Err(error) => {
                    let text = describe_error(&error);
                    self.mcp_pending_err = Some(text.clone());
                    self.toast_error(text);
                    self.start_op(OpTag::McpPending);
                }
            },
            OpTag::PluginInstall { .. } => self.plugins_handle_install(result),
            OpTag::PluginEnable { .. } => self.plugins_handle_enable(result),
            OpTag::PluginDisable { .. } => self.plugins_handle_disable(result),
            OpTag::PluginConfigure { .. } => self.plugins_handle_configure(result),
            OpTag::PluginUninstall { id } => self.plugins_handle_uninstall(&id, result),
            OpTag::PluginPreviewRules {
                id,
                outbound,
                request,
            } => self.plugins_handle_preview(&id, &outbound, request, result),
            OpTag::PluginApplyRules { .. } => self.plugins_handle_apply(result),
            OpTag::PluginPreviewConfig { id, request } => {
                self.plugins_handle_preview_config(&id, request, result)
            }
            OpTag::PluginPreviewURLRewrite { request, .. } => {
                self.plugins_handle_preview_url_rewrite(request, result)
            }
            OpTag::PluginApplyConfig { id, .. } => self.plugins_handle_apply_config(&id, result),
            OpTag::PluginRestoreConfig { id, .. } => {
                self.plugins_handle_restore_config(&id, result)
            }
            OpTag::PluginLogs { id, request, .. } => self.plugins_handle_logs(&id, request, result),
            OpTag::PluginTrustKey { .. } => self.plugins_handle_trust(result),
            OpTag::PluginUntrustKey { key_id } => self.plugins_handle_untrust(&key_id, result),
            OpTag::PluginRepositoryAdd { .. } => self.plugins_handle_repository_add(result),
            OpTag::PluginRepositoryRemove { id } => {
                self.plugins_handle_repository_remove(&id, result)
            }
            OpTag::PluginRefreshRepositories { .. } => {
                self.plugins_handle_refresh_repositories(result)
            }
            OpTag::PluginCatalog { request, .. } => self.plugins_handle_catalog(request, result),
            OpTag::PluginInstallFromRepository { id, .. } => {
                self.plugins_handle_install_from_repository(&id, result)
            }
            OpTag::PluginUpgradeFromRepository { id } => {
                self.plugins_handle_upgrade_from_repository(&id, result)
            }
            OpTag::PluginCheckUpdates => self.plugins_handle_check_updates(result),
            OpTag::PluginPreviewUninstall { id } => {
                self.plugins_handle_preview_uninstall(&id, result)
            }
            OpTag::PluginUninstallRestore { id } => self.plugins_handle_uninstall(&id, result),
        }
    }
}
