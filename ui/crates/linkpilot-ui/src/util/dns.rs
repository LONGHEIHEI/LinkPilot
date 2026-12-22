//! Connection and DNS history formatting helpers.

use linkpilot_ipc::DNSRecord;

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

/// All resolved addresses, falling back to the primary address field.
pub fn dns_record_ips(record: &DNSRecord) -> String {
    let mut values: Vec<&str> = Vec::new();
    for address in record
        .addresses
        .iter()
        .map(|value| value.trim())
        .chain(std::iter::once(record.address.trim()))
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
