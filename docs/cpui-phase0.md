# LinkPilot CPUI 重构 Phase 0 报告

- 分支：`LONGHEIHEI/cpui-refactor`（基于 `main` 的 `542703e`）
- 范围：CPUI 0.4.0 Rust UI 工程、真实 Go 无头后端与 stdio JSONL IPC 垂直切片、PoC 验证矩阵
- 对应工作区说明：[`ui/README.md`](../ui/README.md)
- 日期：2026-12-20

## 摘要

Phase 0 验证了“保留 LinkPilot 的真实 Go 业务服务、去掉 Wails/WebView2 壳、用 CPUI 0.4.0 以纯 CPU 绘制桌面 UI”的可行性：

- Go 侧新增 `desktop/cmd/linkpilot-backend` 与 `desktop/internal/headless`，复用现有 `desktop/internal/services` 服务图，在 stdin/stdout 上提供 11 个 JSON-RPC/JSONL 方法、1 个事件主题、握手/版本校验、超时/取消、并发调用与退出清理。6 个 Go 测试全部通过，`go vet` 与 `gofmt` 干净；未修改 `engine/` 或既有 Wails 入口。
- Rust 侧新增顶层 `ui/` workspace（`linkpilot-ipc`、`linkpilot-ui`、`linkpilot-poc`），`cpui`、`cpui-desktop`、`cpui-icons` 精确锁定为 `=0.4.0`，提交 `ui/Cargo.lock`。`cargo test --workspace` 6/6 通过，release 构建成功。
- `linkpilot-ui` 已实现无边框自定义标题栏、浅/深主题、中/英文切换和四个页面；概要、拦截域名、路由、设置均由真实后端快照驱动。真实 remove/clear 与事件推送由 Go/Rust 集成测试验证。
- PoC 覆盖 DWM Mica/Acrylic/圆角/扩展框架属性、纯 CPU 磨砂面板近似、Markdown/GFM（`pulldown-cmark` 0.13 + CPUI `rich_text`）、QR 生成绘制、托盘原生菜单和 Live2D 最小调研。
- 关键未完成项：**真实中文 IME 组合输入/候选/Enter 提交未完成人工验证**（仅验证了多字节文本进入 CPUI 输入框及 `changed` 计数）；**Wails 对比未在本机实测**（缺少 Node/pnpm/Wails 工具链、`desktop/frontend/dist` 与预构建产物）；**DWM 合成背景只能通过 HRESULT 与窗口样式确认，PrintWindow 无法捕获其视觉效果**。

## 1. 范围、约束与交付物

本阶段遵守的边界：

- 不修改 `engine/` 业务逻辑；`desktop/` 既有 Go 代码仅新增两处目录，不改现有 Wails 入口、服务或前端。
- 保留 Wails 前端源码可编译性（未删除或改写 `desktop/frontend`）。
- 不调用 websearch/webfetch；依赖通过本地工具链/包管理器获取。
- 所有新增代码位于 `LONGHEIHEI/cpui-refactor`，不直接修改 `main`、不 force push、不开 PR。

交付物：

| 路径 | 内容 |
| --- | --- |
| `desktop/cmd/linkpilot-backend/main.go` | Go 无头后端入口；stdout 只写协议帧，日志写 stderr |
| `desktop/internal/headless/` | JSONL 服务器、真实服务接线、协议与集成测试 |
| `ui/Cargo.toml`, `ui/Cargo.lock` | Rust workspace、CPUI 精确版本锁定与锁文件 |
| `ui/crates/linkpilot-ipc/` | 后端发现/启动、JSONL 客户端、类型、错误、mock backend、集成测试 |
| `ui/crates/linkpilot-ui/` | 主 UI 垂直切片（`linkpilot-ui.exe`） |
| `ui/crates/linkpilot-poc/` | 能力验证 PoC（`linkpilot-poc.exe`） |
| `ui/README.md` | 工作区构建/运行、环境变量与 IPC 摘要 |
| `docs/cpui-phase0.md` | 本报告（完整 IPC 设计、实测结果、限制与 Phase 1 建议） |

## 2. 验证环境

| 项目 | 值 |
| --- | --- |
| 操作系统 | Windows 10 IoT Enterprise LTSC 2024，24H2，build 26100.9974 |
| CPU / 内存 | AMD EPYC 9J14 96-Core Processor / 16 GB |
| 显示 | 1920×1080 |
| 会话 | RDP session 2（`WinSta0\Default`，`UserInteractive=True`）；`SetCursorPos` 被拒绝（error 5），`GetForegroundWindow` 返回 0，无法注入鼠标/键盘；`PrintWindow` 可用，`CopyFromScreen` 不可用 |
| 中文输入法 | 已安装 zh-Hans-CN Microsoft Pinyin；`ChsIME`/`ctfmon`/`TextInputHost` 在会话 2 运行 |
| Rust | `rustc 1.100.1` / `cargo 1.100.1`（MSVC BuildTools + Windows 11 SDK） |
| Go | `go1.27.5 windows/amd64`（`desktop/` module 声明 `go 1.26.0`） |
| Node/Wails | 本机无 `node`/`npm`/`pnpm`/`wails`，仓库无预构建 Wails 可执行文件；`desktop/frontend/dist` 不存在 |
| CPUI | `cpui =0.4.0`、`cpui-desktop =0.4.0`、`cpui-icons =0.4.0` |

RDP/非交互会话限制直接影响了 IME、托盘交互和 DWM 视觉验证，相关结论均按“已实测/未实测”分别标注。

## 3. Go 无头后端

### 3.1 架构

- 入口：`desktop/cmd/linkpilot-backend/main.go`。
- 服务接线：`desktop/internal/headless/services.go` 中的 `NewServices()` 构造与 Wails 相同的真实服务对象：
  - `services.NewSettingsService()`
  - `services.NewAdapterService(settings)`
  - `services.NewBlockedDomainService(settings)`
  - `services.NewEngineServiceWithDomainsAndHostPrivilege(...)`
  - `services.NewRoutingRuleService(settings, adapters, noopDesktopHost{})`
  - `services.NewAppearanceService()`
- 没有在 headless 层复制/重写业务规则；所有快照、持久化和事件数据都来自既有服务实现。
- 主循环：`Server.Serve(ctx, stdin, stdout)` 读取 JSONL；每个请求在独立 goroutine 中执行，写响应/事件时通过互斥锁串行化。协议错误、超时、取消、panic 都转换为结构化错误，不会破坏后续帧。
- `main` 在启动时记录 `Settings.StartupError()` 到 stderr，但**不像 Wails 壳那样直接退出**，以允许 UI 通过 `settings.snapshot` 显示精确的启动错误。`system.shutdown` 或 stdin EOF 后 `Serve` 返回，`defer services.Shutdown()` 释放引擎资源，进程退出 0。
- `LINKPILOT_DATA_DIR` 由后端进程继承，直接决定真实服务读取/写入的 profile 目录。

### 3.2 暴露方法

方法白名单见 `Server.SupportedMethods()`（握手响应中按字典序返回）：

| 方法 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `system.handshake` | `{protocol_version, client_name, client_version}` | `{protocol_version, backend_version, go_version, os, arch, pid, started_at, methods, events, config_path}` | 必须是首个成功调用；版本不等于 1 返回 `-32002` |
| `system.ping` | 无/`null` | `{pong: true, timestamp}` | 握手前也允许，用于连通性检查 |
| `system.shutdown` | 无/`null` | `{ok: true}` 后停止 `Serve` | 握手前也允许；取消在途请求并等待处理 |
| `settings.snapshot` | 无/`null` | `{config_path, settings, migration, startup_error?, startup_error_path?}` | 读取真实 `SettingsService` |
| `engine.snapshot` | 无/`null` | `EngineSnapshot` | 依赖本机 LinkPilotCore 服务；不可用时返回 `-32010 engine_unavailable` |
| `adapter.list` | 无/`null` | `{adapters: [...]}` | 始终返回数组（客户端也容忍 `null`） |
| `blockedDomains.list` | 无/`null` | `BlockedDomainSnapshot` | `entries` 含域名、适配器、到期/剩余时间/永久标记 |
| `blockedDomains.remove` | `{adapter, domain}` | `{ok: true}` + 事件 | 调用真实服务；域名大小写/尾点归一等规则由服务处理 |
| `blockedDomains.clear` | 无/`null` | `{ok: true}` + 事件 | 清空真实持久化记录 |
| `routing.snapshot` | 无/`null` | `RoutingSnapshot` | `revision`、`match_order`、`outbounds`、`rules` 等 |
| `appearance.load` | 无/`null` | `{payload}` | `payload` 是服务返回的外观设置 JSON 字符串 |

`engine.snapshot.adapters[]` 在引擎运行中返回每张网卡的运行时摘要：`id` 与 `adapter.list` 的 `name` 对应，`download_bps`/`upload_bps` 为字节/秒，由 `engine.telemetry` 每网卡累计 `bytes_down`/`bytes_up` 按采样窗口计算并沿用概览约 1 s 刷新节奏；`rate_available` 为 `false` 表示尚无有效采样窗口（首次样本、重置/重启或停止快照），为 `true` 且速率为 `0` 表示有效零流量窗口。其余字段包括 `connections`、`bytes_down`、`bytes_up`、`health_state`、`ipv4_health`、`ipv6_health`；停止时 `adapters` 为空数组。

### 3.3 Host 边界

`noopDesktopHost` 实现了 `platform.DesktopHost` 的最小接口：

- 窗口/托盘操作（`Minimise`、`ToggleMaximise`、`HideToTray`、`Show`、`Quit`、`SetWindow*`）为空操作或返回 fallback。
- 文件/目录对话框（`OpenJSONFile`、`SaveJSONFile`、`SaveTextFile`、`OpenDirectory`）返回明确的 “headless backend: ... must be requested from the UI host” 错误。
- Phase 0 因此不暴露路由导入/导出等依赖文件对话框的方法；这些操作在 Phase 1 需要定义 UI host 与后端之间的文件路径约定/RPC。

### 3.4 测试与构建结果

在 `desktop/` 下：

```powershell
go test ./internal/headless -count=1 -timeout 90s
go vet ./internal/headless ./cmd/linkpilot-backend
gofmt -l ./internal/headless ./cmd/linkpilot-backend
go build -o bin\linkpilot-backend.exe ./cmd/linkpilot-backend
```

结果：

- `go test ./internal/headless -count=1 -timeout 90s`：**PASS**（6 个测试；本机实测约 0.8–1.1 s）：
  - `TestHandshakeAndPreHandshakeGuard`
  - `TestRealServiceSnapshots`
  - `TestBlockedDomainsMutationAndEvents`
  - `TestErrorHandlingTimeoutAndCancel`
  - `TestSystemShutdownEndsServe`
  - `TestLineTooLongIsRejectedThenProtocolContinues`
- `go vet`：无输出；`gofmt -l`：无输出。
- `go build -o bin\linkpilot-backend.exe ./cmd/linkpilot-backend`：成功，产物约 12.6 MiB（gitignored，位于 `desktop/bin/`）。
- 既有 Wails 包 `desktop` 的 `go build ./...` 仍会因 `desktop/main.go` 中既有的 `//go:embed all:frontend/dist` 失败，因为本仓库状态没有 `desktop/frontend/dist`。这是 Phase 0 之前就存在的构建前置条件，不是本次新增代码引入；headless 包本身可独立构建与测试，Wails 入口未被修改。

## 4. Rust / CPUI 工程

### 4.1 Workspace 与版本锁定

`ui/Cargo.toml`：

- `cpui = "=0.4.0"`、`cpui-desktop = "=0.4.0"`、`cpui-icons = "=0.4.0"`（`ui/Cargo.lock` 中三者均为 `0.4.0`，`cpui-render` 同为 `0.4.0`）。
- 其他依赖：`serde`/`serde_json`、`pulldown-cmark = "0.13"`、`qrcode = "0.14"`、`windows-sys = "0.59"`。
- `ui/Cargo.lock` 纳入提交；`ui/.gitignore` 仅忽略 `target/` 与 `*.rs.bk`。

### 4.2 Crate / 二进制

| Crate / 二进制 | 作用 |
| --- | --- |
| `linkpilot-ipc` | `BackendConfig`/`discover_backend` 启动后端；`BackendClient` 线程安全 JSONL 客户端；`IpcError`、wire types、typed helpers |
| `linkpilot-mock-backend` | 测试用 mock 后端（`test.echo`、`test.fail`、`test.sleep`、`test.emit`、`test.crash` 等），用于客户端故障注入测试 |
| `linkpilot-ui` (`linkpilot-ui.exe`) | Phase 0 主 UI：无边框标题栏、主题/语言、真实数据页面、IME 测试卡 |
| `linkpilot-poc` (`linkpilot-poc.exe`) | DWM/磨砂/Markdown/QR/Tray/Live2D 调研 PoC |

### 4.3 客户端集成测试

`cargo test --workspace`：**6/6 PASS**（5 个 mock 测试 + 1 个真实 Go 后端测试；若找不到真实后端，真实后端测试会记录 SKIP）：

- `handshake_echo_and_rpc_error`
- `request_timeout_cancels_and_keeps_protocol_alive`
- `events_are_delivered_in_order_with_sequence`
- `backend_crash_surfaces_exit_code_and_stderr_tail`
- `shutdown_sends_protocol_notice_and_terminates_backend`
- `real_backend_vertical_slice`（发现 `desktop/bin/linkpilot-backend.exe` 后执行：握手、settings/blocked/adapter/routing/appearance/engine 快照、真实 `blockedDomains.remove` + `blockedDomains.changed` 事件、非法参数 `-32602`、`blockedDomains.clear` + 事件、`system.ping`）

`cargo build --workspace --release` 成功，产物（约）：`linkpilot-ui.exe` 6.7 MiB、`linkpilot-poc.exe` 5.8 MiB、`linkpilot-mock-backend.exe` 0.29 MiB。

## 5. IPC 协议设计（Protocol Version 1）

### 5.1 传输与帧格式

- 传输：UTF-8、一行一个 JSON 对象的 NDJSON，后端 stdin 接收请求/通知，stdout 返回响应/事件；stderr 仅用于日志，不承载协议。
- 请求：

```json
{"jsonrpc":"2.0","id":1,"method":"settings.snapshot","params":null,"timeout_ms":15000}
```

- 响应：

```json
{"jsonrpc":"2.0","id":1,"result":{...}}
{"jsonrpc":"2.0","id":1,"error":{"code":-32602,"message":"...","data":{"kind":"invalid_params"}}}
```

- `id` 可为数字或字符串；Rust 客户端使用从 1 递增的 `u64`。缺失或 `null` 的 `id` 视为通知，不返回响应（未知通知按 JSON-RPC 2.0 忽略；`$/cancel` 是唯一由后端处理的客户端通知）。
- 单行上限 `MaxRequestBytes = 8 MiB`（含换行分片累积后的整行）。超限行会被读完丢弃，并返回 `{"id":null,"error":{"code":-32600,...,"data":{"kind":"request_too_large"}}}`，随后协议继续可用；不会让超长行破坏下一帧边界。
- 空行忽略；前后空白被裁剪。
- 后端 stdout 在停止前所有帧均带换行并由单一 writer mutex 写入，避免并发交错。

### 5.2 握手与版本

- 握手参数：`protocol_version`（客户端为 `1`）、`client_name`（`linkpilot-ui`）、`client_version`。
- 握手结果包含：`protocol_version`、`backend_version`（`0.1.0-phase0`）、`go_version`、`os`、`arch`、`pid`、`started_at`、`methods`（11 个）、`events`（`["blockedDomains.changed"]`）、`config_path`。
- 握手成功前只允许 `system.handshake`、`system.ping`、`system.shutdown`；其他方法返回 `-32003 handshake_required`。
- 版本不匹配返回 `-32002 protocol_mismatch`，`data` 带 `supported: [1]` 与 `protocol_version: 1`。
- 客户端启动后端后以 5 秒超时执行握手；解码失败或版本不一致会立即杀掉子进程并返回错误。
- 版本策略：不兼容的请求/响应形状变化必须递增 `ProtocolVersion`；仅新增可忽略字段或新方法保持 v1，客户端类型对未知字段宽容并对缺省集合按空处理（Go 的 `nil` slice 编码为 `null` 时 Rust 按空集合反序列化）。

### 5.3 方法与事件清单

- 方法：见 3.2 的 11 个方法。
- 事件主题：`blockedDomains.changed`；`blockedDomains.remove` / `blockedDomains.clear` 成功后，后端在写回成功响应后立即重新读取 `BlockedDomains.List()` 并 `Emit` 完整快照。
- 事件帧格式（通知，无 `id`）：

```json
{"jsonrpc":"2.0","method":"event","params":{
  "topic":"blockedDomains.changed","seq":1,
  "data":{ "entries": [...], "enabled": true, "use_expiry": true },
  "emitted_at":"2026-12-20T...Z"
}}
```

- `seq` 由服务器内原子计数器从 1 单调递增；`emitted_at` 为 UTC RFC3339Nano；`data` 负载与对应 snapshot 类型一致。事件处理在 UI 事件线程中消费，并以 `seq` 记录活动日志。
- 当前顺序保证：成功响应先于该操作触发的事件写出（同一 writer mutex 下，`dispatch` 返回 `after` 回调，响应写入后再执行）。客户端应按主题/`seq` 处理事件，不假设事件与后续调用的跨连接持久性。

### 5.4 错误结构

所有 RPC 错误包含 `code`、`message`、`data.kind`（可选附加字段如 `service`、`supported`）。`data.kind` 是稳定的机器可判别字段，`message` 面向诊断（可能包含底层服务错误文本）。

| code | `data.kind` | 触发场景 |
| --- | --- | --- |
| `-32700` | `parse_error` | 一行不是合法 JSON；`id` 为 `null` |
| `-32600` | `invalid_request` | `jsonrpc != "2.0"` 或缺少 `method` |
| `-32600` | `request_too_large` | 请求行超过 8 MiB；`id` 为 `null`，流继续 |
| `-32601` | `method_not_found` | 未知方法 |
| `-32602` | `invalid_params` | JSON 参数解码失败，或 `blockedDomains.remove` 缺少 `adapter`/`domain` |
| `-32603` | `panic` | handler 发生 panic（被 recover，记录 stderr，返回错误） |
| `-32000` | `timeout` | 服务端请求上下文超过 `timeout_ms`（默认 15 s，上限 120 s） |
| `-32002` | `protocol_mismatch` | 握手 `protocol_version` 不匹配；`data.supported` 给出支持版本 |
| `-32003` | `handshake_required` | 握手成功前调用其他方法 |
| `-32010` | `engine_unavailable` | `engine.snapshot` 无法连接/读取 LinkPilotCore；`data.service="engine"` |
| `-32011` | `service_error` | 真实服务返回错误，附加 `data.service`（`adapters`/`blocked_domains`/`routing`/`appearance`） |
| `-32800` | `canceled` | 收到 `$/cancel` 后请求上下文被取消 |

客户端侧本地错误类型：`BackendNotFound { searched }`、`Io`、`Protocol`、`Rpc`、`Timeout { method, timeout_ms }`、`BackendExited { code, stderr_tail }`、`Closed`。`engine.snapshot` 的 `-32010` 通过 `IpcError::is_engine_unavailable()` 特别识别，不视为连接丢失。

### 5.5 超时、取消与并发

- 每个请求可带 `timeout_ms`；后端默认 15 s、上限 120 s（超过上限截断为 120 s）；客户端本地 timeout 同样限制在 1 ms–120 s，并在写入帧时把实际 `timeout_ms` 发给后端。
- 服务端为每个请求创建 `context.WithTimeout`，以规范化 `id` 为键登记 cancel 函数；handler goroutine 并发执行。
- 收到 `{"method":"$/cancel","params":{"id":N}}` 通知时，服务端调用对应 cancel；目标 handler 的下一次 `ctx.Err()` 检查会得到 `-32800 canceled`。
- 客户端到达本地期限时：先从 pending 表移除该 `id`（因此任何迟到的响应/错误都会被静默忽略），再发送 `$/cancel` 通知，返回本地 `Timeout`。协议连接保持可用，后续请求正常。
- 取消是**合作式**的：handler 必须观察 `ctx` 才能在阻塞调用中途立即退出。现有 `EngineService.Snapshot()` 不接收 `ctx`，因此 `engine.snapshot` 在 Core 探测期间（无 Core 时约 8 秒）不能真正强制中断；客户端超时后会及时返回并丢弃迟到响应，后端 goroutine 在底层调用返回后结束。Phase 1 应为所有长操作补齐上下文传递。
- 并发安全：请求 goroutine 由 `sync.WaitGroup` 跟踪；stdout 写由 mutex 保护；`cancels` 表和 `pending` 表各由 mutex 保护；panic 在请求 goroutine 内 recover 并返回 `-32603`，服务器继续运行。
- 异常/关闭等待：上下文取消时取消全部在途请求并最多等 3 s；`system.shutdown`、EOF 时最多等 5 s；超时只记录日志，不阻塞进程退出。

### 5.6 生命周期与退出清理

- Go 后端：
  - `system.shutdown` 响应先写出（`{"ok":true}`），随后触发 `shutdownCh`，`Serve` 取消所有在途 handler、等待（最多 5 s）并返回 `nil`；`main` 释放 `EngineService` 资源并以 0 退出。
  - stdin EOF 等价于结束服务（取消/等待后返回 `nil` 退出 0）。
  - 收到 `SIGINT`/`SIGTERM` 时由 `signal.NotifyContext` 取消根上下文，`Serve` 返回并在 `main` 中按非取消错误区分退出码；取消场景正常退出 0。
- Rust 客户端：
  - `BackendClient::shutdown()` 幂等：先发送 `system.shutdown` 并最多等 2 s；随后置 `closing`、丢弃 stdin、轮询子进程退出最多 2.5 s；仍未退出则 `kill` + `wait`，最后 join reader 线程。
  - `Drop for Inner` 也会调用同一 `shutdown()`；UI 在 `close_requested()` 与 `Drop for UiApp` 中主动同步调用 `shutdown_backend_sync()`，确保关闭窗口/进程退出不遗留后端。
  - 关闭后端后，后续请求返回 `Closed`。
- 崩溃诊断：stdout EOF 时读取线程先尝试回收子进程（最多 800 ms，必要时 kill），读取 stderr 尾部最多 40 行；所有 pending 请求收到 `IpcError::BackendExited { code, stderr_tail }`，并向 UI 发送最后一个 `BackendEvent::Closed { code, stderr_tail }`。UI 展示退出码与 stderr 尾部，并提供“重新启动后端”。

### 5.7 大文件/大负载约定

- 协议每次请求/事件一行，硬上限 8 MiB；**不通过 JSONL 内嵌大文件**（日志全文、导出包、更新包、背景图等）。
- 约定：大对象在 JSONL 中只传递本机文件路径（以及可选大小/SHA-256 元数据）；文件句柄/对话框由 UI host 负责，后端按路径读取必要时做路径校验和临时文件清理。
- 超过上限的请求会得到 `request_too_large` 而不是截断或断开；Phase 0 尚未暴露任何大数据方法，此约定为 Phase 1 的接口前置约束。

### 5.8 兼容性与安全边界

- 当前信任模型是同一用户会话下的本地子进程 stdio 管道；没有额外认证/授权层。Phase 1 若增加本地 socket/多实例或跨权限调用，需要补充访问控制与输入校验（尤其是路径、URL、导入 JSON）。
- 日志只写 stderr；协议保留 stdout 纯净。错误消息会透传服务错误字符串，UI 显示前按纯文本渲染。
- 调试环境变量（`LINKPILOT_UI_PAGE`、`LINKPILOT_UI_DARK`、`LINKPILOT_UI_LANG`、`LINKPILOT_POC_TAB`、`LINKPILOT_POC_DARK`、`LINKPILOT_IPC_DEBUG`）用于无指针环境截图/排障，应视为调试钩子，正式发布前建议用编译特性或仅在 debug 构建启用。

## 6. 主 UI（`linkpilot-ui`）垂直切片

### 6.1 实现内容

- 主窗口 1180×780（最小 960×640），`Options::decorations(false)`、自定义无边框标题栏：应用徽标、标题、主题切换（浅/深）、语言切换（中/EN）、最小化/最大化/关闭；标题栏可拖动。
- 浅/深主题由 CPUI `Theme` 切换；语言切换覆盖侧栏、页面标题、按钮、空态与错误提示。后端 `settings.language` 可影响初始语言，但用户手动切换后不再被覆盖。
- 侧栏显示真实 `LINKPILOT_DATA_DIR`（未设置时显示“平台默认目录 / platform default”），以及后端连接状态、PID/JSONL、握手耗时。
- 四个页面：
  - **概览**：握手信息（协议版本、方法数、事件数、后端版本、Go 版本、OS/Arch、PID、配置路径、握手耗时、请求延迟）、引擎状态（Core 不可用时展示 `-32010` 警告而非断开）、设置摘要、适配器列表、外观/事件日志等真实数据。
  - **拦截域名**：真实 `blockedDomains.list` 表格（域名、适配器、剩余时间、到期时间、操作），过滤框、显示计数、刷新、单条移除、全部清除确认对话框；写操作经 worker 线程调用真实后端，并由 `blockedDomains.changed` 事件刷新。
  - **路由**：真实 `routing.snapshot` 的 revision、match_order、outbounds（含中文标签）与规则表/无规则空态。
  - **设置与外观**：顶部固定为“中文输入法（IME）最小测试”卡片（输入框、字符数、UTF-8 字节、编辑事件、提交次数、最近一次提交、手工验证记录说明）；其后是 `settings.snapshot` 详情（配置文件路径、模式、端口、语言、TUN、DNS、迁移状态等）、外观载荷及 `appearance.load` 原始 JSON。
- 后端启动/崩溃/请求失败均有可见错误卡片与重试/重启按钮；概览对 `engine.snapshot` 使用 16 s 超时并保持 UI 重绘，不阻塞界面线程。
- 环境变量调试入口与运行方式见 `ui/README.md`（可指定初始页面/主题/语言，便于无指针截图）。

### 6.2 已完成的 UI 验证

在无指针 RDP 会话中，通过环境变量指定页面/语言/主题，用 `PrintWindow` 截图与 UIA 树核对：

- 英文概览亮色、英文概览深色、中文概览：标题栏、侧栏、握手/状态卡、页面布局与主题/语言切换均正常；数据来自真实 Go 后端。
- 英文拦截域名页：真实 fixture 的 3 条记录（`ads.example.com`、`promo.example.org`、`tracker.example.net`，适配器 `Ethernet`）与 3 条计数徽标、剩余时间/到期时间列、移除按钮和“全部清除”确认入口可见。
- 英文路由页：真实 `revision`、`match_order`、outbounds 标签与无规则空态可见。
- 英文/中文设置页：IME 测试卡位于页头之后的第一屏，无需滚动；真实 `settings.snapshot` 字段、配置路径与外观 JSON 可见。
- CPUI 暴露完整 UIA/accessibility 树（区域、按钮、链接、编辑框、表格、行、警报）；但在本会话中多次 `get-app-state`/点击后页面/语言偶发漂移，元素索引存在间歇偏移，`set-value` 读回存在延迟，`press-key` 因后台会话限制被拒绝。因此关键验证不依赖 UIA 点击，真实截图使用本地 `PrintWindow`。
- 真实 `blockedDomains.remove/clear` + 事件刷新已由 Go 与 Rust 集成测试覆盖；UI 中对应按钮、确认对话框与事件处理代码已接线，但本无指针会话未完成鼠标端到端点击验证，需在 Phase 1 交互式环境补测。

## 7. PoC 验证矩阵（`linkpilot-poc`）

PoC 为独立窗口（1120×780，无边框 + `transparent(true)`），标题栏可切换 Backdrop / Markdown / QR / Tray / Live2D 页；亮/暗主题与自定义标题栏复用主 UI 的窗口注册/关闭约束。

### 7.1 DWM backdrop、圆角与透明标题栏

已实现（`ui/crates/linkpilot-poc/src/main.rs`）：

- 通过 `Ui::window_handle()` 取得真实 HWND，调用：
  - `DwmSetWindowAttribute(DWMWA_USE_IMMERSIVE_DARK_MODE = 20)`
  - `DwmSetWindowAttribute(DWMWA_SYSTEMBACKDROP_TYPE = 38)`，可选值 0 Auto / 1 None / 2 Mica / 3 Acrylic / 4 Tabbed
  - `DwmSetWindowAttribute(DWMWA_WINDOW_CORNER_PREFERENCE = 33)`，可选值 0 Default / 1 DoNotRound / 2 Round
  - `DwmExtendFrameIntoClientArea` 与 `MARGINS{-1,-1,-1,-1}`
- 实测（Windows 11 build 26100.9974）：上述四类调用在选中 `DWMSBT_MAINWINDOW (2)`、`DWMWCP_ROUND (2)` 时 HRESULT 均为 `0x00000000 (OK)`；PoC 页面记录并显示每条 HRESULT。
- 关键坑与处理：
  - winit 对 `decorations(false)` 窗口仍保留 `WS_CAPTION` 并用 `WM_NCCALCSIZE` 隐藏原生边框；一旦应用 DWM 属性/扩展框架，DWM 可能在 CPUI 标题栏上绘制原生 caption。因此先清 `WS_CAPTION` 并 `SetWindowPos(... SWP_FRAMECHANGED ...)`，随后每帧调用 `enforce_borderless` 重新清除 winit 在显示/状态变化时恢复的 `WS_CAPTION`。实测样式变化：启动清理 `0x06CF0000 → 0x060F0000`，窗口显示后再次清理 `0x16CF0000 → 0x160F0000`。
  - 覆盖 `App::update` 时必须保留“最后一个窗口关闭即退出”的默认语义，否则关闭窗口后进程仍驻留；主 UI 和 PoC 都在 `update` 末尾检查 `app.windows().is_empty()` 并调用 `app.quit()`。
- 限制：本 RDP 会话中 `PrintWindow` 无法捕获 DWM 合成背景（截图背景显示为白色），只能确认 DWM 属性 HRESULT 与 `GWL_STYLE`；真实 Mica/Acrylic/圆角观感需在本地交互式桌面目视确认。DWM 属性要求 Windows 11 22H2+（build 22621+），旧系统会返回失败 HRESULT 并回退到纯 CPUI 半透明表面。

### 7.2 纯 CPU 磨砂面板近似

- CPUI 0.4.0 没有跨 DWM 背景的 GPU 模糊 pass，PoC 采用：窗口背景 alpha 0、`surface` alpha 0.72–0.78、`muted` alpha 0.50–0.55、`border` alpha 0.60–0.65（亮/暗两套 frosted 主题）；在 `canvas` 中绘制大圆角半透明面板、两块 accent 色模糊感色块、圆形描边、顶部高光线、图标与文字。
- 结果：视觉上形成分层的“磨砂玻璃”卡片近似，文字保持清晰；这是色彩/透明度近似而非真实背景采样模糊。亮/暗两版截图均验证。

### 7.3 Markdown / GFM + CPUI 富文本

- 解析：`pulldown-cmark 0.13`，启用 `ENABLE_TABLES`、`ENABLE_STRIKETHROUGH`、`ENABLE_TASKLISTS`；解析为类型化 `MdBlock`/`MdInline`，再用 CPUI `rich_text` 的 run 样式、`table`、卡片、分隔线、列表组合绘制。
- 截图验证覆盖：H1/H2 标题、段落、粗体/斜体/粗斜体、删除线、行内代码、引用块（多行）、无序/嵌套/有序列表、GFM 任务列表（已勾选/未勾选均以文本标记呈现）、带语言标签的 rust 代码块、GFM 表格（表头 `方法/说明/状态`、若干行含行内代码）、分隔线、链接（可交互样式的 label）。
- 限制：图片不加载，渲染为 `[image: alt → dest]` 文本占位；原始 HTML 块/内联 HTML 以等宽 muted 文本显示而不执行/渲染；表格固定高度 170 px 并可内部滚动；未实现完整 GFM 扩展（如脚注、自动链接等）。原始 Markdown 源码可通过开关对照显示。

### 7.4 QR 生成与绘制

- 使用 `qrcode 0.14` 编码 UTF-8 字节，在 340×340 CPUI `canvas` 上以 `Painter::rect` 逐模块绘制到白色圆角卡片中；输入框实时更新。
- 实测 URL `https://github.com/LONGHEIHEI/LinkPilot`：输入 41 字节，生成 29×29 modules，444 个 dark modules，绘制画布 340×340；截图显示模块清晰、留白与圆角卡片正常。空输入显示警告卡片；编码错误显示 danger 警报。
- 限制：仅验证生成/绘制与显示，未在本会话用实体手机扫描验证可读性；高密度二维码/长文本在 340 px 画布上的模块尺寸与扫描可靠性需在 Phase 1 实测或增加缩放/导出。

### 7.5 托盘（`cpui_desktop::Tray`）

- 主线程 `App::update` 中创建 `Tray::new("com.linkpilot.cpui-poc", &Bitmap)`，图标为运行时生成的 64×64 RGBA 位图；设置 tooltip 与原生菜单：`Show LinkPilot PoC`、`Dark appearance`（带 checked 状态）、分隔符、`Quit`。
- 事件处理已实现：`TrayEvent::Clicked` / `show` 聚焦主窗口；`dark` 切换主题并同步菜单 checked；`quit` 退出应用；Tray 由应用状态持有，Drop 移除图标。
- 实测：页面状态显示 `Tray icon active (com.linkpilot.cpui-poc)`，事件日志记录 `Tray created: com.linkpilot.cpui-poc (native menu registered)`。由于无指针/无法在通知区域交互，**未验证实际右键菜单点击/图标点击**，仅确认创建、原生菜单注册和事件接线代码。

### 7.6 Live2D 最小调研

PoC 的 Live2D 页仅展示调研结论，不嵌入任何运行时：

- 约束：CPUI 纯 CPU 渲染、无 WebView、无 GPU 合成层、无子窗口 API；单 winit HWND。
- 方案对比：
  - **Option A（推荐 Phase 1 spike）**：透明、置顶、跳过任务栏的 CPUI overlay + WebView2 子窗口运行 Cubism Web SDK；需处理父子 HWND 同步移动/缩放、DPI、焦点/IME 路由、模型命中区域点击穿透切换；视觉保真度最高，但有两个合成表面需同步。
  - **Option B**：Cubism Native 或隐藏 WebView2 离屏渲染为 RGBA 帧，再逐帧上传到 CPUI `Bitmap`/canvas；单窗口但与 CPU 上传成本冲突（示例：60 fps × 512² RGBA ≈ 60 MB/s，未计缩放），需节流否则阻塞 UI 线程。
  - **Option C（回退）**：预渲染 sprites/序列帧，用 `Painter` 绘制；成本最低且确定性高，但不是真实时 Live2D（无物理/任意表情），适合静态吉祥物或低功耗模式。
- 结论：Phase 1 先做一个短的 Option A spike（子窗口同步 + 点击穿透 + DPI/IME），若不稳则退回 Option C。

## 8. 中文 IME 最小测试记录

### 8.1 已完成的自动/半自动验证

设置页顶部卡片是真实 CPUI `text_input`，绑定 `response.changed()` 与 `response.submitted()` 计数，并显示字符数（Unicode scalar）、UTF-8 字节数、编辑事件次数、提交次数和最近提交文本。

由于本机为非交互 RDP 会话，按键注入被系统拒绝（`SetCursorPos` error 5、`GetForegroundWindow` 为 0），无法驱动真实组合输入；但通过 Orca computer 的 UIA `set-value` 对编辑框写入中文，并在延迟后读取 UIA 树，记录了以下结果：

| 字段 | 观测值 |
| --- | --- |
| 写入方式 | UIA ValuePattern `set-value`（非键盘输入，不经过 IME 组合） |
| 输入文本 | `中文输入法测试` |
| UIA 树中的编辑值 | `编辑, Value: 中文输入法测试` |
| 字符数 / Chars | `7` |
| UTF-8 字节 / UTF-8 bytes | `21` |
| 编辑事件 / Edit events | `1` |
| 提交次数 / Submits | `0` |
| 最近一次提交 / Last submitted | `—`（未按 Enter） |

结论边界：这证明多字节 UTF-8 中文文本能进入 CPUI 输入控件，`changed` 回调被触发，字符/字节计数正确（7 字符 = 21 UTF-8 字节）；**它不证明真实 IME 组合窗口、候选选择、上屏提交或 Enter 提交可用**。UIA 树在多次调用后偶发编辑元素缺失、`set-value` 立即读回为空（需延迟读取），因此不作为 IME 通过依据。

### 8.2 未完成的人工验证步骤

需在可交互的本地 Windows 桌面（非 RDP 后台会话）执行：

1. 用 `LINKPILOT_BACKEND` 指向 `desktop/bin/linkpilot-backend.exe`，可设 `LINKPILOT_DATA_DIR` 指向测试目录；启动 `ui/target/release/linkpilot-ui.exe`。
2. 进入“设置与外观 / Settings & Appearance”，确认第一屏顶部“中文输入法（IME）最小测试”卡片可见。
3. 切换系统输入法为简体中文 Microsoft Pinyin（或微软五笔/第三方中文 IME）。
4. 点击输入框，键入拼音（例如 `zhongwen` 或 `中文` 对应编码），观察组合下划线/组合串与候选窗是否出现、位置是否跟随输入框。
5. 用数字键/方向键+空格或鼠标选择候选词，观察文本上屏；核对字符数/UTF-8 字节数/编辑事件/提交次数实时变化。
6. 再输入一组中文并按 Enter，核对“提交次数”+1 且“最近一次提交”显示最终文本。
7. 测试 Backspace、Esc 取消组合、长句、标点与中英混合输入；记录异常（候选窗位置、丢字、重复、焦点/主题切换后的行为）。
8. 将结果填入下表（并把截图/日志附到 Phase 1 验证记录）。

### 8.3 人工记录表

| 日期/环境 | 输入法 | 组合串/按键 | 候选词 | 最终文本 | 字符数/UTF-8 字节 | 编辑事件/提交次数 | 结果 | 备注 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 2026-12-20 / RDP 非交互 | N/A（UIA `set-value`） | 无（程序化写入） | 无 | `中文输入法测试` | 7 / 21 | 1 / 0 | 仅文本管道通过，**非真实 IME** | 自动化会话无法注入按键 |
| 待人工填写 | 待填写 | 待填写 | 待填写 | 待填写 | 待填写 | 待填写 | 待验证 | 真实 IME 组合/候选/Enter 提交尚未验证 |

## 9. 性能与资源初测

### 9.1 方法

- 使用 release 构建：`ui/target/release/linkpilot-ui.exe`、`ui/target/release/linkpilot-poc.exe`、`desktop/bin/linkpilot-backend.exe`。
- PowerShell `System.Diagnostics.Stopwatch` 启动计时，每 25 ms 轮询 `Get-Process` 的 `MainWindowHandle` 判断窗口出现；用 `Get-Process` 读取 `WorkingSet64`、`PrivateMemorySize64`、`TotalProcessorTime`、线程数。
- 握手耗时来自 UI 的“握手/Handshake”显示值（后端口到端握手）和首轮汇总记录；关闭耗时用 `PostMessage(WM_CLOSE)` 后 `WaitForExit` 计时；检查 UI 退出后后端是否仍存活。
- 5 秒空闲 CPU 增量在第 1 轮测量；后端进程通过 `Get-CimInstance Win32_Process` 的父子关系发现。
- 测试 fixture 很小（3 条拦截域名、`language=en`、`appearance=fluent-solid`），未做磁盘缓存隔离或大规模数据压力测试。

### 9.2 主 UI（含真实 Go 后端）

| 场景 | 后端启动 (ms) | 窗口出现 (ms) | 握手 (ms) | UI WS / Private (MiB) | UI CPU (s) | 后端 WS / Private (MiB) | 关闭 (ms) | 备注 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| UI 冷启动 #1 | 523 | 527 | 42–45 | 25.82 / 4.60 | 0.1875 | 12.75 / 47.55 | — | 16 线程；后端 13 线程、CPU 0.015625 s；5 s 空闲 CPU 增量 0 s |
| UI 冷启动 #2 | 591 | 595 | — | 29.38 / 4.39 | 0.203 | 12.46 / 47.08 | — | 后端 CPU 0.031 s |
| UI 拦截域名轮 | 623 | 633 | 40 | 28.92 / 7.84 | 0.203 | 12.34 / 47.11 | 32 | UI 16 线程；关闭后后端已退出/无残留 |
| UI 设置轮 | — | 226 | — | 29.59 / 8.31 | 0.109 | 12.76 / 47.84 | — | UI 16 线程；后端 12 线程；关闭后 backend_alive=False |
| UI 暖启动（4 次） | — | 77 / 65 / 83 / 60 | — | 28.7–29.6 / 7.72–8.35 | 0.14–0.203 | 未可靠统计 | 26–34 | 16 线程；暖启动轮后端指标因 CIM 发现时序未取得，未计入 |

说明：

- `WorkingSet64` 和 `PrivateMemorySize64` 不是 PSS；Go 后端出现 WorkingSet 约 12 MiB、Private 约 47 MiB 的差异，是本次 `Get-Process` 观测值，Phase 1 应以 PSS/ETW 并固定采样时点复核，不能直接与 Wails/WebView2 数据横向比较。
- 关闭后检查未发现 `linkpilot-backend` 子进程残留；关闭耗时包含 UI 执行同步 `system.shutdown` 并回收子进程的时间。
- 握手耗时 40–45 ms 与启动时间受 RDP/文件缓存/轮询粒度（25 ms）影响，样本量小，仅作初测。

### 9.3 PoC（无 Go 后端）

| 场景 | 窗口出现 (ms) | WS (MiB) | Private (MiB) | CPU (s) | 线程 | 关闭 (ms) |
| --- | --- | --- | --- | --- | --- | --- |
| PoC 冷启动（2 次） | 206–219 | 28.74–32.41 | 7.64–7.68 | 0.156–0.188 | 14 | — |
| PoC 暖启动（多次） | 36–50 | 28.3–29.6 | 7.3–7.7 | 0.125–0.172 | 14 | 15–20 |

主 UI 观测到 CPUI 进程 WorkingSet 约 25–32 MiB（暖启动约 28–30 MiB），PoC 约 28–32 MiB；未运行 WebView2，主 UI 显式派生的子进程只有 Go 后端。**这些数据仅证明 CPUI 方案可运行且资源量级可测量，不等同于相对 Wails 的优劣结论。**

## 10. 与 Wails 的对比方法与未测原因

### 10.1 本机未测原因

- 本机无 `node`、`npm`、`pnpm`、`wails` CLI，无法构建或生成 Wails 应用。
- 仓库当前没有 `desktop/frontend/dist`（Vite 前端未构建），`desktop/main.go` 的 `//go:embed all:frontend/dist` 导致 `desktop` 包无法编译；仓库内也没有预构建的 Wails 可执行文件。
- 因此本次没有运行真实 Wails 应用，报告中不包含 Wails 的启动/内存/CPU 实测值，也不做“CPUI 更省内存/更快”的结论。

### 10.2 同机对比方法（Phase 1 执行）

1. **准备同等产物**：在具备 Node/pnpm/Wails 的环境中构建 Wails 发布版（真实前端 `pnpm install && pnpm build` 后 `wails build`，或使用 CI 生成的发布二进制）；CPUI 侧使用 `cargo build --release` + Go `-trimpath`/release 构建，固定 `LINKPILOT_DATA_DIR` 为同一测试 fixture。
2. **同条件测量**：同一台物理/虚拟 Windows 机器、同一用户会话（本地交互桌面，避免 RDP 合成差异）、相同分辨率/DPI、关闭无关应用；冷启动前清理文件缓存或统一预热策略；每种场景重复至少 5 次冷启动与 5 次暖启动，报告中位数与最小–最大值。
3. **测量指标**：
   - 启动：`Start-Process` 到主窗口出现（25 ms 轮询 `MainWindowHandle`，并用 UI 内日志/ETW 辅助校准）的时间；后端/Go 初始化与首次真实数据加载完成时间。
   - 资源：UI 进程与整棵进程树的 `WorkingSet64`、`PrivateMemorySize64`，以及 PSS（通过 ETW/专用工具采集；本阶段脚本暂只用 `Get-Process` 两个指标）；递归统计 `msedgewebview2.exe` 子进程数量与资源。
   - CPU：空闲 5 s/30 s `TotalProcessorTime` 增量、首屏交互后的 CPU、关闭/最小化到托盘后的空闲 CPU。
   - 生命周期：关闭到进程树完全消失的耗时、残留进程数、后端/WebView2 崩溃后的恢复表现。
   - 交互基线（可选）：同一 UIA/脚本驱动下的页面切换与首屏完成时间；注意无指针环境下应使用相同脚本或交互式 runner。
4. **对比脚本骨架**：复用本阶段的方法——Start-Process + Stopwatch + 25 ms 窗口轮询 + 递归 `Win32_Process`/`Get-Process` 采样 + 同 fixture；为 Wails 进程树增加 WebView2 子进程遍历并按进程名汇总，UI 侧同样遍历 Go 后端。将原始 CSV/日志与脚本一并归档到 `docs/validation/`。

## 11. 已知限制与遗留项

1. **真实中文 IME 未验证**：只通过 UIA `set-value` 验证了多字节文本输入管道与 `changed` 计数；组合窗、候选词、上屏、Enter 提交、Esc 取消等需按第 8.2 节在交互式桌面人工验证。
2. **Wails 对比未测**：缺少前端构建产物与 Node/Wails 工具链，无法给出同机对比数字；第 10 节给出复现方法。
3. **DWM 视觉效果未捕获**：`PrintWindow` 不能抓取 DWM 合成背景；仅确认属性调用 HRESULT 与 `WS_CAPTION` 清理有效，需本地桌面目视验证 Mica/Acrylic/圆角/透明标题栏并检查最大化/拖动/多显示器/DPI 切换。
4. **托盘交互未验证**：PoC 确认 Tray 创建与原生菜单注册，但未实际点击托盘图标/菜单项。
5. **CPUI UI 只是垂直切片**：只读展示为主；拦截域名页有真实 remove/clear 逻辑与事件刷新，但鼠标端到端点击未在无指针会话完成；路由规则、设置编辑、引擎启停、外观保存、导入/导出、托盘接入主 UI 等尚未迁移，功能对照见 `docs/migration/ui-migration-matrix.md`。
6. **Host 边界限制**：`noopDesktopHost` 使路由导入/导出等文件对话框操作在 headless 后端明确报错，需 Phase 1 设计 host RPC/路径传递。
7. **取消语义限制**：`engine.snapshot` 底层 `EngineService.Snapshot()` 不接收上下文，取消/超时只是客户端放弃并忽略迟到响应，不能强制中断探测；首次无 Core 探测约 8 秒，UI 使用 16 秒超时与进行中动画缓解。
8. **协议范围有限**：仅 11 个方法、1 个事件主题；大文件仅约定路径传递未实现方法；无认证/多用户隔离；`-32800` 为服务自定义码；错误目录和契约需要共享 schema/契约测试约束。
9. **缺少工程化配套**：无安装包/代码签名/自动更新/日志轮转/单实例/崩溃上报/CI；`ui/` 依赖本机 MSVC 工具链；调试环境变量需在发布构建中限制或移除。
10. **既有仓库构建前提**：`desktop` Wails 包仍依赖缺失的 `desktop/frontend/dist`；本次未修改 Wails 前端，也未修复该构建链（超出 Phase 0 范围）。
11. **测量边界**：性能样本量小、使用 RDP 会话与 `Get-Process` 非 PSS 指标；后端 Private 约 47 MiB 的观测值需进一步解释和复核；Fixture 规模很小。

## 12. Phase 1 建议

按优先级建议：

1. **P0 — 关闭验证缺口**
   - 在本地交互式 Windows 桌面完成第 8.2 节真实中文 IME 测试并填写记录表，覆盖微软拼音+至少一种第三方 IME；同时验证 IME 候选窗位置、Esc/Backspace、主题/语言切换后的焦点行为。
   - 在本地桌面目视验证 DWM Mica/Acrylic/圆角/透明标题栏，并测试最大化、拖动、DPI/多显示器、关闭/重启主题同步。
   - 在本机或 CI 环境补齐 Wails 发布版构建，按第 10 节执行同机对比；先测量再决定是否继续替换 Wails。
2. **P0 — 完成 IPC 与后端边界设计**
   - 增加 shared JSON schema 或双端契约测试；为 settings 更新、引擎启停、路由规则 CRUD、外观保存、适配器选择等真实服务补齐方法与事件主题。
   - 为所有长操作（尤其 `engine.snapshot`）建立上下文取消；完善超时后释放和迟到响应处理。
   - 定义 host RPC/路径约定：文件对话框由 UI host 执行后把校验过的路径传给后端，大文件不进入 JSONL；明确临时文件清理、路径越界校验和并发写策略。
   - 安全与可观测性：本地管道访问边界、错误消息脱敏/本地化、日志轮转、握手/方法/事件 schema 版本策略；发布构建关闭调试环境变量。
3. **P1 — 主 UI 正向迁移与体验基线**
   - 按 `docs/migration/ui-migration-matrix.md` 逐页迁移并补齐真实写操作、空态/错误态/加载态、键盘操作与 accessibility（CPUI 树已可见，但需验证读屏/焦点顺序与 UIA 稳定性）。
   - 将 PoC 的 Markdown/GFM、QR、托盘能力按需产品化（托盘生命周期、关闭到托盘、单实例、菜单动作）。
   - 建立并约定性能预算（以下为**建议目标，待同机对比后定稿**）：暖启动窗口 ≤ 200 ms、冷启动 ≤ 1 s、关闭 ≤ 100 ms 且零残留、握手 ≤ 100 ms、UI + 后端空闲 CPU 增量 ≈ 0、UI WorkingSet ≤ 40 MiB 且后端内存异常（约 47 MiB Private）查明原因；持续采集 PSS 与进程树。
4. **P1 — Live2D spike**
   - 做一个短周期 Option A 原型：透明 CPUI overlay + WebView2 子窗口运行 Cubism Web SDK，验证父子窗口同步、DPI、点击穿透/命中区域、焦点/IME 路由及 CPU/GPU 开销；若不稳定退回 Option C 预渲染帧。
5. **P2 — 工程化交付**
   - 打包/安装器/代码签名/自动更新：将 `linkpilot-backend.exe` 与 UI 一起分发并验证相对路径发现/回退；单实例与托盘退出策略；崩溃重启退避。
   - CI：Windows runner 上 Go `test/vet/gofmt`、Rust `fmt/clippy/test`（至少包含真实后端 vertical slice）、release 构建；交互式 runner 上增加 IME/UIA 冒烟与 Wails/CPUI 同机基准脚本，归档原始数据与截图证据。
   - 修复/隔离既有 Wails 前端构建前提（例如 CI 中先生成 `desktop/frontend/dist`），确保迁移期间两套壳都可验证，避免破坏现有发布链路。

## 附录 A：复现命令

```powershell
# 1. Go 无头后端测试与构建（在 desktop/ 下）
go test ./internal/headless -count=1 -timeout 90s
go vet ./internal/headless ./cmd/linkpilot-backend
go build -o bin\linkpilot-backend.exe ./cmd/linkpilot-backend

# 2. Rust workspace 测试与 release 构建（在 ui/ 下）
cargo test --workspace
cargo build --workspace --release

# 3. 运行主 UI（PowerShell）
$env:LINKPILOT_BACKEND = "C:\path\to\LinkPilot\desktop\bin\linkpilot-backend.exe"
$env:LINKPILOT_DATA_DIR = "C:\path\to\profile-or-fixture"
.\ui\target\release\linkpilot-ui.exe

# 4. 运行 PoC（可选初始页/暗色）
$env:LINKPILOT_POC_TAB = "backdrop"   # backdrop | markdown | qr | tray | live2d
$env:LINKPILOT_POC_DARK = "1"         # 可选
.\ui\target\release\linkpilot-poc.exe
```

环境变量与 IPC 快速参考见 `ui/README.md`；本报告为 Phase 0 的最终验证记录。
