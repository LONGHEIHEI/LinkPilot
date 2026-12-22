//! Routing test-match input parsing and localized result labels.

use linkpilot_ipc::{Outbound, RoutingTestMatchResult};

use super::{tr, Lang};

/// Parses and validates the routing test dialog fields. Returns trimmed
/// optional targets plus an optional port. Errors are user-facing and mirror
/// the IPC client/backend validation rules.
pub fn parse_routing_test_fields(
    lang: Lang,
    domain: &str,
    ip: &str,
    process_name: &str,
    port_text: &str,
) -> Result<(String, String, String, Option<u16>), String> {
    let domain = domain.trim().to_string();
    let ip = ip.trim().to_string();
    let process_name = process_name.trim().to_string();
    if domain.is_empty() && ip.is_empty() && process_name.is_empty() {
        return Err(tr(
            lang,
            "请至少填写域名、IP 或进程名之一",
            "Enter a domain, IP or process name",
        )
        .to_string());
    }
    if !domain.is_empty() {
        let lowered = domain.trim_end_matches('.').to_ascii_lowercase();
        let bad_chars = lowered
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || "/\\:?#@*".contains(c));
        let labels_ok = !lowered.is_empty()
            && lowered.len() <= 253
            && lowered.parse::<std::net::IpAddr>().is_err()
            && lowered.split('.').all(|label| {
                !label.is_empty()
                    && label.len() <= 63
                    && !label.starts_with('-')
                    && !label.ends_with('-')
            });
        if bad_chars || !labels_ok {
            return Err(tr(
                lang,
                "域名格式无效，请不要包含协议、端口、路径或通配符",
                "Invalid domain; do not include a scheme, port, path or wildcard",
            )
            .to_string());
        }
    }
    if !ip.is_empty() && ip.parse::<std::net::IpAddr>().is_err() {
        return Err(tr(
            lang,
            "请输入有效的单个 IP 地址",
            "Enter a valid single IP address",
        )
        .to_string());
    }
    if !process_name.is_empty()
        && (process_name.len() > 260
            || process_name.contains(['/', '\\', ':'])
            || process_name.chars().any(|c| c.is_control()))
    {
        return Err(tr(
            lang,
            "进程名不能包含路径、冒号或控制字符",
            "Process name cannot contain a path, colon or control characters",
        )
        .to_string());
    }
    let port_trimmed = port_text.trim();
    let port = if port_trimmed.is_empty() {
        None
    } else {
        let valid_digits = port_trimmed.chars().all(|c| c.is_ascii_digit());
        let parsed = port_trimmed.parse::<u16>().ok().filter(|port| *port > 0);
        match (valid_digits, parsed) {
            (true, Some(port)) => Some(port),
            _ => {
                return Err(tr(
                    lang,
                    "端口必须是 1–65535 的整数",
                    "Port must be an integer from 1 to 65535",
                )
                .to_string());
            }
        }
    };
    Ok((domain, ip, process_name, port))
}

/// Localized label for one manual rule match type.
pub fn routing_test_match_type_label(lang: Lang, match_type: &str) -> String {
    match match_type {
        "process" => tr(lang, "进程", "process").to_string(),
        "domain" => tr(lang, "域名", "domain").to_string(),
        "ip" => "IP".to_string(),
        other => other.to_string(),
    }
}

/// Localized label for one external rule-set entry kind.
pub fn routing_test_entry_kind_label(lang: Lang, kind: &str) -> String {
    match kind {
        "domain" => tr(lang, "精确域名", "exact domain").to_string(),
        "domain_suffix" => tr(lang, "域名后缀", "domain suffix").to_string(),
        "domain_keyword" => tr(lang, "域名关键字", "domain keyword").to_string(),
        "domain_regex" => tr(lang, "域名正则", "domain regex").to_string(),
        "ip_cidr" => "IP CIDR".to_string(),
        other => other.to_string(),
    }
}

/// Which rule source produced the test decision.
pub fn routing_test_source_label(lang: Lang, result: &RoutingTestMatchResult) -> String {
    match result.matched_by.as_str() {
        "rule_set" => {
            let name = result.rule_set_name.trim();
            let fallback = result.rule_set_id.trim();
            let display = if name.is_empty() { fallback } else { name };
            match lang {
                Lang::Zh => format!("规则集「{display}」"),
                Lang::En => format!("Rule set \"{display}\""),
            }
        }
        "rule" => {
            let index = result.rule_index.max(0);
            match lang {
                Lang::Zh => format!("手动规则 #{index}"),
                Lang::En => format!("Manual rule #{index}"),
            }
        }
        _ => tr(lang, "默认出站", "Default outbound").to_string(),
    }
}

/// Human-readable reason derived from the structured result fields. The
/// backend's English diagnostic remains available for logs/details.
pub fn routing_test_reason_label(
    lang: Lang,
    result: &RoutingTestMatchResult,
    outbounds: &[Outbound],
) -> String {
    match result.reason_code.as_str() {
        "manual_rule" => {
            let index = result.rule_index.max(0);
            if let Some(rule) = result.rule.as_ref() {
                let kind = routing_test_match_type_label(lang, &rule.match_type);
                let value = rule.value.trim();
                match lang {
                    Lang::Zh => format!("手动规则 #{index} 命中{kind} “{value}”"),
                    Lang::En => format!("Manual rule #{index} matched {kind} \"{value}\""),
                }
            } else {
                match lang {
                    Lang::Zh => format!("手动规则 #{index} 命中"),
                    Lang::En => format!("Manual rule #{index} matched"),
                }
            }
        }
        "rule_set" => {
            let name = result.rule_set_name.trim();
            let fallback = result.rule_set_id.trim();
            let display = if name.is_empty() { fallback } else { name };
            let kind = routing_test_entry_kind_label(lang, &result.rule_set_entry_kind);
            let value = result.rule_set_entry_value.trim();
            match lang {
                Lang::Zh => format!("规则集「{display}」命中{kind} “{value}”"),
                Lang::En => format!("Rule set \"{display}\" matched {kind} \"{value}\""),
            }
        }
        _ => {
            let outbound = super::routing_outbound_display(lang, &result.outbound, outbounds);
            match lang {
                Lang::Zh => format!("没有规则或规则集命中，使用默认出站「{outbound}」"),
                Lang::En => {
                    format!("No rule or rule set matched; using default outbound \"{outbound}\"")
                }
            }
        }
    }
}

/// Localized reason for a configured rule set that could not be loaded.
pub fn routing_test_issue_reason_label(lang: Lang, reason: &str) -> String {
    match reason {
        "disabled" => tr(lang, "已禁用", "Disabled").to_string(),
        "not_downloaded" => tr(lang, "尚未下载", "Not downloaded").to_string(),
        "unreadable" => tr(lang, "文件无法读取", "File unreadable").to_string(),
        "invalid_payload" => tr(lang, "内容格式无效", "Invalid content").to_string(),
        other => other.to_string(),
    }
}

/// Outbound display name used by routing helpers and labels.
pub fn routing_outbound_display(lang: Lang, id: &str, outbounds: &[Outbound]) -> String {
    match id {
        "aggregation" => return tr(lang, "多卡聚合叠加", "Multi-NIC Aggregation").to_string(),
        "direct" => return tr(lang, "直连", "Direct").to_string(),
        "reject" => return tr(lang, "拒绝连接", "Reject connection").to_string(),
        _ => {}
    }
    if let Some(outbound) = outbounds.iter().find(|outbound| outbound.id == id) {
        return outbound.label.clone();
    }
    id.strip_prefix("nic_").unwrap_or(id).to_string()
}

/// Localized label for one routing match dimension.
pub fn routing_match_kind_label(lang: Lang, kind: &str) -> String {
    match kind {
        "ip" => "IP".to_string(),
        "domain" => tr(lang, "域名", "Domain").to_string(),
        "process" => tr(lang, "进程", "Process").to_string(),
        other => other.to_string(),
    }
}

/// Formats a comma-separated match order as `Process → Domain → IP`.
pub fn routing_match_order_display(lang: Lang, order: &str) -> String {
    order
        .split(',')
        .map(|kind| routing_match_kind_label(lang, kind))
        .collect::<Vec<_>>()
        .join(" → ")
}

/// Formats the effective match order array as `Process → Domain → IP`.
pub fn routing_test_order_display(lang: Lang, order: &[String]) -> String {
    routing_match_order_display(lang, &order.join(","))
}
