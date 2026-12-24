# CPUI 概览页布局

本文件描述现行 `linkpilot-ui` 概览页（`ui/crates/linkpilot-ui/src/pages/overview.rs` 与 `design/tokens.rs`）的布局与交互。概览只负责展示、输入校验和发起既有 IPC 调用；调度保存继续复用引擎/后端的 `engine.saveScheduling` 原子接口，不新增第二套调度语义，也不在 UI 内实现网络行为。`ui/Cargo.lock` 未变化。

## 页面结构

页面内容从上到下为三块单层分组表面（无页头标题、无页面级图标）：

1. **引擎主面板（Hero）**
   - 左侧：引擎状态与运行模式（TUN / 系统代理）、内核连接/管理员/版本等次要信息、启动模式分段控件（TUN 模式 / 系统代理，仅切换草稿）、紧凑横向按钮组（启动 / 停止 / 重启，带图标与短标签，完整名称保留在 tooltip 与无障碍名称中）、策略 / TCP 配置 / IPv4-only 回退元信息。停止按钮先弹出确认对话框。
   - 右侧（宽布局）：上行/下行实时速率（30 px 数值）、页面刷新图标按钮（quiet ghost，保留“刷新 / Refresh” tooltip 与 ARIA）以及最近 120 个采样点的速率曲线；窄布局下状态与刷新按钮同一行，速率与紧凑曲线成一条速率带，再依次排布启动控件与元信息。
   - 引擎不可用时只显示一句短状态“引擎暂不可用。 / Engine unavailable.”与详情入口，不铺原始错误。
2. **快速指标条**
   - 单个全宽扁平轨道内横向排列 5 个指标：今日累计 / Today、本次会话 / Session、活动连接 / Active connections、拦截域名 / Blocked domains、已选网卡 / Selected adapters；数据缺失显示 `—`，各指标以细分隔线分开，不再有独立的流量摘要卡片。
3. **调度与网卡**
   - 标题行左侧为“调度与网卡 / Scheduling & adapters”与说明图标（tooltip：修改策略、网卡勾选或权重后立即保存并应用 / Changes to strategy, adapter selection or weights save and apply immediately），隐藏虚拟网卡时附带隐藏数量提示；右侧同一控制组内依次为“负载均衡策略 / Scheduling strategy”标签、策略下拉框（`round-robin` / `weighted` / `adaptive-throughput` / `latency-first`）与“刷新网卡 / Refresh adapters”按钮；窗口变窄时自动换行，不重叠、不溢出。
   - 网卡列表：每张网卡一行圆角表面，依次为复选框、三行身份信息（名称 + 虚拟/未连接标记；IPv4/IPv6 摘要；类型 · if · metric · 描述，均带完整 tooltip 与截断）、固定 120 px 的两行实时速率列（↑ 上行 / ↓ 下行，等宽数字与上下行语义色；无采样窗口或引擎停止显示 `—`，运行中空闲显示 `0 B/s`，不显示“采样时间”标签）、紧凑权重滑条与权重值。
   - 权重滑条宽度由 `OVERVIEW_SLIDER_TWO_COL_WIDTH = 88.0` / `OVERVIEW_SLIDER_SINGLE_COL_WIDTH = 132.0` 控制（较旧值 120/180 缩小约 27%），保持可拖拽、键盘可调、双语 tooltip 与无障碍可用；940 窄布局下不挤压名称、速率与权重数值。非加权策略、未选网卡或保存中时禁用滑条。
   - 列表之后始终渲染分隔线与状态行：
     - 保存中：spinner + “正在保存并应用… / Saving and applying…”；
     - 刚保存成功：“已生效 / Applied”；
     - 空闲：“修改立即保存并生效 / Changes save and apply immediately”；
     - 失败：复用 `alert_error_action` 显示“调度设置保存失败 / Scheduling save failed”摘要、原始错误详情与“重试 / Retry”按钮。
   - **不再有“保存网卡选择 / 保存调度”按钮、保存图标或底部操作行**；已移除 UI 侧 `OpTag::AdapterSaveSelection` 及其编码/标签分支，IPC 客户端既有方法仅作为兼容/测试表面保留。

## 自动保存与状态机

调度交互由 `ui/crates/linkpilot-ui/src/app/scheduling.rs` 中的 `SchedulingState` 统一驱动：

- 任何策略下拉、网卡复选框或权重滑条修改都会立即提交当前完整快照（mode、strategy、按 id 排序并 clamp 到 1–100 的 adapters）；权重在拖拽释放或键盘改动时提交，拖拽过程中先更新本地草稿与数值显示，让用户立即看到变化。
- 保存请求统一复用 `engine.saveScheduling`：运行中要求 `mode` 与已保存模式一致，由后端原子校验/持久化/回滚；UI 成功后同步本地 `engine`、`settings`、`settings_draft` 与基线并刷新 Engine / Settings / Tray 快照，不弹成功 toast。
- 保存期间禁用策略下拉、刷新网卡、复选框与滑条；重复或与在途快照相同的草稿被忽略，保存期间的新改动合并为单个 pending 快照，待当前请求结束后再提交。
- 失败时回滚网卡勾选/权重与策略显示到最近确认的基线，保留可重试错误；重试重新提交失败或待提交的快照。未连接后端时返回本地化错误（“后端未连接，无法保存调度设置。” / “Backend is not connected; scheduling settings were not saved.”）并同样进入回滚/可重试状态。
- 新编辑会清除旧的错误/“已生效”反馈；来自 `settings.changed`、Engine/Adapters 加载与启停操作的持久化快照只会在空闲且没有本地脏草稿时刷新基线，不覆盖在途保存或用户编辑。

## 响应式、主题与文案

- 1280×820 与 940×620 下均保持 Hero → 快速指标 → 调度与网卡 顺序，无重叠、无不可读截断、无横向溢出；900 px 内容宽断点决定两列/单列控件宽度与滑条 token。
- 浅色/深色主题均使用设计 token 与共享组件（`status_text`、`loading_spinner`、`alert_error_action`、`info_tip`、`form_control_theme` 等）。
- 所有用户可见文案通过 `tr(lang, zh, en)` 提供中英双语；纯图标按钮与滑条保持 tooltip / 无障碍名称。已删除的标签（如“实时速率”“采样时间”“引擎”“启动模式”可见文字等）不再重新引入。

## 验证

- 定向检查：`cargo fmt --manifest-path ui/Cargo.toml --all -- --check`、`cargo clippy --manifest-path ui/Cargo.toml --workspace --all-targets --locked --offline -- -D warnings`、`cargo check --manifest-path ui/Cargo.toml --workspace --locked --offline`。
- 受影响测试：`linkpilot-ui` 的调度状态机、概览布局/源码护栏、设计 token 测试；`linkpilot-ipc` `tests/client.rs` 的 mock 调度保存往返/校验/失败注入/事件测试（其余全量套件与截图矩阵不在每次小改时重复运行）。
- 隔离预览：临时副本改独立 `APP_ID`，用独立临时 profile 与 mock 后端（支持 `LINKPILOT_MOCK_SAVE_SCHEDULING_DELAY_MS`、`LINKPILOT_MOCK_SAVE_SCHEDULING_FAIL` / `FAIL_ONCE`）截取 1280 中英文、940 窄屏、深色、保存中、失败重试、已生效以及加权滑条键盘调整后保存/生效状态；已确认保存按钮与底部操作行消失、每网卡实时速率仍在、滑条紧凑且 940 下不挤压标签/速率/权重、深色与双语正常。不触碰既有预览进程或真实用户数据目录。TUN/真实网卡调度热更新未在实机验证，仅通过 mock 与单元测试覆盖状态机与 IPC 往返。
