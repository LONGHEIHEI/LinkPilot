//! A tiny in-repo mock of the HypoMux JSON-RPC/JSONL backend.
//!
//! Integration tests spawn this binary to exercise the client's timeout,
//! cancellation, event, error and crash handling without depending on the
//! real Go services. It is NOT shipped with the UI.

use std::collections::HashMap;
use std::io::{self, BufRead, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use serde_json::{json, Value};

#[derive(Default)]
struct State {
    handshaked: Mutex<bool>,
    seq: AtomicU64,
    cancels: Mutex<HashMap<u64, Arc<(Mutex<bool>, Condvar)>>>,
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
    write_json(
        out,
        json!({"jsonrpc": "2.0", "id": id, "result": value}),
    );
}

fn handle(
    state: &Arc<State>,
    out: &Arc<Mutex<io::Stdout>>,
    id: Value,
    method: &str,
    params: Value,
) {
    if method != "system.handshake" {
        if !*state.handshaked.lock().unwrap() {
            error(out, id, -32003, "handshake_required", "system.handshake must succeed first");
            return;
        }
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
            result(
                out,
                id,
                json!({
                    "protocol_version": 1,
                    "backend_version": "mock-0.1.0",
                    "go_version": "mock",
                    "os": std::env::consts::OS,
                    "arch": std::env::consts::ARCH,
                    "pid": std::process::id(),
                    "started_at": "2026-01-01T00:00:00Z",
                    "methods": ["system.handshake", "system.ping", "system.shutdown", "test.echo", "test.fail", "test.sleep", "test.emit", "test.crash"],
                    "events": ["test.event"],
                    "config_path": "/mock/settings.json"
                }),
            );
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
        "test.echo" => result(out, id, params),
        "test.fail" => error(out, id, -32011, "service_error", "mock failure"),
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
                state.cancels.lock().unwrap().insert(numeric_id, Arc::clone(&flag));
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
        _ => error(out, id, -32601, "method_not_found", "unknown method"),
    }
}

fn main() {
    eprintln!("[hypomux-mock-backend] starting pid={}", std::process::id());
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
