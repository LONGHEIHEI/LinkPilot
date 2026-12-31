# 应用内更新管理（阶段 2）

本文说明 LinkPilot 应用内更新管理增强：更新前健康检查与显式跳过、可恢复的失败处理/配置回滚、HTTP Range 断点续传、有界更新历史、更新前配置备份与恢复，以及对应的无头 IPC、Rust `linkpilot-ipc` 类型/客户端/模拟后端和 CPUI「关于与更新」页面集成。

实现遵循“单一事实来源”：网络请求、签名/摘要校验、健康探测、断点状态、备份/恢复与失败归因全部在 `desktop/internal/services` 的更新服务中完成；`desktop/internal/headless` 只做参数校验、IPC 映射与事件转发；`ui/crates/linkpilot-ipc` 只保存 wire 类型、客户端校验、mock 与调用封装；`ui/crates/linkpilot-ui` 只负责展示、确认对话框与发起调用，不在 UI 或 backend 中复制第二套更新/校验/恢复语义。

## 范围与入口

- 正常产品入口是 CPUI「系统设置 → 关于与更新」标签（`tr(lang, "关于与更新", "About & Updates")`）及后端 `updater.*` 方法。阶段 2 新增 8 个 headless 方法，合并 v0.1.23 插件方法后为 **111**（v0.1.25 合并 3 个路由分析工具后总计 **114**），事件主题仍为 **11** 个（未新增主题）。
- 更新安装流程通过 `updater.launchInstaller`（Go 服务 `UpdaterService.InstallAndQuit`）发起：先创建配置备份、写 pending 日志与 `installing` 历史，再启动更新助手并走应用正常退出清理流程。
- 更新助手是内部实现，不是独立 CLI：`desktop/internal/services/updater_windows.go` 的 `launchInstallerAfterExitForEdition` 把当前已签名的 desktop 二进制复制到安装包所在的 `LinkPilotUpdate-*` 临时目录内，命名为 `linkpilot-update-helper-<token>.exe`，以 `--run-update <installerPath> <parentPID> <token>` 启动（token 为 32 位十六进制字符串）；`desktop/cmd/linkpilot-backend/main.go` 与 `desktop/native_helpers.go` 将该标志分发给 `services.RunUpdateHelper(args[1:])`。助手要求恰好 3 个参数：安装包路径、父进程 PID、32 位十六进制 nonce。仓库没有独立的 `linkpilot-updater` 命令行工具，健康检查、历史、备份、partials、恢复状态等管理能力均仅经 IPC / 服务 API 暴露。

## 数据布局与限制

所有更新状态都在 `<dataDir>/updates/` 下（`dataDir` 为 `LINKPILOT_DATA_DIR` 或用户数据目录；测试用临时目录）：

| 相对路径 | 作用 |
| --- | --- |
| `updates/history.json` | 有界更新历史（最多 50 条，4 MiB 上限） |
| `updates/pending.json` | 安装事务日志（更新助手/启动恢复用，成功或失败解决后删除） |
| `updates/recovery.json` | 最近一次失败/回滚/需手动重启的恢复通知 |
| `updates/backups/<id>/manifest.json` + `files/<name>` | 更新前配置备份（最多保留 5 份） |
| `updates/partials/<tag>/package.part` + `meta.json` | 按版本标签保存的断点续传数据（最多 4 份，最长保留 7 天） |

常量集中在 `desktop/internal/services/update_store.go` 与 `update_paths.go`：历史 50 条、备份 5 份、partials 4 份 / 7 天、同一目标版本失败暂停阈值 3 次、错误摘要最长 320 字符、状态文件最大 4 MiB、单备份文件最大 4 MiB、单份备份总大小 16 MiB。

**路径与写入安全：**

- 所有相对路径先经 `validateUpdateRelPath` 校验：拒绝空路径、绝对路径、`..`/`.` 组件、NUL、`:<>|"?*` 等字符，组件必须匹配 `^[A-Za-z0-9][A-Za-z0-9._-]{0,95}$`；解析时逐级确认仍在数据目录内且不是符号链接/重解析点（Windows 上检查 reparse point，非 Windows 使用 `os.Lstat` 规则）。
- 状态 JSON 使用同目录临时文件（`O_CREATE|O_EXCL|O_WRONLY`，`0600`）+ `Sync` + `Rename` 原子提交；目录以 `0700` 创建；读取有大小上限（`maxUpdateStateFileSize` 或 partial meta 的 64 KiB）。
- 状态 JSON 解码使用 `DisallowUnknownFields` 并校验没有尾随 JSON；损坏的历史/pending/recovery 状态会被隔离为同目录的 `<name>.corrupt-<unixnano>`（或移除不可隔离路径），不阻塞后续写入与读取。
- 下载完成后的安装包复制到系统临时目录下独占创建的 `LinkPilotUpdate-*/` 中（`O_EXCL`），安装成功后由助手删除。

## 更新前健康检查

`updater.healthCheck` 映射到 `UpdaterService.CheckHealth(ctx, release)`（`desktop/internal/services/update_health.go`）：

- 传入显式 `release` 时先按当前 edition 校验（版本/文件名/SHA-256/官方镜像地址等），无效输入作为 IPC 错误返回；不传 `release` 时先用当前渠道的 `Check()` 解析最新版本元数据，解析失败返回结构化结果 `ok=false` 和可读 `message`（不抛 IPC 错误）。
- 仅探测通过校验的官方安装包镜像地址；请求带 `User-Agent: LinkPilot-Updater`、`Accept: application/octet-stream`、`Accept-Encoding: identity`，使用同一个默认 **5 秒**超时上下文并发探测所有镜像（测试可注入 `healthCheck` 与超时）。
- 每个镜像先发 `HEAD`；若状态为 `400/403/405/501` 或 HEAD 未得到状态，则回退 `GET` 并带 `Range: bytes=0-0`。`200`、`206` 和 `3xx` 视为可达；其他状态或传输错误记为失败（`error` 为脱敏摘要，超时显示“请求超时”，取消显示“请求已取消”，不回显完整 URL/查询串/凭据）。
- 返回 `UpdateHealthCheckResult`：`ok`（任一镜像可达）、`checked_at`、`release_tag`、`endpoints`（每项含 `label`、`kind=installer`、`ok`、`status`、`latency_ms`、`error`）和 `message`。所有镜像失败仍是 `ok=false` 的结构化成功响应，便于 UI 提供“重试检查”或“仍要下载（跳过检查）”。
- 下载入口 `DownloadWithOptions` 默认先执行同一健康检查；不健康时以错误返回并记录 `stage=network_check` 的失败历史与恢复通知（`action=retry_network`，可重试），`updater.progress` 状态为 `network_check_failed`。调用方可通过 `skip_health_check: true` 显式跳过检查（UI 的“仍要下载（跳过检查）”按钮），也可用 `restart: true` 丢弃该版本已有断点后从头下载。
- **不硬阻断**：健康检查失败或历史失败次数达到上限都不会禁止下载/启动已下载到本地的安装包。`InstallAndQuit` 不执行任何网络健康检查；本地已有且通过校验的安装包在离线时仍可安装。协议文档与界面均保持“检查可选、显式覆盖”的语义。

## 可续传下载（HTTP Range）

下载实现位于 `desktop/internal/services/update_resume.go` 与 `updater.go`：

- 每个目标版本标签在 `updates/partials/<tag>/` 保存 `package.part` 与 `meta.json`。meta（schema 1）字段：`schema_version`、`tag_name`、`installer_name`、`installer_size`、`installer_digest`、`bytes`、`prefix_sha256`、`updated_at`。
- 恢复前校验 meta schema/标签/安装包名/大小/预期摘要与 `bytes` 范围；确认 `package.part` 是常规文件且大小等于 `bytes`、非链接；重新读取并计算前缀 SHA-256，必须等于 `prefix_sha256`。若 `bytes == installer_size`，完整文件摘要必须等于预期 SHA-256。任何不匹配或孤立的 `package.part` / 损坏 meta 都会丢弃该 partial，从头开始。
- 续传时发送 `Range: bytes=<offset>-`。`206 Partial Content` 必须带合法 `Content-Range`：单位 `bytes`、起始等于当前 offset、结束等于 `installer_size-1`、总长度等于预期安装包大小；有 `Content-Length` 时必须等于剩余字节数。服务端忽略 Range 返回 `200` 时若已有 offset，则删除 partial 并在同一次响应上从头写入（仅重启一次）。`416` 或非法 `206` 在不是已重启状态时删除 partial 并重试一次从头下载；第二次仍异常则失败。`200` 的 `Content-Length` 若存在且不等于安装包大小直接失败；写入超过预期大小按大小校验失败处理。
- 下载写入使用空闲超时（沿用 `installerIdleTimeout`，每次写入重置）并在整个镜像尝试外层再有超时；多镜像按顺序回退（CNB 优先、GitHub 回退，均来自签名 manifest 校验后的地址）。
- 写入中断/取消时尽量 `Sync` 并保存已写字节与新的 `prefix_sha256`；能保存则保留 partial，否则清理。取消（IPC context 取消）记录 `canceled` 历史与进度，不写恢复通知；网络/镜像失败且保留了 `0 < bytes < installer_size` 的 partial 时记录 `action=resume_available`、`retryable=true` 的恢复通知，并保留断点供重试。完整性/安全失败（最终 SHA-256 不匹配或 Authenticode 验证失败）会删除 partial 并记录 `action=download_rejected`，`retryable=false`。
- 校验通过后把 partial 复制到 `LinkPilotUpdate-*` 临时目录中的最终安装包并删除 partial；提交复制失败保留 partial（`action=resume_available`）。下载完成结果 `UpdateDownloadResult` 为 `{path, resumed, from_partial, size, sha256}`：`resumed` 表示本次实际用 Range 续传，`from_partial` 表示开始即从断点恢复；完整复用已有 partial 时两者均为真，仅新下载完成 `resumed/from_partial` 可省略。
- `updater.partials` 返回 `{entries: [{tag_name, installer_name, bytes, total, updated_at}], max_entries: 4}`；列出前会清理超过 7 天、meta/文件缺失或无效、非白名单目录名以及超出 4 份的旧条目，按 `updated_at` 倒序保留最新 4 份（当前活动下载标签不被清理；下载开始前也会清理其他旧断点）。列表校验不重算完整前缀哈希，真正恢复时由 `loadPartialState` 重算。
- `updater.progress` 与更新中的 `UpdateProgress` 扩展字段：`stage`（如 `starting`、`network_check`、`downloading`、`verifying`、`ready`、`install`）、`resumed`、`from_partial`、`retryable`，原有 `state/downloaded/total/message` 保留。headless 事件轮询的 `updater.progress` 去重键包含这些新字段，状态变化会推送事件。
- 新下载开始时会清除旧的 `recovery.json` 通知；随后若失败再写入新的恢复状态。

## 失败恢复与配置回滚

`desktop/internal/services/update_recovery.go` 负责 pending 日志、恢复通知、成功/重启失败记录和启动恢复：

- **安装前**：`InstallAndQuit` 先创建允许列表配置备份（见下节）。备份写入失败则更新在启动安装器前失败（不写 pending、不退出应用）。成功后清除旧恢复通知，写入 `updates/pending.json`（含历史 ID、起止版本、安装包绝对路径/名称/大小/SHA-256、备份 ID、尝试次数）与 `history.json` 中 `outcome=installing`、`stage=install` 的记录；若 pending 或历史写入失败则清理 pending 并失败返回。
- **启动助手**：应用校验安装包路径与 Authenticode，复制自身为带随机 nonce 的助手二进制并启动 `--run-update`。助手先打开父进程同步句柄、以仅共享读方式打开并锁定安装包（阻止写入/删除）、再次验证 Authenticode，然后原子写入 `ready-<token>`（内容 `ready`）。应用在最多 60 秒内等待 ready 文件；收到 `ready` 后才返回成功并调用生命周期回调退出（停止引擎、恢复系统网络）；助手提前退出、写入失败或超时则应用返回错误、杀死助手并走启动失败恢复。助手随后最多等待父进程退出 **180 秒**，以 `runas` 提权并传入 `/S` 静默运行安装器，等待退出码必须为 0，然后释放锁文件并尝试删除缓存安装包（删除失败只记录 `update-result.log`，不视为安装失败）。
- **安装失败/中断（安装器退出码非 0、超时、ready 后异常）**：助手调用 `resolveFailedUpdateAt`：按备份（若存在）两阶段校验并恢复允许列表配置；恢复成功记为 `outcome=rolled_back`、`action=restored_backup`，无备份或无需恢复为 `failed/no_backup`，恢复失败为 `failed/restore_failed`；更新历史（`finished_at`、`error_summary`、`recovery_action`、`retryable`、`attempt`、`duration_ms`），写入 `recovery.json` 并清理 `pending.json`。ready 后失败会弹出错误消息并保留安装包路径与日志位置；ready 前失败把错误文本写入 ready 文件，由应用侧按启动失败处理。助手 `update-result.log` 记录时间戳步骤。
- **启动失败（launch 阶段）**：`InstallAndQuit` 解析为 failed/rolled_back 并恢复配置、必要时重新加载内存设置、清理 pending、写进度 `failed`/`stage=launch`，不退出应用。
- **成功**：安装器退出 0 后，助手在重新启动应用前清理 `pending.json`；随后按 edition 从注册的安装位置查找 `linkpilot-ui.exe`（CPUI）或 `linkpilot.exe`（Wails）启动。重启成功后把历史标记为 `succeeded/complete`、`recovery_action=relaunched`，清除 pending 与 recovery。重启失败不自动回滚已完成的安装，记录 `failed/relaunch`、`action=manual_relaunch`、`retryable=false` 与“更新已安装，但自动重启失败，请手动启动 LinkPilot”的恢复通知，并清理 pending。
- **启动恢复**：headless `NewServicesWithEdition` 与旧 Wails `desktop/main.go` 在提供服务前调用 `RecoverPendingUpdate()`。若存在 pending（上次进程在安装事务中被中断），记录 `stage=install_interrupted` 的失败、恢复备份（若可用）、在 `rolled_back/restored_backup` 时从磁盘重新加载设置、清理 pending，不自动再次启动安装器，避免重启循环；`recovery.json` 保留供界面展示。
- **尝试次数与暂停自动重试**：`failedUpdateAttemptsAt` 统计历史中 `to_version` 与目标版本匹配（规范化 `v` 前缀/语义版本比较、忽略大小写标签）且 `outcome` 为 `failed` 或 `rolled_back` 的条目数；新尝试 `attempt = count + 1`。`attempt < 3` 时 `retryable=true`；`attempt >= 3` 时 `blocked=true` 且错误/恢复消息附加“已多次失败，请手动处理/手动下载安装包”的说明。这是元数据与 UI 提示，不会形成后台自动重试循环，也不硬锁下载或本地安装器；`canceled` 不计入失败次数。清空历史后计数从 0 重新开始，但已有 `recovery.json` 不会被 `clearHistory` 删除（下一次下载/安装会刷新/清除该通知）。

## 有界更新历史

`desktop/internal/services/update_history.go`：

- `updates/history.json`（schema 1）最多保留 50 条，按 `started_at` 降序、其次 `finished_at` 降序、再按 `id` 降序排序；读取时按 `id` 去重并丢弃不合法条目（空 ID/超长 ID、未知 outcome、空 `to_version`、零 `started_at` 等）。写入前重新规范化并确保总大小不超过 4 MiB。
- outcome 仅允许 `succeeded`、`failed`、`installing`、`rolled_back`、`canceled`。安装流程记录 `installing` → `succeeded/failed/rolled_back`；下载失败/取消记录 `download` 操作条目；**成功下载本身不写历史**，直到用户发起安装才由安装事务写入并最终解析。中断的 `installing` 会在下次启动由 `RecoverPendingUpdate` 解析。
- 条目字段：`id`、`operation`（`download`/`install`）、`from_version`、`to_version`、`started_at`、`finished_at`、`stage`、`outcome`、`error_summary`、`duration_ms`、`installer_name`、`installer_size`、`installer_sha256`、`backup_id`、`resumed`、`retryable`、`recovery_action`、`attempt`。
- 持久化的错误摘要/阶段/恢复动作/安装包名经过脱敏：把数据目录、用户主目录、临时目录前缀（含反斜杠转义形式）替换为 `<data>`/`<home>`/`<temp>`，折叠控制字符与空白，移除 token、password、secret、authorization 等赋值以及 URL 查询中的 token/key/signature 等参数、`Bearer` 凭据，最长 320 字符（`stage`/`recovery_action` 最长 64，安装包名最长 128）。SHA-256 只保留合法 64 位十六进制小写形式，非法 `backup_id` 清空。
- 损坏的历史文件在读取时隔离并从空快照恢复（`History()` 返回空列表而不是永久报错）；写入路径也会先隔离损坏文件再重建。
- `updater.history` 返回 `{entries, max_entries: 50}`；`updater.clearHistory` 删除历史文件并返回空快照（同时重置失败尝试计数基数）。

## 更新前配置备份

`desktop/internal/services/update_backup.go`：

- **允许列表**严格限定为 6 个 LinkPilot 配置文件：`settings.json`、`appearance.json`、`blocked_domains.json`、`hotspot.dat`、`local_doh_chrome_policy.json`、`mtu-originals.json`。不包含 `ai/`、令牌/密钥目录或任何其他用户文件。
- 创建（`InstallAndQuit` 启动安装器前自动调用）：逐文件检查在数据目录内、非链接/重解析点、常规文件、大小在 `(0, 4 MiB]` 且总大小不超过 16 MiB；`.json` 必须能被解析为合法 JSON；缺失、不可读、损坏或超限的文件跳过，不使整体备份失败。没有任何可用文件时不创建备份。备份目录名为 `backup-<UTC timestamp>-<8 hex>`，匹配 `^backup-[A-Za-z0-9][A-Za-z0-9._-]{0,88}$`（总长 8–96）；写入 `files/<name>`（原子写、`0600`）与 `manifest.json`（版本、ID、时间、起止版本、每文件大小/SHA-256/修改时间）；任一写入失败回滚删除新备份目录。成功后裁剪为最多 5 份（按创建时间保留最新，损坏/不完整备份不在有效列表中且不会被裁剪删除）。
- 列出（`updater.backups`）：校验备份目录名、manifest schema/ID/时间、文件列表非空且不重复、全部在允许列表内、单文件 `(0, 4 MiB]`、总大小 ≤16 MiB、SHA-256 格式合法；按 `created_at`/ID 倒序返回 `{entries: [{id, created_at, from_version, to_version, file_count, total_size, files}], max_entries: 5}`。损坏或不完整的备份留在磁盘但不出现在列表中、不可用于恢复。
- 恢复（`updater.restoreBackup {id}`）：先完整校验 ID 与 manifest；第一阶段读取并校验备份中每个文件（大小、SHA-256、内容可用性）之后才准备写入；第二阶段检查每个当前目标路径（不存在视为可新建；存在则必须非链接/常规文件且不超过 4 MiB）并保存当前内容作为回滚副本，随后逐文件原子写入；任一写入失败时逆序回滚已写文件（原本不存在的删除，原本存在的写回旧内容）并返回错误。返回 `{backup_id, restored_files, restored_settings}`；若恢复了 `settings.json`，服务调用 `SettingsService.ReloadFromDisk()`，headless handler 在响应后发出 `settings.changed` 事件，UI 随即重新读取设置。只恢复备份中实际包含的文件，不会删除未备份的配置。
- 删除（`updater.deleteBackup {id}`）：校验 ID 后幂等删除 `updates/backups/<id>`（不存在视为成功），返回 `{ok: true}`。UI 对清空历史、恢复、删除备份都使用确认对话框。

## Headless IPC（8 个新方法；当前总计 114 方法 / 11 主题）

白名单与 handler 位于 `desktop/internal/headless/{handlers.go,server.go}`；handshake 公告全部方法，`PHASE1_METHODS` 在 Rust 侧同步为 114 项。

| 方法 | 参数 | 结果 | 说明 |
| --- | --- | --- | --- |
| `updater.healthCheck` | `{release?}` | `UpdateHealthCheckResult` | 不传 release 时先解析当前渠道元数据；镜像不可达为 `ok=false` 结构化结果；非法 release/取消返回错误 |
| `updater.download` | `{release, skip_health_check?, restart?}` | `{path, resumed?, from_partial?, size, sha256?}` | 默认先健康检查；`skip_health_check` 显式跳过；`restart` 丢弃该版本已有 partial；失败时写入历史/恢复通知并返回 service 错误 |
| `updater.history` | `{}` | `{entries, max_entries: 50}` | 损坏文件隔离后返回空快照 |
| `updater.clearHistory` | `{}` | `{entries: [], max_entries: 50}` | 删除历史文件并重置失败计数 |
| `updater.backups` | `{}` | `{entries, max_entries: 5}` | 仅列出校验通过的有效备份 |
| `updater.restoreBackup` | `{id}` | `{backup_id, restored_files, restored_settings}` | 两阶段校验 + 回滚；恢复设置时发 `settings.changed` |
| `updater.deleteBackup` | `{id}` | `{ok: true}` | 幂等删除有效 ID 对应目录 |
| `updater.partials` | `{}` | `{entries, max_entries: 4}` | 清理过期/损坏/超额断点后返回摘要 |
| `updater.recoveryStatus` | `{}` | `{present, state}` | 返回最近一次恢复通知（无则 `present=false`，`state` 为零值） |

既有 `updater.check`、`updater.download`、`updater.launchInstaller`、`updater.progress` 保持兼容，其中 `updater.progress` 新增 `stage/resumed/from_partial/retryable` 字段。`updater.restoreBackup`/`deleteBackup` 对空 ID 或超过 128 字节的 ID 返回 `-32602 invalid_params`，随后服务层再按备份 ID 正则校验；`updater.download` 要求非空 `release.tag_name`；`updater.launchInstaller` 拒绝空路径、NUL 或超过 4096 字节路径。错误经既有 `serviceError` 脱敏并带 `service=updater` 上下文。

### Rust `linkpilot-ipc`

- `types.rs` 新增/扩展 wire 类型：`UpdateDownloadOptions`、`UpdateDownloadResult`、`UpdateHealthEndpoint`、`UpdateHealthCheckResult`、`UpdateHistoryEntry`、`UpdateHistorySnapshot`、`UpdateBackupSummary`、`UpdateBackupSnapshot`、`UpdateRestoreResult`、`UpdatePartialSummary`、`UpdatePartialSnapshot`、`UpdateRecoveryState`、`UpdateRecoverySnapshot`、`UpdateProgress` 的 `stage/resumed/from_partial/retryable`。`PHASE1_METHODS` 包含全部 114 个方法（含 8 个新 `updater.*` 与 3 个 `routing.*` 分析工具）；事件主题常量保持 11 个。
- `validate.rs` 提供 `validate_update_backup_id`（镜像 Go 正则，总长上限 96 字节）与 `validate_update_release_tag`（trim 后非空、≤128 字节，拒绝控制字符、空白、`/`、`\`、`:`、NUL），错误均映射为 `IpcError::Validation`。
- `client/system.rs` 保留 `updater_check`、`updater_download(release) -> Result<String>`、`updater_progress`、`updater_launch_installer`，新增 `updater_download_with_options(release, &UpdateDownloadOptions) -> Result<UpdateDownloadResult>`、`updater_health_check(Option<&Value>)`、`updater_history`、`updater_clear_history`、`updater_backups`、`updater_restore_backup(id)`、`updater_delete_backup(id)`、`updater_partials`、`updater_recovery_status`。下载/健康检查超时 30–120 秒，其余即时方法使用默认超时；旧 `updater_download` 通过新客户端方法调用并返回 `result.path`，保持向后兼容。
- mock 后端（`bin/linkpilot-mock-backend.rs`）支持全部新方法：`updater.healthCheck` 返回确定性的 `ok=true` 单镜像结果，`updater.download` 返回确定性下载结果（含 `resumed=false, from_partial=false, size=1024` 与固定 SHA-256），历史/备份/partials 返回空快照，恢复状态为 `{present:false, state:{}}`；备份 ID 与标签校验与真实客户端一致，handshake 公告包含 8 个新方法。

### CPUI「关于与更新」页面

`ui/crates/linkpilot-ui/src/pages_prefs/about.rs`、`models.rs`、`app/{backend,config,state,operations,messages,runtime}.rs`：

- 状态：新增更新历史/备份/partials/恢复状态本地模型；`LoadKind::UpdateHistory/UpdateBackups/UpdatePartials/UpdateRecovery` 在进入「关于与更新」标签时懒加载，也由「刷新状态」触发。`OpTag` 新增 `UpdaterHealthCheck{release}`、`UpdaterDownload{release, skip_health_check}`（UI 固定 `restart: false`）、`UpdaterClearHistory`、`UpdaterRestoreBackup{id}`、`UpdaterDeleteBackup{id}`；共享 `UpdateBackupPending` 保存待确认的恢复/删除备份 ID。
- 用户可用操作（全部通过 `tr(lang, zh, en)` 双语与设计令牌）：检查更新健康（失败后显示“重试检查”）、在健康检查失败或已有更新错误时显示“仍要下载（跳过检查）”、正常下载/安装、本地安装器运行按钮始终可用且不查网络（本地安装器不会被健康检查失败或 blocked 元数据阻止）、刷新更新状态与缓存断点、在确认对话框中清空历史/恢复备份/删除备份，以及原有安装确认对话框。原有 `AboutAction` 与 `confirm-updater-install` 流程保留并扩展了 `HealthCheck`/`DownloadOverride`/`RefreshUpdateStatus`/`RequestClearHistory`/`RequestRestoreBackup`/`RequestDeleteBackup`。
- 展示：进度区显示 `state`、`stage` 以及续传/可重试标记；可续传断点列表显示版本、文件名与已下载/总大小；恢复通知显示失败阶段、消息、可重试/已暂停自动重试状态与尝试次数；历史列表显示 outcome（`succeeded/failed/installing/rolled_back/canceled`，以对应色调标签）、版本、阶段、耗时、脱敏摘要、恢复动作/尝试次数；备份列表显示 ID、时间、版本、文件数/总大小与文件列表，可恢复/删除。恢复成功提示恢复的文件数，恢复设置后重新加载设置快照；历史为空或失败时保留空态/加载态，不铺原始技术错误。
- 源扫描测试（`pages_prefs/tests.rs`、`app/tests.rs`）锁定页面/操作接线与双语文案、确认对话框 ID、`skip_health_check: true` 覆盖调用和已删除文案约束。

## 测试与验证范围

定向测试（均为临时目录、`httptest`/注入 fake，不访问真实外网、不运行真实安装器/不修改系统）：

- Go 服务：`desktop/internal/services/update_management_test.go` 覆盖健康探测（HEAD/GET 回退、失败、超时、显式跳过）、Range 续传（有效 206、200/非法 206/416 重启、断点保留/清理、partials 裁剪）、历史（上限/排序/去重/损坏隔离/脱敏/清除/尝试次数与 blocked）、备份（允许列表跳过、创建/列表/恢复/回滚/删除/裁剪/路径与大小校验）、恢复（pending/resolve/relaunch/成功/启动恢复）；`updater_test.go`、`updater_edition_test.go`、`updater_windows_test.go` 覆盖原有下载校验/超时/edition 差异/`InstallAndQuit` 生命周期回调/助手参数与失败路径。
- Go headless：`desktop/internal/headless/updater_management_test.go` 覆盖 8 个新方法、参数校验、事件、恢复设置后的 `settings.changed`、启动恢复与 114 方法白名单（含 3 个路由工具方法），`phase1_test.go` 验证 handshake/协议方法/主题。
- Rust：`ui/crates/linkpilot-ipc/tests/client.rs` 覆盖新类型/客户端方法/校验/模拟后端轮转；`ui/crates/linkpilot-ui` 测试覆盖新状态/操作/页面与源扫描。命令示例：

```powershell
# desktop/
gofmt -l cmd internal
go vet ./internal/headless ./internal/services/...
go test ./internal/services -run 'TestUpdate|TestInstallAndQuit|TestRunUpdateHelper|TestUpdater' -count=1
go test ./internal/headless -run 'TestUpdater|TestPhase1' -count=1
go build ./...

# ui/
cargo fmt --all -- --check
cargo test -p linkpilot-ipc -p linkpilot-ui --offline
```

**未实机验证 / 已知边界：** 当前验证在云端 RDP 主机上进行，遵守安全约束未执行真实安装、提权重启、系统网络/TUN 改动或真实用户数据目录写入。真实 Windows 安装器静默安装/退出码、更新助手 `runas` 提权与父进程等待/重启、Authenticode 校验真实签名安装包、真实 CNB/GitHub 镜像 Range 行为与断点续传、真实网络健康检查、恢复配置后真实设置热加载以及 CPUI 页面真实数据填充视觉/交互均未实机验证，需在隔离测试机/本机桌面补验。`cargo clippy` 可能因本机工具链未安装 `cargo-clippy` 而无法运行，不属于代码验证通过项。

## 相关文件

- 服务：`desktop/internal/services/{updater.go,updater_windows.go,update_store.go,update_health.go,update_resume.go,update_history.go,update_backup.go,update_recovery.go,update_paths.go,update_paths_windows.go,update_paths_other.go}`
- 无头后端：`desktop/internal/headless/{handlers.go,server.go,events.go,services.go}`、`desktop/internal/headless/{updater_management_test.go,phase1_test.go}`
- 启动恢复/助手分发：`desktop/internal/headless/services.go`、`desktop/main.go`、`desktop/native_helpers.go`、`desktop/cmd/linkpilot-backend/main.go`
- Rust IPC：`ui/crates/linkpilot-ipc/src/{types.rs,validate.rs,client/system.rs,client/mod.rs,lib.rs,bin/linkpilot-mock-backend.rs}`、`ui/crates/linkpilot-ipc/tests/client.rs`
- CPUI：`ui/crates/linkpilot-ui/src/{models.rs,pages_prefs/about.rs,pages_prefs/tests.rs,app/{backend.rs,config.rs,state.rs,operations.rs,messages.rs,runtime.rs,tests.rs}}`
- 相关文档：[发布版本与更新渠道](RELEASE_VERSIONING.md)、[重命名与兼容边界](rename-linkpilot.md)、[UI 说明](../ui/README.md)
