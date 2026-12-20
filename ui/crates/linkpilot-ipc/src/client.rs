//! Spawning and talking to the LinkPilot headless backend over stdio.

use std::collections::{HashMap, VecDeque};
use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use serde_json::{json, Value};

use crate::error::{timeout_error, IpcError, RpcError};
use crate::types::*;
use crate::validate::{validate_directory_path, validate_path, validate_url};

/// Default per-request deadline; mirrors the backend's `DefaultTimeout`.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(15);
/// Upper bound the backend enforces on `timeout_ms`.
pub const MAX_TIMEOUT: Duration = Duration::from_secs(120);

/// How a backend process is launched.
#[derive(Debug, Clone)]
pub struct BackendConfig {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub env: Vec<(OsString, OsString)>,
    pub default_timeout: Duration,
}

impl BackendConfig {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            env: Vec::new(),
            default_timeout: DEFAULT_TIMEOUT,
        }
    }

    /// Resolves the backend from `LINKPILOT_BACKEND` or the standard dev paths.
    ///
    /// CPUI always identifies itself as the `cpui` edition so update checks and
    /// downloads use the CPUI update channel and `LinkPilot-CPUI-Setup-*.exe`.
    pub fn from_env() -> Result<Self, IpcError> {
        Ok(Self::new(discover_backend()?).env("LINKPILOT_EDITION", "cpui"))
    }

    pub fn arg(mut self, arg: impl Into<OsString>) -> Self {
        self.args.push(arg.into());
        self
    }

    pub fn env(mut self, key: impl Into<OsString>, value: impl Into<OsString>) -> Self {
        self.env.push((key.into(), value.into()));
        self
    }

    /// Sets `LINKPILOT_DATA_DIR` for the backend process.
    pub fn data_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        let dir = dir.into();
        self.env
            .push((OsString::from("LINKPILOT_DATA_DIR"), dir.into_os_string()));
        self
    }

    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.default_timeout = timeout.clamp(Duration::from_millis(1), MAX_TIMEOUT);
        self
    }
}

/// Platform executable name for the Go backend sidecar.
pub fn backend_exe_name() -> &'static str {
    if cfg!(windows) {
        "linkpilot-backend.exe"
    } else {
        "linkpilot-backend"
    }
}

/// Candidate backend paths in lookup order.
///
/// The installer layout places `linkpilot-backend.exe` next to
/// `linkpilot-ui.exe`; development trees keep it under `desktop/bin` or the
/// Cargo target directories.
pub fn backend_candidates(
    exe: Option<&Path>,
    manifest_dir: Option<&Path>,
    cwd: Option<&Path>,
) -> Vec<PathBuf> {
    let exe_name = backend_exe_name();
    let mut candidates: Vec<PathBuf> = Vec::new();
    let mut push = |path: PathBuf| {
        if !candidates.contains(&path) {
            candidates.push(path);
        }
    };

    if let Some(dir) = exe.and_then(Path::parent) {
        push(dir.join(exe_name));
        push(dir.join("backend").join(exe_name));
        if let Some(root) = dir.ancestors().nth(3) {
            push(root.join("desktop").join("bin").join(exe_name));
        }
    }

    if let Some(root) = manifest_dir.and_then(|manifest| {
        // <repo>/ui/crates/linkpilot-ipc -> <repo>
        manifest.ancestors().nth(3)
    }) {
        push(root.join("desktop").join("bin").join(exe_name));
        push(root.join("desktop").join(exe_name));
        push(
            root.join("ui")
                .join("target")
                .join("release")
                .join(exe_name),
        );
        push(root.join("ui").join("target").join("debug").join(exe_name));
    }

    if let Some(cwd) = cwd {
        push(cwd.join(exe_name));
        push(cwd.join("desktop").join("bin").join(exe_name));
        push(cwd.join("ui").join("target").join("release").join(exe_name));
        push(cwd.join("ui").join("target").join("debug").join(exe_name));
    }

    candidates
}

/// Resolves the backend from an explicit override or the candidate list.
///
/// An explicit `LINKPILOT_BACKEND` that does not point at a file is an error even
/// if another candidate exists, so a misconfigured override is never masked.
pub fn resolve_backend(
    configured: Option<&OsStr>,
    exe: Option<&Path>,
    manifest_dir: Option<&Path>,
    cwd: Option<&Path>,
) -> Result<PathBuf, IpcError> {
    if let Some(configured) = configured {
        if !configured.is_empty() {
            let path = PathBuf::from(configured);
            if path.is_file() {
                return Ok(path);
            }
            return Err(IpcError::BackendNotFound {
                searched: vec![path.display().to_string()],
            });
        }
    }

    let candidates = backend_candidates(exe, manifest_dir, cwd);
    for candidate in &candidates {
        if candidate.is_file() {
            return Ok(candidate.clone());
        }
    }
    Err(IpcError::BackendNotFound {
        searched: candidates
            .iter()
            .map(|path| path.display().to_string())
            .collect(),
    })
}

/// Locates the `linkpilot-backend` executable.
///
/// Order: `LINKPILOT_BACKEND` (must exist), the directory of the running
/// executable, the repository layout derived from where this crate was
/// compiled, then the current working directory.
pub fn discover_backend() -> Result<PathBuf, IpcError> {
    let configured = crate::env_compat::env_var("BACKEND");
    let exe = std::env::current_exe().ok();
    let manifest = option_env!("CARGO_MANIFEST_DIR").map(PathBuf::from);
    let cwd = std::env::current_dir().ok();
    resolve_backend(
        configured.as_deref(),
        exe.as_deref(),
        manifest.as_deref(),
        cwd.as_deref(),
    )
}

#[cfg(windows)]
fn configure_command(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn configure_command(_command: &mut Command) {}

struct Pending {
    tx: Sender<Result<Value, IpcError>>,
}

struct Inner {
    child: Mutex<Option<Child>>,
    stdin: Mutex<Option<ChildStdin>>,
    pending: Mutex<HashMap<u64, Pending>>,
    next_id: AtomicU64,
    event_tx: Sender<BackendEvent>,
    event_rx: Mutex<Option<Receiver<BackendEvent>>>,
    stderr_tail: Mutex<VecDeque<String>>,
    reader: Mutex<Option<JoinHandle<()>>>,
    closing: AtomicBool,
    shutdown_started: AtomicBool,
    default_timeout: Duration,
    pid: u32,
}

impl Inner {
    fn handle_line(&self, line: &str) {
        let value: Value = match serde_json::from_str(line) {
            Ok(value) => value,
            Err(error) => {
                debug_log(format_args!("ignoring malformed backend line: {error}"));
                return;
            }
        };
        let Some(object) = value.as_object() else {
            return;
        };

        if let Some(method) = object.get("method").and_then(Value::as_str) {
            if method == "event" {
                if let Some(params) = object.get("params") {
                    match serde_json::from_value::<EventNotification>(params.clone()) {
                        Ok(event) => {
                            let _ = self.event_tx.send(BackendEvent::Event(event));
                        }
                        Err(error) => {
                            debug_log(format_args!("ignoring malformed event: {error}"));
                        }
                    }
                }
            }
            return;
        }

        let Some(id) = object.get("id").and_then(Value::as_u64) else {
            return;
        };
        let Some(pending) = self.pending.lock().unwrap().remove(&id) else {
            // Late reply after timeout/cancel; the caller already gave up.
            return;
        };
        let outcome = if let Some(error) = object.get("error") {
            let rpc: RpcError =
                serde_json::from_value(error.clone()).unwrap_or_else(|_| RpcError {
                    code: -32603,
                    message: error.to_string(),
                    data: None,
                });
            Err(IpcError::Rpc(rpc))
        } else {
            Ok(object.get("result").cloned().unwrap_or(Value::Null))
        };
        let _ = pending.tx.send(outcome);
    }

    fn exit_code_and_reap(&self) -> Option<i32> {
        let deadline = Instant::now() + Duration::from_millis(800);
        loop {
            {
                let mut guard = self.child.lock().unwrap();
                let child = guard.as_mut()?;
                match child.try_wait() {
                    Ok(Some(status)) => return status.code(),
                    Ok(None) => {}
                    Err(_) => return None,
                }
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    return child.wait().ok().and_then(|status| status.code());
                }
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn on_eof(&self) {
        let code = self.exit_code_and_reap();
        let stderr_tail = self
            .stderr_tail
            .lock()
            .unwrap()
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .join("\n");
        let pending: Vec<Pending> = {
            let mut map = self.pending.lock().unwrap();
            map.drain().map(|(_, pending)| pending).collect()
        };
        for pending in pending {
            let _ = pending.tx.send(Err(IpcError::BackendExited {
                code,
                stderr_tail: stderr_tail.clone(),
            }));
        }
        let _ = self
            .event_tx
            .send(BackendEvent::Closed { code, stderr_tail });
    }

    fn write_frame(&self, value: &Value) -> Result<(), IpcError> {
        let mut data =
            serde_json::to_vec(value).map_err(|error| IpcError::Protocol(error.to_string()))?;
        data.push(b'\n');
        let mut guard = self.stdin.lock().unwrap();
        let Some(stdin) = guard.as_mut() else {
            return Err(IpcError::Closed);
        };
        stdin
            .write_all(&data)
            .and_then(|_| stdin.flush())
            .map_err(|error| IpcError::Io(format!("write backend stdin: {error}")))
    }

    fn request_raw(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, IpcError> {
        if self.closing.load(Ordering::SeqCst) {
            return Err(IpcError::Closed);
        }
        let timeout = timeout.clamp(Duration::from_millis(1), MAX_TIMEOUT);
        let timeout_ms = (timeout.as_millis() as u64).max(1);
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        self.pending.lock().unwrap().insert(id, Pending { tx });

        let frame = if params.is_null() {
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": method,
                "timeout_ms": timeout_ms,
            })
        } else {
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": method,
                "params": params,
                "timeout_ms": timeout_ms,
            })
        };
        if let Err(error) = self.write_frame(&frame) {
            self.pending.lock().unwrap().remove(&id);
            return Err(error);
        }

        match rx.recv_timeout(timeout) {
            Ok(outcome) => outcome,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                // Drop the pending entry first so a late reply is ignored, then
                // notify the backend so it can release the handler promptly.
                self.pending.lock().unwrap().remove(&id);
                let _ = self.write_frame(&json!({
                    "jsonrpc": "2.0",
                    "method": "$/cancel",
                    "params": {"id": id},
                }));
                Err(timeout_error(method, timeout))
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(IpcError::Closed),
        }
    }

    fn force_stop_child(&self) {
        let _ = self.stdin.lock().unwrap().take();
        if let Some(mut child) = self.child.lock().unwrap().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    fn shutdown(&self) {
        if self.shutdown_started.swap(true, Ordering::SeqCst) {
            return;
        }
        // Ask politely; a dead or wedged backend falls through to the kill path.
        let _ = self.request_raw("system.shutdown", Value::Null, Duration::from_millis(2000));
        self.closing.store(true, Ordering::SeqCst);
        let _ = self.stdin.lock().unwrap().take();

        let deadline = Instant::now() + Duration::from_millis(2500);
        loop {
            let exited = {
                let mut guard = self.child.lock().unwrap();
                let Some(child) = guard.as_mut() else {
                    break;
                };
                matches!(child.try_wait(), Ok(Some(_)) | Err(_))
            };
            if exited {
                break;
            }
            if Instant::now() >= deadline {
                let mut guard = self.child.lock().unwrap();
                if let Some(mut child) = guard.take() {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        if let Some(mut child) = self.child.lock().unwrap().take() {
            let _ = child.try_wait();
            let _ = child.wait();
        }
        if let Some(handle) = self.reader.lock().unwrap().take() {
            let _ = handle.join();
        }
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn debug_log(args: std::fmt::Arguments<'_>) {
    if crate::env_compat::env_var("IPC_DEBUG").is_some() {
        eprintln!("[linkpilot-ipc] {args}");
    }
}

/// A cheaply cloneable client for one backend process.
///
/// Clones share the same pipes and event stream. Calls are thread-safe; slow
/// calls should run on a worker thread so the UI thread never blocks.
#[derive(Clone)]
pub struct BackendClient {
    inner: Arc<Inner>,
    handshake: Arc<HandshakeResult>,
}

impl BackendClient {
    /// Spawns the backend, starts reader threads and performs `system.handshake`.
    ///
    /// The returned receiver delivers backend events (`event` notifications)
    /// and one final [`BackendEvent::Closed`] when stdout reaches EOF.
    pub fn spawn(config: BackendConfig) -> Result<(Self, Receiver<BackendEvent>), IpcError> {
        let mut command = Command::new(&config.program);
        command
            .args(&config.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (key, value) in &config.env {
            command.env(key, value);
        }
        configure_command(&mut command);

        let mut child = command.spawn().map_err(|error| {
            IpcError::Io(format!("spawn {}: {error}", config.program.display()))
        })?;
        let pid = child.id();
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| IpcError::Io("backend stdin pipe was not created".into()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| IpcError::Io("backend stdout pipe was not created".into()))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| IpcError::Io("backend stderr pipe was not created".into()))?;

        let (event_tx, event_rx) = mpsc::channel();
        let inner = Arc::new(Inner {
            child: Mutex::new(Some(child)),
            stdin: Mutex::new(Some(stdin)),
            pending: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
            event_tx,
            event_rx: Mutex::new(Some(event_rx)),
            stderr_tail: Mutex::new(VecDeque::new()),
            reader: Mutex::new(None),
            closing: AtomicBool::new(false),
            shutdown_started: AtomicBool::new(false),
            default_timeout: config
                .default_timeout
                .clamp(Duration::from_millis(1), MAX_TIMEOUT),
            pid,
        });

        {
            let inner = Arc::clone(&inner);
            thread::Builder::new()
                .name("linkpilot-ipc-stderr".into())
                .spawn(move || {
                    for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                        let line = line.trim_end().to_string();
                        if line.is_empty() {
                            continue;
                        }
                        debug_log(format_args!("{line}"));
                        let mut tail = inner.stderr_tail.lock().unwrap();
                        while tail.len() >= 40 {
                            tail.pop_front();
                        }
                        tail.push_back(line);
                    }
                })
                .map_err(|error| IpcError::Io(format!("spawn stderr reader: {error}")))?;
        }

        {
            let reader_inner = Arc::clone(&inner);
            let handle = thread::Builder::new()
                .name("linkpilot-ipc-stdout".into())
                .spawn(move || {
                    let reader = BufReader::new(stdout);
                    for line in reader.lines() {
                        match line {
                            Ok(line) => {
                                if !line.trim().is_empty() {
                                    reader_inner.handle_line(&line);
                                }
                            }
                            Err(_) => break,
                        }
                    }
                    reader_inner.on_eof();
                })
                .map_err(|error| IpcError::Io(format!("spawn stdout reader: {error}")))?;
            *inner.reader.lock().unwrap() = Some(handle);
        }

        let params = json!({
            "protocol_version": PROTOCOL_VERSION,
            "client_name": CLIENT_NAME,
            "client_version": env!("CARGO_PKG_VERSION"),
        });
        let raw = match inner.request_raw("system.handshake", params, Duration::from_secs(5)) {
            Ok(raw) => raw,
            Err(error) => {
                inner.force_stop_child();
                return Err(error);
            }
        };
        let handshake: HandshakeResult = match serde_json::from_value(raw) {
            Ok(handshake) => handshake,
            Err(error) => {
                inner.force_stop_child();
                return Err(IpcError::Protocol(format!(
                    "invalid handshake result: {error}"
                )));
            }
        };
        if handshake.protocol_version != PROTOCOL_VERSION {
            inner.force_stop_child();
            return Err(IpcError::Protocol(format!(
                "protocol mismatch: backend speaks {} but client speaks {}",
                handshake.protocol_version, PROTOCOL_VERSION
            )));
        }

        let events = inner
            .event_rx
            .lock()
            .unwrap()
            .take()
            .expect("event receiver taken once");
        Ok((
            BackendClient {
                inner,
                handshake: Arc::new(handshake),
            },
            events,
        ))
    }

    /// Convenience: resolve the backend executable and spawn it.
    pub fn from_env() -> Result<(Self, Receiver<BackendEvent>), IpcError> {
        let config = BackendConfig::from_env()?;
        Self::spawn(config)
    }

    /// Handshake result negotiated with this backend.
    pub fn handshake(&self) -> &HandshakeResult {
        &self.handshake
    }

    pub fn pid(&self) -> u32 {
        self.inner.pid
    }

    pub fn is_closed(&self) -> bool {
        self.inner.closing.load(Ordering::SeqCst)
    }

    /// Sends one request. `timeout` defaults to the configured timeout.
    pub fn request(
        &self,
        method: &str,
        params: Value,
        timeout: Option<Duration>,
    ) -> Result<Value, IpcError> {
        let timeout = timeout.unwrap_or(self.inner.default_timeout);
        self.inner.request_raw(method, params, timeout)
    }

    /// Sends `system.shutdown`, closes stdin and waits for the process to exit.
    /// Kills it if it does not exit within about 2.5 seconds. Idempotent.
    pub fn shutdown(&self) {
        self.inner.shutdown();
    }

    // ---- typed helpers for the Phase 0 method surface -------------------

    pub fn ping(&self) -> Result<PingResult, IpcError> {
        parse_result(self.request("system.ping", Value::Null, None)?)
    }

    pub fn settings_snapshot(&self) -> Result<SettingsSnapshot, IpcError> {
        parse_result(self.request("settings.snapshot", Value::Null, None)?)
    }

    pub fn engine_snapshot(&self) -> Result<EngineSnapshot, IpcError> {
        parse_result(self.request("engine.snapshot", Value::Null, None)?)
    }

    pub fn engine_snapshot_timeout(&self, timeout: Duration) -> Result<EngineSnapshot, IpcError> {
        parse_result(self.request("engine.snapshot", Value::Null, Some(timeout))?)
    }

    pub fn adapter_list(&self) -> Result<Vec<AdapterView>, IpcError> {
        let result: AdapterListResult =
            parse_result(self.request("adapter.list", Value::Null, None)?)?;
        Ok(result.adapters)
    }

    pub fn blocked_domains_list(&self) -> Result<BlockedDomainSnapshot, IpcError> {
        parse_result(self.request("blockedDomains.list", Value::Null, None)?)
    }

    pub fn blocked_domains_remove(&self, adapter: &str, domain: &str) -> Result<(), IpcError> {
        let _: Value = parse_result(self.request(
            "blockedDomains.remove",
            json!({"adapter": adapter, "domain": domain}),
            None,
        )?)?;
        Ok(())
    }

    pub fn blocked_domains_clear(&self) -> Result<(), IpcError> {
        let _: Value = parse_result(self.request("blockedDomains.clear", Value::Null, None)?)?;
        Ok(())
    }

    pub fn routing_snapshot(&self) -> Result<RoutingSnapshot, IpcError> {
        parse_result(self.request("routing.snapshot", Value::Null, None)?)
    }

    pub fn appearance_load(&self) -> Result<AppearanceDocument, IpcError> {
        let result: AppearanceLoadResult =
            parse_result(self.request("appearance.load", Value::Null, None)?)?;
        if result.payload.trim().is_empty() {
            return Ok(AppearanceDocument::default());
        }
        // The backend returns the stored settings map itself as a JSON string.
        // Tolerate a wrapped `{version, settings}` document as well.
        let value: Value = serde_json::from_str(&result.payload)
            .map_err(|error| IpcError::Protocol(format!("appearance payload: {error}")))?;
        match value {
            Value::Object(map) => {
                if let (Some(Value::Object(settings)), Some(version)) = (
                    map.get("settings"),
                    map.get("version").and_then(Value::as_i64),
                ) {
                    Ok(AppearanceDocument {
                        version: version as i32,
                        settings: Value::Object(settings.clone()),
                        background_file: map
                            .get("background_file")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        background_sha256: map
                            .get("background_sha256")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                    })
                } else {
                    Ok(AppearanceDocument {
                        version: 1,
                        settings: Value::Object(map),
                        background_file: None,
                        background_sha256: None,
                    })
                }
            }
            other => Ok(AppearanceDocument {
                version: 1,
                settings: other,
                background_file: None,
                background_sha256: None,
            }),
        }
    }

    // ---- typed helpers for the Phase 1 method surface ------------------

    fn phase1<T: DeserializeOwned>(
        &self,
        method: &str,
        params: Value,
        timeout: Option<Duration>,
    ) -> Result<T, IpcError> {
        parse_result(self.request(method, params, timeout)?)
    }

    fn phase1_ok(
        &self,
        method: &str,
        params: Value,
        timeout: Option<Duration>,
    ) -> Result<Value, IpcError> {
        self.request(method, params, timeout)
    }

    // Settings / autostart.

    pub fn settings_update(
        &self,
        settings: &AppSettings,
        fields: &[&str],
    ) -> Result<SettingsSnapshot, IpcError> {
        self.phase1(
            "settings.update",
            json!({"settings": settings, "fields": fields}),
            None,
        )
    }

    pub fn settings_set_autostart(&self, enabled: bool) -> Result<SettingsSnapshot, IpcError> {
        self.phase1("settings.setAutostart", json!({"enabled": enabled}), None)
    }

    pub fn settings_set_auto_start_engine(
        &self,
        enabled: bool,
    ) -> Result<SettingsSnapshot, IpcError> {
        self.phase1(
            "settings.setAutoStartEngine",
            json!({"enabled": enabled}),
            None,
        )
    }

    pub fn settings_migrate_legacy(&self) -> Result<SettingsSnapshot, IpcError> {
        self.phase1("settings.migrateLegacy", json!({}), None)
    }

    pub fn settings_rollback_legacy(&self) -> Result<SettingsSnapshot, IpcError> {
        self.phase1("settings.rollbackLegacy", json!({}), None)
    }

    pub fn autostart_get(&self) -> Result<AutostartStatus, IpcError> {
        self.phase1("autostart.get", json!({}), None)
    }

    pub fn autostart_set(&self, enabled: bool) -> Result<SettingsSnapshot, IpcError> {
        self.phase1("autostart.set", json!({"enabled": enabled}), None)
    }

    // Engine.

    pub fn engine_start(&self, mode: Option<&str>) -> Result<EngineSnapshot, IpcError> {
        let params = match mode {
            Some(mode) => json!({"mode": mode}),
            None => json!({}),
        };
        self.phase1("engine.start", params, Some(Duration::from_secs(30)))
    }

    pub fn engine_stop(&self) -> Result<EngineSnapshot, IpcError> {
        self.phase1("engine.stop", json!({}), Some(Duration::from_secs(30)))
    }

    pub fn engine_connections(&self) -> Result<Value, IpcError> {
        self.phase1_ok(
            "engine.connections",
            json!({}),
            Some(Duration::from_secs(20)),
        )
    }

    pub fn engine_tray_status(&self) -> Result<Value, IpcError> {
        self.phase1_ok(
            "engine.trayStatus",
            json!({}),
            Some(Duration::from_secs(20)),
        )
    }

    pub fn engine_save_scheduling(
        &self,
        mode: &str,
        strategy: Option<&str>,
        adapters: &[AdapterView],
    ) -> Result<Vec<AdapterView>, IpcError> {
        let params = json!({
            "mode": mode,
            "strategy": strategy.unwrap_or(""),
            "adapters": adapters,
        });
        let result: AdapterListResult = self.phase1(
            "engine.saveScheduling",
            params,
            Some(Duration::from_secs(20)),
        )?;
        Ok(result.adapters)
    }

    // Adapters.

    pub fn adapter_refresh(&self) -> Result<Vec<AdapterView>, IpcError> {
        let result: AdapterListResult =
            self.phase1("adapter.refresh", json!({}), Some(Duration::from_secs(20)))?;
        Ok(result.adapters)
    }

    pub fn adapter_save_selection(
        &self,
        mode: &str,
        weighted: bool,
        strategy: Option<&str>,
        adapters: &[AdapterView],
    ) -> Result<Vec<AdapterView>, IpcError> {
        let mut params = json!({
            "mode": mode,
            "weighted": weighted,
            "adapters": adapters,
        });
        if let Some(strategy) = strategy {
            params["strategy"] = json!(strategy);
        }
        let result: AdapterListResult = self.phase1(
            "adapter.saveSelection",
            params,
            Some(Duration::from_secs(20)),
        )?;
        Ok(result.adapters)
    }

    // Blocked domains.

    pub fn blocked_domains_add(&self, adapter: &str, domain: &str) -> Result<(), IpcError> {
        let _: Value = self.request(
            "blockedDomains.add",
            json!({"adapter": adapter, "domain": domain}),
            None,
        )?;
        Ok(())
    }

    pub fn blocked_domains_replace_runtime(&self, entries: &[Value]) -> Result<(), IpcError> {
        let _: Value = self.request(
            "blockedDomains.replaceRuntime",
            json!({"entries": entries}),
            Some(Duration::from_secs(20)),
        )?;
        Ok(())
    }

    // Routing / rule sets.

    pub fn routing_save(
        &self,
        rules: &[RoutingRule],
        order: &[String],
        revision: Option<&str>,
    ) -> Result<RoutingSnapshot, IpcError> {
        let mut params = json!({"rules": rules, "order": order});
        if let Some(revision) = revision {
            params["revision"] = json!(revision);
        }
        self.phase1("routing.save", params, Some(Duration::from_secs(20)))
    }

    pub fn routing_validate(
        &self,
        rule: &RoutingRule,
        existing: &[RoutingRule],
    ) -> Result<Value, IpcError> {
        self.phase1_ok(
            "routing.validate",
            json!({"rule": rule, "existing": existing}),
            None,
        )
    }

    pub fn routing_list_processes(&self) -> Result<Vec<String>, IpcError> {
        self.phase1(
            "routing.listProcesses",
            json!({}),
            Some(Duration::from_secs(20)),
        )
    }

    pub fn routing_import(&self, path: &str) -> Result<RoutingSnapshot, IpcError> {
        validate_path(path).map_err(IpcError::Validation)?;
        self.phase1(
            "routing.import",
            json!({"path": path.trim()}),
            Some(Duration::from_secs(30)),
        )
    }

    pub fn routing_export(
        &self,
        rules: &[RoutingRule],
        order: &[String],
        path: &str,
    ) -> Result<String, IpcError> {
        validate_path(path).map_err(IpcError::Validation)?;
        let result: Value = self.request(
            "routing.export",
            json!({"rules": rules, "order": order, "path": path.trim()}),
            Some(Duration::from_secs(30)),
        )?;
        result
            .get("path")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| IpcError::Protocol("routing.export result missing path".into()))
    }

    pub fn rulesets_list(&self) -> Result<Vec<Value>, IpcError> {
        self.phase1("ruleSets.list", json!({}), None)
    }

    pub fn rulesets_entries(
        &self,
        id: &str,
        query: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Value, IpcError> {
        self.phase1_ok(
            "ruleSets.entries",
            json!({"id": id, "query": query, "offset": offset, "limit": limit}),
            Some(Duration::from_secs(20)),
        )
    }

    pub fn rulesets_save(&self, sets: &[Value]) -> Result<Vec<Value>, IpcError> {
        self.phase1(
            "ruleSets.save",
            json!({"sets": sets}),
            Some(Duration::from_secs(30)),
        )
    }

    pub fn rulesets_update(&self, id: &str) -> Result<Vec<Value>, IpcError> {
        self.phase1(
            "ruleSets.update",
            json!({"id": id}),
            Some(Duration::from_secs(30)),
        )
    }

    // Diagnostics / NAT.

    pub fn diagnostics_latest(&self) -> Result<Value, IpcError> {
        self.phase1_ok("diagnostics.latest", json!({}), None)
    }

    pub fn diagnostics_run(&self, adapter_ids: &[String]) -> Result<Value, IpcError> {
        self.request(
            "diagnostics.run",
            json!({"adapter_ids": adapter_ids}),
            Some(Duration::from_secs(90)),
        )
    }

    pub fn diagnostics_cancel(&self) -> Result<Value, IpcError> {
        self.phase1_ok("diagnostics.cancel", json!({}), None)
    }

    pub fn diagnostics_logs(&self) -> Result<Value, IpcError> {
        self.phase1_ok("diagnostics.logs", json!({}), None)
    }

    pub fn diagnostics_export_logs(&self, path: &str) -> Result<String, IpcError> {
        validate_path(path).map_err(IpcError::Validation)?;
        let result: Value =
            self.request("diagnostics.exportLogs", json!({"path": path.trim()}), None)?;
        result
            .get("path")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| IpcError::Protocol("diagnostics.exportLogs result missing path".into()))
    }

    pub fn diagnostics_open_log_directory(&self) -> Result<(), IpcError> {
        let _: Value = self.request("diagnostics.openLogDirectory", json!({}), None)?;
        Ok(())
    }

    pub fn nat_latest(&self) -> Result<Value, IpcError> {
        self.phase1_ok("diagnostics.nat.latest", json!({}), None)
    }

    pub fn nat_run(&self, adapter_id: &str, server_id: Option<&str>) -> Result<Value, IpcError> {
        self.request(
            "diagnostics.nat.run",
            json!({"adapter_id": adapter_id, "server_id": server_id.unwrap_or("")}),
            Some(Duration::from_secs(60)),
        )
    }

    pub fn nat_cancel(&self) -> Result<Value, IpcError> {
        self.phase1_ok("diagnostics.nat.cancel", json!({}), None)
    }

    pub fn nat_servers(&self) -> Result<Value, IpcError> {
        self.phase1_ok("diagnostics.nat.servers", json!({}), None)
    }

    pub fn nat_select_server(&self, id: &str) -> Result<Value, IpcError> {
        self.phase1_ok("diagnostics.nat.selectServer", json!({"id": id}), None)
    }

    pub fn nat_add_server(&self, name: &str, address: &str) -> Result<Value, IpcError> {
        self.phase1_ok(
            "diagnostics.nat.addServer",
            json!({"name": name, "address": address}),
            None,
        )
    }

    pub fn nat_remove_server(&self, id: &str) -> Result<Value, IpcError> {
        self.phase1_ok("diagnostics.nat.removeServer", json!({"id": id}), None)
    }

    pub fn nat_reset_servers(&self) -> Result<Value, IpcError> {
        self.phase1_ok("diagnostics.nat.resetServers", json!({}), None)
    }

    pub fn nat_firewall_state(&self) -> Result<Value, IpcError> {
        self.phase1_ok("diagnostics.nat.firewallState", json!({}), None)
    }

    pub fn nat_allow_firewall(&self) -> Result<Value, IpcError> {
        self.phase1_ok("diagnostics.nat.allowFirewall", json!({}), None)
    }

    // MTU / TUN / WFP.

    pub fn mtu_current(&self, adapter_id: &str) -> Result<Value, IpcError> {
        self.phase1_ok(
            "mtu.current",
            json!({"adapter_id": adapter_id}),
            Some(Duration::from_secs(20)),
        )
    }

    pub fn mtu_detect(&self, adapter_id: &str, target: &str) -> Result<Value, IpcError> {
        self.request(
            "mtu.detect",
            json!({"adapter_id": adapter_id, "target": target}),
            Some(Duration::from_secs(60)),
        )
    }

    pub fn mtu_cancel(&self) -> Result<Value, IpcError> {
        self.phase1_ok("mtu.cancel", json!({}), None)
    }

    pub fn mtu_apply(&self, adapter_id: &str) -> Result<Value, IpcError> {
        self.phase1_ok(
            "mtu.apply",
            json!({"adapter_id": adapter_id}),
            Some(Duration::from_secs(20)),
        )
    }

    pub fn mtu_restore(&self, adapter_id: &str) -> Result<Value, IpcError> {
        self.phase1_ok(
            "mtu.restore",
            json!({"adapter_id": adapter_id}),
            Some(Duration::from_secs(20)),
        )
    }

    pub fn tun_preflight(&self, adapter_ids: &[String]) -> Result<Value, IpcError> {
        self.phase1_ok(
            "tun.preflight",
            json!({"adapter_ids": adapter_ids}),
            Some(Duration::from_secs(30)),
        )
    }

    pub fn tun_latest(&self) -> Result<Value, IpcError> {
        self.phase1_ok("tun.latest", json!({}), None)
    }

    pub fn wfp_repair(&self) -> Result<Value, IpcError> {
        self.phase1_ok("wfp.repair", json!({}), Some(Duration::from_secs(30)))
    }

    // Appearance.

    pub fn appearance_snapshot(&self) -> Result<String, IpcError> {
        let result: Value = self.request("appearance.snapshot", json!({}), None)?;
        result
            .get("payload")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| IpcError::Protocol("appearance.snapshot result missing payload".into()))
    }

    pub fn appearance_update(&self, payload: &str) -> Result<String, IpcError> {
        let result: Value = self.request(
            "appearance.update",
            json!({"payload": payload}),
            Some(Duration::from_secs(20)),
        )?;
        result
            .get("payload")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| IpcError::Protocol("appearance.update result missing payload".into()))
    }

    pub fn appearance_import_wallpaper(
        &self,
        path: &str,
        payload: Option<&str>,
    ) -> Result<String, IpcError> {
        validate_path(path).map_err(IpcError::Validation)?;
        let mut params = json!({"path": path.trim()});
        if let Some(payload) = payload {
            params["payload"] = json!(payload);
        }
        let result: Value = self.request(
            "appearance.importWallpaper",
            params,
            Some(Duration::from_secs(30)),
        )?;
        result
            .get("payload")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| {
                IpcError::Protocol("appearance.importWallpaper result missing payload".into())
            })
    }

    // Updater.

    pub fn updater_check(&self) -> Result<Value, IpcError> {
        self.phase1_ok("updater.check", json!({}), Some(Duration::from_secs(30)))
    }

    pub fn updater_download(&self, release: &Value) -> Result<String, IpcError> {
        let result = self.request(
            "updater.download",
            json!({"release": release}),
            Some(Duration::from_secs(120)),
        )?;
        result
            .get("path")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| IpcError::Protocol("updater.download result missing path".into()))
    }

    pub fn updater_launch_installer(&self, path: &str) -> Result<(), IpcError> {
        validate_path(path).map_err(IpcError::Validation)?;
        let _: Value = self.request(
            "updater.launchInstaller",
            json!({"path": path.trim()}),
            Some(Duration::from_secs(20)),
        )?;
        Ok(())
    }

    pub fn updater_progress(&self) -> Result<Value, IpcError> {
        self.phase1_ok("updater.progress", json!({}), None)
    }

    // Host / system.

    pub fn host_open_directory(&self, path: &str) -> Result<(), IpcError> {
        validate_directory_path(path).map_err(IpcError::Validation)?;
        let _: Value = self.request("host.openDirectory", json!({"path": path.trim()}), None)?;
        Ok(())
    }

    pub fn host_open_url(&self, url: &str) -> Result<(), IpcError> {
        validate_url(url).map_err(IpcError::Validation)?;
        let _: Value = self.request("host.openURL", json!({"url": url.trim()}), None)?;
        Ok(())
    }

    pub fn host_quit(&self) -> Result<(), IpcError> {
        let _: Value = self.request("host.quit", json!({}), None)?;
        Ok(())
    }

    pub fn system_about(&self) -> Result<SystemAbout, IpcError> {
        self.phase1("system.about", json!({}), None)
    }

    // AI assistant.

    pub fn ai_config(&self) -> Result<Value, IpcError> {
        self.phase1_ok("ai.config", json!({}), None)
    }

    pub fn ai_save_config(
        &self,
        config: &Value,
        key: Option<&str>,
        clear_key: bool,
    ) -> Result<Value, IpcError> {
        self.phase1_ok(
            "ai.saveConfig",
            json!({"config": config, "key": key.unwrap_or(""), "clear_key": clear_key}),
            None,
        )
    }

    pub fn ai_models(
        &self,
        config: &Value,
        key: Option<&str>,
        clear_key: bool,
    ) -> Result<Vec<Value>, IpcError> {
        self.phase1(
            "ai.models",
            json!({"config": config, "key": key.unwrap_or(""), "clear_key": clear_key}),
            Some(Duration::from_secs(30)),
        )
    }

    pub fn ai_snapshot(&self, entries_version: u64) -> Result<Value, IpcError> {
        let params = if entries_version == 0 {
            json!({})
        } else {
            json!({"entries_version": entries_version})
        };
        self.phase1_ok("ai.snapshot", params, None)
    }

    pub fn ai_send(&self, text: &str, context: Option<&str>) -> Result<Value, IpcError> {
        self.phase1_ok(
            "ai.send",
            json!({"text": text, "context": context.unwrap_or("")}),
            Some(Duration::from_secs(90)),
        )
    }

    pub fn ai_cancel(&self) -> Result<Value, IpcError> {
        self.phase1_ok("ai.cancel", json!({}), None)
    }

    pub fn ai_decide(&self, id: &str, allow: bool) -> Result<Value, IpcError> {
        self.phase1_ok("ai.decide", json!({"id": id, "allow": allow}), None)
    }

    pub fn ai_clear_history(&self) -> Result<Value, IpcError> {
        self.phase1_ok("ai.clearHistory", json!({}), None)
    }

    pub fn ai_test_connection(&self) -> Result<Value, IpcError> {
        self.phase1_ok(
            "ai.testConnection",
            json!({}),
            Some(Duration::from_secs(30)),
        )
    }

    pub fn ai_mcp_status(&self) -> Result<Value, IpcError> {
        self.phase1_ok("ai.mcpStatus", json!({}), None)
    }

    pub fn ai_enable_mcp(&self, port: i32, read_only: bool) -> Result<Value, IpcError> {
        self.phase1_ok(
            "ai.enableMcp",
            json!({"port": port, "read_only": read_only}),
            None,
        )
    }

    pub fn ai_disable_mcp(&self) -> Result<Value, IpcError> {
        self.phase1_ok("ai.disableMcp", json!({}), None)
    }
}

fn parse_result<T: DeserializeOwned>(value: Value) -> Result<T, IpcError> {
    serde_json::from_value(value)
        .map_err(|error| IpcError::Protocol(format!("decode result: {error}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct TempTree(PathBuf);

    impl TempTree {
        fn new(label: &str) -> Self {
            let unique = format!(
                "linkpilot-ipc-{label}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            );
            let root = std::env::temp_dir().join(unique);
            fs::create_dir_all(&root).unwrap();
            Self(root)
        }
    }

    impl Drop for TempTree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn candidates_cover_installer_sibling_and_dev_layouts() {
        let tree = TempTree::new("candidates");
        let name = backend_exe_name();
        let exe = tree.0.join("install").join("linkpilot-ui.exe");
        let manifest = tree
            .0
            .join("repo")
            .join("ui")
            .join("crates")
            .join("linkpilot-ipc");
        let cwd = tree.0.join("repo");
        let candidates = backend_candidates(Some(&exe), Some(&manifest), Some(&cwd));
        // Installer sibling comes first.
        assert_eq!(candidates[0], tree.0.join("install").join(name));
        assert!(candidates.contains(&exe.parent().unwrap().join("backend").join(name)));
        assert!(candidates.contains(&tree.0.join("repo").join("desktop").join("bin").join(name)));
        assert!(candidates.contains(
            &tree
                .0
                .join("repo")
                .join("ui")
                .join("target")
                .join("release")
                .join(name)
        ));
        assert!(candidates.contains(&cwd.join(name)));
        // De-duplicated.
        let mut unique = candidates.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), candidates.len());
    }

    #[test]
    fn override_wins_and_missing_override_is_reported_alone() {
        let tree = TempTree::new("override");
        let name = backend_exe_name();
        let sibling = tree.0.join(name);
        fs::write(&sibling, b"stub").unwrap();
        let override_path = tree.0.join("custom-backend.exe");
        fs::write(&override_path, b"stub").unwrap();

        let resolved = resolve_backend(
            Some(override_path.as_os_str()),
            Some(&tree.0.join("linkpilot-ui.exe")),
            None,
            None,
        )
        .unwrap();
        assert_eq!(resolved, override_path);

        let missing = tree.0.join("missing-backend.exe");
        let error = resolve_backend(
            Some(missing.as_os_str()),
            Some(&tree.0.join("linkpilot-ui.exe")),
            None,
            None,
        )
        .unwrap_err();
        match error {
            IpcError::BackendNotFound { searched } => {
                assert_eq!(searched, vec![missing.display().to_string()]);
            }
            other => panic!("unexpected error: {other:?}"),
        }
    }

    #[test]
    fn resolution_order_prefers_sibling_then_subdir_then_repo() {
        let tree = TempTree::new("order");
        let name = backend_exe_name();
        let exe = tree.0.join("install").join("linkpilot-ui.exe");
        let sibling = tree.0.join("install").join(name);
        fs::create_dir_all(sibling.parent().unwrap()).unwrap();
        fs::write(&sibling, b"stub").unwrap();
        let subdir = tree.0.join("repo").join("desktop").join("bin").join(name);
        fs::create_dir_all(subdir.parent().unwrap()).unwrap();
        let manifest = tree
            .0
            .join("repo")
            .join("ui")
            .join("crates")
            .join("linkpilot-ipc");

        let resolved = resolve_backend(None, Some(&exe), Some(&manifest), None).unwrap();
        assert_eq!(resolved, sibling);

        fs::remove_file(&sibling).unwrap();
        let subdir_file = tree.0.join("install").join("backend").join(name);
        fs::create_dir_all(subdir_file.parent().unwrap()).unwrap();
        fs::write(&subdir_file, b"stub").unwrap();
        let resolved = resolve_backend(None, Some(&exe), Some(&manifest), None).unwrap();
        assert_eq!(resolved, subdir_file);

        fs::remove_file(&subdir_file).unwrap();
        fs::write(&subdir, b"stub").unwrap();
        let resolved = resolve_backend(None, Some(&exe), Some(&manifest), None).unwrap();
        assert_eq!(resolved, subdir);
    }

    #[test]
    fn cwd_layout_and_missing_report_searched_paths() {
        let tree = TempTree::new("missing");
        let name = backend_exe_name();
        let cwd = tree.0.join("work");
        fs::create_dir_all(&cwd).unwrap();
        let error = resolve_backend(None, None, None, Some(&cwd)).unwrap_err();
        match error {
            IpcError::BackendNotFound { searched } => {
                assert!(searched.contains(&cwd.join(name).display().to_string()));
                assert!(searched.contains(
                    &cwd.join("desktop")
                        .join("bin")
                        .join(name)
                        .display()
                        .to_string()
                ));
                assert!(!searched.is_empty());
            }
            other => panic!("unexpected error: {other:?}"),
        }
        let nested = cwd.join("desktop").join("bin").join(name);
        fs::create_dir_all(nested.parent().unwrap()).unwrap();
        fs::write(&nested, b"stub").unwrap();
        let resolved = resolve_backend(None, None, None, Some(&cwd)).unwrap();
        assert_eq!(resolved, nested);
    }
}
