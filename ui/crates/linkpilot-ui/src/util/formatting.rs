//! Generic text, byte, speed and timestamp formatting helpers.

use linkpilot_ipc::BlockedDomainEntry;
use serde_json::Value;

use super::time::civil_from_days;
use super::{tr, Lang};

pub fn truncate_chars(text: &str, max: usize) -> String {
    let mut out: String = text.chars().take(max).collect();
    if text.chars().count() > max {
        out.push('…');
    }
    out
}

/// Display-layer localization for raw backend runtime state tokens. English
/// keeps the original token, Chinese maps known tokens and passes unknown
/// values through unchanged so backend values are never hidden.
pub fn localize_runtime_state(lang: Lang, value: &str) -> String {
    let trimmed = value.trim();
    if lang == Lang::En {
        return trimmed.to_string();
    }
    let zh = match trimmed.to_ascii_lowercase().as_str() {
        "running" => "运行中",
        "starting" => "启动中",
        "stopping" => "停止中",
        "stopped" => "已停止",
        "degraded" => "降级",
        "idle" => "空闲",
        "ready" => "已就绪",
        "not ready" => "未就绪",
        "completed" => "已完成",
        "error" => "错误",
        "failed" => "失败",
        "core ok" => "核心正常",
        "core offline" => "核心离线",
        "proxy" => "系统代理",
        "weighted" => "加权",
        "baseline" => "基线",
        "solid" | "opaque" => "纯色",
        "transparent" => "透明",
        "mica" => "云母",
        "mica-alt" => "云母 (Alt)",
        "acrylic" => "亚克力",
        "blur" => "模糊",
        "system" => "系统",
        "repaired" => "已修复",
        "not repaired" => "未修复",
        "available" => "可用",
        "limited" => "受限",
        "ok" => "正常",
        "fail" => "失败",
        _ => return trimmed.to_string(),
    };
    zh.to_string()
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

/// Compact elapsed duration as `h:mm:ss` once an hour is reached, otherwise
/// `m:ss`. Negative values clamp to zero.
pub fn format_duration_seconds(seconds: i64) -> String {
    let seconds = seconds.max(0);
    let hours = seconds / 3600;
    let minutes = (seconds % 3600) / 60;
    let remaining = seconds % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{remaining:02}")
    } else {
        format!("{minutes}:{remaining:02}")
    }
}

/// Formats a millisecond duration with [`format_duration_seconds`].
pub fn format_duration_ms(duration_ms: i64) -> String {
    format_duration_seconds(duration_ms / 1000)
}

/// Unified byte formatter for traffic totals, connection rows and summaries:
/// whole bytes below 1 KiB, otherwise one decimal in `KB`/`MB`/`GB`.
pub fn format_bytes(bytes: i64) -> String {
    let value = bytes.max(0) as f64;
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
