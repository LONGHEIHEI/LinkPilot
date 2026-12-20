# LinkPilot CPUI UI (Phase 1 + Phase 2 + Phase 2b + Phase 3 + Phase 4 + Phase 5)

This directory contains the CPUI 0.4.0 Rust UI workspace: `linkpilot-ipc`, the full `linkpilot-ui` shell, and the Phase 0 evaluation PoC `linkpilot-poc`. The shell replaces Wails + WebView2 with a CPU-rendered CPUI UI backed by the headless Go process in `desktop/internal/headless`.

The Phase 1 report (protocol coverage, pages, productization, verification results and gaps) is in [`../docs/cpui-phase1.md`](../docs/cpui-phase1.md). Phase 2 adds native DWM materials, full-window CPU wallpaper, backend discovery, the CPUI installer layout/packaging/CI and helper entrypoints; see [`../docs/cpui-phase2.md`](../docs/cpui-phase2.md). Phase 2b adds the compiled portable-NSIS installer, the CPUI-only update channel/asset selection, minimal `LinkPilotCore` service policy/registration/self-test support and the CPUI tag release workflow; see [`../docs/cpui-phase2b.md`](../docs/cpui-phase2b.md). Phase 3 optimizes backend event polling/snapshots and UI startup/render work, unifies the Fluent design system across all 13 pages and adds the safe isolated resource measurement script with before/after numbers; see [`../docs/cpui-phase3.md`](../docs/cpui-phase3.md). Phase 4 applies the Apple/macOS HIG grouped-inset redesign to the shell and all 13 pages, removes nested cards/shadows, and records updated tests, resource measurements, the 104-capture theme/language/size matrix and remaining local-desktop gaps; see [`../docs/cpui-phase4.md`](../docs/cpui-phase4.md). Phase 5 refines the visual/interaction details without rewriting the Phase 4 architecture: brand/status title bar without repeated page names, 30 px icon buttons and vertical hairline, quieter single-layer grouping, flat notice rows and plain-icon empty states, restrained toolbar danger and neutral disabled styling, lighter overview stats, aligned forms/tables/status rows, single-layer appearance preview and circular swatches across all 13 pages, plus the follow-up passes that make action groups compact horizontal 32 px rows (no `.small()`), keep icon-only controls labeled, move long explanations/raw errors into tooltips, collapsible panels and selectable `Details` popovers, fold WFP repair into the TUN preflight group row, replace the nested appearance preview mock with a single-layer control/status/swatch strip whose notes and diagnostics are collapsed, and arrange the Overview panels in equal-width 2×2 rows (`Engine` | `Scheduling & adapters`, then `Tray & close behavior` | `Runtime`) above a 900 px content-width breakpoint and a single ordered column below it with trimmed half-width controls, with contrast/layout/detail-helper/preview/breakpoint regression tests, 104 isolated captures and safe resource comparisons; see [`../docs/cpui-phase5.md`](../docs/cpui-phase5.md). Product naming, legacy data/install/service cleanup, environment-variable fallback and frozen pre-rename update channels are documented in [`../docs/rename-linkpilot.md`](../docs/rename-linkpilot.md). Phase 0 measurements and the original design record are in [`../docs/cpui-phase0.md`](../docs/cpui-phase0.md).

## Workspace layout

| Path | Purpose |
| --- | --- |
| `Cargo.toml`, `Cargo.lock` | Workspace and committed lockfile. CPUI crates are pinned to exactly `=0.4.0`. |
| `crates/linkpilot-ipc/` | JSON-RPC-over-JSONL stdio client, Phase 1 wire types, client-side validation (`IpcError::Validation`), `WriteQueue`, backend discovery (`LINKPILOT_BACKEND` + installer/dev layouts), mock backend and integration tests. |
| `crates/linkpilot-ui/` | `linkpilot-ui` application: 13 pages, compact custom title bar, translucent capsule-selection sidebar, zh/en, light/dark, toasts/loading/empty/error states, event-driven refreshes, save queues, pagination, confirmations, native tray, single instance, `--silent`, GFM Markdown, QR, native DWM material integration and CPU full-window wallpaper compositing. Phase 4 adds the Apple/macOS HIG `apple_palette`, light `#F2F2F7` / dark `#1C1C1E` grouped surfaces, `group_surface` single-layer hairline lists, `sidebar_theme` capsule selection and flattened page headers/section titles/lists across all pages. Phase 5 adds compact shell/control tokens (`TITLE_BAR_BUTTON=30`, `CONTROL_HEIGHT=30`, `SIDEBAR_WIDTH=214`), `page_header_with`, `status_dot`/`status_text`/`meta_pair`, flat `notice`/`alert_error`, plain-icon `empty_state`, lighter `stat_tile`, restrained `danger_button_theme`, neutral `disabled_button_theme`, `chrome_hairline`, `surface_stroke` and the single-layer `appearance_preview_card`; the follow-ups add `ACTION_GAP=8`/`ACTION_HEIGHT=32`/`DETAIL_POPOVER_WIDTH=440`/`SUMMARY_MAX_CHARS=96`, `action_row`/`action_row_end`, `excerpt`, `info_tip`, `notice_with_detail`, `notice_auto` and short-summary `alert_error` with full selectable details in a popover, and turn `appearance_preview_card` into a single-layer control/status/swatch strip without a nested mock canvas, with preview note, typography/token values and DWM/wallpaper diagnostics behind `info_tip`/collapsible details. Phase 3 added `design.rs` shared components and appearance visual/bitmap caching. |
| `crates/linkpilot-poc/` | Standalone Phase 0 PoC: DWM backdrop, Markdown/GFM, QR, tray and Live2D research page. |
| `scripts/measure-resources.ps1` | Safe isolated resource measurement: copies release binaries to a temp directory without the engine, uses a temp `LINKPILOT_DATA_DIR` fixture, opens an ordinary visible window, samples WorkingSet/Private/CPU/threads/handles, closes with normal `WM_CLOSE` and checks residuals. Supports `-Appearance default|wallpaper`, `-Page`, `-WindowMode normal|silent` and JSON output. |
| `target/` | Cargo build output (ignored by git). |

The Go headless backend and CPUI packaging helpers live outside this workspace:

- `desktop/cmd/linkpilot-backend/` — entry point; logs to stderr, protocol frames on stdout; parses `LINKPILOT_EDITION` (`wails` default / `cpui`, invalid exits 2) and handles native helper flags `--run-update`, `--recover-network` and `--core-service-self-test` for the CPUI installer/uninstaller/updater.
- `desktop/internal/headless/` — stdio JSONL server, Phase 1 handlers/events and tests; reuses the real `desktop/internal/services` graph (edition-aware via `NewServicesWithEdition`).
- `desktop/internal/services/edition.go` + edition-aware updater — CPUI uses its own signed `linkpilot-cpui-update-channel` / `linkpilot-cpui-update-channel-preview` manifests and `LinkPilot-CPUI-Setup-<version>.exe` assets; Wails uses `linkpilot-update-channel` / `linkpilot-update-channel-preview` and `LinkPilot_Setup_<version>.exe`; pre-rename channels and assets are frozen/rejected; `linkpilot-ui` injects `LINKPILOT_EDITION=cpui` into its backend process.
- `desktop/bin/linkpilot-backend.exe` — rebuilt backend binary (ignored build output).
- `desktop/cmd/linkpilot-cpui-setup/` — dedicated CPUI installer/uninstaller transaction helper (`linkpilot-cpui-setup.exe`) using `desktop/internal/setup` with `--layout cpui`.
- `desktop/build/cpui/` — CPUI NSIS installer (`installer.nsi`, including machine-scope `LinkPilotCore` install-service and `--core-service-self-test` steps with rollback), PowerShell packaging/staging script (`package.ps1`) and compile-time payload digest generator (`compute-payload-hashes.ps1`).
- `.github/workflows/cpui.yml` — Windows CI for Go/Rust checks, builds, staging and optional NSIS compilation.
- `.github/workflows/cpui-release.yml` — CPUI `v*` tag release workflow: pinned portable NSIS 3.10 compile, artifact/checksum/manifest upload, Ed25519 manifest signing, GitHub/CNB Release assets and `linkpilot-cpui-update-channel` branch publish (illustrative/not yet run in Actions).

## Toolchain

- Rust 1.89+ (verified with `rustc 1.100.1` / `cargo 1.100.1`) with the MSVC toolchain and Windows 10/11 SDK.
- Go 1.26+ for `desktop/` (verified with `go 1.27.5`, Windows amd64).
- No Node.js/npm/Wails tooling is required for the CPUI shell.

`cpui`, `cpui-desktop` and `cpui-icons` are pinned to `=0.4.0` in `ui/Cargo.toml`; `ui/Cargo.lock` is committed. `linkpilot-ui` adds `pulldown-cmark` and `qrcode` for GFM release notes and QR codes.

## Build and test

From the repository root, PowerShell:

```powershell
# 1. Go headless backend, CPUI helper, setup/packaging tests.
Set-Location desktop
gofmt -l cmd internal
go vet ./internal/headless ./internal/services/... ./internal/setup/... ./internal/cpuipackaging ./cmd/...
go test ./internal/headless ./internal/services/... ./internal/setup/... ./internal/cpuipackaging ./cmd/linkpilot-backend ./cmd/linkpilot-cpui-setup -count=1 -timeout 300s
go build -o bin\linkpilot-backend.exe ./cmd/linkpilot-backend
go build -o bin\linkpilot-cpui-setup.exe ./cmd/linkpilot-cpui-setup

# 2. Rust workspace: fmt, lint, tests and release binaries.
Set-Location ..\ui
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --release --locked

# 3. CPUI packaging plan/staging (temporary output; never installs software).
Set-Location ..
.\desktop\build\cpui\package.ps1 -OutputRoot "$env:TEMP\cpui-whatif" -WhatIf
.\desktop\build\cpui\package.ps1 -OutputRoot "$env:TEMP\cpui-package" -AllowMissingMakensis
```

Verified results (Phase 5 + follow-ups, superseding Phase 4 and Phase 3 notes): Rust `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked` (12 IPC unit + 10 IPC integration + 72 UI tests, including WCAG contrast targets for text/restrained danger/disabled states, Phase 5 layout-helper source scan, compact action tokens/detail helpers, default-height/accessibility source scan, flat notices, single-layer surfaces/dark hairline, translucent capsule sidebar, nested-card/shadow regressions, the single-layer appearance preview regression and the Overview 1280/940 two-column/single-column breakpoint test) and `cargo build --workspace --release --locked` pass; `linkpilot-ui.exe` is 10,078,720 bytes (SHA-256 `99f1b8ab…`). The Go backend is unchanged from Phase 4 (10,795,008 bytes, SHA-256 `2824918e…`); Go full tests were not rerun this round because no Go source changed. Safe isolated release measurements (3 runs, 4 s warmup + 15 s idle, overview, no engine) show idle CPU delta median `0 s` for UI and backend in default and wallpaper+frost: default UI Private `8.57 MiB` / WorkingSet `32.25 MiB` (Phase 4 `8.70` / `32.36`), backend WorkingSet `13.54 MiB` / Private `47.68 MiB`; wallpaper UI Private `15.00 MiB` / WorkingSet `38.71 MiB` (Phase 4 `15.13` / `38.78`), backend WorkingSet `16.27 MiB` / Private `50.60 MiB`. All runs exited 0 with no residual processes; the small UI WorkingSet −0.11/−0.07 MiB and Private −0.13 MiB versus Phase 4 are measurement noise with no material regression and are documented honestly. Layout checks covered all 13 pages × light/dark × zh/en × 1280×820 and 940×620 (104 isolated ordinary-window captures, all exit 0); the Overview 2×2 layout was verified at 1280×820 (equal 50/50 columns and equal row heights) and its ordered single-column stack at 940×620. Detailed Phase 5 changes, per-page tables, resource comparison, screenshots location and gaps are in [`../docs/cpui-phase5.md`](../docs/cpui-phase5.md); Phase 4 baseline data remains in [`../docs/cpui-phase4.md`](../docs/cpui-phase4.md), and Phase 3 backend polling/resource details in [`../docs/cpui-phase3.md`](../docs/cpui-phase3.md). Phase 2b notes: Engine `gofmt -l .`/`go vet ./...`/`go test ./... -count=1` pass (unchanged by later phases); `package.ps1 -SkipBuild` compiled the CPUI installer with portable NSIS 3.10 from SourceForge (zip 2,358,406 bytes, SHA-256 `FCDCE3229717A2A148E7CDA0AB5BDB667F39D8FB33EDE1DA8DABC336BD5AD110`): `LinkPilot-CPUI-Setup-2.9.0-beta.1.exe` is **42,708,046 bytes**, SHA-256 `b217aa358fe81041ecbea6309fed0f067302c08632549a86f8054d2d0dc0b403`; a direct `/V4` recompile produced an identical artifact with no NSIS warnings or errors.

Notes:

- `go build ./...` inside `desktop/` currently fails on the pre-existing `//go:embed all:frontend/dist` in `desktop/main.go` because `desktop/frontend/dist` is not built in this repository state. The Wails entry point and old React frontend are preserved untouched and still require a frontend/Wails build.
- Release outputs:
  - `desktop/bin/linkpilot-backend.exe`
  - `desktop/bin/linkpilot-cpui-setup.exe` (CPUI installer helper)
  - `ui/target/release/linkpilot-ui.exe`
  - `ui/target/release/linkpilot-poc.exe`
  - `ui/target/release/linkpilot-mock-backend.exe` (test fixture)
- CPUI packaging (`desktop/build/cpui/package.ps1`) stages `linkpilot-ui.exe`, `linkpilot-backend.exe`, `linkpilot-cpui-setup.exe`, `bin\linkpilot-engine.exe`, `bin\sing-box.exe` and `bin\wintun.dll`, writes `cpui-package-manifest.json` + `SHA256SUMS.txt`, and compiles `LinkPilot-CPUI-Setup-<version>.exe` (+ `.sha256`) only when `makensis` is already available. It never installs NSIS or system software, never downloads, and never runs the installer. `-WhatIf` creates no files; `-StagingOnly`/`-SkipInstaller` stop after staging; `-AllowMissingMakensis` keeps staging when NSIS is absent. Signing hooks: `-SignCommand`/`LINKPILOT_CPUI_SIGN_COMMAND`, `-SignInstallerCommand`/`LINKPILOT_CPUI_SIGN_INSTALLER_COMMAND`, reserved `LINKPILOT_CPUI_SIGN_CERTIFICATE`, `LINKPILOT_CPUI_SIGN_THUMBPRINT`, `LINKPILOT_CPUI_TIMESTAMP_SERVER`; the centralized `Get-LinkPilotEnv` helper accepts pre-rename `HYPOMUX_*` values only as read fallback when the canonical variable is unset.
- CPUI installer layout installs `linkpilot-ui.exe` + `linkpilot-backend.exe` (discoverable next to the UI) + `bin\{linkpilot-engine.exe,sing-box.exe,wintun.dll}` + `uninstall.exe`, with desktop/start-menu shortcuts to `linkpilot-ui.exe`. It reuses the existing Wails installer transaction/rollback, install-directory protection and upgrade network/Core recovery paths via `--layout cpui`; the existing Wails `project.nsi` and `LinkPilot_Setup_<version>.exe` output remain unchanged.

## Running

```powershell
$env:LINKPILOT_BACKEND = "C:\path\to\LinkPilot\desktop\bin\linkpilot-backend.exe"
$env:LINKPILOT_DATA_DIR = "C:\path\to\fixture-or-profile-dir"
.\ui\target\release\linkpilot-ui.exe
```

Optional shell flags and environment variables:

| Variable / flag | Used by | Meaning |
| --- | --- | --- |
| `--silent` | UI | Start with the main window hidden; tray or a second instance can show it. |
| `LINKPILOT_BACKEND` | UI / tests | Absolute path to `linkpilot-backend.exe`. If set, the path must exist (no fallback). If unset, the client searches next to the running executable (including a `backend/` subdirectory), the repository `desktop/bin/` layout, Cargo target directories and the working directory; failure reports all searched paths. |
| `LINKPILOT_EDITION` | Backend | `wails` (default) or `cpui`; selects the updater channel/assets (`cpui` uses the CPUI-only signed channel and `LinkPilot-CPUI-Setup-<version>.exe`). During CPUI backend launch the Rust shell always appends `LINKPILOT_EDITION=cpui`, replacing any existing entry; invalid values exit 2. |
| `LINKPILOT_DATA_DIR` | Backend | Profile data directory for the reused LinkPilot services. |
| `LINKPILOT_IPC_DEBUG` | Client | When set, prints line-level IPC diagnostics to stderr. |
| `LINKPILOT_UI_PAGE` | UI (debug) | Initial page: `overview`, `connections`, `blocked`, `routing`, `rulesets`, `diagnostics`, `health`, `mtu`, `nat`, `ai`, `settings`, `appearance`, `about` (aliases such as `home`, `tun`, `updates` are accepted). |
| `LINKPILOT_UI_DARK` | UI (debug) | `1`/`true`/`yes`/`dark` starts in the dark theme. |
| `LINKPILOT_UI_LANG` | UI (debug) | `zh` or `en` forces the initial shell language and marks it user-selected. |
| `LINKPILOT_POC_TAB` | PoC (debug) | Initial tab: `backdrop` (default), `markdown`, `qr`, `tray`, `live2d`. |
| `LINKPILOT_POC_DARK` | PoC (debug) | `1`/`true`/`yes` starts in the dark theme. |

The debug selectors exist so automated screenshot runs can land on a given page/theme without pointer input. Normal launches use their defaults.

## Product behavior

- **Pages:** Overview, Connections, Blocked Domains, Routing, Rule Sets, Diagnostics, Health, MTU, NAT, AI, Settings, Appearance, About/Updates. Each reads real backend snapshots and wires mutations through `linkpilot-ipc`; list pages paginate and filter, and destructive actions use CPUI confirmation dialogs.
- **Lifecycle:** `linkpilot-ui.exe` acquires a single instance before `cpui::run`. A second instance forwards activation and exits; the primary shows/focuses the window and refreshes page data. The native tray menu has Show, Start engine, Stop engine and Quit; left-click shows the window. Close-to-tray hides the window only when enabled in settings and the tray exists. `--silent` starts hidden.
- **Tray tradeoff:** The native Windows tray menu is used instead of a borderless CPUI popup so popup positioning, focus, DPI and dismissal stay OS-managed while the window is hidden. The tradeoff is that tray visuals are system-styled and cannot show CPUI-rich live content; live status stays in the main window.
- **Release notes and QR:** GFM Markdown (tables, strikethrough, task lists, code, quotes, lists, links, headings) is rendered for release notes with `pulldown-cmark` + CPUI `rich_text`/tables. The About page draws QR codes for the website and latest release URLs.
- **Live2D:** Option A (WebView2 overlay + Cubism SDK) could not be executed/verified here. The About page ships a clearly labeled **Option C** pre-rendered sprite fallback card with no bundled sprite assets and no Live2D runtime.
- **Native DWM material:** on Windows the shell obtains only its own main-window `HWND` via `Ui::window_handle()` and applies `DwmSetWindowAttribute` (`DWMWA_USE_IMMERSIVE_DARK_MODE`, `DWMWA_SYSTEMBACKDROP_TYPE`, `DWMWA_WINDOW_CORNER_PREFERENCE`, `DWMWA_BORDER_COLOR`) and `DwmExtendFrameIntoClientArea`. Materials: `solid`/`opaque`, `mica` (main window), `mica-alt`/`tabbed`, `acrylic`, `transparent`. Unsupported Windows builds or failing HRESULTs degrade Mica/Acrylic/Mica Alt to an opaque window with diagnostics shown on the Appearance page. RDP sessions may not composite these backdrops; visual acceptance is pending on a local desktop.
- **Full-window wallpaper:** `appearance.snapshot` exposes a derived read-only `localBackgroundPath` (never persisted by `Save`/`ImportBackground`); the Rust shell decodes PNG/BMP locally and composites the wallpaper in CPU (cover/contain/fill, panel opacity, blur/frost). JPEG/WebP wallpapers are still validated/saved by the backend but are not pixel-decoded locally and show a limitation notice. Procedural backgrounds are available as fallback.

## IPC summary (protocol version 1)

Canonical details, error codes and lifecycle rules are in [`../docs/cpui-phase0.md`](../docs/cpui-phase0.md) and [`../docs/cpui-phase1.md`](../docs/cpui-phase1.md); this is the quick reference.

- Transport: UTF-8 newline-delimited JSON on the backend's stdin/stdout. One JSON object per line. Max line size 8 MiB (`MaxRequestBytes`); oversized lines are drained and rejected with `-32600` / `request_too_large` without corrupting the stream. Backend logs go to stderr only.
- Requests: `{"jsonrpc":"2.0","id":<u64>|string,"method":"...","params":...,"timeout_ms":N}`. Responses carry `result` or a structured `error`. Missing/`null` ids are notifications and receive no response.
- Handshake: the first call must be `system.handshake` with `protocol_version: 1`; until then only `system.handshake`, `system.ping` and `system.shutdown` are accepted. The handshake advertises all supported methods and event topics.
- Coverage: **94 methods** (3 system, 8 Phase 0, 83 Phase 1 — all 72 required Phase 1 methods plus 11 protocol extensions) and **11 event topics** (`engine.status`, `blockedDomains.changed`, `logs.changed`, `ruleSets.changed`, `diagnostics.progress`, `diagnostics.result`, `updater.progress`, `settings.changed`, `appearance.changed`, `routing.changed`, `nat.changed`).
- Notable protocol and UI details:
  - `tun.latest` returns the latest TUN preflight snapshot (used when the Health page loads); `tun.preflight` runs a new preflight.
  - The Settings page uses `settings.setAutostart` and loads status with `autostart.get`. `autostart.set`, `blockedDomains.replaceRuntime` and `host.quit` are exposed and covered by protocol/client/backend tests but are not invoked directly by the UI.
  - Hotspot, Steam CDN, `routing.previewBatch` and `routing.listProcessChoices` are present in the Go protocol whitelist as extensions without dedicated CPUI pages.
- Events: backend-pushed notifications shaped `{"jsonrpc":"2.0","method":"event","params":{"topic":"...","seq":N,"data":{...},"emitted_at":"<RFC3339Nano>"}}`.
- Timeouts and cancellation: default 15 s, maximum 120 s (`timeout_ms` is clamped). The client times out locally, drops the pending entry and sends `$/cancel`; the backend cancels the handler context and returns `-32800 canceled`. A timed-out request does not break the session.
- Validation and errors: the Rust client pre-validates paths, directories, URLs, ports and required fields (`IpcError::Validation`); the backend returns `-32602 invalid_params` for bad requests, structured service errors, and redacts local paths in error messages.
- Write ordering: `WriteQueue` serializes settings/routing/appearance saves and coalesces queued saves for the same key so the newest draft wins; the UI shows a writing badge while mutations are in flight.
- Shutdown and exit cleanup: `system.shutdown` and `host.quit` cancel in-flight handlers, wait, and end `Serve`; `services.Shutdown()` then releases engine resources. The Rust client sends `system.shutdown`, closes stdin, waits, and kills the child if needed. Backend crash diagnostics include the exit code and last 40 stderr lines.
- Large payloads: logs, exports, wallpapers and installers are exchanged by file path, not embedded in JSONL frames.
- Host RPCs: `host.openDirectory` accepts only an absolute existing directory path; `host.openURL` accepts only credential-free `http(s)` URLs with no whitespace/control characters. Other host actions (dialogs/window/tray) remain in the Rust shell; `host.quit` ends the headless server through the normal shutdown path.
- `engine.snapshot` on a machine without `linkpilot-engine.exe` returns `-32010 engine_unavailable`; the UI shows this as a warning card instead of a connection failure.

## Cloud-host RDP safety constraints (tests and verification)

This workspace is validated on a cloud host accessed over Remote Desktop (RDP). **Never run anything that can disconnect RDP or make the host unreachable.** In particular, do not call real operations that start/stop the engine or TUN, change routes/default gateway/WinTUN/adapters/DNS, change system/WinINET proxy, touch WFP or firewall rules, restart network services (BFE, WinHTTP, Dnscache, TermService, Remote Desktop Services, DHCP, NetNat, etc.), change RDP listener/3389/NLA/display settings, modify destructive network registry keys, shut down/restart/log off, or kill explorer/session processes.

- Keep the user-facing methods in the product, but in tests and integration validation use only mocks, fixtures, temporary data directories, read-only snapshots, invalid/no-op request parameters, or injectable service fakes. Do not call `engine.start/stop`, real TUN/WFP repair, real adapter/DNS/system-proxy/autostart writes, real firewall allow, or real updater/installer execution against the host from tests.
- GUI smoke runs of `linkpilot-ui.exe`/`linkpilot-poc.exe`/tray must use ordinary windows only, close via normal WM_CLOSE/close button, never go fullscreen, never change system DPI/resolution, and never capture the keyboard/mouse in a way that locks the session.
- Anything requiring real network mutation is explicitly “not tested on this host (cloud-host RDP safety constraint)” and must be validated later on an isolated test machine.
- Current Phase 1/2 tests obey this: Go `phase1_test.go`, `layout_windows_test.go` and `internal/cpuipackaging` use temporary directories, fixtures and error paths; Rust `real_backend_vertical_slice` writes only to its temporary profile, mock tests never touch host networking, and DWM tests only exercise pure mappings/fallbacks. See section 7 of [`../docs/cpui-phase1.md`](../docs/cpui-phase1.md) and [`../docs/cpui-phase2.md`](../docs/cpui-phase2.md).

## Testing

- Go: `go test ./internal/headless ./internal/services/... ./internal/setup/... ./internal/cpuipackaging ./cmd/linkpilot-backend ./cmd/linkpilot-cpui-setup -count=1 -timeout 300s` covers Phase 0/1 protocol behavior, real service snapshots, appearance `localBackgroundPath` expose/strip, CPUI `--layout cpui` install plan/digest/cleanup/ValidateTarget, native helper flags, packaging static/temporary-directory tests, and Phase 3 event-poller cursors/lazy payloads, autostart cache/revision, appearance state-key cache and diagnostics revision. `go vet` and `gofmt` are clean.
- Rust: `cargo test --workspace --locked` runs 12 IPC library tests (validation, queue, backend discovery, canonical/legacy env fallback), 10 IPC integration tests against the mock backend and the real Go backend (`real_backend_vertical_slice`), and 72 UI unit tests covering settings/DNS/appearance validators, Apple palette/AA contrast, Phase 5 text/restrained-danger/disabled WCAG contrast targets, design tokens/grouped surfaces/capsule sidebar/flat notice/danger-confirm/disabled-button, compact action tokens/detail helpers, default-height/accessibility and single-layer appearance preview source scans, the Overview 1280/940 breakpoint and source-order regression, appearance preview/QR contrast, DWM material mapping/fallback/HRESULT, CPU wallpaper decode/compositing, appearance visual cache invalidation, startup deferred loads, tray signature, backend-missing hints, routing/domain helpers, MTU/NAT/AI/MCP inputs, Markdown/GFM parsing, model decoding, formatting helpers, env/page parsing and queue behavior.

## Requirements and known gaps

- Windows 10 1809+ / Windows 11; borderless windows use `Options::decorations(false)` plus CPUI window controls. Applications overriding `cpui::App::update` must quit when the last window is gone; `linkpilot-ui` and `linkpilot-poc` both do.
- Live2D Option A is unverified; Option C is a labeled placeholder fallback without bundled sprite assets.
- Interactive RDP checks for Chinese IME composition/candidates/Enter commit, real pointer/tray interaction, multi-DPI and screen-reader/high-contrast accessibility remain to be done in an interactive desktop session.
- Destructive real-host operations (autostart writes, MTU apply/restore, WFP repair, firewall allow, real `host.openDirectory/openURL`, updater download/install, real profile wallpaper import) are covered by service/protocol tests but not manually exercised against a real host.
- DWM Mica/Acrylic/Mica Alt and full-window wallpaper visual results are pending local-desktop visual acceptance; RDP may not composite DWM backdrops. PNG/BMP wallpapers are CPU-rendered; JPEG/WebP are saved/validated only with a UI notice. Phase 5 light/dark × zh/en layout checks at 1280×820 and 940×620 (104 isolated ordinary-window `PrintWindow` captures) were done on an isolated no-engine profile; the Appearance preview is a single-layer approximate control/status/swatch strip (no nested mock card), not native DWM/wallpaper compositing, with long notes and diagnostics behind tooltips/collapsible details. Real DWM/wallpaper rendering, multi-DPI, IME, tray interaction and real data-filled pages still need local-desktop/isolated-machine verification.
- Phase 5 visual/interaction polish measurements and Phase 4 comparison are in [`../docs/cpui-phase5.md`](../docs/cpui-phase5.md); Phase 4 Apple HIG redesign measurements and same-session HEAD comparison are in [`../docs/cpui-phase4.md`](../docs/cpui-phase4.md); Phase 3 runtime measurement results in [`../docs/cpui-phase3.md`](../docs/cpui-phase3.md) cover the idle overview page (default and wallpaper+frost, 3 runs each); real data-filled table pages, long-running sessions, multi-DPI/IME/tray interaction and real engine/network workloads still need isolated-machine/local-desktop validation.
- CPUI NSIS installer compilation is verified locally with portable NSIS 3.10 (artifact/checksum/SHA-256 above; `/V4` direct compile free of warnings/errors, never executed). Real install/uninstall/upgrade, `LinkPilotCore` service registration/start/stop/delete, backend `--core-service-self-test`, signing/hooks and real CPUI update download/install are **not** run on this cloud RDP host; static installer/script/workflow tests and temporary staging tests passed.
- CPUI uses its own signed update channel (`linkpilot-cpui-update-channel` / `linkpilot-cpui-update-channel-preview`) and `LinkPilot-CPUI-Setup-<version>.exe` asset selection; Wails uses its separate `linkpilot-update-channel` / `linkpilot-update-channel-preview` channels and `LinkPilot_Setup_<version>.exe` installer name. Pre-rename channels are frozen and old channels/assets are rejected by new clients. However the CPUI installer is currently **unsigned** unless existing `LINKPILOT_CPUI_SIGN_*` signing hooks/secrets are configured in the release workflow, while the existing Windows updater trust policy requires a trusted publisher (`SignPath Foundation`). Until signed via the hooks, real CPUI update launch would be rejected by Authenticode; documented in [`../docs/cpui-phase2b.md`](../docs/cpui-phase2b.md) as a remaining gap.
- The new `.github/workflows/cpui-release.yml` has only static contract validation and has not actually run on GitHub Actions; secret availability, CNB/GitHub Release API behavior and channel branch verification require a real tag run or `workflow_dispatch`.
- `engine/` service policy now pins Wails `linkpilot.exe` or CPUI `linkpilot-ui.exe` + sibling `linkpilot-backend.exe` (actual pipe client), and the CPUI machine-scope installer registers/self-tests `LinkPilotCore` with rollback; install/remove paths safely clean legacy pre-rename service/policy state while new policy loading accepts only canonical LinkPilot identities.
- Wails comparison/build remains outside this workspace; `desktop/frontend/dist` is still absent (`desktop` root `go vet ./...`/`go test ./...` fail on the pre-existing embed unless built). The Wails entry/old frontend remain present, while installer/workflow/support files are updated to LinkPilot names and dual-generation cleanup; details and verification scope are in [`../docs/rename-linkpilot.md`](../docs/rename-linkpilot.md).
