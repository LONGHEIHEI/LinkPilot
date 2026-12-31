# LinkPilot 插件目录

本目录包含参考插件与 Go 插件 SDK。平台规范、安全模型与完整接入说明见 [`docs/plugins.md`](../docs/plugins.md)，线协议见 [`protocol/plugins/v1/README.md`](../protocol/plugins/v1/README.md)。

## 目录

| 路径 | 说明 |
| --- | --- |
| `sdk/go/` | Go 插件 SDK（模块 `github.com/LONGHEIHEI/LinkPilot/plugins/sdk/go`，包 `pluginsdk`，仅用标准库） |
| `docker-registry-rules/` | 参考插件 **Docker Registry Rules**（ID `linkpilot.docker-registry-rules`），通过 `routing.rules` 钩子提供镜像仓库域名规则 |

## 参考插件

`docker-registry-rules` 默认返回 14 条常用容器镜像仓库域名规则（Docker Hub、GHCR、Quay、Kubernetes 仓库与公共 ECR），配置项为 5 个分组布尔开关（默认全部开启）与 `extra_domains`（最多 64 项）。插件本身只读、不申请任何权限，不会访问网络或写入 LinkPilot 配置。

插件包要求：根目录包含 `plugin.json` 与 `runtime.command` 指定的可执行文件（Windows 为 `docker-registry-rules.exe`，Linux/macOS 同名文件；宿主在 Windows 会自动解析 `.exe`）。插件包也可打包为 zip。

## 构建与测试

```powershell
cd plugins/sdk/go
go test ./...

cd ../docker-registry-rules
go test ./...
go build -o docker-registry-rules.exe .
```

在 `docker-registry-rules/` 下构建出的目录（含 `plugin.json` 与可执行文件）可直接作为插件包安装：

```powershell
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile install plugins\docker-registry-rules
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile enable linkpilot.docker-registry-rules
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile preview-rules linkpilot.docker-registry-rules --outbound direct
desktop\bin\linkpilot-plugins.exe --data-dir C:\temp\lp-profile apply-rules linkpilot.docker-registry-rules --outbound direct
```

注意：构建产物（如 `docker-registry-rules.exe`、zip 包）不要提交到仓库；`plugin.json` 与源代码才是版本化内容。

## 编写插件

使用 Go SDK 时，实现 `pluginsdk.Plugin`（`Initialize`、`Handle`、`Shutdown`）并在 `main` 中调用 `pluginsdk.MustServe(...)`。标准输出只用于 JSONL 协议，日志写标准错误或 `HostClient.Log`。需要持久状态时在 `plugin.json` 声明 `"permissions": ["storage"]` 并通过 `HostClient.StorageGet`/`StorageSet` 访问插件私有存储；不要尝试绕过协议访问宿主文件或网络配置。

`routing.rules` 钩子返回值仅接受 `{ "rules": [{ "match_type": "domain"|"ip", "value": "..." }] }`；宿主会严格校验、去重、规范化并在用户显式应用后才合并到路由规则。详细字段与错误约定见 `docs/plugins.md` 与 `protocol/plugins/v1/README.md`。
