//! LinkPilot desktop shell: application state, backend IPC and CPUI rendering.
//!
//! The shell runs a pure CPU-rendered CPUI window backed by the Go headless
//! backend over newline-delimited JSON-RPC on stdin/stdout. State lives in
//! `UiApp`; backend transactions are started as `LoadKind` fetches or `OpTag`
//! operations and applied when their replies arrive on the message channel.

mod appearance_ui;
mod backend;
mod config;
mod connections;
mod controls;
mod messages;
mod operations;
mod plugins;
mod routing;
mod routing_actions;
mod routing_tools;
mod rulesets;
mod runtime;
mod scheduling;
mod shell;
mod state;
mod throttle;
mod traffic;
mod tray;

use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use cpui::{
    App, AppControl, Appearance, Bitmap, Color, IconName, Locale, Options, Style, Theme, Tone, Ui,
    Waker, Window,
};
use cpui_desktop::{Acquired, SingleInstance, Tray, TrayEvent, TrayItem, TrayMenu};
use linkpilot_ipc::{
    AdapterView, AppSettings, AppearanceDocument, AutostartStatus, BackendClient, BackendConfig,
    BackendEvent, BlockedDomainSnapshot, DNSCacheSnapshot, DNSClearRecordsResult,
    DNSDeleteCacheEntryResult, DNSRecord, DNSRecordsQuery, DNSRecordsSnapshot, DNSStatusSnapshot,
    DNSTestResolveResult, EngineSnapshot, EventNotification, HandshakeResult, IpcError,
    LogEntryEvent, NetworkDiagnosis, NetworkRepairResult, Outbound, PluginCatalog,
    PluginCatalogPlugin, PluginConfigApplyResult, PluginConfigPreview, PluginConfigRestoreResult,
    PluginInfo, PluginRepositoryInfo,
    PluginRepositoryInstallResult, PluginRepositoryRefreshResult, PluginRoutingApplyResult,
    PluginRoutingPreview, PluginTrustedKey, PluginURLRewritePreview, PluginUninstallPreview,
    PluginUninstallResult, PluginUpdateInfo, RoutingAnalyzeResult, RoutingConfigInput,
    RoutingDiffConfigInput, RoutingDiffResult, RoutingDiffRule, RoutingRule, RoutingSimulateResult,
    RoutingSnapshot, RoutingTestMatchResult, SettingsSnapshot, SystemAbout,
    TrafficClosedConnection, TrafficStatsSnapshot, UpdateDownloadOptions, WriteQueue,
};
use serde::Serialize;
use serde_json::{json, Value};

use crate::appearance::{self, AppearanceVisual, BackgroundSource};
use crate::design;
use crate::dwm::{self, DwmApplyReport, DwmPlan};
use crate::models::*;
use crate::pages;
use crate::util::*;

pub(crate) use backend::*;
pub(crate) use config::*;
#[cfg(test)]
pub(crate) use runtime::initial_page_and_tab;
#[cfg(test)]
pub(crate) use scheduling::SchedulingAdapterSnapshot;
#[cfg(test)]
pub(crate) use scheduling::SchedulingSnapshot;
pub(crate) use scheduling::SchedulingState;
pub(crate) use state::*;
pub(crate) use throttle::*;

#[cfg(test)]
mod plugins_tests;
#[cfg(test)]
mod tests;

/// Builds CPUI options, acquires the single-instance lock and runs the shell.
pub(crate) fn run() -> Result<(), cpui::Error> {
    let silent = std::env::args().any(|arg| arg == "--silent");
    let (instance, instance_error) = match SingleInstance::acquire(APP_ID) {
        Ok(Acquired::Held(instance)) => (Some(instance), None),
        Ok(Acquired::Forwarded) => return Ok(()),
        Err(error) => (None, Some(format!("{error}"))),
    };
    let mut options = Options::new("LinkPilot")
        .size(1280, 820)
        .min_size(940, 620)
        .centered()
        .decorations(false)
        .transparent(true)
        .visible(!silent)
        .themes(light_theme(), dark_theme())
        .app_id(APP_ID);
    if let Some(icon) = tray_icon() {
        options = options.icon(icon);
    }
    cpui::run(options, UiApp::new(instance, instance_error))
}
