//! Local deserialization models for the Phase 1 backend result shapes.
//!
//! `linkpilot-ipc::types` holds the Phase 0 surface and the handshake; the
//! additional Phase 1 service structs live here so the UI crate controls its
//! own optional/default handling. All fields default so additive backend
//! changes cannot break rendering.

use serde::{Deserialize, Deserializer};

fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct TraySnapshot {
    pub phase: String,
    pub mode: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ConnectionView {
    pub id: u64,
    pub process: String,
    pub protocol: String,
    pub client: String,
    pub target: String,
    pub domain: String,
    pub remote_ip: String,
    pub remote_port: String,
    pub adapter: String,
    pub outbound: String,
    pub outbound_detail: String,
    pub started_at: String,
    pub bytes_up: i64,
    pub bytes_down: i64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ConnectionListSnapshot {
    pub phase: String,
    pub mode: String,
    pub sampled_at: String,
    #[serde(deserialize_with = "null_as_default")]
    pub connections: Vec<ConnectionView>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct DiagnosticCheck {
    pub key: String,
    pub level: String,
    pub detail: String,
    #[serde(rename = "mode")]
    pub mode: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct DiagnosticResult {
    pub adapter_id: String,
    pub name: String,
    pub address: String,
    pub status: String,
    pub loss_rate: i32,
    pub avg_latency_ms: i32,
    pub jitter_ms: i32,
    pub sent: i32,
    pub received: i32,
    pub target_ip: String,
    pub note: String,
    pub bound_tcp_ok: bool,
    pub bound_tcp_detail: String,
    #[serde(deserialize_with = "null_as_default")]
    pub checks: Vec<DiagnosticCheck>,
    pub completed_at: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct DiagnosticSnapshot {
    pub state: String,
    pub run_id: String,
    pub target_ip: String,
    pub started_at: String,
    pub completed_at: String,
    pub total: i32,
    pub completed: i32,
    #[serde(deserialize_with = "null_as_default")]
    pub results: Vec<DiagnosticResult>,
    pub error: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct SupportLogSession {
    pub id: String,
    pub started_at: String,
    pub ended_at: String,
    pub mode: String,
    #[serde(deserialize_with = "null_as_default")]
    pub adapters: Vec<String>,
    pub reason: String,
    pub bytes: i64,
    pub text: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct SupportLogSnapshot {
    pub path: String,
    pub max_sessions: i32,
    pub max_bytes: i64,
    #[serde(deserialize_with = "null_as_default")]
    pub sessions: Vec<SupportLogSession>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct NATProbeAttempt {
    pub server: String,
    pub resolved: String,
    pub code: String,
    pub detail: String,
    pub duration_ms: i64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct NATDetectionResult {
    pub state: String,
    pub adapter_id: String,
    pub name: String,
    pub address: String,
    pub nat_type: String,
    pub mapping_behavior: String,
    pub filtering_behavior: String,
    pub public_endpoint: String,
    pub server: String,
    pub detail: String,
    pub host_firewall_limited: bool,
    #[serde(deserialize_with = "null_as_default")]
    pub attempts: Vec<NATProbeAttempt>,
    pub duration_ms: i64,
    pub started_at: String,
    pub completed_at: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct NATServer {
    pub id: String,
    pub name: String,
    pub address: String,
    pub built_in: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct NATServerSnapshot {
    pub selected_id: String,
    #[serde(deserialize_with = "null_as_default")]
    pub servers: Vec<NATServer>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct NATFirewallState {
    pub supported: bool,
    pub enabled: bool,
    pub allowed: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct RuleSet {
    pub id: String,
    pub name: String,
    pub url: String,
    pub outbound: String,
    pub priority: i32,
    pub disabled: bool,
    pub updated_at: i64,
    pub etag: String,
    pub last_modified: String,
    pub content_sha256: String,
    pub format: String,
    pub entry_count: i32,
    pub ignored_count: i32,
    pub last_error: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct RuleSetEntry {
    pub kind: String,
    pub value: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct RuleSetEntries {
    #[serde(deserialize_with = "null_as_default")]
    pub entries: Vec<RuleSetEntry>,
    pub total: i32,
    pub downloaded: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct MTUInfo {
    pub adapter_id: String,
    pub guid: String,
    pub if_index: i32,
    pub address: String,
    pub current: i32,
    pub original: i32,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct MTUResult {
    #[serde(flatten)]
    pub info: MTUInfo,
    pub target: String,
    pub recommended: i32,
    pub at_limit: bool,
    pub tested_at: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct TunPreflightIssue {
    pub code: String,
    pub level: String,
    pub title: String,
    pub detail: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct TunPreflightSnapshot {
    pub ready: bool,
    pub checked_at: String,
    #[serde(deserialize_with = "null_as_default")]
    pub selected_adapter_ids: Vec<String>,
    pub host_elevated: bool,
    pub privilege_broker_available: bool,
    pub engine_available: bool,
    pub sing_box_available: bool,
    pub wfp_ready: bool,
    pub wfp_detail: String,
    pub strict_route_requested: bool,
    pub effective_strict_route: bool,
    pub foreign_tun: String,
    #[serde(deserialize_with = "null_as_default")]
    pub shared_gateway_risks: Vec<String>,
    #[serde(deserialize_with = "null_as_default")]
    pub network_risks: Vec<String>,
    #[serde(deserialize_with = "null_as_default")]
    pub issues: Vec<TunPreflightIssue>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct WFPRepairResult {
    pub elevated: bool,
    pub bfe_running: bool,
    pub engine_ready: bool,
    pub repair_attempted: bool,
    pub repaired: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ReleaseInfo {
    pub tag_name: String,
    pub name: String,
    pub notes: String,
    pub page_url: String,
    #[serde(deserialize_with = "null_as_default")]
    pub installer_urls: Vec<String>,
    pub installer_name: String,
    pub installer_size: i64,
    pub installer_digest: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub available: bool,
    pub release: ReleaseInfo,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct UpdateProgress {
    pub state: String,
    pub downloaded: i64,
    pub total: i64,
    pub message: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AIConfig {
    pub protocol: String,
    pub auth_mode: String,
    pub base_url: String,
    pub model: String,
    pub has_key: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AIEntry {
    pub id: String,
    pub role: String,
    pub text: String,
    pub context: String,
    pub tool: String,
    pub arguments: String,
    pub state: String,
    pub source: String,
    pub context_id: String,
    pub at: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AISnapshot {
    pub running: bool,
    #[serde(deserialize_with = "null_as_default")]
    pub entries: Vec<AIEntry>,
    pub error: String,
    pub revision: u64,
    pub pending: i32,
    pub entries_version: u64,
    pub entries_unchanged: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AIModel {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AIMCPStatus {
    pub enabled: bool,
    pub url: String,
    pub read_only: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AIMCPConnection {
    pub status: AIMCPStatus,
    pub token: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn null_collections_default_to_empty() {
        let snapshot: DiagnosticSnapshot = serde_json::from_value(json!({
            "state": "completed",
            "results": null
        }))
        .unwrap();
        assert!(snapshot.results.is_empty());
        let entries: RuleSetEntries =
            serde_json::from_value(json!({"entries": null, "total": 0})).unwrap();
        assert!(entries.entries.is_empty());
    }

    #[test]
    fn mtu_result_flattens_info_fields() {
        let result: MTUResult = serde_json::from_value(json!({
            "adapter_id": "a",
            "current": 1500,
            "original": 1500,
            "target": "1.1.1.1",
            "recommended": 1480,
            "at_limit": false
        }))
        .unwrap();
        assert_eq!(result.info.current, 1500);
        assert_eq!(result.recommended, 1480);
    }

    #[test]
    fn ai_and_updater_shapes_decode() {
        let snapshot: AISnapshot = serde_json::from_value(json!({
            "running": true,
            "entries": [{"id": "1", "role": "assistant", "text": "hi"}],
            "pending": 1,
            "entries_version": 7
        }))
        .unwrap();
        assert_eq!(snapshot.entries.len(), 1);
        assert_eq!(snapshot.entries_version, 7);
        let check: UpdateCheckResult = serde_json::from_value(json!({
            "current_version": "2.9.0-beta.1",
            "available": true,
            "release": {"tag_name": "v2.9.0", "notes": "# Notes", "installer_urls": null}
        }))
        .unwrap();
        assert!(check.available);
        assert_eq!(check.release.tag_name, "v2.9.0");
        assert!(check.release.installer_urls.is_empty());
    }
}
