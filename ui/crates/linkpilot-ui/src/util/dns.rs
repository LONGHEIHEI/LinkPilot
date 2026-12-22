//! Connection and DNS history formatting helpers.

use linkpilot_ipc::{AdapterView, AppSettings, DNSRecord, DNSTestResolveResult};

use super::{format_local_time_ms, parse_rfc3339_seconds, tr, Lang};

/// Connection traffic formatter mirroring the Wails Connections page:
/// one decimal for KB/MB/GB, whole bytes below 1 KiB.
pub fn format_connection_bytes(value: i64) -> String {
    let value = value.max(0) as f64;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    const KIB: f64 = 1024.0;
    if value >= GIB {
        format!("{:.1} GB", value / GIB)
    } else if value >= MIB {
        format!("{:.1} MB", value / MIB)
    } else if value >= KIB {
        format!("{:.1} KB", value / KIB)
    } else {
        format!("{:.0} B", value)
    }
}

/// Local clock time for one captured DNS resolution record.
pub fn format_dns_record_time(timestamp: &str, lang: Lang) -> String {
    match parse_rfc3339_seconds(timestamp) {
        Some(seconds) => format_local_time_ms(Some(seconds * 1000), lang),
        None => "—".into(),
    }
}

/// Compact resolver latency label.
pub fn format_dns_latency(duration_ms: f64) -> String {
    if !duration_ms.is_finite() || duration_ms < 0.0 {
        return "—".into();
    }
    if duration_ms < 10.0 {
        format!("{duration_ms:.1} ms")
    } else {
        format!("{} ms", duration_ms.round() as i64)
    }
}

/// Protocol label for the resolver path that answered a lookup.
pub fn format_dns_transport(transport: &str) -> String {
    let normalized = transport.trim().to_ascii_lowercase();
    match normalized.as_str() {
        "" => "—".into(),
        "doh" => "DoH".into(),
        "dot" => "DoT".into(),
        "udp" => "UDP".into(),
        "tcp" => "TCP".into(),
        other => other.to_ascii_uppercase(),
    }
}

fn join_dns_addresses(addresses: &[String], primary: &str) -> String {
    let mut values: Vec<&str> = Vec::new();
    for address in addresses
        .iter()
        .map(|value| value.trim())
        .chain(std::iter::once(primary.trim()))
    {
        if !address.is_empty() && !values.contains(&address) {
            values.push(address);
        }
    }
    if values.is_empty() {
        "—".into()
    } else {
        values.join(", ")
    }
}

/// All resolved addresses, falling back to the primary address field.
pub fn dns_record_ips(record: &DNSRecord) -> String {
    join_dns_addresses(&record.addresses, &record.address)
}

/// Resolved addresses returned by one test lookup.
pub fn dns_test_resolved_ips(result: &DNSTestResolveResult) -> String {
    join_dns_addresses(&result.addresses, &result.address)
}

/// Secondary detail for a test lookup source: protocol, server and DoH path.
pub fn dns_test_source_secondary(result: &DNSTestResolveResult) -> String {
    let mut parts: Vec<String> = Vec::new();
    let transport = format_dns_transport(&result.transport);
    if transport != "—" {
        parts.push(transport);
    }
    let server = result.server.trim();
    if !server.is_empty() {
        parts.push(server.to_string());
    }
    let path = result.doh_path.trim();
    if !path.is_empty() {
        parts.push(path.to_string());
    }
    if parts.is_empty() {
        "—".into()
    } else {
        parts.join(" · ")
    }
}

/// Primary resolver attribution label (provider name or server).
pub fn dns_record_source_primary(record: &DNSRecord) -> String {
    let provider = record.provider.trim();
    if !provider.is_empty() {
        return provider.to_string();
    }
    let server = record.server.trim();
    if !server.is_empty() {
        return server.to_string();
    }
    "—".into()
}

/// Secondary resolver detail combining protocol and endpoint/server.
pub fn dns_record_source_secondary(record: &DNSRecord) -> String {
    let transport = format_dns_transport(&record.transport);
    let server = record.server.trim();
    match (transport.as_str(), server.is_empty()) {
        ("—", true) => "—".into(),
        ("—", false) => server.to_string(),
        (protocol, true) => protocol.to_string(),
        (protocol, false) => format!("{protocol} · {server}"),
    }
}

/// Short status label for a DNS history row.
pub fn dns_record_status_label(lang: Lang, record: &DNSRecord) -> String {
    if !record.success {
        return tr(lang, "失败", "Failed").to_string();
    }
    if record.cached {
        tr(lang, "缓存命中", "Cache hit").to_string()
    } else {
        tr(lang, "成功", "Success").to_string()
    }
}

/// Full multi-line details shown in the row tooltip.
pub fn format_dns_record_details(lang: Lang, record: &DNSRecord) -> String {
    let timestamp = record.timestamp.trim();
    let timestamp = if timestamp.is_empty() {
        "—"
    } else {
        timestamp
    };
    let record_type = if record.record_type.trim().is_empty() {
        "—"
    } else {
        record.record_type.trim()
    };
    let server = if record.server.trim().is_empty() {
        "—"
    } else {
        record.server.trim()
    };
    let mut lines = vec![
        format!("{}: {timestamp}", tr(lang, "时间", "Time")),
        format!(
            "{}: {} ({record_type})",
            tr(lang, "域名", "Domain"),
            record.domain.trim()
        ),
        format!(
            "{}: {}",
            tr(lang, "解析结果", "Resolved"),
            dns_record_ips(record)
        ),
        format!(
            "{}: {}",
            tr(lang, "DNS 来源", "DNS source"),
            dns_record_source_primary(record)
        ),
        format!(
            "{}: {}",
            tr(lang, "协议", "Protocol"),
            format_dns_transport(&record.transport)
        ),
        format!("{}: {server}", tr(lang, "服务器", "Server")),
        format!(
            "{}: {}",
            tr(lang, "耗时", "Latency"),
            format_dns_latency(record.duration_ms)
        ),
        format!(
            "{}: {}",
            tr(lang, "状态", "Status"),
            dns_record_status_label(lang, record)
        ),
    ];
    if !record.doh_path.trim().is_empty() {
        lines.push(format!("Path: {}", record.doh_path.trim()));
    }
    if !record.policy.trim().is_empty() {
        lines.push(format!(
            "{}: {}",
            tr(lang, "策略", "Policy"),
            record.policy.trim()
        ));
    }
    if !record.adapter.trim().is_empty() {
        lines.push(format!(
            "{}: {}",
            tr(lang, "网卡", "Adapter"),
            record.adapter.trim()
        ));
    }
    if !record.error.trim().is_empty() {
        lines.push(format!(
            "{}: {}",
            tr(lang, "错误", "Error"),
            record.error.trim()
        ));
    }
    lines.join("\n")
}

/// Connection duration from an RFC3339 `started_at` to `now_ms`.
pub fn format_connection_duration(started_at: &str, now_ms: i64) -> String {
    let Some(started) = parse_rfc3339_seconds(started_at) else {
        return "—".into();
    };
    let seconds = ((now_ms - started * 1000) / 1000).max(0);
    let hours = seconds / 3600;
    let minutes = (seconds % 3600) / 60;
    let remaining = seconds % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{remaining:02}")
    } else {
        format!("{minutes}:{remaining:02}")
    }
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|value| value.as_millis() as i64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// DNS takeover / saved-config summary
// ---------------------------------------------------------------------------

/// Engine state that decides how DNS behaves for proxy traffic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DnsTakeoverState {
    EngineStopped,
    ProxyMode,
    TunSystemDns,
    TunTakeover,
}

/// TUN takeover means TUN mode with a policy that is not system DNS.
pub fn dns_takeover_active(engine_mode: &str, dns_policy: &str) -> bool {
    engine_mode.trim().eq_ignore_ascii_case("tun")
        && !dns_policy.trim().eq_ignore_ascii_case("system")
}

pub fn dns_takeover_state(
    engine_running: bool,
    engine_mode: &str,
    dns_policy: &str,
) -> DnsTakeoverState {
    if !engine_running {
        return DnsTakeoverState::EngineStopped;
    }
    if !engine_mode.trim().eq_ignore_ascii_case("tun") {
        return DnsTakeoverState::ProxyMode;
    }
    if dns_takeover_active(engine_mode, dns_policy) {
        DnsTakeoverState::TunTakeover
    } else {
        DnsTakeoverState::TunSystemDns
    }
}

fn normalized_or(value: &str, fallback: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.to_ascii_lowercase()
    }
}

fn join_server_list(list: &Option<Vec<String>>) -> String {
    let items: Vec<&str> = list
        .as_ref()
        .map(|values| {
            values
                .iter()
                .map(|value| value.trim())
                .filter(|value| !value.is_empty())
                .collect()
        })
        .unwrap_or_default();
    items.join(", ")
}

/// Snapshot of the saved DNS configuration shown on the DNS page.
#[derive(Clone, Debug, PartialEq)]
pub struct DnsSavedSummary {
    pub state: DnsTakeoverState,
    pub policy: String,
    pub dns_mode: String,
    pub default_server: String,
    pub servers: String,
    pub doh_servers: String,
    pub dot_servers: String,
    pub egress_mode: String,
    pub egress_adapter: String,
    pub domain_rule_count: usize,
}

pub fn dns_saved_summary(
    settings: &AppSettings,
    engine_running: bool,
    engine_mode: &str,
    adapters: &[AdapterView],
) -> DnsSavedSummary {
    let policy = normalized_or(&settings.dns_policy, "auto");
    let egress_mode = normalized_or(&settings.dns_egress_mode, "auto");
    let adapter_id = settings.dns_adapter_id.as_deref().unwrap_or("").trim();
    let egress_adapter = if egress_mode == "adapter" && !adapter_id.is_empty() {
        adapters
            .iter()
            .find(|adapter| adapter.id.trim() == adapter_id)
            .map(|adapter| {
                let name = adapter.name.trim();
                if name.is_empty() {
                    adapter_id.to_string()
                } else {
                    name.to_string()
                }
            })
            .unwrap_or_else(|| adapter_id.to_string())
    } else {
        String::new()
    };
    DnsSavedSummary {
        state: dns_takeover_state(engine_running, engine_mode, &policy),
        policy,
        dns_mode: normalized_or(&settings.dns_mode, "fakeip"),
        default_server: settings.dns_server.trim().to_string(),
        servers: join_server_list(&settings.dns_servers),
        doh_servers: join_server_list(&settings.doh_servers),
        dot_servers: join_server_list(&settings.dot_servers),
        egress_mode,
        egress_adapter,
        domain_rule_count: settings.dns_domain_rules.len(),
    }
}

/// Headline and compact tag for the takeover summary state.
pub fn dns_takeover_labels(lang: Lang, state: DnsTakeoverState) -> (&'static str, &'static str) {
    match state {
        DnsTakeoverState::EngineStopped => (
            tr(
                lang,
                "引擎未运行，DNS 接管未生效",
                "Engine stopped · DNS takeover inactive",
            ),
            tr(lang, "未接管", "Inactive"),
        ),
        DnsTakeoverState::ProxyMode => (
            tr(
                lang,
                "代理模式运行中，不接管系统 DNS",
                "Proxy mode · system DNS not taken over",
            ),
            tr(lang, "未接管", "Inactive"),
        ),
        DnsTakeoverState::TunSystemDns => (
            tr(
                lang,
                "TUN 模式使用系统 DNS（不接管）",
                "TUN mode · using system DNS",
            ),
            tr(lang, "系统 DNS", "System DNS"),
        ),
        DnsTakeoverState::TunTakeover => (
            tr(
                lang,
                "TUN 模式将透明接管 DNS 查询",
                "TUN mode · transparent DNS takeover",
            ),
            tr(lang, "DNS 接管", "DNS takeover"),
        ),
    }
}

pub fn dns_policy_label(lang: Lang, policy: &str) -> String {
    match policy.trim().to_ascii_lowercase().as_str() {
        "" | "auto" => tr(lang, "自动", "Auto").to_string(),
        "off" => tr(lang, "关闭", "Off").to_string(),
        "system" => tr(lang, "系统 DNS", "System DNS").to_string(),
        "alidns" => tr(lang, "阿里 DNS", "AliDNS").to_string(),
        "dnspod" => "DNSPod".to_string(),
        "google" => "Google DNS".to_string(),
        "custom" => tr(lang, "自定义 DoH", "Custom DoH").to_string(),
        "doh" => tr(lang, "仅 DoH", "DoH only").to_string(),
        "dot" => "DoT".to_string(),
        other => other.to_string(),
    }
}

pub fn dns_mode_label(mode: &str) -> String {
    match mode.trim().to_ascii_lowercase().as_str() {
        "" => "—".into(),
        "fakeip" => "FakeIP".into(),
        "redir-host" => "Redir-Host".into(),
        other => other.to_string(),
    }
}

pub fn dns_egress_mode_label(lang: Lang, mode: &str) -> String {
    match mode.trim().to_ascii_lowercase().as_str() {
        "" | "auto" => tr(lang, "自动", "Auto").to_string(),
        "system" => tr(lang, "系统路由", "System routing").to_string(),
        "adapter" => tr(lang, "指定网卡", "Specific adapter").to_string(),
        other => other.to_string(),
    }
}

/// Policy label for a test result, falling back to the raw engine value.
pub fn dns_effective_policy_label(lang: Lang, policy: &str) -> String {
    let trimmed = policy.trim();
    if trimmed.is_empty() {
        return "—".into();
    }
    let known = [
        "auto", "off", "system", "alidns", "dnspod", "google", "custom", "doh", "dot",
    ];
    if known.contains(&trimmed.to_ascii_lowercase().as_str()) {
        dns_policy_label(lang, trimmed)
    } else {
        trimmed.to_string()
    }
}
