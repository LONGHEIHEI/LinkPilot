//! Page renderers: Overview, Connections, Blocked Domains, Routing, Rule Sets.
//!
//! Every page renders from state loaded over the Phase 1 backend and submits
//! mutations through `UiApp::start_op`, keeping input handling and writes in
//! the same places so the real vertical slice is exercised end to end.

mod blocked;
mod connections;
mod overview;
mod plugins;
mod routing;
mod rulesets;

pub(crate) use connections::*;
pub(crate) use overview::overview_engine_phase_display;
pub(crate) use routing::*;
pub(crate) use rulesets::*;

pub(crate) use crate::design::{alert_error, field_label, loading_row};

#[cfg(test)]
mod tests;
