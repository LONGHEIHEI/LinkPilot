//! HypoMux desktop shell on CPUI 0.4.0 (Phase 0 vertical slice).
//!
//! The UI is a pure CPU-rendered CPUI application. All HypoMux data comes
//! from the real Go headless backend (`desktop/cmd/hypomux-backend`) over
//! newline-delimited JSON-RPC on stdin/stdout, using the `hypomux-ipc` crate.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use cpui::{
    App, AppControl, Appearance, Color, IconName, Locale, Options, TableColumn, Theme, Tone, Ui,
    Waker, Window,
};
use hypomux_ipc::{
    AdapterView, AppearanceDocument, BackendClient, BackendConfig, BackendEvent,
    BlockedDomainEntry, BlockedDomainSnapshot, EngineSnapshot, EventNotification, HandshakeResult,
    IpcError, RoutingSnapshot, SettingsSnapshot,
};
use serde::de::DeserializeOwned;
use serde_json::Value;

const ACCENT: u32 = 0x2563eb;

// ---------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lang {
    Zh,
    En,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Overview,
    Blocked,
    Routing,
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum LoadKind {
    Ping,
    Settings,
    Engine,
    Adapters,
    Blocked,
    Routing,
    Appearance,
}

impl LoadKind {
    fn label(self) -> &'static str {
        match self {
            LoadKind::Ping => "ping",
            LoadKind::Settings => "settings",
            LoadKind::Engine => "engine",
            LoadKind::Adapters => "adapters",
            LoadKind::Blocked => "blocked",
            LoadKind::Routing => "routing",
            LoadKind::Appearance => "appearance",
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum ToastKind {
    Success,
    Error,
}

#[derive(Clone, Debug)]
struct EventLogEntry {
    seq: u64,
    topic: String,
    emitted_at: String,
    summary: String,
}

enum Msg {
    Reply {
        kind: LoadKind,
        elapsed_ms: u64,
        result: Result<Value, IpcError>,
    },
    RemoveDone {
        adapter: String,
        domain: String,
        result: Result<(), IpcError>,
    },
    ClearDone {
        result: Result<(), IpcError>,
    },
    Event(EventNotification),
    Closed {
        code: Option<i32>,
        stderr_tail: String,
    },
}

fn tr(lang: Lang, zh: &'static str, en: &'static str) -> &'static str {
    if lang == Lang::Zh {
        zh
    } else {
        en
    }
}

fn light_theme() -> Theme {
    Theme::light()
        .with_accent(Color::hex(ACCENT))
        .with_radius(10.0)
}

fn dark_theme() -> Theme {
    Theme::dark()
        .with_accent(Color::hex(0x3b82f6))
        .with_radius(10.0)
}

fn describe_error(error: &IpcError) -> String {
    match error {
        IpcError::Rpc(rpc) => {
            let kind = rpc.kind();
            if kind.is_empty() {
                format!("{} (code {})", rpc.message, rpc.code)
            } else {
                format!("{} (code {}, kind {})", rpc.message, rpc.code, kind)
            }
        }
        other => other.to_string(),
    }
}

fn decode_reply<T: DeserializeOwned>(result: Result<Value, IpcError>) -> Result<T, String> {
    match result {
        Ok(value) => serde_json::from_value(value)
            .map_err(|error| format!("decode error: {error}")),
        Err(error) => Err(describe_error(&error)),
    }
}

fn fetch(client: &BackendClient, kind: LoadKind) -> Result<Value, IpcError> {
    let encoded = match kind {
        LoadKind::Ping => serde_json::to_value(client.ping()?),
        LoadKind::Settings => serde_json::to_value(client.settings_snapshot()?),
        LoadKind::Engine => {
            serde_json::to_value(client.engine_snapshot_timeout(Duration::from_secs(16))?)
        }
        LoadKind::Adapters => serde_json::to_value(client.adapter_list()?),
        LoadKind::Blocked => serde_json::to_value(client.blocked_domains_list()?),
        LoadKind::Routing => serde_json::to_value(client.routing_snapshot()?),
        LoadKind::Appearance => serde_json::to_value(client.appearance_load()?),
    };
    encoded.map_err(|error| IpcError::Protocol(format!("serialize {}: {error}", kind.label())))
}

fn truncate_chars(text: &str, max: usize) -> String {
    let mut out: String = text.chars().take(max).collect();
    if text.chars().count() > max {
        out.push('…');
    }
    out
}

fn summarize_json(value: &Value, max: usize) -> String {
    let compact = serde_json::to_string(value).unwrap_or_else(|_| "<unprintable>".into());
    truncate_chars(&compact.replace('\n', " "), max)
}

fn format_bytes(bytes: i64) -> String {
    if bytes <= 0 {
        return "0 B".into();
    }
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.2} {}", UNITS[unit])
    }
}

fn format_bps(bps: f64) -> String {
    if !bps.is_finite() || bps <= 0.0 {
        return "0 B/s".into();
    }
    const UNITS: [&str; 5] = ["B/s", "KiB/s", "MiB/s", "GiB/s", "TiB/s"];
    let mut value = bps;
    let mut unit = 0usize;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

fn format_remaining(entry: &BlockedDomainEntry, lang: Lang) -> String {
    if entry.permanent {
        return tr(lang, "永久", "Permanent").to_string();
    }
    let seconds = entry.remaining_seconds.max(0);
    if seconds == 0 {
        return tr(lang, "已到期", "Expired").to_string();
    }
    if seconds >= 3600 {
        format!("{}h {:02}m", seconds / 3600, (seconds % 3600) / 60)
    } else if seconds >= 60 {
        format!("{}m {:02}s", seconds / 60, seconds % 60)
    } else {
        format!("{seconds}s")
    }
}

fn kv(ui: &mut Ui<'_>, label: &str, value: impl std::fmt::Display) {
    ui.row().w_fill().gap(12).items_start().children(|ui| {
        ui.text(label).muted().w(190);
        ui.text(value).w_fill().selectable();
    });
}

fn kv_mono(ui: &mut Ui<'_>, label: &str, value: impl std::fmt::Display) {
    ui.row().w_fill().gap(12).items_start().children(|ui| {
        ui.text(label).muted().w(190);
        ui.text(value).mono().text_sm().w_fill().selectable();
    });
}

fn icon_button(ui: &mut Ui<'_>, icon: IconName, tooltip: &str) -> bool {
    ui.button("")
        .icon(icon)
        .icon_only()
        .ghost()
        .small()
        .tab_stop(false)
        .tooltip(tooltip)
        .clicked()
}

// ---------------------------------------------------------------------------
// Application state
// ---------------------------------------------------------------------------

struct UiApp {
    // Appearance / language / routing of the shell itself.
    lang: Lang,
    lang_user_set: bool,
    dark: bool,
    applied_lang: Option<Lang>,
    applied_dark: Option<bool>,
    page: Page,

    // Backend connection.
    started: bool,
    waker: Option<Waker>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    client: Option<BackendClient>,
    handshake: Option<HandshakeResult>,
    backend_pid: Option<u32>,
    backend_error: Option<String>,
    backend_closed: Option<String>,
    connect_ms: Option<u64>,
    inflight: HashSet<LoadKind>,
    latencies: HashMap<LoadKind, u64>,
    request_count: u64,
    last_ping_ms: Option<u64>,
    last_error: Option<String>,
    mutating: bool,

    // Real backend data.
    settings: Option<SettingsSnapshot>,
    settings_err: Option<String>,
    engine: Option<EngineSnapshot>,
    engine_err: Option<String>,
    engine_unavailable: bool,
    adapters: Vec<AdapterView>,
    adapters_err: Option<String>,
    blocked: Option<BlockedDomainSnapshot>,
    blocked_err: Option<String>,
    routing: Option<RoutingSnapshot>,
    routing_err: Option<String>,
    appearance: Option<AppearanceDocument>,
    appearance_err: Option<String>,

    // Local UI inputs.
    blocked_filter: String,
    routing_filter: String,
    ime_text: String,
    ime_submits: u32,
    ime_changes: u32,
    ime_last_submitted: String,

    // Logs / notifications.
    events: VecDeque<EventLogEntry>,
    toasts: Vec<(String, ToastKind)>,
}

impl UiApp {
    fn new() -> Self {
        // Debug/screenshot hooks: pick the initial page, theme and language so
        // each view can be captured without pointer input on a headless host.
        let page = match std::env::var("HYPOMUX_UI_PAGE")
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "blocked" => Page::Blocked,
            "routing" => Page::Routing,
            "settings" => Page::Settings,
            _ => Page::Overview,
        };
        let dark = matches!(
            std::env::var("HYPOMUX_UI_DARK").unwrap_or_default().as_str(),
            "1" | "true" | "TRUE" | "yes"
        );
        let lang_env = std::env::var("HYPOMUX_UI_LANG")
            .unwrap_or_default()
            .to_ascii_lowercase();
        let lang = match lang_env.as_str() {
            "en" => Lang::En,
            "zh" => Lang::Zh,
            _ => Lang::Zh,
        };
        let lang_user_set = matches!(lang_env.as_str(), "en" | "zh");
        let (tx, rx) = mpsc::channel();
        Self {
            lang,
            lang_user_set,
            dark,
            applied_lang: None,
            applied_dark: None,
            page,
            started: false,
            waker: None,
            tx,
            rx,
            client: None,
            handshake: None,
            backend_pid: None,
            backend_error: None,
            backend_closed: None,
            connect_ms: None,
            inflight: HashSet::new(),
            latencies: HashMap::new(),
            request_count: 0,
            last_ping_ms: None,
            last_error: None,
            mutating: false,
            settings: None,
            settings_err: None,
            engine: None,
            engine_err: None,
            engine_unavailable: false,
            adapters: Vec::new(),
            adapters_err: None,
            blocked: None,
            blocked_err: None,
            routing: None,
            routing_err: None,
            appearance: None,
            appearance_err: None,
            blocked_filter: String::new(),
            routing_filter: String::new(),
            ime_text: String::new(),
            ime_submits: 0,
            ime_changes: 0,
            ime_last_submitted: String::new(),
            events: VecDeque::new(),
            toasts: Vec::new(),
        }
    }

    fn connected(&self) -> bool {
        self.client.is_some() && self.backend_error.is_none() && self.backend_closed.is_none()
    }

    fn push_toast(&mut self, message: impl Into<String>, kind: ToastKind) {
        self.toasts.push((message.into(), kind));
    }

    // -- backend lifecycle --------------------------------------------------

    fn reset_backend_state(&mut self) {
        self.handshake = None;
        self.backend_pid = None;
        self.backend_error = None;
        self.backend_closed = None;
        self.connect_ms = None;
        self.inflight.clear();
        self.latencies.clear();
        self.request_count = 0;
        self.last_ping_ms = None;
        self.last_error = None;
        self.mutating = false;
        self.settings = None;
        self.settings_err = None;
        self.engine = None;
        self.engine_err = None;
        self.engine_unavailable = false;
        self.adapters.clear();
        self.adapters_err = None;
        self.blocked = None;
        self.blocked_err = None;
        self.routing = None;
        self.routing_err = None;
        self.appearance = None;
        self.appearance_err = None;
    }

    fn spawn_backend(&mut self, waker: Waker) {
        let config = match BackendConfig::from_env() {
            Ok(config) => config,
            Err(error) => {
                self.backend_error = Some(describe_error(&error));
                return;
            }
        };
        let started = Instant::now();
        match BackendClient::spawn(config) {
            Ok((client, events)) => {
                self.connect_ms = Some(started.elapsed().as_millis() as u64);
                self.handshake = Some(client.handshake().clone());
                self.backend_pid = Some(client.pid());
                self.backend_error = None;
                self.backend_closed = None;
                self.client = Some(client);
                let tx = self.tx.clone();
                let event_waker = waker.clone();
                let _ = thread::Builder::new()
                    .name("hypomux-backend-events".into())
                    .spawn(move || {
                        for event in events {
                            let (message, closed) = match event {
                                BackendEvent::Event(event) => (Msg::Event(event), false),
                                BackendEvent::Closed { code, stderr_tail } => (
                                    Msg::Closed { code, stderr_tail },
                                    true,
                                ),
                            };
                            let _ = tx.send(message);
                            event_waker.wake();
                            if closed {
                                break;
                            }
                        }
                    });
                self.refresh_all();
            }
            Err(error) => {
                self.backend_error = Some(describe_error(&error));
            }
        }
    }

    fn shutdown_backend_sync(&mut self) {
        if let Some(client) = self.client.take() {
            client.shutdown();
        }
    }

    fn restart_backend(&mut self) {
        let Some(waker) = self.waker.clone() else {
            return;
        };
        if let Some(old) = self.client.take() {
            let _ = thread::Builder::new()
                .name("hypomux-backend-stop".into())
                .spawn(move || old.shutdown());
        }
        self.reset_backend_state();
        self.spawn_backend(waker);
    }

    fn refresh_all(&mut self) {
        for kind in [
            LoadKind::Settings,
            LoadKind::Engine,
            LoadKind::Adapters,
            LoadKind::Blocked,
            LoadKind::Routing,
            LoadKind::Appearance,
        ] {
            self.start_load(kind);
        }
    }

    fn start_load(&mut self, kind: LoadKind) {
        if !self.connected() {
            return;
        }
        let (Some(client), Some(waker)) = (self.client.clone(), self.waker.clone()) else {
            return;
        };
        if !self.inflight.insert(kind) {
            return;
        }
        let tx = self.tx.clone();
        let _ = thread::Builder::new()
            .name(format!("hypomux-ipc-{}", kind.label()))
            .spawn(move || {
                let started = Instant::now();
                let result = fetch(&client, kind);
                let elapsed_ms = started.elapsed().as_millis() as u64;
                let _ = tx.send(Msg::Reply {
                    kind,
                    elapsed_ms,
                    result,
                });
                waker.wake();
            });
    }

    fn start_remove(&mut self, adapter: String, domain: String) {
        if self.mutating || !self.connected() {
            return;
        }
        let (Some(client), Some(waker)) = (self.client.clone(), self.waker.clone()) else {
            return;
        };
        self.mutating = true;
        let tx = self.tx.clone();
        let _ = thread::Builder::new()
            .name("hypomux-ipc-remove".into())
            .spawn(move || {
                let result = client.blocked_domains_remove(&adapter, &domain);
                let _ = tx.send(Msg::RemoveDone {
                    adapter,
                    domain,
                    result,
                });
                waker.wake();
            });
    }

    fn start_clear(&mut self) {
        if self.mutating || !self.connected() {
            return;
        }
        let (Some(client), Some(waker)) = (self.client.clone(), self.waker.clone()) else {
            return;
        };
        self.mutating = true;
        let tx = self.tx.clone();
        let _ = thread::Builder::new()
            .name("hypomux-ipc-clear".into())
            .spawn(move || {
                let result = client.blocked_domains_clear();
                let _ = tx.send(Msg::ClearDone { result });
                waker.wake();
            });
    }

    // -- message pump -------------------------------------------------------

    fn poll_messages(&mut self) {
        while let Ok(message) = self.rx.try_recv() {
            self.handle_message(message);
        }
    }

    fn handle_message(&mut self, message: Msg) {
        let lang = self.lang;
        match message {
            Msg::Reply {
                kind,
                elapsed_ms,
                result,
            } => {
                self.inflight.remove(&kind);
                self.latencies.insert(kind, elapsed_ms);
                self.request_count += 1;
                match kind {
                    LoadKind::Ping => match result {
                        Ok(_) => {
                            self.last_ping_ms = Some(elapsed_ms);
                        }
                        Err(error) => {
                            let text = describe_error(&error);
                            self.last_error = Some(text.clone());
                            self.push_toast(text, ToastKind::Error);
                        }
                    },
                    LoadKind::Settings => match decode_reply::<SettingsSnapshot>(result) {
                        Ok(snapshot) => {
                            if !self.lang_user_set {
                                let language = snapshot.settings.language.to_ascii_lowercase();
                                if language.starts_with("zh") {
                                    self.lang = Lang::Zh;
                                } else if language.starts_with("en") {
                                    self.lang = Lang::En;
                                }
                            }
                            self.settings = Some(snapshot);
                            self.settings_err = None;
                        }
                        Err(error) => {
                            self.settings = None;
                            self.settings_err = Some(error);
                        }
                    },
                    LoadKind::Engine => match result {
                        Ok(value) => match serde_json::from_value::<EngineSnapshot>(value) {
                            Ok(snapshot) => {
                                self.engine = Some(snapshot);
                                self.engine_err = None;
                                self.engine_unavailable = false;
                            }
                            Err(error) => {
                                self.engine = None;
                                self.engine_unavailable = false;
                                self.engine_err =
                                    Some(format!("decode engine.snapshot: {error}"));
                            }
                        },
                        Err(error) => {
                            self.engine = None;
                            self.engine_unavailable = error.is_engine_unavailable();
                            self.engine_err = Some(describe_error(&error));
                        }
                    },
                    LoadKind::Adapters => match decode_reply::<Vec<AdapterView>>(result) {
                        Ok(adapters) => {
                            self.adapters = adapters;
                            self.adapters_err = None;
                        }
                        Err(error) => {
                            self.adapters.clear();
                            self.adapters_err = Some(error);
                        }
                    },
                    LoadKind::Blocked => match decode_reply::<BlockedDomainSnapshot>(result) {
                        Ok(snapshot) => {
                            self.blocked = Some(snapshot);
                            self.blocked_err = None;
                        }
                        Err(error) => {
                            self.blocked = None;
                            self.blocked_err = Some(error);
                        }
                    },
                    LoadKind::Routing => match decode_reply::<RoutingSnapshot>(result) {
                        Ok(snapshot) => {
                            self.routing = Some(snapshot);
                            self.routing_err = None;
                        }
                        Err(error) => {
                            self.routing = None;
                            self.routing_err = Some(error);
                        }
                    },
                    LoadKind::Appearance => match decode_reply::<AppearanceDocument>(result) {
                        Ok(document) => {
                            self.appearance = Some(document);
                            self.appearance_err = None;
                        }
                        Err(error) => {
                            self.appearance = None;
                            self.appearance_err = Some(error);
                        }
                    },
                }
            }
            Msg::RemoveDone {
                adapter,
                domain,
                result,
            } => {
                self.mutating = false;
                match result {
                    Ok(()) => {
                        let message = format!(
                            "{} · {} / {}",
                            tr(lang, "已移除拦截域名", "Blocked domain removed"),
                            adapter,
                            domain
                        );
                        self.push_toast(message, ToastKind::Success);
                        self.start_load(LoadKind::Blocked);
                    }
                    Err(error) => {
                        let text = describe_error(&error);
                        self.last_error = Some(text.clone());
                        self.push_toast(text, ToastKind::Error);
                    }
                }
            }
            Msg::ClearDone { result } => {
                self.mutating = false;
                match result {
                    Ok(()) => {
                        self.push_toast(
                            tr(lang, "已清空全部拦截域名", "All blocked domains cleared"),
                            ToastKind::Success,
                        );
                        self.start_load(LoadKind::Blocked);
                    }
                    Err(error) => {
                        let text = describe_error(&error);
                        self.last_error = Some(text.clone());
                        self.push_toast(text, ToastKind::Error);
                    }
                }
            }
            Msg::Event(event) => {
                self.events.push_front(EventLogEntry {
                    seq: event.seq,
                    topic: event.topic.clone(),
                    emitted_at: event.emitted_at.clone(),
                    summary: summarize_json(&event.data, 200),
                });
                while self.events.len() > 50 {
                    self.events.pop_back();
                }
                if event.topic == "blockedDomains.changed" {
                    match serde_json::from_value::<BlockedDomainSnapshot>(event.data.clone()) {
                        Ok(snapshot) => {
                            self.blocked = Some(snapshot);
                            self.blocked_err = None;
                        }
                        Err(error) => {
                            self.blocked_err =
                                Some(format!("decode blockedDomains.changed: {error}"));
                        }
                    }
                }
            }
            Msg::Closed { code, stderr_tail } => {
                if self.backend_closed.is_none() {
                    let mut text = format!(
                        "{} (code {})",
                        tr(lang, "后端已退出", "Backend exited"),
                        code.map(|value| value.to_string())
                            .unwrap_or_else(|| "?".into())
                    );
                    if !stderr_tail.is_empty() {
                        text.push_str(" · stderr: ");
                        text.push_str(&truncate_chars(&stderr_tail.replace(['\r', '\n'], " "), 240));
                    }
                    self.backend_closed = Some(text.clone());
                    self.last_error = Some(text.clone());
                    self.push_toast(text, ToastKind::Error);
                }
            }
        }
    }

    // -- appearance / locale ------------------------------------------------

    fn apply_settings(&mut self, ui: &mut Ui<'_>) {
        if self.applied_lang != Some(self.lang) {
            ui.set_locale(match self.lang {
                Lang::Zh => Locale::zh_cn(),
                Lang::En => Locale::en(),
            });
            self.applied_lang = Some(self.lang);
        }
        if self.applied_dark != Some(self.dark) {
            ui.set_appearance(if self.dark {
                Appearance::Dark
            } else {
                Appearance::Light
            });
            self.applied_dark = Some(self.dark);
        }
    }

    fn show_toasts(&mut self, ui: &mut Ui<'_>) {
        for (message, kind) in self.toasts.drain(..) {
            match kind {
                ToastKind::Success => {
                    ui.toast(message).success();
                }
                ToastKind::Error => {
                    ui.toast(message).danger();
                }
            }
        }
    }

    // -- chrome -------------------------------------------------------------

    fn title_bar(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let focused = ui.window_focused();
        ui.row()
            .w_fill()
            .h(44)
            .pl(14)
            .pr(6)
            .gap(8)
            .items_center()
            .bg_surface()
            .drag_window()
            .children(|ui| {
                ui.badge("HM").primary();
                ui.text("HypoMux").font_semibold().text_size(15.0);
                ui.badge("CPUI 0.4.0 · Phase 0").tone(Tone::Neutral);
                if !focused {
                    ui.text(tr(lang, "未聚焦", "unfocused")).text_sm().muted();
                }
                ui.spacer();
                if ui
                    .button(tr(lang, "EN", "中文"))
                    .small()
                    .ghost()
                    .tab_stop(false)
                    .tooltip(tr(lang, "切换界面语言", "Switch interface language"))
                    .clicked()
                {
                    self.lang = match lang {
                        Lang::Zh => Lang::En,
                        Lang::En => Lang::Zh,
                    };
                    self.lang_user_set = true;
                }
                let theme_icon = if self.dark {
                    IconName::Sun
                } else {
                    IconName::Moon
                };
                if icon_button(
                    ui,
                    theme_icon,
                    tr(lang, "切换浅色/深色主题", "Toggle light/dark theme"),
                ) {
                    self.dark = !self.dark;
                }
                if icon_button(ui, IconName::Minus, tr(lang, "最小化", "Minimize")) {
                    ui.minimize_window();
                }
                let maximized = ui.window_maximized();
                let max_button = ui
                    .button("")
                    .icon(if maximized {
                        IconName::WindowRestore
                    } else {
                        IconName::WindowMaximize
                    })
                    .icon_only()
                    .ghost()
                    .small()
                    .tab_stop(false)
                    .maximize_button()
                    .tooltip(if maximized {
                        tr(lang, "还原", "Restore")
                    } else {
                        tr(lang, "最大化", "Maximize")
                    });
                if max_button.clicked() {
                    ui.set_window_maximized(!maximized);
                }
                if icon_button(ui, IconName::Close, tr(lang, "关闭", "Close")) {
                    ui.request_close();
                }
            });
    }

    fn sidebar(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let connected = self.connected();
        let has_client = self.client.is_some();
        let failed = self.backend_error.is_some() || self.backend_closed.is_some();
        let pid = self.backend_pid;
        let connect_ms = self.connect_ms;
        let blocked_count = self.blocked.as_ref().map(|b| b.entries.len()).unwrap_or(0);
        ui.column()
            .w(216)
            .h_fill()
            .p(12)
            .gap(4)
            .bg_muted()
            .children(|ui| {
                ui.sidebar_label(tr(lang, "工作区", "WORKSPACE"));
                let mut page = self.page;
                let entries = [
                    (
                        Page::Overview,
                        IconName::Home,
                        tr(lang, "概览", "Overview"),
                    ),
                    (
                        Page::Blocked,
                        IconName::Shield,
                        tr(lang, "拦截域名", "Blocked Domains"),
                    ),
                    (Page::Routing, IconName::Globe, tr(lang, "路由", "Routing")),
                    (
                        Page::Settings,
                        IconName::Settings,
                        tr(lang, "设置与外观", "Settings & Appearance"),
                    ),
                ];
                for (value, icon, label) in entries {
                    let item = ui.sidebar_item(&mut page, value, label).icon(icon);
                    if value == Page::Blocked && blocked_count > 0 {
                        item.badge(blocked_count);
                    }
                }
                self.page = page;

                ui.spacer();
                ui.separator();
                if connected {
                    ui.badge(tr(lang, "后端已连接", "Backend connected")).success();
                } else if failed {
                    ui.badge(tr(lang, "后端不可用", "Backend unavailable")).danger();
                } else if has_client {
                    ui.badge(tr(lang, "后端已退出", "Backend exited")).danger();
                } else {
                    ui.badge(tr(lang, "正在连接…", "Connecting…")).tone(Tone::Neutral);
                }
                if let Some(pid) = pid {
                    ui.text(format!("PID {pid} · JSONL stdio"))
                        .text_sm()
                        .muted()
                        .mono();
                }
                if let Some(ms) = connect_ms {
                    ui.text(format!(
                        "{} {ms} ms",
                        tr(lang, "握手", "Handshake")
                    ))
                    .text_sm()
                    .muted();
                }
                let data_dir = std::env::var("HYPOMUX_DATA_DIR")
                    .unwrap_or_else(|_| tr(lang, "平台默认目录", "platform default").into());
                ui.text(format!(
                    "{} {data_dir}",
                    tr(lang, "配置目录", "Data dir")
                ))
                .text_sm()
                .muted()
                .truncate();
            });
    }

    // -- pages --------------------------------------------------------------

    fn page_overview(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let connected = self.connected();
        let busy_ping = self.inflight.contains(&LoadKind::Ping);
        let busy_engine = self.inflight.contains(&LoadKind::Engine);
        let backend_error = self.backend_error.clone();
        let backend_closed = self.backend_closed.clone();
        let last_error = self.last_error.clone();
        let handshake = self.handshake.clone();
        let connect_ms = self.connect_ms;
        let last_ping_ms = self.last_ping_ms;
        let request_count = self.request_count;
        let latencies = self.latencies.clone();
        let engine = self.engine.clone();
        let engine_err = self.engine_err.clone();
        let engine_unavailable = self.engine_unavailable;
        let adapters = self.adapters.clone();
        let adapters_err = self.adapters_err.clone();
        let settings = self.settings.clone();
        let settings_err = self.settings_err.clone();
        let events: Vec<EventLogEntry> = self.events.iter().cloned().collect();

        ui.scroll()
            .w_fill()
            .h_fill()
            .p(20)
            .gap(14)
            .children(|ui| {
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    ui.title(tr(lang, "概览", "Overview"));
                    ui.text(tr(
                        lang,
                        "真实 Go 无头后端 · stdio JSONL IPC",
                        "Real Go headless backend · stdio JSONL IPC",
                    ))
                    .muted();
                    ui.spacer();
                    if ui
                        .button(tr(lang, "全部刷新", "Refresh all"))
                        .icon(IconName::Refresh)
                        .disabled(!connected)
                        .clicked()
                    {
                        self.refresh_all();
                    }
                    if ui
                        .button(if busy_ping {
                            tr(lang, "Ping 中…", "Pinging…")
                        } else {
                            "Ping"
                        })
                        .icon(IconName::Play)
                        .outline()
                        .disabled(!connected || busy_ping)
                        .clicked()
                    {
                        self.start_load(LoadKind::Ping);
                    }
                });

                if let Some(error) = backend_error.clone() {
                    ui.alert(error)
                        .title(tr(lang, "后端启动失败", "Backend failed to start"))
                        .danger();
                    if ui
                        .button(tr(lang, "重试连接", "Retry connection"))
                        .primary()
                        .clicked()
                    {
                        self.restart_backend();
                    }
                } else if let Some(closed) = backend_closed.clone() {
                    ui.alert(closed)
                        .title(tr(lang, "后端已退出", "Backend exited"))
                        .danger();
                    if ui
                        .button(tr(lang, "重新启动后端", "Restart backend"))
                        .primary()
                        .clicked()
                    {
                        self.restart_backend();
                    }
                }
                if let Some(error) = last_error.clone() {
                    if backend_error.is_none() && backend_closed.is_none() {
                        ui.alert(error)
                            .title(tr(lang, "最近一次错误", "Last error"))
                            .danger();
                    }
                }

                // Backend handshake card.
                ui.card().children(|ui| {
                    ui.heading(tr(lang, "后端握手", "Backend handshake"));
                    if let Some(hs) = handshake.clone() {
                        ui.row().gap(8).children(|ui| {
                            ui.badge(tr(lang, "已握手", "Handshaken")).success();
                            ui.badge(format!("protocol v{}", hs.protocol_version)).primary();
                            ui.badge(format!("{} methods", hs.methods.len()));
                            ui.badge(format!("{} events", hs.events.len()));
                        });
                        kv(ui, tr(lang, "后端版本", "Backend version"), &hs.backend_version);
                        kv(ui, "Go", &hs.go_version);
                        kv(ui, tr(lang, "平台", "OS / Arch"), format!("{} / {}", hs.os, hs.arch));
                        kv(ui, "PID", hs.pid);
                        kv(ui, tr(lang, "启动时间", "Started at"), &hs.started_at);
                        kv(ui, tr(lang, "配置文件", "Config path"), &hs.config_path);
                    } else {
                        ui.row().gap(8).items_center().children(|ui| {
                            ui.spinner().size(16.0);
                            ui.text(tr(lang, "等待后端握手…", "Waiting for backend handshake…"))
                                .muted();
                        });
                    }
                    let ping_latency = last_ping_ms
                        .or_else(|| latencies.get(&LoadKind::Ping).copied())
                        .map(|ms| format!("{ms} ms"))
                        .unwrap_or_else(|| "—".into());
                    let mut lat = String::new();
                    for (kind, ms) in &latencies {
                        if !lat.is_empty() {
                            lat.push_str(" · ");
                        }
                        lat.push_str(&format!("{} {ms}ms", kind.label()));
                    }
                    if lat.is_empty() {
                        lat.push('—');
                    }
                    kv(
                        ui,
                        tr(lang, "握手耗时", "Handshake time"),
                        connect_ms
                            .map(|ms| format!("{ms} ms"))
                            .unwrap_or_else(|| "—".into()),
                    );
                    kv(ui, tr(lang, "最近 Ping 延迟", "Last ping latency"), ping_latency);
                    kv(ui, tr(lang, "已完成请求", "Requests completed"), request_count);
                    kv(ui, tr(lang, "各请求耗时", "Per-request latency"), lat);
                });

                // Engine card.
                ui.card().children(|ui| {
                    ui.row().w_fill().items_center().gap(8).children(|ui| {
                        ui.heading(tr(lang, "引擎状态", "Engine status"));
                        ui.spacer();
                        if busy_engine {
                            ui.spinner().size(16.0);
                            ui.text(tr(lang, "查询中…", "Querying…")).text_sm().muted();
                        }
                    });
                    if let Some(error) = engine_err.clone() {
                        if engine_unavailable {
                            ui.alert(error)
                                .title("HypoMuxCore unavailable (code -32010)")
                                .warning();
                        } else {
                            ui.alert(error)
                                .title(tr(lang, "engine.snapshot 失败", "engine.snapshot failed"))
                                .danger();
                        }
                        if ui
                            .button(tr(lang, "重试", "Retry"))
                            .outline()
                            .small()
                            .disabled(!connected || busy_engine)
                            .clicked()
                        {
                            self.start_load(LoadKind::Engine);
                        }
                    } else if let Some(engine) = engine.clone() {
                        ui.row().gap(8).children(|ui| {
                            ui.badge(engine.phase.clone()).primary();
                            ui.badge(format!("mode {}", engine.mode));
                            if engine.weighted {
                                ui.badge("weighted").tone(Tone::Neutral);
                            }
                            if let Some(strategy) = &engine.strategy {
                                ui.badge(strategy.clone()).tone(Tone::Neutral);
                            }
                            if engine.core_connected {
                                ui.badge(tr(lang, "Core 已连接", "Core connected")).success();
                            } else {
                                ui.badge(tr(lang, "Core 未连接", "Core disconnected")).warning();
                            }
                            if engine.core_elevated {
                                ui.badge("elevated").warning();
                            }
                            if engine.ipv4_only_fallback {
                                ui.badge("IPv4-only fallback").warning();
                            }
                        });
                        kv(
                            ui,
                            tr(lang, "Core 版本", "Core version"),
                            engine.core_version.clone().unwrap_or_else(|| "—".into()),
                        );
                        if let Some(reason) = &engine.reason {
                            kv(ui, tr(lang, "原因", "Reason"), reason);
                        }
                        kv(
                            ui,
                            tr(lang, "下载 / 上传", "Download / upload"),
                            format!(
                                "{} / {}",
                                format_bps(engine.download_bps),
                                format_bps(engine.upload_bps)
                            ),
                        );
                        kv(ui, tr(lang, "连接数", "Connections"), engine.connections);
                        kv(
                            ui,
                            tr(lang, "会话流量", "Session bytes"),
                            format!(
                                "{} ({} B)",
                                format_bytes(engine.session_bytes),
                                engine.session_bytes
                            ),
                        );
                        if let Some(profile) = &engine.tcp_profile {
                            kv(ui, "TCP profile", profile);
                        }
                        kv(ui, tr(lang, "采样时间", "Sampled at"), &engine.sampled_at);
                    } else {
                        ui.text(if busy_engine {
                            tr(
                                lang,
                                "首次探测 engine.snapshot 时若 Core 服务未运行，约需 8 秒返回 -32010…",
                                "The first engine.snapshot probe waits about 8 s for the Core service before returning -32010…",
                            )
                        } else {
                            tr(lang, "暂无引擎数据", "No engine data yet")
                        })
                        .muted();
                    }
                });

                // Settings summary.
                ui.card().children(|ui| {
                    ui.heading(tr(lang, "设置摘要", "Settings snapshot"));
                    if let Some(error) = settings_err.clone() {
                        ui.alert(error)
                            .title(tr(lang, "settings.snapshot 失败", "settings.snapshot failed"))
                            .danger();
                    } else if let Some(snapshot) = settings.clone() {
                        let s = &snapshot.settings;
                        if let Some(error) = &snapshot.startup_error {
                            ui.alert(error.clone())
                                .title(tr(lang, "配置加载告警", "Config startup error"))
                                .warning();
                        }
                        ui.row().gap(8).children(|ui| {
                            ui.badge(format!("mode {}", s.mode)).primary();
                            ui.badge(format!("language {}", s.language));
                            ui.badge(format!("SOCKS :{}", s.socks_port)).tone(Tone::Neutral);
                            ui.badge(format!("HTTP :{}", s.http_port)).tone(Tone::Neutral);
                            if s.strict_route {
                                ui.badge("strict_route").warning();
                            }
                            if s.blocked_domain_bypass {
                                ui.badge("blocked_domain_bypass").tone(Tone::Neutral);
                            }
                            if s.blocked_domain_expiry {
                                ui.badge("blocked_domain_expiry").tone(Tone::Neutral);
                            }
                        });
                        kv(ui, tr(lang, "默认出口", "Default outbound"), &s.default_outbound);
                        kv(
                            ui,
                            tr(lang, "已选网卡", "Selected adapters"),
                            if s.selected_adapter_ids.is_empty() {
                                "—".into()
                            } else {
                                s.selected_adapter_ids.join(", ")
                            },
                        );
                        kv(
                            ui,
                            tr(lang, "路由规则", "Routing rules"),
                            s.routing_rules.len(),
                        );
                        kv(ui, tr(lang, "DNS 服务器", "DNS server"), &s.dns_server);
                    } else {
                        ui.text(tr(lang, "暂无设置数据", "No settings yet")).muted();
                    }
                });

                // Adapters table.
                ui.card().children(|ui| {
                    ui.row().w_fill().items_center().gap(8).children(|ui| {
                        ui.heading(tr(lang, "网卡", "Adapters"));
                        ui.badge(format!("{}", adapters.len())).tone(Tone::Neutral);
                        ui.spacer();
                        if ui
                            .button(tr(lang, "刷新网卡", "Refresh adapters"))
                            .outline()
                            .small()
                            .disabled(!connected)
                            .clicked()
                        {
                            self.start_load(LoadKind::Adapters);
                        }
                    });
                    if let Some(error) = adapters_err.clone() {
                        ui.alert(error)
                            .title(tr(lang, "adapter.list 失败", "adapter.list failed"))
                            .danger();
                    } else if adapters.is_empty() {
                        ui.empty(tr(lang, "没有网卡数据", "No adapters reported"))
                            .icon(IconName::Server)
                            .description(tr(
                                lang,
                                "后端 adapter.list 返回空列表。",
                                "The backend adapter.list returned an empty list.",
                            ));
                    } else {
                        let columns = [
                            TableColumn::new(tr(lang, "名称", "Name")).w_fill(),
                            TableColumn::new(tr(lang, "地址", "Address")).w(180),
                            TableColumn::new(tr(lang, "类型", "Kind")).w(100),
                            TableColumn::new(tr(lang, "选中", "Selected")).w(90),
                            TableColumn::new(tr(lang, "权重", "Weight")).w(80),
                            TableColumn::new(tr(lang, "状态", "Operational")).w(120),
                        ];
                        ui.table(&columns, adapters.len()).h(220).show(|row, index| {
                            let adapter = &adapters[index];
                            row.text(adapter.name.clone()).text_sm();
                            row.text(adapter.address.clone()).mono().text_sm();
                            row.text(adapter.kind.clone()).text_sm().muted();
                            row.cell(|ui| {
                                if adapter.selected {
                                    ui.badge(tr(lang, "已选", "Yes")).success();
                                } else {
                                    ui.text("—").muted();
                                }
                            });
                            row.text(adapter.weight).text_sm();
                            row.cell(|ui| {
                                if adapter.operational {
                                    ui.badge(tr(lang, "在线", "Up")).success();
                                } else {
                                    ui.badge(tr(lang, "离线", "Down")).danger();
                                }
                            });
                        });
                    }
                });

                // Event log.
                ui.card().children(|ui| {
                    ui.row().w_fill().items_center().gap(8).children(|ui| {
                        ui.heading(tr(lang, "事件日志", "Event log"));
                        ui.badge(format!("{}", events.len())).tone(Tone::Neutral);
                        ui.spacer();
                        ui.text(tr(
                            lang,
                            "最新在前 · 最多保留 50 条",
                            "Newest first · last 50 kept",
                        ))
                        .text_sm()
                        .muted();
                    });
                    if events.is_empty() {
                        ui.text(tr(
                            lang,
                            "尚无后端推送事件。移除拦截域名时会收到 blockedDomains.changed。",
                            "No backend events yet. Removing a blocked domain emits blockedDomains.changed.",
                        ))
                        .muted();
                    } else {
                        for entry in &events {
                            ui.column().w_fill().gap(2).children(|ui| {
                                ui.row().w_fill().items_center().gap(8).children(|ui| {
                                    ui.badge(format!("#{}", entry.seq)).tone(Tone::Neutral);
                                    ui.text(entry.topic.clone()).mono().text_sm();
                                    ui.spacer();
                                    ui.text(entry.emitted_at.clone()).text_sm().muted();
                                });
                                ui.text(entry.summary.clone())
                                    .text_sm()
                                    .muted()
                                    .w_fill()
                                    .truncate();
                            });
                        }
                    }
                });
            });
    }

    fn page_blocked(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let connected = self.connected();
        let mutating = self.mutating;
        let loading = self.inflight.contains(&LoadKind::Blocked);
        let entries = self
            .blocked
            .as_ref()
            .map(|snapshot| snapshot.entries.clone())
            .unwrap_or_default();
        let enabled = self.blocked.as_ref().map(|snapshot| snapshot.enabled);
        let use_expiry = self.blocked.as_ref().map(|snapshot| snapshot.use_expiry);
        let blocked_err = self.blocked_err.clone();
        let mut do_remove: Option<(String, String)> = None;
        let mut do_refresh = false;
        let mut open_clear = false;
        let mut confirmed_clear = false;

        ui.scroll()
            .w_fill()
            .h_fill()
            .p(20)
            .gap(14)
            .children(|ui| {
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    ui.title(tr(lang, "拦截域名", "Blocked Domains"));
                    ui.badge(format!("{}", entries.len())).primary();
                    if let Some(enabled) = enabled {
                        if enabled {
                            ui.badge(tr(lang, "规则已启用", "Rule enabled")).success();
                        } else {
                            ui.badge(tr(lang, "规则未启用", "Rule disabled"))
                                .tone(Tone::Neutral);
                        }
                    }
                    if let Some(use_expiry) = use_expiry {
                        ui.badge(if use_expiry {
                            tr(lang, "到期自动解除", "Use expiry")
                        } else {
                            tr(lang, "无到期时间", "No expiry")
                        })
                        .tone(Tone::Neutral);
                    }
                    ui.spacer();
                    if ui
                        .button(tr(lang, "刷新", "Refresh"))
                        .icon(IconName::Refresh)
                        .outline()
                        .disabled(!connected || loading)
                        .clicked()
                    {
                        do_refresh = true;
                    }
                    if ui
                        .button(tr(lang, "全部清除", "Clear all"))
                        .icon(IconName::Trash)
                        .danger()
                        .disabled(!connected || entries.is_empty() || mutating)
                        .clicked()
                    {
                        open_clear = true;
                    }
                });

                ui.alert(tr(
                    lang,
                    "本页由真实后端方法 blockedDomains.list / blockedDomains.remove / blockedDomains.clear 驱动；写操作完成后由 blockedDomains.changed 事件刷新表格。",
                    "This page is driven by the real backend methods blockedDomains.list / blockedDomains.remove / blockedDomains.clear; after a mutation the blockedDomains.changed event refreshes the table.",
                ))
                .title(tr(lang, "真实数据 · 真实变更", "Real data · real mutations"))
                .primary();

                if let Some(error) = blocked_err.clone() {
                    ui.alert(error)
                        .title(tr(lang, "blockedDomains 请求失败", "blockedDomains request failed"))
                        .danger();
                }

                ui.row().w_fill().gap(8).items_center().children(|ui| {
                    ui.text_input(&mut self.blocked_filter)
                        .placeholder(tr(
                            lang,
                            "按域名或网卡过滤…",
                            "Filter by domain or adapter…",
                        ))
                        .icon(IconName::Search)
                        .clearable()
                        .w(340);
                    let filter = self.blocked_filter.trim().to_lowercase();
                    let shown = entries
                        .iter()
                        .filter(|entry| {
                            filter.is_empty()
                                || entry.domain.to_lowercase().contains(&filter)
                                || entry.adapter.to_lowercase().contains(&filter)
                        })
                        .count();
                    ui.text(format!(
                        "{} {shown} / {}",
                        tr(lang, "显示", "Showing"),
                        entries.len()
                    ))
                    .text_sm()
                    .muted();
                    if loading || mutating {
                        ui.spinner().size(16.0);
                    }
                });

                if open_clear {
                    ui.open_dialog("clear-blocked");
                }
                if ui
                    .alert_dialog(
                        "clear-blocked",
                        tr(lang, "清除全部拦截域名？", "Clear all blocked domains?"),
                    )
                    .description(tr(
                        lang,
                        "将调用 blockedDomains.clear 删除全部拦截记录，此操作不可撤销。",
                        "This calls blockedDomains.clear and removes every blocked entry. It cannot be undone.",
                    ))
                    .confirm(tr(lang, "全部清除", "Clear all"))
                    .cancel(tr(lang, "取消", "Cancel"))
                    .danger()
                    .confirmed()
                {
                    confirmed_clear = true;
                }

                let filter = self.blocked_filter.trim().to_lowercase();
                let visible: Vec<BlockedDomainEntry> = entries
                    .iter()
                    .filter(|entry| {
                        filter.is_empty()
                            || entry.domain.to_lowercase().contains(&filter)
                            || entry.adapter.to_lowercase().contains(&filter)
                    })
                    .cloned()
                    .collect();

                if entries.is_empty() {
                    ui.empty(tr(lang, "没有拦截域名", "No blocked domains"))
                        .icon(IconName::Shield)
                        .description(tr(
                            lang,
                            "后端 blockedDomains.list 返回了空列表。",
                            "The backend blockedDomains.list returned an empty list.",
                        ));
                } else if visible.is_empty() {
                    ui.empty(tr(lang, "没有匹配项", "No matches"))
                        .icon(IconName::Search)
                        .description(tr(
                            lang,
                            "请调整过滤条件。",
                            "Adjust the filter text.",
                        ));
                } else {
                    let can_mutate = connected && !mutating;
                    let columns = [
                        TableColumn::new(tr(lang, "域名", "Domain")).w_fill(),
                        TableColumn::new(tr(lang, "网卡", "Adapter")).w(150),
                        TableColumn::new(tr(lang, "剩余时间", "Remaining")).w(130),
                        TableColumn::new(tr(lang, "到期时间", "Expires at")).w(210),
                        TableColumn::new(tr(lang, "操作", "Action")).w(110),
                    ];
                    ui.table(&columns, visible.len()).h(340).show(|row, index| {
                        let entry = &visible[index];
                        row.text(entry.domain.clone()).mono().text_sm();
                        row.text(entry.adapter.clone()).text_sm().muted();
                        row.text(format_remaining(entry, lang)).text_sm();
                        row.text(entry.expires_at.clone()).text_sm().muted();
                        row.cell(|ui| {
                            if ui
                                .button(tr(lang, "移除", "Remove"))
                                .small()
                                .danger()
                                .disabled(!can_mutate)
                                .clicked()
                            {
                                do_remove = Some((entry.adapter.clone(), entry.domain.clone()));
                            }
                        });
                    });
                }
            });

        if do_refresh {
            self.start_load(LoadKind::Blocked);
        }
        if confirmed_clear {
            self.start_clear();
        }
        if let Some((adapter, domain)) = do_remove {
            self.start_remove(adapter, domain);
        }
    }

    fn page_routing(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let connected = self.connected();
        let loading = self.inflight.contains(&LoadKind::Routing);
        let routing = self.routing.clone();
        let routing_err = self.routing_err.clone();
        let mut do_refresh = false;

        ui.scroll()
            .w_fill()
            .h_fill()
            .p(20)
            .gap(14)
            .children(|ui| {
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    ui.title(tr(lang, "路由", "Routing"));
                    ui.spacer();
                    if ui
                        .button(tr(lang, "刷新路由", "Refresh routing"))
                        .icon(IconName::Refresh)
                        .outline()
                        .disabled(!connected || loading)
                        .clicked()
                    {
                        do_refresh = true;
                    }
                });

                if let Some(error) = routing_err.clone() {
                    ui.alert(error)
                        .title(tr(lang, "routing.snapshot 失败", "routing.snapshot failed"))
                        .danger();
                }

                if let Some(snapshot) = routing.clone() {
                    if snapshot.restart_required {
                        let mut description = String::new();
                        if let Some(reason) = &snapshot.restart_reason {
                            description.push_str(reason);
                            description.push_str(" · ");
                        }
                        description.push_str(tr(
                            lang,
                            "路由变更需要重启引擎后生效（Phase 0 无写入接口）。",
                            "Routing changes take effect after an engine restart (read-only in Phase 0).",
                        ));
                        ui.alert(description)
                            .title(tr(lang, "需要重启引擎", "Restart required"))
                            .warning();
                    }

                    ui.card().children(|ui| {
                        ui.heading(tr(lang, "路由快照", "Routing snapshot"));
                        kv_mono(ui, tr(lang, "修订", "Revision"), &snapshot.revision);
                        ui.row().w_fill().gap(12).items_start().children(|ui| {
                            ui.text(tr(lang, "匹配顺序", "Match order")).muted().w(190);
                            ui.flow().gap(6).children(|ui| {
                                if snapshot.match_order.is_empty() {
                                    ui.text("—").muted();
                                } else {
                                    for item in &snapshot.match_order {
                                        ui.badge(item.clone()).primary();
                                    }
                                }
                            });
                        });
                        ui.row().w_fill().gap(12).items_start().children(|ui| {
                            ui.text(tr(lang, "出口列表", "Outbounds")).muted().w(190);
                            ui.flow().gap(6).children(|ui| {
                                if snapshot.outbounds.is_empty() {
                                    ui.text("—").muted();
                                } else {
                                    for outbound in &snapshot.outbounds {
                                        ui.badge(format!("{} · {}", outbound.id, outbound.label))
                                            .tone(Tone::Neutral);
                                    }
                                }
                            });
                        });
                        kv(
                            ui,
                            tr(lang, "规则数量", "Rule count"),
                            snapshot.rules.len(),
                        );
                    });

                    ui.card().children(|ui| {
                        ui.row().w_fill().items_center().gap(8).children(|ui| {
                            ui.heading(tr(lang, "路由规则", "Routing rules"));
                            ui.badge(format!("{}", snapshot.rules.len())).tone(Tone::Neutral);
                        });
                        ui.text_input(&mut self.routing_filter)
                            .placeholder(tr(
                                lang,
                                "按匹配值 / 出口 / 类型过滤…",
                                "Filter by value / outbound / type…",
                            ))
                            .icon(IconName::Search)
                            .clearable()
                            .w(340);
                        let filter = self.routing_filter.trim().to_lowercase();
                        let visible: Vec<_> = snapshot
                            .rules
                            .iter()
                            .filter(|rule| {
                                filter.is_empty()
                                    || rule.value.to_lowercase().contains(&filter)
                                    || rule.outbound.to_lowercase().contains(&filter)
                                    || rule.match_type.to_lowercase().contains(&filter)
                            })
                            .cloned()
                            .collect();
                        if visible.is_empty() {
                            ui.empty(tr(lang, "没有匹配的路由规则", "No matching routing rules"))
                                .icon(IconName::Filter)
                                .description(tr(
                                    lang,
                                    "调整过滤条件，或后端没有配置规则。",
                                    "Adjust the filter, or the backend has no configured rules.",
                                ));
                        } else {
                            let columns = [
                                TableColumn::new(tr(lang, "优先级", "Priority")).w(90),
                                TableColumn::new(tr(lang, "匹配类型", "Match type")).w(130),
                                TableColumn::new(tr(lang, "匹配值", "Value")).w_fill(),
                                TableColumn::new(tr(lang, "出口", "Outbound")).w(170),
                                TableColumn::new(tr(lang, "状态", "State")).w(100),
                            ];
                            ui.table(&columns, visible.len()).h(320).show(|row, index| {
                                let rule = &visible[index];
                                row.text(rule.priority).text_sm();
                                row.text(rule.match_type.clone()).text_sm().muted();
                                row.text(rule.value.clone()).mono().text_sm();
                                row.text(rule.outbound.clone()).text_sm();
                                row.cell(|ui| {
                                    if rule.disabled {
                                        ui.badge(tr(lang, "已禁用", "Disabled")).warning();
                                    } else {
                                        ui.badge(tr(lang, "启用", "Enabled")).success();
                                    }
                                });
                            });
                        }
                    });
                } else if loading {
                    ui.row().gap(8).items_center().children(|ui| {
                        ui.spinner().size(16.0);
                        ui.text(tr(lang, "正在读取 routing.snapshot…", "Loading routing.snapshot…"))
                            .muted();
                    });
                } else {
                    ui.empty(tr(lang, "暂无路由数据", "No routing data"))
                        .icon(IconName::Globe)
                        .description(tr(
                            lang,
                            "点击“刷新路由”从后端读取 routing.snapshot。",
                            "Click “Refresh routing” to read routing.snapshot from the backend.",
                        ));
                }
            });

        if do_refresh {
            self.start_load(LoadKind::Routing);
        }
    }

    fn page_settings(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let connected = self.connected();
        let loading = self.inflight.contains(&LoadKind::Settings);
        let settings = self.settings.clone();
        let settings_err = self.settings_err.clone();
        let appearance = self.appearance.clone();
        let appearance_err = self.appearance_err.clone();
        let startup_error = settings
            .as_ref()
            .and_then(|snapshot| snapshot.startup_error.clone());
        let mut do_refresh = false;
        let mut copied_config = false;

        ui.scroll()
            .w_fill()
            .h_fill()
            .p(20)
            .gap(14)
            .children(|ui| {
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    ui.title(tr(lang, "设置与外观", "Settings & Appearance"));
                    ui.spacer();
                    if ui
                        .button(tr(lang, "刷新设置", "Refresh settings"))
                        .icon(IconName::Refresh)
                        .outline()
                        .disabled(!connected || loading)
                        .clicked()
                    {
                        do_refresh = true;
                    }
                });

                // Chinese IME manual test card: placed first so the field and
                // live counters are visible without scrolling.
                ui.card().children(|ui| {
                    ui.heading(tr(
                        lang,
                        "中文输入法（IME）最小测试",
                        "Chinese IME smoke test",
                    ));
                    ui.text(tr(
                        lang,
                        "下面是一个真实的 CPUI 文本输入框。请切换到中文输入法，组合输入并在候选窗中选词提交到输入框；下方计数会实时更新，用于记录中文 IME 组合输入是否可用。",
                        "This is a real CPUI text input. Switch to a Chinese IME, compose text, and commit a candidate into the field; the counters below update live so the manual IME check can be recorded.",
                    ))
                    .text_sm()
                    .muted();
                    let response = ui
                        .text_input(&mut self.ime_text)
                        .placeholder(tr(
                            lang,
                            "在此输入中文测试 IME 组合输入…（回车提交计数）",
                            "Type here to test IME composition… (press Enter to count a submit)",
                        ))
                        .w_fill()
                        .icon(IconName::Edit)
                        .clearable()
                        .response();
                    if response.changed() {
                        self.ime_changes += 1;
                    }
                    if response.submitted() {
                        self.ime_submits += 1;
                        self.ime_last_submitted = self.ime_text.clone();
                    }
                    ui.row().gap(8).items_center().children(|ui| {
                        ui.badge(format!(
                            "{} {}",
                            tr(lang, "字符数", "Chars"),
                            self.ime_text.chars().count()
                        ))
                        .tone(Tone::Neutral);
                        ui.badge(format!(
                            "{} {}",
                            tr(lang, "UTF-8 字节", "UTF-8 bytes"),
                            self.ime_text.len()
                        ))
                        .tone(Tone::Neutral);
                        ui.badge(format!(
                            "{} {}",
                            tr(lang, "编辑事件", "Edit events"),
                            self.ime_changes
                        ))
                        .tone(Tone::Neutral);
                        ui.badge(format!(
                            "{} {}",
                            tr(lang, "提交次数", "Submits"),
                            self.ime_submits
                        ))
                        .primary();
                    });
                    kv(
                        ui,
                        tr(lang, "最近一次提交", "Last submitted"),
                        if self.ime_last_submitted.is_empty() {
                            "—".into()
                        } else {
                            self.ime_last_submitted.clone()
                        },
                    );
                    kv(
                        ui,
                        tr(lang, "手工验证记录", "Manual check log"),
                        tr(
                            lang,
                            "（由测试者在 docs/cpui-phase0.md 中填写：输入法、组合串、候选词、最终文本）",
                            "(Filled in by the tester in docs/cpui-phase0.md: IME, composition, candidate, final text)",
                        ),
                    );
                });

                if let Some(error) = startup_error.clone() {
                    let description = settings
                        .as_ref()
                        .and_then(|snapshot| snapshot.startup_error_path.clone())
                        .map(|path| format!("{error} · {path}"))
                        .unwrap_or(error);
                    ui.alert(description)
                        .title(tr(lang, "配置加载告警", "Config startup error"))
                        .warning();
                }
                if let Some(error) = settings_err.clone() {
                    ui.alert(error)
                        .title(tr(lang, "settings.snapshot 失败", "settings.snapshot failed"))
                        .danger();
                }

                ui.card().children(|ui| {
                    ui.row().w_fill().items_center().gap(8).children(|ui| {
                        ui.heading(tr(lang, "设置快照", "Settings snapshot"));
                        ui.spacer();
                        if let Some(snapshot) = &settings {
                            if ui
                                .button(tr(lang, "复制配置路径", "Copy config path"))
                                .icon(IconName::Copy)
                                .small()
                                .outline()
                                .clicked()
                            {
                                ui.copy_text(snapshot.config_path.clone());
                                copied_config = true;
                            }
                        }
                    });
                    if let Some(snapshot) = settings.clone() {
                        let s = &snapshot.settings;
                        kv_mono(ui, tr(lang, "配置文件", "Config path"), &snapshot.config_path);
                        ui.row().gap(8).children(|ui| {
                            ui.badge(format!("mode {}", s.mode)).primary();
                            ui.badge(format!("language {}", s.language));
                            ui.badge(format!("SOCKS :{}", s.socks_port)).tone(Tone::Neutral);
                            ui.badge(format!("HTTP :{}", s.http_port)).tone(Tone::Neutral);
                            if s.system_proxy_takeover {
                                ui.badge("system_proxy_takeover").warning();
                            }
                        });
                        kv(ui, "mode", &s.mode);
                        kv(ui, "language", &s.language);
                        kv(ui, "socks_port", s.socks_port);
                        kv(ui, "http_port", s.http_port);
                        kv(
                            ui,
                            "system_proxy_takeover",
                            s.system_proxy_takeover,
                        );
                        kv(ui, "strict_route", s.strict_route);
                        kv(ui, "tun_stack", &s.tun_stack);
                        kv(ui, "dns_server", &s.dns_server);
                        kv(
                            ui,
                            "dns_servers",
                            s.dns_servers
                                .as_ref()
                                .filter(|servers| !servers.is_empty())
                                .map(|servers| servers.join(", "))
                                .unwrap_or_else(|| "—".into()),
                        );
                        kv(ui, "dns_policy", &s.dns_policy);
                        kv(ui, "dns_egress_mode", &s.dns_egress_mode);
                        kv(ui, "blocked_domain_bypass", s.blocked_domain_bypass);
                        kv(ui, "blocked_domain_expiry", s.blocked_domain_expiry);
                        kv(ui, "auto_start_engine", s.auto_start_engine);
                        kv(ui, "close_to_tray", s.close_to_tray);
                        kv(ui, "default_outbound", &s.default_outbound);
                        kv(
                            ui,
                            "selected_adapter_ids",
                            if s.selected_adapter_ids.is_empty() {
                                "—".into()
                            } else {
                                s.selected_adapter_ids.join(", ")
                            },
                        );
                        kv(
                            ui,
                            "adapter_weights",
                            if s.adapter_weights.is_empty() {
                                "—".into()
                            } else {
                                let mut pairs: Vec<String> = s
                                    .adapter_weights
                                    .iter()
                                    .map(|(id, weight)| format!("{id}={weight}"))
                                    .collect();
                                pairs.sort();
                                pairs.join(", ")
                            },
                        );
                        kv(
                            ui,
                            tr(lang, "路由规则数", "routing_rules"),
                            s.routing_rules.len(),
                        );
                        ui.separator();
                        ui.row().gap(8).items_center().children(|ui| {
                            ui.text(tr(lang, "配置迁移", "Config migration")).font_semibold();
                            if snapshot.migration.legacy_found {
                                ui.badge("legacy_found").warning();
                            }
                            if snapshot.migration.applied {
                                ui.badge("applied").success();
                            }
                            if !snapshot.migration.legacy_found && !snapshot.migration.applied {
                                ui.badge(tr(lang, "无需迁移", "Nothing to migrate"))
                                    .tone(Tone::Neutral);
                            }
                        });
                        kv(
                            ui,
                            "legacy_path",
                            if snapshot.migration.legacy_path.is_empty() {
                                "—".into()
                            } else {
                                snapshot.migration.legacy_path.clone()
                            },
                        );
                        if let Some(backup) = &snapshot.migration.backup_path {
                            kv_mono(ui, "backup_path", backup);
                        }
                        if !snapshot.migration.message.is_empty() {
                            kv(ui, "migration.message", &snapshot.migration.message);
                        }
                    } else {
                        ui.text(tr(lang, "暂无设置数据", "No settings data yet")).muted();
                    }
                });

                ui.card().children(|ui| {
                    ui.heading(tr(lang, "外观文件", "Appearance document"));
                    ui.text(tr(
                        lang,
                        "来自后端 appearance.load：返回持久化的 appearance.json 设置映射（解析为 JSON 后展示）。",
                        "From the backend appearance.load: the persisted appearance.json settings map, parsed and shown as JSON.",
                    ))
                    .text_sm()
                    .muted();
                    if let Some(error) = appearance_err.clone() {
                        ui.alert(error)
                            .title(tr(lang, "appearance.load 失败", "appearance.load failed"))
                            .danger();
                    } else if let Some(document) = appearance.clone() {
                        ui.row().gap(8).children(|ui| {
                            ui.badge(format!("version {}", document.version)).primary();
                            if let Some(file) = &document.background_file {
                                ui.badge(format!("background_file {file}"))
                                    .tone(Tone::Neutral);
                            }
                            if let Some(hash) = &document.background_sha256 {
                                ui.badge(format!("sha256 {}", truncate_chars(hash, 12)))
                                    .tone(Tone::Neutral);
                            }
                        });
                        let pretty = serde_json::to_string_pretty(&document.settings)
                            .unwrap_or_else(|_| document.settings.to_string());
                        ui.column()
                            .w_fill()
                            .p(10)
                            .rounded_md()
                            .bg_muted()
                            .children(|ui| {
                                ui.text(pretty)
                                    .mono()
                                    .text_sm()
                                    .selectable()
                                    .w_fill();
                            });
                    } else {
                        ui.text(tr(lang, "暂无外观数据", "No appearance data yet")).muted();
                    }
                });

            });

        if do_refresh {
            self.start_load(LoadKind::Settings);
            self.start_load(LoadKind::Appearance);
        }
        if copied_config {
            self.push_toast(
                tr(lang, "已复制配置路径", "Config path copied"),
                ToastKind::Success,
            );
        }
    }
}

impl App for UiApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.poll_messages();
        self.apply_settings(ui);

        let page = self.page;
        ui.column().fill().children(|ui| {
            self.title_bar(ui);
            ui.row()
                .w_fill()
                .h_fill()
                .overflow_hidden()
                .children(|ui| {
                    self.sidebar(ui);
                    ui.column()
                        .w_fill()
                        .h_fill()
                        .overflow_hidden()
                        .children(|ui| match page {
                            Page::Overview => self.page_overview(ui),
                            Page::Blocked => self.page_blocked(ui),
                            Page::Routing => self.page_routing(ui),
                            Page::Settings => self.page_settings(ui),
                        });
                });
        });

        // Pick up anything that arrived while drawing (and surface its toasts now).
        self.poll_messages();
        self.show_toasts(ui);

        // An engine probe can take ~8 s when HypoMuxCore is absent; keep the
        // "Querying…" spinner alive without blocking the UI thread.
        if self.inflight.contains(&LoadKind::Engine) {
            ui.request_repaint_after(Duration::from_millis(250));
        }
    }

    fn update(&mut self, app: &mut AppControl<'_>) {
        let waker = app.waker();
        self.waker = Some(waker.clone());
        if !self.started {
            self.started = true;
            self.spawn_backend(waker);
        }
        self.poll_messages();
        // The default App::update quits once the last window closes; this override
        // must keep that behaviour or the process lingers with no window.
        if app.windows().is_empty() {
            app.quit();
        }
    }

    fn close_requested(&mut self, _window: Window) -> bool {
        self.shutdown_backend_sync();
        true
    }
}

impl Drop for UiApp {
    fn drop(&mut self) {
        // Normal close already went through close_requested; this covers exits
        // through other paths and guarantees the backend process is reaped.
        self.shutdown_backend_sync();
    }
}

fn main() -> Result<(), cpui::Error> {
    let options = Options::new("HypoMux")
        .size(1180, 780)
        .min_size(960, 640)
        .decorations(false)
        .themes(light_theme(), dark_theme())
        .app_id("com.hypomux.ui");
    cpui::run(options, UiApp::new())
}
