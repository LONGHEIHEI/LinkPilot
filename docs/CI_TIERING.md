# GitHub Actions CI 分层（Quick / Full）

LinkPilot 的常规 CI 由 [`.github/workflows/cpui.yml`](../.github/workflows/cpui.yml) 统一承担：push / PR 只运行与改动路径相关的 **quick** 检查；需要完整验证时升级为 **full**。发布标签链路由 [`.github/workflows/cpui-release.yml`](../.github/workflows/cpui-release.yml) 独立负责，不受分层规则影响。

## 触发矩阵

| 触发 | 层级 | 说明 |
| --- | --- | --- |
| push 到 `main` | quick / full | 校验 `before..head` 改动；文档仅轻量校验，普通代码路径运行受影响子集；版本/发布/共享配置改动自动升级 full |
| PR 到 `main`（opened / synchronize / reopened / labeled） | quick / full | 校验 `base...head` 改动；默认 quick；添加 `full-ci` 标签后升级 full |
| push 或 PR 带 `full-ci` 标签 | full | 任何后续同步或重新打开都会保持 full |
| 定时任务（每周一 03:00 UTC） | full | 定期完整验证，避免长期只在 quick 路径上合入 |
| Actions → **Build LinkPilot Desktop** → Run workflow | full | 手动强制完整验证 |
| 版本/发布/共享配置改动 | full | 见下方“自动升级 full” |
| Actions → **Validate Go Engine** → Run workflow | full（仅引擎） | 保留独立的手动完整引擎校验入口 |
| 定时任务（每周一 03:30 UTC）/ 手动 **Build Desktop** | 遗留 Wails 校验 / 发布入口 | `build.yml` 不再在 push / PR 触发；定时只做 `signing_mode=none` 的完整 Wails 校验，手动仍可按原有 `signing_mode` 发布 |

说明：

- `cpui.yml` 的 `plan` job 先调用 [`.github/scripts/classify-ci-changes.ps1`](../.github/scripts/classify-ci-changes.ps1) 得到层级与受影响类别，再决定 quick / full；`docs-only` 只运行轻量校验步骤，不安装 Go / Rust，也不构建或打包。
- diff 不可用（`before` 全零、提交对象缺失、空 diff 或 git 失败）时保守回退到 full。
- 混合改动会合并 quick 类别；只要任一改动命中“自动升级 full”规则，整个运行升级为 full。

## Quick 分层规则

| 改动路径 | 运行的 quick 检查 |
| --- | --- |
| 仅文档：`*.md`、`*.markdown`、`docs/**`、`LICENSE*` / `NOTICE*` / `COPYING*`（含 `.github/release-notes/*.md`） | 仅校验分类为 docs-only，跳过构建/测试 |
| 引擎：`engine/**`、`protocol/**` | `gofmt -l .`、`go mod verify`、受影响 Go 包或 `./...` 的 `go test` / `go vet`、`go build ./...` |
| 桌面 Go：`desktop/**` 中非版本元数据、非 frontend/build 的路径 | 受影响包 `go vet` / `go test`、`go build ./...`；无具体 Go 包时回退 `go vet ./internal/... ./cmd/...` |
| CPUI Rust：`ui/**` | `cargo fmt --all -- --check`；按 `ui/crates/<crate>/**` 映射到受影响 crate，逐个运行 `cargo clippy -p <crate> --all-targets --locked -- -D warnings` 与 `cargo test -p <crate> --locked`（不跑整个 workspace） |
| 前端占位：`desktop/frontend/**` | `node desktop/frontend/build.mjs`，并校验 `desktop/frontend/dist/index.html` 已同步 |
| 打包 / 工作流：`.github/workflows/**`（发布工作流除外）、`desktop/build/**`（版本相关文件除外）、`desktop/internal/cpuipackaging/**` | `go -C desktop test ./internal/cpuipackaging` 的静态契约 / 安装器布局 / 打包脚本静态测试子集 |

`desktop/frontend/package.json` 属于版本元数据，升级 full；`desktop/internal/cpuipackaging/**` 同时属于桌面 Go 与打包路径，quick 会合并两者。

## 自动升级 full

以下任一改动会触发 full（`reason=release-sensitive`）：

- 版本元数据：`desktop/VERSION`、`desktop/Taskfile.yml`、`desktop/build/config.yml`、`desktop/frontend/package.json`、`desktop/internal/services/updater.go`、`desktop/build/windows/nsis/wails_tools.nsh`、`desktop/build/windows/nsis/version.nsh`、`desktop/build/windows/info.json`、`desktop/build/windows/wails.exe.manifest`、`desktop/internal/releaseversion/**`、`desktop/cmd/release-version/**`
- 发布工作流：`.github/workflows/cpui-release.yml`、`.github/workflows/create-release-tag.yml`、`.github/workflows/release-smoke.yml`、`.github/workflows/build.yml`
- 发布脚本：`.github/scripts/**`
- 共享依赖清单：`engine/go.mod`、`engine/go.sum`、`desktop/go.mod`、`desktop/go.sum`、`ui/Cargo.toml`、`ui/Cargo.lock`
- 随包运行时：`bin/**`

未命中任何已知规则的“非文档”路径也会保守升级 full（`reason=unmatched-path`）。修改 `.github/workflows/cpui.yml` 本身只走 quick 打包静态契约检查，便于快速验证 CI 改动。

## Full 层级检查

full job 在 `windows-2025` 上执行：

- **引擎**：`gofmt -l .`、`go mod verify`、`go test ./...`、`go vet ./...`、`govulncheck@v1.6.0 ./...`、发布二进制构建
- **桌面 Go**：`gofmt`、`go mod verify`、`go -C desktop run ./cmd/release-version -check`、`go vet ./internal/... ./cmd/...`、既有 headless / services / setup / cpuipackaging / cmd 测试、`go build ./...`
- **Rust**：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked`、`cargo build --workspace --release --locked`
- **前端占位**：`node desktop/frontend/build.mjs` 并校验 `dist` 同步
- **打包**：`desktop/build/cpui/package.ps1 -WhatIf`；staging 与 `-AllowMissingMakensis` 打包；上传 `linkpilot-stage`（staging、`linkpilot-package-manifest.json`、`SHA256SUMS.txt`）以及可选安装器 `LinkPilot-Setup-*.exe` 与 `.sha256`

## 发布链路保持不变

- `v*` 标签仍由 `.github/workflows/cpui.yml` 之外的 `Release LinkPilot Desktop`（`.github/workflows/cpui-release.yml`）独立构建、签名与发布；该文件未加入分层、未放宽触发条件或校验。
- `.github/workflows/create-release-tag.yml`、`.github/workflows/release-smoke.yml` 保持不变。
- `.github/workflows/build.yml` 保留全部发布/签名/更新通道逻辑，仅把自动触发改为每周定时校验与手动 `workflow_dispatch`（默认 `signing_mode=none`，发布仍需手动选择 `publish` 与 `v*` 标签）。
- 发布版本元数据仍以 `desktop/VERSION` 为唯一来源，完整 CI 会执行 `go -C desktop run ./cmd/release-version -check`；发布步骤见 [发布版本说明](RELEASE_VERSIONING.md)。

## 本地验证分类器

无需网络或构建即可对样例路径运行分类器：

```powershell
@('engine/internal/proxy/udp.go','ui/crates/linkpilot-ui/src/main.rs') |
  Set-Content -Path "$env:TEMP\changed.txt" -Encoding utf8
./.github/scripts/classify-ci-changes.ps1 -EventName pull_request -ChangedFilesFile "$env:TEMP\changed.txt"
```

输出为 `key=value`（同时写入 `$env:GITHUB_OUTPUT` 或 `-OutputFile`），包含 `tier`、`reason`、各路径类别布尔值，以及 `engine_packages`、`desktop_packages`、`ui_crates`。新增路径类别时请同步更新分类脚本、`.github/workflows/cpui.yml` 的静态契约测试和本文档。
