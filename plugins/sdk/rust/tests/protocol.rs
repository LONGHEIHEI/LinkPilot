use linkpilot_plugin_sdk::{
    serve_io, HookParams, HostClient, InitializeParams, JsonObject, JsonValue, Plugin, PluginError,
    ProtocolError,
};
use std::collections::BTreeMap;
use std::io::{self, Cursor, Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

struct ChannelReader {
    rx: Receiver<Vec<u8>>,
    current: Vec<u8>,
    offset: usize,
}

impl ChannelReader {
    fn new(rx: Receiver<Vec<u8>>) -> Self {
        Self {
            rx,
            current: Vec::new(),
            offset: 0,
        }
    }
}

impl Read for ChannelReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        loop {
            if self.offset < self.current.len() {
                let count = out.len().min(self.current.len() - self.offset);
                out[..count].copy_from_slice(&self.current[self.offset..self.offset + count]);
                self.offset += count;
                return Ok(count);
            }
            match self.rx.recv() {
                Ok(chunk) => {
                    self.current = chunk;
                    self.offset = 0;
                    if self.current.is_empty() {
                        continue;
                    }
                }
                Err(_) => return Ok(0),
            }
        }
    }
}

#[derive(Default)]
struct HostState {
    buffer: Vec<u8>,
    responses: Vec<JsonValue>,
    reverse_calls: Vec<JsonValue>,
    storage: BTreeMap<String, JsonValue>,
    deny_storage: bool,
}

struct HostHarness {
    state: Mutex<HostState>,
    condvar: Condvar,
    to_plugin: Mutex<Option<Sender<Vec<u8>>>>,
}

impl HostHarness {
    fn new(to_plugin: Sender<Vec<u8>>) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(HostState::default()),
            condvar: Condvar::new(),
            to_plugin: Mutex::new(Some(to_plugin)),
        })
    }

    fn send_line(&self, line: &str) {
        let guard = self.to_plugin.lock().unwrap();
        if let Some(sender) = guard.as_ref() {
            sender
                .send(format!("{line}\n").into_bytes())
                .expect("plugin input channel closed");
        }
    }

    fn send_json(&self, value: &JsonValue) {
        self.send_line(&value.to_json_string());
    }

    fn close_input(&self) {
        self.to_plugin.lock().unwrap().take();
    }

    fn wait_until(&self, predicate: impl Fn(&HostState) -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut state = self.state.lock().unwrap();
        loop {
            if predicate(&state) {
                return true;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return false;
            }
            let (guard, timeout) = self.condvar.wait_timeout(state, remaining).unwrap();
            state = guard;
            if timeout.timed_out() && !predicate(&state) {
                return false;
            }
        }
    }

    fn response_for(&self, id: i64) -> JsonValue {
        let found = self.wait_until(|state| {
            state
                .responses
                .iter()
                .any(|response| response.get("id").and_then(JsonValue::as_i64) == Some(id))
        });
        assert!(found, "timed out waiting for response id {id}");
        let state = self.state.lock().unwrap();
        state
            .responses
            .iter()
            .find(|response| response.get("id").and_then(JsonValue::as_i64) == Some(id))
            .cloned()
            .expect("response exists")
    }
}

fn host_response(state: &mut HostState, call: &JsonValue) -> Vec<u8> {
    let method = call.get("method").and_then(JsonValue::as_str).unwrap_or("");
    let id = call.get("id").cloned().unwrap_or(JsonValue::Null);
    let params = call.get("params");
    let response = match method {
        "host/log" => success(id, JsonValue::object([])),
        "host/storage.get" if state.deny_storage => {
            error(id, -32003, "permission_denied: storage denied")
        }
        "host/storage.get" => {
            let key = params
                .and_then(|value| value.get("key"))
                .and_then(JsonValue::as_str)
                .unwrap_or("")
                .to_string();
            let stored = state.storage.get(&key).cloned().unwrap_or(JsonValue::Null);
            success(id, JsonValue::object([("value", stored)]))
        }
        "host/storage.set" if state.deny_storage => {
            error(id, -32003, "permission_denied: storage denied")
        }
        "host/storage.set" => {
            let key = params
                .and_then(|value| value.get("key"))
                .and_then(JsonValue::as_str)
                .unwrap_or("")
                .to_string();
            let value = params
                .and_then(|value| value.get("value"))
                .cloned()
                .unwrap_or(JsonValue::Null);
            state.storage.insert(key, value);
            success(id, JsonValue::object([]))
        }
        _ => error(id, -32601, "unknown host method"),
    };
    let mut line = response.to_json_string().into_bytes();
    line.push(b'\n');
    line
}

struct HostWriter {
    harness: Arc<HostHarness>,
}

impl Write for HostWriter {
    fn write(&mut self, input: &[u8]) -> io::Result<usize> {
        let mut pending_lines = Vec::new();
        {
            let mut state = self.harness.state.lock().unwrap();
            state.buffer.extend_from_slice(input);
            while let Some(position) = state.buffer.iter().position(|&byte| byte == b'\n') {
                let line: Vec<u8> = state.buffer.drain(..=position).collect();
                let text = String::from_utf8(line[..line.len() - 1].to_vec())
                    .expect("plugin output must be UTF-8");
                let value = JsonValue::parse(&text).expect("plugin output must be JSON");
                if value.get("method").and_then(JsonValue::as_str).is_some() {
                    state.reverse_calls.push(value.clone());
                    pending_lines.push(host_response(&mut state, &value));
                } else {
                    state.responses.push(value);
                }
            }
        }
        for line in pending_lines {
            let guard = self.harness.to_plugin.lock().unwrap();
            if let Some(sender) = guard.as_ref() {
                sender.send(line).expect("plugin input channel closed");
            }
        }
        self.harness.condvar.notify_all();
        Ok(input.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn success(id: JsonValue, result: JsonValue) -> JsonValue {
    JsonValue::object([
        ("jsonrpc", JsonValue::from("2.0")),
        ("id", id),
        ("result", result),
    ])
}

fn error(id: JsonValue, code: i32, message: &str) -> JsonValue {
    JsonValue::object([
        ("jsonrpc", JsonValue::from("2.0")),
        ("id", id),
        (
            "error",
            JsonValue::object([
                ("code", JsonValue::from(code)),
                ("message", JsonValue::from(message)),
            ]),
        ),
    ])
}

struct TestPlugin {
    shutdown_calls: Arc<AtomicUsize>,
}

impl TestPlugin {
    fn new() -> (Self, Arc<AtomicUsize>) {
        let calls = Arc::new(AtomicUsize::new(0));
        (
            Self {
                shutdown_calls: Arc::clone(&calls),
            },
            calls,
        )
    }
}

impl Plugin for TestPlugin {
    fn initialize(&self, host: &HostClient, params: &InitializeParams) -> Result<(), PluginError> {
        if params.config.get("fail_init").and_then(JsonValue::as_bool) == Some(true) {
            return Err(PluginError::new("init failed"));
        }
        if params.config.get("call_host").and_then(JsonValue::as_bool) == Some(true) {
            host.log("info", "hello host")?;
            let _ = host.storage_get("counter")?;
            host.storage_set("counter", &JsonValue::from(2))?;
        }
        Ok(())
    }

    fn handle(
        &self,
        host: &HostClient,
        hook: &str,
        params: &HookParams,
    ) -> Result<JsonValue, PluginError> {
        match hook {
            "routing.rules" => {
                if params
                    .config
                    .get("call_storage")
                    .and_then(JsonValue::as_bool)
                    == Some(true)
                {
                    let _ = host.storage_get("counter")?;
                }
                let domain = params
                    .config
                    .get("domain")
                    .and_then(JsonValue::as_str)
                    .unwrap_or("example.com");
                Ok(JsonValue::object([(
                    "rules",
                    JsonValue::Array(vec![JsonValue::object([
                        ("match_type", JsonValue::from("domain")),
                        ("value", JsonValue::from(domain)),
                    ])]),
                )]))
            }
            "echo" => Ok(params.context.clone()),
            "empty" => Ok(JsonValue::Null),
            "boom" => Err(PluginError::new("boom failed")),
            "host_log" => {
                host.log("warn", "from hook")?;
                Ok(JsonValue::object([]))
            }
            _ => Err(PluginError::new(format!("unsupported hook: {hook}"))),
        }
    }

    fn shutdown(&self, _host: &HostClient) -> Result<(), PluginError> {
        self.shutdown_calls.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

struct RunningPlugin {
    harness: Arc<HostHarness>,
    handle: Option<thread::JoinHandle<Result<(), ProtocolError>>>,
}

impl RunningPlugin {
    fn start(plugin: TestPlugin) -> Self {
        let (to_plugin, from_host) = mpsc::channel();
        let reader = ChannelReader::new(from_host);
        let harness = HostHarness::new(to_plugin);
        let writer = HostWriter {
            harness: Arc::clone(&harness),
        };
        let handle = thread::spawn(move || serve_io(plugin, reader, writer));
        Self {
            harness,
            handle: Some(handle),
        }
    }

    fn finish(mut self) -> Result<(), ProtocolError> {
        let result = self.handle.take().unwrap().join().expect("plugin thread");
        self.harness.close_input();
        result
    }
}

fn initialize_request(id: i64, config: JsonValue) -> JsonValue {
    JsonValue::object([
        ("jsonrpc", JsonValue::from("2.0")),
        ("id", JsonValue::from(id)),
        ("method", JsonValue::from("plugin.initialize")),
        (
            "params",
            JsonValue::object([
                ("protocol", JsonValue::from("linkpilot-plugin-v1")),
                ("host_api", JsonValue::from("1.0.0")),
                (
                    "plugin",
                    JsonValue::object([
                        ("id", JsonValue::from("linkpilot.test")),
                        ("version", JsonValue::from("1.0.0")),
                        (
                            "permissions",
                            JsonValue::Array(vec![JsonValue::from("storage")]),
                        ),
                    ]),
                ),
                ("config", config),
                (
                    "host_methods",
                    JsonValue::Array(vec![JsonValue::from("host/log")]),
                ),
            ]),
        ),
    ])
}

fn request(id: i64, method: &str, params: Option<JsonValue>) -> JsonValue {
    let mut object = JsonObject::new();
    object.insert("jsonrpc".to_string(), JsonValue::from("2.0"));
    object.insert("id".to_string(), JsonValue::from(id));
    object.insert("method".to_string(), JsonValue::from(method));
    if let Some(params) = params {
        object.insert("params".to_string(), params);
    }
    JsonValue::Object(object)
}

#[test]
fn initialize_hooks_errors_and_shutdown_lifecycle() {
    let (plugin, shutdown_calls) = TestPlugin::new();
    let running = RunningPlugin::start(plugin);

    // CRLF input must be accepted like the host and Go SDK.
    let mut init_line = initialize_request(1, JsonValue::object([])).to_json_string();
    init_line.push_str("\r\n");
    running.harness.send_line(init_line.trim_end_matches('\n'));

    let init = running.harness.response_for(1);
    assert_eq!(init.get("result"), Some(&JsonValue::object([])));
    assert!(init.get("error").is_none());

    running.harness.send_json(&request(
        2,
        "hooks/routing.rules",
        Some(JsonValue::object([
            (
                "config",
                JsonValue::object([("domain", JsonValue::from("docs.rs"))]),
            ),
            ("context", JsonValue::object([])),
        ])),
    ));
    let rules = running.harness.response_for(2);
    let rule = rules
        .get("result")
        .and_then(|result| result.get("rules"))
        .and_then(JsonValue::as_array)
        .and_then(|rules| rules.first())
        .expect("rules result");
    assert_eq!(
        rule.get("value").and_then(JsonValue::as_str),
        Some("docs.rs")
    );

    running.harness.send_json(&request(
        3,
        "hooks/echo",
        Some(JsonValue::object([
            ("config", JsonValue::object([])),
            ("context", JsonValue::object([("n", JsonValue::from(1))])),
        ])),
    ));
    let echoed = running.harness.response_for(3);
    assert_eq!(
        echoed
            .get("result")
            .and_then(|value| value.get("n"))
            .and_then(JsonValue::as_i64),
        Some(1)
    );

    running.harness.send_json(&request(
        4,
        "hooks/empty",
        Some(JsonValue::object([("config", JsonValue::object([]))])),
    ));
    assert_eq!(
        running.harness.response_for(4).get("result"),
        Some(&JsonValue::object([]))
    );

    running.harness.send_json(&request(
        5,
        "hooks/boom",
        Some(JsonValue::object([("config", JsonValue::object([]))])),
    ));
    let boom = running.harness.response_for(5);
    let boom_error = boom.get("error").expect("error response");
    assert_eq!(
        boom_error.get("code").and_then(JsonValue::as_i64),
        Some(-32000)
    );
    assert_eq!(
        boom_error.get("message").and_then(JsonValue::as_str),
        Some("boom failed")
    );
    assert!(boom.get("result").is_none());

    running.harness.send_json(&request(
        6,
        "hooks/unknown.hook",
        Some(JsonValue::object([("config", JsonValue::object([]))])),
    ));
    let unknown_hook = running.harness.response_for(6);
    assert_eq!(
        unknown_hook
            .get("error")
            .and_then(|error| error.get("code"))
            .and_then(JsonValue::as_i64),
        Some(-32000)
    );

    running.harness.send_json(&request(7, "not.a.method", None));
    let unknown_method = running.harness.response_for(7);
    let unknown_error = unknown_method.get("error").expect("unknown method error");
    assert_eq!(
        unknown_error.get("code").and_then(JsonValue::as_i64),
        Some(-32601)
    );
    assert_eq!(
        unknown_error.get("message").and_then(JsonValue::as_str),
        Some("未找到方法：not.a.method")
    );

    running
        .harness
        .send_json(&request(8, "plugin.shutdown", Some(JsonValue::object([]))));
    let shutdown = running.harness.response_for(8);
    assert_eq!(shutdown.get("result"), Some(&JsonValue::object([])));
    assert!(running.finish().is_ok());
    assert_eq!(shutdown_calls.load(Ordering::SeqCst), 1);
}

#[test]
fn initialize_and_hook_param_validation() {
    let (plugin, _) = TestPlugin::new();
    let running = RunningPlugin::start(plugin);

    let wrong_protocol = JsonValue::object([
        ("jsonrpc", JsonValue::from("2.0")),
        ("id", JsonValue::from(1)),
        ("method", JsonValue::from("plugin.initialize")),
        (
            "params",
            JsonValue::object([("protocol", JsonValue::from("linkpilot-plugin-v2"))]),
        ),
    ]);
    running.harness.send_json(&wrong_protocol);
    let response = running.harness.response_for(1);
    let error = response.get("error").expect("protocol error");
    assert_eq!(error.get("code").and_then(JsonValue::as_i64), Some(-32000));
    assert!(error
        .get("message")
        .and_then(JsonValue::as_str)
        .unwrap_or("")
        .contains("不支持的插件协议：linkpilot-plugin-v2"));

    running.harness.send_json(&request(
        2,
        "plugin.initialize",
        Some(JsonValue::Array(vec![])),
    ));
    let response = running.harness.response_for(2);
    let error = response.get("error").expect("invalid params error");
    assert_eq!(error.get("code").and_then(JsonValue::as_i64), Some(-32602));
    assert!(error
        .get("message")
        .and_then(JsonValue::as_str)
        .unwrap_or("")
        .starts_with("初始化参数无效："));

    running.harness.send_json(&request(
        3,
        "hooks/routing.rules",
        Some(JsonValue::Array(vec![])),
    ));
    let response = running.harness.response_for(3);
    let error = response.get("error").expect("invalid hook params error");
    assert_eq!(error.get("code").and_then(JsonValue::as_i64), Some(-32602));
    assert!(error
        .get("message")
        .and_then(JsonValue::as_str)
        .unwrap_or("")
        .starts_with("钩子参数无效："));

    running.harness.send_json(&initialize_request(
        4,
        JsonValue::object([("fail_init", JsonValue::from(true))]),
    ));
    let response = running.harness.response_for(4);
    let error = response.get("error").expect("initialize failure");
    assert_eq!(error.get("code").and_then(JsonValue::as_i64), Some(-32000));
    assert_eq!(
        error.get("message").and_then(JsonValue::as_str),
        Some("init failed")
    );

    running
        .harness
        .send_json(&request(5, "plugin.shutdown", None));
    running.harness.response_for(5);
    assert!(running.finish().is_ok());
}

#[test]
fn reverse_host_calls_and_permission_errors() {
    let (plugin, _) = TestPlugin::new();
    let running = RunningPlugin::start(plugin);
    running
        .harness
        .state
        .lock()
        .unwrap()
        .storage
        .insert("counter".to_string(), JsonValue::from(1));

    running.harness.send_json(&initialize_request(
        1,
        JsonValue::object([("call_host", JsonValue::from(true))]),
    ));
    let init = running.harness.response_for(1);
    assert_eq!(init.get("result"), Some(&JsonValue::object([])));

    {
        let state = running.harness.state.lock().unwrap();
        let methods: Vec<&str> = state
            .reverse_calls
            .iter()
            .filter_map(|call| call.get("method").and_then(JsonValue::as_str))
            .collect();
        assert_eq!(
            methods,
            vec!["host/log", "host/storage.get", "host/storage.set"]
        );
        assert_eq!(state.storage.get("counter"), Some(&JsonValue::from(2)));
        let log_params = state.reverse_calls[0].get("params").unwrap();
        assert_eq!(
            log_params.get("level").and_then(JsonValue::as_str),
            Some("info")
        );
        assert_eq!(
            log_params.get("message").and_then(JsonValue::as_str),
            Some("hello host")
        );
    }

    running.harness.state.lock().unwrap().deny_storage = true;
    running.harness.send_json(&request(
        2,
        "hooks/routing.rules",
        Some(JsonValue::object([
            (
                "config",
                JsonValue::object([
                    ("call_storage", JsonValue::from(true)),
                    ("domain", JsonValue::from("crates.io")),
                ]),
            ),
            ("context", JsonValue::object([])),
        ])),
    ));
    let denied = running.harness.response_for(2);
    let error = denied.get("error").expect("storage permission error");
    assert_eq!(error.get("code").and_then(JsonValue::as_i64), Some(-32000));
    assert_eq!(
        error.get("message").and_then(JsonValue::as_str),
        Some("permission_denied: storage denied")
    );

    running.harness.state.lock().unwrap().deny_storage = false;
    running.harness.send_json(&request(
        3,
        "hooks/host_log",
        Some(JsonValue::object([("config", JsonValue::object([]))])),
    ));
    let logged = running.harness.response_for(3);
    assert_eq!(logged.get("result"), Some(&JsonValue::object([])));

    running
        .harness
        .send_json(&request(4, "plugin.shutdown", None));
    running.harness.response_for(4);
    assert!(running.finish().is_ok());
}

#[test]
fn malformed_lines_are_ignored_and_loop_continues() {
    let (plugin, _) = TestPlugin::new();
    let running = RunningPlugin::start(plugin);

    running.harness.send_line("not json at all");
    running.harness.send_line("   ");
    running.harness.send_line("[]");
    running
        .harness
        .send_json(&initialize_request(1, JsonValue::object([])));
    let init = running.harness.response_for(1);
    assert_eq!(init.get("result"), Some(&JsonValue::object([])));

    running
        .harness
        .send_json(&request(2, "plugin.shutdown", None));
    running.harness.response_for(2);
    assert!(running.finish().is_ok());
}

#[test]
fn oversized_line_and_eof_behavior() {
    struct NoopPlugin;
    impl Plugin for NoopPlugin {
        fn handle(
            &self,
            _host: &HostClient,
            _hook: &str,
            _params: &HookParams,
        ) -> Result<JsonValue, PluginError> {
            panic!("plugin must not be called for oversized input");
        }
    }

    let mut oversized = vec![b'a'; (1 << 20) + 1];
    oversized.push(b'\n');
    let error = serve_io(NoopPlugin, Cursor::new(oversized), Vec::new())
        .expect_err("oversized line must end the loop");
    assert_eq!(error.message(), "输入消息超过 1 MiB 限制");

    let (plugin, shutdown_calls) = TestPlugin::new();
    let result = serve_io(plugin, Cursor::new(Vec::new()), Vec::new());
    assert!(result.is_ok());
    assert_eq!(
        shutdown_calls.load(Ordering::SeqCst),
        0,
        "EOF ends the loop without invoking plugin.shutdown, matching the Go SDK"
    );
}
