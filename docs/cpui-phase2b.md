# LinkPilot CPUI 重构 Phase 2b 报告（Core Service、独立更新通道与 CPUI 发布工作流）

- 分支：`LONGHEIHEI/cpui-refactor`（基线提交 `9f9cf00`，Phase 0/1/2 已提交）
- 范围：CPUI 便携 NSIS 真实编译验证、CPUI 独立更新渠道与资产选择、`LinkPilotCore` 服务策略最小扩展、CPUI 安装器服务注册/自检、CPUI 发布工作流与静态测试、文档同步
- 前置报告：[`docs/cpui-phase2.md`](cpui-phase2.md)、[`docs/cpui-phase1.md`](cpui-phase1.md)、[`docs/cpui-phase0.md`](cpui-phase0.md)
- 日期：2026-12-20
- 当前状态补充（NSIS 3.11 GitHub 镜像）：`.github/workflows/cpui-release.yml` 现在固定使用 GitHub 托管的 `tauri-apps/binary-releases` NSIS 3.11 便携 zip（2,361,546 bytes，SHA-256 `C7D27F780DDB6CFFB4730138CD1591E841F4B7EDB155856901CDF5F214394FA1`），因为 SourceForge 会对 CI 数据中心客户端返回 HTML/挑战页而非 zip；下文第 2 节及验证表中的 SourceForge NSIS 3.10 下载与本地编译结果均为 2026-12-20 Phase 2b 历史记录。
- 当前状态补充（私有仓库认证校验）：release 校验步骤下载 GitHub Release 资产及可选 GitHub 更新渠道 `latest.json`/`.sig` 时改用带 `GITHUB_TOKEN` 的认证 `gh`/GitHub API，因为仓库为私有，匿名下载会返回 404；CNB 校验与 Ed25519 验证逻辑不变。

## 摘要

Phase 2b 在保持 Wails 入口、旧 React 前端、Wails 安装器/签名/更新资产名称与 `engine/` 网络/代理/TUN/路由逻辑不变的前提下，补齐 CPUI 进入独立发布与自动更新闭环所需的最小实现：

- **CPUI 便携 NSIS 真实编译**：从官方 SourceForge 下载 NSIS 3.10 便携 zip 到临时目录，校验 SHA-256 后解压，仅使用其 `makensis.exe` 编译 `desktop/build/cpui/package.ps1` 的输出；修复/验证脚本后生成 `LinkPilot-CPUI-Setup-2.9.0-beta.1.exe` 与 `.sha256`、`cpui-package-manifest.json`、`SHA256SUMS.txt`，并用 `/V4` 再次编译得到字节完全一致的产物。未安装系统软件、未执行安装器。
- **CPUI 独立更新通道**：Rust 后端启动配置显式注入 `LINKPILOT_EDITION=cpui`；Go 更新服务新增 edition 语义，CPUI 只读取 `linkpilot-cpui-update-channel` / `linkpilot-cpui-update-channel-preview` 的签名 manifest，只接受并下载 `LinkPilot-CPUI-Setup-<version>.exe`；Wails 默认通道、URL、资产名与行为保持不变，两个 edition 在 manifest、release、路径、镜像与 helper 环境变量层面互相拒绝。新增离线 fake HTTP 测试覆盖检查结果、资产选择、SHA-256 校验、下载失败、缺失 CPUI 资产、跨 edition 拒绝与 helper 环境变量强制。关于/更新页文案、更新进度、确认对话框与 toast 明确 CPUI 独立通道与 CPUI 安装包。
- **`LinkPilotCore` 支持 CPUI**：`engine/` 服务策略最小扩展为同时钉住桌面入口与 pipe 客户端：Wails 仍为 `linkpilot.exe`（客户端同路径），CPUI 为 `linkpilot-ui.exe` + 同目录 `linkpilot-backend.exe`（实际 Core pipe 客户端）；旧注册表策略缺省客户端字段时按旧行为回退。CPUI 机器级安装器在 `apply` 后调用 `linkpilot-engine.exe install-service --desktop "$INSTDIR\linkpilot-ui.exe"`，再运行 `linkpilot-backend.exe --core-service-self-test` 验证管理员/服务握手与 `engine.status` / `health.check` RPC；失败回滚并返回错误码 72/73。升级前停止/禁用旧服务，卸载器继续移除服务与策略。
- **CPUI 发布工作流**：新增 `.github/workflows/cpui-release.yml`，仅由新建 `v*` 标签触发，于 `windows-2025` 用系统 Go/Rust 与 runner 临时目录中的固定哈希便携 NSIS 3.10 运行 `package.ps1 -OutputRoot "$env:RUNNER_TEMP\cpui-release" -Makensis $env:MAKENSIS`，校验并上传安装包、`.sha256`、`cpui-package-manifest.json`、`SHA256SUMS.txt`；`ubuntu-latest` 发布作业始终用内置 `GITHUB_TOKEN` 创建/更新 GitHub Release 并校验资产（无需任何仓库 secrets，发布说明缺失时生成回退说明）；仅在配置 `CNB_TOKEN`/更新清单签名密钥时可选执行 CNB Release、`latest.json` 签名与 CPUI 更新渠道分支发布及校验。未改动 Wails `.github/workflows/build.yml` 的构建、SignPath 签名和 `LinkPilot_Setup_<version>.exe` 发布步骤。
- **验证**：Go engine 全量 `gofmt`/`go vet`/`go test ./...` 通过；desktop 指定包 `gofmt`/`go vet`/测试通过；Rust `fmt`/`clippy`/测试（11 IPC 单元 + 10 IPC 集成 + 51 UI）与 release 构建通过；CPUI 安装器真实编译与 `/V4` 静态检查通过；打包脚本临时目录测试、工作流静态契约测试、Rust 更新文案静态测试通过。
- **空闲资源初测**：在隔离临时目录用 release 版 `linkpilot-ui.exe --silent` + `linkpilot-backend.exe`（无引擎二进制、临时 `LINKPILOT_DATA_DIR`、隐藏窗口、不触发更新检查）测得 UI Private 约 3.5 MiB / WorkingSet 18.85–27.30 MiB，backend Private 约 48 MiB / WorkingSet 9.55–52.09 MiB，5 s 空闲 CPU 增量均为 0；详见第 9 节。
- **未验证/剩余**：按云主机 RDP 安全约束，未执行真实安装器/卸载器/服务注册启动停止删除/更新器下载安装/签名；未在 GitHub Actions 实际运行新工作流；CPUI 安装器当前未配置 Authenticode 代码签名，正式 CPUI 更新下载后的安装仍受现有 `verifyDownloadedInstallerAuthenticity`（要求发布者为 SignPath Foundation）约束，需在发布前配置现有签名钩子/证书；DWM/壁纸目视验收仍待本地桌面。

## 1. 范围、约束与安全审计

- 保留 `engine/` 的网络/代理/TUN/路由/WFP/DNS 逻辑不变，仅修改 Core 服务策略与 pipe 客户端校验以支持 CPUI 文件名；保留 Wails 入口 `desktop/main.go`、旧 React 前端、Wails NSIS `project.nsi` 与构建工作流；CPUI crates 继续精确锁定 `=0.4.0` 并提交 `ui/Cargo.lock`。
- **云主机 RDP 安全约束**：未执行任何可能断开 RDP 或修改主机网络/系统状态的操作：未运行安装器/卸载器、未注册/启动/停止/删除真实 `LinkPilotCore` 服务、未调用 `engine.start`/TUN/路由/代理/WFP/防火墙/DNS/网络服务/3389/关机/重启/注销/explorer 操作、未改 DPI/分辨率/全屏；未安装 NSIS 到系统、未改 PATH/注册表、未使用 choco/winget。空闲资源初测首轮未隔离试跑时，backend 通过同目录发现短暂启动 `linkpilot-engine.exe` pipe host 以响应只读 `engine.status` 快照（未下发 `engine.start` 或任何 TUN/网络/系统配置指令，随 UI 退出后无残留）；随后把 release 二进制复制到不含引擎的隔离临时目录复测，确认 `new_engine_processes=0` 且无残留进程，第 9 节采用隔离数据。
- 允许的便携工具操作：从 SourceForge 官方地址下载 NSIS 3.10 zip 到 `C:\Users\longqiuyu\AppData\Local\Temp\opencode\nsis-portable\`，解压后仅调用 `makensis.exe` 编译；未修改仓库外系统配置。
- 未执行任何真实更新器下载/安装、未运行编译出的 CPUI 安装器；自动化测试只使用临时目录、fake HTTP/struct fixtures 与参数错误路径。
- 仅在 `LONGHEIHEI/cpui-refactor` 提交；未改 `main`，未 force push，未开 PR；未使用 `websearch`/`webfetch`。

## 2. 便携 NSIS 编译与安装器

### 2.1 工具版本与来源（Phase 2b 历史本地验证，NSIS 3.10 / SourceForge）

| 项目 | 值 |
| --- | --- |
| 工具 | NSIS 3.10 便携 zip（`nsis-3.10.zip`） |
| 来源 URL | `https://sourceforge.net/projects/nsis/files/NSIS%203/3.10/nsis-3.10.zip/download` |
| zip 大小 | 2,358,406 bytes |
| zip SHA-256 | `FCDCE3229717A2A148E7CDA0AB5BDB667F39D8FB33EDE1DA8DABC336BD5AD110`（工作流内校验同值） |
| 本地路径 | `C:\Users\longqiuyu\AppData\Local\Temp\opencode\nsis-portable\nsis-3.10\makensis.exe` |
| `makensis /VERSION` | `v3.10` |

### 2.2 基线编译（干净 `9f9cf00`）

命令：

```powershell
powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -File .\desktop\build\cpui\package.ps1 -SkipBuild -OutputRoot C:\Users\longqiuyu\AppData\Local\Temp\opencode\cpui-package-baseline -Makensis C:\Users\longqiuyu\AppData\Local\Temp\opencode\nsis-portable\nsis-3.10\makensis.exe
```

产物：`LinkPilot-CPUI-Setup-2.9.0-beta.1.exe`，大小 49,958,681 bytes，SHA-256 `59017cd9881841b66ec73b4e89bab79aedccc443aaa92b5eb610e1106cd49ca0`；日志：`C:\Users\longqiuyu\AppData\Local\Temp\opencode\cpui-baseline-compile.log`。未执行。

### 2.3 Phase 2b 重新编译（含服务注册与自检改动）

先重建所有受影响二进制：`engine/cmd/linkpilot-engine` → `desktop/bin/linkpilot-engine.exe`（9,200,640 bytes），`desktop/cmd/linkpilot-backend` → `desktop/bin/linkpilot-backend.exe`（10,756,096 bytes），`desktop/cmd/linkpilot-cpui-setup` → `desktop/bin/linkpilot-cpui-setup.exe`（3,451,904 bytes），`ui` release 构建 `ui/target/release/linkpilot-ui.exe`（9,796,608 bytes）。随后以 `package.ps1 -SkipBuild` 暂存并编译：

```powershell
powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -File .\desktop\build\cpui\package.ps1 -SkipBuild -OutputRoot C:\Users\longqiuyu\AppData\Local\Temp\opencode\cpui-package-phase2b -Makensis C:\Users\longqiuyu\AppData\Local\Temp\opencode\nsis-portable\nsis-3.10\makensis.exe
```

- 产物：`LinkPilot-CPUI-Setup-2.9.0-beta.1.exe`，大小 **42,708,046 bytes**，SHA-256 **`b217aa358fe81041ecbea6309fed0f067302c08632549a86f8054d2d0dc0b403`**；同名 `.sha256` 内容与之一致。
- 元数据：`cpui-package-manifest.json` 记录版本 `2.9.0-beta.1`、machine scope、6 个暂存文件（其中 `linkpilot-ui.exe` SHA-256 `e30892f3…`、`linkpilot-backend.exe` `9b1a7376…`、`linkpilot-cpui-setup.exe` `25dc6437…`、`linkpilot-engine.exe` `2cd17312…`、`sing-box.exe` `8f30682e…`、`wintun.dll` `e5da8447…`）及安装器 built/sha256/未签名状态；`SHA256SUMS.txt` 同步记录。
- 打包日志：`C:\Users\longqiuyu\AppData\Local\Temp\opencode\cpui-phase2b-compile.log`。
- `/V4` 复编译验证（直接调用便携 `makensis.exe`，输出到 `…\cpui-package-phase2b-v4\`，相同 defines）：退出码 0；总大小 42,708,046 bytes，SHA-256 与上面完全一致；详细日志 `C:\Users\longqiuyu\AppData\Local\Temp\opencode\cpui-phase2b-makensis-v4.log`；无 NSIS warning/error。`/V4` 日志确认生成安装段顺序：`begin → CloseRunningLinkPilot → StopCoreServiceForUpgrade → … → apply → install-service --desktop "$INSTDIR\linkpilot-ui.exe" → health-check "$INSTDIR\linkpilot-backend.exe" --core-service-self-test → 快捷方式/注册 → commit → 旧版本清理`，卸载段调用 `uninstall` 的 Core 服务移除与网络恢复路径。
- 编译产物从未执行；未签名。

### 2.4 CPUI 安装器服务步骤（`desktop/build/cpui/installer.nsi`）

- 保留 UTF-8 BOM（`EF BB BF`）。机器级安装（非 `WAILS_INSTALL_SCOPE=user`）在 `apply` 事务成功后、写快捷方式/注册表前：
  1. `StrCpy $LinkPilotSetupOperation "install-service"`，详情 `$(CoreServiceInstalling)`，执行 `"${LINKPILOT_PROTECTED_CORE_BIN}\linkpilot-engine.exe" install-service --desktop "$INSTDIR\linkpilot-ui.exe"`（超时 60s）；失败时记录输出、`RollbackSetupTransaction`、`SetErrorLevel 72`、`Abort "$(CoreServiceInstallFailed)"`。
  2. `StrCpy $LinkPilotSetupOperation "health-check"`，执行 `"$INSTDIR\linkpilot-backend.exe" --core-service-self-test`（超时 45s）；失败时回滚、退出码 73、中止并提示查看 `LinkPilot\SetupTransaction\setup.log`。
  3. 成功后 `DetailPrint "$(CoreServiceInstalled)"`。
- 新增中英文 LangString：`CoreServiceInstalling`、`CoreServiceInstalled`、`CoreServiceInstallFailed`。
- 升级路径继续先 `StopCoreServiceForUpgrade` 禁用并停止旧 `LinkPilotCore`，再替换文件，由新 `install-service` 恢复自动启动；卸载路径继续停止并调用 `engine remove-service`/`sc.exe` 删除服务并清理 `CoreServicePolicy`。
- 静态测试 `desktop/internal/cpuipackaging/packaging_test.go` 更新为要求服务步骤存在、顺序位于 `apply` 与 `commit` 之间，并移除之前禁止 `install-service`/`--core-service-self-test` 的约束；仍禁止 WebView2、递归删除、RDP 危险命令及未授权 taskkill/netsh/schtasks。

## 3. CPUI 独立更新渠道与资产选择

### 3.1 Edition 信号与 API

- 新增 `desktop/internal/services/edition.go`：常量 `EditionEnv = "LINKPILOT_EDITION"`、`EditionWails = "wails"`、`EditionCPUI = "cpui"`；`ParseEdition` 大小写不敏感且空白归一化，未知值失败；`EditionFromEnvironment` 读取 `LINKPILOT_EDITION`（未设置默认 Wails，非法值返回错误）。
- `desktop/internal/services/updater.go`：保留 `NewUpdaterService`、`NewUpdaterServiceWithSettings` 等 Wails 默认包装；新增 `NewUpdaterServiceForEdition(edition, quit...)`、`NewUpdaterServiceWithSettingsForEdition(settings, edition, quit)`。`UpdaterService` 记录 edition，后续 URL/manifest/资产选择/下载验证均按 edition 分派。
- `desktop/internal/headless/services.go`：新增 `NewServicesWithEdition(edition)`，`NewServices()` 继续使用 Wails；`desktop/cmd/linkpilot-backend/main.go` 的 `run()` 解析 edition（非法值记录日志并退出 2），日志输出 `edition=<wails|cpui>`，并以对应 edition 构造服务图。

### 3.2 通道、URL 与资产规则

| 项目 | Wails（保持不变） | CPUI（新增） |
| --- | --- | --- |
| 正式清单 | `linkpilot-update-channel/latest.json`（GitHub raw + CNB git raw） | `linkpilot-cpui-update-channel/latest.json`（GitHub raw + CNB git raw） |
| 预览清单 | `linkpilot-update-channel-preview/latest.json` | `linkpilot-cpui-update-channel-preview/latest.json` |
| 资产名 | `LinkPilot_Setup_<version>.exe` | `LinkPilot-CPUI-Setup-<version>.exe` |
| 资产正则 | `(?i)^LinkPilot_Setup_[A-Za-z0-9][A-Za-z0-9._+\-]*\.exe$` | `(?i)^LinkPilot-CPUI-Setup-[A-Za-z0-9][A-Za-z0-9._+\-]*\.exe$` |
| 下载镜像 | CNB/ GitHub error release download URL | 同左，仅匹配上述 CPUI 文件名 |
| 预览渠道 | 同时读取 stable + preview，stable 拒绝 prerelease | CPUI stable + CPUI preview，规则同左；两者 URL/资产互不混用 |

- `validateUpdateMetadataURLForEdition`、`validateInstallerMirrorURLForEdition`、`validateReleaseInfoForEdition`、`releaseFromManifestForEdition`、`selectLatestReleaseForEdition`、`manifestURLsForEdition`、`installerNamePatternForEdition`、`expectedInstallerNameForEdition`、`officialInstallerMirrorsForEdition` 均按 edition 工作；Wails 默认函数保持原合同。
- CPUI 收到 Wails 文件名、Wails manifest URL 或 Wails Release 资产时 fail-closed（错误提示指向 `LinkPilot-CPUI-Setup-<version>.exe`）；Wails 同样拒绝 CPUI 文件名/通道。
- `updater_windows.go`：`launchInstallerAfterExitForEdition` 在 helper 启动参数中强制写入 `LINKPILOT_EDITION=<edition>`（先大小写不敏感移除已有项再追加，避免伪造）；`RunUpdateHelper` 解析 edition，非法值返回 2；下载路径验证按 edition 检查目录/文件名家族，CPUI 额外要求 CPUI 文件名提示。`updater_other.go` 保留跨平台包装。
- 哈希/签名/大小校验沿用既有全链路：Ed25519 签名 manifest、大小与 SHA-256 逐字节校验、多镜像失败/完整性失败提示；真实下载/启动仍不会在测试或本机执行。
- 新增测试：`desktop/internal/services/updater_edition_test.go`（edition 解析/环境默认与非法、CPUI 通道与资产选择、preview/stable、manifest 拒绝 Wails 名称/URL、缺失 CPUI 资产错误提示、SHA-256 不一致与全部镜像失败、下载 SHA-256 校验成功/失败、Wails 回归、跨 edition 路径辅助）；`updater_windows_test.go`（CPUI/Wails 路径校验、helper 环境变量强制、helper 非法 edition/错误资产参数）；`desktop/cmd/linkpilot-backend/main_test.go`（非法 edition 启动退出 2）。

### 3.3 Rust 侧 edition 注入与更新 UI

- `ui/crates/linkpilot-ipc/src/client.rs`：`BackendConfig::from_env()` 在发现的后端路径基础上追加 `.env("LINKPILOT_EDITION", "cpui")`，确保 CPUI UI 启动的 backend 始终按 CPUI edition 运行。
- `ui/crates/linkpilot-ui/src/pages_prefs.rs`：关于/更新区域明确显示“CPUI 独立更新通道 / CPUI update channel”徽章与说明（仅检查 `linkpilot-cpui-update-channel`，只下载 `LinkPilot-CPUI-Setup-<版本>.exe` 与 SHA-256）；下载按钮改为“下载 CPUI 安装包 / Download CPUI installer”；进度区增加“CPUI 安装包 / CPUI installer”徽章；空状态提示不会下载 Wails 安装包；已下载路径确认按钮/对话框改为“运行 CPUI 安装程序”与“验证过的 CPUI 安装程序随后启动；不会安装 Wails 版本”。
- `ui/crates/linkpilot-ui/src/main.rs`：更新下载/启动 toast 改为“CPUI 安装包已下载 / CPUI installer downloaded”“正在启动 CPUI 安装程序 / Launching CPUI installer”。
- 静态契约测试 `desktop/internal/cpuipackaging/packaging_test.go` 增加断言覆盖 `LINKPILOT_EDITION` 注入与上述 CPUI 文案，确保后续不会误回退为 Wails 资产。

## 4. `LinkPilotCore` 服务策略最小扩展（`engine/`）

- `engine/cmd/linkpilot-engine/service_policy_windows.go`：
  - 策略结构新增客户端路径/摘要字段（注册表 `ClientPath`/`ClientSHA256`），与原有 `DesktopPath`/`DesktopSHA256` 一起序列化/读取；旧策略缺少客户端字段时按旧行为回退到桌面路径/摘要，字段不完整则拒绝。
  - `buildCoreServicePolicy`：Wails 布局桌面 `linkpilot.exe`（客户端同路径）；CPUI 布局桌面 `linkpilot-ui.exe`，同目录 `linkpilot-backend.exe` 为 `ClientPath`/`ClientSHA256`；始终写入客户端字段。
  - 校验函数拒绝非成对布局/名称不匹配，确保策略与授权文件一致；`validateServiceClientExecutable` 使用客户端钉住值（兼容旧策略回退桌面）；`verifyDesktopHostImage` 允许经哈希校验的策略钉住桌面/客户端或父级目录/应用目录下的 `linkpilot.exe`、`linkpilot-ui.exe`、`linkpilot-backend.exe` 兄弟文件。
- `engine/cmd/linkpilot-engine/pipe_host_windows.go`：连接校验接受策略钉住的客户端/桌面镜像及 CPUI 兄弟回退；不改变 engine 的网络/代理/TUN/路由逻辑。
- 测试：`service_policy_windows_test.go`、`pipe_windows_test.go` 增加 CPUI 策略构建/读写/校验、旧策略兼容、成对布局拒绝、兄弟客户端/主机镜像校验等用例；`engine/` 全部 `go test ./...` 通过。
- `desktop/cmd/linkpilot-backend/main.go`：新增 `--core-service-self-test` 原生 helper 入口，20s 超时，调用 `engineclient.New()` 与 `EnsureElevated`，要求 `Elevated==true`、`Launcher=="service"`、`!Fallback`，随后顺序调用 `engine.status`、`health.check`、`engine.status` 并校验成功；失败返回 1 并输出错误，成功返回 0。该入口不执行真实网络/服务操作（安装器之外只在测试参数错误路径调用）。

## 5. CPUI 发布工作流（`.github/workflows/cpui-release.yml`）

- 触发：仅 `push.tags: ['v*']`（已移除 `workflow_dispatch` 与所有 `inputs` 分支）；并发组、checkout 与 `RELEASE_TAG` 均使用 `github.ref` / `github.ref_name`。构建与发布阶段校验标签以 `^v[0-9]` 开头。
- `build`（`windows-2025`）：checkout 指定标签（`fetch-depth: 0`）→ 校验标签 → Go（`engine/go.mod`）与 Rust stable → Cargo 缓存 → `go -C desktop run ./cmd/release-version -tag <tag> -write` 同步版本（不要求发布说明文件）→ 下载并校验固定 SHA-256 的 GitHub 托管 NSIS 3.11 便携 zip（`tauri-apps/binary-releases` 镜像；SourceForge 对 CI 返回 HTML/挑战页，已替换原 Phase 2b SourceForge 3.10 方案）到 `$RUNNER_TEMP/nsis-portable`，调用 `makensis /VERSION` → 以现有 `desktop/build/cpui/package.ps1 -OutputRoot "$env:RUNNER_TEMP\cpui-release" -Makensis $env:MAKENSIS` 完成全量 Go/Rust 构建、暂存、编译安装器、生成 `.sha256`/manifest/`SHA256SUMS.txt` → PowerShell 校验安装器唯一、非空、SHA-256 与 `.sha256`/manifest 一致 → 上传 artifact（安装器、`.sha256`、`cpui-package-manifest.json`、`SHA256SUMS.txt`）。
- 签名钩子：仅将仓库现有 package 钩子环境变量 `LINKPILOT_CPUI_SIGN_COMMAND`、`LINKPILOT_CPUI_SIGN_INSTALLER_COMMAND`、`LINKPILOT_CPUI_SIGN_CERTIFICATE`、`LINKPILOT_CPUI_SIGN_THUMBPRINT`、`LINKPILOT_CPUI_TIMESTAMP_SERVER` 从 `secrets.*` 传入构建步骤；未配置（空值）时 `package.ps1` 不执行任何签名。工作流不内置证书/密码/`.pfx`，不调用 SignPath，也不修改 Wails 签名步骤。
- `publish`（`ubuntu-latest`，`contents: write`，仅 tag push）：下载 artifact → `Detect optional publishing capabilities` 检测 `CNB_TOKEN` 与更新清单签名密钥（`LINKPILOT_UPDATE_MANIFEST_ED25519_PRIVATE_KEY`，兼容 `HYPOMUX_*` / `UPDATE_MANIFEST_ED25519_PRIVATE_KEY` 回退），以步骤输出 `cnb` / `manifest_signing` 控制可选步骤，缺失时明确记录并跳过 → `release-version -tag <tag> -github-output` 解析版本/预发布并派生 `linkpilot-cpui-update-channel` 或 `linkpilot-cpui-update-channel-preview` → 发布说明准备：`.github/release-notes/<tag>.md` 存在且非空时沿用，否则在 runner 临时目录生成包含 `## LinkPilot CPUI <version>` 与标签的回退说明 → 校验安装器/`.sha256`/manifest/`SHA256SUMS.txt` 并核对 SHA-256 → 用 jq 生成 schema v1 的 CPUI `latest.json`（资产名 `LinkPilot-CPUI-Setup-<version>.exe`，urls 为 CNB + GitHub Release 下载地址，notes 与发布说明逐字节一致）→ 仅在 `cnb` 与 `manifest_signing` 均为 true 时用 `go -C desktop run ./cmd/update-manifest-sign` 签名并用仓库内嵌公钥验证（64 字节签名）→ 仅在 `cnb` 为 true 时预检 GitHub/CNB 标签指向当前提交，创建/核对 CNB Release 并上传安装器、`.sha256`、manifest、校验 CNB 资产字节一致 → **GitHub Release 始终执行**：`Check existing GitHub Release` 后，不存在时由 `softprops/action-gh-release@v3` 创建并附带安装器、`.sha256`、`cpui-package-manifest.json`、`SHA256SUMS.txt`，已存在时先比较/跳过相同字节再 `gh release upload`（不覆盖无关 Wails 资产），随后始终从 GitHub 下载四资产逐字节校验 → 仅在 `cnb` 与 `manifest_signing` 均为 true 时创建/推送 CPUI 独立更新渠道分支并核对两个远端 commit 一致、拉取 raw `latest.json`/`.sig` 验证字节一致、schema/文件名与 Ed25519 签名。
- 只使用现有仓库 secrets：`UPDATE_MANIFEST_ED25519_PRIVATE_KEY`、`CNB_TOKEN`、`GITHUB_TOKEN`（以及现有 package 签名钩子对应的可选 secrets）；GitHub Release 仅依赖内置 `GITHUB_TOKEN`，仓库零 secrets 时首次 `v*` 标签也能发布 GitHub Release，CNB/更新渠道步骤会跳过。未新增硬编码证书，未强制签名。未改动 `.github/workflows/build.yml`、`cpui.yml` 或 `release-smoke.yml`；`cpui.yml` 严格静态测试（禁止 `secrets.`/写入权限/发布步骤）保持通过。
- 静态测试 `TestCPUIReleaseWorkflowStaticContract` 断言：仅标签触发（禁止 `workflow_dispatch`/`inputs`/分支/PR 触发）、Windows/Ubuntu runner、便携 NSIS 版本/GitHub 下载 URL/哈希/`makensis /VERSION`、package 脚本与 `-OutputRoot`/`-Makensis`、五个可选签名钩子环境变量、`release-version`/`update-manifest-sign`/现有 secrets、能力检测输出与可选步骤门控、发布说明回退、始终执行的 GitHub Release 创建/更新/资产校验、CPUI 两条通道名与 `linkpilot-cpui-update-channel-preview`、CPUI 资产名/manifest/sha256、Softprops 发布步骤、无 tab、无 choco/winget/msiexec、无 SignPath/证书/私钥、无 Wails 资产名 `LinkPilot_Setup_`、无 RDP/系统破坏命令；`TestWailsWorkflowPreservedForCPUIRelease` 断言 Wails 工作流仍保留 Wails 打包、`LinkPilot_Setup_${version}.exe`、SignPath、Ed25519 清单签名与生产安装包信任策略步骤。
- 未实际运行 GitHub Actions；工作流仅做静态契约/语法形态验证，实际 runner 环境、零 secrets 首次 GitHub Release、Secret 可用性、CNB Release API 与签名审批需推送 `v*` 标签后确认。

## 6. 验证结果

| 项目 | 结果 |
| --- | --- |
| NSIS 便携来源/版本/hash | 3.10，2,358,406 bytes，SHA-256 `FCDCE3229717A2A148E7CDA0AB5BDB667F39D8FB33EDE1DA8DABC336BD5AD110` |
| 基线 CPUI 安装器编译 | 通过：49,958,681 bytes，SHA-256 `59017cd9…` |
| Phase 2b CPUI 安装器编译 | 通过：42,708,046 bytes，SHA-256 `b217aa358fe81041ecbea6309fed0f067302c08632549a86f8054d2d0dc0b403`；`.sha256`/manifest 一致；`/V4` 日志无警告/错误且产物字节一致；未执行 |
| Engine Go | `gofmt -l .` 干净；`go vet ./...` 通过；`go test ./... -count=1` 全部包通过；重建 `desktop/bin/linkpilot-engine.exe` |
| Desktop Go | `gofmt` 干净（改动包）；`go vet` 通过：`internal/services`、`internal/headless`、`internal/setup`、`internal/cpuipackaging`、`cmd/linkpilot-backend`、`internal/engineclient`；`go test` 上述包全部通过（`internal/services` 75s 全量包含新增 edition/updater 离线测试；`cpuipackaging` 含新工作流与 UI 静态契约） |
| Desktop 根模块限制 | `go vet ./...` 仍因既有 `desktop/main.go` 的 `//go:embed all:frontend/dist` 缺少 `frontend/dist` 失败；Wails 前端未构建，未修改 Wails 入口/前端 |
| Rust | `cargo fmt --all -- --check` 通过；`cargo clippy --workspace --all-targets --locked -- -D warnings` 通过；`cargo test --workspace --locked` 通过（11 IPC 单元 + 10 IPC 集成 + 51 UI 单元 + 0 doc）；`cargo build --workspace --release --locked` 通过 |
| 重建二进制 | `desktop/bin/linkpilot-engine.exe` 9,200,640 bytes；`desktop/bin/linkpilot-backend.exe` 10,756,096 bytes；`desktop/bin/linkpilot-cpui-setup.exe` 3,451,904 bytes；`ui/target/release/linkpilot-ui.exe` 9,796,608 bytes |
| CPUI 打包脚本/静态测试 | `desktop/internal/cpuipackaging` 全部通过（含暂存/manifest/digest/WhatIf/缺失 makensis/安装器静态/工作流静态/Rust 文案静态） |
| 真实安装/卸载/升级/服务/更新/签名 | **未执行**：受云主机 RDP 安全约束；CPUI 安装器与更新下载安装仅完成编译、静态与离线测试 |
| GitHub Actions | **未实际运行**：仅静态契约验证 |
| DWM 材质/壁纸目视 | **待本地桌面目视验收**（RDP 可能不合成 backdrop） |

## 7. 已知差距、风险与后续

- **CPUI 安装器 Authenticode 信任策略未闭环**：现有 `updater_authenticode_windows.go` 在真实 Windows 下载后要求签名发布者为 `SignPath Foundation`。本机及新工作流当前未配置 CPUI 签名证书；`cpui-release.yml` 仅预留现有 `LINKPILOT_CPUI_SIGN_*` 钩子且为空时不签名。因此 CPUI 更新检查、manifest 签名、资产选择、SHA-256 校验与下载逻辑已完成并通过离线测试，但未签名 CPUI 安装包在真实更新“运行安装程序”路径会被 Authenticode 校验拒绝。正式发布前需通过现有签名钩子为 CPUI 安装器配置受信任签名（或后续单独评审信任策略，不能在本阶段放宽 Wails/CPUI 校验）。`release-smoke.yml` 目前仍只验证 Wails 渠道，后续可扩展 CPUI 渠道只读冒烟。
- **真实安装/服务/网络矩阵未验证**：安装器服务注册、`linkpilot-backend.exe --core-service-self-test`、升级时停止/重启 `LinkPilotCore`、卸载清理、ACL/所有权保护、快捷方式/自启恢复、真实更新下载/启动安装器均需在隔离 Windows 测试机或 CI 人工批准步骤验证；本机严格遵守 RDP 安全约束未执行。
- **新工作流未实际运行**：GitHub Actions 中便携 NSIS 下载、版本同步、零 secrets 首次 GitHub Release、CNB/GitHub Release 上传、Ed25519 密钥 secret、通道分支推送与 raw 校验需推送 `v*` 标签后验证；若 `LINKPILOT_CPUI_SIGN_*` secrets 未配置则产物为未签名（见上）。
- **Wails 根包验证限制**：`desktop/frontend/dist` 仍未生成，`go -C desktop vet ./...`/`go test ./...` 根包仍受既有 embed 缺失阻塞；未改动 Wails 前端/入口/NSIS/signing 资产。
- **DWM/壁纸目视与实机交互**：仍待本地桌面验收，RDP 环境未验证 Mica/Acrylic/Mica Alt 合成与真实观感。

## 8. 交付文件

| 路径 | 内容 |
| --- | --- |
| `engine/cmd/linkpilot-engine/service_policy_windows.go`、`pipe_host_windows.go` | Core 服务策略客户端钉住（Wails/CPUI 成对布局、旧策略兼容）、主机镜像校验 |
| `engine/cmd/linkpilot-engine/service_policy_windows_test.go`、`pipe_windows_test.go` | CPUI 策略、旧策略、成对校验、兄弟客户端测试 |
| `desktop/internal/services/edition.go` | Edition 常量/解析/环境读取 |
| `desktop/internal/services/updater.go`、`updater_windows.go`、`updater_other.go` | edition 感知更新通道/资产/manifest/路径/helper 环境变量 |
| `desktop/internal/services/updater_edition_test.go`、`updater_windows_test.go` | 离线 CPUI 更新渠道/资产/哈希/失败/路径/helper 测试与 Wails 回归 |
| `desktop/internal/headless/services.go` | `NewServicesWithEdition` 接线 |
| `desktop/cmd/linkpilot-backend/{main.go,main_test.go}` | edition 启动、`--core-service-self-test` 服务握手自检、非法 edition 测试 |
| `desktop/build/cpui/installer.nsi` | 机器级 `linkpilot-engine install-service --desktop linkpilot-ui.exe`、backend 服务自检、回滚错误码、中英文 LangString |
| `desktop/internal/cpuipackaging/packaging_test.go` | 安装器服务步骤静态断言、CPUI 发布工作流静态契约、Rust edition/文案契约、Wails 工作流保留断言 |
| `ui/crates/linkpilot-ipc/src/client.rs` | CPUI 后端启动注入 `LINKPILOT_EDITION=cpui` |
| `ui/crates/linkpilot-ui/src/{pages_prefs.rs,main.rs}` | CPUI 独立更新通道/资产文案、进度徽章、确认对话框与 toast |
| `.github/workflows/cpui-release.yml` | CPUI 标签构建/便携 NSIS/上传/发布/CPUI 更新渠道工作流 |
| `docs/cpui-phase2b.md`、`docs/README.md`、`ui/README.md`、`docs/migration/ui-migration-matrix.md` | Phase 2b 报告与文档同步 |

## 9. release 空闲资源占用初测（安全隔离）

> 对应补充目标（低资源占用与 UI 打磨）的基线记录；仅做安全只读初测，未触碰真实网络/系统设置、未启动引擎/TUN、未触发更新检查或执行安装器。以下为临时隔离试跑快照，供下一阶段资源优化对比，不构成性能承诺。

### 9.1 环境与方法

- 主机：Windows 11 IoT Enterprise LTSC 10.0.26100（64-bit），AMD EPYC 9J14（4 核/8 逻辑处理器），PowerShell 5.1.26100.9818，测试日期 2026-12-20。
- release 二进制（未改动）：
  - `ui/target/release/linkpilot-ui.exe`：9,796,608 bytes，SHA-256 `e30892f382460b23da77388b9680f58661db916f598b8075ca62425f4cec0d97`。
  - `desktop/bin/linkpilot-backend.exe`：10,756,096 bytes，SHA-256 `9b1a737657a4bf66bc93c1bd48e1a7317adf92ba918559a6e792e188a37733fe`。
- 隔离方式：把上述 release 二进制复制到**不含 `linkpilot-engine.exe`** 的临时目录；子进程环境设为 `LINKPILOT_BACKEND=<临时 backend 副本>`、`LINKPILOT_DATA_DIR=<临时 profile>`、`LINKPILOT_ENGINE_PATH=<不存在的临时路径>`，`LINKPILOT_EDITION` 由 UI 注入为 `cpui`；工作目录与 profile 均位于临时目录，未读写真实用户配置。UI 以 `--silent` 启动隐藏普通窗口（不改 DPI/分辨率/全屏），不进入更新页，不触发更新检查，不执行任何变更操作。
- 采样：确认 backend 子进程已启动后等待 10 s 记录 sample1，再等待 5 s 记录 sample2 并计算 CPU 增量；通过 `Get-Process` 读取 `WorkingSet64`、`PrivateMemorySize64`、`TotalProcessorTime`、线程数与句柄数。结束时用 `EnumWindows` 向 UI 顶层窗口发送正常 `WM_CLOSE`：UI 退出码 0，backend 随标准输入关闭退出；确认无残留 `linkpilot-ui`/`linkpilot-backend`/`linkpilot-engine` 进程，且 `new_engine_processes=[]`。
- 单独 backend 采样：直接启动 release backend，标准输入保持打开但不发送任何 RPC，`LINKPILOT_EDITION=cpui`、临时 profile、工作目录临时目录，8 s 与 13 s 两次采样，关闭 stdin 后退出码 0。
- 原始脚本/JSON 位于 `C:\Users\longqiuyu\AppData\Local\Temp\opencode\cpui-idle-metrics\`（`backend-only.json`、`ui-backend-idle-isolated.json`、`measure-ui-isolated.ps1`，均未提交）。

### 9.2 初测数据（1 MiB = 1024² bytes）

| 场景 | 进程 | WorkingSet（MiB） | Private（MiB） | CPU 累计（s） | 空闲 5 s CPU 增量（s） | 线程 / 句柄 |
| --- | --- | --- | --- | --- | --- | --- |
| backend 单独空闲（8 s 采样） | backend | 9.55（10,010,624 bytes） | 45.66（47,878,144 bytes） | 0.016 | 0（8→13 s） | 9 / 124 |
| UI + backend 隔离运行 #1（backend 启动后 10 s 采样） | UI | 27.30（28,622,848 bytes） | 3.50（3,665,920 bytes） | 0.062 | 0 | 18 / 276 |
| 同上 #1 | backend | 52.09（54,616,064 bytes） | 47.89（50,221,056 bytes） | 0.062 | 0 | 12 / 164 |
| UI + backend 隔离运行 #2（同法复测） | UI | 18.85（19,767,296 bytes） | 3.53（3,698,688 bytes） | 0.078 | 0 | 18 / 272 |
| 同上 #2 | backend | 14.12（14,802,944 bytes） | 48.44（50,790,400 bytes） | 0.016 | 0 | 13 / 172 |
| 合计（#2 sample2） | UI + backend | 32.97 | 51.97 | — | — | — |

### 9.3 解读、波动与安全说明

- **空闲 CPU**：backend 单独及 UI+backend 隔离运行的 5 s 采样窗口内 CPU 增量均为 0（8 逻辑核下折算单核 0%）；Phase 2b 未新增高频轮询、常驻刷新线程或更新检查，空闲空状态无壁纸解码（临时 profile 无壁纸路径）。该结果仅覆盖此隐藏窗口空闲窗口，不代表打开连接/诊断/壁纸等页面时的开销。
- **内存基线**：UI 的 Private 稳定在约 3.5 MiB；backend 的 Private 约 45.7–48.4 MiB（单独空闲略低，UI 启动的只读快照请求使其略增），两者合计 Private 约 52 MiB。WorkingSet 受共享页、首次执行扫描和系统缓存回收影响波动较大（隔离两次 UI 18.85–27.30 MiB、backend 14.12–52.09 MiB），其中两次 UI 合计约 33–79 MiB；后续资源优化对比建议固定预热流程、同目录多次采样取中位数，同时关注 UI 线程数 18、句柄 ~270 与 backend 线程 9–14、句柄 124–187。
- **首轮未隔离试跑说明**：在复制到隔离目录之前的首轮 UI 空闲试跑中，backend 通过同目录发现短暂启动了 `linkpilot-engine.exe` pipe host 以响应 UI 的只读 `engine.status` 快照；未下发 `engine.start`、TUN、路由、代理、DNS、服务或防火墙等任何变更指令，UI/backend 退出后确认无残留进程。随后改为上述不含引擎二进制的隔离副本复测，确认未启动任何引擎进程（`new_engine_processes=[]`）且无残留；本报告采用隔离复测数据，后续空闲测量也应使用无引擎的隔离副本以避免意外拉起引擎。
