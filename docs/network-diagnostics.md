# 网络自检与残留状态修复

LinkPilot 在「系统诊断 → 诊断」提供只读的**网络自检**与保守的**残留状态修复**。自检不修改任何网络、注册表或配置状态；修复只处理当前诊断确认属于 LinkPilot 且已失活（引擎未运行、TUN/代理未活动）的残留 TUN 或系统代理，不会自动执行，也不会触碰其他软件、系统 DNS、Chrome 策略、证书或用户配置。

## 架构与职责

| 层 | 职责 |
| --- | --- |
| `engine/` | `tun.inspect` 只读快照与 `tun.recover` 严格清理（复用现有 `tun.Inspect` / `tun.Recover`、`selectTunCleanupTargets` 与真实 PnP 身份判定，包含 `sing-tun Tunnel` 与旧版 `LinkPilot-Tun`）。 |
| `desktop/internal/services` | `NetworkCheckService` 聚合检查、生成修复计划、执行白名单动作、写入脱敏审计日志；系统代理归属通过共享的 `proxyRestorePlan` 同时供只读检查与现有恢复流程使用。 |
| `desktop/internal/headless` | 注册并严格校验 `network.diagnose` / `network.repair`，返回结构化错误。 |
| `ui/crates/linkpilot-ipc` | wire 类型、参数校验、`network_diagnose` / `network_repair` 客户端方法，以及 mock 后端的 `healthy` / `stale_tun` / `stale_proxy` / `failure` 场景。 |
| `ui/crates/linkpilot-ui` | 诊断页「网络自检」面板、修复确认对话框、结果与刷新后的诊断展示。 |

引擎协议变更（`tun.inspect`、`tun.recover` 的能力声明、错误码与 fixture）同步在 [`protocol/v1/README.md`](../protocol/v1/README.md)、`protocol/v1/manifest.json` 与 `protocol/v1/fixtures/messages.json`。

## 只读自检

### 结果结构

`network.diagnose` 返回 `NetworkDiagnosis`：

- `overall`：`ok` / `warn` / `error`，按 `error > warn > ok` 汇总（`skipped` 不拉高整体级别）。
- `generated_at`（UTC RFC3339）、`duration_ms`、`scope`（`all` / `local` / `connectivity`）、`platform`。
- `checks[]`：每项包含 `id`、`category`、`status`（`ok` / `warn` / `error` / `skipped`）、双语 `title` / `title_en`、`summary` / `summary_en`、`details` / `details_en`（已脱敏）、`repairable`、可选 `repair_action`、可选结构化 `info`、`duration_ms`。
- `repairable` 与 `available_repairs`（按固定执行顺序排列的白名单动作）。

单次诊断总预算 25 秒；每项检查独立超时、独立降级：某个探测失败只把该项标记为 `warn` / `error`，不会让整份报告失败。只读契约要求诊断可重复运行，不启动/停止引擎、不改写注册表或路由。`InspectNetworkRuntime` 只查询已连接的 Core，不会为了读取状态而新建进程。

### 检查项

| id | 类别 | 说明 |
| --- | --- | --- |
| `engine.runtime` | `runtime` | 读取引擎阶段（`running` / `degraded` / `failed` / `stopped` / 切换中）、切换状态、代理是否监听、是否已连接 elevated Core；超时 4 秒。错误或未知状态只影响本项。engine 明确未运行的条件是：没有生命周期切换、没有读取错误、代理未运行，且阶段为 `stopped` 或 `failed`。 |
| `tun.ownership` | `tun` | 通过 `tun.inspect` 获取 LinkPilot 所有的 TUN 适配器、Wintun 设备与活动/持久路由数量、是否包含默认路由；严格沿用清理时的所有权选择（真实 PnP 身份，含旧版 `sing-tun Tunnel` / `LinkPilot-Tun`），其他 VPN/Wintun 适配器不会出现。超时 18 秒。仅当检测到所有权残留且引擎明确未运行时才标记 `error` + `repairable`（`tun.cleanup_stale`）；引擎运行时不提供清理，无法确认引擎已停止时只给 `warn`。非 Windows 返回 `supported:false` 并标记 `skipped`。 |
| `system_proxy.ownership` | `proxy` | 只读 Windows 当前用户 `Internet Settings` 与恢复点，仅返回归一化状态（`enabled`、`endpoint_match`、`marker_exists`、`marker_state`、`marker_matches`、`owned`、`repairable`），**不暴露原始代理服务器地址**。所有权判定与恢复流程共用 `proxyRestorePlan`：端点必须严格匹配 LinkPilot 本地格式 `http=127.0.0.1:<port>;https=127.0.0.1:<port>;socks=127.0.0.1:<port>` 且恢复点与当前值匹配；仅形似但无匹配恢复点时只给 `warn`，不会修复。恢复点状态可能为 `none` / `prepared` / `active` / `restoring` / `corrupt` / `invalid` / `legacy`。仅当代理启用、端点匹配、所有权确认、恢复点存在且引擎明确未运行时标记 `error` + `repairable`（`system_proxy.restore`）；用户或其他软件代理不会被判定为 LinkPilot 所有，也不会被修改。超时 5 秒。 |
| `dns.local_doh` | `dns` | 对照本地 DoH 设置（是否启用、配置端口）与实际监听状态：启用但未运行、禁用却有监听、端口不一致或回环端口探测失败都会按情况标记。明确提示 Chrome/系统 DNS 是否使用本地 DoH 由用户自行配置，不在 LinkPilot 控制范围内。本地 DoH 仅检查，不提供修复动作；超时 5 秒。 |
| `connectivity.loopback` | `connectivity` | 引擎运行且代理监听时探测本地 HTTP/SOCKS5 端口，本地 DoH 监听时探测其端口；引擎未运行且无监听目标时跳过探测但保持 `ok`，不视为故障。超时 6 秒。 |
| `connectivity.system` | `connectivity` | 可选：仅当环境变量 `LINKPILOT_NETWORK_PROBE_TARGET=host:port` 配置为合法地址时运行，做一次短超时 TCP 连接探测；未配置时不出现，探测失败为 `warn`。目标地址不会写入输出。 |

`scope` 取值：

- 省略 / 空 / `all`：运行本地检查与连通性检查（含可选系统探测）。
- `local`：仅 `engine.runtime`、`tun.ownership`、`system_proxy.ownership`、`dns.local_doh`。
- `connectivity`：仅 `connectivity.loopback` 与可选 `connectivity.system`。

## 保守修复

### 白名单与参数

唯一允许的动作 id（按执行顺序）：

1. `tun.cleanup_stale`：清理残留的 LinkPilot TUN 适配器、设备与路由。
2. `system_proxy.restore`：用现有恢复点恢复残留的 LinkPilot 系统代理。

`network.repair` 参数为 `{actions?: string[], confirm?: boolean, dry_run?: boolean}`：

- `actions` 为空时默认全部白名单；每项会 trim，拒绝空字符串、未知动作和重复动作，返回 `invalid_params`。
- 顺序归一到白名单顺序；未传/未知字段与尾随 JSON 由 headless 严格拒绝。
- 非 `dry_run` 必须显式 `confirm=true`，否则返回 `invalid_params`；空动作的 dry-run 仍允许。

### 计划、确认与执行

1. 修复前先基于当前状态重新运行完整诊断，只把 `available_repairs` 中仍成立的动作列入 `planned_actions`；请求但当前不满足安全条件的动作返回 `skipped`，不会执行。
2. `dry_run=true` 只返回计划与 `planned` 结果，不修改系统，也不重新诊断；仍写入审计日志。
3. 真实修复逐项执行，每项超时 30 秒；某个动作为失败时记录错误但继续后续独立的安全动作，随后重新运行完整诊断并返回刷新后的 `diagnosis`。
4. 任何动作失败、修复后重新诊断失败或审计写入失败都会使 `ok=false`，并通过 `error` / `error_en` 与对应 `results[].error` 明确报告；不会静默报告成功。
5. 成功后再次修复具有幂等性：诊断不再给出可修复项，请求的动作全部为 `skipped`，`planned_actions` 为空，`ok=true`。
6. 结果 `NetworkRepairResult` 字段：`ok`、`dry_run`、`confirmed`、`planned_actions`、`results[]`（`id`、双语 `title` / `title_en`、`status` = `planned|skipped|completed|failed`、双语 `message` / `message_en`、脱敏 `error`、`duration_ms`）、`diagnosis`、`audit_logged`、双语 `error` / `error_en`。

### 动作语义与权限

- **`tun.cleanup_stale`**：桌面端通过 `EngineService.RecoverNetworkTun` 获取生命周期锁，拒绝正在退出或引擎/TUN/代理仍活动的状态，随后通过现有提权机制启动/连接管理员 Core（`EnsureElevated`），调用 `tun.recover`，完成后校验 `recovered=true` 且 TUN 不再属于 LinkPilot，最后关闭该提权 Core 会话。引擎端 `tun.recover` 独立再次检查全局 elevation、引擎状态（仅 `stopped` / `failed`）、TUN 会话已停止且代理未运行，然后复用现有严格清理与重试/验证逻辑。若无法提权或清理失败，返回明确失败，刷新后的诊断仍显示残留问题。
- **`system_proxy.restore`**：桌面端在生命周期锁下拒绝活动中的引擎/代理后，复用现有 `restoreSystemProxyDetailed`（恢复日志、损坏恢复点恢复、注册表写回与校验）。恢复流程中的提示性消息（例如用户已自行修改代理或已清理旧恢复点）不视为失败，最终状态以刷新后的诊断为准。用户或其他软件的代理、非 LinkPilot 所有的恢复点不会被修改。
- 不提供任何任意命令、脚本或自定义路径参数；本地 DoH 监听与 Chrome 策略只检查、不修复；不会结束孤儿进程或修改系统 DNS。

### 审计与脱敏

- 每次 `network.repair`（包括 dry-run、失败与部分失败）向数据目录追加一行 `network-repair-audit.jsonl`（权限 `0600`，写入后 `fsync`）。字段：`timestamp`、`dry_run`、`confirmed`、`requested_actions`、`planned_actions`、`results[{id,status,error}]`、`ok`、`diagnosis_overall`。
- 审计写入失败会将结果置为 `ok=false` 并返回错误。
- 诊断详情、错误信息与审计文本均经过 `redactNetworkText`：数据目录替换为 `%LINKPILOT_DATA%`，临时目录替换为 `%TEMP%`，用户主目录路径按日志规则脱敏，URL 中的 userinfo 替换为 `[REDACTED]`，压缩空白并限制在 600 个字符内；不输出用户设置、令牌、私有 DoH URL 或代理服务器原始值。

## 桌面 headless IPC

两个方法加入 `phase1Handlers` 白名单与 `SupportedMethods`，不新增事件。

- `network.diagnose`：参数 `{}` 或 `{scope?: "all"|"local"|"connectivity"}`（空字符串等同 `all`；其他值 `invalid_params`）。返回 `NetworkDiagnosis`。服务未初始化返回 `service_error`，取消/超时沿用现有 context 错误映射。
- `network.repair`：参数见上。参数校验失败（未知字段、尾随 JSON、未知/重复/空动作、未确认即执行）返回 `invalid_params`；成功后总是返回结构化的 `NetworkRepairResult`（即使部分动作失败，`ok=false` 也在结果里），只有参数/服务/取消类错误才走 RPC 错误。
- Rust IPC 客户端：`network_diagnose(Option<&str>)` 在发送前做本地 scope 校验（30 秒超时），`network_repair(&[String], confirm, dry_run)` 复用 `NETWORK_REPAIR_ACTIONS` 白名单校验（120 秒超时）。
- mock 后端通过环境变量 `LINKPILOT_MOCK_NETWORK_SCENARIO=healthy|stale_tun|stale_proxy|failure` 选择场景，默认 `healthy`；成功修复会更新 mock 状态使第二次诊断/修复健康且幂等，dry-run 不改变状态；`failure` 场景保留残留 TUN 并让 `tun.cleanup_stale` 失败、`system_proxy.restore` 完成，以覆盖部分失败与刷新诊断。

## CPUI 界面

- 位于「系统诊断 → 诊断」页的「网络自检 / Network self-check」面板；进入诊断标签页与页头刷新都会触发一次只读诊断，面板内提供「运行自检 / Run self-check」与失败重试。
- 展示整体状态、检查时间（本地化显示，tooltip 为原始时间）、按后端顺序分组的检查项：状态样式与双语标签、标题、摘要、可展开的「检查详情」、耗时，以及需要修复项的「可修复」标记。
- 仅当 `diagnosis.repairable` 为真且存在 `available_repairs` 时显示「修复残留状态 / Repair stale state」。点击后先打开确认对话框（`confirm-network-repair`），列出计划动作与安全范围说明（仅在引擎已停止且状态不活跃时执行；只处理 LinkPilot 所有的 TUN/系统代理；本地 DoH 与 Chrome 策略只检查；结果写入本地审计日志），用户明确确认后才调用 `network.repair`，后端未连接时不会启动修复。
- 修复期间面板与按钮进入忙碌/禁用状态；完成后用返回的 `diagnosis` 刷新面板并列出逐项结果、部分失败提示、审计状态与刷新后的整体状态；后端错误通过重试入口展示。刷新自检会清理旧的修复结果与提示。
- 所有文案双语（`tr(lang, zh, en)`），使用 `design/` 中的对话框主题、按钮组、提示、状态文本与设计令牌；详情收纳在折叠区域，避免长错误直接铺开。布局在 1280×820 与 940×620 下均可折行、不重叠。
- 不会自动修复；不会在概览页重新引入已删除的标签。

## 测试与验证边界

- Go：`desktop/internal/services/network_check_test.go`、`system_proxy_inspect_windows_test.go` 使用注入依赖与临时目录覆盖检查、修复规划、dry-run、幂等、部分失败、审计与脱敏；`desktop/internal/headless/network_handlers_test.go` 覆盖白名单、严格参数与错误映射；`engine/internal/server/tun_inspect_test.go` 覆盖只读异步分类、inspect/recover 守卫与验证顺序。
- Rust：`ui/crates/linkpilot-ipc/tests/client.rs` 与 `validate.rs` 覆盖 healthy/two stale 场景、dry-run、幂等、部分失败与参数校验；`linkpilot-ui` 的 `app/tests.rs`、`pages_tools/tests.rs` 覆盖状态流转、诊断回复/失败、面板与确认对话框源码约束。
- 所有测试只使用 fixture、mock 与临时目录，不触碰真实网卡、路由、Wintun、系统代理、注册表、服务或用户数据目录。
- **未在真机验证**：真实 Windows 上的 TUN 残留检测/清理、真实系统代理恢复、提权 Core 调用、本地 DoH 回环探测与 CPUI 实机布局/交互仅通过单元测试、fixture 与代码审查覆盖；发布后需在隔离的真实环境（停止引擎且存在残留状态、可接受重装的环境）按上面语义验证。开发主机若受 Application Control 限制，测试可编译但无法执行，需在允许执行测试二进制的环境重跑。
