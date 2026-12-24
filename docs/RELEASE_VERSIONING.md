# 正式版、Beta 与 RC 发布

## 版本格式

- 正式版：`2.7.0`，Git 标签为 `v2.7.0`。
- Beta：`2.8.0-beta.1`、`2.8.0-beta.2`。
- RC：`2.8.0-rc.1`、`2.8.0-rc.2`。
- 同一基础版本按 `beta.2 < beta.10 < rc.1 < 正式版` 排序。

使用小写 `beta.N` / `rc.N`，序号从 1 开始，不接受 `beta1`、`bata1`、前导零或构建元数据后缀。三个基础版本段为 0–65535，预发布序号为 1–29999，以便映射 Windows 版本资源。

## 统一设置版本

在仓库根目录执行（只修改本地文件，不创建标签或发布）：

```powershell
go -C desktop run ./cmd/release-version -version 2.7.0 -write
# 后续预发布版本示例
go -C desktop run ./cmd/release-version -version 2.8.0-beta.1 -write
go -C desktop run ./cmd/release-version -check
```

`desktop/VERSION` 是本地版本源。命令同步 `desktop/frontend/package.json`、Core/Wails Taskfile、更新器、Wails 配置、Windows EXE / NSIS 元数据以及生成的 `VERSION` / `version.nsh`。README 中面向公众的最新正式版标识由正式发布时维护，不随 Beta / RC 改动。

Windows 数字版本和产品展示版本分别生成。例如：

| 展示版本 | Windows 数字版本 |
| --- | --- |
| 2.8.0-beta.1 | 2.8.0.1 |
| 2.8.0-rc.1 | 2.8.0.30001 |
| 2.8.0 | 2.8.0.65535 |

这样安装包和 EXE 的版本资源保持纯数字，正式版排在同一基础版本的所有预发布版之后。不要手动修改生成的版本字段；重新生成 Wails build assets 后再执行版本同步命令。

## 发布步骤

1. 准备 `.github/release-notes/<完整标签>.md`，例如 `v2.8.0-beta.1.md`，内容不能为空；把代码和说明合入 main。CPUI 标签发布不再强制要求该文件：缺失或为空时工作流会在 runner 临时目录生成回退说明。
2. 在 main 上运行 **Create Release Tag**，填入完整标签。工作流先验证格式和发布说明，再同步 GitHub / CNB 标签；当前未配置 `CNB_TOKEN` 时只创建/校验 GitHub 标签并跳过 CNB。
3. 运行 **Build Desktop**，选择该标签，`signing_mode` 选择 `publish`。该工作流仅手动或每周定时（`none` 校验模式）触发，不再随 push / PR 运行；标签版本会在构建、测试、签名前注入所有产品版本字段，避免安装包文件名与内部版本不一致。
4. 可用 **Release Trust Smoke Test** 指定同一标签，只读核对对应更新渠道和签名。

常规 CI 分层见 [CI 分层说明](CI_TIERING.md)：push / PR 默认只运行受影响路径的 quick 检查；完整 CI（每周定时、手动触发、`full-ci` 标签或版本/发布/共享配置改动）与发布构建会校验 `VERSION` 和生成字段是否一致，并运行完整引擎、桌面、Rust 工作区与打包验证。发布 Beta / RC 仍使用正式代码签名；`test` signing mode 只是签名测试，不是预发布渠道。

## CPUI 标签自动打包发布

`.github/workflows/cpui-release.yml` 只由新创建的 `v*` 标签 push 触发（不再支持 `workflow_dispatch`），并在构建和发布阶段校验标签以 `^v[0-9]` 开头。

- **构建**（`windows-2025`）：同步 `release-version -tag <tag> -write`（不要求发布说明文件），使用固定版本与 SHA-256 的便携 NSIS 3.11（从 GitHub 托管的 NSIS 镜像下载，避免 SourceForge 对 CI 的下载拦截）运行 `desktop/build/cpui/package.ps1`，保留现有 `LINKPILOT_CPUI_SIGN_*` 可选签名钩子，校验并上传安装器（`LinkPilot-Setup-<version>.exe`）、`.sha256`、`linkpilot-package-manifest.json` 与 `SHA256SUMS.txt`。
- **GitHub Release（始终执行）**：`publish`（`ubuntu-latest`，`contents: write`）仅使用内置 `GITHUB_TOKEN` 即可创建或更新 GitHub Release 并上传/校验上述资产，即使仓库没有配置任何 Actions secrets 也能完成首次发布。`.github/release-notes/<tag>.md` 存在且非空时沿用原文；缺失或为空时自动生成包含版本与标签的回退说明。
- **CNB（启用，可选）**：`CNB_UPDATE_CHANNEL_ENABLED` 为 `'true'`；配置 `CNB_TOKEN` 时执行 CNB 标签同步预检、CNB Release 创建与资产上传/校验，以及 CNB 更新渠道同步/校验。`CNB_TOKEN` 缺失时跳过 CNB 步骤，不会阻塞 GitHub 发布。Release 正文发布前校验 UTF-8 与常见 CP437/CP1252 乱码，通过 JSON 请求体以原始 UTF-8 字节提交，已存在但正文不一致的 CNB Release 会先自愈更新；发布后逐字节核对 GitHub 与 CNB 正文均与版本化发布说明一致。
- **GitHub 与 CNB 更新渠道（可选，需签名密钥）**：配置更新清单签名密钥（`LINKPILOT_UPDATE_MANIFEST_ED25519_PRIVATE_KEY`，兼容 `HYPOMUX_*` / `UPDATE_MANIFEST_ED25519_PRIVATE_KEY` 回退）后，工作流会签名 `latest.json`、推送 `linkpilot-cpui-update-channel` / `linkpilot-cpui-update-channel-preview` 到 GitHub，并在 CNB 可用时同步推送到 CNB，随后校验两处的原始清单与 Ed25519 签名。签名密钥缺失时这些步骤会明确记录并跳过，不会阻塞 GitHub Release。

### CNB 更新通道与镜像

- **客户端**：`desktop/internal/services/updater.go` 中 `cnbUpdateChannelEnabled = true`。客户端优先请求 CNB 签名 manifest，并在 CNB 不可用时回退 GitHub；manifest 可同时列出 CNB 与 GitHub 安装包镜像（CNB 优先），但两处元数据必须一致，且安装包仍需通过 Ed25519 清单签名、SHA-256 与大小校验；任一分片篡改或校验不一致都会失败关闭。Authenticode 作为已签名安装包的附加校验：带签名的安装包必须通过 WinVerifyTrust、可信发布者（`SignPath Foundation`）与吊销检查；当前未做 Authenticode 签名的官方安装包按已签名的 manifest/SHA-256/大小链放行（但文件若声明了签名数据却验证失败仍会拒绝）。
- **发布工作流**：`.github/workflows/cpui-release.yml` 顶部 `CNB_UPDATE_CHANNEL_ENABLED: 'true'`。`CNB_TOKEN` 已配置且 `cnb=true` 时执行 CNB 标签预检、CNB Release 上传/校验和 CNB 更新渠道同步/校验；GitHub Release 始终发布，manifest 的 `installer.urls` 在 CNB 可用时生成 `[CNB, GitHub]`，否则只生成 GitHub URL。
- **创建标签**：`.github/workflows/create-release-tag.yml` 在 `CNB_TOKEN` 为空时跳过 CNB 凭据、远端与标签同步并成功退出，只校验 GitHub 标签。

维护 CNB 更新通道需要：配置 `CNB_TOKEN` 与 Ed25519 清单签名密钥；保持 `desktop/internal/services/updater.go` 的 `cnbUpdateChannelEnabled` 和 `.github/workflows/cpui-release.yml` 的 `CNB_UPDATE_CHANNEL_ENABLED` 为 `true` 并同步相关测试断言；发布后确认 CNB 标签、CNB Release、`latest.json` / `latest.json.sig` 可匿名读取且与 GitHub 字节一致。若仓库为 private，匿名客户端访问 `raw.githubusercontent.com` 和 GitHub Release 下载 URL 会返回 404，自动更新需要公开仓库或带认证的分发方式。

## 更新渠道

用户在 **系统设置 → 常规 → 更新渠道** 选择：

- **正式版**（默认）：只读取 `linkpilot-update-channel/latest.json`。
- **预览版（Beta / RC）**：同时读取正式渠道与 `linkpilot-update-channel-preview/latest.json`，选择版本最高的有效更新。

选择持久化保存，重启及升级后继续生效。安装了预发布版本也可以切回正式渠道；程序不会自动降级，等同版本或更高版本的正式版发布后再提示升级。预览渠道用户可以升级到正式版，且仍保留预览渠道偏好。

两个渠道使用同样的 Ed25519 清单验证、安装包 SHA-256 / 大小校验与已签名安装包的 Authenticode 校验。正式渠道若误放预发布清单，客户端会拒绝该来源。首次预发布前预览渠道可能不存在，此时选择预览渠道仍可使用有效的正式渠道。

新客户端只读取上述 `linkpilot-*` 渠道并只接受 `LinkPilot_Setup_<version>.exe` / `LinkPilot-Setup-<version>.exe` 资产；旧渠道名称、旧仓库镜像与旧资产名会被拒绝。重命名前发布的旧客户端仍只读取旧更新渠道，这些旧渠道必须保持冻结，绝不能再写入新版本清单或新资产，以免误导旧客户端。旧用户需要手动下载并安装一次新的 LinkPilot 安装包，之后由新客户端接管新渠道更新；兼容边界见[重命名与兼容边界](rename-linkpilot.md)。

Beta / RC 的 GitHub 与 CNB Release 标为预发布，不设置为 latest，也不会覆盖正式渠道。旧渠道已冻结，不会被 Beta / RC 或后续正式发布覆盖；首次参与测试的旧版用户需要手动安装一次含新名称的新版安装包。

发布操作须使用包含这些工作流改动的新提交；旧标签仍会使用旧工作流。两个渠道共享应用、配置和服务身份，不支持同时安装稳定版与预览版两个实例。
