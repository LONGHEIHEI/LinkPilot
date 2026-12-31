# 分流配置分析与规则测试

分流管理页新增「配置分析与规则测试 / Configuration analysis & rule testing」只读折叠面板，同时提供 3 个无头 IPC 方法：`routing.analyze`、`routing.simulate` 与 `routing.diff`。三者复用引擎侧同一套分流规则规范化、匹配顺序排序、规则集加载与测试匹配实现（`routing.testMatch` 的 canonical 路径），不会写入设置、保存草稿、应用配置或访问网络。

- 服务实现：`desktop/internal/services/routing_tools.go`（复用 `routing_test_match.go`、`singbox_rules.go` 的排序/匹配辅助）。
- 无头后端：`desktop/internal/headless/handlers.go`、`server.go` 白名单（方法总数 111 → 114）。
- Rust IPC：`ui/crates/linkpilot-ipc` 的 wire 类型、校验、客户端方法与 mock backend。
- CPUI：`ui/crates/linkpilot-ui` 的 `app/routing_tools.rs`、`util/routing_tools.rs` 与 `pages_parity/routing_tools.rs`。

## 草稿与已保存配置

`routing.analyze` 与 `routing.simulate` 接受可选 `config`，`routing.diff` 接受可选 `before` 和必填 `after`：

```json
{
  "rules": [
    {"id": "r1", "disabled": false, "priority": 0, "match_type": "domain", "value": "example.com", "outbound": "direct"}
  ],
  "match_order": ["process", "domain", "ip"],
  "default_outbound": "aggregation",
  "rule_sets": []
}
```

- `config` / `before` 省略或所有字段均为 `null` 时使用已保存设置，结果标记 `config_source: "saved"`（diff 为 `before_source` / `after_source`）。
- 字段按名称独立回退：提供的字段用草稿值，未提供的字段（或 `null`）回退已保存设置；只要任一字段被提供，结果就标记 `"draft"`。传空数组表示该字段为空，而不是回退已保存值。
- `rules[].id` 仅用于 diff 配对：最长 128 字节，不能包含控制字符或重复，可省略。`id` 不参与规则匹配语义。
- 这些接口是只读的：不触发 `routing.save`、不写规则集文件、不改变引擎运行状态。规则集仍按现有 `rule_set_directory` 规则从磁盘只读加载，并在结果中区分 active 与未参与评估的原因。

## 校验与上限

| 项 | 规则 |
| --- | --- |
| 规则数量 | 最多 2000 条（`RoutingToolsMaxRules`） |
| 冲突详情 | 最多存储 500 条（`RoutingToolsMaxConflicts`）；计数仍继续扫描，`conflicts_truncated` 标记截断 |
| 规则集重叠描述符 | 每个规则集最多读取 500 个单字段保守描述符（`RoutingToolsMaxRuleSetDescriptors`） |
| diff 规则变更 / 移动条目 | 各最多 500 条；`rules_truncated` / `moved_truncated` 标记截断 |
| diff 新增/解决冲突详情 | 最多各 100 条；计数保持完整，`conflicts.truncated` 标记截断 |
| diff 规则 id | ≤ 128 字节、无控制字符、不可重复 |

- 所有输入在服务层严格校验：`match_order` 必须包含 `process` / `domain` / `ip` 且不重复；`default_outbound` 与 `rules[].outbound` 复用既有出站校验；规则复用 `normalizeRule`；规则集复用 `validateRuleSets`。
- 草稿规则无效、参数缺失或越界返回 `RoutingToolsInputError`，无头 handler 映射为 `-32602` / `invalid_params`，错误信息面向用户可读中文；其余错误走普通 `serviceError(..., "routing")`。
- 桌面 UI 侧在发送请求前做一致校验（空输入、端口范围、进程/URL 规则等），并把本地错误本地化显示。

## `routing.analyze`

请求：`{"config": <可选 RoutingConfigInput>}`。

响应核心字段（完整 JSON 标签见 `RoutingAnalyzeResult`）：

- `config_source`、`match_order`、`default_outbound`。
- `rules[]`：按 canonical 评估顺序排序后的规则（`index` 从 1 开始、`rule`、`priority`、`evaluated`、`conflict_ids`）。禁用规则保留在列表中但 `evaluated: false`。
- `rule_sets[]`：活动规则集（`status: "active"`、`evaluated: true`、`evaluation_order`）以及未参与匹配的规则集（`status` 为既有原因，如 `disabled` / 文件缺失等）。
- `conflicts[]`、`conflict_counts`（`total` / `error_count` / `warning_count` / `info_count` / 各类型计数）、`conflicts_truncated`。

冲突是保守静态扫描，只对 canonical 排序后的启用规则与活动规则集进行：

| `kind` | `severity` / `code` | 触发条件 |
| --- | --- | --- |
| `duplicate` | `warning` / `duplicate_same_outbound`；`error` / `duplicate_different_outbound` | 两条启用规则规范化后的 `(match_type, value)` 相同 |
| `shadowed` | `error` / `shadowed_by_earlier` | 同 `match_type` 且相同出站不同规则中，较前规则完全包含较后规则 |
| `overlap` | `warning` / `overlap_different_outbound` 或 `info` / `redundant_same_outbound` | 同 `match_type` 且可重叠但非包含关系（进程精确相等、域名后缀关系、IP CIDR 重叠） |
| `rule_set_overlap` | `warning` / `rule_set_shadowed` | 两个出站不同的活动规则集存在保守的单字段 `domain` / `domain_suffix` / `ip_cidr` 描述符重叠（高优先级规则集遮蔽低优先级） |

- 每个冲突带稳定 `id`（`c-<16位十六进制>`）、`resolution` 建议（如 `remove_duplicate`、`remove_or_reorder`、`reorder_or_narrow`、`merge_or_remove`、`rule_set_shadowed` 对应 `reorder_or_remove` 等）、涉及规则序号/内容与出站；规则集冲突带 rule-set id/名称/优先级及 entry 描述符。
- 不支持复杂条件/嵌套规则集展开；仅声明保守重叠，不把无法证明的重叠当作冲突。

## `routing.simulate`

请求：`{"config": <可选 RoutingConfigInput>, "input": {"domain": "...", "ip": "...", "process_name": "...", "port": 443}}`。

- `input` 复用 `RoutingTestMatchInput`：`domain` 字段额外接受 `http(s)://` URL（拒绝其他 scheme、凭据、缺少主机名、超长/控制字符）；URL 的 host 提取为域名，或字面量 IP 写入 IP；URL 端口与显式 `port` 冲突时报错。
- `process_name` 接受进程名或路径，路径取最后一段可执行文件名，拒绝目录结尾路径/控制字符/超长。
- 端口为 1–65535 整数；IP 为合法单个地址；本地校验与 Rust 客户端校验保持一致。
- 响应在 `RoutingTestMatchResult` 字段（`matched`、`matched_by`、`outbound`、`default_outbound`、`match_order`、`rule_index`、`rule_set_id/name`、entry 信息、`reason_code`、未参与规则集原因等）基础上增加：
  - `config_source`（`saved` / `draft`）
  - `normalized_input`（规范化后的 `domain` / `ip` / `process_name` / `port`）
  - `steps[]`：按实际评估顺序列出每个活动规则集和候选规则的步骤，`sequence` 从 1 开始，`kind` 为 `rule_set` / `rule` / `default`，`outcome` 为 `matched` / `no_match` / `blocked_by_higher_rule_set` / `carved_out_by_manual_rule` / `blocked_by_earlier_rule` / `default`，并标明阻塞者或命中者（规则序号、规则集 id/名称、entry 等）。`steps` 用于解释为何某条规则未生效或被手动规则 carve-out。
- 模拟与 `routing.testMatch` 使用同一 `prepareRoutingMatch` / `candidateMatchesTestInput` / `candidateBlockerIndex` / `ruleSetBlockerIndex` / `manualCarveOutIndexForRuleSet` 语义，不另写近似匹配逻辑。

## `routing.diff`

请求：`{"before": <可选 RoutingDiffConfigInput>, "after": <必填 RoutingDiffConfigInput>}`。

- 两端都先走与 analyze/simulate 相同的 resolve + canonical 排序与规范化；`before` 省略时与已保存配置比较，`after` 必填（缺失或 `null` 返回 `invalid_params`）。
- 规则配对：先按 `rules[].id` 精确配对；剩余规则按规范化 identity 桶（`match_type` + `value`）按顺序配对。配对结果用于识别 `added` / `removed` / `modified`。
- `rules[]` 列出变更（`status` 为 `added` / `removed` / `modified`，带 `before` / `after` / `before_index` / `after_index` / `id`）；`modified` 的 `changes` 来自 `match_type` / `value` / `outbound` / `disabled`（priority 参与排序归类，但不在字段级 changes 中）。
- 顺序变化：对共同规则按 before 顺序取 after 位置的最长递增子序列（LIS），不在任一最大有序链上的共同规则计入 `moved[]` 与 `moved_count`；`reordered` 为 `moved_count > 0`，`moved_truncated` 表示详情超出 500 条。
- 顶层摘要：`before` / `after`（规则总数、启用/禁用数、规则集数、`match_order`、`default_outbound`）、`added_count` / `removed_count` / `modified_count`、`rules_truncated`、`match_order_changed`、`default_outbound_changed`。
- 冲突变化：对前后配置分别执行同一冲突扫描，按稳定冲突 `id` 求差集，返回 `conflicts.before` / `after` 计数、`new_count` / `resolved_count` 以及截断到 100 条的 `new_conflicts` / `resolved_conflicts`；`truncated` 同时标记任一扫描截断或详情截断。

## CPUI 面板与 Rust IPC

- `linkpilot-ipc` 提供 `BackendClient::routing_analyze(Option<&RoutingConfigInput>)`、`routing_simulate(Option<&RoutingConfigInput>, domain, ip, process_name, Option<u16>)`、`routing_diff(Option<&RoutingDiffConfigInput>, &RoutingDiffConfigInput)`，JSON 形状与服务端一致（`simulate` 为 `{"config": 可选, "input": {...}}`），发送前执行客户端校验并返回 `IpcError::Validation`/`Protocol`；`linkpilot-mock-backend` 支持这三个方法用于离线/UI 预览。
- Routing 页面在现有手动规则与「测试匹配」对话框上方增加折叠只读面板：草稿加载/变更/校验状态/匹配顺序变化后防抖（分析/差异 380 ms，模拟 300 ms）刷新；草稿处于校验中、校验失败或值为空时阻止工具请求并显示本地化提示；模拟输入变化使旧请求失效并按 generation/request 序号丢弃过期响应。
- 面板包含：冲突与优先级（规则/规则集状态、确定性顺序、冲突计数/截断提示、冲突表与建议）、与已保存配置的差异（摘要、规则变更表、移动/顺序与匹配顺序/默认出站变化、冲突增减）、规则模拟（域名/URL、IP、进程名/路径、端口输入；规范化输入、命中结果、完整步骤表、未参与规则集原因）。所有加载/空/错误状态与双语（zh/en）文案齐备。
- `routing.testMatch` 行为保持不变：仍只评估已保存配置并可返回完整命中解释；新工具支持草稿但不隐式保存或应用。

## 测试与验证范围

- Go：`desktop/internal/services/routing_tools_test.go` 覆盖 analyze/simulate/diff 的草稿回退、规范化/校验错误、冲突类型/顺序/截断、URL/进程输入、步骤解释、diff 配对/移动/冲突增量与上限；`desktop/internal/headless/routing_tools_test.go` 覆盖 3 个新方法和 `invalid_params` 映射；`routing_test_match` 既有测试保持通过。
- Rust IPC：`ui/crates/linkpilot-ipc` 的 wire 校验单元测试与 `tests/client.rs` 中 round-trip/校验/mock 测试。
- UI：`util/tests.rs`（模拟字段解析与本地化错误、标签映射）、`app/tests.rs`（默认/重置、阻塞草稿、输入失效、done handler 校验与解码错误、草稿配置/基线快照、OpTag）、`pages_parity/tests.rs`（面板顺序与关键标记源码守卫）。
- 限制：规则集重叠仅为保守单字段近似；不展开复杂嵌套规则集；diff 字段级变更不含 `priority`；UI 面板渲染仅通过单元/源码守卫与编译验证，未在真实桌面会话中做可视化截图或实机操作验证；未在云端 RDP 主机上操作真实 TUN/网络/DNS/设置。
