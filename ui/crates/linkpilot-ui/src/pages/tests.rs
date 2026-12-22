//! Unit tests for page renderers and source guards.

use super::overview::*;
use crate::design::{traffic_down_color, traffic_up_color, OVERVIEW_RATE_HISTORY_MAX};
use crate::models::*;
use crate::util::*;
use crate::UiApp;
use cpui::Tone;
use linkpilot_ipc::{AdapterView, EngineSnapshot, TrafficRatePoint};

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
        ("running", Tone::Success, "运行中", "running"),
        ("starting", Tone::Warning, "启动中", "starting"),
        ("stopping", Tone::Warning, "停止中", "stopping"),
        ("stopped", Tone::Neutral, "已停止", "stopped"),
        ("degraded", Tone::Neutral, "降级", "degraded"),
    ] {
        let (actual_tone, actual_label) = overview_engine_phase_display(Lang::Zh, phase);
        assert_eq!(actual_tone, tone);
        assert_eq!(actual_label, zh_label);
        let (en_tone, en_label) = overview_engine_phase_display(Lang::En, phase);
        assert_eq!(en_tone, tone);
        assert_eq!(en_label, en_label);
    }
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
    assert!(overview.contains("phase_label.clone()"));
    assert!(overview.contains("phase_tone,"));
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
    // Page-level refresh keeps reloading all overview snapshots.
    assert!(overview.contains("self.start_load(LoadKind::Engine);"));
    assert!(overview.contains("self.start_load(LoadKind::Tray);"));
    assert!(overview.contains("self.start_load(LoadKind::Adapters);"));
    // Engine start mode tags, start action and stop confirmation dialog.
    assert!(overview.contains("tr(lang, \"启动模式\", \"Start mode\")"));
    assert!(overview.contains("tr(lang, \"系统代理\", \"System Proxy\")"));
    assert!(!overview.contains("系统代理模式"));
    assert!(!overview.contains("ui.select(&mut start_mode"));
    assert!(overview.contains(".segmented(&mut start_mode)"));
    assert!(overview.contains(".aria_label(mode_label)"));
    assert!(!overview.contains("field_label(ui, mode_label)"));
    let overview_normalized = overview.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(overview_normalized
        .contains(".segmented(&mut start_mode) .w_fill() .aria_label(mode_label)"));
    assert!(overview.contains("tr(lang, \"TUN 模式\", \"TUN mode\")"));
    assert!(overview.contains("if mode_changed {"));
    assert!(overview.contains("self.engine_start_mode_draft = Some(start_mode.to_string());"));
    assert!(overview.contains("OpTag::EngineStart"));
    assert!(overview.contains("OpTag::EngineRestart"));
    assert!(overview.contains("ui.open_dialog(\"confirm-engine-stop\")"));
    assert!(overview.contains("alert_dialog("));
    assert!(overview.contains("self.start_op(OpTag::EngineStop);"));
    // Engine controls stay compact icon buttons that fill the tag row width.
    assert!(!overview.contains(".icon_only()"));
    assert!(!overview.contains("OVERVIEW_ENGINE_BUTTON_WIDTH"));
    assert_eq!(overview.matches("overview_engine_icon_button(").count(), 4);
    assert!(overview_normalized.contains("ui.row().w_fill().gap(8).items_center().children(|ui| {"));
    for label in ["start_label", "stop_label", "restart_label"] {
        assert!(overview.contains(label));
    }
    let helper = src
        .split("fn overview_engine_icon_button(")
        .nth(1)
        .expect("engine icon button helper exists")
        .split("\nfn ")
        .next()
        .expect("helper ends at next function");
    assert!(helper.contains("ui.stack()"));
    assert!(helper.contains(".w_fill()"));
    assert!(helper.contains(".justify_center()"));
    assert!(helper.contains(".items_center()"));
    assert!(helper.contains(".button(\"\")"));
    assert!(helper.contains(".variant(variant)"));
    assert!(helper.contains(".tooltip(label)"));
    assert!(helper.contains(".aria_label(label)"));
    assert!(helper.contains(".disabled(disabled)"));
    assert!(helper.contains("ui.icon(icon)"));
    assert!(helper.contains("ui.spinner()"));
    assert!(helper.contains(".text_color(foreground)"));
    assert!(helper.contains(".opacity(opacity)"));
    assert!(!helper.contains(".loading("));
    assert!(overview.contains("tr(lang, \"重启引擎\", \"Restart engine\")"));
    assert!(overview.contains("matches!(phase.as_str(), \"running\" | \"degraded\")"));
    assert!(overview.contains("self.engine_busy"));
    assert!(overview.contains("EngineBusy::Start"));
    assert!(overview.contains("EngineBusy::Stop"));
    assert!(overview.contains("EngineBusy::Restart"));
    // Scheduling strategy, weighted toggle and adapter rows.
    assert!(overview.contains("tr(lang, \"负载均衡策略\", \"Scheduling strategy\")"));
    assert!(overview_normalized
        .contains(".select(&mut strategy_index, &strategy_options) .w(200) .tooltip(tr("));
    assert!(overview.contains(".changed()"));
    assert!(overview_normalized
        .contains("self.scheduling_strategy_draft = Some(selected_strategy.clone());"));
    assert!(overview.contains("let weighted = selected_strategy == \"weighted\";"));
    assert_eq!(
        overview
            .matches("let strategy_id = selected_strategy.clone();")
            .count(),
        2
    );
    assert_eq!(overview.matches("strategy: Some(strategy_id),").count(), 2);
    assert!(overview.contains("ui.checkbox(&mut selected, \"\")"));
    assert!(overview.contains(".slider(&mut weight, 1..=100)"));
    assert!(overview.contains(".w(adapter_slider_width)"));
    assert!(overview.contains(".disabled(!weighted || !adapter.selected)"));
    assert!(overview.contains("OpTag::AdapterRefresh"));
    assert!(overview.contains("OpTag::EngineSaveScheduling"));
    assert!(overview.contains("OpTag::AdapterSaveSelection"));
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
        "tag(",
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
    // Quick stats card keeps localized labels and safe placeholders.
    assert!(overview.contains("tr(lang, \"引擎阶段\", \"Engine phase\")"));
    assert!(overview.contains("tr(lang, \"运行模式\", \"Run mode\")"));
    assert!(overview.contains("tr(lang, \"已选网卡\", \"Selected adapters\")"));
    assert!(overview.contains("tr(lang, \"拦截域名\", \"Blocked domains\")"));
    assert!(overview.contains("tr(lang, \"连接\", \"Connections\")"));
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
    let hero = overview
        .split("// Hero surface")
        .nth(1)
        .expect("hero surface exists")
        .split("// Full-width quick metrics card")
        .next()
        .expect("stats card comment follows hero");
    let stats_card = overview
        .split("// Full-width quick metrics card")
        .nth(1)
        .expect("stats card exists")
        .split("let columns = overview_columns(ui.available_width());")
        .next()
        .expect("stats card precedes overview columns");
    // The engine hero no longer duplicates any quick metric tile or divider.
    assert!(!hero.contains("stat_tile("));
    assert!(!hero.contains("stat_strip_divider("));
    assert!(!hero.contains("stat_items"));
    for label in [
        "tr(lang, \"引擎阶段\", \"Engine phase\")",
        "tr(lang, \"运行模式\", \"Run mode\")",
        "tr(lang, \"已选网卡\", \"Selected adapters\")",
        "tr(lang, \"拦截域名\", \"Blocked domains\")",
        "tr(lang, \"连接\", \"Connections\")",
    ] {
        assert!(!hero.contains(label), "hero must not duplicate {label}");
        assert!(stats_card.contains(label), "stats card must show {label}");
    }
    // The five items live in their own full-width grouped surface, laid out
    // in one horizontal row with a vertical hairline between adjacent items.
    assert!(stats_card.contains("group_surface(ui, |ui| {"));
    assert!(stats_card.contains("ui.row()"));
    assert!(stats_card.contains(".w_fill()"));
    assert!(stats_card.contains(".gap(12)"));
    assert!(stats_card.contains(".items_center()"));
    assert!(!stats_card.contains("ui.grid"));
    assert!(!stats_card.contains(".flex_wrap()"));
    let items_loop = stats_card
        .split_once("group_surface(ui, |ui| {")
        .expect("stats surface")
        .1;
    assert!(items_loop
        .contains("for (index, (label, value, tone)) in stat_items.into_iter().enumerate()"));
    let divider = items_loop.find("if index > 0 {").expect("divider guard");
    let divider_call = items_loop
        .find("stat_strip_divider(ui);")
        .expect("divider call");
    let tile_call = items_loop
        .find("stat_tile(ui, label, value, tone);")
        .expect("tile call");
    assert!(divider < divider_call && divider_call < tile_call);
    assert_eq!(items_loop.matches("stat_strip_divider(ui);").count(), 1);
    assert_eq!(
        items_loop
            .matches("stat_tile(ui, label, value, tone);")
            .count(),
        1
    );
    // Functional values keep the live phase label, run mode, selected
    // adapter ratio, blocked count and connection count placeholders.
    assert!(stats_card.contains("phase_label.clone()"));
    let stats_normalized = stats_card.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(stats_normalized.contains(
        "if mode == \"tun\" { \"TUN\".to_string() } else { tr(lang, \"系统代理\", \"Proxy\").to_string() }"
    ));
    assert!(stats_card.contains("format!(\"{selected}/{}\", self.adapters.len())"));
    assert!(stats_card.contains("blocked.map(|n| n.to_string()).unwrap_or_else(|| \"—\".into())"));
    assert!(stats_normalized
        .contains("connections .map(|n| n.to_string()) .unwrap_or_else(|| \"—\".into())"));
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
    assert!(header.contains("ui.heading(tr(lang, \"调度与网卡\", \"Scheduling & adapters\"))"));
    assert!(header.contains("tr(lang, \"调度说明\", \"Scheduling details\")"));
    // The policy label, strategy selector and refresh action share that
    // header row's right-aligned control group; the weighted explanation
    // lives in the selector tooltip instead of a separate visible hint.
    assert!(header.contains("tr(lang, \"负载均衡策略\", \"Scheduling strategy\")"));
    assert!(header.contains(".select(&mut strategy_index, &strategy_options)"));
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
fn overview_adapter_row_keeps_identity_and_shows_ip_on_second_line() {
    let src = crate::test_sources::pages_source();
    let overview = src
        .split("fn page_overview(")
        .nth(1)
        .expect("page_overview exists")
        .split("fn page_blocked(")
        .next()
        .expect("page_blocked follows page_overview");
    let adapter_row = overview
        .split("for (index, adapter) in self.adapters.iter_mut().enumerate()")
        .nth(1)
        .expect("adapter rows exist")
        .split("let mut weight = adapter.weight.clamp(1, 100);")
        .next()
        .expect("weight control follows adapter identity");
    // Name, metadata and description stay together on the first line, while
    // IP information is rendered on the second line below them.
    assert!(adapter_row.contains("let ip_info = adapter_ip_display(lang, adapter);"));
    assert!(adapter_row.contains("ui.column().w_fill().gap(2).children(|ui| {"));
    assert!(adapter_row.contains("ui.row().w_fill().items_center().gap(8).children(|ui| {"));
    assert!(!adapter_row.contains(".flex_wrap()"));
    assert_eq!(adapter_row.matches(".truncate()").count(), 5);
    assert!(adapter_row.contains("ui.text(adapter.name.clone())"));
    assert!(adapter_row.contains(".layout_priority(2.0);"));
    assert!(adapter_row.contains("adapter.kind, adapter.if_index, adapter.metric"));
    assert!(adapter_row.contains(".layout_priority(1.0);"));
    assert!(adapter_row.contains("ui.text(adapter.description.clone())"));
    assert!(adapter_row.contains(".layout_priority(0.0);"));
    let name = adapter_row.find("adapter.name.clone()").expect("name");
    let meta = adapter_row
        .find("adapter.kind, adapter.if_index, adapter.metric")
        .expect("metadata");
    let description = adapter_row
        .find("adapter.description.clone()")
        .expect("description");
    let ip_line = adapter_row.find("ui.text(ip_info)").expect("IP line");
    assert!(name < meta && meta < description && description < ip_line);
    assert!(adapter_row.contains(".tooltip(ip_tooltip)"));
    // Selection and weight controls stay on the same row after the text.
    assert!(overview.contains("if ui.checkbox(&mut selected, \"\").changed()"));
    assert!(overview.contains(".slider(&mut weight, 1..=100)"));
    assert!(overview.contains(".disabled(!weighted || !adapter.selected)"));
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
fn overview_hero_stacks_mode_tags_above_buttons_left_and_speed_right() {
    let src = crate::test_sources::pages_source();
    let overview = src
        .split("fn page_overview(")
        .nth(1)
        .expect("page_overview exists")
        .split("fn page_blocked(")
        .next()
        .expect("page_blocked follows page_overview");
    let hero = overview
        .split("// Hero surface")
        .nth(1)
        .expect("hero surface exists")
        .split("// Full-width quick metrics card")
        .next()
        .expect("stats card follows hero");
    let hero_normalized = hero.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(hero_normalized
        .contains(".w_fill() .items_stretch() .justify_between() .gap(24) .flex_wrap()"));
    assert!(!hero.contains("ui.select(&mut start_mode"));
    assert!(!hero.contains("field_label(ui, mode_label)"));
    let left_column = hero
        .find("ui.column().gap(10).justify_end().children(|ui| {")
        .expect("left engine column");
    let segmented = hero
        .find(".segmented(&mut start_mode)")
        .expect("start mode tag group");
    let button_row = hero
        .find("ui.row().w_fill().gap(8).items_center().children(|ui| {")
        .expect("filled engine button row");
    let start = hero
        .find("tr(lang, \"启动引擎\", \"Start engine\")")
        .expect("start engine button");
    let stop = hero
        .find("tr(lang, \"停止引擎\", \"Stop engine\")")
        .expect("stop engine button");
    let restart = hero
        .find("tr(lang, \"重启引擎\", \"Restart engine\")")
        .expect("restart engine button");
    let right_column = hero
        .find("ui.column().items_end().justify_end().children(|ui| {")
        .expect("right speed column");
    let speed = hero
        .find("overview_speed_strip(ui, lang, &speed)")
        .expect("speed strip");
    assert!(
        left_column < segmented
            && segmented < button_row
            && button_row < start
            && start < stop
            && stop < restart
    );
    let tags = &hero[segmented..button_row];
    let tags_normalized = tags.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        tags_normalized.contains(".segmented(&mut start_mode) .w_fill() .aria_label(mode_label)")
    );
    assert!(tags.contains("self.engine_start_mode_draft = Some(start_mode.to_string());"));
    let buttons_normalized = hero[button_row..right_column]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(buttons_normalized.contains("ui.row().w_fill().gap(8).items_center().children(|ui| {"));
    assert_eq!(
        buttons_normalized
            .matches("overview_engine_icon_button(")
            .count(),
        4
    );
    assert!(restart < right_column && right_column < speed);
}

#[test]
fn overview_wires_speed_strip_into_engine_card() {
    let src = crate::test_sources::pages_source();
    let overview = src
        .split("fn page_overview(")
        .nth(1)
        .expect("page_overview exists")
        .split("fn page_blocked(")
        .next()
        .expect("page_blocked follows page_overview");
    assert!(overview.contains("overview_speed_display(self.engine.as_ref())"));
    assert!(overview.contains("overview_speed_strip(ui, lang, &speed)"));
    assert!(!overview.contains("tr(lang, \"采样时间\", \"Sampled at\")"));
    assert!(!overview.contains("engine.sampled_at"));
    let strip = src
        .split("fn overview_speed_strip(")
        .nth(1)
        .expect("speed strip exists")
        .split("impl UiApp")
        .next()
        .expect("impl follows speed strip");
    let design = crate::test_sources::design_source().replace("\r\n", "\n");
    let metric = design
        .split("pub(crate) fn metric_cell(")
        .nth(1)
        .expect("shared metric cell exists")
        .split("\n}\n")
        .next()
        .expect("metric cell body terminates");
    assert!(strip.contains("overview_speed_colors(&t, speed.available)"));
    assert!(strip.contains("tr(lang, \"下行\", \"Down\")"));
    assert!(strip.contains("tr(lang, \"上行\", \"Up\")"));
    assert_eq!(strip.matches("metric_cell(").count(), 2);
    assert!(!strip.contains("overview_speed_metric"));
    assert!(!strip.contains("status_text"));
    assert!(!src.contains("实时速率"));
    assert!(!src.contains("Live speed"));
    assert_eq!(metric.matches(".text_color(color)").count(), 3);
    assert!(!metric.contains("t.foreground"));
    let down = strip.find("IconName::ArrowDown").expect("down metric");
    let up = strip.find("IconName::ArrowUp").expect("up metric");
    assert!(down < up);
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
