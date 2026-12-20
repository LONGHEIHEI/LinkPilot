# HypoMux CPUI UI (Phase 0)

This directory contains the Phase 0 CPUI 0.4.0 Rust UI workspace and the
evaluation proof of concept for replacing the Wails + WebView desktop shell
with a CPU-rendered CPUI shell backed by a headless Go process.

The full Phase 0 report (measurements, PoC matrix, IME record, limitations and
Phase 1 recommendations) is in [`../docs/cpui-phase0.md`](../docs/cpui-phase0.md).
The IPC contract is documented in detail in that report and summarised below.

## Workspace layout

| Path | Purpose |
| --- | --- |
| `Cargo.toml`, `Cargo.lock` | Workspace and committed lockfile. CPUI crates are pinned to exactly `=0.4.0`. |
| `crates/hypomux-ipc/` | JSON-RPC-over-JSONL stdio client (`BackendClient`, `IpcError`), wire types, mock backend binary and integration tests. |
| `crates/hypomux-ui/` | Minimal Phase 0 `hypomux-ui` shell: borderless custom title bar, light/dark and zh/en switching, real backend data pages, Blocked Domains mutations, IME smoke-test card. |
| `crates/hypomux-poc/` | Standalone evaluation PoC: DWM backdrop + frosted-panel approximation, Markdown/GFM, QR codes, tray icon/menu, Live2D research page. |
| `target/` | Cargo build output (ignored by git). |

The Go headless backend lives outside this workspace:

- `desktop/cmd/hypomux-backend/` — entry point; logs to stderr, protocol frames on stdout.
- `desktop/internal/headless/` — stdio JSONL server and the service graph reusing the real `desktop/internal/services` implementations.

## Toolchain

- Rust 1.89+ (verified with `rustc 1.100.1` / `cargo 1.100.1`) with the MSVC toolchain and Windows 10/11 SDK.
- Go 1.26+ for `desktop/` (verified with `go 1.27.5`, Windows amd64).
- No Node.js/npm/Wails tooling is required for Phase 0.

`cpui`, `cpui-desktop` and `cpui-icons` are pinned to `=0.4.0` in
`ui/Cargo.toml`; `ui/Cargo.lock` is committed.

## Build and test

From the repository root, PowerShell:

```powershell
# 1. Real Go headless backend (gitignored output path expected by the UI discovery order).
Set-Location desktop
go test ./internal/headless -count=1 -timeout 90s
go build -o bin\hypomux-backend.exe ./cmd/hypomux-backend

# 2. Rust workspace: IPC tests, UI and PoC release binaries.
Set-Location ..\ui
cargo test --workspace
cargo build --workspace --release
```

Notes:

- `go build ./...` inside `desktop/` currently fails on the pre-existing
  `//go:embed all:frontend/dist` in `desktop/main.go` because
  `desktop/frontend/dist` is not built in this repository state. The headless
  backend and `desktop/internal/headless` build and test cleanly on their own.
- `desktop/` has no Wails/WebView dependency in the headless path; the Wails
  entry point is left untouched and still requires a frontend build.
- Release outputs:
  - `desktop/bin/hypomux-backend.exe`
  - `ui/target/release/hypomux-ui.exe`
  - `ui/target/release/hypomux-poc.exe`
  - `ui/target/release/hypomux-mock-backend.exe` (test fixture)

## Running

```powershell
$env:HYPOMUX_BACKEND = "C:\path\to\HypoMux\desktop\bin\hypomux-backend.exe"
$env:HYPOMUX_DATA_DIR = "C:\path\to\fixture-or-profile-dir"
.\ui\target\release\hypomux-ui.exe
```

`HYPOMUX_DATA_DIR` is inherited by the backend process and selects which
profile directory `desktop/internal/services` reads/writes. If unset, the
services use their normal platform default.

Environment variables:

| Variable | Used by | Meaning |
| --- | --- | --- |
| `HYPOMUX_BACKEND` | UI / tests | Absolute path to `hypomux-backend.exe`. If unset, the client searches next to the running executable, the repository `desktop/bin/` layout and the working directory (`BackendConfig::from_env` / `discover_backend`). |
| `HYPOMUX_DATA_DIR` | Backend | Profile data directory for the reused HypoMux services. |
| `HYPOMUX_IPC_DEBUG` | Client | When set, prints line-level IPC diagnostics to stderr. |
| `HYPOMUX_UI_PAGE` | UI (debug) | Initial page: `overview` (default), `blocked`, `routing`, `settings`. |
| `HYPOMUX_UI_DARK` | UI (debug) | `1`/`true`/`yes` starts in the dark theme. |
| `HYPOMUX_UI_LANG` | UI (debug) | `zh` or `en` forces the initial shell language and marks it user-selected so the backend settings do not override it. |
| `HYPOMUX_POC_TAB` | PoC (debug) | Initial tab: `backdrop` (default), `markdown`, `qr`, `tray`, `live2d`. |
| `HYPOMUX_POC_DARK` | PoC (debug) | `1`/`true`/`yes` starts in the dark theme. |

The UI/PoC debug selectors exist so automated screenshot runs can land on a
given page/theme without pointer input on a headless host. Normal launches use
their defaults.

## IPC summary (protocol version 1)

Canonical details, error codes and lifecycle rules are in
[`../docs/cpui-phase0.md`](../docs/cpui-phase0.md); this is the quick reference.

- Transport: UTF-8 newline-delimited JSON on the backend's stdin/stdout. One
  JSON object per line. Max line size 8 MiB (`MaxRequestBytes`); oversized
  lines are drained and rejected with `-32600` / `request_too_large` without
  corrupting the stream. Backend logs go to stderr only.
- Requests: `{"jsonrpc":"2.0","id":<u64>|string,"method":"...","params":...,"timeout_ms":N}`.
  The Rust client sends numeric ids starting at 1. Missing/`null` ids are
  notifications and receive no response.
- Responses: `{"jsonrpc":"2.0","id":...,"result":...}` or
  `{"jsonrpc":"2.0","id":...,"error":{"code":...,"message":"...","data":{"kind":"...",...}}}`.
- Handshake: the first call must be `system.handshake` with
  `protocol_version: 1`, `client_name`, `client_version`. Until it succeeds,
  only `system.handshake`, `system.ping` and `system.shutdown` are accepted;
  other methods return `-32003 handshake_required`. A wrong protocol version
  returns `-32002 protocol_mismatch`.
- Exposed methods: `system.handshake`, `system.ping`, `system.shutdown`,
  `settings.snapshot`, `engine.snapshot`, `adapter.list`, `blockedDomains.list`,
  `blockedDomains.remove`, `blockedDomains.clear`, `routing.snapshot`,
  `appearance.load` (11 methods).
- Events: backend-pushed notifications shaped
  `{"jsonrpc":"2.0","method":"event","params":{"topic":"...","seq":N,"data":{...},"emitted_at":"<RFC3339Nano>"}}`.
  Phase 0 emits `blockedDomains.changed` after a successful remove/clear.
- Timeouts and cancellation: default 15 s, maximum 120 s (`timeout_ms` is
  clamped). The client times out locally, drops the pending entry and sends
  `{"jsonrpc":"2.0","method":"$/cancel","params":{"id":N}}`. The backend
  cancels the handler context and returns `-32800 canceled`; the client
  ignores the late reply. A timed-out request does not break the session.
- Shutdown and exit cleanup: `system.shutdown` replies `{"ok":true}`, cancels
  in-flight handlers, waits for them and ends `Serve`; the process then shuts
  down the engine service and exits 0. The Rust client sends
  `system.shutdown` (2 s wait), closes stdin, waits up to ~2.5 s and kills the
  child if it is still alive. `Drop` runs the same idempotent shutdown. If the
  backend crashes, pending requests fail with `BackendExited` including the
  exit code and the last 40 stderr lines, and a `BackendEvent::Closed` is
  delivered to the UI.
- Large payloads: protocol lines are bounded at 8 MiB. Large data (logs,
  exports, update packages, background images) must be exchanged by file path
  or handled by the host UI; they are not embedded in JSONL frames. Phase 0
  exposes no large-payload method.
- Host-only operations: dialogs/window/tray/filesystem UI stay in the Rust
  host. `desktop/internal/headless/services.go` supplies a no-op
  `platform.DesktopHost` so routing import/export and other window-dependent
  operations return a clear "headless backend" error until Phase 1 defines
  host RPCs.
- `engine.snapshot` on a machine without `hypomux-engine.exe` returns
  `-32010 engine_unavailable` with `data.kind = "engine_unavailable"`; the UI
  shows this as a warning card instead of a connection failure.

## Testing

- Go: `go test ./internal/headless -count=1 -timeout 90s` covers handshake and
  pre-handshake guard, real service snapshots, blocked-domain mutation plus
  events, errors/timeouts/cancel, shutdown, and over-long line recovery
  (6 tests). `go vet ./internal/headless ./cmd/hypomux-backend` is clean.
- Rust: `cargo test --workspace` runs 6 `hypomux-ipc` integration tests against
  the mock backend and the real Go backend (`real_backend_vertical_slice`):
  handshake/echo/RPC errors, event ordering, blocked-domain mutation events,
  timeout+cancel, shutdown, and backend crash diagnostics.

## Requirements pinned for Phase 0

- Windows 10 1809+ / Windows 11; DWM backdrop attributes require Windows 11
  22H2 (build 22621+) and are probed opportunistically in the PoC.
- Borderless windows use `Options::decorations(false)` plus CPUI's
  `drag_window`, `minimize_window`, `set_window_maximized` and
  `request_close`.
- Applications that override `cpui::App::update` must quit explicitly when
  the last window is gone (`if app.windows().is_empty() { app.quit(); }`);
  both Phase 0 binaries do this.
