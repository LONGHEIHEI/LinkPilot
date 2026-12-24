# LinkPilot UI 迁移矩阵

> 功能基线：归档的 WPF 项目快照（只读）。表中的 `ui/*.py` 等路径为归档旧版源码引用，仅用于记录功能来源；当前产品命名、LinkPilot/HypoMux 隔离边界、环境变量回退与更新渠道边界见[重命名与兼容边界](../rename-linkpilot.md)。
>
> 状态枚举：
>
> - `Not Started`：尚未实现。
> - `In Progress`：正在实现，尚未形成完整界面或服务能力。
> - `Implemented`：界面、数据模型和基本逻辑已实现。
> - `Wired`：已连接真实 Go/平台服务，但尚未完成全部设备和异常矩阵。
> - `Verified`：已完成对应真实路径验收。

## 应用壳层与平台行为

| 旧版页面 | 旧版功能 | 对应源码位置 | 新版目标页面 | 新版组件 | 后端接口 | 当前迁移状态 | 验收方式 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 应用入口 | 1120×800、最小 960×680 | `ui/main_window.py:967-971` | App Shell | CSS Grid、Wails Window | `Platform.Window.Configure` | Implemented | 初始/最小尺寸已配置；100/125/150% DPI 无裁切留到里程碑 |
| 应用壳层 | 自定义标题栏与窗口拖动 | `FluentWindow` 基类 | App Shell | Fluent Button、Fluent Icons、CSS drag region | `Platform.Window.*` | Wired | 同时声明 Wails v3 `--wails-draggable: drag` 与 Windows caption 区域，交互按钮显式 no-drag；暂存生产构建通过，运行中旧实例退出后做实窗拖动复验 |
| 应用壳层 | 产品图标与窗口标识 | `support/icon.ico` | App Shell / EXE / 任务栏 / 托盘 | 原始 LinkPilot 图标资源 | Wails Windows Resources | Implemented | 标题栏、关于页、托盘、EXE 与任务栏统一使用旧版原始 256px 图标；生产 EXE 资源提取复核通过 |
| 应用壳层 | 紧凑侧边导航 | `ui/main_window.py:984-1037` | App Shell | Tooltip、Button、CSS Grid | 无 | Implemented | 首页/分流/体检/日志/设置/关于均可达；键盘与焦点态完整验收待里程碑 |
| 应用入口 | 单实例与唤醒 | `main.py:133-159,235-258` | 平台层 | 无前端组件 | `Platform.Lifecycle.SingleInstance` | Wired | Wails SingleInstance 已接入；二次普通启动唤醒窗口，`--silent` 不抢焦点；待实机重复启动验收 |
| 托盘 | 显示主界面 | `ui/main_window.py:1097-1133` | 系统托盘 | Wails v3 SystemTray | `Platform.Tray.ShowWindow` | Wired | 菜单/单击均调用真实窗口 Show/Focus；待本轮里程碑复验 |
| 托盘 | 退出程序 | `ui/main_window.py:1134-1146` | 系统托盘 | Wails v3 Menu | `Application.QuitSafely` | Wired | 退出菜单先执行诊断与引擎 Shutdown，再退出应用；待残留矩阵 |
| 关闭 | 隐藏到托盘 | `ui/main_window.py:3082-3104` | App Shell | Dialog/Toast | `Platform.Lifecycle.HandleClose` | Wired | 关闭 Hook 读取真实 `close_to_tray` 配置并隐藏窗口 |
| 关闭 | 直接退出 | `ui/main_window.py:3106-3113` | 设置/平台层 | Dropdown | `Window.Close` / `Application.QuitSafely` | Wired | 自定义标题栏不再直接隐藏窗口；关闭请求统一进入后端 Hook，直接退出时隐藏窗口、恢复网络并结束 UI/Core；异常恢复矩阵待验 |
| 启动 | `--silent` 托盘启动 | `main.py:186-189,271-274` | 平台层 | 无 | `Platform.Lifecycle.StartHidden` | Wired | 用户级开机启动项传入 `--silent`，ApplicationStarted 后隐藏；待无闪现复验 |
| 壳层 | 中英文切换 | `ui/main_window.py:1162-1178`、`ui/i18n.py` | 全局 | FluentProvider、i18n | `SettingsService.Update` / `LanguageProvider` | Implemented | 旧版 302 组中英文资源已原样迁移；导航、标题栏、首页、分流、体检、日志、设置、关于、更新与域名管理均即时响应语言切换 |
| 壳层 | Toast/InfoBar | `ui/main_window.py:3116-3139` | 全局反馈层 | Toaster、Toast | `ApplicationEvent` | Implemented | 首页/分流错误、成功与重试动作已接入；全局覆盖随后续页面扩展 |

## 首页

| 旧版页面 | 旧版功能 | 对应源码位置 | 新版目标页面 | 新版组件 | 后端接口 | 当前迁移状态 | 验收方式 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 首页 | 聚合引擎总开关 | `ui/pages/home_page.py:259-375` | 首页 | Button、Badge、Spinner、Toast | `EngineService.Start/Stop/Snapshot` | Verified | 四态按钮、错误恢复/重试；真实 Core 启停与系统代理恢复测试通过；启动与调度开关已移至模式说明下方的统一控制行 |
| 首页 | 系统代理/TUN 模式 | `home_page.py:268-280` | 首页 | TabList | `EngineService.Start` | Implemented | 运行中锁定；代理已真实验证，TUN 独立提权实机验证待完成 |
| 首页 | 端口摘要 | `home_page.py:333-342,521-542` | 首页 | Text | `SettingsService.Get` | Verified | 首页读取并显示真实 HTTP/SOCKS5 设置值 |
| 首页 | 合并下载速度 | `home_page.py:344-369,481-496` | 首页 | 大号文本、CSS transition | `EngineService.Snapshot` | Implemented | protocol-v1 累计字节差分为速率；真实负载吞吐对照待完成 |
| 首页 | 上传速度/总连接 | `home_page.py:364-369` | 首页 | Text、Badge | `EngineService.Snapshot` | Implemented | 接入真实 telemetry total；真实负载对照待完成 |
| 首页 | 网卡选择 | `home_page.py:39-163,376-419` | 首页 | Checkbox、Tooltip | `AdapterService.List/SaveSelection` | Verified | 真实网卡枚举、选择持久化、启动参数读取通过；网关/DNS/跃点改由 Windows IP Helper API 进程内读取，移除首屏 PowerShell 阻塞 |
| 首页 | 全选/取消全选 | `home_page.py:385-396` | 首页 | Button | `AdapterService.SaveSelection` | Implemented | 任意数量网卡同步保存；0/1/2/4/8/16/32 视觉容量通过 |
| 首页 | 刷新网卡 | `main_window.py:1465-1533` | 首页 | Button、Spinner | `AdapterService.Refresh` | Implemented | 重新枚举真实活动 IPv4 网卡；失败 Toast/重试已接入 |
| 首页 | 网卡速度与连接数 | `home_page.py:135-140,497-504` | 首页 | Text、Badge | `EngineService.Snapshot` | Implemented | 按真实网卡名合并 Core telemetry；负载对照待完成 |
| 首页 | 调度权重 1-100 | `home_page.py:69-109` | 首页 | Button、Input、Tooltip | `AdapterService.SaveSelection` | Implemented | 官方控件 Stepper、键盘上下键、滚轮保护、1–100 服务端拒绝非法值 |
| 首页 | 权重/轮询调度 | `home_page.py:310-330,650-663` | 首页 | Switch、Tooltip | `EngineService.Start(weighted)` | Verified | 默认轮询；真实 weighted=true Core 启动测试通过 |
| 首页 | 体检状态 | `home_page.py:143-151,516-519` | 首页 | Badge | `EngineService.Snapshot/DiagnosticsService.Latest` | Implemented | 首页读取最近体检结果并显示可用/不稳定/不可用；真实探测与页面截图通过 |
| 首页 | 活动连接 | `home_page.py:420-430` | 首页底部状态带 / 活动连接页 | Badge、SearchBox、实时连接列表 | `EngineService.Snapshot.connections` / `EngineService.Connections` | Wired | 总数与逐连接遥测均接真实 Core；展示进程、域名、远端 IP、实际网卡、聚合/指定网卡/直连策略、流量和时长；TUN 直连经 Core 独立 SOCKS TCP/UDP 通道使用 Windows 默认路由并进入同一 registry，双物理网卡实机待验 |
| 首页 | 会话流量 | `home_page.py:420-430,601-608` | 首页底部状态带 | Text | `EngineService.Snapshot.session_bytes` | Implemented | 真实会话累计上下行字节与单位格式已接入 |
| 首页 | 节点抖动 | `home_page.py:420-430` | 首页底部状态带 | Text | `DiagnosticsService.Latest` | Implemented | 体检结果中的延迟、丢包与抖动保留并回写首页状态 |
| 首页 | 核心状态 | `home_page.py:188-207` | 首页底部状态带 | Badge | `EngineService.Snapshot` | Verified | 真实 protocol-v1 握手、状态与版本显示通过 |
| 首页 | 5 秒网卡变化检测 | `main_window.py:744-749,1465-1533` | 后台协调层 | 无 | `AdapterService.List` | Wired | 页面可见期间每 5 秒读取真实网卡并按 ID/IP/状态差异更新；待热插拔实机验收 |
| 首页 | 运行时控件锁定 | `home_page.py:543-569` | 首页 | disabled/busy props | `EngineSnapshot.phase` | Implemented | starting/running/stopping 锁定模式、网卡与权重，禁止重复操作 |
| 首页 | Steam 提示 | `main_window.py:102-137,2620-2634` | 首页反馈层 | Toast | `RoutingRuleService.ListProcesses` | Wired | 代理启动前读取真实进程；检测到 steam.exe 显示旧版完整提示且不阻止启动 |

## 分流规则

| 旧版页面 | 旧版功能 | 对应源码位置 | 新版目标页面 | 新版组件 | 后端接口 | 当前迁移状态 | 验收方式 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 路由规则 | 进程/域名/IP 三类规则 | `routing_page.py:226-299` | 分流规则 | TabList、Input、Dropdown、DataGrid | `RoutingRuleService.Snapshot/Save` | Verified | 三类规则恢复、60 条容量截图、配置持久化回读测试通过 |
| 路由规则 | 聚合/网卡/直连出口 | `routing_page.py:352-389` | 分流规则 | Dropdown | `AdapterService.List` | Implemented | 动态真实网卡出口保留；Core 新增独立 `nic_<别名>` 通道，TUN 实机待验证 |
| 路由规则 | 添加/删除 | `routing_page.py:599-612` | 分流规则 | Button、DataGrid、Dialog | `RoutingRuleService.Save` | Implemented | Enter 添加、批量选择、删除确认、空表与自动持久化已实现 |
| 路由规则 | 运行中进程选择 | `routing_page.py:116-199,614-655` | 进程选择 Dialog | Dialog、SearchBox、List | `RoutingRuleService.ListProcesses` | Implemented | tasklist 后台读取、GBK 解码、搜索/双击/重复服务端校验已实现 |
| 路由规则 | 格式规范化 | `utils/routing_rules.py:20-87` | 服务层 | Field validation | `RoutingRuleService.Validate` | Verified | IDN、CIDR 网络地址、旧别名、非法字符与整批拒绝单测通过 |
| 路由规则 | 重复/非法提示 | `routing_page.py:465-508` | 分流规则 | Field、Badge、Toast | `RoutingValidation` | Implemented | 重复添加 Toast、错误行标记、保存拒绝已接入 |
| 路由规则 | 稳定排序 | `routing_page.py:516-576` | 分流规则 | DataGrid | `RoutingRuleService.Save` | Implemented | 编辑期间不跳行；成功保存后按进程→域名→CIDR 精度稳定排序 |
| 路由规则 | JSON 导出 | `main_window.py:1696-1725` | 分流规则 | Button、Save Dialog | `RoutingRuleService.Export` | Implemented | UTF-8、format/version/exported_at、v2 结构与原子写入已实现 |
| 路由规则 | JSON 导入替换 | `main_window.py:1727-1759` | 分流规则 | Button、Open Dialog、Dialog | `RoutingRuleService.Import/Save` | Verified | v1/v2/旧列表兼容、全量校验、确认后原子替换、失败不修改测试通过 |
| 路由规则 | TUN 运行中编辑 | `main_window.py:1685-1694` | 分流规则 | MessageBar | `EngineService.Snapshot` | Implemented | 规则立即保存；TUN 运行中明确提示重启聚合后生效 |

## 网络体检

| 旧版页面 | 旧版功能 | 对应源码位置 | 新版目标页面 | 新版组件 | 后端接口 | 当前迁移状态 | 验收方式 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 网络体检 | 选择/同步网卡 | `tools_page.py:40-96,278-306` | 网络体检 | Checkbox、Button | `AdapterService.SaveSelection` | Implemented | 与首页共用持久化选择；运行中锁定；全选/取消/刷新可用 |
| 网络体检 | 开始/运行态 | `tools_page.py:183-267,317-336` | 网络体检 | Button、Spinner | `DiagnosticsService.Run/Cancel/Latest` | Verified | 防重复、轮询恢复、取消单测、浏览器交互和真实 Windows 运行通过 |
| 网络体检 | ICMP + 绑定 TCP | `main_window.py:409-482`、`diagnostic_runner.py` | 网络体检 | 无直接组件 | `DiagnosticsService.Run` | Implemented | WinAPI 10 次源绑定 ICMP 与 `IP_UNICAST_IF` TCP 已真实运行；仍需双物理网卡矩阵 |
| 网络体检 | 丢包/延迟/抖动 | `tools_page.py:98-162` | 网络体检 | Badge、Text | `DiagnosticResult` | Verified | 旧版阈值、单位及“绑定 TCP 为最终可用性真值”单测和真实探测通过 |
| 网络体检 | 配置检查 | `diagnostic_runner.py` | 网络体检 | Accordion 展开区 | `DiagnosticResult.Checks` | Verified | 源绑定、网关、DNS、跃点及自动/固定模式已由真实网卡返回 |
| 网络体检 | 状态回写首页 | `main_window.py:2890-2929` | 首页与体检页 | Badge、Text | `DiagnosticsService.Latest` | Implemented | 页面切换后读取服务快照，首页显示最近一次延迟/丢包/抖动与健康状态 |

## 设置与个性化

| 旧版页面 | 旧版功能 | 对应源码位置 | 新版目标页面 | 新版组件 | 后端接口 | 当前迁移状态 | 验收方式 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 设置 | 语言 | `settings_page.py:118-134` | 设置 | Select | `SettingsService.Update` / `LanguageProvider` | Wired | 中/英选项即时更新全部正式页面并真实保存，重启后从设置服务回读；开发环境外观实验室不属于发布导航 |
| 设置 | 关闭行为 | `settings_page.py:137-156` | 设置 | Select | `SettingsService.Update` / Close Hook | Wired | tray/exit 保存后由真实窗口关闭 Hook 执行 |
| 设置 | SOCKS/HTTP 端口 | `settings_page.py:159-181` | 设置 | Input、Field | `SettingsService.Update` | Wired | 1–65534、端口冲突及服务端错误提示已接入原子保存 |
| 设置 | 传统 DNS | `settings_page.py:187-202` | 设置 | Input、Field | `SettingsService.Update` | Wired | IPv4 服务端校验、失败回读回滚与 Toast 已接入 |
| 设置 | DoH 策略 | `settings_page.py:204-224` | 设置 | Select | `SettingsService.Update` | Wired | auto/off/alidns/dnspod/google 五种策略完整并真实保存 |
| 设置 | 强制 TUN | `settings_page.py:227-240` | 设置 | Switch | `SettingsService.Update` | Implemented | 完整风险文案、默认值与配置键已实现；连通性旁路消费端待 TUN 深度验收 |
| 设置 | WFP 严格路由 | `settings_page.py:242-254` | 设置、TUN 启动预检 | Switch、Badge | `TunService.Preflight` / `SettingsService.Update` | Wired | 用户偏好真实保存并由 TUN 预检读取；失败按 Windows 版本与 Core 可执行文件指纹记忆，显式重试或环境更新后自动清除/失效，异常设备实机待验 |
| 设置 | WFP 检测/修复 | `main_window.py:1242-1332` | 设置、TUN 启动预检 | Button、Dialog、Badge | `TunService.Preflight` / `WFP.Repair` | Wired | 先执行 `FwpmEngineOpen0` 只读探测，仅异常时由独立高权限 Core 查询/启动 BFE 并复检；不重置防火墙策略，异常设备矩阵待验 |
| 设置 | 被墙域名开关 | `settings_page.py:267-275` | 设置 | Switch | `SettingsService.Update` / `EngineService.Start` / Core health | Wired | 开关真实保存并传入 Core；关闭时停止学习和消费域名隔离，启用时加载已有清单并回写运行时遥测；双物理网卡实机隔离待验 |
| 设置 | 黑名单过期 | `settings_page.py:277-285` | 设置 | Switch | `SettingsService.Update` / `BlockedDomainService.List` / Core health | Wired | 开关真实保存；开启按 Core 隔离到期时间清理，关闭时以永久语义载入并生成新隔离 |
| 设置 | 管理黑名单 | `settings_page.py:287-295` | 设置/管理页面 | Button | `BlockedDomainService.List` | Wired | 打开独立管理视图并读取真实持久化数据 |
| 设置 | 开机自启 | `settings_page.py:299-312`、`autostart.py` | 设置 | Switch | `Platform.Autostart.*` | Wired | 当前普通权限架构使用 HKCU 启动项与 `--silent`，失败回滚 Toast；待登录实机验收 |
| 设置 | 打开配置目录 | `settings_page.py:314-325` | 设置 | Button | `DesktopHost.OpenDirectory` | Wired | 读取真实配置路径并用 Explorer 打开已创建目录 |
| 个性化 | 深/浅/系统 | `personalization_group.py:54-68` | 设置/外观 | TabList、FluentProvider | `Appearance.Theme` | Wired | 设置页即时应用并持久化；系统切换由 matchMedia 联动 |
| 个性化 | 强调色 | `personalization_group.py:70-127` | 设置/外观 | 原生颜色输入、预设按钮 | `Appearance.Accent` | Implemented | 六种预设与自定义色即时生效并持久化；对比度全矩阵待验 |
| 个性化 | Mica | `personalization_group.py:129-136` | 设置/外观 | Dropdown | `DesktopHost.SetWindowMaterial` | Wired | 发布界面仅保留 Mica 与纯色；旧版持久化的 Acrylic/Tabbed/Wallpaper 值自动归一为 Mica |
| 个性化 | 背景图 | `personalization_group.py:138-156,232-286` | 设置/外观 | Button、文件输入 | `Appearance.Wallpaper` | Implemented | PNG/JPG/BMP/WebP 读取、持久化与清除已实现；超大图片容量待验 |
| 个性化 | 独立卡片材质与高斯模糊 | `personalization_group.py:138-196` | 设置/外观 | Dropdown、Slider | `Appearance.PanelMaterial/SurfaceBlur` | Implemented | 窗口 Mica/纯色与卡片高斯磨砂/纯色完全解耦；磨砂强度 0–40px 即时应用并持久化，不模糊背景图片本身 |
| 个性化 | 内容不透明度 | `personalization_group.py:157-196` | 设置/外观 | Slider | `Appearance.SurfaceOpacity` | Implemented | 仅在自定义背景图下启用，0–100% 即时应用并持久化 |

## 被墙域名、关于、日志与更新

| 旧版页面 | 旧版功能 | 对应源码位置 | 新版目标页面 | 新版组件 | 后端接口 | 当前迁移状态 | 验收方式 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 被墙域名 | 列表与剩余时间 | `blocked_domains_page.py:101-152` | 域名隔离管理 | CSS Grid、Badge | `BlockedDomainService.List/ReplaceRuntime` | Wired | 新旧字典/列表格式真实读取；Core 运行时比较失败隔离遥测会原子同步，永久/分钟/秒状态已实现 |
| 被墙域名 | 删除单条 | `blocked_domains_page.py:154-157` | 域名隔离管理 | Button | `BlockedDomainService.Remove` | Wired | 原子持久化并即时刷新 |
| 被墙域名 | 清空全部 | `blocked_domains_page.py:159-162` | 域名隔离管理 | Button、Dialog | `BlockedDomainService.Clear` | Wired | 二次确认后原子清空 |
| 被墙域名 | 运行中自动刷新 | `blocked_domains_page.py:164-188` | 域名隔离管理 | 无 | `BlockedDomainService.List` | Wired | 页面挂载期间 3 秒刷新，离开页面即卸载计时器 |
| 关于 | 版本/介绍/GitHub | `about_page.py:172-320` | 关于 | Button、Text | `Browser.OpenURL` | Implemented | 版本、构建信息、介绍全文和 GitHub 链接完整 |
| 关于 | 合规声明 | `about_page.py:220-248` | 关于 | Text | 无 | Implemented | 旧版三段文案逐字迁移 |
| 关于 | SignPath 致谢 | `about_page.py:250-283` | 关于 | Image、Text、Link | 无 | Implemented | 原始 SignPath Logo、SignPath.io/Foundation 信息和签名支持说明已迁移；按新版界面要求移除“打开官方发布页”按钮 |
| 关于 | 赞助说明/二维码 | `about_page.py:122-155,285-318` | 关于 | Image、Text | `Assets` | Implemented | 赞助全文、免费使用承诺及原始微信/支付宝二维码已迁移 |
| 关于 | 检查更新 | `about_page.py:384-414` | 关于 | Button、Toast | `UpdaterService.Check` | Wired | GitHub Release 实查、当前/可用/失败状态已接入 |
| 关于 | Release Notes | `about_page.py:78-115` | 更新 Dialog | Dialog、Link、Text | `UpdaterService.Check` | Wired | 真实 Release Notes 的换行、Markdown 链接和裸 HTTPS 链接均安全渲染并通过平台层打开；复杂 Markdown 仍按纯文本显示 |
| 关于 | 下载与进度 | `about_page.py:415-444` | 关于 | Spinner、进度文本 | `UpdaterService.Download/Progress` | Wired | 真实字节进度、大小和可用 SHA-256 校验已接入；断网/大文件实机待验 |
| 更新 | 清理后安装 | `update_checker.py:178-222`、`main_window.py:1148-1159` | 生命周期层 | Dialog | `UpdaterService.LaunchInstaller` / `DesktopHost.Quit` | Wired | 临时目录约束、等待 UI 进程退出、引擎 Shutdown 后启动安装器；升级实机待验 |
| 日志 | 会话诊断日志 | `acceleration_log.py` | 后端支持日志 | 无发布导航入口 | `DiagnosticsService.Logs/ExportLogs/OpenLogDirectory` | Verified | 最近 3 次、5 MiB、用户目录/密钥脱敏测试通过；保留给开发者诊断，不再作为普通用户主页面 |
| 日志 | 关键事件过滤/聚合 | `acceleration_log.py:94-313` | 后端日志服务 | 无 | `SupportLogStore.Record/RecordEvent` | Verified | 关键事件过滤、10 秒重复聚合、会话结束刷新及大小裁剪测试通过 |

## 安装、升级与卸载

| 旧版页面 | 旧版功能 | 对应源码位置 | 新版目标页面 | 新版组件 | 后端接口 | 当前迁移状态 | 验收方式 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 安装程序 | 普通权限 UI 清单 | `setup.iss` / 应用 manifest | Windows 构建 | asInvoker manifest | `Platform.Packaging` | Implemented | UI manifest 保持 asInvoker；签名安装包令牌级别待里程碑复验 |
| 安装程序 | WebView2 Runtime 安装 | `setup.iss` | NSIS | Wails WebView2 bootstrapper | `Platform.Packaging.WebView2` | Implemented | NSIS 已生成/调用官方 bootstrapper；离线、取消与失败矩阵待验 |
| 安装程序 | Core 与 TUN 运行资源 | `setup.iss:60-73` | Windows 构建 | 无 | `Platform.Packaging.RuntimeAssets` | Wired | 构建任务暂存 engine、sing-box、wintun、libcronet；NSIS 真实创建、更新、自动启动 `LinkPilotCore` Service，安装包实机待验 |
| 升级 | 清理后覆盖安装与配置保留 | `update_checker.py:178-222`、`setup.iss` | 更新 Dialog / NSIS | Dialog | `UpdaterService.LaunchInstaller` / `Core.Recover` | Wired | 覆盖前停止 UI/Service，并调用旧版 Core TUN 恢复与当前用户代理恢复入口；用户配置明确保留，覆盖安装与降级实机矩阵待验 |
| 卸载 | 停止核心与恢复网络 | `setup.iss`、`main.py:83-111` | NSIS 卸载 | 无 | `Core.Recover` / `SystemProxy.Recover` | Wired | 卸载脚本停止 UI/Service 后显式执行窄范围 TUN/路由/Wintun 与当前用户代理恢复，再删除 Service；代理/TUN/WFP/DNS/路由实机残留矩阵待验 |
| 卸载 | 清理程序、托盘与启动项 | `setup.iss`、`autostart.py` | NSIS 卸载 | 无 | `Platform.Autostart` / `Platform.Packaging` | Implemented | 删除 HKCU 启动项、快捷方式、关联、WebView 数据、Service 与安装目录；`%AppData%\LinkPilot` 用户配置按重装/回滚策略保留，安装包实机待验 |

## 网络恢复、权限与异常

| 旧版页面 | 旧版功能 | 对应源码位置 | 新版目标页面 | 新版组件 | 后端接口 | 当前迁移状态 | 验收方式 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 启动 | 管理员权限提示/UAC | `main.py:203-229` | 首页 Toast / 原生 UAC | Toast | `CoreLauncher.EnsureElevated` | Wired | 已删除重复权限 Dialog；优先连接带 ACL、客户端 PID/会话/令牌校验的 `LinkPilotCore` Service，开发版未安装时回退原生 `runas`；取消 Toast 已接入，签名包真实 UAC 矩阵待验 |
| TUN | 第三方 TUN 检测 | `main_window.py:72-99,1918-1949` | 首页启动反馈 | Dialog | `TunService.Preflight` | Implemented | 默认路由只读扫描、第三方隧道阻断及无网络修改测试通过；待有第三方 TUN 的实机矩阵 |
| TUN | 同子网/同网关警告 | `main_window.py:1950-1964` | 首页启动反馈 | Dialog | `TunService.Preflight` | Verified | 仅检测到真实风险时展示；提供继续、返回修改、查看详情，CIDR + 默认网关双条件单测与截图通过 |
| TUN | DoH 兼容重启 | `main_window.py:2083-2230` | 启动反馈 | Toast、状态文本 | `dns.fallback_required` / `EngineService` | Wired | Core 主动事件已真实送达；旧会话先停止、本次改用传统 DNS、只重启一次且不覆盖用户偏好；真实 DoH 故障设备待验 |
| TUN | WFP 兼容重启 | `main_window.py:2488-2521` | 启动反馈 | Toast、状态文本 | `tun.state_changed` / `EngineService` | Wired | 仅对 WFP/BFE/Fwpm 等明确错误执行一次兼容 TUN 重启，不把降级写回偏好；普通故障误判单测通过，真实设备待验 |
| TUN | 启动联网验证 | `main_window.py:2271-2335` | 首页状态 | Spinner、Toast | `EngineService.Start` / `Tun.ConnectivityValidation` | Wired | DNS、聚合通道与 TUN 数据路径探测只作为诊断，外部站点失败不阻止启动或触发停机；强制启动跳过启动前 DNS 联网验证及启动/运行期探测；真实创建失败仍回滚。见 2026-09-27 修复复评，实机矩阵待验 |
| TUN | 周期看门狗 | `main_window.py:2354-2487` | 后台服务 | Toast | `EngineService.Snapshot` / `DiagnosticProbe.BoundTCP` | Wired | 每 30 秒探测 TUN，物理绑定出口正常且连续三次失败才异步安全停止；断网/误判矩阵待验 |
| 代理 | WinINet 写入与关闭 | `main_window.py:139-157,2756-2848` | 后台服务 | Toast | `SystemProxy.Start/Stop/Recover` | Wired | 启动写入、停止/退出恢复与启动前残留恢复已接真实 Windows 注册表；异常矩阵待验 |
| 退出 | 精确 TUN 资源清理 | `main.py:83-111`、`tun_manager.py` | Core/Broker | 无 | `Tun.Stop/Recover` | Wired | Core 停止、客户端断开、Service SCM Stop 与 TUN 异常退出均进入统一清理；sing-box Job/进程和动态 WFP 会话显式关闭，动态过滤器亦随 BFE 会话崩溃回收；路由/Wintun 残留实机矩阵待验 |
| 退出 | 更新前安全退出 | `main_window.py:1148-1159` | 生命周期层 | 无 | `DesktopHost.Quit` | Wired | 更新 helper 等待 UI PID；UI 退出前执行引擎/诊断清理，待真实更新验收 |
| WebView2 | 缺失时提示/引导 | 旧版无 | 启动器 | 原生 MessageBox | `Platform.WebView2.Check` | Wired | 启动前检查官方 Runtime 注册键，缺失显示原生中文引导并退出；缺失环境待验 |

## 功能完整性冲刺状态说明

- `Implemented`：界面、数据模型和基本逻辑已经存在，但不能据此声称通过实机或异常矩阵。
- `Wired`：已经连接真实 Go/平台服务；本表验收栏明确记录仍需补做的设备和异常验证。
- `Verified`：沿用已有真实实机或异常路径证据，不因本轮快速迁移自动升级。
- 本阶段不使用 Mock 冒充 `Wired`，Vite Chunk 警告与完整安装/DPI/网络矩阵留到里程碑统一验证。

## CPUI 重构 Phase 1 页面映射

> Phase 1 在 `LONGHEIHEI/cpui-refactor` 的 `ui/` workspace 中实现 CPUI 0.4.0 Rust 桌面壳，复用真实 `desktop/internal/services` 与无头 Go 后端。下表记录 CPUI 页面与既有功能矩阵的对应关系；不改变上方 Wails 条目的迁移状态，也不把未完成的人工设备/异常矩阵升级为 `Verified`。

| CPUI 页面 | 对应旧版/矩阵功能 | 主要后端接口 | 当前状态 | 验收方式 |
| --- | --- | --- | --- | --- |
| App Shell（标题栏/侧边栏/托盘） | 应用壳层、紧凑导航、窗口/托盘/单实例 | `engine.trayStatus`、`settings.snapshot`、托盘原生菜单 | Wired | 无边框窗口、浅/深、中/英、侧边栏折叠、单实例、`--silent`、关闭到托盘代码路径已实现；真实 RDP 指针/托盘点击与多 DPI 人工验收待做 |
| 概览 Overview | 首页引擎启停、调度模式与网卡选择、近期速率曲线 | `engine.snapshot/start/stop/saveScheduling`、`adapter.list/refresh/saveSelection`、`settings.snapshot` | Wired | UI 校验/展示与真实 Go 后端读写已接；右侧近期速率曲线由 `engine.snapshot.rate_history` 驱动（无新增可见标签），停止确认、启停/调度真实引擎设备矩阵待实机复验 |
| 连接 Connections | 连接列表与过滤、会话/今日流量统计与关闭连接历史 | `engine.connections`、`engine.trafficStats` | Wired | 分页/过滤/空错误态 UI 测试；“活动连接”/“流量统计”视图切换、累计、排行、最近关闭连接分页与引擎停止保留数据由 Go 服务/Rust UI 单测覆盖；真实引擎连接/统计快照已在隔离代理模式验证，TUN 模式未实机验证 |
| 拦截域名 BlockedDomains | 拦截域名查询、添加、删除、清空 | `blockedDomains.list/add/remove/clear` | Wired | Go 真实服务测试与 Rust 真实后端垂直切片覆盖增删清与事件；UI 域名校验/分页/清空确认已实现 |
| 路由 Routing | 分流规则编辑、校验、进程选择、测试匹配、导入/导出 | `routing.snapshot/save/validate/testMatch/listProcesses/import/export` | Wired | UI 草稿/校验/确认/分页、测试匹配弹窗（已保存配置、引擎停止可用）与真实路径参数测试；导出/导入文件交互与异常矩阵待人工复验 |
| 规则集 RuleSets | 规则集启停、条目查看、更新 | `ruleSets.list/entries/save/update` | Wired | UI 条目分页/过滤/保存/更新；真实订阅下载、规则集服务依赖与网络矩阵待实机复验 |
| 诊断 Diagnostics | 网络诊断、支持日志、事件记录 | `diagnostics.latest/run/cancel/logs/exportLogs/openLogDirectory` | Wired | 真实 Go 服务读取/导出路径测试、UI 进度/错误态；真实网络探测/导出对话框与主机交互待实机复验 |
| 健康 Health | TUN 预检、WFP 修复 | `tun.latest/preflight`、`wfp.repair` | Wired | `tun.latest` 快照读取与 `tun.preflight`/WFP 错误路径测试；真实第三方 TUN/网关风险/WFP 故障设备矩阵待实机复验 |
| MTU | 当前 MTU、探测、取消、应用、恢复 | `mtu.current/detect/cancel/apply/restore` | Wired | UI 目标/网卡校验、确认与错误路径；真实探测/修改/恢复仅避免于本机破坏性实测，设备矩阵待实机复验 |
| NAT | NAT 检测、STUN 服务器管理、防火墙放行 | `diagnostics.nat.*` | Wired | Go 服务/协议测试、UI 输入校验/服务器增删选/防火墙状态；真实 STUN/NAT 网络与防火墙提权矩阵待实机复验 |
| AI | AI 配置、模型发现、会话、工具决定、MCP | `ai.config/saveConfig/models/snapshot/send/cancel/decide/clearHistory/testConnection/mcpStatus/enableMcp/disableMcp` | Wired | Go 服务/协议测试与 UI 配置/端口校验；真实模型提供方、AI 流式网络与 MCP 外部会话测试待实机复验 |
| 设置 Settings | 设置常规/启动/网络/DNS/引擎/托盘 | `settings.snapshot/update/setAutostart/setAutoStartEngine`、`autostart.get`、`host.openDirectory` | Wired | 脏字段保存、校验器多组单测、真实 `settings.update` + `settings.changed` 已测；真实自启动写注册表矩阵待实机复验 |
| 外观 Appearance | 外观预设、材质、强调色、本地壁纸 | `appearance.snapshot/update/importWallpaper` | Wired | 保留未知键、颜色/枚举/Data URL 校验与壁纸导入后端测试；CPUI 0.4.0 未实现原生 DWM Mica/全窗口壁纸合成，PNG 页内预览，JPEG/BMP/WebP 仅校验保存 |
| 关于/更新 About | 版本信息、链接、更新检查/下载/安装、Live2D | `system.about`、`updater.check/download/launchInstaller/progress`、`host.openURL/openDirectory` | Wired | GFM 更新说明渲染、QR、产品元数据、更新进度/确认已实现；真实更新下载/安装器退出与 Live2D Option A 未验证，当前仅 Option C 明确标注回退 |

补充说明：

- 协议额外暴露但 CPUI 无独立页面的功能：`engine.hotspot.*`、`engine.steamCdn.status/setEnabled`、`routing.previewBatch`、`routing.listProcessChoices`；`autostart.set`、`blockedDomains.replaceRuntime`、`host.quit` 已由协议/客户端/后端测试覆盖，UI 不直接调用。
- 详细方法/事件覆盖、托盘 vs CPUI 弹出层取舍、Live2D 决策、验证命令与差距见 [`docs/cpui-phase1.md`](../cpui-phase1.md)。
- 安全约束：本机是云主机 RDP 会话，禁止在真实环境执行断网/断远程桌面风险操作（真实启停引擎/TUN、WFP/防火墙/路由/网卡/DNS/系统代理/网络服务/RDP 配置改动、关机注销等）；自动化测试仅使用临时数据目录、mock/fake、只读快照与参数校验错误路径，真实主机破坏性验证需另找隔离测试机，详见 [`docs/cpui-phase1.md`](../cpui-phase1.md) 第 7 节。

## CPUI 重构 Phase 2 补充映射

> Phase 2 在 `LONGHEIHEI/cpui-refactor` 上补充原生 DWM 材质/全窗口壁纸、后端发现、CPUI 独立安装布局/NSIS 安装器/打包脚本、无头更新/网络恢复 helper 与 Windows CI。下表为 Phase 2 增量记录，不修改上方 Wails 条目及 Phase 1 表格的状态，也不把缺少实机/本地桌面验证的项目升级为 `Verified`。

| CPUI Phase 2 功能 | 对应旧版/矩阵功能 | 主要实现/接口 | 当前状态 | 验收方式 |
| --- | --- | --- | --- | --- |
| 原生 DWM 材质 | 旧版 Mica/窗口材质 | `dwm.rs`：自身 HWND 的 `DwmSetWindowAttribute` 20/33/34/38 + `DwmExtendFrameIntoClientArea` | Wired（待本地桌面目视验收） | 材质解析/映射/降级/HRESULT 纯函数单测通过；RDP 可能不合成 backdrop，真实 Mica/Acrylic/Mica Alt 观感与多 DPI 需本地桌面人工验收 |
| 全窗口壁纸 | 旧版背景图、内容不透明度与磨砂 | `appearance.snapshot` 派生 `localBackgroundPath`；`appearance.rs` CPU 解码/合成 | Wired（PNG/BMP） | Go 测试路径暴露与保存剥离；Rust 测试 PNG/BMP 解码、cover/contain/fill、磨砂/不透明度与回退；JPEG/WebP 仅校验保存并提示，目视待本地桌面 |
| 后端发现与缺失提示 | 旧版安装目录定位后端 | `linkpilot-ipc` `backend_candidates/resolve_backend/discover_backend`、`util.rs` 提示 | Wired | 显式覆盖、安装器同目录/`backend` 子目录、仓库/Cargo/工作目录候选与错误路径单测通过；真实安装目录启动待实机验证 |
| CPUI 安装布局与事务 | 旧版安装/升级/卸载 | `setup --layout cpui`、`linkpilot-cpui-setup.exe`、共享目录/版本/停 Core/旧网络恢复脚本 | Wired（未实机安装） | Go 测试 CPUI/Wails 计划、五文件 digest、旧布局清理与白名单；安装器静态安全/顺序检查；真实安装/卸载/覆盖迁移矩阵待隔离 Windows 机器验证 |
| CPUI 安装器与打包 | WebView2 安装包/运行时资源 | `desktop/build/cpui/{installer.nsi,package.ps1,compute-payload-hashes.ps1}` | Implemented（未编译） | 临时目录暂存/manifest/SHA-256/digest/WhatIf/缺失 `makensis` 测试通过；主机无 `makensis`，未编译安装器、未执行安装/签名 |
| 更新/卸载原生 helper 兼容 | 更新清理后安装、卸载网络恢复 | `linkpilot-backend.exe --run-update/--recover-network` | Wired（未改更新通道） | Go 参数/非法输入测试通过；CPUI 安装包另名并生成校验和，尚未接入现有 Wails 签名更新渠道，真实更新/卸载待实机验证 |
| CPUI Windows CI | 旧版 Wails CI 之外的 CPUI 流水线 | `.github/workflows/cpui.yml` | Implemented（未实际运行） | 静态 YAML/安全约束测试通过；真实 GitHub Actions 运行与可选 NSIS 编译待推送后验证 |

- CPUI Phase 2 详细实现、测试结果、安全边界与已知差距见 [`docs/cpui-phase2.md`](../cpui-phase2.md)。
- 已知限制（Phase 2 时点，部分已由下方 Phase 2b 解决）：DWM/壁纸目视效果待本地桌面验收；Phase 2 时点 CPUI 安装器未编译、安装包未接入独立更新通道、`engine/` 服务策略硬编码 `linkpilot.exe` 且 CPUI 布局不注册 `LinkPilotCore`。Phase 2b 已用便携 NSIS 编译安装器、接入 CPUI 独立更新通道与资产选择、扩展服务策略并注册/自检服务；正式签名/真实安装与服务矩阵/本地桌面目视仍待验证。

## CPUI 重构 Phase 2b 补充映射

> Phase 2b 在 `LONGHEIHEI/cpui-refactor` 上完成 CPUI 便携 NSIS 真实编译、CPUI 独立更新通道/资产选择、`LinkPilotCore` 服务策略最小扩展与安装器服务注册/自检、CPUI 标签发布工作流及静态契约。不修改上方 Wails/Phase 1/Phase 2 表格的历史状态，也不将缺少真实运行/实机验证的项目升级为 `Verified`。

| CPUI Phase 2b 功能 | 对应功能/接口 | 主要实现 | 当前状态 | 验收方式 |
| --- | --- | --- | --- | --- |
| CPUI 便携 NSIS 编译 | CPUI 安装器构建 | `package.ps1 -SkipBuild` + SourceForge NSIS 3.10 便携 zip 哈希校验 | Implemented（已编译，未执行） | 临时目录编译出 `LinkPilot-CPUI-Setup-2.9.0-beta.1.exe`（42,708,046 bytes，SHA-256 `b217aa35…`）；`/V4` 复编译字节一致、无警告/错误；未运行安装器 |
| CPUI 独立更新通道与资产 | 更新检查/下载/确认/进度 | `services.EditionEnv/EditionFromEnvironment`、`NewUpdaterServiceForEdition`、`updater_windows.go` 强制 helper `LINKPILOT_EDITION`；Rust 注入 `LINKPILOT_EDITION=cpui` 并更新关于/更新文案 | Wired（离线验证） | Go fake HTTP 测试覆盖 CPUI 通道/资产选择、SHA-256 校验/失败、缺失 CPUI 资产、跨 edition/通道拒绝、helper 环境变量强制；Rust 静态文案契约；真实下载/安装未执行 |
| `LinkPilotCore` 服务策略与自检 | 服务策略/pipe 客户端/安装器 | `engine/` `service_policy_windows.go`/`pipe_host_windows.go` 客户端钉住与旧策略兼容；`installer.nsi` 机器级 `install-service --desktop linkpilot-ui.exe` + `linkpilot-backend --core-service-self-test` + 回滚；卸载移除服务 | Wired（未实机服务操作） | Engine Go 单测（CPUI/Wails 策略、旧策略兼容、成对布局拒绝、主机/客户端镜像校验）与 desktop CPUIPackaging 安装器静态顺序/回滚断言；真实服务注册/启动/停止/删除/升级/卸载受云 RDP 约束未执行 |
| CPUI 发布工作流 | 标签发布/签名/渠道更新 | `.github/workflows/cpui-release.yml`（仅新建 `v*` 标签触发；`windows-2025` 构建 + `ubuntu-latest` 发布，便携 NSIS 固定哈希；始终用内置 `GITHUB_TOKEN` 发布/校验 GitHub Release，发布说明缺失时生成回退；CNB Release、Ed25519 签名与更新渠道仅在配置 `CNB_TOKEN`/签名密钥时启用；保留现有签名钩子） | Implemented（未实际运行） | 静态契约测试覆盖标签-only/runner/NSIS 哈希/发布脚本/能力门控/发布说明回退/CPUI 通道与资产/无硬编码证书/无 Wails 改名；Wails `build.yml` 保留断言；Actions 未实际运行，CPUI 安装器当前未签名 |

补充说明：

- 详细实现、编译日志/artifact 数据、Go/Rust 测试结果、安全审计与剩余差距见 [`docs/cpui-phase2b.md`](../cpui-phase2b.md)。
- 安全约束：本轮未执行真实安装器/卸载器、真实 `LinkPilotCore` 服务注册/启停/删除、真实引擎/TUN/网络/路由/DNS/代理/WFP/RDP 变更或真实更新下载/安装；仅使用便携 `makensis.exe` 编译、临时目录/fake HTTP/静态契约验证，详见 [`docs/cpui-phase2b.md`](../cpui-phase2b.md) 第 1、6 节。
- 已知差距：CPUI 安装包默认未做 Authenticode 签名；更新器按 Ed25519 签名清单 + SHA-256/大小链放行无签名官方包，已带签名的安装包仍要求可信发布者校验，启用 `LINKPILOT_CPUI_SIGN_*` 后需在真实签名环境验证；真实安装/升级/卸载/服务矩阵、GitHub Actions 实际运行与 DWM/壁纸本地桌面目视验收仍待完成。

## CPUI 重构 Phase 3 补充映射

> Phase 3 在 `LONGHEIHEI/cpui-refactor` 上完成运行时资源优化与统一 Fluent 界面打磨，新增安全隔离测量脚本与前后对比报告。不修改上方 Wails/Phase 1/Phase 2/Phase 2b 表格的历史状态，也不将缺少真实引擎/本地桌面/实机验证的项目升级为 `Verified`。

| CPUI Phase 3 功能 | 对应功能/接口 | 主要实现 | 当前状态 | 验收方式 |
| --- | --- | --- | --- | --- |
| 后端轮询与快照资源优化 | 事件推送、设置/外观/诊断/托盘快照 | `desktop/internal/headless/events.go` 单 1 s ticker（引擎 2 s）、revision/状态游标、懒日志负载、锁外构造发送；`services` 自启动 5 s 缓存/revision/`Mode()`、外观状态键缓存、诊断 revision | Implemented（离线测试+隔离测量） | 新增 `events_test.go`/`phase3_test.go` 通过；全量相关 Go 包 `gofmt`/`go vet`/`go test` 通过；release 隔离测量 backend Private 默认 48.55→47.89 MiB、壁纸 53.66→49.95 MiB，线程/句柄下降，壁纸空闲 CPU 增量 0.047→0 s |
| Rust UI 启动/渲染优化 | 外观视觉缓存、启动加载、壁纸/托盘/概览 | `main.rs` `Rc<AppearanceVisual>` 缓存、`STARTUP_LOADS` 页面懒加载、壁纸移动渲染、根背景 alpha、托盘 `u8` 签名且隐藏跳过、`engine_phase()`；`pages.rs` 概览未加载显示 `—` | Implemented（单元测试+隔离测量） | Rust 58 UI 单元测试通过；渲染/缓存/启动/托盘新增测试通过；UI 稳态内存与空闲 CPU 无回退（默认 8.62→8.63 MiB，壁纸 15.00→14.93 MiB，空闲 CPU 均 0） |
| 统一 Fluent 设计系统与 13 页打磨 | 标题栏/侧边栏/页面/卡片/表格/空加载错误态/设置/外观/关于/QR/Live2D | `design.rs` 令牌与 `page_header`/`section_header`/`stat_tile`/`alert_error`/`loading_row`/`field_label`/`empty_state`/`appearance_preview_card`；13 页接入主题语义色、细分隔、表单/表格列宽与外观草稿预览卡片 | Implemented（布局检查） | 13 页 × 浅/深 × 中/英 1280×820，13 页 940×620 浅色中文/深色英文隔离普通窗口截图检查通过；修复 NAT STUN 表格窄窗列裁切；保留 IPC/写队列/键盘/焦点/无障碍与 `LINKPILOT_UI_PAGE` |
| 安全隔离资源测量脚本 | release UI/backend 空闲资源测量 | `ui/scripts/measure-resources.ps1`：临时无引擎目录、临时 `LINKPILOT_DATA_DIR` fixture、普通窗口、正常 `WM_CLOSE`、残留检查、默认/壁纸模式与 JSON 输出 | Implemented（实测） | 默认与壁纸各 3 次运行退出码 0、无残留；脚本已提交；详细前后表见 [`docs/cpui-phase3.md`](../cpui-phase3.md) |

补充说明：

- 详细优化热点、前后对比表、逐页改动、验证命令与剩余差距见 [`docs/cpui-phase3.md`](../cpui-phase3.md)。
- 安全约束：本轮未执行真实引擎/TUN/WFP/防火墙/路由/网卡/DNS/系统代理/网络服务/RDP 变更，未运行安装器/卸载器/真实服务注册或真实更新下载安装；测量与视觉检查仅用隔离临时目录、无引擎副本、只读快照和普通窗口 `WM_CLOSE`。
- 已知差距：DWM Mica/Acrylic/Mica Alt 与真实壁纸合成最终观感、多 DPI/输入法/托盘交互、真实引擎数据填充的表格页面与长时运行剖面仍待本地桌面/隔离实机人工验收；未在 GitHub Actions 实际运行。

## CPUI 重构 Phase 4 补充映射

> Phase 4 在 `LONGHEIHEI/cpui-refactor` 上按 Apple/macOS HIG 重做分组内嵌界面，移除页面内嵌套卡片与阴影。不修改上方 Wails/Phase 1/Phase 2/Phase 2b/Phase 3 表格的历史状态，也不将缺少真实引擎/本地桌面/实机验证的项目升级为 `Verified`。

| CPUI Phase 4 功能 | 对应功能/接口 | 主要实现 | 当前状态 | 验收方式 |
| --- | --- | --- | --- | --- |
| Apple/macOS HIG 调色板与主题 | 浅/深色、系统强调色、材质/透明度/壁纸回退 | `appearance.rs` `apple_palette`（浅 `#F2F2F7`/`#FFFFFF`/`#E5E5EA`，深 `#1C1C1E`/`#2C2C2E`/`#3A3A3C`）、AA 语义色、Blur/半透明 DWM 路径保留调色板、`theme_base_rgb` | Implemented（单元测试 + 隔离截图） | 新增调色板/对比度/Blur 保留测试通过；13 页浅/深色隔离截图检查通过 |
| 分组内嵌表面与胶囊侧边栏 | 标题栏/侧边栏/页头/分区/列表/表格/空/加载/错误/设置/外观/关于 | `design.rs` `group_radius` 10–12 px、`group_surface` 单层细边框无阴影、`sidebar_theme` 半透明 + 胶囊选中；`main.rs` 紧凑半透明标题栏（移除 CPUI 徽标块）与扁平底部状态；13 页去掉 `ui.card()`/`.shadow_*()`，列表用分隔线 | Implemented（单元测试 + 104 张截图） | 62 UI 单元含 Apple 令牌/胶囊/嵌套卡片源码扫描测试；13 页 × 4 主题语言 × 1280×820/940×620（104 张）`PrintWindow` 隔离窗口截图，全部正常关闭、退出码 0、无残留；修复概览长配置路径导致运行环境换行 |
| 安全隔离资源测量与基线对比 | release UI/backend 空闲 CPU/内存/线程/句柄 | 复用 `ui/scripts/measure-resources.ps1`；同会话构建 `8651320` HEAD 基线 UI 对比，默认与壁纸+frost 各 3 次运行 | Implemented（实测） | 空闲 CPU 中位数均 0 s；UI 稳态内存较同会话 HEAD 约 +0.10–0.17 MiB（≤1.1%），backend 在噪声内；全部退出码 0、无残留；详见 [`docs/cpui-phase4.md`](../cpui-phase4.md) |
| 兼容性与安全边界 | 13 页/写队列/托盘/主题/语言/无障碍/安全约束 | 仅改 `appearance.rs`/`design.rs`/`main.rs`/`pages*.rs`；CPUI `=0.4.0` 与 `ui/Cargo.lock` 未变；未改 Go/engine/安装器/旧前端 | Implemented（回归测试） | `cargo fmt --all -- --check`、`clippy --workspace --all-targets --locked -- -D warnings`、测试（12 IPC 单元 + 10 集成 + 62 UI）与 release 构建通过；未执行真实引擎/网络/安装/服务/更新操作 |

补充说明：

- 详细设计、逐页改动、资源对照表、同会话 HEAD 基线、截图位置与剩余差距见 [`docs/cpui-phase4.md`](../cpui-phase4.md)。
- 安全约束：本轮仅使用隔离临时目录、无引擎副本、只读快照、普通窗口 `WM_CLOSE` 与 `PrintWindow` 截图；未执行真实引擎/TUN/WFP/防火墙/路由/网卡/DNS/系统代理/网络服务/RDP 变更，未运行安装器/卸载器/真实服务注册或真实更新下载安装。
- 已知差距：DWM Mica/Acrylic/Mica Alt 与真实壁纸合成最终观感、多 DPI/中文输入法/托盘/高对比度读屏交互、真实引擎数据填充页面与长时运行剖面仍待本地桌面/隔离实机人工验收；未在 GitHub Actions 实际运行；本轮未改 Go 源码，未重跑 Go 全量测试。

## CPUI 重构 Phase 5 补充映射

> Phase 5 在 `LONGHEIHEI/cpui-refactor` 上对 Phase 4 的 Apple/macOS HIG 界面做视觉与交互细节打磨，不重写既有架构、不改 Go/engine 逻辑、不改 IPC/写队列/文案键。不修改上方 Wails/Phase 1/Phase 2/Phase 2b/Phase 3/Phase 4 表格的历史状态，也不将缺少真实引擎/本地桌面/实机验证的项目升级为 `Verified`。

| CPUI Phase 5 功能 | 对应功能/接口 | 主要实现 | 当前状态 | 验收方式 |
| --- | --- | --- | --- | --- |
| 标题栏/侧边栏外壳收敛 | 品牌/连接状态/写入指示/窗口与页面工具/侧栏导航/底部状态 | `main.rs` 移除标题栏重复页面名/图标，改为 `L` 品牌标记 + `LinkPilot` + 状态胶囊 + 30 px 图标按钮（`TITLE_BAR_BUTTON=30`）与 1×18 px 竖向 `chrome_hairline`；紧凑侧栏 214/58 px、胶囊选中、折叠态 `L`、底部圆点状态 | Implemented（单元测试 + 隔离截图） | `shell_and_pages_use_phase5_layout_helpers` 源码扫描与 104 张隔离窗口截图检查标题栏无重复页面名、工具/窗口控制对齐、侧栏折叠与底部状态正常 |
| 统一页头与信息层级辅助 | 13 页页头/副标题/操作区/状态/元信息/通知/空态/指标 | `design.rs` `page_header_with`（28 px semibold 标题、13 px 副标题、30 px 右侧操作）、`status_dot`/`status_text`/`meta_pair`、扁平 `notice`/`alert_error`、纯图标 `empty_state`、轻量 `stat_tile`（24 px 数值、无信息图标）、`chrome_hairline`/`surface_stroke`、单层 `appearance_preview_card` | Implemented（单元测试 + 隔离截图） | 对比度测试（主文字 ≥7.0、次级 ≥4.5、克制危险 ≥4.5、禁用 ≥3.0）、分组圆角/无阴影/深色 hairline/无嵌套卡片源码扫描全部通过；13 页浅/深 × 中/英截图目视确认 |
| 克制危险与中性禁用状态 | 工具栏危险操作、最终确认对话框、禁用按钮 | `design.rs` `danger_button_theme`（浅/暗色低饱和红底 + 可读红字）用于非最终确认危险操作，确认对话框保留 CPUI 实心危险；`disabled_button_theme` 统一中性半透明底 + `muted_foreground`（含 ghost/outline `foreground`） | Implemented（单元测试 + 隔离截图） | `toolbar_danger_is_restrained_and_confirmation_theme_stays_solid`、`disabled_buttons_use_uniform_neutral_fill_and_secondary_text` 通过；截图中“放弃更改”“取消探测”等禁用操作清晰为中性灰 |
| 13 页层级与对齐细节 | 概览/连接/拦截/路由/规则集/诊断/健康/MTU/NAT/AI/设置/外观/关于 | 逐页统一页头操作、44/40 px 表格行/悬停、右侧分页、状态文本/元信息、健康预检状态网格与行内 WFP 修复、STUN 文本状态、防火墙状态行、AI 分组/编辑器、设置分组行、外观单层预览条 + 圆形色板、关于/更新/QR/Live2D 收敛 | Implemented（104 张截图） | 13 页 × 浅色中文/浅色英文/深色中文/深色英文 × 1280×820/940×620 共 104 张 `PrintWindow` 隔离截图，全部正常 `WM_CLOSE`、退出码 0、无残留；目视检查 940 窄窗换行/对齐无裁切 |
| 测试、资源对比与文档 | 回归测试、release 构建、安全资源测量、报告/索引/矩阵 | `design.rs` 新增 WCAG 对比度、Phase 5 布局辅助扫描、紧凑操作令牌/详情辅助、默认按钮高度/无障碍、单层外观预览与概览断点源码扫描测试；`ui/scripts/measure-resources.ps1` 默认/壁纸各 3 次；`docs/cpui-phase5.md`、`docs/README.md`、`ui/README.md`、本矩阵 | Implemented（实测） | `cargo fmt --all -- --check`、`clippy --workspace --all-targets --locked --offline -- -D warnings`、测试（12 IPC 单元 + 10 集成 + 72 UI）与 release 构建通过；空闲 CPU 中位数均 0，UI WorkingSet 较 Phase 4 −0.11/−0.07 MiB、Private −0.13 MiB，无实质回退且无残留 |
| 紧凑按钮组与长文本收纳 | 页头/表单/表格操作按钮、错误与长说明提示 | `design.rs` 移除 `.small()` 统一 32 px 按钮高度，`action_row`/`action_row_end` 8 px 间距横向组；`excerpt`/`info_tip`/`notice_with_detail`/`notice_auto`、短摘要 `alert_error` + selectable `详情` 弹出层；各页长解释/诊断/原始错误移入 tooltip/折叠面板/弹出层，图标按钮补 `aria_label`；`util::has_timestamp` 隐藏零时间戳，MTU 移除重复刷新按钮 | Implemented（单元测试 + 104 张隔离截图） | `compact_action_tokens_and_detail_helpers`、`ui_buttons_stay_default_height_with_accessible_icon_labels` 通过；1280×820 与 940×620 全矩阵目视确认按钮横向分组不退化单按钮逐行、页面无长段原始错误/环境变量提示；危险确认对话框文案保持完整 |
| 第三轮核对打磨 | 概览/健康/外观/13 页文案精简、WFP 行内合并与无嵌套预览 | `pages.rs` 引擎仅一句短状态 + `详情`、状态说明折叠、调度草稿说明 `info_tip`；`pages_tools.rs` WFP 修复并入 TUN 预检分组底部行（短标签 + 管理员提示 + `info_tip` + 克制危险按钮），NAT 防火墙短提示 + `info_tip`；`design.rs` `appearance_preview_card` 改为单层控件/状态/色板样本条并删嵌套画布/常量，长预览说明/字体/圆角参数收进 `info_tip`/`预览详情`；`pages_prefs.rs` 移除长分组副标题，壁纸占位长句/`SHA-256`/路径与 DWM 原始诊断折叠或 tooltip 化 | Implemented（单元测试 + 104 张隔离截图 + 资源测量） | 新增 `appearance_preview_is_single_layer_with_collapsed_details`（UI 测试 71 通过），确认无 `Engine & connections` 嵌套卡片/嵌套背景画布/旧预览常量；104 张截图原位重跑 `DONE total=104 failed=0` 并抽查概览/健康/外观在 1280×820 与 940×620 生效；默认/壁纸资源测量各 3 次退出码 0、无残留、空闲 CPU 中位数 0 s，最终 UI 10,061,312 bytes / SHA-256 `79090d68…` |
| 兼容性与安全边界 | 13 页/写队列/托盘/主题/语言/无障碍/安全约束 | 仅改 `appearance.rs`/`design.rs`/`main.rs`/`pages.rs`/`pages_tools.rs`/`pages_prefs.rs`/`util.rs` 及文档；CPUI `=0.4.0` 与 `ui/Cargo.lock` 未变；无新依赖、无 Go/engine/安装器/旧前端改动；未使用 CPUI 字体族 API | Implemented（回归测试） | 保留 13 页全部功能、94 IPC 方法/11 事件主题、写队列、事件刷新、托盘/单实例/`--silent`、键盘焦点/无障碍标签与 `LINKPILOT_UI_PAGE`/`DARK`/`LANG`；未执行真实引擎/网络/安装/服务/更新/RDP 变更 |
| 第四轮概览等宽两列布局 | 概览 2×2/单列响应式布局与半宽精简 | `design.rs` 新增纯布局辅助 `overview_columns`（900 px 内容宽断点）、`overview_adapter_slider_width`、测试用 `overview_page_content_width` 及令牌；`pages.rs` `page_overview` 用 `ui.available_width()` + `ui.grid_cols(columns).w_fill().gap(12).items_stretch()` 与四个 `h_fill` 子分组实现 `引擎`/`调度与网卡` 一行、`托盘与关闭行为`/`运行环境` 一行的严格等宽等高 2×2（1280×820），940×620 按同序单列堆叠；引擎短警告 `引擎暂不可用。` + `详情`、核心状态移标题右侧、启动模式 160 px + 启停紧凑横向组、调度下拉 200 px、网卡滑块 112/180 px 自适应、权重值 28 px；`util.rs` 新增 `kv_compact`（96 px 标签）用于托盘/运行环境，既有 `kv` 不变 | Implemented（单元测试 + 104 张隔离截图 + 资源测量） | 新增 `overview_breakpoint_uses_two_columns_at_1280_and_stacks_at_940`（UI 测试 72 通过）验证 1280/940 内容宽 1021/681 px 的 2/1 列决策、滑块宽度、无固定宽+右侧填充与四面板源码顺序；104 张截图原位重跑 `DONE total=104 failed=0`，目视及像素测量确认 1280×820 两列严格 50/50、上下行等高（白底区域 y=240–471 与 486–719），940×620 单列同序无横向挤压；默认/壁纸资源测量各 3 次退出码 0、无残留、空闲 CPU 中位数 0 s，最终 UI 10,078,720 bytes / SHA-256 `99f1b8ab…` |

补充说明：

- 详细设计、逐页改动、资源对照表、截图位置、追加打磨（含第三轮核对：精简文案、无嵌套预览条、WFP 行内合并；第四轮：概览等宽 2×2/单列响应式布局）与剩余差距见 [`docs/cpui-phase5.md`](../cpui-phase5.md)。
- 安全约束：本轮仅使用隔离临时目录、无引擎副本、只读快照、普通窗口 `WM_CLOSE` 与 `PrintWindow` 截图；未执行真实引擎/TUN/WFP/防火墙/路由/网卡/DNS/系统代理/网络服务/RDP 变更，未运行安装器/卸载器/真实服务注册或真实更新下载安装。
- 已知差距：DWM Mica/Acrylic/Mica Alt 与真实壁纸合成最终观感、多 DPI/中文输入法/托盘/高对比度读屏交互、真实引擎数据填充页面与长时运行剖面仍待本地桌面/隔离实机人工验收；未在 GitHub Actions 实际运行；本轮未改 Go 源码，未重跑 Go 全量测试。

## CPUI MCP-only 补充说明

> 本节记录 CPUI 与 `desktop/internal/headless` 的 MCP-only 变更：移除内置 AI 助手/聊天/模型提供商/历史与 `ai.*` 方法，仅保留本机 MCP 服务与写入审批队列。不修改上方各阶段历史表格，实际迁移范围与验证结果以本节及 `docs/mcp-only.md` 为准。

| 范围 | 变更 | 主要实现 | 当前状态 | 验收方式 |
| --- | --- | --- | --- | --- |
| CPUI 页面导航 | AI 助手页改为 MCP 服务页；仍为 13 页；侧边栏简写 `MCP 服务` / `MCP` | `ui/crates/linkpilot-ui/src/util.rs` `Page::Mcp`、`nav_label`、`LINKPILOT_UI_PAGE=mcp` 与旧别名 `ai`/`assistant`；`main.rs` 侧边栏/title bar 使用 `nav_label`；`design.rs` `page_group` 归类 | Implemented | `page_keys_round_trip`、源码扫描测试与隔离截图 |
| MCP 页面 | 服务状态/只读徽标/URL/令牌/连接配置复制/端口+只读+启用停用紧凑表单；待审批写入列表、空态、加载/错误通知、详情折叠、允许/拒绝按钮 | `pages_tools.rs` `page_mcp`；`util.rs` `summarize_mcp_arguments`（≤96 字符）、`format_mcp_timestamp`；`main.rs` MCP 状态与操作分发 | Implemented | MCP 参数摘要/时间辅助测试、端口校验测试、MCP 状态表单测试、源码扫描禁止旧 AI 字符串；MCP 页面 1280×820/940×620 浅色中文与深色英文截图 |
| 设置页与旧 AI 开关 | 移除 CPUI 设置页 AI 功能开关与 `ai_enabled` 草稿字段 | `pages_prefs.rs` 移除开关与提交字段；`main.rs` 草稿/差异/复制字段移除；`ui/README.md` 更新 | Implemented | 设置校验/差异/合并单测与设置页截图 |
| 无头后端 MCP-only | 移除 `ai.*` 处理器与允许方法；新增 `mcp.status/enable/disable/pending/decide`；`AIService.MCPPending()` 与仅 MCP 来源审批元数据/稳定排序非空列表；旧 `ai_enabled=false` 不阻止 MCP；沿用现有 MCP 服务边界 | `desktop/internal/services/ai_service.go`、`ai_lifecycle.go`、`ai_mcp.go`；`desktop/internal/headless/handlers.go`、`server.go`；Go 单测更新 | Implemented | `gofmt`、`go vet ./internal/services ./internal/headless`、`go test ./internal/services ./internal/headless`；隔离临时目录/回环验证 |
| Rust IPC / mock | 移除 `ai.*` 类型与方法；新增 MCP 类型与方法；`MCPPendingSnapshot` 兼容裸数组/包装对象/`null` | `linkpilot-ipc/src/{types.rs,client.rs,lib.rs}`、`bin/linkpilot-mock-backend.rs`、集成测试；`linkpilot-ui/src/models.rs` | Implemented | IPC 单测/集成测试与 UI 模型解码测试 |
| 历史 Wails 范围 | 旧 Wails 前端、`desktop/main.go` 与遗留 `AIService` 聊天/提供方代码保持不变 | 仅 `docs/AI_ASSISTANT.md`、`docs/AI_FEATURE_SWITCH.md` 顶部加旧版说明链接至 `docs/mcp-only.md` | 未改动 | 文件对比与文档说明 |
| 安全边界 | 不执行真实 TUN/路由/网卡/DNS/代理/WFP/RDP/服务/关机注销操作；仅临时目录、mock/fake、回环测试 | 测试与截图均使用隔离目录/无引擎路径 | Implemented | 本说明与 `docs/cpui-parity-audit.md` 记录 |

## 指定域名走指定 DNS（后端与 IPC）补充说明

> 本节记录“指定域名走指定 DNS”后端与 IPC 变更：`AppSettings.dns_domain_rules` 的模型/兼容性、TUN/DNS 配置生成、规则集 manifests 指纹与重启提示。不修改上方历史矩阵状态；CPUI 设置页 UI 编辑/校验/截图集成按边界排除，仍为待办。

| 范围 | 变更 | 主要实现 | 当前状态 | 验收方式 |
| --- | --- | --- | --- | --- |
| 设置模型与兼容 | 新增 `dns_domain_rules`（`domain`/`server`，无 `enabled`）；默认空数组；旧配置缺字段为空；部分更新/旧全量写入保留/显式清空；迁移/回滚/归一化/校验；`cloneSettings` | `desktop/internal/services/settings.go`、`dns_domain_rules.go` | Implemented | Go 设置兼容/读写/非法规则拒绝/排序去重测试；headless snapshot/update 往返测试 |
| 域名与服务器校验 | 小写/去空白与点/IDNA；普通域名匹配自身+子域、`*.`/`.` 仅子域、`.cn`/`cn` 后缀；同域后者覆盖保留首槽；标签数降序、普通优先后缀、稳定排序；IP/UDP/TCP/TLS/HTTPS-IP 服务器，`https://` 支持域名 DoH（小写、标签校验、拒绝纯数字伪 IP）；拒绝非 https 域名上游/非法地址/端口等；64 条/253/63/512 限制 | `dns_domain_rules.go` | Implemented | `dns_domain_rules_test.go` 归一化/校验/去重/排序/指纹/绑定与排除测试；域名 DoH 引导与配置集成测试 |
| TUN/DNS 生成 | 每个唯一服务器稳定 `dns-rule-N`（复用 adapter 绑定/egress/路由排除）；规则顺序 FakeIP（始终 `protocol:["dns"]`）→ 域名规则 → pool；Redir-Host 返回真实指定解析且无 FakeIP；FakeIP 拦截仍 FakeIP、resolve 省略固定 server 按规则解析；pool/单 upstream 与 off/system 保持原行为 | `tun_config.go`、`dns_domain_rules.go` | Implemented | 48 组模式/策略/池/规则矩阵 bundled `sing-box check`；4 组回环 mock Redir-Host/FakeIP 行为测试 |
| manifest 与重启提示 | manifest 记录规范化规则 SHA-256 指纹；规则变更报 `dns_domain_rules_changed`（优先于 `enable_fakeip`）；等价规则不误报；headless 路由变化键含 DNS 模式与域名规则 | `singbox_rules.go`、`routing.go`、`engine.go`、`desktop/internal/headless/events.go` | Implemented | `dns_domain_rules_restart_test.go`、路由快照重启测试、headless `routing.changed` 测试 |
| Rust IPC / mock | 新增 `DnsDomainRule` 与 `AppSettings.dns_domain_rules`（缺失/`null` 默认空）；mock backend 默认/保留该字段；旧快照往返测试 | `ui/crates/linkpilot-ipc/src/{types.rs,lib.rs}`、`bin/linkpilot-mock-backend.rs`、`tests/client.rs` | Implemented（IPC 层） | `cargo fmt --all -- --check`、`cargo clippy -p linkpilot-ipc --all-targets --locked --offline -- -D warnings`、`cargo test -p linkpilot-ipc --locked --offline` |
| CPUI 设置页 UI | 域名规则列表/输入校验/草稿/保存/截图矩阵 | `ui/crates/linkpilot-ui/**` 未修改 | Pending（任务边界排除） | 待 UI 集成后补 UI 单测与隔离截图/资源测量 |
| 安全边界与文档 | 不执行真实 TUN/路由/网卡/DNS/WFP/服务/RDP 操作；仅临时目录、mock、回环与 bundled `sing-box check`；CPUI 仍 `=0.4.0`，无新依赖 | `docs/domain-specific-dns.md`、`docs/README.md`、`ui/README.md`、本矩阵 | Implemented（文档/离线验证） | 真实 TUN 下域名解析与分流待本地桌面/隔离实机人工验收 |

## CPUI DNS 增强与规则/规则集命中统计补充说明

> 本节记录 DNS 页面增强（自定义 Hosts、缓存查看/单条删除、历史筛选与 JSON/CSV 导出）以及连接页规则/规则集命中统计。不修改上方历史矩阵状态；所有运行验证仅使用隔离代理 profile，不触碰真实主机网络。

| 范围 | 变更 | 主要实现 | 当前状态 | 验收方式 |
| --- | --- | --- | --- | --- |
| DNS 自定义 Hosts / 重写 | 精确/通配子域模式 → 多 IPv4/IPv6 目标，规范化/去重/优先级（精确先于通配、通配长后缀优先、同长保持添加顺序）；命中单条最具体规则，按 A/AAAA 过滤，缺失允许族返回 NODATA，不缓存、不回退上游；旧 `dns_hosts` 迁移/投影兼容；非 `system` 策略生效，严格地址族拦截先于重写，`system` 绕过；TUN 配置先于 FakeIP catch-all，清单指纹与 `dns_rewrites_changed` 重启提示 | `engine/internal/dns/{rewrites.go,resolver.go,history.go}`、`engine/internal/proxy/dns_test_resolve.go`、`desktop/internal/services/{dns_rewrites.go,tun_dns_rewrites.go,settings.go,tun_config.go,singbox_rules.go}`、`desktop/internal/headless/events.go`、`pages_prefs/dns.rs`、`linkpilot-ipc` 类型 | Implemented（真实 TUN 未实机） | Go 重写匹配/优先级/NODATA/设置迁移/TUN 配置/重启/headless 测试；Rust 校验/投影/格式化/页面源码单测；隔离代理最小运行验证；真实 TUN/FakeIP/系统 DNS 未在本机验证 |
| DNS 缓存查看与单条删除 | `dns.cacheEntries`/`dns.deleteCacheEntry` 紧凑对话框，空/搜索/错误态与清空全部行为并存；缓存项 ID 为键字段 SHA-256 前 16 字节十六进制，过期项先清理，默认 500/最大 1000 | engine cache snapshot/delete、`dns_cache_entries.go`、headless handlers、`linkpilot-ipc` client/mock、`pages_prefs/dns.rs` | Wired | Go 缓存快照/删除/过期与校验测试；IPC mock/类型与 UI 状态单测 |
| DNS 历史筛选与导出 | 域名子串/类型（All/A/AAAA/Other）/成功/缓存命中筛选；筛选或全部记录导出 JSON/CSV，时间戳文件名、绝对路径校验、上限 300，双语成功/失败提示 | `dns_export.go`、`dns.cacheEntries` 等 headless RPC、`linkpilot-ipc` 类型/校验、`pages_prefs/dns.rs` | Wired | Go 导出格式/上限/路径安全测试；IPC 客户端 mock 往返与校验；UI 筛选/导出/错误态单测 |
| 规则/规则集溯源 | 复用 `routing.testMatch` 的已保存规则/规则集/例外/DNS carve-out/优先级语义；活动连接与关闭连接携带 `rule_attribution`（手动规则序号/说明、规则集名称/命中条目、默认出站）；无结构化归属的旧数据保留既有 `matched_rule`/`matched_by` 回退 | `desktop/internal/services/traffic_rules.go`、`routing_test_match.go`、`traffic_stats.go`、`connections.go`、`engine.go`；`linkpilot-ipc/src/types.rs` | Wired | Go 服务测试覆盖 carve-out/直连/排除/不可用规则集/默认出站/HTTP+SOCKS 连接/关闭历史/重新归属/按日重置/停止后保留今日；headless `engine.trafficStats` 断言 `rule_stats` |
| 规则命中统计 UI | 统计视图新增“规则命中”表：每个启用手动规则、禁用规则、启用/禁用/不可用规则集和默认出站均列出，含会话/今日命中次数与上/下行/总流量，可按命中或流量排序；显式显示未命中/已禁用/不可用（及原因），名称与路由/规则集页一致；活动/关闭连接行显示归属 | `pages_parity/connections_stats.rs`、`connections_rows.rs`、`app/state.rs`、`models.rs`、`pages_parity/tests.rs` | Wired | Rust UI 标签/范围/状态/排序/归属回退单测与源码扫描；`cargo fmt`/`clippy`/UI 测试；真实 TUN 归属与长时间运行未实机验证 |
| 安全边界 | 不执行真实 TUN/路由/网卡/DNS/系统代理/WFP/服务/RDP 操作；隔离代理 profile 仅用于只读/新功能最小验证 | 测试使用临时目录、mock、隔离 profile | Implemented（离线+隔离代理） | 真实 TUN 归因与 Hosts/TUN DNS 行为待本地桌面/隔离机人工验收 |

## 域名级地址族策略（Feature 9）补充说明

> 本节记录域名规则 `address_family` 策略（`auto`/`ipv4`/`ipv6`/`prefer_ipv4`/`prefer_ipv6`）在引擎、桌面服务、TUN 配置、IPC 与 CPUI 的联动。不修改上方历史矩阵状态；仅执行定向离线/代理运行验证，真实 TUN/系统 DNS 未实机验证。

| 范围 | 变更 | 主要实现 | 当前状态 | 验收方式 |
| --- | --- | --- | --- | --- |
| 设置与校验 | 规则新增 `address_family`，缺失/空/`auto` 归一化为显式 `auto`，未知值拒绝；非 `auto` 允许空白 `server` 表示使用全局上游，`auto`+空服务器拒绝；同域后者同时覆盖 server 与 address_family 并保留首槽；最具体优先与稳定排序不变；指纹与规范化比较包含地址族 | `engine/internal/dns/domain_rules.go`、`desktop/internal/services/dns_domain_rules.go`、`ui/crates/linkpilot-ui/src/pages_prefs/validation.rs`、`ui/crates/linkpilot-ipc/src/types.rs` | Implemented | Go 域名/地址族/空白上游/去重/排序/指纹测试；Rust 校验/归一化/脏字段/复制测试；IPC 缺省/往返测试 |
| Engine Resolver 与记录 | 严格 `ipv4`/`ipv6` 在 Hosts、缓存、inflight、上游之前拦截另一族，返回成功空结果（`success=true`、空地址、`transport="rule"`、`provider="Domain rule"`、`matched_rule`、`address_family`、`blocked=true`）并写入解析记录，不缓存、不误归因；Hosts 不能绕过严格拦截；记录与 `dns.testResolve` 增加 `matched_rule`/`address_family`/`blocked` | `engine/internal/dns/{resolver.go,domain_rules.go,history.go}`、`engine/internal/proxy/{dns_test_resolve.go,server.go}`、`engine/internal/api/v1/types.go`、`desktop/internal/services/{dns_records.go,dns_test_resolve.go,engine.go}`、`ui/crates/linkpilot-ipc/src/types.rs` | Implemented | `domain_family_test.go`、`dns_family_test.go` 覆盖拦截优先级、成功空结果、记录/缓存/Hosts 隔离、empty-type 回退与 wire 字段 |
| 引擎内部拨号 | `auto` 保持并发双栈竞速；严格族强制单族；`prefer_*` 顺序尝试首选族并在不可用/空/失败时回退，取消落败查询，遵守网卡能力、健康、显式路由与 NAT64 | `engine/internal/proxy/{dual_stack.go,server.go}` | Implemented | `dns_family_test.go` 覆盖首选顺序、失败回退、健康冷却跳过、取消、NAT64 与适配器能力 |
| TUN/DNS 配置 | 严格规则生成先匹配的 `query_type` 拦截并按最具体优先排除更具体允许规则；启用引擎监听时转发 `dns-local` 以记录拦截，否则返回空 NOERROR；FakeIP `resolve` 映射 `ipv4_only`/`ipv6_only`/`prefer_*` 并按网卡能力回退；空白上游纯策略规则不分配 `dns-rule-N` | `desktop/internal/services/{tun_config.go,tun_dns_family.go}` | Wired（真实 TUN 未实机） | `tun_dns_family_test.go`、`tun_dns_family_config_windows_test.go` 与既有 sing-box check 配置测试；真实 TUN/系统 DNS 未实机 |
| CPUI/协议/文档 | 每条规则紧凑地址族选择器（添加默认/重置 `auto`）、工具提示说明内部连接与系统/浏览器不保证；记录与 `dns.testResolve` 展示匹配规则/地址族/已拦截；`protocol/v1` README 与 fixtures 更新 `matched_rule`/`address_family`/`blocked` 及空白上游/拦截语义；功能文档与限制同步 | `ui/crates/linkpilot-ui/src/{pages_prefs/dns.rs,pages_prefs/validation.rs,pages_prefs/tests.rs,util/dns.rs,app/*}`、`protocol/v1/{README.md,fixtures/messages.json}`、`docs/{domain-specific-dns.md,cpui-dns-features.md}` | Implemented（真实 TUN 未实机） | `cargo fmt`/`clippy`/UI 单测、IPC 测试、Go contract fixture 解码测试与定向 Go 测试；隔离代理最小运行验证 |

## CPUI 后台刷新节流补充说明

> 本节记录窗口在后台、未聚焦、最小化或隐藏时的 UI 刷新与动画节流。不修改上方历史矩阵状态；运行验证仅使用隔离代理 profile，不触碰真实主机网络。

| 范围 | 变更 | 主要实现 | 当前状态 | 验收方式 |
| --- | --- | --- | --- | --- |
| 窗口活动状态与节流策略 | 单一状态机依据可见、最小化和焦点派生 Active / Unfocused / Paused；非 Active 禁用动画并延迟背景刷新；失去焦点只降低频率，恢复 Active 或离开 Paused 时要求一次刷新；无持久化新设置 | `app/throttle.rs`、`app/runtime.rs`、`app/controls.rs`、`app/shell.rs`、`test_sources.rs` | Wired | Rust 纯策略/状态转移/恢复刷新单测；隔离 profile 前后台最小运行确认 |
| 轮询与事件刷新 | Active 保持原节奏（Overview 1 s、连接 1.5 s、DNS 解析记录 1.5 s）；Unfocused 均匀 4× 降频（4 s/6 s/6 s）；Paused 停止非必要定时轮询；`logs.changed` 等事件驱动后台刷新在节流期间暂存，恢复后立即补刷一次；后端重置不丢弃窗口活动状态 | `app/throttle.rs`、`app/runtime.rs`、`app/connections.rs`、`app/messages.rs`、`app/config.rs` | Wired | `window_activity_scales_background_cadence_and_animation_policy`、`window_observation_prioritizes_hidden_or_minimized`、`background_throttle_transitions_refresh_only_when_activity_returns`、`ui_throttle_defers_logs_and_forces_recovery_refresh` |
| 动画与重绘 | 加载指示器动画门控：仅 Active 使用动画 spinner，其余使用静态 spinner 且保留 `ProgressIndicator` 可访问角色和 tooltip；外观/主题过渡动画时长归零并切换主题键避免后台无意义重绘；引擎、后端、代理与托盘功能不受影响 | `design/components.rs`、`app/controls.rs`、`pages/**`、`pages_parity/**`、`pages_prefs/**`、`pages_tools/**` | Wired | UI 单测与源码扫描；隔离运行确认后台 CPU/刷新降低、托盘与关闭到托盘语义不变 |
| 安全与兼容 | 无新依赖，`ui/Cargo.lock` 未变；不修改引擎/系统网络行为；不执行真实 TUN/路由/网卡/DNS/系统代理/WFP/服务/RDP 操作 | `ui/Cargo.lock` 未变；隔离代理 profile | Implemented（离线+隔离代理） | `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --offline --locked -- -D warnings`、`cargo test -p linkpilot-ui --offline --locked`（150 项）；真实 TUN/多 DPI 未实机验证 |
