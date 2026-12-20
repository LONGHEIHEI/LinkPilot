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
mod pages_prefs;
mod pages_tools;
mod util;

use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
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
    BackendEvent, BlockedDomainSnapshot, EngineSnapshot, EventNotification, HandshakeResult,
    IpcError, RoutingRule, RoutingSnapshot, SettingsSnapshot, SystemAbout, WriteQueue,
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
    Ping,
    Settings,
    Autostart,
    Engine,
    Tray,
    Adapters,
    Connections,
    Blocked,
    Routing,
    RuleSets,
    Diagnostics,
    Nat,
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

impl LoadKind {
    fn label(self) -> &'static str {
        match self {
            LoadKind::Ping => "ping",
            LoadKind::Settings => "settings",
            LoadKind::Autostart => "autostart",
            LoadKind::Engine => "engine",
            LoadKind::Tray => "tray",
            LoadKind::Adapters => "adapters",
            LoadKind::Connections => "connections",
            LoadKind::Blocked => "blocked",
            LoadKind::Routing => "routing",
            LoadKind::RuleSets => "rulesets",
            LoadKind::Diagnostics => "diagnostics",
            LoadKind::Nat => "nat",
            LoadKind::Tun => "tun",
            LoadKind::Logs => "logs",
            LoadKind::About => "about",
            LoadKind::Updater => "updater",
            LoadKind::Appearance => "appearance",
        }
    }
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
    SettingsMigrateLegacy,
    SettingsRollbackLegacy,
    EngineStart {
        mode: Option<String>,
    },
    EngineStop,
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
    },
    RoutingListProcesses,
    RoutingImport {
        path: String,
    },
    RoutingExport {
        rules: Vec<RoutingRule>,
        order: Vec<String>,
        path: String,
    },
    RuleSetsEntries {
        id: String,
        query: String,
        offset: usize,
        limit: usize,
    },
    RuleSetsSave {
        sets: Vec<Value>,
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
    NatRun {
        adapter_id: String,
        server_id: Option<String>,
    },
    NatCancel,
    NatServers,
    NatSelectServer {
        id: String,
    },
    NatAddServer {
        name: String,
        address: String,
    },
    NatRemoveServer {
        id: String,
    },
    NatResetServers,
    NatFirewallState,
    NatAllowFirewall,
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
    AiConfig,
    AiSaveConfig {
        config: Value,
        key: Option<String>,
        clear_key: bool,
    },
    AiModels {
        config: Value,
        key: Option<String>,
        clear_key: bool,
    },
    AiSnapshot {
        entries_version: u64,
    },
    AiSend {
        text: String,
        context: Option<String>,
    },
    AiCancel,
    AiDecide {
        id: String,
        allow: bool,
    },
    AiClearHistory,
    AiTestConnection,
    AiMcpStatus,
    AiEnableMcp {
        port: i32,
        read_only: bool,
    },
    AiDisableMcp,
}

impl OpTag {
    fn label(&self) -> &'static str {
        match self {
            OpTag::SettingsUpdate { .. } => "settings.update",
            OpTag::SettingsSetAutostart(_) => "settings.setAutostart",
            OpTag::SettingsSetAutoStartEngine(_) => "settings.setAutoStartEngine",
            OpTag::SettingsMigrateLegacy => "settings.migrateLegacy",
            OpTag::SettingsRollbackLegacy => "settings.rollbackLegacy",
            OpTag::EngineStart { .. } => "engine.start",
            OpTag::EngineStop => "engine.stop",
            OpTag::EngineSaveScheduling { .. } => "engine.saveScheduling",
            OpTag::AdapterRefresh => "adapter.refresh",
            OpTag::AdapterSaveSelection { .. } => "adapter.saveSelection",
            OpTag::BlockedAdd { .. } => "blockedDomains.add",
            OpTag::BlockedRemove { .. } => "blockedDomains.remove",
            OpTag::BlockedClear => "blockedDomains.clear",
            OpTag::RoutingSave { .. } => "routing.save",
            OpTag::RoutingValidate { .. } => "routing.validate",
            OpTag::RoutingListProcesses => "routing.listProcesses",
            OpTag::RoutingImport { .. } => "routing.import",
            OpTag::RoutingExport { .. } => "routing.export",
            OpTag::RuleSetsEntries { .. } => "ruleSets.entries",
            OpTag::RuleSetsSave { .. } => "ruleSets.save",
            OpTag::RuleSetsUpdate { .. } => "ruleSets.update",
            OpTag::DiagnosticsRun { .. } => "diagnostics.run",
            OpTag::DiagnosticsCancel => "diagnostics.cancel",
            OpTag::DiagnosticsExportLogs { .. } => "diagnostics.exportLogs",
            OpTag::DiagnosticsOpenLogDir => "diagnostics.openLogDirectory",
            OpTag::NatRun { .. } => "diagnostics.nat.run",
            OpTag::NatCancel => "diagnostics.nat.cancel",
            OpTag::NatServers => "diagnostics.nat.servers",
            OpTag::NatSelectServer { .. } => "diagnostics.nat.selectServer",
            OpTag::NatAddServer { .. } => "diagnostics.nat.addServer",
            OpTag::NatRemoveServer { .. } => "diagnostics.nat.removeServer",
            OpTag::NatResetServers => "diagnostics.nat.resetServers",
            OpTag::NatFirewallState => "diagnostics.nat.firewallState",
            OpTag::NatAllowFirewall => "diagnostics.nat.allowFirewall",
            OpTag::MtuCurrent { .. } => "mtu.current",
            OpTag::MtuDetect { .. } => "mtu.detect",
            OpTag::MtuCancel => "mtu.cancel",
            OpTag::MtuApply { .. } => "mtu.apply",
            OpTag::MtuRestore { .. } => "mtu.restore",
            OpTag::TunPreflight { .. } => "tun.preflight",
            OpTag::WfpRepair => "wfp.repair",
            OpTag::AppearanceUpdate { .. } => "appearance.update",
            OpTag::AppearanceImportWallpaper { .. } => "appearance.importWallpaper",
            OpTag::UpdaterCheck => "updater.check",
            OpTag::UpdaterDownload { .. } => "updater.download",
            OpTag::UpdaterLaunchInstaller { .. } => "updater.launchInstaller",
            OpTag::HostOpenDirectory { .. } => "host.openDirectory",
            OpTag::HostOpenUrl { .. } => "host.openURL",
            OpTag::AiConfig => "ai.config",
            OpTag::AiSaveConfig { .. } => "ai.saveConfig",
            OpTag::AiModels { .. } => "ai.models",
            OpTag::AiSnapshot { .. } => "ai.snapshot",
            OpTag::AiSend { .. } => "ai.send",
            OpTag::AiCancel => "ai.cancel",
            OpTag::AiDecide { .. } => "ai.decide",
            OpTag::AiClearHistory => "ai.clearHistory",
            OpTag::AiTestConnection => "ai.testConnection",
            OpTag::AiMcpStatus => "ai.mcpStatus",
            OpTag::AiEnableMcp { .. } => "ai.enableMcp",
            OpTag::AiDisableMcp => "ai.disableMcp",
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
        LoadKind::Ping => enc("ping", client.ping()),
        LoadKind::Settings => enc("settings.snapshot", client.settings_snapshot()),
        LoadKind::Autostart => enc("autostart.get", client.autostart_get()),
        LoadKind::Engine => enc(
            "engine.snapshot",
            client.engine_snapshot_timeout(Duration::from_secs(16)),
        ),
        LoadKind::Tray => client.engine_tray_status(),
        LoadKind::Adapters => enc("adapter.list", client.adapter_list()),
        LoadKind::Connections => client.engine_connections(),
        LoadKind::Blocked => enc("blockedDomains.list", client.blocked_domains_list()),
        LoadKind::Routing => enc("routing.snapshot", client.routing_snapshot()),
        LoadKind::RuleSets => enc("ruleSets.list", client.rulesets_list()),
        LoadKind::Diagnostics => client.diagnostics_latest(),
        LoadKind::Nat => client.nat_latest(),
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
        OpTag::SettingsMigrateLegacy => {
            enc("settings.migrateLegacy", client.settings_migrate_legacy())
        }
        OpTag::SettingsRollbackLegacy => {
            enc("settings.rollbackLegacy", client.settings_rollback_legacy())
        }
        OpTag::EngineStart { mode } => enc("engine.start", client.engine_start(mode.as_deref())),
        OpTag::EngineStop => enc("engine.stop", client.engine_stop()),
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
        } => enc(
            "routing.save",
            client.routing_save(rules, order, revision.as_deref()),
        ),
        OpTag::RoutingValidate { rule, existing } => client.routing_validate(rule, existing),
        OpTag::RoutingListProcesses => {
            enc("routing.listProcesses", client.routing_list_processes())
        }
        OpTag::RoutingImport { path } => enc("routing.import", client.routing_import(path)),
        OpTag::RoutingExport { rules, order, path } => {
            enc("routing.export", client.routing_export(rules, order, path))
        }
        OpTag::RuleSetsEntries {
            id,
            query,
            offset,
            limit,
        } => client.rulesets_entries(id, query, *offset, *limit),
        OpTag::RuleSetsSave { sets } => enc("ruleSets.save", client.rulesets_save(sets)),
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
        OpTag::NatRun {
            adapter_id,
            server_id,
        } => client.nat_run(adapter_id, server_id.as_deref()),
        OpTag::NatCancel => client.nat_cancel(),
        OpTag::NatServers => client.nat_servers(),
        OpTag::NatSelectServer { id } => client.nat_select_server(id),
        OpTag::NatAddServer { name, address } => client.nat_add_server(name, address),
        OpTag::NatRemoveServer { id } => client.nat_remove_server(id),
        OpTag::NatResetServers => client.nat_reset_servers(),
        OpTag::NatFirewallState => client.nat_firewall_state(),
        OpTag::NatAllowFirewall => client.nat_allow_firewall(),
        OpTag::MtuCurrent { adapter_id } => client.mtu_current(adapter_id),
        OpTag::MtuDetect { adapter_id, target } => client.mtu_detect(adapter_id, target),
        OpTag::MtuCancel => client.mtu_cancel(),
        OpTag::MtuApply { adapter_id } => client.mtu_apply(adapter_id),
        OpTag::MtuRestore { adapter_id } => client.mtu_restore(adapter_id),
        OpTag::TunPreflight { adapter_ids } => client.tun_preflight(adapter_ids),
        OpTag::WfpRepair => client.wfp_repair(),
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
        OpTag::AiConfig => client.ai_config(),
        OpTag::AiSaveConfig {
            config,
            key,
            clear_key,
        } => client.ai_save_config(config, key.as_deref(), *clear_key),
        OpTag::AiModels {
            config,
            key,
            clear_key,
        } => enc(
            "ai.models",
            client.ai_models(config, key.as_deref(), *clear_key),
        ),
        OpTag::AiSnapshot { entries_version } => client.ai_snapshot(*entries_version),
        OpTag::AiSend { text, context } => client.ai_send(text, context.as_deref()),
        OpTag::AiCancel => client.ai_cancel(),
        OpTag::AiDecide { id, allow } => client.ai_decide(id, *allow),
        OpTag::AiClearHistory => client.ai_clear_history(),
        OpTag::AiTestConnection => client.ai_test_connection(),
        OpTag::AiMcpStatus => client.ai_mcp_status(),
        OpTag::AiEnableMcp { port, read_only } => client.ai_enable_mcp(*port, *read_only),
        OpTag::AiDisableMcp => client.ai_disable_mcp(),
    }
}

// ---------------------------------------------------------------------------
// Application state
// ---------------------------------------------------------------------------

pub(crate) const SETTINGS_FIELDS: &[&str] = &[
    "ai_enabled",
    "default_outbound",
    "language",
    "update_channel",
    "socks_port",
    "http_port",
    "system_proxy_takeover",
    "strict_route",
    "tun_stack",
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
    if old.ai_enabled != draft.ai_enabled {
        out.push("ai_enabled");
    }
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
        "ai_enabled" => draft.ai_enabled = source.ai_enabled,
        "default_outbound" => draft.default_outbound = source.default_outbound.clone(),
        "language" => draft.language = source.language.clone(),
        "update_channel" => draft.update_channel = source.update_channel.clone(),
        "socks_port" => draft.socks_port = source.socks_port,
        "http_port" => draft.http_port = source.http_port,
        "system_proxy_takeover" => draft.system_proxy_takeover = source.system_proxy_takeover,
        "strict_route" => draft.strict_route = source.strict_route,
        "tun_stack" => draft.tun_stack = source.tun_stack.clone(),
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
    latencies: HashMap<LoadKind, u64>,
    request_count: u64,
    last_ping_ms: Option<u64>,
    last_error: Option<String>,
    mutating: usize,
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
    tray_status_err: Option<String>,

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
    connections: Option<ConnectionListSnapshot>,
    connections_err: Option<String>,
    connections_filter: String,
    connections_page: usize,
    blocked: Option<BlockedDomainSnapshot>,
    blocked_err: Option<String>,
    blocked_filter: String,
    blocked_adapter_draft: String,
    blocked_domain_draft: String,
    blocked_page: usize,
    routing: Option<RoutingSnapshot>,
    routing_err: Option<String>,
    routing_filter: String,
    routing_page: usize,
    routing_draft_rules: Vec<RoutingRule>,
    routing_draft_order: Vec<String>,
    routing_draft_revision: String,
    routing_draft_loaded: bool,
    routing_new_match_type: String,
    routing_new_value: String,
    routing_new_outbound: String,
    routing_new_priority: String,
    routing_validate_msg: Option<String>,
    routing_import_path: String,
    routing_export_path: String,
    routing_processes: Vec<String>,
    routing_edit_index: Option<usize>,
    rulesets: Vec<RuleSet>,
    rulesets_err: Option<String>,
    rulesets_loaded: bool,
    rule_entries: Option<RuleSetEntries>,
    rule_entries_err: Option<String>,
    rule_entries_id: String,
    rule_entries_query: String,
    rule_entries_offset: usize,
    rule_entries_limit: usize,
    ruleset_new_name: String,
    ruleset_new_url: String,
    ruleset_new_outbound: String,
    ruleset_new_priority: String,
    ruleset_new_disabled: bool,
    diagnostics: Option<DiagnosticSnapshot>,
    diagnostics_err: Option<String>,
    diag_selected: HashSet<String>,
    logs: Option<SupportLogSnapshot>,
    logs_err: Option<String>,
    logs_export_path: String,
    logs_open_err: Option<String>,
    nat: Option<NATDetectionResult>,
    nat_err: Option<String>,
    nat_servers: Option<NATServerSnapshot>,
    nat_servers_err: Option<String>,
    nat_firewall: Option<NATFirewallState>,
    nat_firewall_err: Option<String>,
    nat_adapter_id: String,
    nat_new_name: String,
    nat_new_address: String,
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
    ai_config: Option<AIConfig>,
    ai_config_err: Option<String>,
    ai_protocol: String,
    ai_auth_mode: String,
    ai_base_url: String,
    ai_model: String,
    ai_key_draft: String,
    ai_clear_key: bool,
    ai_models: Vec<AIModel>,
    ai_models_err: Option<String>,
    ai_snapshot: Option<AISnapshot>,
    ai_err: Option<String>,
    ai_input: String,
    ai_test_result: Option<String>,
    ai_mcp_status: Option<AIMCPStatus>,
    ai_mcp_err: Option<String>,
    ai_mcp_port: String,
    ai_mcp_read_only: bool,
    ai_mcp_token: Option<String>,
    ai_auto_loaded: bool,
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
            latencies: HashMap::new(),
            request_count: 0,
            last_ping_ms: None,
            last_error: None,
            mutating: 0,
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
            tray_status_err: None,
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
            connections: None,
            connections_err: None,
            connections_filter: String::new(),
            connections_page: 0,
            blocked: None,
            blocked_err: None,
            blocked_filter: String::new(),
            blocked_adapter_draft: String::new(),
            blocked_domain_draft: String::new(),
            blocked_page: 0,
            routing: None,
            routing_err: None,
            routing_filter: String::new(),
            routing_page: 0,
            routing_draft_rules: Vec::new(),
            routing_draft_order: Vec::new(),
            routing_draft_revision: String::new(),
            routing_draft_loaded: false,
            routing_new_match_type: "domain".into(),
            routing_new_value: String::new(),
            routing_new_outbound: "direct".into(),
            routing_new_priority: "0".into(),
            routing_validate_msg: None,
            routing_import_path: String::new(),
            routing_export_path: String::new(),
            routing_processes: Vec::new(),
            routing_edit_index: None,
            rulesets: Vec::new(),
            rulesets_err: None,
            rulesets_loaded: false,
            rule_entries: None,
            rule_entries_err: None,
            rule_entries_id: String::new(),
            rule_entries_query: String::new(),
            rule_entries_offset: 0,
            rule_entries_limit: 50,
            ruleset_new_name: String::new(),
            ruleset_new_url: String::new(),
            ruleset_new_outbound: "direct".into(),
            ruleset_new_priority: "0".into(),
            ruleset_new_disabled: false,
            diagnostics: None,
            diagnostics_err: None,
            diag_selected: HashSet::new(),
            logs: None,
            logs_err: None,
            logs_export_path: String::new(),
            logs_open_err: None,
            nat: None,
            nat_err: None,
            nat_servers: None,
            nat_servers_err: None,
            nat_firewall: None,
            nat_firewall_err: None,
            nat_adapter_id: String::new(),
            nat_new_name: String::new(),
            nat_new_address: String::new(),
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
            ai_config: None,
            ai_config_err: None,
            ai_protocol: "openai".into(),
            ai_auth_mode: String::new(),
            ai_base_url: String::new(),
            ai_model: String::new(),
            ai_key_draft: String::new(),
            ai_clear_key: false,
            ai_models: Vec::new(),
            ai_models_err: None,
            ai_snapshot: None,
            ai_err: None,
            ai_input: String::new(),
            ai_test_result: None,
            ai_mcp_status: None,
            ai_mcp_err: None,
            ai_mcp_port: "17653".into(),
            ai_mcp_read_only: true,
            ai_mcp_token: None,
            ai_auto_loaded: false,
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
        self.latencies.clear();
        self.request_count = 0;
        self.last_ping_ms = None;
        self.last_error = None;
        self.mutating = 0;
        self.queue.clear();
        self.tray_status = None;
        self.tray_status_err = None;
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
        self.connections = None;
        self.connections_err = None;
        self.blocked = None;
        self.blocked_err = None;
        self.routing = None;
        self.routing_err = None;
        self.routing_draft_loaded = false;
        self.routing_draft_rules.clear();
        self.routing_draft_order.clear();
        self.routing_draft_revision.clear();
        self.rulesets.clear();
        self.rulesets_err = None;
        self.rulesets_loaded = false;
        self.rule_entries = None;
        self.rule_entries_err = None;
        self.diagnostics = None;
        self.diagnostics_err = None;
        self.logs = None;
        self.logs_err = None;
        self.nat = None;
        self.nat_err = None;
        self.nat_servers = None;
        self.nat_servers_err = None;
        self.nat_firewall = None;
        self.nat_firewall_err = None;
        self.mtu_current = None;
        self.mtu_result = None;
        self.mtu_err = None;
        self.tun = None;
        self.tun_err = None;
        self.wfp_result = None;
        self.wfp_err = None;
        self.appearance = None;
        self.appearance_err = None;
        self.appearance_preview = None;
        self.clear_appearance_render_cache();
        self.ai_config = None;
        self.ai_config_err = None;
        self.ai_models.clear();
        self.ai_models_err = None;
        self.ai_snapshot = None;
        self.ai_err = None;
        self.ai_mcp_status = None;
        self.ai_mcp_err = None;
        self.ai_auto_loaded = false;
        self.about = None;
        self.about_err = None;
        self.update_result = None;
        self.update_release_raw = None;
        self.update_err = None;
        self.update_progress = None;
        self.update_downloaded_path = None;
        self.last_loaded_page = None;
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
                self.start_load(LoadKind::Engine);
                self.start_load(LoadKind::Tray);
                self.start_load(LoadKind::Adapters);
            }
            Page::Connections => {
                self.start_load(LoadKind::Engine);
                self.start_load(LoadKind::Connections);
            }
            Page::Blocked => self.start_load(LoadKind::Blocked),
            Page::Routing => self.start_load(LoadKind::Routing),
            Page::RuleSets => self.start_load(LoadKind::RuleSets),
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
            Page::Nat => {
                self.start_load(LoadKind::Nat);
                self.start_op(OpTag::NatServers);
                self.start_op(OpTag::NatFirewallState);
            }
            Page::Ai => {
                if !self.ai_auto_loaded {
                    self.ai_auto_loaded = true;
                    self.start_op(OpTag::AiConfig);
                    self.start_op(OpTag::AiSnapshot { entries_version: 0 });
                    self.start_op(OpTag::AiMcpStatus);
                }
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

    fn start_op(&mut self, tag: OpTag) {
        if !self.connected() {
            return;
        }
        let (Some(client), Some(waker)) = (self.client.clone(), self.waker.clone()) else {
            return;
        };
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

    fn sync_routing_draft_from(&mut self, snapshot: &RoutingSnapshot) {
        self.routing_draft_rules = snapshot.rules.clone();
        self.routing_draft_order = snapshot.match_order.clone();
        self.routing_draft_revision = snapshot.revision.clone();
        self.routing_draft_loaded = true;
        self.routing_validate_msg = None;
        self.routing_edit_index = None;
    }

    fn routing_draft_is_dirty(&self) -> bool {
        let Some(snapshot) = &self.routing else {
            return false;
        };
        if !self.routing_draft_loaded {
            return false;
        }
        let old_rules = serde_json::to_value(&snapshot.rules).unwrap_or(Value::Null);
        let new_rules = serde_json::to_value(&self.routing_draft_rules).unwrap_or(Value::Null);
        old_rules != new_rules
            || snapshot.match_order != self.routing_draft_order
            || snapshot.revision != self.routing_draft_revision
    }

    fn commit_routing_draft(&mut self) {
        if let Some(snapshot) = self.routing.clone() {
            if !self.routing_draft_loaded {
                self.sync_routing_draft_from(&snapshot);
            }
        }
    }

    fn apply_routing_snapshot(&mut self, snapshot: RoutingSnapshot) {
        let was_dirty = self.routing_draft_is_dirty();
        self.routing = Some(snapshot.clone());
        self.routing_err = None;
        if !was_dirty || !self.routing_draft_loaded {
            self.sync_routing_draft_from(&snapshot);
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

    fn begin_routing_save(&mut self) {
        self.commit_routing_draft();
        if self.routing.is_none() {
            self.toast_error("routing snapshot is not loaded");
            return;
        }
        if !self.routing_draft_is_dirty() {
            self.info_toast("没有需要保存的路由更改", "No unsaved routing changes");
            return;
        }
        if self.queue.submit("routing").is_some() {
            self.start_queued_save("routing");
        } else {
            self.info_toast("已排队保存路由", "Routing save queued");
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
            "routing" => OpTag::RoutingSave {
                rules: self.routing_draft_rules.clone(),
                order: self.routing_draft_order.clone(),
                revision: if self.routing_draft_revision.is_empty() {
                    None
                } else {
                    Some(self.routing_draft_revision.clone())
                },
            },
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
                self.handle_done(tag, result);
            }
            Msg::Event(event) => self.handle_event(event),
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
                    self.push_toast(text, ToastKind::Error);
                }
            }
        }
    }

    fn handle_reply(&mut self, kind: LoadKind, elapsed_ms: u64, result: Result<Value, IpcError>) {
        self.inflight.remove(&kind);
        self.latencies.insert(kind, elapsed_ms);
        self.request_count += 1;
        match kind {
            LoadKind::Ping => match result {
                Ok(_) => self.last_ping_ms = Some(elapsed_ms),
                Err(error) => self.toast_error(describe_error(&error)),
            },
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
                        self.engine_err = Some(format!("decode engine.snapshot: {error}"));
                    }
                },
                Err(error) => {
                    self.engine = None;
                    self.engine_unavailable = error.is_engine_unavailable();
                    self.engine_err = Some(describe_error(&error));
                }
            },
            LoadKind::Tray => match decode_reply::<TraySnapshot>(result) {
                Ok(tray) => {
                    self.tray_status = Some(tray);
                    self.tray_status_err = None;
                }
                Err(error) => {
                    self.tray_status = None;
                    self.tray_status_err = Some(error);
                }
            },
            LoadKind::Adapters => match decode_reply::<Vec<AdapterView>>(result) {
                Ok(adapters) => {
                    for adapter in &adapters {
                        if adapter.selected {
                            self.diag_selected.insert(adapter.id.clone());
                        }
                    }
                    if self.nat_adapter_id.is_empty() {
                        if let Some(first) = adapters
                            .iter()
                            .find(|item| item.selected)
                            .or_else(|| adapters.first())
                        {
                            self.nat_adapter_id = first.id.clone();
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
            LoadKind::Connections => match decode_reply::<ConnectionListSnapshot>(result) {
                Ok(snapshot) => {
                    self.connections = Some(snapshot);
                    self.connections_err = None;
                }
                Err(error) => {
                    self.connections = None;
                    self.connections_err = Some(error);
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
                Ok(snapshot) => self.apply_routing_snapshot(snapshot),
                Err(error) => {
                    self.routing = None;
                    self.routing_err = Some(error);
                }
            },
            LoadKind::RuleSets => match decode_reply::<Vec<RuleSet>>(result) {
                Ok(sets) => {
                    self.rulesets = sets;
                    self.rulesets_err = None;
                    self.rulesets_loaded = true;
                }
                Err(error) => {
                    self.rulesets_err = Some(error);
                    self.rulesets_loaded = true;
                }
            },
            LoadKind::Diagnostics => match decode_reply::<DiagnosticSnapshot>(result) {
                Ok(snapshot) => {
                    self.diagnostics = Some(snapshot);
                    self.diagnostics_err = None;
                }
                Err(error) => {
                    self.diagnostics_err = Some(error);
                }
            },
            LoadKind::Nat => match decode_reply::<NATDetectionResult>(result) {
                Ok(nat) => {
                    if !nat.state.is_empty() {
                        self.nat = Some(nat);
                    }
                    self.nat_err = None;
                }
                Err(error) => {
                    self.nat_err = Some(error);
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
                    self.apply_routing_snapshot(snapshot);
                }
            }
            "ruleSets.changed" => match serde_json::from_value::<Vec<RuleSet>>(data) {
                Ok(sets) => {
                    self.rulesets = sets;
                    self.rulesets_err = None;
                    self.rulesets_loaded = true;
                }
                Err(_) => self.start_load(LoadKind::RuleSets),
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
            "nat.changed" => {
                if let Ok(nat) = serde_json::from_value::<NATDetectionResult>(data) {
                    if !nat.state.is_empty() {
                        self.nat = Some(nat);
                    }
                    self.nat_err = None;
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
                    if let Some(engine) = self.engine.as_mut() {
                        if !tray.phase.is_empty() {
                            engine.phase = tray.phase.clone();
                        }
                        if !tray.mode.is_empty() {
                            engine.mode = tray.mode.clone();
                        }
                    }
                    self.tray_status = Some(tray);
                    self.tray_status_err = None;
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
            OpTag::SettingsMigrateLegacy => match decode_reply::<SettingsSnapshot>(result) {
                Ok(snapshot) => {
                    self.apply_settings_snapshot(snapshot);
                    self.ok_toast("已迁移旧版配置", "Legacy configuration migrated");
                }
                Err(error) => self.toast_error(error),
            },
            OpTag::SettingsRollbackLegacy => match decode_reply::<SettingsSnapshot>(result) {
                Ok(snapshot) => {
                    self.apply_settings_snapshot(snapshot);
                    self.ok_toast("已回滚旧版配置迁移", "Legacy migration rolled back");
                }
                Err(error) => self.toast_error(error),
            },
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
            OpTag::RoutingSave { .. } => {
                match decode_reply::<RoutingSnapshot>(result) {
                    Ok(snapshot) => {
                        self.apply_routing_snapshot(snapshot);
                        self.routing_draft_loaded = true;
                        self.routing_validate_msg = None;
                        self.ok_toast("路由规则已保存", "Routing rules saved");
                        self.start_load(LoadKind::Settings);
                    }
                    Err(error) => self.toast_error(error),
                }
                self.finish_queue_key();
            }
            OpTag::RoutingValidate { .. } => match result {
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
                    let text = if valid {
                        tr(self.lang, "规则校验通过", "Rule validation passed").to_string()
                    } else if duplicate {
                        format!(
                            "{} · {}",
                            tr(self.lang, "规则重复", "Duplicate rule"),
                            message
                        )
                    } else if message.is_empty() {
                        tr(self.lang, "规则校验失败", "Rule validation failed").to_string()
                    } else {
                        message.to_string()
                    };
                    self.routing_validate_msg = Some(text);
                }
                Err(error) => {
                    let text = describe_error(&error);
                    self.routing_validate_msg = Some(text);
                }
            },
            OpTag::RoutingListProcesses => match decode_reply::<Vec<String>>(result) {
                Ok(processes) => {
                    let count = processes.len();
                    self.routing_processes = processes;
                    self.ok_toast("进程列表已刷新", "Process list refreshed");
                    self.push_toast(format!("{count} processes"), ToastKind::Success);
                }
                Err(error) => self.toast_error(error),
            },
            OpTag::RoutingImport { .. } => match decode_reply::<RoutingSnapshot>(result) {
                Ok(snapshot) => {
                    self.apply_routing_snapshot(snapshot);
                    self.routing_draft_loaded = true;
                    self.ok_toast("路由规则已导入", "Routing rules imported");
                    self.start_load(LoadKind::Settings);
                }
                Err(error) => self.toast_error(error),
            },
            OpTag::RoutingExport { .. } => match decode_reply::<String>(result) {
                Ok(path) => {
                    self.ok_toast("路由规则已导出", "Routing rules exported");
                    self.push_toast(path, ToastKind::Success);
                }
                Err(error) => self.toast_error(error),
            },
            OpTag::RuleSetsEntries {
                id,
                query,
                offset,
                limit,
            } => {
                let _ = (query, limit);
                match decode_reply::<RuleSetEntries>(result) {
                    Ok(entries) => {
                        self.rule_entries = Some(entries);
                        self.rule_entries_err = None;
                        self.rule_entries_id = id;
                        self.rule_entries_offset = offset;
                    }
                    Err(error) => {
                        self.rule_entries = None;
                        self.rule_entries_err = Some(error);
                    }
                }
            }
            OpTag::RuleSetsSave { .. } => match decode_reply::<Vec<RuleSet>>(result) {
                Ok(sets) => {
                    self.rulesets = sets;
                    self.rulesets_err = None;
                    self.rulesets_loaded = true;
                    self.ok_toast("规则集已保存", "Rule sets saved");
                }
                Err(error) => self.toast_error(error),
            },
            OpTag::RuleSetsUpdate { id } => match decode_reply::<Vec<RuleSet>>(result) {
                Ok(sets) => {
                    self.rulesets = sets;
                    self.rulesets_err = None;
                    self.rulesets_loaded = true;
                    self.ok_toast("规则集已更新", "Rule set updated");
                    if self.rule_entries_id == id {
                        self.start_op(OpTag::RuleSetsEntries {
                            id,
                            query: self.rule_entries_query.clone(),
                            offset: self.rule_entries_offset,
                            limit: self.rule_entries_limit,
                        });
                    }
                }
                Err(error) => self.toast_error(error),
            },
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
            OpTag::NatRun { .. } => match decode_reply::<NATDetectionResult>(result) {
                Ok(nat) => {
                    self.nat = Some(nat);
                    self.nat_err = None;
                    self.ok_toast("NAT 检测已完成", "NAT detection completed");
                }
                Err(error) => {
                    self.nat_err = Some(error.clone());
                    self.toast_error(error);
                    self.start_load(LoadKind::Nat);
                }
            },
            OpTag::NatCancel => match result {
                Ok(_) => {
                    self.ok_toast("NAT 检测已取消", "NAT detection cancelled");
                    self.start_load(LoadKind::Nat);
                }
                Err(error) => self.toast_error(describe_error(&error)),
            },
            OpTag::NatServers => match decode_reply::<NATServerSnapshot>(result) {
                Ok(snapshot) => {
                    self.nat_servers = Some(snapshot);
                    self.nat_servers_err = None;
                }
                Err(error) => {
                    self.nat_servers = None;
                    self.nat_servers_err = Some(error);
                }
            },
            OpTag::NatSelectServer { id } => match decode_reply::<NATServerSnapshot>(result) {
                Ok(snapshot) => {
                    self.nat_servers = Some(snapshot);
                    self.nat_servers_err = None;
                    self.ok_toast("已选择 NAT 服务器", "NAT server selected");
                    self.push_toast(id, ToastKind::Success);
                }
                Err(error) => self.toast_error(error),
            },
            OpTag::NatAddServer { .. } => match decode_reply::<NATServerSnapshot>(result) {
                Ok(snapshot) => {
                    self.nat_servers = Some(snapshot);
                    self.nat_servers_err = None;
                    self.nat_new_name.clear();
                    self.nat_new_address.clear();
                    self.ok_toast("NAT 服务器已添加", "NAT server added");
                }
                Err(error) => self.toast_error(error),
            },
            OpTag::NatRemoveServer { .. } => match decode_reply::<NATServerSnapshot>(result) {
                Ok(snapshot) => {
                    self.nat_servers = Some(snapshot);
                    self.nat_servers_err = None;
                    self.ok_toast("NAT 服务器已移除", "NAT server removed");
                }
                Err(error) => self.toast_error(error),
            },
            OpTag::NatResetServers => match decode_reply::<NATServerSnapshot>(result) {
                Ok(snapshot) => {
                    self.nat_servers = Some(snapshot);
                    self.nat_servers_err = None;
                    self.ok_toast("NAT 服务器已重置", "NAT servers reset");
                }
                Err(error) => self.toast_error(error),
            },
            OpTag::NatFirewallState => match decode_reply::<NATFirewallState>(result) {
                Ok(state) => {
                    self.nat_firewall = Some(state);
                    self.nat_firewall_err = None;
                }
                Err(error) => {
                    self.nat_firewall = None;
                    self.nat_firewall_err = Some(error);
                }
            },
            OpTag::NatAllowFirewall => match decode_reply::<NATFirewallState>(result) {
                Ok(state) => {
                    self.nat_firewall = Some(state);
                    self.nat_firewall_err = None;
                    self.ok_toast("已放行防火墙", "Firewall rule allowed");
                }
                Err(error) => self.toast_error(error),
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
            OpTag::AiConfig => match decode_reply::<AIConfig>(result) {
                Ok(config) => {
                    self.apply_ai_config(&config);
                    self.ai_config_err = None;
                }
                Err(error) => self.ai_config_err = Some(error),
            },
            OpTag::AiSaveConfig { .. } => match decode_reply::<AIConfig>(result) {
                Ok(config) => {
                    self.apply_ai_config(&config);
                    self.ai_config_err = None;
                    self.ai_key_draft.clear();
                    self.ai_clear_key = false;
                    self.ai_err = None;
                    self.ok_toast("AI 配置已保存", "AI configuration saved");
                }
                Err(error) => self.toast_error(error),
            },
            OpTag::AiModels { .. } => match decode_reply::<Vec<AIModel>>(result) {
                Ok(models) => {
                    let count = models.len();
                    self.ai_models = models;
                    self.ai_models_err = None;
                    self.ok_toast("模型列表已更新", "Model list refreshed");
                    self.push_toast(format!("{count} models"), ToastKind::Success);
                }
                Err(error) => {
                    self.ai_models_err = Some(error.clone());
                    self.toast_error(error);
                }
            },
            OpTag::AiSnapshot { .. } => match decode_reply::<AISnapshot>(result) {
                Ok(mut snapshot) => {
                    if snapshot.entries_unchanged {
                        if let Some(previous) = &self.ai_snapshot {
                            if previous.entries_version == snapshot.entries_version {
                                snapshot.entries = previous.entries.clone();
                            }
                        }
                    }
                    self.ai_snapshot = Some(snapshot);
                    self.ai_err = None;
                }
                Err(error) => {
                    self.ai_snapshot = None;
                    self.ai_err = Some(error);
                }
            },
            OpTag::AiSend { .. } => match result {
                Ok(_) => {
                    self.ai_key_draft.clear();
                    self.ai_input.clear();
                    self.ok_toast("消息已发送", "Message sent");
                    self.start_op(OpTag::AiSnapshot { entries_version: 0 });
                }
                Err(error) => {
                    let text = describe_error(&error);
                    self.ai_err = Some(text.clone());
                    self.toast_error(text);
                    self.start_op(OpTag::AiSnapshot { entries_version: 0 });
                }
            },
            OpTag::AiCancel => match result {
                Ok(_) => {
                    self.ok_toast("已取消生成", "Generation cancelled");
                    self.start_op(OpTag::AiSnapshot { entries_version: 0 });
                }
                Err(error) => self.toast_error(describe_error(&error)),
            },
            OpTag::AiDecide { id, allow } => match result {
                Ok(_) => {
                    self.ok_toast(
                        if allow {
                            "已允许工具调用"
                        } else {
                            "已拒绝工具调用"
                        },
                        if allow {
                            "Tool call approved"
                        } else {
                            "Tool call denied"
                        },
                    );
                    self.ai_snapshot = None;
                    self.start_op(OpTag::AiSnapshot { entries_version: 0 });
                    self.push_toast(format!("{id}: {allow}"), ToastKind::Success);
                }
                Err(error) => self.toast_error(describe_error(&error)),
            },
            OpTag::AiClearHistory => match result {
                Ok(_) => {
                    self.ai_snapshot = None;
                    self.ai_models.clear();
                    self.ok_toast("对话历史已清空", "Conversation history cleared");
                    self.start_op(OpTag::AiSnapshot { entries_version: 0 });
                }
                Err(error) => self.toast_error(describe_error(&error)),
            },
            OpTag::AiTestConnection => match result {
                Ok(value) => {
                    let text = match value {
                        Value::String(message) => message,
                        other => summarize_json(&other, 300),
                    };
                    self.ai_test_result = Some(text);
                    self.ai_err = None;
                }
                Err(error) => {
                    let text = describe_error(&error);
                    self.ai_test_result = Some(text.clone());
                    self.toast_error(text);
                }
            },
            OpTag::AiMcpStatus => match decode_reply::<AIMCPStatus>(result) {
                Ok(status) => {
                    self.ai_mcp_status = Some(status);
                    self.ai_mcp_err = None;
                }
                Err(error) => {
                    self.ai_mcp_err = Some(error);
                }
            },
            OpTag::AiEnableMcp { .. } => match decode_reply::<AIMCPConnection>(result) {
                Ok(connection) => {
                    self.ai_mcp_status = Some(connection.status);
                    self.ai_mcp_token = Some(connection.token);
                    self.ai_mcp_err = None;
                    self.ok_toast("MCP 服务已启用", "MCP server enabled");
                }
                Err(error) => self.toast_error(error),
            },
            OpTag::AiDisableMcp => match result {
                Ok(_) => {
                    if let Some(status) = self.ai_mcp_status.as_mut() {
                        status.enabled = false;
                        status.url.clear();
                    }
                    self.ai_mcp_token = None;
                    self.ok_toast("MCP 服务已停用", "MCP server disabled");
                    self.start_op(OpTag::AiMcpStatus);
                }
                Err(error) => self.toast_error(describe_error(&error)),
            },
        }
    }

    fn apply_ai_config(&mut self, config: &AIConfig) {
        self.ai_config = Some(config.clone());
        self.ai_protocol = if config.protocol.is_empty() {
            "openai".into()
        } else {
            config.protocol.clone()
        };
        self.ai_auth_mode = config.auth_mode.clone();
        self.ai_base_url = config.base_url.clone();
        self.ai_model = config.model.clone();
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
                        format!(
                            "{} · {}",
                            tr(lang, "已连接", "connected"),
                            self.handshake
                                .as_ref()
                                .map(|h| h.backend_version.clone())
                                .unwrap_or_default()
                        ),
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
                                    .tooltip(page.label(lang))
                                    .aria_label(page.label(lang));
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
                            Page::Diagnostics,
                            Page::Health,
                            Page::Mtu,
                            Page::Nat,
                            Page::Ai,
                        ] {
                            ui.sidebar_item(&mut target, page, page.label(lang))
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
                            if let Some(ms) = self.last_ping_ms {
                                ui.text(format!("ping {ms} ms · {} req", self.request_count))
                                    .text_sm()
                                    .muted();
                            }
                        });
                    }
                });
        });
        if target != self.page {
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
        let phase = self.engine_phase();
        TrayMenu::new()
            .item(TrayItem::new(
                "show",
                tr(lang, "显示 LinkPilot", "Show LinkPilot"),
            ))
            .separator()
            .item(
                TrayItem::new("start", tr(lang, "启动引擎", "Start engine"))
                    .disabled(!ready || phase == "running"),
            )
            .item(
                TrayItem::new("stop", tr(lang, "停止引擎", "Stop engine"))
                    .disabled(!ready || phase != "running"),
            )
            .separator()
            .item(TrayItem::new("quit", tr(lang, "退出", "Quit")))
    }

    fn tray_signature(&self) -> u8 {
        let zh = u8::from(self.lang == Lang::Zh);
        let ready = u8::from(self.connected());
        let running = u8::from(self.engine_phase() == "running");
        zh | (ready << 1) | (running << 2)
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
    fn ai_config_application_sets_form_fields() {
        let mut app = UiApp::new(None, None);
        app.apply_ai_config(&AIConfig {
            protocol: "anthropic".into(),
            auth_mode: "x-api-key".into(),
            base_url: "https://api.example".into(),
            model: "claude".into(),
            has_key: true,
        });
        assert_eq!(app.ai_protocol, "anthropic");
        assert_eq!(app.ai_base_url, "https://api.example");
        assert_eq!(app.ai_model, "claude");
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
            LoadKind::Blocked,
            LoadKind::Routing,
            LoadKind::RuleSets,
            LoadKind::Diagnostics,
            LoadKind::Nat,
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
    }
}
