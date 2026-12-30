//! Settings page state/actions and renderer.

use std::path::Path;

use cpui::{IconName, Tone, Ui};
use linkpilot_ipc::{validate_directory_path, SettingsSnapshot};

use crate::design::*;
use crate::pages::{alert_error, field_label, loading_row};
use crate::util::*;
use crate::{normalize_list, SETTINGS_FIELDS};
use crate::{LoadKind, OpTag, SettingsTab, UiApp};

use super::about::AboutAction;
use super::appearance::{actions_changed_marker, AppearanceAction};
use super::validation::{
    select_options, ALLOWED_TUN_STACKS, LANGUAGE_OPTIONS, TUN_STACK_OPTIONS, UPDATE_CHANNEL_OPTIONS,
};

// ---------------------------------------------------------------------------
// Settings page
// ---------------------------------------------------------------------------

const SETTINGS_TABS: [SettingsTab; 4] = [
    SettingsTab::General,
    SettingsTab::Appearance,
    SettingsTab::About,
    SettingsTab::Mcp,
];

pub(super) fn settings_tab_label(lang: Lang, tab: SettingsTab) -> &'static str {
    match tab {
        SettingsTab::General => tr(lang, "常规", "General"),
        SettingsTab::Appearance => tr(lang, "外观", "Appearance"),
        SettingsTab::About => tr(lang, "关于与更新", "About & Updates"),
        SettingsTab::Mcp => tr(lang, "MCP 服务", "MCP server"),
    }
}

enum SettingsAction {
    Save,
    Reload,
    Discard,
    OpenDirectory(String),
    SetAutostart(bool),
    SetAutoStartEngine(bool),
}

impl UiApp {
    pub(crate) fn settings_texts_dirty(&self, snapshot: &SettingsSnapshot) -> bool {
        let Some(draft) = &self.settings_draft else {
            return false;
        };
        !crate::settings_dirty_fields(&snapshot.settings, draft).is_empty()
            || self.socks_port_text.trim() != snapshot.settings.socks_port.to_string()
            || self.http_port_text.trim() != snapshot.settings.http_port.to_string()
            || self.update_channel_text.trim()
                != snapshot.settings.update_channel.clone().unwrap_or_default()
            || self.dns_servers_text != normalize_list(&snapshot.settings.dns_servers).join(", ")
            || self.doh_servers_text != normalize_list(&snapshot.settings.doh_servers).join(", ")
            || self.dot_servers_text != normalize_list(&snapshot.settings.dot_servers).join(", ")
            || self.dns_adapter_id_text.trim()
                != snapshot.settings.dns_adapter_id.clone().unwrap_or_default()
            || self.local_doh_port_text.trim() != snapshot.settings.local_doh_port.to_string()
    }

    pub(crate) fn page_settings(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let page = self.page;
        let active_tab = self.settings_ui.active_tab;
        let header_dirty = self
            .settings
            .as_ref()
            .map(|snapshot| self.settings_texts_dirty(snapshot))
            .unwrap_or(false);
        let appearance_loading = self.appearance.is_none()
            && self
                .appearance_base
                .as_object()
                .map(|map| map.is_empty())
                .unwrap_or(true);
        let appearance_dirty = self.appearance_dirty || self.appearance_editor_dirty;
        let downloading = self
            .update_progress
            .as_ref()
            .map(|progress| progress.state == "downloading")
            .unwrap_or(false);
        let appearance_doc = self.appearance.clone();
        let mut general_actions: Vec<SettingsAction> = Vec::new();
        let mut appearance_actions: Vec<AppearanceAction> = Vec::new();
        let mut about_actions: Vec<AboutAction> = Vec::new();
        page_header_with(ui, lang, page, |ui| {
            button_group(ui, |ui| match active_tab {
                SettingsTab::General => {
                    if ui
                        .button(tr(lang, "重新加载", "Reload"))
                        .ghost()
                        .icon(IconName::Refresh)
                        .clicked()
                    {
                        general_actions.push(SettingsAction::Reload);
                    }
                    let discard_clicked = if header_dirty {
                        ui.button(tr(lang, "放弃更改", "Discard changes"))
                            .ghost()
                            .icon(IconName::RotateCcw)
                            .clicked()
                    } else {
                        ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                            ui.button(tr(lang, "放弃更改", "Discard changes"))
                                .ghost()
                                .icon(IconName::RotateCcw)
                                .disabled(true)
                                .clicked()
                        })
                    };
                    if discard_clicked {
                        ui.open_dialog("confirm-settings-discard");
                    }
                    if ui
                        .button(tr(lang, "保存设置", "Save settings"))
                        .primary()
                        .icon(IconName::Save)
                        .clicked()
                    {
                        general_actions.push(SettingsAction::Save);
                    }
                }
                SettingsTab::Appearance => {
                    if appearance_loading {
                        if ui
                            .button(tr(lang, "重新读取", "Retry"))
                            .ghost()
                            .icon(IconName::Refresh)
                            .clicked()
                        {
                            appearance_actions.push(AppearanceAction::Reload);
                        }
                    } else {
                        if ui
                            .button(tr(lang, "重新读取", "Reload"))
                            .ghost()
                            .icon(IconName::Refresh)
                            .clicked()
                        {
                            if appearance_dirty {
                                ui.open_dialog("confirm-appearance-reload");
                            } else {
                                appearance_actions.push(AppearanceAction::Reload);
                            }
                        }
                        if ui
                            .button(tr(lang, "保存外观", "Save appearance"))
                            .primary()
                            .icon(IconName::Save)
                            .clicked()
                        {
                            appearance_actions.push(AppearanceAction::Save);
                        }
                    }
                }
                SettingsTab::About => {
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
                        about_actions.push(AboutAction::Check);
                    }
                }
                SettingsTab::Mcp => {
                    if ui
                        .button(tr(lang, "重新读取", "Reload"))
                        .ghost()
                        .icon(IconName::Refresh)
                        .clicked()
                    {
                        self.mcp_err = None;
                        self.mcp_pending_err = None;
                        self.start_op(OpTag::McpStatus);
                        self.start_op(OpTag::McpPending);
                    }
                }
            });
        });
        let mut active_tab = self.settings_ui.active_tab;
        let settings_tabs: Vec<(SettingsTab, String)> = SETTINGS_TABS
            .iter()
            .map(|tab| (*tab, settings_tab_label(lang, *tab).to_string()))
            .collect();
        ui.row()
            .w_fill()
            .items_center()
            .justify_between()
            .gap(12)
            .flex_wrap()
            .children(|ui| {
                if ui.tabs(&mut active_tab, &settings_tabs).line().changed() {
                    self.settings_ui.active_tab = active_tab;
                    self.load_settings_tab(active_tab);
                }
                if active_tab == SettingsTab::Appearance && !appearance_loading {
                    ui.row().items_center().gap(10).flex_wrap().children(|ui| {
                        status_text(
                            ui,
                            if appearance_dirty {
                                Tone::Warning
                            } else {
                                Tone::Success
                            },
                            if appearance_dirty {
                                tr(lang, "有未保存的更改", "Unsaved changes")
                            } else {
                                tr(lang, "已同步", "Synced")
                            },
                        );
                        if let Some(doc) = &appearance_doc {
                            ui.text(format!("v{}", doc.version))
                                .text_sm()
                                .mono()
                                .muted()
                                .selectable();
                            if let Some(file) = &doc.background_file {
                                if !file.is_empty() {
                                    ui.text(format!(
                                        "{}: {}",
                                        tr(lang, "背景文件", "Background file"),
                                        truncate_chars(file, 32)
                                    ))
                                    .text_sm()
                                    .mono()
                                    .muted()
                                    .tooltip(file.clone())
                                    .selectable();
                                }
                            }
                        }
                    });
                }
            });
        match self.settings_ui.active_tab {
            SettingsTab::General => self.settings_general_tab(ui, general_actions),
            SettingsTab::Appearance => self.page_appearance(ui, appearance_actions),
            SettingsTab::About => self.page_about(ui, about_actions),
            SettingsTab::Mcp => self.page_mcp(ui),
        }
    }

    fn settings_general_tab(&mut self, ui: &mut Ui<'_>, header_actions: Vec<SettingsAction>) {
        let lang = self.lang;
        let Some(snapshot) = self.settings.clone() else {
            if let Some(error) = self.settings_err.clone() {
                alert_error(ui, lang, "设置读取失败", "Settings failed to load", &error);
            } else {
                loading_row(ui, lang, self.animations_enabled());
            }
            if ui
                .button(tr(lang, "重新读取", "Retry"))
                .icon(IconName::Refresh)
                .clicked()
            {
                self.start_load(LoadKind::Settings);
            }
            return;
        };
        if let Some(error) = self.settings_err.clone() {
            alert_error(ui, lang, "设置读取失败", "Settings failed to load", &error);
        }

        let mut draft = self
            .settings_draft
            .clone()
            .unwrap_or_else(|| snapshot.settings.clone());
        let mut socks_text = self.socks_port_text.clone();
        let mut http_text = self.http_port_text.clone();
        let mut update_channel_text = self.update_channel_text.clone();
        let mut actions: Vec<SettingsAction> = header_actions;
        let dirty = self.settings_texts_dirty(&snapshot);

        let config_dir = Path::new(&snapshot.config_path)
            .parent()
            .map(|path| path.to_string_lossy().to_string())
            .unwrap_or_default();

        // Config file location.
        group_surface_with(
            ui,
            |style| style.gap(4),
            |ui| {
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    ui.column().w_fill().min_w(0.0).gap(4).children(|ui| {
                        ui.row()
                            .w_fill()
                            .items_center()
                            .gap(8)
                            .flex_wrap()
                            .children(|ui| {
                                ui.heading(tr(lang, "配置文件", "Configuration file"));
                                status_text(
                                    ui,
                                    if dirty { Tone::Warning } else { Tone::Success },
                                    if dirty {
                                        tr(lang, "有未保存的更改", "Unsaved changes")
                                    } else {
                                        tr(lang, "已同步", "Synced")
                                    },
                                );
                            });
                        if !snapshot.config_path.is_empty() {
                            ui.text(snapshot.config_path.clone())
                                .mono()
                                .text_sm()
                                .selectable()
                                .w_fill()
                                .truncate();
                        }
                    });
                    if !snapshot.config_path.is_empty() {
                        let open_clicked = if config_dir.is_empty() {
                            ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                                ui.button(tr(lang, "打开目录", "Open folder"))
                                    .icon(IconName::FolderOpen)
                                    .disabled(true)
                                    .clicked()
                            })
                        } else {
                            ui.button(tr(lang, "打开目录", "Open folder"))
                                .icon(IconName::FolderOpen)
                                .clicked()
                        };
                        if open_clicked {
                            actions.push(SettingsAction::OpenDirectory(config_dir.clone()));
                        }
                    }
                });
                if let Some(error) = snapshot.startup_error.clone() {
                    notice_with_detail(
                        ui,
                        lang,
                        Tone::Danger,
                        Some(tr(lang, "配置加载错误", "Configuration load error")),
                        tr(lang, "展开详情查看原因。", "Open Details for the cause."),
                        &error,
                    );
                    if let Some(path) = snapshot.startup_error_path.clone() {
                        kv_mono(ui, tr(lang, "问题文件", "Problem file"), path);
                    }
                }
            },
        );

        // General preferences.
        let mut language = draft.language.clone();
        let mut update_channel = if update_channel_text.trim() == "preview" {
            "preview".to_string()
        } else {
            "stable".to_string()
        };
        let mut close_to_tray = draft.close_to_tray;
        let mut hide_virtual_adapters = draft.hide_virtual_adapters;
        let mut default_outbound = draft.default_outbound.clone();
        let mut channel_changed = false;
        let language_options = select_options(&LANGUAGE_OPTIONS, lang);
        let channel_options = select_options(&UPDATE_CHANNEL_OPTIONS, lang);
        section_header(ui, tr(lang, "通用", "General"));
        group_surface(ui, |ui| {
            ui.with_theme(form_control_theme(&ui.theme()), |ui| {
            ui.grid_cols(3).w_fill().gap(10).children(|ui| {
                ui.column().gap(6).children(|ui| {
                    field_label(ui, tr(lang, "界面语言", "Interface language"));
                    if ui
                        .select(&mut language, &language_options)
                        .w_fill()
                        .changed()
                    {
                        actions_changed_marker();
                    }
                });
                ui.column().gap(6).children(|ui| {
                    field_label(ui, tr(lang, "更新渠道", "Update channel"));
                    if ui
                        .select(&mut update_channel, &channel_options)
                        .w_fill()
                        .changed()
                    {
                        channel_changed = true;
                    }
                });
                ui.column().gap(6).children(|ui| {
                    field_label(ui, tr(lang, "默认出口", "Default outbound"));
                    ui.text_input(&mut default_outbound)
                        .placeholder("aggregation")
                        .mono()
                        .clearable()
                        .tooltip(tr(
                            lang,
                            "默认出口支持 aggregation、direct、reject 或 nic_* 网卡出口。",
                            "Default outbound accepts aggregation, direct, reject or a nic_* adapter id.",
                        ))
                        .w_fill();
                });
            });
            });
            ui.separator();
            let switch_columns = settings_switch_columns(ui.available_width());
            ui.grid_cols(switch_columns)
                .w_fill()
                .gap(10)
                .children(|ui| {
                    let _ = ui
                        .switch(
                            &mut close_to_tray,
                            tr(lang, "关闭窗口时最小化到托盘", "Close to tray"),
                        )
                        .changed();
                    let _ = ui
                        .switch(
                            &mut hide_virtual_adapters,
                            tr(lang, "隐藏虚拟网卡", "Hide virtual adapters"),
                        )
                        .changed();
                });
        });
        draft.language = language;
        if channel_changed {
            draft.update_channel = if update_channel.is_empty() {
                None
            } else {
                Some(update_channel.clone())
            };
            update_channel_text = update_channel;
        }
        draft.close_to_tray = close_to_tray;
        draft.hide_virtual_adapters = hide_virtual_adapters;
        draft.default_outbound = default_outbound;

        // Startup / autostart. These are dedicated backend operations rather
        // than `settings.update` fields.
        let autostart_status = self.autostart.clone();
        let autostart_err = self.autostart_err.clone();
        let autostart_configured = autostart_status
            .as_ref()
            .map(|status| status.configured)
            .unwrap_or(snapshot.settings.autostart);
        let autostart_enabled = autostart_status
            .as_ref()
            .map(|status| status.enabled)
            .unwrap_or(snapshot.settings.autostart);
        let auto_start_engine = autostart_status
            .as_ref()
            .map(|status| status.auto_start_engine)
            .unwrap_or(snapshot.settings.auto_start_engine);
        let auto_connect_allowed = autostart_configured && auto_start_engine;
        let mut auto_connect_wifi = draft.auto_connect_wifi;
        let mut autostart_toggle = autostart_configured;
        let mut engine_toggle = auto_start_engine;
        section_header(ui, tr(lang, "启动", "Startup"));
        group_surface(ui, |ui| {
            if let Some(error) = autostart_err.clone() {
                alert_error(ui, lang, "启动项读取失败", "Startup status failed", &error);
            }
            ui.row()
                .w_fill()
                .gap(8)
                .items_center()
                .flex_wrap()
                .children(|ui| {
                    status_text(
                        ui,
                        if autostart_enabled {
                            Tone::Success
                        } else {
                            Tone::Neutral
                        },
                        &format!(
                            "{}: {}",
                            tr(lang, "系统自启", "System autostart"),
                            if autostart_enabled {
                                tr(lang, "已启用", "enabled")
                            } else {
                                tr(lang, "已停用", "disabled")
                            }
                        ),
                    );
                    status_text(
                        ui,
                        if autostart_configured {
                            Tone::Success
                        } else {
                            Tone::Neutral
                        },
                        &format!(
                            "{}: {}",
                            tr(lang, "配置值", "Configured"),
                            if autostart_configured {
                                tr(lang, "已启用", "enabled")
                            } else {
                                tr(lang, "已停用", "disabled")
                            }
                        ),
                    );
                });
            let switch_columns = settings_switch_columns(ui.available_width());
            ui.grid_cols(switch_columns)
                .w_fill()
                .gap(10)
                .children(|ui| {
                    if ui
                        .switch(
                            &mut autostart_toggle,
                            tr(lang, "开机自动启动 LinkPilot", "Start LinkPilot at sign-in"),
                        )
                        .changed()
                    {
                        actions.push(SettingsAction::SetAutostart(autostart_toggle));
                    }
                    let autostart_dependency = tr(
                        lang,
                        "自动启动引擎依赖开机自启；自动连接 Wi-Fi 需同时开启开机自启与自动启动引擎。",
                        "Auto-starting the engine requires autostart; auto-connect Wi-Fi needs both autostart and engine auto-start.",
                    );
                    if ui
                        .switch(
                            &mut engine_toggle,
                            tr(
                                lang,
                                "开机后自动启动引擎",
                                "Start engine automatically at sign-in",
                            ),
                        )
                        .tooltip(autostart_dependency)
                        .disabled(!autostart_configured && !autostart_toggle)
                        .changed()
                    {
                        actions.push(SettingsAction::SetAutoStartEngine(engine_toggle));
                    }
                    if ui
                        .switch(
                            &mut auto_connect_wifi,
                            tr(lang, "自动连接 Wi-Fi 网卡", "Auto-connect Wi-Fi adapters"),
                        )
                        .tooltip(autostart_dependency)
                        .disabled(!auto_connect_allowed)
                        .changed()
                    {}
                });
        });
        draft.auto_connect_wifi = auto_connect_wifi;

        // Network ports, TUN and routing toggles.
        let mut system_proxy_takeover = draft.system_proxy_takeover;
        let mut strict_route = draft.strict_route;
        let mut tun_stack = draft.tun_stack.trim().to_ascii_lowercase();
        if tun_stack.is_empty() {
            tun_stack = "system".into();
        }
        if !ALLOWED_TUN_STACKS.contains(&tun_stack.as_str()) {
            tun_stack = "system".into();
        }
        let mut force_tun_connectivity_bypass = draft.force_tun_connectivity_bypass;
        let mut blocked_domain_bypass = draft.blocked_domain_bypass;
        let mut blocked_domain_expiry = draft.blocked_domain_expiry;
        let tun_options = select_options(&TUN_STACK_OPTIONS, lang);
        section_header(ui, tr(lang, "网络", "Network"));
        group_surface(ui, |ui| {
            ui.with_theme(form_control_theme(&ui.theme()), |ui| {
                ui.grid_cols(3).w_fill().gap(10).children(|ui| {
                    ui.column().gap(6).children(|ui| {
                        field_label(
                            ui,
                            tr(lang, "SOCKS5 端口 (1-65534)", "SOCKS5 port (1-65534)"),
                        );
                        ui.text_input(&mut socks_text)
                            .placeholder("10800")
                            .mono()
                            .clearable()
                            .w_fill();
                    });
                    ui.column().gap(6).children(|ui| {
                        field_label(ui, tr(lang, "HTTP 端口 (1-65534)", "HTTP port (1-65534)"));
                        ui.text_input(&mut http_text)
                            .placeholder("10801")
                            .mono()
                            .clearable()
                            .w_fill();
                    });
                    ui.column().gap(6).children(|ui| {
                        field_label(ui, tr(lang, "TUN 协议栈", "TUN stack"));
                        let _ = ui
                            .select(&mut tun_stack, &tun_options)
                            .tooltip(tr(
                                lang,
                                "启动或切换模式时可能需要重启引擎。",
                                "Starting or switching modes may require an engine restart.",
                            ))
                            .w_fill()
                            .changed();
                    });
                });
            });
            ui.separator();
            let switch_columns = settings_switch_columns(ui.available_width());
            ui.grid_cols(switch_columns)
                .w_fill()
                .gap(10)
                .children(|ui| {
                    let _ = ui
                        .switch(
                            &mut system_proxy_takeover,
                            tr(lang, "接管系统代理", "Take over system proxy"),
                        )
                        .changed();
                    let _ = ui
                        .switch(
                            &mut strict_route,
                            tr(lang, "启用严格路由", "Enable strict route"),
                        )
                        .changed();
                    let _ = ui
                        .switch(
                            &mut force_tun_connectivity_bypass,
                            tr(lang, "强制 TUN 连通性绕过", "Force TUN connectivity bypass"),
                        )
                        .changed();
                    let _ = ui
                        .switch(
                            &mut blocked_domain_bypass,
                            tr(lang, "拦截域名绕过规则", "Blocked-domain bypass"),
                        )
                        .changed();
                    let _ = ui
                        .switch(
                            &mut blocked_domain_expiry,
                            tr(lang, "拦截域名使用过期时间", "Blocked-domain expiry"),
                        )
                        .changed();
                });
        });
        draft.socks_port = socks_text.trim().parse().unwrap_or(draft.socks_port);
        draft.http_port = http_text.trim().parse().unwrap_or(draft.http_port);
        draft.system_proxy_takeover = system_proxy_takeover;
        draft.strict_route = strict_route;
        draft.tun_stack = tun_stack;
        draft.force_tun_connectivity_bypass = force_tun_connectivity_bypass;
        draft.blocked_domain_bypass = blocked_domain_bypass;
        draft.blocked_domain_expiry = blocked_domain_expiry;

        // Confirmation dialogs.
        if ui.with_theme(dialog_theme(&ui.theme()), |ui| {
            ui.alert_dialog(
                "confirm-settings-discard",
                tr(
                    lang,
                    "放弃未保存的设置更改？",
                    "Discard unsaved settings changes?",
                ),
            )
            .description(tr(
                lang,
                "所有未保存的设置改动都会恢复为已保存的值。",
                "All unsaved settings changes return to the saved values.",
            ))
            .confirm(tr(lang, "放弃更改", "Discard"))
            .cancel(tr(lang, "取消", "Cancel"))
            .danger()
            .confirmed()
        }) {
            actions.push(SettingsAction::Discard);
        }

        // Assign edited local copies back before executing queued actions.
        for field in SETTINGS_FIELDS {
            let _ = field;
        }
        self.settings_draft = Some(draft);
        self.socks_port_text = socks_text;
        self.http_port_text = http_text;
        self.update_channel_text = update_channel_text;

        for action in actions {
            match action {
                SettingsAction::Save => self.begin_settings_save(),
                SettingsAction::Reload => {
                    self.settings_draft = Some(snapshot.settings.clone());
                    self.sync_texts_from_draft();
                    self.start_load(LoadKind::Settings);
                }
                SettingsAction::Discard => {
                    self.settings_draft = Some(snapshot.settings.clone());
                    self.sync_texts_from_draft();
                    self.info_toast("已放弃未保存的更改", "Unsaved changes discarded");
                }
                SettingsAction::OpenDirectory(path) => match validate_directory_path(&path) {
                    Ok(()) => self.start_op(OpTag::HostOpenDirectory { path }),
                    Err(error) => self.toast_error(error),
                },
                SettingsAction::SetAutostart(enabled) => {
                    self.start_op(OpTag::SettingsSetAutostart(enabled));
                }
                SettingsAction::SetAutoStartEngine(enabled) => {
                    self.start_op(OpTag::SettingsSetAutoStartEngine(enabled));
                }
            }
        }
    }
}
