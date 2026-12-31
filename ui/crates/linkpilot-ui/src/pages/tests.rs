//! Unit tests for page renderers and source guards.

use super::overview::*;
use crate::design::{traffic_down_color, traffic_up_color, OVERVIEW_RATE_HISTORY_MAX};
use crate::models::*;
use crate::util::*;
use crate::{ConnectionSort, ConnectionSortKey, ConnectionsUi, UiApp};
use cpui::Tone;
use linkpilot_ipc::{AdapterRuntime, AdapterView, EngineSnapshot, TrafficRatePoint};

#[test]
fn overview_removes_traffic_summary_card_and_keeps_traffic_page_dispatch() {
    let pages = crate::test_sources::pages_source();
    for marker in [
        "Page::Traffic => self.page_traffic(ui)",
        "self.load_traffic_stats(false);",
        "overview_speed_chart_slot(",
        "OVERVIEW_SPEED_CHART_TOP_GAP",
        "render_overview_speed_chart(",
        "traffic_totals_total_bytes(&snapshot.session)",
        "traffic_totals_total_bytes(&snapshot.today)",
        "snapshot.active_connections",
    ] {
        assert!(
            pages.contains(marker),
            "overview/traffic dispatch missing {marker}"
        );
    }
    // The former Overview traffic-summary card (heading, shortcut button and
    // duplicated totals/chart) is removed; Traffic stays reachable via its page
    // dispatch and the Overview metrics strip still shows session/today totals.
    for removed in [
        "self.overview_traffic_summary(ui, lang);",
        "fn overview_traffic_summary(",
        "fn overview_traffic_metric(",
        "流量概览",
        "Traffic summary",
        "查看流量统计",
        "View traffic",
        "OVERVIEW_TRAFFIC_PADDING",
    ] {
        assert!(
            !pages.contains(removed),
            "overview must not render removed traffic summary token: {removed}"
        );
    }
    let page_body = pages
        .split("fn page_overview(")
        .nth(1)
        .expect("page_overview exists")
        .split("fn overview_refresh_button(")
        .next()
        .expect("refresh helper follows page body");
    let scheduling = page_body
        .find("self.overview_scheduling_surface(ui, lang, &mode, &strategy);")
        .expect("scheduling surface call");
    let engine = page_body
        .find("self.overview_engine_surface(ui, lang, &mode, &strategy);")
        .expect("engine surface call");
    assert!(engine < scheduling);
    assert!(!page_body.contains("overview_traffic_summary"));
}

#[test]
fn overview_engine_phase_maps_missing_and_unknown_to_localized_unavailable() {
    for (lang, expected) in [(Lang::Zh, "不可用"), (Lang::En, "Unavailable")] {
        for phase in ["", "  ", "unknown", " unknown "] {
            let (tone, label) = overview_engine_phase_display(lang, phase);
            assert_eq!(tone, Tone::Warning);
            assert_eq!(label, expected);
            assert_ne!(label, "unknown");
            assert!(!label.trim().is_empty());
        }
    }
    assert_eq!(overview_engine_raw_phase(None, None), "");
    assert_eq!(overview_engine_raw_phase(Some(""), Some("  ")), "");
    let (tone, label) =
        overview_engine_phase_display(Lang::Zh, overview_engine_raw_phase(None, None));
    assert_eq!(tone, Tone::Warning);
    assert_eq!(label, "不可用");
    let (_, label) =
        overview_engine_phase_display(Lang::En, overview_engine_raw_phase(Some(""), None));
    assert_eq!(label, "Unavailable");
}

#[test]
fn overview_engine_phase_preserves_real_states_and_tray_fallback() {
    for (phase, tone, zh_label, en_label) in [
        ("running", Tone::Success, "运行中", "Running"),
        ("starting", Tone::Warning, "启动中", "Starting"),
        ("stopping", Tone::Warning, "停止中", "Stopping"),
        ("stopped", Tone::Neutral, "已停止", "Stopped"),
        ("degraded", Tone::Warning, "降级运行", "Degraded"),
        ("failed", Tone::Danger, "失败", "Failed"),
    ] {
        let (actual_tone, actual_label) = overview_engine_phase_display(Lang::Zh, phase);
        assert_eq!(actual_tone, tone);
        assert_eq!(actual_label, zh_label);
        let (en_tone, actual_en) = overview_engine_phase_display(Lang::En, phase);
        assert_eq!(en_tone, tone);
        assert_eq!(actual_en, en_label);
    }
    let (other_tone, other_label) = overview_engine_phase_display(Lang::En, "custom-phase");
    assert_eq!(other_tone, Tone::Neutral);
    assert_eq!(other_label, "custom-phase");
    assert_eq!(
        overview_engine_raw_phase(Some("running"), Some("stopped")),
        "running"
    );
    assert_eq!(
        overview_engine_raw_phase(Some(""), Some("starting")),
        "starting"
    );
    assert_eq!(
        overview_engine_raw_phase(Some("unknown"), Some("running")),
        "unknown",
        "a real engine snapshot keeps precedence over tray fallback"
    );
    assert_eq!(
        overview_engine_phase_display(
            Lang::En,
            overview_engine_raw_phase(Some("unknown"), Some("running")),
        ),
        (Tone::Warning, "Unavailable".to_string())
    );
}

#[test]
fn overview_unavailable_state_keeps_failure_reason_available() {
    let mut app = UiApp::new(None, None);
    app.engine = None;
    app.tray_status = None;
    app.engine_unavailable = true;
    app.engine_err = Some("engine binary not found at C:/missing/engine".into());

    let raw = overview_engine_raw_phase(
        app.engine.as_ref().map(|engine| engine.phase.as_str()),
        app.tray_status.as_ref().map(|tray| tray.phase.as_str()),
    );
    assert_eq!(raw, "");
    assert_eq!(overview_engine_phase_display(Lang::Zh, raw).1, "不可用");
    assert_eq!(
        overview_engine_phase_display(Lang::En, raw).1,
        "Unavailable"
    );
    assert!(app.engine_unavailable);
    assert_eq!(
        app.engine_err.as_deref(),
        Some("engine binary not found at C:/missing/engine")
    );

    app.tray_status = Some(TraySnapshot {
        phase: "unknown".into(),
        mode: "tun".into(),
    });
    let raw = overview_engine_raw_phase(
        app.engine.as_ref().map(|engine| engine.phase.as_str()),
        app.tray_status.as_ref().map(|tray| tray.phase.as_str()),
    );
    assert_eq!(raw, "unknown");
    assert_eq!(
        overview_engine_phase_display(Lang::En, raw).1,
        "Unavailable"
    );
}

#[test]
fn overview_wires_localized_phase_and_warning_detail() {
    let src = crate::test_sources::pages_source();
    let overview = src
        .split("fn page_overview(")
        .nth(1)
        .expect("page_overview exists")
        .split("fn page_blocked(")
        .next()
        .expect("page_blocked follows page_overview");
    assert!(overview.contains("overview_engine_raw_phase("));
    assert!(overview.contains("overview_engine_phase_display(lang, &phase)"));
    assert!(overview.contains("phase_label.to_string()"));
    assert!(overview.contains("phase_tone,"));
    assert!(overview.contains("overview_status_ring(ui, tone);"));
    assert!(overview.contains("overview_status_ring("));
    assert!(src.contains("let halo = status_halo(&t, tone);"));
    assert!(overview.contains("Tone::Neutral => t.foreground"));
    assert!(overview.contains("OVERVIEW_STATUS_SIZE"));
    assert!(overview.contains("OVERVIEW_STATUS_SIZE_COMPACT"));
    assert!(overview.contains("OVERVIEW_STATUS_LINE_HEIGHT"));
    assert!(overview.contains("OVERVIEW_STATUS_MODE_SIZE"));
    assert!(overview.contains("OVERVIEW_STATUS_SUBINFO_GAP"));
    assert!(overview.contains(".text_color(color)"));
    assert!(overview.contains("tone_color(&t, other)"));
    assert!(overview.contains("title.tooltip(phase.to_string())"));
    assert!(overview.contains("tr(lang, \"读取中…\", \"Loading…\")"));
    assert!(overview.contains("tr(lang, \"· 系统代理\", \"· System Proxy\")"));
    assert!(overview.contains("tr(lang, \"· TUN 模式\", \"· TUN mode\")"));
    assert!(!overview.contains("ui.heading(tr(lang, \"引擎\", \"Engine\"))"));
    assert!(!overview.contains("status_text(ui, phase_tone, &phase_label)"));
    assert!(overview.contains("self.engine_err.clone()"));
    assert!(overview.contains("if self.engine_unavailable"));
    assert!(overview.contains("notice_with_detail("));
    assert!(overview.contains("tr(lang, \"引擎暂不可用。\", \"Engine unavailable.\")"));
    assert!(overview.contains("&error,"));
    assert!(!overview.contains("\"unknown\".into()"));
}

#[test]
fn overview_hero_subinfo_and_meta_keep_status_and_runtime_parameters() {
    let src = crate::test_sources::pages_source();
    let subinfo = src
        .split("fn overview_engine_subinfo(")
        .nth(1)
        .expect("subinfo renderer exists")
        .split("fn overview_engine_controls(")
        .next()
        .expect("controls follow subinfo");
    // Loading shows a muted placeholder instead of invented data.
    assert!(subinfo.contains("if self.engine.is_none() && self.engine_err.is_none() {"));
    assert!(subinfo.contains("ui.text(\"—\").text_sm().muted();"));
    // Core connection state is localized with a semantic dot while the raw
    // token stays available on hover; admin elevation and version keep their
    // accent/mono styles.
    assert!(subinfo.contains("\"core ok\""));
    assert!(subinfo.contains("\"core offline\""));
    assert!(subinfo.contains("tr(lang, \"内核已连接\", \"Core connected\")"));
    assert!(subinfo.contains("tr(lang, \"内核离线\", \"Core offline\")"));
    assert!(subinfo.contains("Tone::Success"));
    assert!(subinfo.contains("Tone::Warning"));
    assert!(subinfo.contains("status_text_tip(ui, tone, core_label, core_raw)"));
    assert!(subinfo.contains("if engine.core_elevated {"));
    assert!(subinfo.contains("tr(lang, \"管理员\", \"Administrator\")"));
    assert!(subinfo.contains(".text_color(t.accent)"));
    assert!(subinfo.contains("if let Some(version) = &engine.core_version {"));
    assert!(subinfo.contains("ui.text(version.clone()).text_sm().mono().muted()"));
    let meta = src
        .split("fn overview_engine_meta(")
        .nth(1)
        .expect("meta renderer exists")
        .split("fn overview_metrics_strip(")
        .next()
        .expect("metrics strip follows meta");
    assert!(meta.contains(".gap(8)"));
    assert!(meta.contains("tr(lang, \"策略\", \"Strategy\")"));
    assert!(meta.contains("let raw_strategy = engine.strategy.as_deref().unwrap_or(strategy);"));
    assert!(meta.contains("overview_strategy_label(lang, raw_strategy)"));
    assert!(meta.contains("overview_meta_chip("));
    assert!(meta.contains("Some(raw_strategy)"));
    assert!(meta.contains("tr(lang, \"TCP 配置\", \"TCP profile\")"));
    assert!(meta.contains("engine.tcp_profile.as_deref().unwrap_or(\"—\")"));
    assert!(meta.contains("if engine.ipv4_only_fallback {"));
    assert!(meta.contains("overview_meta_warning("));
    assert!(meta.contains("tr(lang, \"IPv4-only 回退已启用\", \"IPv4-only fallback active\")"));
    assert!(!meta.contains("meta_pair("));
    assert!(!meta.contains("status_text("));
    // Session bytes and connection count moved to the data strip.
    assert!(!meta.contains("会话流量"));
    assert!(!meta.contains("连接数"));
}

#[test]
fn overview_speed_display_formats_live_download_and_upload() {
    let engine = EngineSnapshot {
        download_bps: 2.0 * 1024.0,
        upload_bps: 512.0,
        ..EngineSnapshot::default()
    };
    let display = overview_speed_display(Some(&engine));
    assert!(display.available);
    assert_eq!(display.download, "2.0 KiB/s");
    assert_eq!(display.upload, "512.0 B/s");

    let fast = EngineSnapshot {
        download_bps: 5.0 * 1024.0 * 1024.0,
        upload_bps: 1.5 * 1024.0 * 1024.0,
        ..EngineSnapshot::default()
    };
    let fast = overview_speed_display(Some(&fast));
    assert_eq!(fast.download, "5.0 MiB/s");
    assert_eq!(fast.upload, "1.5 MiB/s");
}

#[test]
fn overview_speed_display_uses_unavailable_fallback_without_fake_zeros() {
    let display = overview_speed_display(None);
    assert!(!display.available);
    assert_eq!(display.download, "—");
    assert_eq!(display.upload, "—");
    assert!(!display.download.contains("0 B/s"));
    assert!(!display.upload.contains("0 B/s"));
}

#[test]
fn overview_adapter_speed_display_formats_matches_and_handles_unavailable() {
    let runtime = |id: &str, down: f64, up: f64, available: bool| AdapterRuntime {
        id: id.into(),
        download_bps: down,
        upload_bps: up,
        rate_available: available,
        ..AdapterRuntime::default()
    };
    let unavailable = overview_adapter_speed_display(None, "Ethernet");
    assert!(!unavailable.available);
    assert_eq!(unavailable.download, "—");
    assert_eq!(unavailable.upload, "—");

    let running = EngineSnapshot {
        phase: "running".into(),
        adapters: vec![
            runtime("Ethernet", 4096.0, 1024.0, true),
            runtime("Wi-Fi", 0.0, 0.0, true),
            runtime("Tailscale", 2048.0, 512.0, false),
        ],
        ..EngineSnapshot::default()
    };
    let ethernet = overview_adapter_speed_display(Some(&running), "Ethernet");
    assert!(ethernet.available);
    assert_eq!(ethernet.download, "4.0 KiB/s");
    assert_eq!(ethernet.upload, "1.0 KiB/s");

    // A valid zero window for an idle adapter is distinct from no sample.
    let wifi = overview_adapter_speed_display(Some(&running), "Wi-Fi");
    assert!(wifi.available);
    assert_eq!(wifi.download, "0 B/s");
    assert_eq!(wifi.upload, "0 B/s");

    // First sample / reset / adapter without a rate window stays unavailable.
    let tailscale = overview_adapter_speed_display(Some(&running), "Tailscale");
    assert!(!tailscale.available);
    assert_eq!(tailscale.download, "—");
    assert_eq!(tailscale.upload, "—");
    let missing = overview_adapter_speed_display(Some(&running), "Missing");
    assert!(!missing.available);
    assert_eq!(missing.upload, "—");
    assert!(!overview_adapter_speed_display(Some(&running), "ethernet").available);

    for phase in ["", "unknown", "starting", "stopping", "stopped", "failed"] {
        let stopped = EngineSnapshot {
            phase: phase.into(),
            adapters: vec![runtime("Ethernet", 4096.0, 1024.0, true)],
            ..EngineSnapshot::default()
        };
        let display = overview_adapter_speed_display(Some(&stopped), "Ethernet");
        assert!(!display.available, "phase {phase:?} must hide rates");
        assert_eq!(display.download, "—");
        assert_eq!(display.upload, "—");
    }
    let whitespace_phase = EngineSnapshot {
        phase: "  running  ".into(),
        adapters: vec![runtime("Ethernet", 512.0, 0.0, true)],
        ..EngineSnapshot::default()
    };
    let display = overview_adapter_speed_display(Some(&whitespace_phase), "Ethernet");
    assert!(display.available);
    assert_eq!(display.download, "512.0 B/s");
    assert_eq!(display.upload, "0 B/s");
}

#[test]
fn overview_speed_chart_keeps_recent_window_and_clamps_samples() {
    assert!(overview_speed_chart(&[]).is_empty());

    let single = overview_speed_chart(&[TrafficRatePoint {
        at: "2026-12-22T01:00:00Z".into(),
        download_bps: 4_000.0,
        upload_bps: 1_000.0,
    }]);
    assert!(!single.is_empty());
    assert_eq!(single.max_bps, 4_000.0);
    assert_eq!(single.download, vec![(0.0, 1.0)]);
    assert_eq!(single.upload, vec![(0.0, 0.25)]);

    let history: Vec<TrafficRatePoint> = (0..130)
        .map(|index| TrafficRatePoint {
            at: String::new(),
            download_bps: index as f64,
            upload_bps: (130 - index) as f64 / 2.0,
        })
        .collect();
    let chart = overview_speed_chart(&history);
    assert_eq!(chart.download.len(), OVERVIEW_RATE_HISTORY_MAX);
    assert_eq!(chart.upload.len(), OVERVIEW_RATE_HISTORY_MAX);
    assert_eq!(chart.max_bps, 129.0);
    assert_eq!(chart.download[0].0, 0.0);
    assert_eq!(chart.download[119].0, 1.0);
    assert!((chart.download[0].1 - (10.0 / 129.0)).abs() < 1e-6);
    assert_eq!(chart.download[119].1, 1.0);

    let sanitized = overview_speed_chart(&[
        TrafficRatePoint {
            at: String::new(),
            download_bps: f64::NAN,
            upload_bps: -1.0,
        },
        TrafficRatePoint {
            at: String::new(),
            download_bps: f64::INFINITY,
            upload_bps: f64::NEG_INFINITY,
        },
    ]);
    assert_eq!(sanitized.max_bps, 0.0);
    assert!(sanitized.download.iter().all(|(_, y)| *y == 0.0));
    assert!(sanitized.upload.iter().all(|(_, y)| *y == 0.0));
}

#[test]
fn overview_speed_chart_treats_zero_and_negative_rates_as_empty() {
    let chart = overview_speed_chart(&[
        TrafficRatePoint {
            at: String::new(),
            download_bps: 0.0,
            upload_bps: 0.0,
        },
        TrafficRatePoint {
            at: String::new(),
            download_bps: -5.0,
            upload_bps: -0.0,
        },
    ]);
    assert_eq!(chart.max_bps, 0.0);
    assert!(chart.download.iter().all(|(_, y)| *y == 0.0));
    assert!(chart.upload.iter().all(|(_, y)| *y == 0.0));
}

#[test]
fn overview_strategy_selection_prefers_valid_draft_and_falls_back() {
    assert_eq!(
        overview_strategy_selection("round-robin", None),
        "round-robin"
    );
    assert_eq!(
        overview_strategy_selection("round-robin", Some("weighted")),
        "weighted"
    );
    assert_eq!(
        overview_strategy_selection("round-robin", Some("bogus")),
        "round-robin"
    );
    assert_eq!(overview_strategy_selection("bogus", None), "round-robin");
    assert_eq!(overview_strategy_index("latency-first"), 3);
    assert_eq!(overview_strategy_index("bogus"), 0);
    assert_eq!(overview_strategy_label(Lang::Zh, "round-robin"), "轮询");
    assert_eq!(
        overview_strategy_label(Lang::En, "round-robin"),
        "Round robin"
    );
    assert_eq!(overview_strategy_label(Lang::Zh, "weighted"), "加权");
    assert_eq!(
        overview_strategy_label(Lang::En, "adaptive-throughput"),
        "Adaptive throughput"
    );
    assert_eq!(
        overview_strategy_label(Lang::Zh, "latency-first"),
        "延迟优先"
    );
    assert_eq!(
        overview_strategy_label(Lang::Zh, "custom-strategy"),
        "custom-strategy"
    );
}

#[test]
fn overview_wires_preserved_controls_and_actions() {
    let src = crate::test_sources::pages_source();
    let overview = src
        .split("fn page_overview(")
        .nth(1)
        .expect("page_overview exists")
        .split("fn page_blocked(")
        .next()
        .expect("page_blocked follows page_overview");
    let overview_normalized = overview.split_whitespace().collect::<Vec<_>>().join(" ");
    // Page-level refresh keeps reloading all overview snapshots.
    assert!(overview.contains("self.start_load(LoadKind::Engine);"));
    assert!(overview.contains("self.start_load(LoadKind::Tray);"));
    assert!(overview.contains("self.start_load(LoadKind::Adapters);"));
    // Engine start mode segmented control: fixed-width wrapper, full-fill
    // segmented, shared 32 px control height and draft-only switching.
    assert!(overview.contains("tr(lang, \"启动模式\", \"Start mode\")"));
    assert!(overview.contains("tr(lang, \"系统代理\", \"System Proxy\")"));
    assert!(!overview.contains("系统代理模式"));
    assert!(!overview.contains("ui.select(&mut start_mode"));
    assert!(overview.contains("form_control_theme(&ui.theme())"));
    assert!(overview.contains("ui.column().w(OVERVIEW_START_MODE_WIDTH)"));
    assert!(overview_normalized
        .contains(".segmented(&mut start_mode) .w_fill() .aria_label(mode_label)"));
    assert!(overview.contains("tr(lang, \"TUN 模式\", \"TUN mode\")"));
    assert!(overview.contains("if mode_changed {"));
    assert!(overview.contains("self.engine_start_mode_draft = Some(start_mode.to_string());"));
    // Engine controls keep icon + short label buttons inside a button group,
    // with full labels preserved on tooltip/aria.
    assert!(overview.contains("button_group(ui, |ui| {"));
    assert_eq!(overview.matches("overview_engine_button(").count(), 5);
    let engine_controls = overview
        .split("fn overview_engine_controls(")
        .nth(1)
        .expect("engine controls exist")
        .split("fn overview_engine_meta(")
        .next()
        .expect("engine meta follows controls");
    assert!(!engine_controls.contains(".icon_only()"));
    assert!(!overview.contains("OVERVIEW_ENGINE_BUTTON_WIDTH"));
    for (short, full) in [
        (
            "tr(lang, \"启动\", \"Start\")",
            "tr(lang, \"启动引擎\", \"Start engine\")",
        ),
        (
            "tr(lang, \"停止\", \"Stop\")",
            "tr(lang, \"停止引擎\", \"Stop engine\")",
        ),
        (
            "tr(lang, \"重启\", \"Restart\")",
            "tr(lang, \"重启引擎\", \"Restart engine\")",
        ),
    ] {
        assert!(overview.contains(short));
        assert!(overview.contains(full));
    }
    let helper = src
        .split("fn overview_engine_button(")
        .nth(1)
        .expect("engine button helper exists")
        .split("fn push_unique_address(")
        .next()
        .expect("helper ends at next function");
    let helper_flat = helper.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(helper_flat.contains(
        "ui.stack() .min_w(OVERVIEW_ENGINE_BUTTON_MIN_WIDTH) .justify_center() .items_center()"
    ));
    assert!(helper.contains(".button(\"\")"));
    assert!(helper.contains(".w_fill()"));
    assert!(helper.contains(".variant(button.variant)"));
    assert!(helper.contains(".tooltip(button.label)"));
    assert!(helper.contains(".aria_label(button.label)"));
    assert!(helper.contains(".disabled(button.disabled)"));
    assert!(helper.contains(".text_color(foreground)"));
    assert!(helper.contains(".opacity(opacity)"));
    assert!(helper.contains("short_label"));
    assert!(helper.contains(".text_size(13.0)"));
    assert!(helper.contains(".font_medium()"));
    assert!(helper.contains("ui.row()"));
    assert!(helper.contains(".gap(6)"));
    assert!(helper.contains("ui.icon(button.icon).size(OVERVIEW_ENGINE_BUTTON_ICON)"));
    assert!(helper.contains("ui.spinner().size(14.0)"));
    assert!(helper.contains("static_loading_spinner(ui, foreground)"));
    assert!(!helper.contains(".loading("));
    assert!(overview.contains("form_control_theme(&ui.theme())"));
    assert!(overview.contains("ButtonVariant::Primary"));
    assert!(overview.contains("ButtonVariant::Danger"));
    assert_eq!(overview.matches("ButtonVariant::Secondary").count(), 2);
    assert!(!overview.contains("ButtonVariant::Ghost"));
    assert!(overview.contains("danger_button_theme(&ui.theme())"));
    assert_eq!(
        overview
            .matches("disabled_button_theme(&ui.theme())")
            .count(),
        2
    );
    assert!(overview
        .contains("let restart_available = matches!(phase, \"running\" | \"degraded\") && !busy;"));
    assert!(overview.contains("self.engine_busy"));
    assert!(overview.contains("EngineBusy::Start"));
    assert!(overview.contains("EngineBusy::Stop"));
    assert!(overview.contains("EngineBusy::Restart"));
    assert!(overview.contains("OpTag::EngineStart"));
    assert!(overview.contains("OpTag::EngineRestart"));
    assert!(overview.contains("OpTag::EngineStop"));
    assert!(overview.contains("ui.open_dialog(\"confirm-engine-stop\")"));
    assert!(overview.contains("alert_dialog("));
    assert!(overview.contains("self.start_op(OpTag::EngineStop);"));
    // Scheduling strategy, adapter rows and compact weight sliders save
    // immediately through the scheduling state machine; there are no save
    // buttons left in the card.
    assert!(overview.contains("tr(lang, \"负载均衡策略\", \"Scheduling strategy\")"));
    assert!(overview_normalized.contains(
        ".select(&mut strategy_index, &strategy_options) .w(OVERVIEW_STRATEGY_SELECT_WIDTH) .disabled(saving) .tooltip(tr("
    ));
    assert!(overview.contains(".changed()"));
    assert!(overview.contains("let saving = self.scheduling.inflight.is_some();"));
    assert!(overview.contains("let weighted = selected_strategy == \"weighted\";"));
    assert!(overview.contains(".checkbox(&mut selected, \"\")"));
    assert!(overview.contains(".disabled(saving)"));
    assert!(overview.contains("adapter.selected = selected;"));
    assert!(overview.contains("adapters_changed = true;"));
    assert!(overview.contains(".slider(&mut weight, 1..=100)"));
    assert!(overview.contains(".w(adapter_slider_width)"));
    assert!(overview.contains("let slider_disabled = saving || !weighted || !adapter.selected;"));
    assert!(overview.contains(".disabled(slider_disabled)"));
    assert!(overview.contains("weight_committed = true;"));
    assert!(overview.contains("weight_updates.push((index, weight));"));
    assert!(overview.contains("for (index, weight) in weight_updates"));
    assert!(overview.contains("权重 1–100，仅加权策略启用"));
    assert!(overview.contains("Weight 1–100, used by weighted strategy"));
    assert!(overview.contains("OpTag::AdapterRefresh"));
    assert!(overview.contains("if retry_clicked {"));
    assert!(overview.contains("self.retry_scheduling_save();"));
    assert!(
        overview.contains("} else if strategy_changed || adapters_changed || weight_committed {")
    );
    assert!(overview.contains("self.clear_scheduling_feedback_for_edit();"));
    assert!(overview.contains("self.scheduling.strategy = Some(selected_strategy.clone());"));
    assert!(overview.contains("self.request_scheduling_save();"));
    // The status row communicates saving, applied and failure-with-retry
    // states instead of relying on a save button or toast.
    assert!(overview.contains("tr(lang, \"调度说明\", \"Scheduling details\")"));
    assert!(overview.contains("修改策略、网卡勾选或权重后立即保存并应用。"));
    assert!(overview
        .contains("Changes to strategy, adapter selection or weights save and apply immediately."));
    assert!(overview.contains("if let Some(error) = scheduling_error {"));
    assert!(overview.contains("alert_error_action("));
    assert!(overview.contains("tr(lang, \"重试\", \"Retry\")"));
    assert!(overview.contains("调度设置保存失败"));
    assert!(overview.contains("Scheduling save failed"));
    assert!(overview.contains("loading_spinner(ui, animate);"));
    assert!(overview.contains("正在保存并应用…"));
    assert!(overview.contains("Saving and applying…"));
    assert!(overview.contains("status_text(ui, Tone::Success, tr(lang, \"已生效\", \"Applied\"))"));
    assert!(overview.contains("修改立即保存并生效"));
    assert!(overview.contains("Changes save and apply immediately"));
    // No legacy save buttons, footer action row or save icon remain.
    for removed in [
        "保存网卡选择",
        "保存调度",
        "action_row_end(ui, |ui| {",
        "IconName::Save",
        "OpTag::EngineSaveScheduling",
        "OpTag::AdapterSaveSelection",
        "scheduling_strategy_draft",
    ] {
        assert!(
            !overview.contains(removed),
            "removed scheduling save token: {removed}"
        );
    }
    // Tray/close-behavior and runtime Overview cards are removed entirely.
    for removed in [
        "托盘与关闭行为",
        "Tray & close behavior",
        "运行环境",
        "\"Runtime\"",
        "托盘行为说明",
        "Tray behavior",
        "\"Tray phase\"",
        "\"Close to tray\"",
        "LoadKind::Ping",
        "truncate_chars(&handshake.config_path",
    ] {
        assert!(
            !overview.contains(removed),
            "removed Overview card token: {removed}"
        );
    }
    // The scheduling card follows directly after the quick stats card with
    // no leftover wrapper/grid gap.
    let stats = overview
        .find("// Full-width quick metrics card")
        .expect("quick stats card");
    let scheduling = overview
        .find("\"调度与网卡\", \"Scheduling & adapters\"")
        .expect("scheduling card");
    assert!(stats < scheduling);
    assert!(!overview.contains("side_columns"));
    // Old duplicated quick-stat phase/mode items moved into the Hero; the
    // metrics strip only carries data values.
    assert!(!overview.contains("tr(lang, \"引擎阶段\", \"Engine phase\")"));
    assert!(!overview.contains("tr(lang, \"运行模式\", \"Run mode\")"));
    assert!(overview.contains("tr(lang, \"今日累计\", \"Today\")"));
    assert!(overview.contains("tr(lang, \"本次会话\", \"Session\")"));
    assert!(overview.contains("tr(lang, \"活动连接\", \"Active connections\")"));
    assert!(overview.contains("tr(lang, \"拦截域名\", \"Blocked domains\")"));
    assert!(overview.contains("tr(lang, \"已选网卡\", \"Selected adapters\")"));
    assert!(!overview.contains("tr(lang, \"会话流量\", \"Session bytes\")"));
    assert!(!overview.contains("tr(lang, \"连接\", \"Connections\")"));
}

#[test]
fn overview_removes_page_heading_and_hosts_refresh_on_first_card() {
    let src = crate::test_sources::pages_source();
    let overview = src
        .split("fn page_overview(")
        .nth(1)
        .expect("page_overview exists")
        .split("fn page_blocked(")
        .next()
        .expect("page_blocked follows page_overview");
    let page_body = overview
        .split("fn overview_refresh_button(")
        .next()
        .expect("refresh helper follows page_overview");
    // The Overview page no longer renders its own title row, page icon or
    // top-right refresh action; content starts directly with the first card.
    for removed in [
        "page_header_with(",
        "page.label(",
        "page.icon(",
        "tr(lang, \"刷新\", \"Refresh\")",
        "IconName::Refresh",
        "self.start_load(LoadKind::Engine);",
    ] {
        assert!(
            !page_body.contains(removed),
            "overview page header leftover: {removed}"
        );
    }
    assert!(page_body.contains("let lang = self.lang;"));
    assert!(page_body.contains("self.overview_engine_surface(ui, lang, &mode, &strategy);"));
    // The page refresh action lives once in its helper on the first card as a
    // quiet icon-only ghost button, keeping the accessible "刷新 / Refresh"
    // name on the button/tooltip/ARIA and the same snapshot reload behavior.
    let refresh = overview
        .split("fn overview_refresh_button(")
        .nth(1)
        .expect("refresh helper exists")
        .split("fn overview_engine_surface(")
        .next()
        .expect("refresh helper precedes engine surface");
    for marker in [
        "let label = tr(lang, \"刷新\", \"Refresh\");",
        ".button(label)",
        ".ghost()",
        ".icon(IconName::Refresh)",
        ".icon_only()",
        ".tooltip(label)",
        ".aria_label(label)",
        ".clicked()",
        "self.start_load(LoadKind::Engine);",
        "self.start_load(LoadKind::Tray);",
        "self.start_load(LoadKind::Adapters);",
        "self.load_traffic_stats(false);",
    ] {
        assert!(
            refresh.contains(marker),
            "overview refresh helper missing {marker}"
        );
    }
    assert_eq!(refresh.matches(".button(").count(), 1);
    assert!(!refresh.contains(".text("));
    let engine_surface = overview
        .split("fn overview_engine_surface(")
        .nth(1)
        .expect("engine surface exists")
        .split("fn overview_engine_status_title(")
        .next()
        .expect("engine surface ends before status title");
    assert_eq!(
        engine_surface
            .matches("self.overview_refresh_button(ui, lang);")
            .count(),
        2,
        "wide and narrow hero layouts each host one refresh action"
    );
    // Wide: refresh shares the top-right row with the speed cells, before the
    // chart. Narrow: refresh sits beside the status block above the speed band.
    let wide_right = engine_surface
        .split(".w(OVERVIEW_SPEED_COLUMN_WIDTH)")
        .nth(1)
        .expect("wide speed column exists")
        .split("render_overview_speed_chart(")
        .next()
        .expect("wide chart follows refresh row");
    let speed_cells = wide_right
        .find("overview_speed_cells(")
        .expect("wide speed cells");
    let wide_refresh = wide_right
        .find("self.overview_refresh_button(ui, lang);")
        .expect("wide refresh");
    assert!(wide_right.contains(".justify_end()"));
    assert!(speed_cells < wide_refresh);
    let narrow = engine_surface
        .split("// Narrow layout")
        .nth(1)
        .expect("narrow hero branch");
    let narrow_status = narrow
        .find("self.overview_engine_status_title(")
        .expect("narrow status");
    let narrow_refresh = narrow
        .find("self.overview_refresh_button(ui, lang);")
        .expect("narrow refresh");
    let narrow_band = narrow
        .find(".justify_between()")
        .expect("narrow speed band");
    assert!(narrow_status < narrow_refresh && narrow_refresh < narrow_band);
}

#[test]
fn overview_quick_stats_live_in_separate_horizontal_divided_card() {
    let src = crate::test_sources::pages_source();
    let overview = src
        .split("fn page_overview(")
        .nth(1)
        .expect("page_overview exists")
        .split("fn page_blocked(")
        .next()
        .expect("page_blocked follows page_overview");
    let strip = overview
        .split("fn overview_metrics_strip(")
        .nth(1)
        .expect("metrics strip exists")
        .split("fn overview_scheduling_surface(")
        .next()
        .expect("scheduling surface follows metrics strip");
    let strip_flat = strip.split_whitespace().collect::<Vec<_>>().join(" ");
    let engine_surface = overview
        .split("fn overview_engine_surface(")
        .nth(1)
        .expect("engine surface exists")
        .split("fn overview_engine_status_title(")
        .next()
        .expect("status title follows engine surface");
    // The engine hero no longer duplicates any metric tile, strip divider or
    // data-strip value label.
    assert!(!engine_surface.contains("stat_tile("));
    assert!(!engine_surface.contains("stat_strip_divider("));
    assert!(!engine_surface.contains("stat_items"));
    for (label, expected_occurrences) in [
        // Today/Session appear only in the metrics strip now that the separate
        // traffic-summary card is removed.
        ("tr(lang, \"今日累计\", \"Today\")", 1),
        ("tr(lang, \"本次会话\", \"Session\")", 1),
        ("tr(lang, \"活动连接\", \"Active connections\")", 1),
        ("tr(lang, \"拦截域名\", \"Blocked domains\")", 1),
        ("tr(lang, \"已选网卡\", \"Selected adapters\")", 1),
    ] {
        assert!(
            !engine_surface.contains(label),
            "hero must not duplicate {label}"
        );
        assert_eq!(
            strip.matches(label).count(),
            1,
            "stats strip must show {label} once"
        );
        assert!(strip.contains(label), "stats strip must show {label}");
        assert_eq!(
            overview.matches(label).count(),
            expected_occurrences,
            "overview should show {label} the expected number of times"
        );
    }
    // The old strip labels must not remain anywhere on the page.
    assert!(!overview.contains("tr(lang, \"会话流量\", \"Session bytes\")"));
    assert!(!overview.contains("tr(lang, \"连接\", \"Connections\")"));
    // The five data items live in their own full-width flat inset track with
    // zero outer padding, laid out in one stretched horizontal row.
    assert!(strip_flat.contains(
        "let t = ui.theme(); ui.container( Style::column() .w_fill() .p(0) .bg(metric_strip_bg(&t)) .border(1, metric_strip_stroke(&t)) .rounded(OVERVIEW_METRIC_RADIUS), ) .children(|ui| {"
    ));
    assert!(!strip.contains("group_surface"));
    assert!(!strip.contains(".bg_gradient("));
    assert!(!strip.contains(".shadow("));
    assert!(strip_flat.contains("ui.row().w_fill().items_stretch().children(|ui| {"));
    assert!(!strip.contains("ui.grid"));
    assert!(!strip.contains(".gap(12)"));
    assert!(!strip.contains("phase_label"));
    // A vertical hairline sits between adjacent items and each item is a flat
    // left-aligned tile without tone arguments.
    let items_loop = strip
        .split_once("ui.row().w_fill().items_stretch().children(|ui| {")
        .expect("metrics row")
        .1;
    assert!(
        items_loop.contains("for (index, (label, value)) in stat_items.into_iter().enumerate()")
    );
    let divider = items_loop.find("if index > 0 {").expect("divider guard");
    let divider_call = items_loop
        .find("stat_strip_divider(ui);")
        .expect("divider call");
    let tile_call = items_loop
        .find("stat_tile(ui, label, value);")
        .expect("tile call");
    assert!(divider < divider_call && divider_call < tile_call);
    assert_eq!(items_loop.matches("stat_strip_divider(ui);").count(), 1);
    assert_eq!(
        items_loop.matches("stat_tile(ui, label, value);").count(),
        1
    );
    // Fixed order: today, session, active connections, blocked domains,
    // selected adapters.
    let today = strip.find("\"今日累计\", \"Today\"").expect("today");
    let session = strip.find("\"本次会话\", \"Session\"").expect("session");
    let connections = strip
        .find("\"活动连接\", \"Active connections\"")
        .expect("active connections");
    let blocked = strip.find("拦截域名").expect("blocked domains");
    let adapters = strip.find("已选网卡").expect("selected adapters");
    assert!(
        today < session && session < connections && connections < blocked && blocked < adapters
    );
    // Functional values come from the traffic stats snapshot with safe
    // em-dash placeholders and the selected ratio.
    assert!(strip_flat.contains(
        "let stats = if self.connections_ui.stats.has_snapshot { Some(&self.connections_ui.stats.snapshot) } else { None };"
    ));
    assert!(strip_flat.contains(
        "stats .map(|snapshot| { format_connection_bytes(traffic_totals_total_bytes(&snapshot.today)) }) .unwrap_or_else(|| \"—\".into())"
    ));
    assert!(strip_flat.contains(
        "stats .map(|snapshot| { format_connection_bytes(traffic_totals_total_bytes(&snapshot.session)) }) .unwrap_or_else(|| \"—\".into())"
    ));
    assert!(strip_flat.contains(
        "stats .map(|snapshot| snapshot.active_connections.max(0).to_string()) .unwrap_or_else(|| \"—\".into())"
    ));
    assert!(strip_flat.contains("blocked.map(|n| n.to_string()).unwrap_or_else(|| \"—\".into())"));
    assert!(strip_flat
        .contains("visible_adapters(&self.adapters, self.hide_virtual_adapters_enabled())"));
    assert!(strip_flat.contains("format!(\"{selected}/{}\", visible.len())"));
}

#[test]
fn blocked_empty_adapter_placeholder_matches_form_control_metrics() {
    let src = crate::test_sources::pages_source();
    let empty = src
        .split("fn page_blocked(")
        .nth(1)
        .expect("page_blocked exists")
        .split("if adapter_choices.is_empty() {")
        .nth(1)
        .expect("empty adapter branch exists")
        .split("} else {")
        .next()
        .expect("non-empty adapter branch follows");
    let flat = empty.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        flat.contains(
            "ui.container( Style::row() .items_center() .w(220.0) .h(FORM_CONTROL_HEIGHT) .px(10) .border(1, t.border) .rounded(t.radius), )"
        ),
        "empty adapter placeholder should mimic the disabled input control"
    );
    assert!(flat.contains("ui.text(tr(lang, \"无可用网卡\", \"No adapters\")) .text_sm() .text_color(t.muted_foreground) .selectable()"));
    assert!(!empty.contains("ui.text_input"));
}

#[test]
fn overview_scheduling_header_aligns_policy_and_refresh_on_right() {
    let src = crate::test_sources::pages_source();
    let overview = src
        .split("fn page_overview(")
        .nth(1)
        .expect("page_overview exists")
        .split("fn page_blocked(")
        .next()
        .expect("page_blocked follows page_overview");
    let header = overview
        .split("// Header row: title on the left, policy selector and refresh on the right.")
        .nth(1)
        .expect("scheduling header row exists")
        .split("ui.separator();")
        .next()
        .expect("header is followed by a separator");
    // The header row splits the title left from controls right and wraps
    // cleanly when the window gets too narrow for one line.
    assert!(header.contains(".justify_between()"));
    assert!(header.contains(".flex_wrap()"));
    // The control group fills the remaining line and right-aligns itself, so
    // its wrapped line stays right aligned in narrow windows.
    assert!(header.contains("ui.row().w_fill().justify_end().children(|ui| {"));
    assert!(header.contains("ui.text(tr(lang, \"调度与网卡\", \"Scheduling & adapters\"))"));
    assert!(!header.contains("ui.heading("));
    assert!(header.contains(".text_size(OVERVIEW_CARD_TITLE_SIZE)"));
    assert!(header.contains(".font_semibold()"));
    assert!(header.contains(".line_height(OVERVIEW_CARD_TITLE_LINE_HEIGHT)"));
    assert!(header.contains(".text_color(t.foreground)"));
    assert!(header.contains("tr(lang, \"调度说明\", \"Scheduling details\")"));
    assert!(header.contains("info_tip("));
    assert!(header.contains("修改策略、网卡勾选或权重后立即保存并应用。"));
    assert!(header
        .contains("Changes to strategy, adapter selection or weights save and apply immediately."));
    // The policy label, strategy selector and refresh action share that
    // header row's right-aligned control group, wrapped in the 32 px form
    // control theme; both controls lock while a save is in flight, and the
    // weighted explanation lives in the selector tooltip instead of a separate
    // visible hint.
    assert!(header.contains("tr(lang, \"负载均衡策略\", \"Scheduling strategy\")"));
    assert!(header.contains("form_control_theme(&ui.theme())"));
    assert!(header.contains(".select(&mut strategy_index, &strategy_options)"));
    assert!(header.contains(".w(OVERVIEW_STRATEGY_SELECT_WIDTH)"));
    assert!(header.contains(".disabled(saving)"));
    assert!(header.contains("if !saving"));
    assert!(header.contains(".changed()"));
    assert!(header.contains(".tooltip(tr("));
    assert!(header.contains("加权策略按当前活跃网卡的权重分配流量。"));
    assert!(header.contains("weighted distributes traffic by the weights of active adapters."));
    assert!(!header.contains("加权（按活跃网卡权重）"));
    assert!(!header.contains("Weighted (per-adapter weights)"));
    assert!(header.contains("tr(lang, \"刷新网卡\", \"Refresh adapters\")"));
    assert!(header.contains("self.start_op(OpTag::AdapterRefresh);"));
    assert!(!header.contains("ui.column().gap(4)"));
    let heading = header.find("调度与网卡").expect("heading");
    let policy = header.find("负载均衡策略").expect("policy label");
    let select = header
        .find(".select(&mut strategy_index, &strategy_options)")
        .expect("strategy select");
    let refresh = header.find("刷新网卡").expect("refresh button");
    assert!(heading < policy && policy < select && select < refresh);
}

#[test]
fn overview_adapter_row_uses_three_line_hierarchy_and_weight_on_right() {
    let src = crate::test_sources::pages_source();
    let overview = src
        .split("fn page_overview(")
        .nth(1)
        .expect("page_overview exists")
        .split("fn page_blocked(")
        .next()
        .expect("page_blocked follows page_overview");
    let adapter_row = overview
        .split("for index in visible_indices.iter().copied()")
        .nth(1)
        .expect("adapter rows exist")
        .split("for (index, weight) in weight_updates")
        .next()
        .expect("weight application follows adapter rows");
    assert!(overview.contains("visible_adapter_indices(&self.adapters, hide_virtual)"));
    assert!(adapter_row.contains("let Some(adapter) = self.adapters.get_mut(index) else"));
    let adapter_flat = adapter_row.split_whitespace().collect::<Vec<_>>().join(" ");
    // Each adapter is its own rounded row container with a 12 px gap, 14 px
    // horizontal and 12 px vertical padding, tinted by selection state, with no
    // separator rows between adapters.
    assert!(adapter_flat.contains(
        "ui.container( Style::row() .w_fill() .items_center() .gap(12) .px(OVERVIEW_ADAPTER_ROW_PADDING_X) .py(OVERVIEW_ADAPTER_ROW_PADDING_Y) .rounded(OVERVIEW_ADAPTER_ROW_RADIUS) .bg(row_bg) .border(1, row_border), ) .children(|ui| {"
    ));
    assert!(adapter_row.contains("let row_bg = adapter_row_bg(&t, selected);"));
    assert!(adapter_row.contains("let row_border = adapter_row_border(&t, selected);"));
    assert!(!adapter_row.contains("ui.separator()"));
    assert!(adapter_row.contains(
        "let speed = overview_adapter_speed_display(self.engine.as_ref(), &adapter.name);"
    ));
    assert!(adapter_row.contains("let ip_info = adapter_ip_display(lang, adapter);"));
    assert!(adapter_row.contains("ui.column().w_fill().gap(2).children(|ui| {"));
    assert!(adapter_row.contains("adapter.description.trim().is_empty()"));
    assert!(adapter_row.contains("adapter.kind, adapter.if_index, adapter.metric"));
    assert!(adapter_row.contains("adapter.description"));
    // Line 1: wrapped identity row with 15 px name, virtual tag and down status.
    assert!(adapter_row.contains("ui.row().items_center().gap(8).flex_wrap().children(|ui| {"));
    assert!(adapter_row.contains("ui.text(adapter.name.clone())"));
    assert!(adapter_row.contains(".text_size(OVERVIEW_ADAPTER_NAME_SIZE)"));
    assert!(adapter_row.contains(".font_medium()"));
    assert!(adapter_row.contains(".line_height(OVERVIEW_ADAPTER_NAME_LINE_HEIGHT)"));
    assert!(adapter_row.contains(".layout_priority(2.0);"));
    assert!(adapter_row.contains("if adapter.is_virtual {"));
    assert!(adapter_row.contains("tag(ui, tr(lang, \"虚拟\", \"virtual\"), Tone::Neutral)"));
    assert!(adapter_row.contains("if !adapter.operational {"));
    assert!(adapter_row.contains("status_text("));
    assert!(adapter_row.contains("Tone::Warning"));
    assert!(adapter_row.contains("tr(lang, \"未连接\", \"down\")"));
    // Line 2: 12 px mono muted IP summary with full-text tooltip.
    assert!(adapter_flat.contains(
        "ui.text(ip_info) .w_fill() .text_size(OVERVIEW_ADAPTER_META_SIZE) .mono() .text_color(t.muted_foreground) .line_height(OVERVIEW_ADAPTER_META_LINE_HEIGHT) .truncate() .tooltip(ip_tooltip)"
    ));
    // Line 3: combined kind/if/metric/description metadata with full tooltip.
    assert!(adapter_flat.contains(
        "ui.text(meta_line.clone()) .w_fill() .text_size(OVERVIEW_ADAPTER_META_SIZE) .text_color(t.muted_foreground) .line_height(OVERVIEW_ADAPTER_META_LINE_HEIGHT) .truncate() .tooltip(meta_line)"
    ));
    assert_eq!(adapter_row.matches(".truncate()").count(), 3);
    let name = adapter_row.find("adapter.name.clone()").expect("name");
    let tag = adapter_row.find("tag(ui,").expect("virtual tag");
    let status = adapter_row.find("status_text(").expect("down status");
    let ip_line = adapter_row.find("ui.text(ip_info)").expect("IP line");
    let meta_line = adapter_row
        .find("ui.text(meta_line.clone())")
        .expect("meta line");
    assert!(name < tag && tag < status && status < ip_line && ip_line < meta_line);
    // A fixed-width right-aligned two-line speed column sits between the text
    // column and the weight group, using up/down traffic colors, mono
    // tabular numerals and a refresh tooltip; it never truncates.
    let speed_column = adapter_row
        .find("let (_, speed_response) = ui")
        .expect("speed column");
    let text_column = adapter_row
        .find("ui.column().w_fill().gap(2).children(|ui| {")
        .expect("text column");
    let weight_group = adapter_row
        .find("ui.row().items_center().gap(8).children(|ui| {")
        .expect("weight group");
    assert!(text_column < speed_column && speed_column < weight_group);
    assert!(adapter_flat
        .contains("Style::column() .w(OVERVIEW_ADAPTER_SPEED_WIDTH) .items_end() .gap(0),"));
    assert!(adapter_row.contains("overview_speed_colors(&t, speed.available)"));
    assert!(adapter_row.contains("speed.upload"));
    assert!(adapter_row.contains("speed.download"));
    assert_eq!(
        adapter_row
            .matches(".text_size(OVERVIEW_ADAPTER_SPEED_SIZE)")
            .count(),
        2
    );
    assert_eq!(adapter_row.matches(".mono()").count(), 3);
    assert_eq!(adapter_row.matches(".tabular_nums(true)").count(), 3);
    assert_eq!(
        adapter_row
            .matches(".line_height(OVERVIEW_ADAPTER_SPEED_LINE_HEIGHT)")
            .count(),
        2
    );
    assert!(adapter_flat.contains("tr( lang, \"当前网卡实时上行/下行速率，约每秒刷新\","));
    assert!(adapter_flat
        .contains("\"Current adapter upload/download rate, refreshed about once per second\","));
    assert!(!adapter_row.contains("tr(lang, \"采样时间\", \"Sampled at\")"));
    assert!(!adapter_row.contains("engine.sampled_at"));
    // Selection and weight controls stay in a trailing group after the text
    // column, lock while saving, commit weights on drag release or keyboard
    // change, and keep the 30 px right-aligned 13 px weight readout accented
    // only when weighted and selected.
    assert!(adapter_flat.contains(
        "if ui .checkbox(&mut selected, \"\") .disabled(saving) .changed() { adapter.selected = selected; adapters_changed = true; }"
    ));
    assert!(adapter_row.contains(".slider(&mut weight, 1..=100)"));
    assert!(adapter_row.contains(".w(adapter_slider_width)"));
    assert!(adapter_row.contains("let slider_disabled = saving || !weighted || !adapter.selected;"));
    assert!(adapter_row.contains(".disabled(slider_disabled)"));
    assert!(adapter_row.contains(".response();"));
    assert!(adapter_row.contains("if !slider_disabled && slider_response.changed() {"));
    assert!(adapter_row.contains("adapter.weight = weight;"));
    assert!(adapter_flat.contains(
        "if !slider_disabled && ((slider_response.changed() && !slider_response.pressed()) || slider_response.released()) { weight_committed = true; weight_updates.push((index, weight)); }"
    ));
    assert!(adapter_row.contains("let weight_active = weighted && selected;"));
    assert!(adapter_row.contains("权重 1–100，仅加权策略启用"));
    assert!(adapter_row.contains("Weight 1–100, used by weighted strategy"));
    assert!(adapter_flat
        .contains("ui.column() .w(OVERVIEW_WEIGHT_VALUE_WIDTH) .items_end() .children(|ui| {"));
    assert!(adapter_flat.contains(
        "ui.text(weight.to_string()) .text_size(OVERVIEW_WEIGHT_VALUE_SIZE) .font_semibold() .tabular_nums(true) .text_color(if weight_active { t.accent } else { t.muted_foreground });"
    ));
}

#[test]
fn overview_adapter_ip_summary_formats_ipv4_ipv6_and_falls_back() {
    let both = AdapterView {
        ipv4_addresses: vec![" 10.0.0.143 ".into(), "".into(), "10.0.0.143".into()],
        ipv6_addresses: vec!["2001:db8::143".into(), "fe80::143".into()],
        ..AdapterView::default()
    };
    let expected = "IPv4 10.0.0.143 · IPv6 2001:db8::143, fe80::143";
    assert_eq!(adapter_ip_display(Lang::Zh, &both), expected);
    assert_eq!(adapter_ip_display(Lang::En, &both), expected);

    let legacy = AdapterView {
        address: "10.0.0.143".into(),
        source_ipv6: Some("2001:db8::143".into()),
        ..AdapterView::default()
    };
    assert_eq!(
        adapter_ip_display(Lang::En, &legacy),
        "IPv4 10.0.0.143 · IPv6 2001:db8::143"
    );

    let empty = AdapterView::default();
    assert_eq!(adapter_ip_display(Lang::Zh, &empty), "无 IP 地址");
    assert_eq!(adapter_ip_display(Lang::En, &empty), "No IP address");
}

#[test]
fn overview_removes_status_details_section() {
    let src = crate::test_sources::pages_source();
    let overview = src
        .split("fn page_overview(")
        .nth(1)
        .expect("page_overview exists")
        .split("fn page_blocked(")
        .next()
        .expect("page_blocked follows page_overview");
    for removed in [
        "状态详情",
        "Status details",
        "collapsible(",
        "engine.reason",
    ] {
        assert!(
            !overview.contains(removed),
            "removed Overview status details token: {removed}"
        );
    }
}

#[test]
fn overview_start_mode_selection_prefers_valid_draft_and_falls_back() {
    assert_eq!(overview_start_mode_selection("proxy", None), "proxy");
    assert_eq!(overview_start_mode_selection("tun", None), "tun");
    assert_eq!(overview_start_mode_selection("bogus", None), "tun");
    assert_eq!(overview_start_mode_selection("tun", Some("proxy")), "proxy");
    assert_eq!(
        overview_start_mode_selection("proxy", Some("bogus")),
        "proxy"
    );
}

#[test]
fn overview_hero_uses_two_columns_when_wide_and_stacks_when_narrow() {
    let src = crate::test_sources::pages_source();
    let overview = src
        .split("fn page_overview(")
        .nth(1)
        .expect("page_overview exists")
        .split("fn page_blocked(")
        .next()
        .expect("page_blocked follows page_overview");
    let engine_surface = overview
        .split("fn overview_engine_surface(")
        .nth(1)
        .expect("engine surface exists")
        .split("fn overview_engine_status_title(")
        .next()
        .expect("status title follows engine surface");
    let hero_flat = engine_surface
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(engine_surface
        .contains("let wide = ui.available_width() >= OVERVIEW_TWO_COLUMN_MIN_WIDTH;"));
    // Wide layout: left flexible column and right 300 px speed column, with
    // no vertical stretch between them. The hero surface uses the accent
    // top-light gradient, accent stroke, 18 px radius and elevated shadow.
    assert!(engine_surface.contains(".bg_gradient(hero_surface_gradient(&t))"));
    assert!(engine_surface.contains(".border(1, hero_stroke(&t))"));
    assert!(engine_surface.contains(".rounded(OVERVIEW_HERO_RADIUS)"));
    assert!(engine_surface.contains(".shadow("));
    assert!(engine_surface.contains("hero_shadow(&t)"));
    // Hero padding is asymmetric: tighter top, original horizontal rhythm and
    // a lighter bottom so the status row hugs the top edge without crowding.
    assert!(engine_surface.contains("OVERVIEW_HERO_PADDING_TOP"));
    assert!(engine_surface.contains("OVERVIEW_HERO_PADDING_X"));
    assert!(engine_surface.contains("OVERVIEW_HERO_PADDING_BOTTOM"));
    assert!(hero_flat.contains(".px(hero_pad_x) .pt(hero_pad_top) .pb(hero_pad_bottom)"));
    assert!(engine_surface.contains("style.min_h(OVERVIEW_HERO_MIN_H)"));
    assert!(hero_flat.contains(
        "ui.row() .w_fill() .items_start() .gap(OVERVIEW_HERO_COLUMN_GAP) .children(|ui| {"
    ));
    assert!(hero_flat.contains(
        "ui.column() .w(OVERVIEW_SPEED_COLUMN_WIDTH) .items_end() .gap(10) .children(|ui| {"
    ));
    assert!(!engine_surface.contains(".items_stretch()"));
    let wide_row = engine_surface
        .find(".items_start()")
        .expect("wide two-column row");
    let left_column = engine_surface
        .find("ui.column().w_fill().gap(OVERVIEW_HERO_GAP).children(|ui| {")
        .expect("left hero column");
    assert!(hero_flat.contains("ui.column().gap(OVERVIEW_STATUS_SUBINFO_GAP).children(|ui| {"));
    let status_group = engine_surface
        .find(".gap(OVERVIEW_STATUS_SUBINFO_GAP)")
        .expect("status and subinfo group");
    let status_call = engine_surface
        .find("self.overview_engine_status_title(")
        .expect("status title call");
    let subinfo_call = engine_surface
        .find("self.overview_engine_subinfo(ui, lang);")
        .expect("subinfo call");
    let controls_call = engine_surface
        .find("self.overview_engine_controls(ui, lang, &phase, mode);")
        .expect("controls call");
    let meta_call = engine_surface
        .find("self.overview_engine_meta(ui, lang, strategy);")
        .expect("meta call");
    let right_column = engine_surface
        .find(".w(OVERVIEW_SPEED_COLUMN_WIDTH)")
        .expect("right speed column");
    assert!(
        wide_row < left_column
            && left_column < status_group
            && status_group < status_call
            && status_call < subinfo_call
            && subinfo_call < controls_call
            && controls_call < meta_call
            && meta_call < right_column
    );
    let wide_speed = &engine_surface[right_column..];
    let wide_speed_flat = wide_speed.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(wide_speed_flat
        .contains("overview_speed_cells( ui, lang, &speed, 24.0, OVERVIEW_SPEED_VALUE_SIZE, )"));
    assert!(wide_speed_flat
        .contains("overview_speed_chart_slot( ui, lang, &rate_chart, &speed, OVERVIEW_SPEED_CHART_WIDTH, OVERVIEW_SPEED_CHART_HEIGHT, )"));
    assert!(wide_speed.contains("OVERVIEW_SPEED_CHART_WIDTH,"));
    assert!(wide_speed.contains("OVERVIEW_SPEED_CHART_HEIGHT,"));
    // The chart sits in a shared slot with a dedicated top inset so the curve
    // is lowered without touching the speed row, refresh button or card padding.
    let chart_slot = src
        .split("fn overview_speed_chart_slot(")
        .nth(1)
        .expect("chart slot helper exists")
        .split("struct OverviewSpeedCell")
        .next()
        .expect("speed cell follows chart slot");
    let chart_slot_flat = chart_slot.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(chart_slot_flat.contains(
        "ui.column() .items_end() .pt(OVERVIEW_SPEED_CHART_TOP_GAP) .children(|ui| { render_overview_speed_chart(ui, lang, chart, speed, chart_width, chart_height); })"
    ));
    assert!(chart_slot_flat.contains(
        "render_overview_speed_chart(ui, lang, chart, speed, chart_width, chart_height)"
    ));
    assert_eq!(hero_flat.matches("overview_speed_chart_slot(").count(), 2);
    // Narrow layout: status, subinfo (grouped with the same subinfo spacing
    // token as the wide column), speed band with compact values and a 240x52
    // chart, controls, meta in order.
    let narrow = engine_surface
        .split("// Narrow layout")
        .nth(1)
        .expect("narrow hero branch");
    let narrow_flat = narrow.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(narrow_flat.contains("ui.row().w_fill().items_start().gap(12).children(|ui| {"));
    assert!(narrow_flat
        .contains("ui.column() .w_fill() .gap(OVERVIEW_STATUS_SUBINFO_GAP) .children(|ui| {"));
    let narrow_status = narrow
        .find("self.overview_engine_status_title(")
        .expect("narrow status");
    let narrow_subinfo = narrow
        .find("self.overview_engine_subinfo(ui, lang);")
        .expect("narrow subinfo");
    let band = narrow
        .find(".justify_between()")
        .expect("narrow speed band");
    let narrow_controls = narrow
        .find("self.overview_engine_controls(ui, lang, &phase, mode);")
        .expect("narrow controls");
    let narrow_meta = narrow
        .find("self.overview_engine_meta(ui, lang, strategy);")
        .expect("narrow meta");
    assert!(
        narrow_status < narrow_subinfo
            && narrow_subinfo < band
            && band < narrow_controls
            && narrow_controls < narrow_meta
    );
    let band_src = &narrow[band..narrow_controls];
    let band_flat = band_src.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(band_flat.contains(
        "overview_speed_cells( ui, lang, &speed, 20.0, OVERVIEW_SPEED_VALUE_SIZE_COMPACT, )"
    ));
    assert!(band_src.contains("overview_speed_chart_slot("));
    assert!(band_src.contains("OVERVIEW_SPEED_CHART_WIDTH_COMPACT,"));
    assert!(band_src.contains("OVERVIEW_SPEED_CHART_HEIGHT_COMPACT,"));
    assert!(band_src.contains("OVERVIEW_SPEED_VALUE_SIZE_COMPACT"));
    // Card-bottom error notice and stop confirmation dialog remain after
    // both layout branches.
    let notice = engine_surface
        .find("notice_with_detail(")
        .expect("unavailable notice");
    let dialog = engine_surface.find(".alert_dialog(").expect("stop dialog");
    assert!(narrow_meta < notice && notice < dialog);
    assert!(engine_surface.contains("\"confirm-engine-stop\""));
    // Shared 32 px control row: fixed-width segmented control on the left,
    // button group with icon + short label engine buttons on the right.
    assert!(overview.contains("form_control_theme(&ui.theme())"));
    assert!(!overview.contains("ui.select(&mut start_mode"));
    let controls = src
        .split("fn overview_engine_controls(")
        .nth(1)
        .expect("engine controls exist")
        .split("fn overview_engine_meta(")
        .next()
        .expect("meta follows controls");
    let controls_flat = controls.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(controls.contains("ui.column().w(OVERVIEW_START_MODE_WIDTH)"));
    assert!(controls_flat.contains(".segmented(&mut start_mode) .w_fill() .aria_label(mode_label)"));
    assert!(controls_flat.contains("button_group(ui, |ui| {"));
    let draft_write = controls
        .find("self.engine_start_mode_draft = Some(start_mode.to_string());")
        .expect("draft write");
    let buttons = controls
        .find("button_group(ui, |ui| {")
        .expect("button group");
    assert!(draft_write < buttons);
    assert_eq!(controls.matches("overview_engine_button(").count(), 5);
    assert!(controls
        .contains("let restart_available = matches!(phase, \"running\" | \"degraded\") && !busy;"));
}

#[test]
fn overview_wires_speed_cells_and_chart_into_engine_card() {
    let src = crate::test_sources::pages_source();
    let overview = src
        .split("fn page_overview(")
        .nth(1)
        .expect("page_overview exists")
        .split("fn page_blocked(")
        .next()
        .expect("page_blocked follows page_overview");
    assert!(overview.contains("overview_speed_display(self.engine.as_ref())"));
    let overview_flat = overview.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(overview_flat
        .contains("overview_speed_cells( ui, lang, &speed, 24.0, OVERVIEW_SPEED_VALUE_SIZE, )"));
    assert!(overview_flat.contains(
        "overview_speed_cells( ui, lang, &speed, 20.0, OVERVIEW_SPEED_VALUE_SIZE_COMPACT, )"
    ));
    assert!(!overview.contains("overview_speed_strip"));
    assert!(!overview.contains("tr(lang, \"采样时间\", \"Sampled at\")"));
    assert!(!overview.contains("engine.sampled_at"));
    let cells = src
        .split("fn overview_speed_cells(")
        .nth(1)
        .expect("speed cells exists")
        .split("fn overview_engine_button(")
        .next()
        .expect("engine button follows speed cells");
    assert!(cells.contains("overview_speed_colors(&t, speed.available)"));
    assert!(cells.contains("ui.row().items_start().gap(gap)"));
    assert!(cells.contains("tr(lang, \"下行\", \"Down\")"));
    assert!(cells.contains("tr(lang, \"上行\", \"Up\")"));
    assert_eq!(cells.matches("overview_speed_cell(").count(), 2);
    assert!(!cells.contains("metric_cell("));
    assert!(!cells.contains("overview_speed_metric"));
    assert!(!cells.contains("status_text"));
    let down = cells.find("IconName::ArrowDown").expect("down cell");
    let up = cells.find("IconName::ArrowUp").expect("up cell");
    assert!(down < up);
    // The private speed cell colors only icon/label semantically and keeps
    // the 30 px number in the foreground color with a quieter 13 px unit;
    // unavailable falls back to muted everywhere.
    let cell = src
        .split("fn overview_speed_cell(")
        .nth(1)
        .expect("speed cell exists")
        .split("fn overview_speed_cells(")
        .next()
        .expect("speed cells follows speed cell");
    let cell_flat = cell.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(cell_flat.contains(
        "let label_color = if cell.available { cell.color } else { t.muted_foreground };"
    ));
    assert!(cell_flat.contains(
        "let value_color = if cell.available { t.foreground } else { t.muted_foreground };"
    ));
    assert!(cell.contains("ui.icon(cell.icon).size(15.0).text_color(label_color)"));
    assert!(cell_flat.contains(
        "ui.text(cell.label.to_string()) .text_size(OVERVIEW_SPEED_LABEL_SIZE) .font_medium() .text_color(label_color)"
    ));
    assert!(cell.contains("let (number, unit) = overview_speed_value_parts(cell.value);"));
    assert!(cell_flat.contains("ui.row().items_baseline().gap(3).children(|ui| {"));
    assert!(cell_flat.contains(
        "ui.text(number.to_string()) .text_size(cell.value_size) .font_semibold() .tabular_nums(true) .line_height(value_line_height) .text_color(value_color);"
    ));
    assert!(cell_flat.contains(
        "if let Some(unit) = unit { ui.text(unit.to_string()) .text_size(OVERVIEW_SPEED_UNIT_SIZE) .font_medium() .text_color(t.muted_foreground);"
    ));
    assert!(!cell.contains("metric_cell"));
    assert_eq!(
        overview_speed_value_parts("2.0 KiB/s"),
        ("2.0", Some("KiB/s"))
    );
    assert_eq!(
        overview_speed_value_parts("512.0 B/s"),
        ("512.0", Some("B/s"))
    );
    assert_eq!(overview_speed_value_parts("—"), ("—", None));
    assert_eq!(overview_speed_value_parts("42"), ("42", None));
    assert_eq!(overview_speed_value_parts("  "), ("  ", None));
    // Shared metric_cell used by other pages is untouched.
    let design = crate::test_sources::design_source().replace("\r\n", "\n");
    let metric = design
        .split("pub(crate) fn metric_cell(")
        .nth(1)
        .expect("shared metric cell exists")
        .split("\n}\n")
        .next()
        .expect("metric cell body terminates");
    assert_eq!(metric.matches(".text_color(color)").count(), 3);
    assert!(!metric.contains("t.foreground"));
    // Chart takes an explicit width/height; empty or all-zero history shows
    // the localized placeholder, while live data draws up/down series in
    // their semantic colors with 0.20 -> 0 area gradients and a baseline.
    let chart = src
        .split("fn render_overview_speed_chart(")
        .nth(1)
        .expect("chart renderer exists")
        .split("struct OverviewSpeedCell")
        .next()
        .expect("speed cell follows chart renderer");
    let chart_flat = chart.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(chart.contains("chart_width: f32"));
    assert!(chart.contains("chart_height: f32"));
    assert!(chart.contains("if chart.is_empty() || chart.max_bps <= 0.0 {"));
    assert!(chart_flat.contains("ui.stack().w(chart_width).h(chart_height)"));
    assert!(chart.contains("tr(lang, \"暂无速率数据\", \"No speed data yet\")"));
    assert!(chart.contains("t.border.alpha(0.45)"));
    assert!(chart.contains("t.border.alpha(0.5)"));
    assert!(chart.contains(".line((0.0, baseline_y), (width, baseline_y), 1.0, baseline_color)"));
    assert!(chart.contains("tr(lang, \"近期速率曲线\", \"Recent throughput curve\")"));
    assert!(chart.contains("ui.tooltip(&response, detail);"));
    assert!(chart_flat.contains(
        "ui.container( Style::default() .w_fill() .h_fill() .items_center() .justify_center(), )"
    ));
    assert_eq!(
        chart.matches(".canvas(chart_width, chart_height)").count(),
        2
    );
    assert!(chart.contains("StrokeStyle::new(2.0)"));
    assert!(chart.contains("LineCap::Round"));
    assert!(chart.contains("LineJoin::Round"));
    assert!(chart_flat.contains(
        "for (series, color) in [ (&chart.upload, traffic_up_color(&t)), (&chart.download, traffic_down_color(&t)), ]"
    ));
    assert!(chart.contains("ColorStop::new(color.alpha(0.20), 0.0)"));
    assert!(chart.contains("ColorStop::new(color.alpha(0.0), 1.0)"));
    assert!(chart.contains("GradientShape::Linear(180.0)"));
    assert!(chart.contains("FillRule::NonZero"));
    assert!(chart.contains("p.fill_path_gradient("));
    assert!(chart.contains("p.stroke_path("));
    assert!(chart_flat.contains(
        "p.stroke_path( &line, StrokeStyle::new(2.0) .cap(LineCap::Round) .join(LineJoin::Round), color, )"
    ));
    assert!(!chart.contains("accent"));
    assert_eq!(
        chart.matches("近期速率曲线").count(),
        2,
        "empty and live charts both keep the aria label"
    );
    let detail = src
        .split("fn overview_speed_detail(")
        .nth(1)
        .expect("speed detail exists")
        .split("fn render_overview_speed_chart(")
        .next()
        .expect("chart renderer follows detail");
    assert!(detail.contains("tr(lang, \"下行\", \"Down\")"));
    assert!(detail.contains("tr(lang, \"上行\", \"Up\")"));
    assert!(!src.contains("实时速率"));
    assert!(!src.contains("Live speed"));
    assert!(!src.contains("tr(lang, \"下载\", \"Download\")"));
    assert!(!src.contains("tr(lang, \"上传\", \"Upload\")"));
}

#[test]
fn overview_speed_colors_color_values_and_fall_back_to_muted() {
    for dark in [false, true] {
        let theme = crate::design::base_theme(dark);
        let (down, up) = overview_speed_colors(&theme, true);
        assert_eq!(down, traffic_down_color(&theme));
        assert_eq!(up, traffic_up_color(&theme));
        assert_ne!(down, up);
        assert_ne!(down, theme.muted_foreground);
        assert_ne!(up, theme.muted_foreground);
        let (down_unavailable, up_unavailable) = overview_speed_colors(&theme, false);
        assert_eq!(down_unavailable, theme.muted_foreground);
        assert_eq!(up_unavailable, theme.muted_foreground);
    }
    let light = crate::design::base_theme(false);
    let dark = crate::design::base_theme(true);
    assert_eq!(
        overview_speed_colors(&light, true),
        (traffic_down_color(&light), traffic_up_color(&light))
    );
    assert_eq!(
        overview_speed_colors(&dark, true),
        (traffic_down_color(&dark), traffic_up_color(&dark))
    );
}

#[test]
fn page_headers_keep_titles_without_descriptive_copy() {
    let src = crate::test_sources::pages_source();
    let production = src.split("#[cfg(test)]").next().expect("production code");
    for removed in [
        "引擎状态、调度与连接概览",
        "Engine status, scheduling and connections",
        "按网卡维护运行时拦截域名",
        "Runtime blocked domains by adapter",
        "仅接受裸主机名（例如 example.com）。",
        "Bare hostnames only (for example example.com).",
    ] {
        assert!(
            !production.contains(removed),
            "pages.rs still renders {removed}"
        );
    }
}

#[test]
fn connections_default_sort_shows_newest_created_first_and_keeps_other_sorts() {
    let default_sort = ConnectionsUi::default().sort;
    assert_eq!(default_sort.key, ConnectionSortKey::Created);
    assert!(!default_sort.ascending);

    let older = ConnectionView {
        id: 1,
        process: "old.exe".into(),
        started_at: "2026-12-22T01:02:03Z".into(),
        bytes_up: 10,
        bytes_down: 10,
        ..Default::default()
    };
    let middle = ConnectionView {
        id: 2,
        process: "new.exe".into(),
        started_at: "2026-12-22T01:05:03Z".into(),
        ..Default::default()
    };
    let newer = ConnectionView {
        id: 3,
        process: "new.exe".into(),
        started_at: "2026-12-22T01:06:03Z".into(),
        ..Default::default()
    };
    let items = vec![older.clone(), middle.clone(), newer.clone()];

    let ordered = crate::pages::select_connections(&items, "", "all", "", default_sort);
    assert_eq!(
        ordered.iter().map(|item| item.id).collect::<Vec<_>>(),
        vec![3, 2, 1]
    );
    let ascending = ConnectionSort {
        key: ConnectionSortKey::Created,
        ascending: true,
    };
    let ordered = crate::pages::select_connections(&items, "", "all", "", ascending);
    assert_eq!(
        ordered.iter().map(|item| item.id).collect::<Vec<_>>(),
        vec![1, 2, 3]
    );

    let duration_desc = ConnectionSort {
        key: ConnectionSortKey::Duration,
        ascending: false,
    };
    let ordered = crate::pages::select_connections(&items, "", "all", "", duration_desc);
    assert_eq!(
        ordered.iter().map(|item| item.id).collect::<Vec<_>>(),
        vec![1, 2, 3]
    );

    let groups = crate::pages::group_connections_by_process(&items, default_sort);
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].summary.process, "new.exe");
    assert_eq!(
        groups[0]
            .connections
            .iter()
            .map(|item| item.id)
            .collect::<Vec<_>>(),
        vec![3, 2]
    );
    assert_eq!(groups[0].summary.started_at, "2026-12-22T01:05:03Z");
    assert_eq!(groups[1].summary.process, "old.exe");

    let missing = ConnectionView {
        id: 4,
        process: "none.exe".into(),
        ..Default::default()
    };
    let with_missing = vec![missing.clone(), older.clone()];
    let ordered = crate::pages::select_connections(&with_missing, "", "all", "", default_sort);
    assert_eq!(
        ordered.iter().map(|item| item.id).collect::<Vec<_>>(),
        vec![1, 4]
    );
    let ordered = crate::pages::select_connections(&with_missing, "", "all", "", ascending);
    assert_eq!(
        ordered.iter().map(|item| item.id).collect::<Vec<_>>(),
        vec![1, 4]
    );

    assert_eq!(
        crate::pages::format_created_at_label(Lang::Zh, "14:23:05"),
        "创建于 14:23:05"
    );
    assert_eq!(
        crate::pages::format_created_at_label(Lang::En, "2:23:05 PM"),
        "Created 2:23:05 PM"
    );
}

#[test]
fn plugins_page_wires_management_surfaces_and_confirmed_dialogs() {
    let src = include_str!("plugins.rs");
    for marker in [
        "page_header_with(ui, lang, page, |ui| {",
        "self.load_plugins();",
        "group_surface(ui, |ui| {",
        "// Installed plugins list.",
        "\"Install local plugin\"",
        "\"Enable\"",
        "\"Disable\"",
        "\"Uninstall\"",
        "config_schema",
        "plugin_config_schema(",
        "plugin_config_from_draft(",
        "plugin_has_routing_rules(&plugin)",
        "plugin_status_tone(",
        "plugin_status_label(lang,",
        "self.plugins_select(&id);",
        "self.plugins_enable_start(id);",
        "self.plugins_disable_start(id);",
        "self.plugins_configure_start(id, config);",
        "self.plugins_start_preview(id, outbound);",
        "self.plugins_start_logs(id);",
        "self.plugins_trust_start(key_id, public_key, comment);",
        "self.plugins_install_start(source);",
        "self.plugins_uninstall_start(target.0);",
        "self.plugins_apply_start(target.0, target.1);",
        "self.plugins_untrust_start(target.0);",
        "ui.dialog(DIALOG_UNINSTALL)",
        "ui.dialog(DIALOG_APPLY_RULES)",
        "ui.dialog(DIALOG_UNTRUST_KEY)",
        "dialog_theme(&ui.theme())",
        "ui.dialog_dismissed(DIALOG_UNINSTALL)",
        "ui.dialog_dismissed(DIALOG_APPLY_RULES)",
        "ui.dialog_dismissed(DIALOG_UNTRUST_KEY)",
        "ui.open_dialog(DIALOG_UNINSTALL)",
        "ui.open_dialog(DIALOG_APPLY_RULES)",
        "ui.open_dialog(DIALOG_UNTRUST_KEY)",
        "validate_plugin_key_id(&key_id_draft)",
        "validate_plugin_public_key(&public_key_draft)",
        "validate_plugin_outbound(outbound).is_ok()",
    ] {
        assert!(
            src.contains(marker),
            "plugins page missing marker: {marker}"
        );
    }
    for marker in [
        "\"Installed plugins\"",
        "\"No plugins installed\"",
        "\"No log output yet.\"",
        "\"No trusted keys yet\"",
        "\"Preview rules\"",
        "\"Apply rules\"",
        "\"Refresh logs\"",
        "\"Trust key\"",
        "\"Routing rules\"",
        "\"Trusted signing keys\"",
        "Plugin disabled; enable it before previewing or merging rules.",
        "Plugin disabled; enable it before running hooks, previewing or merging rules.",
    ] {
        assert!(
            src.contains(marker),
            "plugins page missing bilingual/state text: {marker}"
        );
    }
    assert!(
        !src.contains(".small()"),
        "plugins page must not shrink controls below the default action height"
    );
}
