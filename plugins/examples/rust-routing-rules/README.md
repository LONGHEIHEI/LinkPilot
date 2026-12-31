# Rust Routing Rules（Rust 示例插件）

`rust-routing-rules` 使用 [`plugins/sdk/rust`](../../sdk/rust) 实现 `routing.rules` 钩子，为常见开发者包仓库与 CDN 提供域名分流规则。它只读、不申请任何权限，不会访问网络或写入 LinkPilot 配置；宿主会校验、去重并排序返回的规则，且只在用户显式预览/合并后应用。

- 插件 ID：`linkpilot.rust-routing-rules`，版本 `1.0.0`
- 运行时命令：`rust-routing-rules`（Windows 解析为 `rust-routing-rules.exe`）
- 能力：`routing.rules` → `hooks/routing.rules`
- 权限：无（初始化时通过 `host.log` 写一条初始化日志）

## 配置项（`plugin.json` → `config_schema`）

| 字段 | 类型 | 默认 | 说明 |
| --- | --- | --- | --- |
| `include_crates` | boolean | `true` | `crates.io`、`index.crates.io`、`static.crates.io`、`docs.rs` |
| `include_npm` | boolean | `true` | `registry.npmjs.org`、`registry.yarnpkg.com`、`cdn.jsdelivr.net`、`unpkg.com`、`esm.sh` |
| `include_go` | boolean | `true` | `proxy.golang.org`、`sum.golang.org` |
| `extra_domains` | string[] | `[]` | 附加域名，最多 64 个；去空白、小写、去尾部点并去重，拒绝协议/路径/端口等非法字符 |

默认返回 11 条域名规则。插件内部总规则上限为 128 条（与 Go 参考插件一致），超出时返回应用级错误。

## 构建与测试

```powershell
cd plugins/examples/rust-routing-rules
cargo test --offline
cargo fmt -- --check
cargo clippy --offline --all-targets -- -D warnings
cargo build --release --offline
```

构建产物为 `target/release/rust-routing-rules.exe`（Linux/macOS 为 `rust-routing-rules`）。插件包目录只需 `plugin.json` 和与 `runtime.command` 同名的可执行文件：

```powershell
# 在临时目录组装插件包（不要提交构建产物）
$pkg = "$env:TEMP\lp-rust-plugin\rust-routing-rules"
New-Item -ItemType Directory -Force -Path $pkg | Out-Null
Copy-Item plugin.json $pkg
Copy-Item target\release\rust-routing-rules.exe $pkg

# 使用隔离数据目录验证，不触碰 %USERPROFILE%\.linkpilot
$data = "$env:TEMP\lp-rust-plugin\profile"
desktop\bin\linkpilot-plugins.exe --data-dir $data install $pkg
desktop\bin\linkpilot-plugins.exe --data-dir $data enable linkpilot.rust-routing-rules
desktop\bin\linkpilot-plugins.exe --data-dir $data --json preview-rules linkpilot.rust-routing-rules --outbound direct
desktop\bin\linkpilot-plugins.exe --data-dir $data --json logs linkpilot.rust-routing-rules --tail 4096
desktop\bin\linkpilot-plugins.exe --data-dir $data disable linkpilot.rust-routing-rules
```

如需先构建 `linkpilot-plugins.exe`：

```powershell
cd desktop
go build -o bin\linkpilot-plugins.exe .\cmd\linkpilot-plugins
```

配置示例（`configure <id> <config.json|->`）：

```json
{ "include_go": false, "extra_domains": ["mirror.example.com"] }
```

注意：修改插件源码或可执行文件后需重新安装（同版本不同摘要会被拒绝，需提升 `plugin.json` 的 `version` 后重新安装）；构建产物与 `target/` 不要提交到仓库。
