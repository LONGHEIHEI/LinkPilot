# 插件平台与开发集成规范（v1）

LinkPilot 的插件平台把扩展能力限制在**独立进程 + 显式声明 + 宿主校验**的边界内。插件以独立可执行文件运行，只通过标准输入/输出上的 JSONL（每行一个 JSON-RPC 2.0 消息）与宿主通信；插件不能直接调用 LinkPilot 内核、修改路由、启动 TUN 或绕过 IPC 写入设置。所有跨边界输出都由宿主按规范解析、校验并决定是否采用。

本文档对应实现：`desktop/internal/plugins`（平台核心；`repository.go` / `repository_store.go` 为插件仓库索引格式、URL/签名策略、缓存与下载校验）、`desktop/internal/services/plugin_service.go`、`desktop/internal/services/plugin_config.go`、`desktop/internal/services/plugin_managed_block.go` 与 `plugin_config_formats.go`（`config.files` 托管块与格式合并/冲突）、`desktop/internal/services/plugin_gitconfig.go`（Git 托管块接入）、`desktop/internal/services/plugin_url_rewrite.go`（`url.rewrites` 链接重写接入）、`desktop/internal/services/plugin_repository.go` / `plugin_repository_install.go` / `plugin_uninstall.go`（仓库目录、仓库安装/升级与卸载配置恢复）、`desktop/internal/headless/plugin_handlers.go`（headless JSONL IPC）、`desktop/cmd/linkpilot-plugins`（命令行产品入口）、`desktop/cmd/plugin-repo-build`（官方仓库包与索引构建工具）、`ui/crates/linkpilot-ipc` 与 `ui/crates/linkpilot-ui`（Rust IPC 客户端与 CPUI 插件管理页）、`plugins/sdk/go`（Go 插件 SDK）、`plugins/sdk/rust`（Rust 插件 SDK）、`plugins/docker-registry-rules` 与 `plugins/examples/rust-routing-rules`（参考/示例插件）以及 `plugins/github-download`、`plugins/git-clone`、`plugins/npm-registry`、`plugins/pkg-mirrors`（内置功能插件）。协议独立文档见 [`protocol/plugins/v1/README.md`](../protocol/plugins/v1/README.md)。

## 1. 当前交付范围与已知边界

v1 交付并验证了以下路径：

- 严格插件包与 `plugin.json` 清单校验、包摘要、可选 Ed25519 签名与信任库。
- 静态插件仓库格式 v1：内置官方仓库与用户添加的第三方仓库、索引缓存/条件请求/离线回退、目录合并优先级（官方优先、其后按添加顺序）、一键安装/升级与带配置恢复的卸载（见第 12 节）。
- 插件生命周期管理：发现、安装/升级、启用、停用、配置（含运行中重启与回滚）、卸载、幂等语义、日志、私有存储。
- 独立进程运行时：JSONL JSON-RPC、超时、消息大小上限、协议违规隔离、崩溃隔离与重启预算、干净退出。
- 最小权限模型：插件默认只能被创建和调用，显式权限为 `storage`（插件私有存储）与 `config_files`（声明 `config.files` 钩子时必需）；插件不能自行指定或直接写入用户文件，也没有网络或系统调用代理权限。
- 三个声明式钩子：
  - `routing.rules`：由插件产出域名/IP 规则，宿主用规范路由解析器校验，仅经用户显式“预览/合并”后才进入用户分流规则。
  - `config.files`：由插件产出目标配置建议（仅 `target` + `content`，不含路径），宿主映射到固定白名单用户配置路径；必须经用户显式“预览 → 应用”后才写入，写入前自动备份原文件，并支持冲突检测与恢复。全部五个目标（`npmrc`/`pip_conf`/`uv_toml`/`cargo_config`/`git_config`）都使用宿主托管的标记块：插件 `content` 是块正文，宿主按格式合并/校验并把块写入现有用户文件，只替换/移除属于该插件的块，保留块外用户字节与其他插件块；非 git 目标还会在预览中报告格式冲突/提示，格式冲突即使强制应用也不会绕过。
  - `url.rewrites`：由插件根据输入链接返回校验后的加速链接建议（前缀重写或同路径主机替换）；严格只读，仅用于链接加速预览/复制，不自动修改浏览器网页导航、系统下载或应用更新。
- 参考/示例插件 **Docker Registry Rules**（`linkpilot.docker-registry-rules`）、**Rust Routing Rules**（`linkpilot.rust-routing-rules`）与 Go/Rust SDK（验证 v1 线协议与语言无关）；内置功能插件：
  - **GitHub Download Accelerator**（`linkpilot.github-download`）：通过 `url.rewrites` 把受支持的 GitHub Release 附件/归档/原始文件/Gist Raw/Codeload 下载链接重写为用户配置的加速前缀；可选域名分流默认为关闭。
  - **Git Clone Accelerator**（`linkpilot.git-clone`）：通过 `config.files` 目标 `git_config` 在 `~/.gitconfig` 写入宿主托管块：`insteadOf` 让所选 Git 主机的 HTTPS clone/fetch 走加速前缀，默认 `protect_push` 生成 `pushInsteadOf` 让 push 直连原主机（关闭后 push 也走前缀并显式告警）；可选域名分流默认为关闭。
  - **NPM Registry**（`linkpilot.npm-registry`）：生成 `.npmrc` 镜像地址配置建议（“镜像地址切换”）；可选 registry 域名路由默认关闭（需 host API `>=1.1.0`）。
  - **Package Mirrors**（`linkpilot.pkg-mirrors`）：生成 pip/uv/cargo 镜像地址配置建议（“镜像地址切换”）；可选包镜像域名路由默认关闭（需 host API `>=1.1.0`）。
- 管理入口：`desktop/cmd/linkpilot-plugins` CLI（`list`、`inspect`、`install`、`enable`、`disable`、`configure`、`uninstall`、`preview-uninstall`、`repo-add`、`repo-remove`、`repo-list`、`repo-refresh`、`catalog`、`repo-install`、`repo-upgrade`、`updates`、`preview-rules`、`apply-rules`、`preview-config`、`apply-config`、`restore-config`、`rewrite-url`、`logs`、`trust-key`、`trust-list`、`untrust-key`）、headless JSONL IPC（`plugins.*`，见第 11 节）与 Rust CPUI「插件管理」页。
- Rust CPUI 插件管理页与 headless JSONL IPC 已接入同一 `PluginService`：支持本地目录/zip 安装、仓库管理/刷新、合并目录查看、从仓库一键安装/升级、更新检查、带配置恢复预览与报告的卸载、启停、按 `config_schema` 生成配置表单、只读预览与显式确认应用分流规则、配置文件建议的只读预览/显式应用/确认恢复、通用“加速链接转换”只读预览（粘贴链接 → 调用已启用插件的 `url.rewrites` → 复制结果）、日志查看、签名信任密钥管理；页面不直接执行网络或系统变更。`PluginService` 挂载在 `desktop/internal/headless` 的 `Services.Plugins`，关闭时会停止所有插件进程。

尚未接入的部分（明确不在本次范围，避免误解）：

- v1 只支持 `routing.rules`、`config.files`、`url.rewrites` 三个钩子与 `storage`、`config_files` 两个权限；`config.files` 只允许 5 个白名单目标（`npmrc`、`pip_conf`、`uv_toml`、`cargo_config`、`git_config`），不接受插件提供的任意路径、任意命令执行或任意系统文件修改。仓库下载只接受显式配置/刷新的静态 JSON 仓库及其索引声明的包 URL，不接受用户直接提交任意插件 URL，也没有后台轮询或自动安装；`plugins.install` 仍只接受本地目录或 zip 路径。所有安装/升级/启用/应用配置/应用规则均为显式操作，从仓库安装不会自动启用或应用配置/规则。
- **链接加速的边界**：`url.rewrites` 与 CPUI“加速链接转换”仅按用户粘贴的链接生成可复制的加速地址；LinkPilot **不会**自动改写浏览器网页导航、系统浏览器下载请求，也不会改写应用内更新器（updater）的下载 URL。要改变网页/系统下载流量，仍需配合代理/TUN 路由或浏览器扩展；Git 主机加速通过用户显式应用的 `~/.gitconfig` 托管块生效：默认 clone/fetch 经 `insteadOf` 走加速前缀，push 经 `pushInsteadOf` 直连原主机（push 凭据仍发往原主机；fetch 默认无认证，但 URL 内嵌凭据会随 `insteadOf` 发往前缀，仅使用可信前缀；关闭 `protect_push` 后 push 也走前缀；显式 `remote.<name>.pushurl` 仍会被 `insteadOf` 重写，详见 9.6）；GitHub 下载加速仅在链接加速工具或调用 `plugins.previewUrlRewrite`/`rewrite-url` 的入口生效。
- 宿主 API `1.2.0` 在 `linkpilot-plugin-v1` 内向前兼容：既有 `1.0.0` 插件（仅 `routing.rules`）与 `1.1.0` 插件（`config.files`）无需修改即可继续使用；`url.rewrites` 与 `git_config` 是 `1.2.0` 新增能力，依赖它们的插件必须在 `host_api` 中声明兼容范围（如 `>=1.2.0 <2.0.0`）。
- 插件是普通操作系统可执行文件，以当前用户权限运行；平台提供的是**进程隔离、协议校验与最小宿主能力**，不是操作系统级沙箱。对不可信插件请结合签名、来源审查与系统权限控制。
- 没有任何插件时，既有路由、DNS、连接与设置行为保持不变；平台不会自动启用或自动应用任何插件规则或配置。

## 2. 快速开始（CLI）

以下命令都以隔离数据目录为例，不触碰真实用户配置：

```powershell
# 构建参考插件（在 plugins/docker-registry-rules 目录；目录内必须有 plugin.json，可执行文件名与 manifest 的 runtime.command 一致）
go build -o docker-registry-rules.exe .

# 以下 CLI 命令在仓库根目录执行；使用隔离数据目录（Windows 可省略可执行文件后缀，宿主会解析 .exe）
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile list
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile install plugins\docker-registry-rules
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile enable linkpilot.docker-registry-rules
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile preview-rules linkpilot.docker-registry-rules --outbound direct
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile apply-rules linkpilot.docker-registry-rules --outbound direct

# 配置文件建议插件（先构建 plugins/npm-registry/npm-registry.exe；隔离用户配置根目录，不触碰真实 ~/.npmrc 等）
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile --config-root C:\temp\lp-configroot install plugins\npm-registry
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile --config-root C:\temp\lp-configroot enable linkpilot.npm-registry
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile --config-root C:\temp\lp-configroot preview-config linkpilot.npm-registry
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile --config-root C:\temp\lp-configroot apply-config linkpilot.npm-registry
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile --config-root C:\temp\lp-configroot restore-config linkpilot.npm-registry --target npmrc

# Git 克隆加速（先构建 plugins/git-clone/git-clone.exe；config-root 下使用 <DIR>/.gitconfig，不触碰真实 ~/.gitconfig）
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile --config-root C:\temp\lp-configroot install plugins\git-clone
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile --config-root C:\temp\lp-configroot enable linkpilot.git-clone
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile --config-root C:\temp\lp-configroot preview-config linkpilot.git-clone
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile --config-root C:\temp\lp-configroot apply-config linkpilot.git-clone
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile --config-root C:\temp\lp-configroot restore-config linkpilot.git-clone --target git_config

# 链接加速预览（只读；先构建 plugins/github-download/github-download.exe 并配置 acceleration_prefix）
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile install plugins\github-download
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile enable linkpilot.github-download
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile rewrite-url https://github.com/owner/repo/archive/main.zip
```

Rust 示例插件走同一套 CLI，只需把构建出的可执行文件与 `plugin.json` 放入同一包目录；具体命令见 9.3 与 `plugins/examples/rust-routing-rules/README.md`。

`--data-dir` 会设置 `LINKPILOT_DATA_DIR`，插件根目录为 `<data-dir>/plugins`；快照、路由规则和设置仍由既有 `SettingsService` 持久化在同一个数据目录中。`--json` 让命令输出 JSON；`--require-signature` 拒绝未签名或签名不受信任的包（也可用环境变量 `LINKPILOT_PLUGIN_REQUIRE_SIGNATURE=1/true/yes/on`）；`--config-root DIR` 仅用于测试/隔离，覆盖 `config.files` 的用户主目录/配置目录解析（见 9.4）。

## 3. 插件包格式

一个插件包可以是 zip 文件或未打包目录，**根目录必须直接包含 `plugin.json`**（不支持任意外层包裹目录）。条目路径一律使用正斜杠 `/` 的相对路径。

### 3.1 限制与安全校验

| 项目 | 限制 / 规则 |
| --- | --- |
| 文件数量 | 最多 256 个（zip 条目计数） |
| 总大小 | 解压后最多 32 MiB |
| 单文件 | 最多 16 MiB |
| `plugin.json` | 最多 64 KiB，UTF-8，只允许一个 JSON 对象，拒绝未知字段 |
| `signature.json` | 可选，最多 8 KiB |
| 路径 | 拒绝绝对路径、`..` 路径穿越、反斜杠、空路径段、控制字符、Windows 保留名（`CON`、`NUL`、`COM1` 等）、符号链接/非普通文件、加密 zip |
| 重复条目 | 大小写不敏感判重（兼容 Windows 文件系统） |
| 运行时文件 | `runtime.command` 必须存在于包内；无 `.exe` 后缀时会在包内解析 `command.exe` |

校验在写入磁盘前完成；失败不会留下部分安装目录或状态记录。安装时写入 `.staging/` 后重命名到最终目录。

### 3.2 包摘要与完整性

- 包摘要 `digest`：对所有包内文件（排除 `signature.json`）按相对路径排序，逐项写入 `路径\n文件SHA-256\n` 再做 SHA-256，得到十六进制摘要。路径/内容任意变化都会改变摘要。
- 已安装目录在每次启动插件进程前重新计算摘要并与 `state.json` 中记录比对；不一致直接拒绝启动（“插件文件已被修改，完整性校验失败；请重新安装该插件”）。
- 同一版本重复安装：摘要相同则幂等返回原记录；摘要不同则拒绝并要求提升版本号。低版本安装视为降级并拒绝。

## 4. `plugin.json` 清单

严格解码（未知字段一律报错），字段如下：

| 字段 | 类型 | 必填 | 说明 |
| --- | --- | --- | --- |
| `schema_version` | integer | 是 | 当前仅支持 `1` |
| `id` | string | 是 | 3–64 字符，仅小写字母、数字、`.`、`-`、`_`，以字母或数字开头/结尾，不含 `..` |
| `name` | string | 是 | 非空，最多 80 字节，不含控制字符/换行 |
| `version` | string | 是 | 完整 SemVer 2.0（`major.minor.patch[-prerelease][+build]`），禁止 `v` 前缀 |
| `description` | string | 是 | 非空，最多 500 字节 |
| `author` | string | 是 | 非空，最多 120 字节 |
| `license` | string | 否 | 最多 80 字节 |
| `homepage` | string | 否 | 必须是 `http://` 或 `https://`，最多 300 字节 |
| `host_api` | string | 是 | 宿主 API 兼容范围，见 4.2 |
| `runtime` | object | 是 | `type` 仅支持 `"executable"`；`command` 为包内相对路径（最多 4 层，禁止 `\`、`:`、绝对路径、`..`，不能指向清单/签名文件）；`args` 最多 16 个、每个最多 256 字节 |
| `capabilities` | array | 是 | 至少 1 个、最多 16 个；仅支持 `kind: "hook"`（省略时默认 `hook`）；已知钩子 `routing.rules`（方法名必须为 `hooks/routing.rules`）、`config.files`（方法名必须为 `hooks/config.files`）与 `url.rewrites`（方法名必须为 `hooks/url.rewrites`）；`timeout_ms` 范围 100–30000，默认 5000；同一钩子不可重复 |
| `permissions` | array | 是 | 可省略为 `[]`；最多 8 项且不能重复；已知权限为 `storage` 与 `config_files`；声明 `config.files` 钩子时必须同时声明 `config_files` 权限，否则清单校验失败 |
| `config_schema` | object | 否 | 小型 JSON Schema 子集，顶层必须是 `object`，见第 5 节 |

示例（参考插件 `plugins/docker-registry-rules/plugin.json` 的精简形态）：

```json
{
  "schema_version": 1,
  "id": "linkpilot.docker-registry-rules",
  "name": "Docker Registry Rules",
  "version": "1.0.0",
  "description": "为 Docker Hub、GHCR、Quay、Kubernetes 镜像仓库和公共 ECR 提供可选的域名分流规则。",
  "author": "LinkPilot",
  "license": "AGPL-3.0",
  "host_api": ">=1.0.0 <2.0.0",
  "runtime": {
    "type": "executable",
    "command": "docker-registry-rules"
  },
  "capabilities": [
    {
      "name": "routing.rules",
      "kind": "hook",
      "method": "hooks/routing.rules",
      "timeout_ms": 5000
    }
  ],
  "permissions": [],
  "config_schema": {
    "type": "object",
    "properties": {
      "include_docker_hub": { "type": "boolean", "default": true }
    }
  }
}
```

### 4.1 版本与兼容策略

- 插件版本遵循 SemVer 2.0 优先级：预发布版本低于对应正式版本；构建元数据不参与比较但保留在字符串中。
- 宿主当前实现的 `HostAPIVersion` 为 `1.2.0`（`1.0.0` 增加 `routing.rules`；`1.1.0` 增加 `config.files` 钩子与 `config_files` 权限；`1.2.0` 增加 `url.rewrites` 钩子与 `config.files` 的 `git_config` 托管块目标）。`host_api` 支持 `>=`、`<=`、`>`、`<`、`=` 与裸版本（等价 `=`），以空白或逗号分隔多个条件（全部满足才兼容，最多 8 个条件）。
- 安装和启用时都会检查 `host_api`；不兼容时拒绝并提示宿主当前版本。
- 废弃策略：v1 宿主 API 内不删除既有字段或方法；新增能力通过提高宿主版本与新增可选字段/新方法向前兼容。破坏性变更必须提升 `HostAPIVersion` 主版本，并通过 `host_api` 让旧插件显式不兼容，而不是静默改变语义。

### 4.2 `config_schema` 子集

支持的关键字：`type`（`object`、`array`、`string`、`integer`、`number`、`boolean`）、`title`、`description`、`properties`、`required`、`additionalProperties`、`items`、`minLength`/`maxLength`、`minItems`/`maxItems`、`minimum`/`maximum`、`enum`、`default`。

约束：

- 未知关键字/字段直接拒绝；对象默认拒绝额外属性（`additionalProperties` 默认 `false`）。
- 对象属性名必须是小写蛇形 `^[a-z][a-z0-9_]{0,63}$`；每层属性最多 64 个、节点最多 256 个、嵌套层级最多 8 层；`required` 必须引用已声明属性且不重复。
- 声明了 `default` 时会在校验阶段按类型验证；配置保存/加载时应用默认值、规范化数字并拒绝错误类型或未知键。字符串按 Unicode 字符数限制长度（最大 65536），数组最多 1024 项。
- 未声明 `config_schema` 的插件只能接受空对象配置。

## 5. 运行机制与协议

完整线协议见 [`protocol/plugins/v1/README.md`](../protocol/plugins/v1/README.md)，要点如下：

- **进程模型**：插件是独立子进程，工作目录为插件安装目录，环境变量仅保留 `SYSTEMROOT`、`WINDIR`、`COMSPEC`、`PATHEXT`、`TEMP`、`TMP`、`HOME`、`LANG`、`LC_ALL`，并附加 `LINKPILOT_PLUGIN_ID` 与 `LINKPILOT_PLUGIN_VERSION`。标准输出专用于协议，日志诊断必须写标准错误或调用 `host/log`。
- **进程树约束**：Windows 上每个插件运行在独立 Job Object 中，启用 `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`、Job/单进程提交内存上限（默认 256 MiB，可配置 16–4096 MiB）与活动进程数上限（8）；进程以挂起状态创建，加入 Job 后才恢复运行，加入失败时失败关闭并清理进程。非 Windows 平台使用独立进程组（`Setpgid`），在停止、超时、崩溃或关闭时杀死整个进程组；非 Windows 不强制执行内存与进程数上限，且进程组清理依赖宿主正常停止/关闭（宿主进程被强制终止时操作系统不会自动清理子进程，Windows 由 Job Object 的 `KILL_ON_JOB_CLOSE` 保证）。内存上限是资源护栏，**不是安全沙箱**。
- **消息格式**：每行一个 UTF-8 JSON 对象，JSON-RPC 2.0；单行最大 1 MiB（含超限行会终止进程并按协议违规处理）。
- **启动握手**：宿主按需启动进程并发送 `plugin.initialize`（协议版本、宿主 API、插件 ID/版本/权限、完整配置、可用宿主方法）；超时 10 秒，失败则终止进程且不让插件进入启用状态。
- **钩子调用**：`hooks/routing.rules`、`hooks/config.files` 与 `hooks/url.rewrites`，参数均为 `{ "config": <完整配置>, "context": { ... } }`（`routing.rules` / `config.files` 的 `context` 为 `{}`；`url.rewrites` 为 `{ "url": "<待转换链接>" }`），超时取清单 `timeout_ms`；超时立即终止进程并记录错误。
- **宿主反向方法**：插件可调用 `host/log`（任何插件可用）与 `host/storage.get` / `host/storage.set`（仅当清单声明 `storage` 权限，否则返回错误码 `-32003` 与 `permission_denied` 文案）。
- **私有存储**：存储键名需匹配 `^[A-Za-z0-9._-]{1,128}$`；单个值最多 64 KiB 的合法 JSON；每个插件的存储文件最多 256 KiB；无权限时不会创建文件。
- **退出与崩溃隔离**：宿主先发送 `plugin.shutdown`（超时 2 秒），随后关闭标准输入；等待 3 秒仍未退出则强制结束整个进程树。插件写坏 JSON、缺少必需字段或超长行会被判定为协议违规并终止进程；插件返回应用级错误（JSON-RPC `error`）不会杀进程。
- **空闲自动停止**：启用插件空闲超过超时时间（默认 120 秒，可配置，`0` 表示禁用）后优雅停止进程并标记状态 `idle`（附加可选 `idle_since`，RFC3339 UTC 时间）；钩子调用、宿主反向请求与协议消息会重置计时；存在在途钩子/宿主请求时不会触发（空闲停止与钩子调用由运行时互斥串行化，期间的钩子调用会等待停止结束后按需启动新进程）。空闲停止不是崩溃或重启：不增加 `Restarts`、不写 `LastError`、不记崩溃日志，只记录一条 `idle-stopped after <timeout>` 日志；禁用、卸载、关闭、升级、配置变更与退休运行时会取消计时；下次钩子调用按需重新 `plugin.initialize`，并重置崩溃重启预算。
- **重启策略**：启用的插件在进程退出后会在下次钩子调用时自动重启；默认滚动 60 秒窗口内最多启动 3 次（可通过运行时选项/环境变量调整），超出后暂停自动重启并报错 `插件多次异常退出，已暂停自动重启；请禁用后重新启用`。显式禁用再启用会重置预算。
- **日志**：`<plugins>/logs/<id>.log` 记录生命周期、钩子错误与 `[log]`/`[stderr]` 输出；单个日志超过 512 KiB 轮转到 `.1`，只保留一个历史文件。
- **并发**：同一插件的启动/停止/钩子调用通过运行时互斥串行化；状态快照使用独立锁，列表/详情不会阻塞在慢钩子上；已停用/卸载的运行时不会再被在途钩子重新拉起。

### 5.1 运行时选项与环境变量

`plugins.Options`（由 `PluginServiceOptions` 透传）提供以下运行时策略；显式选项优先于环境变量，规范名 `LINKPILOT_*` 优先于兼容回退名 `HYPOMUX_*`，非法或越界值在创建管理器/服务时确定性拒绝：

| 选项字段 | 环境变量 | 默认值 | 允许范围 |
| --- | --- | --- | --- |
| `IdleTimeout` | `LINKPILOT_PLUGIN_IDLE_TIMEOUT_SECONDS` | `120s` | 选项 `0`–`24h`（`0` 禁用）；环境变量整数秒 `0`–`86400` |
| `MemoryLimitMB` | `LINKPILOT_PLUGIN_MEMORY_LIMIT_MB` | `256` | `16`–`4096` MiB（仅 Windows 强制执行，非 Windows 忽略） |
| `MaxRestartsPerWindow` | `LINKPILOT_PLUGIN_MAX_RESTARTS` | `3` | `1`–`100` |
| `RestartWindow` | `LINKPILOT_PLUGIN_RESTART_WINDOW_SECONDS` | `60s` | 选项 `>0`–`24h`；环境变量整数秒 `1`–`86400` |

`IdleTimeout` 为 `nil`、其余选项为 `0` 时使用环境变量或默认值。空字符串、非整数或越界环境变量会被拒绝；显式设置的有效选项会直接生效，不读取对应环境变量。

## 6. 权限、输出校验与信任边界

### 6.1 最小权限

- 插件只能在清单声明的范围内被调用：钩子必须在 `capabilities` 中声明，宿主只向插件暴露已授权的宿主方法。
- `storage` 权限控制插件私有存储读写；`config_files` 权限是声明 `config.files` 钩子的前提，允许宿主调用该钩子并接受其配置建议，但插件本身仍没有文件系统、宿主设置、路由写入、网络或进程控制 API——配置预览、备份、写入与恢复全部由宿主的 `PluginService` 在固定白名单路径上完成。
- `config.files` 钩子只接受插件返回的 `{ "files": [{ "target", "content" }] }`，不包含路径；目标名仅允许 `npmrc`、`pip_conf`、`uv_toml`、`cargo_config`、`git_config`，映射到宿主固定的用户配置路径，插件无法指定任意文件位置。
- `url.rewrites` 钩子只返回链接重写建议（不返回路径、命令或文件修改）；宿主独立校验输入链接与每个加速链接，结果只用于只读预览与复制，没有自动应用或自动跳转路径。
- 插件进程与 LinkPilot 以相同用户权限运行。宿主限制的是**插件通过协议能请求宿主做什么**与**宿主接受什么输出**；不是操作系统级隔离。Windows Job Object 的内存/进程数上限与非 Windows 进程组清理只用于抑制失控资源占用与残留子进程，**不是安全沙箱**；不要把来源不可信的插件当作沙箱代码运行。

### 6.2 输出校验

- 宿主对 `routing.rules` 输出执行严格解码：未知字段、缺失 `rules`、多余 JSON 内容、超过 256 条规则或 256 KiB 输出一律拒绝。
- 规则仅允许 `domain` 与 `ip`（及别名 `domain_suffix`、`ip_cidr`），禁止插件产出 `process_name`、`outbound`、`disabled`、`priority` 等字段。
- 值交给引擎/路由服务共用的规范函数 `normalizeRule` 校验与规范化：域名小写、去尾部点、去通配前缀、IDNA 转 ASCII；IP/CIDR 规范为网络地址；非法域名/协议/端口/路径/IP 直接报错。重复规则按规范身份去重并排序。
- 插件无法直接写入路由：`PreviewRoutingRules` 只读；`ApplyRoutingRules` 在 `routingMutationMu` 下合并现有规则并调用既有 `saveOrderedUnlocked`（内部经 `refreshSingBoxRuleSetsAndCommit` 提交），保持与手动编辑/导入相同的规则集刷新语义。现有规则始终优先：同匹配同出口计为重复，同匹配不同出口计为冲突，均不覆盖用户规则。
- `config.files` 输出严格解码：未知字段、缺失 `files` 数组、超过 128 KiB 原始输出一律拒绝；最多 16 个文件、目标不可重复、目标必须在白名单内；`content` 必须是非空有效 UTF-8 文本、单个不超过 64 KiB，除 `\n`/`\r`/`\t` 外不允许控制字符；全部目标的 `content` 都是插件托管块正文，不得包含 LinkPilot 托管块标记行。非 git 目标还会校验正文结构：`npmrc` 为 `key=value` 行（允许注释/空行），`pip_conf` 为合法 INI section/option，`uv_toml`/`cargo_config` 为合法 TOML 子集；正文格式错误直接拒绝。空 `files` 数组合法（表示当前配置不生成建议）。
- `url.rewrites` 输出严格解码：未知字段、缺失 `rewrites` 数组、超过 64 KiB 原始输出一律拒绝；最多 16 条、每条必须含唯一 `id`（`^[a-z0-9][a-z0-9._-]{0,63}$`）、`category`（`^[a-z][a-z0-9._-]{0,31}$`）、非空 `label`（≤120 字节）、可选 `description`（≤300 字节，不含控制字符）与 `accelerated_url`（≤4096 字节）；输入链接限 2048 字节。`accelerated_url` 必须为 `加速前缀 + 原始链接`（前缀为 1–1024 字节、`http`/`https`、以 `/` 结尾、无凭据/查询/片段/`#`/`?`/空白/引号/控制字符/`.`/`..` 路径片段）或仅替换主机的同路径同查询链接；必须与原始链接不同且不得重复。详见 9.9。
- 已有目标文件若是符号链接、目录或非普通文件会被拒绝；现有文件超过 64 KiB 也拒绝覆盖。写入采用同目录临时文件 + 原子替换，目标文件、备份与状态记录使用 `0o600` 权限（Windows 上由系统 ACL 决定）。

### 6.3 签名与信任

- 插件包可附带 `signature.json`：

  ```json
  {
    "version": 1,
    "algorithm": "ed25519",
    "key_id": "example-key",
    "signature": "<base64 Ed25519 签名>"
  }
  ```

- 签名内容为对 `linkpilot-plugin-v1\n<包digest>`（UTF-8）的 Ed25519 签名；摘要本身不包含 `signature.json`。任何包内文件变动都会使签名校验失败。
- 用户信任公钥保存在 `<plugins>/trusted_keys.json`（通过 `trust-key`/`untrust-key`/`trust-list` 管理），`key_id` 需匹配 `^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$`；公钥为 32 字节 Ed25519 公钥的标准 Base64。
- 应用内置官方发布签名公钥（`key_id` 固定为 `linkpilot-release`，与更新清单签名共用内嵌公钥）用于验证官方仓库签名的插件包与索引分离签名；该内置公钥不会写入 `trusted_keys.json`，不出现在 `trust-list`/`plugins.trustedKeys` 的用户信任列表中，也不能被 `trust-key` 覆盖或 `untrust-key` 移除。
- 默认允许未签名包（仍会校验已提供签名的有效性）；开启 `--require-signature` 或 `LINKPILOT_PLUGIN_REQUIRE_SIGNATURE` 后，只有使用受信任密钥签名且校验通过的包才能安装。签名文件存在但格式错误、密钥未信任或校验失败时，即使未开启强制签名也会拒绝安装。
- 除内置官方发布密钥外，第三方信任锚由用户显式维护，平台不会自动从网络获取密钥或信任未知 signer。

## 7. 数据目录布局

插件根目录默认为 `<data-dir>/plugins`，可通过 `PluginServiceOptions.Root` 或 CLI `--data-dir` 覆盖：

```text
<data-dir>/plugins/
  state.json                 # schema version=1，插件启用状态、版本、摘要、签名 key_id、配置
  trusted_keys.json          # schema version=1，受信任签名公钥
  installed/<id>/<version>/  # 已解包插件包（根 plugin.json）
  logs/<id>.log              # 插件日志，512 KiB 轮转到 .log.1
  storage/<id>.json          # 插件私有存储（仅 storage 权限可读写）
  config/managed/<id>.json   # config.files 已应用目标记录（schema version=1，摘要/原始文件是否存在/应用时间；托管块记录另含 managed_block 与 block_digest）
  config/backups/<id>/<target>.bak # config.files 首次应用前的原始文件备份（原始文件存在时）
  .staging/                  # 安装暂存目录，提交/失败后清理
```

`state.json` 与 `trusted_keys.json` 严格解码且带版本号；状态写入采用临时文件原子替换。启动管理器时会把 `installed/<id>/<version>` 中未记录在 `state.json` 的完整包发现为已安装（禁用状态），并清理没有对应版本目录的失效记录；已启用记录若安装文件缺失会被标记并拒绝启动。

## 8. 生命周期语义

| 操作 | 行为 |
| --- | --- |
| `install <zip|dir>` | 校验包/清单/宿主要求/签名/摘要；新插件以禁用状态安装并应用配置默认值；升级保留启用状态与既有配置，停止旧运行时，切换后清理旧版本目录；同版本同摘要幂等；同版本不同摘要与降级拒绝；任一校验失败不落盘 |
| `enable <id>` | 校验安装文件与 `host_api`，重新校验并规范化配置，启动并初始化进程；失败保持禁用并返回错误；对已启用插件幂等返回 |
| `disable <id>` | 停用运行时（取消空闲计时，优雅退出→关 stdin→超时强制结束整个进程树），持久化 `enabled=false`；对已禁用或停用状态幂等；插件进程不会在后台残留 |
| `configure <id> <json|->` | 按 `config_schema` 严格校验并应用默认值；配置相同则幂等不重启；运行中的插件先停旧进程再以新配置启动，初始化失败保留旧配置与旧进程状态（回滚）；禁用插件仅保存配置 |
| `preview-config <id>` | 调用 `config.files` 钩子并只读计算目标状态（`pending`/`applied`/`drifted`），不写入任何用户文件，不返回现有用户文件内容（可能含凭据）；所有目标均返回宿主包装后的托管块内容（不含用户其余配置），非 git 目标并可返回 `conflicts`/`warnings` 诊断；插件未启用或未声明钩子时报错 |
| `apply-config <id> [--force]` | 调用 `config.files` 钩子并在锁内显式应用配置建议：首次应用前备份已存在原文件，原子写入白名单目标；所有目标仅合并/替换该插件的托管块并保留其余用户字节与其他插件块；非 git 目标先做格式校验与用户内容冲突检测，格式冲突即使 `--force` 也拒绝；任一目标写入/备份/状态保存失败则回滚本次全部改动；非 git 托管块缺失/被改（块摘要不匹配）时需 `--force` 才覆盖，块外用户编辑不算漂移且保留 |
| `restore-config <id> [--target 目标] [--force]` | 恢复此前应用的目标：所有托管块记录只移除当前文件中的该插件块（保留块外用户修改与其他插件块；块缺失/被改需 `--force`），新建文件仅当剩余内容全为空白时删除，结果等于原始备份时标记 `restored_original`；旧版非 git 整文件记录继续按备份还原/删除整文件；无记录的目标幂等跳过；全部恢复失败时回滚已处理目标 |
| `rewrite-url <url>` | 调用已启用且声明 `url.rewrites` 的插件的 `hooks/url.rewrites`，只读返回加速链接建议；支持 `--json`；不访问网络、不修改浏览器或系统配置 |
| `uninstall <id>` | 停止并移除运行时、状态记录、安装目录、日志与私有存储；未安装时幂等成功。**不会自动撤销**已应用到用户目录的 `config.files` 配置（包括 `~/.gitconfig` 托管块），也不会删除 `config/managed` 与 `config/backups` 记录；需要撤销时应在卸载前执行恢复（卸载后仍可通过 `restore-config` 清理已记录的 gitconfig 托管块，该路径不依赖插件进程） |
| 空闲自动停止 | 启用插件空闲超时后优雅停止进程并置状态 `idle`（`idle_since` 可选），不记崩溃/不增加 `Restarts`/不写 `LastError`，仅记一条 `idle-stopped after <timeout>`；下次钩子调用按需拉起并重置重启预算；在途调用/宿主请求期间不触发；禁用、卸载、关闭、升级、配置变更会取消计时 |
| 进程退出 | 非主动退出记录最近错误与日志并清理整个进程树；下次钩子调用按重启预算自动拉起（默认 3 次/60 秒，可配置）；启用状态不会因崩溃自动改为禁用 |
| `Close` | 管理器或 `PluginService` 关闭时退休、取消空闲计时并停止全部运行时（含进程树清理）；不删除任何持久化数据 |

## 9. `routing.rules` 钩子与参考插件

### 9.1 钩子契约

- 请求：方法 `hooks/routing.rules`，参数 `{ "config": { ... }, "context": {} }`。
- 成功响应 `result`：

  ```json
  {
    "rules": [
      { "match_type": "domain", "value": "docker.io" },
      { "match_type": "ip", "value": "192.0.2.0/24" }
    ]
  }
  ```

- 插件返回未知字段、非法值或超过上限会被宿主拒绝；应用级错误以 JSON-RPC `error` 返回，在 UI/CLI 中显示为“插件执行失败：…”。
- 预览/应用的目标出口由宿主指定（`direct`、`aggregation`、`reject` 或已选中且可用的 `nic_*`），插件不决定出口。预览不落盘；应用仅合并新增规则并返回新增/重复/冲突数量与最新 `RoutingSnapshot`。

### 9.2 参考插件：Docker Registry Rules

- 插件 ID：`linkpilot.docker-registry-rules`，版本 `1.0.0`，命令 `docker-registry-rules`（Windows 安装包内解析为 `.exe`），不声明任何权限（纯计算、无存储/日志副作用）。
- 默认规则 14 条，覆盖 Docker Hub（`docker.io`、`registry-1.docker.io`、`index.docker.io`、`auth.docker.io`、`production.cloudflare.docker.com`）、GHCR（`ghcr.io`、`pkg-containers.githubusercontent.com`）、Quay（`quay.io`、`cdn.quay.io`）、Kubernetes 仓库（`registry.k8s.io`、`k8s.gcr.io`、`gcr.io`）与公共 ECR（`public.ecr.aws`、`ecr.aws`）。
- 配置项均为布尔开关（默认 `true`）：`include_docker_hub`、`include_ghcr`、`include_quay`、`include_k8s`、`include_public_ecr`；`extra_domains` 为字符串数组（默认 `[]`，最多 64 项），会去空白、小写、去尾部点并去重，拒绝包含协议/路径/端口等非法字符的值。
- 插件输出始终按域名排序；宿主再加一层规范校验与去重。参考插件只读，不会自行修改路由或调用外部网络。

### 9.3 Rust 示例插件：Rust Routing Rules

- 位置：`plugins/examples/rust-routing-rules`，插件 ID `linkpilot.rust-routing-rules`，版本 `1.0.0`，命令 `rust-routing-rules`（Windows 解析为 `.exe`），不声明任何权限。
- 默认返回 11 条域名规则，分三组布尔开关（默认 `true`）：`include_crates`（`crates.io`、`index.crates.io`、`static.crates.io`、`docs.rs`）、`include_npm`（`registry.npmjs.org`、`registry.yarnpkg.com`、`cdn.jsdelivr.net`、`unpkg.com`、`esm.sh`）、`include_go`（`proxy.golang.org`、`sum.golang.org`）；`extra_domains` 为字符串数组（默认 `[]`，最多 64 项），规范化与校验规则与 Go 参考插件一致，总规则上限 128 条。
- 初始化时调用一次 `host.log`（`info`），用于验证宿主反向方法；规则输出按域名排序，不访问网络、不读写私有存储。
- 构建与测试：`cargo test --offline`、`cargo build --release --offline`；将 `plugin.json` 与 `target/release/rust-routing-rules.exe` 复制到同一临时包目录后，可用 `linkpilot-plugins` 以隔离 `--data-dir` 执行 `install` / `enable` / `preview-rules` / `logs` / `disable`。

### 9.4 `config.files` 钩子契约与安全语义

- 请求：方法 `hooks/config.files`，参数 `{ "config": { ... }, "context": {} }`；仅当清单同时声明能力 `config.files` 与权限 `config_files` 时才可调用（`host_api >=1.1.0`）。
- 成功响应 `result`（严格模式，未知字段拒绝）：

  ```json
  {
    "files": [
      { "target": "npmrc", "content": "registry=https://registry.npmmirror.com/\n" }
    ]
  }
  ```

- 宿主白名单目标与固定路径（插件不能提供路径）：

  | 目标 | 用户可见路径 / 实际路径 |
  | --- | --- |
  | `npmrc` | `~/.npmrc` |
  | `cargo_config` | `~/.cargo/config.toml` |
  | `pip_conf` | Windows `%APPDATA%/pip/pip.ini`；macOS `~/Library/Application Support/pip/pip.conf`；Linux `~/.config/pip/pip.conf` |
  | `uv_toml` | Windows `%APPDATA%/uv/uv.toml`；macOS `~/Library/Application Support/uv/uv.toml`；Linux `~/.config/uv/uv.toml` |
  | `git_config` | `~/.gitconfig`（由宿主托管块管理，插件仅提供块正文） |

  `PluginServiceOptions.ConfigRoot` 与 CLI `--config-root DIR` 仅用于测试/隔离：把上述路径改写到 `<DIR>/.npmrc`、`<DIR>/.cargo/config.toml`、`<DIR>/pip/pip.ini`（或 `pip.conf`）、`<DIR>/uv/uv.toml`、`<DIR>/.gitconfig`；生产路径绝不取自插件输出。

- **共享托管块语义**（`desktop/internal/services/plugin_managed_block.go`、`plugin_config_formats.go`、`plugin_gitconfig.go`）：
  - 全部五个目标使用同一套宿主标记：`# >>> LinkPilot managed block: <plugin-id> >>>`、`# Do not edit this block manually; LinkPilot may replace or remove it.`、`# <<< LinkPilot managed block: <plugin-id> <<<`。这些标记在 npmrc/INI/TOML 中都是注释行；插件 `content` 只是块正文，不得包含以标记前缀开头的行（所有目标统一拒绝伪造/嵌套/提前结束标记）。宿主只替换/移除属于该插件 ID 的块，文件中的用户字节、其他插件块与行结束风格（CRLF/LF）按原样保留；首次插入且原文件末尾无换行时补一个与文件风格一致的换行作为分隔，恢复时若块仍在文件末尾则一并移除该分隔。块总是以文件换行风格结尾；任意标记畸形、嵌套、未闭合、孤立、ID 不匹配或同一 ID 重复均拒绝操作。
  - 格式安全合并（写入前结构校验，预览返回 `conflicts`/`warnings`）：
    - `npmrc`：按行解析 `key=value`；与块外用户行同键不同值记为冲突（消息只含键名，不回显用户值）；同键同值给出提示并保留用户原行；从不改写用户行。
    - `pip_conf`：按 INI 解析 section/option；插件正文结构非法（重复 `[section]`/option、缺少 section、无效头）拒绝；与现有有效配置存在同名 section 记为冲突；现有文件自身重复 section/option 或头无效按结构错误拒绝。
    - `uv_toml`/`cargo_config`：按 TOML 子集解析表头、数组表、引号/点分键、字符串/多行字符串、数组/内联表与注释并做结构校验；与现有配置重复普通表 `[a.b]` 或普通键、普通表与数组表互相冲突记为冲突；重复 `[[array]]` 允许（例如多个 `[[index]]`），但同一数组表已有 `default = true` 时再次出现 `default = true` 记为冲突。合并结果在写入前再次完整结构校验。
    - 格式冲突不可被 `--force` 绕过；`warnings` 不阻止应用。其他插件托管块不参与用户内容冲突判断，并在合并/替换/恢复时保留。
- **`git_config` 特殊行为**（`desktop/internal/services/plugin_gitconfig.go`）：使用相同的托管块标记与移除规则，但保持原有 Git 语义：预览固定 LF 包装块（不读取现有换行风格），应用保存合并后完整文件摘要并以整文件摘要判断漂移（块外用户修改也会触发漂移，需 `force`），恢复优先只移除该插件块，原始文件不存在且结果为空时删除文件；缺少块时按原有备份/删除回退。
- **预览**（`PreviewConfig` / `preview-config` / `plugins.previewConfig`）只读：调用钩子并返回 `{plugin_id, files: [{target, display_path, content, exists, applied, status, differs_from_current, backup_available, conflicts?, warnings?}]}`。所有目标的 `content` 仅为宿主包装后的托管块（不包含用户其余配置）；`status` 为 `pending`（从未应用）、`applied`（非 git 托管块摘要匹配且块存在；`git_config`/旧记录为整文件摘要等于上次应用摘要）或 `drifted`（块缺失/被改或整文件摘要变化）；`differs_from_current` 按“当前文件 + 合并该块后的结果”比较。预览不暴露现有用户文件内容（可能含 token/凭据），也不写入任何文件。
- **应用**（`ApplyConfig` / `apply-config [--force]` / `plugins.applyConfig`）显式写入：重新调用钩子；对每个目标读取现有文件并规划变更；首次应用且原文件存在时，在改动任何目标前把原内容备份到 `<plugins>/config/backups/<id>/<target>.bak`；全部目标校验、冲突检测与备份完成后逐个原子写入，写入失败、备份失败或状态记录失败会回滚本次已写入文件/备份/状态。非 git 目标按上述格式规则把新包装块替换到该插件块位置或追加到文件末尾；若此前托管块缺失或摘要不匹配（块被改/被删），默认拒绝并提示需要强制；块外用户编辑不阻止应用且保留。旧版（无 `managed_block` 字段的）非 git 记录：若当前文件仍等于旧应用摘要，则从原始备份（或原文件不存在）基线迁移合并托管块；否则保留当前文件作为合并基线（可能产生格式冲突，冲突仍不可强制绕过）。`git_config` 保持整文件漂移/强制语义。返回 `{plugin_id, files: [{target, display_path, changed, backup_created}]}`。
- **恢复**（`RestoreConfig` / `restore-config [--target 目标] [--force]` / `plugins.restoreConfig`）显式恢复：`target` 为空时恢复该插件所有已管理目标；托管块记录优先只从当前文件移除该插件托管块，保留块外用户修改与其他插件块；原文件不存在的插件创建文件仅当移除后剩余全为空白（含空）时删除，否则保留剩余用户内容；原始文件存在且移除后结果与原始备份逐字节相等时 `restored_original=true`；块已被修改或缺失（包括文件被删除）时默认拒绝并需 `force`（`force` 对缺失块回退为恢复原始备份/清理空白文件）；旧版非 git 整文件记录继续按“有备份还原原文件、插件新建则删除整文件”处理，漂移时同样需 `force`；对未应用过的目标幂等返回 `restored: false`；部分失败会回滚已处理目标。恢复成功后删除对应备份并清除管理记录。返回 `{plugin_id, files: [{target, display_path, restored, restored_original, removed_file}]}`。
- 管理状态保存在 `<plugins>/config/managed/<id>.json`（`version: 1`，记录各目标的 `applied_digest`、`original_existed`、`applied_at`；托管块记录另记 `managed_block: true` 与该包装块的 `block_digest`，`inserted_separator` 记录追加时的分隔换行）；旧记录无新字段时按整文件记录兼容读取。该目录不参与插件包完整性校验。所有状态/备份/目标写入使用 `0o600` 临时文件原子替换；符号链接、目录、非普通文件或超过 64 KiB 的现有目标一律拒绝。插件没有任何自动应用路径，`Configure`、`Enable`、`Install` 都不会写入用户配置文件。

### 9.5 内置插件：GitHub Download Accelerator

- ID 仍为 `linkpilot.github-download`（显示名改为 **GitHub Download Accelerator**），命令 `github-download`，版本 `2.0.0`，`host_api >=1.2.0 <2.0.0`，声明 `url.rewrites` 与 `routing.rules` 钩子，不申请任何权限；只读，不修改路由、浏览器或用户配置。
- **主要行为（链接加速前缀重写）**：配置 `acceleration_prefix`（默认空 `""`；`http`/`https`，拒绝空白/控制字符/引号/凭据/查询/片段/`.`/`..` 路径片段，最多 512 字节，规范化补齐末尾 `/`）后，`url.rewrites` 根据输入链接返回加速地址 `<prefix><原始链接>`。前缀为空时返回空数组。
  - 仅支持 `https` 原始链接且主机大小写规范、无端口、无凭据/片段、无 `.`/`..`/空路径片段。
  - 5 个重写类别开关（默认全部 `true`），每类最多返回 1 条结果（`id` / `category`）：
    - `accelerate_release_assets`：`github.com/<owner>/<repo>/releases/download/...`（`github-release-asset` / `release-assets`）与 `release-assets.githubusercontent.com/...`。
    - `accelerate_archives`：`github.com/<owner>/<repo>/archive/...`（`github-archive` / `archives`）。
    - `accelerate_raw`：`raw.githubusercontent.com/...` 与 `github.com/<owner>/<repo>/raw/...`（`github-raw` / `raw`）。
    - `accelerate_gist_raw`：`gist.githubusercontent.com/.../raw/...` 与 `gist.github.com/.../raw/...`（`github-gist-raw` / `gist-raw`）。
    - `accelerate_codeload`：`codeload.github.com/<owner>/<repo>/zip|tar.gz/...`（`github-codeload` / `codeload`）。
  - 不支持的链接返回空 `rewrites`（不报错），便于通用链接加速工具查询所有已启用插件。
  - **安全提示**：加速前缀会接收原本发往 GitHub 的下载请求；仅使用可信前缀，插件不保存任何凭据，结果只用于预览/复制。该行为不修改浏览器网页导航、系统浏览器下载或应用内更新器（updater）下载（见第 1 节边界）。
- **可选域名分流规则（默认关闭）**：`include_routing` 默认 `false`。仅启用后才按 4 个分组布尔开关（默认 `true`）生成 `routing.rules` 域名规则，跨分组去重排序，`extra_domains` 默认 `[]` 最多 64 项，总上限 128 条：
  - `include_web`：`github.com`、`github.githubassets.com`、`avatars.githubusercontent.com`、`camo.githubusercontent.com`、`user-images.githubusercontent.com`、`private-user-images.githubusercontent.com`、`gist.github.com`、`github.io`、`github.blog`、`github.dev`。
  - `include_api`：`api.github.com`、`uploads.github.com`。
  - `include_download`：`codeload.github.com`、`objects.githubusercontent.com`、`release-assets.githubusercontent.com`、`raw.githubusercontent.com`、`media.githubusercontent.com`、`github-releases.githubusercontent.com`、`lfs.github.com`、`objects-origin.githubusercontent.com`。
  - `include_clone`：`github.com`、`codeload.github.com`。
  - 输出出口仍由宿主/用户选择（`--outbound` 或 CPUI 预览）。

### 9.6 内置插件：Git Clone Accelerator

- ID `linkpilot.git-clone`，命令 `git-clone`，版本 `2.1.0`，`host_api >=1.2.0 <2.0.0`，声明 `config.files` 与 `routing.rules` 钩子及 `config_files` 权限；插件只提出建议，由宿主预览/备份/应用/恢复。
- **主要行为（`~/.gitconfig` `insteadOf` + `pushInsteadOf` 托管块）**：配置加速前缀与要加速的 Git 主机后，`config.files` 返回目标 `git_config` 的块正文：
  - `acceleration_prefix`（默认空 `""`）：全局加速前缀，校验/规范化规则同上（`http`/`https`、无凭据/查询/片段/空白/引号/控制字符/`.`/`..` 路径片段，补齐末尾 `/`，最多 512 字节）。
  - `host_prefixes`（默认 `[]` 最多 16 项）：每项 `host=prefix`，为指定主机覆盖全局前缀；主机名转小写、去末尾 `.`，需匹配 `^[a-z0-9]([a-z0-9.-]*[a-z0-9])?$`（≤253 字节且不含 `..`）；前缀按同一规则校验；同一主机重复配置报错。
  - 主机选择：`accelerate_github` 默认 `true`（`github.com`）；`accelerate_gitlab`（`gitlab.com`）、`accelerate_gitee`（`gitee.com`）、`accelerate_bitbucket`（`bitbucket.org`）、`accelerate_other_hosts`（`codeberg.org`、`gitea.com`、`git.sr.ht`、`sourceforge.net`）默认 `false`；`custom_hosts`（默认 `[]` 最多 32 项）仅接受主机名。`host_prefixes` 中指定的主机会被纳入加速集合（即使平台开关关闭）。
  - `manage_git_config` 默认 `true`：关闭或未选中任何有前缀的主机/全局前缀为空时返回空文件列表（不生成块）。
  - `protect_push` 默认 `true`：开启时除按前缀分组的 `[url "<prefix>"]` + `\tinsteadOf = https://<host>/` 外，还为每个加速主机生成 `[url "https://<host>/"]` + `\tpushInsteadOf = https://<host>/`，使 push 使用原主机 URL 而不经过加速前缀；若某个加速前缀恰好等于该主机原始 URL 节，则合并为同一 `[url]` 节，前缀/主机/节顺序均排序且主机去重，输出确定。关闭时只生成旧版 `insteadOf` 前缀分组（push 与 HTTPS 认证也走加速前缀），块正文开头写入显式警告注释（`# Warning: protect_push is disabled; ...`）。宿主再包装托管块标记后合并进 `~/.gitconfig`（第 9.4 节）。
  - **真实 Git 语义**（测试中用隔离 `git config --file` 与 `git remote get-url` 验证，无真实 `~/.gitconfig` 或网络访问）：默认配置下 fetch/clone URL 解析为 `<prefix><path>`，push URL 解析为 `https://<host>/<path>`（不含前缀）；`protect_push=false` 时 push 与 fetch 都解析为 `<prefix><path>`。
  - **安全警告与残余边界**：push 凭据仍会发送给原主机（这是直连保护的预期）；fetch 默认没有认证，但如果仓库 URL 中内嵌凭据，`insteadOf` 仍会把包含凭据的 URL 重写到第三方前缀，因此始终只配置可信前缀；Git 对显式配置的 `remote.<name>.pushurl` 仍按 `insteadOf` 重写而不采用 `pushInsteadOf`（真实 Git 验证），需要保护时应避免显式 HTTPS pushurl 或改用 SSH 等直连方式；仅配置可信前缀，插件不保存凭据；必须显式预览/应用，应用前宿主备份原文件，可随时恢复移除块（只影响该插件块，保留用户其余配置）。卸载插件**不会**自动清理已应用的 gitconfig 块；应在卸载前执行 `restore-config`（卸载后带托管记录仍可清理）。
- **可选域名分流规则（默认关闭）**：`include_routing` 默认 `false`；仅启用后才按 5 个分组开关（`include_github`、`include_gitlab`、`include_gitee`、`include_bitbucket`、`include_other_hosts`，默认均 `true`）与 `extra_domains`（最多 64 项）生成域名规则（总上限 128 条）：GitHub 组为 `github.com`、`codeload.github.com`、`raw.githubusercontent.com`，其余组为上述对应平台域名。

### 9.7 内置插件：NPM Registry

- ID `linkpilot.npm-registry`，命令 `npm-registry`，版本 `1.1.0`，`host_api >=1.1.0 <2.0.0`，声明 `routing.rules` 与 `config.files` 钩子及 `config_files` 权限；插件只生成建议，不自行写入 `.npmrc` 或修改路由。
- 定位区分：**镜像地址切换**（`config.files` → `.npmrc`，主要行为，`manage_npmrc` 默认 `true`）与**可选路由规则**（`routing.rules`，`include_routing` 默认 `false`）。
- 配置项：
  - `registry`（默认 `npmmirror`）：`npmmirror` → `https://registry.npmmirror.com/`，`npmjs` → `https://registry.npmjs.org/`，`custom` 使用 `custom_registry`。
  - `custom_registry`：仅 `custom` 时必填；只允许 `http`/`https`、必须有主机名，拒绝空白/引号、URL 凭据、查询参数与片段，规范化补齐末尾 `/`（避免 token 进入生成文件或规则）。
  - `scoped_registries`（默认 `[]` 最多 32 项）：每项 `@scope=https://registry.example.com/`；scope 需匹配 `^@[a-z0-9][a-z0-9._-]*$`（小写比较去重），URL 使用同一校验，按 scope 排序。
  - `manage_npmrc`（默认 `true`）：通过 `config.files` 建议目标 `npmrc` 的托管块正文，内容为 `registry=<默认 URL>` 加各 `@scope:registry=<URL>` 行；宿主合并进现有 `.npmrc`，保留用户其他行，与用户同键不同值冲突（同值仅提示）。
  - `include_routing`（默认 `false`）：仅启用后才通过 `routing.rules` 建议默认 registry 主机名、各 scope registry 主机名与 `extra_domains`（最多 64 项）的域名规则，去重排序，总上限 128 条。

### 9.8 内置插件：Package Mirrors

- ID `linkpilot.pkg-mirrors`，命令 `pkg-mirrors`，版本 `1.1.0`，`host_api >=1.1.0 <2.0.0`，声明 `routing.rules` 与 `config.files` 钩子及 `config_files` 权限；插件只生成建议。定位区分：**镜像地址切换**（`config.files` → pip/uv/cargo 配置，主要行为）与**可选域名分流规则**（`routing.rules`，默认关闭）。
- Python 配置：`python_mirror`（默认 `tuna`）支持 `tuna`（`https://pypi.tuna.tsinghua.edu.cn/simple`；路由 `pypi.tuna.tsinghua.edu.cn`、`mirrors.tuna.tsinghua.edu.cn`）、`aliyun`（`https://mirrors.aliyun.com/pypi/simple/`；`mirrors.aliyun.com`）、`ustc`（`https://pypi.mirrors.ustc.edu.cn/simple/`；`pypi.mirrors.ustc.edu.cn`、`mirrors.ustc.edu.cn`）、`official`（`https://pypi.org/simple`；`pypi.org`、`files.pythonhosted.org`、`pypi.python.org`）、`custom`（`python_custom_index`，仅 http/https，拒绝凭据/查询/片段/空白引号，仅对应主机名参与路由）。
- Rust 配置：`rust_mirror`（默认 `rsproxy`）支持 `rsproxy`（`sparse+https://rsproxy.cn/index/`）、`ustc`（`sparse+https://mirrors.ustc.edu.cn/crates.io-index/`）、`tuna`（`sparse+https://mirrors.tuna.tsinghua.edu.cn/crates.io-index/`）、`official`（不替换源，仅输出说明注释；路由 `crates.io`、`index.crates.io`、`static.crates.io`）、`custom`（`rust_custom_registry`，可带 `sparse+` 前缀，规范化输出为 `sparse+http(s)://...`，仅主机名参与路由）。
- 文件生成：`manage_pip`（默认 `true`）生成目标 `pip_conf` 的块正文 `[global]\nindex-url = <index>\n`；`manage_uv`（默认 `true`）生成目标 `uv_toml` 的块正文 `[[index]]\nurl = "<index>"\ndefault = true\n`；`manage_cargo`（默认 `true`）生成目标 `cargo_config` 的块正文 `[source.crates-io]\nreplace-with = "linkpilot-mirror"` 与 `[source.linkpilot-mirror]\nregistry = "..."`（`official` 时仅为说明注释）。宿主按格式合并进现有文件并保留用户内容：pip 同名 section、cargo 重复普通表、uv 重复 `default = true` 等格式冲突会阻止应用且不可强制绕过；重复的 `[[index]]` 数组表本身允许。
- 可选路由规则：`include_routing`（默认 `false`）为总开关，`include_python_routing` / `include_rust_routing`（默认 `false`）分别控制 Python/Rust 镜像域名，`extra_domains` 最多 64 项；去重排序，总上限 128 条。host 输出校验与 `routing.rules` 常规限制（256 条/256 KiB）同时生效。仅启用 `include_routing` 且相应分组开启时才生成路由建议；否则返回空 `rules`。

### 9.9 `url.rewrites` 钩子契约与安全语义

- 请求：方法 `hooks/url.rewrites`，参数 `{ "config": { ... }, "context": { "url": "<待转换链接>" } }`；仅当清单声明能力 `url.rewrites` 且插件已启用时由 `PluginService.PreviewURLRewrite` 调用（`host_api >=1.2.0`）。
- 输入校验（宿主在调用任何插件前执行，`ValidatePluginURLRewriteInput`）：非空、去首尾空白后 ≤2048 字节；仅 `http`/`https` 且含主机名；拒绝用户名/密码、片段（`#`）、空白/控制字符/引号（`"` `'` `<` `>` `\` `` ` ``）、路径 `.`/`..` 片段。非法输入在 headless 返回 `invalid_params`，在 CLI 返回错误。
- 成功响应 `result`（严格模式：未知字段、缺失 `rewrites` 数组、多余内容、超过 64 KiB 原始输出一律拒绝）：

  ```json
  {
    "rewrites": [
      {
        "id": "github-archive",
        "category": "archives",
        "label": "GitHub 归档下载加速",
        "description": "通过加速前缀下载 GitHub 仓库归档（zip / tar.gz）。",
        "accelerated_url": "https://proxy.example/https://github.com/owner/repo/archive/main.zip"
      }
    ]
  }
  ```

- 输出校验（`ValidatePluginURLRewriteOutput`）：最多 16 条；`id` 匹配 `^[a-z0-9][a-z0-9._-]{0,63}$` 且唯一；`category` 匹配 `^[a-z][a-z0-9._-]{0,31}$`；`label` 非空、有效 UTF-8、≤120 字节；`description` 有效 UTF-8、≤300 字节，两者均不得含控制字符；`accelerated_url` ≤4096 字节、无空白/控制字符/引号/片段（`#`）、不得与原始链接相同或仅大小写不同。
- `accelerated_url` 仅接受两种形态：
  1. **前缀重写**：`<prefix><原始链接>`；`prefix` ≤1024 字节、以 `/` 结尾、`http`/`https`、含主机名、无凭据/查询（`?`）/片段（`#`）/空白/引号/控制字符/`.`/`..` 路径片段。
  2. **同路径主机替换**：`http`/`https` 链接必须与原始链接保持完全相同的 `EscapedPath` 与查询参数（通常是仅替换主机），同样禁止凭据、片段与 `.`/`..` 路径片段。
- 结果聚合：`PreviewURLRewrite` 按插件 ID 排序依次调用所有已启用并声明 `url.rewrites` 的插件；每条结果由宿主填充 `plugin_id`/`plugin_name`；全局按 `accelerated_url` 去重（先到先得）。任一插件钩子失败或输出无效时整体返回可读错误（含插件名/ID，不含原始技术细节）。
- 只读边界：`url.rewrites` 只用于链接加速预览/复制，**不会**自动修改浏览器网页导航、系统浏览器下载、代理设置或 updater 下载 URL，也不访问网络。入口：CLI `rewrite-url <url> [--json]`、headless `plugins.previewUrlRewrite`、Rust IPC `plugins_preview_url_rewrite` / CPUI「加速链接转换」区。实现见 `desktop/internal/services/plugin_url_rewrite.go`。

## 10. Go 与 Rust 插件 SDK 与开发者流程

### 10.1 Go 插件 SDK

`plugins/sdk/go` 是仅依赖标准库的 Go SDK（模块 `github.com/LONGHEIHEI/LinkPilot/plugins/sdk/go`，包名 `pluginsdk`）：

```go
package main

import (
    "context"
    pluginsdk "github.com/LONGHEIHEI/LinkPilot/plugins/sdk/go"
)

type plugin struct{}

func (plugin) Initialize(ctx context.Context, host *pluginsdk.HostClient, params pluginsdk.InitializeParams) error {
    return nil
}

func (plugin) Handle(ctx context.Context, hook string, params pluginsdk.HookParams) (any, error) {
    if hook != "routing.rules" {
        return nil, fmt.Errorf("不支持的钩子：%s", hook)
    }
    return map[string]any{"rules": []map[string]string{{"match_type": "domain", "value": "example.com"}}}, nil
}

func (plugin) Shutdown(ctx context.Context) error { return nil }

func main() { pluginsdk.MustServe(plugin{}) }
```

SDK 负责 JSONL 读写、并发请求分发、`plugin.initialize`/`plugin.shutdown` 生命周期、`HostClient.Log`/`StorageGet`/`StorageSet` 宿主调用，以及在标准输出只写协议消息（诊断信息写标准错误）。插件**不得**向标准输出打印日志或调试文本。

本地开发与验证：

```powershell
# SDK 与参考插件独立模块（各自有 go.mod；参考插件用 replace ../sdk/go 引用本地 SDK）
cd plugins/sdk/go
go test ./...
cd ../docker-registry-rules
go test ./...
go build -o docker-registry-rules.exe .

# 平台核心、路由服务接入与 CLI 定向测试（desktop/ 下）
cd ../../desktop
go test ./internal/plugins ./internal/services -run 'TestPlugin|TestValidatePluginRoutingOutput|TestNormalizeRoutingRules' -count=1
go test ./cmd/linkpilot-plugins -count=1
```

### 10.2 Rust 插件 SDK

`plugins/sdk/rust` 是零外部依赖的 Rust crate（包名 `linkpilot-plugin-sdk`，导入名 `linkpilot_plugin_sdk`），只用 `std` 与内置的 `JsonValue` 解析/序列化器，可离线构建（`cargo test --offline`）。它实现同一套 v1 语义：`plugin.initialize`、`hooks/<name>`、`plugin.shutdown`、`host/log`、`host/storage.get`/`set`、错误码与 1 MiB 行限制、忽略无效 JSON 行、宿主调用 5 秒超时。

```rust
use linkpilot_plugin_sdk::{
    serve_or_exit, HostClient, HookParams, InitializeParams, JsonValue, Plugin, PluginError,
};

struct MyPlugin;

impl Plugin for MyPlugin {
    fn initialize(&self, host: &HostClient, params: &InitializeParams) -> Result<(), PluginError> {
        if params.plugin.id.is_empty() {
            return Err(PluginError::new("缺少插件 ID"));
        }
        host.log("info", "my-plugin 已初始化")?;
        Ok(())
    }

    fn handle(&self, _host: &HostClient, hook: &str, params: &HookParams) -> Result<JsonValue, PluginError> {
        if hook != "routing.rules" {
            return Err(PluginError::new(format!("不支持的钩子：{hook}")));
        }
        let domain = params.config.get("domain").and_then(JsonValue::as_str).unwrap_or("example.com");
        Ok(JsonValue::object([(
            "rules",
            JsonValue::Array(vec![JsonValue::object([
                ("match_type", JsonValue::from("domain")),
                ("value", JsonValue::from(domain)),
            ])]),
        )]))
    }
}

fn main() {
    serve_or_exit(MyPlugin);
}
```

- `HostClient` 可克隆并传给处理器：`log(level, message)`、`storage_get(key)`（缺失返回 `JsonValue::Null`）、`storage_set(key, &value)`；宿主拒绝时 `PluginError` 携带宿主错误信息。
- 也可用 `HandlerFuncs::new(|host, hook, params| ...)` 闭包适配器；`serve_io` 允许在测试中替换 stdin/stdout。
- 详细说明见 [`plugins/sdk/rust/README.md`](../plugins/sdk/rust/README.md)。

Rust SDK 与示例插件本地验证（cargo 可用时）：

```powershell
cargo test --manifest-path plugins/sdk/rust/Cargo.toml --offline
cargo test --manifest-path plugins/examples/rust-routing-rules/Cargo.toml --offline
cargo build --manifest-path plugins/examples/rust-routing-rules/Cargo.toml --release --offline
```

## 11. Headless JSONL IPC 与 CPUI 插件管理

### 11.1 Headless JSONL 方法

`desktop/internal/headless/plugin_handlers.go` 在现有 JSONL JSON-RPC 服务上注册以下方法（请求与响应均为 `snake_case`）：

| 方法 | 请求参数 | 响应 |
| --- | --- | --- |
| `plugins.list` | `{}` | `{"plugins": [PluginInfo...]}` |
| `plugins.inspect` | `{"id"}` | `PluginInfo` |
| `plugins.install` | `{"source"}` | `PluginInfo`；`source` 为本地插件目录或 zip 路径 |
| `plugins.enable` | `{"id"}` | `PluginInfo` |
| `plugins.disable` | `{"id"}` | `PluginInfo` |
| `plugins.configure` | `{"id", "config"}` | `PluginInfo`；`config` 为严格 JSON 对象 |
| `plugins.uninstall` | `{"id", "restore_config"?}`（兼容 `restoreConfig` 布尔别名） | `{"id", "uninstalled", "restored_targets": [PluginConfigRestoreFile...], "failed_targets": [PluginUninstallFailure...]}`；`restore_config` 默认 `false` |
| `plugins.previewUninstall` | `{"id"}` | `PluginUninstallPreview`：`{"plugin_id", "targets": [PluginUninstallTarget...], "restorable"}` |
| `plugins.repositories` | `{}` | `{"repositories": [PluginRepositoryInfo...]}`（官方仓库始终第一） |
| `plugins.repositoryAdd` | `{"url", "id"?, "name"?}` | `{"repositories": [PluginRepositoryInfo...]}` |
| `plugins.repositoryRemove` | `{"id"}` | `{"repositories": [PluginRepositoryInfo...]}`（不能移除 `official`） |
| `plugins.refreshRepositories` | `{"id"?}` | `{"repositories": [PluginRepositoryInfo...], "warnings": [...]}`；空 `id` 刷新全部 |
| `plugins.catalog` | `{"refresh"?}` | `PluginCatalog`（`repositories`、`plugins`、`warnings`） |
| `plugins.installFromRepository` | `{"id", "version"?}` | `PluginRepositoryInstallResult`（`plugin`、`repository_id`、`repository_name`、`version`、`sha256`、`key_id`、`upgraded`、`previous_version`） |
| `plugins.upgradeFromRepository` | `{"id"}` | `PluginRepositoryInstallResult` |
| `plugins.checkUpdates` | `{}` | `{"updates": [PluginUpdateInfo...]}` |
| `plugins.previewRules` | `{"id", "outbound"}` | `PluginRoutingPreview`（只读，不落盘） |
| `plugins.applyRules` | `{"id", "outbound"}` | `PluginRoutingApplyResult`（新增/重复/冲突数量、规则与最新 `RoutingSnapshot`） |
| `plugins.previewConfig` | `{"id"}` | `PluginConfigPreview`（只读；`files` 含目标、显示路径、宿主包装后的托管块内容、状态 `pending`/`applied`/`drifted`、是否与现文件不同、是否有备份，以及可选的 `conflicts`/`warnings` 格式诊断数组） |
| `plugins.previewUrlRewrite` | `{"url"}` | `PluginURLRewritePreview`：`{"url", "rewrites": [PluginURLRewrite...]}`（只读；调用所有已启用 `url.rewrites` 插件，结果按加速链接去重；空结果返回 `[]`） |
| `plugins.applyConfig` | `{"id", "force"?}` | `PluginConfigApplyResult`（每个目标 `changed`/`backup_created`）；`force` 必须为布尔值，默认 `false` |
| `plugins.restoreConfig` | `{"id", "target"?, "force"?}` | `PluginConfigRestoreResult`（每个目标 `restored`/`restored_original`/`removed_file`）；`target` 为空表示恢复全部已管理目标，否则必须是白名单目标名；`force` 默认 `false` |
| `plugins.logs` | `{"id", "tail_bytes"?}` | `{"id", "log"}` |
| `plugins.trustedKeys` | `{}` | `{"keys": [TrustedKeyInfo...]}` |
| `plugins.trustKey` | `{"key_id", "public_key", "comment"?}` | `{"keys": [TrustedKeyInfo...]}` |
| `plugins.untrustKey` | `{"key_id"}`（兼容旧字段 `id`） | `{"keys": [TrustedKeyInfo...]}` |

约束与错误语义：

- 请求校验失败返回 `CodeInvalidParams`（`data.kind = "invalid_params"`）：插件 ID 需匹配 `^[a-z0-9]([a-z0-9._-]{1,62}[a-z0-9])?$`、长度 3–64 且不含 `..`；`key_id` 需匹配 `^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$`；`source` 必须是非空本地路径（无 NUL，最长 4096）；`outbound` 非空、最长 128 且不含控制字符；`config` 必须是单个 JSON 对象且不超过 1 MiB（数字保留精度）；`tail_bytes` 默认 64 KiB，范围 1–4194304；签名公钥必须为 32 字节 Ed25519 公钥的标准 Base64；`plugins.previewUrlRewrite` 的 `url` 必须通过 `ValidatePluginURLRewriteInput`（`http`/`https`、无凭据/片段/空白/控制字符/引号/`.`/`..` 路径片段，≤2048 字节），否则 `invalid_params`；`plugins.uninstall.restore_config` 必须是布尔值；仓库 URL 与仓库 ID 遵循第 12 节规则（`id`/`name` 可省略；`official` 为保留 ID）；`plugins.installFromRepository.version` 省略或空串表示自动选择最新兼容非撤回版本。
- 领域错误经 `serviceError` 映射为 `CodeServiceError`，保持路径脱敏与面向用户的错误信息；不会吞掉服务错误或返回原始敏感路径。
- `plugins.previewRules` 只读且不改变任何设置或路由；`plugins.applyRules` 只在显式调用时合并规则，且仅当 `added > 0` 时补发 `routing.changed` 与 `settings.changed` 事件。现有规则始终优先，重复/冲突不会覆盖用户规则；不存在任何隐式路由变更。
- `plugins.previewConfig` 只读并返回格式 `conflicts`/`warnings`（不泄露用户配置值）；`plugins.applyConfig` 与 `plugins.restoreConfig` 只在显式调用时写入/恢复白名单用户配置文件；`force` 是严格布尔值；`target` 需匹配 `^[a-z][a-z0-9_]{1,31}$`，非白名单目标由服务返回 `CodeServiceError`（不会读写任意路径）。配置格式冲突即使 `force=true` 也拒绝；配置写入/恢复失败（如漂移冲突、格式冲突、符号链接、备份失败）通过 `serviceError` 保持可读错误信息并脱敏路径。
- `plugins.previewUrlRewrite` 只读：不写入任何文件、不访问网络、不修改浏览器或系统代理/路由；插件输出经 `ValidatePluginURLRewriteOutput` 严格校验；未启用或未声明 `url.rewrites` 的插件不参与；无匹配时 `rewrites` 为 `[]`。
- `plugins.install` 仅走本地路径校验与 `PluginService.Install`，不发起网络请求、不下载 URL，安装后的插件默认停用。`plugins.previewUninstall` 只读；`plugins.uninstall` 的 `restore_config` 默认 `false`，仅当显式为 `true` 时在卸载前恢复已应用配置/托管块并返回 `restored_targets` 与 `failed_targets`；任一恢复目标失败时保留插件安装状态、配置记录和备份并返回 `uninstalled: false` 与失败详情，便于重试。`plugins.installFromRepository` / `plugins.upgradeFromRepository` 安装成功后新装插件仍默认停用，升级保持既有启停状态，且不会自动应用配置或规则。
- 仓库相关方法（`plugins.repositories`、`plugins.repositoryAdd`、`plugins.repositoryRemove`、`plugins.refreshRepositories`、`plugins.catalog`、`plugins.installFromRepository`、`plugins.upgradeFromRepository`、`plugins.checkUpdates`）只在显式调用时访问网络；没有后台轮询。刷新失败保留上次成功缓存并通过 `warnings` 报告；让出在线仓库后离线仍可基于缓存查看目录/检查更新，下载时仍需可达的包地址。

### 11.2 Rust IPC 与 CPUI

- `ui/crates/linkpilot-ipc` 提供插件 wire 类型、客户端方法（`plugins_list`、`plugins_trusted_keys` 解包为 `Vec`；其余方法与上表响应一致）、本地校验辅助（与 headless 校验保持一致）、mock backend 支持与生命周期/校验测试。
- `ui/crates/linkpilot-ui` 新增「插件管理」页（`Page::Plugins`，键 `plugins`，别名 `plugin`/`extensions`，位于诊断与设置之间）：
  - 已安装列表展示名称、版本、描述、状态/启用状态与错误摘要；覆盖加载、空列表、错误重试、停用与崩溃/出错状态提示。
  - 本地路径安装（目录或 zip），安装失败显示详情；启停、卸载（确认弹窗）与配置保存均通过 IPC 完成并在操作中/失败时保持可用状态。
  - 配置表单由 `config_schema` 的受支持子集动态生成（布尔、字符串/枚举、整数、小数、字符串数组），本地校验规则与 Go 后端一致；未渲染的自定义配置键尽力原样保留，最终仍由后端严格校验。
  - 分流规则区提供出口输入、只读预览与新增/重复/冲突统计差异；只有用户在确认弹窗中显式确认后才调用 `plugins.applyRules`。若路由页存在未保存本地编辑，应用后提示刷新核对而不是覆盖本地草稿。
  - 当插件声明 `config.files` 时显示「系统配置文件」区：手动触发只读预览，展示目标显示路径、状态（待应用/已应用/已修改）、建议内容与标签、每目标恢复按钮及全部预览/应用/恢复操作；应用与恢复均需确认弹窗，并可在弹窗中勾选强制覆盖已修改文件；成功后刷新预览并保留结果提示，切换插件/刷新/保存配置/卸载时失效旧预览与状态。
  - 通用「加速链接转换」区（与具体插件无关，仅消费 `plugins.previewUrlRewrite`）：粘贴链接 → 只读预览已启用插件返回的加速链接建议（插件名、标签、说明、可选中单行地址、复制按钮）→ 复制到剪贴板；覆盖本地校验失败错误、空结果提示、加载中与请求竞态失效（旧回复被忽略）状态；附双语边界说明（仅按粘贴链接生成可复制地址，不改写浏览器导航或更新器下载）。
  - 仓库区列出官方与第三方仓库（官方/缓存标签、元数据、插件数量），支持添加第三方仓库（URL 与可选 ID/名称，本地校验与后端一致）、移除第三方仓库、刷新并显示缓存/离线警告；目录区展示合并后的插件列表、已安装/可更新标签、可用且兼容的非撤回版本选择以及一键安装/升级；更新区检查已安装插件更新并展示升级可用性或原因。
  - 卸载确认弹窗打开时只读调用 `plugins.previewUninstall`，展示可恢复的配置/托管块目标、状态、备份可用性与可恢复标记；用户可勾选卸载前恢复配置（默认关闭），卸载结果区分已恢复目标与失败目标，恢复失败时保留插件并展示可重试原因。
  - 日志区按需读取尾部日志；签名信任密钥区支持新增、列出与确认取消信任。
  - 所有可见文案使用 `tr(lang, zh, en)` 双语；页面仅通过 IPC 请求后端操作，不在 UI 进程执行网络或系统变更。

新增钩子或权限时必须同步更新：协议文档（`protocol/plugins/v1/README.md`）、`desktop/internal/plugins` 的清单/运行时常量与输出校验、`desktop/internal/services` 的领域接入（如 `plugin_config.go` / `plugin_gitconfig.go` 的 `config.files` 生命周期与 `plugin_url_rewrite.go` 的 `url.rewrites` 接入）、`protocol/plugins/v1` 契约示例、`plugins/sdk/go` 与 `plugins/sdk/rust` 支持、CLI/UI/headless IPC（若产品面需要）与相应测试；禁止在 UI 或 desktop 另写一套规则匹配/DNS 策略/配置路径映射近似逻辑。`config.files` 目标白名单与路径映射的唯一事实来源是 `desktop/internal/services/plugin_config.go`，`url.rewrites` 输入/输出校验的唯一事实来源是 `desktop/internal/services/plugin_url_rewrite.go`；Rust IPC/CPUI 只消费后端返回的 `display_path`、状态、内容与加速链接，不自行解析用户目录或重写链接。

## 12. 静态插件仓库、一键安装/升级与卸载恢复

### 12.1 拓扑与存储

- 内置**官方仓库**：ID 固定为 `official`（保留 ID，用户不能添加或移除），默认索引地址 `https://github.com/LONGHEIHEI/LinkPilot/releases/latest/download/linkpilot-plugin-repository.json`，由发布工作流随安装包上传到 GitHub Release 与 CNB。官方仓库永远排在首位。
- **第三方仓库**：由用户显式添加（URL、可选 ID/名称），按添加顺序存储并参与目录合并。不能移除官方仓库；重复 ID 或重复 URL（规范化后）被拒绝；ID 省略时由 URL 主机派生。合并冲突优先级固定为**官方仓库优先，其后按用户添加顺序**，先出现的条目生效（结果确定且与刷新顺序无关）；被遮蔽的条目不会作为第二个版本来源。
- 仓库配置、缓存与下载临时文件都位于插件数据根下的 `repositories/`：`config.json` 保存第三方仓库列表（版本化 JSON，原子替换，严格权限 `0600`），`cache/<repo-id>/index.json` 与 `cache/<repo-id>/meta.json` 保存上次成功索引与 ETag/Last-Modified 元数据，`downloads/` 存放下载中的隔离临时 zip。缓存写入前必须先通过索引校验，写入失败或索引非法时保留旧缓存。
- 刷新仅在显式调用 `repo-refresh` / `plugins.refreshRepositories` / `plugins.catalog(refresh=true)` 等操作时发生，**没有后台轮询**；刷新或下载失败不改变已有缓存。离线时可继续读取缓存查看目录/更新检查，但安装/升级仍需能下载对应包。

### 12.2 仓库 URL 与网络策略

- 仓库 URL 与包 URL 必须为绝对 `http`/`https` URL，最长 2048 字节；仅本机回环（`localhost`、`127.0.0.1`、`::1` 等回环 IP）允许 `http://`，其余必须是 `https://`。拒绝内嵌凭据（如 `user:password@`）、片段（`#`）、协议相对路径、空白/反斜杠、非 http(s) 协议以及路径中的 `.`/`..` 穿越片段。
- 索引中的包 URL 可为绝对 URL，也可相对索引 URL（含重定向后的最终 URL）解析；解析后仍执行同一 URL 策略，因此不能通过相对路径逃逸到非 https 外域或回环 http 降级之外的目标。
- HTTP 客户端按用途设置独立超时：索引拉取 30 秒、包下载 5 分钟（上下文可提前取消）；连接/响应头/TLS 均有独立超时。重定向最多 5 跳，每跳都校验 `http`/`https` 及上述 URL 策略，禁止从 `https` 降级到非回环 `http`。
- 索引支持条件 GET：缓存有 ETag/Last-Modified 时发送 `If-None-Match`/`If-Modified-Since`，`304 Not Modified` 复用缓存并更新元数据；仅当 200 响应体通过完整校验后才原子替换缓存。
- 大小上限：索引最大 2 MiB；插件包最大 128 MiB（同时受目录声明的 `size_bytes` 约束）。下载使用有界读取，超限立即失败并清理临时文件。

### 12.3 仓库索引格式（`linkpilot-plugin-repository-v1`）

顶层 JSON 对象（未知字段一律拒绝，只允许单个对象，UTF-8）：

```json
{
  "schema_version": 1,
  "schema": "linkpilot-plugin-repository-v1",
  "metadata": {
    "id": "official",
    "name": "LinkPilot Official Plugins",
    "description": "Official LinkPilot plugin packages.",
    "homepage": "https://github.com/LONGHEIHEI/LinkPilot",
    "maintainer": "LinkPilot",
    "updated_at": "2027-01-01T00:00:00Z"
  },
  "plugins": [
    {
      "id": "linkpilot.pkg-mirrors",
      "name": "Package Mirrors",
      "description": "pip/uv/cargo mirror configuration suggestions.",
      "homepage": "https://github.com/LONGHEIHEI/LinkPilot",
      "versions": [
        {
          "version": "1.1.0",
          "host_api": ">=1.1.0 <2.0.0",
          "published_at": "2027-01-01T00:00:00Z",
          "changelog": "Optional release notes.",
          "yanked": false,
          "packages": [
            {
              "os": "windows",
              "arch": "amd64",
              "url": "linkpilot-plugin-linkpilot.pkg-mirrors-1.1.0-windows-amd64.zip",
              "sha256": "<64 lowercase hex>",
              "size_bytes": 123456,
              "signature": {
                "key_id": "linkpilot-release",
                "algorithm": "ed25519",
                "signature": "<base64 or hex 64-byte Ed25519 signature>"
              }
            }
          ]
        }
      ]
    }
  ]
}
```

- `schema_version` 必须为 `1`，`schema` 必须为 `linkpilot-plugin-repository-v1`。索引为严格 JSON：任何未知字段、缺失必填字段、重复键/重复 ID/重复版本/重复平台条目、非 UTF-8 或非单个 JSON 对象都会被拒绝；解析后 `plugins` 按 `id` 升序、每个插件的 `versions` 按 SemVer 降序规范化，便于稳定展示。
- `metadata`：`id` 3–64 字符且匹配 `^[a-z0-9]([a-z0-9._-]{0,62}[a-z0-9])?$`（不含 `..`）；`name`/`maintainer` 必填且 ≤120 字节；`description` ≤1000 字节；`homepage` 可选但若提供必须为合法 http(s) URL；`updated_at` 必填 RFC3339 时间。文本字段不得含控制字符。
- 插件条目：最多 256 个插件；`id` 必须匹配插件 ID 规则（3–64、`^[a-z0-9]([a-z0-9._-]{1,62}[a-z0-9])?$`、不含 `..`，防止路径穿越）；`name` 必填 ≤120 字节，`description` ≤1000 字节，`homepage` 规则同上；版本列表 1–64 个。
- 版本条目：`version` 必须为合法 SemVer（无首尾空白，同插件内不能重复）；`host_api` 必须为合法 SemVer 约束；`published_at` 可选 RFC3339；`changelog` 可选 ≤4096 字节；`yanked` 可选布尔（默认 `false`，被撤回版本不参与自动选版与升级提示）；`packages` 为 1–16 个平台包。
- 平台包：`os` 只允许 `windows`、`linux`、`darwin`、`any`；`arch` 只允许 `amd64`、`arm64`、`386`、`arm`、`any`；同一版本内 `os/arch` 不能重复；`sha256` 必须为 64 位小写十六进制；`size_bytes` 为 1–134217728（128 MiB）；`url` 按 12.2 节解析并规范化；`signature` 可选，提供时 `algorithm` 必须为 `ed25519`，`key_id` 遵循信任库 key id 规则，`signature` 为 64 字节 Ed25519 签名的标准 Base64、Raw Base64 或十六进制编码。
- 未知字段处理：顶层、metadata、插件、版本、包与签名对象一律**严格拒绝未知字段**，为后续扩展保留显式 schema 版本升级路径。
- 索引中不包含任何可执行脚本或宿主可执行语义；包内 `plugin.json` 与可执行文件仍须经过既有插件包校验、摘要计算与签名信任链。

### 12.4 签名语义（两种独立摘要）

- **目录内联签名**（包内 `signature.json`）：沿用既有格式 `{"version":1,"algorithm":"ed25519","key_id":"...","signature":"<base64>"}`，签名字节为 `linkpilot-plugin-v1\n<package content digest>`，其中内容摘要由既有 `ComputePackageDigest` 对包内文件按排序后的名称与内容计算；用于既有本地包安装与信任库校验。
- **目录分离签名**（仓库索引 `packages[].signature`）：用于在下载和解包前验证 zip 文件本身，签名字节为 `"linkpilot-plugin-package-v1\n" + <zip 文件 SHA-256 小写十六进制>`（`PackageFileSignatureMessage`）。`key_id` 必须在用户信任库或内置官方发布密钥（`linkpilot-release`）中存在且公钥验证通过；其他未知 signer 一律拒绝（不会自动信任）。摘要不匹配、大小不匹配、签名无效或解包后 `plugin.json` 的 `id`/`version`/`host_api` 与目录条目不一致时安装/升级失败。
- 签名策略：索引条目携带签名时始终验证；环境变量 `LINKPILOT_PLUGIN_REQUIRE_SIGNATURE=1`/`true` 时无签名的包也会被拒绝。签名密钥为空时构建工具生成未签名索引与包（工作流明确记录并继续发布），配置密钥后生成内联 `signature.json` 与索引分离签名。
- 下载校验顺序：先完成 URL 策略与重定向检查，再按 `size_bytes` 有界读取到 `downloads/` 临时文件，核对精确字节数与 SHA-256，执行分离签名验证，然后交给既有 `Manager` 解包/清单校验/安装流水线（继续复用 zip-slip、包大小/文件数与权限校验），最后才提交版本目录；任何一步失败都会清理临时文件并回滚已启动的新版本。

### 12.5 安装、升级与回滚

- `plugins.installFromRepository` / CLI `repo-install`：从合并目录按插件 ID 解析目标版本（省略版本时选择最新兼容当前 host API、当前平台包可用且未撤回的版本）；下载并校验后走既有 `Manager.InstallWithOptions` 期望 ID/版本/host_api 校验。新安装默认停用，不自动启用，也不应用配置/规则。
- 升级判定（`plugins.checkUpdates` / CLI `updates`）：仅当目录存在严格更高的 SemVer、存在当前平台包且 `host_api` 兼容当前宿主时标记可升级；`yanked` 版本不参与自动升级，若当前候选因撤回或 `host_api` 不兼容/平台缺失被排除则返回明确原因（`no_catalog_entry`、`no_newer_version`、`yanked`、`host_api_incompatible`、`platform_unavailable`、`invalid_installed_version`）。不会自动降级；本地 zip 安装的插件按相同 ID 参与升级匹配。
- 升级行为：对已启用插件，先在候选版本上启动并验证，成功后才原子替换版本目录并重启到新版本；保留配置、私有状态、数据与配置托管块记录，保持“停用仍停用、启用仍启用”。若新版本启动/校验失败则回滚到旧版本与旧运行状态（启用插件回到旧版本运行），并返回错误。升级成功后若插件原先停用，不启动；不自动应用配置/规则。
- 卸载恢复（`plugins.previewUninstall` / `plugins.uninstall` 的 `restore_config`）：预览列出该插件所有托管配置目标（`npmrc`/`pip_conf`/`uv_toml`/`cargo_config`/`git_config` 中的已应用目标），包含显示路径、状态、备份是否可用、是否可恢复、是否托管块及原因；非 git 托管块目标块完好时视为 applied 且可恢复（块外用户编辑不影响可恢复性），块缺失/被改时标记 drifted 且不可无强制恢复。默认 `restore_config=false` 行为不变，直接卸载插件，不恢复配置；显式 `restore_config=true` 时复用 `plugin_config.go` 的恢复逻辑（所有目标的托管块只移除本插件块并保留用户其余内容；旧整文件记录兼容）在卸载前恢复所有已管理目标，并返回 `restored_targets` 与 `failed_targets`。
- 恢复失败处理：任一目标恢复失败（如漂移、权限、符号链接、备份不可用）时 `uninstalled=false`，保留插件安装、配置记录与备份并列出所有 `failed_targets`（含 `target`、`display_path` 与可读原因），已成功的恢复目标记录在 `restored_targets`；用户可修正冲突后重试。若全部成功才真正卸载插件并清理其数据；CLI `uninstall --restore-config` 与 CPUI 卸载弹窗均显示该报告。

### 12.6 构建工具与发布工作流

- `desktop/cmd/plugin-repo-build` 从 `plugins/`（或指定 `-plugins-dir`）发现插件目录（含 `plugin.json`，跳过 `.git`/`target`/`vendor`/`node_modules`/`bin`/`obj` 且不继续下钻已发现插件目录），按 `-targets` 构建二进制（默认宿主 `GOOS/GOARCH`；Go 插件用 `go build -trimpath -buildvcs=false -ldflags=-s -w -buildid= -trimpath` 且 `CGO_ENABLED=0`，Rust 插件用 `cargo build --release --offline`），可叠加插件目录下 `package/` 的额外文件（拒绝符号链接/路径冲突并限制 256 文件、32 MiB 总量、16 MiB 单文件）。
- 输出确定性 zip：文件名 `linkpilot-plugin-<plugin-id>-<version>-<os>-<arch>.zip`，固定时间戳与排序条目，可执行文件权限 `0755`、其他文件 `0644`，根目录包含 `plugin.json`、对应平台二进制与可选资源。索引 `linkpilot-plugin-repository.json` 默认使用相对包文件名作为 `url`；提供 `-package-base-url` 时写入以该绝对 URL 目录为前缀的绝对包 URL（GitHub Release 等重定向托管的索引必须使用绝对 URL，避免客户端解析到重定向后的临时资产地址），计算每个 zip 的 `size_bytes` 与 `sha256`，并调用 `plugins.ParseRepositoryIndex` 自检生成结果。
- 签名：`-plugins-dir` 非空时读取环境变量 `LINKPILOT_UPDATE_MANIFEST_ED25519_PRIVATE_KEY`（经 envcompat 兼容 `HYPOMUX_*`/无前缀旧名；空值表示禁用签名）。签名时同时生成包内 `signature.json`（既有内容摘要语义，供既有 `Manager` 校验）与索引中每个包的分离签名（`PackageFileSignatureMessage`，`key_id` 由 `-key-id` 指定，默认 `linkpilot-release`）；未设置密钥时不生成签名且退出码成功。
- 其他参数：`-output`（必填）、`-repo-id`（默认 `official`）、`-repo-name`、`-repo-description`、`-repo-homepage`、`-repo-maintainer`、`-updated-at`、`-published-at`、`-changelog`。生成包与索引先写临时文件再原子重命名；失败不留下不完整产物。
- 发布工作流（`.github/workflows/cpui-release.yml`，仅由 `main` 上 `v*` tag 触发）：构建安装包并验证后，运行 `go -C desktop run ./cmd/plugin-repo-build -plugins-dir ../plugins -output <runner temp>/cpui-release/plugin-repo -targets windows/amd64 -repo-id official ... -key-id $PLUGIN_KEY_ID -package-base-url https://github.com/<owner>/<repo>/releases/download/<tag>/`；工作流 PowerShell 校验索引 schema、包 URL 必须指向当前版本 Release 下的直接文件名、文件存在、精确大小与 SHA-256，配置签名密钥时额外校验每个包的 `key_id`/`algorithm`/非空签名与签名存在的约束（密钥缺省时按未签名构建并继续）。插件索引与 `linkpilot-plugin-*.zip` 与安装器一起作为构建产物上传，并在发布 job 中与安装器、包清单、`SHA256SUMS.txt` 一并上传到 GitHub Release 与 CNB 并回读校验。工作流不会在本地或测试中被触发，也不做任何真实发布操作。
- 本地仓库管理示例（全部使用隔离数据目录）：

```powershell
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile repo-list
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile repo-add http://127.0.0.1:8080/linkpilot-plugin-repository.json --id local-test --name "Local Test"
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile repo-refresh local-test
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile catalog
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile repo-install linkpilot.pkg-mirrors
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile updates
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile repo-upgrade linkpilot.pkg-mirrors
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile preview-uninstall linkpilot.pkg-mirrors
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile --config-root C:\temp\lp-configroot uninstall linkpilot.pkg-mirrors --restore-config
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile repo-remove local-test
```

- 定向测试（隔离临时目录与本地 `httptest` 服务器，不访问真实网络/用户数据）：

```powershell
cd desktop
go test ./internal/plugins ./internal/services ./internal/headless -run 'Test.*(Plugin|Repository)' -count=1
go test ./cmd/plugin-repo-build ./cmd/linkpilot-plugins -count=1
```
