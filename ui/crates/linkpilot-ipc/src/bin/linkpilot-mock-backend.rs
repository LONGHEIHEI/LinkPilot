//! A tiny in-repo mock of the LinkPilot JSON-RPC/JSONL backend.
//!
//! Integration tests spawn this binary to exercise the client's timeout,
//! cancellation, event, error and crash handling without depending on the
//! real Go services. It is NOT shipped with the UI.

#![recursion_limit = "256"]

use std::collections::HashMap;
use std::io::{self, BufRead, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use serde_json::{json, Value};

type CancelFlag = Arc<(Mutex<bool>, Condvar)>;

#[derive(Default)]
struct State {
    handshaked: Mutex<bool>,
    auto_events_started: Mutex<bool>,
    seq: AtomicU64,
    cancels: Mutex<HashMap<u64, CancelFlag>>,
    scheduling: Mutex<MockScheduling>,
    scheduling_save_calls: AtomicU64,
}

struct MockScheduling {
    mode: String,
    strategy: String,
    weighted: bool,
    adapters: Vec<Value>,
}

impl Default for MockScheduling {
    fn default() -> Self {
        Self {
            // Keep the legacy default mode so existing engine/stop assertions
            // stay unchanged until a scheduling save actually persists a mode.
            mode: "rule".into(),
            strategy: "round-robin".into(),
            weighted: false,
            adapters: mock_adapters(),
        }
    }
}

fn valid_scheduling_strategy(raw: &str) -> Option<&'static str> {
    match raw.trim() {
        "" => Some("round-robin"),
        "round-robin" => Some("round-robin"),
        "weighted" => Some("weighted"),
        "adaptive-throughput" => Some("adaptive-throughput"),
        "latency-first" => Some("latency-first"),
        _ => None,
    }
}

fn valid_scheduling_mode(raw: &str) -> Option<&'static str> {
    match raw.trim() {
        "proxy" => Some("proxy"),
        "tun" => Some("tun"),
        _ => None,
    }
}

fn validate_scheduling_adapters(adapters: &[Value]) -> bool {
    if adapters.is_empty() {
        return false;
    }
    let mut selected = 0;
    for adapter in adapters {
        let Some(id) = adapter.get("id").and_then(Value::as_str) else {
            return false;
        };
        if id.trim().is_empty() {
            return false;
        }
        let weight = adapter.get("weight").and_then(Value::as_i64);
        if !matches!(weight, Some(1..=100)) {
            return false;
        }
        match adapter.get("selected").and_then(Value::as_bool) {
            Some(true) => selected += 1,
            Some(false) => {}
            None => return false,
        }
    }
    selected > 0
}

impl State {
    fn cancel(&self, id: u64) {
        if let Some(flag) = self.cancels.lock().unwrap().get(&id).cloned() {
            let (lock, condvar) = &*flag;
            *lock.lock().unwrap() = true;
            condvar.notify_all();
        }
    }
}

fn write_json(out: &Arc<Mutex<io::Stdout>>, value: Value) {
    let mut guard = out.lock().unwrap();
    let _ = serde_json::to_writer(&mut *guard, &value);
    let _ = guard.write_all(b"\n");
    let _ = guard.flush();
}

fn error(out: &Arc<Mutex<io::Stdout>>, id: Value, code: i32, kind: &str, message: &str) {
    write_json(
        out,
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {
                "code": code,
                "message": message,
                "data": {"kind": kind}
            }
        }),
    );
}

fn result(out: &Arc<Mutex<io::Stdout>>, id: Value, value: Value) {
    write_json(out, json!({"jsonrpc": "2.0", "id": id, "result": value}));
}

fn invalid(out: &Arc<Mutex<io::Stdout>>, id: Value, message: &str) {
    error(out, id, -32602, "invalid_params", message);
}

fn truthy_env(name: &str) -> bool {
    matches!(
        std::env::var(name)
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
            .as_str(),
        "1" | "true" | "yes" | "on"
    )
}

fn emit_event(
    out: &Arc<Mutex<io::Stdout>>,
    state: &Arc<State>,
    topic: &str,
    data: Value,
    at: &str,
) {
    let seq = state.seq.fetch_add(1, Ordering::SeqCst) + 1;
    write_json(
        out,
        json!({
            "jsonrpc": "2.0",
            "method": "event",
            "params": {
                "topic": topic,
                "seq": seq,
                "data": data,
                "emitted_at": at
            }
        }),
    );
}

/// Opt-in diagnostics event burst for isolated UI previews. Set
/// `LINKPILOT_MOCK_AUTO_EVENTS=1` to emit mixed `logs.entry`, state-change and
/// internal `logs.changed` notifications after the handshake completes.
fn emit_auto_events(out: Arc<Mutex<io::Stdout>>, state: Arc<State>) {
    let samples: [(&str, &str, &str, &str); 20] = [
        (
            "info",
            "engine",
            "started",
            "engine.started mode=proxy effective_dns_policy=fakeip",
        ),
        (
            "success",
            "engine",
            "ready",
            "sing-box core ready on mixed listener 127.0.0.1:7890",
        ),
        (
            "info",
            "engine_start",
            "adapter_selected",
            "adapter=Ethernet source_bind=192.0.2.10",
        ),
        (
            "warn",
            "tun_preflight",
            "admin_required",
            "TUN preflight requires elevated privileges",
        ),
        (
            "info",
            "diagnostics",
            "run_started",
            "diagnostics started: dns, adapter, tun, wfp",
        ),
        (
            "success",
            "diagnostics",
            "dns_ok",
            "DNS resolution policy doh verified upstream=223.5.5.5",
        ),
        (
            "info",
            "adapter_diagnostic",
            "probe_started",
            "probing adapter Ethernet IPv4/IPv6",
        ),
        (
            "warn",
            "dns_cache",
            "cache_miss",
            "dns cache miss for example.com, forwarding to upstream",
        ),
        (
            "error",
            "engine",
            "connect_failed",
            "upstream connect timeout after 5000ms",
        ),
        (
            "info",
            "system_proxy",
            "snapshot_read",
            "system proxy snapshot: direct (no proxy configured)",
        ),
        (
            "success",
            "wfp_compatibility",
            "check_ok",
            "WFP compatibility check passed",
        ),
        (
            "info",
            "routing",
            "rule_matched",
            "routing rule matched: suffix example.com -> proxy",
        ),
        (
            "warn",
            "tun_connectivity",
            "watchdog_retry",
            "TUN connectivity probe timed out, retry 1/3",
        ),
        (
            "info",
            "engine",
            "connections_sampled",
            "active connections=12 bytes_down=1048576",
        ),
        (
            "success",
            "rulessets",
            "loaded",
            "rule sets loaded: 3 enabled, 1 disabled",
        ),
        (
            "info",
            "settings",
            "saved",
            "settings snapshot saved hot_applied=true",
        ),
        (
            "warn",
            "dns_compatibility",
            "fallback_applied",
            "upstream fallback to 8.8.8.8 for blocked DoH",
        ),
        (
            "info",
            "blockeddomains",
            "added",
            "blocked domain added tracker.example.net",
        ),
        (
            "error",
            "diagnostics",
            "run_failed",
            "adapter probe failed: timeout on Ethernet",
        ),
        (
            "success",
            "updater",
            "checked",
            "update check completed: up to date",
        ),
    ];
    for index in 0..48usize {
        let (level, source, event, message) = samples[index % samples.len()];
        let at = format!("2026-12-23T18:{:02}:{:02}Z", 10 + index / 60, index % 60);
        emit_event(
            &out,
            &state,
            "logs.entry",
            json!({
                "time": at,
                "level": level,
                "source": source,
                "event": event,
                "message": format!("{} (#{})", message, index + 1)
            }),
            &at,
        );
        if index.is_multiple_of(4) {
            emit_event(
                &out,
                &state,
                "logs.changed",
                json!({"exists": true, "size": 2048 + index * 64, "modified_at": at}),
                &at,
            );
        }
        if index.is_multiple_of(5) && index / 5 < 10 {
            let (topic, data) = match index / 5 {
                0 => ("engine.status", json!({"phase": "running", "mode": "rule"})),
                1 => (
                    "diagnostics.progress",
                    json!({"state": "running", "completed": 1, "total": 4}),
                ),
                2 => (
                    "diagnostics.result",
                    json!({"state": "error", "completed": 4, "total": 4, "error": "probe timeout"}),
                ),
                3 => (
                    "updater.progress",
                    json!({"state": "downloaded", "downloaded": 1024, "total": 1024}),
                ),
                4 => (
                    "test.event",
                    json!({"state": "warning", "message": "mock notice"}),
                ),
                5 => ("engine.status", json!({"phase": "running", "mode": "tun"})),
                6 => (
                    "diagnostics.progress",
                    json!({"state": "running", "completed": 2, "total": 4}),
                ),
                7 => (
                    "diagnostics.result",
                    json!({"state": "success", "completed": 4, "total": 4}),
                ),
                8 => (
                    "updater.progress",
                    json!({"state": "downloading", "downloaded": 512, "total": 2048}),
                ),
                _ => (
                    "test.event",
                    json!({"state": "success", "message": "mock ready"}),
                ),
            };
            emit_event(&out, &state, topic, data, &at);
        }
        std::thread::sleep(Duration::from_millis(35));
    }
}

fn path_ok(value: Option<&Value>) -> bool {
    match value.and_then(Value::as_str).map(str::trim) {
        Some(path) => !path.is_empty() && path.len() <= 4096 && !path.contains('\0'),
        None => false,
    }
}

fn field_ok(params: &Value, name: &str) -> bool {
    params
        .get(name)
        .and_then(Value::as_str)
        .map(|value| !value.trim().is_empty())
        .unwrap_or(false)
}

fn unix_now_seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|value| value.as_secs() as i64)
        .unwrap_or(0)
}

/// Civil UTC timestamp from Unix seconds so mock fixtures stay relative to the
/// current time in isolated previews and tests without extra dependencies.
fn format_rfc3339_utc(unix_seconds: i64) -> String {
    let days = unix_seconds.div_euclid(86_400);
    let secs = unix_seconds.rem_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    let year = year + if month <= 2 { 1 } else { 0 };
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        secs / 3600,
        (secs % 3600) / 60,
        secs % 60
    )
}

fn rfc3339_ago(now: i64, seconds_ago: i64) -> String {
    format_rfc3339_utc(now - seconds_ago.max(0))
}

fn mock_adapters() -> Vec<Value> {
    vec![
        json!({
            "id": "Ethernet",
            "name": "Ethernet",
            "description": "Intel(R) Ethernet Controller",
            "address": "192.0.2.10",
            "prefix_length": 24,
            "ipv4_addresses": ["192.0.2.10"],
            "ipv6_addresses": ["2001:db8::10"],
            "if_index": 7,
            "gateway": "192.0.2.1",
            "dns_servers": ["192.0.2.53"],
            "metric": 25,
            "automatic_metric": true,
            "selected": true,
            "weight": 3,
            "kind": "ethernet",
            "operational": true
        }),
        json!({
            "id": "Wi-Fi",
            "name": "Wi-Fi",
            "description": "Wi-Fi 6 AX201",
            "address": "198.51.100.24",
            "prefix_length": 24,
            "ipv4_addresses": ["198.51.100.24"],
            "ipv6_addresses": ["2001:db8::24"],
            "if_index": 12,
            "gateway": "198.51.100.1",
            "dns_servers": ["198.51.100.53"],
            "metric": 35,
            "automatic_metric": true,
            "selected": true,
            "weight": 2,
            "kind": "wifi",
            "operational": true
        }),
    ]
}

fn mock_settings_snapshot(state: &State) -> Value {
    let scheduling = state.scheduling.lock().unwrap();
    let selected: Vec<Value> = scheduling
        .adapters
        .iter()
        .filter(|adapter| adapter["selected"].as_bool().unwrap_or(false))
        .filter_map(|adapter| adapter.get("id").cloned())
        .collect();
    let mut weights = serde_json::Map::new();
    for adapter in &scheduling.adapters {
        if let (Some(id), Some(weight)) = (
            adapter.get("id").and_then(Value::as_str),
            adapter.get("weight").and_then(Value::as_i64),
        ) {
            weights.insert(id.to_string(), json!(weight));
        }
    }
    json!({
        "config_path": "/mock/settings.json",
        "settings": {
            "language": "en",
            "mode": scheduling.mode,
            "strategy": scheduling.strategy,
            "weighted": scheduling.weighted,
            "selected_adapter_ids": selected,
            "adapter_weights": weights,
            "socks_port": 7890,
            "http_port": 7891,
            "dns_mode": "fakeip",
            "dns_domain_rules": [],
            "dns_hosts": [],
            "dns_rewrites": []
        },
        "hot_applied": false,
        "restart_required": false,
        "applied_fields": []
    })
}

fn engine_snapshot(state: &State) -> Value {
    let scheduling = state.scheduling.lock().unwrap();
    let now = unix_now_seconds();
    json!({
        "phase": "running",
        "mode": scheduling.mode,
        "strategy": scheduling.strategy,
        "weighted": scheduling.weighted,
        "core_connected": true,
        "core_elevated": false,
        "download_bps": 4096.0,
        "upload_bps": 1024.0,
        "connections": 1,
        "session_bytes": 5120,
        "adapters": [
            {
                "id": "Ethernet",
                "download_bps": 4096.0,
                "upload_bps": 1024.0,
                "rate_available": true,
                "connections": 1,
                "bytes_down": 3072,
                "bytes_up": 768,
                "health_state": "healthy",
                "ipv4_health": {
                    "state": "healthy",
                    "successes": 12,
                    "failures": 0,
                    "consecutive_failures": 0
                },
                "ipv6_health": {
                    "state": "healthy",
                    "successes": 4,
                    "failures": 0,
                    "consecutive_failures": 0
                }
            },
            {
                "id": "Wi-Fi",
                "download_bps": 0.0,
                "upload_bps": 0.0,
                "rate_available": true,
                "connections": 0,
                "bytes_down": 2048,
                "bytes_up": 256,
                "health_state": "healthy",
                "ipv4_health": {
                    "state": "healthy",
                    "successes": 12,
                    "failures": 0,
                    "consecutive_failures": 0
                },
                "ipv6_health": {
                    "state": "healthy",
                    "successes": 4,
                    "failures": 0,
                    "consecutive_failures": 0
                }
            }
        ],
        "rate_history": [
            {"at": rfc3339_ago(now, 2), "download_bps": 2048.0, "upload_bps": 512.0},
            {"at": rfc3339_ago(now, 1), "download_bps": 4096.0, "upload_bps": 1024.0}
        ],
        "sampled_at": format_rfc3339_utc(now)
    })
}

fn routing_snapshot(params: &Value) -> Value {
    let rules = params.get("rules").cloned().unwrap_or_else(|| json!([]));
    let order = params
        .get("order")
        .cloned()
        .unwrap_or_else(|| json!(["process", "domain", "ip"]));
    json!({
        "revision": "mock-rev-1",
        "match_order": order,
        "rules": rules,
        "outbounds": [{"id": "direct", "label": "Direct"}, {"id": "proxy", "label": "Proxy"}],
        "restart_required": false
    })
}

/// Deterministic `dns.status` fixture. `LINKPILOT_MOCK_DNS_STATUS` selects
/// `stopped`, `empty`, or `error`; the default running snapshot stays coherent
/// with the mock `dns.records` history (5 queries, 1 cached, 1 failure, 1
/// cache entry, 1 automatic fallback).
fn mock_dns_status() -> Result<Value, (i32, &'static str, &'static str)> {
    let scenario = std::env::var("LINKPILOT_MOCK_DNS_STATUS")
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let sampled_at = format_rfc3339_utc(unix_now_seconds());
    match scenario.as_str() {
        "error" => Err((-32011, "service_error", "mock DNS status failure")),
        "stopped" => Ok(json!({
            "phase": "stopped",
            "mode": "rule",
            "sampled_at": sampled_at,
            "status": Value::Null
        })),
        "empty" => Ok(json!({
            "phase": "running",
            "mode": "rule",
            "sampled_at": sampled_at,
            "status": {
                "policy": "auto",
                "strict": false,
                "legacy_servers": [],
                "doh_endpoints": [],
                "dot_endpoints": [],
                "cache_entries": 0,
                "inflight": 0,
                "queries": 0,
                "cache_hits": 0,
                "doh_successes": 0,
                "doh_failures": 0,
                "dot_successes": 0,
                "dot_failures": 0,
                "legacy_successes": 0,
                "legacy_failures": 0,
                "automatic_fallbacks": 0
            }
        })),
        _ => Ok(json!({
            "phase": "running",
            "mode": "rule",
            "sampled_at": sampled_at,
            "status": {
                "policy": "auto",
                "strict": false,
                "legacy_servers": ["223.5.5.5", "119.29.29.29"],
                "doh_endpoints": [
                    {"ip": "223.5.5.5", "host": "dns.alidns.com", "path": "/dns-query", "port": 443},
                    {"ip": "223.6.6.6", "host": "dns.alidns.com", "path": "/dns-query", "port": 443},
                    {"ip": "8.8.8.8", "host": "dns.google", "path": "/dns-query", "port": 443}
                ],
                "dot_endpoints": [
                    {"ip": "223.5.5.5", "host": "dns.alidns.com", "path": "", "port": 853}
                ],
                "cache_entries": 1,
                "inflight": 0,
                "queries": 5,
                "cache_hits": 1,
                "doh_successes": 2,
                "doh_failures": 1,
                "dot_successes": 1,
                "dot_failures": 0,
                "legacy_successes": 1,
                "legacy_failures": 0,
                "automatic_fallbacks": 1
            }
        })),
    }
}

fn phase1_result(
    state: &State,
    method: &str,
    params: &Value,
) -> Result<Value, (i32, &'static str, &'static str)> {
    let bad = (-32602, "invalid_params", "invalid params");
    let service = (-32011, "service_error", "mock service failure");
    let _ = service;
    match method {
        "settings.snapshot" => Ok(mock_settings_snapshot(state)),
        "settings.update" => {
            let fields = params
                .get("fields")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if fields.is_empty() {
                return Err(bad);
            }
            let mut settings = params.get("settings").cloned().unwrap_or_else(|| json!({}));
            if let Some(map) = settings.as_object_mut() {
                map.insert("language".into(), json!("en"));
                map.entry("dns_mode".to_string())
                    .or_insert_with(|| json!("fakeip"));
                map.entry("dns_domain_rules".to_string())
                    .or_insert_with(|| json!([]));
                map.entry("dns_hosts".to_string())
                    .or_insert_with(|| json!([]));
                map.entry("dns_rewrites".to_string())
                    .or_insert_with(|| json!([]));
            }
            Ok(json!({
                "config_path": "/mock/settings.json",
                "settings": settings,
                "hot_applied": false,
                "restart_required": false,
                "applied_fields": fields
            }))
        }
        "settings.setAutostart" | "settings.setAutoStartEngine" | "autostart.set" => {
            if params.get("enabled").and_then(Value::as_bool).is_none() {
                return Err(bad);
            }
            Ok(json!({
                "config_path": "/mock/settings.json",
                "settings": {
                    "language": "en",
                    "mode": "rule",
                    "dns_mode": "fakeip",
                    "dns_domain_rules": [],
                    "autostart": params.get("enabled").and_then(Value::as_bool).unwrap_or(false)
                }
            }))
        }
        "autostart.get" => {
            Ok(json!({"enabled": true, "configured": true, "auto_start_engine": false}))
        }
        "engine.snapshot" | "engine.start" | "engine.stop" | "engine.restart" => {
            Ok(engine_snapshot(state))
        }
        "engine.connections" => {
            let now = unix_now_seconds();
            Ok(json!({
                "phase": "running",
                "mode": "rule",
                "sampled_at": format_rfc3339_utc(now),
                "connections": [{
                    "id": 1,
                    "process": "mock.exe",
                    "protocol": "tcp",
                    "target": "example.com:443",
                    "domain": "example.com",
                    "remote_ip": "203.0.113.7",
                    "remote_port": "443",
                    "adapter": "Ethernet",
                    "outbound": "direct",
                    "rule_attribution": {
                        "matched_by": "rule",
                        "rule_key": "manual:domain:example.com",
                        "rule_index": 1,
                        "match_type": "domain",
                        "value": "example.com",
                        "description": "#1 domain example.com -> direct",
                        "outbound": "direct"
                    },
                    "started_at": rfc3339_ago(now, 45),
                    "bytes_up": 120,
                    "bytes_down": 2048
                }]
            }))
        }
        "engine.trafficStats" => {
            let now = unix_now_seconds();
            Ok(json!({
                "phase": "running",
                "mode": "rule",
                "sampled_at": format_rfc3339_utc(now),
                "engine_started_at": rfc3339_ago(now, 120),
                "rate_history": [
                    {"at": rfc3339_ago(now, 2), "download_bps": 2048.0, "upload_bps": 512.0},
                    {"at": rfc3339_ago(now, 1), "download_bps": 4096.0, "upload_bps": 1024.0}
                ],
                "session": {"download_bytes": 4096, "upload_bytes": 1024, "total_bytes": 5120},
                "today": {"download_bytes": 8192, "upload_bytes": 2048, "total_bytes": 10240},
                "active_connections": 1,
                "top_domains": [{
                    "key": "example.com",
                    "upload_bytes": 120,
                    "download_bytes": 2048,
                    "total_bytes": 2168,
                    "connections": 1
                }],
                "top_processes": [{
                    "key": "mock.exe",
                    "upload_bytes": 120,
                    "download_bytes": 2048,
                    "total_bytes": 2168,
                    "connections": 1
                }],
                "top_outbounds": [{
                    "key": "direct",
                    "upload_bytes": 120,
                    "download_bytes": 2048,
                    "total_bytes": 2168,
                    "connections": 1
                }],
                "top_rules": [{
                    "key": "default",
                    "upload_bytes": 120,
                    "download_bytes": 2048,
                    "total_bytes": 2168,
                    "connections": 1
                }],
                "rule_stats": [{
                    "key": "manual:domain:example.com",
                    "kind": "manual_rule",
                    "rule_index": 1,
                    "match_type": "domain",
                    "value": "example.com",
                    "description": "#1 domain example.com -> direct",
                    "outbound": "direct",
                    "status": "enabled",
                    "session": {"hits": 1, "upload_bytes": 120, "download_bytes": 2048, "total_bytes": 2168},
                    "today": {"hits": 1, "upload_bytes": 120, "download_bytes": 2048, "total_bytes": 2168}
                }, {
                    "key": "rule_set:ads",
                    "kind": "rule_set",
                    "description": "Ads",
                    "outbound": "reject",
                    "rule_set_id": "ads",
                    "rule_set_name": "Ads",
                    "status": "enabled",
                    "session": {"hits": 0, "upload_bytes": 0, "download_bytes": 0, "total_bytes": 0},
                    "today": {"hits": 0, "upload_bytes": 0, "download_bytes": 0, "total_bytes": 0}
                }, {
                    "key": "default",
                    "kind": "default",
                    "outbound": "aggregation",
                    "status": "enabled",
                    "session": {"hits": 0, "upload_bytes": 0, "download_bytes": 0, "total_bytes": 0},
                    "today": {"hits": 0, "upload_bytes": 0, "download_bytes": 0, "total_bytes": 0}
                }],
                "recent_closed": [{
                    "id": 2,
                    "process": "mock.exe",
                    "protocol": "socks5",
                    "client": "127.0.0.1:50000",
                    "target": "example.com:443",
                    "domain": "example.com",
                    "remote_ip": "203.0.113.7",
                    "remote_port": "443",
                    "adapter": "Ethernet",
                    "outbound": "direct",
                    "matched_by": "rule",
                    "matched_rule": "DOMAIN example.com",
                    "rule_attribution": {
                        "matched_by": "rule",
                        "rule_key": "manual:domain:example.com",
                        "rule_index": 1,
                        "match_type": "domain",
                        "value": "example.com",
                        "description": "#1 domain example.com -> direct",
                        "outbound": "direct"
                    },
                    "started_at": rfc3339_ago(now, 60),
                    "ended_at": rfc3339_ago(now, 30),
                    "duration_ms": 30000,
                    "bytes_up": 120,
                    "bytes_down": 2048
                }]
            }))
        }
        "engine.trayStatus" => Ok(json!({"running": true, "mode": "rule"})),
        "engine.hotspot.adapters" => Ok(json!([])),
        "engine.hotspot.status" => Ok(json!({"running": false})),
        "engine.hotspot.preferences" => Ok(json!({})),
        "engine.hotspot.savePreferences" => Ok(json!({"ok": true})),
        "engine.hotspot.sessionConfig" => {
            if !field_ok(params, "session_id") {
                return Err(bad);
            }
            Ok(json!({}))
        }
        "engine.hotspot.start" => Ok(json!({"running": true})),
        "engine.hotspot.stop" => Ok(json!({"running": false})),
        "engine.steamCdn.status" => Ok(json!({"enabled": false})),
        "engine.steamCdn.setEnabled" => Ok(json!({
            "config_path": "/mock/settings.json",
            "settings": {"language": "en", "mode": "rule", "steam_cdn_enabled": params.get("enabled")}
        })),
        "adapter.list" | "adapter.refresh" => {
            let adapters = state.scheduling.lock().unwrap().adapters.clone();
            Ok(json!({"adapters": adapters}))
        }
        "blockedDomains.list" => Ok(json!({"enabled": true, "use_expiry": false, "entries": []})),
        "blockedDomains.add" | "blockedDomains.replaceRuntime" => {
            if method == "blockedDomains.add"
                && (!field_ok(params, "adapter") || !field_ok(params, "domain"))
            {
                return Err(bad);
            }
            Ok(json!({"ok": true}))
        }
        "routing.snapshot" => Ok(routing_snapshot(&json!({}))),
        "routing.save" => {
            let revision_ok = params
                .get("revision")
                .and_then(Value::as_str)
                .map(|rev| rev == "mock-rev-1")
                .unwrap_or(true);
            if !revision_ok {
                return Err((-32011, "service_error", "routing revision conflict"));
            }
            Ok(routing_snapshot(params))
        }
        "routing.validate" => Ok(json!({"valid": true, "errors": []})),
        "routing.testMatch" => {
            let domain = params
                .get("domain")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            let ip = params
                .get("ip")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            let process = params
                .get("process_name")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            let port = params.get("port").and_then(Value::as_i64);
            if domain.is_empty() && ip.is_empty() && process.is_empty() {
                return Err(bad);
            }
            if let Some(port) = port {
                if !(1..=65535).contains(&port) {
                    return Err(bad);
                }
            }
            if !ip.is_empty() && ip.parse::<std::net::IpAddr>().is_err() {
                return Err(bad);
            }
            let port_ignored = port.is_some();
            let lowered = domain.trim_end_matches('.').to_ascii_lowercase();
            let matched = lowered == "example.com" || lowered.ends_with(".example.com");
            if matched {
                Ok(json!({
                    "matched": true,
                    "matched_by": "rule",
                    "outbound": "direct",
                    "default_outbound": "aggregation",
                    "match_order": ["process", "domain", "ip"],
                    "rule_index": 1,
                    "rule": {
                        "match_type": "domain",
                        "value": "example.com",
                        "outbound": "direct"
                    },
                    "reason_code": "manual_rule",
                    "reason": "manual rule #1 matched domain \"example.com\"",
                    "port_ignored": port_ignored,
                    "unavailable_rule_sets": []
                }))
            } else {
                Ok(json!({
                    "matched": false,
                    "matched_by": "default",
                    "outbound": "aggregation",
                    "default_outbound": "aggregation",
                    "match_order": ["process", "domain", "ip"],
                    "reason_code": "default",
                    "reason": "no routing rule or rule set matched; using default outbound \"aggregation\"",
                    "port_ignored": port_ignored,
                    "unavailable_rule_sets": []
                }))
            }
        }
        "routing.listProcesses" => Ok(json!(["mock.exe"])),
        "routing.listProcessChoices" => Ok(json!([{"name": "mock.exe"}])),
        "routing.previewBatch" => {
            let match_type = params
                .get("match_type")
                .and_then(Value::as_str)
                .unwrap_or("process");
            let values = params
                .get("values")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let outbound = params
                .get("outbound")
                .and_then(Value::as_str)
                .unwrap_or("direct");
            let mut items = Vec::new();
            let mut add = 0;
            let mut invalid = 0;
            for value in values {
                let input = value.as_str().unwrap_or("").to_string();
                if input.trim().is_empty() {
                    invalid += 1;
                    items.push(json!({
                        "input": input,
                        "status": "invalid",
                        "rule": {"match_type": match_type, "value": input, "outbound": outbound},
                        "message": "empty value"
                    }));
                } else {
                    add += 1;
                    items.push(json!({
                        "input": input,
                        "status": "add",
                        "rule": {"match_type": match_type, "value": input, "outbound": outbound}
                    }));
                }
            }
            Ok(json!({
                "items": items,
                "add_count": add,
                "duplicate_count": 0,
                "conflict_count": 0,
                "invalid_count": invalid
            }))
        }
        "routing.import" => {
            if !path_ok(params.get("path")) {
                return Err(bad);
            }
            Ok(routing_snapshot(&json!({})))
        }
        "routing.export" => {
            if !path_ok(params.get("path")) {
                return Err(bad);
            }
            Ok(json!({"path": params.get("path").and_then(Value::as_str).unwrap_or("")}))
        }
        "ruleSets.list" | "ruleSets.save" | "ruleSets.update" => {
            if method == "ruleSets.update" && !field_ok(params, "id") {
                return Err(bad);
            }
            Ok(json!([]))
        }
        "ruleSets.entries" => {
            if !field_ok(params, "id") {
                return Err(bad);
            }
            Ok(json!({"entries": [], "total": 0}))
        }
        "diagnostics.latest" => Ok(json!({"state": "idle", "results": []})),
        "diagnostics.run" => {
            Ok(json!({"state": "completed", "target_ip": "223.5.5.5", "results": []}))
        }
        "diagnostics.cancel" => Ok(json!({"state": "idle"})),
        "diagnostics.logs" => Ok(json!({"lines": [], "entries": []})),
        "diagnostics.exportLogs" => {
            if !path_ok(params.get("path")) {
                return Err(bad);
            }
            Ok(json!({"path": params.get("path").and_then(Value::as_str).unwrap_or("")}))
        }
        "diagnostics.openLogDirectory" => Ok(json!({"ok": true})),
        "mtu.current" | "mtu.apply" | "mtu.restore" => {
            if !field_ok(params, "adapter_id") {
                return Err(bad);
            }
            Ok(
                json!({"adapter_id": params.get("adapter_id"), "mtu": 1500, "restored": method == "mtu.restore"}),
            )
        }
        "mtu.detect" => {
            if !field_ok(params, "adapter_id") || !field_ok(params, "target") {
                return Err(bad);
            }
            Ok(
                json!({"adapter_id": params.get("adapter_id"), "target": params.get("target"), "mtu": 1480}),
            )
        }
        "mtu.cancel" => Ok(json!({"ok": true})),
        "tun.preflight" | "tun.latest" => Ok(json!({
            "ready": true,
            "checked_at": format_rfc3339_utc(unix_now_seconds()),
            "selected_adapter_ids": [],
            "host_elevated": true,
            "privilege_broker_available": true,
            "engine_available": true,
            "sing_box_available": true,
            "wfp_ready": true,
            "wfp_detail": "",
            "strict_route_requested": true,
            "effective_strict_route": true,
            "foreign_tun": "",
            "shared_gateway_risks": [],
            "network_risks": [],
            "issues": []
        })),
        "wfp.repair" => Ok(json!({"ok": true, "repaired": true, "detail": "mock repaired"})),
        "dns.clearCache" => Ok(json!({
            "memory_cleared": 3,
            "persistent_cleared": false,
            "persistent_pending": false,
            "tun_running": false
        })),
        "dns.status" => mock_dns_status(),
        "dns.records" => {
            let paged = ["limit", "offset", "query", "record_type", "outcome"]
                .iter()
                .any(|key| params.get(*key).is_some());
            if !paged {
                return Ok(json!({
                    "phase": "running",
                    "mode": "rule",
                    "sampled_at": "2026-01-01T00:00:00Z",
                    "records": [{
                        "id": 1,
                        "timestamp": "2026-01-01T00:00:00Z",
                        "domain": "example.com",
                        "record_type": "A",
                        "address": "203.0.113.7",
                        "addresses": ["203.0.113.7"],
                        "adapter": "Ethernet",
                        "policy": "auto",
                        "transport": "doh",
                        "provider": "AliDNS DoH",
                        "server": "dns.alidns.com@223.5.5.5:443",
                        "doh_path": "/dns-query",
                        "matched_rule": "example.com",
                        "address_family": "prefer_ipv4",
                        "blocked": false,
                        "cached": false,
                        "duration_ms": 12.5,
                        "success": true
                    }]
                }));
            }
            let limit = match params.get("limit") {
                Some(value) => value.as_u64().ok_or(bad)?,
                None => 0,
            };
            if limit > 300 {
                return Err(bad);
            }
            let offset = match params.get("offset") {
                Some(value) => value.as_u64().ok_or(bad)?,
                None => 0,
            };
            let query = params
                .get("query")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            if query.len() > 256 || query.contains('\0') {
                return Err(bad);
            }
            let record_type = params
                .get("record_type")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            if !matches!(record_type.as_str(), "" | "all" | "a" | "aaaa" | "other") {
                return Err(bad);
            }
            let outcome = params
                .get("outcome")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            if !matches!(
                outcome.as_str(),
                "" | "all" | "success" | "cached" | "failed"
            ) {
                return Err(bad);
            }
            let records = vec![
                json!({
                    "id": 5, "timestamp": "2026-01-01T00:00:04Z",
                    "domain": "api.example.com", "record_type": "A",
                    "address": "203.0.113.9", "addresses": ["203.0.113.9"],
                    "transport": "doh", "provider": "AliDNS DoH", "success": true, "cached": true
                }),
                json!({
                    "id": 4, "timestamp": "2026-01-01T00:00:03Z",
                    "domain": "fail.example.com", "record_type": "AAAA",
                    "transport": "doh", "provider": "AliDNS DoH",
                    "success": false, "cached": false, "error": "timeout"
                }),
                json!({
                    "id": 3, "timestamp": "2026-01-01T00:00:02Z",
                    "domain": "example.com", "record_type": "A",
                    "address": "203.0.113.7", "addresses": ["203.0.113.7"],
                    "transport": "doh", "provider": "AliDNS DoH", "success": true, "cached": false
                }),
                json!({
                    "id": 2, "timestamp": "2026-01-01T00:00:01Z",
                    "domain": "mail.test", "record_type": "TXT",
                    "transport": "rule", "provider": "Domain rule",
                    "success": true, "cached": false
                }),
                json!({
                    "id": 1, "timestamp": "2026-01-01T00:00:00Z",
                    "domain": "old.example.com", "record_type": "AAAA",
                    "address": "2001:db8::1", "addresses": ["2001:db8::1"],
                    "transport": "hosts", "provider": "Hosts",
                    "success": true, "cached": false
                }),
            ];
            let total = records.len();
            let filtered: Vec<Value> = records
                .into_iter()
                .filter(|record| {
                    let domain = record["domain"]
                        .as_str()
                        .unwrap_or("")
                        .trim()
                        .to_ascii_lowercase();
                    let rtype = record["record_type"]
                        .as_str()
                        .unwrap_or("")
                        .trim()
                        .to_ascii_uppercase();
                    let success = record["success"].as_bool().unwrap_or(false);
                    let cached = record["cached"].as_bool().unwrap_or(false);
                    let type_ok = match record_type.as_str() {
                        "" | "all" => true,
                        "a" => rtype == "A",
                        "aaaa" => rtype == "AAAA",
                        "other" => rtype != "A" && rtype != "AAAA",
                        _ => false,
                    };
                    let outcome_ok = match outcome.as_str() {
                        "" | "all" => true,
                        "success" => success,
                        "cached" => success && cached,
                        "failed" => !success,
                        _ => false,
                    };
                    (query.is_empty() || domain.contains(&query)) && type_ok && outcome_ok
                })
                .collect();
            let filtered_total = filtered.len();
            let page: Vec<Value> = filtered
                .into_iter()
                .skip(offset as usize)
                .take(if limit == 0 {
                    usize::MAX
                } else {
                    limit as usize
                })
                .collect();
            Ok(json!({
                "phase": "running",
                "mode": "rule",
                "sampled_at": "2026-01-01T00:00:00Z",
                "records": page,
                "total": total,
                "filtered_total": filtered_total,
                "offset": offset,
                "limit": limit
            }))
        }
        "dns.cacheEntries" => Ok(json!({
            "phase": "running",
            "mode": "rule",
            "sampled_at": "2026-01-01T00:00:00Z",
            "total": 1,
            "entries": [{
                "id": "entry-1",
                "domain": "example.com",
                "record_type": "A",
                "address": "203.0.113.7",
                "addresses": ["203.0.113.7"],
                "adapter": "Ethernet",
                "policy": "auto",
                "transport": "doh",
                "provider": "AliDNS DoH",
                "server": "dns.alidns.com@223.5.5.5:443",
                "doh_path": "/dns-query",
                "expires_at": "2026-01-01T00:05:00Z",
                "ttl_seconds": 300
            }]
        })),
        "dns.deleteCacheEntry" => {
            if !field_ok(params, "id") {
                return Err(bad);
            }
            let id = params.get("id").and_then(Value::as_str).unwrap_or("");
            Ok(json!({"deleted": id == "entry-1"}))
        }
        "engine.exportTrafficStats" => {
            let format = params.get("format").and_then(Value::as_str).unwrap_or("");
            let count = params
                .get("rows")
                .and_then(Value::as_array)
                .map(Vec::len)
                .unwrap_or(0);
            if !path_ok(params.get("path")) || (format != "json" && format != "csv") || count > 300
            {
                return Err(bad);
            }
            Ok(json!({"path": params.get("path").and_then(Value::as_str).unwrap_or("")}))
        }
        "dns.exportRecords" => {
            let format = params.get("format").and_then(Value::as_str).unwrap_or("");
            let count = params
                .get("records")
                .and_then(Value::as_array)
                .map(Vec::len)
                .unwrap_or(0);
            if !path_ok(params.get("path")) || (format != "json" && format != "csv") || count > 300
            {
                return Err(bad);
            }
            Ok(json!({"path": params.get("path").and_then(Value::as_str).unwrap_or("")}))
        }
        "dns.clearRecords" => Ok(json!({"cleared_records": 1})),
        "dns.testResolve" => {
            if !field_ok(params, "domain") {
                return Err(bad);
            }
            Ok(json!({
                "engine_running": true,
                "phase": "running",
                "mode": "proxy",
                "success": true,
                "domain": params.get("domain").and_then(Value::as_str).unwrap_or("example.com"),
                "record_type": "A",
                "address": "203.0.113.7",
                "addresses": ["203.0.113.7"],
                "policy": "auto",
                "adapter": "Ethernet",
                "transport": "doh",
                "provider": "AliDNS DoH",
                "server": "dns.alidns.com@223.5.5.5:443",
                "doh_path": "/dns-query",
                "matched_rule": "example.com",
                "address_family": "prefer_ipv4",
                "blocked": false,
                "cached": false,
                "duration_ms": 12.5,
                "recorded": true,
                "record_id": 2
            }))
        }
        "appearance.load" => Ok(json!({"payload": "{}"})),
        "appearance.snapshot" => Ok(json!({"payload": "{\"preset\":\"glass\"}"})),
        "appearance.update" => {
            if !field_ok(params, "payload") {
                return Err(bad);
            }
            Ok(json!({"payload": params.get("payload").cloned().unwrap_or_else(|| json!("{}"))}))
        }
        "appearance.importWallpaper" => {
            if !path_ok(params.get("path")) {
                return Err(bad);
            }
            Ok(json!({"payload": params.get("payload").cloned().unwrap_or_else(|| json!("{}"))}))
        }
        "updater.check" => Ok(json!({
            "available": false,
            "current_version": "0.1.0",
            "latest_version": "0.1.0",
            "release": null
        })),
        "updater.download" => {
            let tag = params
                .pointer("/release/tag_name")
                .and_then(Value::as_str)
                .unwrap_or("");
            if tag.trim().is_empty() {
                return Err(bad);
            }
            Ok(json!({"path": format!("/mock/LinkPilot-{tag}-Setup.exe")}))
        }
        "updater.launchInstaller" => {
            if !path_ok(params.get("path")) {
                return Err(bad);
            }
            Ok(json!({"ok": true}))
        }
        "updater.progress" => Ok(json!({"state": "idle", "percent": 0.0})),
        "host.openDirectory" => {
            let path = params
                .get("path")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            let absolute = path.starts_with('/')
                || path.starts_with('\\')
                || (path.len() >= 3
                    && path.as_bytes()[1] == b':'
                    && (path.as_bytes()[2] == b'\\' || path.as_bytes()[2] == b'/'));
            if !path_ok(params.get("path")) || !absolute {
                return Err(bad);
            }
            Ok(json!({"ok": true}))
        }
        "host.openURL" => {
            let url = params
                .get("url")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            let lower = url.to_ascii_lowercase();
            let scheme_ok = lower.starts_with("http://") || lower.starts_with("https://");
            let authority = url
                .split("://")
                .nth(1)
                .unwrap_or("")
                .split(['/', '?', '#'])
                .next()
                .unwrap_or("");
            if url.is_empty()
                || url.len() > 2048
                || !scheme_ok
                || authority.is_empty()
                || authority.contains('@')
                || url.chars().any(|c| c.is_control() || c.is_whitespace())
            {
                return Err(bad);
            }
            Ok(json!({"ok": true}))
        }
        "host.quit" => Ok(json!({"ok": true})),
        "system.about" => Ok(json!({
            "name": "LinkPilot",
            "version": "0.1.0",
            "backend_version": "mock-0.1.0",
            "protocol_version": 1,
            "website": "https://linkpilot.com",
            "repository": "https://github.com/LONGHEIHEI/LinkPilot",
            "releases": "https://github.com/LONGHEIHEI/LinkPilot/releases/latest",
            "license": "GPL-3.0"
        })),
        "mcp.status" => Ok(json!({
            "enabled": true,
            "url": "http://127.0.0.1:17863/mcp",
            "read_only": true
        })),
        "mcp.enable" => {
            let port = params.get("port").and_then(Value::as_i64).unwrap_or(0);
            if !(0..=65535).contains(&port) {
                return Err(bad);
            }
            let read_only = params
                .get("read_only")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            Ok(json!({
                "status": {
                    "enabled": true,
                    "url": format!("http://127.0.0.1:{}/mcp", if port == 0 { 17863 } else { port }),
                    "read_only": read_only
                },
                "token": "mock-token"
            }))
        }
        "mcp.disable" => Ok(json!({"ok": true})),
        "mcp.pending" => Ok(json!([{
            "id": "pending-1",
            "tool": "set_rule",
            "arguments": "{\"match_type\":\"process\",\"value\":\"mock.exe\",\"outbound\":\"direct\"}",
            "description": "Add a routing rule",
            "at": rfc3339_ago(unix_now_seconds(), 30)
        }])),
        "mcp.decide" => {
            if !field_ok(params, "id") {
                return Err(bad);
            }
            Ok(json!({"ok": true}))
        }
        _ => Err((-32601, "method_not_found", "unknown method")),
    }
}

fn mock_scheduling_delay() {
    if let Ok(raw) = std::env::var("LINKPILOT_MOCK_SAVE_SCHEDULING_DELAY_MS") {
        if let Ok(ms) = raw.trim().parse::<u64>() {
            if ms > 0 {
                std::thread::sleep(Duration::from_millis(ms));
            }
        }
    }
}

fn mock_save_scheduling_failure(state: &State) -> bool {
    let call = state.scheduling_save_calls.fetch_add(1, Ordering::SeqCst);
    truthy_env("LINKPILOT_MOCK_SAVE_SCHEDULING_FAIL")
        || (truthy_env("LINKPILOT_MOCK_SAVE_SCHEDULING_FAIL_ONCE") && call == 0)
}

fn save_scheduling(
    state: &State,
    params: &Value,
) -> Result<(Value, Value), (i32, &'static str, &'static str)> {
    let bad = (-32602, "invalid_params", "invalid params");
    let mode = valid_scheduling_mode(params.get("mode").and_then(Value::as_str).unwrap_or(""))
        .ok_or(bad)?;
    let strategy =
        valid_scheduling_strategy(params.get("strategy").and_then(Value::as_str).unwrap_or(""))
            .ok_or(bad)?;
    let adapters = params
        .get("adapters")
        .and_then(Value::as_array)
        .cloned()
        .ok_or(bad)?;
    if !validate_scheduling_adapters(&adapters) {
        return Err(bad);
    }
    mock_scheduling_delay();
    if mock_save_scheduling_failure(state) {
        return Err((-32011, "service_error", "mock scheduling save failure"));
    }
    {
        let mut scheduling = state.scheduling.lock().unwrap();
        scheduling.mode = mode.to_string();
        scheduling.strategy = strategy.to_string();
        scheduling.weighted = strategy == "weighted";
        scheduling.adapters = adapters.clone();
    }
    let snapshot = mock_settings_snapshot(state);
    Ok((json!({"adapters": adapters}), snapshot))
}

fn save_adapter_selection(
    state: &State,
    params: &Value,
) -> Result<(Value, Value), (i32, &'static str, &'static str)> {
    let bad = (-32602, "invalid_params", "invalid params");
    let mode = valid_scheduling_mode(params.get("mode").and_then(Value::as_str).unwrap_or(""))
        .ok_or(bad)?;
    let adapters = params
        .get("adapters")
        .and_then(Value::as_array)
        .cloned()
        .ok_or(bad)?;
    if !validate_scheduling_adapters(&adapters) {
        return Err(bad);
    }
    let weighted = params
        .get("weighted")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let raw_strategy = params.get("strategy").and_then(Value::as_str).unwrap_or("");
    let strategy = if raw_strategy.trim().is_empty() {
        if weighted {
            "weighted"
        } else {
            "round-robin"
        }
    } else {
        valid_scheduling_strategy(raw_strategy).ok_or(bad)?
    };
    {
        let mut scheduling = state.scheduling.lock().unwrap();
        scheduling.mode = mode.to_string();
        scheduling.strategy = strategy.to_string();
        scheduling.weighted = strategy == "weighted";
        scheduling.adapters = adapters.clone();
    }
    let snapshot = mock_settings_snapshot(state);
    Ok((json!({"adapters": adapters}), snapshot))
}

fn handle(
    state: &Arc<State>,
    out: &Arc<Mutex<io::Stdout>>,
    id: Value,
    method: &str,
    params: Value,
) {
    if method != "system.handshake" && !*state.handshaked.lock().unwrap() {
        error(
            out,
            id,
            -32003,
            "handshake_required",
            "system.handshake must succeed first",
        );
        return;
    }
    match method {
        "system.handshake" => {
            let version = params
                .get("protocol_version")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            if version != 1 {
                error(
                    out,
                    id,
                    -32002,
                    "protocol_mismatch",
                    "unsupported protocol_version",
                );
                return;
            }
            *state.handshaked.lock().unwrap() = true;
            let start_auto = truthy_env("LINKPILOT_MOCK_AUTO_EVENTS") && {
                let mut started = state.auto_events_started.lock().unwrap();
                let was_started = *started;
                *started = true;
                !was_started
            };
            result(
                out,
                id,
                json!({
                    "protocol_version": 1,
                    "backend_version": "mock-0.2.0",
                    "go_version": "mock",
                    "os": std::env::consts::OS,
                    "arch": std::env::consts::ARCH,
                    "pid": std::process::id(),
                    "started_at": "2026-01-01T00:00:00Z",
                    "methods": [
                        "system.handshake", "system.ping", "system.shutdown", "system.about",
                        "test.echo", "test.fail", "test.sleep", "test.emit", "test.crash",
                        "settings.snapshot", "settings.update", "settings.setAutostart",
                        "settings.setAutoStartEngine",
                        "autostart.get", "autostart.set",
                        "engine.snapshot", "engine.start", "engine.stop", "engine.restart", "engine.connections", "engine.trafficStats", "engine.exportTrafficStats",
                        "engine.trayStatus", "engine.saveScheduling",
                        "engine.hotspot.adapters", "engine.hotspot.status", "engine.hotspot.preferences",
                        "engine.hotspot.savePreferences", "engine.hotspot.sessionConfig",
                        "engine.hotspot.start", "engine.hotspot.stop",
                        "engine.steamCdn.status", "engine.steamCdn.setEnabled",
                        "adapter.list", "adapter.refresh", "adapter.saveSelection",
                        "blockedDomains.list", "blockedDomains.add", "blockedDomains.remove",
                        "blockedDomains.clear", "blockedDomains.replaceRuntime",
                        "routing.snapshot", "routing.save", "routing.validate", "routing.testMatch",
                        "routing.listProcesses", "routing.listProcessChoices", "routing.previewBatch",
                        "routing.import", "routing.export",
                        "ruleSets.list", "ruleSets.entries", "ruleSets.save", "ruleSets.update",
                        "diagnostics.latest", "diagnostics.run", "diagnostics.cancel",
                        "diagnostics.logs", "diagnostics.exportLogs", "diagnostics.openLogDirectory",
                        "mtu.current", "mtu.detect", "mtu.cancel", "mtu.apply", "mtu.restore",
                        "tun.preflight", "tun.latest", "dns.clearCache", "dns.cacheEntries", "dns.deleteCacheEntry", "dns.clearRecords", "dns.records", "dns.status", "dns.exportRecords", "dns.testResolve", "wfp.repair",
                        "appearance.load", "appearance.snapshot", "appearance.update",
                        "appearance.importWallpaper",
                        "updater.check", "updater.download", "updater.launchInstaller", "updater.progress",
                        "host.openDirectory", "host.openURL", "host.quit",
                        "mcp.status", "mcp.enable", "mcp.disable", "mcp.pending", "mcp.decide"
                    ],
                    "events": [
                        "engine.status", "blockedDomains.changed", "logs.changed", "logs.entry", "ruleSets.changed",
                        "diagnostics.progress", "diagnostics.result", "updater.progress",
                        "settings.changed", "appearance.changed", "routing.changed",
                        "test.event"
                    ],
                    "config_path": "/mock/settings.json"
                }),
            );
            if start_auto {
                let out = Arc::clone(out);
                let state = Arc::clone(state);
                std::thread::spawn(move || emit_auto_events(out, state));
            }
        }
        "system.ping" => result(
            out,
            id,
            json!({"pong": true, "timestamp": "2026-01-01T00:00:00Z"}),
        ),
        "system.shutdown" => {
            result(out, id, json!({"ok": true}));
            std::process::exit(0);
        }
        "host.quit" => {
            result(out, id, json!({"ok": true}));
            std::process::exit(0);
        }
        "test.echo" => result(out, id, params),
        "test.fail" => error(out, id, -32011, "service_error", "mock failure"),
        "test.invalid" => invalid(out, id, "mock invalid params"),
        "test.emit" => {
            let topic = params
                .get("topic")
                .and_then(Value::as_str)
                .unwrap_or("test.event");
            let data = params.get("data").cloned().unwrap_or(Value::Null);
            let seq = state.seq.fetch_add(1, Ordering::SeqCst) + 1;
            write_json(
                out,
                json!({
                    "jsonrpc": "2.0",
                    "method": "event",
                    "params": {
                        "topic": topic,
                        "seq": seq,
                        "data": data,
                        "emitted_at": "2026-01-01T00:00:00Z"
                    }
                }),
            );
            result(out, id, json!({"emitted": true}));
        }
        "test.sleep" => {
            let ms = params.get("ms").and_then(Value::as_u64).unwrap_or(1000);
            let flag = Arc::new((Mutex::new(false), Condvar::new()));
            if let Some(numeric_id) = id.as_u64() {
                state
                    .cancels
                    .lock()
                    .unwrap()
                    .insert(numeric_id, Arc::clone(&flag));
            }
            let (lock, condvar) = &*flag;
            let mut canceled = lock.lock().unwrap();
            let deadline = std::time::Instant::now() + Duration::from_millis(ms);
            while !*canceled {
                let now = std::time::Instant::now();
                if now >= deadline {
                    break;
                }
                let (guard, _) = condvar.wait_timeout(canceled, deadline - now).unwrap();
                canceled = guard;
            }
            let was_canceled = *canceled;
            drop(canceled);
            if let Some(numeric_id) = id.as_u64() {
                state.cancels.lock().unwrap().remove(&numeric_id);
            }
            if was_canceled {
                error(out, id, -32800, "canceled", "request was canceled");
            } else {
                result(out, id, json!({"slept_ms": ms}));
            }
        }
        "test.crash" => {
            eprintln!("mock: crashing on request");
            std::process::exit(7);
        }
        "engine.saveScheduling" => match save_scheduling(state, &params) {
            Ok((value, snapshot)) => {
                result(out, id, value);
                let at = format_rfc3339_utc(unix_now_seconds());
                emit_event(out, state, "settings.changed", snapshot, &at);
            }
            Err((code, kind, message)) => error(out, id, code, kind, message),
        },
        "adapter.saveSelection" => match save_adapter_selection(state, &params) {
            Ok((value, snapshot)) => {
                result(out, id, value);
                let at = format_rfc3339_utc(unix_now_seconds());
                emit_event(out, state, "settings.changed", snapshot, &at);
            }
            Err((code, kind, message)) => error(out, id, code, kind, message),
        },
        _ => match phase1_result(state, method, &params) {
            Ok(value) => result(out, id, value),
            Err((code, kind, message)) => error(out, id, code, kind, message),
        },
    }
}

fn main() {
    eprintln!(
        "[linkpilot-mock-backend] starting pid={}",
        std::process::id()
    );
    let stdout = Arc::new(Mutex::new(io::stdout()));
    let state = Arc::new(State::default());
    let stdin = io::stdin();
    for line in stdin.lock().lines() {
        let line = match line {
            Ok(line) => line,
            Err(_) => break,
        };
        if line.trim().is_empty() {
            continue;
        }
        let message: Value = match serde_json::from_str(&line) {
            Ok(value) => value,
            Err(_) => {
                write_json(
                    &stdout,
                    json!({
                        "jsonrpc": "2.0",
                        "id": null,
                        "error": {
                            "code": -32700,
                            "message": "invalid JSON",
                            "data": {"kind": "parse_error"}
                        }
                    }),
                );
                continue;
            }
        };
        let method = message
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let id = message.get("id").cloned().unwrap_or(Value::Null);
        if id.is_null() {
            if method == "$/cancel" {
                if let Some(target) = message.pointer("/params/id").and_then(Value::as_u64) {
                    state.cancel(target);
                }
            }
            continue;
        }
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        let state = Arc::clone(&state);
        let stdout = Arc::clone(&stdout);
        std::thread::spawn(move || handle(&state, &stdout, id, &method, params));
    }
    // stdin EOF: exit cleanly.
}
