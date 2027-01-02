use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use linkpilot_ipc::{
    discover_backend, AdapterRuntime, BackendClient, BackendConfig, BackendEvent, EngineSnapshot,
    EventNotification, IpcError, EVENT_TOPICS, PHASE1_METHODS, PROTOCOL_VERSION,
};
use serde_json::{json, Value};

fn mock_config() -> BackendConfig {
    BackendConfig::new(env!("CARGO_BIN_EXE_linkpilot-mock-backend"))
}

fn next_event(
    events: &std::sync::mpsc::Receiver<BackendEvent>,
    context: &str,
) -> EventNotification {
    match events.recv_timeout(Duration::from_secs(5)) {
        Ok(BackendEvent::Event(event)) => event,
        Ok(BackendEvent::Closed { .. }) => panic!("{context}: backend closed early"),
        Err(error) => panic!("{context}: {error}"),
    }
}

#[test]
fn handshake_echo_and_rpc_error() {
    let (client, _events) = BackendClient::spawn(mock_config()).expect("spawn mock");
    let handshake = client.handshake();
    assert_eq!(handshake.protocol_version, PROTOCOL_VERSION);
    assert_eq!(handshake.backend_version, "mock-0.2.0");
    assert!(handshake.supports("settings.snapshot") || handshake.supports("test.echo"));

    let echoed = client
        .request("test.echo", json!({"text": "你好，LinkPilot 🚀"}), None)
        .expect("echo");
    assert_eq!(echoed["text"], "你好，LinkPilot 🚀");

    let ping = client.ping().expect("ping");
    assert!(ping.pong);

    let error = client
        .request("test.fail", Value::Null, None)
        .expect_err("test.fail must fail");
    assert!(matches!(error, IpcError::Rpc(_)));
    assert_eq!(error.code(), Some(-32011));
    assert_eq!(error.kind(), Some("service_error"));

    let unknown = client
        .request("no.such.method", Value::Null, None)
        .expect_err("unknown method");
    assert_eq!(unknown.code(), Some(-32601));

    let before = Instant::now();
    client.shutdown();
    assert!(before.elapsed() < Duration::from_secs(5));
    // Requests after shutdown fail cleanly.
    assert!(client.request("test.echo", Value::Null, None).is_err());
}

#[test]
fn request_timeout_cancels_and_keeps_protocol_alive() {
    let (client, _events) = BackendClient::spawn(mock_config()).expect("spawn mock");
    let started = Instant::now();
    let error = client
        .request(
            "test.sleep",
            json!({"ms": 5000}),
            Some(Duration::from_millis(120)),
        )
        .expect_err("must time out");
    assert!(error.is_timeout(), "unexpected error: {error}");
    let elapsed = started.elapsed();
    assert!(
        elapsed >= Duration::from_millis(100),
        "returned too early: {elapsed:?}"
    );
    assert!(
        elapsed < Duration::from_secs(2),
        "timeout took too long: {elapsed:?}"
    );

    // The client sent $/cancel; the backend stays usable for later requests.
    let echoed = client
        .request("test.echo", json!({"ok": true}), None)
        .expect("echo after timeout");
    assert_eq!(echoed["ok"], true);

    // A request that finishes within its deadline succeeds.
    let slept = client
        .request(
            "test.sleep",
            json!({"ms": 40}),
            Some(Duration::from_millis(2000)),
        )
        .expect("short sleep");
    assert_eq!(slept["slept_ms"], 40);
    client.shutdown();
}

#[test]
fn events_are_delivered_in_order_with_sequence() {
    let (client, events) = BackendClient::spawn(mock_config()).expect("spawn mock");
    for n in 1..=2 {
        let result = client
            .request(
                "test.emit",
                json!({"topic": "test.event", "data": {"n": n}}),
                None,
            )
            .expect("emit");
        assert_eq!(result["emitted"], true);
    }
    for n in 1..=2 {
        let event = events
            .recv_timeout(Duration::from_secs(3))
            .expect("event notification");
        match event {
            BackendEvent::Event(event) => {
                assert_eq!(event.topic, "test.event");
                assert_eq!(event.seq, n);
                assert_eq!(event.data["n"], n);
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }
    client.shutdown();
}

#[test]
fn backend_crash_surfaces_exit_code_and_stderr_tail() {
    let (client, events) = BackendClient::spawn(mock_config()).expect("spawn mock");
    let error = client
        .request("test.crash", Value::Null, None)
        .expect_err("crash must fail the request");
    match &error {
        IpcError::BackendExited { code, stderr_tail } => {
            assert_eq!(*code, Some(7), "stderr: {stderr_tail}");
        }
        other => panic!("expected BackendExited, got {other:?}"),
    }
    assert!(error.is_connection_lost());
    match events
        .recv_timeout(Duration::from_secs(3))
        .expect("closed event")
    {
        BackendEvent::Closed { code, .. } => assert_eq!(code, Some(7)),
        other => panic!("unexpected event: {other:?}"),
    }
}

#[test]
fn shutdown_sends_protocol_notice_and_terminates_backend() {
    let (client, events) = BackendClient::spawn(mock_config()).expect("spawn mock");
    let pid = client.pid();
    client.shutdown();
    // The mock exits on system.shutdown, so the reader thread observes EOF.
    match events.recv_timeout(Duration::from_secs(3)) {
        Ok(BackendEvent::Closed { .. }) | Err(_) => {}
        Ok(other) => panic!("unexpected event: {other:?}"),
    }
    // If the process still existed, kill would be needed; shutdown already
    // waited for or killed it. On Windows a dead pid no longer opens.
    let _ = pid;
}

// ---- real Go backend smoke test (skipped when backend is not built) ------

fn unique_temp_dir(tag: &str) -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    std::env::temp_dir().join(format!(
        "linkpilot-ipc-{tag}-{}-{stamp}",
        std::process::id()
    ))
}

fn expiry_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
        + 1800
}

// Real backend vertical slice: runs with a temporary LINKPILOT_DATA_DIR and only
// read-only Phase 1 probes, temporary fixture writes, and validation errors.
// Cloud-host RDP safety: never add calls that start/stop the engine or TUN,
// change WFP/firewall/system proxy/adapters/DNS/autostart, open real host
// windows/URLs, or otherwise risk disconnecting an RDP session. Use mocks or
// an isolated test machine for those paths.
#[test]
fn real_backend_vertical_slice() {
    let program = match discover_backend() {
        Ok(program) => program,
        Err(error) => {
            eprintln!("SKIP real_backend_vertical_slice: {error}");
            return;
        }
    };
    let dir = unique_temp_dir("real");
    std::fs::create_dir_all(&dir).expect("create data dir");
    let settings = json!({
        "ai_enabled": true,
        "default_outbound": "aggregation",
        "steam_cdn_enabled": false,
        "mode": "proxy",
        "language": "en",
        "update_channel": "stable",
        "socks_port": 12345,
        "http_port": 12346,
        "system_proxy_takeover": true,
        "weighted": false,
        "strict_route": true,
        "tun_stack": "system",
        "dns_mode": "fakeip",
        "wfp_compatibility_state": {},
        "force_tun_connectivity_bypass": false,
        "blocked_domain_bypass": true,
        "blocked_domain_expiry": true,
        "close_to_tray": false,
        "hide_virtual_adapters": true,
        "autostart": false,
        "auto_start_engine": false,
        "dns_server": "223.5.5.5",
        "dns_policy": "auto",
        "dns_egress_mode": "auto",
        "selected_adapter_ids": [],
        "adapter_weights": {},
        "routing_rules": []
    });
    std::fs::write(
        dir.join("settings.json"),
        serde_json::to_vec_pretty(&settings).unwrap(),
    )
    .unwrap();
    let blocked = json!({
        "Ethernet": {
            "ads.example.com": expiry_seconds() as f64,
            "tracker.example.net": expiry_seconds() as f64
        }
    });
    std::fs::write(
        dir.join("blocked_domains.json"),
        serde_json::to_vec(&blocked).unwrap(),
    )
    .unwrap();
    std::fs::write(
        dir.join("appearance.json"),
        br#"{"version":1,"settings":{"preset":"fluent-solid"}}"#,
    )
    .unwrap();

    let config = BackendConfig::new(&program)
        .data_dir(&dir)
        .timeout(Duration::from_secs(15));
    let (client, events) = BackendClient::spawn(config)
        .unwrap_or_else(|error| panic!("spawn real backend at {}: {error}", program.display()));
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let handshake = client.handshake();
        assert_eq!(handshake.protocol_version, PROTOCOL_VERSION);
        assert!(handshake.supports("settings.snapshot"));
        assert!(handshake.supports("engine.snapshot"));
        assert!(handshake.supports("adapter.list"));
        assert!(handshake.supports("blockedDomains.list"));
        assert!(handshake.supports("blockedDomains.remove"));
        assert!(handshake.supports("blockedDomains.clear"));
        assert!(handshake.supports("routing.snapshot"));
        assert!(handshake.supports("appearance.load"));
        assert!(handshake.supports("system.ping"));
        assert!(handshake.supports("system.shutdown"));
        for method in PHASE1_METHODS {
            assert!(
                handshake.supports(method),
                "real backend handshake missing Phase 1 method {method}"
            );
        }
        for topic in EVENT_TOPICS {
            assert!(
                handshake.supports_event(topic),
                "real backend handshake missing Phase 1 event topic {topic}"
            );
        }
        assert!(!handshake.go_version.is_empty(), "go_version missing");
        assert!(handshake.pid > 0);
        assert!(
            handshake
                .config_path
                .starts_with(&dir.to_string_lossy().to_string()),
            "config path {} not under {}",
            handshake.config_path,
            dir.display()
        );

        let snapshot = client.settings_snapshot().expect("settings.snapshot");
        assert_eq!(snapshot.settings.language, "en");
        assert_eq!(snapshot.settings.mode, "proxy");
        assert_eq!(snapshot.settings.socks_port, 12345);
        assert_eq!(snapshot.settings.dns_mode, "fakeip");
        assert!(snapshot
            .config_path
            .starts_with(&dir.to_string_lossy().to_string()));
        assert!(
            snapshot.startup_error.is_none(),
            "unexpected startup error: {:?} ({:?})",
            snapshot.startup_error,
            snapshot.startup_error_path
        );

        let domains = client.blocked_domains_list().expect("blockedDomains.list");
        assert_eq!(domains.entries.len(), 2, "entries: {:?}", domains.entries);
        assert!(domains
            .entries
            .iter()
            .any(|e| e.domain == "ads.example.com"));

        let adapters = client.adapter_list().expect("adapter.list");
        let _ = adapters.len();

        let routing = client.routing_snapshot().expect("routing.snapshot");
        assert!(!routing.revision.is_empty());
        assert!(!routing.outbounds.is_empty());

        let appearance = client.appearance_load().expect("appearance.load");
        assert_eq!(appearance.version, 1);
        assert_eq!(appearance.settings["preset"], "fluent-solid");

        // Engine snapshot depends on the LinkPilotCore service. Both a real
        // snapshot and the structured engine_unavailable error are valid here.
        match client.engine_snapshot_timeout(Duration::from_secs(15)) {
            Ok(engine) => {
                assert_eq!(engine.mode, "proxy");
            }
            Err(error) => {
                assert!(
                    error.is_engine_unavailable(),
                    "unexpected engine.snapshot error: {error:?}"
                );
                assert_eq!(error.code(), Some(-32010));
            }
        }

        // Real mutation + event push.
        client
            .blocked_domains_remove("Ethernet", "ADS.example.com.")
            .expect("blockedDomains.remove");
        let event = next_event(&events, "no blockedDomains.changed event");
        assert_eq!(event.topic, "blockedDomains.changed");
        assert_eq!(event.seq, 1);
        let after: Vec<String> = event.data["entries"]
            .as_array()
            .expect("entries array")
            .iter()
            .filter_map(|entry| entry["domain"].as_str().map(str::to_string))
            .collect();
        assert_eq!(after, vec!["tracker.example.net".to_string()]);

        let invalid = client
            .blocked_domains_remove("Ethernet", "")
            .expect_err("missing domain must fail");
        assert_eq!(invalid.code(), Some(-32602));

        client
            .blocked_domains_clear()
            .expect("blockedDomains.clear");
        let cleared = next_event(&events, "no clear event");
        assert_eq!(cleared.topic, "blockedDomains.changed");
        assert_eq!(cleared.seq, 2);
        assert_eq!(cleared.data["entries"].as_array().map(Vec::len), Some(0));

        // Phase 1 read-only surface against the real Go service graph.
        let about = client.system_about().expect("system.about");
        assert_eq!(about.name, "LinkPilot");
        assert_eq!(about.protocol_version, PROTOCOL_VERSION);
        assert_eq!(about.license, "GPL-3.0");
        let appearance_payload = client.appearance_snapshot().expect("appearance.snapshot");
        assert!(
            !appearance_payload.trim().is_empty(),
            "appearance snapshot payload empty"
        );
        client.rulesets_list().expect("ruleSets.list");
        client.rulesets_entries("missing-set", "", 0, 10).ok();
        client.diagnostics_latest().expect("diagnostics.latest");
        client.diagnostics_logs().expect("diagnostics.logs");
        client.tun_latest().expect("tun.latest");
        client.mcp_status().expect("mcp.status");
        client.mcp_pending().expect("mcp.pending");
        client.updater_progress().expect("updater.progress");

        // Phase 1 real write + settings.changed event.
        let updated = client
            .settings_update(&snapshot.settings, &["language"])
            .expect("settings.update");
        assert_eq!(updated.settings.language, "en");
        assert!(!updated.hot_applied);
        assert!(!updated.restart_required);
        assert_eq!(updated.restart_reason, None);
        assert!(updated.applied_fields.is_empty());
        let changed = next_event(&events, "no settings.changed event");
        assert_eq!(changed.topic, "settings.changed");
        assert_eq!(changed.data["settings"]["language"], "en");

        // Phase 1 blockedDomains.add + event after clearing.
        client
            .blocked_domains_add("Ethernet", "added.example.com")
            .expect("blockedDomains.add");
        let added = next_event(&events, "no blockedDomains.changed event after add");
        assert_eq!(added.topic, "blockedDomains.changed");
        assert_eq!(added.data["entries"][0]["domain"], "added.example.com");

        // Validation errors are structured and never leak local paths.
        let bad = client
            .routing_import("")
            .expect_err("empty import path must be rejected");
        assert_eq!(bad.kind_label(), "validation_error");
        let rpc_bad = client
            .request(
                "routing.export",
                json!({"rules": [], "order": [], "path": ""}),
                None,
            )
            .expect_err("missing export path must fail");
        assert_eq!(rpc_bad.code(), Some(-32602));
        assert_eq!(rpc_bad.kind(), Some("invalid_params"));

        let ping = client.ping().expect("system.ping");
        assert!(ping.pong);
    }));

    client.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
    if let Err(payload) = result {
        std::panic::resume_unwind(payload);
    }
}

// ---- Phase 1 protocol: typed helpers, validation, events ----------------

#[test]
fn mock_handshake_advertises_phase1_surface() {
    let (client, _events) = BackendClient::spawn(mock_config()).expect("spawn mock");
    let handshake = client.handshake();
    for method in PHASE1_METHODS {
        assert!(
            handshake.supports(method),
            "mock handshake missing Phase 1 method {method}"
        );
    }
    for topic in EVENT_TOPICS {
        assert!(
            handshake.supports_event(topic),
            "mock handshake missing Phase 1 event topic {topic}"
        );
    }
    client.shutdown();
}

#[test]
fn settings_snapshot_hot_reload_metadata_defaults_and_round_trips() {
    let legacy: linkpilot_ipc::SettingsSnapshot =
        serde_json::from_value(json!({"config_path": "/mock/settings.json", "settings": {}}))
            .expect("deserialize legacy settings snapshot");
    assert!(!legacy.hot_applied);
    assert!(!legacy.restart_required);
    assert_eq!(legacy.restart_reason, None);
    assert!(legacy.applied_fields.is_empty());

    let applied: linkpilot_ipc::SettingsSnapshot = serde_json::from_value(json!({
        "config_path": "/mock/settings.json",
        "settings": {},
        "hot_applied": true,
        "restart_required": false,
        "applied_fields": ["dns_policy", "dns_domain_rules"]
    }))
    .expect("deserialize hot-applied settings snapshot");
    assert!(applied.hot_applied);
    assert!(!applied.restart_required);
    assert_eq!(applied.restart_reason, None);
    assert_eq!(
        applied.applied_fields,
        vec!["dns_policy".to_string(), "dns_domain_rules".to_string()]
    );

    let restart: linkpilot_ipc::SettingsSnapshot = serde_json::from_value(json!({
        "config_path": "/mock/settings.json",
        "settings": {},
        "hot_applied": false,
        "restart_required": true,
        "restart_reason": "dns_mode_changed",
        "applied_fields": []
    }))
    .expect("deserialize restart-required settings snapshot");
    assert!(!restart.hot_applied);
    assert!(restart.restart_required);
    assert_eq!(restart.restart_reason.as_deref(), Some("dns_mode_changed"));

    let null_fields: linkpilot_ipc::SettingsSnapshot = serde_json::from_value(json!({
        "settings": {},
        "applied_fields": null
    }))
    .expect("null applied_fields defaults to empty");
    assert!(null_fields.applied_fields.is_empty());
}

#[test]
fn app_settings_defaults_dns_mode_and_domain_rules_for_old_snapshots() {
    let legacy: linkpilot_ipc::AppSettings =
        serde_json::from_value(json!({"language": "en"})).expect("deserialize old settings");
    assert_eq!(legacy.dns_mode, "fakeip");
    assert!(legacy.dns_domain_rules.is_empty());
    assert_eq!(linkpilot_ipc::AppSettings::default().dns_mode, "fakeip");
    assert!(linkpilot_ipc::AppSettings::default().hide_virtual_adapters);
    assert!(legacy.hide_virtual_adapters);
    assert!(linkpilot_ipc::AppSettings::default()
        .dns_domain_rules
        .is_empty());

    let null_rules: linkpilot_ipc::AppSettings =
        serde_json::from_value(json!({"dns_domain_rules": null})).expect("deserialize null rules");
    assert!(null_rules.dns_domain_rules.is_empty());
    assert!(legacy.dns_hosts.is_empty());
    assert!(linkpilot_ipc::AppSettings::default().dns_hosts.is_empty());
    let null_hosts: linkpilot_ipc::AppSettings =
        serde_json::from_value(json!({"dns_hosts": null})).expect("deserialize null hosts");
    assert!(null_hosts.dns_hosts.is_empty());
    assert!(legacy.dns_rewrites.is_empty());
    assert!(linkpilot_ipc::AppSettings::default()
        .dns_rewrites
        .is_empty());
    let null_rewrites: linkpilot_ipc::AppSettings =
        serde_json::from_value(json!({"dns_rewrites": null})).expect("deserialize null rewrites");
    assert!(null_rewrites.dns_rewrites.is_empty());

    let (client, _events) = BackendClient::spawn(mock_config()).expect("spawn mock");
    let snapshot = client.settings_snapshot().expect("settings.snapshot");
    assert_eq!(snapshot.settings.dns_mode, "fakeip");
    assert!(snapshot.settings.dns_domain_rules.is_empty());
    assert!(snapshot.settings.dns_hosts.is_empty());
    assert!(snapshot.settings.dns_rewrites.is_empty());
    client.shutdown();
}

#[test]
fn dns_domain_rules_round_trip_against_mock() {
    let mut settings = linkpilot_ipc::AppSettings::default();
    let rules = vec![
        linkpilot_ipc::DnsDomainRule {
            domain: "example.com".into(),
            server: "1.1.1.1".into(),
            address_family: "auto".into(),
        },
        linkpilot_ipc::DnsDomainRule {
            domain: "*.example.net".into(),
            server: String::new(),
            address_family: "ipv6".into(),
        },
    ];
    settings.dns_domain_rules = rules.clone();
    let encoded = serde_json::to_value(&settings).expect("serialize settings");
    assert_eq!(
        encoded["dns_domain_rules"].as_array().map(Vec::len),
        Some(2)
    );
    assert_eq!(encoded["dns_domain_rules"][1]["address_family"], "ipv6");

    let legacy: linkpilot_ipc::DnsDomainRule =
        serde_json::from_value(json!({"domain": "example.com", "server": "1.1.1.1"}))
            .expect("legacy domain rule");
    assert_eq!(legacy.address_family, "auto");
    assert_eq!(
        linkpilot_ipc::DnsDomainRule::default().address_family,
        "auto"
    );

    let (client, _events) = BackendClient::spawn(mock_config()).expect("spawn mock");
    let updated = client
        .settings_update(&settings, &["dns_domain_rules"])
        .expect("settings.update");
    assert_eq!(updated.settings.dns_domain_rules, rules);
    client.shutdown();
}

#[test]
fn adapter_view_ip_lists_are_optional_and_backward_compatible() {
    let legacy: linkpilot_ipc::AdapterView =
        serde_json::from_value(json!({"address": "10.0.0.143"})).expect("legacy adapter");
    assert!(legacy.ipv4_addresses.is_empty());
    assert!(legacy.ipv6_addresses.is_empty());

    let with_lists: linkpilot_ipc::AdapterView = serde_json::from_value(json!({
        "address": "10.0.0.143",
        "ipv4_addresses": ["10.0.0.143"],
        "ipv6_addresses": ["2001:db8::143", "fe80::143"]
    }))
    .expect("adapter with IP lists");
    assert_eq!(with_lists.ipv4_addresses, vec!["10.0.0.143".to_string()]);
    assert_eq!(
        with_lists.ipv6_addresses,
        vec!["2001:db8::143".to_string(), "fe80::143".to_string()]
    );

    let null_lists: linkpilot_ipc::AdapterView = serde_json::from_value(json!({
        "ipv4_addresses": null,
        "ipv6_addresses": null
    }))
    .expect("null adapter IP lists default");
    assert!(null_lists.ipv4_addresses.is_empty());
    assert!(null_lists.ipv6_addresses.is_empty());
}

#[test]
fn engine_snapshot_adapter_rates_round_trip_against_mock() {
    let (client, _events) = BackendClient::spawn(mock_config()).expect("spawn mock");
    client.handshake();

    let adapters = client.adapter_list().expect("adapter.list");
    assert_eq!(adapters.len(), 2);
    let snapshot = client.engine_snapshot().expect("engine.snapshot");
    assert_eq!(snapshot.phase, "running");
    assert_eq!(snapshot.adapters.len(), adapters.len());
    for adapter in &adapters {
        assert!(snapshot
            .adapters
            .iter()
            .any(|runtime| runtime.id == adapter.name && runtime.rate_available));
    }
    let ethernet = snapshot
        .adapters
        .iter()
        .find(|runtime| runtime.id == "Ethernet")
        .expect("Ethernet runtime");
    assert!(ethernet.download_bps > 0.0 && ethernet.upload_bps > 0.0);
    let wifi = snapshot
        .adapters
        .iter()
        .find(|runtime| runtime.id == "Wi-Fi")
        .expect("Wi-Fi runtime");
    assert!(wifi.rate_available);
    assert_eq!(wifi.download_bps, 0.0);
    assert_eq!(wifi.upload_bps, 0.0);

    assert_eq!(
        client.adapter_refresh().expect("adapter.refresh").len(),
        adapters.len()
    );
    assert_eq!(
        client
            .adapter_save_selection("tun", false, None, &adapters)
            .expect("adapter.saveSelection")
            .len(),
        adapters.len()
    );
    client.shutdown();
}

#[test]
fn engine_save_scheduling_persists_and_emits_settings_changed() {
    let (client, events) = BackendClient::spawn(mock_config()).expect("spawn mock");
    client.handshake();
    let mut adapters = client.adapter_list().expect("adapter.list");
    adapters[0].weight = 7;
    adapters[1].selected = false;
    adapters[1].weight = 4;
    let saved = client
        .engine_save_scheduling("proxy", Some("weighted"), &adapters)
        .expect("engine.saveScheduling");
    assert_eq!(saved.len(), 2);
    let ethernet = saved
        .iter()
        .find(|adapter| adapter.id == "Ethernet")
        .expect("Ethernet adapter");
    assert_eq!(ethernet.weight, 7);
    assert!(ethernet.selected);
    let wifi = saved
        .iter()
        .find(|adapter| adapter.id == "Wi-Fi")
        .expect("Wi-Fi adapter");
    assert_eq!(wifi.weight, 4);
    assert!(!wifi.selected);

    let settings = client.settings_snapshot().expect("settings.snapshot");
    assert_eq!(settings.settings.mode, "proxy");
    assert_eq!(settings.settings.strategy.as_deref(), Some("weighted"));
    assert!(settings.settings.weighted);
    assert_eq!(
        settings.settings.selected_adapter_ids,
        vec!["Ethernet".to_string()]
    );
    assert_eq!(settings.settings.adapter_weights.get("Ethernet"), Some(&7));
    assert_eq!(settings.settings.adapter_weights.get("Wi-Fi"), Some(&4));

    let snapshot = client.engine_snapshot().expect("engine.snapshot");
    assert_eq!(snapshot.mode, "proxy");
    assert_eq!(snapshot.strategy.as_deref(), Some("weighted"));
    assert!(snapshot.weighted);

    let refreshed = client.adapter_list().expect("adapter.list");
    assert_eq!(
        refreshed
            .iter()
            .find(|adapter| adapter.id == "Ethernet")
            .expect("Ethernet refreshed")
            .weight,
        7
    );
    assert!(
        !refreshed
            .iter()
            .find(|adapter| adapter.id == "Wi-Fi")
            .expect("Wi-Fi refreshed")
            .selected
    );

    let changed = next_event(
        &events,
        "no settings.changed event after engine.saveScheduling",
    );
    assert_eq!(changed.topic, "settings.changed");
    assert_eq!(changed.data["settings"]["mode"], "proxy");
    assert_eq!(changed.data["settings"]["strategy"], "weighted");
    assert_eq!(changed.data["settings"]["weighted"], true);
    client.shutdown();
}

#[test]
fn engine_save_scheduling_validates_params_against_mock() {
    let (client, _events) = BackendClient::spawn(mock_config()).expect("spawn mock");
    client.handshake();
    let adapters = client.adapter_list().expect("adapter.list");

    for (mode, strategy) in [
        ("", Some("round-robin")),
        ("rule", Some("round-robin")),
        ("tun", Some("bogus")),
    ] {
        let error = client
            .engine_save_scheduling(mode, strategy, &adapters)
            .expect_err("invalid scheduling params must fail");
        assert_eq!(
            error.code(),
            Some(-32602),
            "mode={mode} strategy={strategy:?}"
        );
    }
    let mut low_weight = adapters.clone();
    low_weight[0].weight = 0;
    assert_eq!(
        client
            .engine_save_scheduling("tun", Some("weighted"), &low_weight)
            .expect_err("weight 0 must fail")
            .code(),
        Some(-32602)
    );
    let mut high_weight = adapters.clone();
    high_weight[0].weight = 101;
    assert_eq!(
        client
            .engine_save_scheduling("tun", Some("weighted"), &high_weight)
            .expect_err("weight 101 must fail")
            .code(),
        Some(-32602)
    );
    let mut none_selected = adapters.clone();
    for adapter in &mut none_selected {
        adapter.selected = false;
    }
    assert_eq!(
        client
            .engine_save_scheduling("tun", Some("weighted"), &none_selected)
            .expect_err("no selected adapter must fail")
            .code(),
        Some(-32602)
    );
    // Failed validation never mutates persisted scheduling state.
    assert_eq!(
        client.engine_snapshot().expect("engine.snapshot").mode,
        "rule"
    );
    assert_eq!(
        client
            .settings_snapshot()
            .expect("settings.snapshot")
            .settings
            .mode,
        "rule"
    );

    // Empty strategy defaults to round-robin with weighted=false.
    let saved = client
        .engine_save_scheduling("tun", None, &adapters)
        .expect("empty strategy save");
    assert_eq!(saved.len(), 2);
    let settings = client.settings_snapshot().expect("settings.snapshot");
    assert_eq!(settings.settings.strategy.as_deref(), Some("round-robin"));
    assert!(!settings.settings.weighted);
    client.shutdown();
}

#[test]
fn engine_save_scheduling_failure_injection_keeps_state_and_retries() {
    let (client, _events) =
        BackendClient::spawn(mock_config().env("LINKPILOT_MOCK_SAVE_SCHEDULING_FAIL_ONCE", "1"))
            .expect("spawn mock");
    client.handshake();
    let adapters = client.adapter_list().expect("adapter.list");
    let first = client
        .engine_save_scheduling("tun", Some("latency-first"), &adapters)
        .expect_err("first save must fail");
    assert_eq!(first.code(), Some(-32011));
    let unchanged = client.engine_snapshot().expect("engine.snapshot");
    assert_eq!(unchanged.mode, "rule");
    assert_eq!(unchanged.strategy.as_deref(), Some("round-robin"));

    let retried = client
        .engine_save_scheduling("tun", Some("latency-first"), &adapters)
        .expect("retry succeeds");
    assert_eq!(retried.len(), 2);
    let snapshot = client.engine_snapshot().expect("engine.snapshot");
    assert_eq!(snapshot.mode, "tun");
    assert_eq!(snapshot.strategy.as_deref(), Some("latency-first"));
    assert!(!snapshot.weighted);
    client.shutdown();

    let (client, _events) =
        BackendClient::spawn(mock_config().env("LINKPILOT_MOCK_SAVE_SCHEDULING_FAIL", "1"))
            .expect("spawn mock");
    client.handshake();
    let adapters = client.adapter_list().expect("adapter.list");
    assert!(client
        .engine_save_scheduling("proxy", Some("weighted"), &adapters)
        .is_err());
    assert!(client
        .engine_save_scheduling("proxy", Some("weighted"), &adapters)
        .is_err());
    assert_eq!(
        client.engine_snapshot().expect("engine.snapshot").mode,
        "rule"
    );
    client.shutdown();
}

#[test]
fn adapter_runtime_defaults_optional_fields_and_legacy_payloads() {
    let legacy: EngineSnapshot = serde_json::from_value(json!({
        "adapters": [{"id": "Ethernet", "download_bps": 10.5, "upload_bps": 2.0}]
    }))
    .expect("legacy adapter runtime");
    assert!(!legacy.adapters[0].rate_available);
    assert_eq!(legacy.adapters[0].connections, 0);
    assert_eq!(legacy.adapters[0].health_state, "");

    let null_adapters: EngineSnapshot =
        serde_json::from_value(json!({"adapters": null})).expect("null adapters");
    assert!(null_adapters.adapters.is_empty());

    let modern: AdapterRuntime = serde_json::from_value(json!({
        "id": "Wi-Fi",
        "download_bps": 1024.0,
        "upload_bps": 0.0,
        "rate_available": true,
        "connections": 2,
        "bytes_down": 2048,
        "bytes_up": 0,
        "health_state": "healthy",
        "ipv4_health": {"state": "healthy", "successes": 3, "failures": 1, "consecutive_failures": 0}
    }))
    .expect("modern adapter runtime");
    assert!(modern.rate_available);
    assert_eq!(modern.bytes_down, 2048);
    assert_eq!(modern.ipv4_health.successes, 3);
    assert_eq!(modern.ipv6_health.state, "");
}

#[test]
fn dns_records_and_clear_round_trip_against_mock() {
    let (client, _events) = BackendClient::spawn(mock_config()).expect("spawn mock");
    client.handshake();
    let snapshot = client.dns_records().expect("dns.records");
    assert_eq!(snapshot.phase, "running");
    assert_eq!(snapshot.mode, "rule");
    assert_eq!(snapshot.records.len(), 1);
    let record = &snapshot.records[0];
    assert_eq!(record.domain, "example.com");
    assert_eq!(record.record_type, "A");
    assert_eq!(record.addresses, vec!["203.0.113.7".to_string()]);
    assert_eq!(record.transport, "doh");
    assert_eq!(record.provider, "AliDNS DoH");
    assert_eq!(record.server, "dns.alidns.com@223.5.5.5:443");
    assert_eq!(record.matched_rule, "example.com");
    assert_eq!(record.address_family, "prefer_ipv4");
    assert!(!record.blocked);
    assert!(!record.cached);
    assert!(record.success);
    assert!(record.duration_ms > 0.0);
    let legacy: linkpilot_ipc::DNSRecord = serde_json::from_value(json!({
        "domain": "legacy.example",
        "record_type": "A",
        "success": true
    }))
    .expect("legacy DNS record");
    assert_eq!(legacy.address_family, "auto");
    assert!(legacy.matched_rule.is_empty());
    assert!(!legacy.blocked);
    assert_eq!(linkpilot_ipc::DNSRecord::default().address_family, "auto");
    let cleared = client.dns_clear_records().expect("dns.clearRecords");
    assert_eq!(cleared.cleared_records, 1);
    client.shutdown();
}

#[test]
fn dns_status_round_trips_against_mock() {
    let (client, _events) = BackendClient::spawn(mock_config()).expect("spawn mock");
    client.handshake();
    let snapshot = client.dns_status().expect("dns.status");
    assert_eq!(snapshot.phase, "running");
    assert_eq!(snapshot.mode, "rule");
    assert!(!snapshot.sampled_at.is_empty());
    let status = snapshot.status.expect("running status present");
    assert_eq!(status.policy, "auto");
    assert!(!status.strict);
    assert_eq!(
        status.legacy_servers,
        vec!["223.5.5.5".to_string(), "119.29.29.29".to_string()]
    );
    assert_eq!(status.doh_endpoints.len(), 3);
    let first = &status.doh_endpoints[0];
    assert_eq!(first.ip, "223.5.5.5");
    assert_eq!(first.host, "dns.alidns.com");
    assert_eq!(first.path, "/dns-query");
    assert_eq!(first.port, 443);
    assert_eq!(status.dot_endpoints.len(), 1);
    assert_eq!(status.dot_endpoints[0].port, 853);
    assert_eq!(status.cache_entries, 1);
    assert_eq!(status.inflight, 0);
    assert_eq!(status.queries, 5);
    assert_eq!(status.cache_hits, 1);
    assert_eq!(status.doh_successes, 2);
    assert_eq!(status.doh_failures, 1);
    assert_eq!(status.dot_successes, 1);
    assert_eq!(status.dot_failures, 0);
    assert_eq!(status.legacy_successes, 1);
    assert_eq!(status.legacy_failures, 0);
    assert_eq!(status.automatic_fallbacks, 1);
    client.shutdown();
}

#[test]
fn dns_status_scenarios_and_legacy_defaults() {
    let (stopped_client, _events) =
        BackendClient::spawn(mock_config().env("LINKPILOT_MOCK_DNS_STATUS", "stopped"))
            .expect("spawn stopped mock");
    stopped_client.handshake();
    let stopped = stopped_client.dns_status().expect("stopped dns.status");
    assert_eq!(stopped.phase, "stopped");
    assert_eq!(stopped.mode, "rule");
    assert!(stopped.status.is_none());
    stopped_client.shutdown();

    let (empty_client, _events) =
        BackendClient::spawn(mock_config().env("LINKPILOT_MOCK_DNS_STATUS", "empty"))
            .expect("spawn empty mock");
    empty_client.handshake();
    let empty = empty_client.dns_status().expect("empty dns.status");
    assert_eq!(empty.phase, "running");
    let empty_status = empty.status.expect("empty status present");
    assert_eq!(empty_status.policy, "auto");
    assert!(!empty_status.strict);
    assert!(empty_status.legacy_servers.is_empty());
    assert!(empty_status.doh_endpoints.is_empty());
    assert!(empty_status.dot_endpoints.is_empty());
    assert_eq!(empty_status.queries, 0);
    assert_eq!(empty_status.cache_entries, 0);
    empty_client.shutdown();

    let (error_client, _events) =
        BackendClient::spawn(mock_config().env("LINKPILOT_MOCK_DNS_STATUS", "error"))
            .expect("spawn error mock");
    error_client.handshake();
    let error = error_client
        .dns_status()
        .expect_err("error scenario must fail");
    assert!(matches!(error, IpcError::Rpc(_)));
    assert_eq!(error.code(), Some(-32011));
    assert_eq!(error.kind(), Some("service_error"));
    error_client.shutdown();

    // Older/partial payloads: missing or null lists normalize to empty, and a
    // missing or null status stays `None`.
    let legacy: linkpilot_ipc::DNSStatusSnapshot = serde_json::from_value(json!({
        "phase": "running",
        "mode": "rule",
        "sampled_at": "2026-01-01T00:00:00Z",
        "status": {"policy": "auto"}
    }))
    .expect("legacy dns.status");
    let legacy_status = legacy.status.expect("legacy status");
    assert!(legacy_status.legacy_servers.is_empty());
    assert!(legacy_status.doh_endpoints.is_empty());
    assert!(legacy_status.dot_endpoints.is_empty());
    assert_eq!(legacy_status.queries, 0);
    let null_status: linkpilot_ipc::DNSStatusSnapshot = serde_json::from_value(json!({
        "phase": "stopped",
        "mode": "rule",
        "sampled_at": "2026-01-01T00:00:00Z",
        "status": null
    }))
    .expect("null dns.status");
    assert!(null_status.status.is_none());
}

#[test]
fn dns_records_page_filters_paginates_and_validates_queries() {
    let (client, _events) = BackendClient::spawn(mock_config()).expect("spawn mock");
    client.handshake();

    let legacy = client.dns_records().expect("legacy dns.records");
    assert_eq!(legacy.records.len(), 1);
    assert_eq!(legacy.total, 0);
    assert_eq!(legacy.filtered_total, 0);

    let page = client
        .dns_records_page(&linkpilot_ipc::DNSRecordsQuery {
            limit: 2,
            offset: 1,
            query: "  Example  ".into(),
            record_type: " A ".into(),
            outcome: "all".into(),
        })
        .expect("paged dns.records");
    assert_eq!(page.total, 5);
    assert_eq!(page.filtered_total, 2);
    assert_eq!(page.offset, 1);
    assert_eq!(page.limit, 2);
    assert_eq!(page.records.len(), 1);
    assert_eq!(page.records[0].domain, "example.com");
    assert_eq!(page.records[0].id, 3);

    let cached = client
        .dns_records_page(&linkpilot_ipc::DNSRecordsQuery {
            limit: 1,
            query: "example".into(),
            record_type: "a".into(),
            outcome: "cached".into(),
            ..Default::default()
        })
        .expect("cached filtered page");
    assert_eq!(cached.filtered_total, 1);
    assert_eq!(cached.records.len(), 1);
    assert_eq!(cached.records[0].domain, "api.example.com");
    assert!(cached.records[0].success && cached.records[0].cached);

    let other = client
        .dns_records_page(&linkpilot_ipc::DNSRecordsQuery {
            limit: 20,
            record_type: "other".into(),
            ..Default::default()
        })
        .expect("other type page");
    assert_eq!(other.filtered_total, 1);
    assert_eq!(other.records[0].domain, "mail.test");

    let failed = client
        .dns_records_page(&linkpilot_ipc::DNSRecordsQuery {
            limit: 20,
            outcome: "failed".into(),
            ..Default::default()
        })
        .expect("failed outcome page");
    assert_eq!(failed.filtered_total, 1);
    assert_eq!(failed.records[0].domain, "fail.example.com");

    let all = client
        .dns_records_page(&linkpilot_ipc::DNSRecordsQuery {
            limit: 2,
            ..Default::default()
        })
        .expect("first page");
    assert_eq!(all.total, 5);
    assert_eq!(all.filtered_total, 5);
    assert_eq!(all.records.len(), 2);
    assert_eq!(all.records[0].id, 5);

    let bad_queries = [
        linkpilot_ipc::DNSRecordsQuery {
            limit: 301,
            ..Default::default()
        },
        linkpilot_ipc::DNSRecordsQuery {
            limit: 20,
            record_type: "mx".into(),
            ..Default::default()
        },
        linkpilot_ipc::DNSRecordsQuery {
            limit: 20,
            outcome: "blocked".into(),
            ..Default::default()
        },
        linkpilot_ipc::DNSRecordsQuery {
            limit: 20,
            query: "bad\0term".into(),
            ..Default::default()
        },
        linkpilot_ipc::DNSRecordsQuery {
            limit: 20,
            query: "a".repeat(linkpilot_ipc::MAX_DNS_RECORDS_QUERY_LEN + 1),
            ..Default::default()
        },
    ];
    for query in bad_queries {
        assert!(
            matches!(
                client.dns_records_page(&query),
                Err(IpcError::Validation(_))
            ),
            "expected validation error for {query:?}"
        );
    }
    let paged_snapshot: linkpilot_ipc::DNSRecordsSnapshot = serde_json::from_value(json!({
        "phase": "running",
        "mode": "rule",
        "records": [{
            "domain": "legacy.example",
            "record_type": "A",
            "success": true
        }]
    }))
    .expect("legacy snapshot without pagination metadata");
    assert_eq!(paged_snapshot.total, 0);
    assert_eq!(paged_snapshot.filtered_total, 0);
    assert_eq!(paged_snapshot.offset, 0);
    assert_eq!(paged_snapshot.limit, 0);
    client.shutdown();
}

#[test]
fn dns_test_resolve_round_trips_and_validates_domain() {
    let (client, _events) = BackendClient::spawn(mock_config()).expect("spawn mock");
    client.handshake();
    let result = client
        .dns_test_resolve("  example.com  ")
        .expect("dns.testResolve");
    assert!(result.engine_running && result.success);
    assert_eq!(result.domain, "example.com");
    assert_eq!(result.address, "203.0.113.7");
    assert_eq!(result.addresses, vec!["203.0.113.7".to_string()]);
    assert_eq!(result.policy, "auto");
    assert_eq!(result.adapter, "Ethernet");
    assert_eq!(result.transport, "doh");
    assert_eq!(result.provider, "AliDNS DoH");
    assert_eq!(result.matched_rule, "example.com");
    assert_eq!(result.address_family, "prefer_ipv4");
    assert!(!result.blocked);
    assert!(result.recorded);
    assert_eq!(result.record_id, 2);
    let legacy: linkpilot_ipc::DNSTestResolveResult = serde_json::from_value(json!({
        "engine_running": true,
        "success": true,
        "domain": "legacy.example"
    }))
    .expect("legacy test resolve result");
    assert_eq!(legacy.address_family, "auto");
    assert!(legacy.matched_rule.is_empty());
    assert!(!legacy.blocked);
    assert_eq!(
        linkpilot_ipc::DNSTestResolveResult::default().address_family,
        "auto"
    );
    for bad in ["", "   ", "bad domain", "example.com\nnext"] {
        assert!(
            matches!(client.dns_test_resolve(bad), Err(IpcError::Validation(_))),
            "expected validation error for {bad:?}"
        );
    }
    client.shutdown();
}

#[test]
fn hide_virtual_adapters_round_trip_against_mock() {
    let mut settings = linkpilot_ipc::AppSettings {
        hide_virtual_adapters: false,
        ..Default::default()
    };
    let (client, _events) = BackendClient::spawn(mock_config()).expect("spawn mock");
    let updated = client
        .settings_update(&settings, &["hide_virtual_adapters"])
        .expect("settings.update");
    assert!(!updated.settings.hide_virtual_adapters);
    settings.hide_virtual_adapters = true;
    let updated = client
        .settings_update(&settings, &["hide_virtual_adapters"])
        .expect("settings.update");
    assert!(updated.settings.hide_virtual_adapters);
    client.shutdown();
}

#[test]
fn dns_hosts_round_trip_against_mock() {
    let mut settings = linkpilot_ipc::AppSettings::default();
    let hosts = vec![
        linkpilot_ipc::DnsHost {
            domain: "example.com".into(),
            ip: "203.0.113.7".into(),
        },
        linkpilot_ipc::DnsHost {
            domain: "example.com".into(),
            ip: "2001:db8::7".into(),
        },
    ];
    settings.dns_hosts = hosts.clone();
    let (client, _events) = BackendClient::spawn(mock_config()).expect("spawn mock");
    let updated = client
        .settings_update(&settings, &["dns_hosts"])
        .expect("settings.update");
    assert_eq!(updated.settings.dns_hosts, hosts);
    client.shutdown();
}

#[test]
fn dns_rewrites_round_trip_against_mock_and_default_enabled() {
    let omitted: linkpilot_ipc::DnsRewriteRule = serde_json::from_value(json!({
        "pattern": "*.example.com",
        "targets": ["203.0.113.7", "2001:db8::7"]
    }))
    .expect("omitted enabled defaults true");
    assert!(omitted.enabled);
    assert!(linkpilot_ipc::DnsRewriteRule::default().enabled);
    let explicit_false: linkpilot_ipc::DnsRewriteRule = serde_json::from_value(json!({
        "pattern": "example.com",
        "targets": ["203.0.113.7"],
        "enabled": false
    }))
    .expect("explicit disabled");
    assert!(!explicit_false.enabled);
    let null_targets: linkpilot_ipc::DnsRewriteRule = serde_json::from_value(json!({
        "pattern": "example.com",
        "targets": null
    }))
    .expect("null targets default empty");
    assert!(null_targets.targets.is_empty());
    let encoded = serde_json::to_value(&omitted).expect("serialize rewrite rule");
    assert_eq!(encoded["enabled"], true);
    assert_eq!(encoded["targets"].as_array().map(Vec::len), Some(2));

    let mut settings = linkpilot_ipc::AppSettings::default();
    let rules = vec![
        linkpilot_ipc::DnsRewriteRule {
            pattern: "example.com".into(),
            targets: vec!["203.0.113.7".into(), "2001:db8::7".into()],
            enabled: true,
        },
        linkpilot_ipc::DnsRewriteRule {
            pattern: "*.example.net".into(),
            targets: vec!["203.0.113.8".into()],
            enabled: false,
        },
    ];
    settings.dns_rewrites = rules.clone();
    let (client, _events) = BackendClient::spawn(mock_config()).expect("spawn mock");
    let updated = client
        .settings_update(&settings, &["dns_rewrites"])
        .expect("settings.update");
    assert_eq!(updated.settings.dns_rewrites, rules);
    client.shutdown();
}

#[test]
fn dns_rewrite_metadata_deserializes_with_legacy_defaults() {
    let record: linkpilot_ipc::DNSRecord = serde_json::from_value(json!({
        "domain": "www.example.com",
        "record_type": "A",
        "success": true,
        "transport": "hosts",
        "provider": "Hosts",
        "rewrite_rule": "*.example.com",
        "rewrite_mode": "wildcard",
        "rewrite_targets": ["203.0.113.7", "2001:db8::7"]
    }))
    .expect("record with rewrite metadata");
    assert_eq!(record.rewrite_rule, "*.example.com");
    assert_eq!(record.rewrite_mode, "wildcard");
    assert_eq!(
        record.rewrite_targets,
        vec!["203.0.113.7".to_string(), "2001:db8::7".to_string()]
    );
    let legacy_record: linkpilot_ipc::DNSRecord = serde_json::from_value(json!({
        "domain": "legacy.example",
        "record_type": "A",
        "success": true
    }))
    .expect("legacy record");
    assert!(legacy_record.rewrite_rule.is_empty());
    assert!(legacy_record.rewrite_mode.is_empty());
    assert!(legacy_record.rewrite_targets.is_empty());

    let result: linkpilot_ipc::DNSTestResolveResult = serde_json::from_value(json!({
        "engine_running": true,
        "success": true,
        "domain": "www.example.com",
        "rewrite_rule": "*.example.com",
        "rewrite_mode": "wildcard",
        "rewrite_targets": ["203.0.113.7"]
    }))
    .expect("test resolve with rewrite metadata");
    assert_eq!(result.rewrite_rule, "*.example.com");
    assert_eq!(result.rewrite_mode, "wildcard");
    assert_eq!(result.rewrite_targets, vec!["203.0.113.7".to_string()]);
    let legacy_result: linkpilot_ipc::DNSTestResolveResult =
        serde_json::from_value(json!({"domain": "legacy.example"})).expect("legacy result");
    assert!(legacy_result.rewrite_rule.is_empty());
    assert!(legacy_result.rewrite_targets.is_empty());
}

#[test]
fn dns_cache_entries_and_delete_round_trip_against_mock() {
    let (client, _events) = BackendClient::spawn(mock_config()).expect("spawn mock");
    client.handshake();
    let snapshot = client.dns_cache_entries().expect("dns.cacheEntries");
    assert_eq!(snapshot.phase, "running");
    assert_eq!(snapshot.total, 1);
    assert_eq!(snapshot.entries.len(), 1);
    let entry = &snapshot.entries[0];
    assert_eq!(entry.id, "entry-1");
    assert_eq!(entry.domain, "example.com");
    assert_eq!(entry.record_type, "A");
    assert_eq!(entry.addresses, vec!["203.0.113.7".to_string()]);
    assert_eq!(entry.ttl_seconds, 300);

    assert!(client
        .dns_delete_cache_entry(" entry-1 ")
        .expect("dns.deleteCacheEntry"));
    assert!(!client
        .dns_delete_cache_entry("missing")
        .expect("dns.deleteCacheEntry missing"));
    for bad in ["", "   ", "bad\0id"] {
        assert!(
            matches!(
                client.dns_delete_cache_entry(bad),
                Err(IpcError::Validation(_))
            ),
            "expected validation error for {bad:?}"
        );
    }
    assert!(matches!(
        client.dns_delete_cache_entry(&"a".repeat(129)),
        Err(IpcError::Validation(_))
    ));
    client.shutdown();
}

#[test]
fn dns_export_records_round_trips_and_validates() {
    let (client, _events) = BackendClient::spawn(mock_config()).expect("spawn mock");
    client.handshake();
    let snapshot = client.dns_records().expect("dns.records");
    let path = client
        .dns_export_records("  C:\\exports\\dns.csv  ", " CSV ", &snapshot.records)
        .expect("dns.exportRecords");
    assert_eq!(path, "C:\\exports\\dns.csv");
    assert!(matches!(
        client.dns_export_records("", "json", &snapshot.records),
        Err(IpcError::Validation(_))
    ));
    assert!(matches!(
        client.dns_export_records("C:\\x.json", "xml", &snapshot.records),
        Err(IpcError::Validation(_))
    ));
    let too_many = vec![snapshot.records[0].clone(); 301];
    assert!(matches!(
        client.dns_export_records("C:\\x.json", "json", &too_many),
        Err(IpcError::Validation(_))
    ));
    client.shutdown();
}

#[test]
fn traffic_export_round_trips_and_validates() {
    let (client, _events) = BackendClient::spawn(mock_config()).expect("spawn mock");
    client.handshake();
    let stats = client.engine_traffic_stats().expect("engine.trafficStats");
    let path = client
        .engine_export_traffic_stats(
            "  C:\\exports\\traffic.csv  ",
            " CSV ",
            &stats.recent_closed,
        )
        .expect("engine.exportTrafficStats");
    assert_eq!(path, "C:\\exports\\traffic.csv");
    assert!(matches!(
        client.engine_export_traffic_stats("", "json", &stats.recent_closed),
        Err(IpcError::Validation(_))
    ));
    assert!(matches!(
        client.engine_export_traffic_stats("C:\\x.json", "xml", &stats.recent_closed),
        Err(IpcError::Validation(_))
    ));
    let too_many = vec![stats.recent_closed[0].clone(); 301];
    assert!(matches!(
        client.engine_export_traffic_stats("C:\\x.json", "json", &too_many),
        Err(IpcError::Validation(_))
    ));
    client.shutdown();
}

#[test]
fn traffic_stats_snapshot_tolerates_missing_optional_fields() {
    let legacy: linkpilot_ipc::TrafficStatsSnapshot = serde_json::from_value(json!({
        "phase": "stopped",
        "mode": "proxy",
        "session": null,
        "today": null,
        "rate_history": null,
        "recent_closed": null
    }))
    .expect("deserialize partial traffic stats");
    assert_eq!(legacy.phase, "stopped");
    assert_eq!(legacy.session.total_bytes, 0);
    assert!(legacy.rate_history.is_empty());
    assert!(legacy.top_domains.is_empty());
    assert!(legacy.top_rules.is_empty());
    assert!(legacy.rule_stats.is_empty());
    assert!(legacy.recent_closed.is_empty());
    assert!(legacy.engine_started_at.is_empty());

    let populated: linkpilot_ipc::TrafficStatsSnapshot = serde_json::from_value(json!({
        "phase": "running",
        "mode": "tun",
        "rule_stats": [{
            "key": "rule_set:ads",
            "kind": "rule_set",
            "outbound": "reject",
            "rule_set_id": "ads",
            "rule_set_name": "Ads",
            "status": "unavailable",
            "status_reason": "not_downloaded",
            "session": null,
            "today": {"hits": 2, "upload_bytes": 10, "download_bytes": 20, "total_bytes": 30}
        }],
        "recent_closed": [{
            "id": 9,
            "protocol": "tcp",
            "outbound": "reject",
            "matched_by": "rule_set",
            "rule_attribution": {
                "matched_by": "rule_set",
                "rule_key": "rule_set:ads",
                "rule_set_id": "ads",
                "rule_set_name": "Ads",
                "rule_set_entry_kind": "domain_suffix",
                "rule_set_entry_value": "ads.example",
                "outbound": "reject"
            }
        }]
    }))
    .expect("deserialize structured rule stats");
    assert_eq!(populated.rule_stats.len(), 1);
    assert_eq!(populated.rule_stats[0].status_reason, "not_downloaded");
    assert_eq!(populated.rule_stats[0].session, Default::default());
    assert_eq!(populated.rule_stats[0].today.hits, 2);
    let attribution = populated.recent_closed[0]
        .rule_attribution
        .as_ref()
        .expect("structured attribution");
    assert_eq!(attribution.rule_set_name, "Ads");
    assert_eq!(attribution.rule_set_entry_value, "ads.example");
}

#[test]
fn routing_test_match_round_trips_and_validates_input() {
    let (client, _events) = BackendClient::spawn(mock_config()).expect("spawn mock");
    client.handshake();

    let matched = client
        .routing_test_match("  www.example.com  ", "", "", Some(443))
        .expect("routing.testMatch matched");
    assert!(matched.matched);
    assert_eq!(matched.matched_by, "rule");
    assert_eq!(matched.outbound, "direct");
    assert_eq!(matched.default_outbound, "aggregation");
    assert_eq!(matched.rule_index, 1);
    assert_eq!(
        matched.rule.as_ref().map(|rule| rule.value.as_str()),
        Some("example.com")
    );
    assert_eq!(matched.reason_code, "manual_rule");
    assert!(matched.port_ignored);
    assert!(matched.unavailable_rule_sets.is_empty());

    let fallback = client
        .routing_test_match("", "203.0.113.9", "", None)
        .expect("routing.testMatch fallback");
    assert!(!fallback.matched);
    assert_eq!(fallback.matched_by, "default");
    assert_eq!(fallback.outbound, "aggregation");
    assert_eq!(fallback.reason_code, "default");
    assert!(fallback.rule.is_none());
    assert!(!fallback.port_ignored);

    for (domain, ip, process, port) in [
        ("", "", "", None),
        ("bad domain", "", "", None),
        ("", "203.0.113.0/24", "", None),
        ("", "", "C:\\tool.exe", None),
        ("example.com", "", "", Some(0)),
    ] {
        assert!(
            matches!(
                client.routing_test_match(domain, ip, process, port),
                Err(IpcError::Validation(_))
            ),
            "expected validation error for {domain:?}/{ip:?}/{process:?}/{port:?}"
        );
    }
    client.shutdown();
}

#[test]
fn routing_tools_analyze_simulate_diff_round_trip_and_validate() {
    use linkpilot_ipc::{
        RoutingConfigInput, RoutingDiffConfigInput, RoutingDiffRule, RoutingRule,
        RoutingRuleSetInput,
    };

    let (client, _events) = BackendClient::spawn(mock_config()).expect("spawn mock");
    client.handshake();

    let rule = |match_type: &str, value: &str, outbound: &str| RoutingRule {
        disabled: false,
        priority: 0,
        match_type: match_type.into(),
        value: value.into(),
        outbound: outbound.into(),
    };
    let draft = RoutingConfigInput {
        rules: Some(vec![
            rule("domain", "example.com", "direct"),
            rule("domain", "example.com", "nic_ethernet"),
            rule("domain", "*.Sample.COM.", "direct"),
            rule("domain", "api.sample.com", "nic_ethernet"),
            RoutingRule {
                disabled: true,
                priority: 10,
                match_type: "ip".into(),
                value: "203.0.113.0/24".into(),
                outbound: "reject".into(),
            },
        ]),
        match_order: Some(vec!["process".into(), "domain".into(), "ip".into()]),
        default_outbound: Some("aggregation".into()),
        rule_sets: Some(vec![RoutingRuleSetInput {
            id: "ads".into(),
            name: "Ads".into(),
            url: "https://example.com/ads.srs".into(),
            outbound: "reject".into(),
            priority: 5,
            disabled: false,
        }]),
    };

    let analyzed = client
        .routing_analyze(Some(&draft))
        .expect("routing.analyze draft");
    assert_eq!(analyzed.config_source, "draft");
    assert_eq!(analyzed.default_outbound, "aggregation");
    assert_eq!(analyzed.match_order, ["process", "domain", "ip"]);
    assert_eq!(analyzed.rules.len(), 5);
    assert!(analyzed.rules[0].evaluated);
    assert!(analyzed.rules[1].evaluated);
    assert!(analyzed.rules[2].evaluated);
    assert!(analyzed.rules[3].evaluated);
    assert_eq!(analyzed.rules[4].priority, 10);
    assert!(!analyzed.rules[4].evaluated);
    assert!(!analyzed.rules[0].conflict_ids.is_empty());
    assert_eq!(analyzed.rule_sets.len(), 1);
    assert_eq!(analyzed.rule_sets[0].id, "ads");
    assert_eq!(analyzed.rule_sets[0].status, "active");
    assert_eq!(analyzed.rule_sets[0].evaluation_order, 1);
    assert_eq!(analyzed.conflict_counts.total, 2);
    assert_eq!(analyzed.conflict_counts.error_count, 2);
    assert_eq!(analyzed.conflict_counts.warning_count, 0);
    assert_eq!(analyzed.conflict_counts.duplicate_count, 1);
    assert_eq!(analyzed.conflict_counts.shadowed_count, 1);
    let duplicate = analyzed
        .conflicts
        .iter()
        .find(|conflict| conflict.code == "duplicate_different_outbound")
        .expect("duplicate conflict");
    assert_eq!(duplicate.kind, "duplicate");
    assert_eq!(duplicate.severity, "error");
    assert_eq!(duplicate.resolution, "remove_or_match_outbound");
    assert_eq!(duplicate.rule_index, 2);
    assert_eq!(duplicate.other_rule_index, 1);
    assert_eq!(duplicate.outbound, "nic_ethernet");
    assert_eq!(duplicate.other_outbound, "direct");
    let shadowed = analyzed
        .conflicts
        .iter()
        .find(|conflict| conflict.code == "shadowed_by_earlier")
        .expect("shadowed conflict");
    assert_eq!(shadowed.rule_index, 4);
    assert_eq!(shadowed.other_rule_index, 3);
    assert_eq!(
        shadowed.other_rule.as_ref().map(|r| r.value.as_str()),
        Some("*.Sample.COM.")
    );
    assert!(!analyzed.conflicts_truncated);

    let saved = client.routing_analyze(None).expect("routing.analyze saved");
    assert_eq!(saved.config_source, "saved");
    assert_eq!(saved.rules.len(), 1);
    assert_eq!(saved.conflict_counts.total, 0);
    assert!(saved.conflicts.is_empty());

    let simulated = client
        .routing_simulate(
            Some(&draft),
            " https://WWW.Example.COM:8443/path ",
            "",
            "C:\\Tools\\Browser.EXE",
            Some(8443),
        )
        .expect("routing.simulate draft");
    assert!(simulated.result.matched);
    assert_eq!(simulated.result.matched_by, "rule");
    assert_eq!(simulated.result.outbound, "direct");
    assert_eq!(simulated.result.default_outbound, "aggregation");
    assert_eq!(simulated.result.rule_index, 1);
    assert_eq!(
        simulated
            .result
            .rule
            .as_ref()
            .map(|rule| rule.value.as_str()),
        Some("example.com")
    );
    assert_eq!(simulated.result.reason_code, "manual_rule");
    assert!(simulated.result.port_ignored);
    assert_eq!(simulated.config_source, "draft");
    assert_eq!(simulated.normalized_input.domain, "www.example.com");
    assert_eq!(simulated.normalized_input.process_name, "Browser.EXE");
    assert_eq!(simulated.normalized_input.port, Some(8443));
    assert!(simulated.normalized_input.ip.is_empty());
    assert_eq!(simulated.steps.len(), 2);
    assert_eq!(simulated.steps[0].kind, "rule_set");
    assert_eq!(simulated.steps[0].outcome, "no_match");
    assert_eq!(simulated.steps[0].rule_set_id, "ads");
    assert_eq!(simulated.steps[0].sequence, 1);
    assert_eq!(simulated.steps[1].kind, "rule");
    assert_eq!(simulated.steps[1].outcome, "matched");
    assert_eq!(simulated.steps[1].rule_index, 1);
    assert_eq!(simulated.steps[1].sequence, 2);

    let fallback = client
        .routing_simulate(None, "nothing.test", "", "", None)
        .expect("routing.simulate default");
    assert!(!fallback.result.matched);
    assert_eq!(fallback.result.matched_by, "default");
    assert_eq!(fallback.result.outbound, "aggregation");
    assert_eq!(fallback.result.reason_code, "default");
    assert!(fallback.result.rule.is_none());
    assert!(!fallback.result.port_ignored);
    assert_eq!(fallback.config_source, "saved");
    assert_eq!(fallback.steps.len(), 1);
    assert_eq!(fallback.steps[0].kind, "default");
    assert_eq!(fallback.steps[0].outcome, "default");
    assert_eq!(fallback.steps[0].outbound, "aggregation");

    let bad_rule = RoutingConfigInput {
        rules: Some(vec![rule("bogus", "example.com", "direct")]),
        ..Default::default()
    };
    assert!(matches!(
        client.routing_analyze(Some(&bad_rule)),
        Err(IpcError::Validation(_))
    ));
    for (domain, ip, process, port) in [
        ("", "", "", None),
        ("ftp://example.com", "", "", None),
        ("https://user:demo-password@example.com", "", "", None),
        ("https://example.com:8443", "", "", Some(443)),
        ("", "", "C:\\tools\\", None),
    ] {
        assert!(
            matches!(
                client.routing_simulate(Some(&draft), domain, ip, process, port),
                Err(IpcError::Validation(_))
            ),
            "expected validation error for {domain:?}/{ip:?}/{process:?}/{port:?}"
        );
    }

    let diff_rule = |id: &str, match_type: &str, value: &str, outbound: &str| RoutingDiffRule {
        id: id.into(),
        disabled: false,
        priority: 0,
        match_type: match_type.into(),
        value: value.into(),
        outbound: outbound.into(),
    };
    let before = RoutingDiffConfigInput {
        rules: Some(vec![
            diff_rule("a", "domain", "example.com", "direct"),
            diff_rule("b", "ip", "203.0.113.0/24", "nic_ethernet"),
            diff_rule("c", "domain", "old.test", "direct"),
            diff_rule("e", "domain", "remove.test", "direct"),
        ]),
        match_order: Some(vec!["process".into(), "domain".into(), "ip".into()]),
        default_outbound: Some("aggregation".into()),
        rule_sets: None,
    };
    let after = RoutingDiffConfigInput {
        rules: Some(vec![
            diff_rule("a", "domain", "example.org", "nic_ethernet"),
            diff_rule("c", "domain", "old.test", "direct"),
            diff_rule("b", "ip", "203.0.113.0/24", "nic_ethernet"),
            diff_rule("d", "domain", "new.test", "direct"),
        ]),
        match_order: Some(vec!["domain".into(), "process".into(), "ip".into()]),
        default_outbound: Some("reject".into()),
        rule_sets: None,
    };
    let diff = client
        .routing_diff(Some(&before), &after)
        .expect("routing.diff");
    assert_eq!(diff.before_source, "draft");
    assert_eq!(diff.after_source, "draft");
    assert_eq!(diff.before.rule_count, 4);
    assert_eq!(diff.after.rule_count, 4);
    assert_eq!(diff.before.match_order, ["process", "domain", "ip"]);
    assert_eq!(diff.after.match_order, ["domain", "process", "ip"]);
    assert_eq!(diff.after.default_outbound, "reject");
    assert!(diff.match_order_changed);
    assert!(diff.default_outbound_changed);
    assert!(diff.reordered);
    assert_eq!(diff.added_count, 1);
    assert_eq!(diff.removed_count, 1);
    assert_eq!(diff.modified_count, 1);
    assert!(!diff.rules_truncated);
    let added = diff
        .rules
        .iter()
        .find(|change| change.status == "added")
        .unwrap();
    assert_eq!(added.id, "d");
    assert_eq!(
        added.after.as_ref().map(|r| r.value.as_str()),
        Some("new.test")
    );
    assert_eq!(added.after_index, 4);
    assert!(added.before.is_none());
    let removed = diff
        .rules
        .iter()
        .find(|change| change.status == "removed")
        .unwrap();
    assert_eq!(removed.id, "e");
    assert_eq!(removed.before_index, 4);
    assert!(removed.after.is_none());
    let modified = diff
        .rules
        .iter()
        .find(|change| change.status == "modified")
        .unwrap();
    assert_eq!(modified.id, "a");
    assert_eq!(modified.changes, ["value", "outbound"]);
    assert_eq!(modified.before_index, 1);
    assert_eq!(modified.after_index, 1);
    assert_eq!(diff.moved_count, 1);
    assert_eq!(diff.moved.len(), 1);
    assert_eq!(diff.moved[0].id, "b");
    assert_eq!(diff.moved[0].before_index, 2);
    assert_eq!(diff.moved[0].after_index, 3);
    assert_eq!(diff.conflicts.new_count, 0);
    assert_eq!(diff.conflicts.resolved_count, 0);

    let before_conflict = RoutingDiffConfigInput {
        rules: Some(vec![diff_rule("a", "domain", "example.com", "direct")]),
        match_order: None,
        default_outbound: None,
        rule_sets: None,
    };
    let after_conflict = RoutingDiffConfigInput {
        rules: Some(vec![
            diff_rule("a", "domain", "example.com", "direct"),
            diff_rule("x", "domain", "example.com", "aggregation"),
        ]),
        match_order: None,
        default_outbound: None,
        rule_sets: None,
    };
    let introduced = client
        .routing_diff(Some(&before_conflict), &after_conflict)
        .expect("routing.diff introduced conflict");
    assert_eq!(introduced.conflicts.before.total, 0);
    assert_eq!(introduced.conflicts.after.total, 1);
    assert_eq!(introduced.conflicts.new_count, 1);
    assert_eq!(introduced.conflicts.resolved_count, 0);
    assert_eq!(introduced.conflicts.new_conflicts.len(), 1);
    assert_eq!(
        introduced.conflicts.new_conflicts[0].code,
        "duplicate_different_outbound"
    );
    assert!(!introduced.conflicts.truncated);
    let resolved = client
        .routing_diff(Some(&after_conflict), &before_conflict)
        .expect("routing.diff resolved conflict");
    assert_eq!(resolved.conflicts.new_count, 0);
    assert_eq!(resolved.conflicts.resolved_count, 1);
    assert_eq!(resolved.conflicts.resolved_conflicts.len(), 1);
    assert_eq!(
        resolved.conflicts.resolved_conflicts[0].code,
        "duplicate_different_outbound"
    );

    let duplicate_ids = RoutingDiffConfigInput {
        rules: Some(vec![
            diff_rule("dup", "domain", "example.com", "direct"),
            diff_rule("dup", "domain", "example.org", "direct"),
        ]),
        match_order: None,
        default_outbound: None,
        rule_sets: None,
    };
    assert!(matches!(
        client.routing_diff(None, &duplicate_ids),
        Err(IpcError::Validation(_))
    ));
    let bad_after = RoutingDiffConfigInput {
        rules: Some(vec![diff_rule(
            "a".repeat(129).as_str(),
            "domain",
            "example.com",
            "direct",
        )]),
        match_order: None,
        default_outbound: None,
        rule_sets: None,
    };
    assert!(matches!(
        client.routing_diff(None, &bad_after),
        Err(IpcError::Validation(_))
    ));

    client.shutdown();
}

#[test]
fn dns_clear_cache_returns_mock_result() {
    let (client, _events) = BackendClient::spawn(mock_config()).expect("spawn mock");
    let result = client.dns_clear_cache().expect("dns.clearCache");
    assert_eq!(result["memory_cleared"], 3);
    assert_eq!(result["persistent_cleared"], false);
    assert_eq!(result["persistent_pending"], false);
    assert_eq!(result["tun_running"], false);
    client.shutdown();
}

#[test]
fn phase1_typed_helpers_round_trip_against_mock() {
    let (client, _events) = BackendClient::spawn(mock_config()).expect("spawn mock");

    // Settings / autostart.
    let settings = client
        .settings_update(&linkpilot_ipc::AppSettings::default(), &["language"])
        .expect("settings.update");
    assert_eq!(settings.settings.language, "en");
    assert_eq!(settings.config_path, "/mock/settings.json");
    assert!(!settings.hot_applied);
    assert!(!settings.restart_required);
    assert_eq!(settings.restart_reason, None);
    assert_eq!(settings.applied_fields, vec!["language".to_string()]);
    assert!(!client
        .settings_set_autostart(true)
        .expect("autostart")
        .settings
        .language
        .is_empty());
    assert!(client
        .settings_set_auto_start_engine(false)
        .expect("auto start engine")
        .config_path
        .contains("settings.json"));
    let autostart = client.autostart_get().expect("autostart.get");
    assert!(autostart.enabled);
    assert!(autostart.configured);
    assert!(client.autostart_set(false).is_ok());

    // Engine / adapters.
    assert_eq!(
        client
            .engine_start(Some("rule"))
            .expect("engine.start")
            .phase,
        "running"
    );
    assert_eq!(client.engine_stop().expect("engine.stop").mode, "rule");
    assert_eq!(
        client.engine_restart().expect("engine.restart").mode,
        "rule"
    );
    let connections = client.engine_connections().expect("engine.connections");
    assert_eq!(connections["phase"], "running");
    assert_eq!(connections["connections"][0]["process"], "mock.exe");
    let stats = client.engine_traffic_stats().expect("engine.trafficStats");
    assert_eq!(stats.phase, "running");
    assert_eq!(stats.mode, "rule");
    assert_eq!(stats.active_connections, 1);
    assert_eq!(stats.today.total_bytes, 10240);
    assert_eq!(stats.rate_history.len(), 2);
    assert_eq!(stats.top_domains[0].key, "example.com");
    assert_eq!(stats.recent_closed[0].matched_by, "rule");
    assert_eq!(stats.recent_closed[0].duration_ms, 30000);
    assert_eq!(
        stats.recent_closed[0]
            .rule_attribution
            .as_ref()
            .map(|attr| attr.rule_index),
        Some(1)
    );
    assert_eq!(stats.rule_stats.len(), 3);
    assert_eq!(stats.rule_stats[1].kind, "rule_set");
    assert_eq!(stats.rule_stats[1].status, "enabled");
    assert_eq!(stats.rule_stats[1].session.hits, 0);
    assert!(client.engine_tray_status().is_ok());
    let scheduling_adapters = client.adapter_list().expect("adapter.list");
    assert_eq!(
        client
            .engine_save_scheduling("proxy", Some("weighted"), &scheduling_adapters)
            .expect("engine.saveScheduling")
            .len(),
        2
    );
    assert!(client.engine_start(None).is_ok());
    assert!(client.adapter_refresh().is_ok());
    assert_eq!(
        client
            .adapter_save_selection("tun", false, None, &scheduling_adapters)
            .expect("adapter.saveSelection")
            .len(),
        2
    );

    // Blocked domains additions.
    client
        .blocked_domains_add("Ethernet", "ads.example.com")
        .expect("blockedDomains.add");
    client
        .blocked_domains_replace_runtime(&[json!({
            "adapter": "Ethernet",
            "domain": "runtime.example.com",
            "expires_at": "2026-12-20T00:00:00Z"
        })])
        .expect("blockedDomains.replaceRuntime");

    // Routing / rule sets.
    let rules = vec![linkpilot_ipc::RoutingRule {
        disabled: false,
        priority: 10,
        match_type: "domain".into(),
        value: "example.com".into(),
        outbound: "proxy".into(),
    }];
    let order = vec!["process".to_string(), "domain".to_string()];
    let saved = client
        .routing_save(&rules, &order, Some("mock-rev-1"))
        .expect("routing.save");
    assert_eq!(saved.revision, "mock-rev-1");
    assert_eq!(saved.rules.len(), 1);
    assert_eq!(saved.rules[0].value, "example.com");
    assert!(client
        .routing_validate(&rules[0], &[])
        .expect("routing.validate")["valid"]
        .as_bool()
        .unwrap_or(false));
    assert_eq!(
        client
            .routing_list_processes()
            .expect("routing.listProcesses"),
        vec!["mock.exe".to_string()]
    );
    assert!(client.routing_import("C:\\data\\rules.json").is_ok());
    assert_eq!(
        client
            .routing_export(&rules, &order, "C:\\data\\rules-out.json")
            .expect("routing.export"),
        "C:\\data\\rules-out.json"
    );
    assert!(client.rulesets_list().expect("ruleSets.list").is_empty());
    assert!(client
        .rulesets_entries("set-1", "example", 0, 50)
        .expect("ruleSets.entries")
        .get("entries")
        .is_some());
    assert!(client.rulesets_save(&[json!({"id": "set-1"})]).is_ok());
    assert!(client.rulesets_update("set-1").is_ok());

    // Diagnostics / MTU / TUN / WFP.
    assert_eq!(
        client.diagnostics_latest().expect("diagnostics.latest")["state"],
        "idle"
    );
    assert_eq!(
        client
            .diagnostics_run(&["Ethernet".to_string()])
            .expect("diagnostics.run")["state"],
        "completed"
    );
    assert!(client.diagnostics_cancel().is_ok());
    assert!(client.diagnostics_logs().is_ok());
    assert_eq!(
        client
            .diagnostics_export_logs("C:\\data\\logs.txt")
            .expect("diagnostics.exportLogs"),
        "C:\\data\\logs.txt"
    );
    assert!(client.diagnostics_open_log_directory().is_ok());
    assert_eq!(
        client.mtu_current("Ethernet").expect("mtu.current")["mtu"],
        1500
    );
    assert_eq!(
        client
            .mtu_detect("Ethernet", "1.1.1.1")
            .expect("mtu.detect")["mtu"],
        1480
    );
    assert!(client.mtu_cancel().is_ok());
    assert!(client.mtu_apply("Ethernet").is_ok());
    assert!(client.mtu_restore("Ethernet").is_ok());
    assert!(client.tun_preflight(&[]).expect("tun.preflight")["ready"]
        .as_bool()
        .unwrap_or(false));
    assert!(client
        .tun_latest()
        .expect("tun.latest")
        .get("issues")
        .is_some());
    assert!(client.wfp_repair().expect("wfp.repair")["repaired"]
        .as_bool()
        .unwrap_or(false));
    let cleared = client.dns_clear_cache().expect("dns.clearCache");
    assert_eq!(cleared["memory_cleared"], 3);
    assert_eq!(cleared["persistent_cleared"], false);
    assert_eq!(cleared["persistent_pending"], false);
    assert_eq!(cleared["tun_running"], false);

    // Appearance / updater / host / about.
    assert!(client
        .appearance_snapshot()
        .expect("appearance.snapshot")
        .contains("preset"));
    assert_eq!(
        client
            .appearance_update("{\"preset\":\"glass\"}")
            .expect("appearance.update"),
        "{\"preset\":\"glass\"}"
    );
    assert_eq!(
        client
            .appearance_import_wallpaper("C:\\data\\bg.png", Some("{\"preset\":\"custom\"}"))
            .expect("appearance.importWallpaper"),
        "{\"preset\":\"custom\"}"
    );
    let update = client.updater_check().expect("updater.check");
    assert_eq!(update["current_version"], "0.1.0");
    assert_eq!(
        client
            .updater_download(&json!({"tag_name": "v2.9.0"}))
            .expect("updater.download"),
        "/mock/LinkPilot-v2.9.0-Setup.exe"
    );
    let downloaded = client
        .updater_download_with_options(
            &json!({"tag_name": "v2.9.0"}),
            &linkpilot_ipc::UpdateDownloadOptions {
                skip_health_check: true,
                restart: true,
            },
        )
        .expect("updater.download with options");
    assert_eq!(downloaded.path, "/mock/LinkPilot-v2.9.0-Setup.exe");
    assert_eq!(downloaded.size, 1024);
    assert!(!downloaded.resumed);
    assert!(!downloaded.from_partial);
    let health = client
        .updater_health_check(Some(&json!({"tag_name": "v2.9.0"})))
        .expect("updater.healthCheck");
    assert!(health.ok);
    assert_eq!(health.release_tag, "v2.9.0");
    assert_eq!(health.endpoints.len(), 1);
    assert_eq!(health.endpoints[0].status, 200);
    assert!(
        client
            .updater_health_check(None)
            .expect("health default")
            .ok
    );
    let history = client.updater_history().expect("updater.history");
    assert!(history.entries.is_empty());
    assert_eq!(history.max_entries, 50);
    let cleared = client
        .updater_clear_history()
        .expect("updater.clearHistory");
    assert!(cleared.entries.is_empty());
    let backups = client.updater_backups().expect("updater.backups");
    assert!(backups.entries.is_empty());
    assert_eq!(backups.max_entries, 5);
    let restored = client
        .updater_restore_backup("backup-20260101-abc")
        .expect("updater.restoreBackup");
    assert_eq!(restored.backup_id, "backup-20260101-abc");
    assert_eq!(restored.restored_files, vec!["settings.json".to_string()]);
    assert!(restored.restored_settings);
    assert!(client.updater_delete_backup("backup-20260101-abc").is_ok());
    let partials = client.updater_partials().expect("updater.partials");
    assert!(partials.entries.is_empty());
    assert_eq!(partials.max_entries, 4);
    let recovery = client
        .updater_recovery_status()
        .expect("updater.recoveryStatus");
    assert!(!recovery.present);
    assert!(client
        .updater_launch_installer("C:\\data\\setup.exe")
        .is_ok());
    assert!(client.updater_progress().is_ok());
    client
        .host_open_directory("C:\\data")
        .expect("host.openDirectory");
    client
        .host_open_url("https://linkpilot.com")
        .expect("host.openURL");
    let about = client.system_about().expect("system.about");
    assert_eq!(about.name, "LinkPilot");
    assert_eq!(about.protocol_version, PROTOCOL_VERSION);
    assert_eq!(about.license, "GPL-3.0");
    let about_raw = client
        .request("system.about", json!({}), None)
        .expect("system.about raw");
    assert!(about_raw.get("website").is_none());

    // MCP server and pending approvals.
    let status = client.mcp_status().expect("mcp.status");
    assert!(status.enabled);
    assert_eq!(status.url, "http://127.0.0.1:17863/mcp");
    assert!(status.read_only);
    let connection = client.mcp_enable(0, true).expect("mcp.enable");
    assert!(connection.status.enabled);
    assert_eq!(connection.token, "mock-token");
    let pending = client.mcp_pending().expect("mcp.pending");
    assert_eq!(pending.pending.len(), 1);
    assert_eq!(pending.pending[0].tool, "set_rule");
    assert_ne!(pending.pending[0].at, "2026-01-01T00:00:00Z");
    assert!(pending.pending[0].at.ends_with('Z'));
    assert!(client.mcp_decide("pending-1", true).is_ok());
    assert!(client.mcp_disable().is_ok());

    // Routing batch preview and process choices.
    let preview = client
        .routing_preview_batch("process", &["mock.exe".to_string()], "direct", &[])
        .expect("routing.previewBatch");
    assert_eq!(preview["add_count"], 1);
    assert_eq!(preview["items"][0]["status"], "add");
    let choices = client
        .routing_list_process_choices()
        .expect("routing.listProcessChoices");
    assert_eq!(choices[0]["name"], "mock.exe");
}

#[test]
fn mcp_pending_snapshot_accepts_array_or_object() {
    let list: linkpilot_ipc::MCPPendingSnapshot =
        serde_json::from_value(json!([{"id": "a", "tool": "t", "at": "2026-01-01T00:00:00Z"}]))
            .unwrap();
    assert_eq!(list.pending.len(), 1);
    let wrapped: linkpilot_ipc::MCPPendingSnapshot =
        serde_json::from_value(json!({"pending": [{"id": "b"}]})).unwrap();
    assert_eq!(wrapped.pending[0].id, "b");
    let empty: linkpilot_ipc::MCPPendingSnapshot = serde_json::from_value(json!(null)).unwrap();
    assert!(empty.pending.is_empty());
}

#[test]
fn validation_rejects_bad_inputs_on_client_and_backend() {
    let (client, _events) = BackendClient::spawn(mock_config()).expect("spawn mock");

    // Client-side validation (IpcError::Validation).
    for (label, result) in [
        (
            "empty routing import path",
            client.routing_import("  ").map(|_| ()),
        ),
        (
            "NUL diagnostics path",
            client.diagnostics_export_logs("bad\0path").map(|_| ()),
        ),
        (
            "relative openDirectory",
            client.host_open_directory("relative\\dir").map(|_| ()),
        ),
        (
            "ftp openURL",
            client.host_open_url("ftp://example.com").map(|_| ()),
        ),
        (
            "credentials openURL",
            client
                .host_open_url("https://user:pw@example.com")
                .map(|_| ()),
        ),
        (
            "empty wallpaper path",
            client.appearance_import_wallpaper("", None).map(|_| ()),
        ),
        (
            "empty installer path",
            client.updater_launch_installer("").map(|_| ()),
        ),
        (
            "empty backup id",
            client.updater_restore_backup("").map(|_| ()),
        ),
        (
            "traversal backup id",
            client.updater_delete_backup("../backup-x").map(|_| ()),
        ),
        (
            "bad prefix backup id",
            client.updater_restore_backup("restore-1").map(|_| ()),
        ),
        (
            "empty release tag",
            client
                .updater_download_with_options(
                    &json!({"tag_name": " "}),
                    &linkpilot_ipc::UpdateDownloadOptions::default(),
                )
                .map(|_| ()),
        ),
        (
            "path release tag",
            client
                .updater_download(&json!({"tag_name": "../v2"}))
                .map(|_| ()),
        ),
    ] {
        match result {
            Err(error @ IpcError::Validation(_)) => {
                assert_eq!(error.kind_label(), "validation_error", "{label}");
                assert!(!error.is_connection_lost(), "{label}");
            }
            other => panic!("{label}: expected client validation error, got {other:?}"),
        }
    }

    // Backend-side validation (JSON-RPC -32602 invalid_params).
    for (method, params) in [
        (
            "routing.export",
            json!({"rules": [], "order": [], "path": ""}),
        ),
        ("updater.launchInstaller", json!({"path": ""})),
        ("updater.download", json!({"release": {"tag_name": ""}})),
        ("updater.restoreBackup", json!({"id": "bad/id"})),
        ("updater.deleteBackup", json!({"id": ""})),
        ("host.openDirectory", json!({"path": "relative"})),
        ("host.openURL", json!({"url": "javascript:alert(1)"})),
        (
            "blockedDomains.add",
            json!({"adapter": "Ethernet", "domain": ""}),
        ),
        ("mcp.decide", json!({"id": ""})),
        ("test.invalid", json!({})),
    ] {
        let error = client
            .request(method, params, None)
            .expect_err("request must be rejected");
        assert_eq!(error.code(), Some(-32602), "{method}: {error:?}");
        assert_eq!(error.kind(), Some("invalid_params"), "{method}");
    }

    // Client-side validation must not have written anything or closed the
    // connection: a regular request still works.
    assert!(client.ping().expect("ping after rejections").pong);
}

#[test]
fn phase1_event_topics_are_delivered_in_order() {
    let (client, events) = BackendClient::spawn(mock_config()).expect("spawn mock");
    let mut expected = EVENT_TOPICS.to_vec();
    expected.push("test.event");
    for (index, topic) in expected.iter().enumerate() {
        let emitted = client
            .request(
                "test.emit",
                json!({"topic": topic, "data": {"index": index, "topic": topic}}),
                None,
            )
            .expect("test.emit");
        assert_eq!(emitted["emitted"], true);
    }
    for (index, topic) in expected.iter().enumerate() {
        let event = next_event(&events, &format!("missing event {topic}"));
        assert_eq!(event.topic, *topic);
        assert_eq!(event.seq, index as u64 + 1);
        assert_eq!(event.data["index"], index);
    }

    // The blockedDomains.changed shape decodes into the typed snapshot.
    client
        .request(
            "test.emit",
            json!({"topic": "blockedDomains.changed", "data": {
                "enabled": true, "use_expiry": false,
                "entries": [{"adapter": "Ethernet", "domain": "ads.example.com", "permanent": true}]
            }}),
            None,
        )
        .expect("emit blockedDomains.changed");
    let snapshot: linkpilot_ipc::BlockedDomainSnapshot = loop {
        match events.recv_timeout(Duration::from_secs(5)) {
            Ok(BackendEvent::Event(event)) if event.topic == "blockedDomains.changed" => {
                break serde_json::from_value(event.data).expect("decode snapshot")
            }
            Ok(_) => continue,
            Err(error) => panic!("no blockedDomains.changed: {error}"),
        }
    };
    assert_eq!(snapshot.entries.len(), 1);
    assert_eq!(snapshot.entries[0].domain, "ads.example.com");
    assert!(snapshot.entries[0].permanent);
    client.shutdown();
}

#[test]
fn mock_plugin_lifecycle_round_trips_typed_results() {
    let (client, _events) = BackendClient::spawn(mock_config()).expect("spawn mock");
    assert!(client.handshake().supports("plugins.list"));
    assert!(client.plugins_list().expect("empty list").is_empty());
    assert!(client
        .plugins_trusted_keys()
        .expect("empty keys")
        .is_empty());

    let installed = client
        .plugins_install(r"C:\plugins\mock.zip")
        .expect("plugins.install");
    assert_eq!(installed.manifest.id, "linkpilot.mock-plugin");
    assert!(!installed.enabled);
    assert_eq!(installed.status, "disabled");
    assert!(installed.manifest.config_schema.is_some());
    assert!(installed.config.contains_key("enabled_demo"));

    let listed = client.plugins_list().expect("plugins.list");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].manifest.version, "1.0.0");

    let inspected = client
        .plugins_inspect("linkpilot.mock-plugin")
        .expect("plugins.inspect");
    assert_eq!(inspected.manifest.name, "Mock Routing Plugin");

    // Preview requires an enabled plugin and never mutates routing.
    let err = client
        .plugins_preview_rules("linkpilot.mock-plugin", "direct")
        .expect_err("disabled plugin preview must fail");
    assert_eq!(err.kind(), Some("service_error"));

    let enabled = client
        .plugins_enable("linkpilot.mock-plugin")
        .expect("plugins.enable");
    assert!(enabled.enabled);
    assert_eq!(enabled.status, "running");

    let empty_rewrite = client
        .plugins_preview_url_rewrite("https://github.com/owner/repo/archive/main.zip")
        .expect("plugins.previewUrlRewrite without prefix");
    assert_eq!(
        empty_rewrite.url,
        "https://github.com/owner/repo/archive/main.zip"
    );
    assert!(empty_rewrite.rewrites.is_empty());

    let configured = client
        .plugins_configure(
            "linkpilot.mock-plugin",
            &json!({
                "enabled_demo": true,
                "extra_domains": ["extra.example.com"],
                "acceleration_prefix": "https://proxy.example/"
            }),
        )
        .expect("plugins.configure");
    assert_eq!(configured.config["extra_domains"][0], "extra.example.com");

    let rewrite = client
        .plugins_preview_url_rewrite("https://github.com/owner/repo/archive/main.zip")
        .expect("plugins.previewUrlRewrite");
    assert_eq!(
        rewrite.url,
        "https://github.com/owner/repo/archive/main.zip"
    );
    assert_eq!(rewrite.rewrites.len(), 1);
    let item = &rewrite.rewrites[0];
    assert_eq!(item.plugin_id, "linkpilot.mock-plugin");
    assert_eq!(item.plugin_name, "Mock Routing Plugin");
    assert_eq!(item.id, "mock-url-rewrite");
    assert_eq!(item.category, "downloads");
    assert!(!item.label.is_empty());
    assert_eq!(
        item.accelerated_url,
        "https://proxy.example/https://github.com/owner/repo/archive/main.zip"
    );
    let no_match_rewrite = client
        .plugins_preview_url_rewrite("https://example.com/file.zip")
        .expect("plugins.previewUrlRewrite unsupported URL");
    assert_eq!(no_match_rewrite.rewrites.len(), 1);
    assert!(no_match_rewrite.rewrites[0]
        .accelerated_url
        .starts_with("https://proxy.example/"));

    let preview = client
        .plugins_preview_rules("linkpilot.mock-plugin", "direct")
        .expect("plugins.previewRules");
    assert_eq!(preview.plugin_id, "linkpilot.mock-plugin");
    assert_eq!(preview.outbound, "direct");
    assert!(preview
        .rules
        .iter()
        .any(|rule| rule.value == "extra.example.com"));
    assert!(preview
        .rules
        .iter()
        .all(|rule| rule.outbound == "direct" && rule.match_type == "domain"));

    let applied = client
        .plugins_apply_rules("linkpilot.mock-plugin", "direct")
        .expect("plugins.applyRules");
    assert_eq!(applied.added as usize, preview.rules.len());
    assert_eq!(applied.snapshot.rules.len(), preview.rules.len());

    let log = client
        .plugins_logs("linkpilot.mock-plugin", Some(1024))
        .expect("plugins.logs");
    assert!(log.contains("plugin enabled"));
    assert!(log.contains("configuration updated"));

    // config.files preview/apply/restore round-trips typed results.
    let config_preview = client
        .plugins_preview_config("linkpilot.mock-plugin")
        .expect("plugins.previewConfig");
    assert_eq!(config_preview.plugin_id, "linkpilot.mock-plugin");
    assert_eq!(config_preview.files.len(), 1);
    let config_file = &config_preview.files[0];
    assert_eq!(config_file.target, "npmrc");
    assert_eq!(config_file.display_path, "~/.npmrc");
    assert_eq!(config_file.status, "pending");
    assert!(config_file.content.contains("registry="));

    let config_applied = client
        .plugins_apply_config("linkpilot.mock-plugin", false)
        .expect("plugins.applyConfig");
    assert_eq!(config_applied.plugin_id, "linkpilot.mock-plugin");
    assert_eq!(config_applied.files.len(), 1);
    assert!(config_applied.files[0].changed);

    let config_after = client
        .plugins_preview_config("linkpilot.mock-plugin")
        .expect("plugins.previewConfig after apply");
    assert_eq!(config_after.files[0].status, "applied");
    assert!(config_after.files[0].applied);
    assert!(!config_after.files[0].differs_from_current);

    let config_restored = client
        .plugins_restore_config("linkpilot.mock-plugin", Some("npmrc"), false)
        .expect("plugins.restoreConfig");
    assert_eq!(config_restored.files.len(), 1);
    assert!(config_restored.files[0].restored);
    assert!(config_restored.files[0].removed_file);

    let config_restored_all = client
        .plugins_restore_config("linkpilot.mock-plugin", None, true)
        .expect("plugins.restoreConfig all");
    assert_eq!(config_restored_all.files.len(), 1);

    let public_key = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
    let keys = client
        .plugins_trust_key("mock-release", public_key, "Mock signer")
        .expect("plugins.trustKey");
    assert_eq!(keys.len(), 1);
    assert_eq!(keys[0].key_id, "mock-release");
    assert_eq!(keys[0].comment, "Mock signer");
    let keys = client
        .plugins_untrust_key("mock-release")
        .expect("plugins.untrustKey");
    assert!(keys.is_empty());

    let disabled = client
        .plugins_disable("linkpilot.mock-plugin")
        .expect("plugins.disable");
    assert!(!disabled.enabled);
    assert_eq!(disabled.status, "disabled");

    client
        .plugins_uninstall("linkpilot.mock-plugin")
        .expect("plugins.uninstall");
    assert!(client
        .plugins_list()
        .expect("list after uninstall")
        .is_empty());

    // Client-side validation rejects invalid input before sending.
    let invalid = client
        .plugins_configure("linkpilot.mock-plugin", &json!(["not-an-object"]))
        .expect_err("non-object config must be rejected");
    assert_eq!(invalid.kind_label(), "validation_error");
    let invalid_key = client
        .plugins_trust_key("mock-release", "bad", "")
        .expect_err("bad key must be rejected");
    assert_eq!(invalid_key.kind_label(), "validation_error");
    let invalid_tail = client
        .plugins_logs("linkpilot.mock-plugin", Some(0))
        .expect_err("zero tail must be rejected");
    assert_eq!(invalid_tail.kind_label(), "validation_error");
    let invalid_target = client
        .plugins_restore_config("linkpilot.mock-plugin", Some("../npmrc"), false)
        .expect_err("invalid config target must be rejected");
    assert_eq!(invalid_target.kind_label(), "validation_error");
    for bad_url in [
        "",
        "not a url",
        "ftp://example.com/file",
        "https://example.com/file#frag",
        "https://example.com/a/../b",
    ] {
        let invalid_url = client
            .plugins_preview_url_rewrite(bad_url)
            .expect_err("invalid rewrite URL must be rejected");
        assert_eq!(invalid_url.kind_label(), "validation_error");
    }
    client.shutdown();
}

#[test]
fn mock_plugin_repository_catalog_upgrade_and_restore_uninstall() {
    let (client, _events) = BackendClient::spawn(mock_config()).expect("spawn mock");
    assert!(client.handshake().supports("plugins.catalog"));

    let repositories = client.plugins_repositories().expect("repositories");
    assert_eq!(repositories.len(), 1);
    assert_eq!(repositories[0].id, "official");
    assert!(repositories[0].official);

    let repositories = client
        .plugins_repository_add(
            "https://plugins.example.com/index.json",
            "community",
            "Community",
        )
        .expect("repositoryAdd");
    assert_eq!(repositories.len(), 2);
    assert_eq!(repositories[1].id, "community");
    assert_eq!(repositories[1].name, "Community");

    let duplicate = client
        .plugins_repository_add("https://plugins.example.com/index.json", "", "")
        .expect_err("duplicate repository URL must fail");
    assert_eq!(duplicate.kind(), Some("service_error"));
    let reserved = client
        .plugins_repository_add("https://other.example.com/index.json", "official", "")
        .expect_err("official id is reserved");
    assert_eq!(reserved.kind_label(), "service_error");
    let invalid_id = client
        .plugins_repository_add("https://other.example.com/invalid.json", "Bad/Id", "")
        .expect_err("invalid repository id must fail validation");
    assert_eq!(invalid_id.kind_label(), "validation_error");

    let offline = client
        .plugins_repository_add(
            "https://offline.example.com/index.json",
            "offline",
            "Offline",
        )
        .expect("add offline repo");
    assert_eq!(offline.len(), 3);
    let refreshed = client
        .plugins_refresh_repositories(Some("offline"))
        .expect("refreshRepositories");
    assert_eq!(refreshed.repositories.len(), 3);
    assert_eq!(refreshed.warnings.len(), 1);
    assert!(refreshed.warnings[0].contains("offline"));

    let catalog = client.plugins_catalog(true).expect("catalog");
    assert_eq!(catalog.repositories.len(), 3);
    assert_eq!(catalog.plugins.len(), 1);
    let entry = &catalog.plugins[0];
    assert_eq!(entry.id, "linkpilot.mock-plugin");
    assert!(!entry.installed);
    assert_eq!(entry.latest_version, "1.1.0");
    assert_eq!(entry.versions.len(), 2);
    assert!(entry.versions[0].packages[0].signed);

    let installed = client
        .plugins_install_from_repository("linkpilot.mock-plugin", Some("1.0.0"))
        .expect("installFromRepository");
    assert!(!installed.upgraded);
    assert_eq!(installed.version, "1.0.0");
    assert_eq!(installed.plugin.manifest.version, "1.0.0");
    assert!(!installed.plugin.enabled);

    let enabled = client
        .plugins_enable("linkpilot.mock-plugin")
        .expect("enable");
    assert!(enabled.enabled);

    let updates = client.plugins_check_updates().expect("checkUpdates");
    assert_eq!(updates.len(), 1);
    assert!(updates[0].upgradeable);
    assert_eq!(updates[0].installed_version, "1.0.0");
    assert_eq!(updates[0].upgrade_version, "1.1.0");
    assert_eq!(updates[0].repository_id, "official");

    let upgraded = client
        .plugins_upgrade_from_repository("linkpilot.mock-plugin")
        .expect("upgradeFromRepository");
    assert!(upgraded.upgraded);
    assert_eq!(upgraded.previous_version, "1.0.0");
    assert_eq!(upgraded.plugin.manifest.version, "1.1.0");
    assert!(upgraded.plugin.enabled);
    assert_eq!(upgraded.plugin.status, "running");

    let updates = client.plugins_check_updates().expect("checkUpdates");
    assert!(!updates[0].upgradeable);
    assert_eq!(updates[0].reason, "no_newer_version");

    let empty_preview = client
        .plugins_preview_uninstall("linkpilot.mock-plugin")
        .expect("previewUninstall");
    assert!(!empty_preview.restorable);
    assert!(empty_preview.targets.is_empty());

    client
        .plugins_apply_config("linkpilot.mock-plugin", false)
        .expect("applyConfig");
    let preview = client
        .plugins_preview_uninstall("linkpilot.mock-plugin")
        .expect("previewUninstall applied");
    assert!(preview.restorable);
    assert_eq!(preview.targets.len(), 1);
    assert_eq!(preview.targets[0].target, "npmrc");
    assert!(preview.targets[0].restorable);
    assert!(!preview.targets[0].managed_block);

    let result = client
        .plugins_uninstall_with_restore("linkpilot.mock-plugin", true)
        .expect("uninstall with restore");
    assert!(result.uninstalled);
    assert_eq!(result.id, "linkpilot.mock-plugin");
    assert_eq!(result.restored_targets.len(), 1);
    assert_eq!(result.restored_targets[0].target, "npmrc");
    assert!(result.restored_targets[0].removed_file);
    assert!(result.failed_targets.is_empty());

    let repositories = client
        .plugins_repository_remove("offline")
        .expect("repositoryRemove");
    assert_eq!(repositories.len(), 2);
    let remove_official = client
        .plugins_repository_remove("official")
        .expect_err("official repo cannot be removed");
    assert_eq!(remove_official.kind(), Some("service_error"));

    for bad_repo in [
        "http://example.com/index.json",
        "https://user@example.com/index.json",
        "https://example.com/index.json#frag",
        "file:///tmp/index.json",
    ] {
        let err = client
            .plugins_repository_add(bad_repo, "", "")
            .expect_err("invalid repository URL must be rejected");
        assert_eq!(err.kind_label(), "validation_error");
    }
    let bad_version = client
        .plugins_install_from_repository("linkpilot.mock-plugin", Some("v1.0.0"))
        .expect_err("invalid version must be rejected");
    assert_eq!(bad_version.kind_label(), "validation_error");
    let bad_repo_id = client
        .plugins_repository_remove("../official")
        .expect_err("invalid repo id must be rejected");
    assert_eq!(bad_repo_id.kind_label(), "validation_error");

    client.shutdown();
}

// ---- Network self-check and conservative repair -------------------------

#[test]
fn network_health_diagnose_and_scope_shapes() {
    let (client, _events) = BackendClient::spawn(mock_config()).expect("spawn mock");

    let all = client.network_diagnose(None).expect("diagnose all");
    assert_eq!(all.overall, "ok");
    assert_eq!(all.scope, "all");
    assert!(!all.repairable);
    assert!(all.available_repairs.is_empty());
    assert_eq!(all.checks.len(), 5);
    let ids: Vec<&str> = all.checks.iter().map(|check| check.id.as_str()).collect();
    assert_eq!(
        ids,
        vec![
            "engine.runtime",
            "tun.ownership",
            "system_proxy.ownership",
            "dns.local_doh",
            "connectivity.loopback",
        ]
    );
    for check in &all.checks {
        assert_eq!(check.status, "ok");
        assert!(!check.title.is_empty());
        assert!(!check.title_en.is_empty());
        assert!(!check.summary.is_empty());
        assert!(!check.summary_en.is_empty());
        assert!(!check.repairable);
        assert!(check.repair_action.is_empty());
    }
    let dns = all
        .checks
        .iter()
        .find(|check| check.id == "dns.local_doh")
        .expect("dns check");
    assert!(
        dns.summary.contains("Chrome")
            || dns.details.iter().any(|line| line.contains("Chrome"))
            || dns.details_en.iter().any(|line| line.contains("Chrome"))
    );

    let local = client
        .network_diagnose(Some("local"))
        .expect("diagnose local");
    assert_eq!(local.scope, "local");
    assert_eq!(local.checks.len(), 4);
    assert!(local
        .checks
        .iter()
        .all(|check| check.id != "connectivity.loopback"));

    let connectivity = client
        .network_diagnose(Some("connectivity"))
        .expect("diagnose connectivity");
    assert_eq!(connectivity.scope, "connectivity");
    assert_eq!(connectivity.checks.len(), 1);
    assert_eq!(connectivity.checks[0].id, "connectivity.loopback");

    assert_eq!(
        linkpilot_ipc::NETWORK_REPAIR_ACTIONS,
        &["tun.cleanup_stale", "system_proxy.restore"]
    );

    // Client-side validation for scope and allowlist/confirmation parity.
    for (label, error) in [
        (
            "bad scope",
            client
                .network_diagnose(Some("tun"))
                .expect_err("scope must be rejected"),
        ),
        (
            "unknown action",
            client
                .network_repair(&["tun.cleanup".into()], true, false)
                .expect_err("unknown action must be rejected"),
        ),
        (
            "blank action",
            client
                .network_repair(&["  ".into()], true, false)
                .expect_err("blank action must be rejected"),
        ),
        (
            "duplicate action",
            client
                .network_repair(
                    &["tun.cleanup_stale".into(), "tun.cleanup_stale".into()],
                    true,
                    false,
                )
                .expect_err("duplicate action must be rejected"),
        ),
        (
            "missing confirm",
            client
                .network_repair(&["tun.cleanup_stale".into()], false, false)
                .expect_err("non-dry-run repair requires confirm"),
        ),
    ] {
        assert_eq!(error.kind_label(), "validation_error", "{label}");
    }

    // Backend-side rejection for raw requests that bypass client validation.
    for (method, params) in [
        ("network.diagnose", json!({"scope": "tun"})),
        ("network.diagnose", json!({"scope": 7})),
        (
            "network.repair",
            json!({"actions": ["unknown"], "confirm": true, "dry_run": true}),
        ),
        (
            "network.repair",
            json!({"actions": ["tun.cleanup_stale", "tun.cleanup_stale"], "confirm": true, "dry_run": true}),
        ),
        (
            "network.repair",
            json!({"actions": [123], "confirm": true, "dry_run": true}),
        ),
        (
            "network.repair",
            json!({"actions": ["tun.cleanup_stale"], "confirm": false, "dry_run": false}),
        ),
    ] {
        let error = client
            .request(method, params, None)
            .expect_err("raw network request must be rejected");
        assert_eq!(error.code(), Some(-32602), "{method}: {error:?}");
        assert_eq!(error.kind(), Some("invalid_params"), "{method}");
    }

    // Dry run defaults to the full allowlist and never mutates the mock.
    let dry = client
        .network_repair(&[], false, true)
        .expect("dry run healthy");
    assert!(dry.ok);
    assert!(dry.dry_run);
    assert!(!dry.confirmed);
    assert!(dry.planned_actions.is_empty());
    assert_eq!(dry.results.len(), 2);
    assert!(dry.results.iter().all(|result| result.status == "skipped"));
    assert_eq!(dry.diagnosis.overall, "ok");
    assert!(dry.audit_logged);

    // A confirmed repair with nothing stale is a safe no-op.
    let noop = client
        .network_repair(&["tun.cleanup_stale".into()], true, false)
        .expect("repair healthy");
    assert!(noop.ok);
    assert!(noop.planned_actions.is_empty());
    assert_eq!(noop.results[0].status, "skipped");
    assert_eq!(noop.diagnosis.overall, "ok");

    client.shutdown();
}

#[test]
fn network_stale_tun_repair_dry_run_confirm_and_idempotency() {
    let (client, _events) =
        BackendClient::spawn(mock_config().env("LINKPILOT_MOCK_NETWORK_SCENARIO", "stale_tun"))
            .expect("spawn stale_tun mock");

    let diagnosis = client.network_diagnose(None).expect("diagnose stale tun");
    assert_eq!(diagnosis.overall, "error");
    assert!(diagnosis.repairable);
    assert_eq!(diagnosis.available_repairs, vec!["tun.cleanup_stale"]);
    let tun = diagnosis
        .checks
        .iter()
        .find(|check| check.id == "tun.ownership")
        .expect("tun check");
    assert_eq!(tun.status, "error");
    assert!(tun.repairable);
    assert_eq!(tun.repair_action, "tun.cleanup_stale");
    let proxy = diagnosis
        .checks
        .iter()
        .find(|check| check.id == "system_proxy.ownership")
        .expect("proxy check");
    assert_eq!(proxy.status, "ok");
    assert!(!proxy.repairable);

    let dry = client
        .network_repair(&["tun.cleanup_stale".into()], false, true)
        .expect("dry run stale tun");
    assert!(dry.ok);
    assert!(dry.dry_run);
    assert!(!dry.confirmed);
    assert_eq!(dry.planned_actions, vec!["tun.cleanup_stale"]);
    assert_eq!(dry.results.len(), 1);
    assert_eq!(dry.results[0].status, "planned");
    assert_eq!(dry.results[0].id, "tun.cleanup_stale");
    assert_eq!(dry.diagnosis.overall, "error");
    assert!(dry.diagnosis.repairable);

    // Dry run must not mutate state: a second diagnosis is still stale.
    let still_stale = client
        .network_diagnose(None)
        .expect("diagnose after dry run");
    assert_eq!(still_stale.overall, "error");
    assert_eq!(still_stale.available_repairs, vec!["tun.cleanup_stale"]);

    let repaired = client
        .network_repair(&["tun.cleanup_stale".into()], true, false)
        .expect("repair stale tun");
    assert!(repaired.ok);
    assert!(!repaired.dry_run);
    assert!(repaired.confirmed);
    assert_eq!(repaired.planned_actions, vec!["tun.cleanup_stale"]);
    assert_eq!(repaired.results.len(), 1);
    assert_eq!(repaired.results[0].status, "completed");
    assert!(repaired.results[0].error.is_empty());
    assert_eq!(repaired.diagnosis.overall, "ok");
    assert!(!repaired.diagnosis.repairable);
    assert!(repaired.audit_logged);
    assert!(repaired.error.is_empty());
    assert!(repaired.error_en.is_empty());

    // Idempotent second repair: nothing planned, safe skip, still healthy.
    let second = client
        .network_repair(&["tun.cleanup_stale".into()], true, false)
        .expect("second repair");
    assert!(second.ok);
    assert!(second.planned_actions.is_empty());
    assert_eq!(second.results[0].status, "skipped");
    assert_eq!(second.diagnosis.overall, "ok");

    let healthy = client.network_diagnose(None).expect("diagnose healthy");
    assert_eq!(healthy.overall, "ok");
    assert!(healthy.available_repairs.is_empty());

    client.shutdown();
}

#[test]
fn network_stale_proxy_repair_cleans_owned_endpoint() {
    let (client, _events) =
        BackendClient::spawn(mock_config().env("LINKPILOT_MOCK_NETWORK_SCENARIO", "stale_proxy"))
            .expect("spawn stale_proxy mock");

    let diagnosis = client.network_diagnose(None).expect("diagnose stale proxy");
    assert_eq!(diagnosis.overall, "error");
    assert!(diagnosis.repairable);
    assert_eq!(diagnosis.available_repairs, vec!["system_proxy.restore"]);
    let proxy = diagnosis
        .checks
        .iter()
        .find(|check| check.id == "system_proxy.ownership")
        .expect("proxy check");
    assert_eq!(proxy.status, "error");
    assert!(proxy.repairable);
    assert_eq!(proxy.repair_action, "system_proxy.restore");

    // Requesting only the unrelated action skips it and leaves the proxy stale.
    let unrelated = client
        .network_repair(&["tun.cleanup_stale".into()], true, false)
        .expect("unrelated repair");
    assert!(unrelated.ok);
    assert!(unrelated.planned_actions.is_empty());
    assert_eq!(unrelated.results[0].status, "skipped");
    assert_eq!(unrelated.diagnosis.overall, "error");

    let repaired = client
        .network_repair(&["system_proxy.restore".into()], true, false)
        .expect("restore stale proxy");
    assert!(repaired.ok);
    assert_eq!(repaired.planned_actions, vec!["system_proxy.restore"]);
    assert_eq!(repaired.results.len(), 1);
    assert_eq!(repaired.results[0].status, "completed");
    assert_eq!(repaired.diagnosis.overall, "ok");
    assert!(repaired.diagnosis.available_repairs.is_empty());

    // Full-allowlist repair is idempotent once the proxy is restored.
    let again = client
        .network_repair(&[], true, false)
        .expect("idempotent repair");
    assert!(again.ok);
    assert!(again.planned_actions.is_empty());
    assert!(again
        .results
        .iter()
        .all(|result| result.status == "skipped"));
    assert_eq!(again.diagnosis.overall, "ok");

    client.shutdown();
}

#[test]
fn network_repair_partial_failure_continues_and_refreshes_diagnosis() {
    let (client, _events) =
        BackendClient::spawn(mock_config().env("LINKPILOT_MOCK_NETWORK_SCENARIO", "failure"))
            .expect("spawn failure mock");

    let diagnosis = client.network_diagnose(None).expect("diagnose failure");
    assert_eq!(diagnosis.overall, "error");
    assert_eq!(
        diagnosis.available_repairs,
        vec!["tun.cleanup_stale", "system_proxy.restore"]
    );

    let result = client
        .network_repair(&[], true, false)
        .expect("partial failure repair");
    assert!(!result.ok);
    assert_eq!(
        result.planned_actions,
        vec!["tun.cleanup_stale", "system_proxy.restore"]
    );
    assert_eq!(result.results.len(), 2);
    assert_eq!(result.results[0].id, "tun.cleanup_stale");
    assert_eq!(result.results[0].status, "failed");
    assert!(!result.results[0].error.is_empty());
    assert_eq!(result.results[1].id, "system_proxy.restore");
    assert_eq!(result.results[1].status, "completed");
    assert!(result.error.contains("tun.cleanup_stale"));
    assert!(result.error_en.contains("tun.cleanup_stale"));
    assert!(result.audit_logged);

    // The refreshed diagnosis keeps the failed TUN stale but reports the
    // successful proxy restore.
    assert_eq!(result.diagnosis.overall, "error");
    assert_eq!(
        result.diagnosis.available_repairs,
        vec!["tun.cleanup_stale"]
    );
    let proxy = result
        .diagnosis
        .checks
        .iter()
        .find(|check| check.id == "system_proxy.ownership")
        .expect("proxy check");
    assert_eq!(proxy.status, "ok");

    // Retrying the failing action reports failure again; fixing only the
    // healthy action is a safe no-op.
    let retry = client
        .network_repair(&["tun.cleanup_stale".into()], true, false)
        .expect("retry failed tun repair");
    assert!(!retry.ok);
    assert_eq!(retry.results[0].status, "failed");
    assert_eq!(retry.diagnosis.overall, "error");

    let proxy_only = client
        .network_repair(&["system_proxy.restore".into()], true, false)
        .expect("proxy already restored");
    assert!(proxy_only.ok);
    assert!(proxy_only.planned_actions.is_empty());
    assert_eq!(proxy_only.results[0].status, "skipped");
    assert_eq!(proxy_only.diagnosis.overall, "error");

    client.shutdown();
}
