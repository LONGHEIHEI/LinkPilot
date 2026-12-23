# CPUI 诊断页最近事件与 `logs.changed` 修复

## 根因

- 诊断页“最近事件”直接记录后端推送的所有 JSON-RPC `event` 通知（本地最多 100 条）。
- 后端事件泵每秒 `stat` 支持日志 `app.log`，只要大小或修改时间变化就推送 `logs.changed`；引擎运行/诊断期间支持日志持续追加，导致事件流被高频 `logs.changed` 淹没。
- `logs.changed` 的旧负载只有 `{exists, size, modified_at}`，不含级别、来源、日志时间或可读摘要，UI 只能显示事件名。

## 后端修复

- `logs.changed` 保留为内部刷新信号（负载字段 `exists`、`size`、`modified_at` 保持不变），事件泵将其合并节流：首次变化立即推送，之后 3 秒窗口内的连续写入合并为一次，携带最新文件状态。
- 新增用户可读事件主题 `logs.entry`：支持日志成功写入 `app.log` 后，由 `SupportLogStore` 观察者发出结构化条目。
- 纯遥测高频记录（`performance.throughput_sample`、`steam_cdn.runtime`、正常状态的 `tun_connectivity.watchdog_check`）不进入 `logs.entry`。
- 相同 `source + event + level`（纯文本日志按 `source + level + message`）在 10 秒窗口内去重；去重表上限 128 条并按窗口清理，避免无限增长。事件转发使用 64 条有界队列，客户端阻塞或消费过慢时丢弃而非阻塞业务日志写入。
- 日志写入与摘要在服务侧统一做路径/密钥脱敏（复用 `sanitizeLogText`），摘要只保留标量字段、最多 6 项、截断到 240 字符，不携带嵌套大对象。

## `logs.entry` 协议（additive）

事件通知外层格式不变：

```json
{
  "jsonrpc": "2.0",
  "method": "event",
  "params": {
    "topic": "logs.entry",
    "seq": 12,
    "emitted_at": "2026-12-23T08:00:00.000000000Z",
    "data": {
      "time": "2026-12-23T08:00:00.000000000Z",
      "level": "info",
      "source": "engine",
      "event": "started",
      "message": "engine.started mode=proxy effective_dns_policy=fakeip"
    }
  }
}
```

字段：

| 字段 | 类型 | 说明 |
| --- | --- | --- |
| `time` | string | 日志记录时间，UTC RFC 3339（纳秒精度） |
| `level` | string | `info` / `warn` / `error` |
| `source` | string | 结构化日志 category，或 `[Component]` 前缀（如 `Core/sing-box`）；无前缀时为 `log` |
| `event` | string? | 结构化事件名（如 `started`、`start_failed`、`stopped`、`result`）；纯文本日志省略或为空 |
| `message` | string | 已脱敏的单行摘要，包含来源事件与关键标量字段 |

`logs.changed` 继续保留，握手事件列表、`EVENT_TOPICS` 与 mock backend 同步新增 `logs.entry`。

## UI 实现

- `app/messages.rs` 在事件入口过滤 `logs.changed`：只调用 `request_logs_refresh()` 刷新支持日志，不写入最近事件列表，因此高频日志写入不会挤占或淹没有意义的事件。
- `logs.entry` 通过 `linkpilot-ipc::LogEntryEvent` 解码为 `EventLogEntry`（`time`/`level`/`source`/`event`/`message`），缺失字段回退到 `log`/事件名/`emitted_at`；其它有意义主题（`engine.status`、`diagnostics.progress`/`result`、`updater.progress`、`settings.changed`、`routing.changed` 等）由 `notification_event_entry` 归一化，保留级别推断、摘要与完整详情。
- 最近事件列表仍以 100 条为上限（`MAX_RECENT_EVENTS`），按每页 20 条（`RECENT_EVENTS_PAGE_SIZE`）分页，复用共享 `page_bounds` 与 `ui.pagination`；只渲染当前页，不一次渲染全部保留行。页脚显示范围/总数与页码，新事件到达时保持当前页不跳页，清空列表与后端重置都会把页码归零。
- 每行保留级别标签、来源本地化名称、事件名、本地时间、可选中消息、tooltip 与无障碍名称；中英文文案齐全，沿用单层分组表面，不新增嵌套卡片。
- mock backend 支持 `LINKPILOT_MOCK_AUTO_EVENTS=1` 在握手后发送混合 `logs.entry`、业务事件与内部 `logs.changed` 的隔离预览事件流。
- 回归测试覆盖 `page_bounds`、`logs.entry` 映射与回退、通知级别/摘要/tooltip/aria、`logs.changed` 过滤且仍触发日志刷新、100 条上限、后端重置清空事件与页码，以及诊断页分页渲染源码守卫。
