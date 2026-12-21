//! Local deserialization models for the Phase 1 backend result shapes.
//!
//! `linkpilot-ipc::types` holds the Phase 0 surface and the handshake; the
//! additional Phase 1 service structs live here so the UI crate controls its
//! own optional/default handling. All fields default so additive backend
//! changes cannot break rendering.

use linkpilot_ipc::RoutingRule;
use serde::{Deserialize, Deserializer, Serialize};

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

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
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

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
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

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct RoutingValidation {
    pub valid: bool,
    pub rule: Option<RoutingRule>,
    pub message: String,
    pub duplicate: bool,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct RoutingBatchItem {
    pub input: String,
    pub status: String,
    pub rule: Option<RoutingRule>,
    pub message: String,
    pub existing_outbound: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct RoutingBatchPreview {
    #[serde(deserialize_with = "null_as_default")]
    pub items: Vec<RoutingBatchItem>,
    pub add_count: i32,
    pub duplicate_count: i32,
    pub conflict_count: i32,
    pub invalid_count: i32,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct RunningProcess {
    pub name: String,
    pub icon: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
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
    pub entry_count: Option<i32>,
    pub ignored_count: i32,
    pub last_error: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct RuleSetEntry {
    pub kind: String,
    pub value: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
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
pub struct DNSCacheClearResult {
    pub memory_cleared: i64,
    pub persistent_cleared: bool,
    pub persistent_pending: bool,
    pub tun_running: bool,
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
pub struct MCPStatus {
    pub enabled: bool,
    pub url: String,
    pub read_only: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct MCPConnection {
    pub status: MCPStatus,
    pub token: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct MCPPendingApproval {
    pub id: String,
    pub tool: String,
    pub arguments: String,
    pub description: String,
    pub at: String,
}

/// Pending approval list accepts either the bare `mcp.pending` array or an
/// object wrapping it as `pending`.
#[derive(Debug, Clone, Default)]
pub struct MCPPendingSnapshot {
    pub pending: Vec<MCPPendingApproval>,
}

impl<'de> Deserialize<'de> for MCPPendingSnapshot {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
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
    fn mcp_and_updater_shapes_decode() {
        let status: MCPStatus = serde_json::from_value(json!({
            "enabled": true,
            "url": "http://127.0.0.1:17653/mcp",
            "read_only": false
        }))
        .unwrap();
        assert!(status.enabled && !status.read_only);
        let connection: MCPConnection = serde_json::from_value(json!({
            "status": {"enabled": true, "url": "http://127.0.0.1:17653/mcp", "read_only": true},
            "token": "secret"
        }))
        .unwrap();
        assert_eq!(connection.token, "secret");
        assert!(connection.status.read_only);
        let array: MCPPendingSnapshot = serde_json::from_value(json!([
            {"id": "pending-1", "tool": "set_rule", "arguments": "{}", "description": "add rule", "at": "2026-01-01T00:00:00Z"}
        ]))
        .unwrap();
        assert_eq!(array.pending.len(), 1);
        assert_eq!(array.pending[0].tool, "set_rule");
        let object: MCPPendingSnapshot =
            serde_json::from_value(json!({"pending": [{"id": "pending-2"}]})).unwrap();
        assert_eq!(object.pending[0].id, "pending-2");
        let empty: MCPPendingSnapshot = serde_json::from_value(json!(null)).unwrap();
        assert!(empty.pending.is_empty());

        let check: UpdateCheckResult = serde_json::from_value(json!({
            "current_version": "0.1.0",
            "available": true,
            "release": {"tag_name": "v2.9.0", "notes": "# Notes", "installer_urls": null}
        }))
        .unwrap();
        assert!(check.available);
        assert_eq!(check.release.tag_name, "v2.9.0");
        assert!(check.release.installer_urls.is_empty());
    }
}
