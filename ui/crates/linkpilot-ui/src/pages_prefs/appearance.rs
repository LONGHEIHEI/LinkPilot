//! Appearance page state/actions and renderer.

use cpui::{IconName, Tone, Ui};
use linkpilot_ipc::validate_path;
use serde_json::Value;

use crate::appearance::AppearanceVisual;
use crate::design::*;
use crate::dwm::WindowMaterial;
use crate::pages::{alert_error, field_label, loading_row};
use crate::util::*;
use crate::{
    appearance_form_from_base, appearance_preview_bitmap, apply_appearance_form_to_base, LoadKind,
    OpTag, UiApp,
};

use super::appearance_validation::{
    appearance_panel_blur, appearance_panel_opacity, appearance_preset_fields, apply_form_edit,
    pretty_appearance_json, set_appearance_number, validate_appearance_base,
    validate_appearance_json, validate_hex_color, ALLOWED_ACCENTS, ALLOWED_BACKGROUNDS,
    ALLOWED_MATERIALS, ALLOWED_PANEL_MATERIALS, ALLOWED_PRESETS, APPEARANCE_ACCENT_OPTIONS,
    APPEARANCE_BACKGROUND_OPTIONS, APPEARANCE_MATERIAL_OPTIONS, APPEARANCE_PANEL_OPTIONS,
    APPEARANCE_PRESET_OPTIONS,
};
use super::validation::select_options;

// ---------------------------------------------------------------------------
// Appearance page
// ---------------------------------------------------------------------------

enum AppearanceAction {
    Reload,
    Save,
    ImportWallpaper { path: String, payload: String },
}

impl UiApp {
    pub(crate) fn page_appearance(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let page = self.page;
        let loading = self.appearance.is_none()
            && self
                .appearance_base
                .as_object()
                .map(|map| map.is_empty())
                .unwrap_or(true);
        if loading {
            page_header_with(ui, lang, page, |ui| {
                if ui
                    .button(tr(lang, "重新读取", "Retry"))
                    .ghost()
                    .icon(IconName::Refresh)
                    .clicked()
                {
                    self.start_load(LoadKind::Appearance);
                }
            });
            if let Some(error) = self.appearance_err.clone() {
                alert_error(
                    ui,
                    lang,
                    "外观读取失败",
                    "Appearance failed to load",
                    &error,
                );
            } else {
                loading_row(ui, lang);
            }
            return;
        }

        let document = self.appearance.clone();
        let dwm_report = self.dwm_report.clone();
        let background_notice = self.background_notice.clone();
        let has_stored_background = document
            .as_ref()
            .and_then(|doc| doc.background_file.as_deref())
            .map(|file| !file.is_empty())
            .unwrap_or(false)
            || document
                .as_ref()
                .and_then(|doc| doc.background_sha256.as_deref())
                .map(|digest| !digest.is_empty())
                .unwrap_or(false);

        let original_base = self.appearance_base.clone();
        let original_url = original_base
            .get("localBackgroundUrl")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let original_path = original_base
            .get("localBackgroundPath")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let mut base = original_base.clone();
        let mut preset = self.appearance_preset.clone();
        let mut material = self.appearance_material.clone();
        let mut panel_material = self.appearance_panel_material.clone();
        let mut accent = self.appearance_accent.clone();
        let mut custom_accent = self.appearance_custom_accent.clone();
        let mut background = self.appearance_background.clone();
        let mut editor = self.appearance_editor.clone();
        let mut editor_dirty = self.appearance_editor_dirty;
        let mut dirty = self.appearance_dirty;
        let mut local_error = self.appearance_local_error.clone();
        let mut wallpaper_path = self.appearance_wallpaper_path.clone();
        let mut actions: Vec<AppearanceAction> = Vec::new();

        if let Some(doc) = &document {
            if doc
                .settings
                .as_object()
                .map(|map| map.is_empty())
                .unwrap_or(true)
                && base.as_object().map(|map| map.is_empty()).unwrap_or(true)
            {
                base = apply_appearance_form_to_base(
                    &base,
                    &preset,
                    &material,
                    &panel_material,
                    &accent,
                    &custom_accent,
                    &background,
                );
                editor = pretty_appearance_json(&base);
            }
            let _ = original_url;
        }

        page_header_with(ui, lang, page, |ui| {
            if ui
                .button(tr(lang, "保存外观", "Save appearance"))
                .primary()
                .icon(IconName::Save)
                .clicked()
            {
                let mut candidate = base.clone();
                let mut candidate_editor = editor.clone();
                let mut candidate_editor_dirty = editor_dirty;
                let mut ok = true;
                if editor_dirty {
                    match validate_appearance_json(&editor) {
                        Ok(parsed) => {
                            candidate = parsed;
                            candidate_editor = pretty_appearance_json(&candidate);
                            candidate_editor_dirty = false;
                        }
                        Err(error) => {
                            local_error = Some(error.clone());
                            self.toast_error(error);
                            ok = false;
                        }
                    }
                }
                if ok {
                    // Form fields are already applied into `base`; if the raw
                    // editor was applied, validate the parsed object.
                    match validate_appearance_base(&candidate, has_stored_background) {
                        Ok(()) => {
                            base = candidate;
                            editor = candidate_editor;
                            editor_dirty = candidate_editor_dirty;
                            local_error = None;
                            let (p, m, panel, a, custom, bg) = appearance_form_from_base(&base);
                            preset = p;
                            material = m;
                            panel_material = panel;
                            accent = a;
                            custom_accent = custom;
                            background = bg;
                            dirty = true;
                            actions.push(AppearanceAction::Save);
                        }
                        Err(error) => {
                            local_error = Some(error.clone());
                            self.toast_error(error);
                        }
                    }
                }
            }
            if ui
                .button(tr(lang, "重新读取", "Reload"))
                .ghost()
                .icon(IconName::Refresh)
                .clicked()
            {
                if dirty || editor_dirty {
                    ui.open_dialog("confirm-appearance-reload");
                } else {
                    actions.push(AppearanceAction::Reload);
                }
            }
        });

        if let Some(error) = self.appearance_err.clone() {
            alert_error(
                ui,
                lang,
                "外观读取失败",
                "Appearance failed to load",
                &error,
            );
        }
        if let Some(error) = local_error.clone() {
            alert_error(
                ui,
                lang,
                "外观设置无效",
                "Invalid appearance setting",
                &error,
            );
        }

        ui.row()
            .w_fill()
            .items_center()
            .gap(14)
            .flex_wrap()
            .children(|ui| {
                status_text(
                    ui,
                    if dirty { Tone::Warning } else { Tone::Success },
                    if dirty {
                        tr(lang, "有未保存的更改", "Unsaved changes")
                    } else {
                        tr(lang, "已同步", "Synced")
                    },
                );
                if let Some(doc) = &document {
                    ui.text(format!("v{}", doc.version))
                        .text_sm()
                        .mono()
                        .muted();
                    if let Some(file) = &doc.background_file {
                        if !file.is_empty() {
                            ui.text(format!(
                                "{}: {}",
                                tr(lang, "背景文件", "Background file"),
                                truncate_chars(file, 32)
                            ))
                            .text_sm()
                            .mono()
                            .muted();
                        }
                    }
                }
            });

        // Live approximate preview of the draft appearance settings.
        let draft_visual = AppearanceVisual::from_value(
            &base,
            document
                .as_ref()
                .and_then(|doc| doc.background_sha256.as_deref()),
        );
        let preview_dark = draft_visual.effective_dark(self.dark);
        appearance_preview_card(ui, lang, &draft_visual, preview_dark);

        // Materials, accent and background selection.
        let preview_url = base
            .get("localBackgroundUrl")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let preview_path = base
            .get("localBackgroundPath")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let preview = if preview_url == original_url && preview_path == original_path {
            self.appearance_preview.clone()
        } else {
            appearance_preview_bitmap(&base)
        };
        let mut panel_opacity = appearance_panel_opacity(&base);
        let mut panel_blur = appearance_panel_blur(&base);
        let preset_options = select_options(&APPEARANCE_PRESET_OPTIONS, lang);
        let material_options = select_options(&APPEARANCE_MATERIAL_OPTIONS, lang);
        let panel_options = select_options(&APPEARANCE_PANEL_OPTIONS, lang);
        let accent_options = select_options(&APPEARANCE_ACCENT_OPTIONS, lang);
        let background_options = select_options(&APPEARANCE_BACKGROUND_OPTIONS, lang);
        let mut preset_value = if ALLOWED_PRESETS.contains(&preset.as_str()) {
            preset.clone()
        } else {
            "windows-mica".into()
        };
        if !ALLOWED_PRESETS.contains(&preset_value.as_str()) {
            preset_value = "windows-mica".into();
        }
        if !ALLOWED_MATERIALS.contains(&material.as_str()) {
            material = "mica".into();
        }
        if !ALLOWED_PANEL_MATERIALS.contains(&panel_material.as_str()) {
            panel_material = "blur".into();
        }
        if !ALLOWED_ACCENTS.contains(&accent.as_str()) {
            accent = "linkpilot".into();
        }
        if !ALLOWED_BACKGROUNDS.contains(&background.as_str()) {
            background = "system".into();
        }

        section_header(ui, tr(lang, "外观与材质", "Appearance & materials"));
        group_surface(ui, |ui| {
            let columns = appearance_material_columns(ui.available_width());
            let slider_span = if columns >= 6 { 2 } else { 1 };
            ui.grid_cols(columns).w_fill().gap(10).children(|ui| {
                ui.column().gap(4).children(|ui| {
                    field_label(ui, tr(lang, "预设", "Preset"));
                    if ui
                        .select(&mut preset_value, &preset_options)
                        .w_fill()
                        .changed()
                    {
                        preset = preset_value.clone();
                        if let Some((m, panel, bg)) = appearance_preset_fields(&preset) {
                            material = m.to_string();
                            panel_material = panel.to_string();
                            background = bg.to_string();
                        }
                        apply_form_edit(
                            &mut base,
                            &preset,
                            &material,
                            &panel_material,
                            &accent,
                            &custom_accent,
                            &background,
                            &mut editor,
                            editor_dirty,
                            &mut dirty,
                        );
                    }
                });
                ui.column().gap(4).children(|ui| {
                    field_label(ui, tr(lang, "窗口材质", "Window material"));
                    if ui
                        .select(&mut material, &material_options)
                        .w_fill()
                        .changed()
                    {
                        apply_form_edit(
                            &mut base,
                            &preset,
                            &material,
                            &panel_material,
                            &accent,
                            &custom_accent,
                            &background,
                            &mut editor,
                            editor_dirty,
                            &mut dirty,
                        );
                    }
                });
                ui.column().gap(4).children(|ui| {
                    field_label(ui, tr(lang, "面板材质", "Panel material"));
                    if ui
                        .select(&mut panel_material, &panel_options)
                        .w_fill()
                        .changed()
                    {
                        apply_form_edit(
                            &mut base,
                            &preset,
                            &material,
                            &panel_material,
                            &accent,
                            &custom_accent,
                            &background,
                            &mut editor,
                            editor_dirty,
                            &mut dirty,
                        );
                    }
                });
                ui.column().gap(4).children(|ui| {
                    field_label(ui, tr(lang, "强调色", "Accent color"));
                    if ui.select(&mut accent, &accent_options).w_fill().changed() {
                        apply_form_edit(
                            &mut base,
                            &preset,
                            &material,
                            &panel_material,
                            &accent,
                            &custom_accent,
                            &background,
                            &mut editor,
                            editor_dirty,
                            &mut dirty,
                        );
                    }
                });
                ui.column().col_span(2).gap(4).children(|ui| {
                    field_label(
                        ui,
                        tr(lang, "自定义强调色 (#RRGGBB)", "Custom accent (#RRGGBB)"),
                    );
                    if ui
                        .text_input(&mut custom_accent)
                        .placeholder("#1677D2")
                        .mono()
                        .clearable()
                        .w_fill()
                        .changed()
                    {
                        dirty = true;
                        apply_form_edit(
                            &mut base,
                            &preset,
                            &material,
                            &panel_material,
                            &accent,
                            &custom_accent,
                            &background,
                            &mut editor,
                            editor_dirty,
                            &mut dirty,
                        );
                    }
                    if accent == "custom" {
                        match validate_hex_color(&custom_accent) {
                            Ok(_) => {}
                            Err(error) => {
                                ui.text(excerpt(&error, 64))
                                    .text_sm()
                                    .muted()
                                    .tooltip(error);
                            }
                        }
                    }
                });
                ui.column().col_span(slider_span).gap(6).children(|ui| {
                    field_label(ui, tr(lang, "面板不透明度", "Panel opacity"));
                    let changed = ui
                        .slider(&mut panel_opacity, 0.0..=100.0)
                        .step(1.0)
                        .w_fill()
                        .changed();
                    ui.text(format!("{panel_opacity:.0}%"))
                        .text_sm()
                        .muted()
                        .tabular_nums(true);
                    if changed {
                        set_appearance_number(
                            &mut base,
                            "panelOpacity",
                            f64::from(panel_opacity.round()),
                            Some("surfaceOpacity"),
                        );
                        if !editor_dirty {
                            editor = pretty_appearance_json(&base);
                        }
                        dirty = true;
                    }
                });
                ui.column().col_span(slider_span).gap(6).children(|ui| {
                    field_label(ui, tr(lang, "面板模糊半径", "Panel blur radius"));
                    let changed = ui
                        .slider(&mut panel_blur, 0.0..=48.0)
                        .step(1.0)
                        .w_fill()
                        .changed();
                    ui.text(format!("{panel_blur:.0}px"))
                        .text_sm()
                        .muted()
                        .tabular_nums(true);
                    if changed {
                        set_appearance_number(
                            &mut base,
                            "panelBlur",
                            f64::from(panel_blur.round()),
                            Some("blurRadius"),
                        );
                        if !editor_dirty {
                            editor = pretty_appearance_json(&base);
                        }
                        dirty = true;
                    }
                });
                ui.column().col_span(slider_span).gap(4).children(|ui| {
                    field_label(ui, tr(lang, "背景来源", "Background source"));
                    if ui
                        .select(&mut background, &background_options)
                        .w_fill()
                        .changed()
                    {
                        apply_form_edit(
                            &mut base,
                            &preset,
                            &material,
                            &panel_material,
                            &accent,
                            &custom_accent,
                            &background,
                            &mut editor,
                            editor_dirty,
                            &mut dirty,
                        );
                    }
                });
            });
            if background == "local" {
                ui.row()
                    .w_fill()
                    .gap(10)
                    .items_end()
                    .flex_wrap()
                    .children(|ui| {
                        ui.column().gap(4).w(420.0).children(|ui| {
                            field_label(ui, tr(lang, "壁纸文件路径", "Wallpaper file path"));
                            ui.text_input(&mut wallpaper_path)
                                .placeholder("C:\\Users\\me\\Pictures\\wallpaper.png")
                                .mono()
                                .clearable()
                                .w_fill();
                        });
                        if ui
                            .button(tr(lang, "导入壁纸", "Import wallpaper"))
                            .primary()
                            .icon(IconName::Image)
                            .clicked()
                        {
                            let payload =
                                serde_json::to_string(&base).unwrap_or_else(|_| "{}".to_string());
                            actions.push(AppearanceAction::ImportWallpaper {
                                path: wallpaper_path.trim().to_string(),
                                payload,
                            });
                        }
                        if ui
                            .button(tr(lang, "清除壁纸", "Clear wallpaper"))
                            .ghost()
                            .icon(IconName::Eraser)
                            .clicked()
                        {
                            background = "system".into();
                            if let Some(map) = base.as_object_mut() {
                                map.remove("localBackgroundUrl");
                                map.remove("localBackgroundPath");
                                map.remove("localBackgroundMime");
                            }
                            apply_form_edit(
                                &mut base,
                                &preset,
                                &material,
                                &panel_material,
                                &accent,
                                &custom_accent,
                                &background,
                                &mut editor,
                                editor_dirty,
                                &mut dirty,
                            );
                        }
                    });
            }
            if background == "local" {
                ui.separator();
                if let Some(bitmap) = preview.clone() {
                    ui.image(&bitmap)
                        .alt(tr(lang, "本地壁纸预览", "Local wallpaper preview"))
                        .size(320, 180);
                } else {
                    let mime = background_mime(&preview_url);
                    let stored = document
                        .as_ref()
                        .and_then(|doc| doc.background_file.clone())
                        .unwrap_or_default();
                    ui.column()
                        .w(360.0)
                        .gap(4)
                        .children(|ui| {
                            ui.row().items_center().gap(6).children(|ui| {
                                ui.text(tr(lang, "壁纸预览占位", "Wallpaper preview placeholder"))
                                    .font_semibold();
                                info_tip(
                                    ui,
                                    tr(lang, "预览范围", "Preview scope"),
                                    tr(
                                        lang,
                                        "仅 PNG/BMP 可内联预览；其他格式由后端校验保存。",
                                        "Only PNG/BMP preview inline; other formats are validated and saved by the backend.",
                                    ),
                                );
                            });
                            ui.collapsible(tr(lang, "预览详情", "Preview details")).children(|ui| {
                                ui.text(format!("{}: {}", tr(lang, "图片类型", "MIME"), mime))
                                    .text_sm()
                                    .muted();
                                ui.text(format!(
                                    "{}: {}",
                                    tr(lang, "本地背景 URL", "Local background URL"),
                                    if preview_url.is_empty() {
                                        tr(lang, "（已保存的背景文件）", "(stored background file)")
                                    } else {
                                        "(data or stored reference)"
                                    }
                                ))
                                .text_sm()
                                .muted();
                                if !stored.is_empty() {
                                    ui.text(format!(
                                        "{}: {}",
                                        tr(lang, "已保存文件", "Stored file"),
                                        truncate_chars(&stored, 40)
                                    ))
                                    .text_sm()
                                    .muted();
                                }
                                ui.text(tr(
                                    lang,
                                    "PNG/BMP 在此处解码预览；JPEG/WebP 由后端校验并保存，但 CPU 渲染器暂不内置对应解码器。",
                                    "PNG/BMP decode into a preview here; JPEG/WebP are validated and saved by the backend but the CPU renderer does not bundle those codecs yet.",
                                ))
                                .text_sm()
                                .muted();
                            });
                        });
                }
            }
            let background_sha = document
                .as_ref()
                .and_then(|doc| doc.background_sha256.clone())
                .filter(|sha| !sha.is_empty());
            let stored_path = base
                .get("localBackgroundPath")
                .and_then(Value::as_str)
                .filter(|path| !path.is_empty())
                .map(str::to_string);
            if background_sha.is_some() || stored_path.is_some() {
                ui.collapsible(tr(lang, "壁纸详情", "Wallpaper details"))
                    .children(|ui| {
                        if let Some(sha) = background_sha {
                            kv_mono(
                                ui,
                                tr(lang, "背景 SHA-256", "Background SHA-256"),
                                truncate_chars(&sha, 64),
                            );
                        }
                        if let Some(path) = stored_path {
                            kv_mono(
                                ui,
                                tr(lang, "已存壁纸路径", "Stored wallpaper path"),
                                truncate_chars(&path, 72),
                            );
                        }
                    });
            }
        });

        // Native DWM / wallpaper diagnostics and manual acceptance note.
        section_header(
            ui,
            tr(
                lang,
                "DWM 材质与壁纸诊断",
                "DWM material & wallpaper diagnostics",
            ),
        );
        group_surface(ui, |ui| {
            let visual = AppearanceVisual::from_value(
                &base,
                document
                    .as_ref()
                    .and_then(|doc| doc.background_sha256.as_deref()),
            );
            let effective = dwm_report
                .as_ref()
                .map(|report| report.effective)
                .unwrap_or(visual.material);
            ui.row()
                .w_fill()
                .gap(14)
                .items_center()
                .flex_wrap()
                .children(|ui| {
                    meta_pair(
                        ui,
                        tr(lang, "材质", "Material"),
                        &format!("{} → {}", visual.material.as_str(), effective.as_str()),
                    );
                    meta_pair(
                        ui,
                        tr(lang, "面板", "Panel"),
                        visual.panel_material.as_str(),
                    );
                    meta_pair(
                        ui,
                        tr(lang, "不透明度", "Opacity"),
                        &format!("{:.0}%", visual.panel_opacity * 100.0),
                    );
                    meta_pair(
                        ui,
                        tr(lang, "模糊", "Blur"),
                        &format!("{:.0}px", visual.panel_blur),
                    );
                    meta_pair(
                        ui,
                        tr(lang, "背景", "Background"),
                        visual.background_source.as_str(),
                    );
                });
            if matches!(effective, WindowMaterial::Opaque)
                && matches!(visual.material.as_str(), "mica" | "mica-alt" | "acrylic")
            {
                notice(
                    ui,
                    Tone::Warning,
                    Some(tr(lang, "DWM 回退", "DWM fallback")),
                    tr(
                        lang,
                        "当前系统不支持请求的材质或调用失败，已回退为纯色窗口。",
                        "The requested material is unsupported or failed; the window fell back to opaque.",
                    ),
                );
            }
            if let Some(message) = &background_notice {
                notice_auto(
                    ui,
                    lang,
                    Tone::Warning,
                    Some(tr(lang, "壁纸渲染提示", "Wallpaper rendering notice")),
                    message,
                );
            }
            ui.collapsible(tr(
                lang,
                "材质与壁纸诊断详情",
                "Material & wallpaper diagnostics",
            ))
            .children(|ui| {
                if let Some(report) = &dwm_report {
                    ui.text(format!("DWM: {}", report.summary()))
                        .text_sm()
                        .font_semibold();
                    for line in report.lines() {
                        ui.text(line).text_sm().mono().muted().selectable();
                    }
                } else {
                    ui.text(tr(
                        lang,
                        "DWM 尚未应用到窗口。",
                        "DWM has not been applied to the window yet.",
                    ))
                    .text_sm()
                    .muted();
                }
                ui.text(tr(
                    lang,
                    "DWM 材质/壁纸的实际视觉效果待本地桌面目视验收；RDP/远程会话可能不合成 Mica/Acrylic，属预期现象。",
                    "Visual acceptance of DWM materials and wallpaper is pending on a local desktop; RDP/remote sessions may not composite Mica/Acrylic, which is expected.",
                ))
                .text_sm()
                .muted();
            });
        });

        // Raw JSON editor preserving unknown keys.
        group_surface(ui, |ui| {
            ui.row()
                .w_fill()
                .items_center()
                .gap(8)
                .flex_wrap()
                .children(|ui| {
                    ui.heading(tr(lang, "高级 JSON", "Advanced JSON"));
                    info_tip(
                        ui,
                        tr(lang, "JSON 说明", "JSON details"),
                        tr(
                            lang,
                            "直接编辑完整外观对象；未知字段会原样保留。",
                            "Edit the full appearance object; unknown keys are preserved as-is.",
                        ),
                    );
                });
            if ui
                .textarea(&mut editor)
                .mono()
                .multiline(12)
                .w_fill()
                .changed()
            {
                editor_dirty = true;
                dirty = true;
            }
            action_row_end(ui, |ui| {
                if ui
                    .button(tr(lang, "应用 JSON", "Apply JSON"))
                    .primary()
                    .icon(IconName::Check)
                    .clicked()
                {
                    match validate_appearance_json(&editor) {
                        Ok(parsed) => {
                            match validate_appearance_base(&parsed, has_stored_background) {
                                Ok(()) => {
                                    base = parsed;
                                    editor = pretty_appearance_json(&base);
                                    editor_dirty = false;
                                    let (p, m, panel, a, custom, bg) =
                                        appearance_form_from_base(&base);
                                    preset = p;
                                    material = m;
                                    panel_material = panel;
                                    accent = a;
                                    custom_accent = custom;
                                    background = bg;
                                    dirty = true;
                                    local_error = None;
                                }
                                Err(error) => {
                                    local_error = Some(error.clone());
                                    self.toast_error(error);
                                }
                            }
                        }
                        Err(error) => {
                            local_error = Some(error.clone());
                            self.toast_error(error);
                        }
                    }
                }
                if ui
                    .button(tr(lang, "从表单重建 JSON", "Rebuild JSON from form"))
                    .icon(IconName::RotateCcw)
                    .clicked()
                {
                    base = apply_appearance_form_to_base(
                        &base,
                        &preset,
                        &material,
                        &panel_material,
                        &accent,
                        &custom_accent,
                        &background,
                    );
                    editor = pretty_appearance_json(&base);
                    editor_dirty = false;
                    local_error = None;
                }
                if editor_dirty {
                    status_text(
                        ui,
                        Tone::Warning,
                        tr(lang, "JSON 已修改，尚未应用", "JSON edited, not applied"),
                    );
                }
            });
        });

        if ui
            .alert_dialog(
                "confirm-appearance-reload",
                tr(lang, "重新读取外观设置？", "Reload appearance settings?"),
            )
            .description(tr(
                lang,
                "未保存的材质、壁纸与 JSON 修改会被已保存的外观设置覆盖。",
                "Unsaved material, wallpaper and JSON edits are replaced by the saved appearance settings.",
            ))
            .confirm(tr(lang, "重新读取", "Reload"))
            .cancel(tr(lang, "取消", "Cancel"))
            .danger()
            .confirmed()
        {
            actions.push(AppearanceAction::Reload);
        }

        let new_url = base
            .get("localBackgroundUrl")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let new_path = base
            .get("localBackgroundPath")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        self.appearance_base = base;
        self.appearance_preset = preset;
        self.appearance_material = material;
        self.appearance_panel_material = panel_material;
        self.appearance_accent = accent;
        self.appearance_custom_accent = custom_accent;
        self.appearance_background = background;
        self.appearance_editor = editor;
        self.appearance_editor_dirty = editor_dirty;
        self.appearance_dirty = dirty;
        self.appearance_local_error = local_error;
        self.appearance_wallpaper_path = wallpaper_path;
        if new_url != original_url || new_path != original_path {
            self.appearance_preview = appearance_preview_bitmap(&self.appearance_base);
        }

        for action in actions {
            match action {
                AppearanceAction::Reload => {
                    self.appearance_editor_dirty = false;
                    self.appearance_dirty = false;
                    self.appearance_local_error = None;
                    self.start_load(LoadKind::Appearance);
                }
                AppearanceAction::Save => self.begin_appearance_save(),
                AppearanceAction::ImportWallpaper { path, payload } => match validate_path(&path) {
                    Ok(()) => {
                        self.appearance_local_error = None;
                        self.appearance_wallpaper_path.clear();
                        self.start_op(OpTag::AppearanceImportWallpaper {
                            path,
                            payload: Some(payload),
                        });
                    }
                    Err(error) => {
                        self.appearance_local_error = Some(error.clone());
                        self.toast_error(error);
                    }
                },
            }
        }
    }
}

pub(super) fn actions_changed_marker() {}
