//! Custom title bar, grouped sidebar, page banner and toast overlays.

use super::*;

impl UiApp {
    pub(crate) fn title_bar(&mut self, ui: &mut Ui<'_>) {
        let maximized = ui.window_maximized();
        let lang = self.lang;
        let chrome = design::sidebar_theme(&ui.theme());
        let icon_button = |ui: &mut Ui<'_>, icon: IconName, label: &str, tooltip: &str| -> bool {
            ui.button(label)
                .icon(icon)
                .icon_only()
                .w(design::TITLE_BAR_BUTTON)
                .ghost()
                .tab_stop(false)
                .tooltip(tooltip)
                .aria_label(label)
                .clicked()
        };
        ui.row()
            .w_fill()
            .h(design::TITLE_BAR_HEIGHT)
            .px(12)
            .gap(8)
            .items_center()
            .bg(chrome.surface)
            .drag_window()
            .children(|ui| {
                // Subtle brand mark + product name; the current page name is
                // intentionally left to the page header only.
                ui.row()
                    .w(22)
                    .h(22)
                    .items_center()
                    .justify_center()
                    .rounded(6)
                    .bg(chrome.accent)
                    .children(|ui| {
                        ui.text("L")
                            .font_bold()
                            .text_size(12.0)
                            .text_color(chrome.accent_foreground);
                    });
                ui.text("LinkPilot")
                    .font_semibold()
                    .text_size(13.0)
                    .text_color(chrome.foreground);
                let (status, status_tone, status_color) = if self.connected() {
                    (
                        connected_status_text(lang).to_string(),
                        Tone::Success,
                        chrome.success,
                    )
                } else if self.backend_closed.is_some() {
                    (
                        tr(lang, "后端已退出", "backend exited").to_string(),
                        Tone::Danger,
                        chrome.danger,
                    )
                } else if self.backend_error.is_some() {
                    (
                        tr(lang, "后端不可用", "backend unavailable").to_string(),
                        Tone::Danger,
                        chrome.danger,
                    )
                } else {
                    (
                        tr(lang, "启动中", "starting").to_string(),
                        Tone::Warning,
                        chrome.warning,
                    )
                };
                let _ = status_tone;
                ui.row()
                    .h(22)
                    .px(8)
                    .items_center()
                    .gap(5)
                    .rounded_full()
                    .bg(status_color.alpha(if chrome.is_dark() { 0.16 } else { 0.10 }))
                    .children(|ui| {
                        ui.column().w(6).h(6).rounded_full().bg(status_color);
                        ui.text(status)
                            .text_size(11.0)
                            .font_medium()
                            .text_color(chrome.foreground);
                    });
                ui.spacer();
                if self.mutating > 0 {
                    ui.row()
                        .h(22)
                        .px(8)
                        .items_center()
                        .gap(5)
                        .rounded_full()
                        .bg(chrome.warning.alpha(0.12))
                        .children(|ui| {
                            ui.column().w(6).h(6).rounded_full().bg(chrome.warning);
                            ui.text(tr(lang, "写入中…", "writing…"))
                                .text_size(11.0)
                                .text_color(chrome.foreground);
                        });
                }
                let toggle_label = tr(lang, "切换侧边栏", "Toggle sidebar");
                if icon_button(
                    ui,
                    if self.compact_nav {
                        IconName::Sidebar
                    } else {
                        IconName::SidebarCollapsed
                    },
                    toggle_label,
                    toggle_label,
                ) {
                    self.compact_nav = !self.compact_nav;
                }
                let refresh_label = tr(lang, "刷新", "Refresh");
                if icon_button(ui, IconName::Refresh, refresh_label, refresh_label) {
                    self.refresh_all();
                    self.load_page(self.page);
                }
                if ui
                    .button(if lang == Lang::Zh { "EN" } else { "中" })
                    .ghost()
                    .tab_stop(false)
                    .tooltip(tr(lang, "切换语言", "Switch language"))
                    .aria_label(tr(lang, "切换语言", "Switch language"))
                    .clicked()
                {
                    self.lang = lang.toggle();
                    self.lang_user_set = true;
                }
                let theme_icon = if self.dark {
                    IconName::Sun
                } else {
                    IconName::Moon
                };
                let theme_label = tr(lang, "切换明暗主题", "Toggle light/dark");
                if icon_button(ui, theme_icon, theme_label, theme_label) {
                    self.dark = !self.dark;
                }
                // A short vertical hairline separates the page toolbar from
                // the window controls instead of a full-width rule.
                ui.column()
                    .w(1)
                    .h(18)
                    .rounded_full()
                    .bg(design::chrome_hairline(&chrome));
                let minimize_label = tr(lang, "最小化", "Minimize");
                if icon_button(ui, IconName::Minus, minimize_label, minimize_label) {
                    ui.minimize_window();
                }
                let max_label = if maximized {
                    tr(lang, "还原", "Restore")
                } else {
                    tr(lang, "最大化", "Maximize")
                };
                let max_button = ui
                    .button(max_label)
                    .icon(if maximized {
                        IconName::WindowRestore
                    } else {
                        IconName::WindowMaximize
                    })
                    .icon_only()
                    .w(design::TITLE_BAR_BUTTON)
                    .ghost()
                    .tab_stop(false)
                    .maximize_button()
                    .tooltip(max_label)
                    .aria_label(max_label);
                if max_button.clicked() {
                    ui.set_window_maximized(!maximized);
                }
                let close_label = tr(lang, "关闭", "Close");
                if icon_button(ui, IconName::Close, close_label, close_label) {
                    self.hide_pending = false;
                    ui.request_close();
                }
            });
    }

    pub(crate) fn sidebar(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let width = if self.compact_nav {
            design::SIDEBAR_COMPACT_WIDTH
        } else {
            design::SIDEBAR_WIDTH
        };
        let mut target = self.page;
        let chrome = design::sidebar_theme(&ui.theme());
        ui.with_theme(chrome, |ui| {
            ui.column()
                .w(width)
                .h_fill()
                .p(design::SIDEBAR_PADDING)
                .gap(2)
                .bg_surface()
                .children(|ui| {
                    if self.compact_nav {
                        let t = ui.theme();
                        for page in Page::ALL {
                            let selected = page == self.page;
                            ui.container(
                                Style::column()
                                    .w_fill()
                                    .items_center()
                                    .rounded(t.radius_sm)
                                    .bg(if selected {
                                        t.accent
                                            .mix(t.surface, if t.is_dark() { 0.72 } else { 0.84 })
                                    } else {
                                        Color::hex(0).alpha(0.0)
                                    }),
                            )
                            .children(|ui| {
                                let button = ui
                                    .button("")
                                    .icon(page.icon())
                                    .icon_only()
                                    .ghost()
                                    .w_fill()
                                    .tab_stop(true)
                                    .tooltip(page.nav_label(lang))
                                    .aria_label(page.nav_label(lang));
                                if button.clicked() && target != page {
                                    target = page;
                                }
                            });
                        }
                    } else {
                        ui.sidebar_label(tr(lang, "工作台", "Workspace"));
                        for page in [
                            Page::Overview,
                            Page::Connections,
                            Page::Blocked,
                            Page::Routing,
                            Page::RuleSets,
                        ] {
                            let item = ui
                                .sidebar_item(&mut target, page, page.label(lang))
                                .icon(page.icon());
                            if page == Page::Blocked {
                                if let Some(snapshot) = &self.blocked {
                                    if !snapshot.entries.is_empty() {
                                        item.badge(snapshot.entries.len());
                                    }
                                }
                            }
                        }
                        ui.sidebar_label(tr(lang, "网络与工具", "Network & Tools"));
                        for page in [
                            Page::Dns,
                            Page::Diagnostics,
                            Page::Health,
                            Page::Mtu,
                            Page::Mcp,
                        ] {
                            ui.sidebar_item(&mut target, page, page.nav_label(lang))
                                .icon(page.icon());
                        }
                        ui.sidebar_label(tr(lang, "应用", "Application"));
                        for page in [Page::Settings, Page::Appearance, Page::About] {
                            ui.sidebar_item(&mut target, page, page.label(lang))
                                .icon(page.icon());
                        }
                    }
                    ui.spacer();
                    ui.separator();
                    if self.compact_nav {
                        let t = ui.theme();
                        ui.row()
                            .w_fill()
                            .h(30)
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .bg(t
                                .accent
                                .mix(t.surface, if t.is_dark() { 0.72 } else { 0.84 }))
                            .children(|ui| {
                                ui.text("L").font_bold().text_color(t.accent);
                            });
                    } else {
                        let phase = self.engine_phase().to_string();
                        let t = ui.theme();
                        let (phase_color, phase_tone) = if phase == "running" {
                            (t.success, Tone::Success)
                        } else if phase == "starting" || phase == "stopping" {
                            (t.warning, Tone::Warning)
                        } else {
                            (t.muted_foreground, Tone::Neutral)
                        };
                        ui.column().w_fill().p(8).gap(3).children(|ui| {
                            ui.row().w_fill().items_center().gap(6).children(|ui| {
                                design::status_dot(ui, phase_tone);
                                ui.text(format!("{}: {phase}", tr(lang, "引擎", "Engine")))
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(phase_color)
                                    .truncate();
                            });
                            if let Some(handshake) = &self.handshake {
                                ui.text(format!("PID {}", handshake.pid))
                                    .text_sm()
                                    .mono()
                                    .muted();
                            } else {
                                ui.text(tr(lang, "等待后端…", "Waiting for backend…"))
                                    .text_sm()
                                    .muted();
                            }
                        });
                    }
                });
        });
        if target != self.page {
            match self.page {
                Page::Overview => self.overview_on_page_leave(),
                Page::Connections => self.connections_on_page_leave(),
                Page::Dns => self.dns_records_on_page_leave(),
                _ => {}
            }
            self.page = target;
            self.last_loaded_page = None;
        }
    }

    pub(crate) fn page_banner(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let animate = self.animations_enabled();
        if let Some(error) = self.backend_error.clone() {
            design::notice(
                ui,
                Tone::Danger,
                Some(tr(lang, "无法启动后端", "Backend failed to start")),
                &error,
            );
            if let Some(searched) = &self.backend_not_found {
                design::notice(
                    ui,
                    Tone::Warning,
                    Some(tr(lang, "缺少后端可执行文件", "Backend executable missing")),
                    &backend_not_found_hint(lang, searched),
                );
            }
            if ui.button(tr(lang, "重试连接", "Retry")).primary().clicked() {
                if let Some(waker) = self.waker.clone() {
                    self.reset_backend_state();
                    self.spawn_backend(waker);
                } else {
                    self.restart_backend();
                }
            }
            return;
        }
        if let Some(closed) = self.backend_closed.clone() {
            design::notice(
                ui,
                Tone::Danger,
                Some(tr(lang, "后端连接已断开", "Backend connection closed")),
                &closed,
            );
            if ui
                .button(tr(lang, "重新启动后端", "Restart backend"))
                .primary()
                .clicked()
            {
                self.restart_backend();
            }
            return;
        }
        if !self.connected() {
            ui.row().w_fill().gap(8).items_center().p(4).children(|ui| {
                design::loading_spinner(ui, animate);
                ui.text(tr(lang, "正在连接后端…", "Connecting to backend…"))
                    .text_sm()
                    .muted();
            });
            return;
        }
        if let Some(error) = self.instance_error.clone() {
            design::notice(
                ui,
                Tone::Warning,
                Some(tr(lang, "单实例初始化失败", "Single-instance setup failed")),
                &error,
            );
        }
        if let Some(error) = self.last_error.clone() {
            design::notice(
                ui,
                Tone::Warning,
                Some(tr(lang, "最近一次错误", "Last error")),
                &error,
            );
        }
    }

    pub(crate) fn render_toasts(&mut self, ui: &mut Ui<'_>) {
        if self.toasts.is_empty() {
            return;
        }
        ui.set_toast_position(cpui::ToastPosition::BottomRight);
        let toasts = std::mem::take(&mut self.toasts);
        for (index, (message, kind)) in toasts.into_iter().enumerate().rev() {
            let toast = ui
                .toast(message.clone())
                .key(("linkpilot-toast", index, message))
                .duration(Duration::from_millis(4200));
            match kind {
                ToastKind::Success => {
                    toast.success();
                }
                ToastKind::Warning => {
                    toast.warning();
                }
                ToastKind::Error => {
                    toast.danger();
                }
            }
        }
    }
}
