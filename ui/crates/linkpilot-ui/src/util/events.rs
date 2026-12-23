//! Recent diagnostics-event normalization, localization and shared pagination
//! bounds.
//!
//! The Diagnostics page shows backend activity (structured `logs.entry` support
//! log records and meaningful state-change topics) as bounded newest-first
//! rows. Internal `logs.changed` notifications only trigger a log refresh and
//! are filtered before reaching this model.

use linkpilot_ipc::{EventNotification, LogEntryEvent};

use super::{format_local_clock_time, summarize_json, tr, truncate_chars, EventLogEntry, Lang};

/// Upper bound for retained recent-event rows in the Diagnostics page.
pub const MAX_RECENT_EVENTS: usize = 100;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EventLevel {
    #[default]
    Info,
    Success,
    Warning,
    Error,
}

impl EventLevel {
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "error" | "danger" | "fatal" => EventLevel::Error,
            "warn" | "warning" => EventLevel::Warning,
            "success" | "ok" => EventLevel::Success,
            _ => EventLevel::Info,
        }
    }

    pub fn label(self, lang: Lang) -> &'static str {
        match self {
            EventLevel::Info => tr(lang, "信息", "Info"),
            EventLevel::Success => tr(lang, "成功", "Success"),
            EventLevel::Warning => tr(lang, "警告", "Warning"),
            EventLevel::Error => tr(lang, "错误", "Error"),
        }
    }
}

/// Shared clamped pagination bounds for client-side lists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PageBounds {
    pub total: usize,
    pub page: usize,
    pub pages: usize,
    pub start: usize,
    pub end: usize,
}

pub fn page_bounds(total: usize, requested_page: usize, page_size: usize) -> PageBounds {
    let page_size = page_size.max(1);
    let pages = total.div_ceil(page_size);
    let page = if pages == 0 {
        0
    } else {
        requested_page.min(pages - 1)
    };
    let start = page.saturating_mul(page_size).min(total);
    let end = start.saturating_add(page_size).min(total);
    PageBounds {
        total,
        page,
        pages,
        start,
        end,
    }
}

/// Localized display name for an event/backend source category.
pub fn event_source_label(lang: Lang, source: &str) -> String {
    let trimmed = source.trim();
    let key = trimmed.to_ascii_lowercase();
    match key.as_str() {
        "engine" => tr(lang, "引擎", "Engine").to_string(),
        "engine_start" => tr(lang, "引擎启动", "Engine start").to_string(),
        "diagnostics" => tr(lang, "诊断", "Diagnostics").to_string(),
        "adapter_diagnostic" => tr(lang, "网卡诊断", "Adapter diagnostics").to_string(),
        "tun_preflight" => tr(lang, "TUN 预检", "TUN preflight").to_string(),
        "tun_dns" | "tun_egress" | "tun_address" | "tun_compatibility" | "tun_connectivity"
        | "tun_network" => tr(lang, "TUN 网络", "TUN network").to_string(),
        "dns_compatibility" | "dns_cache" => {
            tr(lang, "DNS 兼容与缓存", "DNS compatibility").to_string()
        }
        "wfp_compatibility" => tr(lang, "WFP 兼容", "WFP compatibility").to_string(),
        "system_proxy" => tr(lang, "系统代理", "System proxy").to_string(),
        "auto_start" => tr(lang, "自动启动", "Autostart").to_string(),
        "hotspot" => tr(lang, "热点", "Hotspot").to_string(),
        "steam_cdn" => "Steam CDN".to_string(),
        "settings" => tr(lang, "设置", "Settings").to_string(),
        "routing" => tr(lang, "路由", "Routing").to_string(),
        "rulesets" => tr(lang, "规则集", "Rule sets").to_string(),
        "blockeddomains" => tr(lang, "拦截域名", "Blocked Domains").to_string(),
        "appearance" => tr(lang, "外观", "Appearance").to_string(),
        "updater" => tr(lang, "更新", "Updates").to_string(),
        "logs" => tr(lang, "日志", "Logs").to_string(),
        "log" | "support_log" => tr(lang, "支持日志", "Support log").to_string(),
        _ if trimmed.is_empty() => "—".into(),
        _ => trimmed.to_string(),
    }
}

fn event_topic_parts(topic: &str) -> (String, String) {
    let trimmed = topic.trim();
    if let Some((source, kind)) = trimmed.split_once('.') {
        if !source.is_empty() && !kind.is_empty() {
            return (source.to_string(), kind.to_string());
        }
    }
    ("backend".into(), trimmed.to_string())
}

fn event_data_string(value: &serde_json::Value, key: &str) -> String {
    value
        .get(key)
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string()
}

fn event_notification_message(topic: &str, data: &serde_json::Value) -> String {
    let message = match topic {
        "diagnostics.progress" | "diagnostics.result" => {
            let mut parts = Vec::new();
            let state = event_data_string(data, "state");
            if !state.is_empty() {
                parts.push(state);
            }
            let total = data
                .get("total")
                .and_then(serde_json::Value::as_i64)
                .unwrap_or(0);
            let completed = data
                .get("completed")
                .and_then(serde_json::Value::as_i64)
                .unwrap_or(0);
            if total > 0 {
                parts.push(format!("{completed}/{total}"));
            }
            let error = event_data_string(data, "error");
            if !error.is_empty() {
                parts.push(error);
            }
            if parts.is_empty() {
                summarize_json(data, 160)
            } else {
                truncate_chars(&parts.join(" · "), 160)
            }
        }
        "updater.progress" => {
            let mut parts = Vec::new();
            let state = event_data_string(data, "state");
            if !state.is_empty() {
                parts.push(state);
            }
            let total = data
                .get("total")
                .and_then(serde_json::Value::as_i64)
                .unwrap_or(0);
            let downloaded = data
                .get("downloaded")
                .and_then(serde_json::Value::as_i64)
                .unwrap_or(0);
            if total > 0 {
                parts.push(format!("{downloaded}/{total}"));
            }
            let message = event_data_string(data, "message");
            if !message.is_empty() {
                parts.push(message);
            }
            if parts.is_empty() {
                summarize_json(data, 160)
            } else {
                truncate_chars(&parts.join(" · "), 160)
            }
        }
        "engine.status" => {
            let phase = event_data_string(data, "phase");
            let mode = event_data_string(data, "mode");
            let mut parts = Vec::new();
            if !phase.is_empty() {
                parts.push(phase);
            }
            if !mode.is_empty() {
                parts.push(mode);
            }
            if parts.is_empty() {
                summarize_json(data, 160)
            } else {
                parts.join(" · ")
            }
        }
        _ => summarize_json(data, 160),
    };
    truncate_chars(&message, 200)
}

fn event_notification_level(data: &serde_json::Value) -> EventLevel {
    let mut haystack = String::new();
    if let Some(object) = data.as_object() {
        for key in ["level", "status", "state", "result", "error", "message"] {
            if let Some(value) = object.get(key).and_then(serde_json::Value::as_str) {
                if !value.trim().is_empty() {
                    haystack.push(' ');
                    haystack.push_str(&value.to_lowercase());
                }
            }
        }
    }
    if haystack.is_empty() {
        haystack = summarize_json(data, 400).to_lowercase();
    }
    for word in [
        "fail",
        "error",
        "fatal",
        "panic",
        "timeout",
        "canceled",
        "cancelled",
        "denied",
        "unreachable",
        "错误",
        "失败",
        "异常",
        "超时",
        "回滚",
        "中断",
        "拒绝",
    ] {
        if haystack.contains(word) {
            return EventLevel::Error;
        }
    }
    for word in [
        "warn",
        "incomplete",
        "skipped",
        "fallback",
        "retry",
        "notice",
        "degraded",
        "unavailable",
        "unverified",
        "警告",
        "回退",
        "跳过",
        "不完整",
        "兼容",
        "降级",
    ] {
        if haystack.contains(word) {
            return EventLevel::Warning;
        }
    }
    for word in [
        "success",
        "succeeded",
        "completed",
        "complete",
        "ready",
        "started",
        "running",
        "healthy",
        "成功",
        "完成",
        "正常",
        "已启动",
        "就绪",
    ] {
        if haystack.contains(word) {
            return EventLevel::Success;
        }
    }
    EventLevel::Info
}

/// Converts a structured `logs.entry` payload into the recent-events model.
pub fn log_entry_event_entry(seq: u64, emitted_at: &str, entry: &LogEntryEvent) -> EventLogEntry {
    let source = if entry.source.trim().is_empty() {
        "log".to_string()
    } else {
        entry.source.trim().to_string()
    };
    let kind = if entry.event.trim().is_empty() {
        "log".to_string()
    } else {
        entry.event.trim().to_string()
    };
    let message = if entry.message.trim().is_empty() {
        kind.clone()
    } else {
        entry.message.trim().to_string()
    };
    let time = if entry.time.trim().is_empty() {
        emitted_at.trim().to_string()
    } else {
        entry.time.trim().to_string()
    };
    EventLogEntry {
        seq,
        topic: "logs.entry".into(),
        emitted_at: time,
        source,
        kind,
        level: EventLevel::parse(&entry.level),
        message: truncate_chars(&message, 240),
        detail: String::new(),
    }
}

/// Converts any other meaningful backend event into the recent-events model.
pub fn notification_event_entry(event: &EventNotification) -> EventLogEntry {
    let (source, kind) = event_topic_parts(&event.topic);
    EventLogEntry {
        seq: event.seq,
        topic: event.topic.clone(),
        emitted_at: event.emitted_at.clone(),
        source,
        kind,
        level: event_notification_level(&event.data),
        message: event_notification_message(&event.topic, &event.data),
        detail: summarize_json(&event.data, 2000),
    }
}

/// Full tooltip/assistive description for one recent-event row.
pub fn event_entry_tooltip(lang: Lang, entry: &EventLogEntry) -> String {
    let timestamp = if entry.emitted_at.trim().is_empty() {
        "—"
    } else {
        entry.emitted_at.as_str()
    };
    let mut lines = vec![
        format!("{}: {}", tr(lang, "事件", "Event"), entry.topic),
        format!("{}: {timestamp}", tr(lang, "时间", "Time")),
        format!(
            "{}: {} · {} · {}",
            tr(lang, "来源", "Source"),
            event_source_label(lang, &entry.source),
            entry.kind,
            entry.level.label(lang)
        ),
        format!("{}: {}", tr(lang, "消息", "Message"), entry.message),
    ];
    if !entry.detail.trim().is_empty() && entry.detail.trim() != entry.message.trim() {
        lines.push(format!("{}: {}", tr(lang, "详情", "Details"), entry.detail));
    }
    lines.join("\n")
}

/// Concise accessible name for one recent-event row.
pub fn event_entry_aria_label(lang: Lang, entry: &EventLogEntry) -> String {
    format!(
        "{} #{} · {} · {} · {}",
        tr(lang, "事件", "Event"),
        entry.seq,
        entry.level.label(lang),
        event_source_label(lang, &entry.source),
        truncate_chars(&entry.message, 80)
    )
}

/// Local display clock used by recent-event rows.
pub fn event_display_time(time: &str, lang: Lang) -> String {
    format_local_clock_time(time, lang)
}
