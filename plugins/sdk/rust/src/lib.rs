//! Rust SDK for the LinkPilot plugin protocol v1 (`linkpilot-plugin-v1`).
//!
//! Plugins are standalone executables that exchange newline-delimited
//! JSON-RPC 2.0 messages on stdin/stdout and write diagnostics to stderr.
//! This crate has no external dependencies: it ships a small JSON
//! parser/serializer so plugins can be built offline with only a Rust
//! toolchain.
//!
//! ```no_run
//! use linkpilot_plugin_sdk::{
//!     serve_or_exit, HostClient, HookParams, InitializeParams, JsonValue, Plugin, PluginError,
//! };
//!
//! struct ExamplePlugin;
//!
//! impl Plugin for ExamplePlugin {
//!     fn initialize(
//!         &self,
//!         host: &HostClient,
//!         params: &InitializeParams,
//!     ) -> Result<(), PluginError> {
//!         host.log("info", &format!("initialized {}", params.plugin.id))?;
//!         Ok(())
//!     }
//!
//!     fn handle(
//!         &self,
//!         _host: &HostClient,
//!         hook: &str,
//!         params: &HookParams,
//!     ) -> Result<JsonValue, PluginError> {
//!         if hook != "routing.rules" {
//!             return Err(PluginError::new(format!("不支持的钩子：{hook}")));
//!         }
//!         let mut rules = Vec::new();
//!         if let Some(domains) = params.config.get("domains").and_then(JsonValue::as_array) {
//!             for domain in domains.iter().filter_map(JsonValue::as_str) {
//!                 rules.push(JsonValue::object([
//!                     ("match_type", JsonValue::from("domain")),
//!                     ("value", JsonValue::from(domain)),
//!                 ]));
//!             }
//!         }
//!         Ok(JsonValue::object([("rules", JsonValue::Array(rules))]))
//!     }
//! }
//!
//! fn main() {
//!     serve_or_exit(ExamplePlugin);
//! }
//! ```
//!
//! Errors returned from [`Plugin`] handlers become JSON-RPC errors with code
//! `-32000`; the plugin process stays alive. Protocol violations (oversized
//! input lines, stdin read errors) end [`serve`] with an error. The host
//! enforces hook timeouts, shutdown timeouts and protocol validation by
//! terminating the process when needed.

mod json;

use std::collections::HashMap;
use std::fmt;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub use json::{JsonError, JsonObject, JsonValue};

/// Protocol identifier expected by `plugin.initialize`.
pub const PROTOCOL_VERSION: &str = "linkpilot-plugin-v1";
/// Maximum JSONL line length accepted from the host (matching the host limit).
pub const MAX_LINE_BYTES: usize = 1 << 20;
/// Default timeout for a reverse host call when the host does not answer.
pub const HOST_CALL_TIMEOUT: Duration = Duration::from_secs(5);

/// Plugin identity and granted permissions received in `plugin.initialize`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PluginInfo {
    pub id: String,
    pub version: String,
    pub permissions: Vec<String>,
}

/// Parameters of the `plugin.initialize` request.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InitializeParams {
    pub protocol: String,
    pub host_api: String,
    pub plugin: PluginInfo,
    pub config: JsonObject,
    pub host_methods: Vec<String>,
}

/// Parameters of a hook request (`hooks/<name>`).
#[derive(Debug, Clone, PartialEq)]
pub struct HookParams {
    pub config: JsonObject,
    pub context: JsonValue,
}

impl Default for HookParams {
    fn default() -> Self {
        Self {
            config: JsonObject::new(),
            context: JsonValue::Null,
        }
    }
}

/// Error returned by plugin callbacks and host interactions.
///
/// The message is sent to the host as the JSON-RPC error message (code
/// `-32000` for hook errors).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginError {
    message: String,
}

impl PluginError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for PluginError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for PluginError {}

impl From<&str> for PluginError {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

impl From<String> for PluginError {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

impl From<io::Error> for PluginError {
    fn from(value: io::Error) -> Self {
        Self::new(value.to_string())
    }
}

/// Error that ends the protocol loop (oversized line or stdin read failure).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtocolError {
    message: String,
}

impl ProtocolError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ProtocolError {}

/// Plugin callbacks. Initialize and shutdown are called once per process
/// lifetime; handle is called for declared hooks and may run concurrently for
/// concurrent hook requests.
pub trait Plugin: Send + Sync + 'static {
    /// Called for `plugin.initialize` after protocol validation.
    fn initialize(
        &self,
        _host: &HostClient,
        _params: &InitializeParams,
    ) -> Result<(), PluginError> {
        Ok(())
    }

    /// Called for `hooks/<hook>`. `hook` is the name without the `hooks/`
    /// prefix (for example `routing.rules`).
    fn handle(
        &self,
        _host: &HostClient,
        hook: &str,
        params: &HookParams,
    ) -> Result<JsonValue, PluginError>;

    /// Called for `plugin.shutdown` before the response is written.
    fn shutdown(&self, _host: &HostClient) -> Result<(), PluginError> {
        Ok(())
    }
}

type InitializeFn =
    Box<dyn Fn(&HostClient, &InitializeParams) -> Result<(), PluginError> + Send + Sync>;
type HandleFn =
    Box<dyn Fn(&HostClient, &str, &HookParams) -> Result<JsonValue, PluginError> + Send + Sync>;
type ShutdownFn = Box<dyn Fn(&HostClient) -> Result<(), PluginError> + Send + Sync>;

/// Optional adapter for small plugins built from closures.
pub struct HandlerFuncs {
    pub initialize: Option<InitializeFn>,
    pub handle: HandleFn,
    pub shutdown: Option<ShutdownFn>,
}

impl HandlerFuncs {
    /// Creates a handler adapter with only a hook callback.
    pub fn new<F>(handle: F) -> Self
    where
        F: Fn(&HostClient, &str, &HookParams) -> Result<JsonValue, PluginError>
            + Send
            + Sync
            + 'static,
    {
        Self {
            initialize: None,
            handle: Box::new(handle),
            shutdown: None,
        }
    }

    /// Sets the initialize callback.
    pub fn with_initialize<F>(mut self, initialize: F) -> Self
    where
        F: Fn(&HostClient, &InitializeParams) -> Result<(), PluginError> + Send + Sync + 'static,
    {
        self.initialize = Some(Box::new(initialize));
        self
    }

    /// Sets the shutdown callback.
    pub fn with_shutdown<F>(mut self, shutdown: F) -> Self
    where
        F: Fn(&HostClient) -> Result<(), PluginError> + Send + Sync + 'static,
    {
        self.shutdown = Some(Box::new(shutdown));
        self
    }
}

impl Plugin for HandlerFuncs {
    fn initialize(&self, host: &HostClient, params: &InitializeParams) -> Result<(), PluginError> {
        match &self.initialize {
            Some(callback) => callback(host, params),
            None => Ok(()),
        }
    }

    fn handle(
        &self,
        host: &HostClient,
        hook: &str,
        params: &HookParams,
    ) -> Result<JsonValue, PluginError> {
        (self.handle)(host, hook, params)
    }

    fn shutdown(&self, host: &HostClient) -> Result<(), PluginError> {
        match &self.shutdown {
            Some(callback) => callback(host),
            None => Ok(()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RpcError {
    code: i32,
    message: String,
}

type HostCallResponse = Result<JsonValue, RpcError>;

struct Shared {
    writer: Mutex<Box<dyn Write + Send>>,
    pending: Mutex<HashMap<String, Sender<HostCallResponse>>>,
    next_id: AtomicU64,
    lifecycle: (Mutex<Lifecycle>, Condvar),
}

struct Lifecycle {
    done: bool,
    finished: Option<Result<(), ProtocolError>>,
}

impl Shared {
    fn new(writer: Box<dyn Write + Send>) -> Self {
        Self {
            writer: Mutex::new(writer),
            pending: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(0),
            lifecycle: (
                Mutex::new(Lifecycle {
                    done: false,
                    finished: None,
                }),
                Condvar::new(),
            ),
        }
    }

    fn write_message(&self, message: &JsonValue) -> io::Result<()> {
        let mut payload = message.to_json_string();
        payload.push('\n');
        let mut writer = self.writer.lock().unwrap_or_else(|err| err.into_inner());
        writer.write_all(payload.as_bytes())?;
        writer.flush()
    }

    fn mark_done(&self) {
        let (lock, condvar) = &self.lifecycle;
        let mut lifecycle = lock.lock().unwrap_or_else(|err| err.into_inner());
        if !lifecycle.done {
            lifecycle.done = true;
            condvar.notify_all();
        }
    }

    fn shutdown(&self) {
        self.mark_done();
        let waiters: Vec<_> = {
            let mut pending = self.pending.lock().unwrap_or_else(|err| err.into_inner());
            pending.drain().map(|(_, sender)| sender).collect()
        };
        for waiter in waiters {
            let _ = waiter.send(Err(RpcError {
                code: -32000,
                message: "插件正在关闭".to_string(),
            }));
        }
    }

    fn finish(&self, result: Result<(), ProtocolError>) {
        let (lock, condvar) = &self.lifecycle;
        let mut lifecycle = lock.lock().unwrap_or_else(|err| err.into_inner());
        lifecycle.finished = Some(result);
        condvar.notify_all();
    }

    fn wait_finished(&self) -> Result<(), ProtocolError> {
        let (lock, condvar) = &self.lifecycle;
        let mut lifecycle = lock.lock().unwrap_or_else(|err| err.into_inner());
        loop {
            if lifecycle.done {
                return Ok(());
            }
            if let Some(result) = lifecycle.finished.take() {
                return result;
            }
            lifecycle = condvar
                .wait(lifecycle)
                .unwrap_or_else(|err| err.into_inner());
        }
    }
}

/// Client for calling the LinkPilot host from inside handlers.
///
/// Cloneable and safe to use from concurrent handlers. Host calls block until
/// the host answers or [`HOST_CALL_TIMEOUT`] elapses.
#[derive(Clone)]
pub struct HostClient {
    shared: Arc<Shared>,
}

impl HostClient {
    /// Writes a message to the host-managed plugin log. `level` should be one
    /// of `debug`, `info`, `warn` or `error` (the host also accepts `warning`
    /// and an empty string). Messages are limited to 4096 bytes by the host.
    pub fn log(&self, level: &str, message: &str) -> Result<(), PluginError> {
        self.call_host(
            "host/log",
            JsonValue::object([
                ("level", JsonValue::from(level)),
                ("message", JsonValue::from(message)),
            ]),
        )
        .map(|_| ())
    }

    /// Reads a JSON value from the plugin's private storage namespace.
    /// Returns [`JsonValue::Null`] when the key does not exist. Requires the
    /// `storage` permission in `plugin.json`.
    pub fn storage_get(&self, key: &str) -> Result<JsonValue, PluginError> {
        let result = self.call_host(
            "host/storage.get",
            JsonValue::object([("key", JsonValue::from(key))]),
        )?;
        match result {
            JsonValue::Null => Ok(JsonValue::Null),
            JsonValue::Object(mut object) => Ok(object.remove("value").unwrap_or(JsonValue::Null)),
            _ => Err(PluginError::new("解析宿主存储响应失败：结果不是对象")),
        }
    }

    /// Persists a JSON value under `key`. Requires the `storage` permission in
    /// `plugin.json`.
    pub fn storage_set(&self, key: &str, value: &JsonValue) -> Result<(), PluginError> {
        self.call_host(
            "host/storage.set",
            JsonValue::object([("key", JsonValue::from(key)), ("value", value.clone())]),
        )
        .map(|_| ())
    }

    fn call_host(&self, method: &str, params: JsonValue) -> Result<JsonValue, PluginError> {
        let id = self.shared.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        let id_text = format!("sdk-{id}");
        let key = JsonValue::from(id_text.as_str()).to_json_string();
        let (sender, receiver) = mpsc::channel();
        {
            let mut pending = self
                .shared
                .pending
                .lock()
                .unwrap_or_else(|err| err.into_inner());
            pending.insert(key.clone(), sender);
        }
        let request = JsonValue::object([
            ("jsonrpc", JsonValue::from("2.0")),
            ("id", JsonValue::from(id_text.as_str())),
            ("method", JsonValue::from(method)),
            ("params", params),
        ]);
        if let Err(error) = self.shared.write_message(&request) {
            self.remove_pending(&key);
            return Err(PluginError::new(error.to_string()));
        }
        let deadline = Instant::now() + HOST_CALL_TIMEOUT;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                self.remove_pending(&key);
                return Err(PluginError::new("宿主调用超时"));
            }
            match receiver.recv_timeout(remaining) {
                Ok(Ok(result)) => return Ok(result),
                Ok(Err(rpc_error)) => return Err(PluginError::new(rpc_error.message)),
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    self.remove_pending(&key);
                    return Err(PluginError::new("宿主调用超时"));
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    self.remove_pending(&key);
                    return Err(PluginError::new("插件正在关闭"));
                }
            }
        }
    }

    fn remove_pending(&self, key: &str) {
        let mut pending = self
            .shared
            .pending
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        pending.remove(key);
    }
}

struct Server<P: Plugin> {
    plugin: Arc<P>,
    shared: Arc<Shared>,
}

/// Runs the plugin protocol on stdin/stdout until `plugin.shutdown` is
/// received or stdin reaches EOF.
pub fn serve<P: Plugin>(plugin: P) -> Result<(), ProtocolError> {
    serve_io(plugin, io::stdin(), io::stdout())
}

/// Runs the plugin protocol on the provided reader/writer. Useful for tests
/// and embedding; `writer` receives only protocol messages.
pub fn serve_io<P, R, W>(plugin: P, reader: R, writer: W) -> Result<(), ProtocolError>
where
    P: Plugin,
    R: Read + Send + 'static,
    W: Write + Send + 'static,
{
    let shared = Arc::new(Shared::new(Box::new(writer)));
    let server = Arc::new(Server {
        plugin: Arc::new(plugin),
        shared: Arc::clone(&shared),
    });

    let reader_server = Arc::clone(&server);
    thread::spawn(move || {
        let result = reader_server.read_loop(reader);
        if let Err(error) = &result {
            reader_server.shared.finish(Err(error.clone()));
        } else {
            reader_server.shared.finish(Ok(()));
        }
    });

    shared.wait_finished()
}

/// Runs [`serve`] and exits with status 1 when the protocol loop fails.
pub fn serve_or_exit<P: Plugin>(plugin: P) {
    if let Err(error) = serve(plugin) {
        eprintln!("linkpilot-plugin-sdk: {error}");
        std::process::exit(1);
    }
}

enum ReadLineError {
    TooLong,
    Io(io::Error),
}

struct BoundedLine {
    line: Vec<u8>,
    eof: bool,
}

fn read_bounded_line<R: Read>(
    reader: &mut BufReader<R>,
    limit: usize,
) -> Result<BoundedLine, ReadLineError> {
    let mut buffer: Vec<u8> = Vec::new();
    loop {
        let available = reader.fill_buf().map_err(ReadLineError::Io)?;
        if available.is_empty() {
            trim_line_end(&mut buffer);
            if buffer.len() > limit {
                return Err(ReadLineError::TooLong);
            }
            return Ok(BoundedLine {
                line: buffer,
                eof: true,
            });
        }
        if let Some(newline) = available.iter().position(|&byte| byte == b'\n') {
            if buffer.len() + newline > limit + 1 {
                return Err(ReadLineError::TooLong);
            }
            buffer.extend_from_slice(&available[..newline]);
            reader.consume(newline + 1);
            trim_line_end(&mut buffer);
            if buffer.len() > limit {
                return Err(ReadLineError::TooLong);
            }
            return Ok(BoundedLine {
                line: buffer,
                eof: false,
            });
        }
        let length = available.len();
        if buffer.len() + length > limit + 1 {
            return Err(ReadLineError::TooLong);
        }
        buffer.extend_from_slice(available);
        reader.consume(length);
    }
}

fn trim_line_end(buffer: &mut Vec<u8>) {
    while matches!(buffer.last(), Some(b'\r') | Some(b'\n')) {
        buffer.pop();
    }
}

fn line_has_content(line: &[u8]) -> bool {
    match std::str::from_utf8(line) {
        Ok(text) => !text.trim().is_empty(),
        Err(_) => !line.is_empty(),
    }
}

impl<P: Plugin> Server<P> {
    fn host_client(&self) -> HostClient {
        HostClient {
            shared: Arc::clone(&self.shared),
        }
    }

    fn read_loop<R: Read>(self: &Arc<Self>, reader: R) -> Result<(), ProtocolError> {
        let mut buffered = BufReader::new(reader);
        loop {
            match read_bounded_line(&mut buffered, MAX_LINE_BYTES) {
                Ok(chunk) => {
                    if line_has_content(&chunk.line) {
                        self.handle_line(&chunk.line);
                    }
                    if chunk.eof {
                        self.shared.shutdown();
                        return Ok(());
                    }
                }
                Err(ReadLineError::TooLong) => {
                    return Err(ProtocolError::new("输入消息超过 1 MiB 限制"));
                }
                Err(ReadLineError::Io(error)) => {
                    return Err(ProtocolError::new(format!("读取标准输入失败：{error}")));
                }
            }
        }
    }

    fn handle_line(self: &Arc<Self>, line: &[u8]) {
        let parsed = match std::str::from_utf8(line) {
            Ok(text) => JsonValue::parse(text),
            Err(_) => Err(JsonError::from("invalid UTF-8")),
        };
        let object = match parsed {
            Ok(JsonValue::Object(object)) => object,
            _ => {
                eprintln!("linkpilot-plugin-sdk: 忽略无效 JSON 行");
                return;
            }
        };
        let id = object.get("id").cloned();
        let method = object
            .get("method")
            .and_then(JsonValue::as_str)
            .unwrap_or("");

        if !method.is_empty() {
            if method == "plugin.shutdown" {
                let server = Arc::clone(self);
                let id = id;
                thread::spawn(move || server.handle_shutdown(id));
            } else {
                let server = Arc::clone(self);
                let method = method.to_string();
                thread::spawn(move || server.handle_request(method, id, object.get("params")));
            }
            return;
        }

        let key = match id {
            Some(value) => value.to_json_string(),
            None => String::new(),
        };
        let waiter = {
            let mut pending = self
                .shared
                .pending
                .lock()
                .unwrap_or_else(|err| err.into_inner());
            pending.remove(&key)
        };
        let Some(waiter) = waiter else {
            return;
        };
        let response = match object.get("error") {
            Some(error) if !error.is_null() => match parse_rpc_error(error) {
                Some(rpc_error) => Err(rpc_error),
                None => Ok(object.get("result").cloned().unwrap_or(JsonValue::Null)),
            },
            _ => Ok(object.get("result").cloned().unwrap_or(JsonValue::Null)),
        };
        let _ = waiter.send(response);
    }

    fn handle_request(
        self: &Arc<Self>,
        method: String,
        id: Option<JsonValue>,
        params: Option<&JsonValue>,
    ) {
        let host = self.host_client();
        let mut result: Option<JsonValue> = None;
        let mut rpc_error: Option<RpcError> = None;
        match method.as_str() {
            "plugin.initialize" => match decode_initialize_params(params) {
                Err(message) => {
                    rpc_error = Some(RpcError {
                        code: -32602,
                        message: format!("初始化参数无效：{message}"),
                    });
                }
                Ok(initialize) if initialize.protocol != PROTOCOL_VERSION => {
                    rpc_error = Some(RpcError {
                        code: -32000,
                        message: format!("不支持的插件协议：{}", initialize.protocol),
                    });
                }
                Ok(initialize) => match self.plugin.initialize(&host, &initialize) {
                    Ok(()) => result = Some(JsonValue::object([])),
                    Err(error) => {
                        rpc_error = Some(RpcError {
                            code: -32000,
                            message: error.to_string(),
                        });
                    }
                },
            },
            "plugin.shutdown" => {
                result = Some(JsonValue::object([]));
            }
            _ => {
                if let Some(hook) = method.strip_prefix("hooks/") {
                    match decode_hook_params(params) {
                        Err(message) => {
                            rpc_error = Some(RpcError {
                                code: -32602,
                                message: format!("钩子参数无效：{message}"),
                            });
                        }
                        Ok(hook_params) => match self.plugin.handle(&host, hook, &hook_params) {
                            Ok(value) => {
                                result = Some(if value.is_null() {
                                    JsonValue::object([])
                                } else {
                                    value
                                });
                            }
                            Err(error) => {
                                rpc_error = Some(RpcError {
                                    code: -32000,
                                    message: error.to_string(),
                                });
                            }
                        },
                    }
                } else {
                    rpc_error = Some(RpcError {
                        code: -32601,
                        message: format!("未找到方法：{method}"),
                    });
                }
            }
        }
        let response = if let Some(error) = rpc_error {
            error_response(id, error)
        } else {
            success_response(id, result.unwrap_or_else(|| JsonValue::object([])))
        };
        if let Err(error) = self.shared.write_message(&response) {
            eprintln!("linkpilot-plugin-sdk: {error}");
        }
    }

    fn handle_shutdown(self: &Arc<Self>, id: Option<JsonValue>) {
        let host = self.host_client();
        let response = match self.plugin.shutdown(&host) {
            Ok(()) => success_response(id, JsonValue::object([])),
            Err(error) => error_response(
                id,
                RpcError {
                    code: -32000,
                    message: error.to_string(),
                },
            ),
        };
        let _ = self.shared.write_message(&response);
        self.shared.shutdown();
    }
}

fn parse_rpc_error(value: &JsonValue) -> Option<RpcError> {
    let object = value.as_object()?;
    let code = object.get("code")?.as_i64()?;
    let code = i32::try_from(code).ok()?;
    let message = object.get("message")?.as_str()?.to_string();
    Some(RpcError { code, message })
}

fn success_response(id: Option<JsonValue>, result: JsonValue) -> JsonValue {
    let mut object = JsonObject::new();
    object.insert("jsonrpc".to_string(), JsonValue::from("2.0"));
    if let Some(id) = id {
        object.insert("id".to_string(), id);
    }
    object.insert("result".to_string(), result);
    JsonValue::Object(object)
}

fn error_response(id: Option<JsonValue>, error: RpcError) -> JsonValue {
    let mut object = JsonObject::new();
    object.insert("jsonrpc".to_string(), JsonValue::from("2.0"));
    if let Some(id) = id {
        object.insert("id".to_string(), id);
    }
    object.insert(
        "error".to_string(),
        JsonValue::object([
            ("code", JsonValue::from(error.code)),
            ("message", JsonValue::from(error.message)),
        ]),
    );
    JsonValue::Object(object)
}

fn params_object(params: Option<&JsonValue>) -> Result<JsonObject, String> {
    match params {
        None | Some(JsonValue::Null) => Ok(JsonObject::new()),
        Some(JsonValue::Object(object)) => Ok(object.clone()),
        Some(_) => Err("params 必须是对象".to_string()),
    }
}

fn optional_string(object: &JsonObject, key: &str) -> Result<Option<String>, String> {
    match object.get(key) {
        None | Some(JsonValue::Null) => Ok(None),
        Some(JsonValue::String(value)) => Ok(Some(value.clone())),
        Some(_) => Err(format!("字段 {key} 必须是字符串")),
    }
}

fn optional_string_array(object: &JsonObject, key: &str) -> Result<Vec<String>, String> {
    match object.get(key) {
        None | Some(JsonValue::Null) => Ok(Vec::new()),
        Some(JsonValue::Array(items)) => items
            .iter()
            .map(|item| match item {
                JsonValue::String(value) => Ok(value.clone()),
                _ => Err(format!("字段 {key} 的数组元素必须是字符串")),
            })
            .collect(),
        Some(_) => Err(format!("字段 {key} 必须是数组")),
    }
}

fn object_field(object: &JsonObject, key: &str) -> Result<Option<JsonObject>, String> {
    match object.get(key) {
        None | Some(JsonValue::Null) => Ok(None),
        Some(JsonValue::Object(value)) => Ok(Some(value.clone())),
        Some(_) => Err(format!("字段 {key} 必须是对象")),
    }
}

fn decode_initialize_params(params: Option<&JsonValue>) -> Result<InitializeParams, String> {
    let object = params_object(params)?;
    let protocol = optional_string(&object, "protocol")?.unwrap_or_default();
    let host_api = optional_string(&object, "host_api")?.unwrap_or_default();
    let plugin = match object_field(&object, "plugin")? {
        Some(plugin) => PluginInfo {
            id: optional_string(&plugin, "id")?.unwrap_or_default(),
            version: optional_string(&plugin, "version")?.unwrap_or_default(),
            permissions: optional_string_array(&plugin, "permissions")?,
        },
        None => PluginInfo::default(),
    };
    let config = object_field(&object, "config")?.unwrap_or_default();
    let host_methods = optional_string_array(&object, "host_methods")?;
    Ok(InitializeParams {
        protocol,
        host_api,
        plugin,
        config,
        host_methods,
    })
}

fn decode_hook_params(params: Option<&JsonValue>) -> Result<HookParams, String> {
    let object = params_object(params)?;
    let config = object_field(&object, "config")?.unwrap_or_default();
    let context = object.get("context").cloned().unwrap_or(JsonValue::Null);
    Ok(HookParams { config, context })
}
