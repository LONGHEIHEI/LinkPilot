# LinkPilot 品牌重命名、兼容边界与发布手册

本文记录从旧名称 **HypoMux**（含旧服务名、进程名、路径、环境变量、更新渠道与仓库地址）迁移到 **LinkPilot** 的命名边界与兼容策略。LinkPilot 与 HypoMux 按独立程序隔离：LinkPilot 只管理 LinkPilot 自有的文件、注册表项、服务、任务、进程与数据，不迁移也不清理 HypoMux 的任何状态；仅保留非破坏性的环境变量/secrets 读取回退与更新渠道隔离。

> 适用范围：本次重命名同时覆盖 Wails 桌面版、CPUI（Rust UI + Go 无头后端）、Go Core 引擎、安装/升级/卸载事务、更新器、GitHub Actions 与支持脚本。第三方运行时 `bin/sing-box.exe`、`bin/wintun.dll` 以及 `LICENSE` 的法律条款和版权主体身份未改动。

## 1. 命名映射

### 1.1 产品、仓库与可执行文件

| 项目 | 新名称 |
| --- | --- |
| 显示名称 / 产品名 | `LinkPilot` |
| 仓库与模块 URL | `github.com/LONGHEIHEI/LinkPilot` |
| Go 模块 | `github.com/LONGHEIHEI/LinkPilot/desktop`、`github.com/LONGHEIHEI/LinkPilot/engine` |
| Wails 桌面程序 | `linkpilot.exe` |
| CPUI 界面程序 | `linkpilot-ui.exe` |
| CPUI 无头后端 | `linkpilot-backend.exe` |
| CPUI 安装/卸载事务助手 | `linkpilot-setup.exe`（升级清理兼容旧 `linkpilot-cpui-setup.exe`） |
| Core 引擎 | `linkpilot-engine.exe` |
| CPUI 评估 PoC | `linkpilot-poc.exe` |
| 测试 mock 后端 | `linkpilot-mock-backend.exe` |
| Rust workspace 目录/crate | `linkpilot-ui`、`linkpilot-ipc`、`linkpilot-poc`、`linkpilot-mock-backend` |
| CPUI 窗口/单实例/托盘应用 ID | `com.linkpilot.ui`；PoC 为 `com.linkpilot.cpui-poc` |
| 维护者个人账号链接 | `Hypostasis-Cat` 保持不变（不是产品名） |

### 1.2 服务、管道、注册表与启动项

LinkPilot 只使用、只清理下表的新标识；HypoMux 的同名类标识属于独立程序，LinkPilot 安装器、应用与事务助手均不读取、不修改、不删除。

| 项目 | LinkPilot 标识 | HypoMux 独立程序标识（LinkPilot 不触碰） |
| --- | --- | --- |
| Core Windows 服务 | `LinkPilotCore`（显示名 `LinkPilot Core Service`） | `HypoMuxCore` |
| Core 固定服务管道 | `\\.\pipe\LinkPilot-Core-Service` | 旧程序自有管道 |
| Core 按需提权随机管道 | `\\.\pipe\LinkPilot-Core-<随机十六进制>` | 旧程序自有管道 |
| Core 服务策略注册表 | `HKLM\SOFTWARE\LinkPilot\CoreServicePolicy` | `HKLM\SOFTWARE\HypoMux\CoreServicePolicy` |
| Wails/CPUI 卸载项 | `LinkPilot`、`LinkPilotLinkPilot` | `HypoMux`、`HypoMuxHypoMux`、`{7637d353-b9c0-4145-bc81-7a474e534d07}_is1` |
| 安装事务互斥量 | `Local\LinkPilot-Setup-Transaction` / `Global\LinkPilot-Setup-Transaction` | — |
| 开机启动值 | `HKCU\...\Run` 值 `LinkPilot` | `HypoMux` |
| 开机任务 | `\LinkPilotAutoStart` | `\HypoMuxAutoStart` |
| 防火墙规则 | `LinkPilot NAT Type Detection` | `HypoMux NAT Type Detection` |
| TUN 网卡 | `LinkPilot-Tun` | `HypoMux-Tun` |
| 安装目录 | `%ProgramFiles%\LinkPilot`（系统）或 `%LOCALAPPDATA%\Programs\LinkPilot`（用户） | `%ProgramFiles%\HypoMux`、`%LOCALAPPDATA%\Programs\HypoMux`、嵌套 `%ProgramFiles%\HypoMux\HypoMux` |
| Core 受保护目录 | `%ProgramData%\LinkPilot\Core`（系统） | `%ProgramData%\HypoMux\Core` |
| Wails WebView 数据目录 | `%APPDATA%\linkpilot.exe` | `%APPDATA%\hypomux.exe` |
| 默认用户数据目录 | `%USERPROFILE%\.linkpilot`（支持 `LINKPILOT_DATA_DIR`） | `%USERPROFILE%\.hypomux` |

### 1.3 安装包、更新渠道与仓库镜像

| 项目 | 新名称/地址 |
| --- | --- |
| Wails 安装包 | `LinkPilot_Setup_<version>.exe` |
| CPUI 安装包与摘要 | `LinkPilot-Setup-<version>.exe`、同名 `.sha256`（CPUI 内部渠道/构建标识保持不变） |
| 更新清单资产名 | `latest.json`、`latest.json.sig`；`installer.name` 必须是上述新资产名 |
| Wails 正式渠道 | `linkpilot-update-channel` |
| Wails 预览渠道 | `linkpilot-update-channel-preview` |
| CPUI 正式渠道 | `linkpilot-cpui-update-channel` |
| CPUI 预览渠道 | `linkpilot-cpui-update-channel-preview` |
| GitHub 仓库 | `https://github.com/LONGHEIHEI/LinkPilot` |
| CNB 镜像仓库 | `https://cnb.cool/LONGHEIHEI/LinkPilot` |
| 官网子模块仓库 | `https://github.com/LONGHEIHEI/LinkPilot-web.git`（`website` 子模块） |

## 2. 用户数据隔离（无首次启动迁移）

LinkPilot 与 HypoMux 是独立程序，LinkPilot **不执行**首次启动数据复制、配置导入或回滚：

- LinkPilot 只读写 `%USERPROFILE%\.linkpilot`（或 `LINKPILOT_DATA_DIR` 指定的目录），不会读取、创建或修改 `%USERPROFILE%\.hypomux`。
- Wails 与 CPUI 入口均不再调用任何旧数据迁移准备函数；设置服务不再识别旧 `config.json`，设置页面与 IPC 也不提供旧配置迁移/回滚操作。
- Roaming、WebView 与 Local 数据同样保持各自的 LinkPilot 路径；不会复制或删除 HypoMux 的对应目录。
- 旧 `HYPOMUX_*` 环境变量仍仅作为非破坏性读取回退保留，见第 4 节；`LINKPILOT_DATA_DIR` 始终优先。
- 回归测试位于 `desktop/internal/services/settings_isolation_test.go`、`services_report_test.go` 及 `ai_lifecycle_test.go`，验证 LinkPilot 不会导入或被 `.hypomux` 数据影响。

## 3. 安装、升级、卸载，服务与自启动

LinkPilot 的安装、升级、卸载只管理 LinkPilot 自有的命名空间，不会停止 HypoMux 进程、不会删除 HypoMux 的服务/注册表项/自启动/任务/文件/安装目录。

### 3.1 Core 服务与策略

- 服务固定为 `LinkPilotCore`，策略固定为 `HKLM\SOFTWARE\LinkPilot\CoreServicePolicy`，只允许 LinkPilot 安装目录中的 `linkpilot.exe`（Wails）或 `linkpilot-ui.exe` + 同目录 `linkpilot-backend.exe`（CPUI）；不读取、不删除 `HypoMuxCore` 或 `Software\HypoMux\CoreServicePolicy`。
- `engine/cmd/linkpilot-engine` 的 `install-service`/`remove-service` 只创建、更新、停止或删除 `LinkPilotCore` 与 LinkPilot 策略键；测试只使用 mock/静态断言，未在宿主机注册、启动、停止或删除任何真实服务。

### 3.2 Go 安装/卸载事务助手与平台层

- `desktop/internal/setup` 的卸载注册表项集合只允许 `LinkPilot` 与 `LinkPilotLinkPilot`；快照/回滚只恢复该集合与 LinkPilot Core 策略注册表键。`ValidateTarget` 与清理逻辑拒绝 HypoMux 目标名称并保留未知/非 LinkPilot 文件。
- `desktop/internal/platform` 与 `desktop/internal/startup` 只读写 LinkPilot 的 Run/StartupApproved 值与 `\LinkPilotAutoStart` 计划任务；不会清理 HypoMux 的自启动值或任务。

### 3.3 NSIS 安装器（Wails 与 CPUI）

`desktop/build/cpui/installer.nsi` 与 `desktop/build/windows/nsis/project.nsi` 均只操作 LinkPilot 命名空间：

- 只停止 LinkPilot 自有进程与 `LinkPilotCore` 服务；进程过滤仅使用 `linkpilot*.exe` 与 LinkPilot 自有 `sing-box.exe` 路径检查。
- 升级/安装前只恢复 LinkPilot 已有安装的网络残留；旧 HypoMux 恢复脚本已移除，`stop-core-for-upgrade.ps1` 只列出 LinkPilot 引擎与 `sing-box`。
- 卸载/安装只清理 LinkPilot 的卸载注册表项（含重复的 `LinkPilotLinkPilot` 注册）、`LinkPilotCore` 策略键、Run/StartupApproved 值、`\LinkPilotAutoStart` 任务、`LinkPilot NAT Type Detection` 防火墙规则与 LinkPilot 快捷方式。
- 升级只复用此前 LinkPilot 的安装位置（含默认目录与 `/D=` 自定义目录）；不会读取 HypoMux 卸载项、不会写入或删除 HypoMux 安装目录。LinkPilot 安装目录继续沿用事务、回滚、自检与受保护 Core 目录规则。
- 两个 NSIS 文件保持 UTF-8 BOM；静态测试会检查关键宏、命名空间隔离断言与编码。

## 4. 环境变量与密钥兼容

### 4.1 运行期环境变量

- 运行时规范前缀为 `LINKPILOT_*`；`desktop/internal/envcompat`、`engine/internal/envcompat` 与 Rust `linkpilot-ipc` 的 `env_compat` 模块分别统一实现读取回退：`LINKPILOT_*` 存在时始终优先（即使显式设为空），仅当新变量未设置时才读取旧 `HYPOMUX_*`。旧变量只读不回写；UI 启动后端只写入 `LINKPILOT_EDITION=cpui`，不写旧名称。
- CPUI 内部版本选择标识为 `LINKPILOT_EDITION=cpui`；旧 `HYPOMUX_EDITION` 不再作为 CPUI 内部写入标识，仅保留集中式读取回退。
- 打包脚本 `desktop/build/cpui/package.ps1` 通过统一的 `Get-LinkPilotEnv` helper 读取 `LINKPILOT_CPUI_*` 并在未设置时回退旧 `HYPOMUX_CPUI_*`；解析后的值会写回规范变量名。

### 4.2 构建、签名与发布 Secrets

GitHub Actions 使用新的规范 secret 名称，并在工作流中临时兼容旧名回退（新名优先）：

| 新 secret 名称 | 用途 | 兼容回退（按优先级） |
| --- | --- | --- |
| `LINKPILOT_UPDATE_MANIFEST_ED25519_PRIVATE_KEY` | 更新清单 Ed25519 签名 | `HYPOMUX_UPDATE_MANIFEST_ED25519_PRIVATE_KEY` → `UPDATE_MANIFEST_ED25519_PRIVATE_KEY` |
| `LINKPILOT_CPUI_SIGN_COMMAND` | CPUI 二进制签名钩子 | `HYPOMUX_CPUI_SIGN_COMMAND` |
| `LINKPILOT_CPUI_SIGN_INSTALLER_COMMAND` | CPUI 安装包签名钩子 | `HYPOMUX_CPUI_SIGN_INSTALLER_COMMAND` |
| `LINKPILOT_CPUI_SIGN_CERTIFICATE` | CPUI 证书参数 | `HYPOMUX_CPUI_SIGN_CERTIFICATE` |
| `LINKPILOT_CPUI_SIGN_THUMBPRINT` | CPUI 证书指纹参数 | `HYPOMUX_CPUI_SIGN_THUMBPRINT` |
| `LINKPILOT_CPUI_TIMESTAMP_SERVER` | CPUI 时间戳服务参数 | `HYPOMUX_CPUI_TIMESTAMP_SERVER` |

`SIGNPATH_API_TOKEN`、`CNB_TOKEN`、`GITHUB_TOKEN` 名称未变；SignPath 集成与 Wails 签名流程保持原行为。更新清单 Ed25519 公钥文件路径和密钥对未轮换，新渠道清单继续由同一公钥验证。

人工迁移 secrets：在 GitHub 仓库 Settings → Secrets and variables → Actions 中创建上述 `LINKPILOT_*` secret 并填入原值，验证一次发布/信任冒烟后删除旧 `HYPOMUX_*`（及最早的无品牌前缀 key）。旧名称回退只是过渡保护，新代码不依赖旧 secret。

## 5. 更新渠道与旧客户端边界

- 新 Wails 客户端只请求并接受 `linkpilot-update-channel` / `linkpilot-update-channel-preview`；新 CPUI 客户端只请求并接受 `linkpilot-cpui-update-channel` / `linkpilot-cpui-update-channel-preview`。清单、镜像 URL、资产名与仓库路径校验均只接受新的 `LONGHEIHEI/LinkPilot` / `cnb.cool/LONGHEIHEI/LinkPilot` 与 `LinkPilot*` 资产；旧渠道名、旧仓库镜像、旧 `HypoMux*` 资产名会被拒绝（有单元测试覆盖）。
- 重命名前的旧客户端仍读取旧分支 `update-channel`、`update-channel-preview`、`cpui-update-channel`、`cpui-update-channel-preview`。**这些旧渠道必须保持冻结，绝不能再写入任何新版本清单或新资产**；新工作流只推送到四个 `linkpilot-*` 新分支，因此旧客户端不会被新发布误导或提示下载不兼容安装包。
- 旧用户需要**手动下载并运行一次新的 LinkPilot 安装包**（Wails：`LinkPilot_Setup_<version>.exe`；CPUI：`LinkPilot-Setup-<version>.exe`），之后由新客户端接管新渠道更新。LinkPilot 安装器与程序不会清理 HypoMux 的旧服务/卸载项/自启动，也不会复制 HypoMux 的旧数据；HypoMux 可与其并存或由用户独立卸载。
- 新客户端不会读取旧渠道或旧资产；旧发布记录/历史标签上的旧资产名不会被新客户端接受。发布新版本时不要复用旧渠道分支或旧资产文件名。

## 6. 人工外部操作清单（本仓库内无法自动完成）

以下事项涉及 GitHub/CNB/官网/SignPath 等外部状态，仓库代码已按目标名称更新，但必须在外部平台人工确认：

1. **GitHub 仓库重命名**：确保主仓库最终为 `LONGHEIHEI/LinkPilot`，并让旧仓库 URL 的重定向保持可用（便于旧用户找到新安装包）；检查 Actions 默认分支、环境/审批与分支保护是否仍正常。
2. **官网仓库与子模块**：确认 `LONGHEIHEI/LinkPilot-web`（原官网仓库）已重命名/创建并同步内容，更新其中旧品牌残留与部署配置。当前仓库 `.gitmodules` 已指向 `https://github.com/LONGHEIHEI/LinkPilot-web.git`，但 `website` 子模块 gitlink 仍指向旧提交 `2196e158a2bbe4cc8a3e916146a22f1759d070b8` 且本地未检出；外部仓库就绪后需检出/更新官网内容并提交新的 gitlink 引用。
3. **CNB 镜像仓库**：将 CNB 仓库/镜像路径确认或重命名为 `https://cnb.cool/LONGHEIHEI/LinkPilot`，同步提交与标签；配置 `CNB_TOKEN` 时发布工作流会向该 URL 校验标签、上传 Release 资产并推送更新渠道分支（未配置 `CNB_TOKEN` 时 CPUI 工作流仅发布 GitHub Release，跳过 CNB 步骤）。首次启用前确认 `CNB_TOKEN` 对新路径有读写权限。
4. **新更新渠道分支**：首次 Wails/CPUI 新版本发布时由工作流自动创建 `linkpilot-update-channel` / `linkpilot-update-channel-preview` 与 `linkpilot-cpui-update-channel` / `linkpilot-cpui-update-channel-preview`（或提前手动创建并保护）；CPUI 更新渠道仅在同时配置 `CNB_TOKEN` 与更新清单签名密钥时推送。确认旧四个渠道分支保持冻结、不再推送；不要将新清单复制到旧分支。确认 GitHub/CNB 两端的标签、Release 资产与渠道分支提交一致。
5. **Secrets 迁移**：按第 4.2 节创建 `LINKPILOT_*` secrets 并验证，再删除旧 secret；确认 `SIGNPATH_API_TOKEN` 对应项目的仓库/工作流配置仍允许新仓库名，SignPath 策略与审批人仍为 `Hypostasis-Cat`/SignPath Foundation 现有配置。
6. **CPUI 签名**：若启用 CPUI 发布签名，确认新的 `LINKPILOT_CPUI_SIGN_*` hooks/secrets 已配置。未配置时 CPUI 安装包仍为未签名产物；更新器按 Ed25519 签名清单 + SHA-256/大小链放行无 Authenticode 签名的官方安装包，已带签名的安装包仍要求可信发布者（SignPath Foundation）与完整 WinVerifyTrust/吊销校验；需在真实签名环境验证。
7. **旧版本/旧渠道清理**：无需也不应删除历史 Release/旧客户端；保留旧渠道冻结状态，并通过官网/README/公告告知旧用户手动下载一次新的 LinkPilot 安装包。
8. **发布标签与版本**：首次使用新名称的发布需用包含本次工作流改动的新标签/提交，旧标签仍执行旧工作流逻辑；确认 `desktop/VERSION`、release notes、`LinkPilot_Setup_*`/`LinkPilot-Setup-*` 资产名一致。

## 7. 本地已验证项目与安全边界

本次在云端 RDP 宿主机上严格避免触碰真实网络/服务/安装状态，未执行任何真实安装器、卸载器、服务注册/启动/停止/删除、系统更新下载/安装、防火墙/路由/适配器/DNS/系统代理/WFP/3389/RDP/关机/重启/注销操作，也未运行网络请求或 git push。验证结果如下：

- **Rust/CPUI**：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked --offline -- -D warnings`、`cargo test --workspace --locked --offline`、`cargo build --workspace --release --locked --offline` 全部通过；测试包含 12 个 IPC 单元测试、10 个 IPC 集成测试、58 个 UI 测试（PoC/mock/doc 0 测试）；生成 `ui/target/release/linkpilot-ui.exe`（9,984,512 字节）。CPUI crates 仍固定 `=0.4.0`，`ui/Cargo.lock` 保持锁定。
- **Go Desktop**：目标包测试通过——`desktop/internal/cpuipackaging`、`internal/services`、`internal/releaseversion`、`internal/envcompat`、`internal/setup`、`internal/startup`、`internal/platform`，以及根目录 `TestInstallersStayWithinLinkPilotNamespace|TestInstaller|TestRelease|TestApplicationIdentity|TestVersionMetadata`（根测试使用临时未跟踪 `desktop/frontend/dist/index.html` 占位，随后移除；`MAKENSIS` 指向便携 NSIS）。完整 `desktop` 根 `go vet ./...`/`go test ./...` 因仓库未构建前端 `desktop/frontend/dist` 的既有 `go:embed` 限制未运行。
- **Go Engine**：`engine` 下完整 `go vet ./...` 与 `go test ./...` 全部通过（含 `internal/envcompat` 与服务/策略测试）。
- **静态检查**：6 个 `.github/workflows/*.yml` 经临时 Go 结构检查器检查均通过（无制表符、无 BOM、结构解析正常）；`desktop/build/**/*.ps1` 与 `desktop/build/cpui/package.ps1` 全部经 PowerShell AST 解析 `errors=0`；两个 NSIS 文件保留 UTF-8 BOM；旧名称审计覆盖已跟踪与未跟踪文件。
- **CPUI 安装器仅编译验证**：使用临时夹具与现有便携 NSIS 3.10 执行 `desktop/build/cpui/package.ps1 -SkipBuild`，在临时输出目录生成 `LinkPilot-CPUI-Setup-2.9.0-beta.1.exe`（168,183 字节，SHA-256 `d5880790c45d02173484dd7376867c87fa326b2325c7713c856220904403cebf`），与 `.sha256`、manifest、`SHA256SUMS` 一致；**未执行安装器**，临时目录已删除。Wails `project.nsi` 做了静态契约/提取函数测试与 BOM 检查，未在本机实际编译（缺少 Wails/staging 输出）。

尚未在本机验证、需在外部/隔离环境完成的项目：真实 GitHub Actions 运行、真实 SignPath/CPUI 签名、CNB/GitHub Release 与渠道分支同步、真实安装/覆盖升级/卸载/服务注册与核心自检、真实自动更新下载/安装、Wails 前端构建与安装器编译、交互式实机 DPI/IME/RDP 视觉验收、官网仓库与子模块远端同步。

## 8. 旧名称残留清单与原因

除本文档本身及相关历史说明外，仓库中旧名称 `HypoMux` / `hypomux` / `HYPOMUX` 仅保留在以下非破坏性兼容、测试契约与历史位置，没有出现在 LinkPilot 安装器/应用的用户流程、构建产物名、更新渠道或任何清理逻辑中：

- **环境变量与 secrets 读取回退**：`desktop/internal/envcompat/*`、`engine/internal/envcompat/*`、`desktop/internal/services/edition.go` 及测试、`desktop/build/cpui/package.ps1`、`ui/crates/linkpilot-ipc/src/env_compat.rs`、`.github/workflows/build.yml` / `cpui-release.yml` / `release-smoke.yml` 中的旧 secrets 回退表达式。旧名仅作为 `LINKPILOT_*` 未设置时的只读回退，新名始终优先。
- **隔离与拒绝测试**：`desktop/installer_layout_test.go`、`desktop/installer_directory_windows_test.go`、`desktop/installer_core_upgrade_windows_test.go`、`desktop/internal/cpuipackaging/packaging_test.go`、`desktop/internal/setup/platform_windows_test.go`、`desktop/internal/platform/autostart_windows_test.go`、`desktop/internal/startup/privilege_windows_test.go`、`desktop/internal/services/settings_isolation_test.go`、`desktop/internal/services/ai_lifecycle_test.go`、`desktop/internal/headless/server_test.go`、`engine/cmd/linkpilot-engine/service_policy_windows_test.go` 及 IPC/UI 测试。它们显式验证 LinkPilot 拒绝或忽略 HypoMux 名称、路径与遗留数据，并且安装器/服务/平台代码不引用 HypoMux 命名空间（静态命名空间断言会禁止生产安装器出现旧名称）。
- **历史文档与升级器夹具**：`docs/migration/ui-migration-matrix.md` 等历史迁移记录中的旧源码路径仅作为归档来源引用；`desktop/internal/services/updater_test.go`、`updater_edition_test.go` 中的旧仓库/安装包名仅作为上游更新器拒绝/兼容夹具；`desktop/frontend/src/components/ai/skins/package.test.ts` 的旧皮肤 id 作为数据夹具；`ui/crates/linkpilot-ui/src/pages_parity.rs` 等注释仅用于记录历史来源。

HypoMux 的安装目录、服务、注册表、自启动、任务、防火墙规则与用户数据完全由 HypoMux 自身管理；LinkPilot 的安装、升级、卸载和启动均不会触碰它们。
