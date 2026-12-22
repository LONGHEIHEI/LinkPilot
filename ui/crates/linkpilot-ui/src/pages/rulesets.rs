//! Pure rule-set label and validation helpers.

use linkpilot_ipc::Outbound;

use super::routing_outbound_label;
use crate::util::*;

// ---------------------------------------------------------------------------
// Pure rule-set helpers
// ---------------------------------------------------------------------------

pub(crate) fn ruleset_kind_label(lang: Lang, kind: &str) -> String {
    match kind {
        "domain" => tr(lang, "完整域名", "Domain").to_string(),
        "domain_suffix" => tr(lang, "域名后缀", "Domain suffix").to_string(),
        "domain_keyword" => tr(lang, "域名关键词", "Domain keyword").to_string(),
        "domain_regex" => tr(lang, "域名正则", "Domain regex").to_string(),
        "ip_cidr" => "IP / CIDR".to_string(),
        other => other.to_string(),
    }
}

pub(crate) fn ruleset_outbound_label(lang: Lang, id: &str, outbounds: &[Outbound]) -> String {
    routing_outbound_label(lang, id, outbounds)
}

pub(crate) fn ruleset_priority_valid(text: &str) -> bool {
    if text.is_empty() || !text.chars().all(|c| c.is_ascii_digit()) {
        return false;
    }
    text.parse::<u32>()
        .map(|value| value <= 999)
        .unwrap_or(false)
}

pub(crate) fn format_ruleset_time(seconds: i64, lang: Lang) -> String {
    if seconds == 0 {
        String::new()
    } else {
        format_local_datetime(seconds, lang)
    }
}
