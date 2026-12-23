//! `cpui::App` implementation: frame update loop, theme application and close handling.

use super::*;

impl UiApp {
    /// Applies a pending single-instance activation. Returns whether the main
    /// window should be shown and focused; an activation supersedes a pending
    /// hide-to-tray.
    pub(crate) fn apply_activation(&mut self, pending: bool) -> bool {
        if !pending {
            return false;
        }
        self.last_loaded_page = None;
        self.hide_pending = false;
        true
    }
}

/// Whether closing the main window hides it to the tray instead of exiting.
pub(crate) fn hides_to_tray_on_close(close_to_tray: bool, tray_available: bool) -> bool {
    close_to_tray && tray_available
}

impl App for UiApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.poll_messages();
        self.observe_window_frame(ui.window_focused());
        let visual = self.current_appearance_visual();
        let dark = visual.effective_dark(self.dark);
        let plan = DwmPlan::new(visual.material, dark, visual.accent_rgb);
        let plan_key = plan.key();
        if self.applied_dwm_key.as_deref() != Some(plan_key.as_str()) {
            let report = dwm::apply(ui, &plan);
            self.dwm_report = Some(report);
            self.applied_dwm_key = Some(plan_key);
        }
        dwm::enforce_borderless(ui);
        let effective_material = self
            .dwm_report
            .as_ref()
            .map(|report| report.effective)
            .unwrap_or(visual.material);
        let wallpaper_active = visual.has_wallpaper_layer();
        let theme_key = format!(
            "{:?}|{}|{}|{}",
            visual,
            dark,
            effective_material.as_str(),
            wallpaper_active
        );
        let mut theme_key = theme_key;
        theme_key.push_str(if self.animations_enabled() {
            "|animated"
        } else {
            "|static"
        });
        if self.applied_theme_key.as_deref() != Some(theme_key.as_str()) {
            ui.set_appearance(if dark {
                Appearance::Dark
            } else {
                Appearance::Light
            });
            let mut theme =
                appearance::build_theme(&visual, dark, effective_material, wallpaper_active);
            if !self.animations_enabled() {
                theme.motion = 0.0;
            }
            ui.set_theme(theme);
            self.applied_theme_key = Some(theme_key);
        }
        let (win_w, win_h) = ui.window_size();
        let scale_factor = ui.scale_factor();
        if wallpaper_active {
            let mut render_w = ((win_w.max(1.0) * scale_factor).round() as u32).max(1);
            let mut render_h = ((win_h.max(1.0) * scale_factor).round() as u32).max(1);
            let cap = (2560.0 / render_w as f32)
                .min(1600.0 / render_h as f32)
                .min(1.0);
            if cap < 1.0 {
                render_w = ((render_w as f32 * cap).round() as u32).max(1);
                render_h = ((render_h as f32 * cap).round() as u32).max(1);
            }
            let bg_key = visual.background_key(render_w, render_h, dark, effective_material);
            if self.background_cache_key.as_deref() != Some(bg_key.as_str()) {
                self.background_cache_key = Some(bg_key);
                match self.render_wallpaper_bitmap(&visual, render_w, render_h, dark, scale_factor)
                {
                    Ok((bitmap, notice)) => {
                        self.background_bitmap = Some(bitmap);
                        self.background_notice = notice;
                    }
                    Err(error) => {
                        self.background_bitmap = None;
                        self.background_notice = Some(error);
                    }
                }
            }
        } else if self.background_cache_key.is_some() {
            self.background_cache_key = None;
            self.background_bitmap = None;
            self.background_notice = None;
        }
        if self.applied_lang != Some(self.lang) {
            ui.set_locale(if self.lang == Lang::Zh {
                Locale::zh_cn()
            } else {
                Locale::en()
            });
            self.applied_lang = Some(self.lang);
        }
        if self.connected() && self.last_loaded_page != Some(self.page) {
            if self.last_loaded_page == Some(Page::Connections) && self.page != Page::Connections {
                self.connections_on_page_leave();
            }
            if self.last_loaded_page == Some(Page::Traffic) && self.page != Page::Traffic {
                self.traffic_on_page_leave();
            }
            if self.last_loaded_page == Some(Page::Dns) && self.page != Page::Dns {
                self.dns_records_on_page_leave();
            }
            if self.last_loaded_page == Some(Page::Overview) && self.page != Page::Overview {
                self.overview_on_page_leave();
            }
            self.last_loaded_page = Some(self.page);
            let page = self.page;
            self.load_page(page);
        }
        let wallpaper_bitmap = if wallpaper_active {
            self.background_bitmap.take()
        } else {
            None
        };
        let root_bg = if wallpaper_bitmap.is_some() {
            ui.theme().background.alpha(0.0)
        } else {
            ui.theme().background
        };
        let hairline = design::chrome_hairline(&ui.theme());
        ui.stack().fill().bg(root_bg).children(|ui| {
            if let Some(bitmap) = &wallpaper_bitmap {
                ui.image(bitmap)
                    .alt("LinkPilot wallpaper")
                    .size(win_w, win_h);
            }
            ui.column().size(win_w, win_h).children(|ui| {
                self.title_bar(ui);
                ui.column().w_fill().h(1.0).bg(hairline);
                ui.row().fill().children(|ui| {
                    self.sidebar(ui);
                    ui.column().w(1.0).h_fill().bg(hairline);
                    ui.column().fill().w_fill().children(|ui| {
                        ui.scroll()
                            .fill()
                            .p(design::CONTENT_PADDING)
                            .gap(design::CONTENT_GAP)
                            .children(|ui| {
                                ui.column()
                                    .w_fill()
                                    .gap(design::CONTENT_GAP)
                                    .children(|ui| {
                                        self.page_banner(ui);
                                        self.render_page(ui);
                                    });
                            });
                    });
                });
            });
        });
        if wallpaper_active {
            self.background_bitmap = wallpaper_bitmap;
        }
        self.render_toasts(ui);
    }

    fn update(&mut self, app: &mut AppControl<'_>) {
        self.observe_window_state(
            app.is_window_visible(Window::MAIN),
            app.is_window_minimized(Window::MAIN),
        );
        if !self.started {
            self.started = true;
            let waker = app.waker();
            self.waker = Some(waker.clone());
            if let Some(instance) = &self.instance {
                instance.wake_with(waker.clone());
            }
            self.spawn_backend(waker);
        }
        let pending = self
            .instance
            .as_ref()
            .is_some_and(|instance| instance.activations().count() > 0);
        if self.apply_activation(pending) && app.windows().contains(&Window::MAIN) {
            app.show_window(Window::MAIN);
            app.focus_window(Window::MAIN);
        }
        if !self.tray_tried {
            self.tray_tried = true;
            if let Some(icon) = tray_icon() {
                match Tray::new(APP_ID, &icon) {
                    Ok(tray) => {
                        tray.wake_with(app.waker());
                        tray.set_tooltip("LinkPilot");
                        tray.set_menu(&self.tray_menu());
                        self.tray_menu_sig = self.tray_signature();
                        self.tray = Some(tray);
                    }
                    Err(error) => {
                        self.tray_error = Some(format!("{error}"));
                    }
                }
            } else {
                self.tray_error = Some("tray icon could not be generated".into());
            }
        }
        if self.tray.is_some() && app.is_window_visible(Window::MAIN) {
            let signature = self.tray_signature();
            if signature != self.tray_menu_sig {
                self.tray_menu_sig = signature;
                if let Some(tray) = &self.tray {
                    tray.set_menu(&self.tray_menu());
                }
            }
        }
        let events: Vec<TrayEvent> = match &self.tray {
            Some(tray) => tray.events().collect(),
            None => Vec::new(),
        };
        let mut quit_now = false;
        for event in events {
            match event {
                TrayEvent::Clicked => {
                    self.hide_pending = false;
                    app.show_window(Window::MAIN);
                    app.focus_window(Window::MAIN);
                }
                TrayEvent::Menu(id) => match id.as_str() {
                    "show" => {
                        self.hide_pending = false;
                        app.show_window(Window::MAIN);
                        app.focus_window(Window::MAIN);
                    }
                    "start" => {
                        let mode = self
                            .engine
                            .as_ref()
                            .map(|engine| engine.mode.clone())
                            .filter(|mode| !mode.is_empty());
                        self.start_op(OpTag::EngineStart { mode });
                    }
                    "stop" => self.start_op(OpTag::EngineStop),
                    "quit" => {
                        quit_now = true;
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        if quit_now {
            self.quitting = true;
            self.shutdown_backend_sync();
            app.quit();
            return;
        }
        if self.hide_pending {
            self.hide_pending = false;
            app.hide_window(Window::MAIN);
            self.observe_window_state(false, false);
        }
        if app.windows().is_empty() {
            app.quit();
        }
    }

    fn close_requested(&mut self, window: Window) -> bool {
        if self.quitting || window != Window::MAIN {
            return true;
        }
        let close_to_tray = self
            .settings
            .as_ref()
            .map(|snapshot| snapshot.settings.close_to_tray)
            .unwrap_or(false);
        if hides_to_tray_on_close(close_to_tray, self.tray.is_some()) {
            self.hide_pending = true;
            // `close_requested` runs from a frame/close event; wake `update` so
            // the hide is carried out on this turn instead of waiting for the
            // next backend/tray message.
            if let Some(waker) = &self.waker {
                waker.wake();
            }
            return false;
        }
        true
    }
}
