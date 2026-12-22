//! LinkPilot desktop shell on CPUI 0.4.0 (Phase 1 application).
//!
//! Pure CPU-rendered CPUI application backed by the real Go headless backend
//! (`desktop/cmd/linkpilot-backend`) over newline-delimited JSON-RPC on
//! stdin/stdout. Phase 1 migrates all desktop pages into this shell.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod appearance;
mod design;
mod dwm;
mod markdown;
mod models;
mod pages;
mod pages_parity;
mod pages_prefs;
mod pages_tools;
mod util;

use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use appearance::{AppearanceVisual, BackgroundSource};
use cpui::{
    App, AppControl, Appearance, Bitmap, Color, IconName, Locale, Options, Style, Theme, Tone, Ui,
    Waker, Window,
};
use cpui_desktop::{Acquired, SingleInstance, Tray, TrayEvent, TrayItem, TrayMenu};
use dwm::{DwmApplyReport, DwmPlan};
use linkpilot_ipc::{
    AdapterView, AppSettings, AppearanceDocument, AutostartStatus, BackendClient, BackendConfig,
    BackendEvent, BlockedDomainSnapshot, DNSClearRecordsResult, DNSRecordsSnapshot, EngineSnapshot,
    EventNotification, HandshakeResult, IpcError, Outbound, RoutingRule, RoutingSnapshot,
    SettingsSnapshot, SystemAbout, WriteQueue,
};
use serde::Serialize;
use serde_json::{json, Value};

use models::*;
use util::*;

// ---------------------------------------------------------------------------
// Load / operation plumbing
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum LoadKind {
    Settings,
    Autostart,
    Engine,
    Tray,
    Adapters,
    Connections,
    DnsRecords,
    Blocked,
    /// Routing snapshots load lazily through `OpTag::RoutingMeta`; kept so the
    /// deferred load kind stays aligned with the other pages.
    #[allow(dead_code)]
    Routing,
    RuleSets,
    Diagnostics,
    Tun,
    Logs,
    About,
    Updater,
    Appearance,
}

/// Requests shared by every page when connecting or pressing Refresh.
/// Page-specific snapshots are loaded lazily in `load_page`.
const STARTUP_LOADS: [LoadKind; 5] = [
    LoadKind::Settings,
    LoadKind::Engine,
    LoadKind::Tray,
    LoadKind::Adapters,
    LoadKind::Appearance,
];

/// Live speed refresh cadence while the Overview page is visible.
const OVERVIEW_SPEED_POLL_INTERVAL: Duration = Duration::from_millis(1000);

/// Timer bookkeeping for the Overview engine-snapshot poll. Only one poll
/// timer is scheduled at a time; generation bumps invalidate stale timers after
/// page changes or backend disconnects.
#[derive(Debug, Default)]
pub(crate) struct OverviewPollState {
    generation: u64,
    scheduled: bool,
}

impl OverviewPollState {
    pub(crate) fn cancel(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.scheduled = false;
    }

    pub(crate) fn schedule(&mut self) -> Option<u64> {
        if self.scheduled {
            return None;
        }
        self.generation = self.generation.wrapping_add(1);
        self.scheduled = true;
        Some(self.generation)
    }

    pub(crate) fn timer_fired(&mut self, generation: u64) -> bool {
        if generation != self.generation {
            return false;
        }
        self.scheduled = false;
        true
    }

    #[cfg(test)]
    pub(crate) fn is_scheduled(&self) -> bool {
        self.scheduled
    }

    #[cfg(test)]
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }
}

fn overview_poll_allowed(page: Page, connected: bool) -> bool {
    page == Page::Overview && connected
}

fn connected_status_text(lang: Lang) -> &'static str {
    tr(lang, "已连接", "connected")
}

impl LoadKind {
    fn label(self) -> &'static str {
        match self {
            LoadKind::Settings => "settings",
            LoadKind::Autostart => "autostart",
            LoadKind::Engine => "engine",
            LoadKind::Tray => "tray",
            LoadKind::Adapters => "adapters",
            LoadKind::Connections => "connections",
            LoadKind::DnsRecords => "dns-records",
            LoadKind::Blocked => "blocked",
            LoadKind::Routing => "routing",
            LoadKind::RuleSets => "rulesets",
            LoadKind::Diagnostics => "diagnostics",
            LoadKind::Tun => "tun",
            LoadKind::Logs => "logs",
            LoadKind::About => "about",
            LoadKind::Updater => "updater",
            LoadKind::Appearance => "appearance",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct DraftRoutingRule {
    pub id: String,
    pub rule: RoutingRule,
    pub validating: bool,
    pub error: Option<String>,
    pub dirty: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ConnectionSortKey {
    Process,
    Destination,
    Policy,
    Traffic,
    Duration,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ConnectionSort {
    pub key: ConnectionSortKey,
    pub ascending: bool,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct QuickRuleSelection {
    pub connection_id: u64,
    pub connection: ConnectionView,
    pub match_type: String,
    pub value: String,
}

impl QuickRuleSelection {
    pub(crate) fn same(&self, other: &Self) -> bool {
        self.connection_id == other.connection_id
            && self.match_type == other.match_type
            && self.value == other.value
    }
}

#[derive(Clone, Debug)]
pub(crate) struct QuickRuleUi {
    pub selection: QuickRuleSelection,
    pub snapshot: RoutingSnapshot,
    pub outbound: String,
    pub preview: Option<RoutingBatchPreview>,
    pub loading: bool,
    pub saving: bool,
    pub save_error: String,
    pub request: u64,
}

#[derive(Clone, Debug)]
pub(crate) enum RoutingSaveKind {
    Manual {
        show_toast: bool,
    },
    Import {
        previous: Vec<DraftRoutingRule>,
        previous_order: String,
    },
    Batch {
        previous: Vec<DraftRoutingRule>,
        previous_order: String,
        batch_type: String,
    },
}

#[derive(Clone, Debug)]
pub(crate) enum RulesetSaveKind {
    Add,
    Toggle,
    Delete,
}

pub(crate) struct RoutingSaveJob {
    pub rules: Vec<RoutingRule>,
    pub order: Vec<String>,
    pub submitted: Vec<DraftRoutingRule>,
    pub submitted_edit_revision: u64,
    pub revision: u64,
    pub kind: RoutingSaveKind,
    pub show_toast: bool,
}

pub(crate) struct RoutingUi {
    pub view_sets: bool,
    pub match_order: String,
    pub rules: Vec<DraftRoutingRule>,
    pub outbounds: Vec<Outbound>,
    pub active_type: String,
    pub filter: String,
    pub selected: HashSet<String>,
    pub new_value: String,
    pub new_outbound: String,
    pub loading: bool,
    pub saving: bool,
    pub checking_outbounds: bool,
    pub saved_at: String,
    pub pending_save: bool,
    pub engine_phase: String,
    pub engine_mode: String,
    pub restart_required: bool,
    pub restart_reason: String,
    pub delete_open: bool,
    pub process_open: bool,
    pub processes: Vec<RunningProcess>,
    pub process_search: String,
    pub process_loading: bool,
    pub import_preview: Option<RoutingSnapshot>,
    pub import_preview_open: bool,
    pub batch_open: bool,
    pub batch_type: String,
    pub batch_outbound: String,
    pub batch_text: String,
    pub batch_preview: Option<RoutingBatchPreview>,
    pub batch_checking: bool,
    pub batch_applying: bool,
    pub replace_batch_conflicts: bool,
    pub backend_revision: Option<String>,
    pub edit_revision: u64,
    pub submitted_revision: u64,
    pub loaded: bool,
    pub load_request: u64,
    pub load_revision: u64,
    pub load_quiet: bool,
    pub validation_sequences: HashMap<String, u64>,
    pub validation_tokens: HashMap<String, u64>,
    pub autosave_generation: u64,
    pub add_pending: bool,
    pub add_sequence: u64,
    pub add_id: String,
    pub add_value: String,
    pub add_candidate: Option<DraftRoutingRule>,
    pub add_outbound: String,
    pub save_counter: u64,
    pub save_active: Option<RoutingSaveJob>,
    pub save_pending: Option<RoutingSaveJob>,
    pub reload_open: bool,
    pub routing_engine_request: Option<u64>,
    pub import_path: String,
    pub export_path: String,
    pub import_path_open: bool,
    pub export_path_open: bool,
    pub import_pending: bool,
    pub export_pending: bool,
    pub batch_request: u64,
}

impl Default for RoutingUi {
    fn default() -> Self {
        Self {
            view_sets: false,
            match_order: "process,domain,ip".into(),
            rules: Vec::new(),
            outbounds: Vec::new(),
            active_type: "process".into(),
            filter: String::new(),
            selected: HashSet::new(),
            new_value: String::new(),
            new_outbound: "aggregation".into(),
            loading: true,
            saving: false,
            checking_outbounds: false,
            saved_at: String::new(),
            pending_save: false,
            engine_phase: "stopped".into(),
            engine_mode: "tun".into(),
            restart_required: false,
            restart_reason: String::new(),
            delete_open: false,
            process_open: false,
            processes: Vec::new(),
            process_search: String::new(),
            process_loading: false,
            import_preview: None,
            import_preview_open: false,
            batch_open: false,
            batch_type: "domain".into(),
            batch_outbound: "aggregation".into(),
            batch_text: String::new(),
            batch_preview: None,
            batch_checking: false,
            batch_applying: false,
            replace_batch_conflicts: false,
            backend_revision: None,
            edit_revision: 0,
            submitted_revision: u64::MAX,
            loaded: false,
            load_request: 0,
            load_revision: 0,
            load_quiet: false,
            validation_sequences: HashMap::new(),
            validation_tokens: HashMap::new(),
            autosave_generation: 0,
            add_pending: false,
            add_sequence: 0,
            add_id: String::new(),
            add_value: String::new(),
            add_candidate: None,
            add_outbound: String::new(),
            save_counter: 0,
            save_active: None,
            save_pending: None,
            reload_open: false,
            routing_engine_request: None,
            import_path: String::new(),
            export_path: String::new(),
            import_path_open: false,
            export_path_open: false,
            import_pending: false,
            export_pending: false,
            batch_request: 0,
        }
    }
}

pub(crate) struct RulesetsUi {
    pub sets: Vec<RuleSet>,
    pub loading: bool,
    pub load_failed: bool,
    pub load_error: String,
    pub loaded_once: bool,
    pub busy_id: String,
    pub notice: Option<(bool, String)>,
    pub draft_name: String,
    pub draft_url: String,
    pub draft_outbound: String,
    pub draft_priority: String,
    pub selected_id: String,
    pub query: String,
    pub page: usize,
    pub content: Option<RuleSetEntries>,
    pub content_error: String,
    pub content_loading: bool,
    pub entries_seq: u64,
    pub delete_target: Option<RuleSet>,
    pub delete_error: String,
}

impl Default for RulesetsUi {
    fn default() -> Self {
        Self {
            sets: Vec::new(),
            loading: true,
            load_failed: false,
            load_error: String::new(),
            loaded_once: false,
            busy_id: String::new(),
            notice: None,
            draft_name: String::new(),
            draft_url: String::new(),
            draft_outbound: "direct".into(),
            draft_priority: "0".into(),
            selected_id: String::new(),
            query: String::new(),
            page: 0,
            content: None,
            content_error: String::new(),
            content_loading: false,
            entries_seq: 0,
            delete_target: None,
            delete_error: String::new(),
        }
    }
}

pub(crate) struct ConnectionsUi {
    pub snapshot: ConnectionListSnapshot,
    pub has_snapshot: bool,
    pub load_error: bool,
    pub load_error_detail: String,
    pub load_error_announced: bool,
    pub loading: bool,
    pub refreshing: bool,
    pub live: bool,
    pub query: String,
    pub page: usize,
    pub group_processes: bool,
    pub expanded_processes: HashSet<String>,
    pub outbound_filter: String,
    pub adapter_filter: String,
    pub sort: ConnectionSort,
    pub request_active: bool,
    pub poll_generation: u64,
    pub context_menu_id: Option<u64>,
    pub quick_rule: Option<QuickRuleUi>,
    pub quick_rule_open: bool,
    pub quick_rule_request: u64,
}

impl Default for ConnectionsUi {
    fn default() -> Self {
        Self {
            snapshot: ConnectionListSnapshot {
                phase: "stopped".into(),
                mode: "tun".into(),
                sampled_at: String::new(),
                connections: Vec::new(),
            },
            has_snapshot: false,
            load_error: false,
            load_error_detail: String::new(),
            load_error_announced: false,
            loading: true,
            refreshing: false,
            live: true,
            query: String::new(),
            page: 0,
            group_processes: true,
            expanded_processes: HashSet::new(),
            outbound_filter: "all".into(),
            adapter_filter: String::new(),
            sort: ConnectionSort {
                key: ConnectionSortKey::Duration,
                ascending: false,
            },
            request_active: false,
            poll_generation: 0,
            context_menu_id: None,
            quick_rule: None,
            quick_rule_open: false,
            quick_rule_request: 0,
        }
    }
}

pub(crate) struct DnsRecordsUi {
    pub snapshot: DNSRecordsSnapshot,
    pub has_snapshot: bool,
    pub load_error: String,
    pub load_error_announced: bool,
    pub loading: bool,
    pub refreshing: bool,
    pub clearing: bool,
    pub clear_error: Option<String>,
    pub request_active: bool,
    pub poll_generation: u64,
    pub discard_next_reply: bool,
}

impl Default for DnsRecordsUi {
    fn default() -> Self {
        Self {
            snapshot: DNSRecordsSnapshot::default(),
            has_snapshot: false,
            load_error: String::new(),
            load_error_announced: false,
            loading: true,
            refreshing: false,
            clearing: false,
            clear_error: None,
            request_active: false,
            poll_generation: 0,
            discard_next_reply: false,
        }
    }
}

static NEXT_UI_ID: AtomicU64 = AtomicU64::new(1);

pub(crate) fn new_ui_id() -> String {
    format!("ui-{}", NEXT_UI_ID.fetch_add(1, Ordering::Relaxed))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EngineBusy {
    Start,
    Stop,
    Restart,
}

#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)]
enum OpTag {
    SettingsUpdate {
        settings: AppSettings,
        fields: Vec<String>,
    },
    SettingsSetAutostart(bool),
    SettingsSetAutoStartEngine(bool),
    EngineStart {
        mode: Option<String>,
    },
    EngineStop,
    EngineRestart,
    EngineSaveScheduling {
        mode: String,
        strategy: Option<String>,
        adapters: Vec<AdapterView>,
    },
    AdapterRefresh,
    AdapterSaveSelection {
        mode: String,
        weighted: bool,
        strategy: Option<String>,
        adapters: Vec<AdapterView>,
    },
    BlockedAdd {
        adapter: String,
        domain: String,
    },
    BlockedRemove {
        adapter: String,
        domain: String,
    },
    BlockedClear,
    RoutingSave {
        rules: Vec<RoutingRule>,
        order: Vec<String>,
        revision: Option<String>,
    },
    RoutingValidate {
        rule: RoutingRule,
        existing: Vec<RoutingRule>,
        draft_id: String,
        sequence: u64,
        is_new: bool,
    },
    RoutingListProcessChoices,
    RoutingMeta {
        request: Option<u64>,
        quiet: bool,
    },
    RoutingPreviewBatch {
        match_type: String,
        values: Vec<String>,
        outbound: String,
        existing: Vec<RoutingRule>,
        request: u64,
    },
    RoutingImport {
        path: String,
    },
    RoutingExport {
        rules: Vec<RoutingRule>,
        order: Vec<String>,
        path: String,
    },
    RoutingCheckOutbounds,
    ConnectionsQuickOpen {
        selection: QuickRuleSelection,
        request: u64,
    },
    ConnectionsQuickPreview {
        selection: QuickRuleSelection,
        outbound: String,
        existing: Vec<RoutingRule>,
        request: u64,
    },
    ConnectionsQuickSave {
        selection: QuickRuleSelection,
        outbound: String,
        confirmed_existing: Option<String>,
        phase: String,
        mode: String,
    },
    RuleSetsEntries {
        id: String,
        query: String,
        offset: usize,
        limit: usize,
        seq: u64,
    },
    RuleSetsSave {
        sets: Vec<Value>,
        kind: RulesetSaveKind,
    },
    RuleSetsUpdate {
        id: String,
    },
    DiagnosticsRun {
        adapter_ids: Vec<String>,
    },
    DiagnosticsCancel,
    DiagnosticsExportLogs {
        path: String,
    },
    DiagnosticsOpenLogDir,
    MtuCurrent {
        adapter_id: String,
    },
    MtuDetect {
        adapter_id: String,
        target: String,
    },
    MtuCancel,
    MtuApply {
        adapter_id: String,
    },
    MtuRestore {
        adapter_id: String,
    },
    TunPreflight {
        adapter_ids: Vec<String>,
    },
    WfpRepair,
    DnsClearCache,
    DnsClearRecords,
    AppearanceUpdate {
        payload: String,
    },
    AppearanceImportWallpaper {
        path: String,
        payload: Option<String>,
    },
    UpdaterCheck,
    UpdaterDownload {
        release: Value,
    },
    UpdaterLaunchInstaller {
        path: String,
    },
    HostOpenDirectory {
        path: String,
    },
    HostOpenUrl {
        url: String,
    },
    McpStatus,
    McpEnable {
        port: i32,
        read_only: bool,
    },
    McpDisable,
    McpPending,
    McpDecide {
        id: String,
        allow: bool,
    },
}

impl OpTag {
    fn engine_busy(&self) -> Option<EngineBusy> {
        match self {
            OpTag::EngineStart { .. } => Some(EngineBusy::Start),
            OpTag::EngineStop => Some(EngineBusy::Stop),
            OpTag::EngineRestart => Some(EngineBusy::Restart),
            _ => None,
        }
    }

    fn label(&self) -> &'static str {
        match self {
            OpTag::SettingsUpdate { .. } => "settings.update",
            OpTag::SettingsSetAutostart(_) => "settings.setAutostart",
            OpTag::SettingsSetAutoStartEngine(_) => "settings.setAutoStartEngine",
            OpTag::EngineStart { .. } => "engine.start",
            OpTag::EngineStop => "engine.stop",
            OpTag::EngineRestart => "engine.restart",
            OpTag::EngineSaveScheduling { .. } => "engine.saveScheduling",
            OpTag::AdapterRefresh => "adapter.refresh",
            OpTag::AdapterSaveSelection { .. } => "adapter.saveSelection",
            OpTag::BlockedAdd { .. } => "blockedDomains.add",
            OpTag::BlockedRemove { .. } => "blockedDomains.remove",
            OpTag::BlockedClear => "blockedDomains.clear",
            OpTag::RoutingSave { .. } => "routing.save",
            OpTag::RoutingValidate { .. } => "routing.validate",
            OpTag::RoutingListProcessChoices => "routing.listProcessChoices",
            OpTag::RoutingMeta { .. } => "routing.snapshot",
            OpTag::RoutingPreviewBatch { .. } => "routing.previewBatch",
            OpTag::RoutingImport { .. } => "routing.import",
            OpTag::RoutingExport { .. } => "routing.export",
            OpTag::RoutingCheckOutbounds => "routing.snapshot",
            OpTag::ConnectionsQuickOpen { .. } => "routing.snapshot",
            OpTag::ConnectionsQuickPreview { .. } => "routing.previewBatch",
            OpTag::ConnectionsQuickSave { .. } => "routing.save",
            OpTag::RuleSetsEntries { .. } => "ruleSets.entries",
            OpTag::RuleSetsSave { .. } => "ruleSets.save",
            OpTag::RuleSetsUpdate { .. } => "ruleSets.update",
            OpTag::DiagnosticsRun { .. } => "diagnostics.run",
            OpTag::DiagnosticsCancel => "diagnostics.cancel",
            OpTag::DiagnosticsExportLogs { .. } => "diagnostics.exportLogs",
            OpTag::DiagnosticsOpenLogDir => "diagnostics.openLogDirectory",
            OpTag::MtuCurrent { .. } => "mtu.current",
            OpTag::MtuDetect { .. } => "mtu.detect",
            OpTag::MtuCancel => "mtu.cancel",
            OpTag::MtuApply { .. } => "mtu.apply",
            OpTag::MtuRestore { .. } => "mtu.restore",
            OpTag::TunPreflight { .. } => "tun.preflight",
            OpTag::WfpRepair => "wfp.repair",
            OpTag::DnsClearCache => "dns.clearCache",
            OpTag::DnsClearRecords => "dns.clearRecords",
            OpTag::AppearanceUpdate { .. } => "appearance.update",
            OpTag::AppearanceImportWallpaper { .. } => "appearance.importWallpaper",
            OpTag::UpdaterCheck => "updater.check",
            OpTag::UpdaterDownload { .. } => "updater.download",
            OpTag::UpdaterLaunchInstaller { .. } => "updater.launchInstaller",
            OpTag::HostOpenDirectory { .. } => "host.openDirectory",
            OpTag::HostOpenUrl { .. } => "host.openURL",
            OpTag::McpStatus => "mcp.status",
            OpTag::McpEnable { .. } => "mcp.enable",
            OpTag::McpDisable => "mcp.disable",
            OpTag::McpPending => "mcp.pending",
            OpTag::McpDecide { .. } => "mcp.decide",
        }
    }
}

#[allow(clippy::large_enum_variant)]
enum Msg {
    Reply {
        kind: LoadKind,
        elapsed_ms: u64,
        result: Result<Value, IpcError>,
    },
    Done {
        tag: OpTag,
        elapsed_ms: u64,
        result: Result<Value, IpcError>,
    },
    Event(EventNotification),
    Timer(String),
    Closed {
        code: Option<i32>,
        stderr_tail: String,
    },
}

fn light_theme() -> Theme {
    design::base_theme(false)
}

fn dark_theme() -> Theme {
    design::base_theme(true)
}

fn enc<T: Serialize>(label: &str, result: Result<T, IpcError>) -> Result<Value, IpcError> {
    result.and_then(|value| {
        serde_json::to_value(value)
            .map_err(|error| IpcError::Protocol(format!("serialize {label}: {error}")))
    })
}

fn enc_unit(label: &str, result: Result<(), IpcError>) -> Result<Value, IpcError> {
    result.map(|_| json!({})).map_err(|error| {
        if matches!(error, IpcError::Protocol(_)) {
            IpcError::Protocol(format!("{label}: {error}"))
        } else {
            error
        }
    })
}

fn fetch(client: &BackendClient, kind: LoadKind) -> Result<Value, IpcError> {
    match kind {
        LoadKind::Settings => enc("settings.snapshot", client.settings_snapshot()),
        LoadKind::Autostart => enc("autostart.get", client.autostart_get()),
        LoadKind::Engine => enc(
            "engine.snapshot",
            client.engine_snapshot_timeout(Duration::from_secs(16)),
        ),
        LoadKind::Tray => client.engine_tray_status(),
        LoadKind::Adapters => enc("adapter.list", client.adapter_list()),
        LoadKind::Connections => client.engine_connections(),
        LoadKind::DnsRecords => enc("dns.records", client.dns_records()),
        LoadKind::Blocked => enc("blockedDomains.list", client.blocked_domains_list()),
        LoadKind::Routing => enc("routing.snapshot", client.routing_snapshot()),
        LoadKind::RuleSets => enc("ruleSets.list", client.rulesets_list()),
        LoadKind::Diagnostics => client.diagnostics_latest(),
        LoadKind::Tun => client.tun_latest(),
        LoadKind::Logs => client.diagnostics_logs(),
        LoadKind::About => enc("system.about", client.system_about()),
        LoadKind::Updater => client.updater_progress(),
        LoadKind::Appearance => enc("appearance.snapshot", client.appearance_snapshot()),
    }
}

fn run_op(client: &BackendClient, tag: &OpTag) -> Result<Value, IpcError> {
    match tag {
        OpTag::SettingsUpdate { settings, fields } => {
            let refs: Vec<&str> = fields.iter().map(String::as_str).collect();
            enc("settings.update", client.settings_update(settings, &refs))
        }
        OpTag::SettingsSetAutostart(enabled) => enc(
            "settings.setAutostart",
            client.settings_set_autostart(*enabled),
        ),
        OpTag::SettingsSetAutoStartEngine(enabled) => enc(
            "settings.setAutoStartEngine",
            client.settings_set_auto_start_engine(*enabled),
        ),
        OpTag::EngineStart { mode } => enc("engine.start", client.engine_start(mode.as_deref())),
        OpTag::EngineStop => enc("engine.stop", client.engine_stop()),
        OpTag::EngineRestart => enc("engine.restart", client.engine_restart()),
        OpTag::EngineSaveScheduling {
            mode,
            strategy,
            adapters,
        } => enc(
            "engine.saveScheduling",
            client.engine_save_scheduling(mode, strategy.as_deref(), adapters),
        ),
        OpTag::AdapterRefresh => enc("adapter.refresh", client.adapter_refresh()),
        OpTag::AdapterSaveSelection {
            mode,
            weighted,
            strategy,
            adapters,
        } => enc(
            "adapter.saveSelection",
            client.adapter_save_selection(mode, *weighted, strategy.as_deref(), adapters),
        ),
        OpTag::BlockedAdd { adapter, domain } => enc_unit(
            "blockedDomains.add",
            client.blocked_domains_add(adapter, domain),
        ),
        OpTag::BlockedRemove { adapter, domain } => enc_unit(
            "blockedDomains.remove",
            client.blocked_domains_remove(adapter, domain),
        ),
        OpTag::BlockedClear => enc_unit("blockedDomains.clear", client.blocked_domains_clear()),
        OpTag::RoutingSave {
            rules,
            order,
            revision,
            ..
        } => enc(
            "routing.save",
            client.routing_save(rules, order, revision.as_deref()),
        ),
        OpTag::RoutingValidate {
            rule,
            existing,
            draft_id,
            sequence,
            is_new,
        } => {
            let mut value = client.routing_validate(rule, existing)?;
            if let Some(map) = value.as_object_mut() {
                map.insert("draft_id".into(), json!(draft_id));
                map.insert("sequence".into(), json!(sequence));
                map.insert("is_new".into(), json!(is_new));
            }
            Ok(value)
        }
        OpTag::RoutingListProcessChoices => client.routing_list_process_choices().map(Value::Array),
        OpTag::RoutingMeta { .. } => enc("routing.snapshot", client.routing_snapshot()),
        OpTag::RoutingPreviewBatch {
            match_type,
            values,
            outbound,
            existing,
            request,
        } => {
            let mut value = client.routing_preview_batch(match_type, values, outbound, existing)?;
            if let Some(map) = value.as_object_mut() {
                map.insert("request".into(), json!(request));
            }
            Ok(value)
        }
        OpTag::RoutingImport { path } => enc("routing.import", client.routing_import(path)),
        OpTag::RoutingExport { rules, order, path } => {
            enc("routing.export", client.routing_export(rules, order, path))
        }
        OpTag::RoutingCheckOutbounds => enc("routing.snapshot", client.routing_snapshot()),
        OpTag::ConnectionsQuickOpen { selection, request } => {
            let snapshot = client.routing_snapshot()?;
            let mut value = serde_json::to_value(snapshot).map_err(|error| {
                IpcError::Protocol(format!("serialize routing.snapshot: {error}"))
            })?;
            if let Some(map) = value.as_object_mut() {
                map.insert("request".into(), json!(request));
                map.insert(
                    "connection".into(),
                    serde_json::to_value(&selection.connection).unwrap_or(Value::Null),
                );
                map.insert(
                    "selection".into(),
                    serde_json::to_value(selection).unwrap_or(Value::Null),
                );
            }
            Ok(value)
        }
        OpTag::ConnectionsQuickPreview {
            selection,
            outbound,
            existing,
            request,
        } => {
            let values = [selection.value.clone()];
            let mut value =
                client.routing_preview_batch(&selection.match_type, &values, outbound, existing)?;
            if let Some(map) = value.as_object_mut() {
                map.insert("request".into(), json!(request));
            }
            Ok(value)
        }
        OpTag::ConnectionsQuickSave {
            selection,
            outbound,
            confirmed_existing,
            ..
        } => {
            let latest = client.routing_snapshot()?;
            let latest_rules = latest.rules.clone();
            let preview_value = client.routing_preview_batch(
                &selection.match_type,
                std::slice::from_ref(&selection.value),
                outbound,
                &latest_rules,
            )?;
            let preview: RoutingBatchPreview = serde_json::from_value(preview_value.clone())
                .map_err(|error| {
                    IpcError::Protocol(format!("decode routing.previewBatch: {error}"))
                })?;
            let Some(item) = preview.items.first().cloned() else {
                return Ok(json!({
                    "kind": "invalid",
                    "message": "The rule value is invalid",
                    "snapshot": latest,
                    "preview": preview,
                }));
            };
            if item.status == "invalid" {
                return Ok(json!({
                    "kind": "invalid",
                    "message": if item.message.is_empty() { "The rule value is invalid".to_string() } else { item.message.clone() },
                    "snapshot": latest,
                    "preview": preview,
                }));
            }
            if item.status == "duplicate" {
                return Ok(json!({
                    "kind": "duplicate",
                    "snapshot": latest,
                    "preview": preview,
                }));
            }
            if item.status == "conflict"
                && confirmed_existing.as_deref() != Some(item.existing_outbound.as_str())
            {
                return Ok(json!({
                    "kind": "changed",
                    "snapshot": latest,
                    "preview": preview,
                }));
            }
            let Some(rule) = item.rule.clone() else {
                return Ok(json!({
                    "kind": "invalid",
                    "message": "The rule value is invalid",
                    "snapshot": latest,
                    "preview": preview,
                }));
            };
            let identity = pages::routing_rule_identity(&rule.match_type, &rule.value);
            let mut next_rules = latest_rules;
            if item.status == "conflict" {
                next_rules.retain(|existing_rule| {
                    pages::routing_rule_identity(&existing_rule.match_type, &existing_rule.value)
                        != identity
                });
            }
            next_rules.push(rule);
            let order = pages::normalize_match_order(&latest.match_order);
            let order_list: Vec<String> = order.split(',').map(|part| part.to_string()).collect();
            let saved = client.routing_save(&next_rules, &order_list, Some(&latest.revision))?;
            let was_conflict = item.status == "conflict";
            let saved_value = serde_json::to_value(saved)
                .map_err(|error| IpcError::Protocol(format!("serialize routing.save: {error}")))?;
            Ok(json!({
                "kind": "saved",
                "was_conflict": was_conflict,
                "saved": saved_value,
                "outbound": outbound,
                "match_type": selection.match_type,
                "value": selection.value,
            }))
        }
        OpTag::RuleSetsEntries {
            id,
            query,
            offset,
            limit,
            seq,
        } => {
            let mut value = client.rulesets_entries(id, query, *offset, *limit)?;
            if let Some(map) = value.as_object_mut() {
                map.insert("seq".into(), json!(seq));
                map.insert("id".into(), json!(id));
            }
            Ok(value)
        }
        OpTag::RuleSetsSave { sets, .. } => enc("ruleSets.save", client.rulesets_save(sets)),
        OpTag::RuleSetsUpdate { id } => enc("ruleSets.update", client.rulesets_update(id)),
        OpTag::DiagnosticsRun { adapter_ids } => client.diagnostics_run(adapter_ids),
        OpTag::DiagnosticsCancel => client.diagnostics_cancel(),
        OpTag::DiagnosticsExportLogs { path } => enc(
            "diagnostics.exportLogs",
            client.diagnostics_export_logs(path),
        ),
        OpTag::DiagnosticsOpenLogDir => enc_unit(
            "diagnostics.openLogDirectory",
            client.diagnostics_open_log_directory(),
        ),
        OpTag::MtuCurrent { adapter_id } => client.mtu_current(adapter_id),
        OpTag::MtuDetect { adapter_id, target } => client.mtu_detect(adapter_id, target),
        OpTag::MtuCancel => client.mtu_cancel(),
        OpTag::MtuApply { adapter_id } => client.mtu_apply(adapter_id),
        OpTag::MtuRestore { adapter_id } => client.mtu_restore(adapter_id),
        OpTag::TunPreflight { adapter_ids } => client.tun_preflight(adapter_ids),
        OpTag::WfpRepair => client.wfp_repair(),
        OpTag::DnsClearCache => client.dns_clear_cache(),
        OpTag::DnsClearRecords => enc("dns.clearRecords", client.dns_clear_records()),
        OpTag::AppearanceUpdate { payload } => {
            enc("appearance.update", client.appearance_update(payload))
        }
        OpTag::AppearanceImportWallpaper { path, payload } => enc(
            "appearance.importWallpaper",
            client.appearance_import_wallpaper(path, payload.as_deref()),
        ),
        OpTag::UpdaterCheck => client.updater_check(),
        OpTag::UpdaterDownload { release } => {
            enc("updater.download", client.updater_download(release))
        }
        OpTag::UpdaterLaunchInstaller { path } => enc_unit(
            "updater.launchInstaller",
            client.updater_launch_installer(path),
        ),
        OpTag::HostOpenDirectory { path } => {
            enc_unit("host.openDirectory", client.host_open_directory(path))
        }
        OpTag::HostOpenUrl { url } => enc_unit("host.openURL", client.host_open_url(url)),
        OpTag::McpStatus => enc("mcp.status", client.mcp_status()),
        OpTag::McpEnable { port, read_only } => {
            enc("mcp.enable", client.mcp_enable(*port, *read_only))
        }
        OpTag::McpDisable => enc_unit("mcp.disable", client.mcp_disable()),
        OpTag::McpPending => enc("mcp.pending", client.mcp_pending()),
        OpTag::McpDecide { id, allow } => enc_unit("mcp.decide", client.mcp_decide(id, *allow)),
    }
}

// ---------------------------------------------------------------------------
// Application state
// ---------------------------------------------------------------------------

pub(crate) const SETTINGS_FIELDS: &[&str] = &[
    "default_outbound",
    "language",
    "update_channel",
    "socks_port",
    "http_port",
    "system_proxy_takeover",
    "strict_route",
    "tun_stack",
    "dns_mode",
    "dns_domain_rules",
    "force_tun_connectivity_bypass",
    "blocked_domain_bypass",
    "blocked_domain_expiry",
    "close_to_tray",
    "hide_virtual_adapters",
    "auto_connect_wifi",
    "dns_server",
    "dns_servers",
    "doh_servers",
    "dot_servers",
    "dns_policy",
    "dns_egress_mode",
    "dns_adapter_id",
];

pub(crate) fn normalize_list(value: &Option<Vec<String>>) -> Vec<String> {
    value
        .clone()
        .unwrap_or_default()
        .into_iter()
        .map(|item| item.trim().to_string())
        .filter(|item| !item.is_empty())
        .collect()
}

pub(crate) fn parse_csv(text: &str) -> Vec<String> {
    text.split([',', ';', '\n'])
        .map(|part| part.trim().to_string())
        .filter(|part| !part.is_empty())
        .collect()
}

pub(crate) fn settings_dirty_fields(old: &AppSettings, draft: &AppSettings) -> Vec<&'static str> {
    let mut out = Vec::new();
    if old.default_outbound != draft.default_outbound {
        out.push("default_outbound");
    }
    if old.language != draft.language {
        out.push("language");
    }
    if old.update_channel.clone().unwrap_or_default()
        != draft.update_channel.clone().unwrap_or_default()
    {
        out.push("update_channel");
    }
    if old.socks_port != draft.socks_port {
        out.push("socks_port");
    }
    if old.http_port != draft.http_port {
        out.push("http_port");
    }
    if old.system_proxy_takeover != draft.system_proxy_takeover {
        out.push("system_proxy_takeover");
    }
    if old.strict_route != draft.strict_route {
        out.push("strict_route");
    }
    if old.tun_stack != draft.tun_stack {
        out.push("tun_stack");
    }
    if old.dns_mode != draft.dns_mode {
        out.push("dns_mode");
    }
    if crate::pages_prefs::canonical_dns_domain_rules_for_compare(&old.dns_domain_rules)
        != crate::pages_prefs::canonical_dns_domain_rules_for_compare(&draft.dns_domain_rules)
    {
        out.push("dns_domain_rules");
    }
    if old.force_tun_connectivity_bypass != draft.force_tun_connectivity_bypass {
        out.push("force_tun_connectivity_bypass");
    }
    if old.blocked_domain_bypass != draft.blocked_domain_bypass {
        out.push("blocked_domain_bypass");
    }
    if old.blocked_domain_expiry != draft.blocked_domain_expiry {
        out.push("blocked_domain_expiry");
    }
    if old.close_to_tray != draft.close_to_tray {
        out.push("close_to_tray");
    }
    if old.hide_virtual_adapters != draft.hide_virtual_adapters {
        out.push("hide_virtual_adapters");
    }
    if old.auto_connect_wifi != draft.auto_connect_wifi {
        out.push("auto_connect_wifi");
    }
    if old.dns_server != draft.dns_server {
        out.push("dns_server");
    }
    if normalize_list(&old.dns_servers) != normalize_list(&draft.dns_servers) {
        out.push("dns_servers");
    }
    if normalize_list(&old.doh_servers) != normalize_list(&draft.doh_servers) {
        out.push("doh_servers");
    }
    if normalize_list(&old.dot_servers) != normalize_list(&draft.dot_servers) {
        out.push("dot_servers");
    }
    if old.dns_policy != draft.dns_policy {
        out.push("dns_policy");
    }
    if old.dns_egress_mode != draft.dns_egress_mode {
        out.push("dns_egress_mode");
    }
    if old.dns_adapter_id.clone().unwrap_or_default()
        != draft.dns_adapter_id.clone().unwrap_or_default()
    {
        out.push("dns_adapter_id");
    }
    out
}

pub(crate) fn copy_settings_field(draft: &mut AppSettings, source: &AppSettings, field: &str) {
    match field {
        "default_outbound" => draft.default_outbound = source.default_outbound.clone(),
        "language" => draft.language = source.language.clone(),
        "update_channel" => draft.update_channel = source.update_channel.clone(),
        "socks_port" => draft.socks_port = source.socks_port,
        "http_port" => draft.http_port = source.http_port,
        "system_proxy_takeover" => draft.system_proxy_takeover = source.system_proxy_takeover,
        "strict_route" => draft.strict_route = source.strict_route,
        "tun_stack" => draft.tun_stack = source.tun_stack.clone(),
        "dns_mode" => draft.dns_mode = source.dns_mode.clone(),
        "dns_domain_rules" => draft.dns_domain_rules = source.dns_domain_rules.clone(),
        "force_tun_connectivity_bypass" => {
            draft.force_tun_connectivity_bypass = source.force_tun_connectivity_bypass
        }
        "blocked_domain_bypass" => draft.blocked_domain_bypass = source.blocked_domain_bypass,
        "blocked_domain_expiry" => draft.blocked_domain_expiry = source.blocked_domain_expiry,
        "close_to_tray" => draft.close_to_tray = source.close_to_tray,
        "hide_virtual_adapters" => draft.hide_virtual_adapters = source.hide_virtual_adapters,
        "auto_connect_wifi" => draft.auto_connect_wifi = source.auto_connect_wifi,
        "dns_server" => draft.dns_server = source.dns_server.clone(),
        "dns_servers" => draft.dns_servers = source.dns_servers.clone(),
        "doh_servers" => draft.doh_servers = source.doh_servers.clone(),
        "dot_servers" => draft.dot_servers = source.dot_servers.clone(),
        "dns_policy" => draft.dns_policy = source.dns_policy.clone(),
        "dns_egress_mode" => draft.dns_egress_mode = source.dns_egress_mode.clone(),
        "dns_adapter_id" => draft.dns_adapter_id = source.dns_adapter_id.clone(),
        _ => {}
    }
}

pub(crate) struct UiApp {
    lang: Lang,
    lang_user_set: bool,
    dark: bool,
    applied_lang: Option<Lang>,
    applied_theme_key: Option<String>,
    applied_dwm_key: Option<String>,
    dwm_report: Option<DwmApplyReport>,
    background_cache_key: Option<String>,
    background_bitmap: Option<Bitmap>,
    background_notice: Option<String>,
    appearance_visual_cache: Option<(Value, Option<String>, Rc<AppearanceVisual>)>,
    page: Page,
    last_loaded_page: Option<Page>,
    overview_poll: OverviewPollState,
    compact_nav: bool,

    started: bool,
    waker: Option<Waker>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    client: Option<BackendClient>,
    handshake: Option<HandshakeResult>,
    backend_pid: Option<u32>,
    backend_error: Option<String>,
    backend_not_found: Option<Vec<String>>,
    backend_closed: Option<String>,
    connect_ms: Option<u64>,
    inflight: HashSet<LoadKind>,
    last_error: Option<String>,
    mutating: usize,
    engine_busy: Option<EngineBusy>,
    queue: WriteQueue,

    instance: Option<SingleInstance>,
    instance_error: Option<String>,
    tray: Option<Tray>,
    tray_tried: bool,
    tray_error: Option<String>,
    tray_menu_sig: u8,
    quitting: bool,
    hide_pending: bool,
    tray_status: Option<TraySnapshot>,

    settings: Option<SettingsSnapshot>,
    settings_err: Option<String>,
    settings_draft: Option<AppSettings>,
    socks_port_text: String,
    http_port_text: String,
    update_channel_text: String,
    dns_servers_text: String,
    doh_servers_text: String,
    dot_servers_text: String,
    dns_adapter_id_text: String,
    autostart: Option<AutostartStatus>,
    autostart_err: Option<String>,
    engine: Option<EngineSnapshot>,
    engine_err: Option<String>,
    engine_unavailable: bool,
    adapters: Vec<AdapterView>,
    adapters_err: Option<String>,
    connections_ui: ConnectionsUi,
    dns_records_ui: DnsRecordsUi,
    blocked: Option<BlockedDomainSnapshot>,
    blocked_err: Option<String>,
    blocked_filter: String,
    blocked_adapter_draft: String,
    blocked_domain_draft: String,
    blocked_page: usize,
    routing_ui: RoutingUi,
    rulesets_ui: RulesetsUi,
    diagnostics: Option<DiagnosticSnapshot>,
    diagnostics_err: Option<String>,
    diag_selected: HashSet<String>,
    logs: Option<SupportLogSnapshot>,
    logs_err: Option<String>,
    logs_export_path: String,
    logs_open_err: Option<String>,
    mtu_current: Option<MTUInfo>,
    mtu_result: Option<MTUResult>,
    mtu_err: Option<String>,
    mtu_adapter_id: String,
    mtu_target: String,
    mtu_apply_msg: Option<String>,
    tun: Option<TunPreflightSnapshot>,
    tun_err: Option<String>,
    wfp_result: Option<WFPRepairResult>,
    wfp_err: Option<String>,
    dns_cache_result: Option<DNSCacheClearResult>,
    dns_cache_err: Option<String>,
    dns_cache_busy: bool,
    dns_domain_rule_domain: String,
    dns_domain_rule_server: String,
    dns_domain_rule_err: Option<String>,
    appearance: Option<AppearanceDocument>,
    appearance_err: Option<String>,
    appearance_base: Value,
    appearance_editor: String,
    appearance_editor_dirty: bool,
    appearance_local_error: Option<String>,
    appearance_dirty: bool,
    appearance_preset: String,
    appearance_material: String,
    appearance_panel_material: String,
    appearance_accent: String,
    appearance_custom_accent: String,
    appearance_background: String,
    appearance_wallpaper_path: String,
    appearance_preview: Option<Bitmap>,
    mcp_status: Option<MCPStatus>,
    mcp_err: Option<String>,
    mcp_port: String,
    mcp_read_only: bool,
    mcp_token: Option<String>,
    mcp_pending: Vec<MCPPendingApproval>,
    mcp_pending_loaded: bool,
    mcp_pending_err: Option<String>,
    about: Option<SystemAbout>,
    about_err: Option<String>,
    update_result: Option<UpdateCheckResult>,
    update_release_raw: Option<Value>,
    update_err: Option<String>,
    update_progress: Option<UpdateProgress>,
    update_downloaded_path: Option<String>,
    events: VecDeque<EventLogEntry>,
    toasts: Vec<(String, ToastKind)>,
}
pub(crate) fn appearance_form_from_base(
    base: &Value,
) -> (String, String, String, String, String, String) {
    let get = |key: &str, default: &str| -> String {
        base.get(key)
            .and_then(Value::as_str)
            .unwrap_or(default)
            .to_string()
    };
    (
        get("presetId", "windows-mica"),
        get("material", "mica"),
        get("panelMaterial", "blur"),
        get("accentPreset", "linkpilot"),
        get("customAccent", "#1677D2"),
        get("backgroundSource", "system"),
    )
}

pub(crate) fn apply_appearance_form_to_base(
    base: &Value,
    preset: &str,
    material: &str,
    panel_material: &str,
    accent: &str,
    custom_accent: &str,
    background: &str,
) -> Value {
    let mut map = base.as_object().cloned().unwrap_or_default();
    map.insert("presetId".into(), json!(preset));
    map.insert("material".into(), json!(material));
    map.insert("panelMaterial".into(), json!(panel_material));
    map.insert("accentPreset".into(), json!(accent));
    map.insert("customAccent".into(), json!(custom_accent));
    map.insert("backgroundSource".into(), json!(background));
    if background != "local" {
        map.remove("localBackgroundUrl");
        map.remove("localBackgroundPath");
        map.remove("localBackgroundMime");
    }
    Value::Object(map)
}

/// Decodes a local wallpaper preview from the stored path (native CPUI path)
/// or a data URL edit. JPEG/WebP require a codec not bundled in CPUI 0.4.0 and
/// return `None`; the Appearance page shows the placeholder notice.
pub(crate) fn appearance_preview_bitmap(base: &Value) -> Option<Bitmap> {
    let path_bytes = base
        .get("localBackgroundPath")
        .and_then(Value::as_str)
        .and_then(|path| appearance::read_local_wallpaper_file(path).ok().flatten());
    let data_bytes = if path_bytes.is_none() {
        base.get("localBackgroundUrl")
            .and_then(Value::as_str)
            .filter(|url| url.trim_start().starts_with("data:"))
            .and_then(|url| appearance::decode_data_url_bytes(url).ok())
    } else {
        None
    };
    let bytes = path_bytes.or(data_bytes)?;
    let decoded = appearance::decode_image(&bytes).ok()?;
    Bitmap::from_rgba(decoded.width, decoded.height, decoded.rgba)
}

impl UiApp {
    fn new(instance: Option<SingleInstance>, instance_error: Option<String>) -> Self {
        let page = linkpilot_ipc::env_var_string("UI_PAGE")
            .and_then(|value| Page::parse(&value))
            .unwrap_or(Page::Overview);
        let dark = linkpilot_ipc::env_var_string("UI_DARK")
            .map(|value| parse_dark_env(&value))
            .unwrap_or(false);
        let (lang, lang_user_set) = linkpilot_ipc::env_var_string("UI_LANG")
            .map(|value| parse_lang_env(&value))
            .unwrap_or((Lang::Zh, false));
        let (tx, rx) = mpsc::channel();
        Self {
            lang,
            lang_user_set,
            dark,
            applied_lang: None,
            applied_theme_key: None,
            applied_dwm_key: None,
            dwm_report: None,
            background_cache_key: None,
            background_bitmap: None,
            background_notice: None,
            appearance_visual_cache: None,
            page,
            last_loaded_page: None,
            overview_poll: OverviewPollState::default(),
            compact_nav: false,
            started: false,
            waker: None,
            tx,
            rx,
            client: None,
            handshake: None,
            backend_pid: None,
            backend_error: None,
            backend_not_found: None,
            backend_closed: None,
            connect_ms: None,
            inflight: HashSet::new(),
            last_error: None,
            mutating: 0,
            engine_busy: None,
            queue: WriteQueue::new(),
            instance,
            instance_error,
            tray: None,
            tray_tried: false,
            tray_error: None,
            tray_menu_sig: 0,
            quitting: false,
            hide_pending: false,
            tray_status: None,
            settings: None,
            settings_err: None,
            settings_draft: None,
            socks_port_text: String::new(),
            http_port_text: String::new(),
            update_channel_text: String::new(),
            dns_servers_text: String::new(),
            doh_servers_text: String::new(),
            dot_servers_text: String::new(),
            dns_adapter_id_text: String::new(),
            autostart: None,
            autostart_err: None,
            engine: None,
            engine_err: None,
            engine_unavailable: false,
            adapters: Vec::new(),
            adapters_err: None,
            connections_ui: ConnectionsUi::default(),
            dns_records_ui: DnsRecordsUi::default(),
            blocked: None,
            blocked_err: None,
            blocked_filter: String::new(),
            blocked_adapter_draft: String::new(),
            blocked_domain_draft: String::new(),
            blocked_page: 0,
            routing_ui: RoutingUi::default(),
            rulesets_ui: RulesetsUi::default(),
            diagnostics: None,
            diagnostics_err: None,
            diag_selected: HashSet::new(),
            logs: None,
            logs_err: None,
            logs_export_path: String::new(),
            logs_open_err: None,
            mtu_current: None,
            mtu_result: None,
            mtu_err: None,
            mtu_adapter_id: String::new(),
            mtu_target: "1.1.1.1".into(),
            mtu_apply_msg: None,
            tun: None,
            tun_err: None,
            wfp_result: None,
            wfp_err: None,
            dns_cache_result: None,
            dns_cache_err: None,
            dns_cache_busy: false,
            dns_domain_rule_domain: String::new(),
            dns_domain_rule_server: String::new(),
            dns_domain_rule_err: None,
            appearance: None,
            appearance_err: None,
            appearance_base: json!({}),
            appearance_editor: String::new(),
            appearance_editor_dirty: false,
            appearance_local_error: None,
            appearance_dirty: false,
            appearance_preset: "windows-mica".into(),
            appearance_material: "mica".into(),
            appearance_panel_material: "blur".into(),
            appearance_accent: "linkpilot".into(),
            appearance_custom_accent: "#1677D2".into(),
            appearance_background: "system".into(),
            appearance_wallpaper_path: String::new(),
            appearance_preview: None,
            mcp_status: None,
            mcp_err: None,
            mcp_port: "17653".into(),
            mcp_read_only: true,
            mcp_token: None,
            mcp_pending: Vec::new(),
            mcp_pending_loaded: false,
            mcp_pending_err: None,
            about: None,
            about_err: None,
            update_result: None,
            update_release_raw: None,
            update_err: None,
            update_progress: None,
            update_downloaded_path: None,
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

    fn ok_toast(&mut self, zh: &'static str, en: &'static str) {
        let message = tr(self.lang, zh, en).to_string();
        self.push_toast(message, ToastKind::Success);
    }

    fn info_toast(&mut self, zh: &'static str, en: &'static str) {
        let message = tr(self.lang, zh, en).to_string();
        self.push_toast(message, ToastKind::Warning);
    }

    fn toast_error(&mut self, message: impl Into<String>) {
        let text = message.into();
        self.last_error = Some(text.clone());
        self.push_toast(text, ToastKind::Error);
    }

    fn reset_backend_state(&mut self) {
        self.handshake = None;
        self.backend_pid = None;
        self.backend_error = None;
        self.backend_not_found = None;
        self.backend_closed = None;
        self.connect_ms = None;
        self.inflight.clear();
        self.last_error = None;
        self.mutating = 0;
        self.engine_busy = None;
        self.queue.clear();
        self.tray_status = None;
        self.settings = None;
        self.settings_err = None;
        self.settings_draft = None;
        self.autostart = None;
        self.autostart_err = None;
        self.engine = None;
        self.engine_err = None;
        self.engine_unavailable = false;
        self.adapters.clear();
        self.adapters_err = None;
        self.connections_ui = ConnectionsUi::default();
        self.dns_records_ui = DnsRecordsUi::default();
        self.blocked = None;
        self.blocked_err = None;
        self.routing_ui = RoutingUi::default();
        self.rulesets_ui = RulesetsUi::default();
        self.diagnostics = None;
        self.diagnostics_err = None;
        self.logs = None;
        self.logs_err = None;
        self.mtu_current = None;
        self.mtu_result = None;
        self.mtu_err = None;
        self.tun = None;
        self.tun_err = None;
        self.wfp_result = None;
        self.wfp_err = None;
        self.dns_cache_result = None;
        self.dns_cache_err = None;
        self.dns_cache_busy = false;
        self.dns_domain_rule_domain.clear();
        self.dns_domain_rule_server.clear();
        self.dns_domain_rule_err = None;
        self.appearance = None;
        self.appearance_err = None;
        self.appearance_preview = None;
        self.clear_appearance_render_cache();
        self.mcp_status = None;
        self.mcp_err = None;
        self.mcp_token = None;
        self.mcp_pending.clear();
        self.mcp_pending_loaded = false;
        self.mcp_pending_err = None;
        self.about = None;
        self.about_err = None;
        self.update_result = None;
        self.update_release_raw = None;
        self.update_err = None;
        self.update_progress = None;
        self.update_downloaded_path = None;
        self.last_loaded_page = None;
        self.overview_poll.cancel();
    }

    fn spawn_backend(&mut self, waker: Waker) {
        let config = match BackendConfig::from_env() {
            Ok(config) => config,
            Err(error) => {
                self.backend_not_found = match &error {
                    IpcError::BackendNotFound { searched } => Some(searched.clone()),
                    _ => None,
                };
                self.backend_error = Some(describe_error(&error));
                return;
            }
        };
        let started = Instant::now();
        match BackendClient::spawn(config) {
            Ok((client, events)) => {
                self.waker = Some(waker.clone());
                self.connect_ms = Some(started.elapsed().as_millis() as u64);
                self.handshake = Some(client.handshake().clone());
                self.backend_pid = Some(client.pid());
                self.backend_error = None;
                self.backend_not_found = None;
                self.backend_closed = None;
                self.client = Some(client);
                let tx = self.tx.clone();
                let event_waker = waker.clone();
                let _ = thread::Builder::new()
                    .name("linkpilot-backend-events".into())
                    .spawn(move || {
                        for event in events {
                            let (message, closed) = match event {
                                BackendEvent::Event(event) => (Msg::Event(event), false),
                                BackendEvent::Closed { code, stderr_tail } => {
                                    (Msg::Closed { code, stderr_tail }, true)
                                }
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
                self.backend_not_found = match &error {
                    IpcError::BackendNotFound { searched } => Some(searched.clone()),
                    _ => None,
                };
                self.backend_error = Some(describe_error(&error));
            }
        }
    }

    fn shutdown_backend_sync(&mut self) {
        self.queue.clear();
        if let Some(client) = self.client.take() {
            client.shutdown();
        }
    }

    fn restart_backend(&mut self) {
        let Some(waker) = self.waker.clone() else {
            return;
        };
        self.quit_backend_async();
        self.reset_backend_state();
        self.spawn_backend(waker);
    }

    fn quit_backend_async(&mut self) {
        if let Some(old) = self.client.take() {
            let _ = thread::Builder::new()
                .name("linkpilot-backend-stop".into())
                .spawn(move || old.shutdown());
        }
    }

    fn refresh_all(&mut self) {
        // Load only the data shared by every page at startup. Page-specific
        // snapshots (autostart, blocked domains, routing, rule sets, ...) are
        // requested lazily by `load_page` when the user opens that page.
        for kind in STARTUP_LOADS {
            self.start_load(kind);
        }
    }

    fn load_page(&mut self, page: Page) {
        match page {
            Page::Overview => {
                self.overview_on_page_enter();
                self.start_load(LoadKind::Engine);
                self.start_load(LoadKind::Tray);
                self.start_load(LoadKind::Adapters);
            }
            Page::Connections => {
                self.connections_on_page_enter();
            }
            Page::Blocked => self.start_load(LoadKind::Blocked),
            Page::Routing => {
                self.load_routing(false);
                self.load_rulesets();
            }
            Page::RuleSets => {
                self.load_rulesets();
                self.rulesets_refresh_meta();
                self.start_load(LoadKind::Engine);
            }
            Page::Dns => {
                self.start_load(LoadKind::Settings);
                self.dns_records_on_page_enter();
            }
            Page::Diagnostics => {
                self.start_load(LoadKind::Diagnostics);
                self.start_load(LoadKind::Logs);
            }
            Page::Health => {
                self.start_load(LoadKind::Adapters);
                self.start_load(LoadKind::Engine);
                self.start_load(LoadKind::Tun);
            }
            Page::Mtu => self.start_load(LoadKind::Adapters),
            Page::Mcp => {
                self.start_op(OpTag::McpStatus);
                self.start_op(OpTag::McpPending);
            }
            Page::Settings => {
                self.start_load(LoadKind::Settings);
                self.start_load(LoadKind::Autostart);
            }
            Page::Appearance => self.start_load(LoadKind::Appearance),
            Page::About => {
                self.start_load(LoadKind::About);
                self.start_load(LoadKind::Updater);
            }
        }
    }

    fn overview_poll_active(&self) -> bool {
        overview_poll_allowed(self.page, self.connected())
    }

    pub(crate) fn overview_on_page_enter(&mut self) {
        // The initial LoadKind::Engine load kicked off by `load_page` schedules
        // the first refresh timer when its reply arrives.
        self.overview_poll.cancel();
    }

    pub(crate) fn overview_on_page_leave(&mut self) {
        self.overview_poll.cancel();
    }

    pub(crate) fn overview_schedule_poll(&mut self) {
        if !self.overview_poll_active() {
            self.overview_poll.cancel();
            return;
        }
        let Some(generation) = self.overview_poll.schedule() else {
            return;
        };
        self.start_timer(
            format!("overview-poll|{generation}"),
            OVERVIEW_SPEED_POLL_INTERVAL,
        );
    }

    fn overview_poll_tick(&mut self, generation: u64) -> bool {
        if !self.overview_poll.timer_fired(generation) {
            return false;
        }
        if !self.overview_poll_active() {
            self.overview_poll.cancel();
            return false;
        }
        if self.inflight.contains(&LoadKind::Engine) {
            // The in-flight Engine reply schedules the next timer.
            return false;
        }
        self.start_load(LoadKind::Engine);
        if !self.inflight.contains(&LoadKind::Engine) {
            self.overview_schedule_poll();
            return false;
        }
        true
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
            .name(format!("linkpilot-ipc-{}", kind.label()))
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

    fn start_timer(&mut self, key: String, delay: Duration) {
        let Some(waker) = self.waker.clone() else {
            return;
        };
        let tx = self.tx.clone();
        let _ = thread::Builder::new()
            .name("linkpilot-ui-timer".into())
            .spawn(move || {
                thread::sleep(delay);
                let _ = tx.send(Msg::Timer(key));
                waker.wake();
            });
    }

    fn start_op(&mut self, tag: OpTag) {
        if !self.connected() {
            return;
        }
        let (Some(client), Some(waker)) = (self.client.clone(), self.waker.clone()) else {
            return;
        };
        let engine_busy = tag.engine_busy();
        if engine_busy.is_some() {
            if self.engine_busy.is_some() {
                return;
            }
            self.engine_busy = engine_busy;
        }
        self.mutating += 1;
        let label = tag.label();
        let tx = self.tx.clone();
        let _ = thread::Builder::new()
            .name(format!("linkpilot-op-{label}"))
            .spawn(move || {
                let started = Instant::now();
                let result = run_op(&client, &tag);
                let elapsed_ms = started.elapsed().as_millis() as u64;
                let _ = tx.send(Msg::Done {
                    tag,
                    elapsed_ms,
                    result,
                });
                waker.wake();
            });
    }

    fn sync_texts_from_draft(&mut self) {
        let Some(draft) = self.settings_draft.clone() else {
            return;
        };
        self.socks_port_text = draft.socks_port.to_string();
        self.http_port_text = draft.http_port.to_string();
        self.update_channel_text = draft.update_channel.clone().unwrap_or_default();
        self.dns_servers_text = normalize_list(&draft.dns_servers).join(", ");
        self.doh_servers_text = normalize_list(&draft.doh_servers).join(", ");
        self.dot_servers_text = normalize_list(&draft.dot_servers).join(", ");
        self.dns_adapter_id_text = draft.dns_adapter_id.clone().unwrap_or_default();
        self.dns_domain_rule_domain.clear();
        self.dns_domain_rule_server.clear();
        self.dns_domain_rule_err = None;
    }

    fn sync_settings_texts_to_draft(&mut self) -> Result<(), String> {
        let Some(draft) = self.settings_draft.as_mut() else {
            return Err("settings snapshot is not loaded".into());
        };
        let socks: u16 = self
            .socks_port_text
            .trim()
            .parse()
            .map_err(|_| "SOCKS port must be a number between 1 and 65534".to_string())?;
        let http: u16 = self
            .http_port_text
            .trim()
            .parse()
            .map_err(|_| "HTTP port must be a number between 1 and 65534".to_string())?;
        if !(1..=65534).contains(&socks) {
            return Err("SOCKS port must be between 1 and 65534".into());
        }
        if !(1..=65534).contains(&http) {
            return Err("HTTP port must be between 1 and 65534".into());
        }
        if socks == http {
            return Err("SOCKS and HTTP ports must be different".into());
        }
        let channel = self.update_channel_text.trim();
        let update_channel = if channel.is_empty() {
            None
        } else {
            Some(channel.to_string())
        };
        let list = |text: &str| -> Option<Vec<String>> {
            let items = parse_csv(text);
            if items.is_empty() {
                None
            } else {
                Some(items)
            }
        };
        let dns_servers = list(&self.dns_servers_text);
        let doh_servers = list(&self.doh_servers_text);
        let dot_servers = list(&self.dot_servers_text);
        let adapter = self.dns_adapter_id_text.trim();
        let dns_adapter_id = if adapter.is_empty() {
            None
        } else {
            Some(adapter.to_string())
        };
        draft.socks_port = socks;
        draft.http_port = http;
        draft.update_channel = update_channel;
        draft.dns_servers = dns_servers;
        draft.doh_servers = doh_servers;
        draft.dot_servers = dot_servers;
        draft.dns_adapter_id = dns_adapter_id;
        crate::pages_prefs::validate_settings_draft(draft)
    }

    fn apply_settings_snapshot(&mut self, snapshot: SettingsSnapshot) {
        if !self.lang_user_set {
            let language = snapshot.settings.language.to_ascii_lowercase();
            if language.starts_with("zh") {
                self.lang = Lang::Zh;
            } else if language.starts_with("en") {
                self.lang = Lang::En;
            }
        }
        let old_settings = self
            .settings
            .as_ref()
            .map(|current| current.settings.clone());
        let incoming = snapshot.settings.clone();
        let dirty = match (&old_settings, &self.settings_draft) {
            (Some(old), Some(draft)) => settings_dirty_fields(old, draft),
            _ => Vec::new(),
        };
        if old_settings.is_none() {
            self.settings_draft = Some(incoming.clone());
            self.sync_texts_from_draft();
        } else if let Some(draft) = self.settings_draft.as_mut() {
            for field in SETTINGS_FIELDS {
                if !dirty.iter().any(|entry| entry == field) {
                    copy_settings_field(draft, &incoming, field);
                }
            }
            let merged = draft.clone();
            let has = |field: &'static str| dirty.contains(&field);
            if !has("socks_port") {
                self.socks_port_text = merged.socks_port.to_string();
            }
            if !has("http_port") {
                self.http_port_text = merged.http_port.to_string();
            }
            if !has("update_channel") {
                self.update_channel_text = merged.update_channel.clone().unwrap_or_default();
            }
            if !has("dns_servers") {
                self.dns_servers_text = normalize_list(&merged.dns_servers).join(", ");
            }
            if !has("doh_servers") {
                self.doh_servers_text = normalize_list(&merged.doh_servers).join(", ");
            }
            if !has("dot_servers") {
                self.dot_servers_text = normalize_list(&merged.dot_servers).join(", ");
            }
            if !has("dns_adapter_id") {
                self.dns_adapter_id_text = merged.dns_adapter_id.clone().unwrap_or_default();
            }
        } else {
            self.settings_draft = Some(incoming.clone());
            self.sync_texts_from_draft();
        }
        self.settings = Some(snapshot);
        self.settings_err = None;
    }

    pub(crate) fn load_routing(&mut self, quiet: bool) {
        if !self.connected() {
            return;
        }
        let request = {
            let r = &mut self.routing_ui;
            r.load_request += 1;
            r.load_revision = r.edit_revision;
            r.load_quiet = quiet;
            if !quiet {
                r.loading = true;
            }
            r.load_request
        };
        self.routing_ui.routing_engine_request = Some(request);
        self.start_load(LoadKind::Engine);
        self.start_op(OpTag::RoutingMeta {
            request: Some(request),
            quiet,
        });
    }

    fn routing_meta_done(
        &mut self,
        request: Option<u64>,
        quiet: bool,
        result: Result<Value, IpcError>,
    ) {
        if let Some(request) = request {
            if request != self.routing_ui.load_request {
                return;
            }
            match decode_reply::<RoutingSnapshot>(result) {
                Ok(snapshot) => self.apply_routing_loaded(snapshot),
                Err(error) => {
                    self.routing_ui.loading = false;
                    self.routing_ui.load_quiet = false;
                    if !quiet {
                        let lang = self.lang;
                        self.push_toast(
                            format!(
                                "{} · {}",
                                tr(lang, "无法读取分流规则", "Unable to load routing rules"),
                                error
                            ),
                            ToastKind::Error,
                        );
                    }
                }
            }
            return;
        }
        match decode_reply::<RoutingSnapshot>(result) {
            Ok(snapshot) => {
                let r = &mut self.routing_ui;
                r.restart_required = snapshot.restart_required;
                r.restart_reason = snapshot.restart_reason.unwrap_or_default();
                r.outbounds = snapshot.outbounds;
            }
            Err(error) => {
                let lang = self.lang;
                self.push_toast(
                    format!(
                        "{} · {}",
                        tr(lang, "无法刷新生效状态", "Unable to refresh apply status"),
                        error
                    ),
                    ToastKind::Warning,
                );
            }
        }
    }

    fn apply_routing_loaded(&mut self, snapshot: RoutingSnapshot) {
        let quiet = self.routing_ui.load_quiet;
        let load_revision = self.routing_ui.load_revision;
        if quiet && load_revision != self.routing_ui.edit_revision {
            self.routing_ui.load_quiet = false;
            return;
        }
        let available: HashSet<String> = snapshot
            .outbounds
            .iter()
            .map(|item| item.id.clone())
            .collect();
        let previous = std::mem::take(&mut self.routing_ui.rules);
        let mut rules = pages::reconcile_routing_drafts(&snapshot.rules, previous);
        let lang = self.lang;
        for draft in &mut rules {
            if !draft.rule.disabled && !available.contains(&draft.rule.outbound) {
                let raw = draft.rule.outbound.trim_start_matches("nic_");
                draft.error = Some(
                    tr(
                        lang,
                        "出口 {raw} 未启用或当前不可用",
                        "Outbound {raw} is disabled or unavailable",
                    )
                    .replace("{raw}", raw),
                );
            }
        }
        let r = &mut self.routing_ui;
        r.rules = rules;
        r.outbounds = snapshot.outbounds;
        r.match_order = pages::normalize_match_order(&snapshot.match_order);
        r.restart_required = snapshot.restart_required;
        r.restart_reason = snapshot.restart_reason.unwrap_or_default();
        r.backend_revision = Some(snapshot.revision);
        r.pending_save = false;
        r.saved_at = local_hm();
        r.loaded = true;
        r.loading = false;
        r.load_quiet = false;
    }

    fn apply_routing_engine(&mut self, engine: &EngineSnapshot) {
        let r = &mut self.routing_ui;
        r.engine_phase = engine.phase.clone();
        r.engine_mode = engine.mode.clone();
    }

    pub(crate) fn routing_other_rules(&self, exclude_id: &str) -> Vec<RoutingRule> {
        self.routing_ui
            .rules
            .iter()
            .filter(|draft| draft.id != exclude_id)
            .map(|draft| pages::serialize_routing_rule(&draft.rule))
            .collect()
    }

    pub(crate) fn routing_apply_rules(&mut self, rules: Vec<DraftRoutingRule>, mark_dirty: bool) {
        self.routing_ui.rules = rules;
        if mark_dirty {
            self.routing_ui.edit_revision += 1;
            self.routing_ui.pending_save = true;
            self.schedule_routing_autosave();
        }
    }

    pub(crate) fn schedule_routing_autosave(&mut self) {
        let r = &mut self.routing_ui;
        r.autosave_generation += 1;
        let generation = r.autosave_generation;
        if !r.loaded || !r.pending_save {
            return;
        }
        if r.rules
            .iter()
            .any(|draft| draft.validating || draft.error.is_some())
        {
            return;
        }
        self.start_timer(
            format!("routing-autosave|{generation}"),
            Duration::from_millis(700),
        );
    }

    pub(crate) fn routing_update_rule(&mut self, id: &str, patch: impl FnOnce(&mut RoutingRule)) {
        let token = {
            let r = &mut self.routing_ui;
            let Some(draft) = r.rules.iter_mut().find(|item| item.id == id) else {
                return;
            };
            patch(&mut draft.rule);
            draft.validating = true;
            draft.error = None;
            draft.dirty = true;
            let next = r.validation_sequences.get(id).copied().unwrap_or(0) + 1;
            r.validation_sequences.insert(id.to_string(), next);
            r.validation_tokens.insert(id.to_string(), next);
            r.edit_revision += 1;
            r.pending_save = true;
            next
        };
        self.schedule_routing_autosave();
        let key = format!("routing-validate|{id}|{token}");
        self.start_timer(key, Duration::from_millis(180));
    }

    fn routing_validate_draft(&mut self, id: &str, token: u64) {
        if self.routing_ui.validation_tokens.get(id).copied() != Some(token) {
            return;
        }
        let Some(draft) = self
            .routing_ui
            .rules
            .iter()
            .find(|item| item.id == id)
            .cloned()
        else {
            return;
        };
        let sequence = {
            let r = &mut self.routing_ui;
            let next = r.validation_sequences.get(id).copied().unwrap_or(0) + 1;
            r.validation_sequences.insert(id.to_string(), next);
            next
        };
        let lang = self.lang;
        if let Some(message) = pages::routing_priority_error(lang, draft.rule.priority) {
            if self.routing_ui.validation_sequences.get(id).copied() == Some(sequence) {
                if let Some(item) = self.routing_ui.rules.iter_mut().find(|item| item.id == id) {
                    item.validating = false;
                    item.error = Some(message);
                    item.dirty = true;
                }
                self.schedule_routing_autosave();
            }
            return;
        }
        let existing = self.routing_other_rules(id);
        self.start_op(OpTag::RoutingValidate {
            rule: draft.rule,
            existing,
            draft_id: id.to_string(),
            sequence,
            is_new: false,
        });
    }

    fn routing_validation_done(
        &mut self,
        draft_id: String,
        sequence: u64,
        is_new: bool,
        result: Result<Value, IpcError>,
    ) {
        let lang = self.lang;
        if is_new {
            let expected = self.routing_ui.add_sequence;
            let candidate = self.routing_ui.add_candidate.take();
            self.routing_ui.add_pending = false;
            if sequence != expected {
                return;
            }
            match result {
                Ok(value) => {
                    let valid = value.get("valid").and_then(Value::as_bool).unwrap_or(false);
                    let duplicate = value
                        .get("duplicate")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let message = value
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    if !valid {
                        let title = if duplicate {
                            tr(lang, "规则已存在", "Rule already exists")
                        } else {
                            tr(lang, "规则格式无效", "Invalid rule format")
                        };
                        let detail = if message.is_empty() {
                            tr(lang, "请检查匹配值", "Check the match value").to_string()
                        } else {
                            message.to_string()
                        };
                        self.push_toast(format!("{} · {}", title, detail), ToastKind::Error);
                        return;
                    }
                    let Some(mut draft) = candidate else {
                        return;
                    };
                    if let Some(patch) = value.get("rule") {
                        pages::apply_routing_rule_patch(&mut draft.rule, patch);
                    }
                    draft.validating = false;
                    draft.error = None;
                    draft.dirty = true;
                    let mut next = self.routing_ui.rules.clone();
                    next.push(draft);
                    let add_value = self.routing_ui.add_value.clone();
                    self.routing_apply_rules(next, true);
                    if self.routing_ui.new_value == add_value {
                        self.routing_ui.new_value.clear();
                    }
                }
                Err(error) => {
                    let detail = error;
                    self.push_toast(
                        format!(
                            "{} · {}",
                            tr(lang, "添加规则失败", "Unable to add rule"),
                            detail
                        ),
                        ToastKind::Error,
                    );
                }
            }
            return;
        }
        if self.routing_ui.validation_sequences.get(&draft_id).copied() != Some(sequence) {
            return;
        }
        match result {
            Ok(value) => {
                let valid = value.get("valid").and_then(Value::as_bool).unwrap_or(false);
                let message = value
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let patch = value.get("rule").cloned();
                if let Some(item) = self
                    .routing_ui
                    .rules
                    .iter_mut()
                    .find(|item| item.id == draft_id)
                {
                    if let Some(patch) = patch.as_ref() {
                        pages::apply_routing_rule_patch(&mut item.rule, patch);
                    }
                    item.validating = false;
                    item.error = if valid || message.is_empty() {
                        None
                    } else {
                        Some(message)
                    };
                    item.dirty = true;
                }
            }
            Err(error) => {
                let detail = error;
                if let Some(item) = self
                    .routing_ui
                    .rules
                    .iter_mut()
                    .find(|item| item.id == draft_id)
                {
                    item.validating = false;
                    item.error = Some(detail.to_string());
                    item.dirty = true;
                }
            }
        }
        self.schedule_routing_autosave();
    }

    fn routing_request_save(&mut self, kind: RoutingSaveKind) {
        let show_toast = matches!(kind, RoutingSaveKind::Manual { show_toast: true });
        if show_toast {
            self.routing_ui.autosave_generation += 1;
        }
        let lang = self.lang;
        if let Some(invalid) = self.routing_ui.rules.iter().find(|draft| {
            draft.validating || draft.error.is_some() || draft.rule.value.trim().is_empty()
        }) {
            if show_toast {
                let title = tr(lang, "尚未保存", "Not saved");
                let detail = invalid.error.clone().unwrap_or_else(|| {
                    tr(
                        lang,
                        "请等待规则校验完成",
                        "Please wait for rule validation to finish",
                    )
                    .to_string()
                });
                self.push_toast(format!("{} · {}", title, detail), ToastKind::Error);
            }
            return;
        }
        if !self.connected() {
            return;
        }
        let rules = pages::serialize_routing_rules(&self.routing_ui.rules);
        let order_str = pages::normalize_match_order_str(&self.routing_ui.match_order);
        let order: Vec<String> = order_str.split(',').map(str::to_string).collect();
        let edit_revision = self.routing_ui.edit_revision;
        let submitted = self.routing_ui.rules.clone();
        self.routing_ui.submitted_revision = edit_revision;
        self.routing_enqueue_save(rules, order, submitted, edit_revision, kind, show_toast);
    }

    fn routing_enqueue_save(
        &mut self,
        rules: Vec<RoutingRule>,
        order: Vec<String>,
        submitted: Vec<DraftRoutingRule>,
        submitted_edit_revision: u64,
        kind: RoutingSaveKind,
        show_toast: bool,
    ) {
        let revision = {
            let r = &mut self.routing_ui;
            r.save_counter += 1;
            r.saving = true;
            r.save_counter
        };
        let job = RoutingSaveJob {
            rules,
            order,
            submitted,
            submitted_edit_revision,
            revision,
            kind,
            show_toast,
        };
        if self.routing_ui.save_active.is_some() {
            self.routing_ui.save_pending = Some(job);
            return;
        }
        let tag = OpTag::RoutingSave {
            rules: job.rules.clone(),
            order: job.order.clone(),
            revision: self
                .routing_ui
                .backend_revision
                .clone()
                .filter(|value| !value.is_empty()),
        };
        self.routing_ui.save_active = Some(job);
        self.start_op(tag);
    }

    fn routing_apply_message(&self, snapshot: &RoutingSnapshot) -> (String, ToastKind) {
        let lang = self.lang;
        let state = pages::routing_apply_state(
            snapshot,
            &self.routing_ui.engine_phase,
            &self.routing_ui.engine_mode,
        );
        let reason = snapshot.restart_reason.as_deref().unwrap_or("");
        match state {
            "hot_reloaded" => (
                tr(
                    lang,
                    "已有连接保持当前路径，新连接立即使用新规则。",
                    "Existing connections keep their current path; new connections use the updated rules immediately.",
                )
                .to_string(),
                ToastKind::Success,
            ),
            "restart_required" => {
                let message = if reason == "enable_fakeip" {
                    tr(
                        lang,
                        "规则已保存。请重启聚合以启用域名分流所需的 DNS 配置。",
                        "Rules were saved. Restart aggregation to enable the DNS configuration required for domain routing.",
                    )
                } else {
                    tr(
                        lang,
                        "规则已保存。请重启聚合以完整加载这项更改。",
                        "Rules were saved. Restart aggregation to load this change completely.",
                    )
                };
                (message.to_string(), ToastKind::Warning)
            }
            "inactive_mode" => (
                tr(
                    lang,
                    "规则已保存，但仅由 TUN 模式加载；当前系统代理流量不会切换出口。",
                    "Rules were saved but are loaded only in TUN mode; current system-proxy traffic will not switch egress.",
                )
                .to_string(),
                ToastKind::Warning,
            ),
            _ => (
                tr(
                    lang,
                    "规则已保存，将在下次启动 TUN 模式时生效。",
                    "Rules were saved and will take effect the next time TUN mode starts.",
                )
                .to_string(),
                ToastKind::Warning,
            ),
        }
    }

    fn routing_finish_save(&mut self, result: Result<Value, IpcError>) {
        let Some(job) = self.routing_ui.save_active.take() else {
            self.routing_ui.saving = false;
            return;
        };
        let is_current = job.revision == self.routing_ui.save_counter;
        let lang = self.lang;
        if is_current {
            match decode_reply::<RoutingSnapshot>(result) {
                Ok(snapshot) => {
                    self.routing_ui.backend_revision = Some(snapshot.revision.clone());
                    let edits_match = job.submitted_edit_revision == self.routing_ui.edit_revision;
                    if edits_match {
                        match &job.kind {
                            RoutingSaveKind::Manual { .. } => {
                                let reconciled = pages::reconcile_routing_drafts(
                                    &snapshot.rules,
                                    job.submitted.clone(),
                                );
                                let r = &mut self.routing_ui;
                                r.rules = reconciled;
                                r.outbounds = snapshot.outbounds.clone();
                                r.restart_required = snapshot.restart_required;
                                r.restart_reason =
                                    snapshot.restart_reason.clone().unwrap_or_default();
                                r.pending_save = false;
                                r.saved_at = local_hm();
                                if job.show_toast {
                                    let (message, tone) = self.routing_apply_message(&snapshot);
                                    self.push_toast(
                                        format!(
                                            "{} · {}",
                                            tr(lang, "规则已保存", "Rules saved"),
                                            message
                                        ),
                                        tone,
                                    );
                                }
                            }
                            RoutingSaveKind::Import { .. } => {
                                let reconciled = pages::reconcile_routing_drafts(
                                    &snapshot.rules,
                                    job.submitted.clone(),
                                );
                                let r = &mut self.routing_ui;
                                r.rules = reconciled;
                                r.outbounds = snapshot.outbounds.clone();
                                r.match_order = pages::normalize_match_order(&snapshot.match_order);
                                r.restart_required = snapshot.restart_required;
                                r.restart_reason =
                                    snapshot.restart_reason.clone().unwrap_or_default();
                                r.import_preview_open = false;
                                r.import_preview = None;
                                r.selected.clear();
                                r.pending_save = false;
                                let (message, tone) = self.routing_apply_message(&snapshot);
                                self.push_toast(
                                    format!(
                                        "{} · {}",
                                        tr(lang, "导入完成", "Import complete"),
                                        message
                                    ),
                                    tone,
                                );
                            }
                            RoutingSaveKind::Batch { batch_type, .. } => {
                                let reconciled = pages::reconcile_routing_drafts(
                                    &snapshot.rules,
                                    job.submitted.clone(),
                                );
                                let r = &mut self.routing_ui;
                                r.rules = reconciled;
                                r.outbounds = snapshot.outbounds.clone();
                                r.match_order = pages::normalize_match_order(&snapshot.match_order);
                                r.restart_required = snapshot.restart_required;
                                r.restart_reason =
                                    snapshot.restart_reason.clone().unwrap_or_default();
                                r.saved_at = local_hm();
                                r.pending_save = false;
                                r.selected.clear();
                                r.active_type = batch_type.clone();
                                r.batch_open = false;
                                r.batch_preview = None;
                                let (message, tone) = self.routing_apply_message(&snapshot);
                                self.push_toast(
                                    format!(
                                        "{} · {}",
                                        tr(lang, "批量添加完成", "Batch added"),
                                        message
                                    ),
                                    tone,
                                );
                            }
                        }
                    }
                }
                Err(error) => {
                    let detail = error;
                    let edits_match = job.submitted_edit_revision == self.routing_ui.edit_revision;
                    match &job.kind {
                        RoutingSaveKind::Manual { .. } => {
                            self.push_toast(
                                format!("{} · {}", tr(lang, "保存失败", "Save failed"), detail),
                                ToastKind::Error,
                            );
                        }
                        RoutingSaveKind::Import {
                            previous,
                            previous_order,
                            ..
                        } => {
                            if edits_match {
                                self.routing_ui.match_order = previous_order.clone();
                                self.routing_apply_rules(previous.clone(), true);
                                self.push_toast(
                                    format!(
                                        "{} · {}",
                                        tr(lang, "导入失败", "Import failed"),
                                        detail
                                    ),
                                    ToastKind::Error,
                                );
                            }
                        }
                        RoutingSaveKind::Batch {
                            previous,
                            previous_order,
                            ..
                        } => {
                            if edits_match {
                                self.routing_ui.match_order = previous_order.clone();
                                self.routing_apply_rules(previous.clone(), true);
                                self.push_toast(
                                    format!(
                                        "{} · {}",
                                        tr(lang, "批量保存失败", "Batch save failed"),
                                        detail
                                    ),
                                    ToastKind::Error,
                                );
                            }
                        }
                    }
                }
            }
            if matches!(job.kind, RoutingSaveKind::Batch { .. }) {
                self.routing_ui.batch_applying = false;
            }
        } else if let Ok(snapshot) = decode_reply::<RoutingSnapshot>(result) {
            self.routing_ui.backend_revision = Some(snapshot.revision);
        }
        if let Some(next) = self.routing_ui.save_pending.take() {
            let revision = self
                .routing_ui
                .backend_revision
                .clone()
                .filter(|value| !value.is_empty());
            let tag = OpTag::RoutingSave {
                rules: next.rules.clone(),
                order: next.order.clone(),
                revision,
            };
            self.routing_ui.save_active = Some(next);
            self.routing_ui.saving = true;
            self.start_op(tag);
        } else if is_current {
            self.routing_ui.saving = false;
        }
    }

    pub(crate) fn routing_add_rule_from(&mut self, value: String, match_type: &str) {
        if self.routing_ui.add_pending {
            return;
        }
        let rule = RoutingRule {
            match_type: match_type.to_string(),
            value: value.clone(),
            outbound: self.routing_ui.new_outbound.clone(),
            disabled: false,
            priority: 0,
        };
        let id = pages::new_routing_draft_id();
        let candidate = DraftRoutingRule {
            id: id.clone(),
            rule: rule.clone(),
            validating: true,
            error: None,
            dirty: true,
        };
        let existing = pages::serialize_routing_rules(&self.routing_ui.rules);
        let sequence = self.routing_ui.add_sequence + 1;
        {
            let r = &mut self.routing_ui;
            r.add_sequence = sequence;
            r.add_pending = true;
            r.add_id = id.clone();
            r.add_value = value;
            r.add_outbound = r.new_outbound.clone();
            r.add_candidate = Some(candidate);
        }
        self.start_op(OpTag::RoutingValidate {
            rule,
            existing,
            draft_id: id,
            sequence,
            is_new: true,
        });
    }

    pub(crate) fn routing_add_rule(&mut self) {
        let value = self.routing_ui.new_value.clone();
        let match_type = self.routing_ui.active_type.clone();
        self.routing_add_rule_from(value, &match_type);
    }

    pub(crate) fn routing_set_match_order(&mut self, order: &str) {
        let normalized = pages::normalize_match_order_str(order);
        let kinds: Vec<String> = normalized.split(',').map(str::to_string).collect();
        {
            let r = &mut self.routing_ui;
            r.match_order = normalized;
            for draft in &mut r.rules {
                let index = kinds
                    .iter()
                    .position(|kind| kind == &draft.rule.match_type)
                    .map(|index| index as i32)
                    .unwrap_or(-1);
                draft.rule.priority = 2 - index;
            }
            r.edit_revision += 1;
            r.pending_save = true;
        }
        self.schedule_routing_autosave();
        self.routing_request_save(RoutingSaveKind::Manual { show_toast: true });
    }

    pub(crate) fn routing_save_manual(&mut self) {
        self.routing_request_save(RoutingSaveKind::Manual { show_toast: true });
    }

    pub(crate) fn routing_reload(&mut self) {
        if self.routing_ui.saving || self.routing_ui.loading {
            return;
        }
        if self.routing_ui.pending_save {
            self.routing_ui.reload_open = true;
        } else {
            self.load_routing(false);
        }
    }

    pub(crate) fn routing_delete_selected(&mut self) {
        let ids: HashSet<String> = self.routing_ui.selected.clone();
        for id in &ids {
            self.routing_ui.validation_tokens.remove(id);
        }
        let next: Vec<DraftRoutingRule> = self
            .routing_ui
            .rules
            .iter()
            .filter(|draft| !ids.contains(&draft.id))
            .cloned()
            .map(|mut draft| {
                draft.dirty = true;
                draft
            })
            .collect();
        self.routing_ui.selected.clear();
        self.routing_ui.delete_open = false;
        self.routing_apply_rules(next, true);
    }

    pub(crate) fn routing_open_batch(&mut self) {
        let r = &mut self.routing_ui;
        r.batch_type = r.active_type.clone();
        r.batch_outbound = r.new_outbound.clone();
        r.batch_text.clear();
        r.batch_preview = None;
        r.replace_batch_conflicts = false;
        r.batch_checking = false;
        r.batch_request += 1;
        r.batch_open = true;
    }

    pub(crate) fn routing_preview_batch(&mut self) {
        let lang = self.lang;
        let match_type = self.routing_ui.batch_type.clone();
        let outbound = self.routing_ui.batch_outbound.clone();
        let values = pages::parse_routing_batch_values(&self.routing_ui.batch_text, &match_type);
        if values.is_empty() {
            self.push_toast(
                format!(
                    "{} · {}",
                    tr(lang, "没有可检查的内容", "Nothing to check"),
                    tr(
                        lang,
                        "请先输入至少一个匹配值。",
                        "Enter at least one match value."
                    )
                ),
                ToastKind::Error,
            );
            return;
        }
        if values.len() > pages::ROUTING_BATCH_MAX_VALUES {
            let detail = tr(
                lang,
                "单次最多添加 {max} 条，当前识别到 {count} 条。",
                "A batch can contain up to {max} values; {count} were found.",
            )
            .replace("{max}", &pages::ROUTING_BATCH_MAX_VALUES.to_string())
            .replace("{count}", &values.len().to_string());
            self.push_toast(
                format!(
                    "{} · {}",
                    tr(lang, "批量内容过多", "Batch is too large"),
                    detail
                ),
                ToastKind::Error,
            );
            return;
        }
        let existing = pages::serialize_routing_rules(&self.routing_ui.rules);
        let request = {
            let r = &mut self.routing_ui;
            r.batch_request += 1;
            r.batch_checking = true;
            r.batch_request
        };
        self.start_op(OpTag::RoutingPreviewBatch {
            match_type,
            values,
            outbound,
            existing,
            request,
        });
    }

    pub(crate) fn routing_confirm_batch(&mut self) {
        let lang = self.lang;
        let Some(preview) = self.routing_ui.batch_preview.clone() else {
            return;
        };
        if preview.invalid_count > 0 {
            return;
        }
        let replace_conflicts = self.routing_ui.replace_batch_conflicts;
        let accepted = preview
            .items
            .iter()
            .filter(|item| item.status == "add" || (replace_conflicts && item.status == "conflict"))
            .count();
        if accepted == 0 {
            self.push_toast(
                format!(
                    "{} · {}",
                    tr(lang, "没有需要添加的规则", "No rules to add"),
                    tr(
                        lang,
                        "输入内容均已存在或被跳过。",
                        "All values already exist or were skipped."
                    )
                ),
                ToastKind::Warning,
            );
            return;
        }
        if let Some(invalid) = self.routing_ui.rules.iter().find(|draft| {
            draft.validating || draft.error.is_some() || draft.rule.value.trim().is_empty()
        }) {
            let detail = invalid.error.clone().unwrap_or_else(|| {
                tr(
                    lang,
                    "请先完成当前列表中的规则校验。",
                    "Finish validating the current rules first.",
                )
                .to_string()
            });
            self.push_toast(
                format!(
                    "{} · {}",
                    tr(lang, "暂时不能批量保存", "Cannot save the batch yet"),
                    detail
                ),
                ToastKind::Error,
            );
            return;
        }
        if !self.connected() {
            return;
        }
        self.routing_ui.autosave_generation += 1;
        let previous = self.routing_ui.rules.clone();
        let next = pages::routing_batch_merge(&previous, &preview, replace_conflicts);
        let batch_type = self.routing_ui.batch_type.clone();
        self.routing_apply_rules(next.clone(), true);
        self.routing_ui.pending_save = false;
        self.routing_ui.autosave_generation += 1;
        let edit_revision = self.routing_ui.edit_revision;
        let rules = pages::serialize_routing_rules(&next);
        let order_str = pages::normalize_match_order_str(&self.routing_ui.match_order);
        let order: Vec<String> = order_str.split(',').map(str::to_string).collect();
        let previous_order = order_str.clone();
        self.routing_ui.batch_applying = true;
        self.routing_enqueue_save(
            rules,
            order,
            next,
            edit_revision,
            RoutingSaveKind::Batch {
                previous,
                previous_order,
                batch_type,
            },
            false,
        );
    }

    pub(crate) fn routing_disable_unavailable(&mut self) {
        if self.routing_ui.loading || self.routing_ui.checking_outbounds {
            return;
        }
        self.routing_ui.checking_outbounds = true;
        self.start_op(OpTag::RoutingCheckOutbounds);
    }

    fn routing_check_outbounds_done(&mut self, result: Result<Value, IpcError>) {
        self.routing_ui.checking_outbounds = false;
        let lang = self.lang;
        match decode_reply::<RoutingSnapshot>(result) {
            Ok(snapshot) => {
                self.routing_ui.outbounds = snapshot.outbounds.clone();
                let available: HashSet<String> = snapshot
                    .outbounds
                    .iter()
                    .map(|item| item.id.clone())
                    .collect();
                let targets: Vec<String> = self
                    .routing_ui
                    .rules
                    .iter()
                    .filter(|draft| {
                        !draft.rule.disabled
                            && draft.rule.outbound.starts_with("nic_")
                            && !available.contains(&draft.rule.outbound)
                    })
                    .map(|draft| draft.id.clone())
                    .collect();
                let count = targets.len();
                for id in targets {
                    self.routing_update_rule(&id, |rule| rule.disabled = true);
                }
                let detail = if count > 0 {
                    tr(
                        lang,
                        "已禁用 {count} 条失效出口规则，校验完成后自动保存。可随时重新启用。",
                        "Disabled {count} unavailable-egress rules; changes save after validation. You can enable them again.",
                    )
                    .replace("{count}", &count.to_string())
                } else {
                    tr(
                        lang,
                        "没有需要禁用的失效出口规则。",
                        "No unavailable-egress rules need disabling.",
                    )
                    .to_string()
                };
                self.push_toast(
                    format!(
                        "{} · {}",
                        tr(lang, "出口检查完成", "Egress check complete"),
                        detail
                    ),
                    ToastKind::Warning,
                );
            }
            Err(error) => {
                self.push_toast(
                    format!(
                        "{} · {}",
                        tr(lang, "出口检查失败", "Egress check failed"),
                        error
                    ),
                    ToastKind::Error,
                );
            }
        }
    }

    pub(crate) fn routing_open_processes(&mut self) {
        let r = &mut self.routing_ui;
        r.process_open = true;
        r.process_loading = true;
        r.process_search.clear();
        self.start_op(OpTag::RoutingListProcessChoices);
    }

    fn routing_processes_done(&mut self, result: Result<Value, IpcError>) {
        self.routing_ui.process_loading = false;
        let lang = self.lang;
        match decode_reply::<Vec<RunningProcess>>(result) {
            Ok(processes) => self.routing_ui.processes = processes,
            Err(error) => {
                self.routing_ui.processes.clear();
                self.push_toast(
                    format!(
                        "{} · {}",
                        tr(lang, "无法读取进程", "Unable to list processes"),
                        error
                    ),
                    ToastKind::Error,
                );
            }
        }
    }

    pub(crate) fn routing_choose_process_value(&mut self, name: &str) {
        self.routing_ui.new_value = name.to_string();
    }

    pub(crate) fn routing_add_process(&mut self, name: String) {
        self.routing_ui.active_type = "process".into();
        self.routing_ui.process_open = false;
        self.routing_add_rule_from(name, "process");
    }

    pub(crate) fn routing_start_import(&mut self, path: &str) {
        let path = path.trim();
        if path.is_empty() || self.routing_ui.import_pending {
            return;
        }
        self.routing_ui.import_pending = true;
        self.start_op(OpTag::RoutingImport {
            path: path.to_string(),
        });
    }

    pub(crate) fn routing_confirm_import(&mut self) {
        let Some(preview) = self.routing_ui.import_preview.clone() else {
            return;
        };
        if !self.connected() {
            return;
        }
        self.routing_ui.autosave_generation += 1;
        let previous = self.routing_ui.rules.clone();
        let imported = pages::make_routing_drafts(&preview.rules);
        self.routing_apply_rules(imported.clone(), true);
        self.routing_ui.pending_save = false;
        self.routing_ui.autosave_generation += 1;
        let edit_revision = self.routing_ui.edit_revision;
        let rules = preview.rules.clone();
        let order_str = pages::normalize_match_order(&preview.match_order);
        let order: Vec<String> = order_str.split(',').map(str::to_string).collect();
        let previous_order = pages::normalize_match_order_str(&self.routing_ui.match_order);
        self.routing_enqueue_save(
            rules,
            order,
            imported.clone(),
            edit_revision,
            RoutingSaveKind::Import {
                previous,
                previous_order,
            },
            false,
        );
    }

    pub(crate) fn routing_start_export(&mut self, path: &str) {
        let path = path.trim();
        if path.is_empty() || self.routing_ui.export_pending {
            return;
        }
        if !self.connected() {
            return;
        }
        self.routing_ui.export_pending = true;
        let rules = pages::serialize_routing_rules(&self.routing_ui.rules);
        let order_str = pages::normalize_match_order_str(&self.routing_ui.match_order);
        let order: Vec<String> = order_str.split(',').map(str::to_string).collect();
        self.start_op(OpTag::RoutingExport {
            rules,
            order,
            path: path.to_string(),
        });
    }

    // ---- Rule sets -------------------------------------------------------

    pub(crate) fn load_rulesets(&mut self) {
        if !self.connected() {
            return;
        }
        let ui = &mut self.rulesets_ui;
        ui.loading = true;
        ui.load_failed = false;
        ui.load_error.clear();
        self.start_load(LoadKind::RuleSets);
    }

    fn rulesets_apply_list(&mut self, result: Result<Value, IpcError>, from_load: bool) {
        match decode_reply::<Vec<RuleSet>>(result) {
            Ok(sets) => self.rulesets_apply_sets(sets),
            Err(error) => {
                if from_load {
                    let ui = &mut self.rulesets_ui;
                    ui.loading = false;
                    ui.loaded_once = true;
                    ui.load_failed = true;
                    ui.load_error = error;
                }
            }
        }
    }

    fn rulesets_apply_sets(&mut self, sets: Vec<RuleSet>) {
        let selected_present = {
            let ui = &mut self.rulesets_ui;
            ui.sets = sets;
            ui.loading = false;
            ui.load_failed = false;
            ui.load_error.clear();
            ui.loaded_once = true;
            if !ui.selected_id.is_empty() && !ui.sets.iter().any(|set| set.id == ui.selected_id) {
                ui.selected_id.clear();
                ui.content = None;
                ui.content_error.clear();
                ui.content_loading = false;
                ui.entries_seq += 1;
                false
            } else {
                !ui.selected_id.is_empty()
            }
        };
        if selected_present {
            self.rulesets_entries_changed();
        }
    }

    fn rulesets_entries_changed(&mut self) {
        let seq = {
            let ui = &mut self.rulesets_ui;
            ui.entries_seq += 1;
            ui.content = None;
            ui.content_error.clear();
            let exists = ui.sets.iter().any(|set| set.id == ui.selected_id);
            if ui.selected_id.is_empty() || !exists {
                ui.content_loading = false;
                return;
            }
            ui.content_loading = true;
            ui.entries_seq
        };
        self.start_timer(
            format!("rulesets-entries|{seq}"),
            Duration::from_millis(180),
        );
    }

    pub(crate) fn rulesets_choose(&mut self, id: &str) {
        let ui = &mut self.rulesets_ui;
        if ui.selected_id == id {
            ui.selected_id.clear();
        } else {
            ui.selected_id = id.to_string();
        }
        ui.query.clear();
        ui.page = 0;
        self.rulesets_entries_changed();
    }

    pub(crate) fn rulesets_set_query(&mut self, query: String) {
        if self.rulesets_ui.query == query {
            return;
        }
        self.rulesets_ui.query = query;
        self.rulesets_ui.page = 0;
        self.rulesets_entries_changed();
    }

    pub(crate) fn rulesets_set_page(&mut self, page: usize) {
        if self.rulesets_ui.page == page {
            return;
        }
        self.rulesets_ui.page = page;
        self.rulesets_entries_changed();
    }

    pub(crate) fn rulesets_refresh_meta(&mut self) {
        self.start_op(OpTag::RoutingMeta {
            request: None,
            quiet: false,
        });
    }

    pub(crate) fn rulesets_add_subscription(&mut self) {
        let ui = &self.rulesets_ui;
        if ui.loading
            || ui.load_failed
            || !ui.busy_id.is_empty()
            || !pages::ruleset_priority_valid(&ui.draft_priority)
            || ui.draft_name.trim().is_empty()
            || ui.draft_url.trim().is_empty()
        {
            return;
        }
        let priority = ui.draft_priority.parse::<i32>().unwrap_or(0);
        let mut sets = ui.sets.clone();
        sets.push(RuleSet {
            id: String::new(),
            name: ui.draft_name.trim().to_string(),
            url: ui.draft_url.trim().to_string(),
            outbound: ui.draft_outbound.clone(),
            priority,
            ..RuleSet::default()
        });
        let payload: Vec<Value> = sets.iter().map(pages::ruleset_to_value).collect();
        let ui = &mut self.rulesets_ui;
        ui.busy_id = "draft".into();
        ui.notice = None;
        self.start_op(OpTag::RuleSetsSave {
            sets: payload,
            kind: RulesetSaveKind::Add,
        });
    }

    pub(crate) fn rulesets_toggle(&mut self, id: &str) {
        if !self.rulesets_ui.busy_id.is_empty() {
            return;
        }
        if !self.rulesets_ui.sets.iter().any(|set| set.id == id) {
            return;
        }
        let mut sets = self.rulesets_ui.sets.clone();
        for set in &mut sets {
            if set.id == id {
                set.disabled = !set.disabled;
            }
        }
        let payload: Vec<Value> = sets.iter().map(pages::ruleset_to_value).collect();
        self.rulesets_ui.busy_id = id.to_string();
        self.rulesets_ui.notice = None;
        self.start_op(OpTag::RuleSetsSave {
            sets: payload,
            kind: RulesetSaveKind::Toggle,
        });
    }

    pub(crate) fn rulesets_update(&mut self, id: &str) {
        if !self.rulesets_ui.busy_id.is_empty() || id.is_empty() {
            return;
        }
        self.rulesets_ui.busy_id = id.to_string();
        self.rulesets_ui.notice = None;
        self.start_op(OpTag::RuleSetsUpdate { id: id.to_string() });
    }

    pub(crate) fn rulesets_open_delete(&mut self, set: &RuleSet) {
        self.rulesets_ui.delete_error.clear();
        self.rulesets_ui.delete_target = Some(set.clone());
    }

    pub(crate) fn rulesets_remove_target(&mut self) {
        if !self.rulesets_ui.busy_id.is_empty() {
            return;
        }
        let Some(target) = self.rulesets_ui.delete_target.clone() else {
            return;
        };
        let sets: Vec<RuleSet> = self
            .rulesets_ui
            .sets
            .iter()
            .filter(|set| set.id != target.id)
            .cloned()
            .collect();
        let payload: Vec<Value> = sets.iter().map(pages::ruleset_to_value).collect();
        let ui = &mut self.rulesets_ui;
        ui.delete_error.clear();
        ui.busy_id = target.id.clone();
        ui.notice = None;
        self.start_op(OpTag::RuleSetsSave {
            sets: payload,
            kind: RulesetSaveKind::Delete,
        });
    }

    fn rulesets_save_done(&mut self, kind: RulesetSaveKind, result: Result<Value, IpcError>) {
        let lang = self.lang;
        match decode_reply::<Vec<RuleSet>>(result) {
            Ok(saved) => {
                let mut notice = None;
                match &kind {
                    RulesetSaveKind::Add => {
                        let ui = &mut self.rulesets_ui;
                        ui.draft_name.clear();
                        ui.draft_url.clear();
                        ui.draft_outbound = "direct".into();
                        ui.draft_priority = "0".into();
                        notice = Some((
                            true,
                            tr(lang, "规则集已保存。", "Rule sets saved.").to_string(),
                        ));
                    }
                    RulesetSaveKind::Toggle => {}
                    RulesetSaveKind::Delete => {
                        let ui = &mut self.rulesets_ui;
                        ui.delete_target = None;
                        ui.delete_error.clear();
                        ui.query.clear();
                        ui.page = 0;
                    }
                }
                {
                    let ui = &mut self.rulesets_ui;
                    ui.busy_id.clear();
                    ui.notice = notice;
                }
                self.rulesets_apply_sets(saved);
                self.rulesets_refresh_meta();
            }
            Err(error) => {
                self.rulesets_ui.busy_id.clear();
                match kind {
                    RulesetSaveKind::Delete => {
                        self.rulesets_ui.delete_error = error;
                    }
                    _ => {
                        let message = tr(
                            lang,
                            "保存规则集失败：{error}",
                            "Failed to save rule sets: {error}",
                        )
                        .replace("{error}", &error);
                        self.rulesets_ui.notice = Some((false, message));
                    }
                }
            }
        }
    }

    fn rulesets_update_done(&mut self, id: String, result: Result<Value, IpcError>) {
        let lang = self.lang;
        match decode_reply::<Vec<RuleSet>>(result) {
            Ok(saved) => {
                {
                    let ui = &mut self.rulesets_ui;
                    ui.busy_id.clear();
                    ui.selected_id = id;
                    ui.page = 0;
                    ui.notice = Some((
                        true,
                        tr(
                            lang,
                            "规则集已更新并热加载。",
                            "Rule set updated and hot-reloaded.",
                        )
                        .to_string(),
                    ));
                }
                self.rulesets_apply_sets(saved);
                self.rulesets_refresh_meta();
            }
            Err(error) => {
                {
                    let ui = &mut self.rulesets_ui;
                    ui.busy_id.clear();
                    ui.notice = Some((
                        false,
                        tr(
                            lang,
                            "更新规则集失败：{error}",
                            "Failed to update the rule set: {error}",
                        )
                        .replace("{error}", &error),
                    ));
                }
                self.load_rulesets();
            }
        }
    }

    fn rulesets_entries_done(&mut self, id: String, seq: u64, result: Result<Value, IpcError>) {
        if seq != self.rulesets_ui.entries_seq || self.rulesets_ui.selected_id != id {
            return;
        }
        match decode_reply::<RuleSetEntries>(result) {
            Ok(entries) => {
                let ui = &mut self.rulesets_ui;
                ui.content = Some(entries);
                ui.content_error.clear();
                ui.content_loading = false;
            }
            Err(error) => {
                let ui = &mut self.rulesets_ui;
                ui.content = None;
                ui.content_error = error;
                ui.content_loading = false;
            }
        }
    }

    // ---- Connections -----------------------------------------------------

    pub(crate) fn load_connections(&mut self, manual: bool) {
        if !self.connected() || self.connections_ui.request_active {
            return;
        }
        if self.inflight.contains(&LoadKind::Connections) {
            return;
        }
        self.connections_ui.request_active = true;
        if manual {
            self.connections_ui.refreshing = true;
        } else if !self.connections_ui.has_snapshot {
            self.connections_ui.loading = true;
        }
        self.start_load(LoadKind::Connections);
    }

    pub(crate) fn connections_schedule_poll(&mut self) {
        let generation = {
            let ui = &mut self.connections_ui;
            ui.poll_generation += 1;
            ui.poll_generation
        };
        if self.page != Page::Connections || !self.connections_ui.live || !self.connected() {
            return;
        }
        self.start_timer(
            format!("connections-poll|{generation}"),
            Duration::from_millis(1500),
        );
    }

    pub(crate) fn connections_on_page_enter(&mut self) {
        let ui = &mut self.connections_ui;
        ui.poll_generation += 1;
        ui.loading = !ui.has_snapshot;
        if ui.outbound_filter == "adapter"
            && !ui
                .snapshot
                .connections
                .iter()
                .any(|item| item.outbound == "adapter")
        {
            ui.outbound_filter = "all".into();
        }
        self.load_connections(false);
    }

    fn connections_on_page_leave(&mut self) {
        self.connections_ui.poll_generation += 1;
        self.connections_ui.context_menu_id = None;
    }

    // ---- DNS resolution history -----------------------------------------

    pub(crate) fn load_dns_records(&mut self, manual: bool) {
        if !self.connected()
            || self.dns_records_ui.request_active
            || self.dns_records_ui.clearing
            || self.inflight.contains(&LoadKind::DnsRecords)
        {
            return;
        }
        self.dns_records_ui.request_active = true;
        if manual {
            self.dns_records_ui.refreshing = true;
        } else if !self.dns_records_ui.has_snapshot {
            self.dns_records_ui.loading = true;
        }
        self.start_load(LoadKind::DnsRecords);
    }

    pub(crate) fn dns_records_schedule_poll(&mut self) {
        let generation = {
            let ui = &mut self.dns_records_ui;
            ui.poll_generation += 1;
            ui.poll_generation
        };
        if self.page != Page::Dns || !self.connected() {
            return;
        }
        self.start_timer(
            format!("dns-records-poll|{generation}"),
            Duration::from_millis(1500),
        );
    }

    pub(crate) fn dns_records_on_page_enter(&mut self) {
        let ui = &mut self.dns_records_ui;
        ui.poll_generation += 1;
        ui.loading = !ui.has_snapshot;
        self.load_dns_records(false);
    }

    fn dns_records_on_page_leave(&mut self) {
        self.dns_records_ui.poll_generation += 1;
    }

    pub(crate) fn clear_dns_records(&mut self) {
        if !self.connected() || self.dns_records_ui.clearing {
            return;
        }
        self.dns_records_ui.clearing = true;
        self.dns_records_ui.clear_error = None;
        self.start_op(OpTag::DnsClearRecords);
    }

    pub(crate) fn connections_sort_by(&mut self, key: ConnectionSortKey) {
        let default_ascending = match key {
            ConnectionSortKey::Process => true,
            ConnectionSortKey::Destination => true,
            ConnectionSortKey::Policy => true,
            ConnectionSortKey::Traffic => false,
            ConnectionSortKey::Duration => false,
        };
        let ui = &mut self.connections_ui;
        if ui.sort.key == key {
            ui.sort.ascending = !ui.sort.ascending;
        } else {
            ui.sort.key = key;
            ui.sort.ascending = default_ascending;
        }
    }

    pub(crate) fn open_quick_rule(
        &mut self,
        connection: ConnectionView,
        match_type: &str,
        value: &str,
    ) {
        if value.trim().is_empty() {
            return;
        }
        let selection = QuickRuleSelection {
            connection_id: connection.id,
            connection,
            match_type: match_type.to_string(),
            value: value.trim().to_string(),
        };
        let request = {
            let ui = &mut self.connections_ui;
            ui.quick_rule_request += 1;
            ui.context_menu_id = None;
            ui.quick_rule_open = true;
            ui.quick_rule = Some(QuickRuleUi {
                selection: selection.clone(),
                snapshot: RoutingSnapshot::default(),
                outbound: String::new(),
                preview: None,
                loading: true,
                saving: false,
                save_error: String::new(),
                request: ui.quick_rule_request,
            });
            ui.quick_rule_request
        };
        self.start_op(OpTag::ConnectionsQuickOpen { selection, request });
    }

    fn request_quick_preview(
        &mut self,
        selection: QuickRuleSelection,
        outbound: String,
        existing: Vec<RoutingRule>,
        request: u64,
    ) {
        self.start_op(OpTag::ConnectionsQuickPreview {
            selection,
            outbound,
            existing,
            request,
        });
    }

    pub(crate) fn open_quick_rule_preview(&mut self, outbound: &str) {
        let Some(quick) = self.connections_ui.quick_rule.clone() else {
            return;
        };
        let request = {
            let ui = &mut self.connections_ui;
            ui.quick_rule_request += 1;
            ui.quick_rule_request
        };
        if let Some(current) = self.connections_ui.quick_rule.as_mut() {
            current.request = request;
            current.outbound = outbound.to_string();
            current.preview = None;
            current.loading = true;
            current.save_error.clear();
        }
        let existing = quick.snapshot.rules.clone();
        self.request_quick_preview(quick.selection, outbound.to_string(), existing, request);
    }

    pub(crate) fn close_quick_rule(&mut self) {
        let ui = &mut self.connections_ui;
        ui.quick_rule_request += 1;
        ui.quick_rule_open = false;
        ui.quick_rule = None;
    }

    pub(crate) fn save_quick_rule(&mut self) {
        let Some(quick) = self.connections_ui.quick_rule.clone() else {
            return;
        };
        if quick.outbound.is_empty()
            || quick.loading
            || quick.saving
            || quick.request != self.connections_ui.quick_rule_request
        {
            return;
        }
        let confirmed = quick
            .preview
            .as_ref()
            .and_then(|preview| preview.items.first())
            .filter(|item| item.status == "conflict")
            .map(|item| item.existing_outbound.clone());
        if let Some(current) = self.connections_ui.quick_rule.as_mut() {
            current.saving = true;
            current.save_error.clear();
        }
        let phase = self.connections_ui.snapshot.phase.clone();
        let mode = self.connections_ui.snapshot.mode.clone();
        self.start_op(OpTag::ConnectionsQuickSave {
            selection: quick.selection,
            outbound: quick.outbound,
            confirmed_existing: confirmed,
            phase,
            mode,
        });
    }

    fn connections_quick_open_done(&mut self, request: u64, result: Result<Value, IpcError>) {
        if request != self.connections_ui.quick_rule_request {
            return;
        }
        let lang = self.lang;
        match decode_reply::<RoutingSnapshot>(result) {
            Ok(snapshot) => {
                let Some(selection) = self
                    .connections_ui
                    .quick_rule
                    .as_ref()
                    .map(|quick| quick.selection.clone())
                else {
                    return;
                };
                let outbound = pages::preferred_connection_rule_outbound(
                    &selection.connection,
                    &snapshot.outbounds,
                );
                let existing = snapshot.rules.clone();
                if let Some(quick) = self.connections_ui.quick_rule.as_mut() {
                    quick.snapshot = snapshot;
                    quick.outbound = outbound.clone();
                    if outbound.is_empty() {
                        quick.loading = false;
                    }
                }
                if !outbound.is_empty() {
                    self.request_quick_preview(selection, outbound, existing, request);
                }
            }
            Err(error) => {
                if let Some(quick) = self.connections_ui.quick_rule.as_mut() {
                    quick.loading = false;
                }
                self.connections_ui.quick_rule_open = false;
                self.push_toast(
                    format!(
                        "{} · {}",
                        tr(lang, "无法读取分流规则", "Unable to load routing rules"),
                        error
                    ),
                    ToastKind::Error,
                );
            }
        }
    }

    fn connections_quick_preview_done(&mut self, request: u64, result: Result<Value, IpcError>) {
        if request != self.connections_ui.quick_rule_request {
            return;
        }
        let lang = self.lang;
        match decode_reply::<RoutingBatchPreview>(result) {
            Ok(preview) => {
                if let Some(quick) = self.connections_ui.quick_rule.as_mut() {
                    quick.preview = Some(preview);
                    quick.loading = false;
                }
            }
            Err(error) => {
                if let Some(quick) = self.connections_ui.quick_rule.as_mut() {
                    quick.preview = None;
                    quick.loading = false;
                }
                self.push_toast(
                    format!(
                        "{} · {}",
                        tr(lang, "无法检查分流规则", "Unable to check routing rule"),
                        error
                    ),
                    ToastKind::Error,
                );
            }
        }
    }

    fn connections_quick_save_done(
        &mut self,
        selection: QuickRuleSelection,
        _outbound: String,
        phase: String,
        mode: String,
        result: Result<Value, IpcError>,
    ) {
        let lang = self.lang;
        let matches = self
            .connections_ui
            .quick_rule
            .as_ref()
            .map(|quick| quick.selection.same(&selection))
            .unwrap_or(false);
        match result {
            Ok(value) => {
                let kind = value
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                match kind.as_str() {
                    "saved" => {
                        self.connections_ui.quick_rule_open = false;
                        self.connections_ui.quick_rule = None;
                        let saved: RoutingSnapshot = serde_json::from_value(
                            value.get("saved").cloned().unwrap_or(Value::Null),
                        )
                        .unwrap_or_default();
                        let was_conflict = value
                            .get("was_conflict")
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                        let outbound = value
                            .get("outbound")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string();
                        let match_type = value
                            .get("match_type")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string();
                        let rule_value = value
                            .get("value")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string();
                        let type_label = pages::routing_short_type_label(lang, &match_type);
                        let outbound_label =
                            pages::quick_outbound_label(lang, &outbound, &saved.outbounds);
                        let saved_rule = if lang == Lang::Zh {
                            format!("{} {} 已指向{}", type_label, rule_value, outbound_label)
                        } else {
                            format!("{} {} now uses {}", type_label, rule_value, outbound_label)
                        };
                        let state = pages::routing_apply_state(&saved, &phase, &mode);
                        let apply_message = match state {
                            "hot_reloaded" => tr(
                                lang,
                                "{saved}；新连接立即生效。",
                                "{saved}; new connections take effect immediately.",
                            )
                            .replace("{saved}", &saved_rule),
                            "restart_required" => {
                                if saved.restart_reason.as_deref() == Some("enable_fakeip") {
                                    tr(
                                        lang,
                                        "{saved}；请重启聚合以启用域名分流所需的 DNS 配置。",
                                        "{saved}; restart aggregation to enable the DNS configuration required for domain routing.",
                                    )
                                    .replace("{saved}", &saved_rule)
                                } else {
                                    tr(
                                        lang,
                                        "{saved}；请重启聚合以完整加载这项更改。",
                                        "{saved}; restart aggregation to load this change completely.",
                                    )
                                    .replace("{saved}", &saved_rule)
                                }
                            }
                            "inactive_mode" => tr(
                                lang,
                                "{saved}；分流规则仅由 TUN 模式加载，当前系统代理流量不会切换出口。",
                                "{saved}; routing rules are loaded only in TUN mode, so current system-proxy traffic will not switch egress.",
                            )
                            .replace("{saved}", &saved_rule),
                            _ => tr(
                                lang,
                                "{saved}；将在下次启动 TUN 模式时生效。",
                                "{saved}; it will take effect the next time TUN mode starts.",
                            )
                            .replace("{saved}", &saved_rule),
                        };
                        let title = if was_conflict {
                            tr(lang, "分流规则已更新", "Routing rule updated")
                        } else {
                            tr(lang, "分流规则已添加", "Routing rule added")
                        };
                        let tone = if state == "hot_reloaded" {
                            ToastKind::Success
                        } else {
                            ToastKind::Warning
                        };
                        self.push_toast(format!("{} · {}", title, apply_message), tone);
                    }
                    "duplicate" => {
                        self.connections_ui.quick_rule_open = false;
                        self.connections_ui.quick_rule = None;
                        self.push_toast(
                            format!(
                                "{} · {}",
                                tr(lang, "规则已经存在", "Rule already exists"),
                                tr(
                                    lang,
                                    "没有修改现有规则。",
                                    "Existing rules were left unchanged."
                                )
                            ),
                            ToastKind::Warning,
                        );
                    }
                    "changed" => {
                        let snapshot: RoutingSnapshot = serde_json::from_value(
                            value.get("snapshot").cloned().unwrap_or(Value::Null),
                        )
                        .unwrap_or_default();
                        let preview: RoutingBatchPreview = serde_json::from_value(
                            value.get("preview").cloned().unwrap_or(Value::Null),
                        )
                        .unwrap_or_default();
                        if let Some(quick) = self.connections_ui.quick_rule.as_mut() {
                            quick.snapshot = snapshot;
                            quick.preview = Some(preview);
                            quick.saving = false;
                        }
                        self.push_toast(
                            format!(
                                "{} · {}",
                                tr(lang, "现有规则已变化", "Existing rule changed"),
                                tr(
                                    lang,
                                    "请查看最新冲突后再次确认更新。",
                                    "Review the latest conflict before confirming the update."
                                )
                            ),
                            ToastKind::Warning,
                        );
                    }
                    "invalid" => {
                        let raw = value
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string();
                        let detail = if raw.is_empty() {
                            tr(lang, "规则内容无效", "The rule value is invalid").to_string()
                        } else {
                            raw
                        };
                        let preview = value.get("preview").cloned().and_then(|value| {
                            serde_json::from_value::<RoutingBatchPreview>(value).ok()
                        });
                        if matches {
                            if let Some(quick) = self.connections_ui.quick_rule.as_mut() {
                                quick.preview = preview;
                                quick.saving = false;
                                quick.save_error = detail.clone();
                            }
                        }
                        self.push_toast(
                            format!(
                                "{} · {}",
                                tr(lang, "无法保存分流规则", "Unable to save routing rule"),
                                detail
                            ),
                            ToastKind::Error,
                        );
                    }
                    _ => {
                        if let Some(quick) = self.connections_ui.quick_rule.as_mut() {
                            quick.saving = false;
                        }
                    }
                }
            }
            Err(error) => {
                let detail = describe_error(&error);
                if matches {
                    if let Some(quick) = self.connections_ui.quick_rule.as_mut() {
                        quick.saving = false;
                        quick.save_error = detail.clone();
                    }
                }
                self.push_toast(
                    format!(
                        "{} · {}",
                        tr(lang, "无法保存分流规则", "Unable to save routing rule"),
                        detail
                    ),
                    ToastKind::Error,
                );
            }
        }
    }

    fn sync_appearance_form_from_base(&mut self) {
        let (preset, material, panel, accent, custom, background) =
            appearance_form_from_base(&self.appearance_base);
        self.appearance_preset = preset;
        self.appearance_material = material;
        self.appearance_panel_material = panel;
        self.appearance_accent = accent;
        self.appearance_custom_accent = custom;
        self.appearance_background = background;
    }

    fn refresh_appearance_preview(&mut self) {
        self.appearance_preview = appearance_preview_bitmap(&self.appearance_base);
    }

    fn current_appearance_visual(&mut self) -> Rc<AppearanceVisual> {
        let sha = self
            .appearance
            .as_ref()
            .and_then(|doc| doc.background_sha256.clone());
        if let Some((base, cached_sha, visual)) = &self.appearance_visual_cache {
            if *base == self.appearance_base && *cached_sha == sha {
                return Rc::clone(visual);
            }
        }
        let visual = Rc::new(AppearanceVisual::from_value(
            &self.appearance_base,
            sha.as_deref(),
        ));
        self.appearance_visual_cache =
            Some((self.appearance_base.clone(), sha, Rc::clone(&visual)));
        visual
    }

    fn clear_appearance_render_cache(&mut self) {
        self.applied_theme_key = None;
        self.applied_dwm_key = None;
        self.dwm_report = None;
        self.background_cache_key = None;
        self.background_bitmap = None;
        self.background_notice = None;
    }

    /// Renders the full-window wallpaper once per visual/size change. Returns
    /// `(bitmap, notice)` where notice explains a local-file decode fallback.
    fn render_wallpaper_bitmap(
        &self,
        visual: &AppearanceVisual,
        width: u32,
        height: u32,
        dark: bool,
        scale_factor: f32,
    ) -> Result<(Bitmap, Option<String>), String> {
        let mut notice = None;
        let pixels = match visual.background_source {
            BackgroundSource::Local => {
                let data_url = self
                    .appearance_base
                    .get("localBackgroundUrl")
                    .and_then(Value::as_str)
                    .filter(|url| url.trim_start().starts_with("data:"));
                let bytes = if let Some(path) = visual.wallpaper_path.as_deref() {
                    match appearance::read_local_wallpaper_file(path) {
                        Ok(Some(bytes)) => Some(bytes),
                        Ok(None) => None,
                        Err(error) => {
                            notice = Some(error);
                            None
                        }
                    }
                } else if let Some(url) = data_url {
                    match appearance::decode_data_url_bytes(url) {
                        Ok(bytes) => Some(bytes),
                        Err(error) => {
                            notice = Some(error);
                            None
                        }
                    }
                } else {
                    None
                };
                match bytes {
                    Some(bytes) => match appearance::decode_image(&bytes) {
                        Ok(decoded) => appearance::render_wallpaper(
                            &decoded,
                            width,
                            height,
                            visual,
                            dark,
                            scale_factor,
                        ),
                        Err(error) => {
                            notice = Some(format!(
                                "{error}；已改用程序化背景回退 / using procedural fallback"
                            ));
                            appearance::procedural_wallpaper(visual, width, height, dark)
                        }
                    },
                    None => {
                        if notice.is_none() {
                            notice = Some(
                                "未找到本地壁纸文件，已使用程序化背景回退 / local wallpaper file missing; using procedural fallback"
                                    .into(),
                            );
                        }
                        appearance::procedural_wallpaper(visual, width, height, dark)
                    }
                }
            }
            _ => appearance::procedural_wallpaper(visual, width, height, dark),
        };
        let bitmap = Bitmap::from_rgba(width, height, pixels)
            .ok_or_else(|| "无法创建壁纸位图 / could not create wallpaper bitmap".to_string())?;
        Ok((bitmap, notice))
    }

    fn apply_appearance_payload(&mut self, payload: &str) -> Result<(), String> {
        let (version, settings, background_file, background_sha256) = if payload.trim().is_empty() {
            (1, json!({}), None, None)
        } else {
            let parsed: Value = serde_json::from_str(payload)
                .map_err(|error| format!("appearance payload: {error}"))?;
            match parsed {
                Value::Object(map)
                    if map.get("settings").map(Value::is_object).unwrap_or(false)
                        && map.get("version").and_then(Value::as_i64).is_some() =>
                {
                    (
                        map.get("version").and_then(Value::as_i64).unwrap_or(1) as i32,
                        map.get("settings").cloned().unwrap_or_else(|| json!({})),
                        map.get("background_file")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        map.get("background_sha256")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                    )
                }
                other => (1, other, None, None),
            }
        };
        let base = if settings.is_object() {
            settings.clone()
        } else {
            json!({})
        };
        self.appearance_editor =
            serde_json::to_string_pretty(&base).unwrap_or_else(|_| base.to_string());
        self.appearance_editor_dirty = false;
        self.appearance_dirty = false;
        self.appearance_local_error = None;
        self.appearance = Some(AppearanceDocument {
            version,
            settings,
            background_file,
            background_sha256,
        });
        self.appearance_base = base;
        self.clear_appearance_render_cache();
        self.sync_appearance_form_from_base();
        self.refresh_appearance_preview();
        Ok(())
    }

    fn begin_settings_save(&mut self) {
        if let Err(error) = self.sync_settings_texts_to_draft() {
            self.toast_error(error);
            return;
        }
        let Some(snapshot) = self.settings.clone() else {
            self.toast_error("settings snapshot is not loaded");
            return;
        };
        let Some(draft) = self.settings_draft.clone() else {
            return;
        };
        let fields = settings_dirty_fields(&snapshot.settings, &draft);
        if fields.is_empty() {
            self.info_toast("没有需要保存的更改", "No unsaved settings changes");
            return;
        }
        if self.queue.submit("settings").is_some() {
            self.start_queued_save("settings");
        } else {
            self.info_toast("已排队保存设置", "Settings save queued");
        }
    }

    fn begin_appearance_save(&mut self) {
        if self
            .appearance_base
            .as_object()
            .map(|map| map.is_empty())
            .unwrap_or(true)
        {
            self.toast_error("appearance payload must be a non-empty JSON object");
            return;
        }
        if self.queue.submit("appearance").is_some() {
            self.start_queued_save("appearance");
        } else {
            self.info_toast("已排队保存外观", "Appearance save queued");
        }
    }

    fn skip_queued_key(&mut self) {
        if let Some(next) = self.queue.complete() {
            self.start_queued_save(&next);
        }
    }

    fn start_queued_save(&mut self, key: &str) {
        let tag = match key {
            "settings" => {
                if let Err(error) = self.sync_settings_texts_to_draft() {
                    self.toast_error(error);
                    self.skip_queued_key();
                    return;
                }
                let Some(snapshot) = self.settings.clone() else {
                    self.skip_queued_key();
                    return;
                };
                let Some(draft) = self.settings_draft.clone() else {
                    self.skip_queued_key();
                    return;
                };
                let fields = settings_dirty_fields(&snapshot.settings, &draft);
                if fields.is_empty() {
                    self.skip_queued_key();
                    return;
                }
                OpTag::SettingsUpdate {
                    settings: draft,
                    fields: fields.into_iter().map(String::from).collect(),
                }
            }
            "appearance" => {
                if self
                    .appearance_base
                    .as_object()
                    .map(|map| map.is_empty())
                    .unwrap_or(true)
                {
                    self.toast_error("appearance payload must be a non-empty JSON object");
                    self.skip_queued_key();
                    return;
                }
                let payload =
                    serde_json::to_string(&self.appearance_base).unwrap_or_else(|_| "{}".into());
                OpTag::AppearanceUpdate { payload }
            }
            _ => {
                self.skip_queued_key();
                return;
            }
        };
        self.start_op(tag);
    }
}
impl UiApp {
    fn poll_messages(&mut self) {
        while let Ok(message) = self.rx.try_recv() {
            self.handle_message(message);
        }
    }

    fn handle_message(&mut self, message: Msg) {
        match message {
            Msg::Reply {
                kind,
                elapsed_ms,
                result,
            } => self.handle_reply(kind, elapsed_ms, result),
            Msg::Done {
                tag,
                elapsed_ms,
                result,
            } => {
                let _ = elapsed_ms;
                self.mutating = self.mutating.saturating_sub(1);
                if tag.engine_busy().is_some() {
                    self.engine_busy = None;
                }
                self.handle_done(tag, result);
            }
            Msg::Event(event) => self.handle_event(event),
            Msg::Timer(key) => self.handle_timer(key),
            Msg::Closed { code, stderr_tail } => {
                if self.backend_closed.is_none() {
                    let mut text = format!(
                        "{} (code {})",
                        tr(self.lang, "后端已退出", "Backend exited"),
                        code.map(|value| value.to_string())
                            .unwrap_or_else(|| "?".into())
                    );
                    if !stderr_tail.is_empty() {
                        text.push_str(" · stderr: ");
                        text.push_str(&truncate_chars(
                            &stderr_tail.replace(['\r', '\n'], " "),
                            240,
                        ));
                    }
                    self.backend_closed = Some(text.clone());
                    self.last_error = Some(text.clone());
                    self.queue.clear();
                    self.mutating = 0;
                    self.engine_busy = None;
                    self.overview_poll.cancel();
                    self.push_toast(text, ToastKind::Error);
                }
            }
        }
    }

    fn handle_timer(&mut self, key: String) {
        let mut parts = key.split('|');
        match parts.next() {
            Some("routing-validate") => {
                let Some(id) = parts.next() else { return };
                let Some(token) = parts.next().and_then(|value| value.parse::<u64>().ok()) else {
                    return;
                };
                self.routing_validate_draft(id, token);
            }
            Some("routing-autosave") => {
                let Some(generation) = parts.next().and_then(|value| value.parse::<u64>().ok())
                else {
                    return;
                };
                if generation != self.routing_ui.autosave_generation {
                    return;
                }
                if !self.routing_ui.loaded || !self.routing_ui.pending_save {
                    return;
                }
                if (self.routing_ui.save_active.is_some() || self.routing_ui.save_pending.is_some())
                    && self.routing_ui.submitted_revision == self.routing_ui.edit_revision
                {
                    return;
                }
                self.routing_request_save(RoutingSaveKind::Manual { show_toast: false });
            }
            Some("rulesets-entries") => {
                let Some(seq) = parts.next().and_then(|value| value.parse::<u64>().ok()) else {
                    return;
                };
                if seq != self.rulesets_ui.entries_seq || self.rulesets_ui.selected_id.is_empty() {
                    return;
                }
                let id = self.rulesets_ui.selected_id.clone();
                self.start_op(OpTag::RuleSetsEntries {
                    id,
                    query: self.rulesets_ui.query.clone(),
                    offset: self.rulesets_ui.page.saturating_mul(100),
                    limit: 100,
                    seq,
                });
            }
            Some("connections-poll") => {
                let Some(generation) = parts.next().and_then(|value| value.parse::<u64>().ok())
                else {
                    return;
                };
                if generation != self.connections_ui.poll_generation {
                    return;
                }
                if self.page == Page::Connections && self.connections_ui.live && self.connected() {
                    self.load_connections(false);
                }
            }
            Some("dns-records-poll") => {
                let Some(generation) = parts.next().and_then(|value| value.parse::<u64>().ok())
                else {
                    return;
                };
                if generation != self.dns_records_ui.poll_generation {
                    return;
                }
                if self.page == Page::Dns && self.connected() {
                    if self.dns_records_ui.clearing {
                        self.dns_records_schedule_poll();
                    } else {
                        self.load_dns_records(false);
                    }
                }
            }
            Some("overview-poll") => {
                let Some(generation) = parts.next().and_then(|value| value.parse::<u64>().ok())
                else {
                    return;
                };
                self.overview_poll_tick(generation);
            }
            _ => {}
        }
    }

    fn handle_reply(&mut self, kind: LoadKind, _elapsed_ms: u64, result: Result<Value, IpcError>) {
        self.inflight.remove(&kind);
        match kind {
            LoadKind::Settings => match decode_reply::<SettingsSnapshot>(result) {
                Ok(snapshot) => self.apply_settings_snapshot(snapshot),
                Err(error) => {
                    self.settings = None;
                    self.settings_err = Some(error);
                }
            },
            LoadKind::Autostart => match decode_reply::<AutostartStatus>(result) {
                Ok(status) => {
                    self.autostart = Some(status);
                    self.autostart_err = None;
                }
                Err(error) => {
                    self.autostart = None;
                    self.autostart_err = Some(error);
                }
            },
            LoadKind::Engine => {
                match result {
                    Ok(value) => match serde_json::from_value::<EngineSnapshot>(value) {
                        Ok(snapshot) => {
                            if self.routing_ui.routing_engine_request.is_none()
                                || self.routing_ui.routing_engine_request
                                    == Some(self.routing_ui.load_request)
                            {
                                self.apply_routing_engine(&snapshot);
                            }
                            self.routing_ui.routing_engine_request = None;
                            self.engine = Some(snapshot);
                            self.engine_err = None;
                            self.engine_unavailable = false;
                        }
                        Err(error) => {
                            self.engine = None;
                            self.engine_unavailable = false;
                            self.engine_err = Some(format!("decode engine.snapshot: {error}"));
                        }
                    },
                    Err(error) => {
                        self.engine = None;
                        self.engine_unavailable = error.is_engine_unavailable();
                        self.engine_err = Some(describe_error(&error));
                    }
                }
                self.overview_schedule_poll();
            }
            LoadKind::Tray => match decode_reply::<TraySnapshot>(result) {
                Ok(tray) => {
                    self.tray_status = Some(tray);
                }
                Err(_) => {
                    self.tray_status = None;
                }
            },
            LoadKind::Adapters => match decode_reply::<Vec<AdapterView>>(result) {
                Ok(adapters) => {
                    for adapter in &adapters {
                        if adapter.selected {
                            self.diag_selected.insert(adapter.id.clone());
                        }
                    }
                    if self.mtu_adapter_id.is_empty() {
                        if let Some(first) = adapters
                            .iter()
                            .find(|item| item.selected)
                            .or_else(|| adapters.first())
                        {
                            self.mtu_adapter_id = first.id.clone();
                        }
                    }
                    self.adapters = adapters;
                    self.adapters_err = None;
                }
                Err(error) => {
                    self.adapters.clear();
                    self.adapters_err = Some(error);
                }
            },
            LoadKind::Connections => {
                let ui = &mut self.connections_ui;
                ui.request_active = false;
                ui.loading = false;
                ui.refreshing = false;
                match decode_reply::<ConnectionListSnapshot>(result) {
                    Ok(snapshot) => {
                        ui.snapshot = snapshot;
                        ui.has_snapshot = true;
                        ui.load_error = false;
                        ui.load_error_detail.clear();
                        ui.load_error_announced = false;
                    }
                    Err(error) => {
                        ui.load_error = true;
                        ui.load_error_detail = error.clone();
                        let announce = !ui.load_error_announced;
                        ui.load_error_announced = true;
                        if announce {
                            let lang = self.lang;
                            self.push_toast(
                                format!(
                                    "{} · {}",
                                    tr(
                                        lang,
                                        "无法读取活动连接",
                                        "Unable to load active connections"
                                    ),
                                    error,
                                ),
                                ToastKind::Error,
                            );
                        }
                    }
                }
                self.connections_schedule_poll();
            }
            LoadKind::DnsRecords => {
                let discard = self.dns_records_ui.discard_next_reply;
                self.dns_records_ui.discard_next_reply = false;
                let mut announce_error = None;
                {
                    let ui = &mut self.dns_records_ui;
                    ui.request_active = false;
                    ui.loading = false;
                    ui.refreshing = false;
                    if !discard {
                        match decode_reply::<DNSRecordsSnapshot>(result) {
                            Ok(snapshot) => {
                                ui.snapshot = snapshot;
                                ui.has_snapshot = true;
                                ui.load_error.clear();
                                ui.load_error_announced = false;
                            }
                            Err(error) => {
                                ui.load_error = error.clone();
                                if !ui.load_error_announced {
                                    ui.load_error_announced = true;
                                    announce_error = Some(error);
                                }
                            }
                        }
                    }
                }
                if let Some(error) = announce_error {
                    let lang = self.lang;
                    self.push_toast(
                        format!(
                            "{} · {}",
                            tr(
                                lang,
                                "无法读取 DNS 解析记录",
                                "Unable to load DNS resolution history"
                            ),
                            error,
                        ),
                        ToastKind::Error,
                    );
                }
                if discard {
                    self.load_dns_records(false);
                } else {
                    self.dns_records_schedule_poll();
                }
            }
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
            LoadKind::Routing => {
                self.routing_ui.loading = false;
                match decode_reply::<RoutingSnapshot>(result) {
                    Ok(snapshot) => self.apply_routing_loaded(snapshot),
                    Err(error) => {
                        let quiet = self.routing_ui.load_quiet;
                        self.routing_ui.load_quiet = false;
                        if !quiet {
                            let lang = self.lang;
                            self.push_toast(
                                format!(
                                    "{} · {}",
                                    tr(lang, "无法读取分流规则", "Unable to load routing rules"),
                                    error,
                                ),
                                ToastKind::Error,
                            );
                        }
                    }
                }
            }
            LoadKind::RuleSets => self.rulesets_apply_list(result, true),
            LoadKind::Diagnostics => match decode_reply::<DiagnosticSnapshot>(result) {
                Ok(snapshot) => {
                    self.diagnostics = Some(snapshot);
                    self.diagnostics_err = None;
                }
                Err(error) => {
                    self.diagnostics_err = Some(error);
                }
            },
            LoadKind::Tun => match decode_reply::<Option<TunPreflightSnapshot>>(result) {
                Ok(snapshot) => {
                    self.tun = snapshot;
                    self.tun_err = None;
                }
                Err(error) => {
                    self.tun_err = Some(error);
                }
            },
            LoadKind::Logs => match decode_reply::<SupportLogSnapshot>(result) {
                Ok(snapshot) => {
                    self.logs = Some(snapshot);
                    self.logs_err = None;
                }
                Err(error) => {
                    self.logs = None;
                    self.logs_err = Some(error);
                }
            },
            LoadKind::About => match decode_reply::<SystemAbout>(result) {
                Ok(about) => {
                    self.about = Some(about);
                    self.about_err = None;
                }
                Err(error) => {
                    self.about = None;
                    self.about_err = Some(error);
                }
            },
            LoadKind::Updater => match decode_reply::<UpdateProgress>(result) {
                Ok(progress) => {
                    self.update_progress = Some(progress);
                }
                Err(error) => {
                    self.update_err = Some(error);
                }
            },
            LoadKind::Appearance => match decode_reply::<String>(result) {
                Ok(payload) => match self.apply_appearance_payload(&payload) {
                    Ok(()) => self.appearance_err = None,
                    Err(error) => self.appearance_err = Some(error),
                },
                Err(error) => {
                    self.appearance = None;
                    self.appearance_err = Some(error);
                }
            },
        }
    }

    fn handle_event(&mut self, event: EventNotification) {
        self.events.push_front(EventLogEntry {
            seq: event.seq,
            topic: event.topic.clone(),
            emitted_at: event.emitted_at.clone(),
            summary: summarize_json(&event.data, 200),
        });
        while self.events.len() > 100 {
            self.events.pop_back();
        }
        let data = event.data.clone();
        match event.topic.as_str() {
            "blockedDomains.changed" => {
                match serde_json::from_value::<BlockedDomainSnapshot>(data) {
                    Ok(snapshot) => {
                        self.blocked = Some(snapshot);
                        self.blocked_err = None;
                    }
                    Err(error) => {
                        self.blocked_err = Some(format!("decode blockedDomains.changed: {error}"));
                    }
                }
            }
            "settings.changed" => {
                if let Ok(snapshot) = serde_json::from_value::<SettingsSnapshot>(data) {
                    self.apply_settings_snapshot(snapshot);
                }
            }
            "routing.changed" => {
                if let Ok(snapshot) = serde_json::from_value::<RoutingSnapshot>(data) {
                    self.routing_ui.restart_required = snapshot.restart_required;
                    self.routing_ui.restart_reason =
                        snapshot.restart_reason.clone().unwrap_or_default();
                    if self.routing_ui.pending_save || self.routing_ui.saving {
                        let lang = self.lang;
                        self.push_toast(
                            format!("{} · {}",
                            tr(lang, "AI 已更新配置", "AI updated the configuration"),
                            tr(
                                lang,
                                "当前仍有本地编辑，请先核对最新规则，避免覆盖 AI 的修改。",
                                "Local edits are pending. Review the latest rules before overwriting AI changes.",
                            ),
                        ), ToastKind::Warning);
                    } else if self.routing_ui.view_sets || self.page == Page::Routing {
                        self.apply_routing_loaded(snapshot);
                    }
                }
            }
            "ruleSets.changed" => match serde_json::from_value::<Vec<RuleSet>>(data.clone()) {
                Ok(_) => self.rulesets_apply_list(Ok(data), false),
                Err(_) => self.load_rulesets(),
            },
            "appearance.changed" => {
                if let Some(payload) = data.get("payload").and_then(Value::as_str) {
                    if let Err(error) = self.apply_appearance_payload(payload) {
                        self.appearance_err = Some(error);
                    }
                } else {
                    self.start_load(LoadKind::Appearance);
                }
            }
            "diagnostics.progress" | "diagnostics.result" => {
                if let Ok(snapshot) = serde_json::from_value::<DiagnosticSnapshot>(data) {
                    self.diagnostics = Some(snapshot);
                    self.diagnostics_err = None;
                }
            }
            "logs.changed" => self.start_load(LoadKind::Logs),
            "updater.progress" => {
                if let Ok(progress) = serde_json::from_value::<UpdateProgress>(data) {
                    self.update_progress = Some(progress);
                }
            }
            "engine.status" => {
                if let Ok(tray) = serde_json::from_value::<TraySnapshot>(data) {
                    if !tray.phase.is_empty() {
                        self.routing_ui.engine_phase = tray.phase.clone();
                    }
                    if !tray.mode.is_empty() {
                        self.routing_ui.engine_mode = tray.mode.clone();
                    }
                    if let Some(engine) = self.engine.as_mut() {
                        if !tray.phase.is_empty() {
                            engine.phase = tray.phase.clone();
                        }
                        if !tray.mode.is_empty() {
                            engine.mode = tray.mode.clone();
                        }
                    }
                    self.tray_status = Some(tray);
                }
            }
            _ => {}
        }
    }
}
impl UiApp {
    fn finish_queue_key(&mut self) {
        if let Some(next) = self.queue.complete() {
            self.start_queued_save(&next);
        }
    }

    fn handle_done(&mut self, tag: OpTag, result: Result<Value, IpcError>) {
        match tag {
            OpTag::SettingsUpdate { .. } => {
                match decode_reply::<SettingsSnapshot>(result) {
                    Ok(snapshot) => {
                        self.apply_settings_snapshot(snapshot);
                        self.ok_toast("设置已保存", "Settings saved");
                    }
                    Err(error) => self.toast_error(error),
                }
                self.finish_queue_key();
            }
            OpTag::SettingsSetAutostart(enabled) => {
                match decode_reply::<SettingsSnapshot>(result) {
                    Ok(snapshot) => {
                        self.apply_settings_snapshot(snapshot);
                        self.ok_toast("开机自启动设置已保存", "Autostart setting saved");
                        self.start_load(LoadKind::Autostart);
                    }
                    Err(error) => self.toast_error(error),
                }
                let _ = enabled;
            }
            OpTag::SettingsSetAutoStartEngine(enabled) => {
                match decode_reply::<SettingsSnapshot>(result) {
                    Ok(snapshot) => {
                        self.apply_settings_snapshot(snapshot);
                        self.ok_toast("引擎自启动设置已保存", "Engine autostart setting saved");
                        self.start_load(LoadKind::Autostart);
                    }
                    Err(error) => self.toast_error(error),
                }
                let _ = enabled;
            }
            OpTag::EngineStart { .. } => match decode_reply::<EngineSnapshot>(result) {
                Ok(snapshot) => {
                    let phase = snapshot.phase.clone();
                    self.engine = Some(snapshot);
                    self.engine_err = None;
                    self.engine_unavailable = false;
                    self.ok_toast("引擎启动请求已提交", "Engine start requested");
                    self.push_toast(format!("engine phase: {phase}"), ToastKind::Success);
                    self.start_load(LoadKind::Tray);
                }
                Err(error) => self.toast_error(error),
            },
            OpTag::EngineStop => match decode_reply::<EngineSnapshot>(result) {
                Ok(snapshot) => {
                    let phase = snapshot.phase.clone();
                    self.engine = Some(snapshot);
                    self.engine_err = None;
                    self.engine_unavailable = false;
                    self.ok_toast("引擎已停止", "Engine stopped");
                    self.push_toast(format!("engine phase: {phase}"), ToastKind::Success);
                    self.start_load(LoadKind::Tray);
                }
                Err(error) => self.toast_error(error),
            },
            OpTag::EngineRestart => match decode_reply::<EngineSnapshot>(result) {
                Ok(snapshot) => {
                    let phase = snapshot.phase.clone();
                    self.engine = Some(snapshot);
                    self.engine_err = None;
                    self.engine_unavailable = false;
                    self.ok_toast("引擎已重启", "Engine restarted");
                    self.push_toast(format!("engine phase: {phase}"), ToastKind::Success);
                    self.start_load(LoadKind::Tray);
                }
                Err(error) => self.toast_error(error),
            },
            OpTag::EngineSaveScheduling { .. } => match decode_reply::<Vec<AdapterView>>(result) {
                Ok(adapters) => {
                    self.adapters = adapters;
                    self.adapters_err = None;
                    self.ok_toast("调度设置已保存", "Scheduling settings saved");
                    self.start_load(LoadKind::Engine);
                    self.start_load(LoadKind::Settings);
                    self.start_load(LoadKind::Tray);
                }
                Err(error) => self.toast_error(error),
            },
            OpTag::AdapterRefresh => match decode_reply::<Vec<AdapterView>>(result) {
                Ok(adapters) => {
                    self.adapters = adapters;
                    self.adapters_err = None;
                    self.ok_toast("网卡列表已刷新", "Adapters refreshed");
                }
                Err(error) => self.toast_error(error),
            },
            OpTag::AdapterSaveSelection { .. } => match decode_reply::<Vec<AdapterView>>(result) {
                Ok(adapters) => {
                    self.adapters = adapters;
                    self.adapters_err = None;
                    self.ok_toast("网卡选择已保存", "Adapter selection saved");
                    self.start_load(LoadKind::Settings);
                }
                Err(error) => self.toast_error(error),
            },
            OpTag::BlockedAdd { adapter, domain } => match result {
                Ok(_) => {
                    self.ok_toast("已添加拦截域名", "Blocked domain added");
                    self.push_toast(format!("{adapter} · {domain}"), ToastKind::Success);
                    self.start_load(LoadKind::Blocked);
                }
                Err(error) => self.toast_error(describe_error(&error)),
            },
            OpTag::BlockedRemove { adapter, domain } => match result {
                Ok(_) => {
                    self.ok_toast("已移除拦截域名", "Blocked domain removed");
                    self.push_toast(format!("{adapter} · {domain}"), ToastKind::Success);
                    self.start_load(LoadKind::Blocked);
                }
                Err(error) => self.toast_error(describe_error(&error)),
            },
            OpTag::BlockedClear => match result {
                Ok(_) => {
                    self.ok_toast("已清空全部拦截域名", "All blocked domains cleared");
                    self.start_load(LoadKind::Blocked);
                }
                Err(error) => self.toast_error(describe_error(&error)),
            },
            OpTag::RoutingSave { .. } => self.routing_finish_save(result),
            OpTag::RoutingValidate {
                draft_id,
                sequence,
                is_new,
                ..
            } => self.routing_validation_done(draft_id, sequence, is_new, result),
            OpTag::RoutingListProcessChoices => self.routing_processes_done(result),
            OpTag::RoutingMeta { request, quiet } => self.routing_meta_done(request, quiet, result),
            OpTag::RoutingPreviewBatch { request, .. } => {
                if request == self.routing_ui.batch_request {
                    self.routing_ui.batch_checking = false;
                    match decode_reply::<RoutingBatchPreview>(result) {
                        Ok(preview) => {
                            self.routing_ui.batch_preview = Some(preview);
                            self.routing_ui.replace_batch_conflicts = false;
                        }
                        Err(error) => {
                            self.routing_ui.batch_preview = None;
                            let lang = self.lang;
                            self.push_toast(
                                format!(
                                    "{} · {}",
                                    tr(lang, "批量检查失败", "Batch check failed"),
                                    error,
                                ),
                                ToastKind::Error,
                            );
                        }
                    }
                }
            }
            OpTag::RoutingImport { .. } => match decode_reply::<RoutingSnapshot>(result) {
                Ok(snapshot) => {
                    self.routing_ui.import_pending = false;
                    self.routing_ui.import_path_open = false;
                    self.routing_ui.import_preview = Some(snapshot);
                    self.routing_ui.import_preview_open = true;
                }
                Err(error) => {
                    self.routing_ui.import_pending = false;
                    self.routing_ui.import_preview = None;
                    self.routing_ui.import_preview_open = false;
                    let lang = self.lang;
                    self.push_toast(
                        format!("{} · {}", tr(lang, "导入失败", "Import failed"), error,),
                        ToastKind::Error,
                    );
                }
            },
            OpTag::RoutingExport { .. } => match decode_reply::<String>(result) {
                Ok(path) => {
                    self.routing_ui.export_pending = false;
                    self.routing_ui.export_path_open = false;
                    let lang = self.lang;
                    self.push_toast(
                        format!("{} · {}", tr(lang, "导出完成", "Export complete"), path,),
                        ToastKind::Success,
                    );
                }
                Err(error) => {
                    self.routing_ui.export_pending = false;
                    let lang = self.lang;
                    self.push_toast(
                        format!("{} · {}", tr(lang, "导出失败", "Export failed"), error,),
                        ToastKind::Error,
                    );
                }
            },
            OpTag::RoutingCheckOutbounds => self.routing_check_outbounds_done(result),
            OpTag::ConnectionsQuickOpen { request, .. } => {
                self.connections_quick_open_done(request, result)
            }
            OpTag::ConnectionsQuickPreview { request, .. } => {
                self.connections_quick_preview_done(request, result)
            }
            OpTag::ConnectionsQuickSave {
                selection,
                outbound,
                phase,
                mode,
                ..
            } => self.connections_quick_save_done(selection, outbound, phase, mode, result),
            OpTag::RuleSetsEntries { id, seq, .. } => self.rulesets_entries_done(id, seq, result),
            OpTag::RuleSetsSave { kind, .. } => self.rulesets_save_done(kind, result),
            OpTag::RuleSetsUpdate { id } => self.rulesets_update_done(id, result),
            OpTag::DiagnosticsRun { .. } => match decode_reply::<DiagnosticSnapshot>(result) {
                Ok(snapshot) => {
                    self.diagnostics = Some(snapshot);
                    self.diagnostics_err = None;
                    self.ok_toast("网络诊断已完成", "Diagnostics completed");
                    self.start_load(LoadKind::Logs);
                }
                Err(error) => {
                    self.diagnostics_err = Some(error.clone());
                    self.toast_error(error);
                    self.start_load(LoadKind::Diagnostics);
                }
            },
            OpTag::DiagnosticsCancel => {
                match decode_reply::<DiagnosticSnapshot>(result.clone()) {
                    Ok(snapshot) => {
                        self.diagnostics = Some(snapshot);
                        self.diagnostics_err = None;
                    }
                    Err(error) => self.toast_error(error),
                }
                if result.is_ok() {
                    self.ok_toast("诊断已取消", "Diagnostics cancelled");
                }
            }
            OpTag::DiagnosticsExportLogs { .. } => match decode_reply::<String>(result) {
                Ok(path) => {
                    self.ok_toast("日志已导出", "Logs exported");
                    self.push_toast(path, ToastKind::Success);
                }
                Err(error) => self.toast_error(error),
            },
            OpTag::DiagnosticsOpenLogDir => match result {
                Ok(_) => self.ok_toast("已打开日志目录", "Log directory opened"),
                Err(error) => self.toast_error(describe_error(&error)),
            },
            OpTag::MtuCurrent { .. } => match decode_reply::<MTUInfo>(result) {
                Ok(info) => {
                    self.mtu_current = Some(info);
                    self.mtu_err = None;
                }
                Err(error) => {
                    self.mtu_err = Some(error.clone());
                    self.toast_error(error);
                }
            },
            OpTag::MtuDetect { .. } => match decode_reply::<MTUResult>(result) {
                Ok(mtu) => {
                    self.mtu_current = Some(mtu.info.clone());
                    self.mtu_result = Some(mtu);
                    self.mtu_err = None;
                    self.ok_toast("MTU 探测已完成", "MTU detection completed");
                }
                Err(error) => {
                    self.mtu_err = Some(error.clone());
                    self.toast_error(error);
                }
            },
            OpTag::MtuCancel => match result {
                Ok(_) => self.ok_toast("MTU 探测已取消", "MTU detection cancelled"),
                Err(error) => self.toast_error(describe_error(&error)),
            },
            OpTag::MtuApply { .. } => match decode_reply::<MTUInfo>(result) {
                Ok(info) => {
                    self.mtu_current = Some(info.clone());
                    self.mtu_apply_msg = Some(format!("MTU applied: {}", info.current));
                    self.mtu_err = None;
                    self.ok_toast("MTU 已应用", "MTU applied");
                }
                Err(error) => self.toast_error(error),
            },
            OpTag::MtuRestore { .. } => match decode_reply::<MTUInfo>(result) {
                Ok(info) => {
                    self.mtu_current = Some(info.clone());
                    self.mtu_apply_msg = Some(format!("MTU restored: {}", info.current));
                    self.mtu_err = None;
                    self.ok_toast("MTU 已恢复", "MTU restored");
                }
                Err(error) => self.toast_error(error),
            },
            OpTag::TunPreflight { .. } => match decode_reply::<TunPreflightSnapshot>(result) {
                Ok(snapshot) => {
                    self.tun = Some(snapshot);
                    self.tun_err = None;
                }
                Err(error) => {
                    self.tun_err = Some(error.clone());
                }
            },
            OpTag::WfpRepair => match decode_reply::<WFPRepairResult>(result) {
                Ok(repair) => {
                    let repaired = repair.repaired;
                    self.wfp_result = Some(repair);
                    self.wfp_err = None;
                    if repaired {
                        self.ok_toast("WFP 修复成功", "WFP repaired");
                    } else {
                        self.info_toast("WFP 修复未完成", "WFP repair did not complete");
                    }
                }
                Err(error) => {
                    self.wfp_err = Some(error.clone());
                    self.toast_error(error);
                }
            },
            OpTag::DnsClearCache => {
                self.dns_cache_busy = false;
                match decode_reply::<DNSCacheClearResult>(result) {
                    Ok(cleared) => {
                        let pending = cleared.persistent_pending;
                        self.dns_cache_result = Some(cleared);
                        self.dns_cache_err = None;
                        if pending {
                            self.info_toast(
                                "DNS 缓存已清除；持久缓存将在 TUN 停止后清理",
                                "DNS cache cleared; persistent cache will be removed after TUN stops",
                            );
                        } else {
                            self.ok_toast("DNS 缓存已清除", "DNS cache cleared");
                        }
                    }
                    Err(error) => {
                        self.dns_cache_err = Some(error.clone());
                        self.dns_cache_result = None;
                        self.toast_error(error);
                    }
                }
            }
            OpTag::DnsClearRecords => {
                self.dns_records_ui.clearing = false;
                match decode_reply::<DNSClearRecordsResult>(result) {
                    Ok(cleared) => {
                        self.dns_records_ui.clear_error = None;
                        self.dns_records_ui.snapshot.records.clear();
                        if self.inflight.contains(&LoadKind::DnsRecords) {
                            self.dns_records_ui.discard_next_reply = true;
                        } else {
                            self.load_dns_records(false);
                        }
                        if cleared.cleared_records > 0 {
                            let message = match self.lang {
                                Lang::Zh => {
                                    format!("已清空 {} 条解析记录", cleared.cleared_records)
                                }
                                Lang::En => {
                                    format!("Cleared {} DNS records", cleared.cleared_records)
                                }
                            };
                            self.push_toast(message, ToastKind::Success);
                        } else {
                            self.info_toast("没有可清空的解析记录", "No DNS records to clear");
                        }
                    }
                    Err(error) => {
                        self.dns_records_ui.clear_error = Some(error.clone());
                        self.dns_records_schedule_poll();
                        self.toast_error(error);
                    }
                }
            }
            OpTag::AppearanceUpdate { .. } => {
                match decode_reply::<String>(result) {
                    Ok(payload) => match self.apply_appearance_payload(&payload) {
                        Ok(()) => {
                            self.appearance_err = None;
                            self.ok_toast("外观设置已保存", "Appearance saved");
                        }
                        Err(error) => self.toast_error(error),
                    },
                    Err(error) => self.toast_error(error),
                }
                self.finish_queue_key();
            }
            OpTag::AppearanceImportWallpaper { .. } => match decode_reply::<String>(result) {
                Ok(payload) => match self.apply_appearance_payload(&payload) {
                    Ok(()) => {
                        self.appearance_err = None;
                        self.ok_toast("壁纸已导入", "Wallpaper imported");
                    }
                    Err(error) => self.toast_error(error),
                },
                Err(error) => self.toast_error(error),
            },
            OpTag::UpdaterCheck => {
                let release_raw = result
                    .as_ref()
                    .ok()
                    .and_then(|value| value.get("release").cloned());
                match decode_reply::<UpdateCheckResult>(result) {
                    Ok(check) => {
                        let available = check.available;
                        self.update_result = Some(check);
                        self.update_release_raw = release_raw;
                        self.update_err = None;
                        if available {
                            self.ok_toast("发现新版本", "Update available");
                        } else {
                            self.info_toast("当前已是最新版本", "Already up to date");
                        }
                    }
                    Err(error) => {
                        self.update_err = Some(error.clone());
                        self.toast_error(error);
                    }
                }
            }
            OpTag::UpdaterDownload { .. } => match decode_reply::<String>(result) {
                Ok(path) => {
                    self.update_downloaded_path = Some(path.clone());
                    self.ok_toast("CPUI 安装包已下载", "CPUI installer downloaded");
                    self.push_toast(path, ToastKind::Success);
                }
                Err(error) => self.toast_error(error),
            },
            OpTag::UpdaterLaunchInstaller { .. } => match result {
                Ok(_) => self.ok_toast("正在启动 CPUI 安装程序", "Launching CPUI installer"),
                Err(error) => self.toast_error(describe_error(&error)),
            },
            OpTag::HostOpenDirectory { .. } | OpTag::HostOpenUrl { .. } => match result {
                Ok(_) => self.ok_toast("已打开", "Opened"),
                Err(error) => self.toast_error(describe_error(&error)),
            },
            OpTag::McpStatus => match decode_reply::<MCPStatus>(result) {
                Ok(status) => {
                    self.mcp_status = Some(status);
                    self.mcp_err = None;
                }
                Err(error) => {
                    self.mcp_err = Some(error);
                }
            },
            OpTag::McpEnable { .. } => match decode_reply::<MCPConnection>(result) {
                Ok(connection) => {
                    self.mcp_status = Some(connection.status);
                    self.mcp_token = Some(connection.token);
                    self.mcp_err = None;
                    self.ok_toast("MCP 服务已启用", "MCP server enabled");
                    self.start_op(OpTag::McpPending);
                }
                Err(error) => {
                    self.mcp_err = Some(error.clone());
                    self.toast_error(error);
                }
            },
            OpTag::McpDisable => match result {
                Ok(_) => {
                    if let Some(status) = self.mcp_status.as_mut() {
                        status.enabled = false;
                        status.url.clear();
                    }
                    self.mcp_token = None;
                    self.mcp_pending.clear();
                    self.mcp_pending_loaded = false;
                    self.mcp_pending_err = None;
                    self.ok_toast("MCP 服务已停用", "MCP server disabled");
                    self.start_op(OpTag::McpStatus);
                    self.start_op(OpTag::McpPending);
                }
                Err(error) => {
                    let text = describe_error(&error);
                    self.mcp_err = Some(text.clone());
                    self.toast_error(text);
                }
            },
            OpTag::McpPending => match decode_reply::<MCPPendingSnapshot>(result) {
                Ok(snapshot) => {
                    self.mcp_pending = snapshot.pending;
                    self.mcp_pending_loaded = true;
                    self.mcp_pending_err = None;
                }
                Err(error) => {
                    self.mcp_pending_err = Some(error);
                }
            },
            OpTag::McpDecide { id, allow } => match result {
                Ok(_) => {
                    self.ok_toast(
                        if allow {
                            "已允许 MCP 操作"
                        } else {
                            "已拒绝 MCP 操作"
                        },
                        if allow {
                            "MCP operation approved"
                        } else {
                            "MCP operation denied"
                        },
                    );
                    self.push_toast(format!("{id}: {allow}"), ToastKind::Success);
                    self.start_op(OpTag::McpPending);
                    self.start_op(OpTag::McpStatus);
                }
                Err(error) => {
                    let text = describe_error(&error);
                    self.mcp_pending_err = Some(text.clone());
                    self.toast_error(text);
                    self.start_op(OpTag::McpPending);
                }
            },
        }
    }
}
impl UiApp {
    fn title_bar(&mut self, ui: &mut Ui<'_>) {
        let maximized = ui.window_maximized();
        let lang = self.lang;
        let chrome = design::sidebar_theme(&ui.theme());
        let icon_button = |ui: &mut Ui<'_>, icon: IconName, label: &str, tooltip: &str| -> bool {
            ui.button(label)
                .icon(icon)
                .icon_only()
                .w(design::TITLE_BAR_BUTTON)
                .ghost()
                .tab_stop(false)
                .tooltip(tooltip)
                .aria_label(label)
                .clicked()
        };
        ui.row()
            .w_fill()
            .h(design::TITLE_BAR_HEIGHT)
            .px(12)
            .gap(8)
            .items_center()
            .bg(chrome.surface)
            .drag_window()
            .children(|ui| {
                // Subtle brand mark + product name; the current page name is
                // intentionally left to the page header only.
                ui.row()
                    .w(22)
                    .h(22)
                    .items_center()
                    .justify_center()
                    .rounded(6)
                    .bg(chrome.accent)
                    .children(|ui| {
                        ui.text("L")
                            .font_bold()
                            .text_size(12.0)
                            .text_color(chrome.accent_foreground);
                    });
                ui.text("LinkPilot")
                    .font_semibold()
                    .text_size(13.0)
                    .text_color(chrome.foreground);
                let (status, status_tone, status_color) = if self.connected() {
                    (
                        connected_status_text(lang).to_string(),
                        Tone::Success,
                        chrome.success,
                    )
                } else if self.backend_closed.is_some() {
                    (
                        tr(lang, "后端已退出", "backend exited").to_string(),
                        Tone::Danger,
                        chrome.danger,
                    )
                } else if self.backend_error.is_some() {
                    (
                        tr(lang, "后端不可用", "backend unavailable").to_string(),
                        Tone::Danger,
                        chrome.danger,
                    )
                } else {
                    (
                        tr(lang, "启动中", "starting").to_string(),
                        Tone::Warning,
                        chrome.warning,
                    )
                };
                let _ = status_tone;
                ui.row()
                    .h(22)
                    .px(8)
                    .items_center()
                    .gap(5)
                    .rounded_full()
                    .bg(status_color.alpha(if chrome.is_dark() { 0.16 } else { 0.10 }))
                    .children(|ui| {
                        ui.column().w(6).h(6).rounded_full().bg(status_color);
                        ui.text(status)
                            .text_size(11.0)
                            .font_medium()
                            .text_color(chrome.foreground);
                    });
                ui.spacer();
                if self.mutating > 0 {
                    ui.row()
                        .h(22)
                        .px(8)
                        .items_center()
                        .gap(5)
                        .rounded_full()
                        .bg(chrome.warning.alpha(0.12))
                        .children(|ui| {
                            ui.column().w(6).h(6).rounded_full().bg(chrome.warning);
                            ui.text(tr(lang, "写入中…", "writing…"))
                                .text_size(11.0)
                                .text_color(chrome.foreground);
                        });
                }
                let toggle_label = tr(lang, "切换侧边栏", "Toggle sidebar");
                if icon_button(
                    ui,
                    if self.compact_nav {
                        IconName::Sidebar
                    } else {
                        IconName::SidebarCollapsed
                    },
                    toggle_label,
                    toggle_label,
                ) {
                    self.compact_nav = !self.compact_nav;
                }
                let refresh_label = tr(lang, "刷新", "Refresh");
                if icon_button(ui, IconName::Refresh, refresh_label, refresh_label) {
                    self.refresh_all();
                    self.load_page(self.page);
                }
                if ui
                    .button(if lang == Lang::Zh { "EN" } else { "中" })
                    .ghost()
                    .tab_stop(false)
                    .tooltip(tr(lang, "切换语言", "Switch language"))
                    .aria_label(tr(lang, "切换语言", "Switch language"))
                    .clicked()
                {
                    self.lang = lang.toggle();
                    self.lang_user_set = true;
                }
                let theme_icon = if self.dark {
                    IconName::Sun
                } else {
                    IconName::Moon
                };
                let theme_label = tr(lang, "切换明暗主题", "Toggle light/dark");
                if icon_button(ui, theme_icon, theme_label, theme_label) {
                    self.dark = !self.dark;
                }
                // A short vertical hairline separates the page toolbar from
                // the window controls instead of a full-width rule.
                ui.column()
                    .w(1)
                    .h(18)
                    .rounded_full()
                    .bg(design::chrome_hairline(&chrome));
                let minimize_label = tr(lang, "最小化", "Minimize");
                if icon_button(ui, IconName::Minus, minimize_label, minimize_label) {
                    ui.minimize_window();
                }
                let max_label = if maximized {
                    tr(lang, "还原", "Restore")
                } else {
                    tr(lang, "最大化", "Maximize")
                };
                let max_button = ui
                    .button(max_label)
                    .icon(if maximized {
                        IconName::WindowRestore
                    } else {
                        IconName::WindowMaximize
                    })
                    .icon_only()
                    .w(design::TITLE_BAR_BUTTON)
                    .ghost()
                    .tab_stop(false)
                    .maximize_button()
                    .tooltip(max_label)
                    .aria_label(max_label);
                if max_button.clicked() {
                    ui.set_window_maximized(!maximized);
                }
                let close_label = tr(lang, "关闭", "Close");
                if icon_button(ui, IconName::Close, close_label, close_label) {
                    self.hide_pending = false;
                    ui.request_close();
                }
            });
    }

    fn sidebar(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let width = if self.compact_nav {
            design::SIDEBAR_COMPACT_WIDTH
        } else {
            design::SIDEBAR_WIDTH
        };
        let mut target = self.page;
        let chrome = design::sidebar_theme(&ui.theme());
        ui.with_theme(chrome, |ui| {
            ui.column()
                .w(width)
                .h_fill()
                .p(design::SIDEBAR_PADDING)
                .gap(2)
                .bg_surface()
                .children(|ui| {
                    if self.compact_nav {
                        let t = ui.theme();
                        for page in Page::ALL {
                            let selected = page == self.page;
                            ui.container(
                                Style::column()
                                    .w_fill()
                                    .items_center()
                                    .rounded(t.radius_sm)
                                    .bg(if selected {
                                        t.accent
                                            .mix(t.surface, if t.is_dark() { 0.72 } else { 0.84 })
                                    } else {
                                        Color::hex(0).alpha(0.0)
                                    }),
                            )
                            .children(|ui| {
                                let button = ui
                                    .button("")
                                    .icon(page.icon())
                                    .icon_only()
                                    .ghost()
                                    .w_fill()
                                    .tab_stop(true)
                                    .tooltip(page.nav_label(lang))
                                    .aria_label(page.nav_label(lang));
                                if button.clicked() && target != page {
                                    target = page;
                                }
                            });
                        }
                    } else {
                        ui.sidebar_label(tr(lang, "工作台", "Workspace"));
                        for page in [
                            Page::Overview,
                            Page::Connections,
                            Page::Blocked,
                            Page::Routing,
                            Page::RuleSets,
                        ] {
                            let item = ui
                                .sidebar_item(&mut target, page, page.label(lang))
                                .icon(page.icon());
                            if page == Page::Blocked {
                                if let Some(snapshot) = &self.blocked {
                                    if !snapshot.entries.is_empty() {
                                        item.badge(snapshot.entries.len());
                                    }
                                }
                            }
                        }
                        ui.sidebar_label(tr(lang, "网络与工具", "Network & Tools"));
                        for page in [
                            Page::Dns,
                            Page::Diagnostics,
                            Page::Health,
                            Page::Mtu,
                            Page::Mcp,
                        ] {
                            ui.sidebar_item(&mut target, page, page.nav_label(lang))
                                .icon(page.icon());
                        }
                        ui.sidebar_label(tr(lang, "应用", "Application"));
                        for page in [Page::Settings, Page::Appearance, Page::About] {
                            ui.sidebar_item(&mut target, page, page.label(lang))
                                .icon(page.icon());
                        }
                    }
                    ui.spacer();
                    ui.separator();
                    if self.compact_nav {
                        let t = ui.theme();
                        ui.row()
                            .w_fill()
                            .h(30)
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .bg(t
                                .accent
                                .mix(t.surface, if t.is_dark() { 0.72 } else { 0.84 }))
                            .children(|ui| {
                                ui.text("L").font_bold().text_color(t.accent);
                            });
                    } else {
                        let phase = self.engine_phase().to_string();
                        let t = ui.theme();
                        let (phase_color, phase_tone) = if phase == "running" {
                            (t.success, Tone::Success)
                        } else if phase == "starting" || phase == "stopping" {
                            (t.warning, Tone::Warning)
                        } else {
                            (t.muted_foreground, Tone::Neutral)
                        };
                        ui.column().w_fill().p(8).gap(3).children(|ui| {
                            ui.row().w_fill().items_center().gap(6).children(|ui| {
                                design::status_dot(ui, phase_tone);
                                ui.text(format!("{}: {phase}", tr(lang, "引擎", "Engine")))
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(phase_color)
                                    .truncate();
                            });
                            if let Some(handshake) = &self.handshake {
                                ui.text(format!("PID {}", handshake.pid))
                                    .text_sm()
                                    .mono()
                                    .muted();
                            } else {
                                ui.text(tr(lang, "等待后端…", "Waiting for backend…"))
                                    .text_sm()
                                    .muted();
                            }
                        });
                    }
                });
        });
        if target != self.page {
            match self.page {
                Page::Overview => self.overview_on_page_leave(),
                Page::Connections => self.connections_on_page_leave(),
                Page::Dns => self.dns_records_on_page_leave(),
                _ => {}
            }
            self.page = target;
            self.last_loaded_page = None;
        }
    }

    fn page_banner(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        if let Some(error) = self.backend_error.clone() {
            design::notice(
                ui,
                Tone::Danger,
                Some(tr(lang, "无法启动后端", "Backend failed to start")),
                &error,
            );
            if let Some(searched) = &self.backend_not_found {
                design::notice(
                    ui,
                    Tone::Warning,
                    Some(tr(lang, "缺少后端可执行文件", "Backend executable missing")),
                    &backend_not_found_hint(lang, searched),
                );
            }
            if ui.button(tr(lang, "重试连接", "Retry")).primary().clicked() {
                if let Some(waker) = self.waker.clone() {
                    self.reset_backend_state();
                    self.spawn_backend(waker);
                } else {
                    self.restart_backend();
                }
            }
            return;
        }
        if let Some(closed) = self.backend_closed.clone() {
            design::notice(
                ui,
                Tone::Danger,
                Some(tr(lang, "后端连接已断开", "Backend connection closed")),
                &closed,
            );
            if ui
                .button(tr(lang, "重新启动后端", "Restart backend"))
                .primary()
                .clicked()
            {
                self.restart_backend();
            }
            return;
        }
        if !self.connected() {
            ui.row().w_fill().gap(8).items_center().p(4).children(|ui| {
                ui.spinner();
                ui.text(tr(lang, "正在连接后端…", "Connecting to backend…"))
                    .text_sm()
                    .muted();
            });
            return;
        }
        if let Some(error) = self.instance_error.clone() {
            design::notice(
                ui,
                Tone::Warning,
                Some(tr(lang, "单实例初始化失败", "Single-instance setup failed")),
                &error,
            );
        }
        if let Some(error) = self.last_error.clone() {
            design::notice(
                ui,
                Tone::Warning,
                Some(tr(lang, "最近一次错误", "Last error")),
                &error,
            );
        }
    }

    fn render_toasts(&mut self, ui: &mut Ui<'_>) {
        if self.toasts.is_empty() {
            return;
        }
        ui.set_toast_position(cpui::ToastPosition::BottomRight);
        let toasts = std::mem::take(&mut self.toasts);
        for (index, (message, kind)) in toasts.into_iter().enumerate().rev() {
            let toast = ui
                .toast(message.clone())
                .key(("linkpilot-toast", index, message))
                .duration(Duration::from_millis(4200));
            match kind {
                ToastKind::Success => {
                    toast.success();
                }
                ToastKind::Warning => {
                    toast.warning();
                }
                ToastKind::Error => {
                    toast.danger();
                }
            }
        }
    }
}

impl App for UiApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.poll_messages();
        let visual = self.current_appearance_visual();
        let dark = visual.effective_dark(self.dark);
        let plan = DwmPlan::new(visual.material, dark, visual.accent_rgb);
        let plan_key = plan.key();
        if self.applied_dwm_key.as_deref() != Some(plan_key.as_str()) {
            let report = dwm::apply(ui, &plan);
            self.dwm_report = Some(report);
            self.applied_dwm_key = Some(plan_key);
        }
        dwm::enforce_borderless(ui);
        let effective_material = self
            .dwm_report
            .as_ref()
            .map(|report| report.effective)
            .unwrap_or(visual.material);
        let wallpaper_active = visual.has_wallpaper_layer();
        let theme_key = format!(
            "{:?}|{}|{}|{}",
            visual,
            dark,
            effective_material.as_str(),
            wallpaper_active
        );
        if self.applied_theme_key.as_deref() != Some(theme_key.as_str()) {
            ui.set_appearance(if dark {
                Appearance::Dark
            } else {
                Appearance::Light
            });
            ui.set_theme(appearance::build_theme(
                &visual,
                dark,
                effective_material,
                wallpaper_active,
            ));
            self.applied_theme_key = Some(theme_key);
        }
        let (win_w, win_h) = ui.window_size();
        let scale_factor = ui.scale_factor();
        if wallpaper_active {
            let mut render_w = ((win_w.max(1.0) * scale_factor).round() as u32).max(1);
            let mut render_h = ((win_h.max(1.0) * scale_factor).round() as u32).max(1);
            let cap = (2560.0 / render_w as f32)
                .min(1600.0 / render_h as f32)
                .min(1.0);
            if cap < 1.0 {
                render_w = ((render_w as f32 * cap).round() as u32).max(1);
                render_h = ((render_h as f32 * cap).round() as u32).max(1);
            }
            let bg_key = visual.background_key(render_w, render_h, dark, effective_material);
            if self.background_cache_key.as_deref() != Some(bg_key.as_str()) {
                self.background_cache_key = Some(bg_key);
                match self.render_wallpaper_bitmap(&visual, render_w, render_h, dark, scale_factor)
                {
                    Ok((bitmap, notice)) => {
                        self.background_bitmap = Some(bitmap);
                        self.background_notice = notice;
                    }
                    Err(error) => {
                        self.background_bitmap = None;
                        self.background_notice = Some(error);
                    }
                }
            }
        } else if self.background_cache_key.is_some() {
            self.background_cache_key = None;
            self.background_bitmap = None;
            self.background_notice = None;
        }
        if self.applied_lang != Some(self.lang) {
            ui.set_locale(if self.lang == Lang::Zh {
                Locale::zh_cn()
            } else {
                Locale::en()
            });
            self.applied_lang = Some(self.lang);
        }
        if self.connected() && self.last_loaded_page != Some(self.page) {
            if self.last_loaded_page == Some(Page::Connections) && self.page != Page::Connections {
                self.connections_on_page_leave();
            }
            if self.last_loaded_page == Some(Page::Dns) && self.page != Page::Dns {
                self.dns_records_on_page_leave();
            }
            if self.last_loaded_page == Some(Page::Overview) && self.page != Page::Overview {
                self.overview_on_page_leave();
            }
            self.last_loaded_page = Some(self.page);
            let page = self.page;
            self.load_page(page);
        }
        let wallpaper_bitmap = if wallpaper_active {
            self.background_bitmap.take()
        } else {
            None
        };
        let root_bg = if wallpaper_bitmap.is_some() {
            ui.theme().background.alpha(0.0)
        } else {
            ui.theme().background
        };
        let hairline = design::chrome_hairline(&ui.theme());
        ui.stack().fill().bg(root_bg).children(|ui| {
            if let Some(bitmap) = &wallpaper_bitmap {
                ui.image(bitmap)
                    .alt("LinkPilot wallpaper")
                    .size(win_w, win_h);
            }
            ui.column().size(win_w, win_h).children(|ui| {
                self.title_bar(ui);
                ui.column().w_fill().h(1.0).bg(hairline);
                ui.row().fill().children(|ui| {
                    self.sidebar(ui);
                    ui.column().w(1.0).h_fill().bg(hairline);
                    ui.column().fill().w_fill().children(|ui| {
                        ui.scroll()
                            .fill()
                            .p(design::CONTENT_PADDING)
                            .gap(design::CONTENT_GAP)
                            .children(|ui| {
                                ui.column()
                                    .w_fill()
                                    .gap(design::CONTENT_GAP)
                                    .children(|ui| {
                                        self.page_banner(ui);
                                        self.render_page(ui);
                                    });
                            });
                    });
                });
            });
        });
        if wallpaper_active {
            self.background_bitmap = wallpaper_bitmap;
        }
        self.render_toasts(ui);
    }

    fn update(&mut self, app: &mut AppControl<'_>) {
        if !self.started {
            self.started = true;
            self.waker = Some(app.waker());
            let waker = app.waker();
            self.spawn_backend(waker);
        }
        if let Some(instance) = &self.instance {
            let pending = instance.activations().count();
            if pending > 0 {
                self.last_loaded_page = None;
            }
            if (pending > 0 || self.hide_pending) && app.windows().contains(&Window::MAIN) {
                self.hide_pending = false;
                app.show_window(Window::MAIN);
                app.focus_window(Window::MAIN);
            }
        }
        if !self.tray_tried {
            self.tray_tried = true;
            if let Some(icon) = tray_icon() {
                match Tray::new(APP_ID, &icon) {
                    Ok(tray) => {
                        tray.wake_with(app.waker());
                        tray.set_tooltip("LinkPilot");
                        tray.set_menu(&self.tray_menu());
                        self.tray_menu_sig = self.tray_signature();
                        self.tray = Some(tray);
                    }
                    Err(error) => {
                        self.tray_error = Some(format!("{error}"));
                    }
                }
            } else {
                self.tray_error = Some("tray icon could not be generated".into());
            }
        }
        if self.tray.is_some() && app.is_window_visible(Window::MAIN) {
            let signature = self.tray_signature();
            if signature != self.tray_menu_sig {
                self.tray_menu_sig = signature;
                if let Some(tray) = &self.tray {
                    tray.set_menu(&self.tray_menu());
                }
            }
        }
        let events: Vec<TrayEvent> = match &self.tray {
            Some(tray) => tray.events().collect(),
            None => Vec::new(),
        };
        let mut quit_now = false;
        for event in events {
            match event {
                TrayEvent::Clicked => {
                    app.show_window(Window::MAIN);
                    app.focus_window(Window::MAIN);
                }
                TrayEvent::Menu(id) => match id.as_str() {
                    "show" => {
                        app.show_window(Window::MAIN);
                        app.focus_window(Window::MAIN);
                    }
                    "start" => {
                        let mode = self
                            .engine
                            .as_ref()
                            .map(|engine| engine.mode.clone())
                            .filter(|mode| !mode.is_empty());
                        self.start_op(OpTag::EngineStart { mode });
                    }
                    "stop" => self.start_op(OpTag::EngineStop),
                    "quit" => {
                        quit_now = true;
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        if quit_now {
            self.quitting = true;
            self.shutdown_backend_sync();
            app.quit();
            return;
        }
        if self.hide_pending {
            self.hide_pending = false;
            app.hide_window(Window::MAIN);
        }
        if app.windows().is_empty() {
            app.quit();
        }
    }

    fn close_requested(&mut self, window: Window) -> bool {
        if self.quitting || window != Window::MAIN {
            return true;
        }
        let close_to_tray = self
            .settings
            .as_ref()
            .map(|snapshot| snapshot.settings.close_to_tray)
            .unwrap_or(false);
        if close_to_tray && self.tray.is_some() {
            self.hide_pending = true;
            return false;
        }
        true
    }
}

impl UiApp {
    fn tray_menu(&self) -> TrayMenu {
        let lang = self.lang;
        let ready = self.connected();
        let busy = self.engine_busy.is_some();
        let phase = self.engine_phase();
        TrayMenu::new()
            .item(TrayItem::new(
                "show",
                tr(lang, "显示 LinkPilot", "Show LinkPilot"),
            ))
            .separator()
            .item(
                TrayItem::new("start", tr(lang, "启动引擎", "Start engine"))
                    .disabled(!ready || busy || phase == "running"),
            )
            .item(
                TrayItem::new("stop", tr(lang, "停止引擎", "Stop engine"))
                    .disabled(!ready || busy || phase != "running"),
            )
            .separator()
            .item(TrayItem::new("quit", tr(lang, "退出", "Quit")))
    }

    fn tray_signature(&self) -> u8 {
        let zh = u8::from(self.lang == Lang::Zh);
        let ready = u8::from(self.connected());
        let running = u8::from(self.engine_phase() == "running");
        let busy = u8::from(self.engine_busy.is_some());
        zh | (ready << 1) | (running << 2) | (busy << 3)
    }

    fn engine_phase(&self) -> &str {
        self.engine
            .as_ref()
            .map(|engine| engine.phase.as_str())
            .or_else(|| self.tray_status.as_ref().map(|tray| tray.phase.as_str()))
            .unwrap_or_default()
    }
}

impl Drop for UiApp {
    fn drop(&mut self) {
        self.shutdown_backend_sync();
    }
}

fn main() -> Result<(), cpui::Error> {
    let silent = std::env::args().any(|arg| arg == "--silent");
    let (instance, instance_error) = match SingleInstance::acquire(APP_ID) {
        Ok(Acquired::Held(instance)) => (Some(instance), None),
        Ok(Acquired::Forwarded) => return Ok(()),
        Err(error) => (None, Some(format!("{error}"))),
    };
    let mut options = Options::new("LinkPilot")
        .size(1280, 820)
        .min_size(940, 620)
        .centered()
        .decorations(false)
        .transparent(true)
        .visible(!silent)
        .themes(light_theme(), dark_theme())
        .app_id(APP_ID);
    if let Some(icon) = tray_icon() {
        options = options.icon(icon);
    }
    cpui::run(options, UiApp::new(instance, instance_error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::validate_routing_draft;

    fn settings_with(update: impl FnOnce(&mut AppSettings)) -> AppSettings {
        let mut settings = AppSettings::default();
        update(&mut settings);
        settings
    }

    fn normalize_source_newlines(source: &str) -> String {
        source.replace("\r\n", "\n")
    }

    #[test]
    fn settings_dirty_fields_detects_changes_and_normalizes_lists() {
        let base = settings_with(|s| {
            s.socks_port = 7890;
            s.dns_servers = Some(vec!["1.1.1.1".into(), " ".into()]);
        });
        let same = settings_with(|s| {
            s.socks_port = 7890;
            s.dns_servers = Some(vec![" 1.1.1.1 ".into(), "".into()]);
        });
        assert!(settings_dirty_fields(&base, &same).is_empty());
        let changed = settings_with(|s| {
            s.socks_port = 7891;
            s.dns_servers = Some(vec!["8.8.8.8".into()]);
            s.close_to_tray = true;
        });
        let dirty = settings_dirty_fields(&base, &changed);
        assert!(dirty.contains(&"socks_port"));
        assert!(dirty.contains(&"dns_servers"));
        assert!(dirty.contains(&"close_to_tray"));
        assert!(!dirty.contains(&"http_port"));
    }

    #[test]
    fn copy_settings_field_merges_non_dirty_values() {
        let source = settings_with(|s| {
            s.socks_port = 1080;
            s.close_to_tray = true;
        });
        let mut draft = settings_with(|s| {
            s.socks_port = 7890;
            s.close_to_tray = false;
        });
        copy_settings_field(&mut draft, &source, "close_to_tray");
        assert_eq!(draft.socks_port, 7890);
        assert!(draft.close_to_tray);
    }

    #[test]
    fn appearance_form_preserves_unknown_keys_and_local_url() {
        let base = json!({
            "presetId": "fluent-solid",
            "material": "solid",
            "accentPreset": "cyan",
            "backgroundSource": "local",
            "localBackgroundUrl": "data:image/png;base64,abc",
            "customVendorKey": {"keep": true}
        });
        let (preset, material, panel, accent, custom, background) =
            appearance_form_from_base(&base);
        assert_eq!(preset, "fluent-solid");
        assert_eq!(material, "solid");
        assert_eq!(panel, "blur");
        assert_eq!(accent, "cyan");
        assert_eq!(custom, "#1677D2");
        assert_eq!(background, "local");
        let updated = apply_appearance_form_to_base(
            &base,
            "windows-mica",
            "mica",
            "blur",
            "orange",
            "#112233",
            "system",
        );
        assert_eq!(updated["presetId"], "windows-mica");
        assert_eq!(updated["customVendorKey"]["keep"], true);
        assert!(updated.get("localBackgroundUrl").is_none());
        assert!(updated.get("localBackgroundPath").is_none());
        assert!(updated.get("localBackgroundMime").is_none());
        let local = apply_appearance_form_to_base(
            &base,
            "windows-mica",
            "mica",
            "blur",
            "orange",
            "#112233",
            "local",
        );
        assert_eq!(local["localBackgroundUrl"], "data:image/png;base64,abc");
    }

    #[test]
    fn appearance_payload_accepts_wrapped_and_raw_objects() {
        let mut app = UiApp::new(None, None);
        app.apply_appearance_payload(r#"{"version":2,"settings":{"presetId":"pure-performance"},"background_file":"bg.png"}"#)
            .unwrap();
        assert_eq!(app.appearance_preset, "pure-performance");
        assert_eq!(app.appearance.as_ref().unwrap().version, 2);
        assert_eq!(
            app.appearance.as_ref().unwrap().background_file.as_deref(),
            Some("bg.png")
        );
        app.apply_appearance_payload(r#"{"presetId":"windows-mica","accentPreset":"purple"}"#)
            .unwrap();
        assert_eq!(app.appearance_preset, "windows-mica");
        assert_eq!(app.appearance_accent, "purple");
        assert!(app.apply_appearance_payload("{bad json").is_err());
    }

    #[test]
    fn appearance_payload_updates_visual_and_clears_render_caches() {
        let mut app = UiApp::new(None, None);
        app.applied_theme_key = Some("old-theme".into());
        app.applied_dwm_key = Some("old-dwm".into());
        app.dwm_report = Some(DwmApplyReport::noop(
            dwm::WindowMaterial::Opaque,
            "test",
            "cached",
        ));
        app.background_cache_key = Some("old-wallpaper".into());
        app.background_bitmap = Some(Bitmap::from_rgba(1, 1, vec![1, 2, 3, 255]).unwrap());
        app.background_notice = Some("old notice".into());

        app.apply_appearance_payload(
            r##"{
                "version": 3,
                "settings": {
                    "presetId": "windows-mica",
                    "mode": "dark",
                    "material": "acrylic",
                    "panelMaterial": "blur",
                    "panelOpacity": 88,
                    "panelBlur": 16,
                    "accentPreset": "custom",
                    "customAccent": "#336699",
                    "backgroundSource": "local"
                },
                "background_file": "background-abc.png",
                "background_sha256": "abc"
            }"##,
        )
        .unwrap();
        assert!(app.applied_theme_key.is_none());
        assert!(app.applied_dwm_key.is_none());
        assert!(app.dwm_report.is_none());
        assert!(app.background_cache_key.is_none());
        assert!(app.background_bitmap.is_none());
        assert!(app.background_notice.is_none());

        let visual = app.current_appearance_visual();
        assert!(visual.effective_dark(false));
        assert_eq!(visual.material.as_str(), "acrylic");
        assert_eq!(visual.accent_rgb, 0x336699);
        assert!((visual.panel_opacity - 0.88).abs() < 1e-5);
        assert_eq!(visual.panel_blur, 16.0);
        assert!(visual.has_wallpaper_layer());
        assert_eq!(visual.wallpaper_sha.as_deref(), Some("abc"));
        let theme = crate::appearance::build_theme(
            &visual,
            true,
            dwm::WindowMaterial::Acrylic,
            visual.has_wallpaper_layer(),
        );
        assert_eq!(theme.accent, cpui::Color::hex(0x336699));
        assert!((theme.surface.a - 0.88).abs() < 1e-5);
        // Wallpaper layer keeps the root opaque; DWM only shows through behind it.
        assert!(theme.background.a > 0.99);

        let key = visual.background_key(800, 600, true, dwm::WindowMaterial::Acrylic);
        let same = app.current_appearance_visual();
        assert_eq!(
            key,
            same.background_key(800, 600, true, dwm::WindowMaterial::Acrylic)
        );
        assert_ne!(
            key,
            visual.background_key(800, 600, true, dwm::WindowMaterial::Opaque)
        );
        assert_ne!(
            key,
            visual.background_key(800, 600, true, dwm::WindowMaterial::Mica)
        );
    }

    #[test]
    fn wallpaper_render_decodes_stored_png_and_keeps_unsupported_fallbacks_visible() {
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAAXNSR0IArs4c6QAAAARnQU1BAACxjwv8YQUAAAAJcEhZcwAADsMAAA7DAcdvqGQAAAALSURBVBhXY2AAAgAABQABqtXIUQAAAABJRU5ErkJggg==";
        let root = std::env::temp_dir().join(format!(
            "linkpilot-ui-wallpaper-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let png_path = root.join("wall.png");
        std::fs::write(&png_path, base64_decode(png).unwrap()).unwrap();
        let jpeg_path = root.join("wall.jpg");
        std::fs::write(&jpeg_path, [0xff, 0xd8, 0xff, 0xe0, 0, 0]).unwrap();

        let mut app = UiApp::new(None, None);
        app.appearance_base = json!({
            "backgroundSource": "local",
            "localBackgroundPath": png_path.to_string_lossy(),
            "backgroundOverlay": 0,
            "backgroundBlur": 0,
            "backgroundBrightness": 100,
            "backgroundSaturation": 100,
            "backgroundContrast": 100
        });
        let visual = app.current_appearance_visual();
        assert!(visual.has_wallpaper_layer());
        let (bitmap, notice) = app
            .render_wallpaper_bitmap(&visual, 8, 8, false, 1.0)
            .unwrap();
        assert_eq!(bitmap.size(), (8, 8));
        assert!(notice.is_none());
        assert!(bitmap
            .rgba()
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| pixel[3] == 255));
        let preview = appearance_preview_bitmap(&app.appearance_base).expect("png preview");
        assert_eq!(preview.size(), (1, 1));

        app.appearance_base = json!({
            "backgroundSource": "local",
            "localBackgroundPath": jpeg_path.to_string_lossy()
        });
        assert!(appearance_preview_bitmap(&app.appearance_base).is_none());
        let visual = app.current_appearance_visual();
        let (bitmap, notice) = app
            .render_wallpaper_bitmap(&visual, 8, 8, false, 1.0)
            .unwrap();
        assert_eq!(bitmap.size(), (8, 8));
        let notice = notice.expect("jpeg notice");
        assert!(notice.contains("JPEG"));
        assert!(notice.contains("fallback"));

        let missing = root.join("missing.png");
        app.appearance_base = json!({
            "backgroundSource": "local",
            "localBackgroundPath": missing.to_string_lossy()
        });
        let visual = app.current_appearance_visual();
        let (_, notice) = app
            .render_wallpaper_bitmap(&visual, 8, 8, false, 1.0)
            .unwrap();
        assert!(notice.expect("missing notice").contains("missing"));

        // Data URL path (before the backend has persisted the upload).
        app.appearance_base = json!({
            "backgroundSource": "local",
            "localBackgroundUrl": format!("data:image/png;base64,{png}")
        });
        assert!(appearance_preview_bitmap(&app.appearance_base).is_some());
        let visual = app.current_appearance_visual();
        let (bitmap, notice) = app
            .render_wallpaper_bitmap(&visual, 6, 4, true, 1.0)
            .unwrap();
        assert_eq!(bitmap.size(), (6, 4));
        assert!(notice.is_none());

        app.appearance_base = json!({
            "backgroundSource": "local",
            "localBackgroundUrl": "data:image/jpeg;base64,/9j/4AAQ"
        });
        assert!(appearance_preview_bitmap(&app.appearance_base).is_none());
        let visual = app.current_appearance_visual();
        let (_, notice) = app
            .render_wallpaper_bitmap(&visual, 6, 4, false, 1.0)
            .unwrap();
        assert!(notice.expect("jpeg data URL notice").contains("JPEG"));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn queue_serializes_same_key_and_separate_keys() {
        let mut queue = WriteQueue::new();
        assert_eq!(queue.submit("settings"), Some("settings".to_string()));
        assert_eq!(queue.submit("settings"), None);
        assert_eq!(queue.submit("routing"), None);
        assert_eq!(queue.complete().as_deref(), Some("settings"));
        assert_eq!(queue.complete().as_deref(), Some("routing"));
        assert_eq!(queue.complete(), None);
    }

    #[test]
    fn blocked_and_routing_filters_are_case_insensitive() {
        assert!(contains_ignore_case("Example.COM", "example"));
        assert!(!contains_ignore_case("example.com", "other"));
        assert_eq!(
            parse_csv(" 1.1.1.1, 8.8.8.8; 9.9.9.9 \n"),
            vec![
                "1.1.1.1".to_string(),
                "8.8.8.8".to_string(),
                "9.9.9.9".to_string()
            ]
        );
    }

    #[test]
    fn domain_and_rule_validation_helpers() {
        assert_eq!(
            validate_domain_input(" Example.COM. ").unwrap(),
            "example.com"
        );
        assert!(validate_domain_input("").is_err());
        assert!(validate_domain_input("https://example.com").is_err());
        assert!(validate_domain_input("bad domain").is_err());
        assert!(validate_routing_draft("domain", "example.com", "direct").is_ok());
        assert!(validate_routing_draft("ip", "1.1.1.1/24", "direct").is_ok());
        assert!(validate_routing_draft("process", "", "direct").is_err());
        assert!(validate_routing_draft("domain", "a b", "direct").is_err());
        assert!(validate_routing_draft("domain", "example.com", "").is_err());
    }

    #[test]
    fn mcp_status_updates_form_state() {
        let mut app = UiApp::new(None, None);
        app.mcp_status = Some(MCPStatus {
            enabled: true,
            url: "http://127.0.0.1:17653/mcp".into(),
            read_only: false,
        });
        app.mcp_token = Some("secret".into());
        app.mcp_pending = vec![MCPPendingApproval {
            id: "pending-1".into(),
            tool: "set_rule".into(),
            arguments: "{\"value\":\"game.exe\"}".into(),
            description: "add rule".into(),
            at: "2026-12-20T10:11:12Z".into(),
        }];
        assert!(app.mcp_status.as_ref().unwrap().enabled);
        assert_eq!(app.mcp_token.as_deref(), Some("secret"));
        assert_eq!(app.mcp_pending[0].tool, "set_rule");
    }

    #[test]
    fn appearance_visual_cache_reuses_and_invalidates() {
        let mut app = UiApp::new(None, None);
        app.appearance_base = json!({
            "accentPreset": "cyan",
            "radius": 12,
            "material": "solid"
        });
        let first = app.current_appearance_visual();
        let second = app.current_appearance_visual();
        assert!(Rc::ptr_eq(&first, &second));
        assert_eq!(first.accent_rgb, 0x087E8B);
        assert_eq!(first.radius, 12.0);

        app.appearance_base["accentPreset"] = json!("green");
        let third = app.current_appearance_visual();
        assert!(!Rc::ptr_eq(&second, &third));
        assert_eq!(third.accent_rgb, 0x2E7D59);
        assert_eq!(
            app.appearance_visual_cache.as_ref().unwrap().0,
            app.appearance_base
        );

        app.apply_appearance_payload(
            r#"{"version":3,"settings":{"accentPreset":"purple"},"background_sha256":"sha"}"#,
        )
        .unwrap();
        let fourth = app.current_appearance_visual();
        assert!(!Rc::ptr_eq(&third, &fourth));
        assert_eq!(fourth.accent_rgb, 0x7455C3);
        assert_eq!(fourth.wallpaper_sha.as_deref(), Some("sha"));
    }

    #[test]
    fn dns_page_is_wired_into_sidebar_and_navigation() {
        let main = normalize_source_newlines(include_str!("main.rs"));
        assert!(
            main.contains("Page::Dns => {\n                self.start_load(LoadKind::Settings);")
        );
        let sidebar = main
            .split("fn sidebar(&mut self")
            .nth(1)
            .expect("sidebar exists")
            .split("fn page_banner")
            .next()
            .expect("sidebar ends");
        assert!(sidebar.contains("Page::Dns,"));
        let pages = normalize_source_newlines(include_str!("pages.rs"));
        assert!(pages.contains("Page::Dns => self.page_dns(ui)"));
    }

    #[test]
    fn sidebar_restores_grouped_page_navigation() {
        let main = normalize_source_newlines(include_str!("main.rs"));
        let sidebar = main
            .split("fn sidebar(&mut self")
            .nth(1)
            .expect("sidebar exists")
            .split("fn page_banner")
            .next()
            .expect("sidebar ends");
        for page in [
            "Page::Overview,",
            "Page::Connections,",
            "Page::Blocked,",
            "Page::Routing,",
            "Page::RuleSets,",
            "Page::Dns,",
            "Page::Diagnostics,",
            "Page::Health,",
            "Page::Mtu,",
            "Page::Mcp,",
            "Page::Settings,",
            "Page::Appearance,",
            "Page::About",
        ] {
            assert!(sidebar.contains(page), "sidebar lost {page}");
        }
        let workspace = sidebar
            .find("ui.sidebar_label(tr(lang, \"工作台\", \"Workspace\"))")
            .expect("Workspace group label restored");
        let network = sidebar
            .find("ui.sidebar_label(tr(lang, \"网络与工具\", \"Network & Tools\"))")
            .expect("Network & Tools group label restored");
        let application = sidebar
            .find("ui.sidebar_label(tr(lang, \"应用\", \"Application\"))")
            .expect("Application group label restored");
        assert!(workspace < network && network < application);
        let workspace_pages = sidebar
            .split("tr(lang, \"工作台\", \"Workspace\")")
            .nth(1)
            .expect("workspace group exists")
            .split("tr(lang, \"网络与工具\", \"Network & Tools\")")
            .next()
            .expect("network group follows workspace");
        for page in [
            "Page::Overview,",
            "Page::Connections,",
            "Page::Blocked,",
            "Page::Routing,",
            "Page::RuleSets,",
        ] {
            assert!(
                workspace_pages.contains(page),
                "workspace group lost {page}"
            );
        }
        let network_pages = sidebar
            .split("tr(lang, \"网络与工具\", \"Network & Tools\")")
            .nth(1)
            .expect("network group exists")
            .split("tr(lang, \"应用\", \"Application\")")
            .next()
            .expect("application group follows network");
        for page in [
            "Page::Dns,",
            "Page::Diagnostics,",
            "Page::Health,",
            "Page::Mtu,",
            "Page::Mcp,",
        ] {
            assert!(network_pages.contains(page), "network group lost {page}");
        }
        let application_pages = sidebar
            .split("tr(lang, \"应用\", \"Application\")")
            .nth(1)
            .expect("application group exists")
            .split("ui.spacer()")
            .next()
            .expect("sidebar footer follows application group");
        for page in ["Page::Settings,", "Page::Appearance,", "Page::About"] {
            assert!(
                application_pages.contains(page),
                "application group lost {page}"
            );
        }
    }

    #[test]
    fn source_guard_normalization_accepts_crlf_checkout() {
        let crlf = "Page::Dns => {\r\n                self.start_load(LoadKind::Settings);";
        assert!(
            !crlf.contains("Page::Dns => {\n                self.start_load(LoadKind::Settings);")
        );
        assert!(normalize_source_newlines(crlf)
            .contains("Page::Dns => {\n                self.start_load(LoadKind::Settings);"));
    }

    #[test]
    fn dns_cache_state_handles_result_error_and_reset() {
        let mut app = UiApp::new(None, None);
        app.dns_cache_busy = true;
        app.dns_domain_rule_domain = "example.com".into();
        app.dns_domain_rule_server = "1.1.1.1".into();
        app.dns_domain_rule_err = Some("old".into());
        app.handle_done(
            OpTag::DnsClearCache,
            Ok(json!({
                "memory_cleared": 4,
                "persistent_cleared": false,
                "persistent_pending": true,
                "tun_running": true
            })),
        );
        assert!(!app.dns_cache_busy);
        assert!(app.dns_cache_err.is_none());
        let result = app.dns_cache_result.clone().expect("cache result");
        assert_eq!(result.memory_cleared, 4);
        assert!(result.persistent_pending);
        assert!(!app.toasts.is_empty());

        app.dns_cache_busy = true;
        app.handle_done(OpTag::DnsClearCache, Err(IpcError::Protocol("boom".into())));
        assert!(!app.dns_cache_busy);
        assert!(app.dns_cache_result.is_none());
        assert!(app
            .dns_cache_err
            .as_deref()
            .is_some_and(|error| error.contains("boom")));

        app.reset_backend_state();
        assert!(app.dns_cache_result.is_none());
        assert!(app.dns_cache_err.is_none());
        assert!(!app.dns_cache_busy);
        assert!(app.dns_domain_rule_domain.is_empty());
        assert!(app.dns_domain_rule_server.is_empty());
        assert!(app.dns_domain_rule_err.is_none());
    }

    #[test]
    fn dns_records_reply_poll_and_clear_state() {
        let mut app = UiApp::new(None, None);
        app.page = Page::Dns;
        app.inflight.insert(LoadKind::DnsRecords);
        app.dns_records_ui.request_active = true;
        app.dns_records_ui.loading = true;
        let record = linkpilot_ipc::DNSRecord {
            id: 1,
            timestamp: "2026-12-22T01:02:03Z".into(),
            domain: "example.com".into(),
            record_type: "A".into(),
            address: "203.0.113.7".into(),
            addresses: vec!["203.0.113.7".into()],
            transport: "doh".into(),
            provider: "AliDNS DoH".into(),
            server: "dns.alidns.com@223.5.5.5:443".into(),
            duration_ms: 12.5,
            success: true,
            ..Default::default()
        };
        let snapshot = DNSRecordsSnapshot {
            phase: "running".into(),
            mode: "proxy".into(),
            sampled_at: "2026-12-22T01:02:03Z".into(),
            records: vec![record],
        };
        app.handle_reply(
            LoadKind::DnsRecords,
            1,
            Ok(serde_json::to_value(snapshot).unwrap()),
        );
        assert!(app.dns_records_ui.has_snapshot);
        assert!(!app.dns_records_ui.loading);
        assert!(!app.dns_records_ui.request_active);
        assert_eq!(app.dns_records_ui.snapshot.records.len(), 1);
        assert_eq!(app.dns_records_ui.snapshot.phase, "running");

        app.inflight.insert(LoadKind::DnsRecords);
        app.dns_records_ui.request_active = true;
        app.handle_reply(
            LoadKind::DnsRecords,
            1,
            Err(IpcError::Protocol("boom".into())),
        );
        assert!(app.dns_records_ui.has_snapshot);
        assert!(app.dns_records_ui.load_error.contains("boom"));
        assert_eq!(app.dns_records_ui.snapshot.records.len(), 1);

        // A clear reply with a pre-clear poll still in flight discards the
        // stale poll instead of repopulating cleared rows.
        app.inflight.insert(LoadKind::DnsRecords);
        app.dns_records_ui.request_active = true;
        app.dns_records_ui.clearing = true;
        app.handle_done(OpTag::DnsClearRecords, Ok(json!({"cleared_records": 1})));
        assert!(!app.dns_records_ui.clearing);
        assert!(app.dns_records_ui.snapshot.records.is_empty());
        assert!(app.dns_records_ui.discard_next_reply);
        app.handle_reply(
            LoadKind::DnsRecords,
            1,
            Ok(json!({
                "phase": "running",
                "mode": "proxy",
                "sampled_at": "2026-12-22T01:02:04Z",
                "records": [{
                    "id": 2,
                    "timestamp": "2026-12-22T01:02:04Z",
                    "domain": "stale.example",
                    "record_type": "A",
                    "address": "203.0.113.8",
                    "provider": "AliDNS DoH",
                    "transport": "doh",
                    "success": true
                }]
            })),
        );
        assert!(!app.dns_records_ui.discard_next_reply);
        assert!(app.dns_records_ui.snapshot.records.is_empty());

        app.dns_records_ui.clearing = true;
        app.handle_done(
            OpTag::DnsClearRecords,
            Err(IpcError::Protocol("clear failed".into())),
        );
        assert!(!app.dns_records_ui.clearing);
        assert!(app
            .dns_records_ui
            .clear_error
            .as_deref()
            .is_some_and(|error| error.contains("clear failed")));
        assert_eq!(OpTag::DnsClearRecords.label(), "dns.clearRecords");
        assert_eq!(LoadKind::DnsRecords.label(), "dns-records");

        app.reset_backend_state();
        assert!(app.dns_records_ui.snapshot.records.is_empty());
        assert!(!app.dns_records_ui.has_snapshot);
        assert!(app.dns_records_ui.load_error.is_empty());
        assert!(app.dns_records_ui.clear_error.is_none());
        assert!(!app.dns_records_ui.clearing);
    }

    #[test]
    fn startup_loads_defer_page_specific_snapshots() {
        assert_eq!(STARTUP_LOADS.len(), 5);
        assert!(STARTUP_LOADS.contains(&LoadKind::Settings));
        assert!(STARTUP_LOADS.contains(&LoadKind::Engine));
        assert!(STARTUP_LOADS.contains(&LoadKind::Tray));
        assert!(STARTUP_LOADS.contains(&LoadKind::Adapters));
        assert!(STARTUP_LOADS.contains(&LoadKind::Appearance));
        for deferred in [
            LoadKind::Autostart,
            LoadKind::Connections,
            LoadKind::DnsRecords,
            LoadKind::Blocked,
            LoadKind::Routing,
            LoadKind::RuleSets,
            LoadKind::Diagnostics,
            LoadKind::Logs,
            LoadKind::Updater,
        ] {
            assert!(!STARTUP_LOADS.contains(&deferred));
        }
    }

    #[test]
    fn tray_signature_is_compact_and_tracks_phase() {
        let mut app = UiApp::new(None, None);
        assert_eq!(app.tray_signature() & 0b101, 0b001);
        app.lang = Lang::En;
        assert_eq!(app.tray_signature() & 0b101, 0);
        app.engine = Some(EngineSnapshot {
            phase: "running".into(),
            ..EngineSnapshot::default()
        });
        assert_eq!(app.engine_phase(), "running");
        assert_eq!(app.tray_signature() & 0b101, 0b100);
        app.lang = Lang::Zh;
        assert_eq!(app.tray_signature() & 0b101, 0b101);
        app.engine = Some(EngineSnapshot {
            phase: "stopped".into(),
            ..EngineSnapshot::default()
        });
        assert_eq!(app.tray_signature() & 0b101, 0b001);
        app.engine_busy = Some(EngineBusy::Restart);
        assert_eq!(app.tray_signature() & 0b1000, 0b1000);
    }

    #[test]
    fn engine_restart_op_clears_busy_and_reports_snapshot_or_error() {
        let mut app = UiApp::new(None, None);
        assert_eq!(OpTag::EngineRestart.label(), "engine.restart");
        assert_eq!(
            OpTag::EngineRestart.engine_busy(),
            Some(EngineBusy::Restart)
        );
        assert_eq!(
            OpTag::EngineStart { mode: None }.engine_busy(),
            Some(EngineBusy::Start)
        );
        assert_eq!(OpTag::EngineStop.engine_busy(), Some(EngineBusy::Stop));
        assert_eq!(OpTag::AdapterRefresh.engine_busy(), None);

        app.engine_busy = Some(EngineBusy::Restart);
        app.mutating = 1;
        app.handle_message(Msg::Done {
            tag: OpTag::EngineRestart,
            elapsed_ms: 1,
            result: Ok(json!({
                "phase": "running",
                "mode": "proxy",
                "weighted": false,
                "core_connected": true,
                "core_elevated": false,
                "download_bps": 0.0,
                "upload_bps": 0.0,
                "connections": 0,
                "session_bytes": 0
            })),
        });
        assert_eq!(app.engine_busy, None);
        assert_eq!(app.mutating, 0);
        assert_eq!(
            app.engine.as_ref().map(|snapshot| snapshot.phase.as_str()),
            Some("running")
        );
        assert!(app.last_error.is_none());
        assert!(!app.toasts.is_empty());

        app.engine_busy = Some(EngineBusy::Restart);
        app.mutating = 1;
        app.handle_message(Msg::Done {
            tag: OpTag::EngineRestart,
            elapsed_ms: 1,
            result: Err(IpcError::Protocol("restart failed".into())),
        });
        assert_eq!(app.engine_busy, None);
        assert_eq!(app.mutating, 0);
        assert!(app
            .last_error
            .as_deref()
            .is_some_and(|error| error.contains("restart failed")));

        app.engine_busy = Some(EngineBusy::Restart);
        app.reset_backend_state();
        assert_eq!(app.engine_busy, None);
    }

    #[test]
    fn overview_poll_state_coalesces_timers_and_ignores_stale_generations() {
        let mut state = OverviewPollState::default();
        let first = state.schedule().expect("first timer");
        assert!(state.is_scheduled());
        assert!(
            state.schedule().is_none(),
            "an outstanding timer must not be duplicated"
        );
        assert!(state.timer_fired(first));
        assert!(!state.is_scheduled());

        let second = state.schedule().expect("next timer");
        assert_ne!(second, first);
        state.cancel();
        assert!(!state.is_scheduled());
        assert!(
            !state.timer_fired(second),
            "a canceled generation must be ignored"
        );

        let third = state.schedule().expect("timer after cancel");
        assert_ne!(third, second);
        assert!(!state.timer_fired(first));
        assert!(!state.timer_fired(second));
        assert!(state.timer_fired(third));
    }

    #[test]
    fn connected_status_text_omits_cpui_suffix_in_both_languages() {
        assert_eq!(connected_status_text(Lang::Zh), "已连接");
        assert_eq!(connected_status_text(Lang::En), "connected");
        for text in [
            connected_status_text(Lang::Zh),
            connected_status_text(Lang::En),
        ] {
            assert!(!text.contains("cpui"));
            assert!(!text.contains('-'));
        }
        let source = include_str!("main.rs");
        let title_bar = source
            .split("fn title_bar(&mut self")
            .nth(1)
            .expect("title bar");
        let status_section = title_bar
            .split("let toggle_label")
            .next()
            .expect("title bar status section");
        assert!(status_section.contains("connected_status_text(lang)"));
        assert!(!status_section.contains("backend_version"));
        assert!(!status_section.contains(" · "));
    }

    #[test]
    fn overview_poll_runs_only_on_connected_overview() {
        for page in Page::ALL {
            assert_eq!(
                overview_poll_allowed(page, true),
                page == Page::Overview,
                "only Overview may poll while connected"
            );
            assert!(!overview_poll_allowed(page, false));
        }
        assert_eq!(OVERVIEW_SPEED_POLL_INTERVAL, Duration::from_millis(1000));
    }

    #[test]
    fn overview_poll_cancels_on_leave_disconnect_reset_and_enter() {
        let mut app = UiApp::new(None, None);
        app.page = Page::Overview;
        let first = app.overview_poll.schedule().expect("scheduled");
        app.overview_on_page_leave();
        assert!(!app.overview_poll.is_scheduled());
        assert!(!app.overview_poll_tick(first));
        assert!(!app.inflight.contains(&LoadKind::Engine));

        let second = app.overview_poll.schedule().expect("rescheduled");
        app.overview_on_page_enter();
        assert!(!app.overview_poll.is_scheduled());
        assert!(!app.overview_poll_tick(second));

        let third = app
            .overview_poll
            .schedule()
            .expect("scheduled before reset");
        app.reset_backend_state();
        assert!(!app.overview_poll.is_scheduled());
        assert!(!app.overview_poll.timer_fired(third));

        let fourth = app
            .overview_poll
            .schedule()
            .expect("scheduled before close");
        app.handle_message(Msg::Closed {
            code: Some(1),
            stderr_tail: String::new(),
        });
        assert!(!app.overview_poll.is_scheduled());
        assert!(!app.overview_poll.timer_fired(fourth));
        assert!(!app.overview_poll_tick(fourth));
        assert!(!app.inflight.contains(&LoadKind::Engine));
    }

    #[test]
    fn overview_poll_timer_key_routes_to_poll_handler() {
        let mut app = UiApp::new(None, None);
        app.page = Page::Overview;
        let generation = app.overview_poll.schedule().expect("scheduled");
        app.handle_timer(format!("overview-poll|{generation}"));
        assert!(!app.overview_poll.is_scheduled());
        assert_eq!(
            app.overview_poll.generation(),
            generation.wrapping_add(1),
            "disconnected tick cancels its generation"
        );
        assert!(!app.inflight.contains(&LoadKind::Engine));
    }
}
