//! Unit tests for shell state, loading, operations and source guards.

use super::*;
use crate::design::DNS_RECORDS_PAGE_SIZE;
use crate::pages::validate_routing_draft;

fn settings_with(update: impl FnOnce(&mut AppSettings)) -> AppSettings {
    let mut settings = AppSettings::default();
    update(&mut settings);
    settings
}

fn normalize_source_newlines(source: &str) -> String {
    source.replace("\r\n", "\n")
}

#[test]
fn settings_dirty_fields_detects_changes_and_normalizes_lists() {
    let base = settings_with(|s| {
        s.socks_port = 7890;
        s.dns_servers = Some(vec!["1.1.1.1".into(), " ".into()]);
    });
    let same = settings_with(|s| {
        s.socks_port = 7890;
        s.dns_servers = Some(vec![" 1.1.1.1 ".into(), "".into()]);
    });
    assert!(settings_dirty_fields(&base, &same).is_empty());
    let changed = settings_with(|s| {
        s.socks_port = 7891;
        s.dns_servers = Some(vec!["8.8.8.8".into()]);
        s.close_to_tray = true;
    });
    let dirty = settings_dirty_fields(&base, &changed);
    assert!(dirty.contains(&"socks_port"));
    assert!(dirty.contains(&"dns_servers"));
    assert!(dirty.contains(&"close_to_tray"));
    assert!(!dirty.contains(&"http_port"));
}

#[test]
fn local_doh_settings_default_dirty_copy_and_text_sync() {
    let base = AppSettings::default();
    assert!(!base.local_doh_enabled);
    assert_eq!(base.local_doh_port, 20853);
    let legacy: AppSettings = serde_json::from_value(json!({"language": "en"})).unwrap();
    assert!(!legacy.local_doh_enabled);
    assert_eq!(legacy.local_doh_port, 20853);

    let changed = settings_with(|s| {
        s.local_doh_enabled = true;
        s.local_doh_port = 20853;
    });
    let dirty = settings_dirty_fields(&base, &changed);
    assert_eq!(dirty, vec!["local_doh_enabled"]);
    let mut draft = base.clone();
    copy_settings_field(&mut draft, &changed, "local_doh_enabled");
    assert!(draft.local_doh_enabled);
    let port_changed = settings_with(|s| s.local_doh_port = 20900);
    assert_eq!(
        settings_dirty_fields(&base, &port_changed),
        vec!["local_doh_port"]
    );
    copy_settings_field(&mut draft, &port_changed, "local_doh_port");
    assert_eq!(draft.local_doh_port, 20900);

    let mut app = UiApp::new(None, None);
    let mut snapshot = base.clone();
    snapshot.default_outbound = "aggregation".into();
    snapshot.mode = "tun".into();
    snapshot.language = "zh".into();
    snapshot.tun_stack = "system".into();
    snapshot.dns_policy = "auto".into();
    snapshot.dns_egress_mode = "auto".into();
    snapshot.socks_port = 10800;
    snapshot.http_port = 10801;
    snapshot.dns_server = "1.1.1.1".into();
    snapshot.dns_servers = Some(vec!["1.1.1.1".into()]);
    app.apply_settings_snapshot(linkpilot_ipc::SettingsSnapshot {
        config_path: String::new(),
        settings: snapshot,
        hot_applied: false,
        restart_required: false,
        restart_reason: None,
        applied_fields: Vec::new(),
        startup_error: None,
        startup_error_path: None,
    });
    assert_eq!(app.local_doh_port_text, "20853");
    app.local_doh_port_text = "20900".into();
    app.sync_settings_texts_to_draft().unwrap();
    assert_eq!(app.settings_draft.as_ref().unwrap().local_doh_port, 20900);
    assert!(settings_dirty_fields(
        &app.settings.as_ref().unwrap().settings,
        app.settings_draft.as_ref().unwrap()
    )
    .contains(&"local_doh_port"));
    app.local_doh_port_text = "20900".into();
    app.local_doh_port_text = "10800".into();
    assert!(app.sync_settings_texts_to_draft().is_err());
    app.local_doh_port_text = "not-a-port".into();
    assert!(app.sync_settings_texts_to_draft().is_err());
    app.local_doh_port_text = "20900".into();
    app.sync_settings_texts_to_draft().unwrap();

    // Saving the new port settles the draft and updates the port text.
    let submitted = app.settings_draft.as_ref().unwrap().clone();
    let mut saved_snapshot = app.settings.as_ref().unwrap().clone();
    saved_snapshot.settings.local_doh_port = 20900;
    app.apply_settings_snapshot_after_save(
        saved_snapshot,
        &submitted,
        &["local_doh_port".to_string()],
    );
    assert_eq!(app.local_doh_port_text, "20900");

    // Applying a newer snapshot updates the port text when the draft is clean.
    let mut incoming = app.settings.as_ref().unwrap().settings.clone();
    incoming.local_doh_port = 21000;
    app.apply_settings_snapshot(linkpilot_ipc::SettingsSnapshot {
        config_path: String::new(),
        settings: incoming,
        hot_applied: false,
        restart_required: false,
        restart_reason: None,
        applied_fields: Vec::new(),
        startup_error: None,
        startup_error_path: None,
    });
    assert_eq!(app.local_doh_port_text, "21000");
}

#[test]
fn hide_virtual_adapters_setting_saves_reloads_and_defaults_on() {
    let base = AppSettings::default();
    assert!(base.hide_virtual_adapters);
    let off = settings_with(|s| s.hide_virtual_adapters = false);
    assert!(settings_dirty_fields(&base, &off).contains(&"hide_virtual_adapters"));
    assert!(!settings_dirty_fields(&off, &off).contains(&"hide_virtual_adapters"));

    let mut draft = base.clone();
    copy_settings_field(&mut draft, &off, "hide_virtual_adapters");
    assert!(!draft.hide_virtual_adapters);

    let mut app = UiApp::new(None, None);
    assert!(app.hide_virtual_adapters_enabled());
    app.apply_settings_snapshot(linkpilot_ipc::SettingsSnapshot {
        config_path: String::new(),
        settings: off.clone(),
        hot_applied: false,
        restart_required: false,
        restart_reason: None,
        applied_fields: Vec::new(),
        startup_error: None,
        startup_error_path: None,
    });
    assert!(!app.hide_virtual_adapters_enabled());
    app.apply_settings_snapshot(linkpilot_ipc::SettingsSnapshot {
        config_path: String::new(),
        settings: base.clone(),
        hot_applied: false,
        restart_required: false,
        restart_reason: None,
        applied_fields: Vec::new(),
        startup_error: None,
        startup_error_path: None,
    });
    assert!(app.hide_virtual_adapters_enabled());

    // Older snapshots without the field match the backend default (on), while
    // an explicit off survives a serialization round trip.
    let legacy: AppSettings = serde_json::from_value(json!({"language": "en"})).unwrap();
    assert!(legacy.hide_virtual_adapters);
    let reloaded: AppSettings =
        serde_json::from_value(serde_json::to_value(&off).unwrap()).unwrap();
    assert!(!reloaded.hide_virtual_adapters);
}

#[test]
fn settings_save_reply_applies_normalized_values_and_keeps_later_edits() {
    let initial = settings_with(|s| {
        s.default_outbound = "aggregation".into();
        s.language = "zh".into();
        s.mode = "tun".into();
        s.dns_policy = "auto".into();
        s.dns_egress_mode = "auto".into();
        s.socks_port = 10800;
        s.http_port = 10801;
        s.dns_server = "1.1.1.1".into();
        s.dns_servers = Some(vec!["1.1.1.1".into()]);
    });
    let mut app = UiApp::new(None, None);
    app.apply_settings_snapshot(linkpilot_ipc::SettingsSnapshot {
        config_path: String::new(),
        settings: initial.clone(),
        startup_error: None,
        startup_error_path: None,
        hot_applied: false,
        restart_required: false,
        restart_reason: None,
        applied_fields: Vec::new(),
    });
    let old = app.settings.as_ref().unwrap().settings.clone();

    let mut draft = app.settings_draft.clone().unwrap();
    draft.dns_server = " 223.5.5.5 ".into();
    draft.dns_domain_rules = vec![linkpilot_ipc::DnsDomainRule {
        domain: "Example.COM".into(),
        server: " 1.1.1.1 ".into(),
        address_family: "auto".into(),
    }];
    draft.dns_rewrites = vec![linkpilot_ipc::DnsRewriteRule {
        pattern: "CDN.Example.COM".into(),
        targets: vec![" 203.0.113.9 ".into()],
        enabled: true,
    }];
    draft.dns_hosts = crate::pages_prefs::project_dns_hosts_from_rewrites(&draft.dns_rewrites);
    app.settings_draft = Some(draft);
    app.socks_port_text = " 10808 ".into();
    app.dns_servers_text = "2001:0db8:0:0:0:0:0:1, 223.5.5.5".into();
    app.doh_servers_text = "https://DNS.GOOGLE/dns-query".into();
    app.sync_settings_texts_to_draft().unwrap();

    let submitted = app.settings_draft.clone().unwrap();
    let fields: Vec<String> = settings_dirty_fields(&old, &submitted)
        .into_iter()
        .map(String::from)
        .collect();
    assert!(fields.iter().any(|field| field == "socks_port"));
    assert!(fields.iter().any(|field| field == "dns_server"));
    assert!(fields.iter().any(|field| field == "dns_servers"));
    assert!(fields.iter().any(|field| field == "doh_servers"));
    assert!(fields.iter().any(|field| field == "dns_domain_rules"));
    assert!(fields.iter().any(|field| field == "dns_rewrites"));

    let mut incoming = submitted.clone();
    incoming.socks_port = 10808;
    incoming.dns_server = "223.5.5.5".into();
    incoming.dns_servers = Some(vec!["2001:db8::1".into(), "223.5.5.5".into()]);
    incoming.doh_servers = Some(vec!["https://dns.google/dns-query".into()]);
    incoming.dns_domain_rules = vec![linkpilot_ipc::DnsDomainRule {
        domain: "example.com".into(),
        server: "1.1.1.1".into(),
        address_family: "auto".into(),
    }];
    incoming.dns_rewrites = vec![linkpilot_ipc::DnsRewriteRule {
        pattern: "cdn.example.com".into(),
        targets: vec!["203.0.113.9".into()],
        enabled: true,
    }];
    incoming.dns_hosts = vec![linkpilot_ipc::DnsHost {
        domain: "cdn.example.com".into(),
        ip: "203.0.113.9".into(),
    }];

    // An unrelated edit made while the save was in flight must survive.
    app.settings_draft.as_mut().unwrap().close_to_tray = !submitted.close_to_tray;

    app.apply_settings_snapshot_after_save(
        linkpilot_ipc::SettingsSnapshot {
            config_path: String::new(),
            settings: incoming.clone(),
            startup_error: None,
            startup_error_path: None,
            hot_applied: false,
            restart_required: false,
            restart_reason: None,
            applied_fields: Vec::new(),
        },
        &submitted,
        &fields,
    );

    let draft = app.settings_draft.as_ref().unwrap();
    assert_eq!(draft.socks_port, 10808);
    assert_eq!(draft.dns_server, "223.5.5.5");
    assert_eq!(
        draft.dns_servers,
        Some(vec!["2001:db8::1".into(), "223.5.5.5".into()])
    );
    assert_eq!(
        draft.doh_servers,
        Some(vec!["https://dns.google/dns-query".into()])
    );
    assert_eq!(draft.dns_domain_rules, incoming.dns_domain_rules);
    assert_eq!(draft.dns_rewrites, incoming.dns_rewrites);
    assert_eq!(draft.dns_hosts, incoming.dns_hosts);
    assert_eq!(draft.close_to_tray, !submitted.close_to_tray);
    assert_eq!(app.socks_port_text, "10808");
    assert_eq!(app.dns_servers_text, "2001:db8::1, 223.5.5.5");
    assert_eq!(app.doh_servers_text, "https://dns.google/dns-query");
    let remaining = settings_dirty_fields(&app.settings.as_ref().unwrap().settings, draft);
    assert_eq!(remaining, vec!["close_to_tray"]);

    // Once the unrelated edit is settled, the page is fully in sync.
    app.settings_draft.as_mut().unwrap().close_to_tray = incoming.close_to_tray;
    let snapshot = app.settings.clone().unwrap();
    assert!(!app.settings_texts_dirty(&snapshot));
}

#[test]
fn settings_save_reply_keeps_text_typed_during_flight() {
    let initial = settings_with(|s| {
        s.default_outbound = "aggregation".into();
        s.language = "zh".into();
        s.mode = "tun".into();
        s.dns_policy = "auto".into();
        s.dns_egress_mode = "auto".into();
        s.dns_server = "1.1.1.1".into();
        s.dns_servers = Some(vec!["1.1.1.1".into()]);
        s.socks_port = 10800;
        s.http_port = 10801;
    });
    let mut app = UiApp::new(None, None);
    app.apply_settings_snapshot(linkpilot_ipc::SettingsSnapshot {
        config_path: String::new(),
        settings: initial.clone(),
        startup_error: None,
        startup_error_path: None,
        hot_applied: false,
        restart_required: false,
        restart_reason: None,
        applied_fields: Vec::new(),
    });
    let old = app.settings.as_ref().unwrap().settings.clone();
    app.http_port_text = "10802".into();
    app.sync_settings_texts_to_draft().unwrap();
    let submitted = app.settings_draft.clone().unwrap();
    let fields: Vec<String> = settings_dirty_fields(&old, &submitted)
        .into_iter()
        .map(String::from)
        .collect();
    assert!(fields.iter().any(|field| field == "http_port"));

    let mut incoming = submitted.clone();
    incoming.http_port = 10802;
    app.http_port_text = "10999".into();
    app.apply_settings_snapshot_after_save(
        linkpilot_ipc::SettingsSnapshot {
            config_path: String::new(),
            settings: incoming,
            startup_error: None,
            startup_error_path: None,
            hot_applied: false,
            restart_required: false,
            restart_reason: None,
            applied_fields: Vec::new(),
        },
        &submitted,
        &fields,
    );
    assert_eq!(app.http_port_text, "10999");
    assert_eq!(app.settings_draft.as_ref().unwrap().http_port, 10802);
    assert!(app.settings_texts_dirty(&app.settings.clone().unwrap()));
}

#[test]
fn copy_settings_field_merges_non_dirty_values() {
    let source = settings_with(|s| {
        s.socks_port = 1080;
        s.close_to_tray = true;
    });
    let mut draft = settings_with(|s| {
        s.socks_port = 7890;
        s.close_to_tray = false;
    });
    copy_settings_field(&mut draft, &source, "close_to_tray");
    assert_eq!(draft.socks_port, 7890);
    assert!(draft.close_to_tray);
}

#[test]
fn appearance_form_preserves_unknown_keys_and_local_url() {
    let base = json!({
        "presetId": "fluent-solid",
        "material": "solid",
        "accentPreset": "cyan",
        "backgroundSource": "local",
        "localBackgroundUrl": "data:image/png;base64,abc",
        "customVendorKey": {"keep": true}
    });
    let (preset, material, panel, accent, custom, background) = appearance_form_from_base(&base);
    assert_eq!(preset, "fluent-solid");
    assert_eq!(material, "solid");
    assert_eq!(panel, "blur");
    assert_eq!(accent, "cyan");
    assert_eq!(custom, "#0F6FD1");
    assert_eq!(background, "local");
    let updated = apply_appearance_form_to_base(
        &base,
        "windows-mica",
        "mica",
        "blur",
        "orange",
        "#112233",
        "system",
    );
    assert_eq!(updated["presetId"], "windows-mica");
    assert_eq!(updated["customVendorKey"]["keep"], true);
    assert!(updated.get("localBackgroundUrl").is_none());
    assert!(updated.get("localBackgroundPath").is_none());
    assert!(updated.get("localBackgroundMime").is_none());
    let local = apply_appearance_form_to_base(
        &base,
        "windows-mica",
        "mica",
        "blur",
        "orange",
        "#112233",
        "local",
    );
    assert_eq!(local["localBackgroundUrl"], "data:image/png;base64,abc");
}

#[test]
fn appearance_payload_accepts_wrapped_and_raw_objects() {
    let mut app = UiApp::new(None, None);
    app.apply_appearance_payload(
        r#"{"version":2,"settings":{"presetId":"pure-performance"},"background_file":"bg.png"}"#,
    )
    .unwrap();
    assert_eq!(app.appearance_preset, "pure-performance");
    assert_eq!(app.appearance.as_ref().unwrap().version, 2);
    assert_eq!(
        app.appearance.as_ref().unwrap().background_file.as_deref(),
        Some("bg.png")
    );
    app.apply_appearance_payload(r#"{"presetId":"windows-mica","accentPreset":"purple"}"#)
        .unwrap();
    assert_eq!(app.appearance_preset, "windows-mica");
    assert_eq!(app.appearance_accent, "purple");
    assert!(app.apply_appearance_payload("{bad json").is_err());
}

#[test]
fn appearance_payload_updates_visual_and_clears_render_caches() {
    let mut app = UiApp::new(None, None);
    app.applied_theme_key = Some("old-theme".into());
    app.applied_dwm_key = Some("old-dwm".into());
    app.dwm_report = Some(DwmApplyReport::noop(
        dwm::WindowMaterial::Opaque,
        "test",
        "cached",
    ));
    app.background_cache_key = Some("old-wallpaper".into());
    app.background_bitmap = Some(Bitmap::from_rgba(1, 1, vec![1, 2, 3, 255]).unwrap());
    app.background_notice = Some("old notice".into());

    app.apply_appearance_payload(
        r##"{
                "version": 3,
                "settings": {
                    "presetId": "windows-mica",
                    "mode": "dark",
                    "material": "acrylic",
                    "panelMaterial": "blur",
                    "panelOpacity": 88,
                    "panelBlur": 16,
                    "accentPreset": "custom",
                    "customAccent": "#336699",
                    "backgroundSource": "local"
                },
                "background_file": "background-abc.png",
                "background_sha256": "abc"
            }"##,
    )
    .unwrap();
    assert!(app.applied_theme_key.is_none());
    assert!(app.applied_dwm_key.is_none());
    assert!(app.dwm_report.is_none());
    assert!(app.background_cache_key.is_none());
    assert!(app.background_bitmap.is_none());
    assert!(app.background_notice.is_none());

    let visual = app.current_appearance_visual();
    assert!(visual.effective_dark(false));
    assert_eq!(visual.material.as_str(), "acrylic");
    assert_eq!(visual.accent_rgb, 0x336699);
    assert!((visual.panel_opacity - 0.88).abs() < 1e-5);
    assert_eq!(visual.panel_blur, 16.0);
    assert!(visual.has_wallpaper_layer());
    assert_eq!(visual.wallpaper_sha.as_deref(), Some("abc"));
    let theme = crate::appearance::build_theme(
        &visual,
        true,
        dwm::WindowMaterial::Acrylic,
        visual.has_wallpaper_layer(),
    );
    assert_eq!(theme.accent, cpui::Color::hex(0x336699));
    assert!((theme.surface.a - 0.88).abs() < 1e-5);
    // Wallpaper layer keeps the root opaque; DWM only shows through behind it.
    assert!(theme.background.a > 0.99);

    let key = visual.background_key(800, 600, true, dwm::WindowMaterial::Acrylic);
    let same = app.current_appearance_visual();
    assert_eq!(
        key,
        same.background_key(800, 600, true, dwm::WindowMaterial::Acrylic)
    );
    assert_ne!(
        key,
        visual.background_key(800, 600, true, dwm::WindowMaterial::Opaque)
    );
    assert_ne!(
        key,
        visual.background_key(800, 600, true, dwm::WindowMaterial::Mica)
    );
}

#[test]
fn wallpaper_render_decodes_stored_png_and_keeps_unsupported_fallbacks_visible() {
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAAXNSR0IArs4c6QAAAARnQU1BAACxjwv8YQUAAAAJcEhZcwAADsMAAA7DAcdvqGQAAAALSURBVBhXY2AAAgAABQABqtXIUQAAAABJRU5ErkJggg==";
    let root = std::env::temp_dir().join(format!(
        "linkpilot-ui-wallpaper-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).unwrap();
    let png_path = root.join("wall.png");
    std::fs::write(&png_path, base64_decode(png).unwrap()).unwrap();
    let jpeg_path = root.join("wall.jpg");
    std::fs::write(&jpeg_path, [0xff, 0xd8, 0xff, 0xe0, 0, 0]).unwrap();

    let mut app = UiApp::new(None, None);
    app.appearance_base = json!({
        "backgroundSource": "local",
        "localBackgroundPath": png_path.to_string_lossy(),
        "backgroundOverlay": 0,
        "backgroundBlur": 0,
        "backgroundBrightness": 100,
        "backgroundSaturation": 100,
        "backgroundContrast": 100
    });
    let visual = app.current_appearance_visual();
    assert!(visual.has_wallpaper_layer());
    let (bitmap, notice) = app
        .render_wallpaper_bitmap(&visual, 8, 8, false, 1.0)
        .unwrap();
    assert_eq!(bitmap.size(), (8, 8));
    assert!(notice.is_none());
    assert!(bitmap
        .rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .all(|pixel| pixel[3] == 255));
    let preview = appearance_preview_bitmap(&app.appearance_base).expect("png preview");
    assert_eq!(preview.size(), (1, 1));

    app.appearance_base = json!({
        "backgroundSource": "local",
        "localBackgroundPath": jpeg_path.to_string_lossy()
    });
    assert!(appearance_preview_bitmap(&app.appearance_base).is_none());
    let visual = app.current_appearance_visual();
    let (bitmap, notice) = app
        .render_wallpaper_bitmap(&visual, 8, 8, false, 1.0)
        .unwrap();
    assert_eq!(bitmap.size(), (8, 8));
    let notice = notice.expect("jpeg notice");
    assert!(notice.contains("JPEG"));
    assert!(notice.contains("fallback"));

    let missing = root.join("missing.png");
    app.appearance_base = json!({
        "backgroundSource": "local",
        "localBackgroundPath": missing.to_string_lossy()
    });
    let visual = app.current_appearance_visual();
    let (_, notice) = app
        .render_wallpaper_bitmap(&visual, 8, 8, false, 1.0)
        .unwrap();
    assert!(notice.expect("missing notice").contains("missing"));

    // Data URL path (before the backend has persisted the upload).
    app.appearance_base = json!({
        "backgroundSource": "local",
        "localBackgroundUrl": format!("data:image/png;base64,{png}")
    });
    assert!(appearance_preview_bitmap(&app.appearance_base).is_some());
    let visual = app.current_appearance_visual();
    let (bitmap, notice) = app
        .render_wallpaper_bitmap(&visual, 6, 4, true, 1.0)
        .unwrap();
    assert_eq!(bitmap.size(), (6, 4));
    assert!(notice.is_none());

    app.appearance_base = json!({
        "backgroundSource": "local",
        "localBackgroundUrl": "data:image/jpeg;base64,/9j/4AAQ"
    });
    assert!(appearance_preview_bitmap(&app.appearance_base).is_none());
    let visual = app.current_appearance_visual();
    let (_, notice) = app
        .render_wallpaper_bitmap(&visual, 6, 4, false, 1.0)
        .unwrap();
    assert!(notice.expect("jpeg data URL notice").contains("JPEG"));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn queue_serializes_same_key_and_separate_keys() {
    let mut queue = WriteQueue::new();
    assert_eq!(queue.submit("settings"), Some("settings".to_string()));
    assert_eq!(queue.submit("settings"), None);
    assert_eq!(queue.submit("routing"), None);
    assert_eq!(queue.complete().as_deref(), Some("settings"));
    assert_eq!(queue.complete().as_deref(), Some("routing"));
    assert_eq!(queue.complete(), None);
}

#[test]
fn blocked_and_routing_filters_are_case_insensitive() {
    assert!(contains_ignore_case("Example.COM", "example"));
    assert!(!contains_ignore_case("example.com", "other"));
    assert_eq!(
        parse_csv(" 1.1.1.1, 8.8.8.8; 9.9.9.9 \n"),
        vec![
            "1.1.1.1".to_string(),
            "8.8.8.8".to_string(),
            "9.9.9.9".to_string()
        ]
    );
}

#[test]
fn domain_and_rule_validation_helpers() {
    assert_eq!(
        validate_domain_input(" Example.COM. ").unwrap(),
        "example.com"
    );
    assert!(validate_domain_input("").is_err());
    assert!(validate_domain_input("https://example.com").is_err());
    assert!(validate_domain_input("bad domain").is_err());
    assert!(validate_routing_draft("domain", "example.com", "direct").is_ok());
    assert!(validate_routing_draft("ip", "1.1.1.1/24", "direct").is_ok());
    assert!(validate_routing_draft("process", "", "direct").is_err());
    assert!(validate_routing_draft("domain", "a b", "direct").is_err());
    assert!(validate_routing_draft("domain", "example.com", "").is_err());
}

#[test]
fn mcp_status_updates_form_state() {
    let mut app = UiApp::new(None, None);
    app.mcp_status = Some(MCPStatus {
        enabled: true,
        url: "http://127.0.0.1:17653/mcp".into(),
        read_only: false,
    });
    app.mcp_token = Some("secret".into());
    app.mcp_pending = vec![MCPPendingApproval {
        id: "pending-1".into(),
        tool: "set_rule".into(),
        arguments: "{\"value\":\"game.exe\"}".into(),
        description: "add rule".into(),
        at: "2026-12-20T10:11:12Z".into(),
    }];
    assert!(app.mcp_status.as_ref().unwrap().enabled);
    assert_eq!(app.mcp_token.as_deref(), Some("secret"));
    assert_eq!(app.mcp_pending[0].tool, "set_rule");
}

#[test]
fn appearance_visual_cache_reuses_and_invalidates() {
    let mut app = UiApp::new(None, None);
    app.appearance_base = json!({
        "accentPreset": "cyan",
        "radius": 12,
        "material": "solid"
    });
    let first = app.current_appearance_visual();
    let second = app.current_appearance_visual();
    assert!(Rc::ptr_eq(&first, &second));
    assert_eq!(first.accent_rgb, 0x087E8B);
    assert_eq!(first.radius, 12.0);

    app.appearance_base["accentPreset"] = json!("green");
    let third = app.current_appearance_visual();
    assert!(!Rc::ptr_eq(&second, &third));
    assert_eq!(third.accent_rgb, 0x2E7D59);
    assert_eq!(
        app.appearance_visual_cache.as_ref().unwrap().0,
        app.appearance_base
    );

    app.apply_appearance_payload(
        r#"{"version":3,"settings":{"accentPreset":"purple"},"background_sha256":"sha"}"#,
    )
    .unwrap();
    let fourth = app.current_appearance_visual();
    assert!(!Rc::ptr_eq(&third, &fourth));
    assert_eq!(fourth.accent_rgb, 0x7455C3);
    assert_eq!(fourth.wallpaper_sha.as_deref(), Some("sha"));
}

#[test]
fn dns_page_is_wired_into_sidebar_and_navigation() {
    let main = normalize_source_newlines(&crate::test_sources::main_source());
    assert!(main.contains("Page::Dns => {\n                self.start_load(LoadKind::Settings);"));
    let sidebar = main
        .split("fn sidebar(&mut self")
        .nth(1)
        .expect("sidebar exists")
        .split("fn page_banner")
        .next()
        .expect("sidebar ends");
    assert!(sidebar.contains("for page in Page::SIDEBAR"));
    let pages = normalize_source_newlines(&crate::test_sources::pages_source());
    assert!(pages.contains("Page::Dns => self.page_dns(ui)"));
}

#[test]
fn sidebar_renders_unified_navigation_without_group_labels() {
    let main = normalize_source_newlines(&crate::test_sources::main_source());
    let sidebar = main
        .split("fn sidebar(&mut self")
        .nth(1)
        .expect("sidebar exists")
        .split("fn page_banner")
        .next()
        .expect("sidebar ends");
    assert!(
        !main.contains("Page::Appearance")
            && !main.contains("Page::About")
            && !main.contains("Page::Health")
            && !main.contains("Page::Mtu")
            && !main.contains("Page::Mcp"),
        "merged pages should no longer exist as standalone Page variants"
    );
    assert!(
        !sidebar.contains("sidebar_label("),
        "sidebar should not render group headings"
    );
    for group in [
        "工作台",
        "Workspace",
        "网络与工具",
        "Network & Tools",
        "应用",
        "Application",
    ] {
        assert!(
            !sidebar.contains(group),
            "sidebar still references removed group label {group}"
        );
    }
    assert_eq!(
        sidebar.matches("for page in Page::SIDEBAR {").count(),
        2,
        "both expanded and compact sidebars should iterate the visible sidebar pages"
    );
    assert!(
        !sidebar.contains("Page::RuleSets"),
        "hidden RuleSets page should not be rendered in the sidebar"
    );
    assert!(
        !sidebar.contains("规则订阅") && !sidebar.contains("Rule Subscriptions"),
        "hidden RuleSets menu labels should stay out of the sidebar"
    );
    assert!(
        sidebar.contains(".sidebar_item(&mut target, page, page.nav_label(lang))"),
        "unified sidebar should reuse each page's navigation label"
    );
    assert!(
        sidebar.contains(".icon(page.icon())"),
        "unified sidebar should preserve per-page icons"
    );
    assert_eq!(
        sidebar.matches("sidebar_item(").count(),
        1,
        "expanded sidebar should render every page through the unified item loop"
    );
    assert!(sidebar.contains("if page == Page::Blocked {"));
    assert!(sidebar.contains("item.badge(snapshot.entries.len());"));
    assert!(
        sidebar.contains(".aria_label(page.nav_label(lang))"),
        "compact sidebar should keep accessible page labels"
    );
    assert!(
        sidebar.contains("chrome.control_height = design::SIDEBAR_ITEM_HEIGHT;"),
        "compact sidebar buttons should use the taller sidebar item height"
    );
    assert!(
        !sidebar.contains(".icon_only()"),
        "compact sidebar buttons must keep the full taller clickable row"
    );
}

#[test]
fn rulesets_page_is_hidden_from_sidebar_but_still_routable() {
    assert!(Page::ALL.contains(&Page::RuleSets));
    assert!(!Page::SIDEBAR.contains(&Page::RuleSets));
    assert!(Page::SIDEBAR.contains(&Page::Plugins));
    assert_eq!(Page::SIDEBAR.len(), 9);
    for alias in ["rulesets", "rules", "rule-sets", "rule_sets"] {
        assert_eq!(
            initial_page_and_tab(Some(alias)),
            (
                Page::RuleSets,
                SettingsTab::General,
                DiagnosticsTab::Diagnostics
            ),
            "legacy deep link alias {alias} should still open RuleSets"
        );
    }
    let main = normalize_source_newlines(&crate::test_sources::main_source());
    let sidebar = main
        .split("fn sidebar(&mut self")
        .nth(1)
        .expect("sidebar exists")
        .split("fn page_banner")
        .next()
        .expect("sidebar ends");
    assert!(!sidebar.contains("Page::RuleSets"));
    assert!(main.contains("Page::RuleSets => {\n                self.load_rulesets();"));
    let routing_load = main
        .split("Page::Routing => {")
        .nth(1)
        .expect("Page::Routing load arm")
        .split("Page::RuleSets => {")
        .next()
        .expect("Page::RuleSets load arm follows");
    assert!(routing_load.contains("self.load_routing(false);"));
    assert!(
        !routing_load.contains("self.load_rulesets();"),
        "routing page should not load the hidden rule-set subscriptions view"
    );
    let pages = normalize_source_newlines(&crate::test_sources::pages_source());
    assert!(pages.contains("Page::RuleSets => self.page_rulesets(ui)"));
    let parity = normalize_source_newlines(&crate::test_sources::pages_parity_source());
    assert!(parity.contains("page_header_with(ui, lang, Page::RuleSets"));
    assert!(parity.contains("fn rule_sets_panel("));
}

#[test]
fn settings_tab_defaults_aliases_and_resets_with_backend() {
    assert_eq!(SettingsTab::default(), SettingsTab::General);
    assert_eq!(SettingsUi::default().active_tab, SettingsTab::General);
    assert_eq!(SettingsTab::from_page_alias("settings"), None);
    assert_eq!(
        SettingsTab::from_page_alias(" Appearance "),
        Some(SettingsTab::Appearance)
    );
    for alias in ["about", "updates", "UPDATE"] {
        assert_eq!(
            SettingsTab::from_page_alias(alias),
            Some(SettingsTab::About)
        );
    }
    for alias in ["mcp", "ai", "assistant"] {
        assert_eq!(SettingsTab::from_page_alias(alias), Some(SettingsTab::Mcp));
    }
    assert_eq!(DiagnosticsTab::default(), DiagnosticsTab::Diagnostics);
    assert_eq!(
        DiagnosticsUi::default().active_tab,
        DiagnosticsTab::Diagnostics
    );
    assert_eq!(DiagnosticsTab::from_page_alias("diagnostics"), None);
    for alias in ["health", "tun", "wfp"] {
        assert_eq!(
            DiagnosticsTab::from_page_alias(alias),
            Some(DiagnosticsTab::Health)
        );
    }
    assert_eq!(
        DiagnosticsTab::from_page_alias("mtu"),
        Some(DiagnosticsTab::Mtu)
    );
    assert_eq!(
        initial_page_and_tab(None),
        (
            Page::Overview,
            SettingsTab::General,
            DiagnosticsTab::Diagnostics
        )
    );
    assert_eq!(
        initial_page_and_tab(Some("settings")),
        (
            Page::Settings,
            SettingsTab::General,
            DiagnosticsTab::Diagnostics
        )
    );
    assert_eq!(
        initial_page_and_tab(Some("appearance")),
        (
            Page::Settings,
            SettingsTab::Appearance,
            DiagnosticsTab::Diagnostics
        )
    );
    for alias in ["about", "updates", "update"] {
        assert_eq!(
            initial_page_and_tab(Some(alias)),
            (
                Page::Settings,
                SettingsTab::About,
                DiagnosticsTab::Diagnostics
            )
        );
    }
    for alias in ["mcp", "ai", "assistant"] {
        assert_eq!(
            initial_page_and_tab(Some(alias)),
            (
                Page::Settings,
                SettingsTab::Mcp,
                DiagnosticsTab::Diagnostics
            )
        );
    }
    for alias in ["health", "tun", "wfp"] {
        assert_eq!(
            initial_page_and_tab(Some(alias)),
            (
                Page::Diagnostics,
                SettingsTab::General,
                DiagnosticsTab::Health
            )
        );
    }
    assert_eq!(
        initial_page_and_tab(Some("mtu")),
        (Page::Diagnostics, SettingsTab::General, DiagnosticsTab::Mtu)
    );

    let mut app = UiApp::new(None, None);
    assert_eq!(app.settings_ui.active_tab, SettingsTab::General);
    assert_eq!(app.diagnostics_ui.active_tab, DiagnosticsTab::Diagnostics);
    app.settings_ui.active_tab = SettingsTab::About;
    app.diagnostics_ui.active_tab = DiagnosticsTab::Health;
    app.apply_settings_snapshot(linkpilot_ipc::SettingsSnapshot {
        config_path: String::new(),
        settings: AppSettings::default(),
        hot_applied: false,
        restart_required: false,
        restart_reason: None,
        applied_fields: Vec::new(),
        startup_error: None,
        startup_error_path: None,
    });
    assert_eq!(app.settings_ui.active_tab, SettingsTab::About);
    assert_eq!(app.diagnostics_ui.active_tab, DiagnosticsTab::Health);
    app.reset_backend_state();
    assert_eq!(app.settings_ui.active_tab, SettingsTab::General);
    assert_eq!(app.diagnostics_ui.active_tab, DiagnosticsTab::Diagnostics);
}

#[test]
fn source_guard_normalization_accepts_crlf_checkout() {
    let crlf = "Page::Dns => {\r\n                self.start_load(LoadKind::Settings);";
    assert!(!crlf.contains("Page::Dns => {\n                self.start_load(LoadKind::Settings);"));
    assert!(normalize_source_newlines(crlf)
        .contains("Page::Dns => {\n                self.start_load(LoadKind::Settings);"));
}

#[test]
fn dns_cache_clear_handles_completion_error_and_reset() {
    let mut app = UiApp::new(None, None);
    app.dns_cache_busy = true;
    app.dns_domain_rule_domain = "example.com".into();
    app.dns_domain_rule_server = "1.1.1.1".into();
    app.dns_domain_rule_address_family = "ipv6".into();
    app.dns_domain_rule_err = Some("old".into());
    app.handle_done(
        OpTag::DnsClearCache,
        Ok(json!({
            "memory_cleared": 4,
            "persistent_cleared": false,
            "persistent_pending": true,
            "tun_running": true
        })),
    );
    assert!(!app.dns_cache_busy);
    assert!(!app.toasts.is_empty());

    app.dns_cache_busy = true;
    app.handle_done(OpTag::DnsClearCache, Err(IpcError::Protocol("boom".into())));
    assert!(!app.dns_cache_busy);
    assert!(app
        .toasts
        .iter()
        .any(|(message, kind)| *kind == ToastKind::Error && message.contains("boom")));

    app.reset_backend_state();
    assert!(!app.dns_cache_busy);
    assert!(app.dns_domain_rule_domain.is_empty());
    assert!(app.dns_domain_rule_server.is_empty());
    assert_eq!(app.dns_domain_rule_address_family, "auto");
    assert!(app.dns_domain_rule_err.is_none());
}

#[test]
fn dns_records_reply_poll_and_clear_state() {
    let mut app = UiApp::new(None, None);
    app.page = Page::Dns;
    app.inflight.insert(LoadKind::DnsRecords);
    app.dns_records_ui.request_active = true;
    app.dns_records_ui.loading = true;
    let record = linkpilot_ipc::DNSRecord {
        id: 1,
        timestamp: "2026-12-22T01:02:03Z".into(),
        domain: "example.com".into(),
        record_type: "A".into(),
        address: "203.0.113.7".into(),
        addresses: vec!["203.0.113.7".into()],
        transport: "doh".into(),
        provider: "AliDNS DoH".into(),
        server: "dns.alidns.com@223.5.5.5:443".into(),
        duration_ms: 12.5,
        success: true,
        ..Default::default()
    };
    let snapshot = DNSRecordsSnapshot {
        phase: "running".into(),
        mode: "proxy".into(),
        sampled_at: "2026-12-22T01:02:03Z".into(),
        records: vec![record],
        total: 0,
        filtered_total: 0,
        offset: 0,
        limit: 0,
    };
    app.handle_reply(
        LoadKind::DnsRecords,
        1,
        Ok(serde_json::to_value(snapshot).unwrap()),
    );
    assert!(app.dns_records_ui.has_snapshot);
    assert!(!app.dns_records_ui.loading);
    assert!(!app.dns_records_ui.request_active);
    assert_eq!(app.dns_records_ui.snapshot.records.len(), 1);
    assert_eq!(app.dns_records_ui.snapshot.phase, "running");

    app.inflight.insert(LoadKind::DnsRecords);
    app.dns_records_ui.request_active = true;
    app.handle_reply(
        LoadKind::DnsRecords,
        1,
        Err(IpcError::Protocol("boom".into())),
    );
    assert!(app.dns_records_ui.has_snapshot);
    assert!(app.dns_records_ui.load_error.contains("boom"));
    assert_eq!(app.dns_records_ui.snapshot.records.len(), 1);

    // A clear reply with a pre-clear poll still in flight discards the
    // stale poll instead of repopulating cleared rows.
    app.inflight.insert(LoadKind::DnsRecords);
    app.dns_records_ui.request_active = true;
    app.dns_records_ui.clearing = true;
    app.handle_done(OpTag::DnsClearRecords, Ok(json!({"cleared_records": 1})));
    assert!(!app.dns_records_ui.clearing);
    assert!(app.dns_records_ui.snapshot.records.is_empty());
    assert!(app.dns_records_ui.discard_next_reply);
    app.handle_reply(
        LoadKind::DnsRecords,
        1,
        Ok(json!({
            "phase": "running",
            "mode": "proxy",
            "sampled_at": "2026-12-22T01:02:04Z",
            "records": [{
                "id": 2,
                "timestamp": "2026-12-22T01:02:04Z",
                "domain": "stale.example",
                "record_type": "A",
                "address": "203.0.113.8",
                "provider": "AliDNS DoH",
                "transport": "doh",
                "success": true
            }]
        })),
    );
    assert!(!app.dns_records_ui.discard_next_reply);
    assert!(app.dns_records_ui.snapshot.records.is_empty());

    app.dns_records_ui.clearing = true;
    app.handle_done(
        OpTag::DnsClearRecords,
        Err(IpcError::Protocol("clear failed".into())),
    );
    assert!(!app.dns_records_ui.clearing);
    assert!(app
        .dns_records_ui
        .clear_error
        .as_deref()
        .is_some_and(|error| error.contains("clear failed")));
    assert_eq!(OpTag::DnsClearRecords.label(), "dns.clearRecords");
    assert_eq!(LoadKind::DnsRecords.label(), "dns-records");

    app.reset_backend_state();
    assert!(app.dns_records_ui.snapshot.records.is_empty());
    assert!(!app.dns_records_ui.has_snapshot);
    assert!(app.dns_records_ui.load_error.is_empty());
    assert!(app.dns_records_ui.clear_error.is_none());
    assert!(!app.dns_records_ui.clearing);
}

#[test]
fn dns_status_reply_preserves_snapshot_on_error_and_resets() {
    let mut app = UiApp::new(None, None);
    app.page = Page::Dns;
    app.dns_status_ui.loading = true;
    app.dns_status_ui.request_active = true;
    app.handle_reply(
        LoadKind::DnsStatus,
        1,
        Ok(json!({
            "phase": "running",
            "mode": "rule",
            "sampled_at": "2026-12-22T01:02:03Z",
            "status": {
                "policy": "auto",
                "strict": true,
                "legacy_servers": ["223.5.5.5"],
                "doh_endpoints": [{
                    "ip": "223.5.5.5",
                    "host": "dns.alidns.com",
                    "path": "/dns-query",
                    "port": 443
                }],
                "dot_endpoints": [],
                "cache_entries": 2,
                "inflight": 1,
                "queries": 10,
                "cache_hits": 4,
                "doh_successes": 3,
                "doh_failures": 1,
                "dot_successes": 0,
                "dot_failures": 0,
                "legacy_successes": 2,
                "legacy_failures": 0,
                "automatic_fallbacks": 1
            }
        })),
    );
    assert!(app.dns_status_ui.has_snapshot);
    assert!(!app.dns_status_ui.loading);
    assert!(!app.dns_status_ui.request_active);
    assert!(app.dns_status_ui.error.is_empty());
    let status = app.dns_status_ui.snapshot.status.as_ref().unwrap();
    assert_eq!(status.queries, 10);
    assert_eq!(status.doh_endpoints.len(), 1);

    app.dns_status_ui.request_active = true;
    app.dns_status_ui.refreshing = true;
    app.handle_reply(
        LoadKind::DnsStatus,
        1,
        Err(IpcError::Protocol("boom".into())),
    );
    assert!(app.dns_status_ui.has_snapshot);
    assert!(app.dns_status_ui.error.contains("boom"));
    assert!(app.dns_status_ui.error_announced);
    assert!(!app.dns_status_ui.loading);
    assert!(!app.dns_status_ui.refreshing);
    assert!(!app.dns_status_ui.request_active);
    assert_eq!(
        app.dns_status_ui.snapshot.status.as_ref().unwrap().queries,
        10
    );
    assert_eq!(
        app.toasts
            .iter()
            .filter(|(message, kind)| {
                *kind == ToastKind::Error && message.contains("DNS 观测")
            })
            .count(),
        1
    );

    // A stopped snapshot has no resolver status but is still a valid sample.
    app.handle_reply(
        LoadKind::DnsStatus,
        1,
        Ok(json!({
            "phase": "stopped",
            "mode": "rule",
            "sampled_at": "2026-12-22T01:02:04Z",
            "status": null
        })),
    );
    assert!(app.dns_status_ui.has_snapshot);
    assert!(app.dns_status_ui.error.is_empty());
    assert!(app.dns_status_ui.snapshot.status.is_none());
    assert_eq!(app.dns_status_ui.snapshot.phase, "stopped");

    // Disconnected entry marks an unsampled block idle instead of spinning.
    let mut disconnected = UiApp::new(None, None);
    disconnected.dns_status_on_page_enter();
    assert!(!disconnected.dns_status_ui.loading);
    assert!(!disconnected.dns_status_ui.request_active);

    assert_eq!(LoadKind::DnsStatus.label(), "dns-status");
    app.reset_backend_state();
    assert!(!app.dns_status_ui.has_snapshot);
    assert!(app.dns_status_ui.error.is_empty());
    assert!(app.dns_status_ui.snapshot.status.is_none());
    assert!(app.dns_status_ui.loading);
}

#[test]
fn dns_test_resolve_state_validation_and_reply() {
    let mut app = UiApp::new(None, None);
    assert_eq!(app.dns_test_ui.domain, "example.com");
    assert!(!app.dns_test_ui.open);
    app.dns_test_ui.open = true;
    app.dns_test_ui.domain.clear();
    app.start_dns_test_resolve();
    assert!(!app.dns_test_ui.loading);
    assert!(!app.dns_test_ui.error.is_empty());

    app.dns_test_ui.domain = "bad domain".into();
    app.start_dns_test_resolve();
    assert!(!app.dns_test_ui.loading);
    assert!(!app.dns_test_ui.error.is_empty());

    app.dns_test_ui.domain = "example.com".into();
    app.start_dns_test_resolve();
    assert!(!app.dns_test_ui.loading);
    assert!(app.dns_test_ui.error.is_empty());
    app.dns_test_ui.loading = true;
    app.page = Page::Dns;
    app.inflight.insert(LoadKind::DnsRecords);
    app.handle_done(
        OpTag::DnsTestResolve {
            domain: "example.com".into(),
        },
        Ok(json!({
            "engine_running": true,
            "phase": "running",
            "mode": "proxy",
            "success": true,
            "domain": "example.com",
            "record_type": "A",
            "address": "203.0.113.7",
            "addresses": ["203.0.113.7"],
            "policy": "auto",
            "adapter": "Ethernet",
            "transport": "doh",
            "provider": "AliDNS DoH",
            "server": "dns.alidns.com@223.5.5.5:443",
            "cached": true,
            "duration_ms": 12.5,
            "recorded": true,
            "record_id": 4
        })),
    );
    assert!(!app.dns_test_ui.loading);
    assert!(app.dns_test_ui.error.is_empty());
    let result = app.dns_test_ui.result.clone().expect("test result");
    assert!(result.engine_running && result.success && result.recorded);
    assert_eq!(result.address, "203.0.113.7");
    assert_eq!(result.record_id, 4);
    assert!(app.dns_records_ui.discard_next_reply);

    // Closing and reopening the dialog keeps the last input and result.
    app.dns_test_ui.open = false;
    assert_eq!(app.dns_test_ui.domain, "example.com");
    assert!(app.dns_test_ui.result.is_some());
    app.dns_test_ui.open = true;
    assert_eq!(app.dns_test_ui.domain, "example.com");
    assert!(app.dns_test_ui.result.is_some());

    app.dns_records_ui.discard_next_reply = false;
    app.dns_test_ui.loading = true;
    app.handle_done(
        OpTag::DnsTestResolve {
            domain: "example.com".into(),
        },
        Err(IpcError::Protocol("boom".into())),
    );
    assert!(!app.dns_test_ui.loading);
    assert!(app.dns_test_ui.result.is_none());
    assert!(app.dns_test_ui.error.contains("boom"));
    assert!(!app.dns_records_ui.discard_next_reply);
    assert_eq!(
        OpTag::DnsTestResolve {
            domain: "example.com".into()
        }
        .label(),
        "dns.testResolve"
    );

    // A loading test ignores duplicate submits without clearing its result.
    app.dns_test_ui.loading = true;
    app.dns_test_ui.domain = "duplicate.example".into();
    app.dns_test_ui.result = Some(Default::default());
    app.dns_test_ui.error = "previous".into();
    app.start_dns_test_resolve();
    assert!(app.dns_test_ui.loading);
    assert!(app.dns_test_ui.result.is_some());
    assert_eq!(app.dns_test_ui.error, "previous");
    assert_eq!(app.dns_test_ui.domain, "duplicate.example");

    app.dns_test_ui.open = true;
    app.dns_test_ui.domain = "other.example".into();
    app.dns_test_ui.result = Some(Default::default());
    app.dns_test_ui.error = "old".into();
    app.reset_backend_state();
    assert!(!app.dns_test_ui.open);
    assert_eq!(app.dns_test_ui.domain, "example.com");
    assert!(app.dns_test_ui.result.is_none());
    assert!(app.dns_test_ui.error.is_empty());
    assert!(!app.dns_test_ui.loading);
}

#[test]
fn routing_test_match_state_validation_and_reply() {
    let mut app = UiApp::new(None, None);
    assert!(!app.routing_test_ui.open);
    assert!(app.routing_test_ui.result.is_none());
    assert_eq!(app.routing_test_ui.domain, "");

    app.start_routing_test_match();
    assert!(!app.routing_test_ui.loading);
    assert!(!app.routing_test_ui.error.is_empty());

    app.routing_test_ui.domain = "bad domain".into();
    app.start_routing_test_match();
    assert!(!app.routing_test_ui.loading);
    assert!(!app.routing_test_ui.error.is_empty());

    app.routing_test_ui.domain = "example.com".into();
    app.routing_test_ui.port = "443".into();
    app.start_routing_test_match();
    assert!(!app.routing_test_ui.loading);
    assert!(app.routing_test_ui.error.is_empty());

    app.routing_test_ui.loading = true;
    app.handle_done(
        OpTag::RoutingTestMatch {
            domain: "example.com".into(),
            ip: String::new(),
            process_name: String::new(),
            port: Some(443),
        },
        Ok(json!({
            "matched": true,
            "matched_by": "rule",
            "outbound": "direct",
            "default_outbound": "aggregation",
            "match_order": ["process", "domain", "ip"],
            "rule_index": 1,
            "rule": {"match_type": "domain", "value": "example.com", "outbound": "direct"},
            "reason_code": "manual_rule",
            "reason": "manual rule #1 matched domain \"example.com\"",
            "port_ignored": true,
            "unavailable_rule_sets": []
        })),
    );
    assert!(!app.routing_test_ui.loading);
    assert!(app.routing_test_ui.error.is_empty());
    let result = app.routing_test_ui.result.clone().expect("match result");
    assert!(result.matched && result.port_ignored);
    assert_eq!(result.outbound, "direct");
    assert_eq!(
        result.rule.as_ref().map(|rule| rule.value.as_str()),
        Some("example.com")
    );
    assert_eq!(result.unavailable_rule_sets.len(), 0);

    app.routing_test_ui.loading = true;
    app.handle_done(
        OpTag::RoutingTestMatch {
            domain: "example.com".into(),
            ip: String::new(),
            process_name: String::new(),
            port: None,
        },
        Err(IpcError::Protocol("boom".into())),
    );
    assert!(!app.routing_test_ui.loading);
    assert!(app.routing_test_ui.result.is_none());
    assert!(app.routing_test_ui.error.contains("boom"));
    assert_eq!(
        OpTag::RoutingTestMatch {
            domain: "example.com".into(),
            ip: String::new(),
            process_name: String::new(),
            port: None,
        }
        .label(),
        "routing.testMatch"
    );

    app.routing_test_ui.open = true;
    app.routing_test_ui.domain = "other.example".into();
    app.routing_test_ui.result = Some(Default::default());
    app.routing_test_ui.error = "old".into();
    app.reset_backend_state();
    assert!(!app.routing_test_ui.open);
    assert_eq!(app.routing_test_ui.domain, "");
    assert!(app.routing_test_ui.result.is_none());
    assert!(app.routing_test_ui.error.is_empty());
    assert!(!app.routing_test_ui.loading);
}

#[test]
fn traffic_stats_reply_reset_and_error_state() {
    let mut app = UiApp::new(None, None);
    assert!(!app.connections_ui.stats.has_snapshot);
    assert_eq!(LoadKind::TrafficStats.label(), "traffic-stats");

    app.connections_ui.stats.loading = true;
    app.connections_ui.stats.request_active = true;
    app.inflight.insert(LoadKind::TrafficStats);
    app.handle_reply(
        LoadKind::TrafficStats,
        1,
        Ok(json!({
            "phase": "running",
            "mode": "proxy",
            "sampled_at": "2026-12-22T01:02:03Z",
            "session": {"download_bytes": 10, "upload_bytes": 5, "total_bytes": 15},
            "today": {"download_bytes": 20, "upload_bytes": 7, "total_bytes": 27},
            "active_connections": 1,
            "top_domains": [{
                "key": "example.com",
                "upload_bytes": 5,
                "download_bytes": 10,
                "total_bytes": 15,
                "connections": 1
            }],
            "recent_closed": [{
                "id": 9,
                "process": "curl.exe",
                "protocol": "tcp",
                "domain": "example.com",
                "outbound": "direct",
                "matched_by": "default",
                "started_at": "2026-12-22T01:02:03Z",
                "ended_at": "2026-12-22T01:02:13Z",
                "duration_ms": 10000,
                "bytes_up": 5,
                "bytes_down": 10
            }]
        })),
    );
    assert!(app.connections_ui.stats.has_snapshot);
    assert!(!app.connections_ui.stats.loading);
    assert!(!app.connections_ui.stats.request_active);
    assert!(app.connections_ui.stats.error.is_empty());
    assert_eq!(app.connections_ui.stats.snapshot.today.total_bytes, 27);
    assert_eq!(app.connections_ui.stats.snapshot.top_domains.len(), 1);
    assert_eq!(app.connections_ui.stats.snapshot.recent_closed.len(), 1);

    let toast_count = app.toasts.len();
    app.inflight.insert(LoadKind::TrafficStats);
    app.connections_ui.stats.request_active = true;
    app.handle_reply(
        LoadKind::TrafficStats,
        1,
        Err(IpcError::Protocol("stats boom".into())),
    );
    assert!(app.connections_ui.stats.has_snapshot);
    assert!(app.connections_ui.stats.error.contains("stats boom"));
    assert!(!app.connections_ui.stats.request_active);
    assert_eq!(app.toasts.len(), toast_count + 1);

    app.inflight.insert(LoadKind::TrafficStats);
    app.connections_ui.stats.request_active = true;
    app.handle_reply(
        LoadKind::TrafficStats,
        1,
        Err(IpcError::Protocol("stats boom 2".into())),
    );
    assert_eq!(app.toasts.len(), toast_count + 1);

    app.connections_ui.context_menu_id = Some(7);
    app.reset_backend_state();
    assert!(!app.connections_ui.stats.has_snapshot);
    assert!(app.connections_ui.stats.error.is_empty());
    assert!(app.connections_ui.context_menu_id.is_none());
}

#[test]
fn traffic_page_defaults_filters_scope_and_export_state() {
    let mut app = UiApp::new(None, None);
    assert_eq!(app.traffic_ui.tab, TrafficTab::Live);
    assert_eq!(app.traffic_ui.trend_range, TrafficTrendRange::FiveMinutes);
    assert_eq!(
        app.traffic_ui.detail_sort_key,
        TrafficDetailSortKey::EndedAt
    );
    assert!(!app.traffic_ui.detail_sort_ascending);
    assert!(!app.traffic_ui.ranks_expanded);
    assert_eq!(app.traffic_ui.detail_page, 0);
    assert!(app.traffic_ui.detail_query.is_empty());
    assert!(!app.traffic_export_ui.open);
    assert!(app.traffic_export_ui.error.is_none());

    app.page = Page::Connections;
    let before = app.connections_ui.poll_generation;
    app.traffic_on_page_enter();
    assert_eq!(app.connections_ui.poll_generation, before + 1);
    assert!(app.connections_ui.stats.loading);
    app.traffic_on_page_leave();
    assert_eq!(app.connections_ui.poll_generation, before + 2);

    app.connections_ui.stats.has_snapshot = true;
    app.connections_ui.stats.snapshot = linkpilot_ipc::TrafficStatsSnapshot {
        recent_closed: vec![
            linkpilot_ipc::TrafficClosedConnection {
                id: 1,
                process: "chrome.exe".into(),
                domain: "example.com".into(),
                target: "example.com:443".into(),
                outbound: "proxy-a".into(),
                adapter: "Wi-Fi".into(),
                ended_at: "2026-12-22T01:00:00Z".into(),
                duration_ms: 100,
                bytes_up: 5,
                bytes_down: 10,
                ..Default::default()
            },
            linkpilot_ipc::TrafficClosedConnection {
                id: 2,
                process: "curl.exe".into(),
                target: "10.0.0.1:80".into(),
                outbound: "direct".into(),
                adapter: "Ethernet".into(),
                ended_at: "2026-12-22T01:05:00Z".into(),
                duration_ms: 50,
                bytes_up: 100,
                bytes_down: 300,
                ..Default::default()
            },
            linkpilot_ipc::TrafficClosedConnection {
                id: 3,
                process: "chrome.exe".into(),
                domain: "cdn.test".into(),
                outbound: "proxy-a".into(),
                adapter: "Wi-Fi".into(),
                ended_at: "2026-12-22T01:03:00Z".into(),
                duration_ms: 200,
                bytes_up: 50,
                bytes_down: 50,
                ..Default::default()
            },
        ],
        ..Default::default()
    };

    let ordered: Vec<u64> = app
        .traffic_detail_filtered_rows()
        .iter()
        .map(|row| row.id)
        .collect();
    assert_eq!(ordered, vec![2, 3, 1]);
    app.traffic_ui.detail_query = "example".into();
    let ids: Vec<u64> = app
        .traffic_detail_filtered_rows()
        .iter()
        .map(|row| row.id)
        .collect();
    assert_eq!(ids, vec![1]);
    app.traffic_ui.detail_query.clear();
    app.traffic_ui.detail_outbound = "proxy-a".into();
    app.traffic_ui.detail_sort_key = TrafficDetailSortKey::Traffic;
    app.traffic_ui.detail_sort_ascending = true;
    let ids: Vec<u64> = app
        .traffic_detail_filtered_rows()
        .iter()
        .map(|row| row.id)
        .collect();
    assert_eq!(ids, vec![1, 3]);
    app.traffic_ui.detail_outbound.clear();
    app.traffic_ui.detail_process = "curl.exe".into();
    let ids: Vec<u64> = app
        .traffic_detail_filtered_rows()
        .iter()
        .map(|row| row.id)
        .collect();
    assert_eq!(ids, vec![2]);
    app.traffic_ui.detail_process.clear();
    app.traffic_ui.detail_sort_ascending = false;

    app.settings = Some(linkpilot_ipc::SettingsSnapshot {
        config_path: "C:\\cfg\\settings.json".into(),
        settings: AppSettings::default(),
        hot_applied: false,
        restart_required: false,
        restart_reason: None,
        applied_fields: Vec::new(),
        startup_error: None,
        startup_error_path: None,
    });
    app.open_traffic_export();
    assert!(app.traffic_export_ui.open);
    assert_eq!(app.traffic_export_ui.format, "json");
    assert_eq!(app.traffic_export_ui.scope, "filtered");
    assert!(app
        .traffic_export_ui
        .path
        .starts_with("C:\\cfg\\exports\\traffic-stats-"));
    assert!(app.traffic_export_ui.path.ends_with(".json"));

    app.traffic_ui.detail_query = "nothing".into();
    app.traffic_export_ui.scope = "filtered".into();
    assert!(app.traffic_detail_rows_for_scope().is_empty());
    app.traffic_export_ui.scope = "all".into();
    assert_eq!(app.traffic_detail_rows_for_scope().len(), 3);

    app.traffic_ui.detail_query.clear();
    app.connections_ui.stats.snapshot.recent_closed = (1..=305)
        .map(|id| linkpilot_ipc::TrafficClosedConnection {
            id,
            process: "proc.exe".into(),
            domain: if id == 7 {
                "match.test".into()
            } else {
                "other.test".into()
            },
            outbound: "direct".into(),
            ..Default::default()
        })
        .collect();
    app.traffic_export_ui.scope = "all".into();
    assert_eq!(
        app.traffic_detail_rows_for_scope().len(),
        linkpilot_ipc::MAX_TRAFFIC_EXPORT_RECORDS
    );
    app.traffic_ui.detail_query = "match".into();
    app.traffic_export_ui.scope = "filtered".into();
    let scoped = app.traffic_detail_rows_for_scope();
    assert_eq!(scoped.len(), 1);
    assert_eq!(scoped[0].id, 7);

    app.traffic_export_ui.path.clear();
    let toast_count = app.toasts.len();
    app.start_traffic_export();
    assert!(!app.traffic_export_ui.pending);
    assert!(app.traffic_export_ui.error.is_some());
    assert_eq!(app.toasts.len(), toast_count + 1);

    app.traffic_export_ui.path = "C:\\out\\traffic.csv".into();
    app.traffic_export_ui.format = "csv".into();
    app.start_traffic_export();
    assert!(app.traffic_export_ui.pending);
    assert!(app.traffic_export_ui.error.is_none());
    let tag = OpTag::EngineExportTrafficStats {
        path: "C:\\out\\traffic.csv".into(),
        format: "csv".into(),
        rows: Vec::new(),
    };
    assert_eq!(tag.label(), "engine.exportTrafficStats");
    app.handle_done(tag, Ok(json!("C:\\out\\traffic.csv")));
    assert!(!app.traffic_export_ui.pending);
    assert!(!app.traffic_export_ui.open);
    assert!(app.traffic_export_ui.error.is_none());
    assert_eq!(app.toasts.len(), toast_count + 3);

    app.open_traffic_export();
    assert_eq!(app.traffic_export_ui.format, "csv");
    assert!(app.traffic_export_ui.path.ends_with(".csv"));
    app.traffic_export_ui.pending = true;
    app.handle_done(
        OpTag::EngineExportTrafficStats {
            path: "p".into(),
            format: "json".into(),
            rows: Vec::new(),
        },
        Err(IpcError::Protocol("disk full".into())),
    );
    assert!(!app.traffic_export_ui.pending);
    assert!(app.traffic_export_ui.open);
    assert!(app
        .traffic_export_ui
        .error
        .as_deref()
        .is_some_and(|error| error.contains("disk full")));
    app.close_traffic_export();
    assert!(!app.traffic_export_ui.open);
    assert!(app.traffic_export_ui.error.is_none());

    app.traffic_ui.tab = TrafficTab::Details;
    app.traffic_ui.trend_range = TrafficTrendRange::Week;
    app.traffic_ui.detail_sort_key = TrafficDetailSortKey::Domain;
    app.traffic_ui.detail_sort_ascending = true;
    app.traffic_ui.detail_process = "proc.exe".into();
    app.traffic_ui.detail_page = 4;
    app.traffic_ui.ranks_expanded = true;
    app.reset_backend_state();
    assert_eq!(app.traffic_ui.tab, TrafficTab::Live);
    assert_eq!(app.traffic_ui.trend_range, TrafficTrendRange::FiveMinutes);
    assert_eq!(
        app.traffic_ui.detail_sort_key,
        TrafficDetailSortKey::EndedAt
    );
    assert!(!app.traffic_ui.detail_sort_ascending);
    assert!(app.traffic_ui.detail_process.is_empty());
    assert_eq!(app.traffic_ui.detail_page, 0);
    assert!(!app.traffic_ui.ranks_expanded);
    assert!(!app.traffic_export_ui.open);
    assert!(!app.traffic_export_ui.pending);
}

#[test]
fn startup_loads_defer_page_specific_snapshots() {
    assert_eq!(STARTUP_LOADS.len(), 5);
    assert!(STARTUP_LOADS.contains(&LoadKind::Settings));
    assert!(STARTUP_LOADS.contains(&LoadKind::Engine));
    assert!(STARTUP_LOADS.contains(&LoadKind::Tray));
    assert!(STARTUP_LOADS.contains(&LoadKind::Adapters));
    assert!(STARTUP_LOADS.contains(&LoadKind::Appearance));
    for deferred in [
        LoadKind::Autostart,
        LoadKind::About,
        LoadKind::Connections,
        LoadKind::TrafficStats,
        LoadKind::DnsRecords,
        LoadKind::Blocked,
        LoadKind::Routing,
        LoadKind::RuleSets,
        LoadKind::Diagnostics,
        LoadKind::NetworkCheck,
        LoadKind::Logs,
        LoadKind::Updater,
        LoadKind::UpdateHistory,
        LoadKind::UpdateBackups,
        LoadKind::UpdatePartials,
        LoadKind::UpdateRecovery,
    ] {
        assert!(!STARTUP_LOADS.contains(&deferred));
    }
    let runtime = normalize_source_newlines(&crate::test_sources::main_source());
    let load_settings = runtime
        .split("Page::Settings => {")
        .nth(1)
        .expect("Page::Settings load arm")
        .split("pub(crate) fn load_settings_tab")
        .next()
        .expect("Page::Settings arm ends");
    for marker in [
        "self.start_load(LoadKind::Settings);",
        "self.start_load(LoadKind::Autostart);",
        "self.load_settings_tab(self.settings_ui.active_tab);",
    ] {
        assert!(
            load_settings.contains(marker),
            "Settings page entry missing lazy load: {marker}"
        );
    }
    let load_tab = runtime
        .split("pub(crate) fn load_settings_tab")
        .nth(1)
        .expect("load_settings_tab exists")
        .split("\n    }\n\n    pub(crate) fn overview_poll_active")
        .next()
        .expect("load_settings_tab ends");
    let appearance_arm = load_tab
        .split("SettingsTab::Appearance => {")
        .nth(1)
        .expect("Appearance tab arm")
        .split("SettingsTab::About => {")
        .next()
        .expect("Appearance arm ends");
    assert!(appearance_arm.contains("self.start_load(LoadKind::Appearance);"));
    let about_arm = load_tab
        .split("SettingsTab::About => {")
        .nth(1)
        .expect("About tab arm");
    for marker in [
        "self.start_load(LoadKind::About);",
        "self.start_load(LoadKind::Updater);",
        "self.start_load(LoadKind::UpdateHistory);",
        "self.start_load(LoadKind::UpdateBackups);",
        "self.start_load(LoadKind::UpdatePartials);",
        "self.start_load(LoadKind::UpdateRecovery);",
    ] {
        assert!(about_arm.contains(marker), "About tab missing {marker}");
    }
    let mcp_arm = load_tab
        .split("SettingsTab::Mcp => {")
        .nth(1)
        .expect("MCP tab arm");
    for marker in ["OpTag::McpStatus", "OpTag::McpPending"] {
        assert!(mcp_arm.contains(marker), "MCP tab missing {marker}");
    }
    for forbidden in [
        "LoadKind::About",
        "LoadKind::Updater",
        "LoadKind::UpdateHistory",
        "LoadKind::UpdateBackups",
        "LoadKind::UpdatePartials",
        "LoadKind::UpdateRecovery",
    ] {
        assert!(
            !load_settings.contains(forbidden),
            "enter Settings should defer {forbidden} until its tab opens"
        );
    }
}

#[test]
fn tray_signature_is_compact_and_tracks_phase() {
    let mut app = UiApp::new(None, None);
    assert_eq!(app.tray_signature() & 0b101, 0b001);
    app.lang = Lang::En;
    assert_eq!(app.tray_signature() & 0b101, 0);
    app.engine = Some(EngineSnapshot {
        phase: "running".into(),
        ..EngineSnapshot::default()
    });
    assert_eq!(app.engine_phase(), "running");
    assert_eq!(app.tray_signature() & 0b101, 0b100);
    app.lang = Lang::Zh;
    assert_eq!(app.tray_signature() & 0b101, 0b101);
    app.engine = Some(EngineSnapshot {
        phase: "stopped".into(),
        ..EngineSnapshot::default()
    });
    assert_eq!(app.tray_signature() & 0b101, 0b001);
    app.engine_busy = Some(EngineBusy::Restart);
    assert_eq!(app.tray_signature() & 0b1000, 0b1000);
}

#[test]
fn settings_update_uses_backend_hot_reload_metadata() {
    let snapshot = |hot_applied: bool,
                    restart_required: bool,
                    restart_reason: Option<&str>,
                    applied_fields: &[&str]| {
        serde_json::to_value(SettingsSnapshot {
            config_path: String::new(),
            settings: AppSettings::default(),
            hot_applied,
            restart_required,
            restart_reason: restart_reason.map(str::to_string),
            applied_fields: applied_fields.iter().map(|field| (*field).into()).collect(),
            startup_error: None,
            startup_error_path: None,
        })
        .unwrap()
    };
    let mut app = UiApp::new(None, None);
    app.engine = Some(EngineSnapshot {
        phase: "running".into(),
        mode: "tun".into(),
        ..EngineSnapshot::default()
    });

    app.handle_done(
        OpTag::SettingsUpdate {
            settings: AppSettings::default(),
            fields: vec!["dns_domain_rules".into()],
        },
        Ok(snapshot(
            true,
            false,
            None,
            &["dns_domain_rules", "dns_rewrites"],
        )),
    );
    let (message, kind) = app.toasts.last().expect("hot apply toast");
    assert_eq!(*kind, ToastKind::Success);
    assert!(message.contains("已生效"), "message: {message}");

    app.toasts.clear();
    app.handle_done(
        OpTag::SettingsUpdate {
            settings: AppSettings::default(),
            fields: vec!["dns_mode".into()],
        },
        Ok(snapshot(false, true, Some("dns_mode_changed"), &[])),
    );
    let (message, kind) = app.toasts.last().expect("restart warning toast");
    assert_eq!(*kind, ToastKind::Warning);
    assert!(message.contains("重启 TUN"), "message: {message}");

    // Restart warnings take precedence over hot-apply success if both flags
    // are ever set; the UI must never hide a pending restart requirement.
    app.toasts.clear();
    app.handle_done(
        OpTag::SettingsUpdate {
            settings: AppSettings::default(),
            fields: vec!["dns_mode".into()],
        },
        Ok(snapshot(true, true, Some("dns_mode_changed"), &[])),
    );
    assert_eq!(
        app.toasts.last().map(|(_, kind)| *kind),
        Some(ToastKind::Warning)
    );

    // Backend metadata, not a field-name heuristic, decides whether to warn:
    // a DNS field save with neither flag is a normal successful save.
    app.toasts.clear();
    app.handle_done(
        OpTag::SettingsUpdate {
            settings: AppSettings::default(),
            fields: vec!["dns_domain_rules".into()],
        },
        Ok(snapshot(false, false, None, &[])),
    );
    let (message, kind) = app.toasts.last().expect("normal save toast");
    assert_eq!(*kind, ToastKind::Success);
    assert!(message.contains("设置已保存"), "message: {message}");
    assert!(!message.contains("重启 TUN"), "message: {message}");
}

#[test]
fn dns_tun_restart_reason_tracks_running_tun_and_dns_reasons() {
    let mut app = UiApp::new(None, None);
    app.engine = Some(EngineSnapshot {
        phase: "running".into(),
        mode: "tun".into(),
        ..EngineSnapshot::default()
    });
    app.routing_ui.restart_required = true;
    app.routing_ui.restart_reason = "dns_domain_rules_changed".into();
    assert!(app.engine_tun_running());
    assert_eq!(
        app.dns_tun_restart_reason(),
        Some("dns_domain_rules_changed")
    );
    for reason in [
        "dns_mode_changed",
        "dns_policy_changed",
        "dns_egress_changed",
        "dns_rewrites_changed",
        "enable_fakeip",
    ] {
        app.routing_ui.restart_reason = reason.into();
        assert_eq!(app.dns_tun_restart_reason(), Some(reason));
    }
    app.routing_ui.restart_reason = "rules_changed".into();
    assert_eq!(app.dns_tun_restart_reason(), None);
    app.routing_ui.restart_reason = "dns_domain_rules_changed".into();
    app.routing_ui.restart_required = false;
    assert_eq!(app.dns_tun_restart_reason(), None);
    app.routing_ui.restart_required = true;
    app.engine.as_mut().unwrap().mode = "proxy".into();
    assert!(!app.engine_tun_running());
    assert_eq!(app.dns_tun_restart_reason(), None);
    app.engine.as_mut().unwrap().mode = "tun".into();
    app.engine.as_mut().unwrap().phase = "degraded".into();
    assert_eq!(
        app.dns_tun_restart_reason(),
        Some("dns_domain_rules_changed")
    );
    app.engine = None;
    assert!(!app.engine_tun_running());
}

#[test]
fn engine_restart_op_clears_busy_and_reports_snapshot_or_error() {
    let mut app = UiApp::new(None, None);
    assert_eq!(OpTag::EngineRestart.label(), "engine.restart");
    assert_eq!(
        OpTag::EngineRestart.engine_busy(),
        Some(EngineBusy::Restart)
    );
    assert_eq!(
        OpTag::EngineStart { mode: None }.engine_busy(),
        Some(EngineBusy::Start)
    );
    assert_eq!(OpTag::EngineStop.engine_busy(), Some(EngineBusy::Stop));
    assert_eq!(OpTag::AdapterRefresh.engine_busy(), None);

    app.engine_busy = Some(EngineBusy::Restart);
    app.mutating = 1;
    app.handle_message(Msg::Done {
        tag: OpTag::EngineRestart,
        elapsed_ms: 1,
        result: Ok(json!({
            "phase": "running",
            "mode": "proxy",
            "weighted": false,
            "core_connected": true,
            "core_elevated": false,
            "download_bps": 0.0,
            "upload_bps": 0.0,
            "connections": 0,
            "session_bytes": 0
        })),
    });
    assert_eq!(app.engine_busy, None);
    assert_eq!(app.mutating, 0);
    assert_eq!(
        app.engine.as_ref().map(|snapshot| snapshot.phase.as_str()),
        Some("running")
    );
    assert_eq!(app.routing_ui.engine_phase, "running");
    assert_eq!(app.routing_ui.engine_mode, "proxy");
    assert!(!app.toasts.iter().any(|(_, kind)| *kind == ToastKind::Error));
    assert!(!app.toasts.is_empty());

    app.engine_busy = Some(EngineBusy::Restart);
    app.mutating = 1;
    app.handle_message(Msg::Done {
        tag: OpTag::EngineRestart,
        elapsed_ms: 1,
        result: Err(IpcError::Protocol("restart failed".into())),
    });
    assert_eq!(app.engine_busy, None);
    assert_eq!(app.mutating, 0);
    assert!(app
        .toasts
        .iter()
        .any(|(message, kind)| *kind == ToastKind::Error && message.contains("restart failed")));

    app.engine_busy = Some(EngineBusy::Restart);
    app.reset_backend_state();
    assert_eq!(app.engine_busy, None);
}

fn scheduling_test_adapter(id: &str, selected: bool, weight: i32) -> AdapterView {
    AdapterView {
        id: id.into(),
        name: id.into(),
        selected,
        weight,
        operational: true,
        kind: "ethernet".into(),
        ..AdapterView::default()
    }
}

fn scheduling_test_app(lang: Lang) -> UiApp {
    let mut app = UiApp::new(None, None);
    app.lang = lang;
    let settings = AppSettings {
        mode: "tun".into(),
        strategy: Some("round-robin".into()),
        weighted: false,
        selected_adapter_ids: vec!["Ethernet".into(), "Wi-Fi".into()],
        adapter_weights: HashMap::from([("Ethernet".to_string(), 3), ("Wi-Fi".to_string(), 2)]),
        ..AppSettings::default()
    };
    app.settings = Some(SettingsSnapshot {
        config_path: String::new(),
        settings: settings.clone(),
        hot_applied: false,
        restart_required: false,
        restart_reason: None,
        applied_fields: Vec::new(),
        startup_error: None,
        startup_error_path: None,
    });
    app.settings_draft = Some(settings);
    app.engine = Some(EngineSnapshot {
        phase: "running".into(),
        mode: "tun".into(),
        strategy: Some("round-robin".into()),
        weighted: false,
        ..EngineSnapshot::default()
    });
    app.adapters = vec![
        scheduling_test_adapter("Ethernet", true, 3),
        scheduling_test_adapter("Wi-Fi", true, 2),
    ];
    app.scheduling.baseline = Some(app.current_scheduling_snapshot());
    app
}

#[test]
fn scheduling_snapshot_normalizes_mode_strategy_weights_and_order() {
    let snapshot = SchedulingSnapshot {
        mode: " rule ".into(),
        strategy: "bogus".into(),
        adapters: vec![
            SchedulingAdapterSnapshot {
                id: "Wi-Fi".into(),
                selected: true,
                weight: 0,
            },
            SchedulingAdapterSnapshot {
                id: "Ethernet".into(),
                selected: false,
                weight: 250,
            },
        ],
    }
    .normalized();
    assert_eq!(snapshot.mode, "tun");
    assert_eq!(snapshot.strategy, "round-robin");
    assert_eq!(
        snapshot
            .adapters
            .iter()
            .map(|adapter| adapter.id.as_str())
            .collect::<Vec<_>>(),
        vec!["Ethernet", "Wi-Fi"]
    );
    assert_eq!(snapshot.adapters[0].weight, 100);
    assert_eq!(snapshot.adapters[1].weight, 1);
    assert_eq!(
        crate::app::scheduling::normalize_scheduling_mode("proxy"),
        "proxy"
    );
    assert_eq!(
        crate::app::scheduling::normalize_scheduling_mode("tun"),
        "tun"
    );
    assert_eq!(
        crate::app::scheduling::normalize_scheduling_mode("bogus"),
        "tun"
    );
}

#[test]
fn scheduling_persisted_mode_and_strategy_fallbacks() {
    let mut app = scheduling_test_app(Lang::Zh);
    assert_eq!(
        app.persisted_scheduling_mode_strategy(),
        ("tun".to_string(), "round-robin".to_string())
    );
    // An invalid engine mode falls back to the persisted settings mode.
    app.engine.as_mut().unwrap().mode = "rule".into();
    app.settings.as_mut().unwrap().settings.mode = "proxy".into();
    assert_eq!(app.persisted_scheduling_mode_strategy().0, "proxy");
    // An unknown strategy falls back to the weighted flag.
    app.engine.as_mut().unwrap().strategy = Some("bogus".into());
    app.settings.as_mut().unwrap().settings.strategy = None;
    app.engine.as_mut().unwrap().weighted = true;
    assert_eq!(app.persisted_scheduling_mode_strategy().1, "weighted");
    // A known persisted settings strategy wins over the weighted flag when
    // the engine has no strategy of its own.
    app.engine.as_mut().unwrap().strategy = None;
    app.settings.as_mut().unwrap().settings.strategy = Some("latency-first".into());
    assert_eq!(app.persisted_scheduling_mode_strategy().1, "latency-first");
    // Unknown modes everywhere normalize to tun.
    app.engine.as_mut().unwrap().mode = "bad".into();
    app.settings.as_mut().unwrap().settings.mode = "bad".into();
    assert_eq!(app.persisted_scheduling_mode_strategy().0, "tun");
}

#[test]
fn scheduling_save_success_updates_state_without_toast() {
    let mut app = scheduling_test_app(Lang::Zh);
    app.scheduling.strategy = Some("weighted".into());
    app.adapters[0].weight = 12;
    app.adapters[1].selected = false;
    let submitted = app.current_scheduling_snapshot();
    app.scheduling.inflight = Some(submitted.clone());
    app.scheduling.pending = Some(submitted.clone());
    let reply = app.adapters.clone();
    app.finish_scheduling_save(Ok(reply));
    assert!(app.scheduling.inflight.is_none());
    assert!(app.scheduling.pending.is_none());
    assert!(app.scheduling.error.is_none());
    assert!(app.scheduling.failed.is_none());
    assert!(app.scheduling.applied);
    assert!(app.scheduling.strategy.is_none());
    assert_eq!(app.scheduling.baseline.as_ref(), Some(&submitted));
    let engine = app.engine.as_ref().unwrap();
    assert_eq!(engine.mode, "tun");
    assert_eq!(engine.strategy.as_deref(), Some("weighted"));
    assert!(engine.weighted);
    let settings = &app.settings.as_ref().unwrap().settings;
    assert_eq!(settings.strategy.as_deref(), Some("weighted"));
    assert!(settings.weighted);
    assert_eq!(settings.selected_adapter_ids, vec!["Ethernet".to_string()]);
    assert_eq!(settings.adapter_weights.get("Ethernet"), Some(&12));
    assert_eq!(settings.adapter_weights.get("Wi-Fi"), Some(&2));
    let draft = app.settings_draft.as_ref().unwrap();
    assert_eq!(draft.strategy.as_deref(), Some("weighted"));
    assert_eq!(draft.adapter_weights.get("Ethernet"), Some(&12));
    assert_eq!(app.adapters[0].weight, 12);
    assert!(!app.adapters[1].selected);
    assert!(app.toasts.is_empty());
}

#[test]
fn scheduling_save_failure_rolls_back_and_retry_uses_failed_snapshot() {
    let mut app = scheduling_test_app(Lang::Zh);
    app.scheduling.strategy = Some("weighted".into());
    app.adapters[0].weight = 9;
    app.adapters[1].selected = false;
    let target = app.current_scheduling_snapshot();
    app.request_scheduling_save();
    assert!(app.scheduling.inflight.is_none());
    assert!(app.scheduling.pending.is_none());
    assert_eq!(app.scheduling.failed.as_ref(), Some(&target));
    assert!(app
        .scheduling
        .error
        .as_deref()
        .unwrap()
        .contains("后端未连接"));
    assert!(!app.scheduling.applied);
    assert_eq!(app.scheduling.strategy.as_deref(), Some("round-robin"));
    assert_eq!(app.adapters[0].weight, 3);
    assert_eq!(app.adapters[1].weight, 2);
    assert!(app.adapters[1].selected);

    app.lang = Lang::En;
    app.scheduling.strategy = Some("weighted".into());
    app.adapters[0].weight = 9;
    app.request_scheduling_save();
    assert!(app
        .scheduling
        .error
        .as_deref()
        .unwrap()
        .contains("Backend is not connected"));

    app.scheduling.failed = Some(target.clone());
    app.scheduling.error = Some("previous".into());
    app.retry_scheduling_save();
    assert_eq!(app.scheduling.failed.as_ref(), Some(&target));
    assert!(app.scheduling.error.is_some());
    assert_eq!(app.adapters[0].weight, 3);
    assert!(app.adapters[1].selected);

    app.scheduling.applied = true;
    app.clear_scheduling_feedback_for_edit();
    assert!(app.scheduling.error.is_none());
    assert!(app.scheduling.failed.is_none());
    assert!(!app.scheduling.applied);
}

#[test]
fn scheduling_failure_with_pending_rolls_back_and_targets_pending() {
    let mut app = scheduling_test_app(Lang::Zh);
    app.scheduling.strategy = Some("weighted".into());
    app.adapters[0].weight = 10;
    let inflight = app.current_scheduling_snapshot();
    app.scheduling.inflight = Some(inflight);
    app.adapters[0].weight = 20;
    let pending = app.current_scheduling_snapshot();
    app.scheduling.pending = Some(pending.clone());
    app.finish_scheduling_save(Err("save failed".into()));
    assert_eq!(app.scheduling.failed.as_ref(), Some(&pending));
    assert!(app.scheduling.inflight.is_none());
    assert!(app.scheduling.pending.is_none());
    assert_eq!(app.scheduling.error.as_deref(), Some("save failed"));
    assert_eq!(app.adapters[0].weight, 3);
    assert_eq!(app.scheduling.strategy.as_deref(), Some("round-robin"));
}

#[test]
fn scheduling_request_coalesces_inflight_and_ignores_unchanged_draft() {
    let mut app = scheduling_test_app(Lang::Zh);
    app.request_scheduling_save();
    assert!(app.scheduling.inflight.is_none());
    assert!(app.scheduling.pending.is_none());
    assert!(app.scheduling.error.is_none());

    app.scheduling.strategy = Some("weighted".into());
    let inflight = app.current_scheduling_snapshot();
    app.scheduling.inflight = Some(inflight.clone());
    app.adapters[0].weight = 15;
    app.request_scheduling_save();
    let pending = app.scheduling.pending.clone().expect("pending snapshot");
    assert_eq!(pending.adapters[0].weight, 15);
    // Another edit replaces the pending snapshot instead of starting a save.
    app.adapters[0].weight = 20;
    app.request_scheduling_save();
    assert_eq!(
        app.scheduling.pending.as_ref().unwrap().adapters[0].weight,
        20
    );
    assert_eq!(app.scheduling.inflight.as_ref(), Some(&inflight));
    // Returning to the in-flight snapshot cancels the pending follow-up.
    app.adapters[0].weight = 3;
    app.request_scheduling_save();
    assert!(app.scheduling.pending.is_none());
    assert_eq!(app.scheduling.inflight.as_ref(), Some(&inflight));
}

#[test]
fn scheduling_adopt_sync_and_errors_preserve_local_draft() {
    let mut app = scheduling_test_app(Lang::Zh);
    app.adapters[0].weight = 8;
    let baseline_before = app.scheduling.baseline.clone();
    let refreshed = vec![
        scheduling_test_adapter("Ethernet", true, 4),
        scheduling_test_adapter("Wi-Fi", false, 1),
    ];
    assert!(!app.adopt_adapters_snapshot(refreshed.clone()));
    assert_eq!(app.adapters[0].weight, 8);
    app.sync_scheduling_from_persisted();
    assert_eq!(app.scheduling.baseline, baseline_before);

    app.adapters[0].weight = 3;
    app.scheduling.error = Some("old error".into());
    app.scheduling.applied = true;
    app.engine.as_mut().unwrap().mode = "rule".into();
    app.settings.as_mut().unwrap().settings.mode = "proxy".into();
    app.sync_scheduling_from_persisted();
    assert_eq!(app.scheduling.baseline.as_ref().unwrap().mode, "proxy");
    assert_eq!(app.scheduling.error.as_deref(), Some("old error"));
    assert!(app.scheduling.applied);

    assert!(app.adopt_adapters_snapshot(refreshed.clone()));
    assert_eq!(app.adapters[0].weight, 4);
    assert!(app.adapters_err.is_none());
    assert_eq!(
        app.scheduling.baseline.as_ref().unwrap().adapters[0].weight,
        4
    );

    app.scheduling.inflight = Some(app.current_scheduling_snapshot());
    let mut while_inflight = refreshed.clone();
    while_inflight[0].weight = 33;
    assert!(!app.adopt_adapters_snapshot(while_inflight));
    assert_eq!(app.adapters[0].weight, 4);
    app.scheduling.inflight = None;

    app.adapters[0].weight = 9;
    app.handle_adapters_load_error("boom".into());
    assert_eq!(app.adapters[0].weight, 9);
    app.adapters[0].weight = 4;
    app.handle_adapters_load_error("boom".into());
    assert!(app.adapters.is_empty());
    assert_eq!(app.adapters_err.as_deref(), Some("boom"));
    assert!(app.scheduling.baseline.is_none());
    assert!(app.scheduling.strategy.is_none());

    app.scheduling.strategy = Some("weighted".into());
    app.scheduling.error = Some("x".into());
    app.reset_backend_state();
    assert!(app.scheduling.baseline.is_none());
    assert!(app.scheduling.inflight.is_none());
    assert!(app.scheduling.pending.is_none());
    assert!(app.scheduling.error.is_none());
    assert!(app.scheduling.failed.is_none());
    assert!(!app.scheduling.applied);
    assert!(app.scheduling.strategy.is_none());
}

#[test]
fn scheduling_sync_preserves_valid_strategy_override_before_first_baseline() {
    let mut app = scheduling_test_app(Lang::Zh);
    app.scheduling.baseline = None;
    app.scheduling.strategy = Some("weighted".into());
    app.sync_scheduling_from_persisted();
    assert_eq!(app.scheduling.strategy.as_deref(), Some("weighted"));
    assert!(app.scheduling.baseline.is_some());

    app.scheduling.baseline = None;
    app.scheduling.strategy = Some("bogus".into());
    app.sync_scheduling_from_persisted();
    assert!(app.scheduling.strategy.is_none());
}

#[test]
fn engine_start_mode_draft_survives_errors_and_clears_on_success_and_reset() {
    let mut app = UiApp::new(None, None);
    let start = || OpTag::EngineStart {
        mode: Some("proxy".into()),
    };
    let snapshot = || {
        Ok(json!({
            "phase": "running",
            "mode": "proxy",
            "weighted": false,
            "core_connected": true,
            "core_elevated": false,
            "download_bps": 0.0,
            "upload_bps": 0.0,
            "connections": 0,
            "session_bytes": 0
        }))
    };
    app.engine_start_mode_draft = Some("proxy".into());
    app.handle_done(start(), Err(IpcError::Protocol("start failed".into())));
    assert_eq!(app.engine_start_mode_draft.as_deref(), Some("proxy"));
    app.handle_done(start(), snapshot());
    assert!(app.engine_start_mode_draft.is_none());
    app.engine_start_mode_draft = Some("tun".into());
    app.reset_backend_state();
    assert!(app.engine_start_mode_draft.is_none());
}

#[test]
fn overview_poll_state_coalesces_timers_and_ignores_stale_generations() {
    let mut state = OverviewPollState::default();
    let first = state.schedule().expect("first timer");
    assert!(state.is_scheduled());
    assert!(
        state.schedule().is_none(),
        "an outstanding timer must not be duplicated"
    );
    assert!(state.timer_fired(first));
    assert!(!state.is_scheduled());

    let second = state.schedule().expect("next timer");
    assert_ne!(second, first);
    state.cancel();
    assert!(!state.is_scheduled());
    assert!(
        !state.timer_fired(second),
        "a canceled generation must be ignored"
    );

    let third = state.schedule().expect("timer after cancel");
    assert_ne!(third, second);
    assert!(!state.timer_fired(first));
    assert!(!state.timer_fired(second));
    assert!(state.timer_fired(third));
}

#[test]
fn connected_status_text_omits_cpui_suffix_in_both_languages() {
    assert_eq!(connected_status_text(Lang::Zh), "已连接");
    assert_eq!(connected_status_text(Lang::En), "connected");
    for text in [
        connected_status_text(Lang::Zh),
        connected_status_text(Lang::En),
    ] {
        assert!(!text.contains("cpui"));
        assert!(!text.contains('-'));
    }
    let source = crate::test_sources::main_source();
    let title_bar = source
        .split("fn title_bar(&mut self")
        .nth(1)
        .expect("title bar");
    let status_section = title_bar
        .split("let toggle_label")
        .next()
        .expect("title bar status section");
    assert!(status_section.contains("connected_status_text(lang)"));
    assert!(!status_section.contains("backend_version"));
    assert!(!status_section.contains(" · "));
}

#[test]
fn overview_poll_runs_only_on_connected_overview() {
    for page in Page::ALL {
        assert_eq!(
            overview_poll_allowed(page, true),
            page == Page::Overview,
            "only Overview may poll while connected"
        );
        assert!(!overview_poll_allowed(page, false));
    }
    assert_eq!(OVERVIEW_SPEED_POLL_INTERVAL, Duration::from_millis(1000));
}

#[test]
fn overview_poll_cancels_on_leave_disconnect_reset_and_enter() {
    let mut app = UiApp::new(None, None);
    app.page = Page::Overview;
    let first = app.overview_poll.schedule().expect("scheduled");
    app.overview_on_page_leave();
    assert!(!app.overview_poll.is_scheduled());
    assert!(!app.overview_poll_tick(first));
    assert!(!app.inflight.contains(&LoadKind::Engine));

    let second = app.overview_poll.schedule().expect("rescheduled");
    app.overview_on_page_enter();
    assert!(!app.overview_poll.is_scheduled());
    assert!(!app.overview_poll_tick(second));

    let third = app
        .overview_poll
        .schedule()
        .expect("scheduled before reset");
    app.reset_backend_state();
    assert!(!app.overview_poll.is_scheduled());
    assert!(!app.overview_poll.timer_fired(third));

    let fourth = app
        .overview_poll
        .schedule()
        .expect("scheduled before close");
    app.handle_message(Msg::Closed {
        code: Some(1),
        stderr_tail: String::new(),
    });
    assert!(!app.overview_poll.is_scheduled());
    assert!(!app.overview_poll.timer_fired(fourth));
    assert!(!app.overview_poll_tick(fourth));
    assert!(!app.inflight.contains(&LoadKind::Engine));
}

#[test]
fn dns_cache_dialog_load_delete_and_reset_state() {
    let mut app = UiApp::new(None, None);
    app.open_dns_cache();
    assert!(app.dns_cache_ui.open);
    assert!(!app.dns_cache_ui.error.is_empty());
    app.close_dns_cache();
    assert!(!app.dns_cache_ui.open);

    app.dns_cache_ui.open = true;
    app.dns_cache_ui.request = 1;
    app.dns_cache_ui.loading = true;
    app.handle_done(
        OpTag::DnsCacheEntries { request: 1 },
        Ok(json!({
            "phase": "running",
            "mode": "proxy",
            "sampled_at": "2026-12-22T01:02:03Z",
            "total": 2,
            "entries": [
                {
                    "id": "id-1",
                    "domain": "example.com",
                    "record_type": "A",
                    "address": "203.0.113.7",
                    "addresses": ["203.0.113.7"],
                    "policy": "auto",
                    "transport": "doh",
                    "provider": "AliDNS DoH",
                    "server": "dns.alidns.com@223.5.5.5:443",
                    "expires_at": "2026-12-22T01:03:03Z",
                    "ttl_seconds": 60
                },
                {
                    "id": "id-2",
                    "domain": "api.example",
                    "record_type": "AAAA",
                    "address": "2001:db8::1",
                    "expires_at": "2026-12-22T01:03:03Z",
                    "ttl_seconds": 30
                }
            ]
        })),
    );
    assert!(app.dns_cache_ui.has_snapshot);
    assert!(!app.dns_cache_ui.loading);
    assert_eq!(app.dns_cache_ui.snapshot.entries.len(), 2);
    assert_eq!(app.dns_cache_ui.snapshot.total, 2);
    assert!(app.dns_cache_ui.error.is_empty());

    app.dns_cache_ui.request = 2;
    app.handle_done(
        OpTag::DnsCacheEntries { request: 1 },
        Ok(json!({"phase": "running", "entries": [], "total": 0})),
    );
    assert_eq!(app.dns_cache_ui.snapshot.entries.len(), 2);

    app.delete_dns_cache_entry("id-1");
    assert_eq!(app.dns_cache_ui.deleting_id, "id-1");
    app.handle_done(
        OpTag::DnsDeleteCacheEntry {
            id: "id-1".into(),
            request: 2,
        },
        Ok(json!({"deleted": true})),
    );
    assert!(app.dns_cache_ui.deleting_id.is_empty());
    assert_eq!(app.dns_cache_ui.snapshot.entries.len(), 1);
    assert_eq!(app.dns_cache_ui.snapshot.total, 1);
    assert!(app.dns_cache_ui.delete_error.is_none());
    assert!(!app.toasts.is_empty());

    app.handle_done(
        OpTag::DnsDeleteCacheEntry {
            id: "gone".into(),
            request: 2,
        },
        Ok(json!({"deleted": false})),
    );
    assert!(app.dns_cache_ui.delete_error.is_some());
    app.dns_cache_ui.deleting_id = "id-2".into();
    app.handle_done(
        OpTag::DnsDeleteCacheEntry {
            id: "id-2".into(),
            request: 2,
        },
        Err(IpcError::Protocol("boom".into())),
    );
    assert!(app.dns_cache_ui.deleting_id.is_empty());
    assert!(app
        .dns_cache_ui
        .delete_error
        .as_deref()
        .is_some_and(|error| error.contains("boom")));

    app.dns_cache_ui.deleting_id.clear();
    app.delete_dns_cache_entry("   ");
    assert!(app.dns_cache_ui.deleting_id.is_empty());
    assert_eq!(
        OpTag::DnsCacheEntries { request: 1 }.label(),
        "dns.cacheEntries"
    );
    assert_eq!(
        OpTag::DnsDeleteCacheEntry {
            id: "id".into(),
            request: 1
        }
        .label(),
        "dns.deleteCacheEntry"
    );

    app.reset_backend_state();
    assert!(!app.dns_cache_ui.open);
    assert!(!app.dns_cache_ui.has_snapshot);
    assert!(app.dns_cache_ui.snapshot.entries.is_empty());
    assert!(app.dns_cache_ui.error.is_empty());
    assert!(app.dns_cache_ui.query.is_empty());
}

#[test]
fn dns_export_dialog_scope_validation_and_reply_state() {
    let mut app = UiApp::new(None, None);
    app.dns_history_type = DnsRecordTypeFilter::A;
    app.dns_history_outcome = DnsOutcomeFilter::All;
    app.dns_history_query = "example".into();
    app.dns_records_ui.has_snapshot = true;
    app.dns_records_ui.snapshot.records = vec![
        linkpilot_ipc::DNSRecord {
            id: 1,
            timestamp: "2026-12-22T01:02:03Z".into(),
            domain: "example.com".into(),
            record_type: "A".into(),
            address: "203.0.113.7".into(),
            addresses: vec!["203.0.113.7".into()],
            success: true,
            ..Default::default()
        },
        linkpilot_ipc::DNSRecord {
            id: 2,
            timestamp: "2026-12-22T01:02:04Z".into(),
            domain: "other.test".into(),
            record_type: "AAAA".into(),
            address: "2001:db8::1".into(),
            success: true,
            ..Default::default()
        },
    ];
    app.open_dns_export();
    assert!(app.dns_export_ui.open);
    assert_eq!(app.dns_export_ui.format, "json");
    assert_eq!(app.dns_export_ui.scope, "filtered");
    assert!(app.dns_export_ui.path.starts_with("dns-records-"));
    assert!(app.dns_export_ui.path.ends_with(".json"));
    assert_eq!(app.dns_export_records_for_scope().len(), 1);
    app.dns_export_ui.scope = "all".into();
    assert_eq!(app.dns_export_records_for_scope().len(), 2);

    app.dns_export_ui.path.clear();
    app.start_dns_export();
    assert!(!app.dns_export_ui.pending);
    assert!(app.dns_export_ui.error.is_some());

    app.dns_export_ui.path = "C:\\out\\records.csv".into();
    app.dns_export_ui.format = "csv".into();
    app.start_dns_export();
    assert!(app.dns_export_ui.pending);
    app.handle_done(
        OpTag::DnsExportRecords {
            path: "C:\\out\\records.csv".into(),
            format: "csv".into(),
            records: Vec::new(),
        },
        Ok(json!("C:\\out\\records.csv")),
    );
    assert!(!app.dns_export_ui.pending);
    assert!(!app.dns_export_ui.open);
    assert!(app.dns_export_ui.error.is_none());
    assert!(!app.toasts.is_empty());
    assert_eq!(
        OpTag::DnsExportRecords {
            path: "p".into(),
            format: "json".into(),
            records: Vec::new()
        }
        .label(),
        "dns.exportRecords"
    );

    app.open_dns_export();
    app.dns_export_ui.pending = true;
    app.handle_done(
        OpTag::DnsExportRecords {
            path: "p".into(),
            format: "json".into(),
            records: Vec::new(),
        },
        Err(IpcError::Protocol("disk full".into())),
    );
    assert!(!app.dns_export_ui.pending);
    assert!(app.dns_export_ui.open);
    assert!(app
        .dns_export_ui
        .error
        .as_deref()
        .is_some_and(|error| error.contains("disk full")));
    app.close_dns_export();
    assert!(!app.dns_export_ui.open);
    assert!(app.dns_export_ui.error.is_none());

    app.reset_backend_state();
    assert!(!app.dns_export_ui.open);
    assert!(!app.dns_export_ui.pending);
    assert!(app.dns_history_query.is_empty());
    assert_eq!(app.dns_history_type, DnsRecordTypeFilter::All);
    assert_eq!(app.dns_history_outcome, DnsOutcomeFilter::All);
}

#[test]
fn dns_records_paged_query_page_reset_clamp_and_export() {
    let mut app = UiApp::new(None, None);
    app.dns_history_query = "  Example  ".into();
    app.dns_history_type = DnsRecordTypeFilter::A;
    app.dns_history_outcome = DnsOutcomeFilter::Failed;
    app.dns_records_ui.page = 2;
    let query = app.dns_records_query();
    assert_eq!(query.limit, DNS_RECORDS_PAGE_SIZE);
    assert_eq!(query.limit, 20);
    assert_eq!(query.offset, 40);
    assert_eq!(query.query, "Example");
    assert_eq!(query.record_type, "a");
    assert_eq!(query.outcome, "failed");

    app.dns_records_filters_changed();
    assert_eq!(app.dns_records_ui.page, 0);
    app.dns_records_set_page(3);
    assert_eq!(app.dns_records_ui.page, 3);
    let query = app.dns_records_query();
    assert_eq!(query.offset, 60);

    app.inflight.insert(LoadKind::DnsRecords);
    app.dns_records_ui.request_active = true;
    app.handle_reply(
        LoadKind::DnsRecords,
        1,
        Ok(json!({
            "phase": "running",
            "mode": "proxy",
            "sampled_at": "2026-12-22T01:02:03Z",
            "records": [{
                "id": 21,
                "timestamp": "2026-12-22T01:02:03Z",
                "domain": "example.com",
                "record_type": "A",
                "address": "203.0.113.7",
                "success": true
            }],
            "total": 57,
            "filtered_total": 23,
            "offset": 20,
            "limit": 20
        })),
    );
    assert_eq!(app.dns_records_ui.snapshot.total, 57);
    assert_eq!(app.dns_records_ui.snapshot.filtered_total, 23);
    assert_eq!(app.dns_records_ui.snapshot.offset, 20);
    assert_eq!(app.dns_records_ui.snapshot.limit, 20);
    assert_eq!(
        app.dns_records_ui.page, 1,
        "page clamps to the last matching page"
    );
    assert!(!app.dns_records_ui.discard_next_reply);

    app.dns_records_ui.page = 1;
    app.open_dns_export();
    app.dns_export_ui.scope = "filtered".into();
    app.dns_export_ui.path = "C:\\out\\records.json".into();
    let export_query = app.dns_export_query_for_scope();
    assert_eq!(export_query.limit, linkpilot_ipc::MAX_DNS_EXPORT_RECORDS);
    assert_eq!(export_query.offset, 0);
    assert_eq!(export_query.query, "Example");
    assert_eq!(export_query.record_type, "a");
    assert_eq!(export_query.outcome, "failed");
    app.dns_export_ui.scope = "all".into();
    let all_query = app.dns_export_query_for_scope();
    assert_eq!(all_query.query, "");
    assert_eq!(all_query.record_type, "all");
    assert_eq!(all_query.outcome, "all");

    app.dns_export_ui.scope = "filtered".into();
    app.start_dns_export();
    assert!(app.dns_export_ui.pending);
    assert!(app.dns_export_ui.error.is_none());
    let label = OpTag::DnsExportRecordsPage {
        path: "C:\\out\\records.json".into(),
        format: "json".into(),
        query: app.dns_export_query_for_scope(),
    }
    .label();
    assert_eq!(label, "dns.exportRecords");
    app.handle_done(
        OpTag::DnsExportRecordsPage {
            path: "C:\\out\\records.json".into(),
            format: "json".into(),
            query: app.dns_export_query_for_scope(),
        },
        Ok(json!("C:\\out\\records.json")),
    );
    assert!(!app.dns_export_ui.pending);
    assert!(!app.dns_export_ui.open);

    app.reset_backend_state();
    assert_eq!(app.dns_records_ui.page, 0);
}

#[test]
fn overview_poll_timer_key_routes_to_poll_handler() {
    let mut app = UiApp::new(None, None);
    app.page = Page::Overview;
    let generation = app.overview_poll.schedule().expect("scheduled");
    app.handle_timer(format!("overview-poll|{generation}"));
    assert!(!app.overview_poll.is_scheduled());
    assert_eq!(
        app.overview_poll.generation(),
        generation.wrapping_add(1),
        "disconnected tick cancels its generation"
    );
    assert!(!app.inflight.contains(&LoadKind::Engine));
}

#[test]
fn window_activity_scales_background_cadence_and_animation_policy() {
    let base = Duration::from_millis(1500);
    assert_eq!(CONNECTIONS_POLL_INTERVAL, base);
    assert_eq!(DNS_RECORDS_POLL_INTERVAL, base);
    assert_eq!(
        OVERVIEW_SPEED_POLL_INTERVAL,
        Duration::from_millis(1000),
        "active Overview cadence stays 1 s"
    );
    assert_eq!(UNFOCUSED_POLL_MULTIPLIER, 4);

    assert_eq!(WindowActivity::Active.poll_delay(base), Some(base));
    assert_eq!(
        WindowActivity::Unfocused.poll_delay(base),
        Some(Duration::from_millis(6000))
    );
    assert_eq!(WindowActivity::Paused.poll_delay(base), None);
    assert_eq!(
        WindowActivity::Unfocused.poll_delay(OVERVIEW_SPEED_POLL_INTERVAL),
        Some(Duration::from_millis(4000))
    );

    assert!(WindowActivity::Active.animations_enabled());
    assert!(!WindowActivity::Unfocused.animations_enabled());
    assert!(!WindowActivity::Paused.animations_enabled());
    assert!(!WindowActivity::Active.defers_background_refresh());
    assert!(WindowActivity::Unfocused.defers_background_refresh());
    assert!(WindowActivity::Paused.defers_background_refresh());
    assert!(!WindowActivity::Active.is_paused());
    assert!(!WindowActivity::Unfocused.is_paused());
    assert!(WindowActivity::Paused.is_paused());
}

#[test]
fn window_observation_prioritizes_hidden_or_minimized() {
    assert_eq!(
        WindowObservation::default().activity(),
        WindowActivity::Active
    );
    assert_eq!(
        WindowObservation {
            visible: true,
            minimized: false,
            focused: false,
        }
        .activity(),
        WindowActivity::Unfocused
    );
    assert_eq!(
        WindowObservation {
            visible: false,
            minimized: false,
            focused: true,
        }
        .activity(),
        WindowActivity::Paused
    );
    assert_eq!(
        WindowObservation {
            visible: true,
            minimized: true,
            focused: false,
        }
        .activity(),
        WindowActivity::Paused
    );
}

#[test]
fn background_throttle_transitions_refresh_only_when_activity_returns() {
    let mut throttle = BackgroundThrottle::default();
    assert_eq!(throttle.activity(), WindowActivity::Active);

    let unchanged = throttle.observe_focus(true);
    assert!(!unchanged.changed());
    assert!(!unchanged.needs_refresh());

    let unfocused = throttle.observe_focus(false);
    assert_eq!(unfocused.previous, WindowActivity::Active);
    assert_eq!(unfocused.current, WindowActivity::Unfocused);
    assert!(unfocused.changed());
    assert!(
        !unfocused.needs_refresh(),
        "losing focus only slows polling"
    );

    let restored = throttle.observe_focus(true);
    assert_eq!(restored.current, WindowActivity::Active);
    assert!(restored.needs_refresh(), "regaining focus refreshes once");

    let hidden = throttle.observe_window_state(false, false);
    assert_eq!(hidden.current, WindowActivity::Paused);
    assert!(!hidden.needs_refresh());

    let unfocused_restore = throttle.observe_window_state(true, false);
    assert_eq!(
        unfocused_restore.current,
        WindowActivity::Active,
        "showing the window keeps its previously focused state"
    );
    assert!(unfocused_restore.needs_refresh());

    let minimized = throttle.observe_window_state(true, true);
    assert_eq!(minimized.current, WindowActivity::Paused);
    let frame_restored = throttle.observe_frame(false);
    assert_eq!(frame_restored.current, WindowActivity::Unfocused);
    assert!(
        frame_restored.needs_refresh(),
        "leaving paused state refreshes even before focus returns"
    );
    let focused_again = throttle.observe_focus(true);
    assert_eq!(focused_again.current, WindowActivity::Active);
    assert!(
        focused_again.needs_refresh(),
        "regaining focus after a paused unfocused frame refreshes"
    );
}

#[test]
fn ui_throttle_defers_logs_and_forces_recovery_refresh() {
    let mut app = UiApp::new(None, None);
    app.page = Page::Overview;
    app.last_loaded_page = Some(Page::Overview);

    app.observe_window_frame(false);
    assert_eq!(app.window_activity(), WindowActivity::Unfocused);
    assert!(!app.animations_enabled());
    assert_eq!(
        app.poll_delay(CONNECTIONS_POLL_INTERVAL),
        Some(Duration::from_millis(6000))
    );

    app.handle_event(EventNotification {
        seq: 1,
        topic: "logs.changed".into(),
        emitted_at: "2026-12-22T01:02:03Z".into(),
        data: json!({}),
    });
    assert!(app.logs_refresh_pending);
    assert!(
        !app.inflight.contains(&LoadKind::Logs),
        "background log refresh is deferred, not dropped"
    );

    let connections_before_hide = app.connections_ui.poll_generation;
    let dns_before_hide = app.dns_records_ui.poll_generation;
    app.observe_window_state(false, false);
    assert_eq!(app.window_activity(), WindowActivity::Paused);
    assert_eq!(app.poll_delay(OVERVIEW_SPEED_POLL_INTERVAL), None);
    assert!(app.logs_refresh_pending);
    assert!(app.connections_ui.poll_generation > connections_before_hide);
    assert!(app.dns_records_ui.poll_generation > dns_before_hide);

    app.reset_backend_state();
    assert_eq!(
        app.window_activity(),
        WindowActivity::Paused,
        "backend reset does not discard window activity"
    );
    assert!(
        !app.logs_refresh_pending,
        "backend reset drops stale pending refreshes"
    );
    assert!(!app.connections_ui.stats.request_active);

    app.last_loaded_page = Some(Page::Overview);
    app.logs_refresh_pending = true;
    let connections_before_restore = app.connections_ui.poll_generation;
    let dns_before_restore = app.dns_records_ui.poll_generation;
    app.observe_window_frame(true);
    assert_eq!(app.window_activity(), WindowActivity::Active);
    assert!(app.animations_enabled());
    assert!(app.last_loaded_page.is_none(), "recovery reloads the page");
    assert!(!app.overview_poll.is_scheduled());
    assert!(app.connections_ui.poll_generation > connections_before_restore);
    assert!(app.dns_records_ui.poll_generation > dns_before_restore);
    assert!(
        !app.logs_refresh_pending,
        "pending background logs flush on recovery"
    );

    app.observe_window_state(false, false);
    assert_eq!(app.window_activity(), WindowActivity::Paused);
    app.observe_window_frame(false);
    assert_eq!(
        app.window_activity(),
        WindowActivity::Unfocused,
        "restored frames adopt current focus"
    );
}

#[test]
fn activation_supersedes_pending_hide_to_tray() {
    let mut app = UiApp::new(None, None);
    app.hide_pending = true;
    app.last_loaded_page = Some(Page::Overview);

    assert!(
        !app.apply_activation(false),
        "no activation keeps a pending hide-to-tray"
    );
    assert!(app.hide_pending);
    assert_eq!(app.last_loaded_page, Some(Page::Overview));

    assert!(app.apply_activation(true));
    assert!(!app.hide_pending, "a new launch cancels the pending hide");
    assert!(app.last_loaded_page.is_none());
}

#[test]
fn close_hides_to_tray_only_when_enabled_and_tray_available() {
    assert!(super::controls::hides_to_tray_on_close(true, true));
    assert!(!super::controls::hides_to_tray_on_close(true, false));
    assert!(!super::controls::hides_to_tray_on_close(false, true));
    assert!(!super::controls::hides_to_tray_on_close(false, false));
}

#[test]
fn recent_events_filter_logs_changed_and_map_logs_entry() {
    let mut app = UiApp::new(None, None);
    app.observe_window_state(false, false);

    app.handle_event(EventNotification {
        seq: 1,
        topic: "logs.changed".into(),
        emitted_at: "2026-12-23T10:00:00+08:00".into(),
        data: json!({"exists": true, "size": 1024}),
    });
    assert!(
        app.events.is_empty(),
        "logs.changed must not add a recent-event row"
    );
    assert!(
        app.logs_refresh_pending,
        "logs.changed still schedules a support-log refresh"
    );

    app.handle_event(EventNotification {
        seq: 2,
        topic: "logs.entry".into(),
        emitted_at: "2026-12-23T10:00:01+08:00".into(),
        data: json!({
            "time": "2026-12-23T10:00:01+08:00",
            "level": "success",
            "source": "tun_dns",
            "event": "upstream_selected",
            "message": "upstream=223.5.5.5"
        }),
    });
    let newest = app.events.front().unwrap();
    assert_eq!(newest.topic, "logs.entry");
    assert_eq!(newest.seq, 2);
    assert_eq!(newest.source, "tun_dns");
    assert_eq!(newest.kind, "upstream_selected");
    assert_eq!(newest.level, EventLevel::Success);
    assert_eq!(newest.message, "upstream=223.5.5.5");

    app.handle_event(EventNotification {
        seq: 3,
        topic: "updater.progress".into(),
        emitted_at: "2026-12-23T10:00:02+08:00".into(),
        data: json!({"state": "downloaded", "downloaded": 1024, "total": 1024}),
    });
    assert_eq!(app.events.len(), 2);
    assert_eq!(app.events.front().unwrap().source, "updater");
    assert_eq!(app.events.front().unwrap().kind, "progress");

    for next_seq in 4..124 {
        app.handle_event(EventNotification {
            seq: next_seq,
            topic: "logs.entry".into(),
            emitted_at: "2026-12-23T10:00:03+08:00".into(),
            data: json!({
                "time": "2026-12-23T10:00:03+08:00",
                "level": "info",
                "source": "adapter_diagnostic",
                "event": "result",
                "message": "adapter=Ethernet"
            }),
        });
    }
    assert_eq!(app.events.len(), MAX_RECENT_EVENTS);
    assert_eq!(app.events.front().unwrap().seq, 123);
}

#[test]
fn reset_backend_state_clears_recent_events_and_page() {
    let mut app = UiApp::new(None, None);
    app.handle_event(EventNotification {
        seq: 1,
        topic: "engine.status".into(),
        emitted_at: "2026-12-23T10:00:00+08:00".into(),
        data: json!({"phase": "running", "mode": "tun"}),
    });
    app.diagnostics_ui.events_page = 3;
    assert_eq!(app.events.len(), 1);

    app.reset_backend_state();
    assert!(app.events.is_empty());
    assert_eq!(app.diagnostics_ui.events_page, 0);
}

fn routing_tool_draft(
    id: &str,
    match_type: &str,
    value: &str,
    outbound: &str,
    validating: bool,
    error: Option<&str>,
) -> DraftRoutingRule {
    DraftRoutingRule {
        id: id.into(),
        rule: RoutingRule {
            disabled: false,
            priority: 0,
            match_type: match_type.into(),
            value: value.into(),
            outbound: outbound.into(),
        },
        validating,
        error: error.map(str::to_string),
        dirty: false,
    }
}

#[test]
fn routing_tools_defaults_and_reset_preserve_request_counters() {
    let mut app = UiApp::new(None, None);
    assert!(app.routing_tools_ui.open);
    assert!(app.routing_tools_ui.baseline.is_none());
    assert!(app.routing_tools_ui.analyze.is_none());
    assert!(app.routing_tools_ui.diff.is_none());
    assert!(app.routing_tools_ui.sim.is_none());
    assert_eq!(app.routing_tools_ui.drafts_request, 0);
    assert_eq!(app.routing_tools_ui.sim_request, 0);

    {
        let ui = &mut app.routing_tools_ui;
        ui.open = false;
        ui.baseline = Some(RoutingDiffConfigInput::default());
        ui.drafts_generation = 4;
        ui.drafts_request = 7;
        ui.analyze_loading = true;
        ui.analyze_error = "stale".into();
        ui.diff_loading = true;
        ui.diff_error = "stale".into();
        ui.sim_domain = "example.com".into();
        ui.sim_process = "chrome.exe".into();
        ui.sim_generation = 9;
        ui.sim_request = 11;
        ui.sim_loading = true;
        ui.sim_error = "stale".into();
    }
    app.routing_tools_reset();
    let ui = &app.routing_tools_ui;
    assert!(ui.open);
    assert!(ui.baseline.is_none());
    assert_eq!(ui.drafts_generation, 5);
    assert_eq!(ui.drafts_request, 8);
    assert_eq!(ui.sim_generation, 10);
    assert_eq!(ui.sim_request, 12);
    assert!(!ui.analyze_loading);
    assert!(ui.analyze_error.is_empty());
    assert!(!ui.diff_loading);
    assert!(ui.diff_error.is_empty());
    assert!(!ui.sim_loading);
    assert!(ui.sim_error.is_empty());
    assert!(ui.sim_domain.is_empty());
    assert!(ui.sim_process.is_empty());
}

#[test]
fn routing_tools_blocked_drafts_and_invalid_simulation_input_localize_errors() {
    let mut app = UiApp::new(None, None);
    let message = tr(
        app.lang,
        "请先完成当前列表中的规则校验",
        "Finish validating the current rules first",
    )
    .to_string();

    app.routing_apply_rules(
        vec![routing_tool_draft(
            "r1",
            "domain",
            "example.com",
            "direct",
            true,
            None,
        )],
        false,
    );
    app.routing_tools_ui.sim_domain = "example.com".into();
    app.routing_tools_refresh_drafts();
    let ui = &app.routing_tools_ui;
    assert_eq!(ui.analyze_error, message);
    assert!(ui.analyze.is_none());
    assert!(!ui.analyze_loading);
    assert_eq!(ui.diff_error, message);
    assert!(ui.diff.is_none());
    assert!(!ui.diff_loading);
    assert_eq!(ui.sim_error, message);
    assert!(ui.sim.is_none());
    assert!(!ui.sim_loading);

    app.routing_tools_run_simulation();
    assert_eq!(app.routing_tools_ui.sim_error, message);

    // Validation errors and blank values also block the tools.
    app.routing_apply_rules(
        vec![routing_tool_draft(
            "r1",
            "domain",
            "example.com",
            "direct",
            false,
            Some("bad rule"),
        )],
        false,
    );
    assert!(app.routing_tools_drafts_blocked());
    app.routing_apply_rules(
        vec![routing_tool_draft(
            "r1", "domain", "   ", "direct", false, None,
        )],
        false,
    );
    assert!(app.routing_tools_drafts_blocked());

    app.routing_apply_rules(
        vec![routing_tool_draft(
            "r1",
            "domain",
            "example.com",
            "direct",
            false,
            None,
        )],
        false,
    );
    assert!(!app.routing_tools_drafts_blocked());

    // Invalid simulation input is rejected locally before any backend call.
    app.routing_tools_ui.sim_domain = "example.com".into();
    app.routing_tools_ui.sim_port = "0".into();
    app.routing_tools_run_simulation();
    assert_eq!(
        app.routing_tools_ui.sim_error,
        tr(
            app.lang,
            "端口必须是 1–65535 的整数",
            "Port must be an integer from 1 to 65535",
        )
    );
    assert!(!app.routing_tools_ui.sim_loading);
    assert!(app.routing_tools_ui.sim.is_none());

    // An empty input clears the previous simulation state and error.
    app.routing_tools_ui.sim_domain.clear();
    app.routing_tools_ui.sim_port.clear();
    app.routing_tools_ui.sim_error = "stale".into();
    let before = app.routing_tools_ui.sim_request;
    app.routing_tools_run_simulation();
    assert_eq!(app.routing_tools_ui.sim_request, before + 1);
    assert!(app.routing_tools_ui.sim_error.is_empty());
    assert!(app.routing_tools_ui.sim.is_none());
    assert!(!app.routing_tools_ui.sim_loading);
}

#[test]
fn routing_tools_timers_and_input_changes_invalidate_stale_requests() {
    let mut app = UiApp::new(None, None);
    app.routing_tools_ui.sim_domain = "example.com".into();
    app.routing_tools_ui.sim_generation = 4;
    app.routing_tools_ui.sim_request = 7;
    app.routing_tools_ui.sim_loading = true;
    app.routing_tools_ui.sim = Some(RoutingSimulateResult::default());
    app.routing_tools_ui.sim_error = "old".into();

    app.routing_tools_sim_input_changed();
    let ui = &app.routing_tools_ui;
    assert_eq!(ui.sim_request, 8);
    assert_eq!(ui.sim_generation, 5);
    assert!(!ui.sim_loading);
    assert!(ui.sim.is_none());
    assert!(ui.sim_error.is_empty());

    // Clearing the input invalidates pending work without scheduling another run.
    app.routing_tools_ui.sim_domain.clear();
    app.routing_tools_sim_input_changed();
    let ui = &app.routing_tools_ui;
    assert_eq!(ui.sim_request, 9);
    assert_eq!(ui.sim_generation, 6);

    app.routing_tools_ui.drafts_generation = 2;
    app.routing_tools_ui.sim_generation = 2;
    app.routing_tools_ui.sim_process = "chrome.exe".into();
    app.routing_tools_drafts_changed();
    assert_eq!(app.routing_tools_ui.drafts_generation, 3);
    assert_eq!(app.routing_tools_ui.sim_generation, 3);

    app.routing_tools_ui.sim_process.clear();
    app.routing_tools_drafts_changed();
    let ui = &app.routing_tools_ui;
    assert_eq!(ui.drafts_generation, 4);
    assert_eq!(ui.sim_generation, 3);
}

#[test]
fn routing_tools_done_handlers_guard_requests_and_decode_errors() {
    let mut app = UiApp::new(None, None);
    app.routing_tools_ui.drafts_request = 3;
    app.routing_tools_ui.sim_request = 5;
    app.routing_tools_ui.analyze_loading = true;
    app.routing_tools_ui.diff_loading = true;
    app.routing_tools_ui.sim_loading = true;

    app.routing_tools_analyze_done(2, Ok(json!({"config_source": "saved"})));
    assert!(app.routing_tools_ui.analyze.is_none());
    assert!(app.routing_tools_ui.analyze_loading);

    app.routing_tools_analyze_done(
        3,
        Ok(json!({
            "config_source": "draft",
            "match_order": ["domain"],
            "default_outbound": "aggregation"
        })),
    );
    assert!(!app.routing_tools_ui.analyze_loading);
    assert_eq!(
        app.routing_tools_ui.analyze.as_ref().unwrap().config_source,
        "draft"
    );
    assert!(app.routing_tools_ui.analyze_error.is_empty());

    app.routing_tools_analyze_done(3, Ok(json!({"config_source": 42})));
    assert!(app.routing_tools_ui.analyze.is_none());
    assert!(app
        .routing_tools_ui
        .analyze_error
        .starts_with("decode error:"));

    app.routing_tools_diff_done(2, Ok(json!({})));
    assert!(app.routing_tools_ui.diff_loading);
    app.routing_tools_diff_done(
        3,
        Ok(json!({
            "before_source": "saved",
            "after_source": "draft",
            "rules": [{
                "status": "added",
                "after": {
                    "match_type": "domain",
                    "value": "example.com",
                    "outbound": "direct"
                },
                "after_index": 1
            }]
        })),
    );
    assert!(!app.routing_tools_ui.diff_loading);
    let diff = app.routing_tools_ui.diff.as_ref().unwrap();
    assert_eq!(diff.rules.len(), 1);
    assert_eq!(diff.rules[0].status, "added");
    assert!(app.routing_tools_ui.diff_error.is_empty());
    app.routing_tools_diff_done(3, Err(IpcError::Protocol("diff boom".into())));
    assert!(app.routing_tools_ui.diff.is_none());
    assert!(app.routing_tools_ui.diff_error.contains("diff boom"));

    app.routing_tools_simulate_done(4, Ok(json!({"config_source": "draft"})));
    assert!(app.routing_tools_ui.sim_loading);
    app.routing_tools_simulate_done(
        5,
        Ok(json!({
            "config_source": "draft",
            "matched": true,
            "matched_by": "rule",
            "outbound": "direct",
            "default_outbound": "aggregation",
            "match_order": ["domain"],
            "rule_index": 1,
            "reason_code": "manual_rule"
        })),
    );
    assert!(!app.routing_tools_ui.sim_loading);
    assert_eq!(
        app.routing_tools_ui.sim.as_ref().unwrap().config_source,
        "draft"
    );
    assert!(app.routing_tools_ui.sim_error.is_empty());
    app.routing_tools_simulate_done(5, Ok(json!({"config_source": 7})));
    assert!(app.routing_tools_ui.sim.is_none());
    assert!(app.routing_tools_ui.sim_error.starts_with("decode error:"));
}

#[test]
fn routing_tools_baseline_snapshots_labels_and_op_tags() {
    assert_eq!(
        OpTag::RoutingAnalyze {
            config: RoutingConfigInput::default(),
            request: 0
        }
        .label(),
        "routing.analyze"
    );
    assert_eq!(
        OpTag::RoutingSimulate {
            config: RoutingConfigInput::default(),
            domain: String::new(),
            ip: String::new(),
            process_name: String::new(),
            port: None,
            request: 0
        }
        .label(),
        "routing.simulate"
    );
    assert_eq!(
        OpTag::RoutingDiff {
            before: RoutingDiffConfigInput::default(),
            after: RoutingDiffConfigInput::default(),
            request: 0
        }
        .label(),
        "routing.diff"
    );

    let mut app = UiApp::new(None, None);
    app.routing_ui.rules = vec![
        routing_tool_draft("r1", "domain", "Example.com", "direct", false, None),
        routing_tool_draft("r2", "ip", "203.0.113.0/24", "reject", false, None),
    ];
    app.routing_ui.rules[1].rule.disabled = true;
    app.routing_ui.rules[1].rule.priority = 5;
    app.routing_ui.match_order = "domain,ip,process".into();

    let order = vec![
        "domain".to_string(),
        "ip".to_string(),
        "process".to_string(),
    ];
    let config = app.routing_tools_draft_config();
    assert_eq!(config.match_order.as_deref(), Some(order.as_slice()));
    assert!(config.default_outbound.is_none());
    assert!(config.rule_sets.is_none());
    let rules = config.rules.unwrap();
    assert_eq!(rules.len(), 2);
    assert_eq!(rules[1].match_type, "ip");
    assert!(rules[1].disabled);
    assert_eq!(rules[1].priority, 5);

    let diff = app.routing_tools_draft_diff_config();
    assert_eq!(diff.match_order.as_deref(), Some(order.as_slice()));
    let diff_rules = diff.rules.unwrap();
    assert_eq!(diff_rules[0].id, "r1");
    assert_eq!(diff_rules[0].value, "Example.com");
    assert!(diff_rules[1].disabled);
    assert_eq!(diff_rules[1].priority, 5);

    let baseline =
        UiApp::routing_tools_baseline_from_drafts(&app.routing_ui.rules, "domain,ip,process");
    assert_eq!(baseline.match_order.as_deref(), Some(order.as_slice()));
    let baseline_rules = baseline.rules.unwrap();
    assert_eq!(baseline_rules[0].id, "r1");
    assert_eq!(baseline_rules[1].id, "r2");
    assert!(baseline_rules[1].disabled);

    let saved_rules = app.routing_ui.rules.clone();
    app.routing_tools_set_baseline_from_saved(
        &saved_rules,
        &["ip".into(), "process".into(), "domain".into()],
    );
    assert_eq!(
        app.routing_tools_ui
            .baseline
            .as_ref()
            .unwrap()
            .match_order
            .as_deref(),
        Some(
            &[
                "ip".to_string(),
                "process".to_string(),
                "domain".to_string()
            ][..]
        )
    );

    // Unsupported order strings normalize to the default order.
    app.routing_ui.match_order = " ip , domain ".into();
    assert_eq!(
        app.routing_tools_draft_config().match_order,
        Some(vec![
            "process".to_string(),
            "domain".to_string(),
            "ip".to_string()
        ])
    );
}

fn network_test_diagnosis(overall: &str, repairable: bool) -> serde_json::Value {
    let status = if repairable { "error" } else { "ok" };
    let repair_action = if repairable { "tun.cleanup_stale" } else { "" };
    let available: Vec<&str> = if repairable {
        vec!["tun.cleanup_stale"]
    } else {
        Vec::new()
    };
    json!({
        "overall": overall,
        "generated_at": "2026-01-02T03:04:05Z",
        "duration_ms": 12,
        "scope": "all",
        "platform": "windows",
        "repairable": repairable,
        "available_repairs": available,
        "checks": [{
            "id": "tun.ownership",
            "category": "tun",
            "status": status,
            "title": "TUN 归属",
            "title_en": "TUN ownership",
            "summary": "检测到残留状态",
            "summary_en": "Stale state detected",
            "details": ["仅显示已脱敏详情"],
            "details_en": ["Only redacted details are shown"],
            "repairable": repairable,
            "repair_action": repair_action,
            "duration_ms": 5
        }]
    })
}

#[test]
fn network_check_reply_preserves_diagnosis_and_error_state() {
    let mut app = UiApp::new(None, None);
    assert_eq!(LoadKind::NetworkCheck.label(), "network-check");
    assert_eq!(
        OpTag::NetworkRepair {
            actions: vec!["tun.cleanup_stale".into()]
        }
        .label(),
        "network.repair"
    );

    app.inflight.insert(LoadKind::NetworkCheck);
    app.diagnostics_ui.network_check.error = Some("old error".into());
    app.handle_reply(
        LoadKind::NetworkCheck,
        80,
        Ok(network_test_diagnosis("error", true)),
    );
    let network = &app.diagnostics_ui.network_check;
    assert!(!app.inflight.contains(&LoadKind::NetworkCheck));
    assert!(network.error.is_none());
    let diagnosis = network.diagnosis.as_ref().expect("diagnosis stored");
    assert_eq!(diagnosis.overall, "error");
    assert!(diagnosis.repairable);
    assert_eq!(
        diagnosis.available_repairs,
        vec!["tun.cleanup_stale".to_string()]
    );
    assert_eq!(diagnosis.checks.len(), 1);
    assert_eq!(diagnosis.checks[0].id, "tun.ownership");
    assert_eq!(
        diagnosis.checks[0].details_en[0].as_str(),
        "Only redacted details are shown"
    );

    app.inflight.insert(LoadKind::NetworkCheck);
    app.handle_reply(
        LoadKind::NetworkCheck,
        40,
        Err(IpcError::Protocol("diagnose failed".into())),
    );
    let network = &app.diagnostics_ui.network_check;
    assert!(!app.inflight.contains(&LoadKind::NetworkCheck));
    assert!(network
        .error
        .as_deref()
        .is_some_and(|error| error.contains("diagnose failed")));
    assert!(
        network.diagnosis.is_some(),
        "previous diagnosis stays visible beside the retryable error"
    );

    app.inflight.insert(LoadKind::NetworkCheck);
    app.handle_reply(LoadKind::NetworkCheck, 10, Ok(json!({"overall": 5})));
    assert!(app.diagnostics_ui.network_check.error.is_some());
}

#[test]
fn network_repair_done_updates_diagnosis_and_handles_failure_and_reset() {
    let mut app = UiApp::new(None, None);
    let refreshed = network_test_diagnosis("error", true);
    let repaired = json!({
        "ok": false,
        "dry_run": false,
        "confirmed": true,
        "planned_actions": ["tun.cleanup_stale"],
        "results": [{
            "id": "tun.cleanup_stale",
            "title": "清理残留 LinkPilot TUN 状态",
            "title_en": "Clean stale LinkPilot TUN state",
            "status": "failed",
            "message": "修复动作失败",
            "message_en": "Repair action failed",
            "error": "[REDACTED]",
            "duration_ms": 4
        }],
        "diagnosis": refreshed,
        "audit_logged": true,
        "error": "修复操作未全部成功",
        "error_en": "One or more repair actions failed"
    });
    app.diagnostics_ui.network_check.diagnosis =
        Some(serde_json::from_value(network_test_diagnosis("warn", false)).unwrap());
    app.diagnostics_ui.network_check.error = Some("old".into());
    app.diagnostics_ui.network_check.repair_error = Some("old repair error".into());
    app.diagnostics_ui.network_check.repairing = true;
    app.diagnostics_ui.network_check.repair_confirm_open = true;
    app.handle_done(
        OpTag::NetworkRepair {
            actions: vec!["tun.cleanup_stale".into()],
        },
        Ok(repaired),
    );
    let network = &app.diagnostics_ui.network_check;
    assert!(!network.repairing);
    assert!(!network.repair_confirm_open);
    assert!(network.repair_error.is_none());
    assert!(network.error.is_none());
    let result = network
        .repair_result
        .as_ref()
        .expect("repair result stored");
    assert!(!result.ok);
    assert_eq!(result.results.len(), 1);
    assert_eq!(result.results[0].status, "failed");
    assert_eq!(result.results[0].error, "[REDACTED]");
    assert!(result.audit_logged);
    assert_eq!(result.diagnosis.overall, "error");
    let diagnosis = network
        .diagnosis
        .as_ref()
        .expect("refreshed diagnosis stored");
    assert_eq!(diagnosis.overall, "error");
    assert!(diagnosis.repairable);
    assert_eq!(
        diagnosis.available_repairs,
        vec!["tun.cleanup_stale".to_string()]
    );
    assert!(!app.toasts.is_empty());

    app.diagnostics_ui.network_check.repairing = true;
    app.handle_done(
        OpTag::NetworkRepair {
            actions: vec!["tun.cleanup_stale".into()],
        },
        Err(IpcError::Protocol("repair denied".into())),
    );
    let network = &app.diagnostics_ui.network_check;
    assert!(!network.repairing);
    assert!(!network.repair_confirm_open);
    assert!(network
        .repair_error
        .as_deref()
        .is_some_and(|error| error.contains("repair denied")));
    assert!(app
        .toasts
        .iter()
        .any(|(message, kind)| *kind == ToastKind::Error && message.contains("repair denied")));

    app.diagnostics_ui.network_check.repair_confirm_open = true;
    app.run_network_check();
    let network = &app.diagnostics_ui.network_check;
    assert!(network.error.is_none());
    assert!(network.repair_error.is_none());
    assert!(network.repair_result.is_none());
    assert!(!network.repair_confirm_open);
    assert!(network.diagnosis.is_some());
    assert!(!app.inflight.contains(&LoadKind::NetworkCheck));

    app.diagnostics_ui.network_check.repairing = true;
    app.reset_backend_state();
    let network = &app.diagnostics_ui.network_check;
    assert!(network.diagnosis.is_none());
    assert!(network.error.is_none());
    assert!(!network.repair_confirm_open);
    assert!(!network.repairing);
    assert!(network.repair_result.is_none());
    assert!(network.repair_error.is_none());
}

#[test]
fn diagnostics_diagnostics_tab_loads_and_refreshes_network_check() {
    let pages = normalize_source_newlines(&crate::test_sources::pages_tools_source());
    let diagnostics_view = pages
        .split("fn diagnostics_view(")
        .nth(1)
        .expect("diagnostics_view exists")
        .split("fn health_view(")
        .next()
        .expect("diagnostics body");
    assert!(diagnostics_view.contains("self.network_check_panel(ui);"));
    assert!(diagnostics_view.contains("OpTag::DiagnosticsRun"));

    let diagnostics_page = pages
        .split("pub(crate) fn page_diagnostics(")
        .nth(1)
        .expect("page_diagnostics exists")
        .split("pub(crate) fn validate_mtu_target(")
        .next()
        .expect("page_diagnostics body");
    let refresh_arm = diagnostics_page
        .split("DiagnosticsTab::Diagnostics => {")
        .nth(1)
        .expect("Diagnostics refresh arm exists")
        .split("DiagnosticsTab::Health => {")
        .next()
        .expect("Diagnostics refresh arm ends");
    for marker in [
        "self.start_load(LoadKind::Diagnostics);",
        "self.run_network_check();",
        "self.start_load(LoadKind::Logs);",
    ] {
        assert!(
            refresh_arm.contains(marker),
            "Diagnostics refresh missing {marker}"
        );
    }
    assert!(
        !refresh_arm.contains("self.start_load(LoadKind::NetworkCheck);"),
        "refresh must clear transient repair state through run_network_check"
    );

    let runtime = normalize_source_newlines(&crate::test_sources::main_source());
    let load_tab = runtime
        .split("pub(crate) fn load_diagnostics_tab")
        .nth(1)
        .expect("load_diagnostics_tab exists")
        .split("pub(crate) fn load_settings_tab")
        .next()
        .expect("load_diagnostics_tab ends");
    let tab_arm = load_tab
        .split("DiagnosticsTab::Diagnostics => {")
        .nth(1)
        .expect("Diagnostics tab arm exists")
        .split("DiagnosticsTab::Health => {")
        .next()
        .expect("Diagnostics tab arm ends");
    for marker in [
        "self.start_load(LoadKind::Diagnostics);",
        "self.start_load(LoadKind::NetworkCheck);",
        "self.start_load(LoadKind::Logs);",
    ] {
        assert!(
            tab_arm.contains(marker),
            "Diagnostics tab entry missing {marker}"
        );
    }

    let network = pages
        .split("pub(crate) fn network_check_panel(")
        .nth(1)
        .expect("network_check_panel exists");
    for marker in [
        "ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {",
        "ui.with_theme(danger_button_theme(&ui.theme()), |ui| {",
        "ui.with_theme(dialog_theme(&ui.theme()), |ui| {",
        "ui.collapsible(tr(lang, \"检查详情\", \"Check details\"))",
    ] {
        assert!(
            network.contains(marker),
            "network check UI bypasses design component: {marker}"
        );
    }
}
