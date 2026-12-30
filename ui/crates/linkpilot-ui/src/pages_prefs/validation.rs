//! Settings and DNS validation helpers.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use linkpilot_ipc::{AdapterView, AppSettings, DnsDomainRule, DnsHost, DnsRewriteRule};

use crate::util::*;

pub(super) const ALLOWED_TUN_STACKS: [&str; 3] = ["system", "mixed", "gvisor"];
pub(super) const ALLOWED_DNS_POLICIES: [&str; 9] = [
    "auto", "off", "system", "alidns", "dnspod", "google", "custom", "doh", "dot",
];
pub(super) const ALLOWED_EGRESS_MODES: [&str; 3] = ["auto", "system", "adapter"];
pub(super) const ALLOWED_DNS_MODES: [&str; 2] = ["fakeip", "redir-host"];
pub(crate) const MAX_DNS_DOMAIN_RULES: usize = 64;
pub(crate) const MAX_DNS_HOSTS: usize = 512;
pub(crate) const MAX_DNS_REWRITES: usize = 512;
pub(super) const ALLOWED_LANGUAGES: [&str; 2] = ["zh", "en"];
pub(super) const ALLOWED_UPDATE_CHANNELS: [&str; 2] = ["stable", "preview"];

pub(super) const LANGUAGE_OPTIONS: [(&str, &str, &str); 2] =
    [("zh", "简体中文", "简体中文"), ("en", "English", "English")];
pub(super) const UPDATE_CHANNEL_OPTIONS: [(&str, &str, &str); 2] = [
    ("stable", "稳定版", "Stable"),
    ("preview", "预览版", "Preview"),
];
pub(super) const TUN_STACK_OPTIONS: [(&str, &str, &str); 3] = [
    ("system", "System", "System"),
    ("mixed", "Mixed", "Mixed"),
    ("gvisor", "gVisor", "gVisor"),
];
pub(super) const DNS_POLICY_OPTIONS: [(&str, &str, &str); 9] = [
    ("auto", "自动", "Auto"),
    ("off", "关闭", "Off"),
    ("system", "系统 DNS", "System DNS"),
    ("alidns", "阿里 DNS", "AliDNS"),
    ("dnspod", "DNSPod", "DNSPod"),
    ("google", "Google DNS", "Google DNS"),
    ("custom", "自定义 DoH", "Custom DoH"),
    ("doh", "仅 DoH", "DoH only"),
    ("dot", "DoT", "DoT"),
];
pub(super) const DNS_EGRESS_OPTIONS: [(&str, &str, &str); 3] = [
    ("auto", "自动", "Auto"),
    ("system", "系统路由", "System routing"),
    ("adapter", "指定网卡", "Specific adapter"),
];
pub(super) const DNS_MODE_OPTIONS: [(&str, &str, &str); 2] = [
    ("fakeip", "FakeIP", "FakeIP"),
    ("redir-host", "Redir-Host", "Redir-Host"),
];
pub(super) const DNS_ADDRESS_FAMILY_OPTIONS: [(&str, &str, &str); 5] = [
    ("auto", "自动", "Auto"),
    ("ipv4", "仅 IPv4", "IPv4 only"),
    ("ipv6", "仅 IPv6", "IPv6 only"),
    ("prefer_ipv4", "优先 IPv4", "Prefer IPv4"),
    ("prefer_ipv6", "优先 IPv6", "Prefer IPv6"),
];

pub(super) fn select_options(
    items: &[(&str, &'static str, &'static str)],
    lang: Lang,
) -> Vec<(String, String)> {
    items
        .iter()
        .map(|(value, zh, en)| ((*value).to_string(), tr(lang, zh, en).to_string()))
        .collect()
}

/// Adapter choices for the DNS egress selector. Empty value means no explicit
/// adapter, loaded adapters are labeled with their name and address, and an
/// existing saved value missing from the current list stays selectable.
pub(super) fn dns_adapter_options(
    adapters: &[AdapterView],
    current: &str,
    lang: Lang,
) -> Vec<(String, String)> {
    let mut options = vec![(
        "".to_string(),
        tr(lang, "不指定", "Not specified").to_string(),
    )];
    for adapter in adapters {
        let id = adapter.id.trim();
        if id.is_empty() || options.iter().any(|(value, _)| value == id) {
            continue;
        }
        let name = adapter.name.trim();
        let primary = if name.is_empty() { id } else { name };
        let address = adapter.address.trim();
        let description = adapter.description.trim();
        let detail = if !address.is_empty() {
            address
        } else if !description.is_empty() {
            description
        } else {
            ""
        };
        let label = if detail.is_empty() {
            primary.to_string()
        } else {
            format!("{} ({})", primary, detail)
        };
        options.push((id.to_string(), label));
    }
    let current = current.trim();
    if !current.is_empty() && !options.iter().any(|(value, _)| value == current) {
        options.push((
            current.to_string(),
            format!(
                "{} ({})",
                current,
                tr(lang, "未在网卡列表中", "not in adapter list")
            ),
        ));
    }
    options
}

fn allowed_or_err(value: &str, allowed: &[&str], label: &str) -> Result<(), String> {
    if allowed.contains(&value) {
        Ok(())
    } else {
        Err(format!("unsupported {label}: {value}"))
    }
}

// ---------------------------------------------------------------------------
// Settings validation
// ---------------------------------------------------------------------------

fn is_valid_outbound(value: &str) -> bool {
    matches!(
        value,
        "aggregation" | "direct" | "reject" | "nic_ethernet" | "nic_wifi"
    ) || (value.starts_with("nic_") && value.len() > 4)
}

fn normalize_default_outbound(value: &str) -> Result<&str, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok("aggregation");
    }
    if !is_valid_outbound(trimmed)
        || trimmed.len() > 260
        || trimmed.contains(['\0', '\r', '\n', '\t'])
    {
        return Err(format!("invalid default outbound: {trimmed:?}"));
    }
    Ok(trimmed)
}

fn valid_unicast_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4 != Ipv4Addr::UNSPECIFIED && !v4.is_multicast() && !v4.is_link_local(),
        IpAddr::V6(v6) => {
            let first = v6.segments()[0];
            v6 != Ipv6Addr::UNSPECIFIED && !v6.is_multicast() && (first & 0xffc0) != 0xfe80
        }
    }
}

fn valid_hostname(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 {
        return false;
    }
    let trimmed = host.strip_suffix('.').unwrap_or(host);
    if trimmed.is_empty() {
        return false;
    }
    trimmed.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    })
}

fn parse_port_text(text: &str, label: &str) -> Result<u16, String> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!("{label} port must be a number between 1 and 65535"));
    }
    let port: u32 = text
        .parse()
        .map_err(|_| format!("{label} port must be a number between 1 and 65535"))?;
    if !(1..=65535).contains(&port) {
        return Err(format!("{label} port must be between 1 and 65535"));
    }
    Ok(port as u16)
}

/// Splits a URL authority into `(host, optional port)`. Bracketed IPv6 hosts
/// keep their brackets stripped; malformed brackets/trailing colons fail.
fn split_authority(authority: &str, label: &str) -> Result<(String, Option<u16>), String> {
    if let Some(rest) = authority.strip_prefix('[') {
        let Some((host, after)) = rest.split_once(']') else {
            return Err(format!("{label} address has an invalid IPv6 host"));
        };
        if host.parse::<Ipv6Addr>().is_err() {
            return Err(format!("{label} address has an invalid IPv6 host"));
        }
        if after.is_empty() {
            return Ok((host.to_string(), None));
        }
        let Some(port_text) = after.strip_prefix(':') else {
            return Err(format!("{label} address has an invalid host suffix"));
        };
        if port_text.is_empty() {
            return Err(format!("{label} port must be between 1 and 65535"));
        }
        return Ok((host.to_string(), Some(parse_port_text(port_text, label)?)));
    }
    if authority.matches(':').count() > 1 {
        return Err(format!("{label} address must bracket IPv6 hosts"));
    }
    if let Some((host, port_text)) = authority.rsplit_once(':') {
        if host.is_empty() {
            return Err(format!("{label} address is missing a host"));
        }
        if port_text.is_empty() {
            return Err(format!("{label} port must be between 1 and 65535"));
        }
        return Ok((host.to_string(), Some(parse_port_text(port_text, label)?)));
    }
    if authority.is_empty() {
        return Err(format!("{label} address is missing a host"));
    }
    Ok((authority.to_string(), None))
}

fn validate_host_address(host: &str, label: &str, reject_numeric_host: bool) -> Result<(), String> {
    if let Ok(ip) = host.parse::<IpAddr>() {
        if !valid_unicast_ip(ip) {
            return Err(format!("{label} IP address is not a valid unicast address"));
        }
        return Ok(());
    }
    if reject_numeric_host
        && host
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'.')
    {
        return Err(format!("{label} host is not a valid hostname"));
    }
    if !valid_hostname(host) {
        return Err(format!("{label} hostname is invalid"));
    }
    Ok(())
}

fn strip_prefix_ci<'a>(value: &'a str, prefix: &str) -> Option<&'a str> {
    let head = value.get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix) {
        value.get(prefix.len()..)
    } else {
        None
    }
}

fn validate_doh_url(value: &str) -> Result<(), String> {
    if value.len() > 2048 {
        return Err("DoH URL is longer than 2048 bytes".into());
    }
    if value
        .chars()
        .any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return Err("DoH URL contains invalid characters".into());
    }
    if value.contains('#') {
        return Err("DoH URL must not contain a fragment".into());
    }
    let Some(rest) = strip_prefix_ci(value, "https://") else {
        return Err("DoH URL must use https://".into());
    };
    let authority = rest.split(['/', '?']).next().unwrap_or_default();
    if authority.contains('@') {
        return Err("DoH URL must not contain credentials".into());
    }
    let (host, _port) = split_authority(authority, "DoH")?;
    validate_host_address(&host, "DoH", false)
}

fn validate_dot_url(value: &str) -> Result<(), String> {
    if value.len() > 2048 {
        return Err("DoT address is longer than 2048 bytes".into());
    }
    if value
        .chars()
        .any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return Err("DoT address contains invalid characters".into());
    }
    if value.contains(['?', '#']) {
        return Err("DoT address must not contain a query or fragment".into());
    }
    let Some(rest) = strip_prefix_ci(value, "tls://") else {
        return Err("DoT address must use tls://".into());
    };
    if rest.is_empty() {
        return Err("DoT address is missing a host".into());
    }
    if rest.contains('/') {
        return Err("DoT address must not contain a path".into());
    }
    if rest.contains('@') {
        return Err("DoT address must not contain credentials".into());
    }
    let (host, _port) = split_authority(rest, "DoT")?;
    validate_host_address(&host, "DoT", true)
}

pub(super) fn normalize_dns_domain_pattern(
    value: &str,
) -> Result<(String, bool, String), &'static str> {
    let mut rest = value.trim();
    if rest.is_empty() {
        return Err("domain-empty");
    }
    let mut suffix_only = false;
    if let Some(after) = rest.strip_prefix("*.") {
        suffix_only = true;
        rest = after;
    } else if rest.starts_with('*') {
        return Err("domain-wildcard");
    }
    if let Some(after) = rest.strip_prefix('.') {
        suffix_only = true;
        rest = after;
    }
    let rest = rest.trim_matches('.');
    if rest.is_empty() {
        return Err("domain-empty");
    }
    if rest.contains('*') {
        return Err("domain-wildcard");
    }
    if rest.chars().any(|ch| {
        ch.is_whitespace()
            || ch.is_control()
            || matches!(ch, '/' | '\\' | ':' | '@' | '?' | '#' | '%')
    }) || !rest.is_ascii()
    {
        return Err("domain-invalid");
    }
    if rest.parse::<IpAddr>().is_ok() {
        return Err("domain-ip");
    }
    let ascii = rest.to_ascii_lowercase();
    if ascii.len() > 253 {
        return Err("domain-too-long");
    }
    let labels: Vec<&str> = ascii.split('.').collect();
    for label in &labels {
        if label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        {
            return Err("domain-invalid");
        }
    }
    if labels.len() == 1 {
        suffix_only = true;
    }
    let canonical = if suffix_only {
        format!("*.{ascii}")
    } else {
        ascii.clone()
    };
    Ok((ascii, suffix_only, canonical))
}

fn canonical_dns_rule_ip(value: &str) -> Result<String, &'static str> {
    let ip: IpAddr = value.trim().parse().map_err(|_| "server-host")?;
    if !valid_unicast_ip(ip) {
        return Err("server-host");
    }
    Ok(match ip {
        IpAddr::V4(v4) => v4.to_string(),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => v4.to_string(),
            None => v6.to_string(),
        },
    })
}

fn canonical_dns_rule_doh_host(value: &str) -> Result<String, &'static str> {
    let lowered = value.trim().to_ascii_lowercase();
    let host = lowered.strip_suffix('.').unwrap_or(&lowered);
    if host.is_empty()
        || host.ends_with('.')
        || host
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'.')
        || !valid_hostname(host)
    {
        return Err("server-doh-host");
    }
    Ok(host.to_string())
}

fn format_rule_url_host(host: &str) -> String {
    if host.contains(':') {
        format!("[{host}]")
    } else {
        host.to_string()
    }
}

fn join_rule_host_port(host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

fn split_rule_authority(authority: &str) -> Result<(String, Option<u16>), &'static str> {
    if authority.is_empty() {
        return Err("server-host");
    }
    if let Some(rest) = authority.strip_prefix('[') {
        let Some((host, after)) = rest.split_once(']') else {
            return Err("server-host");
        };
        if after.is_empty() {
            return Ok((host.to_string(), None));
        }
        let Some(port_text) = after.strip_prefix(':') else {
            return Err("server-invalid");
        };
        let port: u32 = port_text.parse().map_err(|_| "server-port")?;
        if !(1..=65535).contains(&port) {
            return Err("server-port");
        }
        return Ok((host.to_string(), Some(port as u16)));
    }
    if authority.matches(':').count() > 1 {
        return Err("server-invalid");
    }
    if let Some((host, port_text)) = authority.rsplit_once(':') {
        if host.is_empty() {
            return Err("server-host");
        }
        let port: u32 = port_text.parse().map_err(|_| "server-port")?;
        if !(1..=65535).contains(&port) {
            return Err("server-port");
        }
        return Ok((host.to_string(), Some(port as u16)));
    }
    Ok((authority.to_string(), None))
}

pub(crate) fn parse_dns_domain_rule_server(value: &str) -> Result<String, &'static str> {
    let original = value.trim();
    if original.is_empty() {
        return Err("server-empty");
    }
    if original.len() > 512 {
        return Err("server-too-long");
    }
    if original
        .chars()
        .any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return Err("server-invalid");
    }
    if let Some((scheme_raw, rest)) = original.split_once("://") {
        let scheme = scheme_raw.to_ascii_lowercase();
        if !matches!(scheme.as_str(), "udp" | "tcp" | "tls" | "https") {
            return Err("server-scheme");
        }
        if rest.is_empty() || rest.contains('@') || rest.contains('#') {
            return Err("server-invalid");
        }
        let split_at = rest.find(['/', '?']).unwrap_or(rest.len());
        let (authority, tail) = rest.split_at(split_at);
        let bracketed = authority.starts_with('[');
        let (host_text, port_opt) = split_rule_authority(authority)?;
        let host = if scheme == "https" && !bracketed {
            match canonical_dns_rule_ip(&host_text) {
                Ok(host) => host,
                Err(_) => canonical_dns_rule_doh_host(&host_text)?,
            }
        } else {
            canonical_dns_rule_ip(&host_text)?
        };
        let default_port = match scheme.as_str() {
            "tcp" => 53,
            "tls" => 853,
            "https" => 443,
            _ => 53,
        };
        let port = port_opt.unwrap_or(default_port);
        if scheme == "https" {
            let (path, query) = match tail.split_once('?') {
                Some((path, query)) => (path, Some(query)),
                None => (tail, None),
            };
            let path = if path.is_empty() {
                "/dns-query"
            } else if path.starts_with('/') {
                path
            } else {
                return Err("server-path");
            };
            let authority_out = if port == 443 {
                format_rule_url_host(&host)
            } else {
                join_rule_host_port(&host, port)
            };
            let mut canonical = format!("https://{authority_out}{path}");
            if let Some(query) = query {
                canonical.push('?');
                canonical.push_str(query);
            } else if tail == "?" {
                canonical.push('?');
            }
            return Ok(canonical);
        }
        if !tail.is_empty() {
            return Err("server-path");
        }
        if scheme == "udp" {
            if port == 53 {
                return Ok(host);
            }
            return Ok(join_rule_host_port(&host, port));
        }
        let authority_out = if port == default_port {
            format_rule_url_host(&host)
        } else {
            join_rule_host_port(&host, port)
        };
        return Ok(format!("{scheme}://{authority_out}"));
    }
    if let Ok(ip) = original.parse::<IpAddr>() {
        if !valid_unicast_ip(ip) {
            return Err("server-host");
        }
        return canonical_dns_rule_ip(original);
    }
    if let Some(inner) = original
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
    {
        return canonical_dns_rule_ip(inner);
    }
    let Some((host_text, port_text)) = original.rsplit_once(':') else {
        return Err("server-host");
    };
    if host_text.is_empty() || host_text.contains(':') {
        return Err("server-host");
    }
    let host = canonical_dns_rule_ip(host_text)?;
    let port: u32 = port_text.parse().map_err(|_| "server-port")?;
    if !(1..=65535).contains(&port) {
        return Err("server-port");
    }
    if port == 53 {
        Ok(host)
    } else {
        Ok(join_rule_host_port(&host, port as u16))
    }
}

pub(crate) fn normalize_dns_domain_address_family(value: &str) -> Result<String, &'static str> {
    match value.trim().to_ascii_lowercase().as_str() {
        "" | "auto" => Ok("auto".into()),
        "ipv4" => Ok("ipv4".into()),
        "ipv6" => Ok("ipv6".into()),
        "prefer_ipv4" => Ok("prefer_ipv4".into()),
        "prefer_ipv6" => Ok("prefer_ipv6".into()),
        _ => Err("family-invalid"),
    }
}

/// Parses a domain-rule upstream. A blank upstream is allowed only when an
/// address-family policy other than `auto` is selected, in which case the
/// engine falls through to the global DNS upstream chain.
pub(crate) fn parse_dns_domain_rule_upstream(
    value: &str,
    address_family: &str,
) -> Result<String, &'static str> {
    let family = normalize_dns_domain_address_family(address_family)?;
    if value.trim().is_empty() {
        if family == "auto" {
            return Err("server-required");
        }
        return Ok(String::new());
    }
    parse_dns_domain_rule_server(value)
}

fn domain_rule_error_message(key: &str) -> &'static str {
    match key {
        "domain-empty" => "domain is required",
        "domain-wildcard" => "only *.example.com wildcards are supported",
        "domain-ip" => "enter a domain, not an IP address",
        "domain-too-long" => "domain is too long",
        "domain-invalid" => "domain format is invalid",
        _ => "domain format is invalid",
    }
}

fn address_family_error_message(key: &str) -> &'static str {
    match key {
        "family-invalid" => "address family policy is invalid",
        _ => "address family policy is invalid",
    }
}

fn server_rule_error_message(key: &str) -> &'static str {
    match key {
        "server-empty" => "DNS server is required",
        "server-required" => "DNS server is required when address family is Auto",
        "server-too-long" => "DNS server is too long",
        "server-scheme" => {
            "use an IP, udp://, tcp://, tls:// or https:// server (https:// supports DoH domains)"
        }
        "server-host" => {
            "DNS server must be a valid unicast IP literal (https:// DoH also accepts domains)"
        }
        "server-doh-host" => "DoH server hostname is invalid (only https:// accepts domain names)",
        "server-port" => "DNS server port is invalid",
        "server-path" => "DNS server path or query is invalid",
        _ => "DNS server format is invalid",
    }
}

pub(super) fn domain_rule_error_label(lang: Lang, key: &str) -> &'static str {
    match key {
        "domain-empty" => tr(lang, "域名不能为空", "Domain is required"),
        "domain-wildcard" => tr(
            lang,
            "通配符仅支持 *.example.com",
            "Only *.example.com wildcards are supported",
        ),
        "domain-ip" => tr(
            lang,
            "请输入域名而不是 IP",
            "Enter a domain, not an IP address",
        ),
        "domain-too-long" => tr(lang, "域名过长", "Domain is too long"),
        "domain-invalid" => tr(lang, "域名格式无效", "Domain format is invalid"),
        "family-invalid" => tr(
            lang,
            "地址族策略无效",
            "Address-family policy is invalid",
        ),
        "server-empty" => tr(lang, "DNS 服务器不能为空", "DNS server is required"),
        "server-required" => tr(
            lang,
            "地址族为自动时必须填写 DNS 服务器",
            "DNS server is required when address family is Auto",
        ),
        "server-too-long" => tr(lang, "DNS 服务器地址过长", "DNS server is too long"),
        "server-scheme" => tr(
            lang,
            "仅支持 IP、udp://、tcp://、tls://、https://（https:// 支持域名）",
            "Use IP, udp://, tcp://, tls:// or https:// (https:// accepts domains)",
        ),
        "server-host" => tr(
            lang,
            "DNS 服务器必须是有效 IP 地址（https:// DoH 可填写域名）",
            "DNS server must be a valid unicast IP literal (https:// DoH also accepts domains)",
        ),
        "server-doh-host" => tr(
            lang,
            "DoH 服务器域名无效（仅 https:// 支持域名，不能使用纯数字地址）",
            "DoH server hostname is invalid (only https:// accepts domains; numeric-only hosts are not allowed)",
        ),
        "server-port" => tr(lang, "DNS 服务器端口无效", "DNS server port is invalid"),
        "server-path" => tr(
            lang,
            "DNS 服务器路径或查询参数无效",
            "DNS server path or query is invalid",
        ),
        _ => tr(lang, "DNS 服务器格式无效", "DNS server format is invalid"),
    }
}

/// Validates, canonicalizes, de-duplicates and orders per-domain DNS rules
/// the same way as the backend: most specific suffix first, later duplicate
/// domains replace the server and address-family policy while keeping their
/// first slot. Missing/empty address family persists as explicit `auto`.
pub(crate) fn normalize_dns_domain_rules(
    rules: &[DnsDomainRule],
) -> Result<Vec<DnsDomainRule>, String> {
    if rules.len() > MAX_DNS_DOMAIN_RULES {
        return Err(format!(
            "at most {MAX_DNS_DOMAIN_RULES} domain-specific DNS rules are supported"
        ));
    }
    let mut compiled: Vec<(String, String, String, bool, usize)> = Vec::new();
    for (index, rule) in rules.iter().enumerate() {
        let (base, suffix_only, canonical) =
            normalize_dns_domain_pattern(&rule.domain).map_err(|key| {
                format!(
                    "DNS domain rule #{}: {}",
                    index + 1,
                    domain_rule_error_message(key)
                )
            })?;
        let family = normalize_dns_domain_address_family(&rule.address_family).map_err(|key| {
            format!(
                "DNS domain rule #{}: {}",
                index + 1,
                address_family_error_message(key)
            )
        })?;
        let server = parse_dns_domain_rule_upstream(&rule.server, &family).map_err(|key| {
            format!(
                "DNS domain rule #{}: {}",
                index + 1,
                server_rule_error_message(key)
            )
        })?;
        let labels = base.split('.').count();
        if let Some(existing) = compiled.iter_mut().find(|entry| entry.0 == canonical) {
            existing.1 = server;
            existing.2 = family;
        } else {
            compiled.push((canonical, server, family, suffix_only, labels));
        }
    }
    compiled.sort_by(|left, right| right.4.cmp(&left.4).then_with(|| left.3.cmp(&right.3)));
    Ok(compiled
        .into_iter()
        .map(|(domain, server, address_family, _, _)| DnsDomainRule {
            domain,
            server,
            address_family,
        })
        .collect())
}

pub(crate) fn canonical_dns_domain_rules_for_compare(
    rules: &[DnsDomainRule],
) -> Vec<(String, String, String)> {
    match normalize_dns_domain_rules(rules) {
        Ok(normalized) => normalized
            .into_iter()
            .map(|rule| (rule.domain, rule.server, rule.address_family))
            .collect(),
        Err(_) => {
            let mut raw: Vec<(String, String, String)> = rules
                .iter()
                .map(|rule| {
                    let family = rule.address_family.trim().to_ascii_lowercase();
                    (
                        rule.domain.trim().to_ascii_lowercase(),
                        rule.server.trim().to_string(),
                        if family.is_empty() {
                            "auto".into()
                        } else {
                            family
                        },
                    )
                })
                .collect();
            raw.sort();
            raw
        }
    }
}

/// Canonical exact domain for a custom Hosts mapping. Mirrors the backend:
/// trailing dot and surrounding whitespace stripped, lowercase ASCII labels,
/// no wildcards or IP literals.
pub(crate) fn normalize_dns_host_domain(value: &str) -> Result<String, &'static str> {
    let domain = value.trim().strip_suffix('.').unwrap_or(value.trim());
    if domain.is_empty() {
        return Err("host-domain-empty");
    }
    if domain.contains('*') {
        return Err("host-domain-wildcard");
    }
    if domain.len() > 253 {
        return Err("host-domain-too-long");
    }
    if domain.chars().any(|ch| {
        matches!(
            ch,
            ' ' | '\t' | '\r' | '\n' | '/' | '\\' | ':' | '@' | '?' | '#' | '%'
        )
    }) {
        return Err("host-domain-invalid");
    }
    if domain.parse::<IpAddr>().is_ok() || domain.chars().all(|ch| ch.is_ascii_digit() || ch == '.')
    {
        return Err("host-domain-ip");
    }
    for label in domain.split('.') {
        if label.is_empty() || label.len() > 63 {
            return Err("host-domain-invalid");
        }
        if label.starts_with('-') || label.ends_with('-') {
            return Err("host-domain-invalid");
        }
        if !label
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        {
            return Err("host-domain-invalid");
        }
    }
    Ok(domain.to_ascii_lowercase())
}

/// Canonical unicast IPv4/IPv6 literal for a custom Hosts mapping.
pub(crate) fn normalize_dns_host_ip(value: &str) -> Result<String, &'static str> {
    let text = value.trim();
    if text.is_empty() {
        return Err("host-ip-empty");
    }
    if text.contains('%') {
        return Err("host-ip-invalid");
    }
    let ip: IpAddr = text.parse().map_err(|_| "host-ip-invalid")?;
    if !valid_unicast_ip(ip) {
        return Err("host-ip-invalid");
    }
    Ok(ip.to_string())
}

pub(super) fn dns_host_error_message(key: &str) -> &'static str {
    match key {
        "host-domain-empty" => "host domain is required",
        "host-domain-wildcard" => "Hosts only supports exact domains without wildcards",
        "host-domain-ip" => "enter a domain, not an IP address",
        "host-domain-too-long" => "host domain is too long",
        "host-domain-invalid" => "host domain is invalid",
        "host-ip-empty" => "enter an IPv4 or IPv6 address",
        "host-ip-invalid" => "enter a valid unicast IPv4 or IPv6 address",
        "hosts-limit" => "at most 512 custom Hosts mappings are supported",
        _ => "custom Hosts mapping is invalid",
    }
}

/// Validates, canonicalizes, de-duplicates and orders custom Hosts mappings
/// the same way as the backend: exact lowercase domains, canonical IPs, sorted
/// by domain then IP.
pub(crate) fn normalize_dns_hosts(hosts: &[DnsHost]) -> Result<Vec<DnsHost>, String> {
    if hosts.len() > MAX_DNS_HOSTS {
        return Err(dns_host_error_message("hosts-limit").to_string());
    }
    let mut result: Vec<DnsHost> = Vec::with_capacity(hosts.len());
    let mut seen: Vec<(String, String)> = Vec::with_capacity(hosts.len());
    for (index, host) in hosts.iter().enumerate() {
        let domain = normalize_dns_host_domain(&host.domain).map_err(|key| {
            "custom Hosts #".to_string()
                + &(index + 1).to_string()
                + ": "
                + dns_host_error_message(key)
        })?;
        let ip = normalize_dns_host_ip(&host.ip).map_err(|key| {
            "custom Hosts #".to_string()
                + &(index + 1).to_string()
                + ": "
                + dns_host_error_message(key)
        })?;
        let key = (domain.clone(), ip.clone());
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        result.push(DnsHost { domain, ip });
    }
    result.sort_by(|left, right| {
        left.domain
            .cmp(&right.domain)
            .then_with(|| left.ip.cmp(&right.ip))
    });
    Ok(result)
}

pub(crate) fn canonical_dns_hosts_for_compare(hosts: &[DnsHost]) -> Vec<(String, String)> {
    match normalize_dns_hosts(hosts) {
        Ok(normalized) => normalized
            .into_iter()
            .map(|host| (host.domain, host.ip))
            .collect(),
        Err(_) => {
            let mut raw: Vec<(String, String)> = hosts
                .iter()
                .map(|host| {
                    (
                        host.domain.trim().to_ascii_lowercase(),
                        host.ip.trim().to_string(),
                    )
                })
                .collect();
            raw.sort();
            raw
        }
    }
}

/// Validation/canonicalization failure for a DNS rewrite rule or target list.
/// The UI maps this to bilingual copy while settings draft validation emits
/// the English message for the toast/log path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DnsRewriteError {
    EmptyPattern,
    InvalidWildcard,
    InvalidDomain,
    IpPattern,
    DomainTooLong,
    LabelInvalid,
    Limit,
    EmptyTargets,
    EmptyTarget,
    InvalidTarget,
    UnicastTarget,
    Duplicate(String),
    DuplicateTarget(String),
}

impl DnsRewriteError {
    pub(crate) fn english(&self) -> String {
        match self {
            Self::EmptyPattern => "rewrite domain is required".into(),
            Self::InvalidWildcard => {
                "only *.example.com wildcards are supported (subdomains only, not the apex)".into()
            }
            Self::InvalidDomain => "rewrite domain format is invalid".into(),
            Self::IpPattern => "enter a domain, not an IP address".into(),
            Self::DomainTooLong => "rewrite domain must be at most 253 characters".into(),
            Self::LabelInvalid => "rewrite domain label format is invalid".into(),
            Self::Limit => {
                format!("at most {MAX_DNS_REWRITES} DNS rewrite rules are supported")
            }
            Self::EmptyTargets => "add at least one IPv4 or IPv6 target address".into(),
            Self::EmptyTarget => "target IP address is required".into(),
            Self::InvalidTarget => "enter a valid IPv4 or IPv6 target address".into(),
            Self::UnicastTarget => "target must be a usable unicast IPv4 or IPv6 address".into(),
            Self::Duplicate(pattern) => {
                format!("duplicate DNS rewrite rule for {pattern}: keep only one rule per pattern")
            }
            Self::DuplicateTarget(target) => {
                format!("duplicate DNS rewrite target {target} in one rule")
            }
        }
    }
}

/// Bilingual detail text for a rewrite validation error shown under the rule
/// editor. Mirrors the backend's rules and explains wildcard semantics.
pub(crate) fn dns_rewrite_error_label(lang: Lang, error: &DnsRewriteError) -> String {
    match error {
        DnsRewriteError::EmptyPattern => {
            tr(lang, "重写域名不能为空", "Rewrite domain is required").to_string()
        }
        DnsRewriteError::InvalidWildcard => tr(
            lang,
            "通配符仅支持 *.example.com（匹配任意层级子域名，不含根域名）",
            "Only *.example.com wildcards are supported (subdomains of any depth, not the apex)",
        )
        .to_string(),
        DnsRewriteError::InvalidDomain => tr(
            lang,
            "域名格式无效（仅支持 ASCII 域名标签）",
            "Domain format is invalid (ASCII domain labels only)",
        )
        .to_string(),
        DnsRewriteError::IpPattern => tr(
            lang,
            "请输入域名而不是 IP 地址",
            "Enter a domain, not an IP address",
        )
        .to_string(),
        DnsRewriteError::DomainTooLong => tr(
            lang,
            "域名长度不能超过 253 个字符",
            "Domain must be at most 253 characters",
        )
        .to_string(),
        DnsRewriteError::LabelInvalid => tr(
            lang,
            "域名标签格式无效（标签 1–63 个字符，不能以连字符开头或结尾）",
            "Domain label is invalid (1–63 characters, no leading/trailing hyphen)",
        )
        .to_string(),
        DnsRewriteError::Limit => tr(
            lang,
            "最多可配置 512 条 DNS 重写规则",
            "At most 512 DNS rewrite rules are allowed",
        )
        .to_string(),
        DnsRewriteError::EmptyTargets => tr(
            lang,
            "至少需要填写一个 IPv4 或 IPv6 目标地址",
            "Add at least one IPv4 or IPv6 target address",
        )
        .to_string(),
        DnsRewriteError::EmptyTarget => tr(
            lang,
            "目标 IP 地址不能为空",
            "Target IP address is required",
        )
        .to_string(),
        DnsRewriteError::InvalidTarget => tr(
            lang,
            "目标 IP 地址无效，请输入合法 IPv4 或 IPv6 地址",
            "Enter a valid IPv4 or IPv6 target address",
        )
        .to_string(),
        DnsRewriteError::UnicastTarget => tr(
            lang,
            "目标 IP 必须是可用的单播 IPv4 或 IPv6 地址",
            "Target must be a usable unicast IPv4 or IPv6 address",
        )
        .to_string(),
        DnsRewriteError::Duplicate(pattern) => match lang {
            Lang::Zh => "相同域名规则只能保留一条：".to_string() + pattern,
            Lang::En => "Keep only one DNS rewrite rule per pattern: ".to_string() + pattern,
        },
        DnsRewriteError::DuplicateTarget(target) => match lang {
            Lang::Zh => "同一规则内目标 IP 不能重复：".to_string() + target,
            Lang::En => "This target IP is already in the rule: ".to_string() + target,
        },
    }
}

/// Validates and canonicalizes a DNS rewrite pattern the same way as the
/// backend: exact domains stay exact, `*.example.com` and `.example.com`
/// become wildcard-only suffix rules (`*.example.com`), and a trailing dot is
/// accepted. Returns `(base_domain, wildcard, canonical_pattern)`.
pub(crate) fn normalize_dns_rewrite_pattern(
    value: &str,
) -> Result<(String, bool, String), DnsRewriteError> {
    let mut rest = value.trim();
    if rest.is_empty() {
        return Err(DnsRewriteError::EmptyPattern);
    }
    let mut wildcard = false;
    if let Some(after) = rest.strip_prefix("*.") {
        wildcard = true;
        rest = after;
        if rest.is_empty() || rest.starts_with('.') {
            return Err(DnsRewriteError::InvalidWildcard);
        }
    } else if rest.starts_with('*') {
        return Err(DnsRewriteError::InvalidWildcard);
    } else if let Some(after) = rest.strip_prefix('.') {
        wildcard = true;
        rest = after;
    }
    rest = rest.strip_suffix('.').unwrap_or(rest);
    if rest.is_empty() {
        return Err(DnsRewriteError::EmptyPattern);
    }
    if rest.starts_with('.') || rest.ends_with('.') {
        return Err(DnsRewriteError::InvalidDomain);
    }
    if rest.contains('*') {
        return Err(DnsRewriteError::InvalidWildcard);
    }
    if rest.chars().any(|ch| {
        ch.is_control()
            || ch.is_whitespace()
            || !ch.is_ascii()
            || matches!(ch, '/' | '\\' | ':' | '@' | '?' | '#' | '%')
    }) {
        return Err(DnsRewriteError::InvalidDomain);
    }
    if rest.parse::<IpAddr>().is_ok() || rest.chars().all(|ch| ch.is_ascii_digit() || ch == '.') {
        return Err(DnsRewriteError::IpPattern);
    }
    let domain = rest.to_ascii_lowercase();
    if domain.len() > 253 {
        return Err(DnsRewriteError::DomainTooLong);
    }
    if domain.parse::<IpAddr>().is_ok() || domain.chars().all(|ch| ch.is_ascii_digit() || ch == '.')
    {
        return Err(DnsRewriteError::IpPattern);
    }
    for label in domain.split('.') {
        if label.is_empty() || label.len() > 63 || label.starts_with('-') || label.ends_with('-') {
            return Err(DnsRewriteError::LabelInvalid);
        }
        if !label
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        {
            return Err(DnsRewriteError::InvalidDomain);
        }
    }
    let canonical = if wildcard {
        format!("*.{domain}")
    } else {
        domain.clone()
    };
    Ok((domain, wildcard, canonical))
}

/// Validates, canonicalizes, de-duplicates and sorts IPv4/IPv6 rewrite targets
/// the same way as the backend (IPv4-mapped IPv6 is unmapped, zones/default or
/// non-unicast addresses are rejected).
pub(crate) fn normalize_dns_rewrite_targets(
    values: &[String],
) -> Result<Vec<String>, DnsRewriteError> {
    if values.is_empty() {
        return Err(DnsRewriteError::EmptyTargets);
    }
    let mut targets: Vec<String> = Vec::with_capacity(values.len());
    for value in values {
        let text = value.trim();
        if text.is_empty() {
            return Err(DnsRewriteError::EmptyTarget);
        }
        if text.contains('%') {
            return Err(DnsRewriteError::UnicastTarget);
        }
        let ip: IpAddr = text.parse().map_err(|_| DnsRewriteError::InvalidTarget)?;
        let ip = match ip {
            IpAddr::V4(v4) => IpAddr::V4(v4),
            IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
                Some(v4) => IpAddr::V4(v4),
                None => IpAddr::V6(v6),
            },
        };
        if !valid_unicast_ip(ip) {
            return Err(DnsRewriteError::UnicastTarget);
        }
        let canonical = ip.to_string();
        if !targets.contains(&canonical) {
            targets.push(canonical);
        }
    }
    targets.sort();
    Ok(targets)
}

/// Parses the comma/semicolon/whitespace-separated multi-target input from the
/// editor into canonical, sorted, duplicate-free targets. Explicit duplicates
/// are rejected so the UI can surface them instead of silently dropping input.
pub(crate) fn parse_dns_rewrite_targets_input(text: &str) -> Result<Vec<String>, DnsRewriteError> {
    let tokens: Vec<&str> = text
        .split(|ch: char| ch == ',' || ch == ';' || ch.is_whitespace())
        .filter(|token| !token.is_empty())
        .collect();
    if tokens.is_empty() {
        return Err(DnsRewriteError::EmptyTargets);
    }
    let mut targets: Vec<String> = Vec::with_capacity(tokens.len());
    for token in tokens {
        let normalized = normalize_dns_rewrite_targets(&[token.to_string()])?;
        let canonical = normalized
            .into_iter()
            .next()
            .ok_or(DnsRewriteError::EmptyTarget)?;
        if targets.contains(&canonical) {
            return Err(DnsRewriteError::DuplicateTarget(canonical));
        }
        targets.push(canonical);
    }
    targets.sort();
    Ok(targets)
}

/// Validates, canonicalizes and de-duplicates rewrite rules while preserving
/// add order (which is the tie-breaker for equal-length wildcard rules). Each
/// rule requires at least one target, even while disabled, and duplicate
/// canonical patterns are rejected.
pub(crate) fn normalize_dns_rewrites(
    rules: &[DnsRewriteRule],
) -> Result<Vec<DnsRewriteRule>, DnsRewriteError> {
    if rules.len() > MAX_DNS_REWRITES {
        return Err(DnsRewriteError::Limit);
    }
    let mut result: Vec<DnsRewriteRule> = Vec::with_capacity(rules.len());
    let mut seen: Vec<String> = Vec::with_capacity(rules.len());
    for rule in rules {
        let (_, _, canonical) = normalize_dns_rewrite_pattern(&rule.pattern)?;
        if seen.contains(&canonical) {
            return Err(DnsRewriteError::Duplicate(canonical));
        }
        let targets = normalize_dns_rewrite_targets(&rule.targets)?;
        seen.push(canonical.clone());
        result.push(DnsRewriteRule {
            pattern: canonical,
            targets,
            enabled: rule.enabled,
        });
    }
    Ok(result)
}

/// Canonical value used by settings dirty detection. Falls back to trimmed
/// raw fields for malformed in-progress drafts so dirty state never hides.
pub(crate) fn canonical_dns_rewrites_for_compare(
    rules: &[DnsRewriteRule],
) -> Vec<(String, Vec<String>, bool)> {
    match normalize_dns_rewrites(rules) {
        Ok(normalized) => normalized
            .into_iter()
            .map(|rule| (rule.pattern, rule.targets, rule.enabled))
            .collect(),
        Err(_) => rules
            .iter()
            .map(|rule| {
                (
                    rule.pattern.trim().to_ascii_lowercase(),
                    rule.targets
                        .iter()
                        .map(|target| target.trim().to_string())
                        .collect(),
                    rule.enabled,
                )
            })
            .collect(),
    }
}

/// Legacy `dns_hosts` projection of enabled exact rewrite rules (mirrors the
/// backend so legacy clients and the compatibility field stay consistent).
pub(crate) fn project_dns_hosts_from_rewrites(rules: &[DnsRewriteRule]) -> Vec<DnsHost> {
    let mut result: Vec<DnsHost> = Vec::new();
    for rule in rules {
        if !rule.enabled {
            continue;
        }
        let Ok((base, wildcard, _)) = normalize_dns_rewrite_pattern(&rule.pattern) else {
            continue;
        };
        if wildcard {
            continue;
        }
        for target in &rule.targets {
            result.push(DnsHost {
                domain: base.clone(),
                ip: target.clone(),
            });
        }
    }
    result.sort_by(|left, right| {
        left.domain
            .cmp(&right.domain)
            .then_with(|| left.ip.cmp(&right.ip))
    });
    result
}

/// Converts legacy exact `dns_hosts` mappings into one enabled exact rule per
/// domain with all targets preserved, used when an older snapshot does not
/// carry canonical `dns_rewrites`.
pub(crate) fn dns_rewrites_from_legacy_hosts(hosts: &[DnsHost]) -> Vec<DnsRewriteRule> {
    let Ok(normalized) = normalize_dns_hosts(hosts) else {
        return Vec::new();
    };
    let mut grouped: Vec<(String, Vec<String>)> = Vec::new();
    for host in normalized {
        if let Some((_, targets)) = grouped
            .iter_mut()
            .find(|(domain, _)| domain == &host.domain)
        {
            targets.push(host.ip);
        } else {
            grouped.push((host.domain, vec![host.ip]));
        }
    }
    grouped.sort_by(|left, right| left.0.cmp(&right.0));
    let mut result = Vec::with_capacity(grouped.len());
    for (domain, targets) in grouped {
        let Ok(targets) = normalize_dns_rewrite_targets(&targets) else {
            continue;
        };
        result.push(DnsRewriteRule {
            pattern: domain,
            targets,
            enabled: true,
        });
    }
    result
}

fn validate_dns_settings(settings: &AppSettings) -> Result<(), String> {
    let dns_servers: Vec<String> = match &settings.dns_servers {
        Some(list) => list.clone(),
        None => vec![settings.dns_server.clone()],
    };
    if dns_servers.is_empty() || dns_servers.len() > 16 {
        return Err("configure between 1 and 16 classic DNS servers".into());
    }
    for (index, value) in dns_servers.iter().enumerate() {
        let trimmed = value.trim();
        let ip: IpAddr = trimmed.parse().map_err(|_| {
            format!(
                "DNS server #{} is not a valid IPv4 or IPv6 address",
                index + 1
            )
        })?;
        if !valid_unicast_ip(ip) {
            return Err(format!(
                "DNS server #{} must be a unicast address (not unspecified, multicast or link-local)",
                index + 1
            ));
        }
    }
    let doh = settings.doh_servers.clone().unwrap_or_default();
    if doh.len() > 16 {
        return Err("at most 16 DoH servers are supported".into());
    }
    for (index, value) in doh.iter().enumerate() {
        validate_doh_url(value.trim())
            .map_err(|error| format!("DoH server #{}: {error}", index + 1))?;
    }
    if (settings.dns_policy == "custom" || settings.dns_policy == "doh") && doh.is_empty() {
        return Err("DoH policy requires at least one HTTPS server".into());
    }
    let dot = settings.dot_servers.clone().unwrap_or_default();
    if dot.len() > 16 {
        return Err("at most 16 DoT servers are supported".into());
    }
    for (index, value) in dot.iter().enumerate() {
        validate_dot_url(value.trim())
            .map_err(|error| format!("DoT server #{}: {error}", index + 1))?;
    }
    if settings.dns_policy == "dot" && dot.is_empty() {
        return Err("DoT policy requires at least one tls:// server".into());
    }
    Ok(())
}

/// Mirrors the backend `validateSettings` + `normalizeDNSSettings` checks for
/// the fields the Settings page can edit.
pub(crate) fn validate_settings_draft(draft: &AppSettings) -> Result<(), String> {
    normalize_default_outbound(&draft.default_outbound)?;
    if let Some(channel) = draft.update_channel.as_deref() {
        if !channel.is_empty() {
            allowed_or_err(channel, &ALLOWED_UPDATE_CHANNELS, "update channel")?;
        }
    }
    let stack = draft.tun_stack.trim().to_ascii_lowercase();
    if !stack.is_empty() {
        allowed_or_err(&stack, &ALLOWED_TUN_STACKS, "TUN stack")?;
    }
    allowed_or_err(&draft.mode, &["proxy", "tun"], "run mode")?;
    allowed_or_err(&draft.language, &ALLOWED_LANGUAGES, "language")?;
    if draft.auto_start_engine && !draft.autostart {
        return Err("auto-starting the engine requires system autostart to be enabled".into());
    }
    if !(1..=65534).contains(&draft.socks_port) {
        return Err("SOCKS5 port must be between 1 and 65534".into());
    }
    if !(1..=65534).contains(&draft.http_port) {
        return Err("HTTP port must be between 1 and 65534".into());
    }
    if draft.socks_port == draft.http_port {
        return Err("SOCKS5 and HTTP ports must be different".into());
    }
    if !(1..=65534).contains(&draft.local_doh_port) {
        return Err("Local DoH port must be between 1 and 65534".into());
    }
    if draft.local_doh_port == draft.socks_port || draft.local_doh_port == draft.http_port {
        return Err("Local DoH port must differ from SOCKS5 and HTTP ports".into());
    }
    validate_dns_settings(draft)?;
    allowed_or_err(&draft.dns_policy, &ALLOWED_DNS_POLICIES, "DNS policy")?;
    if !draft.dns_mode.is_empty() {
        allowed_or_err(&draft.dns_mode, &ALLOWED_DNS_MODES, "DNS mode")?;
    }
    normalize_dns_domain_rules(&draft.dns_domain_rules)?;
    normalize_dns_hosts(&draft.dns_hosts)?;
    normalize_dns_rewrites(&draft.dns_rewrites).map_err(|error| error.english())?;
    allowed_or_err(
        &draft.dns_egress_mode,
        &ALLOWED_EGRESS_MODES,
        "DNS egress mode",
    )?;
    let adapter = draft.dns_adapter_id.as_deref().unwrap_or("");
    if draft.dns_egress_mode == "adapter" && adapter.trim().is_empty() {
        return Err("DNS egress mode 'adapter' requires selecting an adapter id".into());
    }
    if adapter.len() > 256 || adapter.contains('\0') {
        return Err("DNS adapter id is invalid".into());
    }
    Ok(())
}
