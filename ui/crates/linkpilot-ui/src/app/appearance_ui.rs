//! Appearance form synchronization, preview rendering and queued save starts.

use super::*;

impl UiApp {
    pub(crate) fn sync_appearance_form_from_base(&mut self) {
        let (preset, material, panel, accent, custom, background) =
            appearance_form_from_base(&self.appearance_base);
        self.appearance_preset = preset;
        self.appearance_material = material;
        self.appearance_panel_material = panel;
        self.appearance_accent = accent;
        self.appearance_custom_accent = custom;
        self.appearance_background = background;
    }

    pub(crate) fn refresh_appearance_preview(&mut self) {
        self.appearance_preview = appearance_preview_bitmap(&self.appearance_base);
    }

    pub(crate) fn current_appearance_visual(&mut self) -> Rc<AppearanceVisual> {
        let sha = self
            .appearance
            .as_ref()
            .and_then(|doc| doc.background_sha256.clone());
        if let Some((base, cached_sha, visual)) = &self.appearance_visual_cache {
            if *base == self.appearance_base && *cached_sha == sha {
                return Rc::clone(visual);
            }
        }
        let visual = Rc::new(AppearanceVisual::from_value(
            &self.appearance_base,
            sha.as_deref(),
        ));
        self.appearance_visual_cache =
            Some((self.appearance_base.clone(), sha, Rc::clone(&visual)));
        visual
    }

    pub(crate) fn clear_appearance_render_cache(&mut self) {
        self.applied_theme_key = None;
        self.applied_dwm_key = None;
        self.dwm_report = None;
        self.background_cache_key = None;
        self.background_bitmap = None;
        self.background_notice = None;
    }

    /// Renders the full-window wallpaper once per visual/size change. Returns
    /// `(bitmap, notice)` where notice explains a local-file decode fallback.
    pub(crate) fn render_wallpaper_bitmap(
        &self,
        visual: &AppearanceVisual,
        width: u32,
        height: u32,
        dark: bool,
        scale_factor: f32,
    ) -> Result<(Bitmap, Option<String>), String> {
        let mut notice = None;
        let pixels = match visual.background_source {
            BackgroundSource::Local => {
                let data_url = self
                    .appearance_base
                    .get("localBackgroundUrl")
                    .and_then(Value::as_str)
                    .filter(|url| url.trim_start().starts_with("data:"));
                let bytes = if let Some(path) = visual.wallpaper_path.as_deref() {
                    match appearance::read_local_wallpaper_file(path) {
                        Ok(Some(bytes)) => Some(bytes),
                        Ok(None) => None,
                        Err(error) => {
                            notice = Some(error);
                            None
                        }
                    }
                } else if let Some(url) = data_url {
                    match appearance::decode_data_url_bytes(url) {
                        Ok(bytes) => Some(bytes),
                        Err(error) => {
                            notice = Some(error);
                            None
                        }
                    }
                } else {
                    None
                };
                match bytes {
                    Some(bytes) => match appearance::decode_image(&bytes) {
                        Ok(decoded) => appearance::render_wallpaper(
                            &decoded,
                            width,
                            height,
                            visual,
                            dark,
                            scale_factor,
                        ),
                        Err(error) => {
                            notice = Some(format!(
                                "{error}；已改用程序化背景回退 / using procedural fallback"
                            ));
                            appearance::procedural_wallpaper(visual, width, height, dark)
                        }
                    },
                    None => {
                        if notice.is_none() {
                            notice = Some(
                                "未找到本地壁纸文件，已使用程序化背景回退 / local wallpaper file missing; using procedural fallback"
                                    .into(),
                            );
                        }
                        appearance::procedural_wallpaper(visual, width, height, dark)
                    }
                }
            }
            _ => appearance::procedural_wallpaper(visual, width, height, dark),
        };
        let bitmap = Bitmap::from_rgba(width, height, pixels)
            .ok_or_else(|| "无法创建壁纸位图 / could not create wallpaper bitmap".to_string())?;
        Ok((bitmap, notice))
    }

    pub(crate) fn apply_appearance_payload(&mut self, payload: &str) -> Result<(), String> {
        let (version, settings, background_file, background_sha256) = if payload.trim().is_empty() {
            (1, json!({}), None, None)
        } else {
            let parsed: Value = serde_json::from_str(payload)
                .map_err(|error| format!("appearance payload: {error}"))?;
            match parsed {
                Value::Object(map)
                    if map.get("settings").map(Value::is_object).unwrap_or(false)
                        && map.get("version").and_then(Value::as_i64).is_some() =>
                {
                    (
                        map.get("version").and_then(Value::as_i64).unwrap_or(1) as i32,
                        map.get("settings").cloned().unwrap_or_else(|| json!({})),
                        map.get("background_file")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        map.get("background_sha256")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                    )
                }
                other => (1, other, None, None),
            }
        };
        let base = if settings.is_object() {
            settings.clone()
        } else {
            json!({})
        };
        self.appearance_editor =
            serde_json::to_string_pretty(&base).unwrap_or_else(|_| base.to_string());
        self.appearance_editor_dirty = false;
        self.appearance_dirty = false;
        self.appearance_local_error = None;
        self.appearance = Some(AppearanceDocument {
            version,
            settings,
            background_file,
            background_sha256,
        });
        self.appearance_base = base;
        self.clear_appearance_render_cache();
        self.sync_appearance_form_from_base();
        self.refresh_appearance_preview();
        Ok(())
    }

    pub(crate) fn begin_settings_save(&mut self) {
        if let Err(error) = self.sync_settings_texts_to_draft() {
            self.toast_error(error);
            return;
        }
        let Some(snapshot) = self.settings.clone() else {
            self.toast_error("settings snapshot is not loaded");
            return;
        };
        let Some(draft) = self.settings_draft.clone() else {
            return;
        };
        let fields = settings_dirty_fields(&snapshot.settings, &draft);
        if fields.is_empty() {
            self.info_toast("没有需要保存的更改", "No unsaved settings changes");
            return;
        }
        if self.queue.submit("settings").is_some() {
            self.start_queued_save("settings");
        } else {
            self.info_toast("已排队保存设置", "Settings save queued");
        }
    }

    pub(crate) fn begin_appearance_save(&mut self) {
        if self
            .appearance_base
            .as_object()
            .map(|map| map.is_empty())
            .unwrap_or(true)
        {
            self.toast_error("appearance payload must be a non-empty JSON object");
            return;
        }
        if self.queue.submit("appearance").is_some() {
            self.start_queued_save("appearance");
        } else {
            self.info_toast("已排队保存外观", "Appearance save queued");
        }
    }

    pub(crate) fn skip_queued_key(&mut self) {
        if let Some(next) = self.queue.complete() {
            self.start_queued_save(&next);
        }
    }

    pub(crate) fn start_queued_save(&mut self, key: &str) {
        let tag = match key {
            "settings" => {
                if let Err(error) = self.sync_settings_texts_to_draft() {
                    self.toast_error(error);
                    self.skip_queued_key();
                    return;
                }
                let Some(snapshot) = self.settings.clone() else {
                    self.skip_queued_key();
                    return;
                };
                let Some(draft) = self.settings_draft.clone() else {
                    self.skip_queued_key();
                    return;
                };
                let fields = settings_dirty_fields(&snapshot.settings, &draft);
                if fields.is_empty() {
                    self.skip_queued_key();
                    return;
                }
                OpTag::SettingsUpdate {
                    settings: draft,
                    fields: fields.into_iter().map(String::from).collect(),
                }
            }
            "appearance" => {
                if self
                    .appearance_base
                    .as_object()
                    .map(|map| map.is_empty())
                    .unwrap_or(true)
                {
                    self.toast_error("appearance payload must be a non-empty JSON object");
                    self.skip_queued_key();
                    return;
                }
                let payload =
                    serde_json::to_string(&self.appearance_base).unwrap_or_else(|_| "{}".into());
                OpTag::AppearanceUpdate { payload }
            }
            _ => {
                self.skip_queued_key();
                return;
            }
        };
        self.start_op(tag);
    }
}
