# LinkPilot 文档

## 发布与版本

- [版本与发布渠道](RELEASE_VERSIONING.md)：正式版、Beta / RC、版本同步命令与更新渠道选择。
- [重命名与兼容边界](rename-linkpilot.md)：LinkPilot 与 HypoMux 的命名映射和隔离边界、环境变量与 secrets 只读回退、旧更新渠道冻结、人工外部仓库步骤与本地验证范围；LinkPilot 不迁移或清理 HypoMux 的数据、安装、服务或自启动。

## 功能说明

- [网络自检与残留状态修复](network-diagnostics.md)：诊断页只读检查引擎运行时、严格 LinkPilot 所有的 TUN 适配器/路由、系统代理归属、本地 DoH 监听与本地/可选系统连通性；保守修复仅允许 `tun.cleanup_stale` / `system_proxy.restore`，包含确认、dry-run、幂等、部分失败、提权与脱敏审计，以及 `network.diagnose` / `network.repair` IPC、CPUI 面板和未实机验证边界。
- [分流配置分析与规则测试](routing-tools.md)：路由页只读分析面板与 `routing.analyze` / `routing.simulate` / `routing.diff`：草稿/已保存配置回退、冲突与优先级扫描、URL/进程模拟步骤、前后差异与移动/冲突增量，以及上限、校验、Rust IPC/CPUI 集成和验证边界。
- [插件平台与开发集成规范](plugins.md)：独立进程 JSONL JSON-RPC 插件协议、`plugin.json` 清单与 `config_schema`、包安全与 Ed25519 签名信任、生命周期与崩溃隔离、最小权限（`storage`、`config_files`）、三个声明式钩子（`routing.rules`；`config.files`，含 `git_config` 的宿主托管块、固定白名单目标、只读预览、首次应用前备份、显式应用/冲突检测/恢复；`url.rewrites` 链接加速前缀重写校验与只读预览）、SDK 与参考/示例插件、内置插件（Docker Registry Rules、GitHub Download Accelerator、Git Clone Accelerator、NPM Registry、Package Mirrors，后两者的镜像地址切换与可选路由默认关闭）、CLI（含 `rewrite-url`）/headless IPC（含 `plugins.previewUrlRewrite`）/CPUI「加速链接转换」入口、宿主 API `1.2.0` 兼容策略及当前交付边界（不自动改写浏览器网页导航或更新器下载；协议见 [`protocol/plugins/v1/README.md`](../protocol/plugins/v1/README.md)）。
- [CPUI 仅 MCP 服务](mcp-only.md)：CPUI 与无头后端移除内置 AI 助手后保留的本机 MCP 服务（现位于系统设置的 MCP 服务标签）、Bearer 令牌、只读模式与写入审批队列，以及旧 Wails 前端移除后的历史边界说明。
- [CPUI DNS 功能](cpui-dns-features.md)：独立域名解析页中的代理 DNS 模式、域指定 DNS 与地址族策略、DNS 重写/自动 Hosts、缓存查看与清空、解析历史筛选/分页/导出及测试解析对话框。
- [应用内更新管理（阶段 2）](update-management.md)：更新前镜像健康检查与重试/显式跳过下载、HTTP Range 断点续传与 partials 管理、有界更新历史与脱敏/清空、更新前配置备份白名单与两阶段恢复/回滚、失败恢复与启动恢复、Windows 更新助手（`--run-update`）以及 `updater.*` IPC（阶段 2 合并后 111 方法，v0.1.25 路由工具后总计 114 方法）与 CPUI「关于与更新」页面集成、测试范围和未实机验证边界。
- [浏览器安全 DNS 引导](browser-doh.md)：Chrome 关闭自身安全 DNS 时部分站点（如 `linux.do`）无法访问的原因、LinkPilot 仅服务端的本地回环 HTTPS DoH（手动配置 Chrome 安全 DNS 与信任 `root_ca.der`，默认关闭、按需同意）、旧版（v0.1.18/v0.1.19）拥有 Chrome 策略值的尽力清理、手动 Chrome 安全 DNS 配置步骤，以及绕过 LinkPilot DNS 规则/重写/缓存/出口绑定的边界。
- [CPUI 诊断页最近事件与 `logs.changed` 修复](cpui-diagnostics-events.md)：`logs.entry` 结构化日志事件、`logs.changed` 合并节流与 UI 过滤/分页实现。
- [AI 助手与外部 MCP（旧 Wails 历史说明）](AI_ASSISTANT.md)：模型接入、API 密钥的 DPAPI 加密存储、外部 MCP 数据边界；CPUI/无头后端已移除内置助手，仅保留 MCP，见 [mcp-only.md](mcp-only.md)。
- [AI 功能开关（旧 Wails 历史说明）](AI_FEATURE_SWITCH.md)：旧 Wails 桌面端 AI 相关功能的启用与关闭；CPUI 已移除该设置开关，见 [mcp-only.md](mcp-only.md)。
- [AI 提供方兼容性](AI_PROVIDER_COMPATIBILITY.md)：不同模型 API 的协议与鉴权差异。
- [指定域名走指定 DNS](domain-specific-dns.md)：`dns_domain_rules` 设置字段、域名/服务器/地址族策略校验与匹配顺序、严格拦截与偏好回退、FakeIP/Redir-Host/off/system 与 DNS 池交互、解析记录归属、重启提示、限制及测试范围。
- [热点聚合](AGGREGATION_HOTSPOT.md)：移动热点下的多网卡聚合行为与限制。
- [MTU 检测](MTU_DETECTION.md)：MTU 探测流程与恢复动作。
- [支持与诊断工具](../tools/support/README.md)：安装诊断、网络诊断与升级修复脚本的用法。

## 方案与验证

> 以下 Phase 1–5、布局打磨、parity 审计等文档是开发阶段报告或历史审计记录，保留当时的结论与截图/测试记录（包括当时的 13 页导航、独立页面与二维码等）；旧 Wails React/TypeScript 前端已移除，历史文档中出现的 `desktop/frontend/src`、`qa/`、pnpm/Vite 等路径与命令仅作为当时记录保留。当前页面、侧栏菜单、设置与诊断标签、入口及行为以根目录 [README.md](../README.md)、[ui/README.md](../ui/README.md) 与 [CPUI 概览页布局](cpui-overview-layout.md) 为准。

- [CPUI 重构 Phase 0 报告](cpui-phase0.md)：CPUI 0.4.0 Rust UI 工程、Go 无头后端与 JSONL IPC 垂直切片、PoC 矩阵、实测结果与限制。
- [CPUI 重构 Phase 1 报告](cpui-phase1.md)：完整 P0/P1 方法/事件、13 页 CPUI 应用、校验/队列/托盘产品化、GFM/QR、Live2D Option C 决策、测试结果与差距。
- [CPUI 重构 Phase 2 报告](cpui-phase2.md)：原生 DWM 材质与全窗口 CPU 壁纸、后端发现、CPUI 独立安装布局/NSIS 安装器/打包脚本、更新/卸载兼容、Windows CPUI CI 与验证差距。
- [CPUI 重构 Phase 2b 报告](cpui-phase2b.md)：便携 NSIS 真实编译、CPUI 独立更新通道与资产选择、`LinkPilotCore` 服务策略/注册/自检、CPUI 标签自动发布工作流（仅 `v*` 标签、零 secrets 可发布 GitHub Release、CNB/签名/渠道按需启用）、测试结果与剩余签名/实机验证差距。
- [CPUI 重构 Phase 3 报告](cpui-phase3.md)：后端轮询/快照与 UI 启动/渲染资源优化、统一 Fluent 设计令牌与 13 页打磨、安全测量脚本与前后对比、视觉/布局检查及未验证项。
- [CPUI 重构 Phase 4 报告](cpui-phase4.md)：Apple/macOS HIG 分组内嵌列表、调色板/主题与半透明胶囊侧边栏、13 页嵌套卡片/阴影清理、同会话 HEAD 基线资源对比、104 张隔离窗口截图矩阵与本地桌面未验证项。
- [CPUI 重构 Phase 5 报告](cpui-phase5.md)：标题栏/侧边栏/页头收敛、单层分组表面与扁平通知/空态、克制危险与中性禁用状态、13 页视觉层级细节、追加紧凑横向按钮组与长文本/错误收纳（tooltip、折叠面板、详情弹出层）、第三轮精简文案/无嵌套外观预览条/健康页行内 WFP 修复、概览等宽 2×2 面板与 900 px 单列响应式断点、对比度/布局/预览回归测试、隔离资源测量对比与 104 张截图矩阵。
- [CPUI 页面布局打磨报告](cpui-layout-polish.md)：关于页链接/二维码固定行、路由与规则集两行表单、NAT 空闲结果区收纳、AI 提供商三行表单与紧凑按钮组、外观材质 6/3 列自适应网格、健康检查 TUN 预检 3/2 列紧凑状态网格，以及 `form_row`/`button_group`/`split_row` 等复用辅助与针对性验证/截图结果。
- [CPUI 概览页布局](cpui-overview-layout.md)：现行概览布局（引擎 Hero + 刷新按钮、快速指标条、调度与网卡），调度策略/网卡勾选/紧凑权重滑条修改后立即自动保存并生效、保存中/已生效/失败重试状态行、每网卡实时速率、响应式/双语/深色与定向验证说明。
- [CPUI parity 审计（历史时点）](cpui-parity-audit.md)：早期三个主要操作页的 parity 审计与剩余页面清单；后续页面合并与导航调整以现行 [ui/README.md](../ui/README.md) 为准。
- [IPv6 适配与验收](ipv6-adaptation-plan.md)：双栈、IPv6-only、DNS64/NAT64、测试证据与实机验收条件。
- [算法与性能优化方案](algorithm-performance-plan.md)：分阶段路线、第一阶段实现与微基准结果。
- [Steam 下载节点优选](steam-cdn-optimization.md)：双模式实现方案、开关行为和验证结果。
- 其余 `steam-*`、`UI_REFINEMENT_PLAN_*`、`*_2026-*` 等文件是带日期的阶段性方案与评审记录，完成状态见各自文档头部。

- `architecture/`：Engine、TUN、DNS、双栈出口与 Windows 资格验证的架构记录。
- `migration/`：Wails 客户端迁移的功能清单、计划、UI 对照矩阵与变更记录（历史文档；旧 Wails React 前端已移除，仅保留最小 Wails Go 壳与构建配置）。
- `validation/`：Wails 各批次验证报告及截图证据（`wails/`），以及安装器、更新器、IPv6 与发布评审记录（历史记录）。
