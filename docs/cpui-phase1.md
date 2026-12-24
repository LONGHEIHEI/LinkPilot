# LinkPilot CPUI 重构 Phase 1 报告

- 分支：`LONGHEIHEI/cpui-refactor`（Phase 0 提交 `e4703f66c843d6fa1db2182471efffd3bbe7696e`）
- 范围：CPUI 0.4.0 完整 P0/P1 桌面 UI、Go 无头后端 Phase 1 协议、Rust IPC 验证/队列/测试、托盘与单实例产品化、GFM/QR、Live2D 决策记录
- 对应工作区说明：[`ui/README.md`](../ui/README.md)
- 前置报告：[`docs/cpui-phase0.md`](cpui-phase0.md)
- 日期：2026-12-20

## 摘要

Phase 1 把 Phase 0 的垂直切片扩展为可运行的 LinkPilot CPUI 桌面应用：

- Go 无头后端白名单从 11 个方法、1 个事件扩展到 **85 个方法**（3 个 `system.*` + 8 个 Phase 0 方法 + 74 个 Phase 1 方法）和 **10 个事件主题**；其中 11 个 Phase 1 方法为协议扩展；`tun.latest` 返回最近一次 TUN 预检快照。（`dns.cacheEntries`/`dns.deleteCacheEntry`/`dns.exportRecords` 为后续 DNS 增强新增，见 [`docs/cpui-dns-features.md`](cpui-dns-features.md)。）
- Rust `linkpilot-ipc` 补齐全部 Phase 1 类型化客户端、客户端参数校验 `IpcError::Validation`、串行/合并写队列 `WriteQueue` 和支持 Phase 1 方法/事件的 mock backend；真实 Go 后端垂直切片在临时 profile 目录中跑通握手、读写、事件与错误路径。
- `linkpilot-ui` 实现 13 个页面：概览、连接、拦截域名、路由、规则集、诊断、健康（TUN/WFP）、MTU、NAT、AI、设置、外观、关于/更新；包含可折叠侧边栏、自定义标题栏、中文/英文切换、浅/深主题、Toast、加载/空/错误状态、分页、确认对话框、事件驱动刷新和仅发送脏字段的设置保存。
- 产品化：更新说明使用 `pulldown-cmark` 渲染 GFM Markdown；关于页为官网/最新发布链接生成 QR；实现原生托盘菜单、单实例、关闭到托盘、`--silent` 启动和第二实例唤起；记录原生托盘与无边框 CPUI 弹出层的取舍。
- Live2D：Option A（WebView2 overlay + Cubism SDK）无法在当前环境执行/验证；发布 **Option C 预渲染精灵回退**，在关于页用 `Option C` 与警告徽标明确标注，不引入 Live2D 运行时，也不捆绑精灵资源。
- 验证：Rust `cargo fmt --check`、`cargo clippy --workspace --all-targets`、`cargo test --workspace`（50 个测试）、`cargo build --release` 全部通过；Go `gofmt`、`go vet`、`go test ./internal/headless ./internal/services/...`（`headless` 10 个测试、`services` 全量通过）全部通过；`desktop/bin/linkpilot-backend.exe` 已重建。
- 主要差距：真实中文 IME、鼠标/键盘、托盘点击、多 DPI 与屏幕阅读器人工验收未完成；破坏性主机操作未做人工端到端验证；Wails 对比构建因缺少 Node/pnpm/Wails 与 `desktop/frontend/dist` 未重跑；CPUI 壳层尚未实现原生 DWM Mica/全窗口壁纸合成。

## 1. 范围、约束与交付物

遵守的边界：

- 不修改 `engine/` 业务逻辑；`desktop/` 仅在无头后端和 `desktop/internal/services` 增加必要的显式路径/导入/查询方法及并发安全修正，保留 Wails 入口、嵌入声明和旧 React 前端。
- CPUI crates（`cpui`、`cpui-desktop`、`cpui-icons`）继续精确锁定为 `=0.4.0`，提交 `ui/Cargo.lock`。
- 中英文文案同时维护；不调用 websearch/webfetch；不修改 `main`、不 force push、不开 PR。
- 未删除或覆盖他人已有工作；Phase 0 文档、协议与既有测试保留。

交付物：

| 路径 | 内容 |
| --- | --- |
| `desktop/internal/headless/handlers.go` | Phase 1 方法分发与参数校验 |
| `desktop/internal/headless/events.go` | 事件基线、状态轮询与去重推送 |
| `desktop/internal/headless/host_open_windows.go`、`host_open_other.go` | `host.openDirectory` / `host.openURL` 平台实现 |
| `desktop/internal/headless/phase1_test.go` | 真实服务图的 Phase 1 集成测试 |
| `desktop/internal/services/*.go` | 显式路径导入/导出、外观壁纸导入、诊断日志、拦截域名添加等最小扩展 |
| `ui/crates/linkpilot-ipc/` | Phase 1 类型、客户端、校验、写队列、mock backend、集成测试 |
| `ui/crates/linkpilot-ui/` | 13 页 CPUI 应用、托盘/单实例、Markdown/QR、页面与校验实现 |
| `ui/README.md` | Phase 1 构建/运行/IPC 快速参考 |
| `docs/cpui-phase1.md` | 本报告 |
| `docs/migration/ui-migration-matrix.md` | CPUI Phase 1 页面映射与验收状态补充 |

## 2. Go 无头后端与协议

### 2.1 方法与事件覆盖

`Server.SupportedMethods()` 返回 85 个排序后的方法：`system.handshake` / `system.ping` / `system.shutdown`、Phase 0 的 8 个方法，以及 `PHASE1_METHODS` 中的 74 个方法（含后续 DNS 增强的 `dns.cacheEntries`/`dns.deleteCacheEntry`/`dns.exportRecords`）；其中 11 个为协议扩展，包括 `engine.hotspot.*`（7 个）、`engine.steamCdn.status/setEnabled`（2 个）和 `routing.previewBatch` / `routing.listProcessChoices`（2 个）。

| 领域 | 方法与说明 | 后端/UI 覆盖 |
| --- | --- | --- |
| system / Phase 0 | `system.handshake`、`system.ping`、`system.shutdown`；`settings.snapshot`、`engine.snapshot`、`adapter.list`、`blockedDomains.list`、`blockedDomains.remove`、`blockedDomains.clear`、`routing.snapshot`、`appearance.load` | 保留并通过兼容测试；UI 主要使用 `settings.snapshot`、`engine.snapshot`、`adapter.list`、`blockedDomains.list/remove/clear`、`routing.snapshot`，外观改用 `appearance.snapshot` |
| 设置 / 自启动 | `settings.update`、`settings.setAutostart`、`settings.setAutoStartEngine`；`autostart.get`、`autostart.set` | 设置页读写；`settings.setAutostart` 用于 UI 开关，`autostart.get` 用于读取状态；`autostart.set` 为镜像方法，协议/客户端/后端已测试，UI 不直接调用 |
| 引擎 / 网卡 | `engine.start`、`engine.stop`、`engine.connections`、`engine.trafficStats`、`engine.trayStatus`、`engine.saveScheduling`；`adapter.refresh`、`adapter.saveSelection` | 概览页启停、近期速率曲线与调度/网卡选择，连接页活动列表分页与“流量统计”视图（会话/今日累计、域名/进程/出口/规则排行、逐条手动规则/规则集的会话/今日命中次数与流量及排序、最近关闭连接与结构化命中归属），托盘菜单与关闭行为读取 `engine.trayStatus` |
| 拦截域名 | `blockedDomains.add`、`blockedDomains.replaceRuntime` | 拦截页增删清；`replaceRuntime` 已暴露并测试，UI 不直接调用（由运行时同步路径使用） |
| 路由 / 规则集 | `routing.save`、`routing.validate`、`routing.testMatch`、`routing.listProcesses`、`routing.import`、`routing.export`；`ruleSets.list`、`ruleSets.entries`、`ruleSets.save`、`ruleSets.update` | 路由页草稿、校验、测试匹配、进程列表、导入/导出；规则集页分页查看条目、保存/更新与重新拉取。`routing.testMatch` 基于已保存规则/规则集与匹配顺序评估连接，引擎未运行时也可用，并返回命中规则/规则集/默认出站、规则序号与未参与匹配的规则集原因 |
| 诊断 / NAT | `diagnostics.latest/run/cancel/logs/exportLogs/openLogDirectory`；`diagnostics.nat.latest/run/cancel/servers/selectServer/addServer/removeServer/resetServers/firewallState/allowFirewall` | 诊断页显示最近诊断、支持日志与最近事件；NAT 页管理 STUN 服务器、检测/取消、防火墙状态与放行 |
| MTU / TUN / WFP | `mtu.current/detect/cancel/apply/restore`；`tun.preflight`、`tun.latest`；`wfp.repair` | MTU 页检测/取消/应用/恢复；健康页加载时调用 `tun.latest`（最近快照），“重新预检”调用 `tun.preflight`，并支持 `wfp.repair` |
| 外观 / 更新 | `appearance.snapshot`、`appearance.update`、`appearance.importWallpaper`；`updater.check`、`updater.download`、`updater.launchInstaller`、`updater.progress` | 外观页读取/校验/保存 JSON 与表单并导入本地壁纸；关于/更新页检查、下载、安装器确认与进度事件 |
| 主机 / 关于 | `host.openDirectory`、`host.openURL`、`host.quit`；`system.about` | 打开配置/日志/安装包目录与外部链接；`system.about` 返回产品元数据（版本 `2.9.0-beta.1`、后端 `0.2.0-cpui-phase1`、协议 1、网站/仓库/发布页/GPL-3.0）。`host.quit` 触发 Serve 退出并由 Go 测试覆盖，UI 退出使用窗口/托盘关闭与后端 `system.shutdown` 路径 |
| AI | `ai.config`、`ai.saveConfig`、`ai.models`、`ai.snapshot`、`ai.send`、`ai.cancel`、`ai.decide`、`ai.clearHistory`、`ai.testConnection`、`ai.mcpStatus`、`ai.enableMcp`、`ai.disableMcp` | AI 页配置提供方/密钥/模型发现、会话发送/取消、工具决定、清空历史、连接测试，以及 MCP 启停与端口校验 |

事件主题共 10 个：`engine.status`、`blockedDomains.changed`、`logs.changed`、`ruleSets.changed`、`diagnostics.progress`、`diagnostics.result`、`updater.progress`、`settings.changed`、`appearance.changed`、`routing.changed`。后端在握手时记录各主题基线，只在状态键实际变化后推送；UI 已处理全部主题并刷新对应页面/状态。

说明：

- `tun.latest` 是协议和 IPC 中“最近一次 TUN 预检快照”的读取方法；`tun.preflight` 执行新的预检。
- 11 个协议扩展（热点、Steam CDN、批量规则预览、进程候选列表）仅在 Go 白名单/处理器中暴露，Rust 类型化封装和 CPUI 页面未将其作为独立功能实现。

### 2.2 真实服务接线与最小必要改动

无头后端继续复用 `desktop/internal/services` 的真实服务图，不在 `headless` 层复制业务规则。为支持无原生对话框的 headless 主机，做了以下最小扩展：

- `appearance.go`：新增 `ImportBackground(path, payload)`，验证本地 PNG/JPEG/BMP/WebP 文件（大小、普通文件、PNG/JPEG 尺寸），写入 `data:` URL 前经既有 Save 校验。
- `blocked_domains.go`：新增 `Add(adapter, domain)`，按现有拦截域名存储与过期策略持久化。
- `diagnostics.go`：拆出 `ExportLogsTo(path)`、`RawLogs()`、`LogDirectory()`，显式创建导出目录；修正诊断结果深拷贝。既有无对话框流程保留。
- `routing.go`：拆出 `ImportPath(path)` / `ExportPath(rules, order, path)` 与共享写入函数，显式创建导出目录并复用原有严格校验；清理了 `ExportOrdered` 中的重复校验。
- `tun_preflight.go`：修正切片克隆使用独立底层数组，避免共享容量。
- `headless/handlers.go`：所有 Phase 1 参数解码、必填/边界检查、结构化错误码与路径脱敏；`system.about` 返回固定产品元数据；`updater.launchInstaller`、`host.quit` 可请求 Serve 退出。
- `desktop/cmd/linkpilot-backend/main.go`：注入 `services.SetQuit(server.RequestShutdown)`，使后端主动退出路径生效。

### 2.3 Host RPC 与路径约定

- 传输仍为 stdin/stdout 上的 UTF-8 JSONL 协议 v1，单行上限 8 MiB；大负载（日志、规则备份、壁纸、安装包）通过文件路径传递，不塞入 JSONL 帧。
- `host.openDirectory`：只接受非空、长度 ≤ 4096、无 NUL、绝对路径且真实存在为目录的路径；否则返回 `-32602 invalid_params` 或 `host_error`。
- `host.openURL`：只接受长度 ≤ 2048、无控制字符/空白、`http` 或 `https`、有主机且不含凭据的 URL；错误返回 `-32602`；Windows 通过 `rundll32.exe url.dll,FileProtocolHandler` 调用系统处理器。
- 文件类方法（`routing.import/export`、`diagnostics.exportLogs`、`updater.download/launchInstaller`、`appearance.importWallpaper`）由 Rust 端先做路径校验，后端再检查空值/NUL/长度或交给真实服务校验，返回实际写入路径。
- 服务错误中的本机路径（用户主目录、临时目录、配置目录）在返回前替换为 `<home>` / `<temp>` / `<data>`。
- `host.quit` 与 `system.shutdown` 一样取消在途请求并结束 `Serve`，随后执行 `services.Shutdown()`。

## 3. Rust IPC 客户端

- `types.rs` 补齐 Phase 1 请求/响应、路由、规则集、诊断/NAT、MTU、外观、更新、MCP、DNS 增强、规则命中统计、事件与握手能力检测；`PHASE1_METHODS` 与后端 `phase1Handlers` 保持同步，`EVENT_TOPICS` 列出 10 个主题。
- `client.rs` 为 Phase 1 方法（含后续 DNS 增强与规则命中统计）提供类型化封装，并保留 Phase 0 方法；`IpcError::Validation` 表示 Rust 端预检失败，与后端 `-32602 invalid_params`、服务错误、超时/取消、后端退出区分。
- `validate.rs` 提供路径、目录路径、URL、端口、必填字段与 `routing.testMatch` 输入（至少一个域名/IP/进程名、域名标签、单 IP、裸进程名）的统一校验；客户端在发请求前拦截空路径、NUL、相对目录、非 http(s) 或含凭据 URL 等明显错误。
- `queue.rs` 的 `WriteQueue` 串行化写操作并按 key 合并待执行项：同一 key 的旧排队项被新草稿替换，不同 key 保持顺序；`clear()` 在后端重启时清空状态。
- `linkpilot-mock-backend` 支持 Phase 1 握手能力、类型化方法往返、参数校验错误与事件顺序测试。
- 集成测试 `real_backend_vertical_slice` 使用临时 `LINKPILOT_DATA_DIR` 启动真实 `desktop/bin/linkpilot-backend.exe`，验证握手公布全部 71 个 Phase 1 方法与 10 个事件、真实 Phase 0 读取、真实拦截域名删除/清空/添加与事件序号、`settings.update` 与 `settings.changed`、只读 Phase 1 表面（about/appearance/ruleSets/diagnostics/NAT/tun/AI/updater）、结构化校验错误和 `system.ping`，结束后发送 `system.shutdown` 并删除临时目录。

## 4. `linkpilot-ui` Phase 1

### 4.1 应用壳层与交互

- 无边框窗口（1280×820，最小 940×620），自定义标题栏含页面上下文、连接/版本状态徽标、写入中徽标、侧边栏折叠、刷新、中/英切换、浅/深主题、最小化/最大化/关闭。
- 侧边栏完整模式和紧凑图标模式切换；紧凑模式使用图标按钮与 tooltip。
- 统一 Toast、加载行、空状态、错误卡片与重试；页面数据由真实后端快照/操作填充，事件到达后触发刷新或乐观合并。
- 页面快捷选择环境变量：`LINKPILOT_UI_PAGE` 支持 `overview`、`connections`、`blocked`、`routing`、`rulesets`、`diagnostics`、`health`、`mtu`、`nat`、`ai`、`settings`、`appearance`、`about`（及别名）；另有 `LINKPILOT_UI_DARK`、`LINKPILOT_UI_LANG`。
- 设置保存只提交脏字段；收到 `settings.changed` 时保留本地未保存字段，只在非脏字段合并远端变化；路由快照同理保留本地草稿。
- 设置、路由、外观保存经 `WriteQueue` 按 key 串行合并；相关控件在操作期间禁用或显示写入状态；后端断开后清空队列并显示重连/错误状态。

### 4.2 页面矩阵

| 页面 | 真实读取 | 真实写入/操作 | 交互要点 |
| --- | --- | --- | --- |
| 概览 Overview | `engine.snapshot`（含 `rate_history` 与每网卡 `adapters` 速率）、`settings.snapshot`、`adapter.list`、`engine.trayStatus` | `engine.start/stop`、`adapter.refresh`、`adapter.saveSelection`、`engine.saveScheduling` | 启停（停止有确认对话框）、状态/流量/核心信息、右侧近期速率曲线（最近 120 个一秒采样）、调度模式与网卡权重、每张网卡实时上下行速度（无样本/停止显示 `—`，运行中无流量显示 0）、托盘与关闭行为摘要 |
| 连接 Connections | `engine.connections`、`engine.trafficStats` | 只读 | “活动连接”/“流量统计”视图切换；活动列表搜索过滤、分页（25）、空/错误态，活动/关闭连接行显示结构化命中规则/规则集与说明；统计视图显示本次会话/今日累计流量、域名/进程/出口/规则排行（8 项）、逐条手动规则/规则集/默认出站的会话/今日命中次数与上/下行/总流量（可切换会话/今日与按命中/流量排序，显式展示未命中/已禁用/不可用状态）、最近关闭连接（15 条分页）及保留的引擎停止数据 |
| 拦截域名 BlockedDomains | `blockedDomains.list` | `blockedDomains.add`、`blockedDomains.remove`、`blockedDomains.clear` | 域名格式校验、网卡选择、过滤、分页（20）、清空确认 |
| 路由 Routing | `routing.snapshot`、`routing.listProcesses` | `routing.save`、`routing.validate`、`routing.testMatch`、`routing.import`、`routing.export` | 草稿编辑、校验、增删改规则/匹配顺序、导入已有数据确认、导出路径校验、分页（12）；“测试匹配”弹窗可填可选域名/IP/进程名/端口，显示最终出站、命中来源、默认回退、匹配顺序与不可用规则集原因（引擎停止时可用） |
| 规则集 RuleSets | `ruleSets.list`、`ruleSets.entries` | `ruleSets.save`、`ruleSets.update` | 新建/编辑/启停规则集、条目分页（40）与过滤、保存/刷新 |
| 诊断 Diagnostics | `diagnostics.latest`、`diagnostics.logs` | `diagnostics.run`、`diagnostics.cancel`、`diagnostics.exportLogs`、`diagnostics.openLogDirectory` | 诊断进度/结果、支持日志摘要、导出路径、最近后端事件列表与清空列表（本地） |
| 健康 Health | `tun.latest`、`adapter.list` | `tun.preflight`、`wfp.repair` | 最近 TUN 预检、重新预检并选网卡、网络/网关风险展示、WFP 修复 |
| MTU | `mtu.current`（按网卡） | `mtu.detect`、`mtu.cancel`、`mtu.apply`、`mtu.restore` | 目标主机校验、检测结果、应用/恢复确认与状态反馈 |
| NAT | `diagnostics.nat.latest`、`diagnostics.nat.servers`、`diagnostics.nat.firewallState` | `diagnostics.nat.run/cancel/selectServer/addServer/removeServer/resetServers/allowFirewall` | STUN 服务器增删选/重置、地址校验、防火墙状态与放行、历史结果 |
| AI | `ai.config`、`ai.snapshot`、`ai.mcpStatus` | `ai.saveConfig`、`ai.models`、`ai.send`、`ai.cancel`、`ai.decide`、`ai.clearHistory`、`ai.testConnection`、`ai.enableMcp`、`ai.disableMcp` | 提供方/鉴权/Base URL/模型/密钥表单校验、模型发现、对话与工具允许/拒绝、连接测试、MCP 端口与只读选项 |
| 设置 Settings | `settings.snapshot`、`autostart.get` | `settings.update`、`settings.setAutostart`、`settings.setAutoStartEngine`、`host.openDirectory` | 常规/启动/网络/DNS/引擎/托盘表单校验、脏字段保存、重新加载/放弃、打开配置目录 |
| 外观 Appearance | `appearance.snapshot` | `appearance.update`、`appearance.importWallpaper` | 预设、窗口/面板材质、强调色/自定义色、本地壁纸路径与导入、PNG 预览、表单与高级 JSON 双向校验；保留未知键 |
| 关于 / 更新 About | `system.about`、`updater.progress` | `updater.check`、`updater.download`、`updater.launchInstaller`、`host.openURL`、`host.openDirectory` | 产品/版本信息、官网/仓库/发布页链接与 QR、GFM 更新说明、下载/进度、安装器确认、Live2D Option C 卡片 |

通用交互约定：

- 客户端校验覆盖端口、DNS 列表、DoH/DoT URL 与主机、默认出口、语言/渠道/引擎/TUN 栈枚举、外观枚举与颜色/Data URL、域名、路由规则、MTU 目标、NAT 服务器、AI 配置、MCP 端口、路径与 URL；校验失败在页面内联提示并阻止发送。
- 确认对话框覆盖：停止引擎、清空全部拦截域名、覆盖导入路由、启动更新安装器。
- 分页：连接 25、最近关闭连接 15、拦截域名 20、路由规则 12、规则集条目 40；过滤条件均为大小写不敏感，分页越界自动回退。
- 可访问性基础：使用 CPUI 原生按钮/开关/选择框/表格/对话框，提供 tooltip、可选择文本、可读状态徽标和对话框语义；标题栏纯图标按钮不进入 Tab 序列以避免重复焦点环。屏幕阅读器、高对比度和多 DPI 人工验收仍未执行。
- 外观页会保存并校验材质/面板材质/强调色/壁纸配置，本地壁纸可在页内解码 PNG 预览；CPUI 0.4.0 无边框壳层未把 Mica/壁纸合成为窗口背景（见差距）。

### 4.3 GFM Markdown 与 QR 产品化

- `markdown.rs` 使用 `pulldown-cmark` 解析 Markdown，启用 GFM 表格、删除线和任务列表；渲染标题、段落、粗体/斜体/删除线、行内与围栏代码、引用、有序/无序/嵌套列表、分隔线、链接、表格和 HTML 回退文本，使用 CPUI `rich_text`、容器和表格控件绘制。
- 更新说明 `release.notes` 在关于/更新页以 GFM Markdown 渲染；空说明显示引导文案。
- 关于页为通过校验的官网与最新发布 URL 绘制 QR 码（`qrcode` + CPUI canvas），并在生成失败时显示错误文本；帮助页不引入外部图片或 WebView。
- 单元测试覆盖 GFM 表格/任务列表/删除线、行内标记与链接保留、HTML 块与嵌套列表、空文档。

### 4.4 托盘、单实例、关闭到托盘与 `--silent`

- `linkpilot-ui` 在进入 `cpui::run` 前用 `SingleInstance::acquire("com.linkpilot.ui")` 获取单实例；第二个实例转发激活后直接退出，主实例处理激活事件并显示、聚焦窗口，同时清除上次页面加载标记以重新拉取页面数据。
- 原生托盘菜单包含：显示 LinkPilot、启动引擎、停止引擎、退出；引擎项根据连接状态与 `running` 阶段禁用/启用，菜单在语言或引擎状态变化时重建；左键点击托盘图标显示并聚焦窗口。
- 关闭到托盘仅在设置 `close_to_tray = true` 且托盘创建成功时拦截关闭并隐藏窗口；从托盘“退出”或窗口/无托盘场景正常退出并同步关闭后端。
- `--silent` 通过 `Options::visible(false)` 启动隐藏窗口，后端、托盘和单实例仍初始化，可由托盘或第二实例恢复显示。
- 托盘创建失败或单实例获取失败会显示明确错误状态，不阻止主窗口运行。

**原生托盘菜单 vs 无边框 CPUI 弹出层取舍**：

- 选择原生托盘菜单（`cpui_desktop::Tray`）：由 Windows 任务栏/通知区域管理弹出位置、层级、焦点、DPI 与键盘行为，在主窗口隐藏到托盘后仍可靠可用，不引入第二个无边框窗口及其激活/失焦关闭逻辑。代价是菜单外观由系统决定，不能绘制 CPUI 自定义徽标/流量等富内容，只能通过动态启用/禁用和重建菜单表达状态。
- 未选择 CPUI 无边框弹出层：虽然可完全复用 CPUI 样式并展示实时状态，但需要自行处理托盘图标定位、多显示器/DPI 缩放、点击外部关闭、焦点与置顶竞态，且当前 RDP 会话无法完成真实托盘点击验证；在 CPUI 0.4.0 上风险高于收益。因此 Phase 1 固定使用原生菜单，把 CPUI 富状态保留在主窗口内。

### 4.5 Live2D 决策记录

- **Option A（WebView2 overlay + Cubism SDK）**：当前环境没有可执行的 Cubism SDK/WebView2 overlay 验证条件，也无法在此 RDP 会话完成交互/渲染验收，故未引入该运行时依赖，未声称完成 spike。
- **Option C（预渲染精灵回退）**：关于页提供明确标注 `Option C` 与“预渲染精灵回退 / Pre-rendered sprite fallback”警告徽标的卡片，展示 180×120 占位预览并说明未捆绑精灵资源；不启动 Live2D 运行时、不下载模型。
- 后续若推进 Option A，需要独立 spike 环境验证 WebView2 透明叠加、输入穿透、DPI 与打包体积后再替换 Option C。

## 5. 验证结果

验证环境：Windows 10 IoT Enterprise LTSC 2024 24H2（26100），RDP 会话 2；`rustc 1.100.1` / `cargo 1.100.1`，Go `1.27.5 windows/amd64`，CPUI `=0.4.0`。

| 检查 | 结果 |
| --- | --- |
| `cargo fmt --check`（`ui/`） | 退出码 0 |
| `cargo clippy --workspace --all-targets`（`ui/`） | 退出码 0，无警告/错误 |
| `cargo test --workspace`（`ui/`） | **50 passed, 0 failed**：`linkpilot-ipc` 库测试 7（队列 3、校验 4）、集成测试 10（含真实 Go 后端 `real_backend_vertical_slice`，未跳过）、`linkpilot-ui` 33（main 8、markdown 5、models 3、pages_prefs 7、pages_tools 4、util 6） |
| `cargo build --release`（`ui/`） | 退出码 0；`linkpilot-ui.exe` 9,645,568 字节、`linkpilot-poc.exe` 5,796,864 字节、`linkpilot-mock-backend.exe` 420,864 字节 |
| `gofmt -l cmd internal`（`desktop/`） | 输出为空 |
| `go vet ./internal/headless ./internal/services/... ./cmd/linkpilot-backend` | 退出码 0 |
| `go test ./internal/headless ./internal/services/... -count=1 -timeout 180s` | 通过：`headless` 1.441s（10 个测试：Phase 0 服务器 6 + Phase 1 4）、`services` 73.999s |
| `go build -o bin\linkpilot-backend.exe ./cmd/linkpilot-backend` | 成功；`desktop/bin/linkpilot-backend.exe` 15,506,944 字节，2026-12-20 13:52:00 |
| Go Phase 0/Phase 1 协议/事件/校验 | `server_test.go` 覆盖握手/前置守卫、真实快照、拦截域名与事件、错误/超时/取消、关闭、超长行恢复；`phase1_test.go` 覆盖设置/外观/主机、路由/规则集/拦截域名、诊断/NAT/MTU/AI 以及 `host.quit` 结束 Serve |

未运行/不可运行项：Wails 构建对比（本机无 Node/pnpm/Wails，`desktop/frontend/dist` 不存在）；真实主机破坏性/外部交互操作；交互式 IME/托盘/多 DPI/屏幕阅读器验收。所有自动化测试均遵守下方云主机 RDP 安全约束，未对真实主机网络/防火墙/桌面会话做破坏性操作。

## 6. 差距与后续建议

1. **Live2D Option A 未验证**：仅发布明确标注的 Option C 占位回退，未捆绑精灵资源；需要独立 spike 环境后再做透明 WebView2 overlay 与 Cubism 集成。
2. **人工交互与可访问性验收未完成**：RDP 会话无法注入鼠标/键盘，真实中文 IME 组合输入/候选/Enter 提交、托盘点击/菜单、多 DPI（100/125/150%）、高对比度与屏幕阅读器测试均待有交互桌面会话时执行。
3. **破坏性/主机级操作未在本机实测（云主机 RDP 安全约束）**：`settings.setAutostart` / `autostart.set`、`mtu.detect/apply/restore`、`wfp.repair`、`diagnostics.nat.allowFirewall`、真实 `host.openDirectory/openURL`、`updater.check/download/launchInstaller`、真实 profile 上的 `appearance.importWallpaper` 和网络诊断/NAT 探测未做人工端到端实测；当前环境是云主机 RDP 会话，按第 7 节约束禁止真实执行这些可能中断远程桌面/网络的操作，需改用隔离测试机或服务层 fake/临时目录验证。
4. **外观视觉与 CPUI 限制**：CPUI 0.4.0 无边框窗口下未实现原生 DWM Mica 或全窗口壁纸合成；材质/壁纸仅作为外观文档保存/校验，本地 PNG 有页内预览，JPEG/BMP/WebP 仅校验与保存、不显示像素预览。
5. **协议扩展与 UI 范围**：热点、Steam CDN、规则批量预览、进程候选列表已在 Go 后端暴露但无独立 Rust 类型化封装/CPUI 页面；`autostart.set`、`blockedDomains.replaceRuntime`、`host.quit` 已在协议/客户端/后端测试，但 UI 不直接调用。
6. **发布与打包前仍需完成**：Wails 对比/旧前端构建验证、CPUI 可执行文件接入安装器/升级器/签名与真实安装卸载矩阵，以及 Phase 0 已记录的 DWM/IME/多 DPI 人工验收项。

## 7. 云主机 RDP 安全约束（测试与验证必读）

当前开发/验证机器通过远程桌面（RDP）连接，是云主机。**任何操作都不能断开 RDP 连接或让机器失联**；以下约束适用于本仓库 CPUI 及相关测试，后续修改测试时必须继续遵守：

- 禁止在真实环境执行可能中断远程桌面/网络连接的操作，包括但不限于：真实启动/停止代理引擎或 TUN（尤其是修改路由/默认网关/WinTUN/虚拟网卡的操作）、WFP 修复、防火墙/安全策略改动、修改网卡启用状态/IP/网关/路由表/DNS、切换系统代理或 WinINET 代理、停止或重启网络相关服务（BFE、WinHTTP、Dnscache、TermService、Remote Desktop Services、DHCP、NetNat 等）、修改 RDP 监听端口/防火墙 3389/禁用 NLA、修改显示分辨率/全屏独占/禁用显卡驱动、破坏性注册表网络改动、系统关机/重启/注销、强制杀死 explorer 或当前会话进程。
- 不得以“真实端到端测试”为理由调用会触发上述行为的 IPC 方法，例如 `engine.start`、`engine.stop`、`wfp.repair`、`tun.preflight` 之外真正修改 TUN/WFP 的调用、`adapter.saveSelection`/`adapter.refresh` 的真实写生效、系统代理接管、`routing.save` 后的真实生效、`autostart` 写入真实用户启动项等。这些方法作为面向用户的真实功能保留，但本机测试与集成验证必须使用 mock/fixture/临时数据目录/只读调用，或服务层可注入的 fake，绝不真正触碰本机网络、防火墙、RDP 配置。
- 可以安全进行：`cargo`/`go` 单元与集成测试（临时目录、`io.Pipe`、mock 后端）、只读快照调用、构建、静态分析、文档、文件系统内工作，以及对 mock 后端的 GUI 冒烟。启动 `linkpilot-ui.exe`/`linkpilot-poc.exe`/托盘做 GUI 冒烟时只能以普通窗口运行，测完用正常关闭（WM_CLOSE/关闭按钮），不要占用或关闭 RDP 会话，不要全屏，不要改系统 DPI/分辨率，不要接管键鼠导致会话锁定。
- 如需验证真实网络改动，必须明确跳过并在报告标注“未在本机实测（云主机 RDP 安全约束）”，改用独立隔离测试机或离线 fixture/fake；不得在本机运行 `tests` 外的破坏性脚本。
- 现有 Phase 1 测试满足该约束：`desktop/internal/headless/phase1_test.go` 使用临时数据目录且对宿主修改方法只覆盖参数/校验/错误路径（例如 `mtu.detect` 使用无效适配器/目标，`updater.*` 仅空参数，`diagnostics.nat.run` 仅无效适配器）、`real_backend_vertical_slice` 只做临时 profile 内的读写、只读 Phase 1 探针与校验错误测试，Rust mock 测试不触及真实主机。
