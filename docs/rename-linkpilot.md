# LinkPilot 品牌重命名、兼容迁移与发布手册

本文记录从旧名称 **HypoMux**（含旧服务名、进程名、路径、环境变量、更新渠道与仓库地址）迁移到 **LinkPilot** 的完整边界、自动兼容策略、需要人工执行的外部仓库操作，以及安全验证结果。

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
| CPUI 安装/卸载事务助手 | `linkpilot-cpui-setup.exe` |
| Core 引擎 | `linkpilot-engine.exe` |
| CPUI 评估 PoC | `linkpilot-poc.exe` |
| 测试 mock 后端 | `linkpilot-mock-backend.exe` |
| Rust workspace 目录/crate | `linkpilot-ui`、`linkpilot-ipc`、`linkpilot-poc`、`linkpilot-mock-backend` |
| CPUI 窗口/单实例/托盘应用 ID | `com.linkpilot.ui`；PoC 为 `com.linkpilot.cpui-poc` |
| 维护者个人账号链接 | `Hypostasis-Cat` 保持不变（不是产品名） |

### 1.2 服务、管道、注册表与启动项

| 项目 | 新标识 | 旧标识（仅兼容/清理代码引用） |
| --- | --- | --- |
| Core Windows 服务 | `LinkPilotCore`（显示名 `LinkPilot Core Service`） | `HypoMuxCore` |
| Core 固定服务管道 | `\\.\pipe\LinkPilot-Core-Service` | 旧服务身份不再使用 |
| Core 按需提权随机管道 | `\\.\pipe\LinkPilot-Core-<随机十六进制>` | 旧前缀不再使用 |
| Core 服务策略注册表 | `HKLM\SOFTWARE\LinkPilot\CoreServicePolicy` | `HKLM\SOFTWARE\HypoMux\CoreServicePolicy` |
| Wails/CPUI 卸载项 | `LinkPilot`、`LinkPilotLinkPilot`（保留共享 Inno GUID） | `HypoMux`、`HypoMuxHypoMux`、`{7637d353-b9c0-4145-bc81-7a474e534d07}_is1` |
| 安装事务互斥量 | `Local\LinkPilot-Setup-Transaction` / `Global\LinkPilot-Setup-Transaction` | — |
| 旧版开机启动值 | `HKCU\...\Run` 值 `LinkPilot` | `HypoMux`（禁用/覆盖安装时清理） |
| 旧版开机任务 | `\LinkPilotAutoStart` | `\HypoMuxAutoStart`（启动修复/覆盖安装时清理） |
| 防火墙规则 | `LinkPilot NAT Type Detection` | `HypoMux NAT Type Detection`（卸载时按精确名称清理） |
| TUN 网卡 | `LinkPilot-Tun` | `HypoMux-Tun`（仅旧版恢复脚本清理） |
| 安装目录 | `%ProgramFiles%\LinkPilot`（系统）或 `%LOCALAPPDATA%\Programs\LinkPilot`（用户） | `%ProgramFiles%\HypoMux`、`%LOCALAPPDATA%\Programs\HypoMux`、嵌套 `%ProgramFiles%\HypoMux\HypoMux` |
| Core 受保护目录 | `%ProgramData%\LinkPilot\Core`（系统） | `%ProgramData%\HypoMux\Core` |
| Wails WebView 数据目录 | `%APPDATA%\linkpilot.exe` | `%APPDATA%\hypomux.exe` |
| 默认用户数据目录 | `%USERPROFILE%\.linkpilot`（支持 `LINKPILOT_DATA_DIR`） | `%USERPROFILE%\.hypomux` |

### 1.3 安装包、更新渠道与仓库镜像

| 项目 | 新名称/地址 |
| --- | --- |
| Wails 安装包 | `LinkPilot_Setup_<version>.exe` |
| CPUI 安装包与摘要 | `LinkPilot-CPUI-Setup-<version>.exe`、同名 `.sha256` |
| 更新清单资产名 | `latest.json`、`latest.json.sig`；`installer.name` 必须是上述新资产名 |
| Wails 正式渠道 | `linkpilot-update-channel` |
| Wails 预览渠道 | `linkpilot-update-channel-preview` |
| CPUI 正式渠道 | `linkpilot-cpui-update-channel` |
| CPUI 预览渠道 | `linkpilot-cpui-update-channel-preview` |
| GitHub 仓库 | `https://github.com/LONGHEIHEI/LinkPilot` |
| CNB 镜像仓库 | `https://cnb.cool/LONGHEIHEI/LinkPilot` |
| 官网子模块仓库 | `https://github.com/LONGHEIHEI/LinkPilot-web.git`（`website` 子模块） |

## 2. 首次启动数据迁移

启动迁移在 Wails 入口（`desktop/main.go`）和 CPUI 无头后端入口（`desktop/cmd/linkpilot-backend/main.go`）创建服务前调用 `services.PrepareLegacyUserData`，实现位于 `desktop/internal/services/data_migration.go`。

| 数据类别 | 旧路径（只读来源） | 新路径（迁移目标） | 说明 |
| --- | --- | --- | --- |
| 用户数据 | `%USERPROFILE%\.hypomux` | `%USERPROFILE%\.linkpilot` | 配置、日志、壁纸、缓存等；迁移成功后在目标根写入 `legacy-data-migration.json` 报告 |
| Roaming 数据 | `%APPDATA%\HypoMux` | `%APPDATA%\LinkPilot` | 逐文件复制 |
| WebView 数据 | `%APPDATA%\hypomux.exe` | `%APPDATA%\linkpilot.exe` | WebView2 用户数据 |
| Local 数据 | `%LOCALAPPDATA%\HypoMux` | `%LOCALAPPDATA%\LinkPilot` | 跳过顶层 `SetupTransaction`，避免复制旧安装事务日志 |

迁移规则：

- 仅当目标路径尚不存在时执行；只要目标根已存在（`current-exists`），整棵根跳过，绝不合并、覆盖或修改现有 LinkPilot 数据。
- 迁移采用**复制而非移动**：旧目录完整保留作为备份/回滚来源。先在目标父目录下创建临时 staging 目录，逐文件复制并保持相对路径，最后用一次原子目录重命名发布目标根。
- 只复制常规文件与目录；符号链接、特殊文件、越界相对路径记录警告并跳过；文件读取/权限/只读/损坏错误逐项记录，单文件失败不会阻塞其余文件，也不会阻塞启动。
- 若某根没有任何文件成功复制且出现错误，状态记为 `failed`，临时 staging 被清理，目标根保持不存在，旧数据保持原样；若部分成功，状态为 `migrated-with-errors`，错误写入报告日志。
- 若新旧目录同时存在，不自动合并；用户可手动从旧目录提取仍需要的数据。旧目录永远不会被启动迁移删除。
- 迁移结果通过启动日志输出（`migrated` / `migrated-with-errors` / `failed`、复制数、跳过数、错误数、旧路径），并写入记录结构 `LegacyDataMigrationReport`。用户数据根中的 `legacy-data-migration.json` 可诊断具体失败项。
- 若显式设置了 `LINKPILOT_DATA_DIR`（或仅设置旧名 `HYPOMUX_DATA_DIR` 回退）则不执行默认目录迁移，避免测试或自定义 profile 意外触碰真实用户数据。
- 旧版 `~/.hypomux/config.json` 的既有 v2.x 配置识别/手动迁移与回滚逻辑保留：新 `settings.json` 不存在时会尝试读取旧 `config.json` 并迁移网络配置与分流规则，失败时保留原文件；显式手动迁移仍会先备份当前新配置到 `settings.before-legacy-migration.json`。启动迁移复制整个旧 `.hypomux`，不会删除旧文件。

迁移实现与测试位于 `desktop/internal/services/data_migration.go`、`data_migration_test.go`，测试使用临时目录/注入复制函数覆盖全新安装、旧数据迁移、新旧共存、幂等重复启动、部分文件失败与总失败回退，不触碰真实用户目录。

## 3. 安装、升级、卸载，服务与自启动清理

### 3.1 Core 服务与策略

- 新服务固定为 `LinkPilotCore`，策略固定只允许 LinkPilot 安装目录中的 `linkpilot.exe`（Wails）或 `linkpilot-ui.exe` + 同目录 `linkpilot-backend.exe`（CPUI），不再接受旧 `HypoMux` 名称/管道。
- `engine/cmd/linkpilot-engine` 在 `install-service` 时先安全尝试移除旧 `HypoMuxCore` 服务再创建/更新 `LinkPilotCore`；`remove-service` 同时清理新服务、旧服务（若存在/标记删除中则容忍）以及两个策略注册表键。写入新策略后删除旧策略键；新策略加载/校验只接受 LinkPilot 身份。
- 旧服务清理对不存在、已删除或正在标记删除的服务容错，并区分权限/其他真实错误，测试仅使用 mock/静态断言，未在宿主机注册、启动、停止或删除任何真实服务。

### 3.2 Go 安装/卸载事务助手

- `desktop/internal/setup` 的卸载注册表项集合覆盖 `LinkPilot`、`LinkPilotLinkPilot`、旧 `HypoMux`、`HypoMuxHypoMux` 与共享 Inno GUID。快照/回滚只允许恢复该精确集合，以及新旧两个 Core 策略注册表键。
- `ValidateTarget` 接受新旧 LinkPilot 拥有名称（含旧 `hypomux-engine.exe` 引擎文件名）用于识别旧安装；旧布局清理只删除已知拥有文件（如 `hypomux.exe`、`hypomux-ui.exe`、`hypomux-backend.exe`、`hypomux.lnk`、`bin\hypomux-engine.exe` 等），保留未知文件。
- 平台层同时清理新旧 Run/StartupApproved 值与计划任务；启用开机启动时只写入新的 `LinkPilot` Run 值并清除旧值/旧审批状态，读取状态只报告新值。

### 3.3 NSIS 安装器（Wails 与 CPUI）

`desktop/build/cpui/installer.nsi` 与 `desktop/build/windows/nsis/project.nsi` 均实现了新旧双代安全清理：

- 识别并停止新旧安装的进程/Core 服务，停止服务覆盖 `LinkPilotCore` 与旧 `HypoMuxCore`，进程过滤仅使用精确的新旧镜像名。
- 升级/安装前恢复旧版网络残留时，恢复脚本 `desktop/build/windows/nsis/legacy-v22-recover.ps1` 仍只清理旧版拥有的 `HypoMux-Tun` 适配器、旧 WinINet 代理状态和旧进程；`stop-core-for-upgrade.ps1` 同时列出新旧引擎进程名。
- 卸载/安装清理新旧卸载注册表项、策略键、Run/StartupApproved 值、计划任务、旧防火墙规则、桌面/开始菜单快捷方式（`LinkPilot.lnk` 与旧 `hypomux.lnk`）。
- 旧安装目录与旧 Core 目录只做**精确文件删除 + 非递归空目录删除**，避免误删旧版或用户遗留的未知文件；旧 v2.2 的 `main.dist`、`support` 等未列入已知所有物的文件会保留，需要时由用户手动清理。新的 LinkPilot 安装目录仍沿用原有事务、回滚、自检与受保护 Core 目录规则。
- 两个 NSIS 文件保持 UTF-8 BOM；CI 与本地静态测试会检查关键宏/精确清理断言与编码。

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
- 旧用户需要**手动下载并运行一次新的 LinkPilot 安装包**（Wails：`LinkPilot_Setup_<version>.exe`；CPUI：`LinkPilot-CPUI-Setup-<version>.exe`），之后由新客户端接管新渠道更新。新安装器负责清理旧服务/旧卸载项/旧自启动残留并保留旧数据，新程序首次启动在目标目录缺失时安全复制旧数据。
- 新客户端不会读取旧渠道或旧资产；旧发布记录/历史标签上的旧资产名不会被新客户端接受。发布新版本时不要复用旧渠道分支或旧资产文件名。

## 6. 人工外部操作清单（本仓库内无法自动完成）

以下事项涉及 GitHub/CNB/官网/SignPath 等外部状态，仓库代码已按目标名称更新，但必须在外部平台人工确认：

1. **GitHub 仓库重命名**：确保主仓库最终为 `LONGHEIHEI/LinkPilot`，并让旧仓库 URL 的重定向保持可用（便于旧用户找到新安装包）；检查 Actions 默认分支、环境/审批与分支保护是否仍正常。
2. **官网仓库与子模块**：确认 `LONGHEIHEI/LinkPilot-web`（原官网仓库）已重命名/创建并同步内容，更新其中旧品牌残留与部署配置。当前仓库 `.gitmodules` 已指向 `https://github.com/LONGHEIHEI/LinkPilot-web.git`，但 `website` 子模块 gitlink 仍指向旧提交 `2196e158a2bbe4cc8a3e916146a22f1759d070b8` 且本地未检出；外部仓库就绪后需检出/更新官网内容并提交新的 gitlink 引用。
3. **CNB 镜像仓库**：将 CNB 仓库/镜像路径确认或重命名为 `https://cnb.cool/LONGHEIHEI/LinkPilot`，同步提交与标签；配置 `CNB_TOKEN` 时发布工作流会向该 URL 校验标签、上传 Release 资产并推送更新渠道分支（未配置 `CNB_TOKEN` 时 CPUI 工作流仅发布 GitHub Release，跳过 CNB 步骤）。首次启用前确认 `CNB_TOKEN` 对新路径有读写权限。
4. **新更新渠道分支**：首次 Wails/CPUI 新版本发布时由工作流自动创建 `linkpilot-update-channel` / `linkpilot-update-channel-preview` 与 `linkpilot-cpui-update-channel` / `linkpilot-cpui-update-channel-preview`（或提前手动创建并保护）；CPUI 更新渠道仅在同时配置 `CNB_TOKEN` 与更新清单签名密钥时推送。确认旧四个渠道分支保持冻结、不再推送；不要将新清单复制到旧分支。确认 GitHub/CNB 两端的标签、Release 资产与渠道分支提交一致。
5. **Secrets 迁移**：按第 4.2 节创建 `LINKPILOT_*` secrets 并验证，再删除旧 secret；确认 `SIGNPATH_API_TOKEN` 对应项目的仓库/工作流配置仍允许新仓库名，SignPath 策略与审批人仍为 `Hypostasis-Cat`/SignPath Foundation 现有配置。
6. **CPUI 签名**：若启用 CPUI 发布签名，确认新的 `LINKPILOT_CPUI_SIGN_*` hooks/secrets 已配置。未配置时 CPUI 安装包仍为未签名产物，而更新器信任策略要求可信发布者（SignPath Foundation），真实 CPUI 自动更新会被拒绝；需在真实签名环境验证。
7. **旧版本/旧渠道清理**：无需也不应删除历史 Release/旧客户端；保留旧渠道冻结状态，并通过官网/README/公告告知旧用户手动下载一次新的 LinkPilot 安装包。
8. **发布标签与版本**：首次使用新名称的发布需用包含本次工作流改动的新标签/提交，旧标签仍执行旧工作流逻辑；确认 `desktop/VERSION`、release notes、`LinkPilot_Setup_*`/`LinkPilot-CPUI-Setup-*` 资产名一致。

## 7. 本地已验证项目与安全边界

本次在云端 RDP 宿主机上严格避免触碰真实网络/服务/安装状态，未执行任何真实安装器、卸载器、服务注册/启动/停止/删除、系统更新下载/安装、防火墙/路由/适配器/DNS/系统代理/WFP/3389/RDP/关机/重启/注销操作，也未运行网络请求或 git push。验证结果如下：

- **Rust/CPUI**：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked --offline -- -D warnings`、`cargo test --workspace --locked --offline`、`cargo build --workspace --release --locked --offline` 全部通过；测试包含 12 个 IPC 单元测试、10 个 IPC 集成测试、58 个 UI 测试（PoC/mock/doc 0 测试）；生成 `ui/target/release/linkpilot-ui.exe`（9,984,512 字节）。CPUI crates 仍固定 `=0.4.0`，`ui/Cargo.lock` 保持锁定。
- **Go Desktop**：目标包测试通过——`desktop/internal/cpuipackaging`、`internal/services`、`internal/releaseversion`、`internal/envcompat`、`internal/setup`、`internal/startup`、`internal/platform`，以及根目录 `TestLegacyRecovery|TestInstaller|TestRelease|TestApplicationIdentity|TestVersionMetadata`（根测试使用临时未跟踪 `desktop/frontend/dist/index.html` 占位，随后移除；`MAKENSIS` 指向便携 NSIS）。完整 `desktop` 根 `go vet ./...`/`go test ./...` 因仓库未构建前端 `desktop/frontend/dist` 的既有 `go:embed` 限制未运行。
- **Go Engine**：`engine` 下完整 `go vet ./...` 与 `go test ./...` 全部通过（含 `internal/envcompat` 与服务/策略测试）。
- **静态检查**：6 个 `.github/workflows/*.yml` 经临时 Go 结构检查器检查均通过（无制表符、无 BOM、结构解析正常）；`desktop/build/**/*.ps1` 与 `desktop/build/cpui/package.ps1` 全部经 PowerShell AST 解析 `errors=0`；两个 NSIS 文件保留 UTF-8 BOM；旧名称审计覆盖已跟踪与未跟踪文件。
- **CPUI 安装器仅编译验证**：使用临时夹具与现有便携 NSIS 3.10 执行 `desktop/build/cpui/package.ps1 -SkipBuild`，在临时输出目录生成 `LinkPilot-CPUI-Setup-2.9.0-beta.1.exe`（168,183 字节，SHA-256 `d5880790c45d02173484dd7376867c87fa326b2325c7713c856220904403cebf`），与 `.sha256`、manifest、`SHA256SUMS` 一致；**未执行安装器**，临时目录已删除。Wails `project.nsi` 做了静态契约/提取函数测试与 BOM 检查，未在本机实际编译（缺少 Wails/staging 输出）。

尚未在本机验证、需在外部/隔离环境完成的项目：真实 GitHub Actions 运行、真实 SignPath/CPUI 签名、CNB/GitHub Release 与渠道分支同步、真实安装/覆盖升级/卸载/服务注册与核心自检、真实自动更新下载/安装、Wails 前端构建与安装器编译、交互式实机 DPI/IME/RDP 视觉验收、官网仓库与子模块远端同步。

## 8. 旧名称残留清单与原因

除本文档本身及相关 README 的迁移提示文字外，仓库中旧名称 `HypoMux` / `hypomux` / `HYPOMUX` / `hypomux-engine.exe` 仅保留在以下兼容、迁移、测试、历史与安全清理位置，没有作为新产品标识出现在用户流程、构建产物名或更新渠道中：

- **安装器清理与兼容**：`desktop/build/cpui/installer.nsi`、`desktop/build/windows/nsis/project.nsi`、`desktop/build/windows/nsis/legacy-v22-recover.ps1`、`desktop/build/windows/nsis/stop-core-for-upgrade.ps1`、`desktop/build/cpui/package.ps1`（旧名称仅用于旧布局/服务/策略/进程/网络恢复精确清理与旧环境变量读取回退）。
- **Go 兼容与环境回退**：`desktop/internal/envcompat/*`、`engine/internal/envcompat/*`、`desktop/internal/services/data_migration.go` 及其测试、`desktop/internal/services/settings.go`（旧 `~/.hypomux/config.json` 识别/手动迁移路径与提示文案）、`desktop/internal/setup/platform_windows.go` / `command_windows.go` 及其测试、`desktop/internal/platform/autostart_windows.go` 及其测试、`desktop/internal/startup/privilege_windows.go` 及测试、`engine/cmd/linkpilot-engine/service_windows.go` / `service_policy_windows.go` 及测试。相关生产逻辑仅用于识别/清理旧状态和只读回退旧环境变量。
- **Rust 兼容**：`ui/crates/linkpilot-ipc/src/env_compat.rs` 及对应 IPC/UI 测试断言，集中处理 `LINKPILOT_*` 优先、旧 `HYPOMUX_*` 只读回退。
- **工作流过渡回退**：`.github/workflows/build.yml`、`cpui-release.yml`、`release-smoke.yml` 中的旧 secrets 名称回退表达式；旧名仅用于过渡，新 secrets 优先。
- **测试契约、历史与迁移说明**：`desktop/installer_layout_test.go`、`desktop/internal/cpuipackaging/packaging_test.go`、`desktop/internal/services/updater_test.go`、`updater_edition_test.go`、`desktop/internal/services/edition_test.go`、`desktop/internal/services/settings_migration_test.go`、`desktop/internal/services/startup_feedback_test.go`、`desktop/internal/services/settings_directory_test.go` 等测试显式验证旧名称拒绝/迁移/回退；`docs/migration/ui-migration-matrix.md` 等历史迁移记录中的旧源码路径仅作为归档来源引用；`docs/rename-linkpilot.md`、`ui/README.md`、`engine/README.md`、`desktop/README.md` 中的旧名称仅用于记录映射/回退/冻结边界。本文档为说明迁移映射有意保留旧名称。

唯一需要注意的残留非精确清理点：旧 v2.2 安装目录中不属于 LinkPilot 已知清单的 `main.dist`、`support` 等文件会按设计保留，避免误删用户/未知文件；如需彻底清理可在确认内容后手动删除旧目录。
