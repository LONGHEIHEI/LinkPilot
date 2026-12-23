# CPUI 仅 MCP 服务（MCP-only）说明

本说明对应 CPUI（`ui/`）与 Go 无头后端（`desktop/internal/headless`）的 MCP-only 变更：CPUI 不再提供内置 AI 助手、模型提供商配置、对话历史、模型发现/连接测试、AI 功能开关及任何 `ai.*` 方法；仅保留本机 Streamable HTTP MCP 服务与写入操作审批队列。

> 该变更时旧 Wails 桌面端保持原样；随后旧 Wails React 前端（`desktop/frontend/src` 等）已在废弃前端清理中移除，仅保留最小 Wails Go 壳、静态占位页面与共享桌面服务（含遗留的 `AIService` 聊天/提供方代码）。

## 页面与导航

- CPUI 侧边栏为 8 项无分组四字菜单（应用概览、活动连接、流量统计、拦截域名、路由管理、域名解析、系统诊断、系统设置）；规则订阅页面从侧边栏隐藏但页面与深链保留。MCP 功能现位于 **系统设置 → MCP 服务 / MCP server** 标签（`SettingsTab::Mcp`，页面 key `mcp`）。
- `LINKPILOT_UI_PAGE` 接受 `mcp`，并接受旧别名 `ai`、`assistant`（以及 `settings`）打开系统设置的 `MCP 服务` 标签；旧 `ai` 路径不再打开任何聊天/提供商界面。
- 设置页不再显示“启用 AI 功能”开关，`AppSettings` 的 CPUI 草稿字段不再包含 `ai_enabled`；系统设置仍包含“常规 / 外观 / 关于与更新 / MCP 服务”四个标签，常规/外观/关于与更新中的设置保持不变。

## 本机 MCP 服务

“MCP 服务”标签的“服务”分组提供：

- 状态（已启用/已停用）、只读徽标与说明提示。
- 服务 URL（`http://127.0.0.1:<port>/mcp`）、访问令牌（仅在本次启用后显示，可选中复制）与连接配置复制按钮（JSON `mcpServers` 格式，含 `Authorization: Bearer <token>`，提示不要发送给模型）。
- 紧凑表单行：监听端口（1024–65535，启用时可编辑）、只读模式复选框，以及完整的启用/停用按钮组。端口在本地预校验，非法值显示内联错误并阻止请求。
- 启用/停用/重新读取会刷新 `mcp.status` 与 `mcp.pending`；错误用可展开详情的通知显示。

MCP 服务本身由现有 Go 服务实现，保持以下边界：

- 只监听 **回环地址**，使用持久 Bearer 令牌鉴权，校验协议、Origin 与 Host；不提供 stdio 桥接或旧 HTTP+SSE 传输。
- 提供完整的只读/只写工具集合、参数校验、脱敏与既有业务服务执行路径；不新增通用命令执行、任意文件读取或任意 URL 抓取。
- 只读模式仅开放查询/诊断类工具；写入操作不会自动执行。
- 启用/停用、令牌生成与轮换、端口关闭、退出清理等行为由现有 MCP 生命周期管理；停用会关闭监听并清除令牌与待审批项。

## 待审批写入队列

“MCP 服务”标签的“待审批写入”分组提供：

- 空态（没有待审批写入）、加载行与可展开详情的错误通知。
- 每个待审批项一行：工具名（等宽字体）、时间（`YYYY-MM-DD HH:MM:SS`，无法解析时显示 `—`）、截断为最多 96 个字符的参数摘要（空白折叠，空参数显示 `{}`；有说明时通过 tooltip 展示），以及可展开的完整参数与说明（可选中复制）。
- **允许**（主按钮）与 **拒绝**（克制的危险样式）按钮，分别调用 `mcp.decide`，随后刷新待审批列表与服务状态。

后端仅为来源为 MCP 的待审批项记录来源/元数据并纳入 `mcp.pending` 稳定排序的非空数组结果；旧 `ai.*` 审批入口在无头后端已移除。

## 协议与后端接口

无头后端暴露并保留以下 JSON-RPC 方法（`desktop/internal/headless`）：

| 方法 | 结果 | 说明 |
| --- | --- | --- |
| `mcp.status` | `{enabled, url, read_only}` | 当前本机 MCP 监听状态 |
| `mcp.enable` | `{status, token}` | 参数 `{port, read_only}`；在回环地址启动并返回新令牌 |
| `mcp.disable` | `null` | 关闭监听、清除令牌并撤销待审批项 |
| `mcp.pending` | `[{id, tool, arguments, description, at}]` | 稳定排序的待审批写入（始终非空数组语义） |
| `mcp.decide` | `null` | 参数 `{id, allow}`；批准或拒绝指定待审批项 |

- 服务层新增 `MCPPendingApproval{ID, Tool, Arguments, Description, At}` 与 `AIService.MCPPending()`，MCP 来源的审批项记录来源 `mcp` 及所需元数据。
- 无头后端的 `ai.*` 处理器与允许方法列表已全部移除（包括 `ai.config`、`ai.saveConfig`、`ai.models`、`ai.snapshot`、`ai.send`、`ai.cancel`、`ai.decide`、`ai.clearHistory`、`ai.testConnection`、`ai.mcpStatus`、`ai.enableMcp`、`ai.disableMcp`）。
- 遗留 `ai_enabled=false` 设置不会阻止 MCP 启用、查询、待审批列表与 `mcp.decide`；MCP 生命周期按自身开关运行。遗留运行时开关测试仍覆盖禁用时关闭 MCP/撤销审批的既有服务行为。
- Rust IPC 已移除所有 `ai.*` 客户端方法/类型，新增 `mcp_status / mcp_enable / mcp_disable / mcp_pending / mcp_decide` 与模型 `MCPStatus`、`MCPConnection`、`MCPPendingApproval`、`MCPPendingSnapshot`（兼容裸数组、`{pending:[...]}` 与 `null`）；mock 后端与集成测试同步更新。

## 安全与验证边界

- 验证仅在隔离临时数据目录、回环地址、mock/fake 与参数校验路径进行；不执行真实 TUN/路由/网卡/DNS/代理/WFP/RDP/服务启停/关机注销等破坏性操作。
- CPUI 源码扫描测试禁止旧 AI 界面与协议字符串重新进入 UI 源文件；模型/格式化辅助测试覆盖 MCP 状态解码、待审批快照解码、参数摘要截断与时间格式。
- Go 验证：`gofmt`、`go vet ./internal/services ./internal/headless`、`go test ./internal/services ./internal/headless`。
- Rust 验证：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked --offline -- -D warnings`、`cargo test --workspace --locked --offline`、`cargo build --workspace --release --locked --offline`。
- 历史阶段截图（MCP 仍为独立页面时）：1280×820 与 940×620 的浅色中文/深色英文共 4 张，以及设置页 2 张；MCP 合并进系统设置标签后的界面未在本次文档同步中重新截图。

## 相关文档

- [CPUI 页面布局对照审计](cpui-parity-audit.md)
- [CPUI 重构 Phase 1](cpui-phase1.md)
- [AI 助手与外部 MCP（旧 Wails 历史说明）](AI_ASSISTANT.md)
- [AI 功能开关（旧 Wails 历史说明）](AI_FEATURE_SWITCH.md)
