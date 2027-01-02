//! Shared shell state types, load/operation tags and IPC messages.

use super::*;

// ---------------------------------------------------------------------------
// Load / operation plumbing
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum LoadKind {
    Settings,
    Autostart,
    Engine,
    Tray,
    Adapters,
    Connections,
    TrafficStats,
    DnsRecords,
    DnsStatus,
    Blocked,
    /// Routing snapshots load lazily through `OpTag::RoutingMeta`; kept so the
    /// deferred load kind stays aligned with the other pages.
    #[allow(dead_code)]
    Routing,
    RuleSets,
    Diagnostics,
    NetworkCheck,
    Tun,
    Logs,
    About,
    Updater,
    UpdateHistory,
    UpdateBackups,
    UpdatePartials,
    UpdateRecovery,
    Appearance,
    Plugins,
    PluginTrustedKeys,
    PluginRepositories,
    PluginCatalog,
}

/// Requests shared by every page when connecting or pressing Refresh.
/// Page-specific snapshots are loaded lazily in `load_page`.
pub(crate) const STARTUP_LOADS: [LoadKind; 5] = [
    LoadKind::Settings,
    LoadKind::Engine,
    LoadKind::Tray,
    LoadKind::Adapters,
    LoadKind::Appearance,
];

/// Live speed refresh cadence while the Overview page is visible.
pub(crate) const OVERVIEW_SPEED_POLL_INTERVAL: Duration = Duration::from_millis(1000);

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

pub(crate) fn overview_poll_allowed(page: Page, connected: bool) -> bool {
    page == Page::Overview && connected
}

pub(crate) fn connected_status_text(lang: Lang) -> &'static str {
    tr(lang, "已连接", "connected")
}

impl LoadKind {
    pub(crate) fn label(self) -> &'static str {
        match self {
            LoadKind::Settings => "settings",
            LoadKind::Autostart => "autostart",
            LoadKind::Engine => "engine",
            LoadKind::Tray => "tray",
            LoadKind::Adapters => "adapters",
            LoadKind::Connections => "connections",
            LoadKind::TrafficStats => "traffic-stats",
            LoadKind::DnsRecords => "dns-records",
            LoadKind::DnsStatus => "dns-status",
            LoadKind::Blocked => "blocked",
            LoadKind::Routing => "routing",
            LoadKind::RuleSets => "rulesets",
            LoadKind::Diagnostics => "diagnostics",
            LoadKind::NetworkCheck => "network-check",
            LoadKind::Tun => "tun",
            LoadKind::Logs => "logs",
            LoadKind::About => "about",
            LoadKind::Updater => "updater",
            LoadKind::UpdateHistory => "update-history",
            LoadKind::UpdateBackups => "update-backups",
            LoadKind::UpdatePartials => "update-partials",
            LoadKind::UpdateRecovery => "update-recovery",
            LoadKind::Appearance => "appearance",
            LoadKind::Plugins => "plugins",
            LoadKind::PluginTrustedKeys => "plugin-trusted-keys",
            LoadKind::PluginRepositories => "plugin-repositories",
            LoadKind::PluginCatalog => "plugin-catalog",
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
    Created,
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

#[derive(Default)]
pub(crate) struct RoutingTestUi {
    pub open: bool,
    pub domain: String,
    pub ip: String,
    pub process_name: String,
    pub port: String,
    pub loading: bool,
    pub result: Option<RoutingTestMatchResult>,
    pub error: String,
}

pub(crate) struct RoutingToolsUi {
    pub open: bool,
    pub baseline: Option<RoutingDiffConfigInput>,
    pub drafts_generation: u64,
    pub drafts_request: u64,
    pub analyze_loading: bool,
    pub analyze: Option<RoutingAnalyzeResult>,
    pub analyze_error: String,
    pub diff_loading: bool,
    pub diff: Option<RoutingDiffResult>,
    pub diff_error: String,
    pub sim_domain: String,
    pub sim_ip: String,
    pub sim_process: String,
    pub sim_port: String,
    pub sim_generation: u64,
    pub sim_request: u64,
    pub sim_loading: bool,
    pub sim: Option<RoutingSimulateResult>,
    pub sim_error: String,
}

impl Default for RoutingToolsUi {
    fn default() -> Self {
        Self {
            open: true,
            baseline: None,
            drafts_generation: 0,
            drafts_request: 0,
            analyze_loading: false,
            analyze: None,
            analyze_error: String::new(),
            diff_loading: false,
            diff: None,
            diff_error: String::new(),
            sim_domain: String::new(),
            sim_ip: String::new(),
            sim_process: String::new(),
            sim_port: String::new(),
            sim_generation: 0,
            sim_request: 0,
            sim_loading: false,
            sim: None,
            sim_error: String::new(),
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

pub(crate) struct PluginsUi {
    pub plugins: Vec<PluginInfo>,
    pub loading: bool,
    pub loaded_once: bool,
    pub load_error: String,
    pub keys: Vec<PluginTrustedKey>,
    pub keys_loading: bool,
    pub keys_loaded_once: bool,
    pub keys_error: String,
    pub selected_id: String,
    pub busy_id: String,
    pub action_error: String,
    pub install_path: String,
    pub install_error: String,
    pub installing: bool,
    pub config_draft: HashMap<String, String>,
    pub config_for_id: String,
    pub config_error: String,
    pub config_saving: bool,
    pub outbound: String,
    pub preview: Option<PluginRoutingPreview>,
    pub preview_diff: PluginRuleDiff,
    pub preview_for_id: String,
    pub preview_outbound: String,
    pub preview_loading: bool,
    pub preview_error: String,
    pub preview_request: u64,
    pub apply_result: Option<PluginRoutingApplyResult>,
    pub apply_error: String,
    pub applying: bool,
    pub logs: String,
    pub logs_for_id: String,
    pub logs_loading: bool,
    pub logs_error: String,
    pub logs_request: u64,
    pub key_id_draft: String,
    pub public_key_draft: String,
    pub key_comment_draft: String,
    pub key_error: String,
    pub key_trusting: bool,
    pub untrust_busy_key: String,
    pub uninstall_target: Option<(String, String)>,
    pub uninstall_error: String,
    pub apply_target: Option<(String, String)>,
    pub untrust_target: Option<(String, String)>,
    pub files_preview: Option<PluginConfigPreview>,
    pub files_for_id: String,
    pub files_preview_loading: bool,
    pub files_preview_error: String,
    pub files_request: u64,
    pub files_apply_result: Option<PluginConfigApplyResult>,
    pub files_restore_result: Option<PluginConfigRestoreResult>,
    pub files_action_error: String,
    pub files_applying: bool,
    pub files_restoring: bool,
    pub files_apply_target: Option<PluginConfigDialogTarget>,
    pub files_apply_force: bool,
    pub files_restore_target: Option<PluginConfigDialogTarget>,
    pub files_restore_force: bool,
    pub url_input: String,
    pub url_preview: Option<PluginURLRewritePreview>,
    pub url_preview_loading: bool,
    pub url_preview_error: String,
    pub url_preview_request: u64,
    pub repositories: Vec<PluginRepositoryInfo>,
    pub repos_loading: bool,
    pub repos_loaded_once: bool,
    pub repos_error: String,
    pub repo_url_draft: String,
    pub repo_id_draft: String,
    pub repo_name_draft: String,
    pub repo_error: String,
    pub repo_busy: bool,
    pub repo_removing_id: String,
    pub repo_refreshing: bool,
    pub repos_warnings: Vec<String>,
    pub catalog_plugins: Vec<PluginCatalogPlugin>,
    pub catalog_warnings: Vec<String>,
    pub catalog_loading: bool,
    pub catalog_loaded_once: bool,
    pub catalog_error: String,
    pub catalog_refreshing: bool,
    pub catalog_versions: HashMap<String, String>,
    pub repo_install_busy_id: String,
    pub repo_install_error: String,
    pub updates: Vec<PluginUpdateInfo>,
    pub updates_loading: bool,
    pub updates_loaded_once: bool,
    pub updates_error: String,
    pub uninstall_preview: Option<PluginUninstallPreview>,
    pub uninstall_preview_for_id: String,
    pub uninstall_preview_loading: bool,
    pub uninstall_preview_error: String,
    pub uninstall_restore_config: bool,
    pub uninstall_result: Option<PluginUninstallResult>,
}

/// Confirmation dialog target for `config.files` apply/restore. An empty
/// `target` means restoring every managed target for the plugin.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PluginConfigDialogTarget {
    pub id: String,
    pub name: String,
    pub target: String,
    pub display: String,
}

impl Default for PluginsUi {
    fn default() -> Self {
        Self {
            plugins: Vec::new(),
            loading: true,
            loaded_once: false,
            load_error: String::new(),
            keys: Vec::new(),
            keys_loading: true,
            keys_loaded_once: false,
            keys_error: String::new(),
            selected_id: String::new(),
            busy_id: String::new(),
            action_error: String::new(),
            install_path: String::new(),
            install_error: String::new(),
            installing: false,
            config_draft: HashMap::new(),
            config_for_id: String::new(),
            config_error: String::new(),
            config_saving: false,
            outbound: "aggregation".into(),
            preview: None,
            preview_diff: PluginRuleDiff::default(),
            preview_for_id: String::new(),
            preview_outbound: String::new(),
            preview_loading: false,
            preview_error: String::new(),
            preview_request: 0,
            apply_result: None,
            apply_error: String::new(),
            applying: false,
            logs: String::new(),
            logs_for_id: String::new(),
            logs_loading: false,
            logs_error: String::new(),
            logs_request: 0,
            key_id_draft: String::new(),
            public_key_draft: String::new(),
            key_comment_draft: String::new(),
            key_error: String::new(),
            key_trusting: false,
            untrust_busy_key: String::new(),
            uninstall_target: None,
            uninstall_error: String::new(),
            apply_target: None,
            untrust_target: None,
            files_preview: None,
            files_for_id: String::new(),
            files_preview_loading: false,
            files_preview_error: String::new(),
            files_request: 0,
            files_apply_result: None,
            files_restore_result: None,
            files_action_error: String::new(),
            files_applying: false,
            files_restoring: false,
            files_apply_target: None,
            files_apply_force: false,
            files_restore_target: None,
            files_restore_force: false,
            url_input: String::new(),
            url_preview: None,
            url_preview_loading: false,
            url_preview_error: String::new(),
            url_preview_request: 0,
            repositories: Vec::new(),
            repos_loading: true,
            repos_loaded_once: false,
            repos_error: String::new(),
            repo_url_draft: String::new(),
            repo_id_draft: String::new(),
            repo_name_draft: String::new(),
            repo_error: String::new(),
            repo_busy: false,
            repo_removing_id: String::new(),
            repo_refreshing: false,
            repos_warnings: Vec::new(),
            catalog_plugins: Vec::new(),
            catalog_warnings: Vec::new(),
            catalog_loading: true,
            catalog_loaded_once: false,
            catalog_error: String::new(),
            catalog_refreshing: false,
            catalog_versions: HashMap::new(),
            repo_install_busy_id: String::new(),
            repo_install_error: String::new(),
            updates: Vec::new(),
            updates_loading: false,
            updates_loaded_once: false,
            updates_error: String::new(),
            uninstall_preview: None,
            uninstall_preview_for_id: String::new(),
            uninstall_preview_loading: false,
            uninstall_preview_error: String::new(),
            uninstall_restore_config: false,
            uninstall_result: None,
        }
    }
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

#[derive(Default)]
pub(crate) struct TrafficStatsUi {
    pub snapshot: TrafficStatsSnapshot,
    pub has_snapshot: bool,
    pub loading: bool,
    pub refreshing: bool,
    pub request_active: bool,
    pub error: String,
    pub error_announced: bool,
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
    pub stats: TrafficStatsUi,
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
                key: ConnectionSortKey::Created,
                ascending: false,
            },
            request_active: false,
            poll_generation: 0,
            context_menu_id: None,
            quick_rule: None,
            quick_rule_open: false,
            quick_rule_request: 0,
            stats: TrafficStatsUi::default(),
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
    pub page: usize,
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
            page: 0,
        }
    }
}

#[derive(Clone)]
pub(crate) struct DnsStatusUi {
    pub snapshot: DNSStatusSnapshot,
    pub has_snapshot: bool,
    pub loading: bool,
    pub refreshing: bool,
    pub error: String,
    pub error_announced: bool,
    pub request_active: bool,
}

impl Default for DnsStatusUi {
    fn default() -> Self {
        Self {
            snapshot: DNSStatusSnapshot::default(),
            has_snapshot: false,
            loading: true,
            refreshing: false,
            error: String::new(),
            error_announced: false,
            request_active: false,
        }
    }
}

pub(crate) struct DnsTestUi {
    pub open: bool,
    pub domain: String,
    pub loading: bool,
    pub result: Option<DNSTestResolveResult>,
    pub error: String,
}

impl Default for DnsTestUi {
    fn default() -> Self {
        Self {
            open: false,
            domain: "example.com".into(),
            loading: false,
            result: None,
            error: String::new(),
        }
    }
}

#[derive(Default)]
pub(crate) struct DnsCacheUi {
    pub open: bool,
    pub snapshot: DNSCacheSnapshot,
    pub has_snapshot: bool,
    pub loading: bool,
    pub refreshing: bool,
    pub error: String,
    pub query: String,
    pub deleting_id: String,
    pub delete_error: Option<String>,
    pub request: u64,
}

#[derive(Default)]
pub(crate) struct DnsExportUi {
    pub open: bool,
    pub format: String,
    pub scope: String,
    pub path: String,
    pub pending: bool,
    pub error: Option<String>,
}

/// Session-only view preferences for the first-level Traffic page. Values reset
/// when the shell reconnects to a backend or restarts.
#[derive(Default)]
pub(crate) struct TrafficUi {
    pub tab: TrafficTab,
    pub trend_range: TrafficTrendRange,
    pub detail_sort_key: TrafficDetailSortKey,
    /// `false` keeps the newest/tallest rows first by default.
    pub detail_sort_ascending: bool,
    pub detail_query: String,
    pub detail_process: String,
    pub detail_domain: String,
    pub detail_outbound: String,
    pub detail_adapter: String,
    pub detail_page: usize,
    pub ranks_expanded: bool,
}

#[derive(Default)]
pub(crate) struct TrafficExportUi {
    pub open: bool,
    pub format: String,
    pub scope: String,
    pub path: String,
    pub pending: bool,
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum DnsTab {
    #[default]
    General,
    DomainRules,
    Rewrites,
    History,
}

#[derive(Default)]
pub(crate) struct DnsUi {
    pub active_tab: DnsTab,
    /// First-enable risk/consent dialog for local DoH / Chrome policy.
    pub local_doh_consent_open: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SettingsTab {
    #[default]
    General,
    Appearance,
    About,
    Mcp,
}

impl SettingsTab {
    /// Maps legacy `appearance` / `about` / `update` / `mcp` page aliases to
    /// the tab that hosts them inside the merged Settings page.
    pub(crate) fn from_page_alias(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "appearance" => Some(SettingsTab::Appearance),
            "about" | "updates" | "update" => Some(SettingsTab::About),
            "mcp" | "ai" | "assistant" => Some(SettingsTab::Mcp),
            _ => None,
        }
    }
}

#[derive(Default)]
pub(crate) struct SettingsUi {
    pub active_tab: SettingsTab,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum DiagnosticsTab {
    #[default]
    Diagnostics,
    Health,
    Mtu,
}

impl DiagnosticsTab {
    /// Maps legacy `health` / `tun` / `wfp` / `mtu` page aliases to the tab
    /// that hosts them inside the merged Diagnostics page.
    pub(crate) fn from_page_alias(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "health" | "tun" | "wfp" => Some(DiagnosticsTab::Health),
            "mtu" => Some(DiagnosticsTab::Mtu),
            _ => None,
        }
    }
}

#[derive(Default)]
pub(crate) struct DiagnosticsUi {
    pub active_tab: DiagnosticsTab,
    pub events_page: usize,
    pub network_check: NetworkCheckUi,
}

/// State for the read-only network self-check and the conservative repair flow.
#[derive(Clone, Default)]
pub(crate) struct NetworkCheckUi {
    pub diagnosis: Option<NetworkDiagnosis>,
    pub error: Option<String>,
    pub repair_confirm_open: bool,
    pub repairing: bool,
    pub repair_result: Option<NetworkRepairResult>,
    pub repair_error: Option<String>,
}

static NEXT_UI_ID: AtomicU64 = AtomicU64::new(1);

pub(crate) fn new_ui_id() -> String {
    format!("ui-{}", NEXT_UI_ID.fetch_add(1, Ordering::Relaxed))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EngineBusy {
    Start,
    Stop,
    Restart,
}

/// Which confirmation dialog owns a pre-update backup action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum UpdateBackupPending {
    Restore(String),
    Delete(String),
}

#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)]
pub(crate) enum OpTag {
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
    RoutingTestMatch {
        domain: String,
        ip: String,
        process_name: String,
        port: Option<u16>,
    },
    RoutingAnalyze {
        config: RoutingConfigInput,
        request: u64,
    },
    RoutingSimulate {
        config: RoutingConfigInput,
        domain: String,
        ip: String,
        process_name: String,
        port: Option<u16>,
        request: u64,
    },
    RoutingDiff {
        before: RoutingDiffConfigInput,
        after: RoutingDiffConfigInput,
        request: u64,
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
    NetworkRepair {
        actions: Vec<String>,
    },
    DnsClearCache,
    DnsClearRecords,
    DnsCacheEntries {
        request: u64,
    },
    DnsDeleteCacheEntry {
        id: String,
        request: u64,
    },
    DnsExportRecords {
        path: String,
        format: String,
        records: Vec<DNSRecord>,
    },
    DnsExportRecordsPage {
        path: String,
        format: String,
        query: DNSRecordsQuery,
    },
    EngineExportTrafficStats {
        path: String,
        format: String,
        rows: Vec<TrafficClosedConnection>,
    },
    DnsTestResolve {
        domain: String,
    },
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
        skip_health_check: bool,
    },
    UpdaterHealthCheck {
        release: Option<Value>,
    },
    UpdaterClearHistory,
    UpdaterRestoreBackup {
        id: String,
    },
    UpdaterDeleteBackup {
        id: String,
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
    PluginInstall {
        source: String,
    },
    PluginEnable {
        id: String,
    },
    PluginDisable {
        id: String,
    },
    PluginConfigure {
        id: String,
        config: Value,
    },
    PluginUninstall {
        id: String,
    },
    PluginPreviewRules {
        id: String,
        outbound: String,
        request: u64,
    },
    PluginApplyRules {
        id: String,
        outbound: String,
    },
    PluginPreviewConfig {
        id: String,
        request: u64,
    },
    PluginPreviewURLRewrite {
        url: String,
        request: u64,
    },
    PluginApplyConfig {
        id: String,
        force: bool,
    },
    PluginRestoreConfig {
        id: String,
        target: Option<String>,
        force: bool,
    },
    PluginLogs {
        id: String,
        tail_bytes: Option<usize>,
        request: u64,
    },
    PluginTrustKey {
        key_id: String,
        public_key: String,
        comment: String,
    },
    PluginUntrustKey {
        key_id: String,
    },
    PluginRepositoryAdd {
        url: String,
        id: String,
        name: String,
    },
    PluginRepositoryRemove {
        id: String,
    },
    PluginRefreshRepositories {
        id: Option<String>,
    },
    PluginCatalog {
        refresh: bool,
        request: u64,
    },
    PluginInstallFromRepository {
        id: String,
        version: Option<String>,
    },
    PluginUpgradeFromRepository {
        id: String,
    },
    PluginCheckUpdates,
    PluginPreviewUninstall {
        id: String,
    },
    PluginUninstallRestore {
        id: String,
    },
}

impl OpTag {
    pub(crate) fn engine_busy(&self) -> Option<EngineBusy> {
        match self {
            OpTag::EngineStart { .. } => Some(EngineBusy::Start),
            OpTag::EngineStop => Some(EngineBusy::Stop),
            OpTag::EngineRestart => Some(EngineBusy::Restart),
            _ => None,
        }
    }

    pub(crate) fn label(&self) -> &'static str {
        match self {
            OpTag::SettingsUpdate { .. } => "settings.update",
            OpTag::SettingsSetAutostart(_) => "settings.setAutostart",
            OpTag::SettingsSetAutoStartEngine(_) => "settings.setAutoStartEngine",
            OpTag::EngineStart { .. } => "engine.start",
            OpTag::EngineStop => "engine.stop",
            OpTag::EngineRestart => "engine.restart",
            OpTag::EngineSaveScheduling { .. } => "engine.saveScheduling",
            OpTag::AdapterRefresh => "adapter.refresh",
            OpTag::BlockedAdd { .. } => "blockedDomains.add",
            OpTag::BlockedRemove { .. } => "blockedDomains.remove",
            OpTag::BlockedClear => "blockedDomains.clear",
            OpTag::RoutingSave { .. } => "routing.save",
            OpTag::RoutingValidate { .. } => "routing.validate",
            OpTag::RoutingTestMatch { .. } => "routing.testMatch",
            OpTag::RoutingAnalyze { .. } => "routing.analyze",
            OpTag::RoutingSimulate { .. } => "routing.simulate",
            OpTag::RoutingDiff { .. } => "routing.diff",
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
            OpTag::NetworkRepair { .. } => "network.repair",
            OpTag::DnsClearCache => "dns.clearCache",
            OpTag::DnsCacheEntries { .. } => "dns.cacheEntries",
            OpTag::DnsDeleteCacheEntry { .. } => "dns.deleteCacheEntry",
            OpTag::DnsExportRecords { .. } | OpTag::DnsExportRecordsPage { .. } => {
                "dns.exportRecords"
            }
            OpTag::EngineExportTrafficStats { .. } => "engine.exportTrafficStats",
            OpTag::DnsTestResolve { .. } => "dns.testResolve",
            OpTag::DnsClearRecords => "dns.clearRecords",
            OpTag::AppearanceUpdate { .. } => "appearance.update",
            OpTag::AppearanceImportWallpaper { .. } => "appearance.importWallpaper",
            OpTag::UpdaterCheck => "updater.check",
            OpTag::UpdaterDownload { .. } => "updater.download",
            OpTag::UpdaterHealthCheck { .. } => "updater.healthCheck",
            OpTag::UpdaterClearHistory => "updater.clearHistory",
            OpTag::UpdaterRestoreBackup { .. } => "updater.restoreBackup",
            OpTag::UpdaterDeleteBackup { .. } => "updater.deleteBackup",
            OpTag::UpdaterLaunchInstaller { .. } => "updater.launchInstaller",
            OpTag::HostOpenDirectory { .. } => "host.openDirectory",
            OpTag::HostOpenUrl { .. } => "host.openURL",
            OpTag::McpStatus => "mcp.status",
            OpTag::McpEnable { .. } => "mcp.enable",
            OpTag::McpDisable => "mcp.disable",
            OpTag::McpPending => "mcp.pending",
            OpTag::McpDecide { .. } => "mcp.decide",
            OpTag::PluginInstall { .. } => "plugins.install",
            OpTag::PluginEnable { .. } => "plugins.enable",
            OpTag::PluginDisable { .. } => "plugins.disable",
            OpTag::PluginConfigure { .. } => "plugins.configure",
            OpTag::PluginUninstall { .. } => "plugins.uninstall",
            OpTag::PluginPreviewRules { .. } => "plugins.previewRules",
            OpTag::PluginApplyRules { .. } => "plugins.applyRules",
            OpTag::PluginPreviewConfig { .. } => "plugins.previewConfig",
            OpTag::PluginPreviewURLRewrite { .. } => "plugins.previewUrlRewrite",
            OpTag::PluginApplyConfig { .. } => "plugins.applyConfig",
            OpTag::PluginRestoreConfig { .. } => "plugins.restoreConfig",
            OpTag::PluginLogs { .. } => "plugins.logs",
            OpTag::PluginTrustKey { .. } => "plugins.trustKey",
            OpTag::PluginUntrustKey { .. } => "plugins.untrustKey",
            OpTag::PluginRepositoryAdd { .. } => "plugins.repositoryAdd",
            OpTag::PluginRepositoryRemove { .. } => "plugins.repositoryRemove",
            OpTag::PluginRefreshRepositories { .. } => "plugins.refreshRepositories",
            OpTag::PluginCatalog { .. } => "plugins.catalog",
            OpTag::PluginInstallFromRepository { .. } => "plugins.installFromRepository",
            OpTag::PluginUpgradeFromRepository { .. } => "plugins.upgradeFromRepository",
            OpTag::PluginCheckUpdates => "plugins.checkUpdates",
            OpTag::PluginPreviewUninstall { .. } => "plugins.previewUninstall",
            OpTag::PluginUninstallRestore { .. } => "plugins.uninstall",
        }
    }
}

#[allow(clippy::large_enum_variant)]
pub(crate) enum Msg {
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
