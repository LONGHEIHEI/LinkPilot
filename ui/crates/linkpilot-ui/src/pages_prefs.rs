//! Preference pages: Settings, Appearance and About & Updates.
//!
//! Validation mirrors the Go backend rules in `desktop/internal/services`
//! (`validateSettings`, `normalizeDNSSettings`, `AppearanceService.Save`) so bad
//! input is rejected before an RPC is sent. Writes go through the shell's
//! `WriteQueue` via `begin_settings_save` / `begin_appearance_save`; startup
//! and updater actions use their dedicated Phase 1 methods.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::Path;

use cpui::{IconName, Tone, Ui};
use linkpilot_ipc::{
    validate_directory_path, validate_path, validate_url, AppSettings, DNSRecord, DnsDomainRule,
    SettingsSnapshot,
};
use serde_json::{json, Value};

use crate::appearance::AppearanceVisual;
use crate::design::{
    about_qr_text_width, action_row_end, appearance_material_columns, appearance_preview_card,
    button_group, danger_button_theme, disabled_button_theme, empty_state, excerpt, group_surface,
    group_surface_with, info_tip, meta_pair, notice, notice_auto, notice_with_detail,
    page_header_with, section_header, settings_switch_columns, status_text, tag, ABOUT_QR_GAP,
    ABOUT_QR_SIZE, SUMMARY_MAX_CHARS,
};
use crate::dwm::WindowMaterial;
use crate::pages::{alert_error, field_label, loading_row};
use crate::util::*;
use crate::{
    appearance_form_from_base, appearance_preview_bitmap, apply_appearance_form_to_base,
    normalize_list, LoadKind, OpTag, UiApp, SETTINGS_FIELDS,
};

pub(crate) const APPEARANCE_MAX_BYTES: usize = 28 << 20;
pub(crate) const WALLPAPER_MAX_BYTES: usize = 20 << 20;

const ALLOWED_TUN_STACKS: [&str; 3] = ["system", "mixed", "gvisor"];
const ALLOWED_DNS_POLICIES: [&str; 8] = [
    "auto", "off", "system", "alidns", "dnspod", "google", "custom", "dot",
];
const ALLOWED_EGRESS_MODES: [&str; 3] = ["auto", "system", "adapter"];
const ALLOWED_DNS_MODES: [&str; 2] = ["fakeip", "redir-host"];
const MAX_DNS_DOMAIN_RULES: usize = 64;
const ALLOWED_LANGUAGES: [&str; 2] = ["zh", "en"];
const ALLOWED_UPDATE_CHANNELS: [&str; 2] = ["stable", "preview"];
const ALLOWED_MATERIALS: [&str; 5] = ["mica", "mica-alt", "acrylic", "transparent", "solid"];
const ALLOWED_PANEL_MATERIALS: [&str; 2] = ["blur", "solid"];
const ALLOWED_ACCENTS: [&str; 7] = [
    "system",
    "linkpilot",
    "cyan",
    "purple",
    "orange",
    "green",
    "custom",
];
const ALLOWED_BACKGROUNDS: [&str; 5] = ["system", "builtin", "local", "solid", "gradient"];
const ALLOWED_PRESETS: [&str; 3] = ["windows-mica", "fluent-solid", "pure-performance"];

const LANGUAGE_OPTIONS: [(&str, &str, &str); 2] =
    [("zh", "简体中文", "简体中文"), ("en", "English", "English")];
const UPDATE_CHANNEL_OPTIONS: [(&str, &str, &str); 2] = [
    ("stable", "稳定版", "Stable"),
    ("preview", "预览版", "Preview"),
];
const TUN_STACK_OPTIONS: [(&str, &str, &str); 3] = [
    ("system", "System", "System"),
    ("mixed", "Mixed", "Mixed"),
    ("gvisor", "gVisor", "gVisor"),
];
const DNS_POLICY_OPTIONS: [(&str, &str, &str); 8] = [
    ("auto", "自动", "Auto"),
    ("off", "关闭", "Off"),
    ("system", "系统 DNS", "System DNS"),
    ("alidns", "阿里 DNS", "AliDNS"),
    ("dnspod", "DNSPod", "DNSPod"),
    ("google", "Google DNS", "Google DNS"),
    ("custom", "自定义 DoH", "Custom DoH"),
    ("dot", "DoT", "DoT"),
];
const DNS_EGRESS_OPTIONS: [(&str, &str, &str); 3] = [
    ("auto", "自动", "Auto"),
    ("system", "系统路由", "System routing"),
    ("adapter", "指定网卡", "Specific adapter"),
];
const DNS_MODE_OPTIONS: [(&str, &str, &str); 2] = [
    ("fakeip", "FakeIP", "FakeIP"),
    (
        "redir-host",
        "Redir-Host（真实 IP）",
        "Redir-Host (real IP)",
    ),
];
const APPEARANCE_PRESET_OPTIONS: [(&str, &str, &str); 3] = [
    ("windows-mica", "Windows Mica", "Windows Mica"),
    ("fluent-solid", "Fluent Solid", "Fluent Solid"),
    ("pure-performance", "纯性能", "Pure Performance"),
];
const APPEARANCE_MATERIAL_OPTIONS: [(&str, &str, &str); 5] = [
    ("mica", "Mica", "Mica"),
    ("mica-alt", "Mica Alt", "Mica Alt"),
    ("acrylic", "Acrylic", "Acrylic"),
    ("transparent", "透明桌面", "Transparent"),
    ("solid", "纯色回退", "Solid / opaque"),
];
const APPEARANCE_PANEL_OPTIONS: [(&str, &str, &str); 2] =
    [("blur", "模糊", "Blur"), ("solid", "纯色", "Solid")];
const APPEARANCE_ACCENT_OPTIONS: [(&str, &str, &str); 7] = [
    ("system", "跟随系统", "System"),
    ("linkpilot", "LinkPilot 蓝", "LinkPilot blue"),
    ("cyan", "青色", "Cyan"),
    ("purple", "紫色", "Purple"),
    ("orange", "橙色", "Orange"),
    ("green", "绿色", "Green"),
    ("custom", "自定义", "Custom"),
];
const APPEARANCE_BACKGROUND_OPTIONS: [(&str, &str, &str); 5] = [
    ("system", "跟随系统", "System"),
    ("builtin", "内置背景", "Built-in"),
    ("local", "本地壁纸", "Local wallpaper"),
    ("solid", "纯色", "Solid color"),
    ("gradient", "渐变", "Gradient"),
];

fn select_options(
    items: &[(&str, &'static str, &'static str)],
    lang: Lang,
) -> Vec<(String, String)> {
    items
        .iter()
        .map(|(value, zh, en)| ((*value).to_string(), tr(lang, zh, en).to_string()))
        .collect()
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

fn normalize_dns_domain_pattern(value: &str) -> Result<(String, bool, String), &'static str> {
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

fn parse_dns_domain_rule_server(value: &str) -> Result<String, &'static str> {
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
        let (host_text, port_opt) = split_rule_authority(authority)?;
        let host = canonical_dns_rule_ip(&host_text)?;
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

fn domain_rule_error_message(key: &str) -> &'static str {
    match key {
        "domain-empty" => "domain is required",
        "domain-wildcard" => "only *.example.com wildcards are supported",
        "domain-ip" => "enter a domain, not an IP address",
        "domain-too-long" => "domain is too long",
        _ => "domain format is invalid",
    }
}

fn server_rule_error_message(key: &str) -> &'static str {
    match key {
        "server-empty" => "DNS server is required",
        "server-too-long" => "DNS server is too long",
        "server-scheme" => "use an IP, udp://, tcp://, tls:// or https:// server",
        "server-host" => "DNS server must be a valid unicast IP literal",
        "server-port" => "DNS server port is invalid",
        "server-path" => "DNS server path or query is invalid",
        _ => "DNS server format is invalid",
    }
}

fn domain_rule_error_label(lang: Lang, key: &str) -> &'static str {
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
        "server-empty" => tr(lang, "DNS 服务器不能为空", "DNS server is required"),
        "server-too-long" => tr(lang, "DNS 服务器地址过长", "DNS server is too long"),
        "server-scheme" => tr(
            lang,
            "仅支持 IP、udp://、tcp://、tls://、https://",
            "Use IP, udp://, tcp://, tls:// or https://",
        ),
        "server-host" => tr(
            lang,
            "DNS 服务器必须是有效 IP 地址",
            "DNS server must be a valid unicast IP literal",
        ),
        "server-port" => tr(lang, "DNS 服务器端口无效", "DNS server port is invalid"),
        "server-path" => tr(
            lang,
            "DNS 服务器路径或查询参数无效",
            "DNS server path or query is invalid",
        ),
        "domain-invalid" => tr(lang, "域名格式无效", "Domain format is invalid"),
        _ => tr(lang, "DNS 服务器格式无效", "DNS server format is invalid"),
    }
}

/// Validates, canonicalizes, de-duplicates and orders per-domain DNS rules
/// the same way as the backend: most specific suffix first, later duplicate
/// domains replace the server while keeping their first slot.
pub(crate) fn normalize_dns_domain_rules(
    rules: &[DnsDomainRule],
) -> Result<Vec<DnsDomainRule>, String> {
    if rules.len() > MAX_DNS_DOMAIN_RULES {
        return Err(format!(
            "at most {MAX_DNS_DOMAIN_RULES} domain-specific DNS rules are supported"
        ));
    }
    let mut compiled: Vec<(String, String, bool, usize)> = Vec::new();
    for (index, rule) in rules.iter().enumerate() {
        let (base, suffix_only, canonical) =
            normalize_dns_domain_pattern(&rule.domain).map_err(|key| {
                format!(
                    "DNS domain rule #{}: {}",
                    index + 1,
                    domain_rule_error_message(key)
                )
            })?;
        let server = parse_dns_domain_rule_server(&rule.server).map_err(|key| {
            format!(
                "DNS domain rule #{}: {}",
                index + 1,
                server_rule_error_message(key)
            )
        })?;
        let labels = base.split('.').count();
        if let Some(existing) = compiled.iter_mut().find(|entry| entry.0 == canonical) {
            existing.1 = server;
        } else {
            compiled.push((canonical, server, suffix_only, labels));
        }
    }
    compiled.sort_by(|left, right| right.3.cmp(&left.3).then_with(|| left.2.cmp(&right.2)));
    Ok(compiled
        .into_iter()
        .map(|(domain, server, _, _)| DnsDomainRule { domain, server })
        .collect())
}

pub(crate) fn canonical_dns_domain_rules_for_compare(
    rules: &[DnsDomainRule],
) -> Vec<(String, String)> {
    match normalize_dns_domain_rules(rules) {
        Ok(normalized) => normalized
            .into_iter()
            .map(|rule| (rule.domain, rule.server))
            .collect(),
        Err(_) => {
            let mut raw: Vec<(String, String)> = rules
                .iter()
                .map(|rule| {
                    (
                        rule.domain.trim().to_ascii_lowercase(),
                        rule.server.trim().to_string(),
                    )
                })
                .collect();
            raw.sort();
            raw
        }
    }
}

pub(crate) fn format_dns_cache_clear_result(
    lang: Lang,
    result: &crate::models::DNSCacheClearResult,
) -> String {
    if result.persistent_pending {
        return tr(
            lang,
            "内存缓存已清除；持久缓存将在停止 TUN 后清理",
            "Memory cache cleared; persistent cache will be removed after TUN stops",
        )
        .to_string();
    }
    if result.persistent_cleared {
        return match lang {
            Lang::Zh => format!(
                "已清除 {} 条内存缓存，持久缓存已清理",
                result.memory_cleared.max(0)
            ),
            Lang::En => format!(
                "Cleared {} memory entries; persistent cache deleted",
                result.memory_cleared.max(0)
            ),
        };
    }
    match lang {
        Lang::Zh => format!("已清除 {} 条内存缓存", result.memory_cleared.max(0)),
        Lang::En => format!(
            "Cleared {} memory cache entries",
            result.memory_cleared.max(0)
        ),
    }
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
    if settings.dns_policy == "custom" && doh.is_empty() {
        return Err("custom DoH policy requires at least one HTTPS server".into());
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
    validate_dns_settings(draft)?;
    allowed_or_err(&draft.dns_policy, &ALLOWED_DNS_POLICIES, "DNS policy")?;
    if !draft.dns_mode.is_empty() {
        allowed_or_err(&draft.dns_mode, &ALLOWED_DNS_MODES, "DNS mode")?;
    }
    normalize_dns_domain_rules(&draft.dns_domain_rules)?;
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

// ---------------------------------------------------------------------------
// Appearance validation helpers
// ---------------------------------------------------------------------------

pub(crate) fn validate_hex_color(value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    let Some(hex) = trimmed.strip_prefix('#') else {
        return Err("accent color must use #RRGGBB format".into());
    };
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("accent color must use #RRGGBB format".into());
    }
    Ok(format!("#{}", hex.to_ascii_uppercase()))
}

pub(crate) fn appearance_preset_fields(
    preset: &str,
) -> Option<(&'static str, &'static str, &'static str)> {
    match preset {
        "windows-mica" => Some(("mica", "blur", "system")),
        "fluent-solid" => Some(("solid", "blur", "system")),
        "pure-performance" => Some(("solid", "solid", "solid")),
        _ => None,
    }
}

pub(crate) fn validate_appearance_json(text: &str) -> Result<Value, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("appearance JSON is required".into());
    }
    let value: Value = serde_json::from_str(trimmed)
        .map_err(|error| format!("appearance JSON is invalid: {error}"))?;
    let Some(map) = value.as_object() else {
        return Err("appearance payload must be a JSON object".into());
    };
    if map.is_empty() {
        return Err("appearance payload must be a non-empty JSON object".into());
    }
    let bytes = serde_json::to_string(&value)
        .map(|serialized| serialized.len())
        .unwrap_or(usize::MAX);
    if bytes > APPEARANCE_MAX_BYTES {
        return Err(format!(
            "appearance payload exceeds {} MiB",
            APPEARANCE_MAX_BYTES >> 20
        ));
    }
    Ok(value)
}

fn detect_background_magic(content: &[u8]) -> Option<&'static str> {
    if content.len() >= 8 && content[..8] == *b"\x89PNG\r\n\x1a\n" {
        Some("image/png")
    } else if content.len() >= 3 && content[..3] == [0xff, 0xd8, 0xff] {
        Some("image/jpeg")
    } else if content.len() >= 26 && content.starts_with(b"BM") {
        Some("image/bmp")
    } else if content.len() >= 30 && content[..4] == *b"RIFF" && content[8..12] == *b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

pub(crate) fn validate_background_data_url(url: &str) -> Result<(), String> {
    let Some((header, payload)) = url.split_once(',') else {
        return Err("local background must be a base64 data URL".into());
    };
    let header_lower = header.trim().to_ascii_lowercase();
    if !header_lower.starts_with("data:") || !header_lower.ends_with(";base64") {
        return Err("local background must be a base64 data URL".into());
    }
    let bytes = base64_decode(payload)?;
    if bytes.is_empty() || bytes.len() > WALLPAPER_MAX_BYTES {
        return Err(format!(
            "background image is empty or exceeds {} MiB",
            WALLPAPER_MAX_BYTES >> 20
        ));
    }
    detect_background_magic(&bytes).ok_or_else(|| {
        "unsupported background image format (PNG, JPEG, BMP or WebP)".to_string()
    })?;
    Ok(())
}

fn check_appearance_enum(base: &Value, key: &str, allowed: &[&str]) -> Result<(), String> {
    match base.get(key) {
        None => Ok(()),
        Some(Value::String(value)) if allowed.contains(&value.as_str()) => Ok(()),
        Some(_) => Err(format!("invalid appearance value for {key}")),
    }
}

fn validate_appearance_number(base: &Value, key: &str, min: f64, max: f64) -> Result<(), String> {
    match base.get(key) {
        None => Ok(()),
        Some(Value::Number(number)) => match number.as_f64() {
            Some(value) if value.is_finite() && value >= min && value <= max => Ok(()),
            _ => Err(format!(
                "invalid appearance value for {key} (expected {min}..{max})"
            )),
        },
        Some(_) => Err(format!(
            "invalid appearance value for {key} (expected number {min}..{max})"
        )),
    }
}

pub(crate) fn appearance_panel_opacity(base: &Value) -> f32 {
    if let Some(value) = base.get("panelOpacity").and_then(Value::as_f64) {
        return (value as f32).clamp(0.0, 100.0);
    }
    if let Some(value) = base.get("surfaceOpacity").and_then(Value::as_f64) {
        let percent = if value <= 1.0 { value * 100.0 } else { value };
        return (percent as f32).clamp(0.0, 100.0);
    }
    50.0
}

pub(crate) fn appearance_panel_blur(base: &Value) -> f32 {
    base.get("panelBlur")
        .or_else(|| base.get("blurRadius"))
        .and_then(Value::as_f64)
        .map(|value| (value as f32).clamp(0.0, 48.0))
        .unwrap_or(20.0)
}

pub(crate) fn set_appearance_number(base: &mut Value, key: &str, value: f64, alias: Option<&str>) {
    if let Some(map) = base.as_object_mut() {
        map.insert(key.into(), json!(value));
        if let Some(alias) = alias {
            map.remove(alias);
        }
    }
}

pub(crate) fn validate_appearance_base(
    base: &Value,
    has_stored_background: bool,
) -> Result<(), String> {
    let Some(map) = base.as_object() else {
        return Err("appearance payload must be a JSON object".into());
    };
    if map.is_empty() {
        return Err("appearance payload must be a non-empty JSON object".into());
    }
    let bytes = serde_json::to_string(base)
        .map(|serialized| serialized.len())
        .unwrap_or(usize::MAX);
    if bytes > APPEARANCE_MAX_BYTES {
        return Err(format!(
            "appearance payload exceeds {} MiB",
            APPEARANCE_MAX_BYTES >> 20
        ));
    }
    check_appearance_enum(base, "presetId", &ALLOWED_PRESETS)?;
    check_appearance_enum(base, "material", &ALLOWED_MATERIALS)?;
    check_appearance_enum(base, "panelMaterial", &ALLOWED_PANEL_MATERIALS)?;
    check_appearance_enum(base, "accentPreset", &ALLOWED_ACCENTS)?;
    check_appearance_enum(base, "backgroundSource", &ALLOWED_BACKGROUNDS)?;
    validate_appearance_number(base, "panelOpacity", 0.0, 100.0)?;
    validate_appearance_number(base, "surfaceOpacity", 0.0, 100.0)?;
    validate_appearance_number(base, "panelBlur", 0.0, 64.0)?;
    validate_appearance_number(base, "blurRadius", 0.0, 64.0)?;
    validate_appearance_number(base, "backgroundOverlay", 0.0, 100.0)?;
    validate_appearance_number(base, "backgroundBlur", 0.0, 64.0)?;
    validate_appearance_number(base, "backgroundBrightness", 50.0, 150.0)?;
    validate_appearance_number(base, "backgroundSaturation", 0.0, 200.0)?;
    validate_appearance_number(base, "backgroundContrast", 50.0, 150.0)?;
    validate_appearance_number(base, "radius", 0.0, 32.0)?;

    let accent = base
        .get("accentPreset")
        .and_then(Value::as_str)
        .unwrap_or("");
    match base.get("customAccent") {
        Some(Value::String(value)) => {
            validate_hex_color(value)?;
        }
        Some(_) => return Err("customAccent must be a #RRGGBB string".into()),
        None if accent == "custom" => {
            return Err("custom accent requires customAccent in #RRGGBB format".into());
        }
        None => {}
    }

    if base.get("backgroundSource").and_then(Value::as_str) == Some("local") {
        let url = base
            .get("localBackgroundUrl")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if url.starts_with("data:") {
            validate_background_data_url(url)?;
        } else if !has_stored_background {
            return Err("local background needs an image data URL or a stored background".into());
        }
    }
    Ok(())
}

fn pretty_appearance_json(base: &Value) -> String {
    serde_json::to_string_pretty(base).unwrap_or_else(|_| base.to_string())
}

#[allow(clippy::too_many_arguments)]
fn apply_form_edit(
    base: &mut Value,
    preset: &str,
    material: &str,
    panel_material: &str,
    accent: &str,
    custom_accent: &str,
    background: &str,
    editor: &mut String,
    editor_dirty: bool,
    dirty: &mut bool,
) {
    *base = apply_appearance_form_to_base(
        base,
        preset,
        material,
        panel_material,
        accent,
        custom_accent,
        background,
    );
    if !editor_dirty {
        *editor = pretty_appearance_json(base);
    }
    *dirty = true;
}

// ---------------------------------------------------------------------------
// Settings page
// ---------------------------------------------------------------------------

enum SettingsAction {
    Save,
    Reload,
    Discard,
    OpenDirectory(String),
    SetAutostart(bool),
    SetAutoStartEngine(bool),
}

impl UiApp {
    fn settings_texts_dirty(&self, snapshot: &SettingsSnapshot) -> bool {
        let Some(draft) = &self.settings_draft else {
            return false;
        };
        !crate::settings_dirty_fields(&snapshot.settings, draft).is_empty()
            || self.socks_port_text.trim() != snapshot.settings.socks_port.to_string()
            || self.http_port_text.trim() != snapshot.settings.http_port.to_string()
            || self.update_channel_text.trim()
                != snapshot.settings.update_channel.clone().unwrap_or_default()
            || self.dns_servers_text != normalize_list(&snapshot.settings.dns_servers).join(", ")
            || self.doh_servers_text != normalize_list(&snapshot.settings.doh_servers).join(", ")
            || self.dot_servers_text != normalize_list(&snapshot.settings.dot_servers).join(", ")
            || self.dns_adapter_id_text.trim()
                != snapshot.settings.dns_adapter_id.clone().unwrap_or_default()
    }

    pub(crate) fn page_settings(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let page = self.page;
        let header_dirty = self
            .settings
            .as_ref()
            .map(|snapshot| self.settings_texts_dirty(snapshot))
            .unwrap_or(false);
        let mut header_actions: Vec<SettingsAction> = Vec::new();
        page_header_with(
            ui,
            lang,
            page,
            tr(
                lang,
                "偏好、外观与网络",
                "Preferences, appearance and network",
            ),
            |ui| {
                button_group(ui, |ui| {
                    if ui
                        .button(tr(lang, "保存设置", "Save settings"))
                        .primary()
                        .icon(IconName::Save)
                        .clicked()
                    {
                        header_actions.push(SettingsAction::Save);
                    }
                    if ui
                        .button(tr(lang, "重新加载", "Reload"))
                        .ghost()
                        .icon(IconName::Refresh)
                        .clicked()
                    {
                        header_actions.push(SettingsAction::Reload);
                    }
                    let discard_clicked = if header_dirty {
                        ui.button(tr(lang, "放弃更改", "Discard changes"))
                            .ghost()
                            .icon(IconName::RotateCcw)
                            .clicked()
                    } else {
                        ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                            ui.button(tr(lang, "放弃更改", "Discard changes"))
                                .ghost()
                                .icon(IconName::RotateCcw)
                                .disabled(true)
                                .clicked()
                        })
                    };
                    if discard_clicked {
                        ui.open_dialog("confirm-settings-discard");
                    }
                });
            },
        );
        let Some(snapshot) = self.settings.clone() else {
            if let Some(error) = self.settings_err.clone() {
                alert_error(ui, lang, "设置读取失败", "Settings failed to load", &error);
            } else {
                loading_row(ui, lang);
            }
            if ui
                .button(tr(lang, "重新读取", "Retry"))
                .icon(IconName::Refresh)
                .clicked()
            {
                self.start_load(LoadKind::Settings);
            }
            return;
        };
        if let Some(error) = self.settings_err.clone() {
            alert_error(ui, lang, "设置读取失败", "Settings failed to load", &error);
        }

        let mut draft = self
            .settings_draft
            .clone()
            .unwrap_or_else(|| snapshot.settings.clone());
        let mut socks_text = self.socks_port_text.clone();
        let mut http_text = self.http_port_text.clone();
        let mut update_channel_text = self.update_channel_text.clone();
        let mut actions: Vec<SettingsAction> = header_actions;
        let dirty = self.settings_texts_dirty(&snapshot);

        let config_dir = Path::new(&snapshot.config_path)
            .parent()
            .map(|path| path.to_string_lossy().to_string())
            .unwrap_or_default();

        // Config file location.
        group_surface_with(
            ui,
            |style| style.py(12).gap(4),
            |ui| {
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    ui.column().w_fill().min_w(0.0).gap(4).children(|ui| {
                        ui.row()
                            .w_fill()
                            .items_center()
                            .gap(8)
                            .flex_wrap()
                            .children(|ui| {
                                ui.heading(tr(lang, "配置文件", "Configuration file"));
                                status_text(
                                    ui,
                                    if dirty { Tone::Warning } else { Tone::Success },
                                    if dirty {
                                        tr(lang, "有未保存的更改", "Unsaved changes")
                                    } else {
                                        tr(lang, "已同步", "Synced")
                                    },
                                );
                            });
                        if !snapshot.config_path.is_empty() {
                            ui.text(snapshot.config_path.clone())
                                .mono()
                                .text_sm()
                                .selectable()
                                .w_fill()
                                .truncate();
                        }
                    });
                    if !snapshot.config_path.is_empty() {
                        let open_clicked = if config_dir.is_empty() {
                            ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                                ui.button(tr(lang, "打开目录", "Open folder"))
                                    .icon(IconName::FolderOpen)
                                    .disabled(true)
                                    .clicked()
                            })
                        } else {
                            ui.button(tr(lang, "打开目录", "Open folder"))
                                .icon(IconName::FolderOpen)
                                .clicked()
                        };
                        if open_clicked {
                            actions.push(SettingsAction::OpenDirectory(config_dir.clone()));
                        }
                    }
                });
                if let Some(error) = snapshot.startup_error.clone() {
                    notice_with_detail(
                        ui,
                        lang,
                        Tone::Danger,
                        Some(tr(lang, "配置加载错误", "Configuration load error")),
                        tr(lang, "展开详情查看原因。", "Open Details for the cause."),
                        &error,
                    );
                    if let Some(path) = snapshot.startup_error_path.clone() {
                        kv_mono(ui, tr(lang, "问题文件", "Problem file"), path);
                    }
                }
            },
        );

        // General preferences.
        let mut language = draft.language.clone();
        let mut update_channel = if update_channel_text.trim() == "preview" {
            "preview".to_string()
        } else {
            "stable".to_string()
        };
        let mut close_to_tray = draft.close_to_tray;
        let mut hide_virtual_adapters = draft.hide_virtual_adapters;
        let mut default_outbound = draft.default_outbound.clone();
        let mut channel_changed = false;
        let language_options = select_options(&LANGUAGE_OPTIONS, lang);
        let channel_options = select_options(&UPDATE_CHANNEL_OPTIONS, lang);
        section_header(
            ui,
            tr(lang, "通用", "General"),
            Some(tr(
                lang,
                "语言、更新与默认出口",
                "Language, updates and default outbound",
            )),
        );
        group_surface(ui, |ui| {
            ui.grid_cols(3).w_fill().gap(10).children(|ui| {
                ui.column().gap(4).children(|ui| {
                    field_label(ui, tr(lang, "界面语言", "Interface language"));
                    if ui
                        .select(&mut language, &language_options)
                        .w_fill()
                        .changed()
                    {
                        actions_changed_marker();
                    }
                });
                ui.column().gap(4).children(|ui| {
                    field_label(ui, tr(lang, "更新渠道", "Update channel"));
                    if ui
                        .select(&mut update_channel, &channel_options)
                        .w_fill()
                        .changed()
                    {
                        channel_changed = true;
                    }
                });
                ui.column().gap(4).children(|ui| {
                    field_label(ui, tr(lang, "默认出口", "Default outbound"));
                    ui.text_input(&mut default_outbound)
                        .placeholder("aggregation / direct / reject / nic_ethernet")
                        .mono()
                        .clearable()
                        .tooltip(tr(
                            lang,
                            "默认出口支持 aggregation、direct、reject 或 nic_* 网卡出口。",
                            "Default outbound accepts aggregation, direct, reject or a nic_* adapter id.",
                        ))
                        .w_fill();
                });
            });
            ui.separator();
            ui.grid_cols(2).w_fill().gap(10).children(|ui| {
                let _ = ui
                    .switch(
                        &mut close_to_tray,
                        tr(lang, "关闭窗口时最小化到托盘", "Close to tray"),
                    )
                    .changed();
                let _ = ui
                    .switch(
                        &mut hide_virtual_adapters,
                        tr(lang, "隐藏虚拟网卡", "Hide virtual adapters"),
                    )
                    .changed();
            });
        });
        draft.language = language;
        if channel_changed {
            draft.update_channel = if update_channel.is_empty() {
                None
            } else {
                Some(update_channel.clone())
            };
            update_channel_text = update_channel;
        }
        draft.close_to_tray = close_to_tray;
        draft.hide_virtual_adapters = hide_virtual_adapters;
        draft.default_outbound = default_outbound;

        // Startup / autostart. These are dedicated backend operations rather
        // than `settings.update` fields.
        let autostart_status = self.autostart.clone();
        let autostart_err = self.autostart_err.clone();
        let autostart_configured = autostart_status
            .as_ref()
            .map(|status| status.configured)
            .unwrap_or(snapshot.settings.autostart);
        let autostart_enabled = autostart_status
            .as_ref()
            .map(|status| status.enabled)
            .unwrap_or(snapshot.settings.autostart);
        let auto_start_engine = autostart_status
            .as_ref()
            .map(|status| status.auto_start_engine)
            .unwrap_or(snapshot.settings.auto_start_engine);
        let auto_connect_allowed = autostart_configured && auto_start_engine;
        let mut auto_connect_wifi = draft.auto_connect_wifi;
        let mut autostart_toggle = autostart_configured;
        let mut engine_toggle = auto_start_engine;
        section_header(
            ui,
            tr(lang, "启动", "Startup"),
            Some(tr(
                lang,
                "登录自启、托盘与关闭行为",
                "Sign-in autostart, tray and close behavior",
            )),
        );
        group_surface(ui, |ui| {
            if let Some(error) = autostart_err.clone() {
                alert_error(ui, lang, "启动项读取失败", "Startup status failed", &error);
            }
            ui.row()
                .w_fill()
                .gap(8)
                .items_center()
                .flex_wrap()
                .children(|ui| {
                    status_text(
                        ui,
                        if autostart_enabled {
                            Tone::Success
                        } else {
                            Tone::Neutral
                        },
                        &format!(
                            "{}: {}",
                            tr(lang, "系统自启", "System autostart"),
                            if autostart_enabled {
                                tr(lang, "已启用", "enabled")
                            } else {
                                tr(lang, "已停用", "disabled")
                            }
                        ),
                    );
                    status_text(
                        ui,
                        if autostart_configured {
                            Tone::Success
                        } else {
                            Tone::Neutral
                        },
                        &format!(
                            "{}: {}",
                            tr(lang, "配置值", "Configured"),
                            if autostart_configured {
                                tr(lang, "已启用", "enabled")
                            } else {
                                tr(lang, "已停用", "disabled")
                            }
                        ),
                    );
                });
            let switch_columns = settings_switch_columns(ui.available_width());
            ui.grid_cols(switch_columns)
                .w_fill()
                .gap(10)
                .children(|ui| {
                    if ui
                        .switch(
                            &mut autostart_toggle,
                            tr(lang, "开机自动启动 LinkPilot", "Start LinkPilot at sign-in"),
                        )
                        .changed()
                    {
                        actions.push(SettingsAction::SetAutostart(autostart_toggle));
                    }
                    let autostart_dependency = tr(
                        lang,
                        "自动启动引擎依赖开机自启；自动连接 Wi-Fi 需同时开启开机自启与自动启动引擎。",
                        "Auto-starting the engine requires autostart; auto-connect Wi-Fi needs both autostart and engine auto-start.",
                    );
                    if ui
                        .switch(
                            &mut engine_toggle,
                            tr(
                                lang,
                                "开机后自动启动引擎",
                                "Start engine automatically at sign-in",
                            ),
                        )
                        .tooltip(autostart_dependency)
                        .disabled(!autostart_configured && !autostart_toggle)
                        .changed()
                    {
                        actions.push(SettingsAction::SetAutoStartEngine(engine_toggle));
                    }
                    if ui
                        .switch(
                            &mut auto_connect_wifi,
                            tr(lang, "自动连接 Wi-Fi 网卡", "Auto-connect Wi-Fi adapters"),
                        )
                        .tooltip(autostart_dependency)
                        .disabled(!auto_connect_allowed)
                        .changed()
                    {}
                });
        });
        draft.auto_connect_wifi = auto_connect_wifi;

        // Network ports, TUN and routing toggles.
        let mut system_proxy_takeover = draft.system_proxy_takeover;
        let mut strict_route = draft.strict_route;
        let mut tun_stack = draft.tun_stack.trim().to_ascii_lowercase();
        if tun_stack.is_empty() {
            tun_stack = "system".into();
        }
        if !ALLOWED_TUN_STACKS.contains(&tun_stack.as_str()) {
            tun_stack = "system".into();
        }
        let mut force_tun_connectivity_bypass = draft.force_tun_connectivity_bypass;
        let mut blocked_domain_bypass = draft.blocked_domain_bypass;
        let mut blocked_domain_expiry = draft.blocked_domain_expiry;
        let tun_options = select_options(&TUN_STACK_OPTIONS, lang);
        section_header(
            ui,
            tr(lang, "网络", "Network"),
            Some(tr(
                lang,
                "本地代理端口与 TUN 协议栈",
                "Local proxy ports and TUN stack",
            )),
        );
        group_surface(ui, |ui| {
            ui.grid_cols(3).w_fill().gap(10).children(|ui| {
                ui.column().gap(4).children(|ui| {
                    field_label(
                        ui,
                        tr(lang, "SOCKS5 端口 (1-65534)", "SOCKS5 port (1-65534)"),
                    );
                    ui.text_input(&mut socks_text)
                        .placeholder("10800")
                        .mono()
                        .clearable()
                        .w_fill();
                });
                ui.column().gap(4).children(|ui| {
                    field_label(ui, tr(lang, "HTTP 端口 (1-65534)", "HTTP port (1-65534)"));
                    ui.text_input(&mut http_text)
                        .placeholder("10801")
                        .mono()
                        .clearable()
                        .w_fill();
                });
                ui.column().gap(4).children(|ui| {
                    field_label(ui, tr(lang, "TUN 协议栈", "TUN stack"));
                    let _ = ui
                        .select(&mut tun_stack, &tun_options)
                        .tooltip(tr(
                            lang,
                            "启动或切换模式时可能需要重启引擎。",
                            "Starting or switching modes may require an engine restart.",
                        ))
                        .w_fill()
                        .changed();
                });
            });
            ui.separator();
            let switch_columns = settings_switch_columns(ui.available_width());
            ui.grid_cols(switch_columns)
                .w_fill()
                .gap(10)
                .children(|ui| {
                    let _ = ui
                        .switch(
                            &mut system_proxy_takeover,
                            tr(lang, "接管系统代理", "Take over system proxy"),
                        )
                        .changed();
                    let _ = ui
                        .switch(
                            &mut strict_route,
                            tr(lang, "启用严格路由", "Enable strict route"),
                        )
                        .changed();
                    let _ = ui
                        .switch(
                            &mut force_tun_connectivity_bypass,
                            tr(lang, "强制 TUN 连通性绕过", "Force TUN connectivity bypass"),
                        )
                        .changed();
                    let _ = ui
                        .switch(
                            &mut blocked_domain_bypass,
                            tr(lang, "拦截域名绕过规则", "Blocked-domain bypass"),
                        )
                        .changed();
                    let _ = ui
                        .switch(
                            &mut blocked_domain_expiry,
                            tr(lang, "拦截域名使用过期时间", "Blocked-domain expiry"),
                        )
                        .changed();
                });
            ui.text(tr(lang, "保存后生效。", "Applies after saving."))
                .text_sm()
                .muted();
        });
        draft.socks_port = socks_text.trim().parse().unwrap_or(draft.socks_port);
        draft.http_port = http_text.trim().parse().unwrap_or(draft.http_port);
        draft.system_proxy_takeover = system_proxy_takeover;
        draft.strict_route = strict_route;
        draft.tun_stack = tun_stack;
        draft.force_tun_connectivity_bypass = force_tun_connectivity_bypass;
        draft.blocked_domain_bypass = blocked_domain_bypass;
        draft.blocked_domain_expiry = blocked_domain_expiry;

        // Confirmation dialogs.
        if ui
            .alert_dialog(
                "confirm-settings-discard",
                tr(
                    lang,
                    "放弃未保存的设置更改？",
                    "Discard unsaved settings changes?",
                ),
            )
            .description(tr(
                lang,
                "所有未保存的设置改动都会恢复为已保存的值。",
                "All unsaved settings changes return to the saved values.",
            ))
            .confirm(tr(lang, "放弃更改", "Discard"))
            .cancel(tr(lang, "取消", "Cancel"))
            .danger()
            .confirmed()
        {
            actions.push(SettingsAction::Discard);
        }

        // Assign edited local copies back before executing queued actions.
        for field in SETTINGS_FIELDS {
            let _ = field;
        }
        self.settings_draft = Some(draft);
        self.socks_port_text = socks_text;
        self.http_port_text = http_text;
        self.update_channel_text = update_channel_text;

        for action in actions {
            match action {
                SettingsAction::Save => self.begin_settings_save(),
                SettingsAction::Reload => {
                    self.settings_draft = Some(snapshot.settings.clone());
                    self.sync_texts_from_draft();
                    self.start_load(LoadKind::Settings);
                }
                SettingsAction::Discard => {
                    self.settings_draft = Some(snapshot.settings.clone());
                    self.sync_texts_from_draft();
                    self.info_toast("已放弃未保存的更改", "Unsaved changes discarded");
                }
                SettingsAction::OpenDirectory(path) => match validate_directory_path(&path) {
                    Ok(()) => self.start_op(OpTag::HostOpenDirectory { path }),
                    Err(error) => self.toast_error(error),
                },
                SettingsAction::SetAutostart(enabled) => {
                    self.start_op(OpTag::SettingsSetAutostart(enabled));
                }
                SettingsAction::SetAutoStartEngine(enabled) => {
                    self.start_op(OpTag::SettingsSetAutoStartEngine(enabled));
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// DNS page
// ---------------------------------------------------------------------------

enum DnsAction {
    Save,
    Reload,
    Discard,
    ClearDnsCache,
    RefreshRecords,
    ClearRecords,
}

fn dns_record_row(ui: &mut Ui<'_>, lang: Lang, record: &DNSRecord) {
    let t = ui.theme();
    let time = format_dns_record_time(&record.timestamp, lang);
    let record_type = if record.record_type.trim().is_empty() {
        "—".to_string()
    } else {
        record.record_type.trim().to_string()
    };
    let domain = if record.domain.trim().is_empty() {
        tr(lang, "未知域名", "Unknown domain").to_string()
    } else {
        record.domain.trim().to_string()
    };
    let mut secondary_parts: Vec<String> = Vec::new();
    if !record.policy.trim().is_empty() {
        secondary_parts.push(record.policy.trim().to_string());
    }
    if !record.adapter.trim().is_empty() {
        secondary_parts.push(record.adapter.trim().to_string());
    }
    let secondary = if secondary_parts.is_empty() {
        "—".to_string()
    } else {
        secondary_parts.join(" · ")
    };
    let ips = dns_record_ips(record);
    let source_primary = dns_record_source_primary(record);
    let source_secondary = dns_record_source_secondary(record);
    let latency = format_dns_latency(record.duration_ms);
    let status = dns_record_status_label(lang, record);
    let details = format_dns_record_details(lang, record);
    let error = record.error.trim().to_string();
    let ip_secondary = if !record.success && !error.is_empty() {
        error.clone()
    } else if record.cached {
        tr(lang, "复用缓存", "Served from cache").to_string()
    } else {
        tr(lang, "实时解析", "Fresh lookup").to_string()
    };
    let (_, response) = ui
        .row()
        .w_fill()
        .items_center()
        .gap(10)
        .px(8)
        .py(7)
        .rounded(8.0)
        .hover(move |style| style.bg(t.muted.alpha(0.55)))
        .children_with_response(|ui| {
            ui.column().w(86.0).gap(1).children(|ui| {
                ui.text(time).text_sm().font_medium().tabular_nums(true);
                ui.text(record_type).text_sm().muted();
            });
            ui.column().w_fill().gap(1).children(|ui| {
                ui.text(domain).font_semibold().truncate();
                ui.text(secondary).text_sm().muted().truncate();
            });
            ui.column().w_fill().gap(1).children(|ui| {
                if record.success {
                    ui.text(ips).text_sm().font_medium().truncate();
                } else {
                    ui.text(ips).text_sm().muted().truncate();
                }
                if !record.success && !error.is_empty() {
                    ui.text(ip_secondary.clone())
                        .text_sm()
                        .text_color(t.danger)
                        .truncate();
                } else {
                    ui.text(ip_secondary.clone()).text_sm().muted().truncate();
                }
            });
            ui.column().w(240.0).gap(1).children(|ui| {
                ui.text(source_primary).font_medium().truncate();
                ui.text(source_secondary).text_sm().muted().truncate();
            });
            ui.column().w(110.0).gap(1).children(|ui| {
                ui.text(latency).font_medium().tabular_nums(true);
                let color = if record.success {
                    t.muted_foreground
                } else {
                    t.danger
                };
                ui.text(status).text_sm().text_color(color);
            });
        });
    ui.tooltip(&response, details);
}

impl UiApp {
    pub(crate) fn page_dns(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let page = self.page;
        let header_dirty = self
            .settings
            .as_ref()
            .map(|snapshot| self.settings_texts_dirty(snapshot))
            .unwrap_or(false);
        let mut header_actions: Vec<DnsAction> = Vec::new();
        page_header_with(
            ui,
            lang,
            page,
            tr(
                lang,
                "解析策略、上游服务器、域名规则与缓存",
                "Resolution policy, upstream servers, domain rules and cache",
            ),
            |ui| {
                if ui
                    .button(tr(lang, "保存设置", "Save settings"))
                    .primary()
                    .icon(IconName::Save)
                    .clicked()
                {
                    header_actions.push(DnsAction::Save);
                }
                if ui
                    .button(tr(lang, "重新加载", "Reload"))
                    .ghost()
                    .icon(IconName::Refresh)
                    .clicked()
                {
                    header_actions.push(DnsAction::Reload);
                }
                let discard_clicked = if header_dirty {
                    ui.button(tr(lang, "放弃更改", "Discard changes"))
                        .ghost()
                        .icon(IconName::RotateCcw)
                        .clicked()
                } else {
                    ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                        ui.button(tr(lang, "放弃更改", "Discard changes"))
                            .ghost()
                            .icon(IconName::RotateCcw)
                            .disabled(true)
                            .clicked()
                    })
                };
                if discard_clicked {
                    ui.open_dialog("confirm-settings-discard");
                }
            },
        );
        let Some(snapshot) = self.settings.clone() else {
            if let Some(error) = self.settings_err.clone() {
                alert_error(
                    ui,
                    lang,
                    "DNS 设置读取失败",
                    "DNS settings failed to load",
                    &error,
                );
            } else {
                loading_row(ui, lang);
            }
            if ui
                .button(tr(lang, "重新读取", "Retry"))
                .icon(IconName::Refresh)
                .clicked()
            {
                self.start_load(LoadKind::Settings);
            }
            return;
        };
        if let Some(error) = self.settings_err.clone() {
            alert_error(
                ui,
                lang,
                "DNS 设置读取失败",
                "DNS settings failed to load",
                &error,
            );
        }

        let mut draft = self
            .settings_draft
            .clone()
            .unwrap_or_else(|| snapshot.settings.clone());
        let mut dns_servers_text = self.dns_servers_text.clone();
        let mut doh_servers_text = self.doh_servers_text.clone();
        let mut dot_servers_text = self.dot_servers_text.clone();
        let mut dns_adapter_id_text = self.dns_adapter_id_text.clone();
        let mut domain_rule_domain = self.dns_domain_rule_domain.clone();
        let mut domain_rule_server = self.dns_domain_rule_server.clone();
        let mut domain_rule_err = self.dns_domain_rule_err.clone();
        let mut remove_domain_rule: Option<usize> = None;
        let mut actions: Vec<DnsAction> = header_actions;

        let mut dns_policy = draft.dns_policy.clone();
        if !ALLOWED_DNS_POLICIES.contains(&dns_policy.as_str()) {
            dns_policy = "auto".into();
        }
        let mut dns_mode = draft.dns_mode.clone();
        if dns_mode.is_empty() || !ALLOWED_DNS_MODES.contains(&dns_mode.as_str()) {
            dns_mode = "fakeip".into();
        }
        let mut dns_egress_mode = draft.dns_egress_mode.clone();
        if !ALLOWED_EGRESS_MODES.contains(&dns_egress_mode.as_str()) {
            dns_egress_mode = "auto".into();
        }
        let mut dns_server = draft.dns_server.clone();
        let mut domain_rules = draft.dns_domain_rules.clone();
        let cache_busy = self.dns_cache_busy;
        let cache_result = self.dns_cache_result.clone();
        let cache_err = self.dns_cache_err.clone();
        let records_snapshot = self.dns_records_ui.snapshot.clone();
        let records_has_snapshot = self.dns_records_ui.has_snapshot;
        let records_loading = self.dns_records_ui.loading;
        let records_refreshing = self.dns_records_ui.refreshing;
        let records_clearing = self.dns_records_ui.clearing;
        let records_load_error = self.dns_records_ui.load_error.clone();
        let records_clear_error = self.dns_records_ui.clear_error.clone();
        let policy_options = select_options(&DNS_POLICY_OPTIONS, lang);
        let mode_options = select_options(&DNS_MODE_OPTIONS, lang);
        let egress_options = select_options(&DNS_EGRESS_OPTIONS, lang);

        section_header(
            ui,
            tr(lang, "解析与上游", "Resolution & upstreams"),
            Some(tr(
                lang,
                "代理 DNS 模式、解析策略、服务器与出口网卡",
                "Proxy DNS mode, resolution policy, servers and egress adapter",
            )),
        );
        group_surface(ui, |ui| {
            ui.row()
                .w_fill()
                .gap(10)
                .items_end()
                .flex_wrap()
                .children(|ui| {
                    ui.column().gap(4).w(220.0).children(|ui| {
                        field_label(ui, tr(lang, "代理 DNS 模式", "Proxy DNS mode"));
                        if ui
                            .select(&mut dns_mode, &mode_options)
                            .tooltip(tr(
                                lang,
                                "切换后需重启 TUN 生效。FakeIP 返回虚拟 IP 并由映射还原域名；Redir-Host 返回真实 IP，靠嗅探匹配域名，无法嗅探域名的连接仅按 IP 匹配。",
                                "Restart TUN after switching. FakeIP returns virtual IPs mapped back to domains; Redir-Host returns real IPs and matches domains by sniffing, so connections that cannot be sniffed match by IP only.",
                            ))
                            .w_fill()
                            .changed()
                        {}
                    });
                    ui.column().gap(4).w(220.0).children(|ui| {
                        field_label(ui, tr(lang, "解析策略", "Resolution policy"));
                        if ui
                            .select(&mut dns_policy, &policy_options)
                            .w_fill()
                            .changed()
                        {}
                    });
                    ui.column().gap(4).w(240.0).children(|ui| {
                        field_label(
                            ui,
                            tr(
                                lang,
                                "默认 DNS（列表为空时生效）",
                                "Default DNS (when list is empty)",
                            ),
                        );
                        ui.text_input(&mut dns_server)
                            .placeholder("1.1.1.1")
                            .mono()
                            .clearable()
                            .w_fill();
                    });
                    ui.column().gap(4).w(240.0).children(|ui| {
                        field_label(ui, tr(lang, "DNS 出口模式", "DNS egress mode"));
                        if ui
                            .select(&mut dns_egress_mode, &egress_options)
                            .w_fill()
                            .changed()
                        {}
                    });
                });
            ui.column().gap(4).w_fill().children(|ui| {
                field_label(
                    ui,
                    tr(
                        lang,
                        "DNS 服务器列表（逗号分隔）",
                        "DNS server list (comma separated)",
                    ),
                );
                ui.text_input(&mut dns_servers_text)
                    .placeholder("1.1.1.1, 8.8.8.8")
                    .mono()
                    .clearable()
                    .w_fill();
            });
            ui.row()
                .w_fill()
                .gap(10)
                .items_end()
                .flex_wrap()
                .children(|ui| {
                    ui.column().gap(4).w(300.0).children(|ui| {
                        field_label(
                            ui,
                            tr(
                                lang,
                                "DoH 服务器列表（HTTPS，逗号分隔）",
                                "DoH servers (HTTPS, comma separated)",
                            ),
                        );
                        ui.text_input(&mut doh_servers_text)
                            .placeholder("https://dns.google/dns-query")
                            .mono()
                            .clearable()
                            .tooltip(tr(
                                lang,
                                "自定义 DoH 策略至少需要一个 HTTPS 地址。",
                                "Custom DoH needs at least one HTTPS URL.",
                            ))
                            .w_fill();
                    });
                    ui.column().gap(4).w(280.0).children(|ui| {
                        field_label(
                            ui,
                            tr(
                                lang,
                                "DoT 服务器列表（tls://，逗号分隔）",
                                "DoT servers (tls://, comma separated)",
                            ),
                        );
                        ui.text_input(&mut dot_servers_text)
                            .placeholder("tls://dns.google")
                            .mono()
                            .clearable()
                            .tooltip(tr(
                                lang,
                                "DoT 策略至少需要一个 tls:// 地址。",
                                "DoT needs at least one tls:// server.",
                            ))
                            .w_fill();
                    });
                    ui.column().gap(4).w(240.0).children(|ui| {
                        field_label(ui, tr(lang, "DNS 出口网卡 ID", "DNS egress adapter id"));
                        ui.text_input(&mut dns_adapter_id_text)
                            .placeholder("nic_ethernet")
                            .mono()
                            .clearable()
                            .tooltip(tr(
                                lang,
                                "指定网卡出口时需要填写网卡 ID。",
                                "Adapter egress requires an adapter id.",
                            ))
                            .w_fill();
                    });
                });
        });

        section_header(
            ui,
            tr(lang, "域名指定 DNS", "Domain-specific DNS"),
            Some(tr(
                lang,
                "按域名或后缀覆盖解析服务器",
                "Override upstream DNS per domain or suffix",
            )),
        );
        group_surface(ui, |ui| {
            ui.row()
                .w_fill()
                .items_center()
                .gap(8)
                .flex_wrap()
                .children(|ui| {
                    ui.text(tr(lang, "规则列表", "Rule list")).font_semibold();
                    info_tip(
                        ui,
                        tr(lang, "匹配顺序", "Match order"),
                        tr(
                            lang,
                            "示例：example.com 匹配自身及子域名；*.example.com 或 .cn 仅匹配子域名；单标签按后缀处理。更具体的域名优先，同长度按添加顺序。上游仅支持 IP、tcp://、tls://、https://（IP 字面量）。修改后需重启 TUN 生效；解析策略为关闭或系统 DNS 时仅影响内部解析。",
                            "Example: example.com matches itself and subdomains; *.example.com or .cn matches subdomains only; a single label is treated as a suffix. More specific domains match first, ties keep input order. Upstreams accept only IP literals via IP, tcp://, tls:// or https://. Restart TUN after changes; with DNS policy Off or System these rules only affect internal resolution.",
                        ),
                    );
                });
            if domain_rules.is_empty() {
                ui.text(tr(
                    lang,
                    "暂无规则，未命中域名使用上方 DNS 策略。",
                    "No rules yet; unmatched domains use the DNS policy above.",
                ))
                .text_sm()
                .muted();
            }
            for (index, rule) in domain_rules.iter().enumerate() {
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    ui.text(rule.domain.clone())
                        .mono()
                        .text_sm()
                        .w_fill()
                        .truncate()
                        .tooltip(rule.domain.clone());
                    ui.text("→").text_sm().muted();
                    ui.text(rule.server.clone())
                        .mono()
                        .text_sm()
                        .w_fill()
                        .truncate()
                        .tooltip(rule.server.clone());
                    if ui
                        .button(tr(lang, "删除", "Remove"))
                        .ghost()
                        .icon(IconName::Trash)
                        .icon_only()
                        .tooltip(tr(lang, "删除规则", "Remove rule"))
                        .clicked()
                    {
                        remove_domain_rule = Some(index);
                    }
                });
            }
            if let Some(index) = remove_domain_rule.take() {
                if index < domain_rules.len() {
                    domain_rules.remove(index);
                    domain_rule_err = None;
                }
            }
            ui.row()
                .w_fill()
                .items_center()
                .gap(8)
                .flex_wrap()
                .children(|ui| {
                    let domain_changed = ui
                        .text_input(&mut domain_rule_domain)
                        .placeholder("example.com")
                        .mono()
                        .clearable()
                        .aria_label(tr(lang, "域名或后缀", "Domain or suffix"))
                        .w(220.0)
                        .changed();
                    let server_changed = ui
                        .text_input(&mut domain_rule_server)
                        .placeholder("1.1.1.1 / tls://1.1.1.1 / https://1.1.1.1/dns-query")
                        .mono()
                        .clearable()
                        .aria_label(tr(lang, "DNS 服务器", "DNS server"))
                        .w_fill()
                        .changed();
                    let add_clicked = ui
                        .button(tr(lang, "添加", "Add"))
                        .icon(IconName::Plus)
                        .clicked();
                    if add_clicked {
                        match (
                            normalize_dns_domain_pattern(&domain_rule_domain),
                            parse_dns_domain_rule_server(&domain_rule_server),
                        ) {
                            (Err(key), _) | (_, Err(key)) => {
                                domain_rule_err =
                                    Some(domain_rule_error_label(lang, key).to_string());
                            }
                            (Ok((_, _, canonical)), Ok(server)) => {
                                let mut next = domain_rules.clone();
                                next.push(DnsDomainRule {
                                    domain: canonical,
                                    server,
                                });
                                match normalize_dns_domain_rules(&next) {
                                    Ok(normalized) => {
                                        domain_rules = normalized;
                                        domain_rule_domain.clear();
                                        domain_rule_server.clear();
                                        domain_rule_err = None;
                                    }
                                    Err(_) => {
                                        domain_rule_err = Some(
                                            tr(
                                                lang,
                                                "最多 64 条规则",
                                                "At most 64 rules are allowed",
                                            )
                                            .to_string(),
                                        );
                                    }
                                }
                            }
                        }
                    } else if domain_changed || server_changed {
                        domain_rule_err = None;
                    }
                });
            if let Some(error) = domain_rule_err.clone() {
                let danger = ui.theme().danger;
                ui.text(error).text_sm().text_color(danger);
            }
        });

        section_header(
            ui,
            tr(lang, "缓存管理", "Cache management"),
            Some(tr(
                lang,
                "清理 Core 内存与持久缓存",
                "Clear Core in-memory and persistent cache",
            )),
        );
        group_surface(ui, |ui| {
            ui.column().gap(4).w_fill().children(|ui| {
                ui.row()
                    .w_fill()
                    .items_center()
                    .gap(8)
                    .flex_wrap()
                    .children(|ui| {
                        ui.text(tr(lang, "DNS 缓存", "DNS cache")).font_semibold();
                        info_tip(
                            ui,
                            tr(lang, "缓存清除说明", "Cache clear details"),
                            tr(
                                lang,
                                "清理 Core 内存 DNS 缓存与持久 FakeIP/规则集缓存。TUN 运行时会标记并在停止或下次启动前清理；不会清除 Windows 系统 DNS 缓存或其他应用的缓存。",
                                "Clears the Core in-memory DNS cache and persistent FakeIP/rule-set cache. While TUN runs, clearing is deferred until it stops or before the next start; it does not clear the Windows system DNS cache or other apps' caches.",
                            ),
                        );
                        ui.spacer();
                        let clicked = if cache_busy {
                            ui.button(tr(lang, "清除 DNS 缓存", "Clear DNS cache"))
                                .ghost()
                                .icon(IconName::Refresh)
                                .loading(true)
                                .clicked()
                        } else {
                            ui.button(tr(lang, "清除 DNS 缓存", "Clear DNS cache"))
                                .ghost()
                                .icon(IconName::Refresh)
                                .clicked()
                        };
                        if clicked {
                            actions.push(DnsAction::ClearDnsCache);
                        }
                    });
                if let Some(error) = cache_err.clone() {
                    alert_error(
                        ui,
                        lang,
                        "清除 DNS 缓存失败",
                        "Failed to clear DNS cache",
                        &error,
                    );
                }
                if let Some(result) = cache_result.clone() {
                    let text = format_dns_cache_clear_result(lang, &result);
                    status_text(ui, Tone::Success, &text);
                }
            });
        });

        section_header(
            ui,
            tr(lang, "解析记录", "DNS resolution history"),
            Some(tr(
                lang,
                "最近实际解析的域名、IP 与 DNS 来源",
                "Recent domains, resolved IPs and the DNS source that answered",
            )),
        );
        group_surface(ui, |ui| {
            let record_count = records_snapshot.records.len();
            let count_label = match lang {
                Lang::Zh => format!("{record_count} 条记录"),
                Lang::En => format!(
                    "{record_count} {}",
                    if record_count == 1 {
                        "record"
                    } else {
                        "records"
                    }
                ),
            };
            ui.row()
                .w_fill()
                .items_center()
                .gap(8)
                .flex_wrap()
                .children(|ui| {
                    ui.text(tr(lang, "最近解析", "Recent lookups")).font_semibold();
                    info_tip(
                        ui,
                        tr(lang, "解析记录说明", "Resolution history details"),
                        tr(
                            lang,
                            "仅保留最近 300 条解析记录；缓存命中保留原始 DNS 来源。悬停任意记录可查看完整域名、服务器、路径、策略、网卡与错误详情。",
                            "Keeps the latest 300 lookups; cache hits keep the original DNS source. Hover any row for the full domain, server, path, policy, adapter and error details.",
                        ),
                    );
                    if records_has_snapshot {
                        ui.text(count_label).text_sm().muted();
                        if records_snapshot.phase != "running" {
                            tag(
                                ui,
                                tr(lang, "引擎未运行", "Engine stopped"),
                                Tone::Neutral,
                            );
                        }
                    }
                    ui.spacer();
                    let refresh_clicked = if records_refreshing || records_clearing {
                        ui.button(tr(lang, "刷新", "Refresh"))
                            .ghost()
                            .icon(IconName::Refresh)
                            .loading(records_refreshing)
                            .disabled(true)
                            .clicked()
                    } else {
                        ui.button(tr(lang, "刷新", "Refresh"))
                            .ghost()
                            .icon(IconName::Refresh)
                            .clicked()
                    };
                    if refresh_clicked {
                        actions.push(DnsAction::RefreshRecords);
                    }
                    let clear_disabled = records_clearing || record_count == 0;
                    let clear_clicked = if clear_disabled {
                        ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                            ui.button(tr(lang, "清空记录", "Clear records"))
                                .ghost()
                                .icon(IconName::Trash)
                                .loading(records_clearing)
                                .disabled(true)
                                .clicked()
                        })
                    } else {
                        ui.button(tr(lang, "清空记录", "Clear records"))
                            .ghost()
                            .icon(IconName::Trash)
                            .loading(records_clearing)
                            .clicked()
                    };
                    if clear_clicked {
                        actions.push(DnsAction::ClearRecords);
                    }
                });
            if let Some(error) = records_clear_error.clone() {
                alert_error(
                    ui,
                    lang,
                    "清空解析记录失败",
                    "Failed to clear DNS records",
                    &error,
                );
            }
            if !records_load_error.is_empty() {
                if records_has_snapshot {
                    notice(
                        ui,
                        Tone::Warning,
                        Some(tr(
                            lang,
                            "无法刷新解析记录；下方保留最近一次成功结果。",
                            "Unable to refresh resolution history; showing the last successful sample.",
                        )),
                        &records_load_error,
                    );
                } else {
                    alert_error(
                        ui,
                        lang,
                        "解析记录读取失败",
                        "DNS resolution history failed to load",
                        &records_load_error,
                    );
                }
            }
            if !records_has_snapshot && records_loading {
                ui.row().w_fill().items_center().gap(8).p(8).children(|ui| {
                    ui.spinner();
                    ui.text(tr(lang, "正在读取解析记录…", "Loading resolution history…"))
                        .text_sm()
                        .muted();
                });
            } else if record_count == 0 {
                if records_load_error.is_empty() {
                    let stopped = records_has_snapshot && records_snapshot.phase != "running";
                    let title = if stopped {
                        tr(lang, "引擎未运行", "Engine is not running")
                    } else {
                        tr(lang, "暂无解析记录", "No resolution history yet")
                    };
                    let description = if stopped {
                        tr(
                            lang,
                            "启动引擎并通过代理访问域名后，这里会显示每次解析实际使用的 DNS 协议与服务器。",
                            "Start the engine and visit domains through the proxy; each lookup will show the DNS protocol and server actually used.",
                        )
                    } else {
                        tr(
                            lang,
                            "通过代理访问域名后，这里会显示解析结果、DNS 来源与耗时。",
                            "Visit domains through the proxy to see resolved IPs, DNS sources and latency here.",
                        )
                    };
                    empty_state(ui, IconName::Globe, title, description);
                }
            } else {
                ui.row()
                    .w_fill()
                    .items_center()
                    .gap(10)
                    .px(8)
                    .pt(4)
                    .pb(2)
                    .children(|ui| {
                        ui.column().w(86.0).children(|ui| {
                            ui.text(tr(lang, "时间", "Time")).text_sm().muted();
                        });
                        ui.column().w_fill().children(|ui| {
                            ui.text(tr(lang, "域名", "Domain")).text_sm().muted();
                        });
                        ui.column().w_fill().children(|ui| {
                            ui.text(tr(lang, "解析结果", "Resolved IPs"))
                                .text_sm()
                                .muted();
                        });
                        ui.column().w(240.0).children(|ui| {
                            ui.text(tr(lang, "DNS 来源", "DNS source"))
                                .text_sm()
                                .muted();
                        });
                        ui.column().w(110.0).children(|ui| {
                            ui.text(tr(lang, "耗时/状态", "Latency / status"))
                                .text_sm()
                                .muted();
                        });
                    });
                for record in &records_snapshot.records {
                    dns_record_row(ui, lang, record);
                }
            }
        });

        draft.dns_mode = dns_mode;
        draft.dns_policy = dns_policy;
        draft.dns_egress_mode = dns_egress_mode;
        draft.dns_server = dns_server;
        draft.dns_domain_rules = domain_rules;

        if ui
            .alert_dialog(
                "confirm-settings-discard",
                tr(
                    lang,
                    "放弃未保存的 DNS 设置更改？",
                    "Discard unsaved DNS settings changes?",
                ),
            )
            .description(tr(
                lang,
                "所有未保存的 DNS 设置改动都会恢复为已保存的值。",
                "All unsaved DNS preference changes return to the saved values.",
            ))
            .confirm(tr(lang, "放弃更改", "Discard"))
            .cancel(tr(lang, "取消", "Cancel"))
            .danger()
            .confirmed()
        {
            actions.push(DnsAction::Discard);
        }

        self.settings_draft = Some(draft);
        self.dns_servers_text = dns_servers_text;
        self.doh_servers_text = doh_servers_text;
        self.dot_servers_text = dot_servers_text;
        self.dns_adapter_id_text = dns_adapter_id_text;
        self.dns_domain_rule_domain = domain_rule_domain;
        self.dns_domain_rule_server = domain_rule_server;
        self.dns_domain_rule_err = domain_rule_err;

        for action in actions {
            match action {
                DnsAction::Save => self.begin_settings_save(),
                DnsAction::Reload => {
                    self.settings_draft = Some(snapshot.settings.clone());
                    self.sync_texts_from_draft();
                    self.start_load(LoadKind::Settings);
                }
                DnsAction::Discard => {
                    self.settings_draft = Some(snapshot.settings.clone());
                    self.sync_texts_from_draft();
                    self.info_toast("已放弃未保存的更改", "Unsaved changes discarded");
                }
                DnsAction::ClearDnsCache => {
                    if self.connected() {
                        self.dns_cache_result = None;
                        self.dns_cache_err = None;
                        self.dns_cache_busy = true;
                        self.start_op(OpTag::DnsClearCache);
                    }
                }
                DnsAction::RefreshRecords => self.load_dns_records(true),
                DnsAction::ClearRecords => self.clear_dns_records(),
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Appearance page
// ---------------------------------------------------------------------------

enum AppearanceAction {
    Reload,
    Save,
    ImportWallpaper { path: String, payload: String },
}

impl UiApp {
    pub(crate) fn page_appearance(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let page = self.page;
        let subtitle = tr(
            lang,
            "材质、强调色、壁纸与高级 JSON",
            "Material, accent, wallpaper and advanced JSON",
        );
        let loading = self.appearance.is_none()
            && self
                .appearance_base
                .as_object()
                .map(|map| map.is_empty())
                .unwrap_or(true);
        if loading {
            page_header_with(ui, lang, page, subtitle, |ui| {
                if ui
                    .button(tr(lang, "重新读取", "Retry"))
                    .ghost()
                    .icon(IconName::Refresh)
                    .clicked()
                {
                    self.start_load(LoadKind::Appearance);
                }
            });
            if let Some(error) = self.appearance_err.clone() {
                alert_error(
                    ui,
                    lang,
                    "外观读取失败",
                    "Appearance failed to load",
                    &error,
                );
            } else {
                loading_row(ui, lang);
            }
            return;
        }

        let document = self.appearance.clone();
        let dwm_report = self.dwm_report.clone();
        let background_notice = self.background_notice.clone();
        let has_stored_background = document
            .as_ref()
            .and_then(|doc| doc.background_file.as_deref())
            .map(|file| !file.is_empty())
            .unwrap_or(false)
            || document
                .as_ref()
                .and_then(|doc| doc.background_sha256.as_deref())
                .map(|digest| !digest.is_empty())
                .unwrap_or(false);

        let original_base = self.appearance_base.clone();
        let original_url = original_base
            .get("localBackgroundUrl")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let original_path = original_base
            .get("localBackgroundPath")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let mut base = original_base.clone();
        let mut preset = self.appearance_preset.clone();
        let mut material = self.appearance_material.clone();
        let mut panel_material = self.appearance_panel_material.clone();
        let mut accent = self.appearance_accent.clone();
        let mut custom_accent = self.appearance_custom_accent.clone();
        let mut background = self.appearance_background.clone();
        let mut editor = self.appearance_editor.clone();
        let mut editor_dirty = self.appearance_editor_dirty;
        let mut dirty = self.appearance_dirty;
        let mut local_error = self.appearance_local_error.clone();
        let mut wallpaper_path = self.appearance_wallpaper_path.clone();
        let mut actions: Vec<AppearanceAction> = Vec::new();

        if let Some(doc) = &document {
            if doc
                .settings
                .as_object()
                .map(|map| map.is_empty())
                .unwrap_or(true)
                && base.as_object().map(|map| map.is_empty()).unwrap_or(true)
            {
                base = apply_appearance_form_to_base(
                    &base,
                    &preset,
                    &material,
                    &panel_material,
                    &accent,
                    &custom_accent,
                    &background,
                );
                editor = pretty_appearance_json(&base);
            }
            let _ = original_url;
        }

        page_header_with(ui, lang, page, subtitle, |ui| {
            if ui
                .button(tr(lang, "保存外观", "Save appearance"))
                .primary()
                .icon(IconName::Save)
                .clicked()
            {
                let mut candidate = base.clone();
                let mut candidate_editor = editor.clone();
                let mut candidate_editor_dirty = editor_dirty;
                let mut ok = true;
                if editor_dirty {
                    match validate_appearance_json(&editor) {
                        Ok(parsed) => {
                            candidate = parsed;
                            candidate_editor = pretty_appearance_json(&candidate);
                            candidate_editor_dirty = false;
                        }
                        Err(error) => {
                            local_error = Some(error.clone());
                            self.toast_error(error);
                            ok = false;
                        }
                    }
                }
                if ok {
                    // Form fields are already applied into `base`; if the raw
                    // editor was applied, validate the parsed object.
                    match validate_appearance_base(&candidate, has_stored_background) {
                        Ok(()) => {
                            base = candidate;
                            editor = candidate_editor;
                            editor_dirty = candidate_editor_dirty;
                            local_error = None;
                            let (p, m, panel, a, custom, bg) = appearance_form_from_base(&base);
                            preset = p;
                            material = m;
                            panel_material = panel;
                            accent = a;
                            custom_accent = custom;
                            background = bg;
                            dirty = true;
                            actions.push(AppearanceAction::Save);
                        }
                        Err(error) => {
                            local_error = Some(error.clone());
                            self.toast_error(error);
                        }
                    }
                }
            }
            if ui
                .button(tr(lang, "重新读取", "Reload"))
                .ghost()
                .icon(IconName::Refresh)
                .clicked()
            {
                if dirty || editor_dirty {
                    ui.open_dialog("confirm-appearance-reload");
                } else {
                    actions.push(AppearanceAction::Reload);
                }
            }
        });

        if let Some(error) = self.appearance_err.clone() {
            alert_error(
                ui,
                lang,
                "外观读取失败",
                "Appearance failed to load",
                &error,
            );
        }
        if let Some(error) = local_error.clone() {
            alert_error(
                ui,
                lang,
                "外观设置无效",
                "Invalid appearance setting",
                &error,
            );
        }

        ui.row()
            .w_fill()
            .items_center()
            .gap(14)
            .flex_wrap()
            .children(|ui| {
                status_text(
                    ui,
                    if dirty { Tone::Warning } else { Tone::Success },
                    if dirty {
                        tr(lang, "有未保存的更改", "Unsaved changes")
                    } else {
                        tr(lang, "已同步", "Synced")
                    },
                );
                if let Some(doc) = &document {
                    ui.text(format!("v{}", doc.version))
                        .text_sm()
                        .mono()
                        .muted();
                    if let Some(file) = &doc.background_file {
                        if !file.is_empty() {
                            ui.text(format!(
                                "{}: {}",
                                tr(lang, "背景文件", "Background file"),
                                truncate_chars(file, 32)
                            ))
                            .text_sm()
                            .mono()
                            .muted();
                        }
                    }
                }
            });

        // Live approximate preview of the draft appearance settings.
        let draft_visual = AppearanceVisual::from_value(
            &base,
            document
                .as_ref()
                .and_then(|doc| doc.background_sha256.as_deref()),
        );
        let preview_dark = draft_visual.effective_dark(self.dark);
        appearance_preview_card(ui, lang, &draft_visual, preview_dark);

        // Materials, accent and background selection.
        let preview_url = base
            .get("localBackgroundUrl")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let preview_path = base
            .get("localBackgroundPath")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let preview = if preview_url == original_url && preview_path == original_path {
            self.appearance_preview.clone()
        } else {
            appearance_preview_bitmap(&base)
        };
        let mut panel_opacity = appearance_panel_opacity(&base);
        let mut panel_blur = appearance_panel_blur(&base);
        let preset_options = select_options(&APPEARANCE_PRESET_OPTIONS, lang);
        let material_options = select_options(&APPEARANCE_MATERIAL_OPTIONS, lang);
        let panel_options = select_options(&APPEARANCE_PANEL_OPTIONS, lang);
        let accent_options = select_options(&APPEARANCE_ACCENT_OPTIONS, lang);
        let background_options = select_options(&APPEARANCE_BACKGROUND_OPTIONS, lang);
        let mut preset_value = if ALLOWED_PRESETS.contains(&preset.as_str()) {
            preset.clone()
        } else {
            "windows-mica".into()
        };
        if !ALLOWED_PRESETS.contains(&preset_value.as_str()) {
            preset_value = "windows-mica".into();
        }
        if !ALLOWED_MATERIALS.contains(&material.as_str()) {
            material = "mica".into();
        }
        if !ALLOWED_PANEL_MATERIALS.contains(&panel_material.as_str()) {
            panel_material = "blur".into();
        }
        if !ALLOWED_ACCENTS.contains(&accent.as_str()) {
            accent = "linkpilot".into();
        }
        if !ALLOWED_BACKGROUNDS.contains(&background.as_str()) {
            background = "system".into();
        }

        section_header(ui, tr(lang, "外观与材质", "Appearance & materials"), None);
        group_surface(ui, |ui| {
            let columns = appearance_material_columns(ui.available_width());
            let slider_span = if columns >= 6 { 2 } else { 1 };
            ui.grid_cols(columns).w_fill().gap(10).children(|ui| {
                ui.column().gap(4).children(|ui| {
                    field_label(ui, tr(lang, "预设", "Preset"));
                    if ui
                        .select(&mut preset_value, &preset_options)
                        .w_fill()
                        .changed()
                    {
                        preset = preset_value.clone();
                        if let Some((m, panel, bg)) = appearance_preset_fields(&preset) {
                            material = m.to_string();
                            panel_material = panel.to_string();
                            background = bg.to_string();
                        }
                        apply_form_edit(
                            &mut base,
                            &preset,
                            &material,
                            &panel_material,
                            &accent,
                            &custom_accent,
                            &background,
                            &mut editor,
                            editor_dirty,
                            &mut dirty,
                        );
                    }
                });
                ui.column().gap(4).children(|ui| {
                    field_label(ui, tr(lang, "窗口材质", "Window material"));
                    if ui
                        .select(&mut material, &material_options)
                        .w_fill()
                        .changed()
                    {
                        apply_form_edit(
                            &mut base,
                            &preset,
                            &material,
                            &panel_material,
                            &accent,
                            &custom_accent,
                            &background,
                            &mut editor,
                            editor_dirty,
                            &mut dirty,
                        );
                    }
                });
                ui.column().gap(4).children(|ui| {
                    field_label(ui, tr(lang, "面板材质", "Panel material"));
                    if ui
                        .select(&mut panel_material, &panel_options)
                        .w_fill()
                        .changed()
                    {
                        apply_form_edit(
                            &mut base,
                            &preset,
                            &material,
                            &panel_material,
                            &accent,
                            &custom_accent,
                            &background,
                            &mut editor,
                            editor_dirty,
                            &mut dirty,
                        );
                    }
                });
                ui.column().gap(4).children(|ui| {
                    field_label(ui, tr(lang, "强调色", "Accent color"));
                    if ui.select(&mut accent, &accent_options).w_fill().changed() {
                        apply_form_edit(
                            &mut base,
                            &preset,
                            &material,
                            &panel_material,
                            &accent,
                            &custom_accent,
                            &background,
                            &mut editor,
                            editor_dirty,
                            &mut dirty,
                        );
                    }
                });
                ui.column().col_span(2).gap(4).children(|ui| {
                    field_label(
                        ui,
                        tr(lang, "自定义强调色 (#RRGGBB)", "Custom accent (#RRGGBB)"),
                    );
                    if ui
                        .text_input(&mut custom_accent)
                        .placeholder("#1677D2")
                        .mono()
                        .clearable()
                        .w_fill()
                        .changed()
                    {
                        dirty = true;
                        apply_form_edit(
                            &mut base,
                            &preset,
                            &material,
                            &panel_material,
                            &accent,
                            &custom_accent,
                            &background,
                            &mut editor,
                            editor_dirty,
                            &mut dirty,
                        );
                    }
                    if accent == "custom" {
                        match validate_hex_color(&custom_accent) {
                            Ok(_) => {}
                            Err(error) => {
                                ui.text(excerpt(&error, 64))
                                    .text_sm()
                                    .muted()
                                    .tooltip(error);
                            }
                        }
                    }
                });
                ui.column().col_span(slider_span).gap(6).children(|ui| {
                    field_label(ui, tr(lang, "面板不透明度", "Panel opacity"));
                    let changed = ui
                        .slider(&mut panel_opacity, 0.0..=100.0)
                        .step(1.0)
                        .w_fill()
                        .changed();
                    ui.text(format!("{panel_opacity:.0}%"))
                        .text_sm()
                        .muted()
                        .tabular_nums(true);
                    if changed {
                        set_appearance_number(
                            &mut base,
                            "panelOpacity",
                            f64::from(panel_opacity.round()),
                            Some("surfaceOpacity"),
                        );
                        if !editor_dirty {
                            editor = pretty_appearance_json(&base);
                        }
                        dirty = true;
                    }
                });
                ui.column().col_span(slider_span).gap(6).children(|ui| {
                    field_label(ui, tr(lang, "面板模糊半径", "Panel blur radius"));
                    let changed = ui
                        .slider(&mut panel_blur, 0.0..=48.0)
                        .step(1.0)
                        .w_fill()
                        .changed();
                    ui.text(format!("{panel_blur:.0}px"))
                        .text_sm()
                        .muted()
                        .tabular_nums(true);
                    if changed {
                        set_appearance_number(
                            &mut base,
                            "panelBlur",
                            f64::from(panel_blur.round()),
                            Some("blurRadius"),
                        );
                        if !editor_dirty {
                            editor = pretty_appearance_json(&base);
                        }
                        dirty = true;
                    }
                });
                ui.column().col_span(slider_span).gap(4).children(|ui| {
                    field_label(ui, tr(lang, "背景来源", "Background source"));
                    if ui
                        .select(&mut background, &background_options)
                        .w_fill()
                        .changed()
                    {
                        apply_form_edit(
                            &mut base,
                            &preset,
                            &material,
                            &panel_material,
                            &accent,
                            &custom_accent,
                            &background,
                            &mut editor,
                            editor_dirty,
                            &mut dirty,
                        );
                    }
                });
            });
            if background == "local" {
                ui.row()
                    .w_fill()
                    .gap(10)
                    .items_end()
                    .flex_wrap()
                    .children(|ui| {
                        ui.column().gap(4).w(420.0).children(|ui| {
                            field_label(ui, tr(lang, "壁纸文件路径", "Wallpaper file path"));
                            ui.text_input(&mut wallpaper_path)
                                .placeholder("C:\\Users\\me\\Pictures\\wallpaper.png")
                                .mono()
                                .clearable()
                                .w_fill();
                        });
                        if ui
                            .button(tr(lang, "导入壁纸", "Import wallpaper"))
                            .primary()
                            .icon(IconName::Image)
                            .clicked()
                        {
                            let payload =
                                serde_json::to_string(&base).unwrap_or_else(|_| "{}".to_string());
                            actions.push(AppearanceAction::ImportWallpaper {
                                path: wallpaper_path.trim().to_string(),
                                payload,
                            });
                        }
                        if ui
                            .button(tr(lang, "清除壁纸", "Clear wallpaper"))
                            .ghost()
                            .icon(IconName::Eraser)
                            .clicked()
                        {
                            background = "system".into();
                            if let Some(map) = base.as_object_mut() {
                                map.remove("localBackgroundUrl");
                                map.remove("localBackgroundPath");
                                map.remove("localBackgroundMime");
                            }
                            apply_form_edit(
                                &mut base,
                                &preset,
                                &material,
                                &panel_material,
                                &accent,
                                &custom_accent,
                                &background,
                                &mut editor,
                                editor_dirty,
                                &mut dirty,
                            );
                        }
                    });
            }
            if background == "local" {
                ui.separator();
                if let Some(bitmap) = preview.clone() {
                    ui.image(&bitmap)
                        .alt(tr(lang, "本地壁纸预览", "Local wallpaper preview"))
                        .size(320, 180);
                } else {
                    let mime = background_mime(&preview_url);
                    let stored = document
                        .as_ref()
                        .and_then(|doc| doc.background_file.clone())
                        .unwrap_or_default();
                    ui.column()
                        .w(360.0)
                        .gap(4)
                        .children(|ui| {
                            ui.row().items_center().gap(6).children(|ui| {
                                ui.text(tr(lang, "壁纸预览占位", "Wallpaper preview placeholder"))
                                    .font_semibold();
                                info_tip(
                                    ui,
                                    tr(lang, "预览范围", "Preview scope"),
                                    tr(
                                        lang,
                                        "仅 PNG/BMP 可内联预览；其他格式由后端校验保存。",
                                        "Only PNG/BMP preview inline; other formats are validated and saved by the backend.",
                                    ),
                                );
                            });
                            ui.collapsible(tr(lang, "预览详情", "Preview details")).children(|ui| {
                                ui.text(format!("{}: {}", tr(lang, "图片类型", "MIME"), mime))
                                    .text_sm()
                                    .muted();
                                ui.text(format!(
                                    "{}: {}",
                                    tr(lang, "本地背景 URL", "Local background URL"),
                                    if preview_url.is_empty() {
                                        tr(lang, "（已保存的背景文件）", "(stored background file)")
                                    } else {
                                        "(data or stored reference)"
                                    }
                                ))
                                .text_sm()
                                .muted();
                                if !stored.is_empty() {
                                    ui.text(format!(
                                        "{}: {}",
                                        tr(lang, "已保存文件", "Stored file"),
                                        truncate_chars(&stored, 40)
                                    ))
                                    .text_sm()
                                    .muted();
                                }
                                ui.text(tr(
                                    lang,
                                    "PNG/BMP 在此处解码预览；JPEG/WebP 由后端校验并保存，但 CPU 渲染器暂不内置对应解码器。",
                                    "PNG/BMP decode into a preview here; JPEG/WebP are validated and saved by the backend but the CPU renderer does not bundle those codecs yet.",
                                ))
                                .text_sm()
                                .muted();
                            });
                        });
                }
            }
            let background_sha = document
                .as_ref()
                .and_then(|doc| doc.background_sha256.clone())
                .filter(|sha| !sha.is_empty());
            let stored_path = base
                .get("localBackgroundPath")
                .and_then(Value::as_str)
                .filter(|path| !path.is_empty())
                .map(str::to_string);
            if background_sha.is_some() || stored_path.is_some() {
                ui.collapsible(tr(lang, "壁纸详情", "Wallpaper details"))
                    .children(|ui| {
                        if let Some(sha) = background_sha {
                            kv_mono(
                                ui,
                                tr(lang, "背景 SHA-256", "Background SHA-256"),
                                truncate_chars(&sha, 64),
                            );
                        }
                        if let Some(path) = stored_path {
                            kv_mono(
                                ui,
                                tr(lang, "已存壁纸路径", "Stored wallpaper path"),
                                truncate_chars(&path, 72),
                            );
                        }
                    });
            }
        });

        // Native DWM / wallpaper diagnostics and manual acceptance note.
        section_header(
            ui,
            tr(
                lang,
                "DWM 材质与壁纸诊断",
                "DWM material & wallpaper diagnostics",
            ),
            None,
        );
        group_surface(ui, |ui| {
            let visual = AppearanceVisual::from_value(
                &base,
                document
                    .as_ref()
                    .and_then(|doc| doc.background_sha256.as_deref()),
            );
            let effective = dwm_report
                .as_ref()
                .map(|report| report.effective)
                .unwrap_or(visual.material);
            ui.row()
                .w_fill()
                .gap(14)
                .items_center()
                .flex_wrap()
                .children(|ui| {
                    meta_pair(
                        ui,
                        tr(lang, "材质", "Material"),
                        &format!("{} → {}", visual.material.as_str(), effective.as_str()),
                    );
                    meta_pair(
                        ui,
                        tr(lang, "面板", "Panel"),
                        visual.panel_material.as_str(),
                    );
                    meta_pair(
                        ui,
                        tr(lang, "不透明度", "Opacity"),
                        &format!("{:.0}%", visual.panel_opacity * 100.0),
                    );
                    meta_pair(
                        ui,
                        tr(lang, "模糊", "Blur"),
                        &format!("{:.0}px", visual.panel_blur),
                    );
                    meta_pair(
                        ui,
                        tr(lang, "背景", "Background"),
                        visual.background_source.as_str(),
                    );
                });
            if matches!(effective, WindowMaterial::Opaque)
                && matches!(visual.material.as_str(), "mica" | "mica-alt" | "acrylic")
            {
                notice(
                    ui,
                    Tone::Warning,
                    Some(tr(lang, "DWM 回退", "DWM fallback")),
                    tr(
                        lang,
                        "当前系统不支持请求的材质或调用失败，已回退为纯色窗口。",
                        "The requested material is unsupported or failed; the window fell back to opaque.",
                    ),
                );
            }
            if let Some(message) = &background_notice {
                notice_auto(
                    ui,
                    lang,
                    Tone::Warning,
                    Some(tr(lang, "壁纸渲染提示", "Wallpaper rendering notice")),
                    message,
                );
            }
            ui.collapsible(tr(
                lang,
                "材质与壁纸诊断详情",
                "Material & wallpaper diagnostics",
            ))
            .children(|ui| {
                if let Some(report) = &dwm_report {
                    ui.text(format!("DWM: {}", report.summary()))
                        .text_sm()
                        .font_semibold();
                    for line in report.lines() {
                        ui.text(line).text_sm().mono().muted().selectable();
                    }
                } else {
                    ui.text(tr(
                        lang,
                        "DWM 尚未应用到窗口。",
                        "DWM has not been applied to the window yet.",
                    ))
                    .text_sm()
                    .muted();
                }
                ui.text(tr(
                    lang,
                    "DWM 材质/壁纸的实际视觉效果待本地桌面目视验收；RDP/远程会话可能不合成 Mica/Acrylic，属预期现象。",
                    "Visual acceptance of DWM materials and wallpaper is pending on a local desktop; RDP/remote sessions may not composite Mica/Acrylic, which is expected.",
                ))
                .text_sm()
                .muted();
            });
        });

        // Raw JSON editor preserving unknown keys.
        group_surface(ui, |ui| {
            ui.row()
                .w_fill()
                .items_center()
                .gap(8)
                .flex_wrap()
                .children(|ui| {
                    ui.heading(tr(lang, "高级 JSON", "Advanced JSON"));
                    info_tip(
                        ui,
                        tr(lang, "JSON 说明", "JSON details"),
                        tr(
                            lang,
                            "直接编辑完整外观对象；未知字段会原样保留。",
                            "Edit the full appearance object; unknown keys are preserved as-is.",
                        ),
                    );
                });
            if ui
                .textarea(&mut editor)
                .mono()
                .multiline(12)
                .w_fill()
                .changed()
            {
                editor_dirty = true;
                dirty = true;
            }
            action_row_end(ui, |ui| {
                if ui
                    .button(tr(lang, "应用 JSON", "Apply JSON"))
                    .primary()
                    .icon(IconName::Check)
                    .clicked()
                {
                    match validate_appearance_json(&editor) {
                        Ok(parsed) => {
                            match validate_appearance_base(&parsed, has_stored_background) {
                                Ok(()) => {
                                    base = parsed;
                                    editor = pretty_appearance_json(&base);
                                    editor_dirty = false;
                                    let (p, m, panel, a, custom, bg) =
                                        appearance_form_from_base(&base);
                                    preset = p;
                                    material = m;
                                    panel_material = panel;
                                    accent = a;
                                    custom_accent = custom;
                                    background = bg;
                                    dirty = true;
                                    local_error = None;
                                }
                                Err(error) => {
                                    local_error = Some(error.clone());
                                    self.toast_error(error);
                                }
                            }
                        }
                        Err(error) => {
                            local_error = Some(error.clone());
                            self.toast_error(error);
                        }
                    }
                }
                if ui
                    .button(tr(lang, "从表单重建 JSON", "Rebuild JSON from form"))
                    .icon(IconName::RotateCcw)
                    .clicked()
                {
                    base = apply_appearance_form_to_base(
                        &base,
                        &preset,
                        &material,
                        &panel_material,
                        &accent,
                        &custom_accent,
                        &background,
                    );
                    editor = pretty_appearance_json(&base);
                    editor_dirty = false;
                    local_error = None;
                }
                if editor_dirty {
                    status_text(
                        ui,
                        Tone::Warning,
                        tr(lang, "JSON 已修改，尚未应用", "JSON edited, not applied"),
                    );
                }
            });
        });

        if ui
            .alert_dialog(
                "confirm-appearance-reload",
                tr(lang, "重新读取外观设置？", "Reload appearance settings?"),
            )
            .description(tr(
                lang,
                "未保存的材质、壁纸与 JSON 修改会被已保存的外观设置覆盖。",
                "Unsaved material, wallpaper and JSON edits are replaced by the saved appearance settings.",
            ))
            .confirm(tr(lang, "重新读取", "Reload"))
            .cancel(tr(lang, "取消", "Cancel"))
            .danger()
            .confirmed()
        {
            actions.push(AppearanceAction::Reload);
        }

        let new_url = base
            .get("localBackgroundUrl")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let new_path = base
            .get("localBackgroundPath")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        self.appearance_base = base;
        self.appearance_preset = preset;
        self.appearance_material = material;
        self.appearance_panel_material = panel_material;
        self.appearance_accent = accent;
        self.appearance_custom_accent = custom_accent;
        self.appearance_background = background;
        self.appearance_editor = editor;
        self.appearance_editor_dirty = editor_dirty;
        self.appearance_dirty = dirty;
        self.appearance_local_error = local_error;
        self.appearance_wallpaper_path = wallpaper_path;
        if new_url != original_url || new_path != original_path {
            self.appearance_preview = appearance_preview_bitmap(&self.appearance_base);
        }

        for action in actions {
            match action {
                AppearanceAction::Reload => {
                    self.appearance_editor_dirty = false;
                    self.appearance_dirty = false;
                    self.appearance_local_error = None;
                    self.start_load(LoadKind::Appearance);
                }
                AppearanceAction::Save => self.begin_appearance_save(),
                AppearanceAction::ImportWallpaper { path, payload } => match validate_path(&path) {
                    Ok(()) => {
                        self.appearance_local_error = None;
                        self.appearance_wallpaper_path.clear();
                        self.start_op(OpTag::AppearanceImportWallpaper {
                            path,
                            payload: Some(payload),
                        });
                    }
                    Err(error) => {
                        self.appearance_local_error = Some(error.clone());
                        self.toast_error(error);
                    }
                },
            }
        }
    }
}

fn actions_changed_marker() {}

// ---------------------------------------------------------------------------
// About & updates page
// ---------------------------------------------------------------------------

enum AboutAction {
    OpenUrl(String),
    OpenContainingDirectory(String),
    Check,
    Download(Value),
    LaunchInstaller(String),
}

impl UiApp {
    pub(crate) fn page_about(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let page = self.page;
        let mut actions: Vec<AboutAction> = Vec::new();
        let downloading = self
            .update_progress
            .as_ref()
            .map(|progress| progress.state == "downloading")
            .unwrap_or(false);
        page_header_with(
            ui,
            lang,
            page,
            tr(lang, "产品信息与更新", "Product info and updates"),
            |ui| {
                let check_clicked = if downloading {
                    ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                        ui.button(tr(lang, "检查更新", "Check for updates"))
                            .primary()
                            .icon(IconName::Refresh)
                            .disabled(true)
                            .clicked()
                    })
                } else {
                    ui.button(tr(lang, "检查更新", "Check for updates"))
                        .primary()
                        .icon(IconName::Refresh)
                        .clicked()
                };
                if check_clicked {
                    actions.push(AboutAction::Check);
                }
            },
        );
        let about = self.about.clone();
        let about_err = self.about_err.clone();
        let update_result = self.update_result.clone();
        let update_release_raw = self.update_release_raw.clone();
        let update_err = self.update_err.clone();
        let progress = self.update_progress.clone();
        let downloaded_path = self.update_downloaded_path.clone();

        if let Some(error) = about_err.clone() {
            alert_error(ui, lang, "产品信息读取失败", "Product info failed", &error);
        }

        group_surface(ui, |ui| {
            ui.heading(tr(lang, "LinkPilot", "LinkPilot"));
            ui.text(tr(
                lang,
                "多网卡聚合与分流桌面客户端",
                "Multi-adapter aggregation and routing desktop client",
            ))
            .text_sm()
            .muted();
            ui.separator();
            match &about {
                Some(about) => {
                    kv(ui, tr(lang, "名称", "Name"), about.name.clone());
                    kv(ui, tr(lang, "版本", "Version"), about.version.clone());
                    kv_mono(
                        ui,
                        tr(lang, "后端版本", "Backend version"),
                        about.backend_version.clone(),
                    );
                    kv(
                        ui,
                        tr(lang, "协议版本", "Protocol version"),
                        format!("v{}", about.protocol_version),
                    );
                    kv(ui, tr(lang, "许可证", "License"), about.license.clone());
                    ui.separator();
                    ui.column().w_fill().gap(4).children(|ui| {
                        ui.row()
                            .w_fill()
                            .gap(8)
                            .items_center()
                            .flex_wrap()
                            .children(|ui| {
                                for (label, url) in [
                                    (tr(lang, "官网", "Website"), about.website.clone()),
                                    (tr(lang, "代码仓库", "Repository"), about.repository.clone()),
                                    (tr(lang, "发布页面", "Releases"), about.releases.clone()),
                                ] {
                                    let link_clicked = if url.is_empty() {
                                        ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                                            ui.button(label)
                                                .outline()
                                                .icon(IconName::ArrowUpRight)
                                                .disabled(true)
                                                .clicked()
                                        })
                                    } else {
                                        ui.button(label)
                                            .outline()
                                            .icon(IconName::ArrowUpRight)
                                            .clicked()
                                    };
                                    if link_clicked {
                                        actions.push(AboutAction::OpenUrl(url.clone()));
                                    }
                                }
                            });
                        let qr_links: Vec<(&str, String)> = [
                            (tr(lang, "官方网站", "Website"), about.website.clone()),
                            (
                                tr(lang, "最新发布", "Latest release"),
                                about.releases.clone(),
                            ),
                        ]
                        .into_iter()
                        .filter(|(_, url)| !url.is_empty() && validate_url(url).is_ok())
                        .collect();
                        if !qr_links.is_empty() {
                            ui.separator();
                            let text_width = about_qr_text_width(ui.available_width());
                            for (index, (label, url)) in qr_links.iter().enumerate() {
                                if index > 0 {
                                    ui.separator();
                                }
                                ui.row()
                                    .w_fill()
                                    .gap(ABOUT_QR_GAP)
                                    .items_center()
                                    .py(8)
                                    .children(|ui| {
                                        ui.column()
                                            .w_fill()
                                            .min_w(0.0)
                                            .max_w(text_width)
                                            .gap(4)
                                            .children(|ui| {
                                                field_label(ui, label);
                                                ui.text(url.clone())
                                                    .text_sm()
                                                    .mono()
                                                    .selectable()
                                                    .w_fill()
                                                    .truncate()
                                                    .tooltip(url.clone());
                                            });
                                        ui.column().w(ABOUT_QR_SIZE).items_center().children(
                                            |ui| match crate::markdown::draw_qr(
                                                ui,
                                                url,
                                                ABOUT_QR_SIZE,
                                            ) {
                                                Ok(_summary) => {}
                                                Err(error) => {
                                                    ui.text(excerpt(&error, 64))
                                                        .text_sm()
                                                        .muted()
                                                        .tooltip(error);
                                                }
                                            },
                                        );
                                    });
                            }
                        }
                    });
                }
                None => {
                    if about_err.is_none() {
                        loading_row(ui, lang);
                    }
                }
            }
        });

        group_surface(ui, |ui| {
            let downloading = progress
                .as_ref()
                .map(|progress| progress.state == "downloading")
                .unwrap_or(false);
            ui.row()
                .w_fill()
                .items_center()
                .gap(8)
                .flex_wrap()
                .children(|ui| {
                    ui.heading(tr(lang, "更新", "Updates"));
                    if let Some(result) = &update_result {
                        status_text(
                            ui,
                            if result.available {
                                Tone::Success
                            } else {
                                Tone::Neutral
                            },
                            if result.available {
                                tr(lang, "有可用更新", "Update available")
                            } else {
                                tr(lang, "已是最新", "Up to date")
                            },
                        );
                        ui.text(format!(
                            "{}: {} → {}",
                            tr(lang, "当前版本", "Current"),
                            result.current_version,
                            result.release.tag_name
                        ))
                        .text_sm()
                        .mono()
                        .muted();
                    }
                });
            if let Some(error) = update_err.clone() {
                alert_error(ui, lang, "更新检查失败", "Update check failed", &error);
            }
            ui.row().w_fill().items_center().gap(8).flex_wrap().children(|ui| {
                status_text(
                    ui,
                    Tone::Accent,
                    tr(lang, "CPUI 独立更新通道", "CPUI update channel"),
                );
                info_tip(
                    ui,
                    tr(lang, "更新通道说明", "Update channel details"),
                    tr(
                        lang,
                        "仅检查 linkpilot-cpui-update-channel，并只下载 LinkPilot-CPUI-Setup-<版本>.exe 与 SHA-256 校验值。",
                        "Checks only linkpilot-cpui-update-channel and downloads only LinkPilot-CPUI-Setup-<version>.exe with its SHA-256 digest.",
                    ),
                );
            });
            if let Some(result) = &update_result {
                let release = &result.release;
                let can_download = result.available
                    && update_release_raw.is_some()
                    && !downloading
                    && !release.tag_name.trim().is_empty();
                ui.row()
                    .w_fill()
                    .gap(8)
                    .items_center()
                    .flex_wrap()
                    .children(|ui| {
                        let download_clicked = if can_download {
                            ui.button(tr(lang, "下载 CPUI 安装包", "Download CPUI installer"))
                                .primary()
                                .icon(IconName::Download)
                                .clicked()
                        } else {
                            ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                                ui.button(tr(lang, "下载 CPUI 安装包", "Download CPUI installer"))
                                    .primary()
                                    .icon(IconName::Download)
                                    .disabled(true)
                                    .clicked()
                            })
                        };
                        if download_clicked {
                            if let Some(raw) = update_release_raw.clone() {
                                actions.push(AboutAction::Download(raw));
                            }
                        }
                        if !release.page_url.is_empty()
                            && ui
                                .button(tr(lang, "打开发布页面", "Open release page"))
                                .outline()
                                .icon(IconName::ArrowUpRight)
                                .clicked()
                        {
                            actions.push(AboutAction::OpenUrl(release.page_url.clone()));
                        }
                        if !release.installer_name.is_empty() {
                            meta_pair(ui, tr(lang, "安装包", "Installer"), &release.installer_name);
                        }
                        if release.installer_size > 0 {
                            meta_pair(
                                ui,
                                tr(lang, "大小", "Size"),
                                &format_bytes(release.installer_size),
                            );
                        }
                    });
                if !release.installer_digest.is_empty() {
                    kv_mono(
                        ui,
                        tr(lang, "安装包 SHA-256", "Installer SHA-256"),
                        truncate_chars(&release.installer_digest, 64),
                    );
                }
                if !release.tag_name.is_empty() || !release.name.is_empty() {
                    kv(
                        ui,
                        tr(lang, "发布", "Release"),
                        if release.name.is_empty() {
                            release.tag_name.clone()
                        } else {
                            format!("{} ({})", release.name, release.tag_name)
                        },
                    );
                }
                if !release.notes.trim().is_empty() {
                    ui.separator();
                    ui.collapsible(tr(lang, "更新说明", "Release notes"))
                        .children(|ui| {
                            ui.column().w_fill().gap(6).children(|ui| {
                                crate::markdown::render_markdown(ui, &release.notes);
                            });
                        });
                }
            } else if update_err.is_none() {
                ui.text(tr(
                    lang,
                    "点击“检查更新”获取最新版本。",
                    "Choose Check for updates to fetch the latest version.",
                ))
                .text_sm()
                .muted()
                .tooltip(tr(
                    lang,
                    "点击“检查更新”从 CPUI 独立更新渠道读取最新版本与 LinkPilot-CPUI-Setup-<版本>.exe 安装包，不会下载 Wails 安装包。",
                    "Choose Check for updates to query the CPUI channel for the latest version and LinkPilot-CPUI-Setup-<version>.exe installer. Wails installers are never downloaded.",
                ));
            }
            if let Some(progress) = &progress {
                if !progress.state.is_empty() && progress.state != "idle" {
                    ui.separator();
                    ui.row()
                        .w_fill()
                        .gap(8)
                        .items_center()
                        .flex_wrap()
                        .children(|ui| {
                            status_text(
                                ui,
                                match progress.state.as_str() {
                                    "completed" | "done" => Tone::Success,
                                    "error" | "failed" => Tone::Danger,
                                    _ => Tone::Warning,
                                },
                                &progress.state,
                            );
                            if progress.total > 0 {
                                ui.text(format!(
                                    "{:>} / {}",
                                    format_bytes(progress.downloaded),
                                    format_bytes(progress.total)
                                ))
                                .text_sm()
                                .muted();
                            }
                            if !progress.message.is_empty() {
                                ui.text(excerpt(&progress.message, SUMMARY_MAX_CHARS))
                                    .text_sm()
                                    .muted()
                                    .tooltip(progress.message.clone());
                            }
                            if progress.state == "downloading" || progress.state == "verifying" {
                                status_text(
                                    ui,
                                    Tone::Neutral,
                                    tr(lang, "CPUI 安装包", "CPUI installer"),
                                );
                            }
                        });
                    if progress.total > 0 {
                        let fraction = (progress.downloaded.max(0) as f64 / progress.total as f64)
                            .clamp(0.0, 1.0);
                        ui.progress(fraction);
                    } else if progress.state != "completed" && progress.state != "failed" {
                        ui.progress(None);
                    }
                }
            }
            if let Some(path) = &downloaded_path {
                ui.separator();
                kv_mono(
                    ui,
                    tr(lang, "已下载安装包", "Downloaded installer"),
                    path.clone(),
                );
                ui.row()
                    .w_fill()
                    .gap(8)
                    .items_center()
                    .flex_wrap()
                    .children(|ui| {
                        if ui
                            .button(tr(lang, "打开所在文件夹", "Open containing folder"))
                            .icon(IconName::FolderOpen)
                            .clicked()
                        {
                            actions.push(AboutAction::OpenContainingDirectory(path.clone()));
                        }
                        if ui.with_theme(danger_button_theme(&ui.theme()), |ui| {
                            ui.button(tr(lang, "运行 CPUI 安装程序", "Run CPUI installer"))
                                .danger()
                                .icon(IconName::Play)
                                .clicked()
                        }) {
                            ui.open_dialog("confirm-updater-install");
                        }
                    });
            }
            if ui
                .alert_dialog(
                    "confirm-updater-install",
                    tr(
                        lang,
                        "运行 CPUI 安装程序并退出 LinkPilot？",
                        "Run CPUI installer and quit LinkPilot?",
                    ),
                )
                .description(if let Some(path) = &downloaded_path {
                    format!(
                        "{}: {}。{}",
                        tr(lang, "CPUI 安装包", "CPUI installer"),
                        path,
                        tr(
                            lang,
                            "LinkPilot 会先退出，验证过的 CPUI 安装程序随后启动；不会安装 Wails 版本。",
                            "LinkPilot quits first and the verified CPUI installer starts afterwards; no Wails installer is used."
                        )
                    )
                } else {
                    tr(lang, "尚未下载 CPUI 安装包。", "No CPUI installer has been downloaded yet.").to_string()
                })
                .confirm(tr(lang, "运行", "Run"))
                .cancel(tr(lang, "取消", "Cancel"))
                .danger()
                .confirmed()
            {
                if let Some(path) = downloaded_path.clone() {
                    actions.push(AboutAction::LaunchInstaller(path));
                }
            }
        });

        for action in actions {
            match action {
                AboutAction::OpenUrl(url) => match validate_url(&url) {
                    Ok(()) => self.start_op(OpTag::HostOpenUrl { url }),
                    Err(error) => self.toast_error(error),
                },
                AboutAction::OpenContainingDirectory(path) => {
                    let dir = Path::new(&path)
                        .parent()
                        .map(|path| path.to_string_lossy().to_string())
                        .unwrap_or_default();
                    match validate_directory_path(&dir) {
                        Ok(()) => self.start_op(OpTag::HostOpenDirectory { path: dir }),
                        Err(error) => self.toast_error(error),
                    }
                }
                AboutAction::Check => self.start_op(OpTag::UpdaterCheck),
                AboutAction::Download(release) => {
                    self.start_op(OpTag::UpdaterDownload { release });
                }
                AboutAction::LaunchInstaller(path) => match validate_path(&path) {
                    Ok(()) => {
                        self.start_op(OpTag::UpdaterLaunchInstaller { path });
                    }
                    Err(error) => self.toast_error(error),
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn valid_settings() -> AppSettings {
        AppSettings {
            default_outbound: "aggregation".into(),
            mode: "tun".into(),
            language: "zh".into(),
            update_channel: Some("stable".into()),
            socks_port: 10800,
            http_port: 10801,
            tun_stack: "system".into(),
            dns_server: "1.1.1.1".into(),
            dns_policy: "auto".into(),
            dns_egress_mode: "auto".into(),
            autostart: true,
            auto_start_engine: true,
            ..Default::default()
        }
    }

    #[test]
    fn settings_validator_accepts_baseline_and_rejects_bad_basics() {
        assert!(validate_settings_draft(&valid_settings()).is_ok());

        let mut outbound_empty = valid_settings();
        outbound_empty.default_outbound.clear();
        assert!(validate_settings_draft(&outbound_empty).is_ok());

        let mut bad_outbound = valid_settings();
        bad_outbound.default_outbound = "not-an-outbound".into();
        assert!(validate_settings_draft(&bad_outbound).is_err());
        bad_outbound.default_outbound = "nic_usb".into();
        assert!(validate_settings_draft(&bad_outbound).is_ok());
        bad_outbound.default_outbound = format!("nic_{}", "a".repeat(260));
        assert!(validate_settings_draft(&bad_outbound).is_err());
        bad_outbound.default_outbound = "di\nrect".into();
        assert!(validate_settings_draft(&bad_outbound).is_err());

        let mut bad_ports = valid_settings();
        bad_ports.socks_port = 0;
        assert!(validate_settings_draft(&bad_ports).is_err());
        bad_ports = valid_settings();
        bad_ports.http_port = 65535;
        assert!(validate_settings_draft(&bad_ports).is_err());
        bad_ports = valid_settings();
        bad_ports.http_port = bad_ports.socks_port;
        assert!(validate_settings_draft(&bad_ports).is_err());

        let mut bad_stack = valid_settings();
        bad_stack.tun_stack = "".into();
        assert!(validate_settings_draft(&bad_stack).is_ok());
        bad_stack.tun_stack = "bogus".into();
        assert!(validate_settings_draft(&bad_stack).is_err());

        let mut bad_lang = valid_settings();
        bad_lang.language = "fr".into();
        assert!(validate_settings_draft(&bad_lang).is_err());

        let mut bad_channel = valid_settings();
        bad_channel.update_channel = Some("beta".into());
        assert!(validate_settings_draft(&bad_channel).is_err());
        bad_channel.update_channel = Some("".into());
        assert!(validate_settings_draft(&bad_channel).is_ok());
        bad_channel.update_channel = None;
        assert!(validate_settings_draft(&bad_channel).is_ok());

        let mut bad_engine = valid_settings();
        bad_engine.autostart = false;
        bad_engine.auto_start_engine = true;
        assert!(validate_settings_draft(&bad_engine).is_err());
        bad_engine.auto_start_engine = false;
        assert!(validate_settings_draft(&bad_engine).is_ok());
    }

    #[test]
    fn settings_validator_checks_dns_lists() {
        let mut dns = valid_settings();
        dns.dns_server = "not-an-ip".into();
        assert!(validate_settings_draft(&dns).is_err());
        dns.dns_servers = Some(vec!["1.1.1.1".into(), "2001:4860:4860::8888".into()]);
        assert!(validate_settings_draft(&dns).is_ok());
        dns.dns_servers = Some(vec!["0.0.0.0".into()]);
        assert!(validate_settings_draft(&dns).is_err());
        dns.dns_servers = Some(vec!["224.0.0.1".into()]);
        assert!(validate_settings_draft(&dns).is_err());
        dns.dns_servers = Some(vec!["169.254.1.1".into()]);
        assert!(validate_settings_draft(&dns).is_err());
        dns.dns_servers = Some(vec!["fe80::1".into()]);
        assert!(validate_settings_draft(&dns).is_err());
        dns.dns_servers = Some(vec!["127.0.0.1".into(), "::1".into()]);
        assert!(validate_settings_draft(&dns).is_ok());
        dns.dns_servers = Some(Vec::new());
        assert!(validate_settings_draft(&dns).is_err());
        dns.dns_servers = Some(
            (0..17)
                .map(|index| format!("10.0.0.{}", index + 1))
                .collect(),
        );
        assert!(validate_settings_draft(&dns).is_err());

        let mut doh = valid_settings();
        doh.doh_servers = Some(vec![
            "https://dns.google/dns-query".into(),
            "https://1.1.1.1/dns-query".into(),
            "https://[2606:4700:4700::1111]/dns-query".into(),
        ]);
        assert!(validate_settings_draft(&doh).is_ok());
        for bad in [
            "http://dns.google/dns-query",
            "https://user@dns.google/dns-query",
            "https://dns.google/dns-query#frag",
            "https://dns.google:0/dns-query",
            "https://dns.google:70000/dns-query",
            "https://169.254.1.1/dns-query",
            "https://-bad.example/dns-query",
            "https://",
        ] {
            doh.doh_servers = Some(vec![bad.into()]);
            assert!(
                validate_settings_draft(&doh).is_err(),
                "expected reject: {bad}"
            );
        }

        let mut dot = valid_settings();
        dot.dot_servers = Some(vec!["tls://dns.google".into(), "tls://1.1.1.1:853".into()]);
        assert!(validate_settings_draft(&dot).is_ok());
        for bad in [
            "https://dns.google",
            "tls://user@dns.google",
            "tls://dns.google/",
            "tls://dns.google?x=1",
            "tls://dns.google#frag",
            "tls://dns.google:0",
            "tls://123.456",
            "tls://",
        ] {
            dot.dot_servers = Some(vec![bad.into()]);
            assert!(
                validate_settings_draft(&dot).is_err(),
                "expected reject: {bad}"
            );
        }

        let mut custom = valid_settings();
        custom.dns_policy = "custom".into();
        assert!(validate_settings_draft(&custom).is_err());
        custom.doh_servers = Some(vec!["https://dns.google/dns-query".into()]);
        assert!(validate_settings_draft(&custom).is_ok());

        let mut dot_policy = valid_settings();
        dot_policy.dns_policy = "dot".into();
        assert!(validate_settings_draft(&dot_policy).is_err());
        dot_policy.dot_servers = Some(vec!["tls://dns.google".into()]);
        assert!(validate_settings_draft(&dot_policy).is_ok());

        let mut bad_policy = valid_settings();
        bad_policy.dns_policy = "unknown".into();
        assert!(validate_settings_draft(&bad_policy).is_err());
    }

    #[test]
    fn settings_validator_checks_dns_egress() {
        let mut egress = valid_settings();
        egress.dns_egress_mode = "adapter".into();
        assert!(validate_settings_draft(&egress).is_err());
        egress.dns_adapter_id = Some("  nic_ethernet ".into());
        assert!(validate_settings_draft(&egress).is_ok());
        egress.dns_adapter_id = Some(format!("a{}", "b".repeat(256)));
        assert!(validate_settings_draft(&egress).is_err());
        egress.dns_adapter_id = Some("nic\0bad".into());
        assert!(validate_settings_draft(&egress).is_err());
        egress.dns_egress_mode = "system".into();
        assert!(validate_settings_draft(&egress).is_err());
        egress.dns_adapter_id = None;
        assert!(validate_settings_draft(&egress).is_ok());
        egress.dns_egress_mode = "bogus".into();
        assert!(validate_settings_draft(&egress).is_err());
    }

    #[test]
    fn settings_validator_checks_dns_mode_and_domain_rules() {
        let mut settings = valid_settings();
        assert!(validate_settings_draft(&settings).is_ok());
        settings.dns_mode = "redir-host".into();
        assert!(validate_settings_draft(&settings).is_ok());
        settings.dns_mode = "bogus".into();
        assert!(validate_settings_draft(&settings).is_err());
        settings.dns_mode = "fakeip".into();

        let raw = vec![
            DnsDomainRule {
                domain: "example.com".into(),
                server: "1.1.1.1".into(),
            },
            DnsDomainRule {
                domain: " cn ".into(),
                server: "223.5.5.5".into(),
            },
            DnsDomainRule {
                domain: "sub.example.com".into(),
                server: "tls://1.1.1.1".into(),
            },
            DnsDomainRule {
                domain: "EXAMPLE.com.".into(),
                server: "8.8.8.8".into(),
            },
            DnsDomainRule {
                domain: "*.example.com".into(),
                server: "https://1.1.1.1".into(),
            },
            DnsDomainRule {
                domain: "dot.example.com".into(),
                server: "tcp://[2606:4700:4700::1111]:5353".into(),
            },
        ];
        let normalized = normalize_dns_domain_rules(&raw).expect("valid rules");
        let domains: Vec<&str> = normalized.iter().map(|r| r.domain.as_str()).collect();
        assert_eq!(
            domains,
            vec![
                "sub.example.com",
                "dot.example.com",
                "example.com",
                "*.example.com",
                "*.cn"
            ]
        );
        assert_eq!(normalized[2].server, "8.8.8.8");
        assert_eq!(normalized[0].server, "tls://1.1.1.1");
        assert_eq!(normalized[3].server, "https://1.1.1.1/dns-query");
        assert_eq!(normalized[1].server, "tcp://[2606:4700:4700::1111]:5353");

        for (domain, server) in [
            ("", "1.1.1.1"),
            ("*example.com", "1.1.1.1"),
            ("a.*.example.com", "1.1.1.1"),
            ("2606:4700:4700::1111", "1.1.1.1"),
            ("bad/domain", "1.1.1.1"),
            ("example.com", ""),
            ("example.com", "tls://dns.google"),
            ("example.com", "0.0.0.0"),
            ("example.com", "1.1.1.1:99999"),
            ("example.com", "https://1.1.1.1:bad/dns-query"),
            ("example.com", "tls://1.1.1.1/path"),
            ("example.com", "ftp://1.1.1.1"),
        ] {
            let rules = vec![DnsDomainRule {
                domain: domain.into(),
                server: server.into(),
            }];
            assert!(
                normalize_dns_domain_rules(&rules).is_err(),
                "{domain} -> {server} should be rejected"
            );
        }
        for (input, expected) in [
            ("1.1.1.1", "1.1.1.1"),
            ("1.1.1.1:53", "1.1.1.1"),
            ("1.1.1.1:5353", "1.1.1.1:5353"),
            ("[2606:4700:4700::1111]", "2606:4700:4700::1111"),
            ("tcp://1.1.1.1:53", "tcp://1.1.1.1"),
            ("tls://1.1.1.1:853", "tls://1.1.1.1"),
            ("https://1.1.1.1:443/dns-query", "https://1.1.1.1/dns-query"),
            ("https://1.1.1.1/query?x=1", "https://1.1.1.1/query?x=1"),
            ("udp://1.1.1.1", "1.1.1.1"),
        ] {
            assert_eq!(
                parse_dns_domain_rule_server(input).unwrap(),
                expected,
                "{input}"
            );
        }

        let mut too_many: Vec<DnsDomainRule> = (0..MAX_DNS_DOMAIN_RULES)
            .map(|i| DnsDomainRule {
                domain: "d".to_string() + &i.to_string() + ".example.com",
                server: "1.1.1.1".into(),
            })
            .collect();
        assert!(normalize_dns_domain_rules(&too_many).is_ok());
        too_many.push(DnsDomainRule {
            domain: "extra.example.com".into(),
            server: "1.1.1.1".into(),
        });
        assert!(normalize_dns_domain_rules(&too_many).is_err());
        settings.dns_domain_rules = normalized;
        assert!(validate_settings_draft(&settings).is_ok());
        settings.dns_domain_rules = vec![DnsDomainRule {
            domain: "bad/domain".into(),
            server: "1.1.1.1".into(),
        }];
        assert!(validate_settings_draft(&settings).is_err());

        let mut wrong_mode = valid_settings();
        wrong_mode.dns_mode = "bogus".into();
        assert!(crate::settings_dirty_fields(&valid_settings(), &wrong_mode).contains(&"dns_mode"));
        let mut with_rules = valid_settings();
        with_rules.dns_domain_rules = vec![DnsDomainRule {
            domain: "example.com".into(),
            server: "1.1.1.1:53".into(),
        }];
        let mut base_rules = valid_settings();
        base_rules.dns_domain_rules = vec![DnsDomainRule {
            domain: "example.com".into(),
            server: "1.1.1.1".into(),
        }];
        assert!(crate::settings_dirty_fields(&base_rules, &with_rules).is_empty());
        with_rules.dns_domain_rules[0].server = "8.8.8.8".into();
        assert!(
            crate::settings_dirty_fields(&base_rules, &with_rules).contains(&"dns_domain_rules")
        );
        let mut merged = valid_settings();
        crate::copy_settings_field(&mut merged, &wrong_mode, "dns_mode");
        assert_eq!(merged.dns_mode, "bogus");
        let mut merged_rules = valid_settings();
        crate::copy_settings_field(&mut merged_rules, &with_rules, "dns_domain_rules");
        assert_eq!(merged_rules.dns_domain_rules[0].server, "8.8.8.8");
    }

    #[test]
    fn dns_cache_clear_result_formatting() {
        use crate::models::DNSCacheClearResult;
        let pending = DNSCacheClearResult {
            memory_cleared: 3,
            persistent_cleared: false,
            persistent_pending: true,
            tun_running: true,
        };
        assert_eq!(
            format_dns_cache_clear_result(Lang::Zh, &pending),
            "内存缓存已清除；持久缓存将在停止 TUN 后清理"
        );
        assert_eq!(
            format_dns_cache_clear_result(Lang::En, &pending),
            "Memory cache cleared; persistent cache will be removed after TUN stops"
        );
        let cleared = DNSCacheClearResult {
            memory_cleared: 5,
            persistent_cleared: true,
            persistent_pending: false,
            tun_running: false,
        };
        assert_eq!(
            format_dns_cache_clear_result(Lang::Zh, &cleared),
            "已清除 5 条内存缓存，持久缓存已清理"
        );
        assert_eq!(
            format_dns_cache_clear_result(Lang::En, &cleared),
            "Cleared 5 memory entries; persistent cache deleted"
        );
        let memory_only = DNSCacheClearResult {
            memory_cleared: 2,
            persistent_cleared: false,
            persistent_pending: false,
            tun_running: false,
        };
        assert_eq!(
            format_dns_cache_clear_result(Lang::Zh, &memory_only),
            "已清除 2 条内存缓存"
        );
        assert_eq!(
            format_dns_cache_clear_result(Lang::En, &memory_only),
            "Cleared 2 memory cache entries"
        );
    }

    #[test]
    fn appearance_hex_color_and_presets() {
        assert_eq!(validate_hex_color("#1677d2").unwrap(), "#1677D2");
        assert!(validate_hex_color("1677D2").is_err());
        assert!(validate_hex_color("#12345").is_err());
        assert!(validate_hex_color("#GGGGGG").is_err());
        assert_eq!(
            appearance_preset_fields("windows-mica"),
            Some(("mica", "blur", "system"))
        );
        assert_eq!(
            appearance_preset_fields("fluent-solid"),
            Some(("solid", "blur", "system"))
        );
        assert_eq!(
            appearance_preset_fields("pure-performance"),
            Some(("solid", "solid", "solid"))
        );
        assert_eq!(appearance_preset_fields("unknown"), None);
    }

    #[test]
    fn appearance_json_validation_preserves_unknown_keys() {
        let parsed = validate_appearance_json(
            r#"{"presetId":"fluent-solid","vendorUnknown":{"keep":true}}"#,
        )
        .unwrap();
        assert_eq!(parsed["vendorUnknown"]["keep"], true);
        assert!(validate_appearance_json("").is_err());
        assert!(validate_appearance_json("{bad").is_err());
        assert!(validate_appearance_json("[]").is_err());
        assert!(validate_appearance_json("{}").is_err());
    }

    #[test]
    fn appearance_base_validates_enums_custom_accent_and_local_background() {
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+Y/hDwAEAwH/2y6fVwAAAABJRU5ErkJggg==";
        let png_url = format!("data:image/png;base64,{png}");
        let base = json!({
            "presetId": "windows-mica",
            "material": "mica",
            "panelMaterial": "blur",
            "accentPreset": "custom",
            "customAccent": "#1677D2",
            "backgroundSource": "local",
            "localBackgroundUrl": png_url,
            "unknownVendor": {"keep": true}
        });
        assert!(validate_appearance_base(&base, false).is_ok());
        assert!(validate_background_data_url(&png_url).is_ok());
        assert!(validate_background_data_url("data:image/jpeg;base64,/9j/4AAQ").is_ok());
        assert!(validate_background_data_url("data:image/png;base64,AAAA").is_err());
        assert!(validate_background_data_url("not-a-data-url").is_err());

        let mut bad = base.clone();
        bad["customAccent"] = json!("1677D2");
        assert!(validate_appearance_base(&bad, false).is_err());
        bad = base.clone();
        bad["material"] = json!("glass");
        assert!(validate_appearance_base(&bad, false).is_err());
        bad = base.clone();
        bad["panelMaterial"] = json!("glass");
        assert!(validate_appearance_base(&bad, false).is_err());
        bad = base.clone();
        bad["accentPreset"] = json!("pink");
        assert!(validate_appearance_base(&bad, false).is_err());
        bad = base.clone();
        bad["backgroundSource"] = json!("video");
        assert!(validate_appearance_base(&bad, false).is_err());

        // Local background without a data URL is only valid when the backend
        // already has a stored background file.
        let mut stored = base.clone();
        stored["localBackgroundUrl"] = json!("/linkpilot/appearance/background?v=abc");
        assert!(validate_appearance_base(&stored, false).is_err());
        assert!(validate_appearance_base(&stored, true).is_ok());
        let mut no_url = base.clone();
        no_url.as_object_mut().unwrap().remove("localBackgroundUrl");
        assert!(validate_appearance_base(&no_url, false).is_err());
        assert!(validate_appearance_base(&no_url, true).is_ok());

        let mut custom_missing = base.clone();
        custom_missing
            .as_object_mut()
            .unwrap()
            .remove("customAccent");
        assert!(validate_appearance_base(&custom_missing, false).is_err());
        assert!(validate_appearance_base(&json!({}), false).is_err());
        assert!(validate_appearance_base(&json!({"presetId":"fluent-solid"}), false).is_ok());
    }

    #[test]
    fn appearance_materials_numeric_ranges_and_panel_helpers() {
        for material in ["mica", "mica-alt", "acrylic", "transparent", "solid"] {
            let base = json!({
                "presetId": "windows-mica",
                "material": material,
                "panelMaterial": "blur",
                "accentPreset": "cyan",
                "backgroundSource": "system"
            });
            assert!(
                validate_appearance_base(&base, false).is_ok(),
                "material {material} should be accepted"
            );
        }
        let base = json!({
            "presetId": "windows-mica",
            "material": "acrylic",
            "panelMaterial": "blur",
            "accentPreset": "cyan",
            "backgroundSource": "system",
            "panelOpacity": 93.5,
            "panelBlur": 12,
            "surfaceOpacity": 40,
            "blurRadius": 8,
            "backgroundOverlay": 25,
            "backgroundBlur": 4,
            "backgroundBrightness": 110,
            "backgroundSaturation": 90,
            "backgroundContrast": 105,
            "radius": 10
        });
        assert!(validate_appearance_base(&base, false).is_ok());
        assert_eq!(appearance_panel_opacity(&base), 93.5);
        assert_eq!(appearance_panel_blur(&base), 12.0);
        let aliased = json!({"surfaceOpacity": 0.75, "blurRadius": 6});
        assert_eq!(appearance_panel_opacity(&aliased), 75.0);
        assert_eq!(appearance_panel_blur(&aliased), 6.0);
        assert_eq!(appearance_panel_opacity(&json!({})), 50.0);
        assert_eq!(appearance_panel_blur(&json!({})), 20.0);

        for (key, bad) in [
            ("panelOpacity", json!(101)),
            ("panelOpacity", json!("50")),
            ("surfaceOpacity", json!(-1)),
            ("panelBlur", json!(65)),
            ("blurRadius", json!(-0.5)),
            ("backgroundOverlay", json!(101)),
            ("backgroundBlur", json!(65)),
            ("backgroundBrightness", json!(49)),
            ("backgroundBrightness", json!(151)),
            ("backgroundSaturation", json!(201)),
            ("backgroundContrast", json!(40)),
            ("radius", json!(33)),
        ] {
            let mut invalid = json!({
                "presetId": "windows-mica",
                "material": "acrylic",
                "panelMaterial": "blur",
                "accentPreset": "cyan",
                "backgroundSource": "system"
            });
            invalid[key] = bad;
            assert!(
                validate_appearance_base(&invalid, false).is_err(),
                "{key} should reject out-of-range/non-number values"
            );
        }

        let mut edited = json!({"surfaceOpacity": 40, "blurRadius": 8, "keep": true});
        set_appearance_number(&mut edited, "panelOpacity", 77.0, Some("surfaceOpacity"));
        set_appearance_number(&mut edited, "panelBlur", 14.0, Some("blurRadius"));
        assert_eq!(edited["panelOpacity"], 77.0);
        assert_eq!(edited["panelBlur"], 14.0);
        assert!(edited.get("surfaceOpacity").is_none());
        assert!(edited.get("blurRadius").is_none());
        assert_eq!(edited["keep"], true);
    }

    #[test]
    fn settings_dirty_and_preset_edit_helpers() {
        let mut base = json!({
            "presetId": "windows-mica",
            "backgroundSource": "local",
            "localBackgroundUrl": "data:image/png;base64,abc",
            "unknown": 1
        });
        let mut editor = String::new();
        let mut dirty = false;
        apply_form_edit(
            &mut base,
            "pure-performance",
            "solid",
            "solid",
            "linkpilot",
            "#1677D2",
            "solid",
            &mut editor,
            false,
            &mut dirty,
        );
        assert!(dirty);
        assert_eq!(base["presetId"], "pure-performance");
        assert_eq!(base["material"], "solid");
        assert_eq!(base["unknown"], 1);
        assert!(base.get("localBackgroundUrl").is_none());
        assert!(editor.contains("pure-performance"));

        let mut editor_dirty = "raw".to_string();
        let mut dirty2 = false;
        apply_form_edit(
            &mut base,
            "windows-mica",
            "mica",
            "blur",
            "system",
            "#1677D2",
            "system",
            &mut editor_dirty,
            true,
            &mut dirty2,
        );
        assert_eq!(editor_dirty, "raw");
        assert!(dirty2);
    }

    #[test]
    fn dns_controls_live_on_dns_page_not_settings() {
        let src = include_str!("pages_prefs.rs");
        let settings_start = src.find("pub(crate) fn page_settings").unwrap();
        let dns_section = src.find("// DNS page").unwrap();
        let dns_start = src.find("pub(crate) fn page_dns").unwrap();
        let appearance_start = src.find("pub(crate) fn page_appearance").unwrap();
        let settings = &src[settings_start..dns_section];
        let dns = &src[dns_start..appearance_start];

        assert!(
            !settings.to_ascii_lowercase().contains("dns"),
            "Settings page still renders DNS controls"
        );
        for marker in [
            "SOCKS5 端口",
            "TUN 协议栈",
            "开机自动启动 LinkPilot",
            "拦截域名绕过规则",
        ] {
            assert!(settings.contains(marker), "Settings page lost {marker}");
        }
        assert!(settings.contains("begin_settings_save"));

        for marker in [
            "Proxy DNS mode",
            "Redir-Host",
            "Resolution policy",
            "DNS egress mode",
            "Domain-specific DNS",
            "dns_domain_rules",
            "normalize_dns_domain_rules",
            "parse_dns_domain_rule_server",
            "DNS cache",
            "Clear DNS cache",
            "OpTag::DnsClearCache",
            "DNS resolution history",
            "Clear records",
            "dns_record_row",
            "DnsAction::ClearRecords",
            "DnsAction::RefreshRecords",
            "self.clear_dns_records()",
            "self.load_dns_records(true)",
            "begin_settings_save",
            "start_load(LoadKind::Settings)",
            "sync_texts_from_draft",
            "confirm-settings-discard",
        ] {
            assert!(dns.contains(marker), "DNS page is missing {marker}");
        }
    }

    #[test]
    fn settings_layout_groups_switches_without_migration_ui() {
        let src = include_str!("pages_prefs.rs");
        let settings_start = src.find("pub(crate) fn page_settings").unwrap();
        let dns_section = src.find("// DNS page").unwrap();
        let settings = &src[settings_start..dns_section];

        // Switches live in responsive multi-column grids instead of one-per-row
        // vertical stacks.
        assert_eq!(
            settings.matches(".switch(").count(),
            10,
            "Settings should keep all ten switches"
        );
        assert!(
            !settings.contains(".column().gap(6).w_fill()"),
            "Settings still stacks controls in a vertical one-per-row column"
        );
        assert!(settings.contains("ui.grid_cols(2).w_fill().gap(10)"));
        assert_eq!(
            settings
                .matches("settings_switch_columns(ui.available_width())")
                .count(),
            2,
            "Startup and Network switches should both use the responsive switch grid"
        );
        assert_eq!(
            settings.matches("ui.grid_cols(switch_columns)").count(),
            2,
            "Startup and Network switches should render through the grid"
        );

        assert!(
            !settings.contains("migration"),
            "Settings page must not expose legacy migration state or actions"
        );
        assert!(
            !settings.contains("旧版配置迁移") && !settings.contains("旧版文件"),
            "Settings page must not render legacy migration UI"
        );
        assert!(
            !settings.contains("split_row(ui, |ui| {"),
            "Settings should not keep the removed migration action row"
        );
        assert!(
            !settings.contains("ui.column().gap(6)"),
            "Settings should not keep any old vertical control stack"
        );

        // Header actions stay in one compact button group.
        assert!(settings.contains("button_group(ui, |ui| {"));
    }
}
