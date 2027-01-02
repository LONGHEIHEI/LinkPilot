//! Concatenated production source views for source-guard unit tests.
//!
//! Guards that inspect module source text scan every split module file in
//! original source order so splitting a module never silently bypasses them.

fn join(parts: &[&str]) -> String {
    parts.join("\n")
}

pub(crate) fn design_source() -> String {
    join(&[
        include_str!("design/tokens.rs"),
        include_str!("design/theme.rs"),
        include_str!("design/layout.rs"),
        include_str!("design/components.rs"),
    ])
}

pub(crate) fn util_source() -> String {
    join(&[
        include_str!("util/mod.rs"),
        include_str!("util/adapters.rs"),
        include_str!("util/formatting.rs"),
        include_str!("util/validation.rs"),
        include_str!("util/widgets.rs"),
        include_str!("util/image.rs"),
        include_str!("util/time.rs"),
        include_str!("util/traffic.rs"),
        include_str!("util/dns.rs"),
        include_str!("util/plugins.rs"),
        include_str!("util/routing_match.rs"),
        include_str!("util/routing_tools.rs"),
    ])
}

pub(crate) fn main_source() -> String {
    join(&[
        include_str!("main.rs"),
        include_str!("app/state.rs"),
        include_str!("app/config.rs"),
        include_str!("app/backend.rs"),
        include_str!("app/runtime.rs"),
        include_str!("app/routing.rs"),
        include_str!("app/routing_actions.rs"),
        include_str!("app/routing_tools.rs"),
        include_str!("app/rulesets.rs"),
        include_str!("app/connections.rs"),
        include_str!("app/scheduling.rs"),
        include_str!("app/traffic.rs"),
        include_str!("app/appearance_ui.rs"),
        include_str!("app/messages.rs"),
        include_str!("app/operations.rs"),
        include_str!("app/plugins.rs"),
        include_str!("app/shell.rs"),
        include_str!("app/controls.rs"),
        include_str!("app/throttle.rs"),
        include_str!("app/tray.rs"),
        include_str!("app/mod.rs"),
    ])
}

pub(crate) fn pages_source() -> String {
    join(&[
        include_str!("pages/routing.rs"),
        include_str!("pages/connections.rs"),
        include_str!("pages/rulesets.rs"),
        include_str!("pages/overview.rs"),
        include_str!("pages/blocked.rs"),
        include_str!("pages/plugins.rs"),
        include_str!("pages/mod.rs"),
    ])
}

pub(crate) fn pages_parity_source() -> String {
    join(&[
        include_str!("pages_parity/connections.rs"),
        include_str!("pages_parity/connections_quick_rule.rs"),
        include_str!("pages_parity/connections_stats.rs"),
        include_str!("pages_parity/connections_rows.rs"),
        include_str!("pages_parity/routing.rs"),
        include_str!("pages_parity/routing_dialogs.rs"),
        include_str!("pages_parity/routing_tools.rs"),
        include_str!("pages_parity/rulesets.rs"),
        include_str!("pages_parity/traffic.rs"),
        include_str!("pages_parity/mod.rs"),
    ])
}

pub(crate) fn pages_tools_source() -> String {
    join(&[
        include_str!("pages_tools/diagnostics.rs"),
        include_str!("pages_tools/health.rs"),
        include_str!("pages_tools/mtu.rs"),
        include_str!("pages_tools/mcp.rs"),
        include_str!("pages_tools/network_check.rs"),
        include_str!("pages_tools/mod.rs"),
    ])
}

pub(crate) fn pages_prefs_source() -> String {
    join(&[
        include_str!("pages_prefs/validation.rs"),
        include_str!("pages_prefs/appearance_validation.rs"),
        include_str!("pages_prefs/settings.rs"),
        include_str!("pages_prefs/dns.rs"),
        include_str!("pages_prefs/appearance.rs"),
        include_str!("pages_prefs/about.rs"),
        include_str!("pages_prefs/mod.rs"),
    ])
}
