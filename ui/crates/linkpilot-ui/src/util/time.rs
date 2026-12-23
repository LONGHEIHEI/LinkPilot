//! Local wall-clock and RFC3339 timestamp parsing/formatting helpers.

use super::Lang;

pub(super) fn civil_from_days(days: i64) -> (i64, i64, i64) {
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

/// Local wall-clock time in 24-hour `HH:MM:SS` form, independent of locale.
/// Used for compact closed-connection ranges so English rows keep the same
/// width as Chinese without AM/PM suffixes.
pub fn format_local_clock_24(timestamp_ms: Option<i64>) -> String {
    let Some(ms) = timestamp_ms else {
        return "—".into();
    };
    let (_, _, _, hour, minute, second) = local_parts(ms.div_euclid(1000));
    format!("{hour:02}:{minute:02}:{second:02}")
}

/// Local wall-clock time for a timestamp in milliseconds since the epoch.
/// Used for connection sample/start labels.
pub fn format_local_time_ms(timestamp_ms: Option<i64>, lang: Lang) -> String {
    if lang == Lang::Zh {
        return format_local_clock_24(timestamp_ms);
    }
    let Some(ms) = timestamp_ms else {
        return "—".into();
    };
    let (_, _, _, hour, minute, second) = local_parts(ms.div_euclid(1000));
    let suffix = if hour < 12 { "AM" } else { "PM" };
    let display = match hour % 12 {
        0 => 12,
        value => value,
    };
    format!("{display}:{minute:02}:{second:02} {suffix}")
}

/// Formats an RFC3339 timestamp as a short local wall-clock time for compact
/// tables; raw or invalid values fall back to the trimmed original text and
/// empty/zero timestamps render as a dash.
pub fn format_local_timestamp(value: &str, lang: Lang) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.starts_with("0001-01-01") {
        return "—".into();
    }
    match parse_rfc3339_seconds(trimmed) {
        Some(seconds) => format_local_time_ms(Some(seconds * 1000), lang),
        None => trimmed.to_string(),
    }
}

/// Alias kept for clock-time call sites; shares the same parsing/fallback.
pub fn format_local_clock_time(value: &str, lang: Lang) -> String {
    format_local_timestamp(value, lang)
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
