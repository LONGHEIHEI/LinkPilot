//! Shared pure helpers for the LinkPilot CPUI Phase 1 shell.
//!
//! Kept free of backend state so the parsing/formatting logic can be unit
//! tested without spawning the Go backend.

use cpui::{Bitmap, IconName, Ui};
use linkpilot_ipc::{BlockedDomainEntry, DNSRecord, IpcError};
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
    Dns,
    Diagnostics,
    Health,
    Mtu,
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
        Page::Dns,
        Page::Diagnostics,
        Page::Health,
        Page::Mtu,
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
            Page::Dns => "dns",
            Page::Diagnostics => "diagnostics",
            Page::Health => "health",
            Page::Mtu => "mtu",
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
            "dns" => Some(Page::Dns),
            "diagnostics" => Some(Page::Diagnostics),
            "health" | "tun" | "wfp" => Some(Page::Health),
            "mtu" => Some(Page::Mtu),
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
            Page::Dns => IconName::Link,
            Page::Diagnostics => IconName::Wrench,
            Page::Health => IconName::ShieldCheck,
            Page::Mtu => IconName::Contrast,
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
            Page::Dns => "DNS",
            Page::Diagnostics => tr(lang, "诊断", "Diagnostics"),
            Page::Health => tr(lang, "健康检查", "Health"),
            Page::Mtu => tr(lang, "MTU", "MTU"),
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

#[allow(dead_code)]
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

pub fn kv_mono(ui: &mut Ui<'_>, label: &str, value: impl std::fmt::Display) {
    ui.row().w_fill().gap(12).items_start().children(|ui| {
        ui.text(label).muted().w(crate::design::KV_LABEL_WIDTH);
        ui.text(value).mono().text_sm().w_fill().selectable();
    });
}

#[allow(dead_code)]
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

/// Local wall-clock offset from UTC in seconds. Uses the Win32 local time on
/// Windows and falls back to UTC elsewhere (tests run on the same offset).
fn local_offset_seconds() -> i64 {
    #[cfg(windows)]
    {
        #[repr(C)]
        struct SystemTime {
            year: u16,
            month: u16,
            day_of_week: u16,
            day: u16,
            hour: u16,
            minute: u16,
            second: u16,
            milliseconds: u16,
        }
        #[link(name = "kernel32")]
        extern "system" {
            fn GetLocalTime(time: *mut SystemTime);
        }
        let now_utc = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|value| value.as_secs() as i64)
            .unwrap_or(0);
        let mut local = SystemTime {
            year: 0,
            month: 0,
            day_of_week: 0,
            day: 0,
            hour: 0,
            minute: 0,
            second: 0,
            milliseconds: 0,
        };
        // SAFETY: GetLocalTime writes a SYSTEMTIME to the provided pointer.
        unsafe { GetLocalTime(&mut local) };
        let days = days_from_civil(local.year as i64, local.month as i64, local.day as i64);
        let local_secs = days * 86_400
            + local.hour as i64 * 3600
            + local.minute as i64 * 60
            + local.second as i64;
        (local_secs - now_utc).rem_euclid(86_400)
    }
    #[cfg(not(windows))]
    {
        0
    }
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let yoe = year - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Splits a Unix timestamp into local civil date/time parts.
fn local_parts(timestamp: i64) -> (i64, i64, i64, i64, i64, i64) {
    let local = timestamp + local_offset_seconds();
    let days = local.div_euclid(86_400);
    let rem = local.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    (year, month, day, rem / 3600, (rem % 3600) / 60, rem % 60)
}

/// Current local time as `HH:MM`.
pub fn local_hm() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|value| value.as_secs() as i64)
        .unwrap_or(0);
    let (_, _, _, hour, minute, _) = local_parts(now);
    format!("{hour:02}:{minute:02}")
}

/// Parses an RFC3339 timestamp (with optional fractional seconds and offset)
/// into Unix seconds. Returns `None` for empty or invalid input.
pub fn parse_rfc3339_seconds(value: &str) -> Option<i64> {
    let text = value.trim();
    if text.len() < 19 {
        return None;
    }
    let bytes = text.as_bytes();
    if bytes[4] != b'-' || bytes[7] != b'-' || (bytes[10] != b'T' && bytes[10] != b' ') {
        return None;
    }
    if bytes[13] != b':' || bytes[16] != b':' {
        return None;
    }
    let year: i64 = text.get(0..4)?.parse().ok()?;
    if year <= 1 {
        return None;
    }
    let month: i64 = text.get(5..7)?.parse().ok()?;
    let day: i64 = text.get(8..10)?.parse().ok()?;
    let hour: i64 = text.get(11..13)?.parse().ok()?;
    let minute: i64 = text.get(14..16)?.parse().ok()?;
    let second: i64 = text.get(17..19)?.parse().ok()?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    let mut rest = &text[19..];
    if let Some(stripped) = rest.strip_prefix('.') {
        let digits = stripped
            .bytes()
            .take_while(|byte| byte.is_ascii_digit())
            .count();
        if digits == 0 {
            return None;
        }
        rest = &stripped[digits..];
    }
    let offset_seconds = if rest.is_empty() || rest == "Z" || rest == "z" {
        0
    } else if (rest.starts_with('+') || rest.starts_with('-')) && rest.len() == 6 {
        let sign = if rest.starts_with('-') { -1 } else { 1 };
        let off_hour: i64 = rest.get(1..3)?.parse().ok()?;
        let off_min: i64 = rest.get(4..6)?.parse().ok()?;
        sign * (off_hour * 3600 + off_min * 60)
    } else {
        return None;
    };
    let days = days_from_civil(year, month, day);
    Some(days * 86_400 + hour * 3600 + minute * 60 + second - offset_seconds)
}

/// Local wall-clock time for a timestamp in milliseconds since the epoch.
/// Used for connection sample/start labels.
pub fn format_local_time_ms(timestamp_ms: Option<i64>, lang: Lang) -> String {
    let Some(ms) = timestamp_ms else {
        return "—".into();
    };
    let (_, _, _, hour, minute, second) = local_parts(ms.div_euclid(1000));
    if lang == Lang::Zh {
        format!("{hour:02}:{minute:02}:{second:02}")
    } else {
        let suffix = if hour < 12 { "AM" } else { "PM" };
        let display = match hour % 12 {
            0 => 12,
            value => value,
        };
        format!("{display}:{minute:02}:{second:02} {suffix}")
    }
}

/// Local date/time label for a rule-set `updated_at` Unix timestamp.
pub fn format_local_datetime(seconds: i64, lang: Lang) -> String {
    let (year, month, day, hour, minute, second) = local_parts(seconds);
    if lang == Lang::Zh {
        format!("{year}/{month}/{day} {hour:02}:{minute:02}:{second:02}")
    } else {
        let suffix = if hour < 12 { "AM" } else { "PM" };
        let display = match hour % 12 {
            0 => 12,
            value => value,
        };
        format!("{month}/{day}/{year}, {display}:{minute:02}:{second:02} {suffix}")
    }
}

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
        assert_eq!(Page::ALL.len(), 13);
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
    fn dns_page_key_label_and_icon() {
        assert_eq!(Page::Dns.key(), "dns");
        assert_eq!(Page::parse("dns"), Some(Page::Dns));
        assert_eq!(Page::parse(" DNS "), Some(Page::Dns));
        assert_eq!(Page::Dns.label(Lang::Zh), "DNS");
        assert_eq!(Page::Dns.label(Lang::En), "DNS");
        assert_eq!(Page::Dns.nav_label(Lang::Zh), "DNS");
        assert_eq!(Page::Dns.nav_label(Lang::En), "DNS");
        assert_eq!(Page::Dns.icon(), IconName::Link);
        assert!(Page::ALL.contains(&Page::Dns));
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
    fn dns_record_formatting_helpers() {
        let record = DNSRecord {
            id: 1,
            timestamp: "2026-12-22T01:02:03Z".into(),
            domain: "example.com".into(),
            record_type: "A".into(),
            address: "203.0.113.7".into(),
            addresses: vec!["203.0.113.7".into(), "2001:db8::7".into()],
            policy: "auto".into(),
            adapter: "loopback".into(),
            transport: "doh".into(),
            provider: "AliDNS DoH".into(),
            server: "dns.alidns.com@223.5.5.5:443".into(),
            doh_path: "/dns-query".into(),
            cached: true,
            duration_ms: 12.5,
            success: true,
            ..Default::default()
        };
        let expected_time = format_local_time_ms(
            Some(parse_rfc3339_seconds("2026-12-22T01:02:03Z").unwrap() * 1000),
            Lang::En,
        );
        assert_eq!(
            format_dns_record_time(&record.timestamp, Lang::En),
            expected_time
        );
        assert_eq!(format_dns_record_time("", Lang::En), "—");
        assert_eq!(format_dns_latency(12.5), "13 ms");
        assert_eq!(format_dns_latency(0.4), "0.4 ms");
        assert_eq!(format_dns_latency(f64::NAN), "—");
        assert_eq!(format_dns_transport("doh"), "DoH");
        assert_eq!(format_dns_transport("dot"), "DoT");
        assert_eq!(format_dns_transport("udp"), "UDP");
        assert_eq!(format_dns_transport(""), "—");
        assert_eq!(dns_record_ips(&record), "203.0.113.7, 2001:db8::7");
        assert_eq!(dns_record_source_primary(&record), "AliDNS DoH");
        assert_eq!(
            dns_record_source_secondary(&record),
            "DoH · dns.alidns.com@223.5.5.5:443"
        );
        assert_eq!(dns_record_status_label(Lang::En, &record), "Cache hit");
        let details = format_dns_record_details(Lang::En, &record);
        for marker in [
            "Domain: example.com (A)",
            "Resolved: 203.0.113.7, 2001:db8::7",
            "DNS source: AliDNS DoH",
            "Protocol: DoH",
            "Path: /dns-query",
            "Latency: 13 ms",
            "Status: Cache hit",
        ] {
            assert!(
                details.contains(marker),
                "details missing {marker}: {details}"
            );
        }

        let mut legacy = record.clone();
        legacy.cached = false;
        legacy.success = false;
        legacy.transport = "udp".into();
        legacy.provider = "223.5.5.5".into();
        legacy.server = "223.5.5.5:53".into();
        legacy.error = "timeout".into();
        legacy.addresses.clear();
        legacy.address.clear();
        assert_eq!(format_dns_transport(&legacy.transport), "UDP");
        assert_eq!(dns_record_ips(&legacy), "—");
        assert_eq!(dns_record_source_primary(&legacy), "223.5.5.5");
        assert_eq!(dns_record_source_secondary(&legacy), "UDP · 223.5.5.5:53");
        assert_eq!(dns_record_status_label(Lang::En, &legacy), "Failed");
        let details = format_dns_record_details(Lang::En, &legacy);
        assert!(details.contains("Error: timeout"));
        assert!(details.contains("Status: Failed"));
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
}
