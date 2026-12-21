# CPUI 页面布局打磨报告

本批在 `LONGHEIHEI/cpui-refactor` 分支上完成第一轮布局打磨，仅调整界面排版、间距与响应式行为，不涉及新增功能、IPC/后端协议、业务流程、Go 代码或依赖变更（CPUI 仍固定在 `=0.4.0`，`ui/Cargo.lock` 未改动）。概览页的 2×2 等宽布局已在前一提交 `2dcae30` 完成；本批覆盖其余 7 个存在布局问题的页面，并抽出可复用的布局辅助函数。

## 审计发现与修改

| 页面 | 审计发现 | 修改 |
| --- | --- | --- |
| 关于与更新 | 链接文字与二维码混排，长 URL 会挤压二维码或导致错位；行间距不统一，缺少稳定分隔。 | 链接/二维码区改为固定行结构：左侧标签 + 可选中、截断并带完整 URL tooltip 的等宽 URL（可用宽度由 `about_qr_text_width` 限制），右侧对齐且垂直居中的 104 px 二维码；行间与区段间使用细线分隔；保留原有“官方网站 / 最新发布”按钮与二维码数据。 |
| 路由 | “添加规则”表单字段散排，优先级与“添加/校验”按钮间距不均，窄窗出现孤立空隙。 | 改为两行 `form_row`：第一行匹配类型（150）+ 值（弹性，最小 200）+ 出站（210）；第二行优先级输入框与加减步进器留在左侧，`+ 添加` / `校验`（编辑时含取消）放入右侧紧凑 `button_group`，940 宽度整体换行而不拆散按钮组；保留标签、校验与 tooltip。 |
| 规则集 | “添加规则集”表单字段与按钮散排，窄窗分组不明确。 | 改为两行 `form_row`：第一行名称（220）+ 订阅 URL（弹性，最小 240）；第二行出站（210）+ 优先级/步进器 + 行内“停用”复选框 + 弹性留白 + 右侧 `button_group` 的 `+ 添加`；表单下方保留原有简短提示，不新增长文案。 |
| NAT 检测 | 无结果或错误时仍渲染分隔线和空白结果区域，控制区下方出现大块空白。 | 在 `util::nat_has_result` 中判断快照是否包含非 idle 状态或有效结果字段；仅当存在结果/错误时渲染分隔线与结果区。空闲空快照下控制区与按钮间距保持不变；未改动 NAT/STUN 业务。 |
| AI 助手 | 提供商表单与操作按钮分两处排列，字段宽度失衡，底部提示单独占行。 | 采用响应式两行表单：第一行协议（220）+ 鉴权方式（200）+ API Base URL（弹性，最小 280）；第二行模型（220）+ API 密钥（弹性，最小 260，保留密码显示切换与清除已保存密钥）；第三行使用 `split_row`，左侧短提示、右侧 `button_group` 紧凑排列“保存配置 / 获取模型列表 / 测试已保存连接”，940 宽度整体换行不拆散按钮组；未改动聊天、模型列表或审批逻辑。 |
| 外观 | 材质控件换行后宽度和对齐失衡，滑杆与背景来源孤立，数值展示不齐。 | 改为自适应网格：宽窗 6 列，第一行预设 / 窗口材质 / 面板材质 / 强调色 / 自定义强调色（跨 2 列），第二行面板不透明度（跨 2 列）/ 面板模糊半径（跨 2 列）/ 背景来源（跨 2 列）；窄窗 3 列，依次为预设/窗口/面板，强调色 + 自定义强调色（跨 2 列），不透明度/模糊/背景各占一列。标签与 `50%`、`20px` 数值保持可见不裁切；本地壁纸路径/导入/清除行移到网格下方独立保留；预览条、DWM 折叠详情、高级 JSON 与保存/重载流程不变。 |
| 健康检查 | TUN 预检状态使用定宽 196 px 单元回流，宽窗利用率低、状态文字与标签间距过大。 | 使用 `health_tun_columns` 自适应列数：内容宽度 ≥ 900 px 为 3 列，较窄（940 窗口约 681 px 内容宽度）为 2 列；状态单元改为弹性紧凑行（图标 + 标签 + 状态文字紧邻显示，最小高度 28 px，8 px 网格间距），最后一项不拉伸；WFP 修复行保持不变；检查项顺序、可访问性与测试断言保留。 |

### 设置页布局补充（后续批次）

- 通用（2 个开关）、启动（3 个开关）与网络（5 个开关）原本各自使用竖向 `column().gap(6)` 逐行排列，现改为紧凑网格：通用 2 等宽列；启动与网络用 `settings_switch_columns(ui.available_width())` 自适应列数（内容宽 ≥ 960 px 为 3 列，窄窗为 2 列），保留全部标签、tooltip、禁用/依赖逻辑与 `SetAutostart`/`SetAutoStartEngine` 绑定。
- 通用与网络字段行改用 `grid_cols(3)` 等宽列对齐，消除右侧大片空白；旧版迁移的 `迁移旧版配置`/`回滚旧版迁移` 操作移入迁移标题/状态行右侧的 `button_group`（`split_row`），不再独占底部一行；页头保存/重载/放弃包入同一 `button_group`。旧版文件/备份文件元数据与“保存后生效。”帮助行保持紧凑单行。
- 新增 `settings_switch_columns` 断点测试与 `settings_layout_groups_switches_and_inlines_migration_action` 源码守卫测试；视觉预览由协调者另行检查。

### 卡片/表面样式刷新（后续批次）

- 集中修改 `design.rs` 的 `group_surface_with`，所有 `group_surface` 调用点（概览/设置/DNS/路由/列表/对话框/外观单层预览等）统一获得新的卡片表面，保持单层结构、`GROUP_PADDING=14`、子项 `gap=10` 与全部 ID/无障碍/行为不变。
- `surface_stroke` 改为浅色 `border.alpha(0.62)`、深色 `border.alpha(0.50)` 的安静 1 px hairline；`group_radius` 改为 `(radius * 1.45).clamp(12.0, 16.0)`（默认 10 px 半径对应约 14.5 px）。
- 新增 `surface_gradient`（`Gradient::linear(180.0, top, bottom)`，保留 `t.surface.a`）：浅色 top/bottom 为 `surface.mix(白, 0.35)` / `surface.mix(background, 0.35)`，深色为 `surface.mix(白, 0.03)` / `surface.mix(background, 0.30)`，随主题表面/背景与半透明面板自适应；`surface_shadow` 为 `theme.shadow.alpha(0.06)`（浅）/`0.22`（深），以单一静态 `shadow(14, 2, ...)` 应用。
- 回归测试：`grouped_surfaces_use_restrained_radii_and_compact_tokens` 更新为 12–16 px 圆角与 `GROUP_PADDING=14`；`grouped_surfaces_have_quiet_hairlines_gradient_and_shadow` 校验浅/深 hairline 透明度、主题派生渐变、单阴影参数与集中式 `group_surface_style` 接线；既有 `pages_avoid_nested_card_widgets_and_shadows` 继续禁止页面 `ui.card()` 与 `.shadow_sm/md/lg()`。未新增依赖，`ui/Cargo.lock` 未改动。

### 可复用布局辅助（`design.rs` / `util.rs`）

- 常量：`FORM_ROW_GAP = 10`、`BUTTON_GROUP_GAP = 8`、`ABOUT_QR_SIZE = 104`、`ABOUT_QR_GAP = 12`、`HEALTH_TUN_THREE_COLUMN_MIN_WIDTH = 900`、`APPEARANCE_MATERIAL_WIDE_MIN_WIDTH = 900`。
- 纯函数：`health_tun_columns`（3 / 2 列）、`appearance_material_columns`（6 / 3 列）、`about_qr_text_width`（限制 URL 文本列宽度）；`util::nat_has_result`（判断 NAT 结果区可见性）。
- 构建器：`form_row`（可换行、底部对齐的表单行）、`button_group`（不拆分的紧凑横向按钮组）、`split_row`（左侧弹性提示 + 右侧按钮组，必要时整组换行）。
- 测试：新增 `responsive_grid_and_form_helpers_cover_wide_and_narrow_widths`、`polished_pages_use_responsive_helpers`、`nat_result_visibility_ignores_idle_empty_snapshot`，UI 单元测试由 72 增至 75。

## 针对性验证

在 `ui/` 目录下使用离线锁定模式执行：

- `cargo fmt --all -- --check`：通过。
- `cargo clippy --workspace --all-targets --locked --offline -- -D warnings`：通过。
- `cargo test -p linkpilot-ui --locked --offline`：通过，75 passed / 0 failed（未重跑完整 104 截图矩阵与资源测量）。
- `cargo build -p linkpilot-ui --release --locked --offline`：通过；`ui/target/release/linkpilot-ui.exe` 为 10,091,520 字节，SHA-256 `B75894AC1E19808B814425546C83AA19036A8AA47C61413C273BC4975128321C`。Go 后端及 `desktop/bin/linkpilot-backend.exe` 未改动。

### 隔离截图检查

使用隔离临时数据目录、不存在的引擎路径、普通窗口与 `WM_CLOSE` 关闭方式，仅截取受影响页面（未触碰真实代理/TUN/路由/网卡/DNS/WFP/防火墙/系统设置）。截图输出目录：

`C:\Users\longqiuyu\AppData\Local\Temp\opencode\cpui-phase5\layout-polish\`

共 18 张：

- light-zh 1280×820 与 940×620：`about`、`routing`、`rulesets`、`nat`、`ai`、`appearance`、`health` 共 14 张。
- 深色/英文抽检 4 张：`routing-dark-en-1280x820.png`、`appearance-dark-en-940x620.png`、`health-dark-zh-1280x820.png`、`about-dark-en-940x620.png`。

检查结论：关于页链接行对齐、二维码右对齐且垂直居中、长 URL 截断不溢出；路由与规则集表单在 1280/940 下保持两行逻辑分组且无孤立大空隙；NAT 空闲时结果区与分隔线已移除；AI 提供商表单三行结构及按钮组在 1280 同行、940 自然换行且按钮组不拆分；外观材质控件在宽窗 6 列两行、窄窗 3 列三行，数值完整可见；健康检查 TUN 预检在 1280 为 3 列、940 为 2 列，单元紧凑且最后一项不拉伸，WFP 修复行未变。940×620 下关于页等较长页面需纵向滚动查看下方内容，无横向裁切。

## 剩余与后续布局项

- 关于页显示的版本 `2.9.0-beta.1` 来自仓库中已存在的 `desktop/bin/linkpilot-backend.exe` 旧构建产物；Go 源码 `desktop/internal/services/updater.go` 的 `CurrentVersion` 已是 `0.1.0`。本批不改 Go 或二进制，待后端重新构建后即可一致（仅记录为历史产物差异）。
- 本轮为隔离无引擎配置下的针对性截图检查；真实引擎数据填充后的路由/规则集/健康/NAT 结果、真实 NAT 检测结果展开、DWM/壁纸合成与本地桌面无障碍/输入法/托盘/多 DPI 仍需本地桌面或隔离测试机验证。
- 其余页面（概览已在前一提交完成，连接/拦截域名/诊断/MTU）本批未改；设置页布局已在后续批次改为紧凑多列网格（见上）；如继续整体优化，可在后续批次按真实数据密度复核表格列宽、空态与窄窗换行。
