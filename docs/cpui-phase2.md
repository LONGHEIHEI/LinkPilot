# LinkPilot CPUI 重构 Phase 2 报告（方向 1：DWM 材质/壁纸 + 打包 CI）

- 分支：`LONGHEIHEI/cpui-refactor`（基线提交 `5278a25`，Phase 0/1 已提交）
- 范围：原生 DWM 材质与全窗口壁纸、Rust 后端发现与缺失提示、CPUI 独立安装布局/NSIS 安装器/打包脚本、更新器/卸载兼容、Windows CPUI CI
- 对应工作区说明：[`ui/README.md`](../ui/README.md)
- 前置报告：[`docs/cpui-phase1.md`](cpui-phase1.md)、[`docs/cpui-phase0.md`](cpui-phase0.md)
- 日期：2026-12-20

## 摘要

Phase 2 在保持 Wails 入口、旧 React 前端、原有 Wails 安装器与 `engine/` 不变的前提下，补齐 CPUI 0.4.0 桌面壳的原生窗口效果和独立发布链路：

- **原生 DWM 材质**：Rust 壳通过 `cpui::raw_window_handle` 取得**自身主窗口** Win32 `HWND`，调用 `DwmSetWindowAttribute`（沉浸式深色、系统 backdrop、圆角、边框色）与 `DwmExtendFrameIntoClientArea`；对不支持的 Windows 版本/调用失败降级为不透明窗口并返回诊断日志，在“外观”页展示请求/有效材质与 HRESULT。
- **全窗口壁纸**：Go 外观服务在 `appearance.snapshot` 中派生只读本地壁纸路径 `localBackgroundPath`（在 Save/ImportBackground 中剥离，不落盘）；Rust 直接在 CPU 侧解码 PNG/BMP 并合成全窗口背景，支持 cover/contain/fill、面板不透明度、磨砂/模糊调整与程序化背景；JPEG/WebP 仍可保存/校验但不在本地像素合成，界面明确提示。
- **后端发现**：`linkpilot-ipc` 扩展后端候选查找（`LINKPILOT_BACKEND` 覆盖必须存在、可执行文件同目录/`backend` 子目录、仓库 `desktop/bin` 与 Cargo target 目录、工作目录布局），找不到时 UI 给出包含已搜索路径和环境变量说明的错误页。
- **CPUI 独立安装布局**：`desktop/internal/setup` 新增 `--layout cpui`，`linkpilot-ui.exe`、`linkpilot-backend.exe`、`linkpilot-engine.exe`、`sing-box.exe`、`wintun.dll` 为扁平校验 payload；独立 `linkpilot-cpui-setup.exe` 通过 `desktop/cmd/linkpilot-cpui-setup` 调用同一事务/回滚/目录校验实现；Wails 默认布局与旧安装器不变。
- **独立 CPUI 安装器与打包脚本**：新增 `desktop/build/cpui/installer.nsi`、`package.ps1`、`compute-payload-hashes.ps1`。安装器复用共享版本/安装目录/升级停止 Core/旧网络恢复脚本与事务 helper，生成 `linkpilot-ui.exe` 桌面/开始菜单入口，保留可发现的 `linkpilot-backend.exe`，安装前校验 payload SHA-256；脚本支持 `-WhatIf`、仅暂存、缺失 `makensis` 时显式失败或 `-AllowMissingMakensis`，从不安装系统软件、不下载、不执行安装器/服务/网络操作，并预留签名钩子与环境变量。
- **更新器/卸载兼容**：`linkpilot-backend.exe` 新增无头原生 helper 入口 `--run-update` 与 `--recover-network`，安装器/卸载器/旧网络恢复可调用；CPUI 安装包另名为 `LinkPilot-CPUI-Setup-<version>.exe` 并生成 `.sha256` 与 manifest。
- **CPUI CI**：新增 `.github/workflows/cpui.yml`，在 `windows-2025` 上执行 Go 格式/静态检查/测试、Rust fmt/clippy/test/release 构建、打包脚本 `-WhatIf` 与暂存构建（机器已有 `makensis` 时可选编译安装器），上传暂存目录、manifest、校验和与可选安装器产物；无签名、发布、网络安装或系统修改步骤。
- **验证**：Rust `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked`（11 IPC 单元 + 10 IPC 集成 + 51 UI 单元测试）与 `cargo build --workspace --release --locked` 全部通过；Go `gofmt`/`go vet` 与 `internal/headless`、`internal/services/...`、`internal/setup/...`、`internal/cpuipackaging`、`cmd/linkpilot-backend` 测试通过；打包脚本在临时目录用夹具验证暂存布局、manifest、SHA-256、digest 脚本、WhatIf、缺失 `makensis` 与版本不匹配路径。
- **未完成/未验证**：本机为云主机 RDP 且无 `makensis`，DWM 材质/壁纸的目视效果“待本地桌面目视验收”；NSIS 安装器未实际编译，仅做静态安全/顺序/路径校验；未执行真实安装/卸载/升级/签名或真实 CI 运行；CPUI 安装包尚未接入现有签名 Wails 更新通道（见“已知差距”）。

## 1. 范围、约束与安全边界

- 保留 `engine/` 全部内容、Wails 入口 `desktop/main.go`、旧 React 前端与 `desktop/build/windows/nsis/project.nsi` 及共享安全脚本；所有 Wails 安装器静态/运行时测试保持原样。
- CPUI crates（`cpui`、`cpui-desktop`、`cpui-icons`）继续精确锁定 `=0.4.0`；提交 `ui/Cargo.lock`。
- 仅在 `LONGHEIHEI/cpui-refactor` 提交，不修改 `main`，不 force push，不开 PR。
- 云主机 RDP 安全约束：未在主机上执行任何可能断开 RDP 或修改网络/系统状态的操作；未运行真实引擎/TUN/路由/网卡/DNS/系统代理/WFP/防火墙/服务/RDP 配置改动，未运行安装器/卸载器/更新器下载安装/退出，未安装 `makensis` 或其他系统软件。自动化打包测试只使用临时目录与夹具文件。

## 2. 原生 DWM 材质与全窗口壁纸

### 2.1 DWM 集成（`ui/crates/linkpilot-ui/src/dwm.rs`）

- 窗口句柄只来自 CPUI 的 `Ui::window_handle()`（`cpui::raw_window_handle::HasWindowHandle`），只操作当前进程自己的主窗口；不枚举其他窗口、不修改全局 DWM 设置。
- `WindowMaterial` 支持 `Opaque`/`Mica`/`MicaAlt`/`Acrylic`/`Transparent`，兼容 `solid`/`opaque`/`none`/`mica-main`/`mica-tabbed`/`transient` 等持久化别名，未知值降级为 `Opaque`。
- Backdrop 映射：`Mica -> DWMSBT_MAINWINDOW (2)`、`Acrylic -> DWMSBT_TRANSIENTWINDOW (3)`、`MicaAlt -> DWMSBT_TABBEDWINDOW (4)`、`Opaque/Transparent -> DWMSBT_NONE (1)`。
- 对自身 `HWND` 设置：`DWMWA_USE_IMMERSIVE_DARK_MODE (20)`、`DWMWA_WINDOW_CORNER_PREFERENCE (33)`、`DWMWA_BORDER_COLOR (34)`、`DWMWA_SYSTEMBACKDROP_TYPE (38)`；材质需要系统 backdrop 时调用 `DwmExtendFrameIntoClientArea`（sheet-of-glass）；并在显示/标志变化后重新清理可能恢复的 `WS_CAPTION`，避免 DWM 在 CPUI 自绘标题栏上画出原生标题栏。
- 失败/降级：`DWMWA_SYSTEMBACKDROP_TYPE`、`DwmExtendFrameIntoClientArea` 或 `DWMWA_USE_IMMERSIVE_DARK_MODE` 返回失败 HRESULT 时，`effective_material()` 将需要 backdrop 的材质降级为 `WindowMaterial::Opaque` 并标记 `fallback_opaque = true`；`DwmApplyReport::lines()/summary()` 输出请求/有效材质、各属性值和可读 HRESULT（如 `0x80070057 (E_INVALIDARG)`），供外观页诊断区域展示。`Transparent`/`Opaque` 不依赖系统 backdrop。
- 实现细节：CPUI 窗口启用透明合成（`Options::transparent(true)`，根 alpha 约 0.02）以允许 DWM backdrop 透出；本机测试仅运行纯函数/映射/降级/HRESULT 格式单元测试，未改变桌面分辨率、DPI 或全屏状态。

### 2.2 外观保存/应用与 CPU 壁纸（`appearance.rs`、`pages_prefs.rs`、`services/appearance.go`）

- Go `AppearanceService.Load()` 在本地背景存在时附加派生字段 `localBackgroundPath`（绝对路径），避免把数 MB data URL 通过 JSONL 反复传输；`Save()` 与 `ImportBackground()` 在持久化前删除 `localBackgroundPath`（与既有 `localBackgroundUrl` 一样不落盘）。新增 Go 测试覆盖路径暴露与保存剥离。
- Rust `appearance.rs` 实现纯函数：材质/强调色/主题解析、面板不透明度钳制、cover/contain/fill 保持宽高比与留白、模糊/磨砂调整、PNG/BMP 解码与像素合成、程序化背景生成；PNG/BMP 全窗口壁纸在 CPU 侧渲染并在界面中预览；JPEG/WebP 下载/保存仍由后端校验，但本地 CPU 渲染不支持像素解码，UI 显示限制说明并保留可用回退。
- 外观页支持外观预设、材质、强调色、面板材质/磨砂、不透明度、本地壁纸导入、清除与 JSON 编辑；保存/应用/预览/主题/材质/数值/滑块/清除均有 Rust 单元测试。应用材质时按稳定缓存键避免重复 DWM 调用。
- **目视验收状态**：当前仅通过编译、clippy 与单元测试；RDP 会话可能不合成 Mica/Acrylic，DWM 材质与全窗口壁纸的真实观感标记为“待本地桌面目视验收”。

## 3. 后端发现与缺失提示

- `linkpilot-ipc` 的 `backend_candidates()`/`resolve_backend()`/`discover_backend()` 查找顺序：`LINKPILOT_BACKEND`（若设置则必须指向存在的文件，否则直接报错，不用其他候选掩盖）、运行中可执行文件同目录及 `backend/` 子目录、从可执行文件回溯的仓库 `desktop/bin`、由编译期 `CARGO_MANIFEST_DIR` 推断的仓库 `desktop/bin`/`desktop` 与 `ui/target/{release,debug}`、当前工作目录及其 `desktop/bin`/Cargo target 布局。
- `IpcError::BackendNotFound` 携带完整已搜索路径列表；`util.rs` 将启动失败转换为用户可读提示，包含 `LINKPILOT_BACKEND` 用法和已搜索路径。相关解析顺序、显式覆盖错误与提示文本测试通过。
- Windows 启动子进程仍使用 `CREATE_NO_WINDOW`，后端日志只走 stderr。

## 4. CPUI 安装布局、安装器与打包

### 4.1 安装事务布局（`desktop/internal/setup/`）

- 新增 `layout.go`：`LayoutWails = "wails"`（默认）、`LayoutCPUI = "cpui"`；`command_windows.go` 解析 `--layout`，非法值返回 2；未提供时为 Wails，保持旧行为与旧测试不变。
- CPUI `makePlan` 安装 `linkpilot-ui.exe`、`linkpilot-backend.exe`、`uninstall.exe`，以及 `bin/{linkpilot-engine.exe,sing-box.exe,wintun.dll}`（机器级安装继续保护 `Core\bin` 副本）；桌面/开始菜单快捷方式指向 `linkpilot-ui.exe`。
- CPUI 编译期 payload digest 名单为扁平五文件 `linkpilot-ui.exe`、`linkpilot-backend.exe`、`linkpilot-engine.exe`、`sing-box.exe`、`wintun.dll`；`linkpilot-cpui-setup.exe` 作为 helper 单独暂存于 `$PLUGINSDIR\payload`，不纳入 payload digest。`verifyPayloadIntegrityLayout` 按布局校验完整性；CPUI 备份/替换事务开始前即验证，失败不进入提权替换。
- 旧目录清理 `cleanupPrevious` 使用两种布局拥有文件名的并集，仅精确删除 `uninstall.exe`、`linkpilot.exe`、`linkpilot-ui.exe`、`linkpilot-backend.exe`、`bin\{linkpilot-engine.exe,sing-box.exe,wintun.dll,libcronet.dll}`，不做递归删除；`ValidateTarget` 仅允许上述已拥有文件名。
- 同目录从 Wails 迁移到 CPUI 时，post-commit 精确删除旧 `linkpilot.exe` 与 `bin\libcronet.dll`；移动安装目录由事务 `cleanup-previous` 清理旧目录拥有文件。
- 新 helper 入口 `desktop/cmd/linkpilot-cpui-setup/main.go` 直接调用 `setup.Run(os.Args[1:], os.Stdout)`，安装器内以 `linkpilot-cpui-setup.exe <operation> ... --layout cpui` 调用，不再使用旧的 `--setup-transaction` 前缀。
- 测试：`layout_windows_test.go` 覆盖布局规范化/非法值、CPUI 计划（桌面/后端/引擎/受保护 Core）、Wails 默认计划不变、五文件 digest 完整性/篡改/缺后端报错、CPUI 旧布局清理、`ValidateTarget` 白名单。

### 4.2 CPUI 安装器（`desktop/build/cpui/installer.nsi`）

- 独立 NSIS 脚本，`Unicode true`，复用 `${__FILEDIR__}\..\windows\nsis\` 下的 `version.nsh`、`install-directory.nsh`、`wails_tools.nsh`、图标以及共享安全脚本（`stop-core-for-upgrade.ps1`、`compare-install-directories.ps1`、`legacy-v22-recover.ps1`）。
- 编译期通过 `desktop/build/cpui/compute-payload-hashes.ps1 -StageDir "${LINKPILOT_CPUI_STAGE_DIR}" -OutFile ... -StageDir ...` 生成 `LINKPILOT_PAYLOAD_SHA256` 并传给提权 helper。
- 安装流程顺序：暂存 helper → 打开向导时暂存并校验 payload → 判定安装目录变化 → `begin` 事务 → 关闭运行中的 LinkPilot → 停止/禁用升级前旧 `LinkPilotCore` 服务 → 恢复旧安装/旧 v2.2 网络/CPUI 旧安装的网络与引擎 → 停止 Core 进程 → `apply` 事务 → `commit` 事务 → 精确清理旧安装 → 移除旧 Wails 文件 → 恢复自启项。所有失败/中止路径经 `RollbackSetupTransaction`；中断恢复经 `RecoverInterruptedSetup`（`recover`）。
- 不包含 WebView2 bootstrapper，不执行 `install-service` 或 `--core-service-self-test`（`engine/` 服务策略硬编码桌面可执行文件名 `linkpilot.exe`，无法在不修改 `engine/` 的前提下注册 `linkpilot-ui.exe`；CPUI 后端继续使用既有提权回退）；不再嵌入旧的 `wails.files`。
- 卸载段：精确停止 `linkpilot-ui.exe`/`linkpilot-backend.exe`/旧 `linkpilot.exe` 进程，调用旧服务移除入口并按需停止/删除 `LinkPilotCore`，调用 `linkpilot-engine.exe recover`、`linkpilot-backend.exe --recover-network` 与旧 `linkpilot.exe --recover-network`，仅删除应用拥有的 `LinkPilot NAT Type Detection` 防火墙规则与旧 `\LinkPilotAutoStart` 计划任务，删除快捷方式/注册表项/精确拥有文件并仅在空目录时 `RMDir "$INSTDIR"`（无递归删除）。
- 预留 `#!finalize`/`#!uninstfinalize` 的 `signtool` 注释钩子；本机未签名。
- **未验证**：主机无 `makensis`，未实际编译安装器或执行安装/卸载；仅通过静态安全/布局/顺序测试（禁止 WebView2、service 安装/自检、递归删除、RDP 危险命令、未授权 taskkill/netsh/schtasks 等）和 `.nsi` UTF-8 BOM 检查。

### 4.3 打包脚本（`desktop/build/cpui/package.ps1`）

- PowerShell 5.1 兼容；输入/输出目录均在指定 `-OutputRoot`（默认由脚本推导，运行时不触碰已安装的 LinkPilot）。校验 `desktop/VERSION`、`version.nsh` 的 `INFO_PRODUCTVERSION` 与 4 段 `LINKPILOT_WINDOWS_VERSION` 一致，不匹配即失败且不创建输出目录。
- 构建模式：`cargo build --workspace --release --locked`（`linkpilot-ui`）并复制 `ui/target/release/linkpilot-ui.exe`，`go build` 构建 `./cmd/linkpilot-backend`、`./cmd/linkpilot-cpui-setup`、`./cmd/linkpilot-engine`（带 `-X main.version=<version> -X main.commit=<commit>`）；`-SkipBuild` 使用现有/夹具二进制。暂存六文件：`staging\linkpilot-ui.exe`、`linkpilot-backend.exe`、`linkpilot-cpui-setup.exe`、`bin\{linkpilot-engine.exe,sing-box.exe,wintun.dll}`。
- 产物：`cpui-package-manifest.json`（版本、架构、scope、六个 payload 文件的大小/SHA-256、安装器状态/原因、签名配置/执行/预留环境变量列表）与 `SHA256SUMS.txt`；`compute-payload-hashes.ps1` 生成扁平五文件 `LINKPILOT_PAYLOAD_SHA256`（排除 helper）。
- 安装器：`makensis` 只查找 `-Makensis`（显式路径权威，不回退）、`MAKENSIS`、PATH、`Program Files (x86)\NSIS`、`Program Files\NSIS`；**从不安装 NSIS**。缺失时：`-StagingOnly`/`-SkipInstaller` 正常跳过；否则需 `-AllowMissingMakensis` 才保留暂存并继续，否则非零退出并提示补装/传入开关。编译成功生成 `LinkPilot-CPUI-Setup-<version>.exe` 与 `.sha256`，并记录失败/缺失/空文件原因。
- `-WhatIf` 只打印计划（包括签名钩子不会执行），不创建任何文件/目录。
- 签名预留：`-SignCommand`/`LINKPILOT_CPUI_SIGN_COMMAND` 对暂存文件执行，`-SignInstallerCommand`/`LINKPILOT_CPUI_SIGN_INSTALLER_COMMAND` 对安装器执行；命令模板中的 `{file}` 替换为单引号转义路径，经 PowerShell `Invoke-Expression` 调用；同时预留 `LINKPILOT_CPUI_SIGN_CERTIFICATE`、`LINKPILOT_CPUI_SIGN_THUMBPRINT`、`LINKPILOT_CPUI_TIMESTAMP_SERVER`。本机未配置/未执行任何签名。
- 静态与临时目录测试：`desktop/internal/cpuipackaging/packaging_test.go`、`package_windows_test.go` 覆盖暂存布局与内容、manifest/校验和/digest 一致性、helper 不进 digest、WhatIf 不落盘/不触发钩子、缺失 `makensis` 两种策略、版本不匹配与缺失输入失败、安装器/打包脚本/CI 静态契约。

### 4.4 更新器与卸载兼容

- `desktop/cmd/linkpilot-backend/main.go` 在启动 JSONL 服务前处理 `--run-update`（`services.RunUpdateHelper`）与 `--recover-network`（`services.RecoverSystemProxy`）；参数错误/未知参数的处理有测试 `main_test.go`。
- 现有 Wails 更新流程及 `LinkPilot_Setup_<version>.exe` 资产保持不变；CPUI 安装器使用独立文件名，打包脚本生成独立暂存、manifest 与校验和。

## 5. CPUI CI（`.github/workflows/cpui.yml`）

- 触发：`main` 与 `LONGHEIHEI/cpui-refactor` 的 push、面向 `main` 的 pull_request、`workflow_dispatch`；`permissions: contents: read`，按 ref/PR 并发控制。
- `windows-2025` 任务步骤：checkout → Go setup（`go-version-file: engine/go.mod`）→ Rust stable（rustfmt/clippy）→ Cargo 缓存 → Go `mod verify`、CPUI 源码 `gofmt -l` 检查 → `go -C desktop vet ./internal/... ./cmd/...` 与限定包测试 → Rust `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked`、`cargo build --workspace --release --locked` → `package.ps1 -WhatIf` → `package.ps1 -AllowMissingMakensis`（runner 若已预装 NSIS 则自动编译，否则仅暂存）→ 上传暂存目录/manifest/SHA256SUMS 与存在的 `LinkPilot-CPUI-Setup-*.exe` 及 `.sha256`。
- 工作流不执行 choco/winget/msiexec 或其他软件安装，不进行网络下载动作，不签名，不发布 Release，不修改系统服务/网络/RDP 配置。
- 本机未运行 GitHub Actions；已通过静态 YAML 形态/关键字/安全约束测试（禁止 tab、安装命令、secrets、发布写入权限、RDP 危险项），实际 YAML 解析与 CI 通过情况待推送后验证。

## 6. 验证结果

| 项目 | 结果 |
| --- | --- |
| Rust `cargo fmt --all -- --check` | 通过 |
| Rust `cargo clippy --workspace --all-targets --locked -- -D warnings` | 通过 |
| Rust `cargo test --workspace --locked` | 通过：`linkpilot-ipc` 11 个单元测试 + 10 个集成测试（含真实 Go 后端垂直切片）、`linkpilot-ui` 51 个单元测试（DWM 映射/降级/HRESULT、外观解析/主题/面板/壁纸合成/PNG/BMP/不支持格式、后端发现/提示、UI 外观保存应用等） |
| Rust `cargo build --workspace --release --locked` | 通过，产出 `ui/target/release/linkpilot-ui.exe` 等 |
| Go `gofmt -l`、`go vet ./internal/headless ./internal/services/... ./internal/setup/... ./internal/cpuipackaging ./cmd/...` | 通过 |
| Go 测试 | 通过：`internal/headless`、`internal/services/...`、`internal/setup/...`（含 CPUI layout/digest/cleanup 测试）、`internal/cpuipackaging`（暂存/WhatIf/missing-makensis/版本/静态安全测试）、`cmd/linkpilot-backend`（原生 helper 参数测试）；`cmd/linkpilot-cpui-setup` 可编译 |
| 打包脚本夹具手动/自动验证 | 通过：临时目录暂存布局、manifest、SHA256SUMS、payload digest |
| NSIS 安装器编译/真实安装升级卸载/签名/真实更新 | **未执行**（本机无 `makensis`，且遵守 RDP 安全约束不做安装/系统修改） |
| DWM 材质/全窗口壁纸目视 | **待本地桌面目视验收**（RDP 可能不合成 backdrop） |

## 7. 已知差距与后续

- **黑色/材质目视验收待本地桌面**：仅在 `HWND` 自身上设置 DWM 属性与 CPU 壁纸合成；Mica/Acrylic/Mica Alt、透明与边框观感、DPI/多显示器下的实际效果需在本地桌面人工确认。
- **安装器未编译实测**：主机缺少 `makensis` 且不能安装；`installer.nsi` 的 NSIS 语法/宏展开、真实安装/卸载/覆盖升级、ACL/所有权保护、快捷方式、自启恢复等需在有 NSIS 的隔离 Windows 机器或 GitHub Actions 上验证；本机只做静态/暂存验证。
- **更新通道未切换**：CPUI 独立安装包 `LinkPilot-CPUI-Setup-<version>.exe` 未接入现有 Wails 签名更新清单/下载渠道；当前更新检查仍指向 Wails 资产，需后续单独设计 CPUI 更新 manifest/校验和/签名验证与迁移策略。
- **Core Service**：`engine/` 服务策略只接受桌面基名 `linkpilot.exe`，CPUI 布局不注册 `LinkPilotCore` 服务，改用后端既有提权回退；若需常驻服务能力需在允许修改 `engine/` 的后续阶段扩展服务策略。
- **壁纸格式**：CPU 全窗口渲染支持 PNG/BMP；JPEG/WebP 仅后端校验保存与页面提示，未引入图像解码依赖。
- **未在主机验证**：真实安装器/卸载器/更新器/签名执行、真实 GitHub Actions 运行、真实引擎/TUN/网络设备矩阵均未在本机执行（RDP 安全约束与缺少工具）；Wails 产物/安装器行为保持不变但未在本机重新打包。

## 8. 交付文件

| 路径 | 内容 |
| --- | --- |
| `ui/crates/linkpilot-ui/src/dwm.rs` | 自身 HWND 的 DWM 材质/圆角/边框/深色、降级与诊断、无边框保持 |
| `ui/crates/linkpilot-ui/src/appearance.rs` | 外观纯函数、PNG/BMP 解码、壁纸缩放/磨砂/不透明度合成、程序化背景与测试 |
| `ui/crates/linkpilot-ui/src/{main.rs,pages_prefs.rs,util.rs}` | DWM/壁纸应用、外观页、缺失后端提示与测试 |
| `ui/crates/linkpilot-ipc/src/client.rs` | 后端候选查找/显式覆盖校验与发现测试 |
| `desktop/internal/services/appearance.go`、`appearance_test.go` | `localBackgroundPath` 派生暴露与持久化剥离 |
| `desktop/cmd/linkpilot-backend/{main.go,main_test.go}` | `--run-update`、`--recover-network` 无头 helper 入口 |
| `desktop/cmd/linkpilot-cpui-setup/main.go` | CPUI 专用 setup helper 入口 |
| `desktop/internal/setup/{layout.go,layout_windows_test.go,command_windows.go,payload_windows.go,platform_windows.go}` | `--layout cpui` 安装/校验/清理布局支持与测试 |
| `desktop/build/cpui/{installer.nsi,package.ps1,compute-payload-hashes.ps1}` | CPUI NSIS 安装器、打包/暂存脚本、digest 生成 |
| `desktop/internal/cpuipackaging/{packaging_test.go,package_windows_test.go}` | 安装器/脚本/CI 静态安全与临时目录暂存测试 |
| `.github/workflows/cpui.yml` | CPUI Windows 检查/构建/暂存/可选安装器 CI |
| `docs/cpui-phase2.md`、`docs/README.md`、`ui/README.md`、`docs/migration/ui-migration-matrix.md` | Phase 2 报告与文档更新 |
