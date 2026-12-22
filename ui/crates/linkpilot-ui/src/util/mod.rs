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

mod dns;
mod formatting;
mod image;
mod routing_match;
mod time;
mod validation;
mod widgets;

pub use dns::*;
pub use formatting::*;
pub use image::*;
pub use routing_match::*;
pub use time::*;
pub use validation::*;
pub use widgets::*;

#[cfg(test)]
mod tests;
