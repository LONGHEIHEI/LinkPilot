package services

import (
	"context"
	"errors"
	"fmt"
	"net"
	"os"
	"path/filepath"
	"regexp"
	"runtime"
	"strings"
	"time"
)

const (
	NetworkScopeAll          = "all"
	NetworkScopeLocal        = "local"
	NetworkScopeConnectivity = "connectivity"

	NetworkCheckEngineRuntime  = "engine.runtime"
	NetworkCheckTunOwnership   = "tun.ownership"
	NetworkCheckProxyOwnership = "system_proxy.ownership"
	NetworkCheckLocalDoH       = "dns.local_doh"
	NetworkCheckLoopback       = "connectivity.loopback"
	NetworkCheckSystem         = "connectivity.system"

	NetworkStatusOK      = "ok"
	NetworkStatusWarn    = "warn"
	NetworkStatusError   = "error"
	NetworkStatusSkipped = "skipped"

	NetworkActionTunCleanup   = "tun.cleanup_stale"
	NetworkActionProxyRestore = "system_proxy.restore"
)

const (
	networkDiagnosisTimeout = 25 * time.Second
	networkRuntimeTimeout   = 4 * time.Second
	networkTunTimeout       = 18 * time.Second
	networkProxyTimeout     = 5 * time.Second
	networkLoopbackTimeout  = 6 * time.Second
	networkSystemTimeout    = 5 * time.Second
)

// networkRepairAllowlist is the only set of repair actions the backend accepts,
// in the fixed order they are planned and executed.
var networkRepairAllowlist = []string{
	NetworkActionTunCleanup,
	NetworkActionProxyRestore,
}

// NetworkCheck is one read-only diagnostic result. Details are already redacted
// and contain no settings, tokens, DoH URLs, or proxy endpoints.
type NetworkCheck struct {
	ID           string         `json:"id"`
	Category     string         `json:"category"`
	Status       string         `json:"status"`
	Title        string         `json:"title"`
	TitleEN      string         `json:"title_en"`
	Summary      string         `json:"summary"`
	SummaryEN    string         `json:"summary_en"`
	Details      []string       `json:"details"`
	DetailsEN    []string       `json:"details_en"`
	Repairable   bool           `json:"repairable"`
	RepairAction string         `json:"repair_action,omitempty"`
	Info         map[string]any `json:"info,omitempty"`
	DurationMS   int64          `json:"duration_ms"`
}

// NetworkDiagnosis is the bounded, degraded-per-check result of
// network.diagnose.
type NetworkDiagnosis struct {
	Overall          string         `json:"overall"`
	GeneratedAt      string         `json:"generated_at"`
	DurationMS       int64          `json:"duration_ms"`
	Scope            string         `json:"scope"`
	Platform         string         `json:"platform"`
	Checks           []NetworkCheck `json:"checks"`
	Repairable       bool           `json:"repairable"`
	AvailableRepairs []string       `json:"available_repairs"`
}

type networkCheckDeps struct {
	Now            func() time.Time
	Platform       string
	Runtime        func(context.Context) NetworkRuntimeInspection
	InspectTun     func(context.Context) (TunInspectSnapshot, error)
	RecoverTun     func(context.Context) (TunInspectSnapshot, error)
	InspectProxy   func() (SystemProxyInspection, error)
	RestoreProxy   func(context.Context) error
	ProbeTCP       func(context.Context, string) error
	ProbeSystem    func(context.Context) error
	Settings       func() AppSettings
	LocalDoHStatus func() *LocalDoHStatus
	AuditPath      string
	Redact         func(string) string
}

// NetworkCheckService implements read-only network diagnostics and the
// conservative, allowlisted repair planner. All dependencies are injectable so
// tests never touch real adapters, routes, proxy settings, or registry values.
type NetworkCheckService struct {
	deps networkCheckDeps
}

func NewNetworkCheckService(engine *EngineService, settings *SettingsService) *NetworkCheckService {
	settingsSnapshot := func() AppSettings {
		if settings != nil {
			return settings.Get()
		}
		if engine != nil && engine.settings != nil {
			return engine.settings.Get()
		}
		return DefaultSettings()
	}
	dataDir := settingsDirectory()
	if settings != nil && strings.TrimSpace(settings.path) != "" {
		dataDir = filepath.Dir(settings.path)
	} else if engine != nil && engine.settings != nil && strings.TrimSpace(engine.settings.path) != "" {
		dataDir = filepath.Dir(engine.settings.path)
	}
	deps := networkCheckDeps{
		Now:      time.Now,
		Platform: runtime.GOOS,
		Runtime: func(ctx context.Context) NetworkRuntimeInspection {
			if engine == nil {
				return NetworkRuntimeInspection{Phase: "stopped"}
			}
			return engine.InspectNetworkRuntime(ctx)
		},
		InspectTun: func(ctx context.Context) (TunInspectSnapshot, error) {
			if engine == nil {
				return TunInspectSnapshot{}, errors.New("引擎服务未初始化")
			}
			return engine.InspectNetworkTun(ctx)
		},
		RecoverTun: func(ctx context.Context) (TunInspectSnapshot, error) {
			if engine == nil {
				return TunInspectSnapshot{}, errors.New("引擎服务未初始化")
			}
			return engine.RecoverNetworkTun(ctx)
		},
		InspectProxy: inspectSystemProxy,
		RestoreProxy: func(ctx context.Context) error {
			if engine == nil {
				return errors.New("引擎服务未初始化")
			}
			return engine.RestoreSystemProxyForNetworkRepair(ctx)
		},
		ProbeTCP: probeTCPPort,
		Settings: settingsSnapshot,
		LocalDoHStatus: func() *LocalDoHStatus {
			if engine == nil {
				return nil
			}
			return engine.localDoHStatus()
		},
		AuditPath: filepath.Join(dataDir, "network-repair-audit.jsonl"),
		Redact:    redactNetworkText,
	}
	if target := strings.TrimSpace(os.Getenv("LINKPILOT_NETWORK_PROBE_TARGET")); target != "" {
		if _, _, err := net.SplitHostPort(target); err == nil {
			deps.ProbeSystem = func(ctx context.Context) error {
				return probeTCPPort(ctx, target)
			}
		}
	}
	return &NetworkCheckService{deps: deps}
}

func probeTCPPort(ctx context.Context, address string) error {
	dialer := net.Dialer{}
	conn, err := dialer.DialContext(ctx, "tcp", address)
	if err != nil {
		return err
	}
	_ = conn.Close()
	return nil
}

func normalizeNetworkScope(scope string) (string, error) {
	trimmed := strings.ToLower(strings.TrimSpace(scope))
	switch trimmed {
	case "", NetworkScopeAll:
		return NetworkScopeAll, nil
	case NetworkScopeLocal:
		return NetworkScopeLocal, nil
	case NetworkScopeConnectivity:
		return NetworkScopeConnectivity, nil
	default:
		return "", fmt.Errorf("不支持的诊断范围：%s", scope)
	}
}

// Diagnose runs each requested check with its own timeout. A failing probe
// degrades only that check; the total duration stays bounded.
func (s *NetworkCheckService) Diagnose(ctx context.Context, scope string) (NetworkDiagnosis, error) {
	normalized, err := normalizeNetworkScope(scope)
	if err != nil {
		return NetworkDiagnosis{}, err
	}
	if s == nil {
		return NetworkDiagnosis{}, errors.New("网络自检服务未初始化")
	}
	if err := ctx.Err(); err != nil {
		return NetworkDiagnosis{}, err
	}
	started := s.now()
	diagnosisCtx, cancel := context.WithTimeout(ctx, networkDiagnosisTimeout)
	defer cancel()

	runtimeInspection := s.inspectRuntime(diagnosisCtx)
	settings := s.deps.Settings()
	localDoH := s.currentLocalDoHStatus()
	state := networkDiagnosisState{
		settings: settings,
		runtime:  runtimeInspection,
		localDoH: localDoH,
		inactive: networkEngineClearlyInactive(runtimeInspection),
	}

	checks := make([]NetworkCheck, 0, 6)
	if normalized == NetworkScopeAll || normalized == NetworkScopeLocal {
		checks = append(checks,
			s.checkRuntime(diagnosisCtx, state),
			s.checkTun(diagnosisCtx, state),
			s.checkSystemProxy(diagnosisCtx, state),
			s.checkLocalDoH(diagnosisCtx, state),
		)
	}
	if normalized == NetworkScopeAll || normalized == NetworkScopeConnectivity {
		checks = append(checks, s.checkLoopback(diagnosisCtx, state))
		if s.deps.ProbeSystem != nil {
			checks = append(checks, s.checkSystemConnectivity(diagnosisCtx))
		}
	}

	diagnosis := NetworkDiagnosis{
		Overall:          NetworkStatusOK,
		GeneratedAt:      s.now().UTC().Format(time.RFC3339),
		DurationMS:       s.now().Sub(started).Milliseconds(),
		Scope:            normalized,
		Platform:         s.deps.Platform,
		Checks:           checks,
		AvailableRepairs: []string{},
	}
	for _, check := range checks {
		switch check.Status {
		case NetworkStatusError:
			diagnosis.Overall = NetworkStatusError
		case NetworkStatusWarn:
			if diagnosis.Overall != NetworkStatusError {
				diagnosis.Overall = NetworkStatusWarn
			}
		}
		if check.Repairable && check.RepairAction != "" && !containsString(diagnosis.AvailableRepairs, check.RepairAction) {
			diagnosis.AvailableRepairs = append(diagnosis.AvailableRepairs, check.RepairAction)
			diagnosis.Repairable = true
		}
	}
	diagnosis.AvailableRepairs = orderNetworkActions(diagnosis.AvailableRepairs)
	return diagnosis, nil
}

type networkDiagnosisState struct {
	settings AppSettings
	runtime  NetworkRuntimeInspection
	localDoH *LocalDoHStatus
	inactive bool
}

func (s *NetworkCheckService) now() time.Time {
	if s != nil && s.deps.Now != nil {
		return s.deps.Now()
	}
	return time.Now()
}

func (s *NetworkCheckService) redact(text string) string {
	if s != nil && s.deps.Redact != nil {
		return s.deps.Redact(text)
	}
	return redactNetworkText(text)
}

func (s *NetworkCheckService) inspectRuntime(ctx context.Context) NetworkRuntimeInspection {
	if s == nil || s.deps.Runtime == nil {
		return NetworkRuntimeInspection{Phase: "stopped"}
	}
	checkCtx, cancel := context.WithTimeout(ctx, networkRuntimeTimeout)
	defer cancel()
	result := s.deps.Runtime(checkCtx)
	if result.Phase == "" {
		result.Phase = "unknown"
	}
	if result.Error != "" {
		result.Error = s.redact(result.Error)
	}
	if result.Reason != "" {
		result.Reason = s.redact(result.Reason)
	}
	return result
}

func (s *NetworkCheckService) currentLocalDoHStatus() *LocalDoHStatus {
	if s == nil || s.deps.LocalDoHStatus == nil {
		return nil
	}
	status := s.deps.LocalDoHStatus()
	if status == nil {
		return nil
	}
	copy := *status
	copy.URL = ""
	copy.CACertPath = ""
	if copy.Error != "" {
		copy.Error = s.redact(copy.Error)
	}
	return &copy
}

func networkEngineClearlyInactive(runtime NetworkRuntimeInspection) bool {
	if runtime.Transitioning || runtime.Error != "" || runtime.ProxyRunning {
		return false
	}
	return runtime.Phase == "stopped" || runtime.Phase == "failed"
}

func networkEngineRunning(runtime NetworkRuntimeInspection) bool {
	if runtime.Transitioning || runtime.Error != "" {
		return false
	}
	return runtime.Phase == "running" || runtime.Phase == "degraded"
}

func (s *NetworkCheckService) baseCheck(
	id string,
	category string,
	title string,
	titleEN string,
) NetworkCheck {
	return NetworkCheck{
		ID:        id,
		Category:  category,
		Status:    NetworkStatusOK,
		Title:     title,
		TitleEN:   titleEN,
		Details:   []string{},
		DetailsEN: []string{},
	}
}

func (s *NetworkCheckService) checkRuntime(ctx context.Context, state networkDiagnosisState) NetworkCheck {
	started := s.now()
	check := s.baseCheck(NetworkCheckEngineRuntime, "runtime", "引擎运行状态", "Engine runtime")
	inspection := state.runtime
	check.Info = map[string]any{
		"phase":           inspection.Phase,
		"connected":       inspection.Connected,
		"elevated":        inspection.Elevated,
		"transitioning":   inspection.Transitioning,
		"proxy_running":   inspection.ProxyRunning,
		"engine_inactive": state.inactive,
	}
	switch {
	case inspection.Error != "":
		check.Status = NetworkStatusError
		check.Summary = "无法读取引擎运行状态"
		check.SummaryEN = "Could not read engine runtime state"
		check.Details = append(check.Details, s.redact(inspection.Error))
		check.DetailsEN = append(check.DetailsEN, s.redact(inspection.Error))
	case inspection.Transitioning:
		check.Status = NetworkStatusWarn
		check.Summary = "引擎正在切换生命周期状态"
		check.SummaryEN = "Engine is transitioning between lifecycle states"
		check.Details = append(check.Details, "当前阶段："+inspection.Transition)
		check.DetailsEN = append(check.DetailsEN, "Transition phase: "+inspection.Transition)
	case inspection.Phase == "running":
		check.Summary = "引擎正在运行"
		check.SummaryEN = "Engine is running"
		if inspection.ProxyRunning {
			check.Details = append(check.Details, "本地代理服务正在监听")
			check.DetailsEN = append(check.DetailsEN, "Local proxy listeners are running")
		}
	case inspection.Phase == "degraded":
		check.Status = NetworkStatusWarn
		check.Summary = "引擎以降级状态运行"
		check.SummaryEN = "Engine is running in degraded mode"
	case inspection.Phase == "failed":
		check.Status = NetworkStatusWarn
		check.Summary = "引擎处于失败状态"
		check.SummaryEN = "Engine is in a failed state"
	case inspection.Phase == "stopped":
		check.Summary = "引擎未运行"
		check.SummaryEN = "Engine is not running"
	default:
		check.Status = NetworkStatusWarn
		check.Summary = "引擎状态未知"
		check.SummaryEN = "Engine state is unknown"
		check.Details = append(check.Details, "状态："+inspection.Phase)
		check.DetailsEN = append(check.DetailsEN, "State: "+inspection.Phase)
	}
	if inspection.Reason != "" && len(check.Details) < 4 {
		check.Details = append(check.Details, "原因："+inspection.Reason)
		check.DetailsEN = append(check.DetailsEN, "Reason: "+inspection.Reason)
	}
	if inspection.Connected {
		elevated := "否"
		elevatedEN := "no"
		if inspection.Elevated {
			elevated = "是"
			elevatedEN = "yes"
		}
		check.Details = append(check.Details, "已连接聚合核心，管理员权限："+elevated)
		check.DetailsEN = append(check.DetailsEN, "Core connected, elevated: "+elevatedEN)
	}
	check.DurationMS = s.now().Sub(started).Milliseconds()
	return check
}

func (s *NetworkCheckService) checkTun(ctx context.Context, state networkDiagnosisState) NetworkCheck {
	started := s.now()
	check := s.baseCheck(NetworkCheckTunOwnership, "tun", "TUN 适配器与路由", "TUN adapter and routes")
	check.Info = map[string]any{
		"engine_inactive": state.inactive,
	}
	if s.deps.InspectTun == nil {
		check.Status = NetworkStatusSkipped
		check.Summary = "TUN 检查不可用"
		check.SummaryEN = "TUN inspection is unavailable"
		check.DurationMS = s.now().Sub(started).Milliseconds()
		return check
	}
	checkCtx, cancel := context.WithTimeout(ctx, networkTunTimeout)
	defer cancel()
	snapshot, err := s.deps.InspectTun(checkCtx)
	if err != nil {
		check.Status = NetworkStatusError
		check.Summary = "无法检查 LinkPilot TUN 状态"
		check.SummaryEN = "Could not inspect LinkPilot TUN state"
		detail := s.redact(err.Error())
		check.Details = append(check.Details, detail)
		check.DetailsEN = append(check.DetailsEN, detail)
		check.DurationMS = s.now().Sub(started).Milliseconds()
		return check
	}
	check.Info = map[string]any{
		"supported":         snapshot.Supported,
		"owned":             snapshot.Owned,
		"adapters":          len(snapshot.Adapters),
		"devices":           len(snapshot.Devices),
		"routes":            len(snapshot.Routes),
		"active_routes":     snapshot.ActiveRouteCount,
		"persistent_routes": snapshot.PersistentRouteCount,
		"has_default_route": snapshot.HasDefaultRoute,
		"engine_inactive":   state.inactive,
	}
	if !snapshot.Supported {
		check.Status = NetworkStatusSkipped
		check.Summary = "当前平台不支持 TUN 残留检查"
		check.SummaryEN = "TUN ownership inspection is not supported on this platform"
		check.DurationMS = s.now().Sub(started).Milliseconds()
		return check
	}
	if !snapshot.Owned {
		check.Summary = "未检测到残留的 LinkPilot TUN 状态"
		check.SummaryEN = "No stale LinkPilot TUN state detected"
		check.Details = append(check.Details, "未发现 LinkPilot 所有的 TUN 适配器、设备或路由")
		check.DetailsEN = append(check.DetailsEN, "No LinkPilot-owned TUN adapters, devices, or routes were found")
		check.DurationMS = s.now().Sub(started).Milliseconds()
		return check
	}
	check.Details = append(check.Details,
		fmt.Sprintf("LinkPilot TUN 适配器：%d 个；设备：%d 个；路由：%d 条（活动 %d，持久 %d）",
			len(snapshot.Adapters), len(snapshot.Devices), len(snapshot.Routes),
			snapshot.ActiveRouteCount, snapshot.PersistentRouteCount))
	check.DetailsEN = append(check.DetailsEN,
		fmt.Sprintf("LinkPilot TUN adapters: %d; devices: %d; routes: %d (active %d, persistent %d)",
			len(snapshot.Adapters), len(snapshot.Devices), len(snapshot.Routes),
			snapshot.ActiveRouteCount, snapshot.PersistentRouteCount))
	if snapshot.HasDefaultRoute {
		check.Details = append(check.Details, "包含默认路由（0.0.0.0/0 或 ::/0）")
		check.DetailsEN = append(check.DetailsEN, "Includes a default route (0.0.0.0/0 or ::/0)")
	}
	for _, adapter := range snapshot.Adapters {
		if len(check.Details) >= 6 {
			break
		}
		check.Details = append(check.Details, fmt.Sprintf("适配器：%s（ifIndex=%d）", adapter.Name, adapter.InterfaceIndex))
		check.DetailsEN = append(check.DetailsEN, fmt.Sprintf("Adapter: %s (ifIndex=%d)", adapter.Name, adapter.InterfaceIndex))
	}
	switch {
	case state.inactive:
		check.Status = NetworkStatusError
		check.Repairable = true
		check.RepairAction = NetworkActionTunCleanup
		check.Summary = "检测到残留的 LinkPilot TUN 状态"
		check.SummaryEN = "Stale LinkPilot TUN state detected"
		check.Details = append(check.Details, "引擎未运行，可安全清理 LinkPilot 所有的 TUN 适配器、设备与路由")
		check.DetailsEN = append(check.DetailsEN, "The engine is inactive; LinkPilot-owned TUN adapters, devices, and routes can be cleaned safely")
	case networkEngineRunning(state.runtime):
		check.Summary = "检测到 LinkPilot TUN，引擎正在运行"
		check.SummaryEN = "LinkPilot TUN detected while the engine is running"
		check.Details = append(check.Details, "引擎运行期间不执行残留清理")
		check.DetailsEN = append(check.DetailsEN, "Stale cleanup is not performed while the engine is active")
	default:
		check.Status = NetworkStatusWarn
		check.Summary = "检测到 LinkPilot TUN，但当前无法确认引擎已停止"
		check.SummaryEN = "LinkPilot TUN detected, but engine inactivity cannot be confirmed"
		check.Details = append(check.Details, "请等待生命周期切换完成后重新检查")
		check.DetailsEN = append(check.DetailsEN, "Wait for the lifecycle transition to finish and run the check again")
	}
	check.DurationMS = s.now().Sub(started).Milliseconds()
	return check
}

func (s *NetworkCheckService) checkSystemProxy(ctx context.Context, state networkDiagnosisState) NetworkCheck {
	started := s.now()
	check := s.baseCheck(NetworkCheckProxyOwnership, "proxy", "系统代理归属", "System proxy ownership")
	check.Info = map[string]any{
		"engine_inactive": state.inactive,
	}
	if s.deps.InspectProxy == nil {
		check.Status = NetworkStatusSkipped
		check.Summary = "系统代理检查不可用"
		check.SummaryEN = "System proxy inspection is unavailable"
		check.DurationMS = s.now().Sub(started).Milliseconds()
		return check
	}
	inspection, err := s.deps.InspectProxy()
	if err != nil {
		check.Status = NetworkStatusError
		check.Summary = "无法读取系统代理状态"
		check.SummaryEN = "Could not read system proxy state"
		detail := s.redact(err.Error())
		check.Details = append(check.Details, detail)
		check.DetailsEN = append(check.DetailsEN, detail)
		check.DurationMS = s.now().Sub(started).Milliseconds()
		return check
	}
	check.Info = map[string]any{
		"supported":       inspection.Supported,
		"enabled":         inspection.Enabled,
		"endpoint_match":  inspection.EndpointMatch,
		"marker_exists":   inspection.MarkerExists,
		"marker_state":    inspection.MarkerState,
		"marker_matches":  inspection.MarkerMatches,
		"owned":           inspection.Owned,
		"repairable":      inspection.Repairable,
		"engine_inactive": state.inactive,
	}
	if !inspection.Supported {
		check.Status = NetworkStatusSkipped
		check.Summary = "当前平台不支持系统代理检查"
		check.SummaryEN = "System proxy inspection is not supported on this platform"
		check.DurationMS = s.now().Sub(started).Milliseconds()
		return check
	}
	markerDetail := fmt.Sprintf("恢复点状态：%s", inspection.MarkerState)
	markerDetailEN := fmt.Sprintf("Restore marker state: %s", inspection.MarkerState)
	switch {
	case inspection.Enabled && inspection.EndpointMatch && inspection.Owned:
		if state.inactive && inspection.Repairable {
			check.Status = NetworkStatusError
			check.Repairable = true
			check.RepairAction = NetworkActionProxyRestore
			check.Summary = "检测到残留的 LinkPilot 系统代理"
			check.SummaryEN = "Stale LinkPilot system proxy detected"
			check.Details = append(check.Details,
				"系统代理指向 LinkPilot 本地端口，但网络服务未运行",
				markerDetail,
				"恢复将使用原有恢复点，仅处理 LinkPilot 所有的设置",
			)
			check.DetailsEN = append(check.DetailsEN,
				"The system proxy points to a LinkPilot local endpoint while the engine is inactive",
				markerDetailEN,
				"Restore uses the existing recovery marker and only reverts LinkPilot-owned values",
			)
		} else {
			check.Summary = "系统代理由 LinkPilot 接管"
			check.SummaryEN = "System proxy is managed by LinkPilot"
			check.Details = append(check.Details, markerDetail)
			check.DetailsEN = append(check.DetailsEN, markerDetailEN)
			if !state.inactive {
				check.Details = append(check.Details, "引擎运行期间不执行系统代理恢复")
				check.DetailsEN = append(check.DetailsEN, "System proxy restore is not performed while the engine is active")
			}
		}
	case inspection.Enabled && inspection.EndpointMatch && !inspection.Owned:
		check.Status = NetworkStatusWarn
		check.Summary = "检测到 LinkPilot 风格的代理地址，但无法确认所有权"
		check.SummaryEN = "LinkPilot-shaped proxy endpoint detected without confirmed ownership"
		check.Details = append(check.Details,
			markerDetail,
			"缺少匹配的恢复点，未自动修复该系统代理设置",
		)
		check.DetailsEN = append(check.DetailsEN,
			markerDetailEN,
			"No matching restore marker was found; the system proxy was not modified",
		)
	case inspection.MarkerExists && (inspection.MarkerState == "corrupt" || inspection.MarkerState == "invalid"):
		check.Status = NetworkStatusWarn
		check.Summary = "系统代理恢复点异常，系统代理未处于可修复状态"
		check.SummaryEN = "System proxy restore marker is damaged and not in a repairable state"
		check.Details = append(check.Details, markerDetail)
		check.DetailsEN = append(check.DetailsEN, markerDetailEN)
	case inspection.MarkerExists:
		check.Status = NetworkStatusWarn
		check.Summary = "检测到旧系统代理恢复点，但系统代理未由 LinkPilot 接管"
		check.SummaryEN = "A previous system proxy restore marker exists without LinkPilot proxy ownership"
		check.Details = append(check.Details, markerDetail)
		check.DetailsEN = append(check.DetailsEN, markerDetailEN)
	case !inspection.Enabled:
		check.Summary = "系统代理未启用"
		check.SummaryEN = "System proxy is not enabled"
		check.Details = append(check.Details, "未检测到 LinkPilot 接管的系统代理设置")
		check.DetailsEN = append(check.DetailsEN, "No LinkPilot-managed system proxy settings were found")
	default:
		check.Summary = "系统代理由用户或其他应用配置"
		check.SummaryEN = "System proxy is configured by the user or another application"
		check.Details = append(check.Details, "LinkPilot 未接管当前系统代理，也不会修改该设置")
		check.DetailsEN = append(check.DetailsEN, "LinkPilot does not own the current system proxy and will not modify it")
	}
	check.DurationMS = s.now().Sub(started).Milliseconds()
	return check
}

func (s *NetworkCheckService) checkLocalDoH(ctx context.Context, state networkDiagnosisState) NetworkCheck {
	started := s.now()
	check := s.baseCheck(NetworkCheckLocalDoH, "dns", "本地 DoH 监听", "Local DoH listener")
	configuredPort := state.settings.LocalDoHPort
	if configuredPort == 0 {
		configuredPort = LocalDoHDefaultPort
	}
	status := state.localDoH
	running := status != nil && status.Running
	actualPort := 0
	if status != nil {
		actualPort = status.Port
	}
	check.Info = map[string]any{
		"configured_enabled": state.settings.LocalDoHEnabled,
		"configured_port":    configuredPort,
		"running":            running,
		"engine_inactive":    state.inactive,
	}
	if actualPort != 0 {
		check.Info["actual_port"] = actualPort
	}
	noteZH := "Chrome/系统 DNS 是否使用该本地 DoH 由用户配置决定，不在 LinkPilot 控制范围内"
	noteEN := "Whether Chrome or the OS uses this local DoH endpoint is configured outside LinkPilot's control"
	if !state.settings.LocalDoHEnabled {
		if running {
			check.Status = NetworkStatusWarn
			check.Summary = "本地 DoH 已禁用但仍有监听状态"
			check.SummaryEN = "Local DoH is disabled but a listener state is still reported"
			check.Details = append(check.Details, fmt.Sprintf("检测到本地 DoH 端口：%d", actualPort))
			check.DetailsEN = append(check.DetailsEN, fmt.Sprintf("Local DoH port reported: %d", actualPort))
		} else if status != nil && status.Error != "" {
			check.Status = NetworkStatusWarn
			check.Summary = "本地 DoH 已禁用，但上次停止或清理存在错误"
			check.SummaryEN = "Local DoH is disabled, but the last stop or cleanup reported an error"
			detail := s.redact(status.Error)
			check.Details = append(check.Details, detail)
			check.DetailsEN = append(check.DetailsEN, detail)
		} else {
			check.Summary = "本地 DoH 未启用"
			check.SummaryEN = "Local DoH is not enabled"
			check.Details = append(check.Details, "未配置本地 DoH 监听")
			check.DetailsEN = append(check.DetailsEN, "No local DoH listener is configured")
		}
		check.Details = append(check.Details, noteZH)
		check.DetailsEN = append(check.DetailsEN, noteEN)
		check.DurationMS = s.now().Sub(started).Milliseconds()
		return check
	}
	if status != nil && status.Error != "" && !running {
		if state.inactive {
			check.Status = NetworkStatusWarn
			check.Summary = "本地 DoH 已启用，上次运行失败"
			check.SummaryEN = "Local DoH is enabled and its last run failed"
		} else {
			check.Status = NetworkStatusError
			check.Summary = "本地 DoH 已启用但运行失败"
			check.SummaryEN = "Local DoH is enabled but failed to run"
		}
		detail := s.redact(status.Error)
		check.Details = append(check.Details, detail)
		check.DetailsEN = append(check.DetailsEN, detail)
		check.Details = append(check.Details, noteZH)
		check.DetailsEN = append(check.DetailsEN, noteEN)
		check.DurationMS = s.now().Sub(started).Milliseconds()
		return check
	}
	if !running {
		if networkEngineRunning(state.runtime) {
			check.Status = NetworkStatusError
			check.Summary = "本地 DoH 已启用但未运行"
			check.SummaryEN = "Local DoH is enabled but not running"
			check.Details = append(check.Details, "引擎正在运行，但未检测到本地 DoH 监听")
			check.DetailsEN = append(check.DetailsEN, "The engine is running, but no local DoH listener was detected")
		} else {
			check.Summary = "本地 DoH 已启用，网络服务未运行"
			check.SummaryEN = "Local DoH is enabled; network service is not running"
			check.Details = append(check.Details, "本地 DoH 仅在网络服务启动后监听")
			check.DetailsEN = append(check.DetailsEN, "Local DoH listens only while the network service is running")
		}
		check.Details = append(check.Details, noteZH)
		check.DetailsEN = append(check.DetailsEN, noteEN)
		check.DurationMS = s.now().Sub(started).Milliseconds()
		return check
	}
	if state.inactive {
		check.Status = NetworkStatusWarn
		check.Summary = "网络服务未运行，但本地 DoH 仍报告监听状态"
		check.SummaryEN = "Local DoH still reports a listener while the network service is inactive"
		check.Details = append(check.Details, fmt.Sprintf("本地 DoH 端口：%d", actualPort))
		check.DetailsEN = append(check.DetailsEN, fmt.Sprintf("Local DoH port: %d", actualPort))
		check.Details = append(check.Details, noteZH)
		check.DetailsEN = append(check.DetailsEN, noteEN)
		check.DurationMS = s.now().Sub(started).Milliseconds()
		return check
	}
	if actualPort != configuredPort {
		check.Status = NetworkStatusWarn
		check.Summary = "本地 DoH 监听端口与当前配置不一致"
		check.SummaryEN = "Local DoH listener port does not match the current setting"
		check.Details = append(check.Details,
			fmt.Sprintf("配置端口：%d；实际监听端口：%d", configuredPort, actualPort),
			noteZH,
		)
		check.DetailsEN = append(check.DetailsEN,
			fmt.Sprintf("Configured port: %d; listening port: %d", configuredPort, actualPort),
			noteEN,
		)
		check.DurationMS = s.now().Sub(started).Milliseconds()
		return check
	}
	address := fmt.Sprintf("127.0.0.1:%d", actualPort)
	if s.deps.ProbeTCP == nil {
		check.Status = NetworkStatusWarn
		check.Summary = "无法探测本地 DoH 端口"
		check.SummaryEN = "Local DoH port probe is unavailable"
		check.Details = append(check.Details, noteZH)
		check.DetailsEN = append(check.DetailsEN, noteEN)
		check.DurationMS = s.now().Sub(started).Milliseconds()
		return check
	}
	probeCtx, cancel := context.WithTimeout(ctx, networkProxyTimeout)
	defer cancel()
	if err := s.deps.ProbeTCP(probeCtx, address); err != nil {
		check.Status = NetworkStatusError
		check.Summary = "本地 DoH 端口未响应"
		check.SummaryEN = "Local DoH port did not respond"
		detail := fmt.Sprintf("%s：%s", address, s.redact(err.Error()))
		check.Details = append(check.Details, detail, noteZH)
		check.DetailsEN = append(check.DetailsEN, detail, noteEN)
	} else {
		check.Summary = "本地 DoH 正在回环端口监听"
		check.SummaryEN = "Local DoH is listening on the loopback port"
		check.Details = append(check.Details, fmt.Sprintf("监听地址：127.0.0.1:%d", actualPort), noteZH)
		check.DetailsEN = append(check.DetailsEN, fmt.Sprintf("Listening address: 127.0.0.1:%d", actualPort), noteEN)
	}
	check.DurationMS = s.now().Sub(started).Milliseconds()
	return check
}

type loopbackTarget struct {
	kind    string
	label   string
	labelEN string
	port    int
}

func (s *NetworkCheckService) checkLoopback(ctx context.Context, state networkDiagnosisState) NetworkCheck {
	started := s.now()
	check := s.baseCheck(NetworkCheckLoopback, "connectivity", "本地代理与 DoH 端口", "Local proxy and DoH ports")
	engineActive := networkEngineRunning(state.runtime)
	targets := make([]loopbackTarget, 0, 3)
	if engineActive && state.runtime.ProxyRunning {
		targets = append(targets,
			loopbackTarget{"http", "HTTP 代理", "HTTP proxy", state.settings.HTTPPort},
			loopbackTarget{"socks", "SOCKS5 代理", "SOCKS5 proxy", state.settings.SOCKSPort},
		)
	}
	if state.localDoH != nil && state.localDoH.Running {
		targets = append(targets, loopbackTarget{"local_doh", "本地 DoH", "Local DoH", state.localDoH.Port})
	}
	endpointInfo := make([]map[string]any, 0, len(targets))
	check.Info = map[string]any{
		"engine_active": engineActive,
		"proxy_running": state.runtime.ProxyRunning,
		"endpoints":     endpointInfo,
	}
	if !engineActive && len(targets) == 0 {
		check.Summary = "网络服务未运行，跳过本地端口探测"
		check.SummaryEN = "Network service is not running; local port probes skipped"
		check.Details = append(check.Details, "启动网络服务后可检测本地代理与 DoH 监听端口")
		check.DetailsEN = append(check.DetailsEN, "Start the network service to probe local proxy and DoH listeners")
		check.DurationMS = s.now().Sub(started).Milliseconds()
		return check
	}
	if len(targets) == 0 {
		check.Summary = "当前运行模式没有本地代理或 DoH 监听端口"
		check.SummaryEN = "The current mode exposes no local proxy or DoH listeners"
		check.DurationMS = s.now().Sub(started).Milliseconds()
		return check
	}
	if s.deps.ProbeTCP == nil {
		check.Status = NetworkStatusWarn
		check.Summary = "本地端口探测不可用"
		check.SummaryEN = "Local port probe is unavailable"
		check.DurationMS = s.now().Sub(started).Milliseconds()
		return check
	}
	probeCtx, cancel := context.WithTimeout(ctx, networkLoopbackTimeout)
	defer cancel()
	failures := 0
	for _, target := range targets {
		address := fmt.Sprintf("127.0.0.1:%d", target.port)
		err := s.deps.ProbeTCP(probeCtx, address)
		ok := err == nil
		endpointInfo = append(endpointInfo, map[string]any{
			"kind": target.kind,
			"port": target.port,
			"ok":   ok,
		})
		if ok {
			check.Details = append(check.Details, fmt.Sprintf("%s 127.0.0.1:%d 响应正常", target.label, target.port))
			check.DetailsEN = append(check.DetailsEN, fmt.Sprintf("%s 127.0.0.1:%d responded", target.labelEN, target.port))
			continue
		}
		failures++
		detail := fmt.Sprintf("%s 127.0.0.1:%d 探测失败：%s", target.label, target.port, s.redact(err.Error()))
		detailEN := fmt.Sprintf("%s 127.0.0.1:%d probe failed: %s", target.labelEN, target.port, s.redact(err.Error()))
		check.Details = append(check.Details, detail)
		check.DetailsEN = append(check.DetailsEN, detailEN)
	}
	check.Info["endpoints"] = endpointInfo
	check.Info["failed"] = failures
	if failures > 0 {
		check.Status = NetworkStatusError
		check.Summary = "本地代理或 DoH 端口探测失败"
		check.SummaryEN = "One or more local proxy or DoH ports failed to respond"
	} else {
		check.Summary = "本地代理与 DoH 端口响应正常"
		check.SummaryEN = "Local proxy and DoH ports responded normally"
	}
	check.DurationMS = s.now().Sub(started).Milliseconds()
	return check
}

func (s *NetworkCheckService) checkSystemConnectivity(ctx context.Context) NetworkCheck {
	started := s.now()
	check := s.baseCheck(NetworkCheckSystem, "connectivity", "系统连通性探测", "System connectivity probe")
	check.Info = map[string]any{"configured": true}
	probeCtx, cancel := context.WithTimeout(ctx, networkSystemTimeout)
	defer cancel()
	if err := s.deps.ProbeSystem(probeCtx); err != nil {
		check.Status = NetworkStatusWarn
		check.Summary = "系统连通性探测失败"
		check.SummaryEN = "System connectivity probe failed"
		detail := s.redact(err.Error())
		check.Details = append(check.Details, detail)
		check.DetailsEN = append(check.DetailsEN, detail)
	} else {
		check.Summary = "系统连通性探测成功"
		check.SummaryEN = "System connectivity probe succeeded"
		check.Details = append(check.Details, "已通过配置的探测目标验证基础 TCP 连通性")
		check.DetailsEN = append(check.DetailsEN, "Basic TCP connectivity to the configured probe target succeeded")
	}
	check.DurationMS = s.now().Sub(started).Milliseconds()
	return check
}

func containsString(items []string, target string) bool {
	for _, item := range items {
		if item == target {
			return true
		}
	}
	return false
}

func orderNetworkActions(actions []string) []string {
	ordered := make([]string, 0, len(actions))
	for _, action := range networkRepairAllowlist {
		if containsString(actions, action) {
			ordered = append(ordered, action)
		}
	}
	return ordered
}

func networkActionTitle(action string) (string, string) {
	switch action {
	case NetworkActionTunCleanup:
		return "清理残留 LinkPilot TUN 状态", "Clean stale LinkPilot TUN state"
	case NetworkActionProxyRestore:
		return "恢复残留的 LinkPilot 系统代理", "Restore stale LinkPilot system proxy"
	default:
		return "未知修复动作", "Unknown repair action"
	}
}

var networkURLUserinfoPattern = regexp.MustCompile(`(?i)(https?://)[^/@\s]+@`)

// redactNetworkText removes home/data paths, URL credentials, and secret-looking
// fields from diagnostic and audit text.
func redactNetworkText(text string) string {
	if text == "" {
		return ""
	}
	for _, dir := range []string{settingsDirectory(), os.TempDir()} {
		trimmed := strings.TrimSpace(dir)
		if trimmed == "" {
			continue
		}
		pattern := regexp.MustCompile(`(?i)` + regexp.QuoteMeta(trimmed))
		label := "%LINKPILOT_DATA%"
		if strings.EqualFold(trimmed, os.TempDir()) && !strings.EqualFold(trimmed, settingsDirectory()) {
			label = "%TEMP%"
		}
		text = pattern.ReplaceAllString(text, label)
	}
	text = sanitizeLogText(text)
	text = networkURLUserinfoPattern.ReplaceAllString(text, `${1}[REDACTED]@`)
	text = strings.Join(strings.Fields(text), " ")
	runes := []rune(text)
	if len(runes) > 600 {
		text = string(runes[:600]) + "…"
	}
	return text
}
