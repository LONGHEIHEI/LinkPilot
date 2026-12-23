# LinkPilot Desktop

LinkPilot 的 Windows 桌面后端与遗留 Wails 壳。当前主界面为 CPUI（`ui/`，Rust 进程），通过 JSONL IPC 连接 `desktop/cmd/linkpilot-backend`；`desktop/main.go` 仅保留最小 Wails v3 Go 壳与静态占位页面，供历史 Wails 构建链使用。

桌面 WebView2 进程始终以普通用户权限运行。TUN、WFP、路由、DNS 与网络恢复操作由独立的 Go Core 承担；正式安装时 Core 注册为 `LinkPilotCore` Windows Service，开发环境可回退到原生 UAC 按需启动。

## 目录结构

```text
LinkPilot/
├─ frontend/          最小 Wails 占位页面（index.html、package.json、build.mjs 与已跟踪的 dist/index.html）
├─ internal/
│  ├─ engineclient/   Core IPC 客户端与权限边界
│  ├─ platform/       Window、Tray、Dialog、Lifecycle 等平台适配
│  ├─ headless/       CPUI 无头 JSONL 后端
│  ├─ setup/          安装/升级事务助手
│  └─ services/       设置、聚合、TUN、分流、体检、更新等桌面服务
├─ cmd/               linkpilot-backend、linkpilot-setup、release-version 等入口
├─ build/             Wails 平台构建配置、Windows NSIS 脚本与 CPUI 打包脚本
├─ bin/               本地构建产物和运行依赖（不提交）
├─ main.go            Wails 桌面入口（最小遗留壳）
└─ Taskfile.yml       Wails 构建和打包任务
```

迁移与架构总文档位于仓库根目录：

- `docs/migration/feature-inventory.md`
- `docs/migration/ui-migration-matrix.md`
- `docs/migration/wails-architecture.md`
- `docs/migration/migration-plan.md`
- `docs/rename-linkpilot.md`（产品重命名、LinkPilot/HypoMux 隔离边界、环境变量与更新渠道兼容边界）

当前 Wails 与 CPUI 安装器、事务助手和设置服务均只管理 LinkPilot 自有名称、路径、服务、卸载项与自启动项；LinkPilot 与 HypoMux 是彼此独立的程序，LinkPilot 不会读取、迁移或清理 HypoMux 的任何进程、注册表项、文件或数据。

## 开发

旧 Wails React/TypeScript/Vite 前端与 pnpm 依赖已移除；`desktop/frontend` 仅保留静态占位页面。`desktop/frontend/dist/index.html` 已纳入版本控制，因此无需 Node.js/pnpm 即可直接执行 Go 构建与测试；如需重新生成最小占位产物，可在 Node 环境运行 `node frontend/build.mjs`。

## 快速验证

```powershell
go test ./...
```

Engine 测试与构建在仓库根目录的 `engine/` 模块执行。

## TUN 协议栈与持久化缓存

“设置 → 高级网络 → 全局默认规则”可设置未命中手动分流规则或规则集的流量出口：
多网卡聚合（默认）、直连、已启用且可用的指定网卡或拒绝连接。设置自动保存，
下次启动 TUN 时生效；系统代理模式继续使用聚合。已有分流规则、规则集和必要的
系统流量绕过仍优先处理。指定网卡不可用时，设置页会提示重新选择，TUN 启动会报错，
不会静默切换到其他出口。旧配置缺少 `default_outbound` 字段时保持聚合。

工具箱新增 Windows 实验性“聚合热点”：TUN 运行后，可以将聚合出口通过 Wi-Fi 分享给手机，无需配置手机代理。实现范围、兼容性边界与手机实测步骤见 [聚合热点说明](../docs/AGGREGATION_HOTSPOT.md)。

“设置 → 高级网络 → TUN 协议栈”支持 `system`（默认）、`mixed`
（系统 TCP + gVisor UDP）和 `gvisor`（完整用户态协议栈）。选择保存为
`tun_stack`，下次启动 TUN 生效；IPv4 回退配置保留同一选择。旧设置缺少该字段时
仍使用 `system`，不额外修改 endpoint-independent NAT 参数。

sing-box 默认启用 `experimental.cache_file`；使用 FakeIP 时同时启用
`store_fakeip`。缓存固定保存在 LinkPilot 数据目录下的 `cache/sing-box.db`
（默认 `%USERPROFILE%\.linkpilot\cache\sing-box.db`，支持 `LINKPILOT_DATA_DIR`），
不会因运行配置重新生成、IPv4 回退或 TUN 重启而清除。该文件包含域名映射，属于本地隐私数据。
远程规则集接入后可使用同一缓存机制；当前本地规则集仍使用原有文件更新流程，未增加远程下载或自动更新。

Windows 测试覆盖三种栈的内置 sing-box 配置检查，以及仅绑定本机 UDP、无 TUN/系统 DNS
改动的 FakeIP 缓存恢复测试。sing-box 缓存写入是异步的，刚分配但尚未落盘的映射在强制终止时仍可能丢失。

字段语义参考 [缓存文件文档](https://sing-box.sagernet.org/configuration/experimental/cache-file/)
与 [TUN 文档](https://sing-box.sagernet.org/configuration/inbound/tun/)。

## Windows 生产构建

```powershell
wails3 task windows:build
```

完整 Wails 安装包构建需要 Wails v3 与 NSIS；当前本地运行资源输出到 `bin/`。旧前端依赖、bindings 与 Vite 缓存已不再使用，`frontend/dist/index.html` 是跟踪的最小占位页面；`bin/`、Task 缓存与打包下载物由 `.gitignore` 排除。

发布前仍需完成管理员环境下的 Service、TUN/WFP、覆盖升级、卸载恢复、WebView2 缺失以及 100%/125%/150% DPI 实机矩阵。
