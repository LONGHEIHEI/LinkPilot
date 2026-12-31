//! HypoMux parity renderers for Connections, Routing and Rule Sets.
//!
//! State and mutations live in the root `UiApp`; these renderers snapshot what
//! they need, collect user intents while drawing, and apply them after the
//! closures release their borrows.

mod connections;
mod connections_quick_rule;
mod connections_rows;
mod connections_stats;
mod routing;
mod routing_dialogs;
mod routing_tools;
mod rulesets;
mod traffic;

#[cfg(test)]
mod tests;
