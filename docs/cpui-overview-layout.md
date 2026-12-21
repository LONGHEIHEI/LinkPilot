# CPUI 概览页布局重设计

本轮仅调整 `linkpilot-ui` 概览页（`ui/crates/linkpilot-ui/src/pages.rs`、`design.rs`）的排版、分组、层级与响应式布局；不涉及 Go 后端、IPC 协议、依赖（`ui/Cargo.lock` 未改动）、旧 `desktop/frontend` 或真实引擎/代理/TUN/路由/网卡/DNS/WFP/系统设置操作。

## 布局结构

- **顶部全宽引擎主面板（Hero）**：引擎标题与阶段状态、核心连接/管理员/版本元信息；右侧为启动模式选择（TUN / 系统代理）与启动/停止按钮（停止仍先弹出确认对话框）。“启动模式 / Start mode”标签不再堆叠在选择框上方，而是内联在选择框左侧，与选择框、启动/停止按钮处于同一横向控件行并整体垂直居中于左侧标题摘要；窗口变窄时标签与选择框作为一个整体和按钮一起换行，不拆成上下两行。下方突出显示 30 px 半粗等宽数字的实时下载/上传速率（不可用时保留 `—` 与本地化不可用提示，不伪造 0 值），实时状态文字右对齐；再下方为紧凑的会话流量、连接数、策略、TCP 配置、采样时间元信息、IPv4-only 回退提示与可折叠“状态详情”。错误通知、停止确认对话框之后以分隔线隔开快捷指标网格。
- **Hero 快捷指标响应式网格**：内容宽度 ≥ 760 px 为 5 列，≥ 480 px 为 3 列，否则 2 列；保留引擎阶段、运行模式、已选网卡、拦截域名、连接数及本地化标签。
- **下方分区布局**：内容宽度 ≥ 900 px 时，“调度与网卡”独占 Hero 正下方的全宽一行（标题行左侧为“调度与网卡”标题与说明图标，右侧同一行内依次排布负载均衡策略标签、策略下拉框、加权说明与“刷新网卡”按钮，不再把负载均衡策略放到标题行下方；窗口变窄时标题与右侧控件组可换行而不重叠；网卡列表使用 1 px 分隔线和 6 px 上下行距减少纵向膨胀；每张网卡的身份信息收拢为单行：主标题名称在前，小号弱化元信息（类型 / if / metric）、虚拟/未连接标记与描述紧随其后，过长时按描述 → 元信息 → 名称的优先级依次省略号截断，不再把副标题堆叠在主标题下方；“保存调度 / 保存网卡选择”操作行紧随列表之后，不再用 `ui.spacer()` 撑开空白）；其下为“托盘与关闭行为”与“运行环境”并排的两列均衡行。窄窗（< 900 px）时两列收敛为单列，源码顺序保持 引擎主面板 → 调度与网卡 → 托盘 → 运行环境。
- **托盘与运行环境卡片**：托盘标题、状态文字与“关闭到托盘”强调标签在同一可换行标题行；运行环境的 Ping 按钮、延迟与 RPC 计数移入标题行以节省纵向空间，配置路径截断保持 36 字符以适配半宽列。
- **保留的控件与行为**：页头刷新（重新加载引擎/托盘/网卡快照）、启动/停止引擎与确认对话框、启动模式选择、负载均衡策略与加权说明、网卡复选框/权重滑杆（非加权或未选网卡时禁用）、刷新网卡、保存调度、保存网卡选择、托盘状态/错误/行为说明折叠、运行环境字段与 Ping、概览 1 s 轮询与实时速率显示、zh/en 本地化与既有无障碍/交互结构。

### 新增设计常量与辅助函数（`design.rs`）

- 常量：`OVERVIEW_HERO_PADDING = 16`、`OVERVIEW_HERO_GAP = 12`、`OVERVIEW_SPEED_VALUE_SIZE = 30`、`OVERVIEW_STATS_FIVE_COLUMN_MIN_WIDTH = 760`、`OVERVIEW_STATS_THREE_COLUMN_MIN_WIDTH = 480`、`OVERVIEW_SIDE_COLUMNS = 2`。
- 纯函数：`overview_side_columns`、`overview_stat_columns`；保留 `overview_columns`、`overview_adapter_slider_width` 等既有辅助。

## 验证结果

均在 `ui/` 工作树使用 `C:/Users/longqiuyu/.cargo/bin/cargo.exe` 离线锁定模式执行：

- `cargo fmt --manifest-path ui/Cargo.toml --all`：通过。
- `cargo test -p linkpilot-ui -p linkpilot-ipc --locked --offline --manifest-path ui/Cargo.toml`：通过。
  - `linkpilot-ipc` 单元测试：12 passed / 0 failed。
  - `linkpilot-ipc` mock backend 单元测试：0 tests。
  - `linkpilot-ipc` `tests/client.rs`：14 passed / 0 failed。
  - `linkpilot-ui` 单元测试：96 passed / 0 failed（含新增的 `overview_scheduling_header_aligns_policy_and_refresh_on_right`、`overview_adapter_row_keeps_identity_on_one_line` 与更新的 `overview_wires_preserved_controls_and_actions` 等）。
  - Doc-tests：0 tests。
- `cargo build --workspace --release --locked --offline --manifest-path ui/Cargo.toml`：通过（release 构建成功，保留既有未使用项 warning）。
- `git diff --check`：通过，无空白/冲突标记问题。

## 仍需本地桌面核验的视觉状态

- 1280×820 与更窄窗口下 Hero 标题/操作区、实时速率和快捷指标的换行与对齐。
- 深色主题、英文以及自定义壁纸/磨砂外观下的层级与可读性。
- 长网卡列表、长错误信息、长配置路径和“状态详情 / 托盘行为说明”展开后的高度平衡与滚动。
- 真实引擎运行时数据（会话流量、连接数、策略、TCP 配置、采样时间、IPv4-only 回退、状态详情、实时下载/上传速率及 1 s 轮询刷新）与引擎不可用态的通知呈现。
- 托盘已启用/未启用/错误状态、关闭到托盘标签、运行环境 Ping 延迟与 RPC 计数。
- 斜线/高 DPI、输入法与键盘焦点顺序下的启动/停止/保存/刷新/折叠交互。
