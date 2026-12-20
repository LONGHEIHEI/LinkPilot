# LinkPilot CPUI 重构 Phase 3 报告（运行时资源优化与统一 Fluent 界面打磨）

> 后续 Apple/macOS HIG 分组式改版（去除嵌套卡片/阴影、侧边栏胶囊与 Phase 4 资源/截图验证）见 [`docs/cpui-phase4.md`](cpui-phase4.md)；本报告保留 Phase 3 历史数据与结论。

- 分支：`LONGHEIHEI/cpui-refactor`（基线提交 `ef93515`）
- 范围：Go 无头后端轮询/快照开销优化、Rust UI 启动与渲染缓存优化、统一 Fluent 设计令牌与可复用组件、13 页浅/深色与中/英文排版打磨、可复用安全测量脚本、前后对比测量、验证与文档同步
- 前置报告：[`docs/cpui-phase2b.md`](cpui-phase2b.md)、[`docs/cpui-phase2.md`](cpui-phase2.md)、[`docs/cpui-phase1.md`](cpui-phase1.md)、[`docs/cpui-phase0.md`](cpui-phase0.md)
- 日期：2026-12-20

## 摘要

Phase 3 保持 Wails 入口、旧 React 前端、安装器/签名/资产名称、CPUI 0.4.0 能力边界以及 `engine/` 网络/代理/TUN/路由逻辑不变，在云主机 RDP 安全约束内完成两类工作：

- **运行时资源优化**：Go 事件轮询从两个 ticker（400 ms 事件 + 2 s 引擎）合并为单 1 s ticker（引擎每 2 tick 轮询）；使用设置/外观/诊断/更新器 revision 与状态游标跳过未变化 tick 的克隆、哈希与壁纸文件读取；日志仅做 stat 且延迟构造 JSON 负载；`trackEvent` 缩短锁持有范围并在锁外构造/发送负载；`SettingsService` 增加 5 s 自启动注册表缓存、原子 revision 与 `Mode()`；`AppearanceService` 增加文件 stat 状态键和负载缓存；`DiagnosticsService` 增加 revision。Rust UI 增加 `Rc<AppearanceVisual>` 缓存与失效、启动仅加载 5 个跨页共享快照（其余页面按需加载）、壁纸位图移动而非克隆并在渲染后恢复、根背景使用 alpha、托盘菜单签名压缩为 `u8` 且主窗口隐藏时跳过重建、`engine_phase()` 辅助函数、Overview 未加载连接/拦截快照时显示 `—`。
- **统一 Fluent 外观**：新增 `design.rs` 集中布局/颜色/圆角/字号/语义色/QR 常量与 `base_theme`、`tone_color`、`page_group`、`page_header`、`section_header`、`stat_tile`、`alert_error`、`loading_row`、`field_label`、`empty_state`、`appearance_preview_card` 等可复用组件；外壳标题栏/侧边栏/内容区与 13 页统一改为主题驱动，替换零散硬编码颜色/尺寸；新增外观草稿实时预览卡片与 DWM 诊断分区；优化空/加载/错误状态、表格列宽、设置分区、关于/更新、QR 与 Live2D 回退卡片；只保留轻量 spinner，无持续高 CPU 动画，无重型新依赖。
- **测量结果**：使用 release 二进制、隔离不含引擎的临时目录与临时 `LINKPILOT_DATA_DIR`、普通可见窗口、正常 `WM_CLOSE`，每个场景 3 次运行（4 s 预热 + 15 s 空闲，1 s 采样）。默认外观下 backend Private 中位数 `48.55 → 47.89 MiB`（-1.4%）、WorkingSet `14.06 → 13.43 MiB`（-4.5%）、线程 `13 → 12`、句柄 `171 → 162`；壁纸+磨砂下 backend Private `53.66 → 49.95 MiB`（-6.9%）、WorkingSet `19.90 → 16.08 MiB`（-19.2%）、线程 `16 → 13`、句柄 `189 → 176`、空闲 CPU 增量中位数 `0.047 → 0 s`；启动中位数壁纸场景 `78.63 → 69.93 ms`（-11.1%）；UI 稳态 Private/WorkingSet 与空闲 CPU 无回退（默认 `8.62 → 8.63 MiB`，壁纸 `15.00 → 14.93 MiB`，空闲 CPU 均为 0）；全部退出码 0、无残留进程。
- **验证**：Rust `fmt`/`clippy`/`cargo test --workspace --locked`（11 IPC 单元 + 10 IPC 集成 + 58 UI 单元，0 失败）/`cargo build --workspace --release --locked` 通过；Go 改动相关 `gofmt`/`go vet`/`go test`（`internal/headless`、`internal/services`、`internal/setup`、`internal/cpuipackaging`、`cmd/...`）通过；重建 release UI 与 `desktop/bin/linkpilot-backend.exe`；在 1280×820 与 940×620、浅/深色、中/英文下对 13 页做隔离窗口截图检查并修复最小宽度下 NAT STUN 表格列裁切；新增可复用安全测量脚本 `ui/scripts/measure-resources.ps1`。
- **未验证/剩余**：受云主机 RDP 安全约束，未执行真实引擎/TUN/WFP/防火墙/路由/网卡/DNS/系统代理/网络服务/RDP 配置变更，未运行安装器/卸载器/真实服务注册或真实更新下载安装；DWM Mica/Acrylic/Mica Alt 与真实壁纸合成观感、多 DPI/输入法/托盘交互仍待本地桌面人工验收；真实引擎数据填充的表格目视矩阵待隔离实机验证；未在 GitHub Actions 实际运行。

## 1. 约束与安全边界

- 最高优先级云主机 RDP 安全：全程未断开 RDP 或使主机不可达；未执行 `engine.start/stop`、真实代理/TUN/路由/网卡/DNS/系统代理/WFP/防火墙/3389/网络服务/RDP 变更，未关机/重启/注销，未杀 explorer/RDP 会话进程，未改 DPI/分辨率/全屏。
- 未执行安装器/卸载器、真实服务注册/启动/停止/删除、真实更新检查下载或安装；未执行真实引擎/网络功能。自动化测试与测量只使用 mock、临时数据目录、只读快照、参数错误路径与隔离临时二进制副本。
- 性能测量使用 release 二进制与临时 `LINKPILOT_DATA_DIR` fixture，复制到不含 `linkpilot-engine.exe` 的隔离目录，设置不存在的 `LINKPILOT_ENGINE_PATH`；普通可见窗口，结束时只发送正常 `WM_CLOSE`，不触发全屏/DPI/分辨率修改。测量期间未并发启动第二个 UI 实例（遵守单实例）。
- CPUI crates 继续精确锁定 `=0.4.0`，`ui/Cargo.lock` 保持锁定；未新增重型依赖；未修改 `engine/` 网络/代理/TUN/路由逻辑；未改 Wails 入口/前端/安装器/签名/资产名称。
- 仅在 `LONGHEIHEI/cpui-refactor` 提交；未改 `main`，未 force push，未开 PR；未使用 `websearch`/`webfetch`。

## 2. 热点定位与优化措施

### 2.1 Go 无头后端与复用服务

| 热点 | 问题 | 措施 | 涉及文件 |
| --- | --- | --- | --- |
| 事件轮询双 ticker | 400 ms 全量轮询 + 2 s 引擎轮询，空闲仍持续克隆/哈希 | 合并为单 1 s ticker，引擎每 2 tick（2 s）轮询；事件检查使用轻量状态游标 | `desktop/internal/headless/events.go`、`server.go` |
| 设置快照与自启动注册表 | 每 tick 克隆完整设置图并查询 Windows Run 注册表 | `SettingsService` 增加 5 s 自启动缓存、原子 revision、`Mode()` 轻量读取；`Get()` 使用缓存；变更/外部观察差异时推进 revision | `desktop/internal/services/settings.go`、`tray.go` |
| 外观与壁纸读取 | 每 tick 重新读取/哈希 `appearance.json` 与壁纸文件 | `AppearanceService` 增加 `StateKey()`（revision + 文件 size/mtime stat）与负载缓存，保存/导入/背景变化失效 | `desktop/internal/services/appearance.go` |
| 诊断/NAT 快照 | 每 tick 克隆大快照并计算哈希 | `DiagnosticsService` 增加 revision，仅在运行/NAT/完成/失败状态变化时递增；轮询轮询 revision 跳过未变化 tick | `desktop/internal/services/diagnostics.go` |
| 日志状态 | 每 tick 构造日志状态 map | `statLogFile` 仅 stat 得到状态与 key，`payload()` 仅在 key 变化时构造 JSON | `desktop/internal/headless/events.go` |
| 更新器进度 | 每 tick 读取/格式化进度 | 轮询状态保存上次进度并在未变时跳过哈希 | `desktop/internal/headless/events.go` |
| 事件发送锁 | 持 `trackMu` 构造负载并写管道，慢客户端可能阻塞其他 handler | `trackEvent` 仅在锁内比较/更新 `lastKeys`，负载构造与 `Emit` 移到锁外 | `desktop/internal/headless/events.go` |

新增测试：`desktop/internal/headless/events_test.go`（未变化跳过、锁外构造级别断言、游标变化发出事件）与 `desktop/internal/services/phase3_test.go`（自启动缓存与 revision、外观状态键与缓存失效、诊断 revision 在运行后推进）。协议版本 1、方法/事件语义与错误码保持不变。

### 2.2 Rust UI

| 热点 | 问题 | 措施 | 涉及文件 |
| --- | --- | --- | --- |
| 外观视觉重复解析 | 每帧/多次调用 `current_appearance_visual` 重建 `AppearanceVisual` | 增加 `Rc<AppearanceVisual>` 缓存（以 `appearance_base` 与背景 sha 为键），外观负载更新/失效时清理 | `ui/crates/linkpilot-ui/src/main.rs` |
| 启动加载过多 | 连接时同时请求自动启动、拦截、路由、外观等页面专属快照 | 抽出 `STARTUP_LOADS`（Settings/Engine/Tray/Adapters/Appearance），页面专属快照由 `load_page` 按需触发 | `ui/crates/linkpilot-ui/src/main.rs` |
| 壁纸位图克隆 | 渲染时复制整张壁纸位图 | 渲染路径移动位图，渲染后恢复缓存，避免重复大块像素复制 | `ui/crates/linkpilot-ui/src/main.rs` |
| 根背景/托盘开销 | 不透明背景重复合成；托盘菜单签名每次拼接字符串并隐藏时重建 | 根背景使用 alpha；托盘签名压缩为 `u8`；主窗口隐藏时跳过菜单重建 | `ui/crates/linkpilot-ui/src/main.rs` |
| 引擎阶段/概览占位 | 多处重复推导状态、未加载快照显示 0 易误导 | 增加 `engine_phase()`；Overview 的拦截域名/连接在快照加载前显示 `—` | `ui/crates/linkpilot-ui/src/main.rs`、`pages.rs` |

新增 Rust 测试：`appearance_visual_cache_reuses_and_invalidates`、`startup_loads_defer_page_specific_snapshots`、`tray_signature_is_compact_and_tracks_phase`、`appearance_payload_updates_visual_and_clears_render_caches`，以及 `design.rs` 4 个令牌/预览/分组/QR 对比度测试。

## 3. 统一 Fluent 设计系统与逐页打磨

### 3.1 设计令牌与可复用组件（`ui/crates/linkpilot-ui/src/design.rs`）

- 布局令牌：`TITLE_BAR_HEIGHT=44`、`SIDEBAR_WIDTH=214`、`SIDEBAR_COMPACT_WIDTH=58`、`SIDEBAR_PADDING=8`、`CONTENT_PADDING=22`、`CONTENT_GAP=14`、`PAGE_HEADER_ICON=44`、`STAT_TILE_MIN_WIDTH=160`、`KV_LABEL_WIDTH=190`、`PREVIEW_WIDTH=320`、`PREVIEW_HEIGHT=180`。
- 主题令牌：`base_theme(dark)` 使用 `BaseColor::Slate`、`resolve_accent_rgb("linkpilot", "")` 强调色、圆角 10、字号 14；`appearance::build_theme` 使用相同 Slate/字号 14 基础并叠加外观设置；回退主题统一走 `design::base_theme`。
- 语义颜色/组件：`tone_color(theme, Tone)` 从主题取 neutral/accent/success/warning/danger；`page_group`、`page_header`（强调色图标块 + 标题 + 分组徽章 + 副标题）、`section_header`（细分隔条 + 标题 + 可选提示）、`stat_tile`（语义图标 + 等宽数字 + 可选提示）、`alert_error`、`loading_row`（仅在加载态显示 spinner 面板）、`field_label`（medium 字号）、`empty_state`、`appearance_preview_card`（近似预览强调色/语义色/圆角/控件状态，不伪造原生 DWM/壁纸模糊）、QR 常量（`QR_LIGHT=0xffffff`、`QR_DARK=0x09090b`、`QR_RADIUS=12`）。
- 闪烁/动画控制：无持续骨架屏或循环动画，仅保留加载面板 spinner；所有颜色来自主题或语义色，仅 QR 固定黑白对比与外观调色板数据保留显式色值。

### 3.2 外壳与 13 页要点

| 页面/区域 | 打磨内容 |
| --- | --- |
| 外壳（标题栏/侧边栏/内容区） | 统一 44 px 标题栏、214/58 侧边栏宽度与 22 px 内容内边距；侧边栏底部引擎阶段状态卡（语义图标 + 阶段色 + PID/ping）与折叠态 `H` 图标块；连接中状态改为统一 loading 面板；页面内容间距/gap 统一 |
| 概览 Overview | 5 个 `stat_tile` 语义指标（引擎阶段/运行模式/已选网卡/拦截域名/连接）；未加载连接/拦截显示 `—`；引擎/调度卡片标题与刷新按钮对齐；保留启停确认与调度保存队列 |
| 连接 Connections | 统一页头/筛选栏/错误与空状态；表格列宽压缩为最小宽度可容纳（目标列弹性填充） |
| 拦截域名 Blocked Domains | 统一页头/操作条/添加表单/过滤与空状态；表格列宽适配 940×620；保留清空确认与分页过滤 |
| 路由 Routing | 统一页头/规则表单/导入导出/规则表/分页；操作列保留 6 个图标按钮，压缩其余列宽以免窄窗裁切 |
| 规则集 Rule Sets | 统一页头/添加表单/保存全部/条目浏览与空状态；保留更新确认与来源绑定 |
| 诊断 Diagnostics | 网络诊断、支持日志（新增 `empty_state` 说明）、最近事件卡片统一分区；日志表列宽适配窄窗 |
| 健康 Health | 统一页头/TUN 预检状态徽章/WFP 修复 `section_header` 与危险操作按钮；保留预检确认 |
| MTU | 统一页头/网卡与目标表单/按钮流式换行；保留应用/恢复确认与校验 |
| NAT 检测 | NAT 检测卡片、STUN 服务器表（列宽改为名称/地址弹性/来源/已选/操作，修复 940×620 下操作列被裁切）、防火墙卡片与确认对话框统一视觉 |
| AI 助手 | 提供商配置表单、API 密钥、AI 对话空状态/输入区、MCP 服务卡片统一分区与状态徽章 |
| 设置 Settings | 配置文件操作区；通用/启动/网络/DNS/外观与材质/DWM 诊断均使用 `section_header` + `field_label`；保留脏字段保存/回滚/草稿合并 |
| 外观 Appearance | 顶部新增草稿实时 `appearance_preview_card`（浅/深色、强调色、#RRGGBB、材质与圆角徽章、控件状态）；表单统一标签/滑杆；DWM 材质与壁纸诊断使用分区标题 |
| 关于/更新 About | 关于信息 `kv` 统一标签宽度；QR 使用设计常量（Markdown QR 同步）；CPUI 独立更新通道/资产文案、更新进度与确认对话框保留；Live2D Option C 回退画布颜色改为主题派生（强调/文字/圆角） |

## 4. 安全测量脚本与前后对比

### 4.1 脚本与隔离方法

新增并提交 `ui/scripts/measure-resources.ps1`（Windows PowerShell 5.1+）：

- 复制 release `linkpilot-ui.exe` 与 `linkpilot-backend.exe` 到临时目录，目录中**不含**引擎二进制；`LINKPILOT_ENGINE_PATH` 指向不存在路径；`LINKPILOT_DATA_DIR` 指向临时 profile；工作目录位于临时目录。
- 可生成默认外观或壁纸 fixture（确定性 1024×576 BMP、`material=acrylic`、`panelMaterial=blur`、`panelOpacity=82`、`panelBlur=16`、`backgroundSource=local`、`backgroundSha256` 等），并写入 UTF-8 无 BOM `appearance.json`。
- 启动普通可见窗口（不传 `--silent`，不更改全屏/DPI/分辨率），等待窗口标题 `LinkPilot` 与 backend 子进程；预热后按 1 s 间隔采样 `WorkingSet64`、`PrivateMemorySize64`、`TotalProcessorTime`、线程数与句柄数；结束时向该进程所有顶层窗口发送正常 `WM_CLOSE`，等待 UI/backend 退出并检查 `linkpilot-ui`/`linkpilot-backend`/`linkpilot-engine`/`linkpilot-engine.exe` 残留，仅清理本隔离目录产生的残留。
- 输出 JSON 包含输入二进制路径/大小/SHA-256、每次运行明细（启动耗时、空闲中位数/范围、CPU 增量、首样本前累计 CPU、关闭耗时、退出码、残留列表）以及 cold/warm 汇总。

测量命令（默认与壁纸场景使用同一参数，仅 `-Appearance`/输出路径不同）：

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File ui\scripts\measure-resources.ps1 `
  -UiPath ui\target\release\linkpilot-ui.exe `
  -BackendPath desktop\bin\linkpilot-backend.exe `
  -Runs 3 -WarmupSeconds 4 -IdleSeconds 15 -SampleIntervalMs 1000 `
  -Appearance default -Page overview -WindowMode normal `
  -Label optimized-default -OutputPath "$env:TEMP\opencode\cpui-phase3\results\optimized-default.json"

powershell.exe -NoProfile -ExecutionPolicy Bypass -File ui\scripts\measure-resources.ps1 `
  -UiPath ui\target\release\linkpilot-ui.exe `
  -BackendPath desktop\bin\linkpilot-backend.exe `
  -Runs 3 -WarmupSeconds 4 -IdleSeconds 15 -SampleIntervalMs 1000 `
  -Appearance wallpaper -Page overview -WindowMode normal `
  -Label optimized-wallpaper -OutputPath "$env:TEMP\opencode\cpui-phase3\results\optimized-wallpaper.json"
```

环境：Windows 11 IoT Enterprise LTSC 10.0.26100（64-bit），AMD EPYC 9J14（4 核/8 逻辑处理器），PowerShell 5.1.26100.9818，日期 2026-12-20；`LINKPILOT_UI_PAGE=overview`，`LINKPILOT_UI_LANG=zh`，普通窗口。

二进制基线/优化后对照：

| 二进制 | 基线（`ef93515` release） | 优化后（Phase 3 release） |
| --- | --- | --- |
| `linkpilot-ui.exe` | 9,796,608 bytes，SHA-256 `e30892f382460b23da77388b9680f58661db916f598b8075ca62425f4cec0d97` | 9,984,512 bytes，SHA-256 `5f89627404bd7d80a021bbbb87e3aa08133d8d6741542cdf364b4db47ae657e4` |
| `linkpilot-backend.exe` | 10,756,096 bytes，SHA-256 `9b1a737657a4bf66bc93c1bd48e1a7317adf92ba918559a6e792e188a37733fe` | 10,769,408 bytes，SHA-256 `a43f2bd4e262496310915d7e3af67d2bfacefa3c2426436c9f6c542a5480d07d` |

> backend 使用与 `package.ps1` 一致的 `-trimpath -buildvcs=false -ldflags "-w -s"` 构建，避免未剥离符号导致体积不可比。基线 JSON/二进制保存在 `C:\Users\longqiuyu\AppData\Local\Temp\opencode\cpui-phase3\`（临时目录，不提交）。

### 4.2 默认外观（overview，3 次运行中位数 [范围]，1 MiB = 1024² bytes）

| 指标 | 基线 | 优化后 | 变化 |
| --- | --- | --- | --- |
| 启动耗时（全部 3 次，ms） | 72.32 [69.43, 275.55] | 74.98 [67.09, 266.10] | 冷启动 275.55 → 266.10（-3.4%）；中位数受首次/预热波动影响 |
| UI WorkingSet（MiB） | 32.26 [32.22, 38.48] | 32.26 [32.23, 38.67] | 持平（0%） |
| UI Private（MiB） | 8.62 [8.57, 8.66] | 8.63 [8.58, 8.68] | +0.01（+0.1%，噪声内） |
| UI 线程 / 句柄 | 18 / 281 | 18 / 280 | 句柄 -1 |
| UI 空闲 CPU 增量（15 s，s） | 0 [0, 0] | 0 [0, 0] | 持平（0 s） |
| UI 首样本前累计 CPU（s） | 0.17 [0.16, 0.19] | 0.19 [0.19, 0.22] | +0.02（噪声） |
| backend WorkingSet（MiB） | 14.06 [13.91, 52.28] | 13.43 [13.34, 51.92] | **-0.63（-4.5%）** |
| backend Private（MiB） | 48.55 [48.48, 48.71] | 47.89 [47.72, 48.09] | **-0.66（-1.4%）** |
| backend 线程 / 句柄 | 13 / 171 | 12 / 162 | **线程 -1 / 句柄 -9（-5.3%）** |
| backend 空闲 CPU 增量（15 s，s） | 0 [0, 0.09] | 0 [0, 0] | 最大值由 0.09 降为 0 |
| backend 首样本前累计 CPU（s） | 0.03 [0.03, 0.05] | 0.03 [0.02, 0.05] | 持平 |
| 关闭耗时（ms） | 33.67 [29.44, 35.85] | 34.28 [31.75, 45.90] | 噪声内 |
| backend 退出耗时（ms） | 0.99 [0.73, 2.52] | 1.10 [0.72, 3.62] | 噪声内 |
| 退出码 / 残留进程 | 0/0/0，无残留 | 0/0/0，无残留 | 正常关闭 |

### 4.3 壁纸+磨砂外观（overview，3 次运行中位数 [范围]）

| 指标 | 基线 | 优化后 | 变化 |
| --- | --- | --- | --- |
| 启动耗时（全部 3 次，ms） | 78.63 [68.82, 276.91] | 69.93 [68.75, 271.58] | **-8.70（-11.1%）**；冷启动 276.91 → 271.58 |
| UI WorkingSet（MiB） | 38.71 [38.64, 44.79] | 38.61 [38.57, 45.03] | -0.10（-0.3%） |
| UI Private（MiB） | 15.00 [14.96, 15.09] | 14.93 [14.91, 15.05] | **-0.07（-0.5%）** |
| UI 线程 / 句柄 | 18 / 281 | 18 / 282 | 基本持平 |
| UI 空闲 CPU 增量（15 s，s） | 0 [0, 0] | 0 [0, 0] | 持平（0 s） |
| UI 首样本前累计 CPU（s） | 0.27 [0.20, 0.31] | 0.30 [0.28, 0.31] | +0.03（噪声，仍无空闲增量） |
| backend WorkingSet（MiB） | 19.90 [19.74, 57.33] | 16.08 [15.87, 54.06] | **-3.82（-19.2%）** |
| backend Private（MiB） | 53.66 [53.52, 54.20] | 49.95 [49.74, 50.45] | **-3.71（-6.9%）** |
| backend 线程 / 句柄 | 16 / 189 | 13 / 176 | **线程 -3（-18.8%） / 句柄 -13（-6.9%）** |
| backend 空闲 CPU 增量（15 s，s） | 0.05 [0.03, 0.08] | 0 [0, 0] | **归零** |
| backend 首样本前累计 CPU（s） | 0.03 [0.02, 0.03] | 0.05 [0.03, 0.05] | +0.02（噪声） |
| 关闭耗时（ms） | 37.14 [32.33, 39.17] | 32.43 [29.42, 37.33] | **-4.71（-12.7%）** |
| backend 退出耗时（ms） | 1.23 [0.71, 2.45] | 1.07 [0.64, 2.69] | 噪声内 |
| 退出码 / 残留进程 | 0/0/0，无残留 | 0/0/0，无残留 | 正常关闭 |

### 4.4 解读与局限

- 最大收益来自 backend：壁纸场景下不再每 400 ms/1 s 读取并哈希壁纸与外观 JSON、克隆设置/诊断快照，backend Private 降低约 3.7 MiB、线程减少 3、句柄减少 13，空闲 CPU 增量从约 0.05 s/15 s 归零；默认场景也有约 0.66 MiB Private、1 线程、9 句柄的稳定下降。
- UI 稳态内存基本持平（默认场景 Private +0.01 MiB 属于采样噪声），空闲 CPU 均为 0；壁纸场景启动与关闭耗时改善，冷启动耗时仍受首次执行磁盘缓存影响波动较大，预热后运行约 67–75 ms。UI 视觉打磨新增的预览卡片/令牌逻辑未引入重型依赖或常驻刷新。
- 测量窗口为隐藏/无真实引擎数据的 overview 页面空闲态，不覆盖所有页面/真实引擎高负载/长时运行；后续可在本地桌面用更多样本、ETW/分配器采样进一步定位 UI 内存来源。

## 5. 产物与视觉检查

- 新增 `ui/crates/linkpilot-ui/src/design.rs`；更新 `main.rs`、`pages.rs`、`pages_prefs.rs`、`pages_tools.rs`、`markdown.rs`、`appearance.rs`、`util.rs`。
- 使用 release 二进制在隔离临时目录（无引擎二进制、临时 `LINKPILOT_DATA_DIR`、`LINKPILOT_ENGINE_PATH` 不存在）以 `LINKPILOT_UI_PAGE` 逐页启动普通窗口、正常 `WM_CLOSE` 截图检查：
  - 13 页（overview、connections、blocked、routing、rulesets、diagnostics、health、mtu、nat、ai、settings、appearance、about）× 浅色/深色 × 中文/英文，1280×820；
  - 940×620 最小尺寸下检查 13 页浅色中文与深色英文；
  - 修复 940×620 下 NAT STUN 表格“操作”列被裁切的问题（列宽改为名称 140、地址弹性填充、来源 80、已选 80、操作 140），并同步压缩连接/拦截/路由/日志/STUN 表格列宽以适配最小宽度；
  - 所有截图运行均以退出码 0 正常关闭，检查无残留 `linkpilot-ui`/`linkpilot-backend`/`linkpilot-engine`/`linkpilot-engine.exe` 进程。
- 截图位于临时目录 `C:\Users\longqiuyu\AppData\Local\Temp\opencode\cpui-phase3\shots\`，不提交仓库；DWM Mica/Acrylic 合成与真实壁纸磨砂最终观感仍以本地桌面为准。

## 6. 验证结果

| 项目 | 结果 |
| --- | --- |
| Rust `cargo fmt --all -- --check` | 通过 |
| Rust `cargo clippy --workspace --all-targets --locked -- -D warnings` | 通过（0 warning/error） |
| Rust `cargo test --workspace --locked` | 通过：11 IPC 单元 + 10 IPC 集成 + 58 UI 单元 + 0 doc，0 失败 |
| Rust `cargo build --workspace --release --locked` | 通过；`ui/target/release/linkpilot-ui.exe` 9,984,512 bytes，SHA-256 `5f896274…` |
| Go `gofmt -l .`（`desktop/`） | 无输出 |
| Go `go vet ./internal/headless ./internal/services ./internal/setup ./internal/cpuipackaging ./cmd/...` | 通过 |
| Go `go test ./internal/headless ./internal/services ./internal/setup ./internal/cpuipackaging ./cmd/...` | 全部通过（`internal/services` 约 76 s 全量含新增 Phase 3 测试；`headless` 约 3.1 s 含新事件测试） |
| Go backend 重建 | `desktop/bin/linkpilot-backend.exe` 10,769,408 bytes，SHA-256 `a43f2bd4…`（与 `package.ps1` 相同 `-trimpath -buildvcs=false -ldflags "-w -s"`） |
| 安全资源测量 | 默认与壁纸场景各 3 次运行全部退出码 0、无残留；新增脚本 `ui/scripts/measure-resources.ps1` |
| 视觉/布局检查 | 13 页 × 浅/深 × 中/英 1280×820；13 页 940×620 浅色中文与深色英文；隔离普通窗口 + 正常 `WM_CLOSE`；修复 NAT 表格最小宽度裁切 |
| Engine Go | 未修改 `engine/`，本轮未重新运行 engine 全量测试（Phase 2b 基线通过） |
| 真实安装/卸载/升级/服务/更新/网络 | **未执行**（云主机 RDP 安全约束） |
| DWM/壁纸真实合成观感 | **待本地桌面人工验收**（RDP 可能不合成 backdrop；外观页提供近似预览卡片） |
| GitHub Actions | **未实际运行**（本阶段未改工作流；Phase 2b 工作流仍仅静态契约验证） |

## 7. 未验证项、风险与后续

- **RDP 安全边界内未做真实功能验证**：真实引擎启停/调度、TUN/WFP/防火墙/MTU/NAT 探测与修改、路由/网卡/DNS/系统代理/自启动写注册表、安装器/服务/更新下载安装均未在本机执行；自动化测试与 UI 检查仅覆盖临时目录、只读快照、fixture、空/错误/加载状态与离线单元测试。需在隔离 Windows 测试机或人工批准步骤完成真实设备/异常矩阵。
- **DWM/壁纸与交互目视**：Mica/Acrylic/Mica Alt 原生合成、真实 BMP/PNG 壁纸+磨砂在窗口中的最终观感、多 DPI、中文输入法、托盘点击与高对比度/读屏辅助仍待本地交互桌面验收；外观预览卡片已明确标注为近似预览。
- **真实数据填充页面**：连接、拦截域名、路由规则、规则集条目、日志会话、诊断结果等需要真实引擎/数据才有内容；本轮以空/加载/错误状态与列宽审查为主，未生成真实引擎数据截图矩阵，后续应在隔离实机复验。
- **测量波动**：UI 稳态内存与启动耗时在噪声范围内，后端收益稳定但样本为 3 次；后续如需进一步压缩 UI 内存可结合 ETW/堆采样与更多样本定位，不建议在没有证据时牺牲功能或可读性。
- **既有构建限制**：`desktop/frontend/dist` 未生成导致 desktop 根 `go vet ./...`/`go test ./...` 仍受既有 `//go:embed` 阻塞；本阶段使用针对相关包的验证，未修改 Wails 入口/前端。
- **CI/发布**：本阶段未实际运行 GitHub Actions；正式发布仍需按 Phase 2b 配置 CPUI 安装器签名并实机验证更新链路。

## 8. 交付文件

| 路径 | 内容 |
| --- | --- |
| `ui/crates/linkpilot-ui/src/design.rs` | Fluent 设计令牌、主题基线与可复用组件（页头/分区/指标/错误/加载/字段/空态/外观预览/QR 常量）及设计测试 |
| `ui/crates/linkpilot-ui/src/{main.rs,pages.rs,pages_prefs.rs,pages_tools.rs,markdown.rs,appearance.rs,util.rs}` | 统一外观集成、13 页打磨、Rust 运行时缓存/启动/壁纸/托盘优化与新增测试 |
| `desktop/internal/headless/{events.go,server.go,events_test.go}` | 单 ticker 事件轮询、revision/状态游标、懒日志负载、锁外构造发送与测试 |
| `desktop/internal/services/{settings.go,appearance.go,diagnostics.go,tray.go,phase3_test.go}` | 自启动缓存/revision/`Mode()`、外观状态键缓存、诊断 revision、托盘轻量模式与测试 |
| `ui/scripts/measure-resources.ps1` | 可复用、隔离且仅普通窗口/正常关闭的安全资源测量脚本 |
| `docs/cpui-phase3.md`、`docs/README.md`、`ui/README.md`、`docs/migration/ui-migration-matrix.md` | Phase 3 报告、文档索引、构建/测试说明与迁移矩阵同步 |
