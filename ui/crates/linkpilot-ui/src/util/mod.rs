//! Shared pure helpers for the LinkPilot CPUI Phase 1 shell.
//!
//! Kept free of backend state so the parsing/formatting logic can be unit
//! tested without spawning the Go backend.

use cpui::IconName;
use linkpilot_ipc::IpcError;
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
    Traffic,
    Blocked,
    Routing,
    RuleSets,
    Dns,
    Diagnostics,
    Plugins,
    Settings,
}

impl Page {
    /// Every page, including pages hidden from the sidebar but still reachable
    /// through legacy deep links. Used by tests that cover all pages.
    #[cfg(test)]
    pub const ALL: [Page; 10] = [
        Page::Overview,
        Page::Connections,
        Page::Traffic,
        Page::Blocked,
        Page::Routing,
        Page::RuleSets,
        Page::Dns,
        Page::Diagnostics,
        Page::Plugins,
        Page::Settings,
    ];

    /// Pages rendered in the expanded and compact sidebar, in display order.
    /// RuleSets is intentionally omitted while its page and deep-link routes
    /// remain supported.
    pub const SIDEBAR: [Page; 9] = [
        Page::Overview,
        Page::Connections,
        Page::Traffic,
        Page::Blocked,
        Page::Routing,
        Page::Dns,
        Page::Diagnostics,
        Page::Plugins,
        Page::Settings,
    ];

    #[cfg(test)]
    pub fn key(self) -> &'static str {
        match self {
            Page::Overview => "overview",
            Page::Connections => "connections",
            Page::Traffic => "traffic",
            Page::Blocked => "blocked",
            Page::Routing => "routing",
            Page::RuleSets => "rulesets",
            Page::Dns => "dns",
            Page::Diagnostics => "diagnostics",
            Page::Plugins => "plugins",
            Page::Settings => "settings",
        }
    }

    pub fn parse(value: &str) -> Option<Page> {
        match value.trim().to_ascii_lowercase().as_str() {
            "overview" | "home" => Some(Page::Overview),
            "connections" => Some(Page::Connections),
            "traffic" | "stats" | "traffic-stats" | "traffic_stats" | "statistics" => {
                Some(Page::Traffic)
            }
            "blocked" | "blocked-domains" | "blocked_domains" => Some(Page::Blocked),
            "routing" => Some(Page::Routing),
            "rulesets" | "rules" | "rule-sets" | "rule_sets" => Some(Page::RuleSets),
            "dns" => Some(Page::Dns),
            // Health and MTU live as tabs inside the merged Diagnostics page;
            // their legacy aliases open that page on the matching tab.
            "diagnostics" | "health" | "tun" | "wfp" | "mtu" => Some(Page::Diagnostics),
            "plugins" | "plugin" | "extensions" => Some(Page::Plugins),
            // Appearance, About & Updates and MCP live as tabs inside
            // Settings; their legacy aliases open Settings on the matching tab.
            "settings" | "appearance" | "about" | "updates" | "update" | "mcp" | "ai"
            | "assistant" => Some(Page::Settings),
            _ => None,
        }
    }

    pub fn icon(self) -> IconName {
        match self {
            Page::Overview => IconName::Home,
            Page::Connections => IconName::Plug,
            Page::Traffic => IconName::History,
            Page::Blocked => IconName::Shield,
            Page::Routing => IconName::Globe,
            Page::RuleSets => IconName::Layers,
            Page::Dns => IconName::Link,
            Page::Diagnostics => IconName::Wrench,
            Page::Plugins => IconName::Modules,
            Page::Settings => IconName::Settings,
        }
    }

    /// Sidebar page label. Every Chinese label is four characters so the
    /// sidebar reads as one consistent list without group headings.
    pub fn label(self, lang: Lang) -> &'static str {
        match self {
            Page::Overview => tr(lang, "应用概览", "App Overview"),
            Page::Connections => tr(lang, "活动连接", "Active Connections"),
            Page::Traffic => tr(lang, "流量统计", "Traffic Stats"),
            Page::Blocked => tr(lang, "拦截域名", "Blocked Domains"),
            Page::Routing => tr(lang, "路由管理", "Route Management"),
            Page::RuleSets => tr(lang, "规则订阅", "Rule Subscriptions"),
            Page::Dns => tr(lang, "域名解析", "DNS Resolver"),
            Page::Diagnostics => tr(lang, "系统诊断", "System Diagnostics"),
            Page::Plugins => tr(lang, "插件管理", "Plugin Management"),
            Page::Settings => tr(lang, "系统设置", "System Settings"),
        }
    }

    /// Sidebar navigation label.
    pub fn nav_label(self, lang: Lang) -> &'static str {
        self.label(lang)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    pub source: String,
    pub kind: String,
    pub level: EventLevel,
    pub message: String,
    pub detail: String,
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

mod adapters;
mod dns;
mod events;
mod formatting;
mod image;
mod plugins;
mod routing_match;
mod routing_tools;
mod time;
mod traffic;
mod validation;
mod widgets;

pub use adapters::*;
pub use dns::*;
pub use events::*;
pub use formatting::*;
pub use image::*;
pub use plugins::*;
pub use routing_match::*;
pub use routing_tools::*;
pub use time::*;
pub use traffic::*;
pub use validation::*;
pub use widgets::*;

#[cfg(test)]
mod plugins_tests;
#[cfg(test)]
mod tests;
