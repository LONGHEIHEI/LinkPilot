# LinkPilot 插件目录

本目录包含插件 SDK、参考插件与示例插件。平台规范、安全模型与完整接入说明见 [`docs/plugins.md`](../docs/plugins.md)，线协议见 [`protocol/plugins/v1/README.md`](../protocol/plugins/v1/README.md)。

运行时默认在启用插件空闲 120 秒后自动停止进程（状态 `idle`，下次钩子调用按需重新启动；`IdleTimeout` 或 `LINKPILOT_PLUGIN_IDLE_TIMEOUT_SECONDS=0` 可禁用）。Windows 上每个插件受 Job Object 约束（进程树随关闭终止、默认 256 MiB 提交内存上限可配置 16–4096 MiB、活动进程上限 8）；非 Windows 使用独立进程组清理进程树，不强制执行内存上限。崩溃后默认滚动 60 秒内最多启动 3 次，可通过选项或 `LINKPILOT_PLUGIN_*` 环境变量调整；详见 `docs/plugins.md` 第 5.1 节。

## 目录

| 路径 | 说明 |
| --- | --- |
| `sdk/go/` | Go 插件 SDK（模块 `github.com/LONGHEIHEI/LinkPilot/plugins/sdk/go`，包 `pluginsdk`，仅用标准库） |
| `sdk/rust/` | Rust 插件 SDK（crate `linkpilot-plugin-sdk`，零外部依赖，内置 JSON 解析/序列化，可离线构建） |
| `docker-registry-rules/` | Go 参考插件 **Docker Registry Rules**（ID `linkpilot.docker-registry-rules`），通过 `routing.rules` 钩子提供镜像仓库域名规则 |
| `examples/rust-routing-rules/` | Rust 示例插件 **Rust Routing Rules**（ID `linkpilot.rust-routing-rules`），通过 `routing.rules` 钩子提供 crates.io、npm/jsDelivr 与 Go 模块代理域名规则 |
| `github-download/` | Go 插件 **GitHub Download Accelerator**（ID `linkpilot.github-download`，`host_api >=1.2.0 <2.0.0`），通过 `url.rewrites` 为 Release 附件/归档/Raw/Gist Raw/Codeload 下载链接生成加速前缀重写；可选 `routing.rules` 域名分流默认关闭 |
| `git-clone/` | Go 插件 **Git Clone Accelerator**（ID `linkpilot.git-clone`，版本 `2.1.0`，`host_api >=1.2.0 <2.0.0`），通过 `config.files` 目标 `git_config`（需 `config_files` 权限）在 `~/.gitconfig` 建议托管块：`insteadOf` 让 clone/fetch 走加速前缀，默认 `protect_push` 生成 `pushInsteadOf` 让 push 直连原主机；可选 `routing.rules` 域名分流默认关闭 |
| `npm-registry/` | Go 插件 **NPM Registry**（ID `linkpilot.npm-registry`，版本 `1.1.0`，`host_api >=1.1.0 <2.0.0`），主要行为是 `.npmrc` 镜像地址切换（`config.files`，需 `config_files` 权限）；可选 registry 域名分流 `include_routing` 默认关闭 |
| `pkg-mirrors/` | Go 插件 **Package Mirrors**（ID `linkpilot.pkg-mirrors`，版本 `1.1.0`，`host_api >=1.1.0 <2.0.0`），主要行为是 pip/uv/cargo 镜像地址切换（`config.files`，需 `config_files` 权限）；可选域名分流 `include_routing` 默认关闭 |

## 参考插件、示例插件与内置功能插件

`docker-registry-rules` 默认返回 14 条常用容器镜像仓库域名规则（Docker Hub、GHCR、Quay、Kubernetes 仓库与公共 ECR），配置项为 5 个分组布尔开关（默认全部开启）与 `extra_domains`（最多 64 项）。插件本身只读、不申请任何权限，不会访问网络或写入 LinkPilot 配置。

`examples/rust-routing-rules` 默认返回 11 条开发者包仓库/CDN 域名规则（crates.io、npm/jsDelivr、Go 模块代理），配置项为 3 个分组布尔开关与 `extra_domains`（最多 64 项），初始化时通过 `host.log` 写一条日志，验证宿主反向方法。插件只读、不申请权限。

`github-download`（版本 `2.0.0`）主要行为是通过 `url.rewrites` 将受支持的 GitHub 下载链接（`github.com` Release 附件与归档/Raw、`release-assets.githubusercontent.com`、`raw.githubusercontent.com`、`gist.githubusercontent.com`/`gist.github.com` Raw、`codeload.github.com` 归档）重写为 `<acceleration_prefix><原链接>`；加速前缀默认为空（不生成结果），仅接受可信 `http`/`https` 前缀。结果只用于链接加速预览/复制（CLI `rewrite-url`、headless `plugins.previewUrlRewrite`、CPUI「加速链接转换」），不修改浏览器网页导航或应用内更新器下载。可选域名分流 `include_routing` 默认关闭，开启后按 `include_web`（网页/静态资源，含 `github.com`、`github.githubassets.com`、`avatars.githubusercontent.com`、`camo.githubusercontent.com`、`user-images.githubusercontent.com`、`private-user-images.githubusercontent.com`、`gist.github.com` 等）、`include_api`（`api.github.com` 等）、`include_download`（`codeload.github.com`、`raw.githubusercontent.com`、release/objects/media 等）与 `include_clone`（`github.com`、`codeload.github.com`）分组生成规则，另支持 `extra_domains`（最多 64 项）。插件只读、不申请权限。

`git-clone`（版本 `2.1.0`）主要行为是通过 `config.files` 目标 `git_config` 建议宿主托管的 `~/.gitconfig` 块：配置 `acceleration_prefix`（全局）与 `host_prefixes`（`host=prefix`，最多 16 项），选择 `accelerate_github`（默认开启）与 GitLab/Gitee/Bitbucket/其他常见主机/`custom_hosts`（默认关闭或为空），按前缀分组生成 `[url "<prefix>"]` 与 `insteadOf = https://<host>/` 让 clone/fetch 走加速前缀；`protect_push` 默认 `true`，为每个加速主机额外生成 `[url "https://<host>/"]` 与 `pushInsteadOf = https://<host>/`，使 push 直连原主机而不经过加速前缀（若前缀与主机原始 URL 节相同则合并，输出排序/去重确定）；`manage_git_config` 默认 `true`。**安全提示与残余边界**：push 凭据仍会发送给原主机；fetch 默认不带认证，但若仓库 URL 内嵌凭据，`insteadOf` 会连同凭据一起重写到第三方前缀，因此仍仅应使用可信前缀；关闭 `protect_push` 后 push 与 HTTPS 认证流量也会发往加速前缀，插件会在配置块开头写入显式警告注释，schema/文档也会警告；Git 对显式配置的 `remote.<name>.pushurl` 仍按 `insteadOf` 重写而不采用 `pushInsteadOf`，这类仓库应避免显式 HTTPS pushurl 或改用 SSH 直连。必须显式预览/应用，宿主自动备份并支持恢复移除托管块（卸载不会自动清理，需在卸载前恢复）。可选域名分流 `include_routing` 默认关闭，开启后覆盖 GitHub、GitLab、Gitee、Bitbucket 与其他常见 Git 托管平台（`include_github`、`include_gitlab`、`include_gitee`、`include_bitbucket`、`include_other_hosts`）与 `extra_domains`（最多 64 项）。插件只读；仅声明 `config_files` 权限以通过 `config.files` 提出建议，不自行写文件或修改路由。

`npm-registry` 支持 `npmmirror`、`npmjs` 或自定义 registry（拒绝凭据/查询参数/片段），以及最多 32 项 `@scope=URL`；`manage_npmrc` 默认开启时通过 `config.files` 建议目标 `npmrc` 的托管块正文（镜像地址切换），宿主将其合并进现有 `.npmrc` 并保留用户其他行（同键不同值冲突、同值仅提示）；可选 `include_routing` 默认关闭，开启后才通过 `routing.rules` 建议 registry 主机名规则（另有 `extra_domains`）。插件只生成建议，写入、备份与恢复由宿主在预览和显式操作后完成。

`pkg-mirrors` 支持 Python 镜像（`tuna`、`aliyun`、`ustc`、`official`、`custom`）与 Rust 镜像（`rsproxy`、`ustc`、`tuna`、`official`、`custom`）；`manage_pip`、`manage_uv`、`manage_cargo` 默认开启，分别建议目标 `pip_conf`、`uv_toml`、`cargo_config` 的托管块正文（镜像地址切换），宿主按 pip INI / TOML 格式合并进现有文件并保留用户内容（重复 section/普通表/键、uv 重复 `default = true` 等冲突会阻止应用且不可强制绕过；重复 `[[index]]` 数组表允许）；可选 `include_routing` 及 `include_python_routing` / `include_rust_routing` 默认关闭，仅启用后生成镜像域名规则（另有 `extra_domains`）。插件只生成建议，不自行写入任何配置或路由。

插件包要求：根目录包含 `plugin.json` 与 `runtime.command` 指定的可执行文件（Go 插件 Windows 为 `<command>.exe`，Rust 示例插件为 `rust-routing-rules.exe`；Linux/macOS 同名无后缀；宿主在 Windows 会自动解析 `.exe`）。插件包也可打包为 zip。

## 插件仓库与一键安装/升级

静态插件仓库格式（`linkpilot-plugin-repository-v1`）、URL/签名策略、缓存与离线行为、安装/升级回滚、卸载前配置恢复、构建工具与发布工作流详见 [`docs/plugins.md`](../docs/plugins.md) 第 12 节与 [`protocol/plugins/v1/README.md`](../protocol/plugins/v1/README.md)。本地可用 `desktop/cmd/plugin-repo-build` 从本目录生成官方仓库包与索引（未设置 `LINKPILOT_UPDATE_MANIFEST_ED25519_PRIVATE_KEY` 时生成未签名索引）：

```powershell
# 在 desktop/ 下；插件目录固定为 ../plugins，输出使用临时目录
go run ./cmd/plugin-repo-build -plugins-dir ../plugins -output C:\temp\plugin-repo -targets windows/amd64
# 生成的 C:\temp\plugin-repo\linkpilot-plugin-repository.json 可配合本地静态服务器使用：
# linkpilot-plugins repo-add http://127.0.0.1:8080/linkpilot-plugin-repository.json
```

仓库管理、目录/更新查询与带恢复卸载的 CLI 示例（均使用隔离 `--data-dir`/`--config-root`）：

```powershell
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile repo-list
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile repo-refresh
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile catalog
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile repo-install linkpilot.pkg-mirrors
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile updates
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile repo-upgrade linkpilot.pkg-mirrors
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile preview-uninstall linkpilot.pkg-mirrors
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile --config-root C:\temp\lp-configroot uninstall linkpilot.pkg-mirrors --restore-config
```

CPUI「插件管理」页对应提供仓库列表/添加/移除/刷新、合并目录与一键安装/升级、更新检查，以及卸载确认弹窗中的可恢复目标预览与“卸载前恢复配置”选项（默认关闭）。所有仓库/安装/升级/卸载恢复操作都通过 headless IPC/`linkpilot-ipc` 完成，不会自动启用插件或应用配置/规则。

## 构建与测试

```powershell
# Go SDK、参考插件与内置功能插件（各自在对应目录执行）
cd plugins/sdk/go
go test ./...

cd ../docker-registry-rules
go test ./...
go build -o docker-registry-rules.exe .

cd ../github-download && go test ./... && go build -o github-download.exe .
cd ../git-clone && go test ./... && go build -o git-clone.exe .
cd ../npm-registry && go test ./... && go build -o npm-registry.exe .
cd ../pkg-mirrors && go test ./... && go build -o pkg-mirrors.exe .

# Rust SDK 与 Rust 示例插件（离线可用，无 crates.io 依赖）
cargo test --manifest-path plugins/sdk/rust/Cargo.toml --offline
cargo test --manifest-path plugins/examples/rust-routing-rules/Cargo.toml --offline
cargo build --manifest-path plugins/examples/rust-routing-rules/Cargo.toml --release --offline
```

在 `docker-registry-rules/` 下构建出的目录（含 `plugin.json` 与可执行文件）可直接作为插件包安装。Rust 示例插件需要将 `plugin.json` 与 `plugins/examples/rust-routing-rules/target/release/rust-routing-rules.exe` 复制到同一临时包目录：

```powershell
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile install plugins\docker-registry-rules
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile enable linkpilot.docker-registry-rules
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile preview-rules linkpilot.docker-registry-rules --outbound direct
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile apply-rules linkpilot.docker-registry-rules --outbound direct

# Rust 示例插件（临时包目录，隔离数据目录）
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile install C:\temp\rust-routing-rules-package
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile enable linkpilot.rust-routing-rules
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile --json preview-rules linkpilot.rust-routing-rules --outbound direct

# 配置文件建议插件（使用 --config-root 隔离用户配置目录，绝不触碰真实 ~/.npmrc 等）
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile --config-root C:\temp\lp-configroot install plugins\npm-registry
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile --config-root C:\temp\lp-configroot enable linkpilot.npm-registry
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile --config-root C:\temp\lp-configroot preview-config linkpilot.npm-registry
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile --config-root C:\temp\lp-configroot apply-config linkpilot.npm-registry
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile --config-root C:\temp\lp-configroot restore-config linkpilot.npm-registry --target npmrc

# Package Mirrors 同理（目标 pip_conf / uv_toml / cargo_config）
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile --config-root C:\temp\lp-configroot install plugins\pkg-mirrors
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile --config-root C:\temp\lp-configroot enable linkpilot.pkg-mirrors
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile --config-root C:\temp\lp-configroot preview-config linkpilot.pkg-mirrors

# Git Clone（目标 git_config，config-root 下写入 <DIR>/.gitconfig，绝不触碰真实 ~/.gitconfig）
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile --config-root C:\temp\lp-configroot install plugins\git-clone
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile --config-root C:\temp\lp-configroot enable linkpilot.git-clone
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile --config-root C:\temp\lp-configroot preview-config linkpilot.git-clone
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile --config-root C:\temp\lp-configroot apply-config linkpilot.git-clone
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile --config-root C:\temp\lp-configroot restore-config linkpilot.git-clone --target git_config

# GitHub Download 链接加速预览（只读；先在配置中设置 acceleration_prefix）
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile install plugins\github-download
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile enable linkpilot.github-download
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile rewrite-url https://github.com/owner/repo/archive/main.zip
```

注意：构建产物（如 `docker-registry-rules.exe`、`rust-routing-rules.exe`、各内置插件可执行文件、zip 包、`target/` 目录）不要提交到仓库；`plugin.json` 与源代码才是版本化内容。完整说明见 [`plugins/sdk/rust/README.md`](sdk/rust/README.md)、[`plugins/examples/rust-routing-rules/README.md`](examples/rust-routing-rules/README.md) 与 [`docs/plugins.md`](../docs/plugins.md)（含 `config.files` 托管块与格式冲突、`url.rewrites` 契约、备份/恢复与安全边界）。

## 编写插件

使用 Go SDK 时，实现 `pluginsdk.Plugin`（`Initialize`、`Handle`、`Shutdown`）并在 `main` 中调用 `pluginsdk.MustServe(...)`；使用 Rust SDK 时，实现 `linkpilot_plugin_sdk::Plugin` 并调用 `serve_or_exit(...)`（或使用 `HandlerFuncs` 闭包适配器）。标准输出只用于 JSONL 协议，日志写标准错误或 `HostClient.Log`/`HostClient::log`。需要持久状态时在 `plugin.json` 声明 `"permissions": ["storage"]` 并通过宿主的 `StorageGet`/`StorageSet`（Rust 为 `storage_get`/`storage_set`）访问插件私有存储；不要尝试绕过协议访问宿主文件或网络配置。

`routing.rules` 钩子返回值仅接受 `{ "rules": [{ "match_type": "domain"|"ip", "value": "..." }] }`；宿主会严格校验、去重、规范化并在用户显式应用后才合并到路由规则。`config.files` 钩子返回值仅接受 `{ "files": [{ "target": "npmrc"|"pip_conf"|"uv_toml"|"cargo_config"|"git_config", "content": "..." }] }`，且清单必须同时声明 `config_files` 权限；`content` 始终是插件托管块正文（不能包含 LinkPilot 托管块标记行，非 git 目标还需符合对应文件格式），插件不提供路径、不自行写文件，宿主负责只读预览（返回包装后的托管块及可选 `conflicts`/`warnings`）、首次应用前备份、原子写入、格式冲突检测与恢复：所有目标只合并/替换/移除该插件 ID 的宿主托管块并保留块外用户字节与其他插件块，格式冲突即使强制应用也不绕过，恢复仅移除块并在新建文件剩余仅空白时删除文件，旧版整文件记录继续兼容。`url.rewrites` 钩子返回值仅接受 `{ "rewrites": [{ "id", "category", "label", "description", "accelerated_url" }] }`，宿主严格校验输入链接、加速前缀/同路径主机替换与输出字段/数量/去重，结果只用于只读链接加速预览/复制（CLI `rewrite-url`、headless `plugins.previewUrlRewrite`、CPUI「加速链接转换」），不自动改写浏览器导航或更新器下载。详细字段与错误约定见 `docs/plugins.md` 与 `protocol/plugins/v1/README.md`。
