//! Connection and DNS history formatting helpers.

use linkpilot_ipc::{
    AdapterView, AppSettings, DNSCacheEntry, DNSRecord, DNSRecordsSnapshot, DNSTestResolveResult,
};

use super::{
    format_duration_seconds, format_local_time_ms, format_timestamp, parse_rfc3339_seconds, tr,
    Lang,
};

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

/// Localized label for a resolver transport or rewrite source token.
pub fn format_dns_transport(transport: &str) -> String {
    let normalized = transport.trim().to_ascii_lowercase();
    match normalized.as_str() {
        "" => "—".into(),
        "doh" => "DoH".into(),
        "dot" => "DoT".into(),
        "udp" => "UDP".into(),
        "tcp" => "TCP".into(),
        "rule" => "Rule".into(),
        "hosts" => "Hosts".into(),
        other => other.to_ascii_uppercase(),
    }
}

/// Localized label for the matched DNS rewrite mode (`exact` / `wildcard`).
pub fn dns_rewrite_mode_label(lang: Lang, mode: &str) -> String {
    match mode.trim().to_ascii_lowercase().as_str() {
        "exact" => tr(lang, "精确", "Exact").to_string(),
        "wildcard" => tr(lang, "通配子域", "Wildcard subdomains").to_string(),
        "" => "—".into(),
        other => other.to_string(),
    }
}

/// Combined matched rewrite rule and mode for summaries and details.
pub fn dns_rewrite_rule_summary(lang: Lang, rule: &str, mode: &str) -> String {
    let rule = rule.trim();
    if rule.is_empty() {
        return "—".into();
    }
    let mode = mode.trim();
    if mode.is_empty() {
        rule.to_string()
    } else {
        format!("{rule} · {}", dns_rewrite_mode_label(lang, mode))
    }
}

/// Joined rewrite target list for summaries and details.
pub fn dns_rewrite_targets_summary(targets: &[String]) -> String {
    let values: Vec<&str> = targets
        .iter()
        .map(|target| target.trim())
        .filter(|target| !target.is_empty())
        .collect();
    if values.is_empty() {
        "—".into()
    } else {
        values.join(", ")
    }
}

/// Localized label for a per-domain DNS address-family policy.
pub fn dns_address_family_label(lang: Lang, value: &str) -> String {
    match value.trim().to_ascii_lowercase().as_str() {
        "" | "auto" => tr(lang, "自动", "Auto").to_string(),
        "ipv4" => tr(lang, "仅 IPv4", "IPv4 only").to_string(),
        "ipv6" => tr(lang, "仅 IPv6", "IPv6 only").to_string(),
        "prefer_ipv4" => tr(lang, "优先 IPv4", "Prefer IPv4").to_string(),
        "prefer_ipv6" => tr(lang, "优先 IPv6", "Prefer IPv6").to_string(),
        other => other.to_string(),
    }
}

/// Tooltip for the per-domain address-family selector. It spells out that
/// strict modes work by blocking the other family while preferences only guide
/// engine-internal connections; system/browser resolver ordering stays external.
pub fn dns_address_family_help(lang: Lang) -> &'static str {
    tr(
        lang,
        "自动：使用全局 DNS 策略。仅 IPv4 / 仅 IPv6：拦截另一地址族的查询，并在引擎内部连接中强制该地址族。优先 IPv4 / 优先 IPv6：引擎内部连接优先该地址族，不可用时回退。系统或浏览器自行选择地址族时，查询顺序无法保证，外部程序仍可能使用另一地址族。",
        "Auto follows the global DNS policy. IPv4 only / IPv6 only block the other family's queries and force that family for engine-internal connections. Prefer IPv4 / Prefer IPv6 prefer that family for engine-internal connections and fall back when unavailable. System or browser resolvers choose address families on their own, so query order is not guaranteed and external apps may still use the other family.",
    )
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

/// True when a successful lookup matched a rule (for example a DNS rewrite)
/// that has no target in the requested address family (NODATA).
pub fn dns_test_is_nodata(result: &DNSTestResolveResult) -> bool {
    result.success && !result.blocked && matches!(dns_test_resolved_ips(result).trim(), "—" | "-")
}

/// True when a successful history record is a NODATA answer.
pub fn dns_record_is_nodata(record: &DNSRecord) -> bool {
    record.success && !record.blocked && matches!(dns_record_ips(record).trim(), "—" | "-")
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
    if record.blocked {
        return tr(lang, "已拦截", "Blocked").to_string();
    }
    if !record.success {
        return tr(lang, "失败", "Failed").to_string();
    }
    if record.cached {
        tr(lang, "缓存命中", "Cache hit").to_string()
    } else if dns_record_is_nodata(record) {
        tr(lang, "无数据 (NODATA)", "No data (NODATA)").to_string()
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
    if !record.matched_rule.trim().is_empty() {
        lines.push(format!(
            "{}: {}",
            tr(lang, "匹配规则", "Matched rule"),
            record.matched_rule.trim()
        ));
    }
    if !record.rewrite_rule.trim().is_empty() {
        lines.push(format!(
            "{}: {}",
            tr(lang, "重写规则", "Rewrite rule"),
            dns_rewrite_rule_summary(lang, &record.rewrite_rule, &record.rewrite_mode)
        ));
    }
    if !record.rewrite_targets.is_empty() {
        lines.push(format!(
            "{}: {}",
            tr(lang, "重写目标", "Rewrite targets"),
            dns_rewrite_targets_summary(&record.rewrite_targets)
        ));
    }
    lines.push(format!(
        "{}: {}",
        tr(lang, "地址族", "Address family"),
        dns_address_family_label(lang, &record.address_family)
    ));
    if record.blocked {
        lines.push(format!(
            "{}: {}",
            tr(lang, "拦截", "Blocked"),
            tr(lang, "是", "Yes")
        ));
    }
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
    format_duration_seconds((now_ms - started * 1000) / 1000)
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

// ---------------------------------------------------------------------------
// DNS history filtering, cache entries and export helpers
// ---------------------------------------------------------------------------

/// Record type filter for the DNS history list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DnsRecordTypeFilter {
    All,
    A,
    Aaaa,
    Other,
}

/// Outcome filter for the DNS history list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DnsOutcomeFilter {
    All,
    Success,
    Cached,
    Failed,
}

pub const DNS_RECORD_TYPE_FILTERS: [DnsRecordTypeFilter; 4] = [
    DnsRecordTypeFilter::All,
    DnsRecordTypeFilter::A,
    DnsRecordTypeFilter::Aaaa,
    DnsRecordTypeFilter::Other,
];

pub const DNS_OUTCOME_FILTERS: [DnsOutcomeFilter; 4] = [
    DnsOutcomeFilter::All,
    DnsOutcomeFilter::Success,
    DnsOutcomeFilter::Cached,
    DnsOutcomeFilter::Failed,
];

pub fn dns_record_type_filter_label(lang: Lang, filter: DnsRecordTypeFilter) -> &'static str {
    match filter {
        DnsRecordTypeFilter::All => tr(lang, "全部类型", "All types"),
        DnsRecordTypeFilter::A => "A",
        DnsRecordTypeFilter::Aaaa => "AAAA",
        DnsRecordTypeFilter::Other => tr(lang, "其他", "Other"),
    }
}

pub fn dns_outcome_filter_label(lang: Lang, filter: DnsOutcomeFilter) -> &'static str {
    match filter {
        DnsOutcomeFilter::All => tr(lang, "全部结果", "All results"),
        DnsOutcomeFilter::Success => tr(lang, "成功", "Success"),
        DnsOutcomeFilter::Cached => tr(lang, "缓存命中", "Cache hit"),
        DnsOutcomeFilter::Failed => tr(lang, "失败", "Failed"),
    }
}

pub fn dns_record_matches_type(record_type: &str, filter: DnsRecordTypeFilter) -> bool {
    let normalized = record_type.trim().to_ascii_uppercase();
    match filter {
        DnsRecordTypeFilter::All => true,
        DnsRecordTypeFilter::A => normalized == "A",
        DnsRecordTypeFilter::Aaaa => normalized == "AAAA",
        DnsRecordTypeFilter::Other => normalized != "A" && normalized != "AAAA",
    }
}

pub fn dns_record_matches_outcome(record: &DNSRecord, filter: DnsOutcomeFilter) -> bool {
    match filter {
        DnsOutcomeFilter::All => true,
        DnsOutcomeFilter::Success => record.success,
        DnsOutcomeFilter::Cached => record.success && record.cached,
        DnsOutcomeFilter::Failed => !record.success,
    }
}

/// Filters DNS history records by domain keyword, record type and outcome.
/// Domain matching is case-insensitive substring matching on the domain only.
pub fn filter_dns_records(
    records: &[DNSRecord],
    query: &str,
    type_filter: DnsRecordTypeFilter,
    outcome_filter: DnsOutcomeFilter,
) -> Vec<DNSRecord> {
    let needle = query.trim().to_ascii_lowercase();
    records
        .iter()
        .filter(|record| {
            (needle.is_empty() || record.domain.trim().to_ascii_lowercase().contains(&needle))
                && dns_record_matches_type(&record.record_type, type_filter)
                && dns_record_matches_outcome(record, outcome_filter)
        })
        .cloned()
        .collect()
}

/// API parameter value for the DNS history record type filter.
pub fn dns_record_type_filter_param(filter: DnsRecordTypeFilter) -> &'static str {
    match filter {
        DnsRecordTypeFilter::All => "all",
        DnsRecordTypeFilter::A => "a",
        DnsRecordTypeFilter::Aaaa => "aaaa",
        DnsRecordTypeFilter::Other => "other",
    }
}

/// API parameter value for the DNS history outcome filter.
pub fn dns_outcome_filter_param(filter: DnsOutcomeFilter) -> &'static str {
    match filter {
        DnsOutcomeFilter::All => "all",
        DnsOutcomeFilter::Success => "success",
        DnsOutcomeFilter::Cached => "cached",
        DnsOutcomeFilter::Failed => "failed",
    }
}

/// True when a snapshot records are a server-side page window. Legacy
/// snapshots and synthesized legacy metadata (no offset/limit) fall back to
/// client-side slicing over the full record list.
pub fn dns_snapshot_has_page_metadata(snapshot: &DNSRecordsSnapshot) -> bool {
    snapshot.offset > 0 || snapshot.limit > 0
}

/// Clamped pagination summary for the DNS history list, with legacy fallback.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DnsRecordsPageInfo {
    pub total: usize,
    pub filtered_total: usize,
    pub page: usize,
    pub pages: usize,
    pub start: usize,
    pub end: usize,
    pub server_paged: bool,
}

pub fn dns_records_page_info(
    snapshot: &DNSRecordsSnapshot,
    requested_page: usize,
    page_size: usize,
    query: &str,
    type_filter: DnsRecordTypeFilter,
    outcome_filter: DnsOutcomeFilter,
) -> DnsRecordsPageInfo {
    let page_size = page_size.max(1);
    let server_paged = dns_snapshot_has_page_metadata(snapshot);
    let (total, filtered_total) = if server_paged {
        (snapshot.total, snapshot.filtered_total)
    } else {
        let records = &snapshot.records;
        (
            records.len(),
            filter_dns_records(records, query, type_filter, outcome_filter).len(),
        )
    };
    let pages = filtered_total.div_ceil(page_size);
    let page = if pages == 0 {
        0
    } else {
        requested_page.min(pages - 1)
    };
    let start = page.saturating_mul(page_size);
    let end = if server_paged {
        start
            .saturating_add(snapshot.records.len())
            .min(filtered_total)
    } else {
        start.saturating_add(page_size).min(filtered_total)
    };
    DnsRecordsPageInfo {
        total,
        filtered_total,
        page,
        pages,
        start,
        end,
        server_paged,
    }
}

/// Resolved addresses for one cache entry, falling back to the primary field.
pub fn dns_cache_entry_ips(entry: &DNSCacheEntry) -> String {
    join_dns_addresses(&entry.addresses, &entry.address)
}

pub fn dns_cache_entry_source_primary(entry: &DNSCacheEntry) -> String {
    let provider = entry.provider.trim();
    if !provider.is_empty() {
        return provider.to_string();
    }
    let server = entry.server.trim();
    if !server.is_empty() {
        return server.to_string();
    }
    "—".into()
}

pub fn dns_cache_entry_source_secondary(entry: &DNSCacheEntry) -> String {
    let transport = format_dns_transport(&entry.transport);
    let server = entry.server.trim();
    match (transport.as_str(), server.is_empty()) {
        ("—", true) => "—".into(),
        ("—", false) => server.to_string(),
        (protocol, true) => protocol.to_string(),
        (protocol, false) => protocol.to_string() + " · " + server,
    }
}

/// Remaining TTL label for a cache entry (`—` when non-positive).
pub fn format_dns_cache_ttl(ttl_seconds: i32, lang: Lang) -> String {
    if ttl_seconds <= 0 {
        return "—".into();
    }
    match lang {
        Lang::Zh => ttl_seconds.to_string() + " 秒",
        Lang::En => ttl_seconds.to_string() + "s",
    }
}

/// Local expiry clock label for a cache entry.
pub fn format_dns_cache_expiry(expires_at: &str, lang: Lang) -> String {
    match parse_rfc3339_seconds(expires_at) {
        Some(seconds) if seconds > 0 => format_local_time_ms(Some(seconds * 1000), lang),
        _ => "—".into(),
    }
}

/// Timestamped export file name for a record prefix, e.g.
/// `dns-records-20261222-010203.json`.
fn export_filename(prefix: &str, format: &str, unix_seconds: i64) -> String {
    let stamp = format_timestamp(unix_seconds);
    let digits: String = stamp.chars().filter(|ch| ch.is_ascii_digit()).collect();
    let compact = if digits.len() >= 14 {
        digits[..8].to_string() + "-" + &digits[8..14]
    } else {
        "00000000-000000".into()
    };
    let ext = if format.trim().eq_ignore_ascii_case("csv") {
        "csv"
    } else {
        "json"
    };
    prefix.to_string() + &compact + "." + ext
}

/// Default export path under `config_dir/exports`, falling back to the bare
/// timestamped file name when the config directory is unknown.
fn export_default_path(prefix: &str, config_dir: &str, format: &str, unix_seconds: i64) -> String {
    let filename = export_filename(prefix, format, unix_seconds);
    let dir = config_dir.trim();
    if dir.is_empty() {
        return filename;
    }
    let separator = if dir.contains('\\') { "\\" } else { "/" };
    let trimmed = dir.trim_end_matches(['\\', '/']);
    trimmed.to_string() + separator + "exports" + separator + &filename
}

/// Timestamped DNS export file name, e.g. `dns-records-20261222-010203.json`.
#[cfg(test)]
pub fn dns_export_filename(format: &str, unix_seconds: i64) -> String {
    export_filename("dns-records-", format, unix_seconds)
}

/// Directory containing the persisted settings file, or empty when unknown.
pub fn dns_export_config_dir(config_path: &str) -> String {
    let trimmed = config_path.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    std::path::Path::new(trimmed)
        .parent()
        .map(|path| path.to_string_lossy().to_string())
        .unwrap_or_default()
}

/// Default export path under `config_dir/exports`, falling back to the bare
/// timestamped file name when the config directory is unknown.
pub fn dns_export_default_path(config_dir: &str, format: &str, unix_seconds: i64) -> String {
    export_default_path("dns-records-", config_dir, format, unix_seconds)
}

/// Timestamped traffic export file name, e.g. `traffic-stats-20261222-010203.csv`.
#[cfg(test)]
pub fn traffic_export_filename(format: &str, unix_seconds: i64) -> String {
    export_filename("traffic-stats-", format, unix_seconds)
}

/// Default traffic export path under `config_dir/exports`.
pub fn traffic_export_default_path(config_dir: &str, format: &str, unix_seconds: i64) -> String {
    export_default_path("traffic-stats-", config_dir, format, unix_seconds)
}

/// Replaces the extension of an export path when the format changes.
pub fn dns_export_path_with_format(path: &str, format: &str) -> String {
    let trimmed = path.trim();
    let ext = if format.trim().eq_ignore_ascii_case("csv") {
        "csv"
    } else {
        "json"
    };
    if trimmed.is_empty() {
        return String::new();
    }
    let target = std::path::Path::new(trimmed);
    match target.extension().and_then(|value| value.to_str()) {
        Some(old_extension) => {
            let suffix = ".".to_string() + old_extension;
            if trimmed.ends_with(&suffix) {
                trimmed[..trimmed.len() - suffix.len()].to_string() + "." + ext
            } else {
                trimmed.to_string()
            }
        }
        None => trimmed.to_string() + "." + ext,
    }
}

/// Replaces the extension of a traffic export path when the format changes.
pub fn traffic_export_path_with_format(path: &str, format: &str) -> String {
    dns_export_path_with_format(path, format)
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
