package server

import (
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"path/filepath"
	"strings"
	"sync"
	"time"

	api "github.com/LONGHEIHEI/LinkPilot/engine/internal/api/v1"
	"github.com/LONGHEIHEI/LinkPilot/engine/internal/chromepolicy"
	"github.com/LONGHEIHEI/LinkPilot/engine/internal/diagnostic"
	"github.com/LONGHEIHEI/LinkPilot/engine/internal/dns"
	"github.com/LONGHEIHEI/LinkPilot/engine/internal/platform"
	"github.com/LONGHEIHEI/LinkPilot/engine/internal/protocol"
	"github.com/LONGHEIHEI/LinkPilot/engine/internal/proxy"
	engineRuntime "github.com/LONGHEIHEI/LinkPilot/engine/internal/runtime"
	"github.com/LONGHEIHEI/LinkPilot/engine/internal/tun"
	"github.com/LONGHEIHEI/LinkPilot/engine/internal/wfp"
)

type Metadata struct {
	Name                string
	Version             string
	Commit              string
	TunExecutable       string
	TunExecutableSHA256 string
	// CallerUserSID is populated only by the authenticated Core Service pipe
	// host from the connected client process token. Stdio cores leave it empty
	// and therefore cannot perform privileged Chrome policy operations.
	CallerUserSID string
}

type tunController interface {
	Activate(context.Context, tun.Config) (tun.Status, error)
	Stop(context.Context) (tun.Status, error)
	Status() tun.Status
	SetHandlers(func(string), func(tun.Status))
}

type Server struct {
	input               io.Reader
	encoder             *json.Encoder
	metadata            Metadata
	identity            platform.Identity
	runtime             *engineRuntime.Runtime
	proxy               *proxy.Server
	tun                 tunController
	adapters            []wfp.Adapter
	dnsExemption        wfp.DNSExemption
	mode                string
	activeTunGeneration uint64
	startedAt           time.Time
	started             time.Time
	writeMu             sync.Mutex
	lifecycleMu         sync.Mutex
	eventSeq            uint64
	background          sync.WaitGroup
	inspectSharing      func(context.Context) (platform.SharingSnapshot, error)
	inspectTun          func(context.Context) (tun.InspectResult, error)
	recoverTun          func(context.Context) error
	chromePolicy        *chromepolicy.Manager
}

func New(input io.Reader, output io.Writer, metadata Metadata) *Server {
	return newServer(input, output, metadata, tun.NewSupervisor())
}

func newServer(
	input io.Reader,
	output io.Writer,
	metadata Metadata,
	tunController tunController,
) *Server {
	now := time.Now()
	server := &Server{
		input:     input,
		encoder:   json.NewEncoder(output),
		metadata:  metadata,
		identity:  platform.CurrentIdentity(),
		runtime:   engineRuntime.New(time.Now),
		startedAt: now.UTC(),
		started:   now,
		tun:       tunController,

		inspectSharing: platform.InspectSharing,
		inspectTun:     tun.Inspect,
		recoverTun:     tun.Recover,
		chromePolicy:   chromepolicy.NewManager(chromepolicy.DefaultRegistry()),
	}
	server.tun.SetHandlers(server.handleTunLog, server.handleTunUnexpectedExit)
	return server
}

// Run serves protocol-v1 requests as newline-delimited JSON. Standard output is
// reserved for protocol messages; callers must send human-readable logs to
// standard error.
func (s *Server) Run(ctx context.Context) error {
	defer s.stopProxyForHostExit()
	// A service context can outlive many client sessions. Give the reader its
	// own lifetime so every Run exit also releases queued request delivery.
	ctx, cancel := context.WithCancel(ctx)
	scanner := bufio.NewScanner(s.input)
	scanner.Buffer(make([]byte, 64*1024), protocol.MaxMessageBytes)

	// scanner.Scan 会阻塞在对端的下一次写入/关闭上，放在独立 goroutine 里
	// 才能让 ctx 取消（如信号退出）立即结束 Run，而不是等到输入流关闭。
	lines := make(chan []byte)
	scanErr := make(chan error, 1)
	go func() {
		for scanner.Scan() {
			line := append([]byte(nil), scanner.Bytes()...)
			select {
			case lines <- line:
			case <-ctx.Done():
				return
			}
		}
		scanErr <- scanner.Err()
		close(lines)
	}()

	// Cancel before closing: the reader may be waiting either on lines or in
	// Scan. Do both on normal shutdown and errors, not only service cancellation.
	defer func() {
		cancel()
		if closer, ok := s.input.(io.Closer); ok {
			_ = closer.Close()
		}
		s.background.Wait()
	}()

	for {
		var raw []byte
		select {
		case <-ctx.Done():
			return ctx.Err()
		case received, ok := <-lines:
			if !ok {
				if err := <-scanErr; err != nil {
					return fmt.Errorf("read request: %w", err)
				}
				return nil
			}
			raw = received
		}

		line := bytes.TrimSpace(raw)
		if len(line) == 0 {
			continue
		}
		if isSlowReadOnlyRequest(line) {
			// Windows ICS enumeration may take tens of seconds. Answer it out of
			// order (responses carry their id) instead of stalling every other
			// request behind it; it changes no runtime or TUN state.
			s.background.Add(1)
			go func() {
				defer s.background.Done()
				response, _ := s.handle(ctx, line)
				_ = s.writeMessage(response)
			}()
			continue
		}

		stateBefore := s.runtime.Snapshot()
		tunBefore := s.tun.Status()
		response, shutdown := s.handle(ctx, line)
		if err := s.writeMessage(response); err != nil {
			return fmt.Errorf("write response: %w", err)
		}
		stateAfter := s.runtime.Snapshot()
		if stateAfter.Sequence != stateBefore.Sequence {
			if err := s.emitEvent(api.EventEngineStateChanged, stateAfter); err != nil {
				return fmt.Errorf("write state event: %w", err)
			}
		}
		tunAfter := s.tun.Status()
		if tunAfter.State != tunBefore.State || tunAfter.PID != tunBefore.PID {
			if err := s.emitEvent(api.EventTunStateChanged, tunAfter); err != nil {
				return fmt.Errorf("write TUN state event: %w", err)
			}
		}
		if shutdown {
			if err := s.emitEvent(api.EventHostExiting, api.HostExitingData{
				Reason: "requested",
			}); err != nil {
				return fmt.Errorf("write shutdown event: %w", err)
			}
			return nil
		}
	}
}

func isSlowReadOnlyRequest(line []byte) bool {
	var request struct {
		Method string `json:"method"`
	}
	if json.Unmarshal(line, &request) != nil {
		return false
	}
	return request.Method == api.MethodHotspotInspect || request.Method == api.MethodTunInspect
}

func (s *Server) handle(ctx context.Context, line []byte) (protocol.Response, bool) {
	var request protocol.Request
	decoder := json.NewDecoder(bytes.NewReader(line))
	if err := decoder.Decode(&request); err != nil {
		return protocol.Failure("", "invalid_json", "request is not valid JSON", nil), false
	}
	if err := decoder.Decode(&struct{}{}); err != io.EOF {
		return protocol.Failure(request.ID, "invalid_json", "request contains trailing JSON", nil), false
	}
	if request.Protocol != protocol.Version {
		return protocol.Failure(
			request.ID,
			"unsupported_protocol",
			"unsupported protocol version",
			map[string]any{"supported": []int{protocol.Version}},
		), false
	}
	if strings.TrimSpace(request.ID) == "" {
		return protocol.Failure("", "invalid_request", "request id is required", nil), false
	}
	if strings.TrimSpace(request.Method) == "" {
		return protocol.Failure(request.ID, "invalid_request", "request method is required", nil), false
	}

	switch request.Method {
	case api.MethodEngineHello:
		return protocol.Result(request.ID, s.hello()), false
	case api.MethodEngineStatus:
		return protocol.Result(request.ID, s.status()), false
	case api.MethodEngineScheduling:
		return s.updateScheduling(request), false
	case api.MethodEngineStart:
		return s.startProxy(request), false
	case api.MethodEngineStop:
		return s.stopProxy(request.ID), false
	case api.MethodSteamCDNConfigure:
		return s.configureSteamCDN(request), false
	case api.MethodDomainQuarantineUpdate:
		return s.updateDomainQuarantines(request), false
	case api.MethodEngineTelemetry:
		return s.proxyTelemetry(request), false
	case api.MethodTunActivate:
		return s.activateTun(ctx, request), false
	case api.MethodTunStatus:
		return protocol.Result(request.ID, s.tun.Status()), false
	case api.MethodTunDeactivate:
		return s.deactivateTun(ctx, request.ID), false
	case api.MethodTunInspect:
		return s.inspectTunState(ctx, request.ID), false
	case api.MethodTunRecover:
		return s.recoverTunState(ctx, request.ID), false
	case api.MethodDNSResolve:
		return s.resolveDNS(ctx, request), false
	case api.MethodDNSTestResolve:
		return s.testResolveDNS(ctx, request), false
	case api.MethodDNSStatus:
		return s.dnsStatus(request.ID), false
	case api.MethodDNSConfigure:
		return s.dnsConfigure(request), false
	case api.MethodDNSClearCache:
		return s.dnsClearCache(request.ID), false
	case api.MethodDNSCacheEntries:
		return s.dnsCacheEntries(request), false
	case api.MethodDNSDeleteCacheEntry:
		return s.dnsDeleteCacheEntry(request), false
	case api.MethodDNSRecords:
		return s.dnsRecords(request), false
	case api.MethodDNSClearRecords:
		return s.dnsClearRecords(request.ID), false
	case api.MethodDNSDoHRelay:
		return s.dnsDoHRelay(request), false
	case api.MethodLocalDoHConfigure:
		return s.localDoHConfigure(request), false
	case api.MethodChromePolicyManage:
		return s.chromePolicyManage(request), false
	case api.MethodHealthCheck:
		return protocol.Result(request.ID, api.HealthResult{
			OK:           true,
			State:        s.runtime.Snapshot().State,
			HostUptimeMS: s.uptimeMilliseconds(),
		}), false
	case api.MethodDiagnosticRun:
		var params api.DiagnosticRunParams
		if len(request.Params) > 0 {
			if err := json.Unmarshal(request.Params, &params); err != nil {
				return protocol.Failure(request.ID, "invalid_params", "diagnostic params are not valid JSON", nil), false
			}
		}
		result := diagnostic.Run(ctx, params.Config())
		return protocol.Result(request.ID, result), false
	case api.MethodMTUSet:
		if !s.identity.Elevated {
			return protocol.Failure(request.ID, "elevation_required", "修改 MTU 需要管理员 Core", nil), false
		}
		state := s.runtime.Snapshot().State
		if state != "stopped" && state != "failed" {
			return protocol.Failure(request.ID, "engine_running", "请先停止网络服务", nil), false
		}
		var params platform.MTUChange
		if err := json.Unmarshal(request.Params, &params); err != nil {
			return protocol.Failure(request.ID, "invalid_params", err.Error(), nil), false
		}
		if err := params.Validate(); err != nil {
			return protocol.Failure(request.ID, "invalid_params", err.Error(), nil), false
		}
		if err := platform.SetMTU(ctx, params); err != nil {
			return protocol.Failure(request.ID, "mtu_failed", err.Error(), nil), false
		}
		return protocol.Result(request.ID, map[string]any{"current": params.Value}), false
	case api.MethodHotspotInspect:
		if !s.identity.Elevated {
			return protocol.Failure(request.ID, "elevation_required", "共享状态检查需要管理员 Core，请重新启动 TUN", nil), false
		}
		result, err := s.inspectSharing(ctx)
		if err != nil {
			return protocol.Failure(request.ID, "hotspot_inspection_failed", err.Error(), nil), false
		}
		return protocol.Result(request.ID, result), false
	case api.MethodWFPInspect:
		var params api.WFPInspectParams
		if len(request.Params) > 0 {
			if err := json.Unmarshal(request.Params, &params); err != nil {
				return protocol.Failure(request.ID, "invalid_params", "WFP params are not valid JSON", nil), false
			}
		}
		result, err := platform.InspectWFP(params.Repair)
		if err != nil {
			code := "wfp_unavailable"
			if params.Repair && !s.identity.Elevated {
				code = "elevation_required"
			}
			return protocol.Failure(request.ID, code, err.Error(), map[string]any{
				"status": result,
			}), false
		}
		return protocol.Result(request.ID, result), false
	case api.MethodHostShutdown:
		_ = s.stopProxy(request.ID)
		return protocol.Result(request.ID, api.ShutdownResult{Accepted: true}), true
	default:
		return protocol.Failure(
			request.ID,
			"method_not_found",
			"unknown method",
			map[string]any{"method": request.Method},
		), false
	}
}

func (s *Server) hello() api.HelloResult {
	return api.NewHelloResult(
		s.metadata.Name,
		s.metadata.Version,
		s.metadata.Commit,
		s.identity.ProcessID,
		s.identity.Elevated,
		s.startedAt,
	)
}

func (s *Server) status() api.StatusResult {
	s.lifecycleMu.Lock()
	defer s.lifecycleMu.Unlock()
	result := api.StatusResult{
		Engine:       s.runtime.Snapshot(),
		HostUptimeMS: s.uptimeMilliseconds(),
	}
	if s.proxy != nil {
		result.Proxy = &api.ProxyStatus{
			Mode:      s.mode,
			Running:   s.proxy.Running(),
			Endpoints: s.proxy.Endpoints(),
			Telemetry: s.proxy.Snapshot(false),
		}
	}
	tunStatus := s.tun.Status()
	if tunStatus.State != tun.StateStopped {
		result.Tun = &tunStatus
	}
	return result
}

func (s *Server) startProxy(request protocol.Request) protocol.Response {
	s.lifecycleMu.Lock()
	defer s.lifecycleMu.Unlock()
	state := s.runtime.Snapshot().State
	if state != engineRuntime.StateStopped && state != engineRuntime.StateFailed {
		return protocol.Failure(
			request.ID,
			"invalid_state",
			"engine must be stopped before it can start",
			map[string]any{"state": state},
		)
	}
	var params api.EngineStartParams
	if err := json.Unmarshal(request.Params, &params); err != nil {
		return protocol.Failure(request.ID, "invalid_params", "engine start params are not valid JSON", nil)
	}
	mode := params.Mode
	if mode == "" {
		mode = "proxy"
	}
	if mode != "proxy" && mode != "tun_tcp_pool" {
		return protocol.Failure(
			request.ID,
			"unsupported_mode",
			"unsupported engine mode",
			map[string]any{"mode": params.Mode},
		)
	}
	if mode == "proxy" && len(params.Channels) != 0 {
		return protocol.Failure(
			request.ID,
			"invalid_params",
			"proxy mode cannot configure TUN channels",
			nil,
		)
	}
	if mode == "tun_tcp_pool" && len(params.Channels) == 0 {
		return protocol.Failure(
			request.ID,
			"invalid_params",
			"tun_tcp_pool mode requires channels",
			nil,
		)
	}
	if _, err := s.runtime.Transition(engineRuntime.StateStarting, mode+" start requested"); err != nil {
		return protocol.Failure(request.ID, "invalid_state", err.Error(), nil)
	}
	// A new proxy-pool transaction must never inherit ownership from a TUN
	// process whose delayed cleanup callback is still in flight.
	s.activeTunGeneration = 0
	proxyServer, err := proxy.New(params.ProxyConfig())
	if err == nil {
		proxyServer.SetDNSFallbackHandler(s.handleDNSFallback)
		proxyServer.SetConnectFailureHandler(func(message string) {
			_ = s.emitEvent(api.EventLogRecord, api.LogRecordData{Component: "proxy", Message: message})
		})
		var endpoints proxy.Endpoints
		endpoints, err = proxyServer.Start()
		if err == nil {
			s.proxy = proxyServer
			s.mode = mode
			s.adapters = make([]wfp.Adapter, 0, len(params.Adapters))
			for _, adapter := range params.Adapters {
				if adapter.SourceIPv6 != "" && adapter.IPv6IfIndex == 0 {
					adapter.IPv6IfIndex = adapter.IfIndex
				}
				if adapter.IfIndex <= 0 && adapter.IPv6IfIndex <= 0 {
					continue
				}
				s.adapters = append(s.adapters, wfp.Adapter{
					Name:        adapter.Name,
					SourceIP:    adapter.SourceIP,
					IfIndex:     uint32(adapter.IfIndex),
					SourceIPv6:  adapter.SourceIPv6,
					IPv6IfIndex: uint32(adapter.IPv6IfIndex),
				})
			}
			_, _ = s.runtime.Transition(engineRuntime.StateRunning, mode+" listeners ready")
			return protocol.Result(request.ID, api.EngineStartResult{
				State:     s.runtime.Snapshot(),
				Mode:      mode,
				Endpoints: endpoints,
			})
		}
	}
	_, _ = s.runtime.Transition(engineRuntime.StateFailed, "proxy start failed")
	return protocol.Failure(
		request.ID,
		"start_failed",
		"could not start proxy engine",
		map[string]any{"message": err.Error()},
	)
}

func (s *Server) stopProxy(requestID string) protocol.Response {
	s.lifecycleMu.Lock()
	defer s.lifecycleMu.Unlock()
	return s.stopProxyLocked(requestID)
}

func (s *Server) stopProxyLocked(requestID string) protocol.Response {
	state := s.runtime.Snapshot().State
	if state == engineRuntime.StateStopped {
		// An already-stopped engine can still be the last stop request after a
		// crash or failed cleanup. Let the idle supervisor verify and remove
		// any stale owned TUN state instead of reporting success blindly.
		stopCtx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
		_, tunErr := s.tun.Stop(stopCtx)
		cancel()
		s.activeTunGeneration = 0
		if tunErr != nil {
			return protocol.Failure(
				requestID,
				"stop_failed",
				"could not clean stopped engine TUN state",
				map[string]any{"message": tunErr.Error()},
			)
		}
		return protocol.Result(requestID, api.EngineStopResult{
			Accepted: false,
			State:    s.runtime.Snapshot(),
		})
	}
	if state == engineRuntime.StateFailed {
		stopCtx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
		_, tunErr := s.tun.Stop(stopCtx)
		cancel()
		wfpErr := s.closeDNSExemption()
		var proxyErr error
		if s.proxy != nil {
			proxyCtx, proxyCancel := context.WithTimeout(
				context.Background(),
				5*time.Second,
			)
			proxyErr = s.proxy.Stop(proxyCtx)
			proxyCancel()
		}
		s.proxy = nil
		s.mode = ""
		s.adapters = nil
		s.activeTunGeneration = 0
		_, _ = s.runtime.Transition(engineRuntime.StateStopped, "failed proxy cleared")
		if err := errors.Join(tunErr, wfpErr, proxyErr); err != nil {
			return protocol.Failure(
				requestID,
				"stop_failed",
				"could not clear failed engine",
				map[string]any{"message": err.Error()},
			)
		}
		return protocol.Result(requestID, api.EngineStopResult{
			Accepted: true,
			State:    s.runtime.Snapshot(),
		})
	}
	if state != engineRuntime.StateRunning && state != engineRuntime.StateDegraded {
		return protocol.Failure(
			requestID,
			"invalid_state",
			"engine cannot stop from its current state",
			map[string]any{"state": state},
		)
	}
	_, _ = s.runtime.Transition(engineRuntime.StateStopping, "proxy stop requested")
	stopCtx, stopCancel := context.WithTimeout(
		context.Background(),
		20*time.Second,
	)
	_, tunErr := s.tun.Stop(stopCtx)
	stopCancel()
	wfpErr := s.closeDNSExemption()
	var proxyErr error
	if s.proxy != nil {
		ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
		proxyErr = s.proxy.Stop(ctx)
		cancel()
	}
	if err := errors.Join(tunErr, wfpErr, proxyErr); err != nil {
		_, _ = s.runtime.Transition(engineRuntime.StateFailed, "engine stop failed")
		return protocol.Failure(
			requestID,
			"stop_failed",
			"could not stop engine transaction",
			map[string]any{"message": err.Error()},
		)
	}
	s.proxy = nil
	s.mode = ""
	s.adapters = nil
	s.activeTunGeneration = 0
	_, _ = s.runtime.Transition(engineRuntime.StateStopped, "proxy stopped")
	return protocol.Result(requestID, api.EngineStopResult{
		Accepted: true,
		State:    s.runtime.Snapshot(),
	})
}

func (s *Server) proxyTelemetry(request protocol.Request) protocol.Response {
	s.lifecycleMu.Lock()
	defer s.lifecycleMu.Unlock()
	if s.proxy == nil || !s.proxy.Running() {
		return protocol.Failure(request.ID, "invalid_state", "proxy engine is not running", nil)
	}
	var params api.EngineTelemetryParams
	if len(request.Params) > 0 {
		if err := json.Unmarshal(request.Params, &params); err != nil {
			return protocol.Failure(request.ID, "invalid_params", "telemetry params are not valid JSON", nil)
		}
	}
	return protocol.Result(request.ID, s.proxy.SnapshotWithOptions(proxy.SnapshotOptions{
		IncludeConnections:       params.IncludeConnections,
		IncludeClosedConnections: params.IncludeClosedConnections,
		IncludeRateHistory:       params.IncludeRateHistory,
	}))
}

func (s *Server) resolveDNS(ctx context.Context, request protocol.Request) protocol.Response {
	s.lifecycleMu.Lock()
	defer s.lifecycleMu.Unlock()
	if s.proxy == nil || !s.proxy.Running() {
		return protocol.Failure(request.ID, "invalid_state", "proxy engine is not running", nil)
	}
	var params api.DNSResolveParams
	if err := json.Unmarshal(request.Params, &params); err != nil {
		return protocol.Failure(request.ID, "invalid_params", "DNS params are not valid JSON", nil)
	}
	// Bound diagnostic lookups on the Core side as well: the RPC loop is
	// serial, so a client-only timeout would still stall the next DNS target.
	if params.TimeoutMS > 0 {
		timeout := min(params.TimeoutMS, 30000)
		lookupCtx, cancel := context.WithTimeout(ctx, time.Duration(timeout)*time.Millisecond)
		defer cancel()
		ctx = lookupCtx
	}
	result, err := s.proxy.ResolveDNS(ctx, params.Domain, params.Adapter, params.RecordType, params.Bootstrap)
	if err != nil {
		return protocol.Failure(
			request.ID,
			"dns_failed",
			"DNS resolution failed",
			map[string]any{"message": err.Error()},
		)
	}
	return protocol.Result(request.ID, result)
}

func (s *Server) testResolveDNS(ctx context.Context, request protocol.Request) protocol.Response {
	s.lifecycleMu.Lock()
	defer s.lifecycleMu.Unlock()
	if s.proxy == nil || !s.proxy.Running() {
		return protocol.Failure(request.ID, "invalid_state", "proxy engine is not running", nil)
	}
	var params api.DNSTestResolveParams
	if len(request.Params) > 0 {
		if err := json.Unmarshal(request.Params, &params); err != nil {
			return protocol.Failure(request.ID, "invalid_params", "DNS test params are not valid JSON", nil)
		}
	}
	params.Domain = strings.TrimSpace(params.Domain)
	if params.Domain == "" {
		return protocol.Failure(request.ID, "invalid_params", "domain is required", nil)
	}
	timeoutMS := params.TimeoutMS
	if timeoutMS <= 0 {
		timeoutMS = 8000
	}
	timeoutMS = min(timeoutMS, 30000)
	lookupCtx, cancel := context.WithTimeout(ctx, time.Duration(timeoutMS)*time.Millisecond)
	defer cancel()
	outcome, err := s.proxy.TestResolveDNS(lookupCtx, params.Domain, params.RecordType)
	if err != nil {
		return protocol.Failure(
			request.ID,
			"dns_failed",
			"DNS test resolution failed",
			map[string]any{"message": err.Error()},
		)
	}
	return protocol.Result(request.ID, api.DNSTestResolveResult{
		Success:        outcome.Success,
		Error:          outcome.Error,
		Domain:         outcome.Domain,
		RecordType:     outcome.RecordType,
		Address:        outcome.Address,
		Addresses:      outcome.Addresses,
		Policy:         outcome.Policy,
		Adapter:        outcome.Adapter,
		Transport:      outcome.Transport,
		Provider:       outcome.Provider,
		Server:         outcome.Server,
		DoHPath:        outcome.DoHPath,
		MatchedRule:    outcome.MatchedRule,
		AddressFamily:  outcome.AddressFamily,
		RewriteRule:    outcome.RewriteRule,
		RewriteMode:    outcome.RewriteMode,
		RewriteTargets: outcome.RewriteTargets,
		Blocked:        outcome.Blocked,
		Cached:         outcome.Cached,
		DurationMS:     outcome.DurationMS,
		ExpiresAt:      outcome.ExpiresAt,
		Recorded:       outcome.Recorded,
		RecordID:       outcome.RecordID,
	})
}

func (s *Server) dnsDoHRelay(request protocol.Request) protocol.Response {
	s.lifecycleMu.Lock()
	defer s.lifecycleMu.Unlock()
	if s.proxy == nil || !s.proxy.Running() {
		return protocol.Failure(request.ID, "invalid_state", "proxy engine is not running", nil)
	}
	var params api.DNSDoHRelayParams
	if err := json.Unmarshal(request.Params, &params); err != nil {
		return protocol.Failure(request.ID, "invalid_params", "invalid DoH relay params", nil)
	}
	address, err := s.proxy.StartDNSDoHRelay(params.Adapter, params.Endpoint)
	if err != nil {
		return protocol.Failure(request.ID, "dns_failed", err.Error(), nil)
	}
	return protocol.Result(request.ID, api.DNSDoHRelayResult{Address: address})
}

func (s *Server) chromePolicyManage(request protocol.Request) protocol.Response {
	if !s.identity.Elevated {
		return protocol.Failure(request.ID, "elevation_required", "管理 Chrome 策略需要管理员 Core 服务", nil)
	}
	callerSID := strings.TrimSpace(s.metadata.CallerUserSID)
	if callerSID == "" {
		return protocol.Failure(request.ID, "security_policy_rejected", "仅 LinkPilot Core Service 可管理 Chrome 策略", nil)
	}
	if len(request.Params) == 0 {
		return protocol.Failure(request.ID, "invalid_params", "缺少 Chrome 策略参数", nil)
	}
	decoder := json.NewDecoder(bytes.NewReader(request.Params))
	decoder.DisallowUnknownFields()
	var params api.ChromePolicyManageParams
	if err := decoder.Decode(&params); err != nil {
		return protocol.Failure(request.ID, "invalid_params", "Chrome 策略参数无效", nil)
	}
	if err := decoder.Decode(&struct{}{}); err != io.EOF {
		return protocol.Failure(request.ID, "invalid_params", "Chrome 策略参数包含多余内容", nil)
	}
	if s.chromePolicy == nil {
		return protocol.Failure(request.ID, "chrome_policy_failed", "Chrome 策略服务未初始化", nil)
	}
	result, err := s.chromePolicy.Execute(callerSID, params)
	if err != nil {
		code := chromepolicy.CodeChromePolicyFailed
		message := err.Error()
		var policyErr *chromepolicy.Error
		if errors.As(err, &policyErr) {
			code = policyErr.Code
			message = policyErr.Message
			if policyErr.Err != nil && policyErr.Err.Error() != "" {
				message = policyErr.Error()
			}
		}
		if code == "" {
			code = "chrome_policy_failed"
		}
		return protocol.Failure(request.ID, code, message, nil)
	}
	return protocol.Result(request.ID, result)
}

func (s *Server) localDoHConfigure(request protocol.Request) protocol.Response {
	s.lifecycleMu.Lock()
	defer s.lifecycleMu.Unlock()
	if s.proxy == nil || !s.proxy.Running() {
		return protocol.Failure(request.ID, "invalid_state", "proxy engine is not running", nil)
	}
	var params api.LocalDoHConfigureParams
	if len(request.Params) > 0 {
		if err := json.Unmarshal(request.Params, &params); err != nil {
			return protocol.Failure(request.ID, "invalid_params", "invalid local DoH configure params", nil)
		}
	}
	var desired *dns.DoHConfig
	if params.Enabled {
		desired = &dns.DoHConfig{
			ListenHost: params.ListenHost,
			Port:       params.Port,
			Path:       params.Path,
			CertFile:   params.CertFile,
			KeyFile:    params.KeyFile,
		}
	}
	endpoint, err := s.proxy.ConfigureLocalDoH(desired)
	if err != nil {
		return protocol.Failure(request.ID, "local_doh_failed", err.Error(), nil)
	}
	return protocol.Result(request.ID, api.LocalDoHConfigureResult{Endpoint: endpoint})
}

func (s *Server) dnsStatus(requestID string) protocol.Response {
	s.lifecycleMu.Lock()
	defer s.lifecycleMu.Unlock()
	if s.proxy == nil {
		return protocol.Failure(requestID, "invalid_state", "proxy engine is not running", nil)
	}
	status, ok := s.proxy.DNSStatus()
	if !ok {
		return protocol.Failure(requestID, "invalid_state", "proxy engine is not running", nil)
	}
	return protocol.Result(requestID, status)
}

func (s *Server) dnsConfigure(request protocol.Request) protocol.Response {
	s.lifecycleMu.Lock()
	defer s.lifecycleMu.Unlock()
	if s.proxy == nil || !s.proxy.Running() {
		return protocol.Failure(request.ID, "invalid_state", "proxy engine is not running", nil)
	}
	var params api.DNSConfigureParams
	if err := json.Unmarshal(request.Params, &params); err != nil {
		return protocol.Failure(request.ID, "invalid_params", "invalid DNS configure params", nil)
	}
	if err := s.proxy.ConfigureDNS(params.ResolverConfig(), params.EgressAdapter); err != nil {
		return protocol.Failure(request.ID, "dns_failed", err.Error(), nil)
	}
	status, ok := s.proxy.DNSStatus()
	if !ok {
		return protocol.Failure(request.ID, "invalid_state", "proxy engine is not running", nil)
	}
	return protocol.Result(request.ID, api.DNSConfigureResult{
		Configured:    true,
		Policy:        status.Policy,
		Strict:        status.Strict,
		LegacyServers: status.LegacyServers,
		DoHEndpoints:  status.DoHEndpoints,
		DoTEndpoints:  status.DoTEndpoints,
		EgressAdapter: strings.TrimSpace(params.EgressAdapter),
	})
}

func (s *Server) dnsClearCache(requestID string) protocol.Response {
	s.lifecycleMu.Lock()
	defer s.lifecycleMu.Unlock()
	if s.proxy == nil {
		return protocol.Failure(requestID, "invalid_state", "proxy engine is not running", nil)
	}
	cleared, ok := s.proxy.ClearDNSCache()
	if !ok {
		return protocol.Failure(requestID, "invalid_state", "proxy engine is not running", nil)
	}
	return protocol.Result(requestID, api.DNSClearCacheResult{ClearedEntries: cleared})
}

func (s *Server) dnsCacheEntries(request protocol.Request) protocol.Response {
	s.lifecycleMu.Lock()
	defer s.lifecycleMu.Unlock()
	if s.proxy == nil {
		return protocol.Failure(request.ID, "invalid_state", "proxy engine is not running", nil)
	}
	var params api.DNSCacheEntriesParams
	if len(request.Params) > 0 {
		if err := json.Unmarshal(request.Params, &params); err != nil {
			return protocol.Failure(request.ID, "invalid_params", "invalid DNS cache params", nil)
		}
	}
	snapshot, ok := s.proxy.DNSCacheEntries(params.Max)
	if !ok {
		return protocol.Failure(request.ID, "invalid_state", "proxy engine is not running", nil)
	}
	if snapshot.Entries == nil {
		snapshot.Entries = []dns.CacheEntry{}
	}
	return protocol.Result(request.ID, api.DNSCacheEntriesResult{
		Entries:   snapshot.Entries,
		Total:     snapshot.Total,
		SampledAt: snapshot.SampledAt,
	})
}

func (s *Server) dnsDeleteCacheEntry(request protocol.Request) protocol.Response {
	s.lifecycleMu.Lock()
	defer s.lifecycleMu.Unlock()
	if s.proxy == nil {
		return protocol.Failure(request.ID, "invalid_state", "proxy engine is not running", nil)
	}
	var params api.DNSDeleteCacheEntryParams
	if err := json.Unmarshal(request.Params, &params); err != nil {
		return protocol.Failure(request.ID, "invalid_params", "invalid DNS cache entry params", nil)
	}
	id := strings.TrimSpace(params.ID)
	if id == "" || len(id) > 128 || strings.ContainsRune(id, 0) {
		return protocol.Failure(request.ID, "invalid_params", "cache entry id is required", nil)
	}
	deleted, ok := s.proxy.DeleteDNSCacheEntry(id)
	if !ok {
		return protocol.Failure(request.ID, "invalid_state", "proxy engine is not running", nil)
	}
	return protocol.Result(request.ID, api.DNSDeleteCacheEntryResult{Deleted: deleted})
}

func (s *Server) dnsRecords(request protocol.Request) protocol.Response {
	s.lifecycleMu.Lock()
	defer s.lifecycleMu.Unlock()
	if s.proxy == nil {
		return protocol.Failure(request.ID, "invalid_state", "proxy engine is not running", nil)
	}
	var params api.DNSRecordsParams
	if len(request.Params) > 0 {
		if err := json.Unmarshal(request.Params, &params); err != nil {
			return protocol.Failure(request.ID, "invalid_params", "invalid DNS records params", nil)
		}
	}
	query, err := parseDNSRecordsQuery(params)
	if err != nil {
		return protocol.Failure(request.ID, "invalid_params", err.Error(), nil)
	}
	page, ok := s.proxy.DNSRecordsPage(query)
	if !ok {
		return protocol.Failure(request.ID, "invalid_state", "proxy engine is not running", nil)
	}
	if page.Records == nil {
		page.Records = []dns.Record{}
	}
	return protocol.Result(request.ID, api.DNSRecordsResult{
		Records:       page.Records,
		Total:         page.Total,
		FilteredTotal: page.FilteredTotal,
		Offset:        page.Offset,
		Limit:         page.Limit,
	})
}

func parseDNSRecordsQuery(params api.DNSRecordsParams) (dns.RecordQuery, error) {
	if params.Offset < 0 {
		return dns.RecordQuery{}, fmt.Errorf("DNS records offset must not be negative")
	}
	if params.Limit < 0 || params.Max < 0 {
		return dns.RecordQuery{}, fmt.Errorf("DNS records limit must not be negative")
	}
	limit := params.Limit
	if limit == 0 {
		limit = params.Max
	}
	if limit > dns.MaxHistoryRecords {
		limit = dns.MaxHistoryRecords
	}
	query := strings.TrimSpace(params.Query)
	if len(query) > 256 || strings.ContainsRune(query, 0) {
		return dns.RecordQuery{}, fmt.Errorf("DNS records query is too long or invalid")
	}
	recordType := strings.ToLower(strings.TrimSpace(params.RecordType))
	switch recordType {
	case "", "all", "a", "aaaa", "other":
	default:
		return dns.RecordQuery{}, fmt.Errorf("DNS records record_type must be all, a, aaaa or other")
	}
	outcome := strings.ToLower(strings.TrimSpace(params.Outcome))
	switch outcome {
	case "", "all", "success", "cached", "failed":
	default:
		return dns.RecordQuery{}, fmt.Errorf("DNS records outcome must be all, success, cached or failed")
	}
	return dns.RecordQuery{
		Offset:     params.Offset,
		Limit:      limit,
		Query:      query,
		RecordType: recordType,
		Outcome:    outcome,
	}, nil
}

func (s *Server) dnsClearRecords(requestID string) protocol.Response {
	s.lifecycleMu.Lock()
	defer s.lifecycleMu.Unlock()
	if s.proxy == nil {
		return protocol.Failure(requestID, "invalid_state", "proxy engine is not running", nil)
	}
	cleared, ok := s.proxy.ClearDNSRecords()
	if !ok {
		return protocol.Failure(requestID, "invalid_state", "proxy engine is not running", nil)
	}
	return protocol.Result(requestID, api.DNSClearRecordsResult{ClearedRecords: cleared})
}

func (s *Server) handleDNSFallback(event dns.FallbackEvent) {
	_ = s.emitEvent(api.EventDNSFallbackRequired, api.DNSFallbackRequiredData{
		Adapter: event.Adapter,
		Policy:  event.Policy,
		Reason:  event.Reason,
	})
}

func (s *Server) activateTun(
	ctx context.Context,
	request protocol.Request,
) protocol.Response {
	s.lifecycleMu.Lock()
	defer s.lifecycleMu.Unlock()
	if s.runtime.Snapshot().State != engineRuntime.StateRunning ||
		s.proxy == nil ||
		s.mode != "tun_tcp_pool" {
		return protocol.Failure(
			request.ID,
			"invalid_state",
			"TUN activation requires a running tun_tcp_pool",
			nil,
		)
	}
	var params api.TunActivateParams
	if err := json.Unmarshal(request.Params, &params); err != nil {
		return protocol.Failure(
			request.ID,
			"invalid_params",
			"TUN activation params are not valid JSON",
			nil,
		)
	}
	if err := s.proxy.SetDNSEgressAdapter(params.DNSEgressAdapter); err != nil {
		return protocol.Failure(
			request.ID,
			"invalid_params",
			"TUN DNS egress adapter is invalid",
			map[string]any{"message": err.Error()},
		)
	}
	primaryConfig, err := s.authorizeTunConfig(params.Config())
	if err != nil {
		return protocol.Failure(
			request.ID,
			"security_policy_rejected",
			"TUN executable is not authorized by the Core security policy",
			map[string]any{"message": err.Error()},
		)
	}
	var fallbackConfig tun.Config
	if strings.TrimSpace(params.IPv4FallbackConfigPath) != "" {
		fallbackConfig, err = s.authorizeTunConfig(params.IPv4FallbackConfig())
		if err != nil {
			return protocol.Failure(
				request.ID,
				"security_policy_rejected",
				"TUN fallback executable is not authorized by the Core security policy",
				map[string]any{"message": err.Error()},
			)
		}
	}
	if params.StrictRoute {
		if !s.identity.Elevated {
			return protocol.Failure(
				request.ID,
				"elevation_required",
				"strict-route WFP DNS exemption requires an elevated Core",
				nil,
			)
		}
		exemption, err := wfp.OpenDNSExemption("", s.adapters)
		if err != nil {
			return protocol.Failure(
				request.ID,
				"wfp_unavailable",
				"could not install the dynamic WFP DNS exemption",
				map[string]any{"message": err.Error()},
			)
		}
		if closeErr := s.closeDNSExemption(); closeErr != nil {
			_ = exemption.Close()
			return protocol.Failure(
				request.ID,
				"wfp_unavailable",
				"could not replace the previous dynamic WFP DNS exemption",
				map[string]any{"message": closeErr.Error()},
			)
		}
		s.dnsExemption = exemption
	}
	status, err := s.tun.Activate(ctx, primaryConfig)
	recoveredStaleAdapter := false
	if err != nil && isStaleTunAdapterError(err) {
		stopCtx, stopCancel := context.WithTimeout(context.Background(), 20*time.Second)
		_, cleanupErr := s.tun.Stop(stopCtx)
		stopCancel()
		if cleanupErr == nil {
			status, err = s.tun.Activate(ctx, primaryConfig)
			if err == nil {
				recoveredStaleAdapter = true
			} else {
				err = errors.Join(errors.New("stale TUN adapter retry failed"), err)
			}
		} else {
			err = errors.Join(errors.New("stale TUN adapter retry cleanup failed"), cleanupErr)
		}
	}
	ipv4OnlyFallback := false
	if err != nil && strings.TrimSpace(params.IPv4FallbackConfigPath) != "" && isIPv6AddressSetupError(err) {
		// The first activation can have created a partial Wintun/TUN state.
		// Stop it completely before asking sing-box to try the IPv4-only file.
		stopCtx, stopCancel := context.WithTimeout(context.Background(), 20*time.Second)
		_, cleanupErr := s.tun.Stop(stopCtx)
		stopCancel()
		if cleanupErr == nil {
			status, err = s.tun.Activate(ctx, fallbackConfig)
			if err == nil {
				ipv4OnlyFallback = true
			} else {
				err = errors.Join(errors.New("IPv4-only TUN retry failed"), err)
			}
		} else {
			err = errors.Join(errors.New("IPv4-only TUN retry cleanup failed"), cleanupErr)
		}
	}
	if err == nil {
		s.activeTunGeneration = status.Generation
		return protocol.Result(request.ID, api.TunLifecycleResult{
			Accepted:              true,
			RecoveredStaleAdapter: recoveredStaleAdapter,
			IPv4OnlyFallback:      ipv4OnlyFallback,
			Tun:                   status,
		})
	}

	stopCtx, stopCancel := context.WithTimeout(
		context.Background(),
		20*time.Second,
	)
	_, tunStopErr := s.tun.Stop(stopCtx)
	stopCancel()
	wfpErr := s.closeDNSExemption()
	proxyCtx, proxyCancel := context.WithTimeout(
		context.Background(),
		5*time.Second,
	)
	proxyStopErr := s.proxy.Stop(proxyCtx)
	proxyCancel()
	s.proxy = nil
	s.mode = ""
	s.adapters = nil
	s.activeTunGeneration = 0
	_, _ = s.runtime.Transition(engineRuntime.StateFailed, "TUN activation failed")
	return protocol.Failure(
		request.ID,
		"tun_failed",
		"could not activate managed TUN lifecycle",
		map[string]any{
			"message": errors.Join(err, tunStopErr, wfpErr, proxyStopErr).Error(),
		},
	)
}

func (s *Server) authorizeTunConfig(config tun.Config) (tun.Config, error) {
	trusted := strings.TrimSpace(s.metadata.TunExecutable)
	if trusted == "" {
		return tun.Config{}, errors.New("trusted sing-box executable policy is unavailable")
	}
	trusted, err := filepath.Abs(trusted)
	if err != nil {
		return tun.Config{}, fmt.Errorf("resolve trusted sing-box executable: %w", err)
	}
	pinnedDigest := strings.TrimSpace(s.metadata.TunExecutableSHA256)
	asserted := strings.TrimSpace(config.Executable)
	if asserted != "" {
		asserted, err = filepath.Abs(asserted)
		if err != nil {
			return tun.Config{}, fmt.Errorf("resolve requested sing-box executable: %w", err)
		}
		if !strings.EqualFold(filepath.Clean(asserted), filepath.Clean(trusted)) && pinnedDigest == "" {
			return tun.Config{}, errors.New("requested sing-box executable does not match the trusted policy")
		}
	}
	// A machine service owns the pinned executable location. The desktop keeps
	// an application-local Core copy for UAC fallback, so its legacy asserted
	// path can legitimately differ after the protected ProgramData deployment.
	// Never execute that asserted path: the service policy path and digest win.
	config.Executable = filepath.Clean(trusted)
	config.ExecutableSHA256 = pinnedDigest
	config.RequireProtectedConfig = config.ExecutableSHA256 != ""
	if config.ExecutableSHA256 != "" && strings.TrimSpace(config.ConfigSHA256) == "" {
		return tun.Config{}, errors.New("pinned sing-box requires a pinned configuration digest")
	}
	return config, nil
}

func isIPv6AddressSetupError(err error) bool {
	if err == nil {
		return false
	}
	value := strings.ToLower(err.Error())
	return strings.Contains(value, "set ipv6 address") ||
		(strings.Contains(value, "ipv6") && strings.Contains(value, "element not found"))
}

func isStaleTunAdapterError(err error) bool {
	if err == nil {
		return false
	}
	value := strings.ToLower(err.Error())
	return strings.Contains(value, "cannot create a file when that file already exists") ||
		(strings.Contains(value, "create adapter") &&
			strings.Contains(value, "open existing adapter") &&
			strings.Contains(value, "element not found")) ||
		strings.Contains(value, "stale linkpilot-tun device still exists")
}

func (s *Server) deactivateTun(
	ctx context.Context,
	requestID string,
) protocol.Response {
	s.lifecycleMu.Lock()
	defer s.lifecycleMu.Unlock()
	statusBefore := s.tun.Status()
	status, err := s.tun.Stop(ctx)
	wfpErr := s.closeDNSExemption()
	if joined := errors.Join(err, wfpErr); joined != nil {
		return protocol.Failure(
			requestID,
			"tun_failed",
			"could not deactivate managed TUN lifecycle",
			map[string]any{"message": joined.Error()},
		)
	}
	s.activeTunGeneration = 0
	return protocol.Result(requestID, api.TunLifecycleResult{
		Accepted: statusBefore.State != tun.StateStopped,
		Tun:      status,
	})
}

func (s *Server) inspectTunState(ctx context.Context, requestID string) protocol.Response {
	result, err := s.inspectTun(ctx)
	if err != nil {
		return protocol.Failure(
			requestID,
			"tun_inspection_failed",
			"could not inspect LinkPilot TUN state",
			map[string]any{"message": err.Error()},
		)
	}
	return protocol.Result(requestID, result)
}

func (s *Server) recoverTunState(ctx context.Context, requestID string) protocol.Response {
	if !s.identity.Elevated {
		return protocol.Failure(
			requestID,
			"elevation_required",
			"清理残留 TUN 需要管理员 Core 服务",
			nil,
		)
	}
	s.lifecycleMu.Lock()
	defer s.lifecycleMu.Unlock()
	state := s.runtime.Snapshot().State
	if state != engineRuntime.StateStopped && state != engineRuntime.StateFailed {
		return protocol.Failure(requestID, "engine_running", "请先停止网络服务", nil)
	}
	if status := s.tun.Status(); status.State != tun.StateStopped {
		return protocol.Failure(requestID, "tun_running", "请先停止 TUN 会话", nil)
	}
	if s.proxy != nil && s.proxy.Running() {
		return protocol.Failure(requestID, "engine_running", "请先停止代理服务", nil)
	}
	if err := s.recoverTun(ctx); err != nil {
		return protocol.Failure(
			requestID,
			"tun_recovery_failed",
			"could not clean stale LinkPilot TUN state",
			map[string]any{"message": err.Error()},
		)
	}
	inspection, err := s.inspectTun(ctx)
	if err != nil {
		return protocol.Failure(
			requestID,
			"tun_inspection_failed",
			"TUN cleanup ran but verification inspection failed",
			map[string]any{"message": err.Error()},
		)
	}
	return protocol.Result(requestID, api.TunRecoverResult{
		Recovered:  true,
		Inspection: inspection,
	})
}

func (s *Server) handleTunLog(message string) {
	_ = s.emitEvent(api.EventLogRecord, api.LogRecordData{
		Component: "sing-box",
		Message:   message,
	})
}

func (s *Server) handleTunUnexpectedExit(status tun.Status) {
	s.lifecycleMu.Lock()
	if status.Generation == 0 || status.Generation != s.activeTunGeneration {
		s.lifecycleMu.Unlock()
		return
	}
	s.activeTunGeneration = 0
	_ = s.closeDNSExemption()
	if s.mode == "tun_tcp_pool" && s.proxy != nil {
		ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
		_ = s.proxy.Stop(ctx)
		cancel()
		s.proxy = nil
		s.mode = ""
		s.adapters = nil
	}
	state := s.runtime.Snapshot().State
	if state == engineRuntime.StateRunning || state == engineRuntime.StateDegraded {
		_, _ = s.runtime.Transition(
			engineRuntime.StateFailed,
			"managed TUN sidecar exited unexpectedly",
		)
	}
	engineState := s.runtime.Snapshot()
	s.lifecycleMu.Unlock()
	_ = s.emitEvent(api.EventTunStateChanged, status)
	_ = s.emitEvent(api.EventEngineStateChanged, engineState)
}

func (s *Server) stopProxyForHostExit() {
	s.lifecycleMu.Lock()
	defer s.lifecycleMu.Unlock()
	tunCtx, tunCancel := context.WithTimeout(context.Background(), 20*time.Second)
	_, _ = s.tun.Stop(tunCtx)
	tunCancel()
	s.activeTunGeneration = 0
	_ = s.closeDNSExemption()
	if s.proxy != nil {
		ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
		_ = s.proxy.Stop(ctx)
		cancel()
	}
	s.proxy = nil
	s.mode = ""
	s.adapters = nil
	state := s.runtime.Snapshot().State
	if state == engineRuntime.StateRunning || state == engineRuntime.StateDegraded {
		_, _ = s.runtime.Transition(engineRuntime.StateStopping, "host exiting")
		_, _ = s.runtime.Transition(engineRuntime.StateStopped, "host exited")
	}
}

func (s *Server) closeDNSExemption() error {
	current := s.dnsExemption
	if current == nil {
		return nil
	}
	if err := current.Close(); err != nil {
		// Close failed, so the session is still open. Keep the reference: every
		// caller aborts on this error, and the next call retries the cleanup
		// instead of stranding the WFP engine handle for the process lifetime.
		return err
	}
	s.dnsExemption = nil
	return nil
}

func (s *Server) uptimeMilliseconds() int64 {
	return time.Since(s.started).Milliseconds()
}

func (s *Server) writeMessage(message any) error {
	s.writeMu.Lock()
	defer s.writeMu.Unlock()
	return s.encoder.Encode(message)
}

func (s *Server) emitEvent(name string, data any) error {
	s.writeMu.Lock()
	defer s.writeMu.Unlock()
	s.eventSeq++
	return s.encoder.Encode(protocol.Notification(s.eventSeq, name, data))
}
