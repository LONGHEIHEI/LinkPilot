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
    plugins: Mutex<MockPlugins>,
    network: Mutex<MockNetwork>,
}

struct MockNetwork {
    scenario: String,
    stale_tun: bool,
    stale_proxy: bool,
}

impl Default for MockNetwork {
    fn default() -> Self {
        let scenario = std::env::var("LINKPILOT_MOCK_NETWORK_SCENARIO")
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        let (stale_tun, stale_proxy) = match scenario.as_str() {
            "stale_tun" => (true, false),
            "stale_proxy" => (false, true),
            "failure" => (true, true),
            _ => (false, false),
        };
        Self {
            scenario,
            stale_tun,
            stale_proxy,
        }
    }
}

#[derive(Default)]
struct MockPlugins {
    installed: Vec<Value>,
    keys: Vec<Value>,
    logs: HashMap<String, String>,
    config_applied: std::collections::HashSet<String>,
    repositories: Vec<Value>,
    next_repo: u64,
}

const MOCK_PLUGIN_ID: &str = "linkpilot.mock-plugin";
const MOCK_PLUGIN_LATEST_VERSION: &str = "1.1.0";
const MOCK_OFFICIAL_REPO_URL: &str =
    "https://github.com/LONGHEIHEI/LinkPilot/releases/latest/download/linkpilot-plugin-repository.json";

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

fn backup_id_ok(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.len() > 96 {
        return false;
    }
    let Some(rest) = trimmed.strip_prefix("backup-") else {
        return false;
    };
    let bytes = rest.as_bytes();
    match bytes.split_first() {
        Some((first, tail)) => {
            first.is_ascii_alphanumeric()
                && tail
                    .iter()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
        }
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

type MockRoutingError = (i32, &'static str, &'static str);
const MOCK_ROUTING_BAD: MockRoutingError = (-32602, "invalid_params", "invalid params");
type MockRoutingResult = Result<Value, MockRoutingError>;
type MockRoutingConfig<'a> = Result<Option<&'a serde_json::Map<String, Value>>, MockRoutingError>;

fn mock_routing_rule(value: &Value) -> MockRoutingResult {
    let obj = value.as_object().ok_or(MOCK_ROUTING_BAD)?;
    let match_type = obj
        .get("match_type")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let text = obj
        .get("value")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let outbound = obj
        .get("outbound")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if match_type.is_empty() || text.is_empty() || outbound.is_empty() {
        return Err(MOCK_ROUTING_BAD);
    }
    let mut rule = json!({"match_type": match_type, "value": text, "outbound": outbound});
    if let Some(priority) = obj.get("priority").and_then(Value::as_i64) {
        if priority != 0 {
            if !(0..=999).contains(&priority) {
                return Err(MOCK_ROUTING_BAD);
            }
            rule["priority"] = json!(priority);
        }
    }
    if obj
        .get("disabled")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        rule["disabled"] = json!(true);
    }
    Ok(rule)
}

fn mock_saved_routing_rules() -> Vec<Value> {
    vec![json!({
        "id": "saved-example",
        "match_type": "domain",
        "value": "example.com",
        "outbound": "direct"
    })]
}

fn mock_routing_rules_from(
    value: Option<&Value>,
) -> Result<Vec<Value>, (i32, &'static str, &'static str)> {
    match value {
        Some(Value::Array(items)) => items.iter().map(mock_routing_rule).collect(),
        Some(_) => Err(MOCK_ROUTING_BAD),
        None => Ok(mock_saved_routing_rules()),
    }
}

fn mock_strip_rule_id(rule: &Value) -> Value {
    let mut copy = rule.clone();
    if let Some(obj) = copy.as_object_mut() {
        obj.remove("id");
    }
    copy
}

fn mock_rule_match_type(rule: &Value) -> &str {
    rule.get("match_type")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
}

fn mock_rule_text(rule: &Value) -> &str {
    rule.get("value")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
}

fn mock_rule_outbound(rule: &Value) -> &str {
    rule.get("outbound")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
}

fn mock_rule_disabled(rule: &Value) -> bool {
    rule.get("disabled")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

fn mock_canonical_match_type(value: &str) -> Option<&'static str> {
    match value.trim().to_ascii_lowercase().as_str() {
        "process" | "process_name" => Some("process"),
        "domain" | "domain_suffix" => Some("domain"),
        "ip" | "ip_cidr" => Some("ip"),
        _ => None,
    }
}

fn mock_routing_conflicts(rules: &[Value]) -> Vec<Value> {
    let mut conflicts = Vec::new();
    let mut next_id = 1usize;
    for (later_index, later) in rules.iter().enumerate() {
        if mock_rule_disabled(later) {
            continue;
        }
        for (earlier_index, earlier) in rules.iter().enumerate().take(later_index) {
            if mock_rule_disabled(earlier) {
                continue;
            }
            if mock_rule_match_type(earlier) != mock_rule_match_type(later) {
                continue;
            }
            let normalize_text = |rule: &Value| {
                let raw = mock_rule_text(rule);
                if mock_canonical_match_type(mock_rule_match_type(rule)) == Some("domain") {
                    raw.trim_start_matches("*.")
                        .trim_start_matches('.')
                        .trim_end_matches('.')
                        .to_ascii_lowercase()
                } else {
                    raw.to_ascii_lowercase()
                }
            };
            let earlier_norm = normalize_text(earlier);
            let later_norm = normalize_text(later);
            let same_identity = earlier_norm == later_norm;
            let kind;
            let severity;
            let code;
            let resolution;
            if same_identity {
                kind = "duplicate";
                if mock_rule_outbound(earlier) == mock_rule_outbound(later) {
                    severity = "warning";
                    code = "duplicate_same_outbound";
                    resolution = "remove_duplicate";
                } else {
                    severity = "error";
                    code = "duplicate_different_outbound";
                    resolution = "remove_or_match_outbound";
                }
            } else if mock_canonical_match_type(mock_rule_match_type(earlier)) == Some("domain") {
                let contains =
                    later_norm == earlier_norm || later_norm.ends_with(&format!(".{earlier_norm}"));
                if !contains && !(earlier_norm.ends_with(&format!(".{later_norm}"))) {
                    continue;
                }
                if contains && mock_rule_outbound(earlier) != mock_rule_outbound(later) {
                    kind = "shadowed";
                    severity = "error";
                    code = "shadowed_by_earlier";
                    resolution = "remove_or_reorder";
                } else if mock_rule_outbound(earlier) == mock_rule_outbound(later) {
                    kind = "overlap";
                    severity = "info";
                    code = "redundant_same_outbound";
                    resolution = "merge_or_remove";
                } else {
                    kind = "overlap";
                    severity = "warning";
                    code = "overlap_different_outbound";
                    resolution = "reorder_or_narrow";
                }
            } else {
                continue;
            }
            conflicts.push(json!({
                "id": format!("c-mock-{next_id}"),
                "kind": kind,
                "severity": severity,
                "code": code,
                "resolution": resolution,
                "rule_index": later_index + 1,
                "other_rule_index": earlier_index + 1,
                "rule": mock_strip_rule_id(later),
                "other_rule": mock_strip_rule_id(earlier),
                "outbound": mock_rule_outbound(later),
                "other_outbound": mock_rule_outbound(earlier),
            }));
            next_id += 1;
        }
    }
    conflicts
}

fn mock_routing_conflict_counts(conflicts: &[Value]) -> Value {
    let mut errors = 0;
    let mut warnings = 0;
    let mut infos = 0;
    let mut duplicates = 0;
    let mut shadowed = 0;
    let mut overlaps = 0;
    let mut rule_set_overlaps = 0;
    for conflict in conflicts {
        match conflict
            .get("severity")
            .and_then(Value::as_str)
            .unwrap_or("")
        {
            "error" => errors += 1,
            "warning" => warnings += 1,
            "info" => infos += 1,
            _ => {}
        }
        match conflict.get("kind").and_then(Value::as_str).unwrap_or("") {
            "duplicate" => duplicates += 1,
            "shadowed" => shadowed += 1,
            "overlap" => overlaps += 1,
            "rule_set_overlap" => rule_set_overlaps += 1,
            _ => {}
        }
    }
    json!({
        "total": conflicts.len(),
        "error_count": errors,
        "warning_count": warnings,
        "info_count": infos,
        "duplicate_count": duplicates,
        "shadowed_count": shadowed,
        "overlap_count": overlaps,
        "rule_set_overlap_count": rule_set_overlaps,
    })
}

fn mock_routing_config(cfg: Option<&Value>) -> MockRoutingConfig<'_> {
    match cfg {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Object(map)) => Ok(Some(map)),
        Some(_) => Err(MOCK_ROUTING_BAD),
    }
}

fn mock_routing_analyze(params: &Value) -> MockRoutingResult {
    let cfg = mock_routing_config(params.get("config"))?;
    let source = if cfg.is_some() { "draft" } else { "saved" };
    let rules = match cfg.and_then(|map| map.get("rules")) {
        Some(value) => mock_routing_rules_from(Some(value))?,
        None => mock_saved_routing_rules(),
    };
    let match_order = match cfg.and_then(|map| map.get("match_order")) {
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| item.as_str().map(str::to_string))
            .collect::<Option<Vec<_>>>()
            .ok_or(MOCK_ROUTING_BAD)?,
        Some(_) => return Err(MOCK_ROUTING_BAD),
        None => vec!["process".into(), "domain".into(), "ip".into()],
    };
    let default_outbound = match cfg.and_then(|map| map.get("default_outbound")) {
        Some(Value::String(value)) => value.clone(),
        Some(_) => return Err(MOCK_ROUTING_BAD),
        None => "aggregation".into(),
    };
    let conflicts = mock_routing_conflicts(&rules);
    let counts = mock_routing_conflict_counts(&conflicts);
    let mut entries = Vec::with_capacity(rules.len());
    for (index, rule) in rules.iter().enumerate() {
        let conflict_ids: Vec<String> = conflicts
            .iter()
            .filter(|conflict| {
                let rule_index = conflict
                    .get("rule_index")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let other_index = conflict
                    .get("other_rule_index")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                rule_index == (index + 1) as u64 || other_index == (index + 1) as u64
            })
            .filter_map(|conflict| {
                conflict
                    .get("id")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .collect();
        entries.push(json!({
            "index": index + 1,
            "rule": mock_strip_rule_id(rule),
            "priority": rule.get("priority").and_then(Value::as_i64).unwrap_or(0),
            "evaluated": !mock_rule_disabled(rule),
            "conflict_ids": conflict_ids,
        }));
    }
    let mut rule_sets = Vec::new();
    let mut evaluation_order = 1;
    if let Some(Value::Array(sets)) = cfg.and_then(|map| map.get("rule_sets")) {
        for (index, set) in sets.iter().enumerate() {
            let disabled = set
                .get("disabled")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let mut entry = json!({
                "id": set.get("id").and_then(Value::as_str).unwrap_or(""),
                "name": set.get("name").and_then(Value::as_str).unwrap_or(""),
                "outbound": set.get("outbound").and_then(Value::as_str).unwrap_or(""),
                "priority": set.get("priority").and_then(Value::as_i64).unwrap_or(0),
                "evaluated": !disabled,
                "status": if disabled { "disabled" } else if index == 0 { "active" } else { "not_downloaded" },
            });
            if !disabled && index == 0 {
                entry["evaluation_order"] = json!(evaluation_order);
                evaluation_order += 1;
            }
            if disabled {
                entry["disabled"] = json!(true);
            }
            rule_sets.push(entry);
        }
    } else if cfg.and_then(|map| map.get("rule_sets")).is_some() {
        return Err(MOCK_ROUTING_BAD);
    }
    Ok(json!({
        "config_source": source,
        "match_order": match_order,
        "default_outbound": default_outbound,
        "rules": entries,
        "rule_sets": rule_sets,
        "conflicts": conflicts,
        "conflict_counts": counts,
        "conflicts_truncated": false,
    }))
}

fn mock_ip_matches(rule_text: &str, ip: &str) -> bool {
    let Ok(ip) = ip.parse::<std::net::IpAddr>() else {
        return false;
    };
    let ip = match ip {
        std::net::IpAddr::V6(v6) => v6
            .to_ipv4_mapped()
            .map(std::net::IpAddr::V4)
            .unwrap_or(std::net::IpAddr::V6(v6)),
        other => other,
    };
    let (addr, prefix) = match rule_text.split_once('/') {
        Some((addr, prefix)) => (addr, Some(prefix)),
        None => (rule_text, None),
    };
    let Ok(rule_ip) = addr.parse::<std::net::IpAddr>() else {
        return false;
    };
    let rule_ip = match rule_ip {
        std::net::IpAddr::V6(v6) => v6
            .to_ipv4_mapped()
            .map(std::net::IpAddr::V4)
            .unwrap_or(std::net::IpAddr::V6(v6)),
        other => other,
    };
    match (ip, rule_ip) {
        (std::net::IpAddr::V4(ip), std::net::IpAddr::V4(rule_ip)) => match prefix {
            None => ip == rule_ip,
            Some(prefix) => {
                let Ok(prefix) = prefix.parse::<u32>() else {
                    return false;
                };
                if prefix > 32 {
                    return false;
                }
                let mask = if prefix == 0 {
                    0
                } else {
                    u32::MAX << (32 - prefix)
                };
                (u32::from(ip) & mask) == (u32::from(rule_ip) & mask)
            }
        },
        (std::net::IpAddr::V6(ip), std::net::IpAddr::V6(rule_ip)) => match prefix {
            None => ip == rule_ip,
            Some(prefix) => {
                let Ok(prefix) = prefix.parse::<u32>() else {
                    return false;
                };
                if prefix > 128 {
                    return false;
                }
                let mask = if prefix == 0 {
                    0
                } else {
                    u128::MAX << (128 - prefix)
                };
                (u128::from(ip) & mask) == (u128::from(rule_ip) & mask)
            }
        },
        _ => false,
    }
}

fn mock_rule_matches(rule: &Value, domain: &str, ip: &str, process: &str) -> bool {
    let kind = mock_canonical_match_type(mock_rule_match_type(rule)).unwrap_or("");
    let text = mock_rule_text(rule);
    match kind {
        "process" => !process.is_empty() && text.eq_ignore_ascii_case(process),
        "domain" => {
            if domain.is_empty() {
                return false;
            }
            let needle = text
                .trim_start_matches("*.")
                .trim_start_matches('.')
                .trim_end_matches('.')
                .to_ascii_lowercase();
            if needle.is_empty() {
                return false;
            }
            domain == needle || domain.ends_with(&format!(".{needle}"))
        }
        "ip" => !ip.is_empty() && mock_ip_matches(text, ip),
        _ => false,
    }
}

fn mock_routing_simulate(params: &Value) -> MockRoutingResult {
    let cfg = mock_routing_config(params.get("config"))?;
    let source = if cfg.is_some() { "draft" } else { "saved" };
    let input = params
        .get("input")
        .and_then(Value::as_object)
        .ok_or(MOCK_ROUTING_BAD)?;
    let domain_raw = input
        .get("domain")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let ip_raw = input.get("ip").and_then(Value::as_str).unwrap_or("").trim();
    let process_raw = input
        .get("process_name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let explicit_port = match input.get("port") {
        None | Some(Value::Null) => None,
        Some(value) => {
            let port = value.as_u64().ok_or(MOCK_ROUTING_BAD)?;
            if !(1..=65535).contains(&port) {
                return Err(MOCK_ROUTING_BAD);
            }
            Some(port as u16)
        }
    };
    if domain_raw.is_empty() && ip_raw.is_empty() && process_raw.is_empty() {
        return Err(MOCK_ROUTING_BAD);
    }
    let mut domain = String::new();
    let mut ip = String::new();
    let mut process = String::new();
    let mut port = explicit_port;
    if !domain_raw.is_empty() && domain_raw.contains("://") {
        let (scheme, rest) = domain_raw.split_once("://").ok_or(MOCK_ROUTING_BAD)?;
        let scheme = scheme.to_ascii_lowercase();
        if scheme != "http" && scheme != "https" {
            return Err(MOCK_ROUTING_BAD);
        }
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        if authority.is_empty() || authority.contains('@') {
            return Err(MOCK_ROUTING_BAD);
        }
        let (host, url_port) = if let Some(after_bracket) = authority.strip_prefix('[') {
            let (host, tail) = after_bracket.split_once(']').ok_or(MOCK_ROUTING_BAD)?;
            if tail.is_empty() {
                (host, None)
            } else if let Some(port_text) = tail.strip_prefix(':') {
                (host, Some(port_text))
            } else {
                return Err(MOCK_ROUTING_BAD);
            }
        } else if let Some((host, port_text)) = authority.split_once(':') {
            if port_text.contains(':') {
                return Err(MOCK_ROUTING_BAD);
            }
            (host, Some(port_text))
        } else {
            (authority, None)
        };
        if host.is_empty() {
            return Err(MOCK_ROUTING_BAD);
        }
        if let Some(port_text) = url_port {
            let url_port = port_text.parse::<u16>().map_err(|_| MOCK_ROUTING_BAD)?;
            if url_port == 0 {
                return Err(MOCK_ROUTING_BAD);
            }
            if let Some(existing) = port {
                if existing != url_port {
                    return Err(MOCK_ROUTING_BAD);
                }
            } else {
                port = Some(url_port);
            }
        }
        if let Ok(host_ip) = host.parse::<std::net::IpAddr>() {
            if !ip_raw.is_empty() {
                let existing = ip_raw
                    .parse::<std::net::IpAddr>()
                    .map_err(|_| MOCK_ROUTING_BAD)?;
                let same = match (existing, host_ip) {
                    (std::net::IpAddr::V6(v6), std::net::IpAddr::V4(v4)) => {
                        v6.to_ipv4_mapped() == Some(v4)
                    }
                    (std::net::IpAddr::V4(v4), std::net::IpAddr::V6(v6)) => {
                        v6.to_ipv4_mapped() == Some(v4)
                    }
                    (a, b) => a == b,
                };
                if !same {
                    return Err(MOCK_ROUTING_BAD);
                }
                ip = existing.to_string();
            } else {
                ip = host_ip.to_string();
            }
        } else {
            domain = host.trim_end_matches('.').to_ascii_lowercase();
        }
    } else if !domain_raw.is_empty() {
        domain = domain_raw.trim_end_matches('.').to_ascii_lowercase();
    }
    if !ip_raw.is_empty() {
        let parsed = ip_raw
            .parse::<std::net::IpAddr>()
            .map_err(|_| MOCK_ROUTING_BAD)?;
        ip = parsed.to_string();
    }
    if !process_raw.is_empty() {
        if process_raw.len() > 4096
            || process_raw
                .chars()
                .any(|c| (c as u32) < 0x20 || c as u32 == 0x7f)
        {
            return Err(MOCK_ROUTING_BAD);
        }
        let mut name = process_raw;
        if name.contains(['/', '\\']) {
            if name.ends_with('/') || name.ends_with('\\') {
                return Err(MOCK_ROUTING_BAD);
            }
            let index = name
                .char_indices()
                .filter(|(_, c)| *c == '/' || *c == '\\')
                .map(|(index, _)| index)
                .next_back()
                .unwrap_or(0);
            name = &name[index + 1..];
            if name.is_empty() {
                return Err(MOCK_ROUTING_BAD);
            }
        }
        if name.len() > 260 || name.contains(['/', '\\', ':', '\0']) {
            return Err(MOCK_ROUTING_BAD);
        }
        process = name.to_string();
    }
    if domain.is_empty() && ip.is_empty() && process.is_empty() {
        return Err(MOCK_ROUTING_BAD);
    }
    let rules = match cfg.and_then(|map| map.get("rules")) {
        Some(value) => mock_routing_rules_from(Some(value))?,
        None => mock_saved_routing_rules(),
    };
    let default_outbound = match cfg.and_then(|map| map.get("default_outbound")) {
        Some(Value::String(value)) => value.clone(),
        Some(_) => return Err(MOCK_ROUTING_BAD),
        None => "aggregation".into(),
    };
    let match_order = match cfg.and_then(|map| map.get("match_order")) {
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| item.as_str().map(str::to_string))
            .collect::<Option<Vec<_>>>()
            .ok_or(MOCK_ROUTING_BAD)?,
        Some(_) => return Err(MOCK_ROUTING_BAD),
        None => vec!["process".into(), "domain".into(), "ip".into()],
    };
    let mut steps = Vec::new();
    let mut sequence = 0u64;
    if let Some(Value::Array(sets)) = cfg.and_then(|map| map.get("rule_sets")) {
        for set in sets {
            if set
                .get("disabled")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                continue;
            }
            sequence += 1;
            let mut step = json!({
                "sequence": sequence,
                "kind": "rule_set",
                "outcome": "no_match",
                "outbound": set.get("outbound").and_then(Value::as_str).unwrap_or(""),
                "rule_set_id": set.get("id").and_then(Value::as_str).unwrap_or(""),
                "rule_set_name": set.get("name").and_then(Value::as_str).unwrap_or(""),
            });
            if let Some(priority) = set.get("priority").and_then(Value::as_i64) {
                if priority != 0 {
                    step["rule_set_priority"] = json!(priority);
                }
            }
            steps.push(step);
        }
    } else if cfg.and_then(|map| map.get("rule_sets")).is_some() {
        return Err(MOCK_ROUTING_BAD);
    }
    let mut matched_rule: Option<(usize, Value)> = None;
    for (index, rule) in rules.iter().enumerate() {
        if mock_rule_disabled(rule) || !mock_rule_matches(rule, &domain, &ip, &process) {
            continue;
        }
        matched_rule = Some((index, rule.clone()));
        break;
    }
    let port_ignored = port.is_some();
    let (matched, matched_by, outbound, rule_index, rule, reason_code, reason) = match &matched_rule
    {
        Some((index, rule)) => {
            sequence += 1;
            let kind = mock_canonical_match_type(mock_rule_match_type(rule)).unwrap_or("rule");
            steps.push(json!({
                "sequence": sequence,
                "kind": "rule",
                "outcome": "matched",
                "outbound": mock_rule_outbound(rule),
                "rule_index": index + 1,
                "rule": mock_strip_rule_id(rule),
            }));
            (
                true,
                "rule",
                mock_rule_outbound(rule).to_string(),
                Some((index + 1) as u64),
                Some(mock_strip_rule_id(rule)),
                "manual_rule".to_string(),
                format!(
                    "manual rule #{} matched {} \"{}\"",
                    index + 1,
                    kind,
                    mock_rule_text(rule)
                ),
            )
        }
        None => {
            sequence += 1;
            steps.push(json!({
                "sequence": sequence,
                "kind": "default",
                "outcome": "default",
                "outbound": default_outbound,
            }));
            (
                    false,
                    "default",
                    default_outbound.clone(),
                    None,
                    None,
                    "default".to_string(),
                    format!(
                        "no routing rule or rule set matched; using default outbound \"{default_outbound}\""
                    ),
                )
        }
    };
    let mut result = json!({
        "matched": matched,
        "matched_by": matched_by,
        "outbound": outbound,
        "default_outbound": default_outbound,
        "match_order": match_order,
        "reason_code": reason_code,
        "reason": reason,
        "port_ignored": port_ignored,
        "unavailable_rule_sets": [],
        "config_source": source,
        "normalized_input": {
            "domain": domain,
            "ip": ip,
            "process_name": process,
        },
        "steps": steps,
    });
    if let Some(index) = rule_index {
        result["rule_index"] = json!(index);
    }
    if let Some(rule) = rule {
        result["rule"] = rule;
    }
    if let Some(port) = port {
        result["normalized_input"]["port"] = json!(port);
    }
    Ok(result)
}

struct MockDiffSide {
    rules: Vec<Value>,
    match_order: Vec<String>,
    default_outbound: String,
    rule_set_count: usize,
    source: &'static str,
}

fn mock_diff_side(cfg: Option<&Value>) -> Result<MockDiffSide, (i32, &'static str, &'static str)> {
    let map = match cfg {
        None | Some(Value::Null) => {
            return Ok(MockDiffSide {
                rules: mock_saved_routing_rules(),
                match_order: vec!["process".into(), "domain".into(), "ip".into()],
                default_outbound: "aggregation".into(),
                rule_set_count: 0,
                source: "saved",
            });
        }
        Some(Value::Object(map)) => Some(map),
        Some(_) => return Err(MOCK_ROUTING_BAD),
    };
    let explicit = map.is_some_and(|map| {
        map.contains_key("rules")
            || map.contains_key("match_order")
            || map.contains_key("default_outbound")
            || map.contains_key("rule_sets")
    });
    let rules = match map.and_then(|map| map.get("rules")) {
        Some(Value::Array(items)) => {
            let mut out = Vec::with_capacity(items.len());
            let mut seen = std::collections::HashSet::new();
            for item in items {
                let rule = mock_routing_rule(item)?;
                let obj = item.as_object().ok_or(MOCK_ROUTING_BAD)?;
                let id = obj.get("id").and_then(Value::as_str).unwrap_or("");
                if id.len() > 128 || id.chars().any(|c| (c as u32) < 0x20 || c as u32 == 0x7f) {
                    return Err(MOCK_ROUTING_BAD);
                }
                if !id.is_empty() && !seen.insert(id.to_string()) {
                    return Err(MOCK_ROUTING_BAD);
                }
                let mut rule = rule;
                if !id.is_empty() {
                    rule["id"] = json!(id);
                }
                out.push(rule);
            }
            out
        }
        Some(_) => return Err(MOCK_ROUTING_BAD),
        None => mock_saved_routing_rules(),
    };
    let match_order = match map.and_then(|map| map.get("match_order")) {
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| item.as_str().map(str::to_string))
            .collect::<Option<Vec<_>>>()
            .ok_or(MOCK_ROUTING_BAD)?,
        Some(_) => return Err(MOCK_ROUTING_BAD),
        None => vec!["process".into(), "domain".into(), "ip".into()],
    };
    let default_outbound = match map.and_then(|map| map.get("default_outbound")) {
        Some(Value::String(value)) => value.clone(),
        Some(_) => return Err(MOCK_ROUTING_BAD),
        None => "aggregation".into(),
    };
    let rule_set_count = match map.and_then(|map| map.get("rule_sets")) {
        Some(Value::Array(items)) => items.len(),
        Some(_) => return Err(MOCK_ROUTING_BAD),
        None => 0,
    };
    Ok(MockDiffSide {
        rules,
        match_order,
        default_outbound,
        rule_set_count,
        source: if explicit { "draft" } else { "saved" },
    })
}

fn mock_diff_summary(side: &MockDiffSide) -> Value {
    let disabled = side
        .rules
        .iter()
        .filter(|rule| mock_rule_disabled(rule))
        .count();
    json!({
        "rule_count": side.rules.len(),
        "enabled_count": side.rules.len() - disabled,
        "disabled_count": disabled,
        "rule_set_count": side.rule_set_count,
        "match_order": side.match_order,
        "default_outbound": side.default_outbound,
    })
}

fn mock_diff_keyed_rules(rules: &[Value]) -> Vec<(String, usize, Value)> {
    let mut seen_content: HashMap<String, usize> = HashMap::new();
    let mut out = Vec::with_capacity(rules.len());
    for (index, rule) in rules.iter().enumerate() {
        let id = rule.get("id").and_then(Value::as_str).unwrap_or("");
        let key = if !id.is_empty() {
            format!("id:{id}")
        } else {
            let content = format!(
                "content:{}:{}:{}:{}",
                mock_rule_match_type(rule),
                mock_rule_text(rule),
                mock_rule_outbound(rule),
                mock_rule_disabled(rule)
            );
            let count = seen_content.entry(content.clone()).or_insert(0);
            *count += 1;
            format!("{content}#{count}")
        };
        out.push((key, index, rule.clone()));
    }
    out
}

fn mock_rule_changes(before: &Value, after: &Value) -> Vec<&'static str> {
    let mut changes = Vec::new();
    if !mock_rule_match_type(before).eq_ignore_ascii_case(mock_rule_match_type(after)) {
        changes.push("match_type");
    }
    if mock_rule_text(before) != mock_rule_text(after) {
        changes.push("value");
    }
    if mock_rule_outbound(before) != mock_rule_outbound(after) {
        changes.push("outbound");
    }
    if mock_rule_disabled(before) != mock_rule_disabled(after) {
        changes.push("disabled");
    }
    changes
}

fn mock_conflict_signature(conflict: &Value) -> String {
    let code = conflict.get("code").and_then(Value::as_str).unwrap_or("");
    let rule = conflict.get("rule").cloned().unwrap_or(Value::Null);
    let other = conflict.get("other_rule").cloned().unwrap_or(Value::Null);
    format!(
        "{}|{}|{}|{}|{}|{}|{}",
        code,
        mock_rule_match_type(&rule),
        mock_rule_text(&rule),
        mock_rule_outbound(&rule),
        mock_rule_match_type(&other),
        mock_rule_text(&other),
        mock_rule_outbound(&other),
    )
}

fn mock_routing_diff(params: &Value) -> MockRoutingResult {
    let before = mock_diff_side(params.get("before"))?;
    let after_cfg = params.get("after").ok_or(MOCK_ROUTING_BAD)?;
    let after = mock_diff_side(Some(after_cfg))?;
    let before_keyed = mock_diff_keyed_rules(&before.rules);
    let after_keyed = mock_diff_keyed_rules(&after.rules);
    let before_map: HashMap<&str, (usize, &Value)> = before_keyed
        .iter()
        .map(|(key, index, rule)| (key.as_str(), (*index, rule)))
        .collect();
    let after_map: HashMap<&str, (usize, &Value)> = after_keyed
        .iter()
        .map(|(key, index, rule)| (key.as_str(), (*index, rule)))
        .collect();
    let mut changes = Vec::new();
    let mut added = 0;
    let mut modified = 0;
    let mut removed = 0;
    let mut common: Vec<(String, usize, usize)> = Vec::new();
    for (key, after_index, after_rule) in &after_keyed {
        match before_map.get(key.as_str()) {
            Some((before_index, before_rule)) => {
                common.push((key.clone(), *before_index, *after_index));
                let fields = mock_rule_changes(before_rule, after_rule);
                if !fields.is_empty() {
                    modified += 1;
                    changes.push(json!({
                        "status": "modified",
                        "id": before_rule.get("id").and_then(Value::as_str).unwrap_or(""),
                        "before": mock_strip_rule_id(before_rule),
                        "after": mock_strip_rule_id(after_rule),
                        "before_index": before_index + 1,
                        "after_index": after_index + 1,
                        "changes": fields,
                    }));
                }
            }
            None => {
                added += 1;
                changes.push(json!({
                    "status": "added",
                    "id": after_rule.get("id").and_then(Value::as_str).unwrap_or(""),
                    "after": mock_strip_rule_id(after_rule),
                    "after_index": after_index + 1,
                }));
            }
        }
    }
    for (key, before_index, before_rule) in &before_keyed {
        if after_map.contains_key(key.as_str()) {
            continue;
        }
        removed += 1;
        changes.push(json!({
            "status": "removed",
            "id": before_rule.get("id").and_then(Value::as_str).unwrap_or(""),
            "before": mock_strip_rule_id(before_rule),
            "before_index": before_index + 1,
        }));
    }
    // Longest increasing subsequence over common rules in before order keeps
    // the moved list minimal, matching the service's ordering semantics.
    common.sort_by_key(|(_, before_index, _)| *before_index);
    let seq: Vec<usize> = common
        .iter()
        .map(|(_, _, after_index)| *after_index)
        .collect();
    let mut lengths = vec![1usize; seq.len()];
    let mut previous: Vec<Option<usize>> = vec![None; seq.len()];
    for i in 0..seq.len() {
        for j in 0..i {
            if seq[j] < seq[i] && lengths[j] + 1 > lengths[i] {
                lengths[i] = lengths[j] + 1;
                previous[i] = Some(j);
            }
        }
    }
    let mut kept = vec![false; seq.len()];
    if let Some(mut cursor) = (0..seq.len()).max_by_key(|&i| lengths[i]) {
        loop {
            kept[cursor] = true;
            match previous[cursor] {
                Some(prev) => cursor = prev,
                None => break,
            }
        }
    }
    let mut moved = Vec::new();
    for (i, (key, before_index, after_index)) in common.iter().enumerate() {
        if kept[i] {
            continue;
        }
        let before_rule = before_map.get(key.as_str()).map(|(_, rule)| *rule);
        let after_rule = after_map.get(key.as_str()).map(|(_, rule)| *rule);
        if let (Some(before_rule), Some(after_rule)) = (before_rule, after_rule) {
            let fields = mock_rule_changes(before_rule, after_rule);
            let mut entry = json!({
                "id": before_rule.get("id").and_then(Value::as_str).unwrap_or(""),
                "before": mock_strip_rule_id(before_rule),
                "after": mock_strip_rule_id(after_rule),
                "before_index": before_index + 1,
                "after_index": after_index + 1,
            });
            if !fields.is_empty() {
                entry["changes"] = json!(fields);
            }
            moved.push(entry);
        }
    }
    let before_conflicts = mock_routing_conflicts(&before.rules);
    let after_conflicts = mock_routing_conflicts(&after.rules);
    let before_sigs: std::collections::HashSet<String> = before_conflicts
        .iter()
        .map(mock_conflict_signature)
        .collect();
    let after_sigs: std::collections::HashSet<String> = after_conflicts
        .iter()
        .map(mock_conflict_signature)
        .collect();
    let new_conflicts: Vec<Value> = after_conflicts
        .iter()
        .filter(|conflict| !before_sigs.contains(&mock_conflict_signature(conflict)))
        .cloned()
        .collect();
    let resolved_conflicts: Vec<Value> = before_conflicts
        .iter()
        .filter(|conflict| !after_sigs.contains(&mock_conflict_signature(conflict)))
        .cloned()
        .collect();
    let new_count = new_conflicts.len();
    let resolved_count = resolved_conflicts.len();
    let truncated = new_count > 100 || resolved_count > 100;
    let new_conflicts: Vec<Value> = new_conflicts.into_iter().take(100).collect();
    let resolved_conflicts: Vec<Value> = resolved_conflicts.into_iter().take(100).collect();
    let match_order_changed = before.match_order != after.match_order;
    let default_outbound_changed = before.default_outbound != after.default_outbound;
    let reordered = !moved.is_empty();
    let moved_count = moved.len();
    Ok(json!({
        "before_source": before.source,
        "after_source": after.source,
        "before": mock_diff_summary(&before),
        "after": mock_diff_summary(&after),
        "rules": changes,
        "added_count": added,
        "removed_count": removed,
        "modified_count": modified,
        "rules_truncated": false,
        "moved": moved,
        "moved_count": moved_count,
        "moved_truncated": false,
        "reordered": reordered,
        "match_order_changed": match_order_changed,
        "default_outbound_changed": default_outbound_changed,
        "conflicts": {
            "before": mock_routing_conflict_counts(&before_conflicts),
            "after": mock_routing_conflict_counts(&after_conflicts),
            "new_count": new_count,
            "resolved_count": resolved_count,
            "new_conflicts": new_conflicts,
            "resolved_conflicts": resolved_conflicts,
            "truncated": truncated,
        },
    }))
}

const MOCK_NETWORK_ACTIONS: &[&str] = &["tun.cleanup_stale", "system_proxy.restore"];

struct MockNetworkCheck<'a> {
    id: &'a str,
    category: &'a str,
    status: &'a str,
    title: (&'a str, &'a str),
    summary: (&'a str, &'a str),
    details: (Vec<&'a str>, Vec<&'a str>),
    repair_action: &'a str,
}

fn mock_network_check(check: MockNetworkCheck<'_>) -> Value {
    let MockNetworkCheck {
        id,
        category,
        status,
        title: (title, title_en),
        summary: (summary, summary_en),
        details: (details, details_en),
        repair_action,
    } = check;
    let details = details
        .into_iter()
        .map(|line| json!(line))
        .collect::<Vec<_>>();
    let details_en = details_en
        .into_iter()
        .map(|line| json!(line))
        .collect::<Vec<_>>();
    let repairable = !repair_action.is_empty();
    let mut check = json!({
        "id": id,
        "category": category,
        "status": status,
        "title": title,
        "title_en": title_en,
        "summary": summary,
        "summary_en": summary_en,
        "details": details,
        "details_en": details_en,
        "repairable": repairable,
        "duration_ms": 4,
    });
    if repairable {
        check["repair_action"] = json!(repair_action);
    }
    check
}

fn mock_network_diagnosis_value(network: &MockNetwork, scope: &str) -> Value {
    let local = scope == "all" || scope == "local";
    let connectivity = scope == "all" || scope == "connectivity";
    let mut checks = Vec::new();
    if local {
        checks.push(mock_network_check(MockNetworkCheck {
            id: "engine.runtime",
            category: "runtime",
            status: "ok",
            title: ("引擎未运行", "Engine is not running"),
            summary: (
                "引擎未运行，可以检查残留状态",
                "The engine is inactive; stale state can be inspected",
            ),
            details: (vec!["阶段：stopped"], vec!["Phase: stopped"]),
            repair_action: "",
        }));
        if network.stale_tun {
            checks.push(mock_network_check(MockNetworkCheck {
                id: "tun.ownership",
                category: "tun",
                status: "error",
                title: ("TUN 适配器与路由", "TUN adapter and routes"),
                summary: (
                    "检测到残留的 LinkPilot TUN 状态",
                    "Stale LinkPilot TUN state detected",
                ),
                details: (
                    vec!["LinkPilot TUN 适配器：1 个；路由：2 条（活动 1，持久 1）"],
                    vec!["LinkPilot TUN adapters: 1; routes: 2 (active 1, persistent 1)"],
                ),
                repair_action: "tun.cleanup_stale",
            }));
        } else {
            checks.push(mock_network_check(MockNetworkCheck {
                id: "tun.ownership",
                category: "tun",
                status: "ok",
                title: ("TUN 适配器与路由", "TUN adapter and routes"),
                summary: (
                    "未检测到残留的 LinkPilot TUN 状态",
                    "No stale LinkPilot TUN state detected",
                ),
                details: (
                    vec!["未发现 LinkPilot 所有的 TUN 适配器、设备或路由"],
                    vec!["No LinkPilot-owned TUN adapters, devices, or routes were found"],
                ),
                repair_action: "",
            }));
        }
        if network.stale_proxy {
            checks.push(mock_network_check(MockNetworkCheck {
                id: "system_proxy.ownership",
                category: "proxy",
                status: "error",
                title: ("系统代理归属", "System proxy ownership"),
                summary: (
                    "检测到残留的 LinkPilot 系统代理",
                    "Stale LinkPilot system proxy detected",
                ),
                details: (
                    vec!["系统代理指向 LinkPilot 本地端口，但网络服务未运行"],
                    vec!["The system proxy points to a LinkPilot local endpoint while the engine is inactive"],
                ),
                repair_action: "system_proxy.restore",
            }));
        } else {
            checks.push(mock_network_check(MockNetworkCheck {
                id: "system_proxy.ownership",
                category: "proxy",
                status: "ok",
                title: ("系统代理归属", "System proxy ownership"),
                summary: ("系统代理未启用", "System proxy is not enabled"),
                details: (
                    vec!["未检测到 LinkPilot 接管的系统代理设置"],
                    vec!["No LinkPilot-managed system proxy settings were found"],
                ),
                repair_action: "",
            }));
        }
        checks.push(mock_network_check(MockNetworkCheck {
            id: "dns.local_doh",
            category: "dns",
            status: "ok",
            title: ("本地 DoH 监听", "Local DoH listener"),
            summary: ("本地 DoH 未启用", "Local DoH is not enabled"),
            details: (
                vec![
                    "未配置本地 DoH 监听",
                    "Chrome/系统 DNS 是否使用该本地 DoH 由用户配置决定，不在 LinkPilot 控制范围内",
                ],
                vec![
                    "No local DoH listener is configured",
                    "Whether Chrome or the OS uses this local DoH endpoint is configured outside LinkPilot's control",
                ],
            ),
            repair_action: "",
        }));
    }
    if connectivity {
        checks.push(mock_network_check(MockNetworkCheck {
            id: "connectivity.loopback",
            category: "connectivity",
            status: "ok",
            title: ("本地代理与 DoH 端口", "Local proxy and DoH ports"),
            summary: (
                "网络服务未运行，跳过本地端口探测",
                "Network service is not running; local port probes skipped",
            ),
            details: (
                vec!["启动网络服务后可检测本地代理与 DoH 监听端口"],
                vec!["Start the network service to probe local proxy and DoH listeners"],
            ),
            repair_action: "",
        }));
    }
    let mut available_repairs = Vec::new();
    if local && network.stale_tun {
        available_repairs.push(json!("tun.cleanup_stale"));
    }
    if local && network.stale_proxy {
        available_repairs.push(json!("system_proxy.restore"));
    }
    let repairable = !available_repairs.is_empty();
    let overall = if repairable { "error" } else { "ok" };
    json!({
        "overall": overall,
        "generated_at": format_rfc3339_utc(unix_now_seconds()),
        "duration_ms": 18,
        "scope": scope,
        "platform": std::env::consts::OS,
        "checks": checks,
        "repairable": repairable,
        "available_repairs": available_repairs,
    })
}

fn mock_network_diagnose(
    state: &State,
    params: &Value,
) -> Result<Value, (i32, &'static str, &'static str)> {
    let bad = (-32602, "invalid_params", "invalid params");
    let scope = match params.get("scope") {
        None | Some(Value::Null) => "",
        Some(Value::String(scope)) => scope.as_str(),
        Some(_) => return Err(bad),
    };
    let scope = match scope.trim().to_ascii_lowercase().as_str() {
        "" | "all" => "all",
        "local" => "local",
        "connectivity" => "connectivity",
        _ => return Err(bad),
    };
    let network = state.network.lock().unwrap();
    Ok(mock_network_diagnosis_value(&network, scope))
}

fn mock_network_repair_action_result(
    action: &str,
    status: &str,
    message: &str,
    message_en: &str,
    error: &str,
) -> Value {
    let (title, title_en) = match action {
        "tun.cleanup_stale" => (
            "清理残留 LinkPilot TUN 状态",
            "Clean stale LinkPilot TUN state",
        ),
        "system_proxy.restore" => (
            "恢复残留的 LinkPilot 系统代理",
            "Restore stale LinkPilot system proxy",
        ),
        _ => ("未知修复动作", "Unknown repair action"),
    };
    let mut value = json!({
        "id": action,
        "title": title,
        "title_en": title_en,
        "status": status,
        "message": message,
        "message_en": message_en,
        "duration_ms": 6,
    });
    if !error.is_empty() {
        value["error"] = json!(error);
    }
    value
}

fn mock_network_repair(
    state: &State,
    params: &Value,
) -> Result<Value, (i32, &'static str, &'static str)> {
    let bad = (-32602, "invalid_params", "invalid params");
    let requested_raw = match params.get("actions") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(values)) => {
            let mut items = Vec::with_capacity(values.len());
            for value in values {
                let Some(action) = value.as_str() else {
                    return Err(bad);
                };
                let action = action.trim();
                if action.is_empty() {
                    return Err(bad);
                }
                items.push(action.to_string());
            }
            items
        }
        Some(_) => return Err(bad),
    };
    let requested: Vec<String> = if requested_raw.is_empty() {
        MOCK_NETWORK_ACTIONS
            .iter()
            .map(|id| (*id).to_string())
            .collect()
    } else {
        let mut ordered = Vec::new();
        for candidate in MOCK_NETWORK_ACTIONS {
            let count = requested_raw
                .iter()
                .filter(|item| item == candidate)
                .count();
            if count > 1 {
                return Err(bad);
            }
            if count == 1 {
                ordered.push((*candidate).to_string());
            }
        }
        if ordered.len() != requested_raw.len() {
            return Err(bad);
        }
        ordered
    };
    let confirm = params
        .get("confirm")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let dry_run = params
        .get("dry_run")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !dry_run && !confirm {
        return Err(bad);
    }

    let mut network = state.network.lock().unwrap();
    let available = |action: &str, network: &MockNetwork| match action {
        "tun.cleanup_stale" => network.stale_tun,
        "system_proxy.restore" => network.stale_proxy,
        _ => false,
    };
    let planned: Vec<String> = requested
        .iter()
        .filter(|action| available(action, &network))
        .cloned()
        .collect();
    let mut results = Vec::new();
    let mut failed = Vec::new();
    for action in &requested {
        if !available(action, &network) {
            results.push(mock_network_repair_action_result(
                action,
                "skipped",
                "当前状态无需执行该修复，或安全条件不满足",
                "No repair is needed or the safety conditions are not met",
                "",
            ));
            continue;
        }
        if dry_run {
            results.push(mock_network_repair_action_result(
                action,
                "planned",
                "演练模式：已列入修复计划，未修改系统",
                "Dry run: action planned, no system changes made",
                "",
            ));
            continue;
        }
        let simulated_failure = network.scenario == "failure" && action == "tun.cleanup_stale";
        if simulated_failure {
            failed.push(action.clone());
            results.push(mock_network_repair_action_result(
                action,
                "failed",
                "修复动作失败",
                "Repair action failed",
                "mock TUN cleanup failed",
            ));
            continue;
        }
        if action == "tun.cleanup_stale" {
            network.stale_tun = false;
        } else if action == "system_proxy.restore" {
            network.stale_proxy = false;
        }
        results.push(mock_network_repair_action_result(
            action,
            "completed",
            "修复动作已完成",
            "Repair action completed",
            "",
        ));
    }
    let diagnosis = mock_network_diagnosis_value(&network, "all");
    let ok = failed.is_empty();
    let mut value = json!({
        "ok": ok,
        "dry_run": dry_run,
        "confirmed": confirm,
        "planned_actions": planned,
        "results": results,
        "diagnosis": diagnosis,
        "audit_logged": true,
    });
    if !ok {
        value["error"] = json!(format!("修复操作未全部成功：{}", failed.join("、")));
        value["error_en"] = json!(format!(
            "One or more repair actions failed: {}",
            failed.join(", ")
        ));
    }
    Ok(value)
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
        "routing.analyze" => mock_routing_analyze(params),
        "routing.simulate" => mock_routing_simulate(params),
        "routing.diff" => mock_routing_diff(params),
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
        "network.diagnose" => mock_network_diagnose(state, params),
        "network.repair" => mock_network_repair(state, params),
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
            let trimmed = tag.trim();
            if trimmed.is_empty()
                || trimmed.len() > 128
                || trimmed
                    .chars()
                    .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '/' | '\\' | ':'))
            {
                return Err(bad);
            }
            Ok(json!({
                "path": format!("/mock/LinkPilot-{trimmed}-Setup.exe"),
                "resumed": false,
                "from_partial": false,
                "size": 1024,
                "sha256": "0000000000000000000000000000000000000000000000000000000000000000"
            }))
        }
        "updater.launchInstaller" => {
            if !path_ok(params.get("path")) {
                return Err(bad);
            }
            Ok(json!({"ok": true}))
        }
        "updater.progress" => Ok(json!({"state": "idle", "percent": 0.0})),
        "updater.healthCheck" => {
            let tag = params
                .pointer("/release/tag_name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|tag| !tag.is_empty())
                .unwrap_or("v2.9.0");
            Ok(json!({
                "ok": true,
                "checked_at": "2026-01-01T00:05:00Z",
                "release_tag": tag,
                "endpoints": [{
                    "label": "github",
                    "kind": "mirror",
                    "ok": true,
                    "status": 200,
                    "latency_ms": 12
                }],
                "message": "ok"
            }))
        }
        "updater.history" | "updater.clearHistory" => Ok(json!({"entries": [], "max_entries": 50})),
        "updater.backups" => Ok(json!({"entries": [], "max_entries": 5})),
        "updater.restoreBackup" => {
            let id = params.get("id").and_then(Value::as_str).unwrap_or("");
            if !backup_id_ok(id) {
                return Err(bad);
            }
            Ok(json!({
                "backup_id": id.trim(),
                "restored_files": ["settings.json"],
                "restored_settings": true
            }))
        }
        "updater.deleteBackup" => {
            let id = params.get("id").and_then(Value::as_str).unwrap_or("");
            if !backup_id_ok(id) {
                return Err(bad);
            }
            Ok(json!({"ok": true}))
        }
        "updater.partials" => Ok(json!({"entries": [], "max_entries": 4})),
        "updater.recoveryStatus" => Ok(json!({"present": false, "state": {}})),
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
        "plugins.list" => mock_plugins_list(state),
        "plugins.inspect" => mock_plugins_inspect(state, params),
        "plugins.install" => mock_plugins_install(state, params),
        "plugins.enable" => mock_plugins_set_enabled(state, params, true),
        "plugins.disable" => mock_plugins_set_enabled(state, params, false),
        "plugins.configure" => mock_plugins_configure(state, params),
        "plugins.uninstall" => mock_plugins_uninstall(state, params),
        "plugins.repositories" => Ok(json!({"repositories": mock_plugin_repositories(state)})),
        "plugins.repositoryAdd" => mock_plugins_repository_add(state, params),
        "plugins.repositoryRemove" => mock_plugins_repository_remove(state, params),
        "plugins.refreshRepositories" => mock_plugins_refresh_repositories(state, params),
        "plugins.catalog" => mock_plugins_catalog(state, params),
        "plugins.installFromRepository" => mock_plugins_install_from_repository(state, params),
        "plugins.upgradeFromRepository" => mock_plugins_upgrade_from_repository(state, params),
        "plugins.checkUpdates" => mock_plugins_check_updates(state),
        "plugins.previewUninstall" => mock_plugins_preview_uninstall(state, params),
        "plugins.previewRules" => mock_plugins_preview(state, params),
        "plugins.applyRules" => mock_plugins_apply(state, params),
        "plugins.previewConfig" => mock_plugins_preview_config(state, params),
        "plugins.previewUrlRewrite" => mock_plugins_preview_url_rewrite(state, params),
        "plugins.applyConfig" => mock_plugins_apply_config(state, params),
        "plugins.restoreConfig" => mock_plugins_restore_config(state, params),
        "plugins.logs" => mock_plugins_logs(state, params),
        "plugins.trustedKeys" => {
            let plugins = state.plugins.lock().unwrap();
            Ok(json!({"keys": plugins.keys.clone()}))
        }
        "plugins.trustKey" => mock_plugins_trust_key(state, params),
        "plugins.untrustKey" => mock_plugins_untrust_key(state, params),
        _ => Err((-32601, "method_not_found", "unknown method")),
    }
}

fn mock_plugin_id_ok(raw: &str) -> bool {
    let id = raw.trim();
    (3..=64).contains(&id.len())
        && !id.contains("..")
        && id.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'_')
        })
        && id
            .as_bytes()
            .first()
            .map(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            .unwrap_or(false)
        && id
            .as_bytes()
            .last()
            .map(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            .unwrap_or(false)
}

fn mock_plugin_id(params: &Value) -> Result<String, (i32, &'static str, &'static str)> {
    let id = params
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if !mock_plugin_id_ok(id) {
        return Err((-32602, "invalid_params", "invalid plugin id"));
    }
    Ok(id.to_string())
}

fn mock_plugin_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "enabled_demo": {"type": "boolean", "title": "Enable demo rules", "description": "Include the built-in demo domains.", "default": true},
            "api_token": {"type": "string", "title": "API token", "description": "Optional token passed to the plugin.", "minLength": 1, "maxLength": 64, "default": "demo"},
            "timeout_seconds": {"type": "integer", "title": "Timeout (seconds)", "minimum": 1, "maximum": 120, "default": 10},
            "ratio": {"type": "number", "title": "Sampling ratio", "minimum": 0, "maximum": 1, "default": 0.5},
            "mode": {"type": "string", "title": "Rule mode", "enum": ["strict", "balanced"], "default": "balanced"},
            "extra_domains": {"type": "array", "title": "Extra domains", "items": {"type": "string", "minLength": 1, "maxLength": 253}, "maxItems": 8, "default": ["example.org"]},
            "acceleration_prefix": {"type": "string", "title": "Acceleration prefix", "description": "Optional http(s) prefix used by the mock url.rewrites hook.", "default": ""}
        }
    })
}

fn mock_plugin_default_config() -> Value {
    json!({
        "enabled_demo": true,
        "api_token": "demo",
        "timeout_seconds": 10,
        "ratio": 0.5,
        "mode": "balanced",
        "extra_domains": ["example.org"],
        "acceleration_prefix": ""
    })
}

fn mock_plugin_info(enabled: bool, status: &str, config: Value) -> Value {
    json!({
        "manifest": {
            "schema_version": 1,
            "id": MOCK_PLUGIN_ID,
            "name": "Mock Routing Plugin",
            "version": "1.0.0",
            "description": "In-repo mock plugin used by UI previews and IPC tests.",
            "author": "LinkPilot",
            "license": "MIT",
            "homepage": "https://example.invalid/plugins/mock",
            "host_api": ">=1.0.0 <2.0.0",
            "runtime": {"type": "executable", "command": "mock-plugin", "args": []},
            "capabilities": [
                {"name": "routing.rules", "kind": "hook", "method": "hooks/routing.rules", "timeout_ms": 5000},
                {"name": "config.files", "kind": "hook", "method": "hooks/config.files", "timeout_ms": 5000},
                {"name": "url.rewrites", "kind": "hook", "method": "hooks/url.rewrites", "timeout_ms": 5000}
            ],
            "permissions": ["config_files"],
            "config_schema": mock_plugin_schema()
        },
        "enabled": enabled,
        "config": config,
        "digest": "mock-digest",
        "installed_at": "2026-01-01T00:00:00Z",
        "key_id": "mock-release-key",
        "status": status,
        "pid": if enabled { 4242 } else { 0 },
        "restarts": 0,
        "signed": true
    })
}

fn mock_plugin_find<'a>(plugins: &'a MockPlugins, id: &str) -> Option<&'a Value> {
    plugins
        .installed
        .iter()
        .find(|item| item["manifest"]["id"].as_str() == Some(id))
}

fn mock_plugin_find_mut<'a>(plugins: &'a mut MockPlugins, id: &str) -> Option<&'a mut Value> {
    plugins
        .installed
        .iter_mut()
        .find(|item| item["manifest"]["id"].as_str() == Some(id))
}

fn mock_plugins_list(state: &State) -> Result<Value, (i32, &'static str, &'static str)> {
    let plugins = state.plugins.lock().unwrap();
    Ok(json!({"plugins": plugins.installed.clone()}))
}

fn mock_plugins_inspect(
    state: &State,
    params: &Value,
) -> Result<Value, (i32, &'static str, &'static str)> {
    let id = mock_plugin_id(params)?;
    let plugins = state.plugins.lock().unwrap();
    mock_plugin_find(&plugins, &id).cloned().ok_or((
        -32011,
        "service_error",
        "plugin not installed",
    ))
}

fn mock_plugins_install(
    state: &State,
    params: &Value,
) -> Result<Value, (i32, &'static str, &'static str)> {
    if !path_ok(params.get("source")) {
        return Err((-32602, "invalid_params", "source path is required"));
    }
    let mut plugins = state.plugins.lock().unwrap();
    if let Some(existing) = mock_plugin_find(&plugins, MOCK_PLUGIN_ID) {
        return Ok(existing.clone());
    }
    let info = mock_plugin_info(false, "disabled", mock_plugin_default_config());
    plugins.installed.push(info.clone());
    plugins.logs.insert(
        MOCK_PLUGIN_ID.to_string(),
        "2026-01-01T00:00:00Z installed from local package\n2026-01-01T00:00:01Z waiting for enable\n".into(),
    );
    Ok(info)
}

fn mock_plugins_set_enabled(
    state: &State,
    params: &Value,
    enabled: bool,
) -> Result<Value, (i32, &'static str, &'static str)> {
    let id = mock_plugin_id(params)?;
    let mut plugins = state.plugins.lock().unwrap();
    let updated = {
        let info = mock_plugin_find_mut(&mut plugins, &id).ok_or((
            -32011,
            "service_error",
            "plugin not installed",
        ))?;
        info["enabled"] = json!(enabled);
        info["status"] = json!(if enabled { "running" } else { "disabled" });
        info["pid"] = json!(if enabled { 4242 } else { 0 });
        info.clone()
    };
    if enabled {
        plugins
            .logs
            .entry(id)
            .or_default()
            .push_str("2026-01-01T00:00:02Z plugin enabled\n");
    }
    Ok(updated)
}

fn mock_plugins_configure(
    state: &State,
    params: &Value,
) -> Result<Value, (i32, &'static str, &'static str)> {
    let id = mock_plugin_id(params)?;
    let config = params
        .get("config")
        .filter(|value| value.is_object())
        .cloned()
        .ok_or((-32602, "invalid_params", "config must be a JSON object"))?;
    let mut plugins = state.plugins.lock().unwrap();
    let updated = {
        let info = mock_plugin_find_mut(&mut plugins, &id).ok_or((
            -32011,
            "service_error",
            "plugin not installed",
        ))?;
        let mut merged = info["config"].clone();
        if let (Some(target), Some(source)) = (merged.as_object_mut(), config.as_object()) {
            for (key, value) in source {
                target.insert(key.clone(), value.clone());
            }
        }
        info["config"] = merged;
        if info["enabled"].as_bool().unwrap_or(false) {
            info["pid"] = json!(4243);
        }
        info.clone()
    };
    plugins
        .logs
        .entry(id)
        .or_default()
        .push_str("2026-01-01T00:00:03Z configuration updated\n");
    Ok(updated)
}

fn mock_plugins_uninstall(
    state: &State,
    params: &Value,
) -> Result<Value, (i32, &'static str, &'static str)> {
    let id = mock_plugin_id(params)?;
    let restore = params
        .get("restore_config")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || params
            .get("restoreConfig")
            .and_then(Value::as_bool)
            .unwrap_or(false);
    let mut plugins = state.plugins.lock().unwrap();
    plugins
        .installed
        .retain(|item| item["manifest"]["id"].as_str() != Some(id.as_str()));
    plugins.logs.remove(&id);
    let was_applied = plugins.config_applied.remove(&id);
    let restored_targets = if restore && was_applied {
        vec![json!({
            "target": "npmrc",
            "display_path": "~/.npmrc",
            "restored": true,
            "restored_original": false,
            "removed_file": true
        })]
    } else {
        Vec::new()
    };
    Ok(json!({
        "id": id,
        "uninstalled": true,
        "restored_targets": restored_targets,
        "failed_targets": []
    }))
}

fn mock_official_repository() -> Value {
    json!({
        "id": "official",
        "url": MOCK_OFFICIAL_REPO_URL,
        "name": "LinkPilot Official",
        "official": true,
        "added_at": "",
        "cached": true,
        "fetched_at": "2026-01-01T00:00:00Z",
        "updated_at": "2026-01-01T00:00:00Z",
        "plugin_count": 1
    })
}

fn mock_repository_info(id: &str, url: &str, name: &str, added_at: &str) -> Value {
    json!({
        "id": id,
        "url": url,
        "name": name,
        "official": false,
        "added_at": added_at,
        "cached": true,
        "fetched_at": "2026-01-01T00:00:00Z",
        "updated_at": "2026-01-01T00:00:00Z",
        "plugin_count": 1
    })
}

fn mock_plugin_repositories(state: &State) -> Vec<Value> {
    let plugins = state.plugins.lock().unwrap();
    let mut repos = vec![mock_official_repository()];
    repos.extend(plugins.repositories.iter().cloned());
    repos
}

fn mock_repository_id_ok(raw: &str) -> bool {
    let id = raw.trim();
    (1..=64).contains(&id.len())
        && !id.contains("..")
        && id.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'_')
        })
        && id
            .as_bytes()
            .first()
            .map(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            .unwrap_or(false)
        && id
            .as_bytes()
            .last()
            .map(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            .unwrap_or(false)
}

fn mock_plugins_repository_add(
    state: &State,
    params: &Value,
) -> Result<Value, (i32, &'static str, &'static str)> {
    let bad = (-32602, "invalid_params", "invalid repository parameters");
    let url = params
        .get("url")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if url.is_empty()
        || url.len() > 2048
        || url.contains('#')
        || url.contains('@')
        || !(url.starts_with("https://")
            || url.starts_with("http://localhost")
            || url.starts_with("http://127.0.0.1")
            || url.starts_with("http://[::1]"))
    {
        return Err(bad);
    }
    let requested_id = params
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if !requested_id.is_empty() && !mock_repository_id_ok(requested_id) {
        return Err(bad);
    }
    if requested_id == "official" {
        return Err((
            -32011,
            "service_error",
            "official id is reserved for the built-in repository",
        ));
    }
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if name.len() > 120 || name.contains(['\0', '\r', '\n']) {
        return Err(bad);
    }
    let mut plugins = state.plugins.lock().unwrap();
    if plugins
        .repositories
        .iter()
        .any(|repo| repo["url"].as_str() == Some(url))
        || url == MOCK_OFFICIAL_REPO_URL
    {
        return Err((-32011, "service_error", "repository url already exists"));
    }
    let id = if requested_id.is_empty() {
        plugins.next_repo += 1;
        format!("repo-{}", plugins.next_repo)
    } else {
        if plugins
            .repositories
            .iter()
            .any(|repo| repo["id"].as_str() == Some(requested_id))
        {
            return Err((-32011, "service_error", "repository id already exists"));
        }
        requested_id.to_string()
    };
    let display_name = if name.is_empty() {
        "Third-party repository"
    } else {
        name
    };
    let mut repos = vec![mock_official_repository()];
    repos.push(mock_repository_info(
        &id,
        url,
        display_name,
        "2026-01-01T00:00:00Z",
    ));
    repos.extend(plugins.repositories.iter().cloned());
    plugins.repositories.push(mock_repository_info(
        &id,
        url,
        display_name,
        "2026-01-01T00:00:00Z",
    ));
    Ok(json!({"repositories": repos}))
}

fn mock_plugins_repository_remove(
    state: &State,
    params: &Value,
) -> Result<Value, (i32, &'static str, &'static str)> {
    let id = params
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if !mock_repository_id_ok(id) {
        return Err((-32602, "invalid_params", "invalid repository id"));
    }
    if id == "official" {
        return Err((
            -32011,
            "service_error",
            "official repository cannot be removed",
        ));
    }
    let mut plugins = state.plugins.lock().unwrap();
    let before = plugins.repositories.len();
    plugins
        .repositories
        .retain(|repo| repo["id"].as_str() != Some(id));
    if plugins.repositories.len() == before {
        return Err((-32011, "service_error", "repository not found"));
    }
    let mut repos = vec![mock_official_repository()];
    repos.extend(plugins.repositories.iter().cloned());
    Ok(json!({"repositories": repos}))
}

fn mock_plugins_refresh_repositories(
    state: &State,
    params: &Value,
) -> Result<Value, (i32, &'static str, &'static str)> {
    let id = params
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if !id.is_empty() && !mock_repository_id_ok(id) {
        return Err((-32602, "invalid_params", "invalid repository id"));
    }
    let plugins = state.plugins.lock().unwrap();
    let mut repos = vec![mock_official_repository()];
    let mut warnings = Vec::new();
    for repo in &plugins.repositories {
        let mut refreshed = repo.clone();
        if refreshed["url"].as_str().unwrap_or("").contains("offline") {
            warnings.push(format!(
                "repository {} refresh failed; cached catalog is still available",
                refreshed["id"].as_str().unwrap_or("")
            ));
        } else {
            refreshed["fetched_at"] = json!("2026-01-01T00:05:00Z");
        }
        repos.push(refreshed);
    }
    if !id.is_empty() && !repos.iter().any(|repo| repo["id"].as_str() == Some(id)) {
        return Err((-32011, "service_error", "repository not found"));
    }
    Ok(json!({"repositories": repos, "warnings": warnings}))
}

fn mock_repository_catalog_plugin(plugins: &MockPlugins) -> Value {
    let installed = mock_plugin_find(plugins, MOCK_PLUGIN_ID);
    let installed_version = installed
        .and_then(|info| info["manifest"]["version"].as_str())
        .unwrap_or("")
        .to_string();
    let upgrade_available = installed
        .map(|info| info["manifest"]["version"].as_str() != Some(MOCK_PLUGIN_LATEST_VERSION))
        .unwrap_or(false);
    json!({
        "id": MOCK_PLUGIN_ID,
        "name": "Mock Routing Plugin",
        "description": "In-repo mock plugin used by UI previews and IPC tests.",
        "homepage": "https://example.invalid/plugins/mock",
        "repository_id": "official",
        "repository_name": "LinkPilot Official",
        "installed": installed.is_some(),
        "installed_version": installed_version,
        "latest_version": MOCK_PLUGIN_LATEST_VERSION,
        "upgrade_available": upgrade_available,
        "upgrade_reason": if upgrade_available { "" } else if installed.is_some() { "no_newer_version" } else { "" },
        "versions": [
            {
                "version": MOCK_PLUGIN_LATEST_VERSION,
                "host_api": ">=1.0.0 <2.0.0",
                "published_at": "2026-01-02T00:00:00Z",
                "changelog": "Mock repository release.",
                "yanked": false,
                "compatible": true,
                "available": true,
                "signed": true,
                "key_id": "mock-release-key",
                "packages": [mock_repository_package(MOCK_PLUGIN_LATEST_VERSION)]
            },
            {
                "version": "1.0.0",
                "host_api": ">=1.0.0 <2.0.0",
                "published_at": "2026-01-01T00:00:00Z",
                "changelog": "Initial mock release.",
                "yanked": false,
                "compatible": true,
                "available": true,
                "signed": true,
                "key_id": "mock-release-key",
                "packages": [mock_repository_package("1.0.0")]
            }
        ]
    })
}

fn mock_repository_package(version: &str) -> Value {
    json!({
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "url": format!("packages/linkpilot-plugin-mock-{version}.zip"),
        "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        "size_bytes": 4096,
        "signed": true,
        "key_id": "mock-release-key"
    })
}

fn mock_plugins_catalog(
    state: &State,
    params: &Value,
) -> Result<Value, (i32, &'static str, &'static str)> {
    let refresh = params
        .get("refresh")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let _ = refresh;
    let plugins = state.plugins.lock().unwrap();
    let mut repos = vec![mock_official_repository()];
    repos.extend(plugins.repositories.iter().cloned());
    let warnings = plugins
        .repositories
        .iter()
        .filter(|repo| repo["url"].as_str().unwrap_or("").contains("offline"))
        .map(|repo| {
            format!(
                "repository {} refresh failed; cached catalog is still available",
                repo["id"].as_str().unwrap_or("")
            )
        })
        .collect::<Vec<_>>();
    Ok(json!({
        "repositories": repos,
        "plugins": [mock_repository_catalog_plugin(&plugins)],
        "warnings": warnings
    }))
}

fn mock_plugins_install_from_repository(
    state: &State,
    params: &Value,
) -> Result<Value, (i32, &'static str, &'static str)> {
    let id = mock_plugin_id(params)?;
    if id != MOCK_PLUGIN_ID {
        return Err((
            -32011,
            "service_error",
            "plugin not found in repository catalog",
        ));
    }
    let requested = params
        .get("version")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(MOCK_PLUGIN_LATEST_VERSION);
    let mut plugins = state.plugins.lock().unwrap();
    if let Some(info) = mock_plugin_find_mut(&mut plugins, &id) {
        let previous = info["manifest"]["version"]
            .as_str()
            .unwrap_or("")
            .to_string();
        info["manifest"]["version"] = json!(requested);
        let info = info.clone();
        return Ok(json!({
            "plugin": info,
            "repository_id": "official",
            "repository_name": "LinkPilot Official",
            "version": requested,
            "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            "key_id": "mock-release-key",
            "upgraded": false,
            "previous_version": previous
        }));
    }
    let mut info = mock_plugin_info(false, "disabled", mock_plugin_default_config());
    info["manifest"]["version"] = json!(requested);
    plugins.installed.push(info.clone());
    plugins.logs.insert(
        id.clone(),
        "2026-01-01T00:00:00Z installed from repository\n".into(),
    );
    Ok(json!({
        "plugin": info,
        "repository_id": "official",
        "repository_name": "LinkPilot Official",
        "version": requested,
        "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        "key_id": "mock-release-key",
        "upgraded": false,
        "previous_version": ""
    }))
}

fn mock_plugins_upgrade_from_repository(
    state: &State,
    params: &Value,
) -> Result<Value, (i32, &'static str, &'static str)> {
    let id = mock_plugin_id(params)?;
    let mut plugins = state.plugins.lock().unwrap();
    let (previous, was_enabled, updated) = {
        let info = mock_plugin_find_mut(&mut plugins, &id).ok_or((
            -32011,
            "service_error",
            "plugin not installed",
        ))?;
        let previous = info["manifest"]["version"]
            .as_str()
            .unwrap_or("")
            .to_string();
        let enabled = info["enabled"].as_bool().unwrap_or(false);
        info["manifest"]["version"] = json!(MOCK_PLUGIN_LATEST_VERSION);
        (previous, enabled, info.clone())
    };
    if previous == MOCK_PLUGIN_LATEST_VERSION {
        return Err((-32011, "service_error", "plugin is already up to date"));
    }
    let mut result = json!({
        "plugin": updated,
        "repository_id": "official",
        "repository_name": "LinkPilot Official",
        "version": MOCK_PLUGIN_LATEST_VERSION,
        "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        "key_id": "mock-release-key",
        "upgraded": true,
        "previous_version": previous
    });
    if was_enabled {
        result["plugin"]["status"] = json!("running");
        result["plugin"]["pid"] = json!(4242);
    }
    Ok(result)
}

fn mock_plugins_check_updates(state: &State) -> Result<Value, (i32, &'static str, &'static str)> {
    let plugins = state.plugins.lock().unwrap();
    let updates = plugins
        .installed
        .iter()
        .filter_map(|info| {
            let id = info["manifest"]["id"].as_str()?;
            let name = info["manifest"]["name"].as_str().unwrap_or("");
            let version = info["manifest"]["version"].as_str().unwrap_or("");
            let upgradeable = version != MOCK_PLUGIN_LATEST_VERSION;
            Some(json!({
                "plugin_id": id,
                "name": name,
                "installed_version": version,
                "latest_version": MOCK_PLUGIN_LATEST_VERSION,
                "upgrade_version": if upgradeable { MOCK_PLUGIN_LATEST_VERSION } else { "" },
                "repository_id": "official",
                "repository_name": "LinkPilot Official",
                "upgradeable": upgradeable,
                "reason": if upgradeable { "" } else { "no_newer_version" }
            }))
        })
        .collect::<Vec<_>>();
    Ok(json!({"updates": updates}))
}

fn mock_plugins_preview_uninstall(
    state: &State,
    params: &Value,
) -> Result<Value, (i32, &'static str, &'static str)> {
    let id = mock_plugin_id(params)?;
    let plugins = state.plugins.lock().unwrap();
    if mock_plugin_find(&plugins, &id).is_none() {
        return Err((-32011, "service_error", "plugin not installed"));
    }
    let applied = plugins.config_applied.contains(&id);
    let targets = if applied {
        vec![json!({
            "target": "npmrc",
            "display_path": "~/.npmrc",
            "applied": true,
            "status": "applied",
            "backup_available": true,
            "restorable": true,
            "managed_block": false,
            "reason": ""
        })]
    } else {
        Vec::new()
    };
    Ok(json!({
        "plugin_id": id,
        "targets": targets,
        "restorable": applied
    }))
}

fn mock_plugin_rules(info: &Value, outbound: &str) -> Vec<Value> {
    let config = &info["config"];
    let include_demo = config["enabled_demo"].as_bool().unwrap_or(true);
    let mut domains: Vec<String> = Vec::new();
    if include_demo {
        domains.push("mock-registry.example.com".into());
        domains.push("cdn.mock-registry.example.com".into());
    }
    if let Some(extra) = config["extra_domains"].as_array() {
        for value in extra {
            if let Some(domain) = value.as_str().map(str::trim).filter(|v| !v.is_empty()) {
                if !domains.iter().any(|existing| existing == domain) {
                    domains.push(domain.to_string());
                }
            }
        }
    }
    domains
        .into_iter()
        .map(|domain| {
            json!({
                "match_type": "domain",
                "value": domain,
                "outbound": outbound
            })
        })
        .collect()
}

fn mock_plugins_preview(
    state: &State,
    params: &Value,
) -> Result<Value, (i32, &'static str, &'static str)> {
    let id = mock_plugin_id(params)?;
    let outbound = params
        .get("outbound")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if outbound.is_empty() || outbound.len() > 128 || outbound.chars().any(char::is_control) {
        return Err((-32602, "invalid_params", "outbound is required"));
    }
    let plugins = state.plugins.lock().unwrap();
    let info =
        mock_plugin_find(&plugins, &id).ok_or((-32011, "service_error", "plugin not installed"))?;
    if !info["enabled"].as_bool().unwrap_or(false) {
        return Err((-32011, "service_error", "plugin is not enabled"));
    }
    let rules = mock_plugin_rules(info, outbound);
    Ok(json!({"plugin_id": id, "outbound": outbound, "rules": rules}))
}

fn mock_plugins_apply(
    state: &State,
    params: &Value,
) -> Result<Value, (i32, &'static str, &'static str)> {
    let preview = mock_plugins_preview(state, params)?;
    let id = preview["plugin_id"].as_str().unwrap_or("").to_string();
    let outbound = preview["outbound"].as_str().unwrap_or("").to_string();
    let rules = preview["rules"].as_array().cloned().unwrap_or_default();
    let snapshot_rules: Vec<Value> = rules
        .iter()
        .map(|rule| {
            json!({
                "match_type": rule["match_type"],
                "value": rule["value"],
                "outbound": rule["outbound"],
                "disabled": false,
                "priority": 0
            })
        })
        .collect();
    Ok(json!({
        "plugin_id": id,
        "outbound": outbound,
        "added": rules.len(),
        "duplicate": 0,
        "conflict": 0,
        "rules": rules,
        "snapshot": {
            "revision": "mock-plugin-apply",
            "match_order": ["process", "domain", "ip"],
            "rules": snapshot_rules,
            "outbounds": [
                {"id": "direct", "label": "Direct"},
                {"id": "aggregation", "label": "Aggregation"}
            ],
            "restart_required": false
        }
    }))
}

fn mock_plugins_preview_config(
    state: &State,
    params: &Value,
) -> Result<Value, (i32, &'static str, &'static str)> {
    let id = mock_plugin_id(params)?;
    let plugins = state.plugins.lock().unwrap();
    let info =
        mock_plugin_find(&plugins, &id).ok_or((-32011, "service_error", "plugin not installed"))?;
    if !info["enabled"].as_bool().unwrap_or(false) {
        return Err((-32011, "service_error", "plugin is not enabled"));
    }
    let applied = plugins.config_applied.contains(&id);
    Ok(json!({
        "plugin_id": id,
        "files": [{
            "target": "npmrc",
            "display_path": "~/.npmrc",
            "content": "registry=https://registry.npmmirror.com/\n",
            "exists": applied,
            "applied": applied,
            "status": if applied { "applied" } else { "pending" },
            "differs_from_current": !applied,
            "backup_available": false
        }]
    }))
}

fn mock_plugins_preview_url_rewrite(
    state: &State,
    params: &Value,
) -> Result<Value, (i32, &'static str, &'static str)> {
    let bad = (-32602, "invalid_params", "invalid url");
    let raw = params
        .get("url")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if raw.is_empty()
        || raw.len() > 2048
        || raw.contains('#')
        || raw.chars().any(|c| {
            c.is_control() || c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '\\' | '`')
        })
    {
        return Err(bad);
    }
    let lower = raw.to_ascii_lowercase();
    let scheme_len = if lower.starts_with("https://") {
        8
    } else if lower.starts_with("http://") {
        7
    } else {
        return Err(bad);
    };
    let rest = &raw[scheme_len..];
    let authority = rest.split(['/', '?']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return Err(bad);
    }
    let path = rest
        .split('?')
        .next()
        .unwrap_or(rest)
        .split_once('/')
        .map(|(_, path)| path)
        .unwrap_or("");
    if path
        .split('/')
        .any(|segment| segment == "." || segment == "..")
    {
        return Err(bad);
    }
    let plugins = state.plugins.lock().unwrap();
    let mut rewrites = Vec::new();
    for info in &plugins.installed {
        if !info["enabled"].as_bool().unwrap_or(false) {
            continue;
        }
        let has_capability = info["manifest"]["capabilities"]
            .as_array()
            .map(|caps| {
                caps.iter()
                    .any(|cap| cap["name"].as_str() == Some("url.rewrites"))
            })
            .unwrap_or(false);
        if !has_capability {
            continue;
        }
        let prefix = info["config"]["acceleration_prefix"]
            .as_str()
            .map(str::trim)
            .unwrap_or("");
        if prefix.is_empty() || !(prefix.starts_with("http://") || prefix.starts_with("https://")) {
            continue;
        }
        let normalized = if prefix.ends_with('/') {
            prefix.to_string()
        } else {
            format!("{prefix}/")
        };
        let accelerated = format!("{normalized}{raw}");
        if accelerated == raw {
            continue;
        }
        let plugin_id = info["manifest"]["id"].as_str().unwrap_or("");
        let plugin_name = info["manifest"]["name"].as_str().unwrap_or("");
        rewrites.push(json!({
            "plugin_id": plugin_id,
            "plugin_name": plugin_name,
            "id": "mock-url-rewrite",
            "category": "downloads",
            "label": "Mock accelerated link",
            "description": "Mock prefix rewrite for UI previews.",
            "accelerated_url": accelerated
        }));
    }
    Ok(json!({"url": raw, "rewrites": rewrites}))
}

fn mock_plugins_apply_config(
    state: &State,
    params: &Value,
) -> Result<Value, (i32, &'static str, &'static str)> {
    let id = mock_plugin_id(params)?;
    let force = params
        .get("force")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let _ = force;
    let mut plugins = state.plugins.lock().unwrap();
    let enabled = mock_plugin_find(&plugins, &id)
        .map(|info| info["enabled"].as_bool().unwrap_or(false))
        .ok_or((-32011, "service_error", "plugin not installed"))?;
    if !enabled {
        return Err((-32011, "service_error", "plugin is not enabled"));
    }
    let changed = plugins.config_applied.insert(id.clone());
    Ok(json!({
        "plugin_id": id,
        "files": [{
            "target": "npmrc",
            "display_path": "~/.npmrc",
            "changed": changed,
            "backup_created": false
        }]
    }))
}

fn mock_plugins_restore_config(
    state: &State,
    params: &Value,
) -> Result<Value, (i32, &'static str, &'static str)> {
    let id = mock_plugin_id(params)?;
    let target = params
        .get("target")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if !target.is_empty() && target != "npmrc" {
        return Err((-32011, "service_error", "unsupported config target"));
    }
    let mut plugins = state.plugins.lock().unwrap();
    if mock_plugin_find(&plugins, &id).is_none() {
        return Err((-32011, "service_error", "plugin not installed"));
    }
    let was_applied = plugins.config_applied.remove(&id);
    Ok(json!({
        "plugin_id": id,
        "files": [{
            "target": "npmrc",
            "display_path": "~/.npmrc",
            "restored": was_applied,
            "restored_original": false,
            "removed_file": was_applied
        }]
    }))
}

fn mock_plugins_logs(
    state: &State,
    params: &Value,
) -> Result<Value, (i32, &'static str, &'static str)> {
    let id = mock_plugin_id(params)?;
    let tail = params
        .get("tail_bytes")
        .and_then(Value::as_u64)
        .unwrap_or(65536);
    if tail == 0 || tail > 4 * 1024 * 1024 {
        return Err((-32602, "invalid_params", "invalid tail_bytes"));
    }
    let plugins = state.plugins.lock().unwrap();
    let info =
        mock_plugin_find(&plugins, &id).ok_or((-32011, "service_error", "plugin not installed"))?;
    let enabled = info["enabled"].as_bool().unwrap_or(false);
    let log = plugins.logs.get(&id).cloned().unwrap_or_else(|| {
        if enabled {
            "2026-01-01T00:00:00Z plugin ready\n".into()
        } else {
            String::new()
        }
    });
    let bytes = log.as_bytes();
    let start = bytes.len().saturating_sub(tail as usize);
    let text = String::from_utf8_lossy(&bytes[start..]).to_string();
    Ok(json!({"id": id, "log": text}))
}

fn mock_plugins_trust_key(
    state: &State,
    params: &Value,
) -> Result<Value, (i32, &'static str, &'static str)> {
    let key_id = params
        .get("key_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let public_key = params
        .get("public_key")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if key_id.is_empty() || key_id.len() > 64 || public_key.is_empty() {
        return Err((-32602, "invalid_params", "invalid key_id or public_key"));
    }
    let comment = params
        .get("comment")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let mut plugins = state.plugins.lock().unwrap();
    let entry = json!({
        "key_id": key_id,
        "public_key": public_key,
        "comment": comment,
        "added_at": "2026-01-01T00:00:00Z"
    });
    if let Some(existing) = plugins
        .keys
        .iter_mut()
        .find(|item| item["key_id"].as_str() == Some(key_id))
    {
        *existing = entry;
    } else {
        plugins.keys.push(entry);
    }
    plugins
        .keys
        .sort_by(|a, b| a["key_id"].as_str().cmp(&b["key_id"].as_str()));
    Ok(json!({"keys": plugins.keys.clone()}))
}

fn mock_plugins_untrust_key(
    state: &State,
    params: &Value,
) -> Result<Value, (i32, &'static str, &'static str)> {
    let key_id = params
        .get("key_id")
        .or_else(|| params.get("id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if key_id.is_empty() || key_id.len() > 64 {
        return Err((-32602, "invalid_params", "invalid key_id"));
    }
    let mut plugins = state.plugins.lock().unwrap();
    plugins
        .keys
        .retain(|item| item["key_id"].as_str() != Some(key_id));
    Ok(json!({"keys": plugins.keys.clone()}))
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
                        "routing.analyze", "routing.simulate", "routing.diff",
                        "routing.listProcesses", "routing.listProcessChoices", "routing.previewBatch",
                        "routing.import", "routing.export",
                        "ruleSets.list", "ruleSets.entries", "ruleSets.save", "ruleSets.update",
                        "diagnostics.latest", "diagnostics.run", "diagnostics.cancel",
                        "diagnostics.logs", "diagnostics.exportLogs", "diagnostics.openLogDirectory",
                        "network.diagnose", "network.repair",
                        "mtu.current", "mtu.detect", "mtu.cancel", "mtu.apply", "mtu.restore",
                        "tun.preflight", "tun.latest", "dns.clearCache", "dns.cacheEntries", "dns.deleteCacheEntry", "dns.clearRecords", "dns.records", "dns.status", "dns.exportRecords", "dns.testResolve", "wfp.repair",
                        "appearance.load", "appearance.snapshot", "appearance.update",
                        "appearance.importWallpaper",
                        "updater.check", "updater.download", "updater.launchInstaller", "updater.progress",
                        "updater.healthCheck", "updater.history", "updater.clearHistory",
                        "updater.backups", "updater.restoreBackup", "updater.deleteBackup",
                        "updater.partials", "updater.recoveryStatus",
                        "host.openDirectory", "host.openURL", "host.quit",
                        "mcp.status", "mcp.enable", "mcp.disable", "mcp.pending", "mcp.decide",
                        "plugins.list", "plugins.inspect", "plugins.install", "plugins.enable",
                        "plugins.disable", "plugins.configure", "plugins.uninstall",
                        "plugins.previewRules", "plugins.applyRules", "plugins.previewConfig",
                        "plugins.previewUrlRewrite", "plugins.applyConfig", "plugins.restoreConfig", "plugins.logs",
                        "plugins.trustedKeys", "plugins.trustKey", "plugins.untrustKey",
                        "plugins.repositories", "plugins.repositoryAdd", "plugins.repositoryRemove",
                        "plugins.refreshRepositories", "plugins.catalog", "plugins.installFromRepository",
                        "plugins.upgradeFromRepository", "plugins.checkUpdates", "plugins.previewUninstall"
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
