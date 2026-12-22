# 指定域名走指定 DNS（Domain-specific DNS）

本文记录 LinkPilot 后端与 IPC 层的“指定域名走指定 DNS”实现。规则列表默认为空，此时 DNS/TUN 行为与之前完全一致。CPUI 设置页的域名规则编辑/校验/截图集成不在本轮后端提交范围内（见文末“未验证项与后续”）。

## 设置字段与兼容性

`AppSettings` 新增字段：

```json
{
  "dns_domain_rules": [
    {"domain": "example.com", "server": "1.1.1.1"},
    {"domain": ".cn", "server": "223.5.5.5"},
    {"domain": "*.internal.example", "server": "tls://223.5.5.5"}
  ]
}
```

- 字段名：Go `AppSettings.DNSDomainRules []DNSDomainRule`，JSON 标签 `dns_domain_rules,omitempty`；Rust `AppSettings.dns_domain_rules: Vec<DnsDomainRule>`（缺失或 `null` 按空数组处理）。
- 规则只有 `domain` 和 `server` 两个字段，不含 `enabled`，所有已保存规则均启用。
- 默认值为空数组；旧配置缺少 `dns_domain_rules` 时加载为空列表。
- 加载、迁移、更新、提交都会归一化并校验规则；已保存配置中存在非法规则时加载失败并拒绝覆盖原文件。
- 部分更新 `settings.update` / `UpdateFields(..., ["dns_domain_rules"])`：省略或 `null` 规则值会清空列表，显式 `[]` 同样清空。
- 旧版全量写入（`Update`、旧 Wails 保存）缺少该字段（`nil`/`null`）时保留已保存规则，不会丢字段；显式 `[]` 才清空。
- LinkPilot 不再提供旧配置迁移或回滚；规则只来自并保存到当前 LinkPilot 设置，不会读取 HypoMux 的配置。
- `cloneSettings`、headless IPC `settings.snapshot/update` 与 mock backend 均支持并保留该字段；`routing.changed` 的变化键同时包含 `dns_mode` 与 `dns_domain_rules`。

## 域名格式、去重与匹配顺序

归一化：去除首尾空白与点、统一小写；非 ASCII 域名使用已有 `golang.org/x/net/idna` 转成 punycode（`xn--...`）后校验 ASCII 标签。

支持的写法：

| 输入 | 归一化结果 | 匹配范围 |
| --- | --- | --- |
| `example.com` | `example.com` | 精确 `example.com` 及子域名 `*.example.com` |
| `*.example.com` | `*.example.com` | 仅子域名（不含 `example.com` 自身） |
| `.example.com` | `*.example.com` | 仅子域名（不含 `example.com` 自身） |
| `.cn` / `cn` | `*.cn` | 后缀匹配（仅子域名语义，不匹配 `cn` 自身） |

拒绝：空值/仅空白/仅点、非法字符、IP 字面量、通配符误用（如 `*example.com`、`a.*.example.com`、多余 `*`）、超长标签（>63）或域名（>253）、超过 64 条规则。

- 同一规范化域名（包括 `.example.com` 与 `*.example.com` 视为同一后缀规则）去重：后者覆盖服务器，但保留首次出现的槽位。
- 生成 sing-box DNS 规则前稳定排序：标签数多者优先（更具体优先）；同标签数时普通域名优先于仅后缀规则；其余保持输入顺序。因此 `sub.example.com` 先于 `example.com` 先于 `*.example.com`；`example.com` 同时生成 `domain: ["example.com"]` 与 `domain_suffix: [".example.com"]`，`*.example.com` 只生成 `domain_suffix: [".example.com"]`。
- 这避免先宽后窄的误匹配，文档/UI 也应按此顺序向用户说明。

## DNS 服务器格式

- 纯 IP（UDP，默认 53，可带 `:port`），例如 `1.1.1.1`、`1.1.1.1:5353`、`[2606:4700:4700::1111]:53`。
- `tcp://IP[:port]`（默认 53）。
- `tls://IP[:port]`（DoT，默认 853）。
- `https://IP[:port][/path]` 或 `https://域名[:port][/path]`（DoH，默认 443、默认路径 `/dns-query`）。
- 仅 `https://` DoH 支持域名主机（如 `https://dns.google/dns-query`），保存时统一小写、去掉末尾点并校验标签/拒绝空标签与纯数字伪 IP；`udp://`、`tcp://`、`tls://` 与裸主机仅支持 IP 字面量，域名上游（如 `tls://dns.google`、`dns.google`）会明确报错拒绝。
- 拒绝未指定地址（`0.0.0.0`/`::`）、组播、链路本地、非法端口（范围外/空端口/非数字）、用户名信息、片段、DoH 非 `/` 开头路径、`tcp/tls` 路径或查询参数，以及超过 512 字符的输入；不引入新依赖。
- 规范化：IPv6 使用裸地址存储/连接时按需加方括号；IPv4-mapped IPv6 归一化为 IPv4；UDP 省略协议前缀与默认端口，TCP/TLS/HTTPS 保留协议并省略默认端口，HTTPS 补全默认路径；DoH 域名统一小写。规范化后的服务器用于去重、manifest 指纹与 `dns-rule-N` 标签分配，解析得到的 IP 不写入规则/指纹。
- 每个唯一规范化服务器生成稳定 tag `dns-rule-N`（按规则顺序首次出现编号），沿用现有 DNS upstream 的网卡绑定（`bind_interface`/`inet4_bind_address`）、egress 语义与解析服务器路由排除（`route_exclude_address`），不绕过既有防泄漏/防回环逻辑。
- 域名 `https://` 规则在 TUN 启动生成配置前通过 Core 的 `dns.resolve`（`bootstrap: true`）按所选网卡地址族（A/AAAA）做源绑定传统 DNS 引导解析，复用 Core 的缓存/TTL/同查合并与策略绕过机制并避免递归 DoH；只解析相关 hostname 一次。sing-box 的 `server` 使用解析后的 IP，`tls.server_name` 保留原域名，所有解析出的可用 IP 都加入 `route_exclude_address`；IPv4-only 回退配置从解析结果中选择 IPv4 地址。引导失败或当前网卡地址族无可用地址时启动会给出明确错误并回滚。

## TUN/DNS 配置生成与模式差异

- DNS server 生成顺序：基础 upstream（单一 `dns-local` 或 pool 的 `dns-pool-N`）→ 域名规则独立 server `dns-rule-N` → FakeIP server（仅在需要 FakeIP 时）。`dns.final` 与 `default_domain_resolver` 保持原有默认回退语义。
- DNS `rules` 顺序：FakeIP 规则（仅在需要 FakeIP 时，始终带 `protocol: ["dns"]`）→ 用户域名规则 → pool 的 `evaluate`/`respond` 规则。域名命中优先于 pool；未命中域名走原 DNS 策略/池。
- **Redir-Host**：命中域名的 DNS 查询由指定 server 返回真实解析结果；其余走原 `dns_policy`/pool；不生成 FakeIP server/规则、不设置 `reverse_mapping`/`store_fakeip`，manifest `uses_fakeip=false`；规则集 manifest 记录域名规则指纹。
- **FakeIP**：命中域名的拦截 A/AAAA 查询仍返回 FakeIP（保持域名分流与连接域名恢复），FakeIP 规则带 `protocol: ["dns"]`，不会拦截 `route` 的 `resolve` 动作；当存在 DNS pool 或域名规则时，`resolve` 规则省略固定 `server`，让 `resolve` 按 DNS 规则使用指定 server 解析真实目标；无 pool/规则时保留原有 `server: "dns-local"`。`reverse_mapping`、`store_fakeip`、manifest `uses_fakeip` 与缓存行为保持不变。
- **与 DNS pool 共存**：`DNSUpstreams > 0` 时 pool 默认仍用于未命中域名，designated server 独立于 pool 创建；`DNSUpstreams` 为空（单一 `dns-local`）时域名规则同样生效。
- **`dns_policy` 为 `off` / `system`**：不强制启用 FakeIP、不新增 DNS hijack 规则，不改变原有 off/system 行为；域名规则仅影响 sing-box 内部 resolve（如有），并只对生成配置中实际绑定的指定 server 添加所需路由排除。域名指定 DNS 主要在 TUN 接管 DNS 时对普通应用查询生效。
- 生成配置确定、去重、tag 稳定；非法规则在设置校验阶段被拒绝，不会生成坏配置。

## 热更新与重启提示

- 规则集 manifest（`rule-set-manifest.json`）新增 `dns_domain_rules_hash`：对规范化排序后的规则列表计算 SHA-256 十六进制摘要；无规则时为空字符串。
- 修改域名规则后，下一次快照/规则集刷新报告 `restartRequired=true` 且 `restartReason="dns_domain_rules_changed"`，提示用户重启 TUN 生效。
- 重启原因优先级：`dns_mode_changed` → `dns_domain_rules_changed` → 外部规则/出口/优先级变更 → `enable_fakeip`；等价规则（大小写、空白、默认端口/协议写法不同）指纹一致不会误报，域名规则变化也不会被错误标记为 `enable_fakeip`。
- headless 路由变化键同时包含 `dns_mode` 与 `dns_domain_rules`，设置更新会触发 `settings.changed` 与 `routing.changed`（在无真实 TUN/引擎操作的前提下）。

## 限制

- 每个域名规则只在当前 sing-box DNS 配置内匹配；不支持正则/地理规则/进程条件。
- 域名上游仅支持 `https://` DoH；仍需通过 Core 传统 DNS 引导解析域名（不递归调用 DoH，缓存/TTL 与全局 DoH 主机引导一致）；DoT/TCP/UDP 域名上游仍不支持。
- 最多 64 条规则；域名最大 253 字符、单标签最大 63 字符；服务器字符串最大 512 字符。
- 规则无单独启用开关，删除即停止使用。
- `off`/`system` 策略下不劫持系统 DNS，因此普通应用查询不会走指定 server。
- 真实 Windows TUN 网卡、路由、WFP、系统 DNS 与真实公网上游未在云主机 RDP 环境执行。

## 测试与验证结果

- Go 单元/兼容测试：`desktop/internal/services/dns_domain_rules_test.go` 覆盖默认值、旧配置/全量写入/部分更新/迁移/回滚/非法规则拒绝、域名与服务器归一化/校验、去重排序与指纹、DNS server/rule 生成、adapter 绑定、排除与可用性。
- 重启提示测试：`desktop/internal/services/dns_domain_rules_restart_test.go` 覆盖 manifest 指纹、等价规则不误报、`dns_domain_rules_changed` 与 `enable_fakeip` 优先级、路由快照重启要求。
- TUN 配置矩阵：`desktop/internal/services/dns_domain_rules_tun_config_windows_test.go` 覆盖 `FakeIP`/`Redir-Host` × `auto`/`custom`/`dot`/`off`/`system`/`alidns` × 单 upstream/pool × 有/无域名规则共 48 组，逐个使用 bundled `bin/sing-box.exe check` 校验生成的 JSON，并断言 DNS servers/rules 顺序、resolve 行为、路由排除、off/system 行为与 manifest 状态；另覆盖域名 DoH 规则的引导 IP 写入、TLS `server_name` 保留、路由排除与 IPv4-only 回退配置检查。
- 域名 DoH 引导测试：`desktop/internal/services/dns_domain_rules_bootstrap_test.go` 使用假解析回调验证仅对去重后的 `https://` 域名主机按网卡地址族（A/AAAA）查询一次、过滤不兼容地址并汇总引导失败；`dns_domain_rules_test.go` 覆盖域名格式校验、规范化/指纹、引导地址选择/地址族错误与排除生成。
- 回环行为测试：`desktop/internal/services/dns_domain_rules_live_windows_test.go` 使用 bundled `sing-box.exe` 与本地回环 mock DNS/SOCKS/HTTP，覆盖 Redir-Host/FakeIP × 单 upstream/pool 四种场景：Redir-Host 命中返回指定 server 真实结果、未命中走默认；FakeIP 拦截查询返回 FakeIP 且不查询上游、路由 resolve 命中域名走指定 DNS、未命中走默认 DNS。仅绑定 `127.0.0.1` 临时端口，不创建 TUN、不改路由/DNS/网卡/服务。
- headless IPC：`desktop/internal/headless/dns_domain_rules_test.go` 覆盖 snapshot/update 归一化回写、非法规则拒绝不落盘、清空、`routingSettingsKey` 对 DNS 模式/域名规则/顺序敏感、更新触发 `routing.changed`。
- Rust：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked --offline -- -D warnings`、`cargo test --workspace --locked --offline`（12 IPC 单元 + 14 IPC 集成 + 76 UI 单元）与 `cargo build --workspace --release --locked --offline` 通过；`linkpilot-ipc/tests/client.rs` 覆盖旧快照缺省/`null`、默认值与 mock backend 往返。
- Go 验证：`gofmt`、`go vet ./internal/services ./internal/headless`、`go test ./internal/services ./internal/headless -count=1` 通过（完整测试含既有回归与上述新增测试）。

## 未验证项与后续

- CPUI 设置页（`ui/crates/linkpilot-ui/src/{main,pages_prefs,models}.rs`）已集成：FakeIP / Redir-Host 选择、域名指定 DNS 规则列表（添加、删除、同域去重、最具体优先排序、简短本地校验错误、草稿/脏字段/保存/放弃/重载）以及 DNS 缓存清除操作与结果提示；完整说明见 `docs/cpui-dns-features.md`。截图矩阵与资源测量未在本轮重跑。
- 真实 TUN 下的域名解析与分流、真实 DoT/DoH/UDP 上游、系统 DNS `off`/`system` 场景、Windows 网卡/路由/WFP 交互需在本地桌面或隔离实机人工验收；本轮仅在云主机上使用临时目录、mock、回环与 bundled sing-box `check`/回环进程验证。
