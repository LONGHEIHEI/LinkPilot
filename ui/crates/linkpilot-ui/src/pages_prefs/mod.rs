//! Preference pages: Settings, DNS, Appearance and About & Updates.
//!
//! Validation mirrors the Go backend rules in `desktop/internal/services`
//! (`validateSettings`, `normalizeDNSSettings`, `AppearanceService.Save`) so bad
//! input is rejected before an RPC is sent. Writes go through the shell's
//! `WriteQueue` via `begin_settings_save` / `begin_appearance_save`; startup
//! and updater actions use their dedicated Phase 1 methods.

mod about;
mod appearance;
mod appearance_validation;
mod dns;
mod settings;
mod validation;

pub(crate) use validation::*;

#[cfg(test)]
mod tests;
