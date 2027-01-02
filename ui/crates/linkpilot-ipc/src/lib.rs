//! `linkpilot-ipc` — stdio JSON-RPC 2.0 / JSONL client for the LinkPilot headless
//! Go backend introduced in CPUI Phase 0.
//!
//! - Transport: newline-delimited JSON on stdin/stdout; stderr is log-only.
//! - Framing: one JSON object per line, max request line 8 MiB on the backend.
//! - Lifecycle: spawn -> `system.handshake` -> requests / `event`s ->
//!   `system.shutdown` (or stdin EOF) -> exit.
//! - Concurrency: requests are independent; the backend handles them in
//!   parallel. A per-request `timeout_ms` expires on the backend and on the
//!   client (which also sends `$/cancel`).
//! - Large payloads: never inline; both sides exchange file paths and the
//!   owning process reads/writes the file.
//!
//! See `docs/cpui-phase0.md` for the full protocol description.

mod client;
mod env_compat;
mod error;
mod queue;
mod types;
mod validate;

pub use client::{discover_backend, BackendClient, BackendConfig, DEFAULT_TIMEOUT, MAX_TIMEOUT};
pub use env_compat::{env_var, env_var_string};
pub use error::{IpcError, RpcError};
pub use queue::WriteQueue;
pub use types::{
    AdapterFamilyHealth, AdapterRuntime, AdapterView, AppSettings, AppearanceDocument,
    AutostartStatus, BackendEvent, BlockedDomainEntry, BlockedDomainSnapshot, DNSCacheEntry,
    DNSCacheSnapshot, DNSClearRecordsResult, DNSDeleteCacheEntryResult, DNSEndpoint, DNSRecord,
    DNSRecordsQuery, DNSRecordsSnapshot, DNSResolverStatus, DNSStatusSnapshot,
    DNSTestResolveResult, DnsDomainRule, DnsHost, DnsRewriteRule, EngineSnapshot,
    EventNotification, HandshakeResult, LocalDoHStatus, LogEntryEvent, MCPConnection,
    NetworkCheck, NetworkDiagnosis, NetworkRepairActionResult, NetworkRepairResult,
    MCPPendingApproval, MCPPendingSnapshot, MCPStatus, Outbound, PingResult, PluginCapability,
    PluginCatalog, PluginCatalogPackage, PluginCatalogPlugin, PluginCatalogVersion,
    PluginConfigApplyFile, PluginConfigApplyResult, PluginConfigPreview, PluginConfigPreviewFile,
    PluginConfigRestoreFile, PluginConfigRestoreResult, PluginInfo, PluginListResult,
    PluginLogsResult, PluginManifest, PluginRepositoriesResult, PluginRepositoryInfo,
    PluginRepositoryInstallResult, PluginRepositoryRefreshResult, PluginRoutingApplyResult,
    PluginRoutingPreview, PluginRoutingRule, PluginRuntime, PluginTrustedKey,
    PluginTrustedKeysResult, PluginURLRewrite, PluginURLRewritePreview, PluginUninstallFailure,
    PluginUninstallPreview, PluginUninstallResult, PluginUninstallTarget, PluginUpdateInfo,
    PluginUpdatesResult, RoutingAnalyzeResult, RoutingConfigInput, RoutingConflict,
    RoutingConflictCounts, RoutingDiffConfigInput, RoutingDiffConflictDelta, RoutingDiffMovedRule,
    RoutingDiffResult, RoutingDiffRule, RoutingDiffRuleChange, RoutingDiffSummary,
    RoutingNormalizedInput, RoutingRule, RoutingRuleAnalysisEntry, RoutingRuleSetAnalysisEntry,
    RoutingRuleSetInput, RoutingSimulateResult, RoutingSimulationStep, RoutingSnapshot,
    RoutingTestMatchResult, RoutingTestRuleSetIssue, SettingsSnapshot, SystemAbout,
    TrafficClosedConnection, TrafficRankItem, TrafficRatePoint, TrafficRuleAttribution,
    TrafficRuleMetrics, TrafficRuleStat, TrafficStatsSnapshot, TrafficTotals, UpdateBackupSnapshot,
    UpdateBackupSummary, UpdateDownloadOptions, UpdateDownloadResult, UpdateHealthCheckResult,
    UpdateHealthEndpoint, UpdateHistoryEntry, UpdateHistorySnapshot, UpdatePartialSnapshot,
    UpdatePartialSummary, UpdateProgress, UpdateRecoverySnapshot, UpdateRecoveryState,
    UpdateRestoreResult, CLIENT_NAME, EVENT_TOPICS, NETWORK_REPAIR_ACTIONS, PHASE1_METHODS,
    PROTOCOL_VERSION,
};
pub use validate::{
    validate_directory_path, validate_dns_cache_entry_id, validate_dns_export,
    validate_dns_records_query, validate_network_repair_actions, validate_network_scope,
    validate_path, validate_plugin_config,
    validate_plugin_config_target, validate_plugin_id, validate_plugin_key_id,
    validate_plugin_log_tail, validate_plugin_outbound, validate_plugin_public_key,
    validate_plugin_repository_id, validate_plugin_repository_name, validate_plugin_repository_url,
    validate_plugin_url_rewrite_input, validate_plugin_version, validate_port, validate_required,
    validate_routing_config_input, validate_routing_diff_config, validate_routing_diff_input,
    validate_routing_simulate_input, validate_routing_test_input, validate_traffic_export,
    validate_update_backup_id, validate_update_release_tag, validate_url,
    MAX_DNS_CACHE_ENTRY_ID_LEN, MAX_DNS_EXPORT_RECORDS, MAX_DNS_RECORDS_QUERY_LEN, MAX_PATH_LEN,
    MAX_ROUTING_DIFF_RULE_ID_LEN, MAX_ROUTING_RULES, MAX_ROUTING_RULE_SETS,
    MAX_TRAFFIC_EXPORT_RECORDS, MAX_UPDATE_BACKUP_ID_LEN, MAX_UPDATE_TAG_LEN, MAX_URL_LEN,
    PLUGIN_CONFIG_MAX_BYTES, PLUGIN_LOG_TAIL_DEFAULT, PLUGIN_LOG_TAIL_MAX,
};
