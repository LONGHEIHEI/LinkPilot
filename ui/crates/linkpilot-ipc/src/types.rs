//! Wire types for the LinkPilot Phase 0 JSONL protocol.
//!
//! Field names match the Go struct tags in `desktop/internal/services` and
//! `desktop/internal/headless`. Unknown fields are ignored, and most fields
//! default on deserialization so additive backend changes do not break the UI.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Contract version negotiated by `system.handshake`.
pub const PROTOCOL_VERSION: i32 = 1;
/// Name this client sends in the handshake.
pub const CLIENT_NAME: &str = "linkpilot-ui";

/// Deserializes a missing or JSON `null` collection as `T::default()`.
/// Go marshals nil slices as `null`; the Rust UI treats them as empty.
fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + serde::Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HandshakeResult {
    pub protocol_version: i32,
    #[serde(default)]
    pub backend_version: String,
    #[serde(default)]
    pub go_version: String,
    #[serde(default)]
    pub os: String,
    #[serde(default)]
    pub arch: String,
    #[serde(default)]
    pub pid: u32,
    #[serde(default)]
    pub started_at: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub methods: Vec<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub events: Vec<String>,
    #[serde(default)]
    pub config_path: String,
}

/// A backend push notification: `{"method":"event","params":{...}}`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventNotification {
    pub topic: String,
    #[serde(default)]
    pub seq: u64,
    #[serde(default)]
    pub data: Value,
    #[serde(default)]
    pub emitted_at: String,
}

/// Payload of a `logs.entry` event: one readable support log entry.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct LogEntryEvent {
    pub time: String,
    pub level: String,
    pub source: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub event: String,
    pub message: String,
}

/// Messages produced by the reader thread.
#[derive(Debug, Clone)]
pub enum BackendEvent {
    /// A server-pushed event notification.
    Event(EventNotification),
    /// The stdout stream closed (process exited or crashed).
    Closed {
        code: Option<i32>,
        stderr_tail: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct WfpCompatibilityState {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub status: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub fingerprint: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct RoutingRule {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub disabled: bool,
    #[serde(skip_serializing_if = "is_zero_i32")]
    pub priority: i32,
    pub match_type: String,
    pub value: String,
    pub outbound: String,
}

/// One configured rule set that could not participate in a routing test match.
/// `reason` is a stable code: `disabled`, `not_downloaded`, `unreadable` or
/// `invalid_payload`.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct RoutingTestRuleSetIssue {
    pub id: String,
    pub name: String,
    pub reason: String,
}

/// `routing.testMatch` result. Mirrors `services.RoutingTestMatchResult`: the
/// first effective routing decision for a test connection using the saved
/// configuration, independent of whether the engine is running.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct RoutingTestMatchResult {
    pub matched: bool,
    /// `rule`, `rule_set` or `default`.
    pub matched_by: String,
    pub outbound: String,
    pub default_outbound: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub match_order: Vec<String>,
    pub rule_index: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule: Option<RoutingRule>,
    pub rule_set_id: String,
    pub rule_set_name: String,
    pub rule_set_entry_kind: String,
    pub rule_set_entry_value: String,
    /// `manual_rule`, `rule_set` or `default`.
    pub reason_code: String,
    pub reason: String,
    pub port_ignored: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    pub unavailable_rule_sets: Vec<RoutingTestRuleSetIssue>,
}

/// Minimal external rule-set input for the read-only routing tools. Mirrors
/// the user-intent fields of `services.RuleSet`; ingestion status fields are
/// never sent by the tools client and are ignored by the backend.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct RoutingRuleSetInput {
    pub id: String,
    pub name: String,
    pub url: String,
    pub outbound: String,
    #[serde(skip_serializing_if = "is_zero_i32")]
    pub priority: i32,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub disabled: bool,
}

/// Optional draft routing configuration for `routing.analyze` and
/// `routing.simulate`. A missing field falls back to the saved setting of the
/// same name; nothing is persisted.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct RoutingConfigInput {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rules: Option<Vec<RoutingRule>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub match_order: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_outbound: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule_sets: Option<Vec<RoutingRuleSetInput>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct RoutingConflictCounts {
    pub total: i32,
    pub error_count: i32,
    pub warning_count: i32,
    pub info_count: i32,
    pub duplicate_count: i32,
    pub shadowed_count: i32,
    pub overlap_count: i32,
    pub rule_set_overlap_count: i32,
}

/// One conservative rule or rule-set conflict. Rule indexes are 1-based
/// positions in the canonical evaluated ordering.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct RoutingConflict {
    pub id: String,
    pub kind: String,
    pub severity: String,
    pub code: String,
    pub resolution: String,
    #[serde(skip_serializing_if = "is_zero_i32")]
    pub rule_index: i32,
    #[serde(skip_serializing_if = "is_zero_i32")]
    pub other_rule_index: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule: Option<RoutingRule>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub other_rule: Option<RoutingRule>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub outbound: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub other_outbound: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub rule_set_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub rule_set_name: String,
    #[serde(skip_serializing_if = "is_zero_i32")]
    pub rule_set_priority: i32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub other_rule_set_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub other_rule_set_name: String,
    #[serde(skip_serializing_if = "is_zero_i32")]
    pub other_rule_set_priority: i32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub entry_kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub entry_value: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub other_entry_kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub other_entry_value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct RoutingRuleAnalysisEntry {
    pub index: i32,
    pub rule: RoutingRule,
    pub priority: i32,
    pub evaluated: bool,
    #[serde(deserialize_with = "null_as_default")]
    pub conflict_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct RoutingRuleSetAnalysisEntry {
    pub id: String,
    pub name: String,
    pub outbound: String,
    pub priority: i32,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub disabled: bool,
    pub evaluated: bool,
    #[serde(skip_serializing_if = "is_zero_i32")]
    pub evaluation_order: i32,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct RoutingAnalyzeResult {
    pub config_source: String,
    #[serde(deserialize_with = "null_as_default")]
    pub match_order: Vec<String>,
    pub default_outbound: String,
    #[serde(deserialize_with = "null_as_default")]
    pub rules: Vec<RoutingRuleAnalysisEntry>,
    #[serde(deserialize_with = "null_as_default")]
    pub rule_sets: Vec<RoutingRuleSetAnalysisEntry>,
    #[serde(deserialize_with = "null_as_default")]
    pub conflicts: Vec<RoutingConflict>,
    pub conflict_counts: RoutingConflictCounts,
    pub conflicts_truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct RoutingNormalizedInput {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub domain: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub ip: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub process_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
}

/// One evaluated rule-set or manual-rule step in routing simulation.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct RoutingSimulationStep {
    pub sequence: i32,
    pub kind: String,
    pub outcome: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub outbound: String,
    #[serde(skip_serializing_if = "is_zero_i32")]
    pub rule_index: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule: Option<RoutingRule>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub rule_set_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub rule_set_name: String,
    #[serde(skip_serializing_if = "is_zero_i32")]
    pub rule_set_priority: i32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub entry_kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub entry_value: String,
    #[serde(skip_serializing_if = "is_zero_i32")]
    pub blocked_by_rule_index: i32,
    #[serde(skip_serializing_if = "is_zero_i32")]
    pub blocked_by_rule_set_index: i32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub blocked_by_rule_set_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub blocked_by_rule_set_name: String,
}

/// `routing.simulate` result: the test-match decision plus trace metadata.
/// The embedded match fields stay flat on the wire and are exposed through
/// `result`.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct RoutingSimulateResult {
    #[serde(flatten)]
    pub result: RoutingTestMatchResult,
    pub config_source: String,
    pub normalized_input: RoutingNormalizedInput,
    #[serde(deserialize_with = "null_as_default")]
    pub steps: Vec<RoutingSimulationStep>,
}

/// One draft rule passed to `routing.diff` with an optional stable id.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct RoutingDiffRule {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub disabled: bool,
    #[serde(skip_serializing_if = "is_zero_i32")]
    pub priority: i32,
    pub match_type: String,
    pub value: String,
    pub outbound: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct RoutingDiffConfigInput {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rules: Option<Vec<RoutingDiffRule>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub match_order: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_outbound: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule_sets: Option<Vec<RoutingRuleSetInput>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct RoutingDiffSummary {
    pub rule_count: i32,
    pub enabled_count: i32,
    pub disabled_count: i32,
    pub rule_set_count: i32,
    #[serde(deserialize_with = "null_as_default")]
    pub match_order: Vec<String>,
    pub default_outbound: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct RoutingDiffRuleChange {
    pub status: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<RoutingRule>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<RoutingRule>,
    #[serde(skip_serializing_if = "is_zero_i32")]
    pub before_index: i32,
    #[serde(skip_serializing_if = "is_zero_i32")]
    pub after_index: i32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct RoutingDiffMovedRule {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<RoutingRule>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<RoutingRule>,
    pub before_index: i32,
    pub after_index: i32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct RoutingDiffConflictDelta {
    pub before: RoutingConflictCounts,
    pub after: RoutingConflictCounts,
    pub new_count: i32,
    pub resolved_count: i32,
    #[serde(deserialize_with = "null_as_default")]
    pub new_conflicts: Vec<RoutingConflict>,
    #[serde(deserialize_with = "null_as_default")]
    pub resolved_conflicts: Vec<RoutingConflict>,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct RoutingDiffResult {
    pub before_source: String,
    pub after_source: String,
    pub before: RoutingDiffSummary,
    pub after: RoutingDiffSummary,
    #[serde(deserialize_with = "null_as_default")]
    pub rules: Vec<RoutingDiffRuleChange>,
    pub added_count: i32,
    pub removed_count: i32,
    pub modified_count: i32,
    pub rules_truncated: bool,
    #[serde(deserialize_with = "null_as_default")]
    pub moved: Vec<RoutingDiffMovedRule>,
    pub moved_count: i32,
    pub moved_truncated: bool,
    pub reordered: bool,
    pub match_order_changed: bool,
    pub default_outbound_changed: bool,
    pub conflicts: RoutingDiffConflictDelta,
}

fn is_zero_i32(value: &i32) -> bool {
    *value == 0
}

fn default_dns_mode() -> String {
    "fakeip".to_string()
}

fn default_local_doh_port() -> u16 {
    20853
}

fn default_dns_address_family() -> String {
    "auto".to_string()
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct DnsDomainRule {
    pub domain: String,
    pub server: String,
    #[serde(default = "default_dns_address_family")]
    pub address_family: String,
}

impl Default for DnsDomainRule {
    fn default() -> Self {
        Self {
            domain: String::new(),
            server: String::new(),
            address_family: default_dns_address_family(),
        }
    }
}

/// One custom local DNS host override (exact domain -> IPv4/IPv6).
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct DnsHost {
    pub domain: String,
    pub ip: String,
}

/// One local DNS rewrite / automatic Hosts rule: an exact domain or wildcard
/// subdomain pattern mapped to one or more IPv4/IPv6 literal targets. `enabled`
/// defaults to true when omitted by older or hand-written payloads.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct DnsRewriteRule {
    pub pattern: String,
    #[serde(deserialize_with = "null_as_default")]
    pub targets: Vec<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl Default for DnsRewriteRule {
    fn default() -> Self {
        Self {
            pattern: String::new(),
            targets: Vec::new(),
            enabled: true,
        }
    }
}

/// Mirrors `services.AppSettings` (all fields the UI reads; extras ignored).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub ai_enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub routing_match_order: Option<Vec<String>>,
    pub default_outbound: String,
    pub steam_cdn_enabled: bool,
    pub mode: String,
    pub language: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update_channel: Option<String>,
    pub socks_port: u16,
    pub http_port: u16,
    pub system_proxy_takeover: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strategy: Option<String>,
    pub weighted: bool,
    pub strict_route: bool,
    pub tun_stack: String,
    #[serde(default = "default_dns_mode")]
    pub dns_mode: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub dns_domain_rules: Vec<DnsDomainRule>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub dns_hosts: Vec<DnsHost>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub dns_rewrites: Vec<DnsRewriteRule>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wfp_compatibility_state: Option<WfpCompatibilityState>,
    pub force_tun_connectivity_bypass: bool,
    pub blocked_domain_bypass: bool,
    pub blocked_domain_expiry: bool,
    pub close_to_tray: bool,
    pub hide_virtual_adapters: bool,
    pub autostart: bool,
    pub auto_start_engine: bool,
    pub auto_connect_wifi: bool,
    pub dns_server: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dns_servers: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doh_servers: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dot_servers: Option<Vec<String>>,
    pub dns_policy: String,
    pub dns_egress_mode: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dns_adapter_id: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub selected_adapter_ids: Vec<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub adapter_weights: HashMap<String, i32>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub routing_rules: Vec<RoutingRule>,
    /// Enables the loopback HTTPS DoH endpoint and the constrained Chrome
    /// policy. Defaults to off; requires explicit user consent in the UI.
    pub local_doh_enabled: bool,
    #[serde(default = "default_local_doh_port")]
    pub local_doh_port: u16,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            ai_enabled: false,
            routing_match_order: None,
            default_outbound: String::new(),
            steam_cdn_enabled: false,
            mode: String::new(),
            language: String::new(),
            update_channel: None,
            socks_port: 0,
            http_port: 0,
            system_proxy_takeover: false,
            strategy: None,
            weighted: false,
            strict_route: false,
            tun_stack: String::new(),
            dns_mode: default_dns_mode(),
            dns_domain_rules: Vec::new(),
            dns_hosts: Vec::new(),
            dns_rewrites: Vec::new(),
            wfp_compatibility_state: None,
            force_tun_connectivity_bypass: false,
            blocked_domain_bypass: false,
            blocked_domain_expiry: false,
            close_to_tray: false,
            hide_virtual_adapters: true,
            autostart: false,
            auto_start_engine: false,
            auto_connect_wifi: false,
            dns_server: String::new(),
            dns_servers: None,
            doh_servers: None,
            dot_servers: None,
            dns_policy: String::new(),
            dns_egress_mode: String::new(),
            dns_adapter_id: None,
            selected_adapter_ids: Vec::new(),
            adapter_weights: HashMap::new(),
            routing_rules: Vec::new(),
            local_doh_enabled: false,
            local_doh_port: default_local_doh_port(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettingsSnapshot {
    #[serde(default)]
    pub config_path: String,
    #[serde(default)]
    pub settings: AppSettings,
    /// True when DNS settings were applied to the running TUN engine without
    /// restarting it.
    #[serde(default)]
    pub hot_applied: bool,
    /// True when the saved settings still need an explicit TUN restart.
    #[serde(default)]
    pub restart_required: bool,
    /// Backend restart reason, present only when `restart_required` is true.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restart_reason: Option<String>,
    /// Fields whose DNS configuration was hot-applied in this response.
    #[serde(default, deserialize_with = "null_as_default")]
    pub applied_fields: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub startup_error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub startup_error_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct BlockedDomainEntry {
    pub adapter: String,
    pub domain: String,
    pub expires_at: String,
    pub remaining_seconds: i64,
    pub permanent: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct BlockedDomainSnapshot {
    pub enabled: bool,
    pub use_expiry: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    pub entries: Vec<BlockedDomainEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AdapterView {
    pub id: String,
    pub name: String,
    pub description: String,
    pub address: String,
    pub prefix_length: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_ipv6: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub ipv4_addresses: Vec<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub ipv6_addresses: Vec<String>,
    pub if_index: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gateway: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub dns_servers: Vec<String>,
    pub metric: i32,
    pub automatic_metric: bool,
    pub selected: bool,
    pub weight: i32,
    pub kind: String,
    pub operational: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub is_virtual: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdapterListResult {
    #[serde(default, deserialize_with = "null_as_default")]
    pub adapters: Vec<AdapterView>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Outbound {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct RoutingSnapshot {
    #[serde(default)]
    pub revision: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub match_order: Vec<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub rules: Vec<RoutingRule>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub outbounds: Vec<Outbound>,
    #[serde(default)]
    pub restart_required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restart_reason: Option<String>,
}

/// Per-protocol-family health attached to one running adapter.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct AdapterFamilyHealth {
    pub state: String,
    pub successes: u64,
    pub failures: u64,
    pub consecutive_failures: i32,
}

/// Runtime telemetry for one adapter in a running engine snapshot. Rates are
/// bytes per second. `rate_available` is false when no valid sampling window
/// exists yet (first sample, reset/restart, or stopped snapshot); an idle
/// adapter with a valid window reports zero rates and `rate_available = true`.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct AdapterRuntime {
    pub id: String,
    pub download_bps: f64,
    pub upload_bps: f64,
    pub rate_available: bool,
    pub connections: i32,
    pub bytes_down: i64,
    pub bytes_up: i64,
    pub health_state: String,
    pub ipv4_health: AdapterFamilyHealth,
    pub ipv6_health: AdapterFamilyHealth,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct EngineSnapshot {
    pub phase: String,
    pub mode: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strategy: Option<String>,
    pub weighted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub core_connected: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub core_version: Option<String>,
    pub core_elevated: bool,
    pub download_bps: f64,
    pub upload_bps: f64,
    pub connections: i32,
    pub session_bytes: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tcp_profile: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub ipv4_only_fallback: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    pub adapters: Vec<AdapterRuntime>,
    /// Bounded recent throughput history for the Overview curve.
    #[serde(default, deserialize_with = "null_as_default")]
    pub rate_history: Vec<TrafficRatePoint>,
    #[serde(default)]
    pub sampled_at: String,
}

/// One sampled aggregate throughput point from the bounded engine ring.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct TrafficRatePoint {
    pub at: String,
    pub download_bps: f64,
    pub upload_bps: f64,
}

/// Cumulative upload/download/total byte summary.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct TrafficTotals {
    pub download_bytes: i64,
    pub upload_bytes: i64,
    pub total_bytes: i64,
}

/// One aggregated row in a session traffic ranking.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct TrafficRankItem {
    /// Stable identity: domain, process, outbound id, `default`, or the rule
    /// kind (`rule` / `rule_set`). Empty means unknown.
    pub key: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub detail: String,
    /// Technical rule label when applicable.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
    pub upload_bytes: i64,
    pub download_bytes: i64,
    pub total_bytes: i64,
    pub connections: i64,
}

/// Cumulative hit and traffic counters for one routing rule, rule set or
/// default egress.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct TrafficRuleMetrics {
    pub hits: i64,
    pub upload_bytes: i64,
    pub download_bytes: i64,
    pub total_bytes: i64,
}

/// Authoritative routing attribution for one connection. `matched_by` uses
/// the routing match tester's `rule` / `rule_set` / `default` vocabulary.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct TrafficRuleAttribution {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub matched_by: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub rule_key: String,
    pub rule_index: i32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub match_type: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub value: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub rule_set_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub rule_set_name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub rule_set_entry_kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub rule_set_entry_value: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub outbound: String,
}

/// One configured manual rule, rule set (including disabled/unavailable
/// lists) or the default egress with cumulative session/today hit and traffic
/// counters.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct TrafficRuleStat {
    pub key: String,
    pub kind: String,
    pub rule_index: i32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub match_type: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub value: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub outbound: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub rule_set_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub rule_set_name: String,
    pub disabled: bool,
    pub status: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub status_reason: String,
    #[serde(deserialize_with = "null_as_default")]
    pub session: TrafficRuleMetrics,
    #[serde(deserialize_with = "null_as_default")]
    pub today: TrafficRuleMetrics,
}

/// One completed connection retained in the bounded engine history with the
/// desktop-side process/domain/rule attribution that was available.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct TrafficClosedConnection {
    pub id: u64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub process: String,
    pub protocol: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub client: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub target: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub domain: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub remote_ip: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub remote_port: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub adapter: String,
    pub outbound: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub outbound_detail: String,
    pub matched_by: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub matched_rule: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule_attribution: Option<TrafficRuleAttribution>,
    pub started_at: String,
    pub ended_at: String,
    pub duration_ms: i64,
    pub bytes_up: i64,
    pub bytes_down: i64,
}

/// `engine.trafficStats` result: bounded session/day totals, rankings, recent
/// completed connections and recent rate history. Works while the engine is
/// stopped (reporting retained day totals and empty live sections).
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct TrafficStatsSnapshot {
    pub phase: String,
    pub mode: String,
    pub sampled_at: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub engine_started_at: String,
    #[serde(deserialize_with = "null_as_default")]
    pub rate_history: Vec<TrafficRatePoint>,
    #[serde(deserialize_with = "null_as_default")]
    pub session: TrafficTotals,
    #[serde(deserialize_with = "null_as_default")]
    pub today: TrafficTotals,
    pub active_connections: i32,
    #[serde(deserialize_with = "null_as_default")]
    pub top_domains: Vec<TrafficRankItem>,
    #[serde(deserialize_with = "null_as_default")]
    pub top_processes: Vec<TrafficRankItem>,
    #[serde(deserialize_with = "null_as_default")]
    pub top_outbounds: Vec<TrafficRankItem>,
    #[serde(deserialize_with = "null_as_default")]
    pub top_rules: Vec<TrafficRankItem>,
    #[serde(deserialize_with = "null_as_default")]
    pub rule_stats: Vec<TrafficRuleStat>,
    #[serde(deserialize_with = "null_as_default")]
    pub recent_closed: Vec<TrafficClosedConnection>,
}

/// Parsed appearance document from `appearance.load`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AppearanceDocument {
    pub version: i32,
    pub settings: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background_file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background_sha256: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AppearanceLoadResult {
    #[serde(default)]
    pub payload: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PingResult {
    #[serde(default)]
    pub pong: bool,
    #[serde(default)]
    pub timestamp: String,
}

impl HandshakeResult {
    /// Whether the backend advertises a method in its handshake.
    pub fn supports(&self, method: &str) -> bool {
        self.methods.iter().any(|entry| entry == method)
    }

    /// Whether the backend advertises an event topic in its handshake.
    pub fn supports_event(&self, topic: &str) -> bool {
        self.events.iter().any(|entry| entry == topic)
    }
}

/// One captured DNS resolution record shown in the DNS page history.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DNSRecord {
    pub id: u64,
    pub timestamp: String,
    pub domain: String,
    pub record_type: String,
    pub address: String,
    #[serde(deserialize_with = "null_as_default")]
    pub addresses: Vec<String>,
    pub adapter: String,
    pub policy: String,
    pub transport: String,
    pub provider: String,
    pub server: String,
    pub doh_path: String,
    pub matched_rule: String,
    #[serde(default = "default_dns_address_family")]
    pub address_family: String,
    pub rewrite_rule: String,
    pub rewrite_mode: String,
    #[serde(deserialize_with = "null_as_default")]
    pub rewrite_targets: Vec<String>,
    pub blocked: bool,
    pub cached: bool,
    pub duration_ms: f64,
    pub success: bool,
    pub error: String,
}

impl Default for DNSRecord {
    fn default() -> Self {
        Self {
            id: 0,
            timestamp: String::new(),
            domain: String::new(),
            record_type: String::new(),
            address: String::new(),
            addresses: Vec::new(),
            adapter: String::new(),
            policy: String::new(),
            transport: String::new(),
            provider: String::new(),
            server: String::new(),
            doh_path: String::new(),
            matched_rule: String::new(),
            address_family: default_dns_address_family(),
            rewrite_rule: String::new(),
            rewrite_mode: String::new(),
            rewrite_targets: Vec::new(),
            blocked: false,
            cached: false,
            duration_ms: 0.0,
            success: false,
            error: String::new(),
        }
    }
}

/// Optional filtering/pagination params for `dns.records`. A zero `limit`
/// requests all retained records (legacy behavior).
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct DNSRecordsQuery {
    pub limit: usize,
    pub offset: usize,
    pub query: String,
    pub record_type: String,
    pub outcome: String,
}

/// `dns.records` snapshot of the engine resolver history.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct DNSRecordsSnapshot {
    pub phase: String,
    pub mode: String,
    pub sampled_at: String,
    #[serde(deserialize_with = "null_as_default")]
    pub records: Vec<DNSRecord>,
    pub total: usize,
    pub filtered_total: usize,
    pub offset: usize,
    pub limit: usize,
}

/// `dns.clearRecords` result.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct DNSClearRecordsResult {
    pub cleared_records: i32,
}

/// One DoH/DoT upstream endpoint reported by `dns.status`.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct DNSEndpoint {
    pub ip: String,
    pub host: String,
    pub path: String,
    pub port: i32,
}

/// Engine resolver observability counters and configured upstreams. Mirrors
/// `DNSResolverStatus` in `desktop/internal/services/dns_status.go`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct DNSResolverStatus {
    pub policy: String,
    pub strict: bool,
    #[serde(deserialize_with = "null_as_default")]
    pub legacy_servers: Vec<String>,
    #[serde(deserialize_with = "null_as_default")]
    pub doh_endpoints: Vec<DNSEndpoint>,
    #[serde(deserialize_with = "null_as_default")]
    pub dot_endpoints: Vec<DNSEndpoint>,
    pub cache_entries: i32,
    pub inflight: i32,
    pub queries: u64,
    pub cache_hits: u64,
    pub doh_successes: u64,
    pub doh_failures: u64,
    pub dot_successes: u64,
    pub dot_failures: u64,
    pub legacy_successes: u64,
    pub legacy_failures: u64,
    pub automatic_fallbacks: u64,
}

/// Loopback DoH endpoint status, additive on the DNS snapshot. Mirrors
/// `services.LocalDoHStatus`; `ca_cert_path` is the exported root CA DER file
/// the user can manually import into Chrome.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct LocalDoHStatus {
    pub enabled: bool,
    pub running: bool,
    pub port: u16,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub url: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub ca_cert_path: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error: String,
}

/// `dns.status` snapshot. `status` is `None` while the engine is stopped or
/// transitioning; `sampled_at` is RFC3339. `local_doh` is omitted when the
/// feature is disabled and has no error or state to report.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct DNSStatusSnapshot {
    pub phase: String,
    pub mode: String,
    pub sampled_at: String,
    pub status: Option<DNSResolverStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_doh: Option<LocalDoHStatus>,
}

/// One entry in the engine resolver cache snapshot.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct DNSCacheEntry {
    pub id: String,
    pub domain: String,
    pub record_type: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub address: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub addresses: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub adapter: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub policy: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub transport: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub provider: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub server: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub doh_path: String,
    pub expires_at: String,
    pub ttl_seconds: i32,
}

/// `dns.cacheEntries` snapshot of the bounded resolver cache.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct DNSCacheSnapshot {
    pub phase: String,
    pub mode: String,
    pub sampled_at: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub entries: Vec<DNSCacheEntry>,
    pub total: i32,
}

/// `dns.deleteCacheEntry` result.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct DNSDeleteCacheEntryResult {
    pub deleted: bool,
}

/// `dns.testResolve` result. Resolution failures are in-band with
/// `success=false`; a stopped engine is reported through `engine_running=false`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DNSTestResolveResult {
    pub engine_running: bool,
    pub phase: String,
    pub mode: String,
    pub success: bool,
    pub error: String,
    pub domain: String,
    pub record_type: String,
    pub address: String,
    #[serde(deserialize_with = "null_as_default")]
    pub addresses: Vec<String>,
    pub policy: String,
    pub adapter: String,
    pub transport: String,
    pub provider: String,
    pub server: String,
    pub doh_path: String,
    pub matched_rule: String,
    #[serde(default = "default_dns_address_family")]
    pub address_family: String,
    pub rewrite_rule: String,
    pub rewrite_mode: String,
    #[serde(deserialize_with = "null_as_default")]
    pub rewrite_targets: Vec<String>,
    pub blocked: bool,
    pub cached: bool,
    pub duration_ms: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    pub recorded: bool,
    pub record_id: u64,
}

impl Default for DNSTestResolveResult {
    fn default() -> Self {
        Self {
            engine_running: false,
            phase: String::new(),
            mode: String::new(),
            success: false,
            error: String::new(),
            domain: String::new(),
            record_type: String::new(),
            address: String::new(),
            addresses: Vec::new(),
            policy: String::new(),
            adapter: String::new(),
            transport: String::new(),
            provider: String::new(),
            server: String::new(),
            doh_path: String::new(),
            matched_rule: String::new(),
            address_family: default_dns_address_family(),
            rewrite_rule: String::new(),
            rewrite_mode: String::new(),
            rewrite_targets: Vec::new(),
            blocked: false,
            cached: false,
            duration_ms: 0.0,
            expires_at: None,
            recorded: false,
            record_id: 0,
        }
    }
}

/// Canonical allowlisted network repair action ids in backend execution order.
pub const NETWORK_REPAIR_ACTIONS: &[&str] = &["tun.cleanup_stale", "system_proxy.restore"];

/// One read-only check in a `network.diagnose` result. Mirrors
/// `services.NetworkCheck`; `details` and `info` are already redacted.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct NetworkCheck {
    pub id: String,
    pub category: String,
    pub status: String,
    pub title: String,
    pub title_en: String,
    pub summary: String,
    pub summary_en: String,
    #[serde(deserialize_with = "null_as_default")]
    pub details: Vec<String>,
    #[serde(deserialize_with = "null_as_default")]
    pub details_en: Vec<String>,
    pub repairable: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub repair_action: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub info: Option<Value>,
    pub duration_ms: i64,
}

/// `network.diagnose` result. Mirrors `services.NetworkDiagnosis`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct NetworkDiagnosis {
    pub overall: String,
    pub generated_at: String,
    pub duration_ms: i64,
    pub scope: String,
    pub platform: String,
    #[serde(deserialize_with = "null_as_default")]
    pub checks: Vec<NetworkCheck>,
    pub repairable: bool,
    #[serde(deserialize_with = "null_as_default")]
    pub available_repairs: Vec<String>,
}

/// One action outcome in a `network.repair` result.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct NetworkRepairActionResult {
    pub id: String,
    pub title: String,
    pub title_en: String,
    pub status: String,
    pub message: String,
    pub message_en: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error: String,
    pub duration_ms: i64,
}

/// `network.repair` result. Mirrors `services.NetworkRepairResult`; the embedded
/// `diagnosis` is always refreshed after a real repair attempt.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct NetworkRepairResult {
    pub ok: bool,
    pub dry_run: bool,
    pub confirmed: bool,
    #[serde(deserialize_with = "null_as_default")]
    pub planned_actions: Vec<String>,
    #[serde(deserialize_with = "null_as_default")]
    pub results: Vec<NetworkRepairActionResult>,
    pub diagnosis: NetworkDiagnosis,
    pub audit_logged: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error_en: String,
}

/// Phase 1 method names (additive to the Phase 0 read-only surface).
/// Kept in sync with `phase1Handlers` in `desktop/internal/headless/handlers.go`.
pub const PHASE1_METHODS: &[&str] = &[
    "settings.update",
    "settings.setAutostart",
    "settings.setAutoStartEngine",
    "autostart.get",
    "autostart.set",
    "engine.start",
    "engine.stop",
    "engine.restart",
    "engine.connections",
    "engine.trafficStats",
    "engine.exportTrafficStats",
    "engine.trayStatus",
    "engine.saveScheduling",
    "engine.hotspot.adapters",
    "engine.hotspot.status",
    "engine.hotspot.preferences",
    "engine.hotspot.savePreferences",
    "engine.hotspot.sessionConfig",
    "engine.hotspot.start",
    "engine.hotspot.stop",
    "engine.steamCdn.status",
    "engine.steamCdn.setEnabled",
    "adapter.refresh",
    "adapter.saveSelection",
    "blockedDomains.add",
    "blockedDomains.replaceRuntime",
    "routing.save",
    "routing.validate",
    "routing.testMatch",
    "routing.analyze",
    "routing.simulate",
    "routing.diff",
    "routing.previewBatch",
    "routing.listProcesses",
    "routing.listProcessChoices",
    "routing.import",
    "routing.export",
    "ruleSets.list",
    "ruleSets.entries",
    "ruleSets.save",
    "ruleSets.update",
    "diagnostics.latest",
    "diagnostics.run",
    "diagnostics.cancel",
    "diagnostics.logs",
    "diagnostics.exportLogs",
    "diagnostics.openLogDirectory",
    "network.diagnose",
    "network.repair",
    "mtu.current",
    "mtu.detect",
    "mtu.cancel",
    "mtu.apply",
    "mtu.restore",
    "tun.preflight",
    "tun.latest",
    "dns.clearCache",
    "dns.cacheEntries",
    "dns.deleteCacheEntry",
    "dns.clearRecords",
    "dns.records",
    "dns.status",
    "dns.exportRecords",
    "dns.testResolve",
    "wfp.repair",
    "appearance.snapshot",
    "appearance.update",
    "appearance.importWallpaper",
    "updater.check",
    "updater.download",
    "updater.launchInstaller",
    "updater.progress",
    "updater.healthCheck",
    "updater.history",
    "updater.clearHistory",
    "updater.backups",
    "updater.restoreBackup",
    "updater.deleteBackup",
    "updater.partials",
    "updater.recoveryStatus",
    "host.openDirectory",
    "host.openURL",
    "host.quit",
    "system.about",
    "mcp.status",
    "mcp.enable",
    "mcp.disable",
    "mcp.pending",
    "mcp.decide",
    "plugins.list",
    "plugins.inspect",
    "plugins.install",
    "plugins.enable",
    "plugins.disable",
    "plugins.configure",
    "plugins.uninstall",
    "plugins.previewRules",
    "plugins.applyRules",
    "plugins.previewConfig",
    "plugins.previewUrlRewrite",
    "plugins.applyConfig",
    "plugins.restoreConfig",
    "plugins.logs",
    "plugins.trustedKeys",
    "plugins.trustKey",
    "plugins.untrustKey",
    "plugins.repositories",
    "plugins.repositoryAdd",
    "plugins.repositoryRemove",
    "plugins.refreshRepositories",
    "plugins.catalog",
    "plugins.installFromRepository",
    "plugins.upgradeFromRepository",
    "plugins.checkUpdates",
    "plugins.previewUninstall",
];

/// Backend event topics advertised by the Phase 1 headless server.
pub const EVENT_TOPICS: &[&str] = &[
    "engine.status",
    "blockedDomains.changed",
    "logs.changed",
    "logs.entry",
    "ruleSets.changed",
    "diagnostics.progress",
    "diagnostics.result",
    "updater.progress",
    "settings.changed",
    "appearance.changed",
    "routing.changed",
];

/// `autostart.get` result.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AutostartStatus {
    pub enabled: bool,
    pub configured: bool,
    pub auto_start_engine: bool,
}

/// `system.about` result.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SystemAbout {
    pub name: String,
    pub version: String,
    pub backend_version: String,
    pub protocol_version: i32,
    pub repository: String,
    pub releases: String,
    pub license: String,
}

/// `mcp.status` result.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct MCPStatus {
    pub enabled: bool,
    pub url: String,
    pub read_only: bool,
}

/// `mcp.enable` result: the loopback status and the one-time bearer token.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct MCPConnection {
    pub status: MCPStatus,
    pub token: String,
}

/// One write tool call waiting for approval from the MCP server.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct MCPPendingApproval {
    pub id: String,
    pub tool: String,
    pub arguments: String,
    pub description: String,
    pub at: String,
}

/// Pending approval list returned by `mcp.pending`. Accepts either the bare
/// headless array or an object wrapping it as `pending`.
#[derive(Debug, Clone, Serialize, Default)]
pub struct MCPPendingSnapshot {
    pub pending: Vec<MCPPendingApproval>,
}

impl<'de> Deserialize<'de> for MCPPendingSnapshot {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Repr {
            List(#[serde(deserialize_with = "null_as_default")] Vec<MCPPendingApproval>),
            Object {
                #[serde(default, deserialize_with = "null_as_default")]
                pending: Vec<MCPPendingApproval>,
            },
        }
        Ok(match Repr::deserialize(deserializer)? {
            Repr::List(pending) => Self { pending },
            Repr::Object { pending } => Self { pending },
        })
    }
}

// ---------------------------------------------------------------------------
// Update management (updater.*)
// ---------------------------------------------------------------------------

/// One probed installer mirror returned by `updater.healthCheck`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct UpdateHealthEndpoint {
    pub label: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub kind: String,
    pub ok: bool,
    #[serde(skip_serializing_if = "i32_is_zero")]
    pub status: i32,
    pub latency_ms: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error: String,
}

fn i32_is_zero(value: &i32) -> bool {
    *value == 0
}

/// Pre-update health check result. Failures are structured (`ok=false`) so the
/// UI can offer retry or an explicit download override.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct UpdateHealthCheckResult {
    pub ok: bool,
    pub checked_at: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub release_tag: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub endpoints: Vec<UpdateHealthEndpoint>,
    pub message: String,
}

/// One persisted update attempt in the bounded history.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct UpdateHistoryEntry {
    pub id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub operation: String,
    pub from_version: String,
    pub to_version: String,
    pub started_at: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub finished_at: String,
    pub stage: String,
    pub outcome: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error_summary: String,
    pub duration_ms: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub installer_name: String,
    #[serde(skip_serializing_if = "i64_is_zero")]
    pub installer_size: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub installer_sha256: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub backup_id: String,
    #[serde(default)]
    pub resumed: bool,
    #[serde(default)]
    pub retryable: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub recovery_action: String,
    #[serde(skip_serializing_if = "i32_is_zero")]
    pub attempt: i32,
}

fn i64_is_zero(value: &i64) -> bool {
    *value == 0
}

/// `updater.history` result.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct UpdateHistorySnapshot {
    #[serde(default, deserialize_with = "null_as_default")]
    pub entries: Vec<UpdateHistoryEntry>,
    pub max_entries: i32,
}

/// One allowlisted pre-update configuration backup.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct UpdateBackupSummary {
    pub id: String,
    pub created_at: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub from_version: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub to_version: String,
    pub file_count: i32,
    pub total_size: i64,
    #[serde(default, deserialize_with = "null_as_default")]
    pub files: Vec<String>,
}

/// `updater.backups` result.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct UpdateBackupSnapshot {
    #[serde(default, deserialize_with = "null_as_default")]
    pub entries: Vec<UpdateBackupSummary>,
    pub max_entries: i32,
}

/// `updater.restoreBackup` result.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct UpdateRestoreResult {
    pub backup_id: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub restored_files: Vec<String>,
    pub restored_settings: bool,
}

/// One resumable partial download persisted under `updates/partials`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct UpdatePartialSummary {
    pub tag_name: String,
    pub installer_name: String,
    pub bytes: i64,
    pub total: i64,
    pub updated_at: String,
}

/// `updater.partials` result.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct UpdatePartialSnapshot {
    #[serde(default, deserialize_with = "null_as_default")]
    pub entries: Vec<UpdatePartialSummary>,
    pub max_entries: i32,
}

/// Last recorded update failure/recovery metadata.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct UpdateRecoveryState {
    pub schema_version: i32,
    pub id: String,
    pub recorded_at: String,
    pub from_version: String,
    pub to_version: String,
    pub stage: String,
    pub outcome: String,
    pub action: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub backup_id: String,
    pub message: String,
    pub retryable: bool,
    #[serde(default)]
    pub blocked: bool,
    #[serde(skip_serializing_if = "i32_is_zero")]
    pub attempt: i32,
}

/// `updater.recoveryStatus` result.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct UpdateRecoverySnapshot {
    pub present: bool,
    pub state: UpdateRecoveryState,
}

/// Options accepted by `updater.download`.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct UpdateDownloadOptions {
    #[serde(skip_serializing_if = "is_false")]
    pub skip_health_check: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub restart: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// `updater.download` result including resume metadata.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct UpdateDownloadResult {
    pub path: String,
    #[serde(default)]
    pub resumed: bool,
    #[serde(default)]
    pub from_partial: bool,
    pub size: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub sha256: String,
}

/// `updater.progress` result and `updater.progress` event payload.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct UpdateProgress {
    pub state: String,
    pub downloaded: i64,
    pub total: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub message: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub stage: String,
    #[serde(default)]
    pub resumed: bool,
    #[serde(default)]
    pub from_partial: bool,
    #[serde(default)]
    pub retryable: bool,
}

// ---------------------------------------------------------------------------
// Plugin platform (plugins.*)
// ---------------------------------------------------------------------------

/// Runtime declaration inside a plugin manifest.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PluginRuntime {
    #[serde(rename = "type")]
    pub runtime_type: String,
    pub command: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub args: Vec<String>,
}

/// One declared plugin capability (hook).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PluginCapability {
    pub name: String,
    pub kind: String,
    pub method: String,
    pub timeout_ms: i32,
}

/// Validated `plugin.json` manifest as returned inside [`PluginInfo`].
/// `config_schema` stays a raw JSON value because the UI renders the small
/// supported JSON-Schema subset dynamically.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PluginManifest {
    pub schema_version: i32,
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub author: String,
    pub license: String,
    pub homepage: String,
    pub host_api: String,
    pub runtime: PluginRuntime,
    #[serde(default, deserialize_with = "null_as_default")]
    pub capabilities: Vec<PluginCapability>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub permissions: Vec<String>,
    pub config_schema: Option<Value>,
}

/// Installed plugin record returned by `plugins.list`/`inspect`/mutations.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PluginInfo {
    pub manifest: PluginManifest,
    pub enabled: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    pub config: HashMap<String, Value>,
    pub digest: String,
    pub installed_at: String,
    pub key_id: String,
    pub status: String,
    pub last_error: String,
    pub pid: i32,
    pub idle_since: String,
    pub restarts: i32,
    pub signed: bool,
}

/// `plugins.list` result wrapper.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PluginListResult {
    #[serde(default, deserialize_with = "null_as_default")]
    pub plugins: Vec<PluginInfo>,
}

/// One trusted Ed25519 signing key.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PluginTrustedKey {
    pub key_id: String,
    pub public_key: String,
    pub comment: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub added_at: String,
}

/// `plugins.trustedKeys` / `trustKey` / `untrustKey` result wrapper.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PluginTrustedKeysResult {
    #[serde(default, deserialize_with = "null_as_default")]
    pub keys: Vec<PluginTrustedKey>,
}

/// One validated rule produced by a plugin's `routing.rules` hook.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct PluginRoutingRule {
    pub match_type: String,
    pub value: String,
    pub outbound: String,
}

/// `plugins.previewRules` result: read-only preview for one outbound.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PluginRoutingPreview {
    pub plugin_id: String,
    pub outbound: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub rules: Vec<PluginRoutingRule>,
}

/// `plugins.applyRules` result: merge counts and the updated routing snapshot.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PluginRoutingApplyResult {
    pub plugin_id: String,
    pub outbound: String,
    pub added: i32,
    pub duplicate: i32,
    pub conflict: i32,
    #[serde(default, deserialize_with = "null_as_default")]
    pub rules: Vec<PluginRoutingRule>,
    pub snapshot: RoutingSnapshot,
}

/// One proposed config file from a plugin's `config.files` hook preview.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PluginConfigPreviewFile {
    pub target: String,
    pub display_path: String,
    pub content: String,
    pub exists: bool,
    pub applied: bool,
    pub status: String,
    pub differs_from_current: bool,
    pub backup_available: bool,
}

/// `plugins.previewConfig` result: read-only config file proposals.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PluginConfigPreview {
    pub plugin_id: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub files: Vec<PluginConfigPreviewFile>,
}

/// One target written by `plugins.applyConfig`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PluginConfigApplyFile {
    pub target: String,
    pub display_path: String,
    pub changed: bool,
    pub backup_created: bool,
}

/// `plugins.applyConfig` result: explicit config apply summary.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PluginConfigApplyResult {
    pub plugin_id: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub files: Vec<PluginConfigApplyFile>,
}

/// One target handled by `plugins.restoreConfig`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PluginConfigRestoreFile {
    pub target: String,
    pub display_path: String,
    pub restored: bool,
    pub restored_original: bool,
    pub removed_file: bool,
}

/// `plugins.restoreConfig` result: restored/removed targets summary.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PluginConfigRestoreResult {
    pub plugin_id: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub files: Vec<PluginConfigRestoreFile>,
}

/// One validated accelerated URL produced by a plugin's `url.rewrites` hook.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct PluginURLRewrite {
    pub plugin_id: String,
    pub plugin_name: String,
    pub id: String,
    pub category: String,
    pub label: String,
    pub description: String,
    pub accelerated_url: String,
}

/// `plugins.previewUrlRewrite` result: read-only accelerated URL suggestions.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PluginURLRewritePreview {
    pub url: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub rewrites: Vec<PluginURLRewrite>,
}

/// `plugins.logs` result.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PluginLogsResult {
    pub id: String,
    pub log: String,
}

/// One configured plugin repository (built-in official or user-added).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PluginRepositoryInfo {
    pub id: String,
    pub url: String,
    pub name: String,
    pub official: bool,
    pub added_at: String,
    pub cached: bool,
    pub fetched_at: String,
    pub updated_at: String,
    pub plugin_count: i32,
}

/// `plugins.repositories` / add / remove result wrapper.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PluginRepositoriesResult {
    #[serde(default, deserialize_with = "null_as_default")]
    pub repositories: Vec<PluginRepositoryInfo>,
}

/// `plugins.refreshRepositories` result; warnings never discard cached data.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PluginRepositoryRefreshResult {
    #[serde(default, deserialize_with = "null_as_default")]
    pub repositories: Vec<PluginRepositoryInfo>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub warnings: Vec<String>,
}

/// One platform package descriptor in a repository catalog.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PluginCatalogPackage {
    pub os: String,
    pub arch: String,
    pub url: String,
    pub sha256: String,
    pub size_bytes: i64,
    pub signed: bool,
    pub key_id: String,
}

/// One published catalog version with host compatibility/availability flags.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PluginCatalogVersion {
    pub version: String,
    pub host_api: String,
    pub published_at: String,
    pub changelog: String,
    pub yanked: bool,
    pub compatible: bool,
    pub available: bool,
    pub signed: bool,
    pub key_id: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub packages: Vec<PluginCatalogPackage>,
}

/// One deduplicated plugin in the merged repository catalog.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PluginCatalogPlugin {
    pub id: String,
    pub name: String,
    pub description: String,
    pub homepage: String,
    pub repository_id: String,
    pub repository_name: String,
    pub installed: bool,
    pub installed_version: String,
    pub latest_version: String,
    pub upgrade_available: bool,
    pub upgrade_reason: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub versions: Vec<PluginCatalogVersion>,
}

/// `plugins.catalog` result: merged, ordered catalog with warnings.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PluginCatalog {
    #[serde(default, deserialize_with = "null_as_default")]
    pub repositories: Vec<PluginRepositoryInfo>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub plugins: Vec<PluginCatalogPlugin>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub warnings: Vec<String>,
}

/// `plugins.installFromRepository` / `upgradeFromRepository` result.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PluginRepositoryInstallResult {
    pub plugin: PluginInfo,
    pub repository_id: String,
    pub repository_name: String,
    pub version: String,
    pub sha256: String,
    pub key_id: String,
    pub upgraded: bool,
    pub previous_version: String,
}

/// One installed plugin's update status from `plugins.checkUpdates`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PluginUpdateInfo {
    pub plugin_id: String,
    pub name: String,
    pub installed_version: String,
    pub latest_version: String,
    pub upgrade_version: String,
    pub repository_id: String,
    pub repository_name: String,
    pub upgradeable: bool,
    pub reason: String,
}

/// `plugins.checkUpdates` result wrapper.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PluginUpdatesResult {
    #[serde(default, deserialize_with = "null_as_default")]
    pub updates: Vec<PluginUpdateInfo>,
}

/// One managed config target listed by `plugins.previewUninstall`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PluginUninstallTarget {
    pub target: String,
    pub display_path: String,
    pub applied: bool,
    pub status: String,
    pub backup_available: bool,
    pub restorable: bool,
    pub managed_block: bool,
    pub reason: String,
}

/// `plugins.previewUninstall` result.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PluginUninstallPreview {
    pub plugin_id: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub targets: Vec<PluginUninstallTarget>,
    pub restorable: bool,
}

/// One config target that could not be restored during uninstall.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PluginUninstallFailure {
    pub target: String,
    pub display_path: String,
    pub reason: String,
}

/// `plugins.uninstall` result, including optional config restore report.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PluginUninstallResult {
    pub id: String,
    pub uninstalled: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    pub restored_targets: Vec<PluginConfigRestoreFile>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub failed_targets: Vec<PluginUninstallFailure>,
}
