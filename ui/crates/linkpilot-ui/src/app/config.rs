//! Settings normalization, draft diffing, appearance form helpers and `UiApp` state.

use super::*;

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
    "dns_rewrites",
    "dns_hosts",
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
    "local_doh_enabled",
    "local_doh_port",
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
    if crate::pages_prefs::canonical_dns_rewrites_for_compare(&old.dns_rewrites)
        != crate::pages_prefs::canonical_dns_rewrites_for_compare(&draft.dns_rewrites)
    {
        out.push("dns_rewrites");
    }
    if crate::pages_prefs::canonical_dns_hosts_for_compare(&old.dns_hosts)
        != crate::pages_prefs::canonical_dns_hosts_for_compare(&draft.dns_hosts)
    {
        out.push("dns_hosts");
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
    if old.local_doh_enabled != draft.local_doh_enabled {
        out.push("local_doh_enabled");
    }
    if old.local_doh_port != draft.local_doh_port {
        out.push("local_doh_port");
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
        "dns_rewrites" => draft.dns_rewrites = source.dns_rewrites.clone(),
        "dns_hosts" => draft.dns_hosts = source.dns_hosts.clone(),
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
        "local_doh_enabled" => draft.local_doh_enabled = source.local_doh_enabled,
        "local_doh_port" => draft.local_doh_port = source.local_doh_port,
        _ => {}
    }
}

pub(crate) struct UiApp {
    pub(crate) lang: Lang,
    pub(crate) lang_user_set: bool,
    pub(crate) dark: bool,
    pub(crate) applied_lang: Option<Lang>,
    pub(crate) applied_theme_key: Option<String>,
    pub(crate) applied_dwm_key: Option<String>,
    pub(crate) dwm_report: Option<DwmApplyReport>,
    pub(crate) background_cache_key: Option<String>,
    pub(crate) background_bitmap: Option<Bitmap>,
    pub(crate) background_notice: Option<String>,
    pub(crate) appearance_visual_cache: Option<(Value, Option<String>, Rc<AppearanceVisual>)>,
    pub(crate) page: Page,
    pub(crate) last_loaded_page: Option<Page>,
    pub(crate) overview_poll: OverviewPollState,
    pub(crate) throttle: BackgroundThrottle,
    pub(crate) logs_refresh_pending: bool,
    pub(crate) compact_nav: bool,

    pub(crate) started: bool,
    pub(crate) waker: Option<Waker>,
    pub(crate) tx: Sender<Msg>,
    pub(crate) rx: Receiver<Msg>,
    pub(crate) client: Option<BackendClient>,
    pub(crate) handshake: Option<HandshakeResult>,
    pub(crate) backend_pid: Option<u32>,
    pub(crate) backend_error: Option<String>,
    pub(crate) backend_not_found: Option<Vec<String>>,
    pub(crate) backend_closed: Option<String>,
    pub(crate) connect_ms: Option<u64>,
    pub(crate) inflight: HashSet<LoadKind>,
    pub(crate) mutating: usize,
    pub(crate) engine_busy: Option<EngineBusy>,
    pub(crate) queue: WriteQueue,

    pub(crate) instance: Option<SingleInstance>,
    pub(crate) instance_error: Option<String>,
    pub(crate) tray: Option<Tray>,
    pub(crate) tray_tried: bool,
    pub(crate) tray_error: Option<String>,
    pub(crate) tray_menu_sig: u8,
    pub(crate) quitting: bool,
    pub(crate) hide_pending: bool,
    pub(crate) tray_status: Option<TraySnapshot>,

    pub(crate) settings: Option<SettingsSnapshot>,
    pub(crate) settings_err: Option<String>,
    pub(crate) settings_draft: Option<AppSettings>,
    pub(crate) socks_port_text: String,
    pub(crate) http_port_text: String,
    pub(crate) update_channel_text: String,
    pub(crate) dns_servers_text: String,
    pub(crate) doh_servers_text: String,
    pub(crate) dot_servers_text: String,
    pub(crate) dns_adapter_id_text: String,
    pub(crate) local_doh_port_text: String,
    pub(crate) autostart: Option<AutostartStatus>,
    pub(crate) autostart_err: Option<String>,
    pub(crate) engine: Option<EngineSnapshot>,
    pub(crate) engine_err: Option<String>,
    pub(crate) engine_unavailable: bool,
    pub(crate) scheduling: SchedulingState,
    pub(crate) engine_start_mode_draft: Option<String>,
    pub(crate) adapters: Vec<AdapterView>,
    pub(crate) adapters_err: Option<String>,
    pub(crate) connections_ui: ConnectionsUi,
    pub(crate) traffic_ui: TrafficUi,
    pub(crate) dns_records_ui: DnsRecordsUi,
    pub(crate) dns_status_ui: DnsStatusUi,
    pub(crate) dns_test_ui: DnsTestUi,
    pub(crate) dns_ui: DnsUi,
    pub(crate) settings_ui: SettingsUi,
    pub(crate) diagnostics_ui: DiagnosticsUi,
    pub(crate) blocked: Option<BlockedDomainSnapshot>,
    pub(crate) blocked_err: Option<String>,
    pub(crate) blocked_filter: String,
    pub(crate) blocked_adapter_draft: String,
    pub(crate) blocked_domain_draft: String,
    pub(crate) blocked_page: usize,
    pub(crate) routing_ui: RoutingUi,
    pub(crate) routing_test_ui: RoutingTestUi,
    pub(crate) routing_tools_ui: RoutingToolsUi,
    pub(crate) rulesets_ui: RulesetsUi,
    pub(crate) plugins_ui: PluginsUi,
    pub(crate) diagnostics: Option<DiagnosticSnapshot>,
    pub(crate) diagnostics_err: Option<String>,
    pub(crate) diag_selected: HashSet<String>,
    pub(crate) logs: Option<SupportLogSnapshot>,
    pub(crate) logs_err: Option<String>,
    pub(crate) logs_export_path: String,
    pub(crate) logs_open_err: Option<String>,
    pub(crate) mtu_current: Option<MTUInfo>,
    pub(crate) mtu_result: Option<MTUResult>,
    pub(crate) mtu_err: Option<String>,
    pub(crate) mtu_adapter_id: String,
    pub(crate) mtu_target: String,
    pub(crate) mtu_apply_msg: Option<String>,
    pub(crate) tun: Option<TunPreflightSnapshot>,
    pub(crate) tun_err: Option<String>,
    pub(crate) wfp_result: Option<WFPRepairResult>,
    pub(crate) wfp_err: Option<String>,
    pub(crate) dns_cache_busy: bool,
    pub(crate) dns_domain_rule_domain: String,
    pub(crate) dns_domain_rule_server: String,
    pub(crate) dns_domain_rule_address_family: String,
    pub(crate) dns_domain_rule_err: Option<String>,
    pub(crate) dns_rewrite_pattern: String,
    pub(crate) dns_rewrite_targets: String,
    pub(crate) dns_rewrite_err: Option<String>,
    pub(crate) dns_rewrite_rule_target_inputs: Vec<String>,
    pub(crate) dns_history_query: String,
    pub(crate) dns_history_type: DnsRecordTypeFilter,
    pub(crate) dns_history_outcome: DnsOutcomeFilter,
    pub(crate) dns_cache_ui: DnsCacheUi,
    pub(crate) dns_export_ui: DnsExportUi,
    pub(crate) traffic_export_ui: TrafficExportUi,
    pub(crate) appearance: Option<AppearanceDocument>,
    pub(crate) appearance_err: Option<String>,
    pub(crate) appearance_base: Value,
    pub(crate) appearance_editor: String,
    pub(crate) appearance_editor_dirty: bool,
    pub(crate) appearance_local_error: Option<String>,
    pub(crate) appearance_dirty: bool,
    pub(crate) appearance_preset: String,
    pub(crate) appearance_material: String,
    pub(crate) appearance_panel_material: String,
    pub(crate) appearance_accent: String,
    pub(crate) appearance_custom_accent: String,
    pub(crate) appearance_background: String,
    pub(crate) appearance_wallpaper_path: String,
    pub(crate) appearance_preview: Option<Bitmap>,
    pub(crate) mcp_status: Option<MCPStatus>,
    pub(crate) mcp_err: Option<String>,
    pub(crate) mcp_port: String,
    pub(crate) mcp_read_only: bool,
    pub(crate) mcp_token: Option<String>,
    pub(crate) mcp_pending: Vec<MCPPendingApproval>,
    pub(crate) mcp_pending_loaded: bool,
    pub(crate) mcp_pending_err: Option<String>,
    pub(crate) about: Option<SystemAbout>,
    pub(crate) about_err: Option<String>,
    pub(crate) update_result: Option<UpdateCheckResult>,
    pub(crate) update_release_raw: Option<Value>,
    pub(crate) update_err: Option<String>,
    pub(crate) update_progress: Option<UpdateProgress>,
    pub(crate) update_downloaded_path: Option<String>,
    pub(crate) update_download_result: Option<UpdateDownloadResult>,
    pub(crate) update_health: Option<UpdateHealthCheckResult>,
    pub(crate) update_health_err: Option<String>,
    pub(crate) update_history: Option<UpdateHistorySnapshot>,
    pub(crate) update_history_err: Option<String>,
    pub(crate) update_backups: Option<UpdateBackupSnapshot>,
    pub(crate) update_backups_err: Option<String>,
    pub(crate) update_partials: Option<UpdatePartialSnapshot>,
    pub(crate) update_partials_err: Option<String>,
    pub(crate) update_recovery: Option<UpdateRecoverySnapshot>,
    pub(crate) update_recovery_err: Option<String>,
    pub(crate) update_backup_pending: Option<UpdateBackupPending>,
    pub(crate) events: VecDeque<EventLogEntry>,
    pub(crate) toasts: Vec<(String, ToastKind)>,
}

impl UiApp {
    /// Whether the saved "hide virtual adapters" preference is active. Before
    /// the first settings snapshot arrives, match the backend default (on).
    pub(crate) fn hide_virtual_adapters_enabled(&self) -> bool {
        self.settings
            .as_ref()
            .map(|snapshot| snapshot.settings.hide_virtual_adapters)
            .unwrap_or(true)
    }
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
        get("customAccent", "#0F6FD1"),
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
