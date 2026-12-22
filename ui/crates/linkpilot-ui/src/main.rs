//! LinkPilot desktop shell on CPUI 0.4.0 (Phase 1 application).
//!
//! Thin entrypoint: boots the CPUI application in `app`, which owns shell
//! state, backend IPC, operations and rendering.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod appearance;
mod design;
mod dwm;
mod markdown;
mod models;
mod pages;
mod pages_parity;
mod pages_prefs;
mod pages_tools;
mod util;

#[cfg(test)]
mod test_sources;

pub(crate) use app::*;

fn main() -> Result<(), cpui::Error> {
    app::run()
}
