# 指定域名走指定 DNS（Domain-specific DNS）

本文记录 LinkPilot 后端、引擎与 IPC 层的“指定域名走指定 DNS”实现。规则列表默认为空，此时 DNS/TUN 行为与之前完全一致。CPUI 的 DNS 页面已集成域名规则编辑、校验与地址族策略（见 `docs/cpui-dns-features.md`）。

## 设置字段与兼容性

`AppSettings` 新增字段：

```json
{
  "dns_domain_rules": [
    {"domain": "example.com", "server": "1.1.1.1", "address_family": "auto"},
    {"domain": ".cn", "server": "223.5.5.5", "address_family": "ipv4"},
    {"domain": "*.internal.example", "server": "", "address_family": "prefer_ipv6"}
  ]
}
```

- 字段名：Go `AppSettings.DNSDomainRules []DNSDomainRule`，JSON 标签 `dns_domain_rules,omitempty`；Rust `AppSettings.dns_domain_rules: Vec<DnsDomainRule>`（缺失或 `null` 按空数组处理）。
- 规则字段为 `domain`、`server`、`address_family`（取值 `auto`/`ipv4`/`ipv6`/`prefer_ipv4`/`prefer_ipv6`），不含 `enabled`，所有已保存规则均启用。Go `address_family` 可缺省，Rust 类型以 `auto` 作为 serde 缺省；加载/保存/比较时缺失或空值归一化为显式 `auto`。未知值拒绝。
- `server` 在 `address_family` 为 `auto` 时必填；非 `auto` 时允许留空，表示沿用全局 DNS 上游/策略解析（仅附加地址族策略）。`auto` + 空服务器判为非法（`server-required` / 中文“地址族为自动时必须填写 DNS 服务器”）。
- 默认值为空数组；旧配置缺少 `dns_domain_rules` 时加载为空列表。
- 加载、迁移、更新、提交都会归一化并校验规则；已保存配置中存在非法规则时加载失败并拒绝覆盖原文件。
- 部分更新 `settings.update` / `UpdateFields(..., ["dns_domain_rules"])`：省略或 `null` 规则值会清空列表，显式 `[]` 同样清空。
- 旧版全量写入（`Update`、旧 Wails 保存）缺少该字段（`nil`/`null`）时保留已保存规则，不会丢字段；显式 `[]` 才清空。
- LinkPilot 不再提供旧配置迁移或回滚；规则只来自并保存到当前 LinkPilot 设置，不会读取 HypoMux 的配置。
- `cloneSettings`、headless IPC `settings.snapshot/update` 与 mock backend 均支持并保留该字段；`routing.changed` 的变化键同时包含 `dns_mode`、`dns_policy`、传统/DoH/DoT 上游、DNS 出口字段、`dns_domain_rules` 与 `dns_rewrites`，并叠加运行中 TUN 的待重启原因。

## Chrome 本地 DoH 与 DNS 设置

- 设置字段 `local_doh_enabled`（默认 `false`）与 `local_doh_port`（默认 `20853`，有效范围 1–65534 且不能与 SOCKS5/HTTP 端口相同）；旧配置缺少字段时分别回退为 `false` 和 `20853`。
- 启用后桌面在启动引擎时携带 `local_doh`（仅监听 `127.0.0.1`，路径 `/dns-query`，TLS 证书/私钥由桌面生成的本机专用根 CA 签发），先做真实 TLS 健康检查，再应用当前用户 Chrome 受限策略；任何一步失败都回滚策略与运行时证书。Chrome 策略的读取/写入/删除通过已认证的提权 `LinkPilotCore` 服务 IPC `chrome_policy.manage` 定位到当前用户配置单元 `HKU\<SID>\Software\Policies\Google\Chrome`（SID 取自认证管道客户端进程令牌，所有用户作用域操作绑定该 SID，`target_sid` 仅允许与调用者一致，跨用户读取/删除/写入一律以授权错误拒绝；SID 通过 Windows API 校验并支持 Entra ID `S-1-12-...`；不接受任意根/路径/SID；仅允许 `DnsOverHttpsMode`/`DnsOverHttpsTemplates`/`CACertificatesWithConstraints` 受限名称和值类型，计算机级作用域只读用于冲突检查；普通界面不弹 UAC，服务不可用时明确失败且无降级写入）。失败启用后若策略清理成功则移除 `local_doh` 持久证书目录；策略清理失败时保留证书与所有权状态以便重试，并在停止监听前先清理策略，清理失败则中止停止/回滚并保持监听运行，避免 Chrome 指向已关闭端点。正常停止/重启且功能仍启用时保留持久证书链供复用，运行时明文目录始终清理。Chrome 查询复用引擎 Resolver，因此保留 LinkPilot 域名规则、重写/Hosts、解析记录、缓存与出口绑定，并可返回 `HTTPS`/`SVCB`/`ECH`。
- 运行中修改 `local_doh_enabled`/`local_doh_port` 会通过引擎 `local_doh.configure` 热应用：改端口先绑定新监听再关闭旧监听（绑定失败保留旧端点与策略），成功后同步 Chrome 策略/状态到实际监听端口；禁用则先在监听仍存活时清理 LinkPilot 拥有的策略值，成功后关闭监听并移除持久证书目录；策略清理失败时禁用失败并保留监听、证书与所有权状态以便重试（Chrome 不会指向已关闭端点）；监听关闭失败时按持久化 CA 恢复策略以保持运行中监听一致。叶证书续期同一监听端口原子重载证书，不重启引擎；根 CA 轮换时同步更新 Chrome 策略，轮换前对完整有效的持久化根/叶证书做快照，若加载、健康检查或策略更新失败则恢复并重载原证书，保持引擎证书与 Chrome 策略一致。持久化证书缺失、损坏或不可读时不阻塞续期，直接重新生成修复；若之后加载、健康检查或策略更新失败且没有有效快照可回滚，则关闭监听并仅清理 LinkPilot 拥有的策略值及持久证书（不会回滚到不完整旧链，避免引擎证书与 Chrome 策略不一致）。禁用、引擎停止、应用退出、启动时残留清理与卸载（`--cleanup-local-doh`，安装器记录退出码，失败设置退出码 80 并提示；非静默时弹出警告）只删除 LinkPilot 实际写入且仍与所有权记录（按值记录、值名大小写不敏感）一致的策略值，运行时目录始终清理；持久 `local_doh` 证书仅在显式禁用、启用失败且策略已清理、禁用状态下启动恢复与卸载时删除，正常停止/重启且功能仍启用时保留复用。所有路径都不触碰 Windows 证书存储、系统 DNS、路由或无关 Chrome 策略；预先存在且与目标值相同的值永远不会被记录为拥有或删除。停止与启动回滚会先清理并验证策略，再停止监听；策略清理失败时中止停止/回滚并保持监听运行、返回错误、保留证书与所有权状态以便重试。清理必须先完成并验证策略清理，成功后才移除生成的证书；策略清理或验证失败时返回非零、保留证书与所有权状态以便下次以原用户启动重试。提权清理助手会检测交互桌面（Explorer）用户，若与提权账户不同则定位该原用户的配置目录与 `HKU\<SID>` 配置单元，也支持 `--data-dir`/`--owner-sid` 显式指定。若清理目标所有者 SID 与提权账户不同（仅传 `--data-dir` 时先从所有权状态恢复 `OwnerSID`），助手会先尝试仅针对该用户数据目录下的 `local_doh` 证书目录及其后代，通过 Windows 安全 API 接管所有权并授予受限完全控制（仅当前提权 SID、SYSTEM 与原所有者，拒绝重解析点），再删除证书目录。若策略已清理并验证，但证书目录仍无法删除，助手只输出明确的残留证书警告并返回 0：Chrome 策略/信任已移除，残留的 `local_doh` 证书文件不再被 Chrome 信任且仅用于本机回环 DoH，可手动删除或下次以该用户启动 LinkPilot 时重试；只有策略清理或验证失败才返回非零并保留证书与状态。
- 所有权记录 `OwnerSID`：清理定位同一用户的 `HKCU` 或已加载的 `HKU\<OwnerSID>`（提权时可用，且提权卸载助手会优先按交互用户/显式目标固定该用户）；原用户注册表配置单元不可用或清理目标与所有权记录不一致时安全失败、保留证书与状态并在下次启动重试（残余限制：若该用户从未再登录/启动 LinkPilot 且配置单元始终未加载，其拥有的 HKCU 值可能需手动清理或待配置单元加载后清理）。已有冲突的 `DnsOverHttps*`/`CACertificates*` 用户策略，或 `HKLM\Software\Policies\Google\Chrome`（含 WOW6432Node/32 位视图）计算机级策略，会返回明确错误且不覆盖；值名匹配大小写不敏感并保留实际注册表值名。
- 本机根 CA（有效期 5 年，提前 30 天轮换）与 `127.0.0.1`/`localhost` 叶证书（有效期 90 天，提前 14 天轮换）保存在 LinkPilot 用户数据目录 `local_doh/` 下，私钥经 DPAPI 保护、仅当前用户可访问的 ACL，不写入 Windows 证书存储；引擎运行中每 30 分钟检查一次（测试注入时钟），到期前自动续期并热重载。需要 Chrome 132 或更高版本；真实 Chrome 端到端与策略加载尚未在云端 RDP 验证。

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

- 同一规范化域名（包括 `.example.com` 与 `*.example.com` 视为同一后缀规则）去重：后者覆盖服务器与地址族策略，但保留首次出现的槽位。
- 生成 sing-box DNS 规则前稳定排序：标签数多者优先（更具体优先）；同标签数时普通域名优先于仅后缀规则；其余保持输入顺序。因此 `sub.example.com` 先于 `example.com` 先于 `*.example.com`；`example.com` 同时生成 `domain: ["example.com"]` 与 `domain_suffix: [".example.com"]`，`*.example.com` 只生成 `domain_suffix: [".example.com"]`。
- 这避免先宽后窄的误匹配，文档/UI 也应按此顺序向用户说明。

## DNS 服务器格式

- 纯 IP（UDP，默认 53，可带 `:port`），例如 `1.1.1.1`、`1.1.1.1:5353`、`[2606:4700:4700::1111]:53`。
- `tcp://IP[:port]`（默认 53）。
- `tls://IP[:port]`（DoT，默认 853）。
- `https://IP[:port][/path][?query]` 或 `https://域名[:port][/path][?query]`（DoH，默认 443、默认路径 `/dns-query`；路径与查询参数原样保留用于请求）。
- 仅 `https://` DoH 支持域名主机（如 `https://dns.google/dns-query`），保存时统一小写、去掉末尾点并校验标签/拒绝空标签与纯数字伪 IP；`udp://`、`tcp://`、`tls://` 与裸主机仅支持 IP 字面量，域名上游（如 `tls://dns.google`、`dns.google`）会明确报错拒绝。
- 引擎执行 DoH 规则时以 POST + `application/dns-message` 发送 DNS 报文，连接使用字面量 IP（域名主机经引导解析，TLS 校验并保留 Host/SNI），规则命中后的请求失败直接返回错误，不会静默回退到默认上游；A/AAAA/HTTPS/SVCB/CNAME 等记录查询走同一套规则匹配与历史记录归属。
- 拒绝未指定地址（`0.0.0.0`/`::`）、组播、链路本地、非法端口（范围外/空端口/非数字）、用户名信息、片段、DoH 非 `/` 开头路径、`tcp/tls` 路径或查询参数，以及超过 512 字符的输入；不引入新依赖。
- 规范化：IPv6 使用裸地址存储/连接时按需加方括号；IPv4-mapped IPv6 归一化为 IPv4；UDP 省略协议前缀与默认端口，TCP/TLS/HTTPS 保留协议并省略默认端口，HTTPS 补全默认路径；DoH 域名统一小写。规范化后的服务器用于去重、manifest 指纹与 `dns-rule-N` 标签分配，解析得到的 IP 不写入规则/指纹。
- 空白服务器（仅当 `address_family != "auto"`）不创建独立 `dns-rule-N` 上游，规则只携带地址族策略并沿用全局 DNS 上游；不会为纯策略规则分配空服务器记录。
- 每个唯一规范化服务器生成稳定 tag `dns-rule-N`（按规则顺序首次出现编号），沿用现有 DNS upstream 的网卡绑定（`bind_interface`/`inet4_bind_address`）、egress 语义与解析服务器路由排除（`route_exclude_address`），不绕过既有防泄漏/防回环逻辑。
- 域名 `https://` 规则在 TUN 启动生成配置前通过 Core 的 `dns.resolve`（`bootstrap: true`）按所选网卡地址族（A/AAAA）做源绑定传统 DNS 引导解析，复用 Core 的缓存/TTL/同查合并与策略绕过机制并避免递归 DoH；只解析相关 hostname 一次。sing-box 的 `server` 使用解析后的 IP，`tls.server_name` 保留原域名，所有解析出的可用 IP 都加入 `route_exclude_address`；IPv4-only 回退配置从解析结果中选择 IPv4 地址。引导失败或当前网卡地址族无可用地址时启动会给出明确错误并回滚。

## 地址族策略（address_family）

每条域名规则可设置一个地址族策略；同域重复规则按“后者覆盖 server + address_family”处理，匹配仍按最具体域名优先。未命中任何规则的域名使用全局 DNS 策略。

| 值 | 含义 |
| --- | --- |
| `auto`（默认） | 不附加地址族限制，保持原有全局 DNS 策略/上游行为；必须提供 `server`。 |
| `ipv4` | 严格仅 IPv4：拦截该域的 `AAAA` 查询（返回成功的空答案/NODATA，不访问 Hosts、缓存或上游），引擎内部连接强制 IPv4。 |
| `ipv6` | 严格仅 IPv6：拦截该域的 `A` 查询，引擎内部连接强制 IPv6。 |
| `prefer_ipv4` | 不拦截任何地址族；引擎内部连接优先 IPv4，仅在 IPv4 不可用/答案为空/连接失败时回退 IPv6。 |
| `prefer_ipv6` | 不拦截任何地址族；引擎内部连接优先 IPv6，仅在不可用/空/失败时回退 IPv4。 |

- **严格拦截优先级**：`ipv4`/`ipv6` 的拦截在引擎 Resolver 中先于 DNS 重写/自定义 Hosts、缓存、inflight 与上游查询执行，且不受重写/Hosts 中另一地址族映射影响（重写/Hosts 不能绕过严格拦截，也不能覆盖规则优先级）。被拦截查询作为成功空结果写入解析记录与 `dns.testResolve` 结果：`success=true`、地址为空、`transport="rule"`、`provider="Domain rule"`、`matched_rule`、`address_family`、`blocked=true`，不写缓存、不误记为未命中规则/上游失败，且 `queries` 计数仍递增。
- **偏好与内部连接**：`prefer_*` 由引擎内部拨号逻辑先尝试首选地址族，再按需回退次选族；选择仍遵守候选网卡能力、健康状态、显式路由与 NAT64（例如无可用 IPv6 时不会强求 IPv6）。`auto` 保持既有双栈并发/回退竞速语义。
- **解析结果归属**：普通规则命中的解析结果与记录会携带 `matched_rule` 与 `address_family`（未命中时 `address_family` 为 `auto`，`matched_rule` 为空）；`dns.testResolve` 与 `dns.records` 同步返回 `blocked`。`dns.testResolve` 省略 `record_type` 时仍先探测 A 再按既有回退 AAAA；严格规则对不允许的族返回上述成功空结果而不是失败。
- **TUN 行为**：sing-box DNS 配置为严格规则生成先匹配的 `query_type` 拦截（如 `ipv4` 规则拦截 AAAA；若更具体规则允许该族，则从更宽规则的拦截条件中排除，保持与引擎 Resolver 一致的最具体优先）；启用引擎 DNS 监听时被拦截查询转发到 `dns-local` 以记录规则与拦截结果，否则由 sing-box 直接返回 `NOERROR` 空答案。FakeIP 的 `resolve` 规则按策略生成 `ipv4_only`/`ipv6_only`/`prefer_ipv4`/`prefer_ipv6`（按当前网卡能力选择可用族，避免请求不可用族）；Redir-Host 直接返回真实地址。空白上游的纯策略规则不绑定额外 server。
- **外部应用与查询顺序限制**：以上策略只约束引擎内部解析/拨号与 TUN DNS 配置，不能强制系统/浏览器先查哪个地址族；系统或浏览器自行选择地址族时查询顺序无法保证，外部程序仍可能直接使用另一地址族（以及自己缓存的答案）。严格策略拦截的是经过引擎/TUN DNS 的另一族查询并记录为 blocked，不宣称阻止外部应用绕过引擎建立连接。

## DNS 重写 / 自动 Hosts（与域名规则、TUN 的交互）

- 设置字段 `dns_rewrites` 保存规范化规则列表（每条 `{pattern, targets[], enabled}`，缺省 `enabled=true` 且始终写出），`dns_hosts` 保留为启用精确规则的派生投影；旧配置缺少 `dns_rewrites` 时从 `dns_hosts` 迁移且不丢映射。旧客户端仅写 `dns_hosts` 时替换启用精确规则并保留通配/禁用规则；同时提交时 `dns_rewrites` 优先。
- 匹配语义同引擎：精确规则先于通配，通配按后缀标签数降序、同长保持添加顺序，仅最具体的一条启用规则生效；`*.example.com`/`.example.com` 仅匹配任意深度子域，不匹配 apex。目标按 `A`/`AAAA` 过滤；命中规则但允许族无目标返回成功空结果（NODATA），不回退缓存/上游；命中不缓存并记录 `rewrite_rule`/`rewrite_mode`/`rewrite_targets`，来源 `Hosts`。
- 严格 `ipv4`/`ipv6` 拦截先于重写/Hosts；`system` 策略绕过引擎解析、从不应用重写；其他非 `system` 策略在缓存/上游前应用。
- TUN 配置仅在 `dnsPolicy != "system"` 且启用引擎 DNS 监听时生成重写规则：精确 `domain:[base]`、通配 `domain_suffix:["."+base]`，均指向 `dns-local`，插入在严格地址族拦截与 FakeIP catch-all 之间，保证被重写域名（含 FakeIP 模式）返回真实目标或 NODATA；非 `system` 且未启用引擎监听时拒绝生成配置；`system` 仅校验不生成。Redir-Host/FakeIP 下重写均优先于上游与 FakeIP 池，不被 `resolve` 忽略。
- 规则集清单新增 `dns_rewrites_hash`（只哈希启用且规范化排序后的规则，禁用规则忽略，空为空串）；FakeIP 模式下重启原因优先级 `dns_mode_changed` → `dns_domain_rules_changed` → `dns_rewrites_changed` → 其余；Redir-Host 下域名规则/重写规则由引擎监听热更新，不再触发规则集重启原因。headless `routingSettingsKey` 同时包含 `dns_rewrites`。

## TUN/DNS 配置生成与模式差异

- DNS server 生成顺序：基础 upstream（单一 `dns-local` 或 pool 的 `dns-pool-N`）→ 域名规则独立 server `dns-rule-N` → FakeIP server（仅在需要 FakeIP 时）。`dns.final` 与 `default_domain_resolver` 保持原有默认回退语义。
- DNS `rules` 顺序：严格地址族拦截规则 → DNS 重写/Hosts 规则（启用重写且引擎监听可用时，指向 `dns-local`）→ FakeIP 规则（仅在需要 FakeIP 时，始终带 `protocol: ["dns"]`）→ 用户域名规则 → pool 的 `evaluate`/`respond` 规则。重写命中优先于 FakeIP/上游与 pool；域名命中优先于 pool；未命中域名走原 DNS 策略/池。
- **Redir-Host**：命中域名的 DNS 查询由指定 server 返回真实解析结果；其余走原 `dns_policy`/pool；不生成 FakeIP server/规则、不设置 `reverse_mapping`/`store_fakeip`，manifest `uses_fakeip=false`；规则集 manifest 记录域名规则指纹。
- **FakeIP**：命中域名的拦截 A/AAAA 查询仍返回 FakeIP（保持域名分流与连接域名恢复），FakeIP 规则带 `protocol: ["dns"]`，不会拦截 `route` 的 `resolve` 动作；当存在 DNS pool 或域名规则时，`resolve` 规则省略固定 `server`，让 `resolve` 按 DNS 规则使用指定 server 解析真实目标；无 pool/规则时保留原有 `server: "dns-local"`。`reverse_mapping`、`store_fakeip`、manifest `uses_fakeip` 与缓存行为保持不变。
- **与 DNS pool 共存**：`DNSUpstreams > 0` 时 pool 默认仍用于未命中域名，designated server 独立于 pool 创建；`DNSUpstreams` 为空（单一 `dns-local`）时域名规则同样生效。
- **`dns_policy` 为 `off` / `system`**：不强制启用 FakeIP、不新增 DNS hijack 规则，不改变原有 off/system 行为；域名规则仅影响 sing-box 内部 resolve（如有），并只对生成配置中实际绑定的指定 server 添加所需路由排除。域名指定 DNS 主要在 TUN 接管 DNS 时对普通应用查询生效。
- 生成配置确定、去重、tag 稳定；非法规则在设置校验阶段被拒绝，不会生成坏配置。

## 热更新与重启提示

- 规则集 manifest（`rule-set-manifest.json`）新增 `dns_domain_rules_hash` 与 `dns_rewrites_hash`：分别对规范化排序后的域名规则列表、启用且规范化排序后的重写规则列表计算 SHA-256 十六进制摘要；无规则时为空字符串。
- FakeIP 模式下修改域名规则或重写规则后，下一次快照/规则集刷新报告 `restartRequired=true`，`restartReason` 分别为 `dns_domain_rules_changed` 或 `dns_rewrites_changed`；Redir-Host 下域名规则/重写规则通过 `dns.configure` 热更新，不要求重启 TUN。
- 引擎 IPC 新增 `dns.configure`：校验后原子替换运行中 Resolver 的解析策略、传统/DoH/DoT 上游、DNS 出口网卡、域名规则、重写/Hosts，清空缓存与 in-flight 状态并保留解析历史与计数；校验失败返回 `dns_failed` 且保留旧配置与缓存，成功后仅清理不再被新配置引用的空闲 DoH/DoT 资源。无需重启代理/TUN 监听器、路由或 WFP。
- 桌面 `settings.update`（经 `EngineService.ApplySettingsUpdate`）在 TUN 运行中按生效配置与运行快照分类，并返回 `hot_applied`、`restart_required`、可选 `restart_reason` 与 `applied_fields`（始终为数组）：
  - **可直接热更新**：Redir-Host 且引擎 DNS 监听器已激活时，非 `system` 的 `dns_policy`（含切到 `off`，只要不触发 FakeIP 需求变化）、`dns_server`/`dns_servers`、`doh_servers`、`dot_servers`、`dns_domain_rules`、`dns_rewrites`、`dns_hosts`。保存持久化后调用 `dns.configure`，仅当调用成功才返回 `hot_applied=true` 且 `applied_fields` 列出实际 DNS 字段；调用失败会仅回滚本次请求的 DNS 字段（保留并发的无关设置改动）并返回含“DNS 设置热更新失败”的错误，不会静默留下旧运行配置。
  - **仍需重启 TUN**：`dns_mode` 变更；`dns_policy` 切换到/离开 `system`；FakeIP 下的域名规则/重写/Hosts 变更；FakeIP 需求翻转（`enable_fakeip`，如无域名路由时 `off` 与非 `system` 策略互切）；运行中 TUN 的 `dns_egress_mode`/`dns_adapter_id` 变更。此类保存只持久化设置并返回 `restart_required=true`（及 `restart_reason`），不向旧运行配置静默应用。
  - DNS 字段保存与引擎生命周期通过 `lifecycleGate` 串行化，避免与启动/停止/重启竞态；非 DNS 字段保存不等待该门。
- 重启原因优先级：运行快照分类为 `dns_mode_changed` → (`FakeIP`) `dns_domain_rules_changed` → (`FakeIP`) `dns_rewrites_changed` → `dns_policy_changed`（系统策略切换）→ `dns_egress_changed` → `enable_fakeip`；规则集 manifest 检查同时覆盖 `dns_mode_changed`、FakeIP 域名/重写哈希、外部规则集/出口/优先级与 `enable_fakeip`。等价规则（大小写、空白、默认端口/协议写法不同）指纹一致不会误报。
- headless `settings.update` 返回设置与上述四项元数据并触发 `settings.changed`/`routing.changed`；`routing.snapshot` 与 `routing.changed` 载荷叠加运行中 TUN 的待重启原因；轮询/事件键同时包含 DNS 策略/上游/出口字段和待重启原因，无真实 TUN/引擎操作时也可验证状态变化。
- CPUI 不再按字段名猜测是否需要重启，而是读取 `settings.update` 元数据：`hot_applied` 为真时显示“DNS 设置已生效”成功 toast；`restart_required` 为真时显示双语 warning toast 并刷新规则集元数据；其余保存显示普通成功 toast。DNS 页在所有标签页顶部对真正需重启的原因（含新增的 `dns_policy_changed`/`dns_egress_changed`）显示持久提示与“重启 TUN”按钮（调用 `engine.restart`，引擎忙碌或断开时禁用）。`engine.start` / `engine.stop` / `engine.restart` 成功后同步 routing phase/mode，启动/重启成功后刷新规则集元数据以清除旧的重启提示。

## 限制

- 每个域名规则只在当前引擎 Resolver / sing-box DNS 配置内匹配；不支持正则/地理规则/进程条件。
- 域名上游仅支持 `https://` DoH；仍需通过 Core 传统 DNS 引导解析域名（不递归调用 DoH，缓存/TTL 与全局 DoH 主机引导一致）；DoT/TCP/UDP 域名上游仍不支持。
- 最多 64 条规则；域名最大 253 字符、单标签最大 63 字符；服务器字符串最大 512 字符；服务器可为空仅限非 `auto` 地址族策略。
- 规则无单独启用开关，删除即停止使用。
- `off`/`system` 策略下不劫持系统 DNS，因此普通应用查询不会走指定 server；地址族策略对引擎内部解析/连接仍生效，但系统/浏览器自行发起的查询顺序与地址族不受引擎保证。`system` 下 DNS 重写规则只校验不生效。
- 真实 Windows TUN 网卡、路由、WFP、系统 DNS、TUN 下严格地址族拦截/偏好策略、DNS 重写/FakeIP 回环与真实公网上游未在云主机 RDP 环境执行。

## 测试与验证结果

- 域名/地址族校验测试：`desktop/internal/services/dns_domain_rules_test.go` 覆盖默认值、旧配置/全量写入/部分更新/迁移/回滚/非法规则拒绝、域名与服务器归一化/校验、`address_family` 归一化与非法值拒绝、空白服务器仅限非 `auto`、去重覆盖 server+family、排序与指纹、DNS server/rule 生成、adapter 绑定、排除与可用性。
- 地址族与 TUN 回环测试：`desktop/internal/services/tun_dns_family_test.go`、`tun_dns_family_config_windows_test.go` 覆盖严格拦截规则的最具体优先排除、FakeIP resolve strategy 选择、网卡能力/IPv6 可用性/NAT64 回退以及 TUN 配置生成；`engine/internal/dns/domain_family_test.go`、`engine/internal/proxy/dns_family_test.go` 覆盖宿主 Resolver 的严格拦截先于重写/Hosts/缓存/上游、成功空结果与记录归属、empty-type 回退、偏好地址族顺序/失败回退/健康跳过/取消、NAT64 与适配器能力约束。
- DNS 重写测试：`engine/internal/dns/rewrites_test.go`、`engine/internal/proxy/dns_rewrite_test.go` 覆盖规则校验/默认启用、精确/通配优先级、多目标 A/AAAA 过滤、NODATA、不缓存与历史归属、严格地址族先于重写、`system` 绕过及旧 Hosts 合并；`desktop/internal/services/dns_rewrites_test.go`、`dns_rewrites_restart_test.go`、`dns_rewrites_tun_config_windows_test.go` 覆盖设置持久化/迁移/投影、指纹/重启优先级、TUN 重写规则生成与模式差异；`desktop/internal/headless/dns_rewrites_test.go` 覆盖 headless 往返/校验/路由变化键。
- 重启提示与热更新测试：`desktop/internal/services/dns_domain_rules_restart_test.go` 覆盖 manifest 指纹、等价规则不误报、`dns_domain_rules_changed` 与 `enable_fakeip` 优先级、FakeIP 路由快照重启要求及 Redir-Host 不误报重启；地址族变化同样改变指纹。`engine/internal/dns/domain_rules_test.go` 新增回环 HTTPS DoH 用例，覆盖带 token 路径的 POST/`Content-Type`、精确/通配域名、可区分的 A/AAAA 答案、默认上游不被命中、失败规则不回退默认以及 `MatchedRule`/`Transport`/`DoHPath` 历史字段；`engine/internal/dns/hot_reload_test.go` 覆盖运行中热替换、校验失败保留旧配置/缓存、DoH/DoT 资源清理与无回退；`desktop/internal/services/dns_hot_reload_test.go` 覆盖 Redir-Host 热更新（DoH 路径、域名规则、重写/Hosts）、重启原因表（模式、FakeIP 规则/重写、系统策略、出口、FakeIP 翻转）、失败仅回滚请求 DNS 字段并保留并发无关改动、非 DNS 不等待生命周期门与待重启状态清理；`desktop/internal/headless/dns_hot_reload_test.go` 覆盖无 TUN 时响应元数据与 `settings.changed`/`routing.changed` 事件、`routingSettingsKey` 对策略/上游/出口敏感；CPUI 定向测试覆盖基于后端元数据的热生效成功 toast、重启 warning toast、普通保存不再按字段名误报、重启原因提示（含 `dns_policy_changed`/`dns_egress_changed`）及 DNS 页持久重启提示/按钮（tooltip、aria、禁用、忙碌态）和 Redir-Host/FakeIP 文案差异。
- TUN 配置矩阵：`desktop/internal/services/dns_domain_rules_tun_config_windows_test.go` 覆盖 `FakeIP`/`Redir-Host` × `auto`/`custom`/`dot`/`off`/`system`/`alidns` × 单 upstream/pool × 有/无域名规则共 48 组，逐个使用 bundled `bin/sing-box.exe check` 校验生成的 JSON，并断言 DNS servers/rules 顺序、resolve 行为、路由排除、off/system 行为与 manifest 状态；另覆盖域名 DoH 规则的引导 IP 写入、TLS `server_name` 保留、路由排除与 IPv4-only 回退配置检查。
- 域名 DoH 引导测试：`desktop/internal/services/dns_domain_rules_bootstrap_test.go` 使用假解析回调验证仅对去重后的 `https://` 域名主机按网卡地址族（A/AAAA）查询一次、过滤不兼容地址并汇总引导失败；`dns_domain_rules_test.go` 覆盖域名格式校验、规范化/指纹、引导地址选择/地址族错误与排除生成。
- 回环行为测试：`desktop/internal/services/dns_domain_rules_live_windows_test.go` 使用 bundled `sing-box.exe` 与本地回环 mock DNS/SOCKS/HTTP，覆盖 Redir-Host/FakeIP × 单 upstream/pool 四种场景：Redir-Host 命中返回指定 server 真实结果、未命中走默认；FakeIP 拦截查询返回 FakeIP 且不查询上游、路由 resolve 命中域名走指定 DNS、未命中走默认 DNS。仅绑定 `127.0.0.1` 临时端口，不创建 TUN、不改路由/DNS/网卡/服务。
- headless IPC：`desktop/internal/headless/dns_domain_rules_test.go` 覆盖 snapshot/update 归一化回写（含 `address_family` 默认 `auto`、非 `auto` 空白上游、同域覆盖 server+family、非法地址族/空 Auto 上游拒绝）、不落盘、清空、`routingSettingsKey` 对 DNS 模式/域名规则/顺序敏感、更新触发 `routing.changed`。
- Rust：`cargo fmt --all -- --check`、`cargo clippy -p linkpilot-ui -p linkpilot-ipc --all-targets --locked --offline -- -D warnings`、`cargo test -p linkpilot-ui --locked --offline`（173 项）与 `cargo test -p linkpilot-ipc --locked --offline`（mock 单元/集成测试；真实后端切片需按隔离运行时配置 `LINKPILOT_BACKEND`）通过；`linkpilot-ipc/tests/client.rs` 覆盖旧快照缺省/`null`、`address_family` 缺省、`matched_rule`/`address_family`/`blocked` 字段与 mock backend 往返。
- Go 验证：`gofmt`、`go vet ./internal/dns ./internal/proxy ./internal/api/v1 ./internal/server ./internal/services ./internal/headless`、`go test ./internal/dns ./internal/proxy ./internal/api/v1 ./internal/server -count=1`、`go test ./internal/services -count=1` 与定向 headless DNS/设置用例通过。

## 未验证项与后续

- CPUI 设置页（`ui/crates/linkpilot-ui/src/{main,pages_prefs,models}.rs`）已集成：FakeIP / Redir-Host 选择、域名指定 DNS 规则列表（添加、删除、同域去重、最具体优先排序、每条规则的地址族策略、非 Auto 可留空上游、简短本地校验错误、草稿/脏字段/保存/放弃/重载）、DNS 解析记录/测试解析的匹配规则/地址族/拦截状态展示以及 DNS 缓存清除操作与结果提示；完整说明见 `docs/cpui-dns-features.md`。截图矩阵与资源测量未在本轮重跑。
- 真实 TUN 下的域名解析与分流、严格/偏好地址族策略（含 FakeIP resolve 与 TUN DNS 拦截）、真实 DoT/DoH/UDP 上游、系统 DNS `off`/`system` 场景、Windows 网卡/路由/WFP 交互需在本地桌面或隔离实机人工验收；系统/浏览器自行选择地址族的查询顺序不受引擎保证。本轮仅在云主机上使用临时目录、mock、回环与 bundled sing-box `check`/回环进程验证。
