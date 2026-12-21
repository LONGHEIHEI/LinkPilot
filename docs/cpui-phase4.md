# LinkPilot CPUI 重构 Phase 4 报告（Apple/macOS HIG 分组式界面与嵌套卡片清理）

- 分支：`LONGHEIHEI/cpui-refactor`（起点提交 `8651320`，即重命名工作完成后的干净工作树）
- 范围：按 Apple/macOS System Settings 视觉语言重做 CPUI 主题令牌、分组内嵌表面、侧边栏/标题栏与 13 页布局；清除页面内 `ui.card()` 嵌套卡片与阴影；补充回归测试、安全隔离资源测量、104 张隔离窗口截图检查与文档同步
- 前置报告：[`docs/cpui-phase3.md`](cpui-phase3.md)、[`docs/cpui-phase2b.md`](cpui-phase2b.md)、[`docs/cpui-phase2.md`](cpui-phase2.md)、[`docs/cpui-phase1.md`](cpui-phase1.md)、[`docs/cpui-phase0.md`](cpui-phase0.md)
- 后续报告：[`docs/cpui-phase5.md`](cpui-phase5.md)（视觉与交互细节打磨、对比度/布局回归测试与同会话资源对比）；卡片/表面样式的后续刷新见 [`docs/cpui-layout-polish.md`](cpui-layout-polish.md)（本报告保留 Phase 4 历史卡片样式记录）
- 日期：2026-12-20

## 摘要

Phase 4 在保留 Phase 1–3 全部页面、IPC/写队列、托盘/单实例、主题、语言、无障碍焦点与键盘行为的前提下，将界面从 Fluent 卡片堆叠改为 Apple/macOS HIG 风格的分组式内嵌列表：

- **Apple 配色与主题**：`appearance.rs` 新增 `apple_palette`，浅色使用 `#F2F2F7` 背景、`#FFFFFF` 表面、`#E5E5EA` 分组底色、`#1D1D1F` 主文字、`#6E6E73` 次级文字；深色使用 `#1C1C1E` / `#2C2C2E` / `#3A3A3C` / `#F5F5F7` / `#98989D`；语义色保持 AA 可读对比度，`secondary` 为不透明着色按钮面；`build_theme` 在 Solid、Mica、Acrylic、Blur 与半透明回退路径都保留 Apple 调色板，不再回退到 CPUI 原始基色。
- **分组表面与紧凑层级**：`design.rs` 新增 `group_radius`（10–12 px）、`group_surface` / `group_surface_with`（单层表面、细边框、无阴影）、`sidebar_theme`（半透明侧边栏表面 + 强调色着色胶囊选中态）；标题栏压缩为 38 px，页头图标 24 px；`page_header`、`section_header`、`stat_tile`、`appearance_preview_card`、`loading_row` 扁平化。
- **13 页去掉嵌套卡片**：`pages.rs`、`pages_prefs.rs`、`pages_tools.rs` 移除所有 `ui.card()` 与 `.shadow_*()`；页面/区域只保留一层分组表面，分区标题放在表面外，列表项改用 hairline `separator` 而非独立卡片；规则集列表、诊断结果、AI 对话条目均扁平化；保留表格列宽、空/加载/错误态、确认对话框与所有操作。
- **外壳**：`main.rs` 改为紧凑半透明标题栏（移除 `CPUI` 徽标块，保留文字标题/页面标签与全部窗口控制）、半透明侧边栏与选中胶囊（完整侧栏使用主题行胶囊，折叠态使用容器胶囊）、扁平化底部状态区与单字母徽标。
- **验证与测量**：Rust `fmt`/`clippy`/`test --workspace --locked`（12 IPC 单元 + 10 IPC 集成 + 62 UI 单元，0 失败）/ release 构建通过；13 页 × 浅/深 × 中/英 × 1280×820/940×620 共 104 次隔离普通窗口截图全部正常关闭、退出码 0、无残留；默认与壁纸场景各 3 次安全资源测量空闲 CPU 中位数均为 0 s，稳态内存与 Phase 3/同会话 HEAD 基线处于同一水平（UI 约 +0.10–0.17 MiB，≤1.3%，详见第 4 节）。

## 1. 约束与安全边界

- 云主机 RDP 安全：未断开 RDP 或使主机不可达；未执行引擎启停、真实代理/TUN/路由/网卡/DNS/系统代理/WFP/防火墙/3389/网络服务/RDP 变更；未关机/重启/注销；未杀 explorer/RDP 会话进程；未改 DPI/分辨率/全屏。
- 未运行安装器/卸载器、真实服务注册/启动/停止/删除、真实更新下载/安装；未修改注册表或持久化系统/用户环境变量；仅使用 mock、临时数据目录、只读快照、隔离临时二进制副本与普通窗口 `WM_CLOSE`。
- CPUI crates 继续精确锁定 `=0.4.0`，`ui/Cargo.toml` 与 `ui/Cargo.lock` 未改动；未新增依赖；未修改 `engine/` 网络/代理/TUN/路由逻辑；未改 Wails 入口/旧前端/安装器/签名/资产名称。
- 仅在 `LONGHEIHEI/cpui-refactor` 提交；未 push、未 force、未改 `main`、未开 PR；未使用 `websearch`/`webfetch`。

## 2. Apple/macOS HIG 设计与实现

### 2.1 调色板与主题（`ui/crates/linkpilot-ui/src/appearance.rs`）

| 令牌 | 浅色 | 深色 |
| --- | --- | --- |
| 背景 | `#F2F2F7` | `#1C1C1E` |
| 分组表面 | `#FFFFFF` | `#2C2C2E` |
| 分组/胶囊底色 | `#E5E5EA` | `#3A3A3C` |
| 次级文字 | `#6E6E73` | `#98989D` |
| 主文字 | `#1D1D1F` | `#F5F5F7` |
| 边框/强边框 | `#D8D8DD` / `#C6C6CC` | `#3E3E42` / `#58585D` |

- `apple_palette(base, accent)` 重新映射 CPUI `Theme` 的背景、表面、分组色、文字、边框、选中/焦点环、tooltip、阴影、scrim 与语义色；`secondary` 使用强调色混合的不透明面，不再复用表面色。
- 浅色成功色调整为 `#1F7A34`，与 `#30D158` 深色成功色一起通过前景对比度测试（≥4.5:1）；`theme_base_rgb` 浅色为 `[0xF2, 0xF2, 0xF7]`、深色为 `[0x1C, 0x1C, 0x1E]`，与根背景/回退配色一致。
- `build_theme` 统一从 `apple_palette(base, accent)` 派生主题，并保留既有强调色预设、自定义强调色、圆角、字号 14、动效降级、面板透明度、壁纸半透明与 Solid 不透明回退行为；修复 Blur/半透明 DWM 路径丢失调色板的问题。

### 2.2 分组表面、令牌与组件（`ui/crates/linkpilot-ui/src/design.rs`）

- 新增 `group_radius(radius)`（`radius * 1.35` 夹在 10–12 px）、`group_surface` / `group_surface_with`（单层 `.bg(t.surface)` + 1 px hairline 边框 + 10–14 px 内边距，无阴影）；分栏宽度通过 `group_surface_with` 传入。
- 新增 `sidebar_theme(theme)`：侧边栏表面 alpha 约 0.55–0.86（根据明暗/主题计算），选中行用不透明强调色混合胶囊底色，`radius_sm` 取行高一半形成胶囊；保留强调色与文字对比。
- 紧凑令牌：`TITLE_BAR_HEIGHT=38`、`PAGE_HEADER_ICON=24`、`STAT_TILE_MIN_WIDTH=160`。
- 扁平化组件：`page_header`（小图标 + 标题 + 小徽章/副标题，无大图标块/卡片）、`section_header`（小型分区标题 + 可选说明，放在表面外）、`stat_tile`（无边框/阴影指标项）、`appearance_preview_card`（单个分组表面内的近似预览，不伪造原生 DWM/壁纸模糊）、`loading_row`（spinner + 文本，无 muted 圆角面板）。
- 无持续骨架屏/循环动画；仅保留加载态 spinner；所有控件颜色来自主题/语义色，QR 固定黑白与外观数据色值除外。

### 2.3 外壳与逐页改动

| 页面/区域 | 改动 |
| --- | --- |
| 标题栏/侧边栏 | 紧凑半透明 chrome 表面；移除 `CPUI` 徽标块，保留 `LinkPilot` 文字标题、页面标签、连接态、语言/主题/刷新/窗口控制；侧边栏使用 `sidebar_theme`、选中胶囊、单字母徽标与扁平底部状态（无嵌套 muted 卡片）；保留折叠/展开与全部 tooltip/无障碍标签 |
| 概览 Overview | 5 个指标放在单个分组表面内；引擎、调度与网卡各一个分组表面；托盘与运行环境并排分组（长配置路径截断到 44 字符，避免 1280 宽度下把运行环境挤到下方；940 下自然换行堆叠） |
| 连接 Connections | 页头/筛选/刷新 + 错误/空态/表格保持功能；单一表格区域，无卡片套卡片 |
| 拦截域名 Blocked Domains | 添加表单、过滤条与列表区域分组化；保留分页、过滤、清空确认 |
| 路由 Routing | 添加规则、导入导出、规则列表分组化；操作按钮与列宽保持，保留校验/导入导出/确认 |
| 规则集 Rule Sets | 添加表单与列表分组化；列表条目改为单一分组表面 + 分隔线，保留来源绑定/更新确认 |
| 诊断 Diagnostics | 网络诊断、支持日志、最近事件各一个分组表面；诊断结果列表改为单一分组表面 + 分隔线；日志/表格列宽保持 |
| 健康检查 Health | TUN 预检与 WFP 区域分组化；WFP 小节标题移到分组表面外；保留修复确认与预检/修复按钮 |
| MTU | 网卡/目标/结果区域分组化；保留应用/恢复确认与校验 |
| NAT 检测 | NAT 检测、STUN 服务器表、Windows 防火墙分组化；保留 940 列宽与重置默认/刷新/确认 |
| AI 助手 | 提供商配置、AI 对话、MCP 服务各一个分组表面；对话条目去掉 muted 圆角卡片，改用分隔线；输入区/清空确认/状态徽章保留 |
| 设置 Settings | 通用/启动/网络/DNS/外观与材质/DWM 诊断均使用“表面外小标题 + 分组表面”；字段标签、滑杆、胶囊开关/分段/下拉/输入保留；脏字段保存/回滚/草稿合并保持 |
| 外观 Appearance | 顶部近似预览位于单个分组表面；外观与材质表单、DWM 诊断分组化；保留预设、草稿预览、JSON 校验、应用/重读 |
| 关于/更新 About | 关于信息、QR、更新通道/确认、Live2D Option C 回退保持；标签/数值布局统一，QR 常量与 Markdown QR 同步 |

### 2.4 保留的功能与可访问性

- 13 页、94 个 IPC 方法/11 个事件主题、设置/路由/外观写队列与合并、分页/过滤、确认对话框、托盘菜单、单实例与 `--silent`、启动环境选择器均保持不变。
- 控件继续使用 CPUI 原生 button/input/select/slider/checkbox/switch/table/tab 等可访问节点，保留键盘焦点、tab 顺序、tooltip、可选中文本与读屏语义；仅调整表面/间距/排版，不移除交互节点。
- 保留 `LINKPILOT_UI_PAGE`/`DARK`/`LANG` 调试选择器与 `HYPOMUX_*` 兼容回退；中英文所有文案键保留。

## 3. 测试与构建验证

| 项目 | 结果 |
| --- | --- |
| `cargo fmt --all -- --check` | 通过 |
| `cargo clippy --workspace --all-targets --locked --offline -- -D warnings` | 通过（0 warning/error） |
| `cargo test --workspace --locked --offline` | 通过：12 IPC 单元 + 10 IPC 集成 + 62 UI 单元 + 0 doc，0 失败 |
| `cargo build --workspace --release --locked --offline` | 通过；`ui/target/release/linkpilot-ui.exe` 9,793,536 bytes，SHA-256 `e373915e4e6f08d91b37a4b4a628daa16a67542656b4d2a1e52d47534de457f7` |
| Go backend 重建 | 本轮未改 Go 源码；使用临时 Go 1.27.5 工具链离线从 HEAD `desktop` 源码以 `-trimpath -buildvcs=false -ldflags "-w -s"` 重建 `desktop/bin/linkpilot-backend.exe`（10,795,008 bytes，SHA-256 `2824918e650b2a58f88bf707cab7c3242c6c84fe1f8bc56e840955bf4f824077`）；未重跑 Go 全量测试（沿用 Phase 3/重命名基线） |
| 安全资源测量 | 默认与壁纸各 3 次运行全部退出码 0、无残留进程；详见第 4 节 |
| 隔离窗口截图检查 | 13 页 × 浅/深 × 中/英 × 1280×820 与 940×620 共 104 张，全部 `PrintWindow` 成功、正常 `WM_CLOSE`、UI 退出码 0、无残留；详见第 5 节 |

新增回归测试：

- `appearance::tests::apple_palette_uses_grouped_surfaces_and_readable_semantic_tones`：校验浅/深色关键令牌、`secondary` 不透明、前景/语义色/次级文字对比度（≥4.5/7.0）与 `theme_base_rgb`。
- `appearance::tests::theme_applies_accent_material_opacity_and_fallback`：补充 Blur 面板路径仍保留 Apple 背景/表面/分组色断言。
- `design::tests::base_theme_uses_apple_grouped_tokens`、`grouped_surfaces_use_restrained_radii_and_compact_tokens`、`sidebar_theme_is_translucent_with_capsule_selection`：校验 Apple 基色、10–12 px 圆角夹取、紧凑标题栏/页头令牌、半透明侧边栏与胶囊选中色。
- `design::tests::pages_avoid_nested_card_widgets_and_shadows`：源码扫描 `pages.rs`、`pages_prefs.rs`、`pages_tools.rs`、`main.rs` 不含 `ui.card()` 与 `.shadow_sm()/.shadow_md()/.shadow_lg()`，并确认 `design.rs` 提供 `group_surface`（`design.rs` 自身因包含测试字面量不做同字符串扫描）。

## 4. 安全资源测量与基线对比

### 4.1 方法与二进制

- 使用既有安全脚本 `ui/scripts/measure-resources.ps1`：复制 release UI 与 backend 到不带引擎的隔离临时目录，`LINKPILOT_ENGINE_PATH` 指向不存在路径，`LINKPILOT_DATA_DIR` 指向临时 fixture，`-Appearance default|wallpaper`、`-Page overview`、`-WindowMode normal`；每次运行 4 s 预热 + 15 s 空闲、1 s 采样，结束时正常 `WM_CLOSE` 并检查残留。
- 环境：Windows 11 IoT Enterprise LTSC 10.0.26100（64-bit），8 逻辑处理器，PowerShell 5.1.26100.9818，`LINKPILOT_UI_LANG=zh`，日期 2026-12-20。
- 为区分界面改动与当前会话/环境漂移，额外从 git `HEAD`（`8651320`，未包含本轮 Apple 改版）在独立临时源码目录构建同参数 release UI 基线，并在同一会话用同一 backend 重新测量（3 次运行）。
- 二进制：
  - 本轮 Apple UI：`ui/target/release/linkpilot-ui.exe`，9,793,536 bytes，SHA-256 `e373915e…`。
  - 同会话 HEAD 基线 UI：9,984,512 bytes，SHA-256 `8571f79b…`。
  - 当前 LinkPilot backend：`desktop/bin/linkpilot-backend.exe`，10,795,008 bytes，SHA-256 `2824918e…`（与 Phase 3 历史 backend `a43f2bd4…` 仅源码重命名/重建差异，本轮无 Go 逻辑改动）。

### 4.2 默认外观（overview，3 次运行中位数 [范围]，1 MiB = 1024² bytes）

| 指标 | Phase 3 报告基线（历史） | 同会话 HEAD 基线 | Phase 4 Apple | Phase 4 对同会话 HEAD |
| --- | --- | --- | --- | --- |
| 启动耗时（全部 3 次，ms） | 74.98 [67.09, 266.10] | 78.20 [70.57, 277.97] | 80.60 [71.77, 262.01] | 噪声内；冷启动 277.97 → 262.01 |
| UI WorkingSet（MiB） | 32.26 [32.22, 38.48] | 32.26 [32.22, 38.66] | 32.36 [28.30, 38.54] | +0.10（+0.3%） |
| UI Private（MiB） | 8.63 [8.58, 8.68] | 8.61 [8.57, 8.65] | 8.70 [8.65, 8.91] | +0.10（+1.1%） |
| UI 线程 / 句柄 | 18 / 280 | 18 / 287 | 18 / 288 | 线程持平，句柄 +1 |
| UI 空闲 CPU 增量（15 s，s） | 0 [0, 0] | 0 [0, 0] | 0 [0, 0] | 持平（中位数 0） |
| UI 首样本前累计 CPU（s） | 0.19 [0.19, 0.22] | 0.19 [0.17, 0.20] | 0.19 [0.11, 0.20] | 持平 |
| backend WorkingSet（MiB） | 13.43 [13.34, 51.92] | 13.56 [13.54, 51.83] | 13.54 [13.33, 51.97] | -0.02（噪声内） |
| backend Private（MiB） | 47.89 [47.72, 48.09] | 47.97 [47.89, 48.07] | 48.04 [47.86, 48.10] | +0.07（噪声内） |
| backend 线程 / 句柄 | 12 / 162 | 12 / 169 | 12 / 170 | 线程持平，句柄 +1 |
| backend 空闲 CPU 增量（15 s，s） | 0 [0, 0] | 0 [0, 0.03125] | 0 [0, 0] | 持平（中位数 0） |
| 关闭耗时（ms） | 34.28 [31.75, 45.90] | 34.26 [31.91, 36.17] | 36.90 [34.02, 37.12] | 噪声内 |
| 退出码 / 残留进程 | 0/0/0，无残留 | 0/0/0，无残留 | 0/0/0，无残留 | 正常关闭 |

### 4.3 壁纸+磨砂外观（overview，3 次运行中位数 [范围]）

| 指标 | Phase 3 报告基线（历史） | 同会话 HEAD 基线 | Phase 4 Apple | Phase 4 对同会话 HEAD |
| --- | --- | --- | --- | --- |
| 启动耗时（全部 3 次，ms） | 69.93 [68.75, 271.58] | 85.11 [77.53, 277.35] | 77.74 [77.29, 265.25] | 中位数 -7.37；冷启动 277.35 → 265.25 |
| UI WorkingSet（MiB） | 38.61 [38.57, 45.03] | 38.67 [38.64, 44.96] | 38.78 [38.76, 41.02] | +0.11（+0.3%） |
| UI Private（MiB） | 14.93 [14.91, 15.05] | 14.96 [14.95, 14.97] | 15.13 [15.09, 15.13] | +0.17（+1.1%） |
| UI 线程 / 句柄 | 18 / 282 | 18 / 288 | 18 / 288 | 持平 |
| UI 空闲 CPU 增量（15 s，s） | 0 [0, 0] | 0 [0, 0] | 0 [0, 0.03125] | 中位数持平 0，单次 2 tick 噪声 |
| UI 首样本前累计 CPU（s） | 0.30 [0.28, 0.31] | 0.31 [0.28, 0.31] | 0.33 [0.27, 0.45] | +0.02（噪声） |
| backend WorkingSet（MiB） | 16.08 [15.87, 54.06] | 16.17 [16.14, 54.14] | 16.14 [16.07, 54.08] | -0.03（噪声内） |
| backend Private（MiB） | 49.95 [49.74, 50.45] | 50.19 [49.96, 50.24] | 50.36 [50.32, 50.46] | +0.17（噪声内） |
| backend 线程 / 句柄 | 13 / 176 | 13 / 182 | 14 / 182 | 线程 +1（范围 13–14），句柄持平 |
| backend 空闲 CPU 增量（15 s，s） | 0 [0, 0] | 0 [0, 0.03125] | 0 [0, 0.015625] | 中位数持平 0 |
| 关闭耗时（ms） | 32.43 [29.42, 37.33] | 38.27 [34.72, 41.65] | 32.77 [29.96, 36.65] | 优于同会话 HEAD |
| 退出码 / 残留进程 | 0/0/0，无残留 | 0/0/0，无残留 | 0/0/0，无残留 | 正常关闭 |

### 4.4 解读与局限

- **空闲 CPU**：默认与壁纸场景 UI/backend 空闲 CPU 增量中位数均为 `0 s`；壁纸场景 UI 单次出现 `0.03125 s`（2 个时钟 tick），同会话 HEAD 的 backend 也出现同类 1–2 tick 采样噪声，未观察到常驻动画或轮询回退。
- **稳态内存**：Apple 改版新增半透明侧边栏/分组表面几何与主题表面，UI 稳态内存相较同会话 HEAD 约 +0.10 MiB（默认 Private/WS）与 +0.11–0.17 MiB（壁纸），约 0.3%–1.1%；相较 Phase 3 历史报告约 +0.07–0.20 MiB（+0.8%–1.3%）。句柄数较 Phase 3 历史多约 7–8 个，但同会话 HEAD 也复现同样漂移，说明存在会话/系统环境差异；内存的小幅增加仍应如实视为新半透明表面与布局的轻微开销。绝对值为默认 UI Private ≈8.70 MiB / WorkingSet ≈32.36 MiB、壁纸 UI Private ≈15.13 MiB / WorkingSet ≈38.78 MiB，未引入重型依赖或常驻缓存，整体仍与 Phase 3 基线同一水平。backend 使用当前 LinkPilot 源码重建，工作集/私有字节与同会话 HEAD 差异均在测量噪声范围。
- **测量局限**：仅覆盖隔离无引擎 profile 的 overview 空闲态（3 次运行）；真实引擎数据填充页面、长时运行、多页面切换和 DWM 合成活跃场景未在本测量中覆盖。原始 JSON 保存在临时目录 `%TEMP%\opencode\cpui-phase4\results\`，不提交仓库。

## 5. 视觉与布局检查

- 使用 release UI + 当前 LinkPilot backend，在隔离临时目录（无引擎二进制、临时 `LINKPILOT_DATA_DIR`、`LINKPILOT_ENGINE_PATH` 不存在）以 `LINKPILOT_UI_PAGE`/`LINKPILOT_UI_LANG`/`LINKPILOT_UI_DARK` 启动普通窗口，通过 `PrintWindow(PW_RENDERFULLCONTENT)` 截图并用正常 `WM_CLOSE` 关闭。
- 覆盖矩阵：13 页（overview、connections、blocked、routing、rulesets、diagnostics、health、mtu、nat、ai、settings、appearance、about）× 4 种主题/语言组合（浅色中文、深色英文、浅色英文、深色中文）× 2 种尺寸（1280×820、940×620），共 **104** 张截图；全部捕获成功、UI 退出码 0、无残留 `linkpilot-ui`/`linkpilot-backend`/`linkpilot-engine` 进程。
- 检查发现并修复：使用当前 LinkPilot backend 的临时 profile 时，概览“运行环境”的长配置路径在 1280×820 下把右栏整体挤到下一行；将概览配置路径显示截断到 44 字符后，1280×820 恢复托盘/运行环境并排，940×620 下按预期换行堆叠。
- 目视确认：侧边栏选中为胶囊高亮、标题栏紧凑无 `CPUI` 徽标块、各页仅一层分组表面 + hairline 边框、无嵌套圆角卡片/阴影；浅/深色与中/英文在 1280×820 与 940×620 下无表格/表单/页头裁切，NAT STUN 表格、AI 表单按钮、设置配置路径与外观预览、关于 QR 等保持可用。
- 截图位于临时目录 `C:\Users\longqiuyu\AppData\Local\Temp\opencode\cpui-phase4\shots\`（含 4 张 contact sheet），不提交仓库。
- **未覆盖**：本会话为无指针 RDP/后台会话，`PrintWindow` 不能捕获 DWM Mica/Acrylic/Mica Alt 合成与真实壁纸磨砂效果；真实 DWM/壁纸最终观感、多 DPI、输入法、托盘点击、高对比度/读屏交互仍需本地交互式桌面人工验收。

## 6. 未验证项与剩余差距

- **DWM/壁纸真实合成**：本机 RDP 会话无法确认 Mica/Acrylic/Mica Alt 与 CPU 壁纸磨砂的最终窗口观感；外观预览明确标注为近似预览。需在本地桌面人工验收并补充真机截图。
- **真实引擎/系统操作**：受云主机 RDP 安全约束，未执行真实引擎启停/调度、TUN/WFP/防火墙/MTU/NAT、路由/网卡/DNS/系统代理/自启动写入、安装器/卸载器/真实服务/更新下载安装；相关功能仅沿用既有 mock/单元/协议测试与隔离 UI 空/错误/加载态检查。
- **真实数据填充**：13 页检查基于无引擎快照（空/错误/默认数据），真实连接、拦截域名、路由/规则集条目、日志、诊断结果、AI/MCP 数据填充下的排版与长文本溢出仍需隔离实机数据复核。
- **可访问性交互**：保留 CPUI 原生控件与 tab/tooltip/焦点语义，但未在真实 NVDA/高对比度/中文 IME/多 DPI 环境做人工交互测试。
- **Go 全量测试/CI**：本轮未改 Go 源码，未重跑 Go 全量测试；GitHub Actions 未实际运行；`desktop/frontend/dist` 仍缺失导致 desktop 根 `go vet ./...`/`go test ./...` 受既有 `//go:embed` 阻塞。

## 7. 交付文件

| 路径 | 内容 |
| --- | --- |
| `ui/crates/linkpilot-ui/src/appearance.rs` | Apple 浅/深色调色板、AA 语义色、Blur/半透明路径调色板保留、`theme_base_rgb` 与新测试 |
| `ui/crates/linkpilot-ui/src/design.rs` | `group_radius`/`group_surface`/`group_surface_with`、`sidebar_theme`、紧凑令牌、扁平化页头/分区/指标/预览/加载组件与回归测试 |
| `ui/crates/linkpilot-ui/src/main.rs` | 紧凑半透明标题栏、无 `CPUI` 徽标块、胶囊选中侧边栏、扁平底部状态/单字母徽标 |
| `ui/crates/linkpilot-ui/src/pages.rs` | 概览/连接/拦截/路由/规则集/诊断/健康/MTU/NAT/关于 去掉卡片嵌套、单层分组表面；概览长配置路径截断与并排布局修复 |
| `ui/crates/linkpilot-ui/src/pages_prefs.rs` | 设置/外观分组表面、分区标题外移、外观近似预览单层化，保留写队列/校验/确认 |
| `ui/crates/linkpilot-ui/src/pages_tools.rs` | 诊断/健康/MTU/NAT/AI 分组表面、WFP 标题外移、诊断结果与 AI 对话分隔线扁平化 |
| `docs/cpui-phase4.md` | 本报告 |
| `docs/README.md`、`ui/README.md`、`docs/migration/ui-migration-matrix.md` | 文档索引、构建/测试/测量结果、Phase 4 迁移映射与未验证项同步 |
