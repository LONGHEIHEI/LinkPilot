//! About and updates page state/actions and renderer.

use std::path::Path;

use cpui::{IconName, Tone, Ui};
use linkpilot_ipc::{validate_directory_path, validate_path, validate_url};
use serde_json::Value;

use crate::design::*;
use crate::util::*;
use crate::{OpTag, UiApp, UpdateBackupPending};

// ---------------------------------------------------------------------------
// About & updates page
// ---------------------------------------------------------------------------

pub(crate) enum AboutAction {
    OpenUrl(String),
    OpenContainingDirectory(String),
    Check,
    Download(Value),
    DownloadOverride(Value),
    HealthCheck,
    LaunchInstaller(String),
    RefreshUpdateStatus,
    RequestClearHistory,
    RequestRestoreBackup(String),
    RequestDeleteBackup(String),
}

fn update_outcome_tone(outcome: &str) -> Tone {
    match outcome {
        "succeeded" => Tone::Success,
        "failed" => Tone::Danger,
        "rolled_back" | "installing" => Tone::Warning,
        "canceled" => Tone::Neutral,
        _ => Tone::Neutral,
    }
}

fn update_outcome_label(lang: Lang, outcome: &str) -> String {
    match outcome {
        "succeeded" => tr(lang, "成功", "Succeeded").to_string(),
        "failed" => tr(lang, "失败", "Failed").to_string(),
        "rolled_back" => tr(lang, "已回滚", "Rolled back").to_string(),
        "installing" => tr(lang, "安装中", "Installing").to_string(),
        "canceled" => tr(lang, "已取消", "Canceled").to_string(),
        "" => tr(lang, "未知", "Unknown").to_string(),
        other => other.to_string(),
    }
}

impl UiApp {
    pub(crate) fn page_about(&mut self, ui: &mut Ui<'_>, header_actions: Vec<AboutAction>) {
        let lang = self.lang;
        let mut actions: Vec<AboutAction> = header_actions;
        let about = self.about.clone();
        let about_err = self.about_err.clone();
        let update_result = self.update_result.clone();
        let update_release_raw = self.update_release_raw.clone();
        let update_err = self.update_err.clone();
        let progress = self.update_progress.clone();
        let downloaded_path = self.update_downloaded_path.clone();
        let download_result = self.update_download_result.clone();
        let health = self.update_health.clone();
        let health_err = self.update_health_err.clone();
        let history = self.update_history.clone();
        let history_err = self.update_history_err.clone();
        let backups = self.update_backups.clone();
        let backups_err = self.update_backups_err.clone();
        let partials = self.update_partials.clone();
        let partials_err = self.update_partials_err.clone();
        let recovery = self.update_recovery.clone();
        let recovery_err = self.update_recovery_err.clone();

        if let Some(error) = about_err.clone() {
            alert_error(ui, lang, "产品信息读取失败", "Product info failed", &error);
        }

        group_surface(ui, |ui| {
            ui.heading(tr(lang, "LinkPilot", "LinkPilot"));
            ui.separator();
            match &about {
                Some(about) => {
                    kv(ui, tr(lang, "名称", "Name"), about.name.clone());
                    kv(ui, tr(lang, "版本", "Version"), about.version.clone());
                    kv_mono(
                        ui,
                        tr(lang, "后端版本", "Backend version"),
                        about.backend_version.clone(),
                    );
                    kv(
                        ui,
                        tr(lang, "协议版本", "Protocol version"),
                        format!("v{}", about.protocol_version),
                    );
                    kv(ui, tr(lang, "许可证", "License"), about.license.clone());
                    ui.separator();
                    ui.column().w_fill().gap(4).children(|ui| {
                        ui.row()
                            .w_fill()
                            .gap(8)
                            .items_center()
                            .flex_wrap()
                            .children(|ui| {
                                for (label, url) in [
                                    (tr(lang, "代码仓库", "Repository"), about.repository.clone()),
                                    (tr(lang, "发布页面", "Releases"), about.releases.clone()),
                                ] {
                                    let link_clicked = if url.is_empty() {
                                        ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                                            ui.button(label)
                                                .outline()
                                                .icon(IconName::ArrowUpRight)
                                                .disabled(true)
                                                .clicked()
                                        })
                                    } else {
                                        ui.button(label)
                                            .outline()
                                            .icon(IconName::ArrowUpRight)
                                            .clicked()
                                    };
                                    if link_clicked {
                                        actions.push(AboutAction::OpenUrl(url.clone()));
                                    }
                                }
                            });
                    });
                }
                None => {
                    if about_err.is_none() {
                        loading_row(ui, lang, self.animations_enabled());
                    }
                }
            }
        });

        group_surface(ui, |ui| {
            let downloading = progress
                .as_ref()
                .map(|progress| progress.state == "downloading")
                .unwrap_or(false);
            ui.row()
                .w_fill()
                .items_center()
                .gap(8)
                .flex_wrap()
                .children(|ui| {
                    ui.heading(tr(lang, "更新", "Updates"));
                    if let Some(result) = &update_result {
                        status_text(
                            ui,
                            if result.available {
                                Tone::Success
                            } else {
                                Tone::Neutral
                            },
                            if result.available {
                                tr(lang, "有可用更新", "Update available")
                            } else {
                                tr(lang, "已是最新", "Up to date")
                            },
                        );
                        ui.text(format!(
                            "{}: {} → {}",
                            tr(lang, "当前版本", "Current"),
                            result.current_version,
                            result.release.tag_name
                        ))
                        .text_sm()
                        .mono()
                        .muted()
                        .selectable();
                    }
                    ui.spacer();
                    if ui
                        .button(tr(lang, "刷新状态", "Refresh status"))
                        .ghost()
                        .icon(IconName::Refresh)
                        .clicked()
                    {
                        actions.push(AboutAction::RefreshUpdateStatus);
                    }
                });
            if let Some(error) = update_err.clone() {
                alert_error(ui, lang, "更新检查失败", "Update check failed", &error);
            }
            if let Some(state) = recovery
                .as_ref()
                .filter(|snapshot| snapshot.present && !snapshot.state.id.is_empty())
                .map(|snapshot| &snapshot.state)
            {
                ui.separator();
                let tone = if state.blocked || !state.retryable {
                    Tone::Danger
                } else {
                    Tone::Warning
                };
                let title = if state.blocked {
                    tr(
                        lang,
                        "更新已暂停，需手动处理",
                        "Update paused; manual action needed",
                    )
                } else if state.retryable {
                    tr(
                        lang,
                        "上次更新失败，可重试",
                        "Last update failed; retry available",
                    )
                } else {
                    tr(lang, "上次更新失败", "Last update failed")
                };
                if !state.message.trim().is_empty() {
                    notice_auto(ui, lang, tone, Some(title), &state.message);
                } else {
                    notice(ui, tone, Some(title), "");
                }
                ui.row()
                    .w_fill()
                    .items_center()
                    .gap(8)
                    .flex_wrap()
                    .children(|ui| {
                        if !state.from_version.is_empty() || !state.to_version.is_empty() {
                            meta_pair(
                                ui,
                                tr(lang, "版本", "Versions"),
                                &format!("{} → {}", state.from_version, state.to_version),
                            );
                        }
                        if !state.stage.is_empty() {
                            meta_pair(ui, tr(lang, "阶段", "Stage"), &state.stage);
                        }
                        if !state.outcome.is_empty() {
                            meta_pair(
                                ui,
                                tr(lang, "结果", "Outcome"),
                                &update_outcome_label(lang, &state.outcome),
                            );
                        }
                        if !state.action.is_empty() {
                            meta_pair(ui, tr(lang, "恢复操作", "Recovery"), &state.action);
                        }
                        if state.attempt > 0 {
                            meta_pair(
                                ui,
                                tr(lang, "尝试次数", "Attempts"),
                                &state.attempt.to_string(),
                            );
                        }
                        if !state.backup_id.is_empty() {
                            meta_pair(ui, tr(lang, "配置备份", "Backup"), &state.backup_id);
                        }
                        if state.blocked {
                            status_text(
                                ui,
                                Tone::Danger,
                                tr(lang, "已阻止自动重试", "Automatic retries blocked"),
                            );
                        }
                    });
            }
            if let Some(error) = recovery_err.clone() {
                alert_error(
                    ui,
                    lang,
                    "恢复状态读取失败",
                    "Recovery status failed",
                    &error,
                );
            }
            ui.row().w_fill().items_center().gap(8).flex_wrap().children(|ui| {
                status_text(
                    ui,
                    Tone::Accent,
                    tr(lang, "LinkPilot 独立更新通道", "LinkPilot update channel"),
                );
                info_tip(
                    ui,
                    tr(lang, "更新通道说明", "Update channel details"),
                    tr(
                        lang,
                        "点击“检查更新”从 linkpilot-cpui-update-channel 读取最新版本，并只下载 LinkPilot-Setup-<版本>.exe 与 SHA-256 校验值，不会下载 Wails 安装包。",
                        "Choose Check for updates to query linkpilot-cpui-update-channel and download only LinkPilot-Setup-<version>.exe with its SHA-256 digest. Wails installers are never downloaded.",
                    ),
                );
            });
            if let Some(error) = health_err.clone() {
                alert_error(
                    ui,
                    lang,
                    "更新前检查失败",
                    "Pre-update health check failed",
                    &error,
                );
            }
            if let Some(health) = &health {
                ui.separator();
                ui.row()
                    .w_fill()
                    .items_center()
                    .gap(8)
                    .flex_wrap()
                    .children(|ui| {
                        status_text(
                            ui,
                            if health.ok {
                                Tone::Success
                            } else {
                                Tone::Danger
                            },
                            if health.ok {
                                tr(lang, "更新前检查通过", "Pre-update health check passed")
                            } else {
                                tr(lang, "更新前检查未通过", "Pre-update health check failed")
                            },
                        );
                        if !health.release_tag.is_empty() {
                            meta_pair(ui, tr(lang, "目标版本", "Target"), &health.release_tag);
                        }
                        if !health.checked_at.is_empty() {
                            meta_pair(ui, tr(lang, "检查时间", "Checked"), &health.checked_at);
                        }
                    });
                if !health.message.trim().is_empty() {
                    notice_auto(
                        ui,
                        lang,
                        if health.ok {
                            Tone::Neutral
                        } else {
                            Tone::Danger
                        },
                        None,
                        &health.message,
                    );
                }
                if !health.endpoints.is_empty() {
                    ui.column().w_fill().gap(4).children(|ui| {
                        for endpoint in &health.endpoints {
                            ui.row()
                                .w_fill()
                                .items_center()
                                .gap(8)
                                .flex_wrap()
                                .children(|ui| {
                                    let label = if endpoint.label.is_empty() {
                                        tr(lang, "端点", "Endpoint")
                                    } else {
                                        endpoint.label.as_str()
                                    };
                                    status_text(
                                        ui,
                                        if endpoint.ok {
                                            Tone::Success
                                        } else {
                                            Tone::Danger
                                        },
                                        label,
                                    );
                                    if !endpoint.kind.is_empty() {
                                        meta_pair(ui, tr(lang, "类型", "Kind"), &endpoint.kind);
                                    }
                                    if endpoint.status > 0 {
                                        meta_pair(
                                            ui,
                                            tr(lang, "状态码", "Status"),
                                            &endpoint.status.to_string(),
                                        );
                                    }
                                    if endpoint.latency_ms > 0 {
                                        meta_pair(
                                            ui,
                                            tr(lang, "延迟", "Latency"),
                                            &format!("{} ms", endpoint.latency_ms),
                                        );
                                    }
                                    if !endpoint.error.is_empty() {
                                        ui.text(excerpt(&endpoint.error, SUMMARY_MAX_CHARS))
                                            .text_sm()
                                            .muted()
                                            .tooltip(endpoint.error.clone())
                                            .selectable();
                                    }
                                });
                        }
                    });
                }
            }
            if let Some(result) = &update_result {
                let release = &result.release;
                let can_download = result.available
                    && update_release_raw.is_some()
                    && !downloading
                    && !release.tag_name.trim().is_empty();
                let health_failed = health.as_ref().map(|health| !health.ok).unwrap_or(false);
                let allow_override = update_err.is_some() || health_failed;
                ui.row()
                    .w_fill()
                    .gap(8)
                    .items_center()
                    .flex_wrap()
                    .children(|ui| {
                        let download_clicked = if can_download {
                            ui.button(tr(
                                lang,
                                "下载 LinkPilot 安装包",
                                "Download LinkPilot installer",
                            ))
                            .primary()
                            .icon(IconName::Download)
                            .clicked()
                        } else {
                            ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                                ui.button(tr(
                                    lang,
                                    "下载 LinkPilot 安装包",
                                    "Download LinkPilot installer",
                                ))
                                .primary()
                                .icon(IconName::Download)
                                .disabled(true)
                                .clicked()
                            })
                        };
                        if download_clicked {
                            if let Some(raw) = update_release_raw.clone() {
                                actions.push(AboutAction::Download(raw));
                            }
                        }
                        let health_label = if health_failed {
                            tr(lang, "重试检查", "Retry check")
                        } else {
                            tr(lang, "更新前检查", "Check update health")
                        };
                        let check_clicked = if update_release_raw.is_some() && !downloading {
                            ui.button(health_label)
                                .outline()
                                .icon(IconName::ShieldCheck)
                                .clicked()
                        } else {
                            ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                                ui.button(health_label)
                                    .outline()
                                    .icon(IconName::ShieldCheck)
                                    .disabled(true)
                                    .clicked()
                            })
                        };
                        if check_clicked {
                            actions.push(AboutAction::HealthCheck);
                        }
                        if allow_override {
                            let override_clicked = if can_download {
                                ui.button(tr(
                                    lang,
                                    "仍要下载（跳过检查）",
                                    "Download anyway (skip check)",
                                ))
                                .outline()
                                .icon(IconName::Warning)
                                .clicked()
                            } else {
                                ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                                    ui.button(tr(
                                        lang,
                                        "仍要下载（跳过检查）",
                                        "Download anyway (skip check)",
                                    ))
                                    .outline()
                                    .icon(IconName::Warning)
                                    .disabled(true)
                                    .clicked()
                                })
                            };
                            if override_clicked {
                                if let Some(raw) = update_release_raw.clone() {
                                    actions.push(AboutAction::DownloadOverride(raw));
                                }
                            }
                        }
                        if !release.page_url.is_empty()
                            && ui
                                .button(tr(lang, "打开发布页面", "Open release page"))
                                .outline()
                                .icon(IconName::ArrowUpRight)
                                .clicked()
                        {
                            actions.push(AboutAction::OpenUrl(release.page_url.clone()));
                        }
                        if !release.installer_name.is_empty() {
                            meta_pair(ui, tr(lang, "安装包", "Installer"), &release.installer_name);
                        }
                        if release.installer_size > 0 {
                            meta_pair(
                                ui,
                                tr(lang, "大小", "Size"),
                                &format_bytes(release.installer_size),
                            );
                        }
                    });
                if !release.installer_digest.is_empty() {
                    kv_mono(
                        ui,
                        tr(lang, "安装包 SHA-256", "Installer SHA-256"),
                        truncate_chars(&release.installer_digest, 64),
                    );
                }
                if !release.tag_name.is_empty() || !release.name.is_empty() {
                    kv(
                        ui,
                        tr(lang, "发布", "Release"),
                        if release.name.is_empty() {
                            release.tag_name.clone()
                        } else {
                            format!("{} ({})", release.name, release.tag_name)
                        },
                    );
                }
                if !release.notes.trim().is_empty() {
                    ui.separator();
                    ui.collapsible(tr(lang, "更新说明", "Release notes"))
                        .children(|ui| {
                            ui.column().w_fill().gap(6).children(|ui| {
                                crate::markdown::render_markdown(ui, &release.notes);
                            });
                        });
                }
            }
            if let Some(progress) = &progress {
                if !progress.state.is_empty() && progress.state != "idle" {
                    ui.separator();
                    ui.row()
                        .w_fill()
                        .gap(8)
                        .items_center()
                        .flex_wrap()
                        .children(|ui| {
                            status_text(
                                ui,
                                match progress.state.as_str() {
                                    "completed" | "done" => Tone::Success,
                                    "error" | "failed" => Tone::Danger,
                                    _ => Tone::Warning,
                                },
                                &progress.state,
                            );
                            if !progress.stage.is_empty() {
                                meta_pair(ui, tr(lang, "阶段", "Stage"), &progress.stage);
                            }
                            if progress.resumed || progress.from_partial {
                                status_text(ui, Tone::Accent, tr(lang, "已续传", "Resumed"));
                            }
                            if progress.retryable {
                                status_text(ui, Tone::Warning, tr(lang, "可重试", "Retryable"));
                            }
                            if progress.total > 0 {
                                ui.text(format!(
                                    "{:>} / {}",
                                    format_bytes(progress.downloaded),
                                    format_bytes(progress.total)
                                ))
                                .text_sm()
                                .muted()
                                .selectable();
                            }
                            if !progress.message.is_empty() {
                                ui.text(excerpt(&progress.message, SUMMARY_MAX_CHARS))
                                    .text_sm()
                                    .muted()
                                    .tooltip(progress.message.clone())
                                    .selectable();
                            }
                            if progress.state == "downloading" || progress.state == "verifying" {
                                status_text(
                                    ui,
                                    Tone::Neutral,
                                    tr(lang, "LinkPilot 安装包", "LinkPilot installer"),
                                );
                            }
                        });
                    if progress.total > 0 {
                        let fraction = (progress.downloaded.max(0) as f64 / progress.total as f64)
                            .clamp(0.0, 1.0);
                        ui.progress(fraction);
                    } else if progress.state != "completed" && progress.state != "failed" {
                        ui.progress(None);
                    }
                }
            }
            if let Some(path) = &downloaded_path {
                ui.separator();
                kv_mono(
                    ui,
                    tr(lang, "已下载安装包", "Downloaded installer"),
                    path.clone(),
                );
                if let Some(result) = &download_result {
                    ui.row()
                        .w_fill()
                        .gap(8)
                        .items_center()
                        .flex_wrap()
                        .children(|ui| {
                            if result.resumed || result.from_partial {
                                status_text(
                                    ui,
                                    Tone::Accent,
                                    tr(lang, "已从断点续传", "Resumed from partial download"),
                                );
                            }
                            if result.size > 0 {
                                meta_pair(
                                    ui,
                                    tr(lang, "安装包大小", "Installer size"),
                                    &format_bytes(result.size),
                                );
                            }
                        });
                    if !result.sha256.is_empty() {
                        kv_mono(
                            ui,
                            tr(lang, "校验值", "Digest"),
                            truncate_chars(&result.sha256, 64),
                        );
                    }
                }
                ui.row()
                    .w_fill()
                    .gap(8)
                    .items_center()
                    .flex_wrap()
                    .children(|ui| {
                        if ui
                            .button(tr(lang, "打开所在文件夹", "Open containing folder"))
                            .icon(IconName::FolderOpen)
                            .clicked()
                        {
                            actions.push(AboutAction::OpenContainingDirectory(path.clone()));
                        }
                        if ui.with_theme(danger_button_theme(&ui.theme()), |ui| {
                            ui.button(tr(
                                lang,
                                "运行 LinkPilot 安装程序",
                                "Run LinkPilot installer",
                            ))
                            .danger()
                            .icon(IconName::Play)
                            .clicked()
                        }) {
                            ui.open_dialog("confirm-updater-install");
                        }
                    });
            }
            if let Some(error) = partials_err.clone() {
                alert_error(ui, lang, "续传状态读取失败", "Resume status failed", &error);
            }
            if let Some(snapshot) = &partials {
                if !snapshot.entries.is_empty() {
                    ui.separator();
                    ui.row()
                        .w_fill()
                        .items_center()
                        .gap(8)
                        .flex_wrap()
                        .children(|ui| {
                            status_text(
                                ui,
                                Tone::Accent,
                                tr(lang, "可续传下载", "Resumable downloads"),
                            );
                            if snapshot.max_entries > 0 {
                                meta_pair(
                                    ui,
                                    tr(lang, "缓存上限", "Cache limit"),
                                    &snapshot.max_entries.to_string(),
                                );
                            }
                        });
                    for partial in &snapshot.entries {
                        ui.row()
                            .w_fill()
                            .items_center()
                            .gap(8)
                            .flex_wrap()
                            .children(|ui| {
                                let tag = if partial.tag_name.is_empty() {
                                    tr(lang, "未知版本", "Unknown")
                                } else {
                                    partial.tag_name.as_str()
                                };
                                status_text(ui, Tone::Neutral, tag);
                                if !partial.installer_name.is_empty() {
                                    meta_pair(
                                        ui,
                                        tr(lang, "安装包", "Installer"),
                                        &partial.installer_name,
                                    );
                                }
                                if partial.total > 0 {
                                    meta_pair(
                                        ui,
                                        tr(lang, "进度", "Progress"),
                                        &format!(
                                            "{} / {}",
                                            format_bytes(partial.bytes),
                                            format_bytes(partial.total)
                                        ),
                                    );
                                }
                                if !partial.updated_at.is_empty() {
                                    meta_pair(
                                        ui,
                                        tr(lang, "更新时间", "Updated"),
                                        &partial.updated_at,
                                    );
                                }
                            });
                    }
                }
            }
            if ui.with_theme(dialog_theme(&ui.theme()), |ui| {
                ui.alert_dialog(
                    "confirm-updater-install",
                    tr(
                        lang,
                        "运行 LinkPilot 安装程序并退出 LinkPilot？",
                        "Run LinkPilot installer and quit LinkPilot?",
                    ),
                )
                .description(if let Some(path) = &downloaded_path {
                    format!(
                        "{}: {}。{}",
                        tr(lang, "LinkPilot 安装包", "LinkPilot installer"),
                        path,
                        tr(
                            lang,
                            "LinkPilot 会先退出，验证过的 LinkPilot 安装程序随后静默覆盖升级，复用当前安装目录与配置，并在完成后自动重新启动 LinkPilot；不会安装 Wails 版本。",
                            "LinkPilot quits first, then the verified LinkPilot installer upgrades silently in place, reuses the current install directory and configuration, and relaunches LinkPilot afterwards; no Wails installer is used."
                        )
                    )
                } else {
                    tr(lang, "尚未下载 LinkPilot 安装包。", "No LinkPilot installer has been downloaded yet.").to_string()
                })
                .confirm(tr(lang, "运行", "Run"))
                .cancel(tr(lang, "取消", "Cancel"))
                .danger()
                .confirmed()
            }) {
                if let Some(path) = downloaded_path.clone() {
                    actions.push(AboutAction::LaunchInstaller(path));
                }
            }
        });

        group_surface(ui, |ui| {
            let history_empty = history
                .as_ref()
                .map(|snapshot| snapshot.entries.is_empty())
                .unwrap_or(true);
            ui.row()
                .w_fill()
                .items_center()
                .gap(8)
                .flex_wrap()
                .children(|ui| {
                    ui.heading(tr(lang, "更新历史", "Update history"));
                    if let Some(snapshot) = &history {
                        if snapshot.max_entries > 0 {
                            meta_pair(
                                ui,
                                tr(lang, "记录", "Entries"),
                                &format!("{} / {}", snapshot.entries.len(), snapshot.max_entries),
                            );
                        }
                    }
                    ui.spacer();
                    let clear_clicked = if history_empty {
                        ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                            ui.button(tr(lang, "清除历史", "Clear history"))
                                .outline()
                                .icon(IconName::Eraser)
                                .disabled(true)
                                .clicked()
                        })
                    } else {
                        ui.button(tr(lang, "清除历史", "Clear history"))
                            .outline()
                            .icon(IconName::Eraser)
                            .clicked()
                    };
                    if clear_clicked {
                        actions.push(AboutAction::RequestClearHistory);
                    }
                });
            if let Some(error) = history_err.clone() {
                alert_error(
                    ui,
                    lang,
                    "更新历史读取失败",
                    "Update history failed",
                    &error,
                );
            }
            match &history {
                Some(snapshot) if !snapshot.entries.is_empty() => {
                    for entry in &snapshot.entries {
                        ui.separator();
                        ui.column().w_fill().gap(4).children(|ui| {
                            ui.row()
                                .w_fill()
                                .items_center()
                                .gap(8)
                                .flex_wrap()
                                .children(|ui| {
                                    status_text(
                                        ui,
                                        update_outcome_tone(&entry.outcome),
                                        &update_outcome_label(lang, &entry.outcome),
                                    );
                                    if !entry.operation.is_empty() {
                                        ui.text(entry.operation.clone())
                                            .text_sm()
                                            .mono()
                                            .muted()
                                            .selectable();
                                    }
                                    if !entry.from_version.is_empty()
                                        || !entry.to_version.is_empty()
                                    {
                                        ui.text(format!(
                                            "{} → {}",
                                            entry.from_version, entry.to_version
                                        ))
                                        .text_sm()
                                        .mono()
                                        .muted()
                                        .selectable();
                                    }
                                    if !entry.started_at.is_empty() {
                                        meta_pair(ui, tr(lang, "时间", "Time"), &entry.started_at);
                                    }
                                    if entry.duration_ms > 0 {
                                        meta_pair(
                                            ui,
                                            tr(lang, "耗时", "Duration"),
                                            &format_duration_ms(entry.duration_ms),
                                        );
                                    }
                                    if entry.attempt > 1 {
                                        meta_pair(
                                            ui,
                                            tr(lang, "尝试", "Attempt"),
                                            &entry.attempt.to_string(),
                                        );
                                    }
                                    if entry.resumed {
                                        status_text(
                                            ui,
                                            Tone::Accent,
                                            tr(lang, "已续传", "Resumed"),
                                        );
                                    }
                                    if entry.retryable && entry.outcome != "succeeded" {
                                        status_text(
                                            ui,
                                            Tone::Warning,
                                            tr(lang, "可重试", "Retryable"),
                                        );
                                    }
                                });
                            if !entry.error_summary.is_empty() {
                                notice_auto(ui, lang, Tone::Danger, None, &entry.error_summary);
                            }
                            if !entry.stage.is_empty()
                                || !entry.recovery_action.is_empty()
                                || !entry.backup_id.is_empty()
                            {
                                ui.row()
                                    .w_fill()
                                    .items_center()
                                    .gap(8)
                                    .flex_wrap()
                                    .children(|ui| {
                                        if !entry.stage.is_empty() {
                                            meta_pair(ui, tr(lang, "阶段", "Stage"), &entry.stage);
                                        }
                                        if !entry.recovery_action.is_empty() {
                                            meta_pair(
                                                ui,
                                                tr(lang, "恢复操作", "Recovery"),
                                                &entry.recovery_action,
                                            );
                                        }
                                        if !entry.backup_id.is_empty() {
                                            meta_pair(
                                                ui,
                                                tr(lang, "配置备份", "Backup"),
                                                &entry.backup_id,
                                            );
                                        }
                                    });
                            }
                        });
                    }
                }
                Some(_) => {
                    ui.text(tr(lang, "暂无更新历史", "No update history yet"))
                        .text_sm()
                        .muted()
                        .selectable();
                }
                None => {
                    if history_err.is_none() {
                        loading_row(ui, lang, self.animations_enabled());
                    }
                }
            }
        });

        group_surface(ui, |ui| {
            ui.row()
                .w_fill()
                .items_center()
                .gap(8)
                .flex_wrap()
                .children(|ui| {
                    ui.heading(tr(lang, "更新前配置备份", "Pre-update config backups"));
                    if let Some(snapshot) = &backups {
                        if snapshot.max_entries > 0 {
                            meta_pair(
                                ui,
                                tr(lang, "备份上限", "Backup limit"),
                                &snapshot.max_entries.to_string(),
                            );
                        }
                    }
                });
            if let Some(error) = backups_err.clone() {
                alert_error(
                    ui,
                    lang,
                    "配置备份读取失败",
                    "Config backups failed",
                    &error,
                );
            }
            match &backups {
                Some(snapshot) if !snapshot.entries.is_empty() => {
                    for backup in &snapshot.entries {
                        ui.separator();
                        ui.column().w_fill().gap(4).children(|ui| {
                            ui.row()
                                .w_fill()
                                .items_center()
                                .gap(8)
                                .flex_wrap()
                                .children(|ui| {
                                    let id = if backup.id.is_empty() {
                                        tr(lang, "配置备份", "Backup")
                                    } else {
                                        backup.id.as_str()
                                    };
                                    status_text(ui, Tone::Accent, id);
                                    if !backup.created_at.is_empty() {
                                        meta_pair(ui, tr(lang, "时间", "Time"), &backup.created_at);
                                    }
                                    if !backup.from_version.is_empty()
                                        || !backup.to_version.is_empty()
                                    {
                                        meta_pair(
                                            ui,
                                            tr(lang, "版本", "Versions"),
                                            &format!(
                                                "{} → {}",
                                                backup.from_version, backup.to_version
                                            ),
                                        );
                                    }
                                    if backup.file_count > 0 {
                                        meta_pair(
                                            ui,
                                            tr(lang, "文件数", "Files"),
                                            &backup.file_count.to_string(),
                                        );
                                    }
                                    if backup.total_size > 0 {
                                        meta_pair(
                                            ui,
                                            tr(lang, "大小", "Size"),
                                            &format_bytes(backup.total_size),
                                        );
                                    }
                                });
                            if !backup.files.is_empty() {
                                meta_pair(
                                    ui,
                                    tr(lang, "包含文件", "Files"),
                                    &backup.files.join(", "),
                                );
                            }
                            if !backup.id.is_empty() {
                                ui.row()
                                    .w_fill()
                                    .gap(8)
                                    .items_center()
                                    .flex_wrap()
                                    .children(|ui| {
                                        if ui
                                            .button(tr(lang, "恢复备份", "Restore backup"))
                                            .outline()
                                            .icon(IconName::RotateCcw)
                                            .clicked()
                                        {
                                            actions.push(AboutAction::RequestRestoreBackup(
                                                backup.id.clone(),
                                            ));
                                        }
                                        if ui.with_theme(danger_button_theme(&ui.theme()), |ui| {
                                            ui.button(tr(lang, "删除备份", "Delete backup"))
                                                .outline()
                                                .danger()
                                                .icon(IconName::Trash)
                                                .clicked()
                                        }) {
                                            actions.push(AboutAction::RequestDeleteBackup(
                                                backup.id.clone(),
                                            ));
                                        }
                                    });
                            }
                        });
                    }
                }
                Some(_) => {
                    ui.text(tr(lang, "暂无更新前备份", "No pre-update backups yet"))
                        .text_sm()
                        .muted()
                        .selectable();
                }
                None => {
                    if backups_err.is_none() {
                        loading_row(ui, lang, self.animations_enabled());
                    }
                }
            }
        });

        let release_raw = self.update_release_raw.clone();
        for action in actions {
            match action {
                AboutAction::OpenUrl(url) => match validate_url(&url) {
                    Ok(()) => self.start_op(OpTag::HostOpenUrl { url }),
                    Err(error) => self.toast_error(error),
                },
                AboutAction::OpenContainingDirectory(path) => {
                    let dir = Path::new(&path)
                        .parent()
                        .map(|path| path.to_string_lossy().to_string())
                        .unwrap_or_default();
                    match validate_directory_path(&dir) {
                        Ok(()) => self.start_op(OpTag::HostOpenDirectory { path: dir }),
                        Err(error) => self.toast_error(error),
                    }
                }
                AboutAction::Check => self.start_op(OpTag::UpdaterCheck),
                AboutAction::Download(release) => {
                    self.start_op(OpTag::UpdaterDownload {
                        release,
                        skip_health_check: false,
                    });
                }
                AboutAction::DownloadOverride(release) => {
                    self.start_op(OpTag::UpdaterDownload {
                        release,
                        skip_health_check: true,
                    });
                }
                AboutAction::HealthCheck => {
                    self.start_op(OpTag::UpdaterHealthCheck {
                        release: release_raw.clone(),
                    });
                }
                AboutAction::LaunchInstaller(path) => match validate_path(&path) {
                    Ok(()) => {
                        self.start_op(OpTag::UpdaterLaunchInstaller { path });
                    }
                    Err(error) => self.toast_error(error),
                },
                AboutAction::RefreshUpdateStatus => {
                    self.update_history_err = None;
                    self.update_backups_err = None;
                    self.update_partials_err = None;
                    self.update_recovery_err = None;
                    self.start_load(crate::LoadKind::Updater);
                    self.start_load(crate::LoadKind::UpdateHistory);
                    self.start_load(crate::LoadKind::UpdateBackups);
                    self.start_load(crate::LoadKind::UpdatePartials);
                    self.start_load(crate::LoadKind::UpdateRecovery);
                }
                AboutAction::RequestClearHistory => {
                    ui.open_dialog("confirm-updater-clear-history");
                }
                AboutAction::RequestRestoreBackup(id) => {
                    self.update_backup_pending = Some(UpdateBackupPending::Restore(id));
                    ui.open_dialog("confirm-updater-restore-backup");
                }
                AboutAction::RequestDeleteBackup(id) => {
                    self.update_backup_pending = Some(UpdateBackupPending::Delete(id));
                    ui.open_dialog("confirm-updater-delete-backup");
                }
            }
        }

        if ui.with_theme(dialog_theme(&ui.theme()), |ui| {
            ui.alert_dialog(
                "confirm-updater-clear-history",
                tr(lang, "清除更新历史？", "Clear update history?"),
            )
            .description(tr(
                lang,
                "所有已记录的更新尝试与错误摘要都会被移除，此操作不可撤销。",
                "All recorded update attempts and error summaries will be removed. This cannot be undone.",
            ))
            .confirm(tr(lang, "清除", "Clear"))
            .cancel(tr(lang, "取消", "Cancel"))
            .danger()
            .confirmed()
        }) {
            self.start_op(OpTag::UpdaterClearHistory);
        }

        let pending_backup = self.update_backup_pending.clone();
        let restore_id = match &pending_backup {
            Some(UpdateBackupPending::Restore(id)) => id.clone(),
            _ => String::new(),
        };
        let delete_id = match &pending_backup {
            Some(UpdateBackupPending::Delete(id)) => id.clone(),
            _ => String::new(),
        };
        let restore_confirmed = ui.with_theme(dialog_theme(&ui.theme()), |ui| {
            ui.alert_dialog(
                "confirm-updater-restore-backup",
                tr(lang, "从备份恢复配置？", "Restore configuration from backup?"),
            )
            .description(if restore_id.is_empty() {
                tr(
                    lang,
                    "恢复会覆盖当前的同名配置文件。",
                    "Restoring overwrites current matching configuration files.",
                )
                .to_string()
            } else {
                format!(
                    "{}: {}。{}",
                    tr(lang, "备份", "Backup"),
                    restore_id,
                    tr(
                        lang,
                        "当前同名配置文件会被该备份覆盖，设置会在恢复后重新读取。",
                        "Matching configuration files will be overwritten from this backup and settings will reload after restoring.",
                    )
                )
            })
            .confirm(tr(lang, "恢复", "Restore"))
            .cancel(tr(lang, "取消", "Cancel"))
            .danger()
            .confirmed()
        });
        if restore_confirmed {
            if let Some(UpdateBackupPending::Restore(id)) = pending_backup.clone() {
                self.update_backup_pending = None;
                self.start_op(OpTag::UpdaterRestoreBackup { id });
            }
        } else if ui.dialog_dismissed("confirm-updater-restore-backup") {
            self.update_backup_pending = None;
        }

        let delete_confirmed = ui.with_theme(dialog_theme(&ui.theme()), |ui| {
            ui.alert_dialog(
                "confirm-updater-delete-backup",
                tr(lang, "删除配置备份？", "Delete configuration backup?"),
            )
            .description(if delete_id.is_empty() {
                tr(
                    lang,
                    "删除后无法再从该备份恢复配置。",
                    "The configuration cannot be restored from this backup afterwards.",
                )
                .to_string()
            } else {
                format!(
                    "{}: {}。{}",
                    tr(lang, "备份", "Backup"),
                    delete_id,
                    tr(
                        lang,
                        "删除后无法再从该备份恢复配置。",
                        "The configuration cannot be restored from this backup afterwards.",
                    )
                )
            })
            .confirm(tr(lang, "删除", "Delete"))
            .cancel(tr(lang, "取消", "Cancel"))
            .danger()
            .confirmed()
        });
        if delete_confirmed {
            if let Some(UpdateBackupPending::Delete(id)) = pending_backup {
                self.update_backup_pending = None;
                self.start_op(OpTag::UpdaterDeleteBackup { id });
            }
        } else if ui.dialog_dismissed("confirm-updater-delete-backup") {
            self.update_backup_pending = None;
        }
    }
}
