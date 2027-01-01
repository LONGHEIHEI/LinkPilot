//! Plugin management page: install, enable/disable, schema-driven config,
//! read-only routing preview with explicit apply, logs and trusted keys.

use std::collections::HashMap;

use cpui::{IconName, Tone, Ui};
use linkpilot_ipc::{validate_plugin_key_id, validate_plugin_outbound, validate_plugin_public_key};
use serde_json::Value;

use crate::design::*;
use crate::util::*;
use crate::{PluginConfigDialogTarget, UiApp};

const DIALOG_UNINSTALL: &str = "plugins-uninstall-confirm";
const DIALOG_APPLY_RULES: &str = "plugins-apply-rules-confirm";
const DIALOG_APPLY_CONFIG: &str = "plugins-apply-config-confirm";
const DIALOG_RESTORE_CONFIG: &str = "plugins-restore-config-confirm";
const DIALOG_UNTRUST_KEY: &str = "plugins-untrust-key-confirm";

fn config_field_title(field: &PluginConfigField) -> String {
    if field.required {
        format!("{} *", field.title)
    } else {
        field.title.clone()
    }
}

fn config_number_placeholder(
    lang: Lang,
    minimum: Option<f64>,
    maximum: Option<f64>,
    integer: bool,
) -> String {
    let render = |value: f64| {
        if integer && value.trunc() == value {
            format!("{}", value as i64)
        } else {
            format!("{value}")
        }
    };
    match (minimum, maximum) {
        (Some(min), Some(max)) => format!("{}–{}", render(min), render(max)),
        (Some(min), None) => format!("≥ {}", render(min)),
        (None, Some(max)) => format!("≤ {}", render(max)),
        (None, None) => {
            if integer {
                tr(lang, "整数", "Integer").to_string()
            } else {
                tr(lang, "数字", "Number").to_string()
            }
        }
    }
}

fn render_config_field(
    ui: &mut Ui<'_>,
    lang: Lang,
    field: &PluginConfigField,
    draft: &mut HashMap<String, String>,
    disabled: bool,
) {
    let title = config_field_title(field);
    match &field.kind {
        PluginConfigFieldKind::Boolean => {
            let mut checked = draft
                .get(&field.key)
                .map(|value| matches!(value.trim(), "true" | "1"))
                .unwrap_or(false);
            ui.column().gap(4).w_fill().min_w(220.0).children(|ui| {
                if ui
                    .checkbox(&mut checked, title.clone())
                    .disabled(disabled)
                    .changed()
                {
                    draft.insert(
                        field.key.clone(),
                        if checked { "true" } else { "false" }.to_string(),
                    );
                }
                if !field.description.is_empty() {
                    ui.text(field.description.clone())
                        .text_sm()
                        .muted()
                        .selectable();
                }
            });
        }
        PluginConfigFieldKind::String { options, .. } if !options.is_empty() => {
            ui.column().gap(6).w(220.0).children(|ui| {
                field_label(ui, &title);
                let mut current = draft.get(&field.key).cloned().unwrap_or_default();
                let choices: Vec<(String, String)> = options
                    .iter()
                    .map(|option| (option.clone(), option.clone()))
                    .collect();
                if ui
                    .select(&mut current, &choices)
                    .aria_label(title.clone())
                    .disabled(disabled)
                    .w_fill()
                    .changed()
                {
                    draft.insert(field.key.clone(), current);
                }
                if !field.description.is_empty() {
                    ui.text(field.description.clone())
                        .text_sm()
                        .muted()
                        .selectable();
                }
            });
        }
        PluginConfigFieldKind::String { .. } => {
            ui.column().gap(6).w_fill().min_w(240.0).children(|ui| {
                field_label(ui, &title);
                let value = draft.entry(field.key.clone()).or_default();
                ui.text_input(value)
                    .aria_label(title.clone())
                    .mono()
                    .disabled(disabled)
                    .w_fill();
                if !field.description.is_empty() {
                    ui.text(field.description.clone())
                        .text_sm()
                        .muted()
                        .selectable();
                }
            });
        }
        PluginConfigFieldKind::Integer { minimum, maximum } => {
            ui.column().gap(6).w(200.0).children(|ui| {
                field_label(ui, &title);
                let placeholder = config_number_placeholder(lang, *minimum, *maximum, true);
                let value = draft.entry(field.key.clone()).or_default();
                ui.text_input(value)
                    .placeholder(placeholder)
                    .aria_label(title.clone())
                    .mono()
                    .disabled(disabled)
                    .w_fill();
                if !field.description.is_empty() {
                    ui.text(field.description.clone())
                        .text_sm()
                        .muted()
                        .selectable();
                }
            });
        }
        PluginConfigFieldKind::Number { minimum, maximum } => {
            ui.column().gap(6).w(200.0).children(|ui| {
                field_label(ui, &title);
                let placeholder = config_number_placeholder(lang, *minimum, *maximum, false);
                let value = draft.entry(field.key.clone()).or_default();
                ui.text_input(value)
                    .placeholder(placeholder)
                    .aria_label(title.clone())
                    .mono()
                    .disabled(disabled)
                    .w_fill();
                if !field.description.is_empty() {
                    ui.text(field.description.clone())
                        .text_sm()
                        .muted()
                        .selectable();
                }
            });
        }
        PluginConfigFieldKind::StringArray { .. } => {
            ui.column().gap(6).w_fill().min_w(240.0).children(|ui| {
                field_label(ui, &title);
                let value = draft.entry(field.key.clone()).or_default();
                ui.textarea(value)
                    .placeholder(tr(lang, "每行一项", "One item per line"))
                    .aria_label(title.clone())
                    .mono()
                    .disabled(disabled)
                    .multiline(3)
                    .w_fill();
                if !field.description.is_empty() {
                    ui.text(field.description.clone())
                        .text_sm()
                        .muted()
                        .selectable();
                }
            });
        }
    }
}

fn plugin_outbound_valid(outbound: &str) -> bool {
    validate_plugin_outbound(outbound).is_ok()
}

impl UiApp {
    pub(crate) fn page_plugins(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let page = self.page;
        let connected = self.connected();
        let mut refresh_clicked = false;
        page_header_with(ui, lang, page, |ui| {
            if ui
                .button(tr(lang, "刷新", "Refresh"))
                .ghost()
                .icon(IconName::Refresh)
                .clicked()
            {
                refresh_clicked = true;
            }
        });
        if refresh_clicked {
            self.load_plugins();
        }

        let plugins = self.plugins_ui.plugins.clone();
        let loading = self.plugins_ui.loading;
        let loaded_once = self.plugins_ui.loaded_once;
        let load_error = self.plugins_ui.load_error.clone();
        let keys = self.plugins_ui.keys.clone();
        let keys_loading = self.plugins_ui.keys_loading;
        let keys_loaded_once = self.plugins_ui.keys_loaded_once;
        let keys_error = self.plugins_ui.keys_error.clone();
        let selected = self.plugin_selected();
        let busy_id = self.plugins_ui.busy_id.clone();
        let action_error = self.plugins_ui.action_error.clone();

        let mut install_path = self.plugins_ui.install_path.clone();
        let install_error = self.plugins_ui.install_error.clone();
        let installing = self.plugins_ui.installing;
        let mut config_draft = self.plugins_ui.config_draft.clone();
        let config_for_id = self.plugins_ui.config_for_id.clone();
        let config_error = self.plugins_ui.config_error.clone();
        let config_saving = self.plugins_ui.config_saving;
        let mut outbound = self.plugins_ui.outbound.clone();
        let preview = self.plugins_ui.preview.clone();
        let preview_diff = self.plugins_ui.preview_diff;
        let preview_for_id = self.plugins_ui.preview_for_id.clone();
        let preview_outbound = self.plugins_ui.preview_outbound.clone();
        let preview_loading = self.plugins_ui.preview_loading;
        let preview_error = self.plugins_ui.preview_error.clone();
        let apply_result = self.plugins_ui.apply_result.clone();
        let apply_error = self.plugins_ui.apply_error.clone();
        let applying = self.plugins_ui.applying;
        let logs = self.plugins_ui.logs.clone();
        let logs_for_id = self.plugins_ui.logs_for_id.clone();
        let logs_loading = self.plugins_ui.logs_loading;
        let logs_error = self.plugins_ui.logs_error.clone();
        let mut key_id_draft = self.plugins_ui.key_id_draft.clone();
        let mut public_key_draft = self.plugins_ui.public_key_draft.clone();
        let mut key_comment_draft = self.plugins_ui.key_comment_draft.clone();
        let key_error = self.plugins_ui.key_error.clone();
        let key_trusting = self.plugins_ui.key_trusting;
        let untrust_busy_key = self.plugins_ui.untrust_busy_key.clone();
        let files_preview = self.plugins_ui.files_preview.clone();
        let files_for_id = self.plugins_ui.files_for_id.clone();
        let files_preview_loading = self.plugins_ui.files_preview_loading;
        let files_preview_error = self.plugins_ui.files_preview_error.clone();
        let files_apply_result = self.plugins_ui.files_apply_result.clone();
        let files_restore_result = self.plugins_ui.files_restore_result.clone();
        let files_action_error = self.plugins_ui.files_action_error.clone();
        let files_applying = self.plugins_ui.files_applying;
        let files_restoring = self.plugins_ui.files_restoring;
        let mut url_input = self.plugins_ui.url_input.clone();
        let url_preview = self.plugins_ui.url_preview.clone();
        let url_preview_loading = self.plugins_ui.url_preview_loading;
        let url_preview_error = self.plugins_ui.url_preview_error.clone();
        let mut rewrite_start = false;
        let mut url_copied = false;

        let mut select_id: Option<String> = None;
        let mut enable_id: Option<String> = None;
        let mut disable_id: Option<String> = None;
        let mut uninstall_open: Option<(String, String)> = None;
        let mut install_start: Option<String> = None;
        let mut config_save: Option<(String, Value)> = None;
        let mut config_error_next: Option<String> = None;
        let mut preview_start: Option<(String, String)> = None;
        let mut apply_open: Option<(String, String)> = None;
        let mut logs_start: Option<String> = None;
        let mut trust_start: Option<(String, String, String)> = None;
        let mut key_error_next: Option<String> = None;
        let mut untrust_open: Option<(String, String)> = None;
        let mut preview_config_start: Option<String> = None;
        let mut apply_config_open: Option<(String, String)> = None;
        let mut restore_config_open: Option<(String, String, Option<String>, String)> = None;

        if !action_error.is_empty() {
            alert_error(
                ui,
                lang,
                "插件操作失败",
                "Plugin action failed",
                &action_error,
            );
        }
        if !load_error.is_empty() {
            if alert_error_action(
                ui,
                lang,
                "插件列表读取失败",
                "Plugin list failed",
                &load_error,
                tr(lang, "重试", "Retry"),
                loading,
            ) {
                refresh_clicked = true;
            }
        }

        // Install from local directory or zip.
        group_surface(ui, |ui| {
            ui.row().items_center().gap(6).flex_wrap().children(|ui| {
                ui.text(tr(lang, "安装本地插件", "Install local plugin"))
                    .text_size(14.0)
                    .font_semibold()
                    .selectable();
                info_tip(
                    ui,
                    tr(lang, "安装说明", "Install info"),
                    tr(
                        lang,
                        "仅从本地插件目录或 zip 文件安装，不会联网下载。安装后默认停用，请确认来源可信后再启用。",
                        "Installs only from a local plugin directory or zip file; nothing is downloaded. Plugins start disabled, so verify the source before enabling.",
                    ),
                );
            });
            form_row(ui, |ui| {
                ui.column().gap(6).w_fill().min_w(240.0).children(|ui| {
                    field_label(ui, tr(lang, "插件路径", "Plugin path"));
                    ui.text_input(&mut install_path)
                        .placeholder(tr(
                            lang,
                            "插件目录或 .zip 文件路径",
                            "Plugin directory or .zip file path",
                        ))
                        .aria_label(tr(lang, "插件路径", "Plugin path"))
                        .icon(IconName::FolderOpen)
                        .mono()
                        .clearable()
                        .w_fill();
                });
                button_group(ui, |ui| {
                    let can_install = connected
                        && !loading
                        && busy_id.is_empty()
                        && !installing
                        && !install_path.trim().is_empty();
                    if can_install {
                        if ui
                            .button(tr(lang, "安装", "Install"))
                            .primary()
                            .icon(IconName::Plus)
                            .loading(installing)
                            .clicked()
                        {
                            install_start = Some(install_path.trim().to_string());
                        }
                    } else if ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                        ui.button(tr(lang, "安装", "Install"))
                            .primary()
                            .icon(IconName::Plus)
                            .loading(installing)
                            .disabled(true)
                            .clicked()
                    }) {
                    }
                });
            });
            if !install_error.is_empty() {
                notice_with_detail(
                    ui,
                    lang,
                    Tone::Danger,
                    Some(tr(lang, "安装失败", "Install failed")),
                    &excerpt(&install_error, SUMMARY_MAX_CHARS),
                    &install_error,
                );
            }
        });

        // Installed plugins list.
        ui.row().w_fill().items_center().gap(8).children(|ui| {
            ui.text(tr(lang, "已安装插件", "Installed plugins"))
                .text_size(14.0)
                .font_semibold()
                .selectable();
            ui.text(if lang == Lang::Zh {
                format!("{} 个插件", plugins.len())
            } else {
                format!("{} plugins", plugins.len())
            })
            .text_sm()
            .muted()
            .selectable();
        });

        if loading && plugins.is_empty() {
            loading_row(ui, lang, self.animations_enabled());
        } else if plugins.is_empty() {
            if loaded_once && load_error.is_empty() {
                empty_state(
                    ui,
                    IconName::Modules,
                    tr(lang, "尚未安装插件", "No plugins installed"),
                    tr(
                        lang,
                        "在上方填写本地插件目录或 zip 路径进行安装。",
                        "Enter a local plugin directory or zip path above to install one.",
                    ),
                );
            }
        } else {
            group_surface(ui, |ui| {
                for (index, plugin) in plugins.iter().enumerate() {
                    if index > 0 {
                        ui.separator();
                    }
                    let id = plugin.manifest.id.clone();
                    let is_selected = self.plugins_ui.selected_id == id;
                    let status_label = plugin_status_label(lang, plugin);
                    let tone =
                        plugin_status_tone(&plugin.status, plugin.enabled, &plugin.last_error);
                    let busy = !busy_id.is_empty();
                    let row_busy = busy_id == id;
                    ui.column().w_fill().gap(6).children(|ui| {
                        ui.row()
                            .w_fill()
                            .items_start()
                            .gap(10)
                            .flex_wrap()
                            .children(|ui| {
                                ui.column().w_fill().min_w(220.0).gap(2).children(|ui| {
                                    ui.row().items_center().gap(6).flex_wrap().children(|ui| {
                                        ui.text(plugin.manifest.name.clone())
                                            .font_semibold()
                                            .selectable();
                                        ui.text(format!("v{}", plugin.manifest.version))
                                            .text_sm()
                                            .mono()
                                            .muted()
                                            .selectable();
                                        tag_selectable(ui, &status_label, tone);
                                        if plugin.signed {
                                            tag_selectable(
                                                ui,
                                                tr(lang, "已签名", "Signed"),
                                                Tone::Success,
                                            );
                                        }
                                    });
                                    ui.text(id.clone()).text_sm().mono().muted().selectable();
                                    if !plugin.manifest.description.trim().is_empty() {
                                        ui.text(plugin.manifest.description.clone())
                                            .text_sm()
                                            .muted()
                                            .selectable();
                                    }
                                    if !plugin.last_error.trim().is_empty() {
                                        let danger = ui.theme().danger;
                                        ui.text(excerpt(&plugin.last_error, 96))
                                            .text_sm()
                                            .text_color(danger)
                                            .tooltip(plugin.last_error.clone())
                                            .selectable();
                                    }
                                });
                                button_group(ui, |ui| {
                                    if ui
                                        .button(tr(lang, "详情", "Details"))
                                        .ghost()
                                        .icon(IconName::FileText)
                                        .clicked()
                                    {
                                        select_id = Some(id.clone());
                                    }
                                    if plugin.enabled {
                                        if ui
                                            .button(tr(lang, "停用", "Disable"))
                                            .outline()
                                            .icon(IconName::Pause)
                                            .loading(row_busy)
                                            .disabled(busy || !connected)
                                            .clicked()
                                        {
                                            disable_id = Some(id.clone());
                                        }
                                    } else if ui
                                        .button(tr(lang, "启用", "Enable"))
                                        .outline()
                                        .icon(IconName::Play)
                                        .loading(row_busy)
                                        .disabled(busy || !connected)
                                        .clicked()
                                    {
                                        enable_id = Some(id.clone());
                                    }
                                    if ui
                                        .button(tr(lang, "卸载", "Uninstall"))
                                        .outline()
                                        .icon(IconName::Trash)
                                        .disabled(busy || !connected)
                                        .clicked()
                                    {
                                        uninstall_open =
                                            Some((id.clone(), plugin.manifest.name.clone()));
                                    }
                                });
                            });
                        if is_selected {
                            ui.separator();
                        }
                    });
                }
            });
        }

        // Selected plugin detail, configuration, routing rules and logs.
        if let Some(plugin) = selected.clone() {
            let id = plugin.manifest.id.clone();
            let status_label = plugin_status_label(lang, &plugin);
            let tone = plugin_status_tone(&plugin.status, plugin.enabled, &plugin.last_error);
            section_header(ui, tr(lang, "插件详情", "Plugin details"));
            group_surface(ui, |ui| {
                ui.row().items_center().gap(8).flex_wrap().children(|ui| {
                    ui.text(plugin.manifest.name.clone())
                        .text_size(14.0)
                        .font_semibold()
                        .selectable();
                    ui.text(format!("v{}", plugin.manifest.version))
                        .text_sm()
                        .mono()
                        .muted()
                        .selectable();
                    tag_selectable(ui, &status_label, tone);
                    if plugin.signed {
                        tag_selectable(ui, tr(lang, "已签名", "Signed"), Tone::Success);
                    } else {
                        tag_selectable(ui, tr(lang, "未签名", "Unsigned"), Tone::Neutral);
                    }
                });
                if !plugin.manifest.description.trim().is_empty() {
                    ui.text(plugin.manifest.description.clone())
                        .text_sm()
                        .muted()
                        .selectable();
                }
                if !plugin.enabled {
                    notice(
                        ui,
                        Tone::Warning,
                        None,
                        tr(
                            lang,
                            "插件已停用；启用后才能运行 hooks、预览或合并规则。",
                            "Plugin disabled; enable it before running hooks, previewing or merging rules.",
                        ),
                    );
                }
                if !plugin.last_error.trim().is_empty() {
                    notice_with_detail(
                        ui,
                        lang,
                        Tone::Danger,
                        Some(tr(lang, "插件错误", "Plugin error")),
                        &excerpt(&plugin.last_error, SUMMARY_MAX_CHARS),
                        &plugin.last_error,
                    );
                }
                kv(ui, tr(lang, "标识", "ID"), id.clone());
                if !plugin.manifest.author.trim().is_empty() {
                    kv(
                        ui,
                        tr(lang, "作者", "Author"),
                        plugin.manifest.author.clone(),
                    );
                }
                if !plugin.manifest.license.trim().is_empty() {
                    kv(
                        ui,
                        tr(lang, "许可证", "License"),
                        plugin.manifest.license.clone(),
                    );
                }
                if !plugin.manifest.homepage.trim().is_empty() {
                    kv(
                        ui,
                        tr(lang, "主页", "Homepage"),
                        plugin.manifest.homepage.clone(),
                    );
                }
                kv(
                    ui,
                    tr(lang, "能力", "Capabilities"),
                    plugin_capabilities_label(lang, &plugin),
                );
                if !plugin.digest.trim().is_empty() {
                    kv_mono(ui, tr(lang, "摘要", "Digest"), plugin.digest.clone());
                }
                if !plugin.key_id.trim().is_empty() {
                    kv(
                        ui,
                        tr(lang, "签名密钥", "Signing key"),
                        plugin.key_id.clone(),
                    );
                }
                if !plugin.installed_at.trim().is_empty() {
                    kv(
                        ui,
                        tr(lang, "安装时间", "Installed at"),
                        plugin.installed_at.clone(),
                    );
                }
                if plugin.restarts > 0 {
                    kv(
                        ui,
                        tr(lang, "重启次数", "Restarts"),
                        plugin.restarts.to_string(),
                    );
                }
            });

            // Schema-driven configuration.
            let schema = plugin_config_schema(plugin.manifest.config_schema.as_ref());
            section_header(ui, tr(lang, "插件配置", "Plugin configuration"));
            group_surface(ui, |ui| {
                if !config_error.is_empty() {
                    notice_with_detail(
                        ui,
                        lang,
                        Tone::Danger,
                        Some(tr(lang, "配置保存失败", "Configuration save failed")),
                        &excerpt(&config_error, SUMMARY_MAX_CHARS),
                        &config_error,
                    );
                }
                if schema.fields.is_empty() {
                    ui.text(tr(
                        lang,
                        "此插件未声明可编辑的配置项。",
                        "This plugin declares no editable configuration fields.",
                    ))
                    .text_sm()
                    .muted()
                    .selectable();
                } else {
                    let form_disabled =
                        config_saving || !busy_id.is_empty() || loading || config_for_id != id;
                    let draft_map = &mut config_draft;
                    ui.with_theme(form_control_theme(&ui.theme()), |ui| {
                        ui.row()
                            .w_fill()
                            .gap(FORM_ROW_GAP)
                            .items_start()
                            .flex_wrap()
                            .children(|ui| {
                                for field in &schema.fields {
                                    render_config_field(ui, lang, field, draft_map, form_disabled);
                                }
                            });
                    });
                    let save_disabled = form_disabled || !connected;
                    button_group(ui, |ui| {
                        if save_disabled {
                            ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                                ui.button(tr(lang, "保存配置", "Save configuration"))
                                    .primary()
                                    .icon(IconName::Check)
                                    .loading(config_saving)
                                    .disabled(true)
                                    .clicked();
                            });
                        } else if ui
                            .button(tr(lang, "保存配置", "Save configuration"))
                            .primary()
                            .icon(IconName::Check)
                            .loading(config_saving)
                            .clicked()
                        {
                            let base = plugin_config_base(&plugin.config);
                            match plugin_config_from_draft(&base, &schema, &config_draft, lang) {
                                Ok(value) => config_save = Some((id.clone(), value)),
                                Err(error) => config_error_next = Some(error),
                            }
                        }
                    });
                }
            });

            // Routing rules preview and explicit apply.
            if plugin_has_routing_rules(&plugin) {
                section_header(ui, tr(lang, "分流规则", "Routing rules"));
                group_surface(ui, |ui| {
                    ui.row().items_center().gap(6).flex_wrap().children(|ui| {
                        ui.text(tr(lang, "规则预览与合并", "Rule preview and merge"))
                            .text_size(14.0)
                            .font_semibold()
                            .selectable();
                        info_tip(
                            ui,
                            tr(lang, "分流规则说明", "Routing rule info"),
                            tr(
                                lang,
                                "预览只读，不会修改路由。点击应用后需在确认框中确认，才会把新增规则合并到当前路由；重复规则跳过，冲突时保留现有规则。",
                                "Preview is read-only. Rules are merged only after you confirm Apply; duplicates are skipped, and conflicts keep the existing rule.",
                            ),
                        );
                    });
                    if !plugin.enabled {
                        notice(
                            ui,
                            Tone::Warning,
                            None,
                            tr(
                                lang,
                                "插件已停用，启用后才能预览或合并规则。",
                                "Plugin disabled; enable it before previewing or merging rules.",
                            ),
                        );
                    }
                    form_row(ui, |ui| {
                        let outbound_valid = plugin_outbound_valid(&outbound);
                        ui.column().gap(6).w(220.0).children(|ui| {
                            field_label(ui, tr(lang, "目标出口", "Target outbound"));
                            ui.text_input(&mut outbound)
                                .placeholder("aggregation / direct / reject")
                                .aria_label(tr(lang, "目标出口", "Target outbound"))
                                .mono()
                                .clearable()
                                .tooltip(tr(
                                    lang,
                                    "插件生成的规则将指向该出口，例如 aggregation、direct、reject 或已有出口 ID。",
                                    "Plugin-generated rules point to this outbound, for example aggregation, direct, reject or an existing outbound ID.",
                                ))
                                .w_fill();
                        });
                        button_group(ui, |ui| {
                            let can_preview = connected
                                && plugin.enabled
                                && !loading
                                && busy_id.is_empty()
                                && !preview_loading
                                && outbound_valid;
                            if can_preview {
                                if ui
                                    .button(tr(lang, "预览规则", "Preview rules"))
                                    .outline()
                                    .icon(IconName::Eye)
                                    .loading(preview_loading)
                                    .clicked()
                                {
                                    preview_start = Some((id.clone(), outbound.trim().to_string()));
                                }
                            } else if ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                                ui.button(tr(lang, "预览规则", "Preview rules"))
                                    .outline()
                                    .icon(IconName::Eye)
                                    .loading(preview_loading)
                                    .disabled(true)
                                    .clicked()
                            }) {
                            }
                            let current_preview = preview.as_ref().is_some_and(|item| {
                                preview_for_id == id
                                    && item.plugin_id == id
                                    && preview_outbound == outbound.trim()
                            });
                            let can_apply =
                                can_preview && !applying && current_preview && outbound_valid;
                            if can_apply {
                                if ui
                                    .button(tr(lang, "应用规则", "Apply rules"))
                                    .primary()
                                    .icon(IconName::Check)
                                    .loading(applying)
                                    .clicked()
                                {
                                    apply_open = Some((id.clone(), outbound.trim().to_string()));
                                }
                            } else if ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                                ui.button(tr(lang, "应用规则", "Apply rules"))
                                    .primary()
                                    .icon(IconName::Check)
                                    .loading(applying)
                                    .disabled(true)
                                    .clicked()
                            }) {
                            }
                        });
                    });
                    if !outbound.trim().is_empty() && !plugin_outbound_valid(&outbound) {
                        notice(
                            ui,
                            Tone::Danger,
                            None,
                            tr(
                                lang,
                                "目标出口无效：不能为空、不能超过 128 个字符，且不能包含控制字符。",
                                "Target outbound is invalid: it must be 1-128 characters without control characters.",
                            ),
                        );
                    }
                    if !preview_error.is_empty() {
                        notice_with_detail(
                            ui,
                            lang,
                            Tone::Danger,
                            Some(tr(lang, "规则预览失败", "Rule preview failed")),
                            &excerpt(&preview_error, SUMMARY_MAX_CHARS),
                            &preview_error,
                        );
                    }
                    if preview_loading {
                        ui.row().items_center().gap(8).children(|ui| {
                            loading_spinner(ui, self.animations_enabled());
                            ui.text(tr(
                                lang,
                                "正在生成规则预览...",
                                "Generating rule preview...",
                            ))
                            .text_sm()
                            .muted()
                            .selectable();
                        });
                    }
                    if let Some(preview) = preview
                        .as_ref()
                        .filter(|item| preview_for_id == id && item.plugin_id == id)
                    {
                        ui.row().items_center().gap(14).flex_wrap().children(|ui| {
                            meta_pair(
                                ui,
                                tr(lang, "预览出口", "Preview outbound"),
                                if preview.outbound.trim().is_empty() {
                                    &preview_outbound
                                } else {
                                    &preview.outbound
                                },
                            );
                            meta_pair(
                                ui,
                                tr(lang, "规则数", "Rules"),
                                &preview.rules.len().to_string(),
                            );
                            meta_pair(ui, tr(lang, "新增", "Add"), &preview_diff.add.to_string());
                            meta_pair(
                                ui,
                                tr(lang, "重复", "Duplicate"),
                                &preview_diff.duplicate.to_string(),
                            );
                            meta_pair(
                                ui,
                                tr(lang, "冲突", "Conflict"),
                                &preview_diff.conflict.to_string(),
                            );
                        });
                        if preview_diff.conflict > 0 {
                            notice(
                                ui,
                                Tone::Warning,
                                Some(tr(lang, "存在冲突", "Conflicts present")),
                                tr(
                                    lang,
                                    "匹配相同但出口不同的规则会被跳过，现有规则保持不变。",
                                    "Rules with the same match but a different outbound are skipped; existing rules stay unchanged.",
                                ),
                            );
                        }
                        if preview.rules.is_empty() {
                            ui.text(tr(
                                lang,
                                "插件未返回可合并的规则。",
                                "The plugin returned no rules to merge.",
                            ))
                            .text_sm()
                            .muted()
                            .selectable();
                        } else {
                            ui.scroll().w_fill().max_h(220.0).children(|ui| {
                                ui.column().w_fill().gap(4).children(|ui| {
                                    for rule in &preview.rules {
                                        ui.row()
                                            .w_fill()
                                            .items_center()
                                            .gap(8)
                                            .flex_wrap()
                                            .children(|ui| {
                                                tag(
                                                    ui,
                                                    &routing_match_kind_label(
                                                        lang,
                                                        &rule.match_type,
                                                    ),
                                                    Tone::Neutral,
                                                );
                                                ui.text(rule.value.clone())
                                                    .text_sm()
                                                    .mono()
                                                    .selectable();
                                                ui.text(format!("→ {}", rule.outbound))
                                                    .text_sm()
                                                    .muted()
                                                    .selectable();
                                            });
                                    }
                                });
                            });
                        }
                    }
                    if let Some(result) = apply_result.as_ref().filter(|item| item.plugin_id == id)
                    {
                        let tone = if result.conflict > 0 {
                            Tone::Warning
                        } else {
                            Tone::Success
                        };
                        let message = if lang == Lang::Zh {
                            format!(
                                "已合并规则：新增 {}，重复 {}，冲突 {}。",
                                result.added, result.duplicate, result.conflict
                            )
                        } else {
                            format!(
                                "Rules merged: {} added, {} duplicate, {} conflict.",
                                result.added, result.duplicate, result.conflict
                            )
                        };
                        notice_auto(
                            ui,
                            lang,
                            tone,
                            Some(tr(lang, "最近一次应用", "Last apply")),
                            &message,
                        );
                    }
                    if !apply_error.is_empty() {
                        notice_with_detail(
                            ui,
                            lang,
                            Tone::Danger,
                            Some(tr(lang, "规则合并失败", "Rule merge failed")),
                            &excerpt(&apply_error, SUMMARY_MAX_CHARS),
                            &apply_error,
                        );
                    }
                });
            }

            // Plugin-proposed system config files (config.files hook).
            if plugin_has_config_files(&plugin) {
                section_header(ui, tr(lang, "系统配置文件", "System config files"));
                group_surface(ui, |ui| {
                    ui.row().items_center().gap(6).flex_wrap().children(|ui| {
                        ui.text(tr(lang, "配置文件预览与应用", "Config file preview and apply"))
                            .text_size(14.0)
                            .font_semibold()
                            .selectable();
                        info_tip(
                            ui,
                            tr(lang, "配置文件说明", "Config file info"),
                            tr(
                                lang,
                                "插件只生成配置文件内容，不会直接写入；写入目标由宿主机限定。预览只读且不显示现有文件内容；应用前会自动备份已有文件，之后可随时恢复。",
                                "Plugins only propose config file content and never write files directly; the host limits allowed targets. Preview is read-only and never shows existing file content; apply backs up existing files first and can be restored later.",
                            ),
                        );
                    });
                    if !plugin.enabled {
                        notice(
                            ui,
                            Tone::Warning,
                            None,
                            tr(
                                lang,
                                "插件已停用，启用后才能预览或应用配置；仍可恢复此前应用的配置。",
                                "Plugin disabled; enable it before previewing or applying config. Previously applied config can still be restored.",
                            ),
                        );
                    }
                    let current_preview = files_preview
                        .as_ref()
                        .filter(|item| files_for_id == id && item.plugin_id == id);
                    let has_applied = current_preview.is_some_and(|preview| {
                        preview
                            .files
                            .iter()
                            .any(|file| file.applied || file.backup_available)
                    });
                    let can_preview = connected
                        && plugin.enabled
                        && !loading
                        && busy_id.is_empty()
                        && !files_preview_loading;
                    let can_apply = can_preview
                        && current_preview.is_some_and(|preview| !preview.files.is_empty())
                        && !files_applying
                        && !files_restoring;
                    let can_restore = connected
                        && !loading
                        && busy_id.is_empty()
                        && current_preview.is_some()
                        && has_applied
                        && !files_applying
                        && !files_restoring;
                    button_group(ui, |ui| {
                        if can_preview {
                            if ui
                                .button(tr(lang, "预览配置", "Preview config"))
                                .outline()
                                .icon(IconName::Eye)
                                .loading(files_preview_loading)
                                .clicked()
                            {
                                preview_config_start = Some(id.clone());
                            }
                        } else if ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                            ui.button(tr(lang, "预览配置", "Preview config"))
                                .outline()
                                .icon(IconName::Eye)
                                .loading(files_preview_loading)
                                .disabled(true)
                                .clicked()
                        }) {
                        }
                        if can_apply {
                            if ui
                                .button(tr(lang, "应用配置", "Apply config"))
                                .primary()
                                .icon(IconName::Check)
                                .loading(files_applying)
                                .clicked()
                            {
                                apply_config_open =
                                    Some((id.clone(), plugin.manifest.name.clone()));
                            }
                        } else if ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                            ui.button(tr(lang, "应用配置", "Apply config"))
                                .primary()
                                .icon(IconName::Check)
                                .loading(files_applying)
                                .disabled(true)
                                .clicked()
                        }) {
                        }
                        if can_restore {
                            if ui
                                .button(tr(lang, "恢复全部配置", "Restore all config"))
                                .outline()
                                .icon(IconName::Refresh)
                                .loading(files_restoring)
                                .clicked()
                            {
                                restore_config_open = Some((
                                    id.clone(),
                                    plugin.manifest.name.clone(),
                                    None,
                                    String::new(),
                                ));
                            }
                        } else if ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                            ui.button(tr(lang, "恢复全部配置", "Restore all config"))
                                .outline()
                                .icon(IconName::Refresh)
                                .loading(files_restoring)
                                .disabled(true)
                                .clicked()
                        }) {
                        }
                    });
                    if !files_preview_error.is_empty() {
                        notice_with_detail(
                            ui,
                            lang,
                            Tone::Danger,
                            Some(tr(lang, "配置预览失败", "Config preview failed")),
                            &excerpt(&files_preview_error, SUMMARY_MAX_CHARS),
                            &files_preview_error,
                        );
                    }
                    if !files_action_error.is_empty() {
                        notice_with_detail(
                            ui,
                            lang,
                            Tone::Danger,
                            Some(tr(lang, "配置文件操作失败", "Config file action failed")),
                            &excerpt(&files_action_error, SUMMARY_MAX_CHARS),
                            &files_action_error,
                        );
                    }
                    if files_preview_loading {
                        ui.row().items_center().gap(8).children(|ui| {
                            loading_spinner(ui, self.animations_enabled());
                            ui.text(tr(
                                lang,
                                "正在生成配置文件预览...",
                                "Generating config file preview...",
                            ))
                            .text_sm()
                            .muted()
                            .selectable();
                        });
                    }
                    if let Some(preview) = current_preview {
                        if preview.files.is_empty() {
                            ui.text(tr(
                                lang,
                                "插件未返回配置文件。",
                                "The plugin returned no config files.",
                            ))
                            .text_sm()
                            .muted()
                            .selectable();
                        } else {
                            ui.scroll().w_fill().max_h(320.0).children(|ui| {
                                ui.column().w_fill().gap(10).children(|ui| {
                                    for file in &preview.files {
                                        ui.column().w_fill().gap(4).children(|ui| {
                                            ui.row()
                                                .w_fill()
                                                .items_center()
                                                .gap(8)
                                                .flex_wrap()
                                                .children(|ui| {
                                                    ui.text(file.display_path.clone())
                                                        .text_sm()
                                                        .mono()
                                                        .selectable();
                                                    tag(
                                                        ui,
                                                        &plugin_config_file_status_label(
                                                            lang,
                                                            &file.status,
                                                        ),
                                                        plugin_config_file_status_tone(
                                                            &file.status,
                                                        ),
                                                    );
                                                    if file.differs_from_current {
                                                        tag(
                                                            ui,
                                                            tr(lang, "内容不同", "Differs"),
                                                            Tone::Neutral,
                                                        );
                                                    }
                                                    if file.backup_available {
                                                        tag(
                                                            ui,
                                                            tr(
                                                                lang,
                                                                "已备份原文件",
                                                                "Original backed up",
                                                            ),
                                                            Tone::Neutral,
                                                        );
                                                    }
                                                    ui.spacer();
                                                    if file.applied {
                                                        let file_busy =
                                                            files_applying || files_restoring;
                                                        if ui
                                                            .button(tr(
                                                                lang,
                                                                "恢复此文件",
                                                                "Restore file",
                                                            ))
                                                            .outline()
                                                            .icon(IconName::Refresh)
                                                            .loading(files_restoring)
                                                            .disabled(
                                                                !connected
                                                                    || loading
                                                                    || !busy_id.is_empty()
                                                                    || file_busy,
                                                            )
                                                            .clicked()
                                                        {
                                                            restore_config_open = Some((
                                                                id.clone(),
                                                                plugin.manifest.name.clone(),
                                                                Some(file.target.clone()),
                                                                file.display_path.clone(),
                                                            ));
                                                        }
                                                    }
                                                });
                                            ui.scroll().w_fill().max_h(150.0).children(|ui| {
                                                ui.text(file.content.clone())
                                                    .text_sm()
                                                    .mono()
                                                    .selectable();
                                            });
                                        });
                                    }
                                });
                            });
                        }
                    }
                    if let Some(result) = files_apply_result
                        .as_ref()
                        .filter(|item| item.plugin_id == id)
                    {
                        let changed = result.files.iter().filter(|file| file.changed).count();
                        let backups = result
                            .files
                            .iter()
                            .filter(|file| file.backup_created)
                            .count();
                        let message = if lang == Lang::Zh {
                            format!(
                                "已应用配置文件：更新 {} 个，新建备份 {} 个。",
                                changed, backups
                            )
                        } else {
                            format!(
                                "Config files applied: {changed} updated, {backups} backups created."
                            )
                        };
                        notice_auto(
                            ui,
                            lang,
                            Tone::Success,
                            Some(tr(lang, "最近一次配置应用", "Last config apply")),
                            &message,
                        );
                    }
                    if let Some(result) = files_restore_result
                        .as_ref()
                        .filter(|item| item.plugin_id == id)
                    {
                        let originals = result
                            .files
                            .iter()
                            .filter(|file| file.restored_original)
                            .count();
                        let removed = result.files.iter().filter(|file| file.removed_file).count();
                        let message = if lang == Lang::Zh {
                            format!(
                                "已恢复配置文件：还原原始文件 {} 个，移除插件生成文件 {} 个。",
                                originals, removed
                            )
                        } else {
                            format!(
                                "Config files restored: {originals} originals restored, {removed} plugin-created files removed."
                            )
                        };
                        notice_auto(
                            ui,
                            lang,
                            Tone::Success,
                            Some(tr(lang, "最近一次配置恢复", "Last config restore")),
                            &message,
                        );
                    }
                });
            }

            // Recent plugin logs.
            section_header(ui, tr(lang, "最近日志", "Recent logs"));
            group_surface(ui, |ui| {
                ui.row().w_fill().items_center().gap(6).children(|ui| {
                    ui.text(tr(lang, "插件输出", "Plugin output"))
                        .text_size(14.0)
                        .font_semibold()
                        .selectable();
                    info_tip(
                        ui,
                        tr(lang, "日志说明", "Log info"),
                        tr(
                            lang,
                            "读取该插件最近的标准输出/错误日志尾部，默认最多 64 KiB。",
                            "Reads the tail of the plugin's recent output/error log, 64 KiB by default.",
                        ),
                    );
                    ui.spacer();
                    let can_load = connected && !logs_loading && !loading;
                    if can_load {
                        if ui
                            .button(if logs_for_id == id {
                                tr(lang, "刷新日志", "Refresh logs")
                            } else {
                                tr(lang, "读取日志", "Load logs")
                            })
                            .outline()
                            .icon(IconName::FileText)
                            .loading(logs_loading)
                            .clicked()
                        {
                            logs_start = Some(id.clone());
                        }
                    } else if ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                        ui.button(if logs_for_id == id {
                            tr(lang, "刷新日志", "Refresh logs")
                        } else {
                            tr(lang, "读取日志", "Load logs")
                        })
                        .outline()
                        .icon(IconName::FileText)
                        .loading(logs_loading)
                        .disabled(true)
                        .clicked()
                    }) {}
                });
                if !logs_error.is_empty() {
                    notice_with_detail(
                        ui,
                        lang,
                        Tone::Danger,
                        Some(tr(lang, "日志读取失败", "Log read failed")),
                        &excerpt(&logs_error, SUMMARY_MAX_CHARS),
                        &logs_error,
                    );
                }
                if logs_loading {
                    ui.row().items_center().gap(8).children(|ui| {
                        loading_spinner(ui, self.animations_enabled());
                        ui.text(tr(lang, "正在读取日志...", "Loading logs..."))
                            .text_sm()
                            .muted()
                            .selectable();
                    });
                } else if logs_for_id == id {
                    if logs.trim().is_empty() {
                        ui.text(tr(lang, "暂无日志输出。", "No log output yet."))
                            .text_sm()
                            .muted()
                            .selectable();
                    } else {
                        ui.scroll().w_fill().max_h(220.0).children(|ui| {
                            ui.text(logs.clone()).text_sm().mono().selectable();
                        });
                    }
                } else {
                    ui.text(tr(
                        lang,
                        "点击“读取日志”查看最近输出。",
                        "Click “Load logs” to view recent output.",
                    ))
                    .text_sm()
                    .muted()
                    .selectable();
                }
            });
        }

        // Accelerated URL rewriter for enabled plugins declaring url.rewrites.
        section_header(ui, tr(lang, "加速链接转换", "Accelerated URL rewriter"));
        group_surface(ui, |ui| {
            ui.row()
                .w_fill()
                .items_center()
                .gap(6)
                .flex_wrap()
                .children(|ui| {
                    ui.text(tr(lang, "链接加速预览", "Accelerated link preview"))
                        .text_size(14.0)
                        .font_semibold()
                        .selectable();
                    info_tip(
                        ui,
                        tr(lang, "链接转换说明", "URL rewrite info"),
                        tr(
                            lang,
                            "调用已启用插件的链接重写能力，预演粘贴链接的加速地址；不会自动修改浏览器、系统下载或应用更新。",
                            "Runs enabled plugins' URL rewrite hooks to preview accelerated URLs for a pasted link; it never modifies the browser, system downloads or app updates automatically.",
                        ),
                    );
                });
            form_row(ui, |ui| {
                ui.column().gap(6).w_fill().min_w(240.0).children(|ui| {
                    field_label(ui, tr(lang, "原始链接", "Original URL"));
                    ui.text_input(&mut url_input)
                        .placeholder("https://github.com/owner/repo/archive/main.zip")
                        .aria_label(tr(lang, "原始链接", "Original URL"))
                        .mono()
                        .clearable()
                        .disabled(!connected)
                        .w_fill();
                });
                button_group(ui, |ui| {
                    let can_rewrite = connected
                        && !url_preview_loading
                        && !loading
                        && !url_input.trim().is_empty();
                    if can_rewrite {
                        if ui
                            .button(tr(lang, "转换链接", "Rewrite link"))
                            .primary()
                            .loading(url_preview_loading)
                            .clicked()
                        {
                            rewrite_start = true;
                        }
                    } else if ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                        ui.button(tr(lang, "转换链接", "Rewrite link"))
                            .primary()
                            .loading(url_preview_loading)
                            .disabled(true)
                            .clicked()
                    }) {
                    }
                });
            });
            if !url_preview_error.is_empty() {
                notice_with_detail(
                    ui,
                    lang,
                    Tone::Danger,
                    Some(tr(lang, "链接转换失败", "URL rewrite failed")),
                    &excerpt(&url_preview_error, SUMMARY_MAX_CHARS),
                    &url_preview_error,
                );
            }
            if url_preview_loading {
                ui.row().items_center().gap(8).children(|ui| {
                    loading_spinner(ui, self.animations_enabled());
                    ui.text(tr(lang, "正在转换链接...", "Rewriting link..."))
                        .text_sm()
                        .muted()
                        .selectable();
                });
            } else if let Some(preview) = url_preview.as_ref() {
                if preview.rewrites.is_empty() {
                    ui.text(tr(
                        lang,
                        "没有已启用插件为该链接提供加速地址。",
                        "No enabled plugin offers an accelerated URL for this link.",
                    ))
                    .text_sm()
                    .muted()
                    .selectable();
                } else {
                    for (index, rewrite) in preview.rewrites.iter().enumerate() {
                        if index > 0 {
                            ui.separator();
                        }
                        ui.row()
                            .w_fill()
                            .items_start()
                            .gap(10)
                            .flex_wrap()
                            .children(|ui| {
                                ui.column().w_fill().min_w(220.0).gap(2).children(|ui| {
                                    ui.row().items_center().gap(6).flex_wrap().children(|ui| {
                                        ui.text(rewrite.label.clone()).font_semibold().selectable();
                                        ui.text(rewrite.plugin_name.clone())
                                            .text_sm()
                                            .muted()
                                            .selectable();
                                    });
                                    if !rewrite.description.trim().is_empty() {
                                        ui.text(rewrite.description.clone())
                                            .text_sm()
                                            .muted()
                                            .selectable();
                                    }
                                    ui.text(rewrite.accelerated_url.clone())
                                        .text_sm()
                                        .mono()
                                        .selectable();
                                });
                                button_group(ui, |ui| {
                                    if ui
                                        .button(tr(lang, "复制", "Copy"))
                                        .outline()
                                        .icon(IconName::Copy)
                                        .clicked()
                                    {
                                        ui.copy_text(rewrite.accelerated_url.clone());
                                        url_copied = true;
                                    }
                                });
                            });
                    }
                }
            } else {
                ui.text(tr(
                    lang,
                    "粘贴链接后点击“转换链接”预览加速地址。",
                    "Paste a link and click “Rewrite link” to preview accelerated URLs.",
                ))
                .text_sm()
                .muted()
                .selectable();
            }
            ui.text(tr(
                lang,
                "加速地址会把请求交给对应的第三方前缀服务，请只使用可信前缀；本工具不会改写浏览器网页导航、系统下载或应用更新请求。",
                "Accelerated URLs send requests through the third-party prefix service; use only trusted prefixes. This tool does not rewrite browser page navigation, system downloads or app update requests.",
            ))
            .text_sm()
            .muted()
            .selectable();
        });

        // Trusted signing keys.
        section_header(ui, tr(lang, "签名信任密钥", "Trusted signing keys"));
        if !keys_error.is_empty() {
            notice_with_detail(
                ui,
                lang,
                Tone::Danger,
                Some(tr(lang, "信任密钥读取失败", "Trusted keys failed")),
                &excerpt(&keys_error, SUMMARY_MAX_CHARS),
                &keys_error,
            );
        }
        if !key_error.is_empty() {
            notice_with_detail(
                ui,
                lang,
                Tone::Danger,
                Some(tr(lang, "信任密钥操作失败", "Trusted key action failed")),
                &excerpt(&key_error, SUMMARY_MAX_CHARS),
                &key_error,
            );
        }
        group_surface(ui, |ui| {
            ui.row().items_center().gap(6).flex_wrap().children(|ui| {
                ui.text(tr(lang, "添加信任密钥", "Add trusted key"))
                    .text_size(14.0)
                    .font_semibold()
                    .selectable();
                info_tip(
                    ui,
                    tr(lang, "信任密钥说明", "Trusted key info"),
                    tr(
                        lang,
                        "用于验证签名插件的本地 Ed25519 公钥；仅接受标准 base64 编码的 32 字节原始公钥。",
                        "Local Ed25519 public keys used to verify signed plugins; only standard base64 raw 32-byte keys are accepted.",
                    ),
                );
            });
            form_row(ui, |ui| {
                ui.column().gap(6).w(170.0).children(|ui| {
                    field_label(ui, tr(lang, "密钥 ID", "Key ID"));
                    ui.text_input(&mut key_id_draft)
                        .placeholder("release-2026")
                        .aria_label(tr(lang, "密钥 ID", "Key ID"))
                        .mono()
                        .clearable()
                        .w_fill();
                });
                ui.column().gap(6).w_fill().min_w(240.0).children(|ui| {
                    field_label(ui, tr(lang, "公钥", "Public key"));
                    ui.text_input(&mut public_key_draft)
                        .placeholder(tr(lang, "base64（32 字节）", "base64 (32 bytes)"))
                        .aria_label(tr(lang, "公钥", "Public key"))
                        .mono()
                        .clearable()
                        .w_fill();
                });
                ui.column().gap(6).w(180.0).children(|ui| {
                    field_label(ui, tr(lang, "备注", "Comment"));
                    ui.text_input(&mut key_comment_draft)
                        .aria_label(tr(lang, "备注", "Comment"))
                        .clearable()
                        .w_fill();
                });
                button_group(ui, |ui| {
                    let can_trust = connected
                        && !key_trusting
                        && !key_id_draft.trim().is_empty()
                        && !public_key_draft.trim().is_empty();
                    if can_trust {
                        if ui
                            .button(tr(lang, "信任密钥", "Trust key"))
                            .primary()
                            .icon(IconName::Key)
                            .loading(key_trusting)
                            .clicked()
                        {
                            match (
                                validate_plugin_key_id(&key_id_draft),
                                validate_plugin_public_key(&public_key_draft),
                            ) {
                                (Ok(()), Ok(())) => {
                                    trust_start = Some((
                                        key_id_draft.trim().to_string(),
                                        public_key_draft.trim().to_string(),
                                        key_comment_draft.trim().to_string(),
                                    ));
                                }
                                (Err(error), _) | (_, Err(error)) => {
                                    key_error_next = Some(error);
                                }
                            }
                        }
                    } else if ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                        ui.button(tr(lang, "信任密钥", "Trust key"))
                            .primary()
                            .icon(IconName::Key)
                            .loading(key_trusting)
                            .disabled(true)
                            .clicked()
                    }) {
                    }
                });
            });
        });

        if keys_loading && !keys_loaded_once {
            loading_row(ui, lang, self.animations_enabled());
        } else if keys.is_empty() {
            if keys_loaded_once && keys_error.is_empty() {
                empty_state(
                    ui,
                    IconName::Key,
                    tr(lang, "尚未信任任何签名密钥", "No trusted keys yet"),
                    tr(
                        lang,
                        "在上方添加 Ed25519 公钥后，可验证签名插件。",
                        "Add an Ed25519 public key above to verify signed plugins.",
                    ),
                );
            }
        } else {
            group_surface(ui, |ui| {
                for (index, key) in keys.iter().enumerate() {
                    if index > 0 {
                        ui.separator();
                    }
                    ui.row()
                        .w_fill()
                        .items_start()
                        .gap(10)
                        .flex_wrap()
                        .children(|ui| {
                            ui.column().w_fill().min_w(220.0).gap(2).children(|ui| {
                                ui.row().items_center().gap(6).flex_wrap().children(|ui| {
                                    ui.text(key.key_id.clone())
                                        .font_semibold()
                                        .mono()
                                        .selectable();
                                    if !key.comment.trim().is_empty() {
                                        ui.text(key.comment.clone()).text_sm().muted().selectable();
                                    }
                                });
                                ui.text(key.public_key.clone())
                                    .text_sm()
                                    .mono()
                                    .muted()
                                    .truncate()
                                    .tooltip(key.public_key.clone())
                                    .selectable();
                                if !key.added_at.trim().is_empty() {
                                    ui.text(key.added_at.clone()).text_sm().muted().selectable();
                                }
                            });
                            button_group(ui, |ui| {
                                let busy = !untrust_busy_key.is_empty();
                                if ui
                                    .button(tr(lang, "取消信任", "Remove trust"))
                                    .outline()
                                    .icon(IconName::Trash)
                                    .loading(untrust_busy_key == key.key_id)
                                    .disabled(busy || !connected)
                                    .clicked()
                                {
                                    untrust_open = Some((key.key_id.clone(), key.comment.clone()));
                                }
                            });
                        });
                }
            });
        }

        self.plugins_ui.install_path = install_path;
        self.plugins_ui.config_draft = config_draft;
        self.plugins_ui.outbound = outbound;
        self.plugins_ui.url_input = url_input;
        if rewrite_start {
            self.plugins_start_preview_url_rewrite();
        }
        if url_copied {
            self.ok_toast("已复制加速链接", "Accelerated URL copied");
        }
        self.plugins_ui.key_id_draft = key_id_draft;
        self.plugins_ui.public_key_draft = public_key_draft;
        self.plugins_ui.key_comment_draft = key_comment_draft;
        if let Some(error) = config_error_next {
            self.plugins_ui.config_error = error;
        }
        if let Some(error) = key_error_next {
            self.plugins_ui.key_error = error;
        }
        if refresh_clicked {
            self.load_plugins();
        }
        if let Some(id) = select_id {
            self.plugins_select(&id);
        }
        if let Some(id) = enable_id {
            self.plugins_enable_start(id);
        }
        if let Some(id) = disable_id {
            self.plugins_disable_start(id);
        }
        if let Some((id, outbound)) = preview_start {
            self.plugins_start_preview(id, outbound);
        }
        if let Some(id) = preview_config_start {
            self.plugins_start_preview_config(id);
        }
        if let Some((id, config)) = config_save {
            self.plugins_configure_start(id, config);
        }
        if let Some(id) = logs_start {
            self.plugins_start_logs(id);
        }
        if let Some((key_id, public_key, comment)) = trust_start {
            self.plugins_trust_start(key_id, public_key, comment);
        }
        if let Some(source) = install_start {
            self.plugins_install_start(source);
        }
        if let Some((id, name)) = uninstall_open {
            self.plugins_ui.uninstall_error.clear();
            self.plugins_ui.uninstall_target = Some((id, name));
            ui.open_dialog(DIALOG_UNINSTALL);
        }
        if let Some((id, outbound)) = apply_open {
            self.plugins_ui.apply_error.clear();
            self.plugins_ui.apply_target = Some((id, outbound));
            ui.open_dialog(DIALOG_APPLY_RULES);
        }
        if let Some((key_id, comment)) = untrust_open {
            self.plugins_ui.key_error.clear();
            self.plugins_ui.untrust_target = Some((key_id, comment));
            ui.open_dialog(DIALOG_UNTRUST_KEY);
        }
        if let Some((id, name)) = apply_config_open {
            self.plugins_ui.files_action_error.clear();
            self.plugins_ui.files_apply_force = false;
            self.plugins_ui.files_apply_target = Some(PluginConfigDialogTarget {
                id,
                name,
                ..Default::default()
            });
            ui.open_dialog(DIALOG_APPLY_CONFIG);
        }
        if let Some((id, name, target, display)) = restore_config_open {
            self.plugins_ui.files_action_error.clear();
            self.plugins_ui.files_restore_force = false;
            self.plugins_ui.files_restore_target = Some(PluginConfigDialogTarget {
                id,
                name,
                target: target.unwrap_or_default(),
                display,
            });
            ui.open_dialog(DIALOG_RESTORE_CONFIG);
        }

        self.plugin_dialogs(ui);
    }

    fn plugin_dialogs(&mut self, ui: &mut Ui<'_>) {
        self.plugin_uninstall_dialog(ui);
        self.plugin_apply_dialog(ui);
        self.plugin_apply_config_dialog(ui);
        self.plugin_restore_config_dialog(ui);
        self.plugin_untrust_dialog(ui);
    }

    fn plugin_uninstall_dialog(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let Some(target) = self.plugins_ui.uninstall_target.clone() else {
            ui.close_dialog(DIALOG_UNINSTALL);
            return;
        };
        let busy = !self.plugins_ui.busy_id.is_empty();
        let error = self.plugins_ui.uninstall_error.clone();
        let mut cancel = false;
        let mut confirm = false;
        ui.open_dialog(DIALOG_UNINSTALL);
        let body = if lang == Lang::Zh {
            format!(
                "卸载插件“{}”（{}）？将停止进程并删除已安装文件；已合并到路由中的规则不会被自动移除。",
                target.1, target.0
            )
        } else {
            format!(
                "Uninstall “{}” ({})? Its process will be stopped and installed files removed; rules already merged into routing are not removed automatically.",
                target.1, target.0
            )
        };
        ui.with_theme(dialog_theme(&ui.theme()), |ui| {
            ui.dialog(DIALOG_UNINSTALL)
                .title(tr(lang, "卸载插件？", "Uninstall plugin?"))
                .children(|ui| {
                    ui.text(body).text_sm().selectable();
                    if !error.is_empty() {
                        notice_with_detail(
                            ui,
                            lang,
                            Tone::Danger,
                            Some(tr(lang, "卸载失败", "Uninstall failed")),
                            &excerpt(&error, SUMMARY_MAX_CHARS),
                            &error,
                        );
                    }
                    ui.row().w_fill().justify_end().gap(8).pt(6).children(|ui| {
                        if ui
                            .button(tr(lang, "取消", "Cancel"))
                            .outline()
                            .disabled(busy)
                            .clicked()
                        {
                            cancel = true;
                        }
                        if ui
                            .button(tr(lang, "确认卸载", "Uninstall"))
                            .danger()
                            .loading(busy)
                            .disabled(busy)
                            .clicked()
                        {
                            confirm = true;
                        }
                    });
                });
        });
        if ui.dialog_dismissed(DIALOG_UNINSTALL) {
            if !busy {
                self.plugins_ui.uninstall_target = None;
                self.plugins_ui.uninstall_error.clear();
            }
            return;
        }
        if cancel {
            self.plugins_ui.uninstall_target = None;
            self.plugins_ui.uninstall_error.clear();
        } else if confirm {
            self.plugins_uninstall_start(target.0);
        }
    }

    fn plugin_apply_dialog(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let Some(target) = self.plugins_ui.apply_target.clone() else {
            ui.close_dialog(DIALOG_APPLY_RULES);
            return;
        };
        let busy = self.plugins_ui.applying;
        let error = self.plugins_ui.apply_error.clone();
        let diff = self.plugins_ui.preview_diff;
        let mut cancel = false;
        let mut confirm = false;
        ui.open_dialog(DIALOG_APPLY_RULES);
        let body = if lang == Lang::Zh {
            format!(
                "将插件“{}”生成的规则合并到当前路由（出口：{}）：预计新增 {}，重复 {}，冲突 {}。重复规则会跳过，冲突时保留现有规则。",
                target.0, target.1, diff.add, diff.duplicate, diff.conflict
            )
        } else {
            format!(
                "Merge rules generated by “{}” into the current routing (outbound: {}): {} added, {} duplicate, {} conflict expected. Duplicates are skipped and conflicts keep existing rules.",
                target.0, target.1, diff.add, diff.duplicate, diff.conflict
            )
        };
        ui.with_theme(dialog_theme(&ui.theme()), |ui| {
            ui.dialog(DIALOG_APPLY_RULES)
                .title(tr(
                    lang,
                    "应用插件分流规则？",
                    "Apply plugin routing rules?",
                ))
                .children(|ui| {
                    ui.text(body).text_sm().selectable();
                    if !error.is_empty() {
                        notice_with_detail(
                            ui,
                            lang,
                            Tone::Danger,
                            Some(tr(lang, "规则合并失败", "Rule merge failed")),
                            &excerpt(&error, SUMMARY_MAX_CHARS),
                            &error,
                        );
                    }
                    ui.row().w_fill().justify_end().gap(8).pt(6).children(|ui| {
                        if ui
                            .button(tr(lang, "取消", "Cancel"))
                            .outline()
                            .disabled(busy)
                            .clicked()
                        {
                            cancel = true;
                        }
                        if ui
                            .button(tr(lang, "确认应用", "Apply rules"))
                            .primary()
                            .loading(busy)
                            .disabled(busy)
                            .clicked()
                        {
                            confirm = true;
                        }
                    });
                });
        });
        if ui.dialog_dismissed(DIALOG_APPLY_RULES) {
            if !busy {
                self.plugins_ui.apply_target = None;
                self.plugins_ui.apply_error.clear();
            }
            return;
        }
        if cancel {
            self.plugins_ui.apply_target = None;
            self.plugins_ui.apply_error.clear();
        } else if confirm {
            self.plugins_apply_start(target.0, target.1);
        }
    }

    fn plugin_apply_config_dialog(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let Some(target) = self.plugins_ui.files_apply_target.clone() else {
            ui.close_dialog(DIALOG_APPLY_CONFIG);
            return;
        };
        let busy = self.plugins_ui.files_applying;
        let error = self.plugins_ui.files_action_error.clone();
        let paths: Vec<String> = self
            .plugins_ui
            .files_preview
            .as_ref()
            .filter(|preview| {
                self.plugins_ui.files_for_id == target.id && preview.plugin_id == target.id
            })
            .map(|preview| {
                preview
                    .files
                    .iter()
                    .map(|file| file.display_path.clone())
                    .collect()
            })
            .unwrap_or_default();
        let mut force = self.plugins_ui.files_apply_force;
        let mut cancel = false;
        let mut confirm = false;
        ui.open_dialog(DIALOG_APPLY_CONFIG);
        let body = if lang == Lang::Zh {
            format!(
                "将把插件“{}”生成的配置写入以下用户配置文件：{}。已有文件会在首次应用前自动备份；之后可在插件页恢复。",
                target.name,
                if paths.is_empty() {
                    "（无）".to_string()
                } else {
                    paths.join("、")
                }
            )
        } else {
            format!(
                "Write config proposed by “{}” to these user config files: {}. Existing files are backed up before the first apply and can be restored later from the plugin page.",
                target.name,
                if paths.is_empty() {
                    "(none)".to_string()
                } else {
                    paths.join(", ")
                }
            )
        };
        ui.with_theme(dialog_theme(&ui.theme()), |ui| {
            ui.dialog(DIALOG_APPLY_CONFIG)
                .title(tr(lang, "应用插件配置文件？", "Apply plugin config files?"))
                .children(|ui| {
                    ui.text(body).text_sm().selectable();
                    ui.checkbox(
                        &mut force,
                        tr(
                            lang,
                            "强制覆盖插件上次应用后已被修改的配置文件",
                            "Overwrite config files modified since the plugin last applied them",
                        ),
                    )
                    .disabled(busy);
                    if !error.is_empty() {
                        notice_with_detail(
                            ui,
                            lang,
                            Tone::Danger,
                            Some(tr(lang, "配置文件应用失败", "Config apply failed")),
                            &excerpt(&error, SUMMARY_MAX_CHARS),
                            &error,
                        );
                    }
                    ui.row().w_fill().justify_end().gap(8).pt(6).children(|ui| {
                        if ui
                            .button(tr(lang, "取消", "Cancel"))
                            .outline()
                            .disabled(busy)
                            .clicked()
                        {
                            cancel = true;
                        }
                        if ui
                            .button(tr(lang, "确认应用", "Apply config"))
                            .primary()
                            .loading(busy)
                            .disabled(busy)
                            .clicked()
                        {
                            confirm = true;
                        }
                    });
                });
        });
        self.plugins_ui.files_apply_force = force;
        if ui.dialog_dismissed(DIALOG_APPLY_CONFIG) {
            if !busy {
                self.plugins_ui.files_apply_target = None;
                self.plugins_ui.files_apply_force = false;
                self.plugins_ui.files_action_error.clear();
            }
            return;
        }
        if cancel {
            self.plugins_ui.files_apply_target = None;
            self.plugins_ui.files_apply_force = false;
            self.plugins_ui.files_action_error.clear();
        } else if confirm && !busy {
            self.plugins_apply_config_start(target.id, force);
        }
    }

    fn plugin_restore_config_dialog(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let Some(target) = self.plugins_ui.files_restore_target.clone() else {
            ui.close_dialog(DIALOG_RESTORE_CONFIG);
            return;
        };
        let busy = self.plugins_ui.files_restoring;
        let error = self.plugins_ui.files_action_error.clone();
        let mut force = self.plugins_ui.files_restore_force;
        let mut cancel = false;
        let mut confirm = false;
        ui.open_dialog(DIALOG_RESTORE_CONFIG);
        let restoring_all = target.target.is_empty();
        let body = if lang == Lang::Zh {
            if restoring_all {
                format!(
                    "将恢复插件“{}”此前应用的全部配置文件：有原始备份的会还原为原内容，插件新建的文件会被移除。",
                    target.name
                )
            } else {
                format!(
                    "将恢复配置文件“{}”（插件“{}”）：有原始备份的会还原为原内容，插件新建的文件会被移除。",
                    target.display, target.name
                )
            }
        } else if restoring_all {
            format!(
                "Restore all config files previously applied by “{}”: files with an original backup are restored, and files created by the plugin are removed.",
                target.name
            )
        } else {
            format!(
                "Restore config file “{}” (plugin “{}”): if an original backup exists it is restored, otherwise the plugin-created file is removed.",
                target.display, target.name
            )
        };
        ui.with_theme(dialog_theme(&ui.theme()), |ui| {
            ui.dialog(DIALOG_RESTORE_CONFIG)
                .title(tr(
                    lang,
                    "恢复插件配置文件？",
                    "Restore plugin config files?",
                ))
                .children(|ui| {
                    ui.text(body).text_sm().selectable();
                    ui.checkbox(
                        &mut force,
                        tr(
                            lang,
                            "强制覆盖插件应用后被修改过的文件",
                            "Overwrite files modified after the plugin applied them",
                        ),
                    )
                    .disabled(busy);
                    if !error.is_empty() {
                        notice_with_detail(
                            ui,
                            lang,
                            Tone::Danger,
                            Some(tr(lang, "配置文件恢复失败", "Config restore failed")),
                            &excerpt(&error, SUMMARY_MAX_CHARS),
                            &error,
                        );
                    }
                    ui.row().w_fill().justify_end().gap(8).pt(6).children(|ui| {
                        if ui
                            .button(tr(lang, "取消", "Cancel"))
                            .outline()
                            .disabled(busy)
                            .clicked()
                        {
                            cancel = true;
                        }
                        if ui
                            .button(tr(lang, "确认恢复", "Restore config"))
                            .danger()
                            .loading(busy)
                            .disabled(busy)
                            .clicked()
                        {
                            confirm = true;
                        }
                    });
                });
        });
        self.plugins_ui.files_restore_force = force;
        if ui.dialog_dismissed(DIALOG_RESTORE_CONFIG) {
            if !busy {
                self.plugins_ui.files_restore_target = None;
                self.plugins_ui.files_restore_force = false;
                self.plugins_ui.files_action_error.clear();
            }
            return;
        }
        if cancel {
            self.plugins_ui.files_restore_target = None;
            self.plugins_ui.files_restore_force = false;
            self.plugins_ui.files_action_error.clear();
        } else if confirm && !busy {
            let target_filter = if restoring_all {
                None
            } else {
                Some(target.target)
            };
            self.plugins_restore_config_start(target.id, target_filter, force);
        }
    }

    fn plugin_untrust_dialog(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let Some(target) = self.plugins_ui.untrust_target.clone() else {
            ui.close_dialog(DIALOG_UNTRUST_KEY);
            return;
        };
        let busy = !self.plugins_ui.untrust_busy_key.is_empty();
        let error = self.plugins_ui.key_error.clone();
        let mut cancel = false;
        let mut confirm = false;
        ui.open_dialog(DIALOG_UNTRUST_KEY);
        let body = if lang == Lang::Zh {
            if target.1.trim().is_empty() {
                format!("取消信任密钥“{}”？之后无法再用它验证签名插件。", target.0)
            } else {
                format!(
                    "取消信任密钥“{}”（{}）？之后无法再用它验证签名插件。",
                    target.0, target.1
                )
            }
        } else if target.1.trim().is_empty() {
            format!(
                "Remove trust from key “{}”? Signed plugins can no longer be verified with it.",
                target.0
            )
        } else {
            format!(
                "Remove trust from key “{}” ({})? Signed plugins can no longer be verified with it.",
                target.0, target.1
            )
        };
        ui.with_theme(dialog_theme(&ui.theme()), |ui| {
            ui.dialog(DIALOG_UNTRUST_KEY)
                .title(tr(lang, "取消信任密钥？", "Remove trusted key?"))
                .children(|ui| {
                    ui.text(body).text_sm().selectable();
                    if !error.is_empty() {
                        notice_with_detail(
                            ui,
                            lang,
                            Tone::Danger,
                            Some(tr(lang, "操作失败", "Action failed")),
                            &excerpt(&error, SUMMARY_MAX_CHARS),
                            &error,
                        );
                    }
                    ui.row().w_fill().justify_end().gap(8).pt(6).children(|ui| {
                        if ui
                            .button(tr(lang, "取消", "Cancel"))
                            .outline()
                            .disabled(busy)
                            .clicked()
                        {
                            cancel = true;
                        }
                        if ui
                            .button(tr(lang, "取消信任", "Remove trust"))
                            .danger()
                            .loading(busy)
                            .disabled(busy)
                            .clicked()
                        {
                            confirm = true;
                        }
                    });
                });
        });
        if ui.dialog_dismissed(DIALOG_UNTRUST_KEY) {
            if !busy {
                self.plugins_ui.untrust_target = None;
                self.plugins_ui.key_error.clear();
            }
            return;
        }
        if cancel {
            self.plugins_ui.untrust_target = None;
            self.plugins_ui.key_error.clear();
        } else if confirm {
            self.plugins_untrust_start(target.0);
        }
    }
}
