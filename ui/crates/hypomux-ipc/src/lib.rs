//! `hypomux-ipc` — stdio JSON-RPC 2.0 / JSONL client for the HypoMux headless
//! Go backend introduced in CPUI Phase 0.
//!
//! - Transport: newline-delimited JSON on stdin/stdout; stderr is log-only.
//! - Framing: one JSON object per line, max request line 8 MiB on the backend.
//! - Lifecycle: spawn -> `system.handshake` -> requests / `event`s ->
//!   `system.shutdown` (or stdin EOF) -> exit.
//! - Concurrency: requests are independent; the backend handles them in
//!   parallel. A per-request `timeout_ms` expires on the backend and on the
//!   client (which also sends `$/cancel`).
//! - Large payloads: never inline; both sides exchange file paths and the
//!   owning process reads/writes the file.
//!
//! See `docs/cpui-phase0.md` for the full protocol description.

mod client;
mod error;
mod types;

pub use client::{
    discover_backend, BackendClient, BackendConfig, DEFAULT_TIMEOUT, MAX_TIMEOUT,
};
pub use error::{IpcError, RpcError};
pub use types::{
    AdapterView, AppearanceDocument, AppSettings, BackendEvent, BlockedDomainEntry,
    BlockedDomainSnapshot, ConfigMigrationStatus, EngineSnapshot, EventNotification,
    HandshakeResult, Outbound, PingResult, RoutingRule, RoutingSnapshot, SettingsSnapshot,
    PROTOCOL_VERSION, CLIENT_NAME,
};
