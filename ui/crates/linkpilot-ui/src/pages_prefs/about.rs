//! About and updates page state/actions and renderer.

use std::path::Path;

use cpui::{IconName, Tone, Ui};
use linkpilot_ipc::{validate_directory_path, validate_path, validate_url};
use serde_json::Value;

use crate::design::*;
use crate::util::*;
use crate::{OpTag, UiApp};

// ---------------------------------------------------------------------------
// About & updates page
// ---------------------------------------------------------------------------

enum AboutAction {
    OpenUrl(String),
    OpenContainingDirectory(String),
    Check,
    Download(Value),
    LaunchInstaller(String),
}

impl UiApp {
    pub(crate) fn page_about(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let page = self.page;
        let mut actions: Vec<AboutAction> = Vec::new();
        let downloading = self
            .update_progress
            .as_ref()
            .map(|progress| progress.state == "downloading")
            .unwrap_or(false);
        page_header_with(ui, lang, page, |ui| {
            let check_clicked = if downloading {
                ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                    ui.button(tr(lang, "检查更新", "Check for updates"))
                        .primary()
                        .icon(IconName::Refresh)
                        .disabled(true)
                        .clicked()
                })
            } else {
                ui.button(tr(lang, "检查更新", "Check for updates"))
                    .primary()
                    .icon(IconName::Refresh)
                    .clicked()
            };
            if check_clicked {
                actions.push(AboutAction::Check);
            }
        });
        let about = self.about.clone();
        let about_err = self.about_err.clone();
        let update_result = self.update_result.clone();
        let update_release_raw = self.update_release_raw.clone();
        let update_err = self.update_err.clone();
        let progress = self.update_progress.clone();
        let downloaded_path = self.update_downloaded_path.clone();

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
                        let qr_links: Vec<(&str, String)> = [(
                            tr(lang, "最新发布", "Latest release"),
                            about.releases.clone(),
                        )]
                        .into_iter()
                        .filter(|(_, url)| !url.is_empty() && validate_url(url).is_ok())
                        .collect();
                        if !qr_links.is_empty() {
                            ui.separator();
                            let text_width = about_qr_text_width(ui.available_width());
                            for (index, (label, url)) in qr_links.iter().enumerate() {
                                if index > 0 {
                                    ui.separator();
                                }
                                ui.row()
                                    .w_fill()
                                    .gap(ABOUT_QR_GAP)
                                    .items_center()
                                    .py(8)
                                    .children(|ui| {
                                        ui.column()
                                            .w_fill()
                                            .min_w(0.0)
                                            .max_w(text_width)
                                            .gap(4)
                                            .children(|ui| {
                                                field_label(ui, label);
                                                ui.text(url.clone())
                                                    .text_sm()
                                                    .mono()
                                                    .selectable()
                                                    .w_fill()
                                                    .truncate()
                                                    .tooltip(url.clone());
                                            });
                                        ui.column().w(ABOUT_QR_SIZE).items_center().children(
                                            |ui| match crate::markdown::draw_qr(
                                                ui,
                                                url,
                                                ABOUT_QR_SIZE,
                                            ) {
                                                Ok(_summary) => {}
                                                Err(error) => {
                                                    ui.text(excerpt(&error, 64))
                                                        .text_sm()
                                                        .muted()
                                                        .tooltip(error);
                                                }
                                            },
                                        );
                                    });
                            }
                        }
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
                        .muted();
                    }
                });
            if let Some(error) = update_err.clone() {
                alert_error(ui, lang, "更新检查失败", "Update check failed", &error);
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
            if let Some(result) = &update_result {
                let release = &result.release;
                let can_download = result.available
                    && update_release_raw.is_some()
                    && !downloading
                    && !release.tag_name.trim().is_empty();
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
                            if progress.total > 0 {
                                ui.text(format!(
                                    "{:>} / {}",
                                    format_bytes(progress.downloaded),
                                    format_bytes(progress.total)
                                ))
                                .text_sm()
                                .muted();
                            }
                            if !progress.message.is_empty() {
                                ui.text(excerpt(&progress.message, SUMMARY_MAX_CHARS))
                                    .text_sm()
                                    .muted()
                                    .tooltip(progress.message.clone());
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
            if ui
                .alert_dialog(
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
                            "LinkPilot 会先退出，验证过的 LinkPilot 安装程序随后启动；不会安装 Wails 版本。",
                            "LinkPilot quits first and the verified LinkPilot installer starts afterwards; no Wails installer is used."
                        )
                    )
                } else {
                    tr(lang, "尚未下载 LinkPilot 安装包。", "No LinkPilot installer has been downloaded yet.").to_string()
                })
                .confirm(tr(lang, "运行", "Run"))
                .cancel(tr(lang, "取消", "Cancel"))
                .danger()
                .confirmed()
            {
                if let Some(path) = downloaded_path.clone() {
                    actions.push(AboutAction::LaunchInstaller(path));
                }
            }
        });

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
                    self.start_op(OpTag::UpdaterDownload { release });
                }
                AboutAction::LaunchInstaller(path) => match validate_path(&path) {
                    Ok(()) => {
                        self.start_op(OpTag::UpdaterLaunchInstaller { path });
                    }
                    Err(error) => self.toast_error(error),
                },
            }
        }
    }
}
