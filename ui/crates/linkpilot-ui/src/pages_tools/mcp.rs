//! MCP page renderer and actions.

use super::*;

impl UiApp {
    pub(crate) fn page_mcp(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let page = self.page;
        page_header_with(ui, lang, page, |ui| {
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
        });

        let status = self.mcp_status.clone();
        let enabled = status
            .as_ref()
            .map(|status| status.enabled)
            .unwrap_or(false);

        // Local MCP server status and connection settings.
        group_surface(ui, |ui| {
            ui.row()
                .w_fill()
                .items_center()
                .gap(8)
                .flex_wrap()
                .children(|ui| {
                    ui.heading(tr(lang, "MCP 服务", "MCP server"));
                    if let Some(status) = &status {
                        status_text(
                            ui,
                            if status.enabled {
                                Tone::Success
                            } else {
                                Tone::Neutral
                            },
                            if status.enabled {
                                tr(lang, "已启用", "enabled")
                            } else {
                                tr(lang, "已停用", "disabled")
                            },
                        );
                        if status.enabled {
                            status_text(
                                ui,
                                if status.read_only {
                                    Tone::Accent
                                } else {
                                    Tone::Warning
                                },
                                if status.read_only {
                                    tr(lang, "只读", "read-only")
                                } else {
                                    tr(lang, "可写（写入需审批）", "writable (writes need approval)")
                                },
                            );
                        }
                    }
                    ui.spacer();
                    info_tip(
                        ui,
                        tr(lang, "MCP 服务说明", "About the MCP server"),
                        tr(
                            lang,
                            "接口仅监听本机回环地址，使用 Bearer 令牌鉴权；写入操作需在本页批准后才会执行。停用会清除令牌、端口与待审批操作，重新启用会生成新令牌并让旧连接失效。",
                            "The endpoint listens on loopback only and requires a Bearer token; write operations run only after approval on this page. Disabling clears the token, port and pending approvals; enabling again rotates the token and invalidates old connections.",
                        ),
                    );
                });
            if let Some(error) = self.mcp_err.clone() {
                alert_error(ui, lang, "MCP 服务错误", "MCP service error", &error);
            }
            match &status {
                Some(status) => {
                    if status.enabled && !status.url.is_empty() {
                        kv_mono(ui, tr(lang, "服务 URL", "Server URL"), status.url.clone());
                    }
                    if let Some(token) = self.mcp_token.clone() {
                        let config = serde_json::json!({
                            "mcpServers": {
                                "linkpilot": {
                                    "type": "http",
                                    "url": status.url,
                                    "headers": {
                                        "Authorization": format!("Bearer {}", token),
                                    },
                                },
                            },
                        });
                        let pretty = serde_json::to_string_pretty(&config).unwrap_or_default();
                        split_row(ui, |ui| {
                            ui.row()
                                .items_center()
                                .gap(6)
                                .flex_wrap()
                                .w_fill()
                                .children(|ui| {
                                    field_label(ui, tr(lang, "访问令牌", "Access token"));
                                    ui.text(token.clone()).text_sm().mono().muted().selectable();
                                });
                            button_group(ui, |ui| {
                                if ui
                                    .button(tr(lang, "复制连接配置", "Copy connection config"))
                                    .outline()
                                    .icon(IconName::Copy)
                                    .tooltip(tr(
                                        lang,
                                        "配置包含访问令牌，请勿发送给模型",
                                        "The configuration contains the access token; do not send it to a model",
                                    ))
                                    .clicked()
                                {
                                    ui.copy_text(pretty.clone());
                                    self.ok_toast("已复制连接配置", "Connection config copied");
                                }
                            });
                        });
                    }
                }
                None => {
                    if self.mcp_err.is_none() {
                        loading_row(ui, lang, self.animations_enabled());
                    }
                }
            }
            form_row(ui, |ui| {
                ui.column().gap(4).w(160.0).children(|ui| {
                    field_label(ui, tr(lang, "监听端口 (1024-65535)", "Port (1024-65535)"));
                    ui.text_input(&mut self.mcp_port)
                        .placeholder("17653")
                        .mono()
                        .clearable()
                        .disabled(enabled)
                        .w_fill();
                });
                let mut read_only = self.mcp_read_only;
                if ui
                    .checkbox(&mut read_only, tr(lang, "只读模式", "Read-only mode"))
                    .disabled(enabled)
                    .changed()
                {
                    self.mcp_read_only = read_only;
                }
                ui.spacer();
                let enable_clicked = if enabled {
                    ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                        ui.button(tr(lang, "启用 MCP", "Enable MCP"))
                            .primary()
                            .icon(IconName::Play)
                            .disabled(true)
                            .clicked()
                    })
                } else {
                    ui.button(tr(lang, "启用 MCP", "Enable MCP"))
                        .primary()
                        .icon(IconName::Play)
                        .clicked()
                };
                if enable_clicked {
                    match validate_mcp_port(&self.mcp_port) {
                        Ok(port) => {
                            self.mcp_err = None;
                            self.mcp_pending_err = None;
                            self.start_op(OpTag::McpEnable {
                                port,
                                read_only: self.mcp_read_only,
                            });
                        }
                        Err(error) => {
                            self.mcp_err = Some(error.clone());
                            self.toast_error(error);
                        }
                    }
                }
                let disable_clicked = if enabled {
                    ui.with_theme(danger_button_theme(&ui.theme()), |ui| {
                        ui.button(tr(lang, "停用 MCP", "Disable MCP"))
                            .danger()
                            .icon(IconName::Stop)
                            .clicked()
                    })
                } else {
                    ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                        ui.button(tr(lang, "停用 MCP", "Disable MCP"))
                            .icon(IconName::Stop)
                            .disabled(true)
                            .clicked()
                    })
                };
                if disable_clicked {
                    self.mcp_err = None;
                    self.start_op(OpTag::McpDisable);
                }
            });
        });

        // Pending MCP write approvals.
        group_surface(ui, |ui| {
            let pending = self.mcp_pending.clone();
            ui.row()
                .w_fill()
                .items_center()
                .gap(8)
                .flex_wrap()
                .children(|ui| {
                    ui.heading(tr(lang, "待审批写入", "Pending approvals"));
                    if self.mcp_pending_loaded {
                        meta_pair(
                            ui,
                            tr(lang, "待处理", "Pending"),
                            &pending.len().to_string(),
                        );
                    }
                    ui.spacer();
                    if ui
                        .button(tr(lang, "刷新审批", "Refresh approvals"))
                        .ghost()
                        .icon(IconName::Refresh)
                        .clicked()
                    {
                        self.mcp_pending_err = None;
                        self.start_op(OpTag::McpPending);
                    }
                });
            if let Some(error) = self.mcp_pending_err.clone() {
                alert_error(
                    ui,
                    lang,
                    "待审批列表错误",
                    "Pending approvals error",
                    &error,
                );
            }
            if !self.mcp_pending_loaded && self.mcp_pending_err.is_none() {
                loading_row(ui, lang, self.animations_enabled());
            } else if pending.is_empty() {
                empty_state(
                    ui,
                    IconName::ShieldCheck,
                    tr(lang, "没有待审批写入", "No pending write approvals"),
                    tr(
                        lang,
                        "MCP 客户端发起的写入操作会出现在这里，确认后才会执行。",
                        "Write operations requested by MCP clients appear here and run only after you approve them.",
                    ),
                );
            } else {
                for (index, approval) in pending.iter().enumerate() {
                    if index > 0 {
                        ui.separator();
                    }
                    ui.column().w_fill().gap(4).children(|ui| {
                        let summary =
                            summarize_mcp_arguments(&approval.arguments, MCP_ARGUMENTS_SUMMARY_MAX);
                        let description = approval.description.trim().to_string();
                        ui.row()
                            .w_fill()
                            .items_center()
                            .gap(8)
                            .flex_wrap()
                            .children(|ui| {
                                ui.text(approval.tool.clone())
                                    .text_sm()
                                    .mono()
                                    .font_medium()
                                    .selectable();
                                ui.text(format_mcp_timestamp(&approval.at))
                                    .text_sm()
                                    .muted()
                                    .selectable();
                                ui.spacer();
                                button_group(ui, |ui| {
                                    if ui
                                        .button(tr(lang, "允许", "Approve"))
                                        .primary()
                                        .icon(IconName::Check)
                                        .clicked()
                                    {
                                        self.mcp_pending_err = None;
                                        self.start_op(OpTag::McpDecide {
                                            id: approval.id.clone(),
                                            allow: true,
                                        });
                                    }
                                    let deny_clicked =
                                        ui.with_theme(danger_button_theme(&ui.theme()), |ui| {
                                            ui.button(tr(lang, "拒绝", "Deny"))
                                                .danger()
                                                .icon(IconName::Close)
                                                .clicked()
                                        });
                                    if deny_clicked {
                                        self.mcp_pending_err = None;
                                        self.start_op(OpTag::McpDecide {
                                            id: approval.id.clone(),
                                            allow: false,
                                        });
                                    }
                                });
                            });
                        if description.is_empty() {
                            ui.text(summary.clone())
                                .text_sm()
                                .mono()
                                .muted()
                                .selectable();
                        } else {
                            ui.text(summary.clone())
                                .text_sm()
                                .mono()
                                .muted()
                                .selectable()
                                .tooltip(description.clone());
                        }
                        ui.collapsible(tr(lang, "查看详细参数与说明", "View arguments & details"))
                            .children(|ui| {
                                if !description.is_empty() {
                                    ui.text(description.clone()).text_sm().selectable();
                                }
                                let arguments = if approval.arguments.trim().is_empty() {
                                    "{}".to_string()
                                } else {
                                    approval.arguments.clone()
                                };
                                ui.text(arguments).text_sm().mono().muted().selectable();
                            });
                    });
                }
            }
        });
    }
}
