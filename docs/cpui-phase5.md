# LinkPilot CPUI 重构 Phase 5 报告（视觉与交互细节打磨）

- 分支：`LONGHEIHEI/cpui-refactor`（起点提交 `50a6258`，Phase 4 完成后的干净工作树）
- 范围：在不重写 Phase 4 架构、不改 Go/engine 逻辑、不改 IPC/写队列/功能与文案键的前提下，按 Apple/macOS HIG 细节打磨标题栏、侧边栏、页头、分组表面、提示/空态/禁用/危险操作、表格与表单对齐、13 页视觉层级，并补充令牌/对比度/布局回归测试、104 张隔离窗口截图矩阵与安全资源测量对比
- 前置报告：[`docs/cpui-phase4.md`](cpui-phase4.md)、[`docs/cpui-phase3.md`](cpui-phase3.md)、[`docs/cpui-phase2b.md`](cpui-phase2b.md)、[`docs/cpui-phase2.md`](cpui-phase2.md)、[`docs/cpui-phase1.md`](cpui-phase1.md)、[`docs/cpui-phase0.md`](cpui-phase0.md)
- 日期：2026-12-20

## 摘要

Phase 5 在 Phase 4 的 Apple 分组式界面上做收敛式打磨，重点是减少重复 chrome、统一控件状态与层级、降低徽章/卡片/边框/阴影噪声：

- **外壳收敛**：标题栏移除重复的当前页面名称/图标，改为品牌标记 `L` + `LinkPilot` + 状态胶囊 + 写入指示 + 30 px 图标按钮（侧栏折叠/刷新/语言/主题/最小化/最大化/关闭），页面工具区与窗口控制之间改为短竖向 hairline；侧边栏使用更紧凑的 214 px / 折叠 58 px 宽、8 px 内边距、半透明表面与胶囊选中态，折叠态显示单字母 `L` 标记，底部状态改为圆点 + 文本；标题栏/侧边栏/内容区补充静默 hairline 分隔。
- **页头与控件**：统一 `page_header_with`（克制 eyebrow + 28 px semibold 标题 + 13 px 次级副标题 + 右侧 30 px 高操作区）；`status_dot`/`status_text`/`meta_pair` 替代大段徽章/药丸；分组表面保持单层、10–12 px 圆角、14 px 内边距，浅色无外框、深色仅极低对比 hairline、无阴影；输入/下拉保持 30 px 高度，按钮恢复 CPUI 默认 32 px 高度（追加打磨移除 `.small()`，操作组用 8 px 间距横向排列，仅窄窗自然换行，详见第 8 节）。
- **状态表达**：`notice` 改为扁平行（细语义色竖条 + 图标 + 轻 tint，无圆角彩色 alert 卡片）；`alert_error` 复用同一扁平通知并只显示短问题标题 + 简短可操作引导，完整原始错误收进可选中 `详情` 弹出层（第 8 节）；空状态改为纯图标 + 标题 + 说明（`empty_state`），不使用圆角图标块；工具栏危险操作用 `danger_button_theme`（浅红/暗红着色底 + 可读红字），仅最终确认对话框保留实心危险色；禁用操作统一由 `disabled_button_theme` 提供中性半透明填充 + 次级文字（含 ghost/outline 前景），不再出现红色/强调色“半禁用”按钮。
- **13 页层级**：概览指标改为 24 px semibold 数值 + 语义圆点/标签、无信息圆图标、无嵌套卡片，底部两栏等高；连接/拦截/路由/规则集统一页头操作、44/40 px 行高、右侧分页、扁平空/错误态与元信息；诊断/健康/MTU/NAT/AI 统一状态文本、健康预检状态网格、STUN 文本状态、防火墙状态行、AI 分组/编辑器操作；设置分组行与页头保存/重载/放弃操作；外观单层近似预览 + 圆形色板；关于/更新/QR/Live2D 收敛分组与按钮样式。
- **验证与测量**：`fmt`/`clippy -D warnings`/`test --workspace --locked`（12 IPC 单元 + 10 IPC 集成 + 70 UI 单元，0 失败）/ release 构建通过；13 页 × 浅/深 × 中/英 × 1280×820/940×620 共 104 张隔离普通窗口截图全部成功关闭、退出码 0、无残留；默认与壁纸场景各 3 次安全资源测量空闲 CPU 中位数均为 0 s，UI WorkingSet 与 Phase 4 差异 +0.02–0.11 MiB（≤0.4%）、Private 略低 0.06–0.16 MiB，未出现实质回退（详见第 4 节）。
- **追加打磨（按钮组与长文本收纳）**：按追加 UI 要求，移除界面 `.small()` 统一 32 px 按钮高度，操作改为 8 px 间距横向组（仅窄窗自然换行），主/次/危险层级不变；错误与长提示改为短标题/短状态 + `详情` 弹出层/折叠面板/tooltip，不再把原始错误或长环境变量提示直接铺在页面上（详见第 8 节）。

## 1. 约束与安全边界

- 云主机 RDP 安全：未断开 RDP 或使主机不可达；未执行引擎启停、真实代理/TUN/路由/网卡/DNS/系统代理/WFP/防火墙/3389/网络服务/RDP 变更；未关机/重启/注销；未杀 explorer/RDP 会话进程；未改 DPI/分辨率/全屏。
- 未运行安装器/卸载器、真实服务注册/启动/停止/删除、真实更新下载/安装；未修改注册表或持久化系统/用户环境变量；仅使用 mock、临时数据目录、只读快照、隔离临时二进制副本与普通窗口 `WM_CLOSE`。
- CPUI crates 继续精确锁定 `=0.4.0`，`ui/Cargo.toml` 与 `ui/Cargo.lock` 未改动；未新增依赖；未修改 `engine/` 网络/代理/TUN/路由逻辑；未改 Go 后端、Wails 入口/旧前端/安装器/签名/资产名称。
- 仅在 `LONGHEIHEI/cpui-refactor` 提交；未 push、未 force、未改 `main`、未开 PR；未使用 `websearch`/`webfetch`。
- 保留 13 页全部功能、94 个 IPC 方法/11 个事件主题、设置/路由/外观写队列与合并、事件驱动刷新、分页/过滤/确认对话框、托盘/单实例/`--silent`、主题/语言、键盘焦点/无障碍标签与 `LINKPILOT_UI_PAGE`/`DARK`/`LANG` 调试选择器；未使用 CPUI 字体族 API，仅使用字号/字重/行高/字距/间距。

## 2. 设计与实现

### 2.1 令牌与集中辅助（`ui/crates/linkpilot-ui/src/design.rs`）

| 令牌/辅助 | 值/行为 |
| --- | --- |
| 外壳布局 | `TITLE_BAR_HEIGHT=38`、`TITLE_BAR_BUTTON=30`、`SIDEBAR_WIDTH=214`、`SIDEBAR_COMPACT_WIDTH=58`、`SIDEBAR_PADDING=8`、`CONTENT_PADDING=22`、`CONTENT_GAP=14`、`CONTROL_HEIGHT=30` |
| 页头/指标/分组 | `PAGE_HEADER_TITLE=28`、`PAGE_HEADER_SUBTITLE=13`、`STAT_VALUE_SIZE=24`、`STAT_TILE_MIN_WIDTH=156`、`GROUP_PADDING=14`、`NOTICE_RADIUS=6`、`group_radius` 夹取 10–12 px |
| 紧凑操作组 | `ACTION_GAP=8`、`ACTION_HEIGHT=32`；`action_row`/`action_row_end` 横向排列操作并右对齐，移除 `.small()` 后按钮统一 32 px，仅窄窗自然换行 |
| 详情/提示收纳 | `DETAIL_POPOVER_WIDTH=440`、`SUMMARY_MAX_CHARS=96`、`excerpt`、`info_tip`、`notice_with_detail`、`notice_auto`；长说明、诊断详情与原始错误收进 tooltip/折叠面板/可选中 `详情` 弹出层 |
| `page_header_with` | 13 px 图标 + 11 px eyebrow、28 px semibold 标题、13 px 副标题、右侧 `min_h(30)` 操作行；移除未使用的旧 `page_header` |
| `status_dot` / `status_text` / `meta_pair` | 7 px 语义圆点、内联圆点 + 次级文本、`Label Value` 等宽数字元信息对；替代大段徽章/药丸 |
| `notice` / `alert_error` | 扁平通知行：2 px 语义竖条 + 图标 + 轻 tint 背景 + 可选标题 + 短正文；无圆角 alert 卡片，错误复用同一实现并只保留短标题/短摘要 + `详情` 入口 |
| `empty_state` | 纯线性图标 + semibold 标题 + 次级说明，无圆角图标底板 |
| `stat_tile` | 圆点 + 标签、24 px semibold 等宽数字、可选说明；无信息图标与嵌套卡片 |
| `group_surface` / `surface_stroke` | 单层表面、14 px 内边距、10–12 px 圆角；浅色透明外框、深色 `border.alpha(0.36)` 极淡 hairline，无阴影 |
| `chrome_hairline` | 标题栏/侧边栏/内容区拆分线使用 `border.alpha(0.55)` |
| `danger_button_theme` | 浅色白底混 9% 危险色、深色 `#2C2C2E` 混 17%，文字 `#A50E16` / `#FF7A70`；悬停/按下分档；仅最终确认对话框使用默认实心危险主题 |
| `disabled_button_theme` | 统一中性半透明填充（浅色 72%、深色 82%）+ `muted_foreground` 文字，含 ghost/outline 的 `foreground`；`disabled_opacity=1.0` 避免二次淡化 |
| `appearance_preview_card` | 单层近似预览画布（不嵌套侧栏/卡片 mock）、圆形色板 + 选中环、状态文本与等宽参数摘要；仍明确标注非原生 DWM/壁纸合成 |

### 2.2 主题与外壳（`appearance.rs`、`main.rs`）

- `appearance.rs::apple_palette` 保持 Phase 4 的浅/深 Apple 调色板、AA 语义色、Blur/半透明路径与强调色预设，仅补充 `control_height = 30`、`control_height_sm = 28`（引用 `design::CONTROL_HEIGHT` / `TITLE_BAR_BUTTON`）。
- `main.rs::title_bar`：品牌标记 `L` + `LinkPilot`、连接状态胶囊（状态色圆点 + 文案，无页面名重复）、写入中胶囊、30 px 图标按钮（侧栏折叠、刷新、语言、主题、最小化、最大化、关闭）；工具区与窗口控制之间为 1×18 px 竖向 hairline，不再使用会横跨标题栏的横线分隔；保留窗口拖动、tooltip、无障碍标签与窗口控制行为。
- 侧边栏：半透明 `sidebar_theme`、紧凑宽度/内边距、胶囊选中与悬停、折叠态单字母 `L` 标记、底部圆点状态（引擎 + PID）；标题栏底边/侧边栏与内容之间使用 `chrome_hairline`。
- `page_banner` 改为 `design::notice`；移除未使用的 `UiApp::page_header` 包装。

### 2.3 逐页改动

| 页面/区域 | 改动 |
| --- | --- |
| 概览 Overview | 页头右侧刷新；5 个指标置于单层分组表面内，24 px semibold 数值 + 语义圆点/标签、无信息图标；引擎/调度/托盘/运行环境分组；扁平警告与状态文本；托盘与运行环境并排等高（940 下自然换行）；主/次/禁用/危险按钮按新状态主题呈现 |
| 连接 Connections | 页头刷新 + 过滤输入；扁平错误通知、纯图标空态；表格 44/40 px 行高与斑马/悬停保持，无嵌套卡片 |
| 拦截域名 Blocked Domains | 页头刷新/清空（清空禁用为中性、启用为克制危险，最终确认实心）；添加表单/过滤/分页右对齐；元信息与状态文本；表格行高与删除克制危险按钮 |
| 路由 Routing | 页头刷新/保存；rev/出站/规则元信息 + 匹配顺序集中一行；添加规则/导入导出分组、表单行对齐；校验/草稿状态与空态扁平化 |
| 规则集 RuleSets | 页头刷新/保存全部；添加表单对齐；禁用/启用状态文本、条目/忽略计数元信息；空态纯图标 |
| 诊断 Diagnostics | 页头刷新；网络诊断/支持日志/最近事件分组；状态文本、扁平通知/日志框、纯图标空态；导出/打开目录/清空保持原行为 |
| 健康检查 Health | 重新预检移至页头；错误通知扁平化；TUN 预检状态网格（图标 + 标签 + 文本结果）；WFP 修复使用克制红按钮，结果行状态文本 |
| MTU | 页头刷新；无网卡纯图标空态；应用/恢复状态与限制改为扁平通知/元信息；应用/恢复禁用为中性，恢复启用为克制危险，最终确认保持实心危险 |
| NAT 检测 | 页头刷新；运行状态文本 + 禁用中性/活动主色；结果元信息；STUN 服务器表 40 px 行、文本状态、克制危险重置；防火墙状态圆点行与状态文本；确认对话框保持实心危险 |
| AI 助手 | 页头重新读取；提供商状态/元信息与对齐表单；连接测试结果扁平通知；对话状态/元信息、刷新与克制危险“清空历史”；空态纯图标；发送/停止、工具拒绝、MCP 启用/禁用统一主色/中性禁用/克制危险 |
| 设置 Settings | 保存/重载/放弃迁移到页头右侧；放弃/打开目录等禁用态为中性（含 ghost 前景变灰）；配置文件/启动错误/旧版迁移状态改文本与扁平通知；保留全部设置分组、开关、校验、写队列与确认 |
| 外观 Appearance | 保存/重载移至页头；状态行 `status_text` + 版本/背景文件；单层预览 + 圆形色板；壁纸空占位/回退/JSON 脏状态扁平化；DWM 诊断与表单分组 |
| 关于/更新 About | 检查更新移至页头；更新结果/通道/安装包名称与大小/进度改为状态文本与元信息对；发布说明容器扁平化；Live2D Option C/回退状态文本；链接/下载/打开目录禁用为中性，下载安装包启动为克制危险，最终确认实心 |

### 2.4 状态与交互规则

- **工具栏危险**：`pages.rs`/`pages_tools.rs`/`pages_prefs.rs` 中非最终确认的危险操作全部包裹 `danger_button_theme`；所有最终确认对话框继续使用 CPUI `alert_dialog(...).danger()` 实心危险确认。
- **禁用**：按钮禁用态统一中性半透明底 + 次级文字，主色/危险按钮不再显示半透明红/蓝；“放弃更改”（ghost）禁用文字也降为次级色，避免与可用操作混淆。
- **扁平反馈**：页面内不再使用 `ui.badge()`/`ui.empty()`/`ui.alert()`/`ui.card()`；`meta_pair`/`status_text`/`notice` 统一信息层级。
- **可访问性**：所有按钮/输入/下拉/开关/表格仍为 CPUI 原生可访问控件，保留 tab 顺序、焦点环、tooltip、可选中文本与全部中英文文案键；外观/密度/字号响应保持。

## 3. 测试与构建验证

| 项目 | 结果 |
| --- | --- |
| `cargo fmt --all -- --check` | 通过 |
| `cargo clippy --workspace --all-targets --locked --offline -- -D warnings` | 通过（0 warning/error） |
| `cargo test --workspace --locked --offline` | 通过：12 IPC 单元 + 10 IPC 集成 + 70 UI 单元 + 0 doc，0 失败 |
| `cargo build --workspace --release --locked --offline` | 通过；`ui/target/release/linkpilot-ui.exe` 10,099,200 bytes，SHA-256 `5b2c2111310f52c242da574527d90ca8d65d46fe3d54ae296d328fa3785855ed` |
| Go backend | 本轮未改 Go 源码，未重建/未重跑 Go 全量测试；沿用 Phase 4 的 `desktop/bin/linkpilot-backend.exe` 10,795,008 bytes，SHA-256 `2824918e650b2a58f88bf707cab7c3242c6c84fe1f8bc56e840955bf4f824077` |
| 安全资源测量 | 默认与壁纸各 3 次运行全部退出码 0、无残留进程；详见第 4 节 |
| 隔离窗口截图检查 | 13 页 × 浅/深 × 中/英 × 1280×820 与 940×620 共 104 张，全部 `PrintWindow` 成功、正常 `WM_CLOSE`、UI 退出码 0、无残留；详见第 5 节 |

Phase 5 新增/更新的 UI 回归测试（`ui/crates/linkpilot-ui/src/design.rs`，UI 测试 66 → 68，追加打磨后 → 70）：

- `design::tests::text_and_restrained_danger_meet_contrast_targets`：在测试内实现 WCAG 相对亮度/合成对比度计算，校验浅/深主文字 ≥7.0、表面/背景次级文字 ≥4.5、克制危险按钮红字对混合底色 ≥4.5、禁用按钮次级文字 ≥3.0。
- `design::tests::shell_and_pages_use_phase5_layout_helpers`：校验标题栏使用 `TITLE_BAR_BUTTON`/`chrome_hairline` 且不包含 `page.label`/`page.icon`；`pages*.rs` 不含 `ui.badge/empty/alert/card` 且使用 `page_header_with`，并确认 `status_text`/`meta_pair`/`notice` 被使用。
- `grouped_surfaces_use_restrained_radii_and_compact_tokens`：更新并覆盖 `TITLE_BAR_BUTTON=30`、`CONTROL_HEIGHT=30`、页头标题 28、副标题 13、统计数值 24–26、分组内边距 14–16 等 Phase 5 令牌。
- `toolbar_danger_is_restrained_and_confirmation_theme_stays_solid`、`disabled_buttons_use_uniform_neutral_fill_and_secondary_text`：校验克制危险色更接近表面、危险文字可读；禁用填充统一中性、前景/危险/次级文字均为 `muted_foreground`、`disabled_opacity=1`；对比确认对话框仍通过默认实心危险主题（未改 `Theme::danger`）。
- `notice_is_flat_and_has_no_alert_card`、`grouped_surfaces_have_no_light_border_and_quiet_dark_hairline`、`sidebar_theme_is_translucent_with_capsule_selection`、`pages_avoid_nested_card_widgets_and_shadows`、`base_theme_uses_apple_grouped_tokens` 持续覆盖扁平通知、单层表面/hairline、半透明胶囊侧栏、无嵌套卡片/阴影与 Apple 基色。
- `compact_action_tokens_and_detail_helpers`：校验 `ACTION_GAP=8`、`ACTION_HEIGHT=32`、`DETAIL_POPOVER_WIDTH=440`、`SUMMARY_MAX_CHARS=96`、`excerpt` 归一化/截断省略号，以及 `action_row`/`action_row_end`/`info_tip`/`notice_with_detail`/`notice_auto` 辅助存在。
- `ui_buttons_stay_default_height_with_accessible_icon_labels`：扫描 `main.rs`/`util.rs`/`pages*.rs` 确认无 `.small()`，校验图标按钮 `aria_label`、托盘/设置/外观使用详情弹出层/折叠/tooltip 辅助。

## 4. 安全资源测量与 Phase 4 对比

### 4.1 方法与二进制

- 使用既有安全脚本 `ui/scripts/measure-resources.ps1`：隔离临时目录复制 release UI 与 backend，不含引擎二进制，`LINKPILOT_ENGINE_PATH` 指向不存在路径，`LINKPILOT_DATA_DIR` 指向临时 fixture，`-Appearance default|wallpaper`、`-WindowMode normal`、`-Runs 3`、`-IdleSeconds 15`；结束时正常 `WM_CLOSE` 并检查残留。
- 环境：Windows 11 IoT Enterprise LTSC 10.0.26100（64-bit），8 逻辑处理器，PowerShell 5.1.26100.9818，`LINKPILOT_UI_LANG=zh`，日期 2026-12-20；与 Phase 4 同一会话环境。
- 二进制：本轮最终 UI `10,099,200 bytes` / SHA-256 `5b2c2111…`（追加打磨前 Phase 5 UI `9,987,072 bytes` / SHA-256 `f8dfb6ff…`）；Phase 4 UI `9,793,536 bytes` / SHA-256 `e373915e…`；backend 各轮均为 `10,795,008 bytes` / SHA-256 `2824918e…`。

### 4.2 默认外观（overview，3 次运行中位数 [范围]，1 MiB = 1024² bytes）

| 指标 | Phase 4 Apple | Phase 5 最终打磨 | Phase 5 对 Phase 4 |
| --- | --- | --- | --- |
| 启动耗时（全部 3 次，ms） | 80.60 [71.77, 262.01] | 75.71 [67.17, 266.63] | 中位数 -4.89；冷启动噪声内 |
| UI WorkingSet（MiB） | 32.36 [28.30, 38.54] | 32.47 [32.47, 38.82] | +0.11（+0.3%） |
| UI Private（MiB） | 8.70 [8.65, 8.91] | 8.64 [8.59, 8.80] | -0.06（-0.7%，略低） |
| UI 线程 / 句柄 | 18 / 288 | 18 / 280 | 线程持平，句柄 -8（会话漂移） |
| UI 空闲 CPU 增量（15 s，s） | 0 [0, 0] | 0 [0, 0] | 持平（中位数 0） |
| UI 首样本前累计 CPU（s） | 0.1875 [0.1094, 0.2031] | 0.1719 [0.1719, 0.2344] | 噪声内 |
| backend WorkingSet（MiB） | 13.54 [13.33, 51.97] | 13.34 [13.31, 51.97] | -0.20（噪声内） |
| backend Private（MiB） | 48.04 [47.86, 48.10] | 47.89 [47.71, 48.13] | -0.15（噪声内） |
| backend 线程 / 句柄 | 12 / 170 | 12 / 164 | 线程持平，句柄 -6（会话漂移） |
| backend 空闲 CPU 增量（15 s，s） | 0 [0, 0] | 0 [0, 0.0313] | 中位数持平 0 |
| 关闭耗时（ms） | 36.90 [34.02, 37.12] | 33.18 [32.37, 33.73] | 噪声内 |
| 退出码 / 残留进程 | 0/0/0，无残留 | 0/0/0，无残留 | 正常关闭 |

### 4.3 壁纸+磨砂外观（overview，3 次运行中位数 [范围]）

| 指标 | Phase 4 Apple | Phase 5 最终打磨 | Phase 5 对 Phase 4 |
| --- | --- | --- | --- |
| 启动耗时（全部 3 次，ms） | 77.74 [77.29, 265.25] | 76.27 [69.79, 262.85] | 中位数 -1.47；冷启动噪声内 |
| UI WorkingSet（MiB） | 38.78 [38.76, 41.02] | 38.80 [38.75, 45.25] | +0.02（+0.1%） |
| UI Private（MiB） | 15.13 [15.09, 15.13] | 14.97 [14.91, 15.02] | -0.16（-1.1%，略低） |
| UI 线程 / 句柄 | 18 / 288 | 18 / 283 | 线程持平，句柄 -5（会话漂移） |
| UI 空闲 CPU 增量（15 s，s） | 0 [0, 0.03125] | 0 [0, 0] | 中位数持平 0 |
| UI 首样本前累计 CPU（s） | 0.3281 [0.2656, 0.4531] | 0.2969 [0.2500, 0.3281] | 降低（噪声内） |
| backend WorkingSet（MiB） | 16.14 [16.07, 54.08] | 16.17 [16.09, 54.25] | +0.03（噪声内） |
| backend Private（MiB） | 50.36 [50.32, 50.46] | 50.52 [50.29, 50.59] | +0.16（噪声内） |
| backend 线程 / 句柄 | 14 / 182 | 13 / 175 | 线程 -1，句柄 -7（会话漂移） |
| backend 空闲 CPU 增量（15 s，s） | 0 [0, 0.015625] | 0 [0, 0.0156] | 中位数持平 0 |
| 关闭耗时（ms） | 32.77 [29.96, 36.65] | 35.10 [29.21, 35.11] | 噪声内 |
| 退出码 / 残留进程 | 0/0/0，无残留 | 0/0/0，无残留 | 正常关闭 |

### 4.4 解读与局限

- **未实质回退**：两场景 UI WorkingSet 较 Phase 4 变化仅 +0.02–0.11 MiB（≤0.4%），UI Private 反而低 0.06–0.16 MiB；空闲 CPU 增量中位数均为 0 s；启动中位数略降；所有运行退出码 0 且无残留。与追加打磨前 Phase 5 相比，UI WorkingSet 低 0.05–0.15 MiB、Private 低 0.12–0.22 MiB，均属测量噪声/会话波动。绝对值为默认 UI Private 中位数 ≈8.64 MiB / WorkingSet ≈32.47 MiB，壁纸 UI Private ≈14.97 MiB / WorkingSet ≈38.80 MiB；backend 数值保持在 Phase 4 同一水平。
- **测量局限**：仅覆盖隔离无引擎 profile 的 overview 空闲态（3 次运行）；真实引擎数据填充页面、长时运行、多页面切换与 DWM 合成活跃场景未在本测量中覆盖。原始 JSON 保存在 `%TEMP%\opencode\cpui-phase5\resources\`（Phase 4 对照值见 [`cpui-phase4.md`](cpui-phase4.md)；追加打磨前的 Phase 5 基线为 `default.json`、`wallpaper.json`，本轮最终为 `followup-default.json`、`followup-wallpaper.json`），不提交仓库。

## 5. 视觉与布局检查

- 使用最终 release UI + 当前 LinkPilot backend，在隔离临时目录（无引擎二进制、临时 `LINKPILOT_DATA_DIR`、`LINKPILOT_ENGINE_PATH` 不存在）以 `LINKPILOT_UI_PAGE`/`LINKPILOT_UI_LANG`/`LINKPILOT_UI_DARK` 启动普通窗口，通过 `PrintWindow(PW_RENDERFULLCONTENT)` 截图并用正常 `WM_CLOSE` 关闭。
- 覆盖矩阵：13 页（overview、connections、blocked、routing、rulesets、diagnostics、health、mtu、nat、ai、settings、appearance、about）× 4 种主题/语言组合（浅色中文、深色英文、浅色英文、深色中文）× 2 种尺寸（1280×820、940×620），共 **104** 张截图（文件名含 `页-主题-语言-宽x高`，避免不同尺寸互相覆盖）；最终重跑 `DONE total=104 failed=0`，全部捕获成功、UI 退出码 0、无残留 `linkpilot-ui`/`linkpilot-backend`/`linkpilot-engine` 进程。
- 初始 Phase 5 截图检查发现并修复：标题栏的工具区分隔原为横跨剩余空间的水平线，改为 `spacer` 后右对齐工具区 + 1×18 px 竖向 hairline 分隔窗口控制；最大化按钮从 28 px `small()` 统一为 30 px `TITLE_BAR_BUTTON`；禁用 ghost 按钮（如设置“放弃更改”、MTU“取消探测”）原先仍用主文字色，补充 `disabled_button_theme` 的 `foreground = muted_foreground` 后中性禁用态清晰可辨。
- 最终矩阵目视确认：标题栏仅保留品牌/状态胶囊与右侧工具/窗口控制，无重复页面名；侧边栏胶囊选中与折叠态 `L` 正常；各页单层分组表面、浅色无外框/深色极淡 hairline、无嵌套卡片/阴影；概览 940 指标 3+2 换行；路由字段行 + 底部右对齐 `添加/校验`，设置/外观/关于页头操作，诊断/健康/MTU/NAT/AI 的操作组均横向紧凑（8 px 间距），940 窄窗仅自然换行、未退化为单按钮逐行；错误/托盘/配置加载改为短标题 + 简短引导 + `详情` 弹出层，页面无长段原始错误/环境变量提示；长说明已收进 tooltip/折叠面板；危险确认对话框全文与实心危险层级保持。
- 截图位于临时目录 `C:\Users\longqiuyu\AppData\Local\Temp\opencode\cpui-phase5\shots-followup\`（104 张，按 `页-主题-语言-宽x高` 命名；初始 Phase 5 的 `shots\` 已被该最终矩阵取代），不提交仓库。
- **未覆盖**：本会话为无指针 RDP/后台会话，`PrintWindow` 不能捕获 DWM Mica/Acrylic/Mica Alt 合成与真实壁纸磨砂效果；真实 DWM/壁纸最终观感、多 DPI、输入法、托盘点击、高对比度/读屏交互仍需本地交互式桌面人工验收；截图基于无引擎 profile 的空/错误/默认数据态。

## 6. 未验证项与剩余差距

- **DWM/壁纸真实合成**：本机 RDP 会话无法确认 Mica/Acrylic/Mica Alt 与 CPU 壁纸磨砂的最终窗口观感；外观预览明确标注为近似预览。需在本地桌面人工验收并补充真机截图。
- **真实引擎/系统操作**：受云主机 RDP 安全约束，未执行真实引擎启停/调度、TUN/WFP/防火墙/MTU/NAT、路由/网卡/DNS/系统代理/自启动写入、安装器/卸载器/真实服务/更新下载安装；相关功能仅沿用既有 mock/单元/协议测试与隔离 UI 空/错误/加载态检查。
- **真实数据填充**：13 页检查基于无引擎快照（空/错误/默认数据），真实连接、拦截域名、路由/规则集条目、日志、诊断结果、AI/MCP 数据填充下的排版、长文本溢出、表格滚动与悬停仍需隔离实机数据复核。
- **可访问性交互**：保留 CPUI 原生控件与 tab/tooltip/焦点语义，但未在真实 NVDA/高对比度/中文 IME/多 DPI 环境做人工交互测试。
- **Go 全量测试/CI**：本轮未改 Go 源码，未重跑 Go 全量测试；GitHub Actions 未实际运行；`desktop/frontend/dist` 仍缺失导致 desktop 根 `go vet ./...`/`go test ./...` 受既有 `//go:embed` 阻塞。

## 7. 交付文件

| 路径 | 内容 |
| --- | --- |
| `ui/crates/linkpilot-ui/src/design.rs` | Phase 5 紧凑令牌；`page_header_with`/`status_dot`/`status_text`/`meta_pair`/扁平 `notice`/`empty_state`/`stat_tile`/`danger_button_theme`/`disabled_button_theme`/`chrome_hairline`/`surface_stroke`/单层预览；新增对比度与布局回归测试 |
| `ui/crates/linkpilot-ui/src/appearance.rs` | `apple_palette` 控件高度令牌（30/28）同步，保留 Apple 调色板与 Blur/半透明路径 |
| `ui/crates/linkpilot-ui/src/main.rs` | 品牌标记 + 状态胶囊标题栏（无重复页面名）、30 px 工具按钮与竖向 hairline、紧凑侧栏/折叠标记/底部圆点、`page_banner` 使用扁平通知 |
| `ui/crates/linkpilot-ui/src/pages.rs` | 概览/连接/拦截/路由/规则集视觉层级、页头操作、表格行高、状态/元信息/空态/通知与克制危险/中性禁用 |
| `ui/crates/linkpilot-ui/src/pages_tools.rs` | 诊断/健康/MTU/NAT/AI 状态文本、扁平通知/空态、健康网格、STUN/防火墙状态、AI 分组/编辑器与确认保留 |
| `ui/crates/linkpilot-ui/src/pages_prefs.rs` | 设置/外观/关于页头操作、状态/元信息、分组行、单层预览与更新/QR/Live2D 细节、禁用/危险状态 |
| `ui/crates/linkpilot-ui/src/util.rs` | `has_timestamp` 过滤空/零时间戳；32 px `icon_button` 补可访问标签与 tooltip |
| `docs/cpui-phase5.md` | 本报告 |
| `docs/README.md`、`ui/README.md`、`docs/migration/ui-migration-matrix.md` | 文档索引、构建/测试/测量结果、Phase 5 迁移映射与未验证项同步 |

## 8. 追加打磨记录（按钮组横向紧凑与长文本收纳）

在不改 Go/engine、IPC/写队列、13 页功能、主题/语言、键盘焦点与无障碍标签、危险确认对话框全文的前提下，按追加 UI 要求完成第二轮收敛：

### 8.1 按钮横向紧凑

- **统一 32 px**：移除 `main.rs`/`util.rs`/`pages*.rs` 中全部 `.small()`，按钮恢复 CPUI 默认 32 px 高度；`design.rs` 新增 `ACTION_HEIGHT=32`、`ACTION_GAP=8`、`action_row`/`action_row_end`，仅在窄窗自动换行，不退化成一按钮一行/全宽纵向堆叠。
- **图标按钮可访问**：`util::icon_button` 保持 32 px 并为图标按钮补 `aria_label(tooltip)`；标题栏折叠/刷新/语言/主题/最小化/最大化/关闭与侧栏折叠按钮补全双语 `aria_label`。
- **按页面分组**：页头右侧保持主操作 + 少量次级/图标按钮；路由添加/编辑表单字段独立成行，`添加`/`校验` 等操作在底部右对齐同一行；诊断运行/取消在同一横向组；MTU 页头仅保留一个 `刷新网卡`（移除表单内重复按钮），读取/探测/取消在同一行；NAT 开始/取消、STUN 刷新/重置、防火墙允许、AI 提供商保存/获取模型/测试、对话发送/停止均在紧凑横向组；设置页头保存/重载/放弃与关于页头操作保持横向；外观 JSON 保存/重载/放弃与导入导出/校验/确认保持右对齐同行。表格行操作保持紧凑图标按钮 + tooltip；危险操作仍使用克制危险主题，最终确认对话框保持实心危险与完整后果文案。

### 8.2 长文本、说明与错误收纳

- **集中辅助（`design.rs`）**：`DETAIL_POPOVER_WIDTH=440`、`SUMMARY_MAX_CHARS=96`、`excerpt`（空白归一化 + 截断省略号）、`info_tip`（图标帮助按钮，说明放 tooltip/辅助描述）、`notice_with_detail`（短摘要 + ghost `详情`/`Details` 弹出层，展示完整可选中文本）、`notice_auto`（≤96 字符用扁平通知，超长自动折叠到详情）、`alert_error`（短问题标题 + 简短可操作提示 + 完整错误在 `详情` 弹出层，不再直接显示原始环境变量/堆栈/路径错误）。
- **页面落实**：概览托盘错误、健康预检错误、诊断/设置/外观/关于等通用错误改为短摘要 + `详情`；诊断检查详情与健康问题详情截断 120 字符并保留 tooltip/完整文本，NAT 尝试详情截断 80 字符 + tooltip；设置字段长提示（DNS/端口规则/启动条件）移入字段或开关 tooltip，只保留必要的短句；外观自定义强调色错误/进度提示截断 + tooltip，壁纸占位说明保留一句并折叠 `预览详情`，DWM 材质/壁纸诊断与 RDP 说明折叠进 `材质与壁纸诊断详情`，更新通道说明放 `info_tip`，发布说明折叠，Live2D 调研段落折叠进 `方案详情`，QR 错误截断 + tooltip；AI 每轮调用参数/上下文折叠，连接测试与错误消息按长度收纳。
- **状态精简**：`util::has_timestamp` 隐藏 `0001-01-01` 零时间戳，避免空日期占位（诊断/健康/NAT）；诊断 `target` 标签本地化为 `目标`/`Target`；MTU 重复刷新按钮移除。

### 8.3 验证与结论

- `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked --offline -- -D warnings`、`cargo test --workspace --locked --offline`（12 IPC 单元 + 10 IPC 集成 + 70 UI，0 失败）与 `cargo build --workspace --release --locked --offline` 全部通过；UI 测试新增 `compact_action_tokens_and_detail_helpers` 与 `ui_buttons_stay_default_height_with_accessible_icon_labels`，UI 二进制更新为 10,099,200 bytes / SHA-256 `5b2c2111…`。
- 使用最终 release 二进制重跑 13 页 × 浅/深 × 中/英 × 1280×820/940×620 共 104 张隔离普通窗口截图（`%TEMP%\opencode\cpui-phase5\shots-followup\`），检查各页页头/表单/表格操作组横向紧凑（940 窄窗仅自然换行，无逐行单按钮退化），页面仅保留短标题/关键状态/至多一句必要说明，长解释与原始错误均收进 tooltip/折叠/详情弹出层；危险确认对话框全文与主/次/危险层级保留。
- 安全资源测量与 Phase 4/追加前 Phase 5 对比见第 4 节：最终默认 UI Private 8.64 MiB / WorkingSet 32.47 MiB，壁纸 UI Private 14.97 MiB / WorkingSet 38.80 MiB，两场景 UI/backend 空闲 CPU 增量中位数均为 0 s，较 Phase 4 无实质回退；原始 JSON 为 `%TEMP%\opencode\cpui-phase5\resources\followup-default.json`、`followup-wallpaper.json`；仍受相同 RDP 本地桌面/真实引擎/数据填充未验证限制（见第 6 节）。
