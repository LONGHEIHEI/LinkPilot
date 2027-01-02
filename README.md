# LinkPilot

<p align="center">
  <img src="support/icon.ico" alt="LinkPilot 图标" width="128" height="128"><br><br>
  <a href="README.md">简体中文</a> | <a href="README_EN.md">English</a>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Version-0.1.29-0078d4?style=flat-square" alt="Version 0.1.29">
  <img src="https://img.shields.io/badge/Core-Go-00ADD8?style=flat-square&logo=go&logoColor=white" alt="Go Core">
  <img src="https://img.shields.io/badge/UI-Rust%20%2B%20CPUI-000000?style=flat-square&logo=rust&logoColor=white" alt="Rust and CPUI">
  <img src="https://img.shields.io/badge/Platform-Windows%2010%20%2F%2011-0078D4?style=flat-square&logo=windows" alt="Windows 10 and 11">
  <img src="https://img.shields.io/badge/License-AGPL--3.0-0078d4?style=flat-square" alt="AGPL-3.0">
</p>

LinkPilot 是一款面向 Windows 的开源多网卡聚合与分流工具。它把多个独立网络连接（有线网络、Wi-Fi、手机热点、USB 网络共享等）分配到不同的活动网卡上，使高并发下载、更新和多连接应用能够同时利用多条链路。

LinkPilot 做的是**连接级负载分配**，不会把单条 TCP 连接拆成多路。因此它适合 Steam、IDM、游戏平台更新器和浏览器大文件下载等高并发场景；单连接任务的速度仍受该连接所在链路限制。

当前主界面为 **LinkPilot CPUI**：Rust 界面 `linkpilot-ui.exe` 与 Go 无头后端 `linkpilot-backend.exe` 通过 JSONL stdio 通信，网络数据面由 Go Core 引擎 `linkpilot-engine.exe` 负责。正式安装后，由最小权限的 `LinkPilotCore` Windows 服务承担网络管理，界面本身不常驻管理员权限。

GitHub 仓库：[LONGHEIHEI/LinkPilot](https://github.com/LONGHEIHEI/LinkPilot)

## 目录

- [核心能力](#核心能力)
- [运行模式](#运行模式)
- [下载与安装](#下载与安装)
- [快速开始](#快速开始)
- [本地 DoH 与浏览器配置](#本地-doh-与浏览器配置)
- [与 Clash 等代理软件配合](#与-clash-等代理软件配合)
- [工作原理与仓库结构](#工作原理与仓库结构)
- [插件扩展](#插件扩展)
- [升级、卸载与反馈](#升级卸载与反馈)
- [开发与构建](#开发与构建)
- [常见问题](#常见问题)
- [使用须知与隐私](#使用须知与隐私)
- [开源协议](#开源协议)

## 核心能力

- **多网卡连接调度**：为每个新连接选择出站网卡，结合源地址绑定与 `IP_UNICAST_IF` 将套接字固定到真实物理链路。支持轮询、加权、自适应吞吐、延迟优先四种调度策略，网卡权重范围为 1–100。
- **系统代理与 TUN 两种模式**：系统代理模式提供本地 HTTP/HTTPS `10801` 与 SOCKS5 `10800`，默认接管 Windows 系统代理，也可关闭接管、仅向手动配置的应用提供本地端口；TUN 模式通过 Wintun 与 sing-box 接管更广泛的 TCP/UDP 流量，并结合 WFP、DNS 与路由规则完成分流。
- **路由与规则集**：按进程、域名、IP/CIDR 匹配手动分流规则，支持匹配顺序、冲突预览与测试匹配，可将流量指定为聚合、直连、以太网、Wi-Fi 或某张具体网卡。规则集订阅兼容 Clash / sing-box 风格域名列表，页面保留并可通过深链打开。
- **DNS 解析与管理**：支持代理 DNS 模式（FakeIP / Redir-Host）、解析策略与上游服务器（传统 DNS、DoH、自定义 DoT，校验证书且失败不降级为明文 DNS）、按域名的 DNS 规则与地址族策略、DNS 重写与自定义 Hosts（精确域名、通配符、IPv4/IPv6、不缓存及来源记录）、缓存查看与清理、解析历史筛选/分页/JSON 与 CSV 导出，以及解析测试。
- **连接与流量统计**：活动连接页展示每条连接的创建时间与规则归属，支持按进程、域名、目标、网卡、出口、协议筛选、排序与分组；流量统计页提供实时、趋势、明细三个标签，展示当前/峰值速率、会话与今日累计、域名/进程/出口/规则排行、吞吐趋势图，以及可筛选、排序、分页的已关闭连接明细与 JSON/CSV 导出（单次最多 300 条）。
- **单网卡受限域名**：按网卡记录不可达域名，并支持过期时间与旁路设置，避免后续连接继续分配到该链路。
- **诊断、健康检查与 MTU**：提供网卡探测、丢包/延迟/抖动、绑定 TCP 检查、支持日志与最近事件；诊断页提供只读网络自检与残留 LinkPilot TUN/系统代理的一键修复（需确认，仅处理 LinkPilot 所有的失活残留）；TUN 预检与 WFP 修复；MTU 检测、应用与恢复。详见[网络自检与残留状态修复](docs/network-diagnostics.md)。
- **本机 MCP 服务（可选）**：位于“系统设置 → MCP 服务”，在回环地址上提供 Streamable HTTP MCP 服务，使用 Bearer 令牌鉴权、只读模式与写入审批队列；写入操作不会自动执行。CPUI 不包含内置 AI 助手、模型提供商、对话或历史。
- **桌面体验**：支持中英双语、浅色/深色主题、原生 DWM 材质与全窗口壁纸、后台节流、原生托盘与单实例；安装后由 `LinkPilotCore` 服务承担网络管理。

## 运行模式

| 模式 | 覆盖范围 | 权限与兼容性 | 推荐场景 |
| --- | --- | --- | --- |
| 系统代理 | 遵循 Windows 系统代理的应用，或手动填写本地 HTTP/SOCKS5 端口的应用 | 更轻量；默认接管系统代理，也可关闭接管；不创建虚拟网卡 | IDM、浏览器、Steam 等代理感知型下载 |
| TUN 模式 | 更广泛的 TCP/UDP 与非代理感知流量 | 需要 `LinkPilotCore` 服务、Wintun/WFP；不能与其他 TUN 同时接管默认路由 | 游戏平台下载、WeGame、复杂分流和全局接管 |

## 下载与安装

> **Windows 安装包：**[GitHub Release v0.1.20](https://github.com/LONGHEIHEI/LinkPilot/releases/tag/v0.1.20) · [CNB Release v0.1.20](https://cnb.cool/LONGHEIHEI/LinkPilot/-/releases/tag/v0.1.20)
>
> 当前版本为 **v0.1.20**。请下载最新版 `LinkPilot-Setup-<version>.exe` 及同名 `.sha256` 校验文件。正式 Release 同时提供 `linkpilot-package-manifest.json` 与 `SHA256SUMS.txt`。
>
> 官方安装包由本仓库 GitHub Actions 的 `Release LinkPilot Desktop` 工作流在 `v*` 标签上构建并发布；发布流程与更新渠道见 [发布版本说明](docs/RELEASE_VERSIONING.md)。

**系统要求**：Windows 10（1809 及以上）/ Windows 11，x64。TUN 模式依赖随安装包提供的 Wintun 与 sing-box 运行时；安装、服务注册以及 TUN 等系统网络管理需要管理员授权。

## 快速开始

1. 让电脑同时连接至少两条可用网络，例如有线宽带 + Wi-Fi，或宽带 + 手机 USB/热点共享。
2. 启动 LinkPilot，在“应用概览”页刷新并勾选要加入聚合池的活动网卡，按需设置调度策略与权重；策略、网卡勾选和权重的修改会立即保存并生效。
3. 如使用 TUN 模式，在“系统诊断 → 健康检查”中运行 TUN 预检；在“系统诊断 → 诊断”中确认各链路具有有效 IPv4、网关、DNS 与源地址绑定能力。
4. 选择系统代理或 TUN 模式。低延迟游戏、语音和会议程序可先加入直连规则。
5. 开启聚合引擎，然后启动下载任务。若 Steam 已经运行，按界面提示重启 Steam 以完整应用代理设置。
6. 使用完毕后停止聚合或正常退出，LinkPilot 会恢复其接管的系统网络设置。

## 本地 DoH 与浏览器配置

部分站点（例如需要 ECH 的站点）在 Chrome 自身安全 DNS 关闭时无法获取 HTTPS RR / ECH 配置，从而在 TUN 模式下连接失败。LinkPilot 提供可选的本机回环 DoH 服务，用于在保留 LinkPilot DNS 规则、重写、Hosts、缓存与出口网卡绑定的同时，让浏览器通过 DoH 获取 `HTTPS`/`SVCB` 记录。

**自 v0.1.20 起，本地 DoH（Local DoH）为纯服务端模式**：

- 入口位于“域名解析 → 通用 → 本地 DoH”，默认关闭；开启前会显示确认提示。
- LinkPilot 只负责启动/停止本机回环 HTTPS DoH 服务器：`https://127.0.0.1:<port>/dns-query`（默认端口 `20853`，支持 GET 与 POST，仅监听 `127.0.0.1`）。需要启用该功能且引擎正在运行。
- 查询使用与 LinkPilot 其余部分相同的引擎解析器，因此遵循域名规则、重写、Hosts、解析记录、缓存与出口网卡绑定，并返回 `HTTPS`/`SVCB` 等记录。
- LinkPilot 为每次安装生成独立根 CA 与 `127.0.0.1` / `localhost` 叶证书，私有密钥受 DPAPI 与当前用户 ACL 保护，证书会自动续期与轮换。公开根 CA 导出为 `<data-dir>/local_doh/root_ca.der`（默认数据目录为 `%USERPROFILE%\.linkpilot`，可通过 `LINKPILOT_DATA_DIR` 覆盖）。显式禁用、首次激活失败、启动恢复时已禁用或卸载会清理生成证书。
- **LinkPilot 不会自动配置 Chrome，不会在启用/重启/禁用时写入 Chrome 策略，也不会将证书安装到 Windows 证书存储、系统 DNS、路由或代理设置。** 浏览器配置与根 CA 信任需要用户手动完成。
- 升级后的启动恢复、启用、禁用、停止、清理和卸载会尽力且幂等地清理 v0.1.18 / v0.1.19 中由 LinkPilot 实际写入且仍与所有权记录一致的 Chrome 策略值（`DnsOverHttpsMode`、`DnsOverHttpsTemplates`、`CACertificatesWithConstraints`）。用户已有或无关的 Chrome 策略以及 Windows 证书存储不会被修改；旧策略清理失败不会阻塞本地 DoH 的启用、重启或禁用，所有权状态会保留以便重试。

### 在 Chrome 中手动配置

1. 在 LinkPilot 的“域名解析 → 通用 → 本地 DoH”中启动本地 DoH，并记下页面显示的 URL 与根 CA 路径。
2. 打开 Chrome 的“设置 → 隐私和安全 → 安全 → 使用安全 DNS”，选择“自定义”/添加自定义提供商，填写：

   ```text
   https://127.0.0.1:<port>/dns-query
   ```

3. 手动将 `<data-dir>/local_doh/root_ca.der` 导入并信任（例如通过 Windows 或 Chrome 的证书导入界面，导入到当前用户的受信任根证书存储）。LinkPilot 不会代为安装证书。该根 CA 是每次安装独立生成的证书，请妥善保管私钥文件；若根 CA 轮换，需要重新导入更新后的 `root_ca.der`，停止使用本地 DoH 后请移除该信任项。
4. 重新加载目标站点。Chrome 的安全 DNS 设置按浏览器配置文件生效；Edge、Firefox 使用各自的安全 DNS 设置。

> **注意**：本地 DoH 仅在浏览器启用自身安全 DNS 时生效；手动信任根 CA 意味着操作系统或浏览器将该证书视为受信任根证书，并非仅限回环访问。配置外部 DoH 提供商虽然也能让浏览器获取记录，但会绕过 LinkPilot 的 DNS 规则、重写、Hosts、解析记录、缓存与出口绑定。详细说明与边界见 [浏览器安全 DNS 与本地 DoH 说明](docs/browser-doh.md)。

## 与 Clash 等代理软件配合

LinkPilot 不提供自动生成或写入 Clash/Mihomo 配置的功能，也不会修改第三方客户端配置或争抢其系统代理设置。可以手动让代理客户端的节点流量经过 LinkPilot 的多网卡聚合：

**方案一：系统代理模式（推荐，由 Clash/Mihomo 继续负责节点与规则）**

1. 在 LinkPilot 中关闭“接管系统代理”，以系统代理模式启动聚合，使 LinkPilot 仅提供本地 SOCKS5 `127.0.0.1:10800`（以及 HTTP `127.0.0.1:10801`）。
2. 在 Clash/Mihomo 的节点或订阅覆写中为节点配置 `dialer-proxy`，指向一个以 LinkPilot 本地 SOCKS5 为成员、以 `DIRECT` 作为回退的代理组；LinkPilot 停止后节点可回退直连。
3. 其他客户端中只有节点流量参与聚合，规则直连流量不参与：sing-box（含 GUI.for.SingBox 等）可为节点出站配置指向 `127.0.0.1:10800` 的 SOCKS5 出站并设置 `"detour": "linkpilot"`（无自动回退，停止 LinkPilot 前需移除 detour）；v2rayN、Hiddify、NekoBox 等支持前置/链式代理的客户端可将该 SOCKS5 设为前置。
4. 请自行确保只有一个程序接管 Windows 系统代理。

**方案二：LinkPilot 使用 TUN 模式**

两个 TUN 不能同时接管默认路由。请关闭代理软件的 TUN、只保留其系统代理，然后在 LinkPilot“路由管理”中手动为代理内核进程添加指向聚合的进程规则（例如 Mihomo、FlClash、Xray/V2Ray、Hiddify、NekoBox 内核）；如已有指向其他出口的进程规则，请自行调整以避免冲突。sing-box 内核与 LinkPilot 自带内核同名，无法靠进程名区分，请改用方案一。

LinkPilot 会识别 UU、迅游、雷神、奇游，以及 Clash/Mihomo 系列、v2rayN/V2Ray/Xray、NekoBox、Hiddify、Shadowsocks、Surge、Proxifier 等常见进程，并建立直连旁路以避免回环。如果第三方程序创建了 TUN/VPN 虚拟网卡并接管默认路由，请先关闭它再启动 LinkPilot TUN 模式；LinkPilot 会在修改系统网络前检测并阻止此类冲突。更多说明见[文档目录](docs/README.md)。

## 工作原理与仓库结构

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

| 路径 | 职责 |
| --- | --- |
| `engine/` | Go 网络引擎：SOCKS5/HTTP 代理、源网卡绑定 DNS/DoH、路由匹配、TUN/sing-box/WFP/路由生命周期、诊断与引擎 IPC |
| `desktop/` | Go 后端与平台服务：无头 JSONL 后端、服务编排与设置持久化、更新器、MCP、安装/升级/卸载事务、打包辅助 |
| `ui/` | Rust CPUI 工作区：`linkpilot-ipc`（wire 类型、客户端与校验）、`linkpilot-ui`（页面与设计系统）、`linkpilot-poc` |
| `protocol/` | 语言无关的协议契约、清单与示例消息 |
| `bin/` | 随包运行时 `sing-box.exe` 与 `wintun.dll` 及其来源、SHA-256 记录 |
| `docs/` | 架构、功能、发布与阶段记录；索引见 [`docs/README.md`](docs/README.md) |
| `tools/support/` | 随安装包分发的只读诊断与升级修复脚本 |
| `.github/workflows/` | CI 分层校验、标签发布与更新渠道工作流 |

## 插件扩展

LinkPilot 提供基于独立进程与 JSONL JSON-RPC 的可选插件平台（宿主 API `1.2.0`，协议 `linkpilot-plugin-v1`）：严格 `plugin.json` 清单、包路径与大小限制、可选 Ed25519 签名信任、最小权限（`storage` 与 `config_files`）、崩溃隔离与超时控制；插件输出必须经宿主规范校验。声明式钩子：`routing.rules` 仅在用户显式预览/合并后才写入分流规则；`config.files` 仅允许 5 个白名单目标（`npmrc`、`pip_conf`、`uv_toml`、`cargo_config`、`git_config`），由宿主固定映射用户配置路径，必须经只读预览与显式确认后才原子写入，首次应用前自动备份并支持冲突检测与恢复（`git_config` 只合并/替换/移除该插件的宿主托管块，保留其余 `~/.gitconfig` 字节），插件不能提供路径或自行改文件；`url.rewrites` 按用户配置的可信加速前缀生成 GitHub 下载链接的加速地址（或同路径主机替换），仅用于只读预览/复制，不自动改写浏览器网页导航或应用内更新器下载。仓库附带参考插件 Docker Registry Rules（`plugins/docker-registry-rules`）、Rust 示例插件 Rust Routing Rules（`plugins/examples/rust-routing-rules`）、内置插件 GitHub Download Accelerator（`plugins/github-download`，`url.rewrites`）、Git Clone Accelerator（`plugins/git-clone`，`git_config` 托管块 `insteadOf` 加速 clone/fetch + `pushInsteadOf` 保护 push 直连）、NPM Registry（`plugins/npm-registry`，镜像地址切换 + 可选路由默认关闭）、Package Mirrors（`plugins/pkg-mirrors`，镜像地址切换 + 可选路由默认关闭），以及 Go SDK（`plugins/sdk/go`）、零依赖 Rust SDK（`plugins/sdk/rust`）、管理命令行 `linkpilot-plugins`（含 `rewrite-url`）、headless `plugins.*` JSONL IPC（含 `plugins.previewUrlRewrite`）与 Rust CPUI「插件管理」页（安装、配置表单、规则预览/应用、配置文件预览/应用/恢复、通用「加速链接转换」只读预览与复制、日志与签名信任）；现有行为在未安装插件时保持不变，`1.0.0`/`1.1.0` 插件无需修改即可继续使用。详见[插件平台与开发集成规范](docs/plugins.md)与[插件协议 v1](protocol/plugins/v1/README.md)。

## 升级、卸载与反馈

- **应用内更新**：在“系统设置 → 常规 → 更新渠道”选择**正式版**（默认）或**预览版**（Beta / RC）。正式渠道只读取正式清单；预览渠道同时读取正式与预览清单，并选择有效更新中版本最高者。选择会被持久化保存，程序不会自动降级。更新清单使用 Ed25519 签名校验，安装包还需通过 SHA-256 与大小校验；带签名的安装包同时验证 Authenticode。下载前会检查官方镜像可达性，失败可重试或显式“仍要下载（跳过检查）”，不会硬阻断本地安装包；下载支持断点续传与断点缓存管理；更新历史保留最近 50 条并自动脱敏；安装前自动备份允许列表内的 LinkPilot 配置（最多 5 份），安装失败或中断时自动恢复并可在“关于与更新”中手动恢复/删除备份；同一版本多次失败会提示暂停自动重试，但仍可手动下载或安装本地安装包。详见[更新管理](docs/update-management.md)与[发布版本说明](docs/RELEASE_VERSIONING.md)。
- **覆盖升级**：可直接运行新版 `LinkPilot-Setup-<version>.exe`，安装流程会停止旧进程与 `LinkPilotCore` 服务、恢复旧网络状态并替换程序文件；`%USERPROFILE%\.linkpilot` 下的设备本地设置会保留。
- **卸载**：先停止聚合，再通过 Windows“应用”或开始菜单卸载。卸载器会停止 LinkPilot 进程与 `LinkPilotCore` 服务、恢复其接管的网络设置、清理 LinkPilot 自有的开机启动/快捷方式/防火墙规则，并清理旧版 LinkPilot 写入的 Chrome DoH 策略值与生成的本地 DoH 证书。`%USERPROFILE%\.linkpilot` 下的设备本地设置会为便于重装/回滚而保留；如不再需要可手动删除该目录。
- **旧名称兼容**：LinkPilot 与旧名称 HypoMux 是相互独立的程序，不迁移或清理 HypoMux 的数据、安装、服务或自启动。重命名前发布的旧客户端需手动下载并安装一次新的 LinkPilot 安装包，之后才会使用 LinkPilot 更新渠道；详见[重命名与兼容边界](docs/rename-linkpilot.md)。
- **问题反馈**：可通过 GitHub Issues 或 CNB 提交问题，并附上 [`tools/support/`](tools/support/README.md) 诊断脚本生成的报告。诊断脚本默认只读，报告会自动脱敏，但仍请自行确认其中不含手动输入的敏感信息。请勿在 Issue、日志或截图中公开令牌、私钥或敏感配置。

## 开发与构建

推荐环境：Windows 10 1809+ / Windows 11、Go 1.26+、Rust 1.89+（MSVC 工具链与 Windows SDK）。CPUI 主界面不需要 Node.js/npm/Wails；只有编译安装包时才需要 NSIS 3.11。仓库根目录 `bin/` 必须包含官方运行时文件 `sing-box.exe` 和 `wintun.dll`；当前随附 sing-box **1.14.4**、Wintun **0.14.1**，来源与 SHA-256 校验信息见 [`bin/README.md`](bin/README.md)。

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

# 3. CPUI 打包：暂存 payload，并在 makensis 可用时编译 LinkPilot-Setup-<version>.exe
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

- 版本元数据以 `desktop/VERSION` 为唯一来源，使用 `go -C desktop run ./cmd/release-version -version X.Y.Z -write` 同步，并用 `-check` 校验。发布由 [`.github/workflows/cpui-release.yml`](.github/workflows/cpui-release.yml) 在 `v*` 标签上触发（`Release LinkPilot Desktop`），使用固定版本 NSIS 3.11 构建 `LinkPilot-Setup-<version>.exe` 与 `.sha256`，发布 GitHub Release，并在配置 `CNB_TOKEN` / 更新清单签名密钥时同步 CNB Release 与更新渠道。
- 常规 CI 按改动分层（[CI 分层说明](docs/CI_TIERING.md)）：push / PR 默认只运行受影响路径的 quick 检查，文档改动仅做轻量校验；每周定时、手动触发、PR `full-ci` 标签及版本/发布/共享配置改动自动升级为 full 完整验证。`go-engine.yml` 保留手动完整引擎校验，`build.yml` 保留手动发布与每周遗留 Wails 校验。
- 遗留 Wails 桌面已精简为最小 Go 壳与静态占位页面，不再是当前 CPUI 主界面；`desktop` 根目录可直接执行 `go build ./...` / `go test ./...`，完整 Wails 安装包构建仍需 Wails v3 与 NSIS。
- 更完整的 CPUI 架构、页面、IPC 与测试说明见 [`ui/README.md`](ui/README.md)；开发约束见 [`AGENTS.md`](AGENTS.md)；文档索引见 [`docs/README.md`](docs/README.md)。

## 常见问题

**为什么单个文件下载速度没有叠加？**
LinkPilot 在连接级别分配负载，不会把同一条 TCP 连接拆分到多条链路。多线程/多连接下载、更新器和多任务并发才能利用多条链路的合并吞吐。

**开启 TUN 失败或与其他代理软件冲突？**
关闭其他程序的 TUN/VPN 虚拟网卡并确保其不再接管默认路由，再运行“系统诊断 → 健康检查”中的 TUN 预检；必要时使用 WFP 修复。将直连或代理内核进程加入对应路由规则。

**Chrome 在 TUN 模式下打不开部分站点？**
这类站点通常需要浏览器通过自身安全 DNS 获取 HTTPS RR / ECH 配置。可启用 LinkPilot 本地 DoH 并在 Chrome 中手动配置 URL 与根 CA，或为浏览器配置可用的安全 DNS 提供商（会绕过 LinkPilot DNS 规则）；详见[本地 DoH 与浏览器配置](#本地-doh-与浏览器配置)及 [`docs/browser-doh.md`](docs/browser-doh.md)。

**系统代理或网络设置异常/未恢复？**
先确认没有第二个程序同时接管 Windows 系统代理；重启 LinkPilot 或使用“系统诊断 → 健康检查”的修复流程。异常退出后也可使用 [`tools/support/`](tools/support/README.md) 中的诊断与升级修复脚本，必要时重新运行安装包恢复。

**如何提交诊断信息？**
运行 [`tools/support/`](tools/support/README.md) 中的 `Start-LinkPilot-Network-Diagnostics.cmd` 或 `Start-LinkPilot-Install-Diagnostics.cmd`，将输出报告目录或压缩包附在 Issue 中；提交前请自行检查是否包含敏感信息。

## 使用须知与隐私

LinkPilot 仅可在本人拥有或已获授权的设备与网络上使用，不得用于绕过未经授权的访问控制、安全措施或平台限制。

- **系统设置与权限**：运行时可能调整 Windows 系统代理、DNS、路由、WFP 与 MTU 等系统网络设置，需要相应权限；正式安装后由最小权限的 `LinkPilotCore` 服务承担这些操作，界面本身不常驻管理员权限。停止或卸载时会自动恢复 LinkPilot 接管的设置。
- **异常退出恢复**：若程序异常退出或网络状态未完全恢复，请重新启动 LinkPilot，或使用“系统诊断 → 健康检查”中的 WFP 修复；必要时可重新运行安装包。
- **适用范围**：多网卡聚合是连接级负载分配，不会让单条 TCP 连接突破原有链路速度，也不会把多条线路变成具有单一公网 IP 的链路。
- **延迟**：聚合侧重吞吐量，不保证降低延迟。竞技游戏、语音和视频会议建议使用直连规则或暂时停止聚合。
- **游戏与反作弊**：LinkPilot 不读取游戏内存、不注入 DLL，也不修改游戏私有协议数据包；第三方平台和反作弊规则各不相同，请遵守相应服务条款。
- **数据与隐私**：默认用户数据目录为 `%USERPROFILE%\.linkpilot`（可通过 `LINKPILOT_DATA_DIR` 覆盖）。程序默认不上传遥测；可选的 MCP 服务只监听回环地址，使用持久 Bearer 令牌、只读模式与写入审批队列。诊断信息默认脱敏，但应用名称、网卡标识、规则匹配值和手动输入内容仍可能包含个人信息。详见 [MCP 服务说明](docs/mcp-only.md)。

## 开源协议

本项目基于 **AGPL-3.0** 开源协议。软件按“原样”提供，作者不承担因使用本工具导致的任何直接或间接损失。完整条款见 [LICENSE](LICENSE)。
