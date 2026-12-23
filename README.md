# LinkPilot

<p align="center">
  <img src="support/icon.ico" alt="LinkPilot 图标" width="128" height="128"><br><br>
  <a href="README.md">简体中文</a> | <a href="README_EN.md">English</a>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Version-0.1.6-0078d4?style=flat-square" alt="Version 0.1.6">
  <img src="https://img.shields.io/badge/Core-Go-00ADD8?style=flat-square&logo=go&logoColor=white" alt="Go Core">
  <img src="https://img.shields.io/badge/UI-Rust%20%2B%20CPUI-000000?style=flat-square&logo=rust&logoColor=white" alt="Rust and CPUI">
  <img src="https://img.shields.io/badge/Platform-Windows%2010%20%2F%2011-0078D4?style=flat-square&logo=windows" alt="Windows 10 and 11">
</p>

LinkPilot 是一款面向 Windows 的开源多网卡聚合与分流工具。它把多个独立连接分配到多张活动网卡，让有线网络、Wi-Fi、手机热点或 USB 网络共享能够同时承担流量。

LinkPilot 聚合的是多个独立连接，而不是把单条 TCP 连接拆成多路。因此，它尤其适合 Steam、IDM、游戏平台更新器、浏览器大文件下载等高并发场景；单连接任务的速度仍受该连接本身限制。

当前主界面为 **CPUI**（Rust 界面 `linkpilot-ui.exe` + Go 无头后端 `linkpilot-backend.exe`），网络数据面由 Go Core 引擎 `linkpilot-engine.exe` 负责，正式安装后由最小权限的 `LinkPilotCore` Windows 服务承担网络管理权限。

官方网站与使用文档：[https://linkpilot.com](https://linkpilot.com)

## 与 HypoMux 的关系

LinkPilot 前身是 **[HypoMux](https://github.com/Hypostasis-Cat/HypoMux/tree/main)**，旧仓库地址为 [https://github.com/Hypostasis-Cat/HypoMux/tree/main](https://github.com/Hypostasis-Cat/HypoMux/tree/main)。

LinkPilot 与 HypoMux 是彼此独立的程序，可以并存，也可以分别卸载：

- LinkPilot 只管理自己的文件、注册表项、服务、计划任务、进程与数据，不会读取、迁移或清理 HypoMux 的任何状态。
- 从旧版本切换时，需要手动下载并运行一次 LinkPilot 安装包；旧客户端不会收到 LinkPilot 新更新渠道的推送。
- 完整的命名映射、隔离边界与升级说明见[重命名与兼容说明](docs/rename-linkpilot.md)。

## 目录

- [与 HypoMux 的关系](#与-hypomux-的关系)
- [下载](#下载)
- [界面预览](#界面预览)
- [核心功能](#核心功能)
- [两种运行模式如何选择](#两种运行模式如何选择)
- [快速开始](#快速开始)
- [与 Clash 等代理软件配合使用](#与-clash-等代理软件配合使用)
- [第三方代理与游戏加速器兼容](#第三方代理与游戏加速器兼容)
- [工作原理](#工作原理)
- [使用须知](#使用须知)
- [实测效果](#实测效果)
- [开发与构建](#开发与构建)
- [致谢](#致谢)
- [赞助方](#赞助方)
- [支持项目](#支持项目)
- [Star 历史](#star-历史)
- [开源协议](#开源协议)

## 下载

> **Windows 安装包：**[GitHub Releases](https://github.com/LONGHEIHEI/LinkPilot/releases/latest) · [腾讯 CNB Release](https://cnb.cool/LONGHEIHEI/LinkPilot/-/releases/latest)
>
> 下载最新版 `LinkPilot-Setup-<version>.exe` 与同名 `.sha256`。当前 CPUI 主界面由 [`.github/workflows/cpui-release.yml`](.github/workflows/cpui-release.yml)（`Release LinkPilot Desktop`）在 `v*` 标签上构建发布；旧 Wails 桌面的 `LinkPilot_Setup_<version>.exe` 不属于当前 CPUI 主界面。
>
> 签名与发布方式见[代码签名政策（Code signing policy）](#赞助方)。

## 界面预览

> 以下截图来自早期版本，仅用于展示多网卡聚合场景；当前 0.1.6 使用全新的 CPUI 界面与页面布局。

<p align="center">
  <img src="assets/ui_idle_2.5.png" alt="LinkPilot 早期版本桌面界面" width="850" style="border-radius: 8px; box-shadow: 0 4px 12px rgba(0,0,0,0.15);">
</p>

<p align="center">
  <img src="assets/paper_dark.png" alt="LinkPilot 早期版本深色自定义主题" width="850" style="border-radius: 8px; box-shadow: 0 4px 12px rgba(0,0,0,0.15);">
</p>

## 核心功能

- **系统代理与 TUN 两种模式**：系统代理模式提供本地 HTTP/HTTPS `10801` 与 SOCKS5 `10800`，默认接管 Windows 系统代理，也可关闭接管、仅向手动配置的应用提供本地端口；TUN 模式通过 Wintun 与 sing-box 接管更广泛的系统流量，并结合 WFP、DNS 和路由规则完成分流。
- **多网卡连接调度**：为每个新连接选择出站网卡，并使用源地址绑定与 `IP_UNICAST_IF` 将套接字固定到真实物理链路；支持轮询、加权、自适应吞吐、延迟优先四种调度策略，网卡权重可设为 1–100。
- **路由与规则集**：按进程、域名、IP/CIDR 匹配，支持手动规则与规则集订阅（兼容 Clash / sing-box 域名列表）、匹配顺序设置、冲突预览与“测试匹配”；可将流量指定为聚合、直连、以太网、Wi-Fi 或某张具体网卡。
- **连接与命中统计**：提供实时连接与统计视图，支持按进程、域名、目标、网卡、出口、协议筛选排序与分组；显示每条连接的规则归属，以及各条规则和规则集的命中次数、流量（包含零命中、已禁用或不可用的状态）。
- **单网卡受限域名**：按网卡记录不可达域名，并支持过期时间与旁路设置，避免后续连接继续分配到该链路。
- **专用 DNS 页面**：支持代理 DNS 模式（FakeIP / Redir-Host）、解析策略与上游服务器（含 DoH 与自定义 DoT；校验证书，失败不降级为明文 DNS）、按域名的 DNS 规则与地址族策略、DNS 重写/自定义 Hosts（精确域名 `example.com`、通配符 `*.example.com`、IPv4/IPv6、不缓存、Hosts 来源记录）、DNS 缓存查看/单条删除/清空、解析历史筛选与 JSON/CSV 导出，以及 DNS 解析测试对话框。
- **诊断、健康检查与 MTU**：诊断页提供网卡探测、丢包/延迟/抖动、绑定 TCP 检查、支持日志与最近事件；健康检查页提供 TUN 预检与 WFP 修复；MTU 页支持检测、应用与恢复。
- **MCP 服务（可选，仅本机）**：MCP 服务页提供回环地址上的 Streamable HTTP MCP 服务、Bearer 令牌鉴权、只读模式与写入审批队列。CPUI 不提供内置 AI 助手、模型提供商、对话或历史，也不暴露 `ai.*` 方法。
- **桌面体验与最小权限**：CPUI 共 13 个页面：概览、连接、拦截域名、路由、规则集、DNS、诊断、健康检查、MTU、MCP 服务、设置，以及设置页内的外观与关于与更新（设置页标签为“常规 / 外观 / 关于与更新”）；支持中英双语、浅色/深色、原生 DWM 材质与全窗口壁纸、后台节流、原生托盘与单实例。界面本身不常驻管理员权限，安装后由最小权限的 `LinkPilotCore` Windows 服务承担网络管理。

### 两种运行模式如何选择

| 模式 | 覆盖范围 | 权限与兼容性 | 推荐场景 |
| --- | --- | --- | --- |
| 系统代理 | 遵循 Windows 系统代理的应用，或手动填写本地 HTTP/SOCKS5 端口的应用 | 更轻量；默认接管系统代理，也可关闭接管；不创建虚拟网卡 | IDM、浏览器、Steam 等代理感知型下载 |
| TUN 模式 | 更广泛的 TCP/UDP 与非代理感知流量 | 需要 `LinkPilotCore` 服务、Wintun/WFP；不能与其他 TUN 同时接管默认路由 | 游戏平台下载、WeGame、复杂分流和全局接管 |

## 快速开始

1. 让电脑同时连接至少两条可用网络，例如有线宽带 + Wi-Fi，或宽带 + 手机 USB/热点共享。
2. 启动 LinkPilot，在“概览”页刷新并勾选要加入聚合池的活动网卡，按需设置调度策略与权重。
3. 在“健康检查”页运行 TUN 预检（如使用 TUN 模式），并在“诊断”页确认各链路具有有效 IPv4、网关、DNS 与源地址绑定能力。
4. 选择系统代理或 TUN 模式。低延迟游戏、语音和会议程序可先加入直连规则。
5. 开启聚合引擎，再启动下载任务。若 Steam 已经运行，按界面提示重启 Steam 以完整应用代理设置。
6. 使用完毕后停止聚合或正常退出，LinkPilot 会恢复其接管的系统网络设置。

## 与 Clash 等代理软件配合使用

CPUI 版本没有旧 Wails 桌面的“配置联动”对话框，也不提供自动生成或写入 Clash/Mihomo 配置的功能；可以在 CPUI 中手动让 Clash/Mihomo、sing-box 等客户端把节点流量交给 LinkPilot 的多网卡聚合。

**方案一：系统代理模式（推荐保持 Clash/Mihomo 负责节点与规则）**

1. 在 LinkPilot“设置”中关闭“接管系统代理”，以系统代理模式启动聚合，使 LinkPilot 只提供本地 SOCKS5 `127.0.0.1:10800`（以及 HTTP `127.0.0.1:10801`）。
2. 让 Clash/Mihomo 继续负责系统代理、TUN、节点和分流规则；在节点或订阅覆写中为节点配置 `dialer-proxy`，指向一个以 LinkPilot 本地 SOCKS5 `127.0.0.1:10800` 为成员、以 `DIRECT` 作为回退的代理组。LinkPilot 停止时，节点可回退直连。
3. 其他客户端（只有节点流量参与聚合，规则中的直连流量不参与）：sing-box（含 GUI.for.SingBox 等）可为节点出站配置指向 `127.0.0.1:10800` 的 SOCKS5 出站并设置 `"detour": "linkpilot"`；该方式没有自动回退，停止 LinkPilot 时需先移除 detour。v2rayN、Hiddify、NekoBox 等支持“前置代理 / 链式代理”的客户端，可将 SOCKS5 `127.0.0.1:10800` 设为前置。
4. LinkPilot 不会自动修改第三方客户端配置，也不会争抢其系统代理设置；请自行确保只有一个程序接管 Windows 系统代理。

**方案二：LinkPilot 使用 TUN 模式**

两个 TUN 不能同时接管默认路由。请关闭代理软件的 TUN、只保留其系统代理，再在 LinkPilot“路由”页手动为代理内核进程添加一条指向聚合的进程规则（例如正在运行的 Mihomo、FlClash、Xray/V2Ray、Hiddify、NekoBox 内核）；如果已有指向其他出口的进程规则，请自行调整以避免冲突。sing-box 内核与 LinkPilot 自带内核同名，无法靠进程名区分，请改用上面的前置 SOCKS5 / detour 方案。

> 旧 Wails 桌面（`desktop/frontend` 中的 `ProxyChainDialog` / `proxyChain.ts`）曾提供 Clash 配置联动脚本生成；该功能仅存在于遗留 Wails 前端，当前 CPUI 未包含对应的 IPC 或界面。

## 第三方代理与游戏加速器兼容

LinkPilot 会识别 UU、迅游、雷神、奇游，以及 Clash/Mihomo 系列、v2rayN/V2Ray/Xray、NekoBox、Hiddify、Shadowsocks、Surge、Proxifier 等常见进程，并建立直连旁路以避免回环。仍需注意：

- 两个程序不应同时争用 Windows“系统代理”开关。使用 LinkPilot 系统代理模式时，请关闭另一个程序的系统代理接管。
- 如果第三方程序创建了 TUN/VPN 虚拟网卡并接管默认路由，请先关闭它，再启动 LinkPilot TUN 模式。LinkPilot 会在修改系统网络前检测并阻止此类冲突。

更多说明见[分流规则文档](https://linkpilot.com/docs/routing#第三方代理与加速器)。

## 工作原理

```text
应用连接
   │
   ├─ 系统代理：HTTP/HTTPS 10801 · SOCKS5 10800（默认接管系统代理）
   └─ TUN 模式：Wintun + sing-box + WFP/DNS/路由规则
                         │
                  linkpilot-engine.exe
                         │
               按连接选择聚合/直连/指定网卡
                ┌────────┼────────┐
              网卡 1   网卡 2   网卡 3
                └────────┴────────┘
                   合并吞吐

界面与控制：
linkpilot-ui.exe（Rust CPUI） ⇄ JSONL stdio ⇄ linkpilot-backend.exe（Go 无头后端）
                                                   │
                                                   └─ LinkPilotCore Windows 服务 / linkpilot-engine.exe
```

## 使用须知

LinkPilot 仅可在本人拥有或已获授权的设备与网络上使用，不得用于绕过未经授权的访问控制、安全措施或平台限制。

- **系统设置与权限**：运行时可能调整 Windows 系统代理、DNS、路由、WFP 与 MTU 等系统网络设置，需要相应的系统权限；正式安装后由最小权限的 `LinkPilotCore` 服务承担这些操作，界面本身不常驻管理员权限。停止或卸载时会自动恢复 LinkPilot 接管的设置。
- **异常退出恢复**：如果程序异常退出或网络状态未完全恢复，请重新启动 LinkPilot，或使用程序的网络恢复流程 / “健康检查”页的 WFP 修复；必要时可重新运行安装包进行恢复。
- **适用范围**：多网卡聚合是**连接级负载分配**，不会让单条 TCP 连接突破其原有链路速度，也不会把多条线路变成具有单一公网 IP 的链路。
- **延迟**：聚合侧重吞吐量，不保证降低延迟。竞技游戏、语音和视频会议建议使用直连规则或暂时停止聚合。
- **游戏与反作弊**：LinkPilot 不读取游戏内存、不注入 DLL，也不修改游戏私有协议数据包；但第三方平台和反作弊规则各不相同，用户仍应遵守相应服务条款。
- **数据与隐私**：默认用户数据目录为 `%USERPROFILE%\.linkpilot`（可通过 `LINKPILOT_DATA_DIR` 覆盖）。程序默认不上传遥测；可选的 MCP 服务只监听本机回环地址，使用 Bearer 令牌、只读模式与写入审批队列，写入操作不会自动执行。诊断信息默认脱敏，但应用名称、网卡标识、规则匹配值和手动输入内容仍可能包含个人信息。详见 [MCP 服务说明](docs/mcp-only.md)。

## 实测效果

以下截图来自早期版本的真实多网卡、多连接测试，实际速度取决于每条线路、下载源、并发数、磁盘和 CPU，不能视为性能保证。

| IDM 多线程下载 | Steam 游戏更新 |
| --- | --- |
| <img src="assets/screenshot_2.0_idm.png" alt="IDM 多网卡并发下载" width="420"> | <img src="assets/screenshot_steam.png" alt="Steam 多网卡并发更新" width="420"> |

| WeGame 游戏下载 | 任务管理器多网卡吞吐 |
| --- | --- |
| <img src="assets/screenshot_2.0_wegame.png" alt="WeGame 多网卡并发下载" width="420"> | <img src="assets/screenshot_taskmgr.png" alt="任务管理器多网卡吞吐" width="300"> |

## 开发与构建

推荐环境：Windows 10 1809+ / Windows 11、Go 1.26+、Rust 1.89+（MSVC 工具链与 Windows SDK）。CPUI 主界面不需要 Node.js/npm/Wails；只有编译安装包时才需要 NSIS 3.11。仓库根目录 `bin/` 必须包含官方运行时文件 `sing-box.exe` 和 `wintun.dll`；当前随附 sing-box **1.14.4**、Wintun **0.14.1**，来源与 SHA-256 校验信息见[运行时说明](bin/README.md)。

```powershell
# 1. Go 无头后端、安装/卸载事务助手与 CPUI 打包测试（在 desktop/ 下）
Set-Location desktop
gofmt -l cmd internal
go vet ./internal/headless ./internal/services/... ./internal/setup/... ./internal/cpuipackaging ./cmd/...
go test ./internal/headless ./internal/services/... ./internal/setup/... ./internal/cpuipackaging ./cmd/linkpilot-backend ./cmd/linkpilot-setup -count=1 -timeout 300s
go build -o bin\linkpilot-backend.exe ./cmd/linkpilot-backend
go build -o bin\linkpilot-setup.exe ./cmd/linkpilot-setup

# 可选：Core 引擎测试
go -C ../engine test ./...

# 2. Rust CPUI 工作区：格式、检查、测试与发布构建（在 ui/ 下）
Set-Location ..\ui
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --release --locked

# 3. CPUI 打包：暂存 payload 并在 makensis 可用时编译 LinkPilot-Setup-<version>.exe
#    只暂存/编译，不安装软件；缺少 NSIS 时加 -AllowMissingMakensis
Set-Location ..
.\desktop\build\cpui\package.ps1 -OutputRoot "$env:TEMP\cpui-package" -AllowMissingMakensis
```

本地运行 CPUI：

```powershell
$env:LINKPILOT_BACKEND = "C:\path\to\LinkPilot\desktop\bin\linkpilot-backend.exe"
$env:LINKPILOT_DATA_DIR = "C:\path\to\fixture-or-profile-dir"
.\ui\target\release\linkpilot-ui.exe
# 可选：--silent 以隐藏主窗口启动（托盘或第二实例可重新显示）
```

说明：

- 版本元数据以 `desktop/VERSION` 为唯一来源，使用 `go -C desktop run ./cmd/release-version -version X.Y.Z -write` 同步，并用 `go -C desktop run ./cmd/release-version -check` 校验；发布流程见 [发布版本说明](docs/RELEASE_VERSIONING.md)。
- 当前发布由 [`.github/workflows/cpui-release.yml`](.github/workflows/cpui-release.yml) 在 `v*` 标签上触发（`Release LinkPilot Desktop`），使用固定版本 NSIS 3.11 构建 `LinkPilot-Setup-<version>.exe` 与 `.sha256`，并发布 GitHub Release；CNB 更新通道当前通过临时开关屏蔽，配置更新清单签名密钥后发布 GitHub 更新渠道，恢复 CNB 需打开开关并配置对应 secrets。
- 遗留 Wails 桌面（`desktop/main.go`、`desktop/frontend/`）仍保留在仓库中，但不是当前 CPUI 主界面；其构建需要 Node.js、pnpm 与 Wails，且 `desktop/frontend/dist` 未构建时 `desktop` 根目录的 `go build ./...` 会因既有 `go:embed` 失败。
- 更完整的 CPUI 架构、页面、IPC 与测试说明见 [`ui/README.md`](ui/README.md)。

## 致谢

LinkPilot 建立在这些优秀的开源项目之上：

| 项目 | 在 LinkPilot 中的用途 |
| --- | --- |
| [sing-box](https://github.com/SagerNet/sing-box) | TUN 模式的代理核心 |
| [Wintun](https://www.wintun.net/) | Windows 虚拟网卡驱动 |
| [gVisor](https://github.com/google/gvisor) | sing-box 使用的用户态网络栈 |
| CPUI 0.4.0（`cpui` / `cpui-desktop` / `cpui-icons`） | Rust 原生桌面界面框架 |
| [pulldown-cmark](https://github.com/pulldown-cmark/pulldown-cmark) | 更新说明的 GFM Markdown 渲染 |
| [qrcode](https://github.com/kennytm/qrcode-rust) | 关于页面的二维码生成 |
| [go-winio](https://github.com/microsoft/go-winio) | Windows 命名管道通信 |
| [NSIS](https://nsis.sourceforge.io/) | Windows 安装程序 |

感谢所有为本项目贡献代码的开发者，欢迎提交 Pull Request：

<a href="https://github.com/LONGHEIHEI/LinkPilot/graphs/contributors">
  <img src="https://contrib.rocks/image?repo=LONGHEIHEI/LinkPilot" alt="LinkPilot 贡献者" />
</a>

## 赞助方

<p>
  <a href="https://signpath.io/"><img src="support/SignPath/SignPath.png" alt="SignPath" height="38" /></a>
</p>

Windows 代码签名服务由 [SignPath.io](https://signpath.io/) 免费提供，证书由 [SignPath Foundation](https://signpath.org/) 颁发。

**代码签名政策（Code signing policy）**

- **发布**：官方安装包由本仓库的 GitHub Actions 构建。GitHub Releases 是权威发布页；腾讯 CNB Release 在对等配置 `CNB_TOKEN` 时作为中国大陆官方镜像，两处分发同一安装包（CNB 更新通道当前临时屏蔽，恢复方式见[发布版本说明](docs/RELEASE_VERSIONING.md)）。当前 CPUI 发布工作流保留可选的 `LINKPILOT_CPUI_SIGN_*` 签名钩子：只有配置对应 hooks/secrets 时才会对二进制与安装包签名，未配置时产物为未签名，完整配置后发布者应显示为 **SignPath Foundation**。自动更新使用独立的 `linkpilot-cpui-update-channel` / `linkpilot-cpui-update-channel-preview` 渠道；配置清单签名密钥时发布 GitHub 更新渠道 `latest.json` / `latest.json.sig`，客户端校验 Ed25519 清单、安装包大小、SHA-256 与 Authenticode 签名。
- **提交者与审阅者**：[Hypostasis-Cat](https://github.com/Hypostasis-Cat)。非提交者发起的 Pull Request 须经其审阅后方可合并。
- **签名审批者**：[Hypostasis-Cat](https://github.com/Hypostasis-Cat)。每次生产环境签名请求都在 SignPath 中人工批准。
- **隐私政策**：LinkPilot 不出售个人数据，也不默认上传遥测。程序只在用户或软件操作者请求相应功能时与其他网络系统通信：转发所选流量、检查更新、下载安装包和验证连通性。CPUI 不包含内置 AI 助手、模型提供商、对话或历史；可选的 MCP 服务仅监听本机回环地址，启用后所开放的数据会返回所连接的 MCP 客户端，写入操作需经审批队列确认。诊断默认脱敏，但应用名称、网卡标识、规则匹配值和手动输入内容仍可能包含个人信息。详见 [CPUI 仅 MCP 服务说明](docs/mcp-only.md)。

## 支持项目

LinkPilot 由在校学生在业余时间独立开发和维护，核心功能永久免费。如果它帮到了你，欢迎扫码赞赏，感谢[赞助墙](https://linkpilot.com/sponsor/wall/)上的每一位支持者。赞赏属于无偿赠予，不等同于商业定制，也不影响项目的开发方向。

<div align="center">
  <table>
    <tr>
      <td align="center" width="320">
        <img src="support/wei.png" alt="微信赞赏码" width="260" />
        <br />
        <sub>微信赞赏（请备注昵称，未备注则显示为匿名）</sub>
      </td>
      <td align="center" width="320">
        <img src="support/zhi.jpg" alt="支付宝赞赏码" width="260" />
        <br />
        <sub>支付宝赞赏（请备注昵称，未备注则显示为匿名）</sub>
      </td>
    </tr>
  </table>
</div>

## Star 历史

<a href="https://www.star-history.com/?repos=LONGHEIHEI%2FLinkPilot&type=date&legend=top-left">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=LONGHEIHEI/LinkPilot&type=date&theme=dark&legend=top-left&sealed_token=TqDZoh8oANl5EOyQEV_OiCtR6pkXcRlH3EJEWuYR_VZq2Kuenl7rWWNzwKjvQjVFjahCDAL-e5Qcr0PqhEKIXMv1kyYwrH0xIWcn6A724P7r5jNz3Hqqg7XNtaPU3Rf2h4olUGuG0rLh54fUCS2zB_m5GSgH5uEP7jnJJQi7yxaGmGgC6JlI4M-hQiIC" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=LONGHEIHEI/LinkPilot&type=date&legend=top-left&sealed_token=TqDZoh8oANl5EOyQEV_OiCtR6pkXcRlH3EJEWuYR_VZq2Kuenl7rWWNzwKjvQjVFjahCDAL-e5Qcr0PqhEKIXMv1kyYwrH0xIWcn6A724P7r5jNz3Hqqg7XNtaPU3Rf2h4olUGuG0rLh54fUCS2zB_m5GSgH5uEP7jnJJQi7yxaGmGgC6JlI4M-hQiIC" />
   <img alt="Star History Chart" src="https://api.star-history.com/chart?repos=LONGHEIHEI/LinkPilot&type=date&legend=top-left&sealed_token=TqDZoh8oANl5EOyQEV_OiCtR6pkXcRlH3EJEWuYR_VZq2Kuenl7rWWNzwKjvQjVFjahCDAL-e5Qcr0PqhEKIXMv1kyYwrH0xIWcn6A724P7r5jNz3Hqqg7XNtaPU3Rf2h4olUGuG0rLh54fUCS2zB_m5GSgH5uEP7jnJJQi7yxaGmGgC6JlI4M-hQiIC" />
 </picture>
</a>

## 开源协议

本项目基于 **AGPL-3.0** 开源协议，软件按“原样”提供，作者不承担因使用本工具导致的任何直接或间接损失。完整条款见 [LICENSE](LICENSE)。
