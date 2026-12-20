//! Shared pure helpers for the LinkPilot CPUI Phase 1 shell.
//!
//! Kept free of backend state so the parsing/formatting logic can be unit
//! tested without spawning the Go backend.

use cpui::{Bitmap, IconName, Ui};
use linkpilot_ipc::{BlockedDomainEntry, IpcError};
use serde::de::DeserializeOwned;
use serde_json::Value;

pub const APP_ID: &str = "com.linkpilot.ui";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Zh,
    En,
}

impl Lang {
    pub fn toggle(self) -> Lang {
        match self {
            Lang::Zh => Lang::En,
            Lang::En => Lang::Zh,
        }
    }
}

/// Parses `LINKPILOT_UI_LANG`. Returns `(lang, explicit)` where `explicit` tells
/// the shell whether the user pinned the interface language.
pub fn parse_lang_env(value: &str) -> (Lang, bool) {
    match value.trim().to_ascii_lowercase().as_str() {
        "en" | "en-us" | "en_us" => (Lang::En, true),
        "zh" | "zh-cn" | "zh_cn" => (Lang::Zh, true),
        _ => (Lang::Zh, false),
    }
}

pub fn parse_dark_env(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "dark"
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    Overview,
    Connections,
    Blocked,
    Routing,
    RuleSets,
    Diagnostics,
    Health,
    Mtu,
    Nat,
    Mcp,
    Settings,
    Appearance,
    About,
}

impl Page {
    pub const ALL: [Page; 13] = [
        Page::Overview,
        Page::Connections,
        Page::Blocked,
        Page::Routing,
        Page::RuleSets,
        Page::Diagnostics,
        Page::Health,
        Page::Mtu,
        Page::Nat,
        Page::Mcp,
        Page::Settings,
        Page::Appearance,
        Page::About,
    ];

    #[cfg(test)]
    pub fn key(self) -> &'static str {
        match self {
            Page::Overview => "overview",
            Page::Connections => "connections",
            Page::Blocked => "blocked",
            Page::Routing => "routing",
            Page::RuleSets => "rulesets",
            Page::Diagnostics => "diagnostics",
            Page::Health => "health",
            Page::Mtu => "mtu",
            Page::Nat => "nat",
            Page::Mcp => "mcp",
            Page::Settings => "settings",
            Page::Appearance => "appearance",
            Page::About => "about",
        }
    }

    pub fn parse(value: &str) -> Option<Page> {
        match value.trim().to_ascii_lowercase().as_str() {
            "overview" | "home" => Some(Page::Overview),
            "connections" => Some(Page::Connections),
            "blocked" | "blocked-domains" | "blocked_domains" => Some(Page::Blocked),
            "routing" => Some(Page::Routing),
            "rulesets" | "rules" | "rule-sets" | "rule_sets" => Some(Page::RuleSets),
            "diagnostics" => Some(Page::Diagnostics),
            "health" | "tun" | "wfp" => Some(Page::Health),
            "mtu" => Some(Page::Mtu),
            "nat" => Some(Page::Nat),
            "mcp" | "ai" | "assistant" => Some(Page::Mcp),
            "settings" => Some(Page::Settings),
            "appearance" => Some(Page::Appearance),
            "about" | "updates" | "update" => Some(Page::About),
            _ => None,
        }
    }

    pub fn icon(self) -> IconName {
        match self {
            Page::Overview => IconName::Home,
            Page::Connections => IconName::Plug,
            Page::Blocked => IconName::Shield,
            Page::Routing => IconName::Globe,
            Page::RuleSets => IconName::Layers,
            Page::Diagnostics => IconName::Wrench,
            Page::Health => IconName::ShieldCheck,
            Page::Mtu => IconName::Contrast,
            Page::Nat => IconName::Share,
            Page::Mcp => IconName::Server,
            Page::Settings => IconName::Settings,
            Page::Appearance => IconName::Palette,
            Page::About => IconName::Info,
        }
    }

    pub fn label(self, lang: Lang) -> &'static str {
        match self {
            Page::Overview => tr(lang, "概览", "Overview"),
            Page::Connections => tr(lang, "连接", "Connections"),
            Page::Blocked => tr(lang, "拦截域名", "Blocked Domains"),
            Page::Routing => tr(lang, "路由", "Routing"),
            Page::RuleSets => tr(lang, "规则集", "Rule Sets"),
            Page::Diagnostics => tr(lang, "诊断", "Diagnostics"),
            Page::Health => tr(lang, "健康检查", "Health"),
            Page::Mtu => tr(lang, "MTU", "MTU"),
            Page::Nat => tr(lang, "NAT 检测", "NAT Detection"),
            Page::Mcp => tr(lang, "MCP 服务", "MCP server"),
            Page::Settings => tr(lang, "设置", "Settings"),
            Page::Appearance => tr(lang, "外观", "Appearance"),
            Page::About => tr(lang, "关于与更新", "About & Updates"),
        }
    }

    /// Sidebar navigation label. The MCP page keeps its full name in the page
    /// header while using a shorter label in the sidebar.
    pub fn nav_label(self, lang: Lang) -> &'static str {
        if self == Page::Mcp {
            tr(lang, "MCP 服务", "MCP")
        } else {
            self.label(lang)
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum ToastKind {
    Success,
    Warning,
    Error,
}

#[derive(Clone, Debug)]
pub struct EventLogEntry {
    pub seq: u64,
    pub topic: String,
    pub emitted_at: String,
    pub summary: String,
}

pub fn tr(lang: Lang, zh: &'static str, en: &'static str) -> &'static str {
    if lang == Lang::Zh {
        zh
    } else {
        en
    }
}

pub fn describe_error(error: &IpcError) -> String {
    match error {
        IpcError::Rpc(rpc) => {
            let kind = rpc.kind();
            if kind.is_empty() {
                format!("{} (code {})", rpc.message, rpc.code)
            } else {
                format!("{} (code {}, kind {})", rpc.message, rpc.code, kind)
            }
        }
        other => other.to_string(),
    }
}

/// Actionable hint shown when `linkpilot-backend` cannot be found.
pub fn backend_not_found_hint(lang: Lang, searched: &[String]) -> String {
    let searched_text = if searched.is_empty() {
        tr(lang, "（未提供搜索路径）", "(no search paths recorded)").to_string()
    } else {
        searched.join("\n")
    };
    format!(
        "{}\n{}\n{}",
        tr(
            lang,
            "请将 linkpilot-backend.exe 放在 linkpilot-ui.exe 同目录，或设置环境变量 LINKPILOT_BACKEND 指向实际的 linkpilot-backend.exe，然后重启应用。",
            "Place linkpilot-backend.exe next to linkpilot-ui.exe, or set LINKPILOT_BACKEND to the real linkpilot-backend.exe, then restart the app.",
        ),
        tr(lang, "已搜索路径：", "Searched paths:"),
        searched_text,
    )
}

pub fn decode_reply<T: DeserializeOwned>(result: Result<Value, IpcError>) -> Result<T, String> {
    match result {
        Ok(value) => {
            serde_json::from_value(value).map_err(|error| format!("decode error: {error}"))
        }
        Err(error) => Err(describe_error(&error)),
    }
}

pub fn truncate_chars(text: &str, max: usize) -> String {
    let mut out: String = text.chars().take(max).collect();
    if text.chars().count() > max {
        out.push('…');
    }
    out
}

/// Returns whether a backend timestamp is present and non-zero.
pub fn has_timestamp(value: &str) -> bool {
    let trimmed = value.trim();
    !trimmed.is_empty() && !trimmed.starts_with("0001-01-01")
}

/// Whether a NAT snapshot carries a meaningful result (or an active/failed
/// state) worth rendering below the detector controls. An idle all-empty
/// snapshot keeps the result area and separator hidden.
pub fn nat_has_result(nat: &crate::models::NATDetectionResult) -> bool {
    let state = nat.state.trim();
    if !state.is_empty() && state != "idle" {
        return true;
    }
    !nat.adapter_id.trim().is_empty()
        || !nat.name.trim().is_empty()
        || !nat.address.trim().is_empty()
        || !nat.nat_type.trim().is_empty()
        || !nat.mapping_behavior.trim().is_empty()
        || !nat.filtering_behavior.trim().is_empty()
        || !nat.public_endpoint.trim().is_empty()
        || !nat.server.trim().is_empty()
        || !nat.detail.trim().is_empty()
        || nat.host_firewall_limited
        || !nat.attempts.is_empty()
        || nat.duration_ms > 0
        || has_timestamp(&nat.started_at)
        || has_timestamp(&nat.completed_at)
}

pub fn summarize_json(value: &Value, max: usize) -> String {
    let compact = serde_json::to_string(value).unwrap_or_else(|_| "<unprintable>".into());
    truncate_chars(&compact.replace('\n', " "), max)
}

pub const MCP_ARGUMENTS_SUMMARY_MAX: usize = 96;

/// Collapses whitespace in MCP tool arguments and keeps the inline summary
/// within `max` characters, including the trailing ellipsis when truncated.
pub fn summarize_mcp_arguments(arguments: &str, max: usize) -> String {
    let trimmed = arguments.trim();
    if trimmed.is_empty() {
        return "{}".into();
    }
    let cleaned = trimmed.split_whitespace().collect::<Vec<_>>().join(" ");
    if max == 0 {
        return String::new();
    }
    if cleaned.chars().count() <= max {
        return cleaned;
    }
    let mut out: String = cleaned.chars().take(max - 1).collect();
    out.push('…');
    out
}

/// Formats an MCP approval timestamp as `YYYY-MM-DD HH:MM:SS`, returning a
/// dash when the backend has not recorded a usable time.
pub fn format_mcp_timestamp(at: &str) -> String {
    let trimmed = at.trim();
    if !has_timestamp(trimmed) {
        return "—".into();
    }
    let normalized = trimmed.replace('T', " ");
    normalized.chars().take(19).collect()
}

pub fn format_bytes(bytes: i64) -> String {
    if bytes <= 0 {
        return "0 B".into();
    }
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    const UNITS: [&str; 4] = ["KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0usize;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.2} {}", UNITS[unit])
}

pub fn format_bps(bps: f64) -> String {
    if !bps.is_finite() || bps <= 0.0 {
        return "0 B/s".into();
    }
    const UNITS: [&str; 5] = ["B/s", "KiB/s", "MiB/s", "GiB/s", "TiB/s"];
    let mut value = bps;
    let mut unit = 0usize;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

pub fn format_remaining(entry: &BlockedDomainEntry, lang: Lang) -> String {
    if entry.permanent {
        return tr(lang, "永久", "Permanent").to_string();
    }
    let seconds = entry.remaining_seconds.max(0);
    if seconds == 0 {
        return tr(lang, "已到期", "Expired").to_string();
    }
    if seconds >= 3600 {
        format!("{}h {:02}m", seconds / 3600, (seconds % 3600) / 60)
    } else if seconds >= 60 {
        format!("{}m {:02}s", seconds / 60, seconds % 60)
    } else {
        format!("{seconds}s")
    }
}

pub fn format_timestamp(unix_seconds: i64) -> String {
    if unix_seconds <= 0 {
        return "—".into();
    }
    // Civil date from Unix seconds (UTC), enough for display and deterministic tests.
    let days = unix_seconds.div_euclid(86_400);
    let secs = unix_seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}Z",
        secs / 3600,
        (secs % 3600) / 60,
        secs % 60
    )
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    (y + if m <= 2 { 1 } else { 0 }, m, d)
}

pub fn contains_ignore_case(haystack: &str, needle: &str) -> bool {
    let needle = needle.trim().to_lowercase();
    needle.is_empty() || haystack.to_lowercase().contains(&needle)
}

/// Validates a blocked-domain hostname locally before calling the backend.
pub fn validate_domain_input(value: &str) -> Result<String, String> {
    let trimmed = value.trim().trim_end_matches('.').to_lowercase();
    if trimmed.is_empty() {
        return Err("domain is required".into());
    }
    if trimmed.len() > 253 {
        return Err("domain is too long".into());
    }
    if trimmed.contains("://") || trimmed.contains('/') || trimmed.contains(' ') {
        return Err("enter a bare hostname such as example.com".into());
    }
    for label in trimmed.split('.') {
        if label.is_empty() || label.len() > 63 {
            return Err("domain label is empty or too long".into());
        }
        if !label
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        {
            return Err("domain contains an invalid character".into());
        }
    }
    Ok(trimmed)
}

/// Formats bytes-per-second with two significant units, kept next to util helpers.
pub fn kv(ui: &mut Ui<'_>, label: &str, value: impl std::fmt::Display) {
    ui.row().w_fill().gap(12).items_start().children(|ui| {
        ui.text(label).muted().w(crate::design::KV_LABEL_WIDTH);
        ui.text(value).w_fill().selectable();
    });
}

/// Compact key/value row for half-width split panels, leaving more room for
/// the value while keeping labels aligned.
pub fn kv_compact(ui: &mut Ui<'_>, label: &str, value: impl std::fmt::Display) {
    ui.row().w_fill().gap(8).items_start().children(|ui| {
        ui.text(label)
            .muted()
            .w(crate::design::KV_COMPACT_LABEL_WIDTH);
        ui.text(value).w_fill().selectable();
    });
}

pub fn kv_mono(ui: &mut Ui<'_>, label: &str, value: impl std::fmt::Display) {
    ui.row().w_fill().gap(12).items_start().children(|ui| {
        ui.text(label).muted().w(crate::design::KV_LABEL_WIDTH);
        ui.text(value).mono().text_sm().w_fill().selectable();
    });
}

pub fn icon_button(ui: &mut Ui<'_>, icon: IconName, tooltip: &str) -> bool {
    ui.button("")
        .icon(icon)
        .icon_only()
        .ghost()
        .tab_stop(false)
        .tooltip(tooltip)
        .aria_label(tooltip)
        .clicked()
}

/// Standard base64 decoder (RFC 4648 alphabet, optional whitespace ignored).
pub fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    fn value(byte: u8) -> Option<u8> {
        match byte {
            b'A'..=b'Z' => Some(byte - b'A'),
            b'a'..=b'z' => Some(byte - b'a' + 26),
            b'0'..=b'9' => Some(byte - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let cleaned: Vec<u8> = input
        .bytes()
        .filter(|byte| !byte.is_ascii_whitespace())
        .collect();
    if !cleaned.len().is_multiple_of(4) {
        return Err(format!(
            "base64 length {} is not a multiple of 4",
            cleaned.len()
        ));
    }
    let mut out = Vec::with_capacity(cleaned.len() / 4 * 3);
    for (chunk_index, chunk) in cleaned.as_chunks::<4>().0.iter().enumerate() {
        let last = chunk_index + 1 == cleaned.len() / 4;
        let pad = chunk.iter().filter(|byte| **byte == b'=').count();
        if pad > 0 && (!last || pad > 2) {
            return Err("invalid base64 padding".into());
        }
        if pad == 1 && chunk[3] != b'=' || pad == 2 && (chunk[2] != b'=' || chunk[3] != b'=') {
            return Err("invalid base64 padding".into());
        }
        let a = value(chunk[0]).ok_or("invalid base64 character")? as u32;
        let b = value(chunk[1]).ok_or("invalid base64 character")? as u32;
        let c = if chunk[2] == b'=' {
            0
        } else {
            value(chunk[2]).ok_or("invalid base64 character")? as u32
        };
        let d = if chunk[3] == b'=' {
            0
        } else {
            value(chunk[3]).ok_or("invalid base64 character")? as u32
        };
        let triple = (a << 18) | (b << 12) | (c << 6) | d;
        out.push((triple >> 16) as u8);
        if pad < 2 {
            out.push((triple >> 8) as u8);
        }
        if pad < 1 {
            out.push(triple as u8);
        }
    }
    Ok(out)
}

/// Decodes a `data:image/png;base64,...` URL into a CPUI bitmap.
///
/// CPUI 0.4.0 only decodes PNG natively (`Bitmap::from_png`); JPEG, WebP and
/// BMP wallpapers stay represented by metadata and a tinted placeholder card.
#[allow(dead_code)]
pub fn decode_png_data_url(url: &str) -> Result<Bitmap, String> {
    let trimmed = url.trim();
    let Some((header, payload)) = trimmed.split_once(',') else {
        return Err("not a data URL".into());
    };
    let header_lower = header.to_ascii_lowercase();
    if !header_lower.starts_with("data:") || !header_lower.ends_with(";base64") {
        return Err("not a base64 data URL".into());
    }
    if !header_lower.starts_with("data:image/png") {
        let mime = header_lower
            .trim_start_matches("data:")
            .trim_end_matches(";base64");
        return Err(format!("unsupported preview mime {mime}"));
    }
    let bytes = base64_decode(payload)?;
    Bitmap::from_png(&bytes).map_err(|error| format!("PNG decode failed: {error:?}"))
}

/// Returns a human-readable MIME label for an appearance background source.
pub fn background_mime(url: &str) -> String {
    if let Some(rest) = url.strip_prefix("data:") {
        if let Some((header, _)) = rest.split_once(',') {
            return header.trim_end_matches(";base64").to_string();
        }
    }
    if url.starts_with("/linkpilot/appearance/background") {
        return "stored-background".into();
    }
    "unknown".into()
}

/// Runtime-generated 64x64 tray icon (blue rounded square with a white "H").
pub fn tray_icon() -> Option<Bitmap> {
    const SIZE: usize = 64;
    let mut rgba = vec![0u8; SIZE * SIZE * 4];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            let inside = rounded_square(fx, fy, 2.0, 60.0, 14.0);
            if !inside {
                continue;
            }
            let in_h = (15.0..23.0).contains(&fx) && (14.0..50.0).contains(&fy)
                || (41.0..49.0).contains(&fx) && (14.0..50.0).contains(&fy)
                || (21.0..43.0).contains(&fx) && (27.0..36.0).contains(&fy);
            let index = (y * SIZE + x) * 4;
            if in_h {
                rgba[index] = 0xf8;
                rgba[index + 1] = 0xfa;
                rgba[index + 2] = 0xfc;
                rgba[index + 3] = 0xff;
            } else {
                let t = y as f32 / SIZE as f32;
                rgba[index] = (0x25 as f32 * (1.0 - t) + 0x1d as f32 * t) as u8;
                rgba[index + 1] = (0x63 as f32 * (1.0 - t) + 0x4e as f32 * t) as u8;
                rgba[index + 2] = (0xeb as f32 * (1.0 - t) + 0xd8 as f32 * t) as u8;
                rgba[index + 3] = 0xff;
            }
        }
    }
    Bitmap::from_rgba(SIZE as u32, SIZE as u32, rgba)
}

fn rounded_square(x: f32, y: f32, left: f32, right: f32, radius: f32) -> bool {
    if x < left || x > right || y < left || y > right {
        return false;
    }
    let cx = x.clamp(left + radius, right - radius);
    let cy = y.clamp(left + radius, right - radius);
    let dx = x - cx;
    let dy = y - cy;
    dx * dx + dy * dy <= radius * radius
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_parsers_cover_aliases() {
        assert_eq!(parse_lang_env("EN"), (Lang::En, true));
        assert_eq!(parse_lang_env("zh-CN"), (Lang::Zh, true));
        assert_eq!(parse_lang_env(""), (Lang::Zh, false));
        assert!(parse_dark_env("1"));
        assert!(parse_dark_env("TRUE"));
        assert!(!parse_dark_env("0"));
        assert!(!parse_dark_env("light"));
    }

    #[test]
    fn page_keys_round_trip() {
        for page in Page::ALL {
            assert_eq!(Page::parse(page.key()), Some(page));
            assert!(!page.label(Lang::Zh).is_empty());
            assert!(!page.label(Lang::En).is_empty());
        }
        assert_eq!(Page::parse(" Home "), Some(Page::Overview));
        assert_eq!(Page::parse("mcp"), Some(Page::Mcp));
        assert_eq!(Page::parse("ai"), Some(Page::Mcp));
        assert_eq!(Page::parse("assistant"), Some(Page::Mcp));
        assert_eq!(Page::Mcp.label(Lang::Zh), "MCP 服务");
        assert_eq!(Page::Mcp.label(Lang::En), "MCP server");
        assert_eq!(Page::Mcp.nav_label(Lang::Zh), "MCP 服务");
        assert_eq!(Page::Mcp.nav_label(Lang::En), "MCP");
        assert_eq!(Page::Overview.nav_label(Lang::Zh), "概览");
        assert_eq!(Page::parse("unknown"), None);
    }

    #[test]
    fn mcp_argument_summary_and_timestamp_helpers() {
        assert_eq!(
            summarize_mcp_arguments("  ", MCP_ARGUMENTS_SUMMARY_MAX),
            "{}"
        );
        assert_eq!(
            summarize_mcp_arguments("{\n  \"a\": 1\n}", MCP_ARGUMENTS_SUMMARY_MAX),
            "{ \"a\": 1 }"
        );
        let long = "x".repeat(MCP_ARGUMENTS_SUMMARY_MAX + 30);
        let summary = summarize_mcp_arguments(&long, MCP_ARGUMENTS_SUMMARY_MAX);
        assert_eq!(summary.chars().count(), MCP_ARGUMENTS_SUMMARY_MAX);
        assert!(summary.ends_with('…'));
        let exact = "y".repeat(MCP_ARGUMENTS_SUMMARY_MAX);
        assert_eq!(
            summarize_mcp_arguments(&exact, MCP_ARGUMENTS_SUMMARY_MAX),
            exact
        );
        assert_eq!(format_mcp_timestamp(""), "—");
        assert_eq!(format_mcp_timestamp("0001-01-01T00:00:00Z"), "—");
        assert_eq!(
            format_mcp_timestamp("2026-12-20T10:11:12.123456Z"),
            "2026-12-20 10:11:12"
        );
    }

    #[test]
    fn base64_decoder_handles_padding_and_whitespace() {
        assert_eq!(base64_decode("SGVsbG8=").unwrap(), b"Hello");
        assert_eq!(base64_decode("SGVs\nbG8=").unwrap(), b"Hello");
        assert_eq!(base64_decode("TWE=").unwrap(), b"Ma");
        assert_eq!(base64_decode("TWFu").unwrap(), b"Man");
        assert!(base64_decode("abc").is_err());
        assert!(base64_decode("!!!!").is_err());
    }

    #[test]
    fn png_data_url_detection() {
        // 1x1 RGBA PNG generated by System.Drawing.
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAAXNSR0IArs4c6QAAAARnQU1BAACxjwv8YQUAAAAJcEhZcwAADsMAAA7DAcdvqGQAAAALSURBVBhXY2AAAgAABQABqtXIUQAAAABJRU5ErkJggg==";
        let url = format!("data:image/png;base64,{png}");
        assert_eq!(background_mime(&url), "image/png");
        assert!(decode_png_data_url(&url).is_ok());
        let jpeg = "data:image/jpeg;base64,/9j/4AAQ";
        assert_eq!(background_mime(jpeg), "image/jpeg");
        assert!(decode_png_data_url(jpeg).is_err());
        assert_eq!(
            background_mime("/linkpilot/appearance/background?v=abc"),
            "stored-background"
        );
    }

    #[test]
    fn formatting_helpers() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1024), "1.00 KiB");
        assert_eq!(format_bps(2048.0), "2.0 KiB/s");
        assert_eq!(format_timestamp(0), "—");
        assert_eq!(format_timestamp(1_700_000_000), "2023-11-14 22:13:20Z");
        let entry = BlockedDomainEntry {
            remaining_seconds: 125,
            ..Default::default()
        };
        assert_eq!(format_remaining(&entry, Lang::En), "2m 05s");
    }

    #[test]
    fn backend_missing_hint_names_env_and_searched_paths() {
        let searched = vec!["C:\\app\\linkpilot-backend.exe".to_string()];
        let zh = backend_not_found_hint(Lang::Zh, &searched);
        assert!(zh.contains("LINKPILOT_BACKEND"));
        assert!(zh.contains("C:\\app\\linkpilot-backend.exe"));
        let en = backend_not_found_hint(Lang::En, &[]);
        assert!(en.contains("LINKPILOT_BACKEND"));
        assert!(en.contains("no search paths"));
    }

    #[test]
    fn tray_icon_is_rgba_with_transparent_corners() {
        let icon = tray_icon().expect("icon");
        assert_eq!(icon.size(), (64, 64));
        let rgba = icon.rgba();
        assert_eq!(rgba[3], 0);
        let center = (32 * 64 + 32) * 4;
        assert_eq!(rgba[center + 3], 255);
    }

    #[test]
    fn nat_result_visibility_ignores_idle_empty_snapshot() {
        let mut nat = crate::models::NATDetectionResult::default();
        assert!(!nat_has_result(&nat));
        nat.state = "idle".into();
        assert!(!nat_has_result(&nat));
        nat.state = "completed".into();
        assert!(nat_has_result(&nat));
        nat.state = "idle".into();
        nat.nat_type = "full_cone".into();
        assert!(nat_has_result(&nat));
        nat.nat_type.clear();
        nat.started_at = "0001-01-01T00:00:00Z".into();
        assert!(!nat_has_result(&nat));
        nat.completed_at = "2026-12-20T10:00:00Z".into();
        assert!(nat_has_result(&nat));
    }
}
