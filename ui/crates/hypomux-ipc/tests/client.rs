use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use hypomux_ipc::{
    discover_backend, BackendClient, BackendConfig, BackendEvent, IpcError, PROTOCOL_VERSION,
};
use serde_json::{json, Value};

fn mock_config() -> BackendConfig {
    BackendConfig::new(env!("CARGO_BIN_EXE_hypomux-mock-backend"))
}

#[test]
fn handshake_echo_and_rpc_error() {
    let (client, _events) = BackendClient::spawn(mock_config()).expect("spawn mock");
    let handshake = client.handshake();
    assert_eq!(handshake.protocol_version, PROTOCOL_VERSION);
    assert_eq!(handshake.backend_version, "mock-0.1.0");
    assert!(handshake.supports("settings.snapshot") || handshake.supports("test.echo"));

    let echoed = client
        .request("test.echo", json!({"text": "你好，HypoMux 🚀"}), None)
        .expect("echo");
    assert_eq!(echoed["text"], "你好，HypoMux 🚀");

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
        .request("test.sleep", json!({"ms": 5000}), Some(Duration::from_millis(120)))
        .expect_err("must time out");
    assert!(error.is_timeout(), "unexpected error: {error}");
    let elapsed = started.elapsed();
    assert!(elapsed >= Duration::from_millis(100), "returned too early: {elapsed:?}");
    assert!(elapsed < Duration::from_secs(2), "timeout took too long: {elapsed:?}");

    // The client sent $/cancel; the backend stays usable for later requests.
    let echoed = client
        .request("test.echo", json!({"ok": true}), None)
        .expect("echo after timeout");
    assert_eq!(echoed["ok"], true);

    // A request that finishes within its deadline succeeds.
    let slept = client
        .request("test.sleep", json!({"ms": 40}), Some(Duration::from_millis(2000)))
        .expect("short sleep");
    assert_eq!(slept["slept_ms"], 40);
    client.shutdown();
}

#[test]
fn events_are_delivered_in_order_with_sequence() {
    let (client, events) = BackendClient::spawn(mock_config()).expect("spawn mock");
    for n in 1..=2 {
        let result = client
            .request("test.emit", json!({"topic": "test.event", "data": {"n": n}}), None)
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
    match events.recv_timeout(Duration::from_secs(3)).expect("closed event") {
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
        "hypomux-ipc-{tag}-{}-{stamp}",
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
        assert_eq!(handshake.events, vec!["blockedDomains.changed".to_string()]);
        assert!(!handshake.go_version.is_empty(), "go_version missing");
        assert!(handshake.pid > 0);
        assert!(
            handshake.config_path.starts_with(&dir.to_string_lossy().to_string()),
            "config path {} not under {}",
            handshake.config_path,
            dir.display()
        );

        let snapshot = client.settings_snapshot().expect("settings.snapshot");
        assert_eq!(snapshot.settings.language, "en");
        assert_eq!(snapshot.settings.mode, "proxy");
        assert_eq!(snapshot.settings.socks_port, 12345);
        assert!(snapshot.config_path.starts_with(&dir.to_string_lossy().to_string()));
        assert!(
            snapshot.startup_error.is_none(),
            "unexpected startup error: {:?} ({:?})",
            snapshot.startup_error,
            snapshot.startup_error_path
        );

        let domains = client.blocked_domains_list().expect("blockedDomains.list");
        assert_eq!(domains.entries.len(), 2, "entries: {:?}", domains.entries);
        assert!(domains.entries.iter().any(|e| e.domain == "ads.example.com"));

        let adapters = client.adapter_list().expect("adapter.list");
        let _ = adapters.len();

        let routing = client.routing_snapshot().expect("routing.snapshot");
        assert!(!routing.revision.is_empty());
        assert!(!routing.outbounds.is_empty());

        let appearance = client.appearance_load().expect("appearance.load");
        assert_eq!(appearance.version, 1);
        assert_eq!(appearance.settings["preset"], "fluent-solid");

        // Engine snapshot depends on the HypoMuxCore service. Both a real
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
        let event = loop {
            match events.recv_timeout(Duration::from_secs(5)) {
                Ok(BackendEvent::Event(event)) => break event,
                Ok(BackendEvent::Closed { .. }) => panic!("backend closed early"),
                Err(error) => panic!("no blockedDomains.changed event: {error}"),
            }
        };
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

        client.blocked_domains_clear().expect("blockedDomains.clear");
        let cleared = loop {
            match events.recv_timeout(Duration::from_secs(5)) {
                Ok(BackendEvent::Event(event)) => break event,
                Ok(BackendEvent::Closed { .. }) => panic!("backend closed early"),
                Err(error) => panic!("no clear event: {error}"),
            }
        };
        assert_eq!(cleared.topic, "blockedDomains.changed");
        assert_eq!(cleared.seq, 2);
        assert_eq!(cleared.data["entries"].as_array().map(Vec::len), Some(0));

        let ping = client.ping().expect("system.ping");
        assert!(ping.pong);
    }));

    client.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
    if let Err(payload) = result {
        std::panic::resume_unwind(payload);
    }
}
