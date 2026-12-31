# LinkPilot 插件目录

本目录包含插件 SDK、参考插件与示例插件。平台规范、安全模型与完整接入说明见 [`docs/plugins.md`](../docs/plugins.md)，线协议见 [`protocol/plugins/v1/README.md`](../protocol/plugins/v1/README.md)。

## 目录

| 路径 | 说明 |
| --- | --- |
| `sdk/go/` | Go 插件 SDK（模块 `github.com/LONGHEIHEI/LinkPilot/plugins/sdk/go`，包 `pluginsdk`，仅用标准库） |
| `sdk/rust/` | Rust 插件 SDK（crate `linkpilot-plugin-sdk`，零外部依赖，内置 JSON 解析/序列化，可离线构建） |
| `docker-registry-rules/` | Go 参考插件 **Docker Registry Rules**（ID `linkpilot.docker-registry-rules`），通过 `routing.rules` 钩子提供镜像仓库域名规则 |
| `examples/rust-routing-rules/` | Rust 示例插件 **Rust Routing Rules**（ID `linkpilot.rust-routing-rules`），通过 `routing.rules` 钩子提供 crates.io、npm/jsDelivr 与 Go 模块代理域名规则 |
| `github-download/` | Go 插件 **GitHub Download & Web**（ID `linkpilot.github-download`，`host_api >=1.0.0 <2.0.0`），通过 `routing.rules` 按网页/API/下载/克隆分组提供 GitHub 域名规则 |
| `git-clone/` | Go 插件 **Git Clone Accelerator**（ID `linkpilot.git-clone`，`host_api >=1.0.0 <2.0.0`），通过 `routing.rules` 提供 GitHub/GitLab/Gitee/Bitbucket 等 Git 托管平台克隆域名规则 |
| `npm-registry/` | Go 插件 **NPM Registry**（ID `linkpilot.npm-registry`，`host_api >=1.1.0 <2.0.0`），通过 `config.files`（需 `config_files` 权限）建议 `.npmrc` 镜像配置，并通过 `routing.rules` 建议 registry 域名规则 |
| `pkg-mirrors/` | Go 插件 **Package Mirrors**（ID `linkpilot.pkg-mirrors`，`host_api >=1.1.0 <2.0.0`），通过 `config.files`（需 `config_files` 权限）建议 pip/uv/cargo 镜像配置，并通过 `routing.rules` 建议包镜像域名规则 |

## 参考插件、示例插件与内置功能插件

`docker-registry-rules` 默认返回 14 条常用容器镜像仓库域名规则（Docker Hub、GHCR、Quay、Kubernetes 仓库与公共 ECR），配置项为 5 个分组布尔开关（默认全部开启）与 `extra_domains`（最多 64 项）。插件本身只读、不申请任何权限，不会访问网络或写入 LinkPilot 配置。

`examples/rust-routing-rules` 默认返回 11 条开发者包仓库/CDN 域名规则（crates.io、npm/jsDelivr、Go 模块代理），配置项为 3 个分组布尔开关与 `extra_domains`（最多 64 项），初始化时通过 `host.log` 写一条日志，验证宿主反向方法。插件只读、不申请权限。

`github-download` 覆盖 `include_web`（网页/静态资源，含 `github.com`、`github.githubassets.com`、`avatars.githubusercontent.com`、`camo.githubusercontent.com`、`user-images.githubusercontent.com`、`private-user-images.githubusercontent.com`、`gist.github.com` 等）、`include_api`（`api.github.com` 等）、`include_download`（`codeload.github.com`、`raw.githubusercontent.com`、release/objects/media 等）与 `include_clone`（`github.com`、`codeload.github.com`）分组，另支持 `extra_domains`（最多 64 项）。插件只读、不申请权限。

`git-clone` 覆盖 GitHub、GitLab、Gitee、Bitbucket 与其他常见 Git 托管平台（`include_github`、`include_gitlab`、`include_gitee`、`include_bitbucket`、`include_other_hosts`）与 `extra_domains`（最多 64 项）。插件只读、不申请权限。

`npm-registry` 支持 `npmmirror`、`npmjs` 或自定义 registry（拒绝凭据/查询参数/片段），以及最多 32 项 `@scope=URL`；`manage_npmrc` 开启时通过 `config.files` 建议目标 `npmrc` 内容，`include_routing` 开启时通过 `routing.rules` 建议 registry 主机名规则（另有 `extra_domains`）。插件只生成建议，写入、备份与恢复由宿主在预览和显式操作后完成。

`pkg-mirrors` 支持 Python 镜像（`tuna`、`aliyun`、`ustc`、`official`、`custom`）与 Rust 镜像（`rsproxy`、`ustc`、`tuna`、`official`、`custom`）；`manage_pip`、`manage_uv`、`manage_cargo` 分别建议目标 `pip_conf`、`uv_toml`、`cargo_config` 内容，`include_routing` 及 Python/Rust 子开关控制镜像域名规则（另有 `extra_domains`）。插件只生成建议，不自行写入任何配置或路由。

插件包要求：根目录包含 `plugin.json` 与 `runtime.command` 指定的可执行文件（Go 插件 Windows 为 `<command>.exe`，Rust 示例插件为 `rust-routing-rules.exe`；Linux/macOS 同名无后缀；宿主在 Windows 会自动解析 `.exe`）。插件包也可打包为 zip。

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
```

注意：构建产物（如 `docker-registry-rules.exe`、`rust-routing-rules.exe`、各内置插件可执行文件、zip 包、`target/` 目录）不要提交到仓库；`plugin.json` 与源代码才是版本化内容。完整说明见 [`plugins/sdk/rust/README.md`](sdk/rust/README.md)、[`plugins/examples/rust-routing-rules/README.md`](examples/rust-routing-rules/README.md) 与 [`docs/plugins.md`](../docs/plugins.md)（含 `config.files` 契约、备份/恢复与安全边界）。

## 编写插件

使用 Go SDK 时，实现 `pluginsdk.Plugin`（`Initialize`、`Handle`、`Shutdown`）并在 `main` 中调用 `pluginsdk.MustServe(...)`；使用 Rust SDK 时，实现 `linkpilot_plugin_sdk::Plugin` 并调用 `serve_or_exit(...)`（或使用 `HandlerFuncs` 闭包适配器）。标准输出只用于 JSONL 协议，日志写标准错误或 `HostClient.Log`/`HostClient::log`。需要持久状态时在 `plugin.json` 声明 `"permissions": ["storage"]` 并通过宿主的 `StorageGet`/`StorageSet`（Rust 为 `storage_get`/`storage_set`）访问插件私有存储；不要尝试绕过协议访问宿主文件或网络配置。

`routing.rules` 钩子返回值仅接受 `{ "rules": [{ "match_type": "domain"|"ip", "value": "..." }] }`；宿主会严格校验、去重、规范化并在用户显式应用后才合并到路由规则。`config.files` 钩子返回值仅接受 `{ "files": [{ "target": "npmrc"|"pip_conf"|"uv_toml"|"cargo_config", "content": "..." }] }`，且清单必须同时声明 `config_files` 权限；插件不提供路径、不自行写文件，宿主负责只读预览、首次应用前备份、原子写入、冲突检测与恢复。详细字段与错误约定见 `docs/plugins.md` 与 `protocol/plugins/v1/README.md`。
