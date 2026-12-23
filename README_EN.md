# LinkPilot

<p align="center">
  <img src="support/icon.ico" alt="LinkPilot icon" width="128" height="128"><br><br>
  <a href="README.md">简体中文</a> | <a href="README_EN.md">English</a>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Version-0.1.4-0078d4?style=flat-square" alt="Version 0.1.4">
  <img src="https://img.shields.io/badge/Core-Go-00ADD8?style=flat-square&logo=go&logoColor=white" alt="Go Core">
  <img src="https://img.shields.io/badge/UI-Rust%20%2B%20CPUI-000000?style=flat-square&logo=rust&logoColor=white" alt="Rust and CPUI">
  <img src="https://img.shields.io/badge/Platform-Windows%2010%20%2F%2011-0078D4?style=flat-square&logo=windows" alt="Windows 10 and 11">
</p>

LinkPilot is an open-source multi-adapter aggregation and split-routing utility for Windows. It distributes independent connections across active network adapters, allowing Ethernet, Wi-Fi, mobile hotspots, and USB tethering to carry traffic at the same time.

LinkPilot balances independent connections; it does not split one TCP connection across multiple paths. It works best with highly concurrent workloads such as Steam updates, IDM downloads, game launchers, and large browser downloads. A single-connection transfer remains limited by that connection.

The primary desktop UI is **CPUI** (Rust shell `linkpilot-ui.exe` plus the Go headless backend `linkpilot-backend.exe`). The network data plane runs in the Go Core engine `linkpilot-engine.exe`, and after a normal installation the least-privilege `LinkPilotCore` Windows service holds the network-management privileges.

Website and documentation: [https://linkpilot.com](https://linkpilot.com)

## Relationship with HypoMux

LinkPilot was formerly known as **[HypoMux](https://github.com/Hypostasis-Cat/HypoMux/tree/main)**. The legacy repository is at [https://github.com/Hypostasis-Cat/HypoMux/tree/main](https://github.com/Hypostasis-Cat/HypoMux/tree/main).

LinkPilot and HypoMux are independent programs that can coexist or be uninstalled separately:

- LinkPilot manages only its own files, registry entries, services, scheduled tasks, processes, and data. It does not read, migrate, or clean up any HypoMux state.
- When switching from an old version, manually download and run a LinkPilot installer once; old clients do not receive updates from LinkPilot's new update channels.
- See the [rename and compatibility guide](docs/rename-linkpilot.md) for the complete naming map, isolation boundaries, and upgrade notes.

## Contents

- [Relationship with HypoMux](#relationship-with-hypomux)
- [Download](#download)
- [UI preview](#ui-preview)
- [Core features](#core-features)
- [Choosing a mode](#choosing-a-mode)
- [Quick start](#quick-start)
- [Using LinkPilot with Clash and other proxy clients](#using-linkpilot-with-clash-and-other-proxy-clients)
- [Compatibility with third-party proxies and game accelerators](#compatibility-with-third-party-proxies-and-game-accelerators)
- [How it works](#how-it-works)
- [Usage notes](#usage-notes)
- [Real-world results](#real-world-results)
- [Development and building](#development-and-building)
- [Acknowledgments](#acknowledgments)
- [Sponsors](#sponsors)
- [Support the project](#support-the-project)
- [Star History](#star-history)
- [License](#license)

## Download

> **Windows installer:** [GitHub Releases](https://github.com/LONGHEIHEI/LinkPilot/releases/latest) · [Tencent CNB Release](https://cnb.cool/LONGHEIHEI/LinkPilot/-/releases/latest)
>
> Download the latest `LinkPilot-Setup-<version>.exe` and its matching `.sha256` checksum. The current CPUI primary UI is built and published by [`.github/workflows/cpui-release.yml`](.github/workflows/cpui-release.yml) (`Release LinkPilot Desktop`) on `v*` tags. The legacy Wails installer `LinkPilot_Setup_<version>.exe` is not the current CPUI primary UI.
>
> See the [Code signing policy](#sponsors) for how releases are signed and published.

## UI preview

> These screenshots come from earlier builds and only illustrate typical multi-adapter scenarios. Version 0.1.4 uses the new CPUI shell and page layout.

<p align="center">
  <img src="assets/ui_idle_2.5.png" alt="LinkPilot earlier-version desktop interface" width="850" style="border-radius: 8px; box-shadow: 0 4px 12px rgba(0,0,0,0.15);">
</p>

<p align="center">
  <img src="assets/paper_dark.png" alt="LinkPilot earlier-version custom dark theme" width="850" style="border-radius: 8px; box-shadow: 0 4px 12px rgba(0,0,0,0.15);">
</p>

## Core features

- **System Proxy and TUN modes**: System Proxy mode exposes local HTTP/HTTPS `10801` and SOCKS5 `10800`, manages the Windows system proxy by default, and can leave Windows unchanged while exposing only local ports to manually configured apps. TUN mode uses Wintun and sing-box to capture broader system traffic, with WFP, DNS, and routing rules for precise split tunneling.
- **Per-connection adapter scheduling**: Selects an outbound adapter for each new connection, combining source-address binding with `IP_UNICAST_IF` to pin sockets to physical links. Supports round-robin, weighted, adaptive-throughput, and latency-first strategies, with adapter weights from 1–100.
- **Routing and rule sets**: Match by process, domain, or IP/CIDR, with manual rules and rule-set subscriptions (Clash/sing-box style domain lists), configurable match order, conflict preview, and a test-match dialog. Traffic can target aggregation, direct, Ethernet, Wi-Fi, or one specific adapter.
- **Connections and hit statistics**: Live connection and statistics views with filtering, sorting, and grouping by process, domain, destination, adapter, outbound, and protocol; each connection shows its attributed rule, and every rule and rule set reports hit counts and traffic, including zero-hit, disabled, or unavailable states.
- **Per-adapter blocked domains**: Remembers domains unreachable through a particular adapter, with expiry and bypass settings, so later connections are not assigned to that link.
- **Dedicated DNS page**: Proxy DNS mode (FakeIP / Redir-Host), resolution policy and upstream servers (including DoH and custom DoT; certificates are verified and failures never downgrade to plaintext DNS), domain-specific DNS rules with address-family policy, DNS rewrites and custom Hosts (exact `example.com`, wildcard `*.example.com`, IPv4/IPv6, uncached, and Hosts source records), DNS cache inspection with single-entry deletion and clear-all, resolution history filters with JSON/CSV export, and a test DNS resolution dialog.
- **Diagnostics, Health, and MTU**: Diagnostics provides adapter probes, packet loss, latency, jitter, bound TCP checks, support logs, and recent events; Health provides TUN preflight and WFP repair; MTU provides detection, apply, and restore.
- **MCP server (optional, local only)**: The MCP server page exposes a loopback Streamable HTTP MCP server with bearer-token authentication, read-only mode, and a write approval queue. CPUI does not include a built-in AI assistant, model providers, chat, or history, and exposes no `ai.*` methods.
- **Desktop experience and least privilege**: The CPUI shell has 13 pages: Overview, Connections, Blocked Domains, Routing, Rule Sets, DNS, Diagnostics, Health, MTU, MCP server, Settings, Appearance, and About & Updates (Appearance and About & Updates are tabs inside Settings: General / Appearance / About & Updates). It provides zh/en languages, light/dark themes, native DWM materials and full-window wallpapers, background throttling, a native tray, and single-instance behavior. The UI does not stay elevated; after installation the least-privilege `LinkPilotCore` Windows service handles network management.

### Choosing a mode

| Mode | Coverage | Privileges and compatibility | Recommended use |
| --- | --- | --- | --- |
| System Proxy | Applications that honor the Windows system proxy or are configured with the local HTTP/SOCKS5 ports | Lighter; manages the system proxy by default but takeover can be disabled; no virtual adapter | IDM, browsers, Steam, and other proxy-aware downloads |
| TUN mode | Broader TCP/UDP and non-proxy-aware traffic | Requires the `LinkPilotCore` service and Wintun/WFP; cannot share the default route with another TUN | Game-launcher downloads, WeGame, advanced split routing, and broader capture |

## Quick start

1. Connect the PC to at least two working networks, such as Ethernet + Wi-Fi or broadband + USB/mobile tethering.
2. Start LinkPilot, refresh the Overview page, and select the active adapters to include in the aggregation pool, setting the scheduling strategy and weights as needed.
3. Run TUN preflight on the Health page if you use TUN mode, and use the Diagnostics page to verify that every link has a valid IPv4 address, gateway, DNS, and working source binding.
4. Choose System Proxy or TUN mode. Add games, voice chat, and meeting applications to direct rules when latency matters.
5. Enable the aggregation engine, then start the download. If Steam was already running, restart it when prompted so the proxy change takes full effect.
6. Stop aggregation or exit normally when finished. LinkPilot restores the system network settings it owned.

## Using LinkPilot with Clash and other proxy clients

The CPUI build does not include the legacy Wails chain-configuration dialog, nor does it automatically generate or write Clash/Mihomo configurations. You can manually route proxy-client node traffic through LinkPilot's per-connection adapter aggregation:

**Option 1: System Proxy mode (recommended, with Clash/Mihomo keeping nodes and rules)**

1. In LinkPilot Settings, turn off "Take over system proxy" and start aggregation in System Proxy mode, so LinkPilot only exposes local SOCKS5 `127.0.0.1:10800` (and HTTP `127.0.0.1:10801`).
2. Keep Clash/Mihomo responsible for the system proxy, TUN, nodes, and split rules. In a node or provider override, set `dialer-proxy` on each node to a proxy group whose first member is LinkPilot's local SOCKS5 `127.0.0.1:10800` and which falls back to `DIRECT`; when LinkPilot stops, nodes can fall back to direct connections.
3. For other clients (only node traffic is aggregated; traffic their rules send direct is not): sing-box (including GUI.for.SingBox) can add a SOCKS5 outbound to `127.0.0.1:10800` and set `"detour": "linkpilot"` on node outbounds; there is no automatic fallback, so remove the detour while LinkPilot is stopped. Clients with upstream/chained proxy support such as v2rayN, Hiddify, and NekoBox can use SOCKS5 `127.0.0.1:10800` as the first hop.
4. LinkPilot does not modify third-party client configurations automatically and does not compete for their system-proxy setting; make sure only one program manages the Windows system proxy.

**Option 2: LinkPilot TUN mode**

Two TUN adapters cannot own the default route at the same time. Turn off the proxy client's TUN and keep only its system proxy, then manually add a process routing rule in LinkPilot's Routing page that sends the proxy-core process to aggregation (for example a running Mihomo, FlClash, Xray/V2Ray, Hiddify, or NekoBox core); if a process rule already points elsewhere, adjust it yourself to avoid conflicts. sing-box cores share their process name with LinkPilot's bundled core and cannot be distinguished that way, so use the upstream SOCKS5 / detour option above instead.

> The legacy Wails frontend (`ProxyChainDialog` / `proxyChain.ts` under `desktop/frontend`) once provided a generated Clash chain script. That feature exists only in the legacy Wails frontend; CPUI has no matching IPC or UI.

## Compatibility with third-party proxies and game accelerators

LinkPilot detects common process families such as UU, Xunyou, Leigod, Qiyou, Clash/Mihomo variants, v2rayN/V2Ray/Xray, NekoBox, Hiddify, Shadowsocks, Surge, and Proxifier, and creates direct bypasses to avoid loops. Keep in mind:

- Two applications should not compete for the Windows system-proxy switch. Disable the other application's system-proxy takeover before enabling LinkPilot System Proxy mode.
- If another product creates a TUN/VPN adapter and owns the default route, close it before starting LinkPilot TUN mode. LinkPilot detects this conflict and blocks startup before changing the system network.

See the [routing documentation](https://linkpilot.com/en/docs/routing#third-party-proxies-and-accelerators) for more.

## How it works

```text
Application connections
   │
   ├─ System Proxy: HTTP/HTTPS 10801 · SOCKS5 10800 (system proxy takeover on by default)
   └─ TUN mode: Wintun + sing-box + WFP/DNS/routing rules
                              │
                       linkpilot-engine.exe
                              │
                 Aggregation / direct / adapter route
                    ┌─────────┼─────────┐
                  NIC 1     NIC 2     NIC 3
                    └─────────┴─────────┘
                       Combined throughput

UI and control:
linkpilot-ui.exe (Rust CPUI) ⇄ JSONL stdio ⇄ linkpilot-backend.exe (Go headless backend)
                                                   │
                                                   └─ LinkPilotCore Windows service / linkpilot-engine.exe
```

## Usage notes

Use LinkPilot only on devices and network connections you own or are authorized to manage. It is not intended to bypass unauthorized access controls, security measures, or platform restrictions.

- **System changes and permissions**: While active, LinkPilot may adjust Windows system proxy, DNS, routing, WFP, and MTU settings, which requires appropriate privileges. After a normal installation, the least-privilege `LinkPilotCore` service performs these operations while the UI does not stay elevated. Settings taken over by LinkPilot are restored when it is stopped or uninstalled.
- **Abnormal exit recovery**: If the program exits abnormally or network state is not fully restored, restart LinkPilot or use its network recovery flow / WFP repair on the Health page; rerunning the installer can also restore the installation when needed.
- **Scope**: Multi-adapter aggregation is **connection-level load distribution**. It cannot make one TCP connection exceed its original path speed, nor does it turn several providers into one bonded link with a single public IP.
- **Latency**: Aggregation targets throughput, not lower latency. Use direct rules or stop aggregation for competitive games, voice chat, and video meetings.
- **Games and anti-cheat**: LinkPilot does not read game memory, inject DLLs, or modify private game-protocol packets. Platform and anti-cheat policies vary, so users must still follow the applicable terms of service.
- **Data and privacy**: The default profile directory is `%USERPROFILE%\.linkpilot` (override with `LINKPILOT_DATA_DIR`). No telemetry is uploaded by default. The optional MCP server listens only on the loopback interface and uses a bearer token, read-only mode, and a write approval queue; write operations never execute automatically. Diagnostics are redacted by default, but application names, adapter identifiers, rule values, and manually entered text can still contain personal information. See the [MCP-only notes](docs/mcp-only.md).

## Real-world results

These images are real multi-adapter, multi-connection tests captured with earlier builds. Actual results depend on each link, the download source, concurrency, storage, and CPU, and are not a performance guarantee.

| IDM multi-threaded download | Steam game update |
| --- | --- |
| <img src="assets/screenshot_2.0_idm.png" alt="IDM multi-adapter download" width="420"> | <img src="assets/screenshot_steam.png" alt="Steam multi-adapter update" width="420"> |

| WeGame game download | Task Manager throughput |
| --- | --- |
| <img src="assets/screenshot_2.0_wegame.png" alt="WeGame multi-adapter download" width="420"> | <img src="assets/screenshot_taskmgr.png" alt="Multi-adapter throughput in Task Manager" width="300"> |

## Development and building

Recommended environment: Windows 10 1809+ / Windows 11, Go 1.26+, and Rust 1.89+ with the MSVC toolchain and Windows SDK. The CPUI primary UI does not require Node.js/npm/Wails; NSIS 3.11 is only needed to compile the installer. The repository's `bin/` directory must contain the official runtime files `sing-box.exe` and `wintun.dll`; the bundled versions are sing-box **1.14.4** and Wintun **0.14.1**. See the [runtime notes](bin/README.md) for sources and SHA-256 checksums.

```powershell
# 1. Go headless backend, setup helper, and CPUI packaging tests (from desktop/)
Set-Location desktop
gofmt -l cmd internal
go vet ./internal/headless ./internal/services/... ./internal/setup/... ./internal/cpuipackaging ./cmd/...
go test ./internal/headless ./internal/services/... ./internal/setup/... ./internal/cpuipackaging ./cmd/linkpilot-backend ./cmd/linkpilot-setup -count=1 -timeout 300s
go build -o bin\linkpilot-backend.exe ./cmd/linkpilot-backend
go build -o bin\linkpilot-setup.exe ./cmd/linkpilot-setup

# Optional: Core engine tests
go -C ../engine test ./...

# 2. Rust CPUI workspace: format, lint, tests, and release build (from ui/)
Set-Location ..\ui
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --release --locked

# 3. CPUI packaging: stage payloads and compile LinkPilot-Setup-<version>.exe if makensis is available.
#    This only stages/compiles and never installs software; add -AllowMissingMakensis when NSIS is absent.
Set-Location ..
.\desktop\build\cpui\package.ps1 -OutputRoot "$env:TEMP\cpui-package" -AllowMissingMakensis
```

Running CPUI locally:

```powershell
$env:LINKPILOT_BACKEND = "C:\path\to\LinkPilot\desktop\bin\linkpilot-backend.exe"
$env:LINKPILOT_DATA_DIR = "C:\path\to\fixture-or-profile-dir"
.\ui\target\release\linkpilot-ui.exe
# Optional: --silent starts with the main window hidden (tray or a second instance can show it).
```

Notes:

- `desktop/VERSION` is the single version source. Sync it with `go -C desktop run ./cmd/release-version -version X.Y.Z -write` and verify with `go -C desktop run ./cmd/release-version -check`; see [release versioning](docs/RELEASE_VERSIONING.md) for the release process.
- The current release is triggered by [`.github/workflows/cpui-release.yml`](.github/workflows/cpui-release.yml) on `v*` tags (`Release LinkPilot Desktop`). It uses pinned NSIS 3.11 to build `LinkPilot-Setup-<version>.exe` and `.sha256` and publishes a GitHub Release; the CNB update channel is temporarily disabled by a kill switch, the GitHub update channel requires the manifest signing key, and restoring CNB requires re-enabling the switch and configuring the corresponding secrets.
- The legacy Wails desktop (`desktop/main.go`, `desktop/frontend/`) remains in the repository but is not the current CPUI primary UI. Building it requires Node.js, pnpm, and Wails, and `go build ./...` at the `desktop` root currently fails on the existing `go:embed` unless `desktop/frontend/dist` has been built.
- See [`ui/README.md`](ui/README.md) for full CPUI architecture, pages, IPC, and test details.

## Acknowledgments

LinkPilot is built on these excellent open-source projects:

| Project | Role in LinkPilot |
| --- | --- |
| [sing-box](https://github.com/SagerNet/sing-box) | Proxy core for TUN mode |
| [Wintun](https://www.wintun.net/) | Windows virtual adapter driver |
| [gVisor](https://github.com/google/gvisor) | User-space network stack used by sing-box |
| CPUI 0.4.0 (`cpui` / `cpui-desktop` / `cpui-icons`) | Native Rust desktop UI framework |
| [pulldown-cmark](https://github.com/pulldown-cmark/pulldown-cmark) | GFM Markdown rendering for release notes |
| [qrcode](https://github.com/kennytm/qrcode-rust) | QR code generation on the About page |
| [go-winio](https://github.com/microsoft/go-winio) | Windows named-pipe communication |
| [NSIS](https://nsis.sourceforge.io/) | Windows installer |

Thanks to everyone who has contributed code to this project. Pull requests are welcome:

<a href="https://github.com/LONGHEIHEI/LinkPilot/graphs/contributors">
  <img src="https://contrib.rocks/image?repo=LONGHEIHEI/LinkPilot" alt="LinkPilot contributors" />
</a>

## Sponsors

<p>
  <a href="https://signpath.io/"><img src="support/SignPath/SignPath.png" alt="SignPath" height="38" /></a>
</p>

Free code signing provided by [SignPath.io](https://signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

**Code signing policy**

- **Releases**: Official installers are built from this repository by GitHub Actions. GitHub Releases is the authoritative release page; Tencent CNB Release is the official mainland China mirror when `CNB_TOKEN` is configured, and both distribute the same installer (the CNB update channel is temporarily disabled; see [release versioning](docs/RELEASE_VERSIONING.md) for restoration). The current CPUI release workflow keeps optional `LINKPILOT_CPUI_SIGN_*` signing hooks: binaries and the installer are signed only when the corresponding hooks/secrets are configured and otherwise remain unsigned; with full signing configured the publisher should show as **SignPath Foundation**. Automatic updates use the dedicated `linkpilot-cpui-update-channel` / `linkpilot-cpui-update-channel-preview` channels. When the manifest-signing key is configured, the workflow publishes the GitHub `latest.json` / `latest.json.sig` channel; clients verify the Ed25519 manifest, installer size, SHA-256, and Authenticode signature.
- **Committer and reviewer**: [Hypostasis-Cat](https://github.com/Hypostasis-Cat). Pull requests from non-committers must be reviewed by the maintainer before merging.
- **Approver**: [Hypostasis-Cat](https://github.com/Hypostasis-Cat). Each production signing request is manually approved in SignPath.
- **Privacy policy**: LinkPilot does not sell personal data or upload telemetry by default. It communicates with other networked systems only when the user or operator requests the relevant feature: forwarding selected traffic, checking for updates, downloading installers, and validating connectivity. CPUI does not include a built-in AI assistant, model providers, chat, or history; the optional MCP server listens only on the local loopback interface, exposes selected data to the connected MCP client only when enabled, and requires approvals through the write queue. Diagnostics are redacted by default, but application names, adapter identifiers, rule values, and manually entered text can still contain personal information. See the [CPUI MCP-only notes](docs/mcp-only.md).

## Support the project

LinkPilot is developed and maintained by a student in their spare time, and its core features remain free. If it has helped you, you can support it with a donation by scanning a code below. Thank you to everyone on the [Supporter Wall](https://linkpilot.com/en/sponsor/wall/). Donations are voluntary gifts: they are not commercial customization and do not influence the project's direction.

<div align="center">
  <table>
    <tr>
      <td align="center" width="320">
        <img src="support/wei.png" alt="WeChat donation QR code" width="260" />
        <br />
        <sub>WeChat (leave a nickname; otherwise listed as anonymous)</sub>
      </td>
      <td align="center" width="320">
        <img src="support/zhi.jpg" alt="Alipay donation QR code" width="260" />
        <br />
        <sub>Alipay (leave a nickname; otherwise listed as anonymous)</sub>
      </td>
    </tr>
  </table>
</div>

## Star History

[![Star History Chart](https://api.star-history.com/svg?repos=LONGHEIHEI/LinkPilot&type=Date)](https://star-history.com/#LONGHEIHEI/LinkPilot&Date)

## License

This project is licensed under the **AGPL-3.0** License. The software is provided "as is", and the author assumes no liability for any direct or indirect damages resulting from its use. See [LICENSE](LICENSE) for the full terms.
