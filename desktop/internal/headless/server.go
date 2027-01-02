package headless

import (
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"runtime"
	"sort"
	"sync"
	"sync/atomic"
	"time"
)

// ProtocolVersion is the JSONL IPC contract version shared by the Go backend
// and the Rust UI. Bump it for any incompatible request/response shape change.
const (
	ProtocolVersion = 1
	BackendVersion  = "0.2.0-cpui-phase1"

	// MaxRequestBytes bounds one incoming JSONL line. Large payloads (logs,
	// exports, update packages) are passed by file path instead.
	MaxRequestBytes = 8 << 20
	DefaultTimeout  = 15 * time.Second
	MaxTimeout      = 120 * time.Second
)

// JSON-RPC 2.0 style error codes. Domain-specific codes use the
// implementation-defined -32000..-32099 range.
const (
	CodeParseError        = -32700
	CodeInvalidRequest    = -32600
	CodeMethodNotFound    = -32601
	CodeInvalidParams     = -32602
	CodeInternalError     = -32603
	CodeTimeout           = -32000
	CodeProtocolMismatch  = -32002
	CodeHandshakeRequired = -32003
	CodeEngineUnavailable = -32010
	CodeServiceError      = -32011
	CodeCanceled          = -32800
)

var errLineTooLong = errors.New("jsonl line exceeds MaxRequestBytes")

// RPCError is the structured error object returned in a response.
type RPCError struct {
	Code    int            `json:"code"`
	Message string         `json:"message"`
	Data    map[string]any `json:"data,omitempty"`
}

func (e *RPCError) Error() string {
	if e == nil {
		return ""
	}
	return fmt.Sprintf("rpc error %d: %s", e.Code, e.Message)
}

func rpcError(code int, kind, message string, extra map[string]any) *RPCError {
	data := map[string]any{"kind": kind}
	for key, value := range extra {
		data[key] = value
	}
	return &RPCError{Code: code, Message: message, Data: data}
}

// Request is one JSONL request. A missing or null id marks a notification.
type Request struct {
	JSONRPC   string          `json:"jsonrpc"`
	ID        json.RawMessage `json:"id"`
	Method    string          `json:"method"`
	Params    json.RawMessage `json:"params,omitempty"`
	TimeoutMS int             `json:"timeout_ms,omitempty"`
}

type response struct {
	JSONRPC string          `json:"jsonrpc"`
	ID      json.RawMessage `json:"id"`
	Result  any             `json:"result,omitempty"`
	Error   *RPCError       `json:"error,omitempty"`
}

// EventParams is the params object of an event notification.
type EventParams struct {
	Topic     string `json:"topic"`
	Seq       uint64 `json:"seq"`
	Data      any    `json:"data"`
	EmittedAt string `json:"emitted_at"`
}

type eventNotification struct {
	JSONRPC string      `json:"jsonrpc"`
	Method  string      `json:"method"`
	Params  EventParams `json:"params"`
}

type methodHandler func(ctx context.Context, params json.RawMessage) (any, *RPCError, func())

// Server serves the LinkPilot JSON-RPC/JSONL protocol over any reader/writer pair.
// stdin/stdout are used in production; tests use io.Pipe.
type Server struct {
	services  *Services
	startedAt time.Time
	logf      func(format string, args ...any)
	extra     map[string]methodHandler

	writerMu sync.Mutex
	writer   io.Writer

	seq atomic.Uint64

	cancelMu sync.Mutex
	cancels  map[string]context.CancelFunc

	wg           sync.WaitGroup
	handshaked   atomic.Bool
	shutdownOnce sync.Once
	shutdownCh   chan struct{}

	trackMu  sync.Mutex
	lastKeys map[string]string

	pollMu sync.Mutex
	poll   eventPollState

	now func() time.Time

	logRateMu   sync.Mutex
	logRateSeen map[string]time.Time
}

// NewServer creates a server around the given service graph.
func NewServer(services *Services, logf func(format string, args ...any)) *Server {
	if logf == nil {
		logf = func(string, ...any) {}
	}
	return &Server{
		services:   services,
		startedAt:  time.Now().UTC(),
		logf:       logf,
		cancels:    map[string]context.CancelFunc{},
		shutdownCh: make(chan struct{}),
		lastKeys:   map[string]string{},
		now:        time.Now,
	}
}

// RequestShutdown asks Serve to stop as if system.shutdown had been received.
// It is used by updater.launchInstaller and host.quit.
func (s *Server) RequestShutdown() {
	s.requestShutdown()
}

// SupportedMethods returns the protocol method whitelist in sorted order.
func (s *Server) SupportedMethods() []string {
	methods := []string{
		"adapter.list",
		"adapter.refresh",
		"adapter.saveSelection",
		"appearance.importWallpaper",
		"appearance.load",
		"appearance.snapshot",
		"appearance.update",
		"autostart.get",
		"autostart.set",
		"blockedDomains.add",
		"blockedDomains.clear",
		"blockedDomains.list",
		"blockedDomains.remove",
		"blockedDomains.replaceRuntime",
		"diagnostics.cancel",
		"diagnostics.exportLogs",
		"diagnostics.latest",
		"diagnostics.logs",
		"diagnostics.openLogDirectory",
		"diagnostics.run",
		"dns.cacheEntries",
		"dns.clearCache",
		"dns.clearRecords",
		"dns.deleteCacheEntry",
		"dns.exportRecords",
		"dns.records",
		"dns.status",
		"dns.testResolve",
		"engine.connections",
		"engine.exportTrafficStats",
		"engine.hotspot.adapters",
		"engine.hotspot.preferences",
		"engine.hotspot.savePreferences",
		"engine.hotspot.sessionConfig",
		"engine.hotspot.start",
		"engine.hotspot.status",
		"engine.hotspot.stop",
		"engine.restart",
		"engine.saveScheduling",
		"engine.snapshot",
		"engine.steamCdn.setEnabled",
		"engine.steamCdn.status",
		"engine.start",
		"engine.stop",
		"engine.trafficStats",
		"engine.trayStatus",
		"host.openDirectory",
		"host.openURL",
		"host.quit",
		"mcp.decide",
		"mcp.disable",
		"mcp.enable",
		"mcp.pending",
		"mcp.status",
		"mtu.apply",
		"mtu.cancel",
		"mtu.current",
		"mtu.detect",
		"mtu.restore",
		"network.diagnose",
		"network.repair",
		"plugins.applyConfig",
		"plugins.applyRules",
		"plugins.catalog",
		"plugins.checkUpdates",
		"plugins.configure",
		"plugins.disable",
		"plugins.enable",
		"plugins.inspect",
		"plugins.install",
		"plugins.installFromRepository",
		"plugins.list",
		"plugins.logs",
		"plugins.previewConfig",
		"plugins.previewRules",
		"plugins.previewUninstall",
		"plugins.previewUrlRewrite",
		"plugins.refreshRepositories",
		"plugins.repositories",
		"plugins.repositoryAdd",
		"plugins.repositoryRemove",
		"plugins.restoreConfig",
		"plugins.trustKey",
		"plugins.trustedKeys",
		"plugins.uninstall",
		"plugins.untrustKey",
		"plugins.upgradeFromRepository",
		"routing.analyze",
		"routing.diff",
		"routing.export",
		"routing.import",
		"routing.listProcessChoices",
		"routing.listProcesses",
		"routing.previewBatch",
		"routing.save",
		"routing.simulate",
		"routing.snapshot",
		"routing.testMatch",
		"routing.validate",
		"ruleSets.entries",
		"ruleSets.list",
		"ruleSets.save",
		"ruleSets.update",
		"settings.setAutoStartEngine",
		"settings.setAutostart",
		"settings.snapshot",
		"settings.update",
		"system.about",
		"system.handshake",
		"system.ping",
		"system.shutdown",
		"tun.latest",
		"tun.preflight",
		"updater.backups",
		"updater.check",
		"updater.clearHistory",
		"updater.deleteBackup",
		"updater.download",
		"updater.healthCheck",
		"updater.history",
		"updater.launchInstaller",
		"updater.partials",
		"updater.progress",
		"updater.recoveryStatus",
		"updater.restoreBackup",
		"wfp.repair",
	}
	sort.Strings(methods)
	return methods
}

// SupportedEvents returns the event topics this server can push.
func (s *Server) SupportedEvents() []string {
	topics := []string{
		"appearance.changed",
		"blockedDomains.changed",
		"diagnostics.progress",
		"diagnostics.result",
		"engine.status",
		"logs.changed",
		"logs.entry",
		"routing.changed",
		"ruleSets.changed",
		"settings.changed",
		"updater.progress",
	}
	sort.Strings(topics)
	return topics
}

// Emit pushes a JSON-RPC notification to the peer. Safe for concurrent use.
func (s *Server) Emit(topic string, data any) {
	notification := eventNotification{
		JSONRPC: "2.0",
		Method:  "event",
		Params: EventParams{
			Topic:     topic,
			Seq:       s.seq.Add(1),
			Data:      data,
			EmittedAt: time.Now().UTC().Format(time.RFC3339Nano),
		},
	}
	if err := s.writeJSON(notification); err != nil {
		s.logf("headless: emit %s failed: %v", topic, err)
	}
}

type lineResult struct {
	line []byte
	err  error
}

// Serve reads requests until the input closes, system.shutdown is handled, or
// ctx is canceled. Handlers run concurrently so cancellation notifications can
// be processed while a slow call is in flight.
func (s *Server) Serve(ctx context.Context, r io.Reader, w io.Writer) error {
	s.writerMu.Lock()
	s.writer = w
	s.writerMu.Unlock()

	pumpCtx, stopPump := context.WithCancel(ctx)
	defer stopPump()
	s.startEventPump(pumpCtx)
	s.startLogEventForwarder(pumpCtx)

	lines := make(chan lineResult)
	go func() {
		reader := bufio.NewReaderSize(r, 64*1024)
		for {
			line, err := readLine(reader, MaxRequestBytes)
			select {
			case lines <- lineResult{line: line, err: err}:
			case <-ctx.Done():
				return
			}
			if err != nil {
				if errors.Is(err, errLineTooLong) {
					// The oversized line has been drained; keep serving.
					continue
				}
				return
			}
		}
	}()

	for {
		select {
		case <-ctx.Done():
			s.cancelAll()
			s.waitHandlers(3 * time.Second)
			return ctx.Err()
		case <-s.shutdownCh:
			s.cancelAll()
			s.waitHandlers(5 * time.Second)
			return nil
		case next := <-lines:
			if len(next.line) > 0 {
				s.handleLine(ctx, next.line)
			}
			if next.err != nil {
				if errors.Is(next.err, io.EOF) {
					s.cancelAll()
					s.waitHandlers(5 * time.Second)
					return nil
				}
				if errors.Is(next.err, errLineTooLong) {
					s.writeError(json.RawMessage("null"), rpcError(
						CodeInvalidRequest, "request_too_large",
						fmt.Sprintf("request line exceeds %d bytes", MaxRequestBytes), nil,
					))
					continue
				}
				return next.err
			}
		}
	}
}

func (s *Server) waitHandlers(timeout time.Duration) {
	done := make(chan struct{})
	go func() {
		s.wg.Wait()
		close(done)
	}()
	select {
	case <-done:
	case <-time.After(timeout):
		s.logf("headless: timed out waiting for in-flight requests")
	}
}

func readLine(reader *bufio.Reader, limit int) ([]byte, error) {
	var buf []byte
	tooLong := false
	for {
		fragment, err := reader.ReadSlice('\n')
		if !tooLong {
			if len(buf)+len(fragment) > limit {
				tooLong = true
				buf = nil
			} else {
				buf = append(buf, fragment...)
			}
		}
		if errors.Is(err, bufio.ErrBufferFull) {
			continue
		}
		if tooLong {
			if err == nil || errors.Is(err, io.EOF) {
				return nil, errLineTooLong
			}
			return nil, err
		}
		if err != nil {
			return bytes.TrimRight(buf, "\r\n"), err
		}
		return bytes.TrimRight(buf, "\r\n"), nil
	}
}

func (s *Server) handleLine(parent context.Context, line []byte) {
	line = bytes.TrimSpace(line)
	if len(line) == 0 {
		return
	}
	var req Request
	if err := json.Unmarshal(line, &req); err != nil {
		s.writeError(json.RawMessage("null"), rpcError(
			CodeParseError, "parse_error", "invalid JSON: "+err.Error(), nil,
		))
		return
	}
	idKey, isNotification := canonicalID(req.ID)
	if isNotification {
		if req.Method == "$/cancel" {
			s.handleCancel(req.Params)
			return
		}
		// Unknown notifications are ignored, as JSON-RPC 2.0 requires.
		return
	}
	if req.JSONRPC != "2.0" {
		s.writeError(req.ID, rpcError(CodeInvalidRequest, "invalid_request", `jsonrpc must be "2.0"`, nil))
		return
	}
	if req.Method == "" {
		s.writeError(req.ID, rpcError(CodeInvalidRequest, "invalid_request", "method is required", nil))
		return
	}

	timeout := DefaultTimeout
	if req.TimeoutMS > 0 {
		timeout = time.Duration(req.TimeoutMS) * time.Millisecond
		if timeout > MaxTimeout {
			timeout = MaxTimeout
		}
	}
	ctx, cancel := context.WithTimeout(parent, timeout)
	s.cancelMu.Lock()
	s.cancels[idKey] = cancel
	s.cancelMu.Unlock()

	s.wg.Add(1)
	go func() {
		defer s.wg.Done()
		defer func() {
			s.cancelMu.Lock()
			delete(s.cancels, idKey)
			s.cancelMu.Unlock()
			cancel()
		}()
		defer func() {
			if recovered := recover(); recovered != nil {
				s.logf("headless: panic handling %s: %v", req.Method, recovered)
				s.writeError(req.ID, rpcError(CodeInternalError, "panic", fmt.Sprint(recovered), nil))
			}
		}()

		result, rpcErr, after := s.dispatch(ctx, &req)
		if rpcErr == nil && ctx.Err() != nil {
			rpcErr = contextRPCError(ctx)
		}
		if rpcErr != nil {
			s.writeError(req.ID, rpcErr)
		} else {
			s.writeJSON(response{JSONRPC: "2.0", ID: req.ID, Result: result})
		}
		if after != nil {
			after()
		}
	}()
}

func canonicalID(id json.RawMessage) (string, bool) {
	trimmed := bytes.TrimSpace(id)
	if len(trimmed) == 0 || bytes.Equal(trimmed, []byte("null")) {
		return "", true
	}
	return string(trimmed), false
}

func (s *Server) handleCancel(params json.RawMessage) {
	var payload struct {
		ID json.RawMessage `json:"id"`
	}
	if err := json.Unmarshal(params, &payload); err != nil {
		return
	}
	key, isNotification := canonicalID(payload.ID)
	if isNotification {
		return
	}
	s.cancelMu.Lock()
	cancel := s.cancels[key]
	s.cancelMu.Unlock()
	if cancel != nil {
		cancel()
	}
}

func (s *Server) cancelAll() {
	s.cancelMu.Lock()
	cancels := make([]context.CancelFunc, 0, len(s.cancels))
	for _, cancel := range s.cancels {
		cancels = append(cancels, cancel)
	}
	s.cancelMu.Unlock()
	for _, cancel := range cancels {
		cancel()
	}
}

func (s *Server) requestShutdown() {
	s.shutdownOnce.Do(func() {
		close(s.shutdownCh)
	})
}

func contextRPCError(ctx context.Context) *RPCError {
	if errors.Is(ctx.Err(), context.DeadlineExceeded) {
		return rpcError(CodeTimeout, "timeout", "request timed out", nil)
	}
	return rpcError(CodeCanceled, "canceled", "request was canceled", nil)
}

func (s *Server) writeError(id json.RawMessage, rpcErr *RPCError) {
	if len(id) == 0 {
		id = json.RawMessage("null")
	}
	if err := s.writeJSON(response{JSONRPC: "2.0", ID: id, Error: rpcErr}); err != nil {
		s.logf("headless: write error response failed: %v", err)
	}
}

func (s *Server) writeJSON(value any) error {
	data, err := json.Marshal(value)
	if err != nil {
		return err
	}
	data = append(data, '\n')
	s.writerMu.Lock()
	defer s.writerMu.Unlock()
	if s.writer == nil {
		return errors.New("headless: no writer")
	}
	_, err = s.writer.Write(data)
	return err
}

func decodeParams(raw json.RawMessage, out any) *RPCError {
	trimmed := bytes.TrimSpace(raw)
	if len(trimmed) == 0 || bytes.Equal(trimmed, []byte("null")) {
		return nil
	}
	if err := json.Unmarshal(trimmed, out); err != nil {
		return rpcError(CodeInvalidParams, "invalid_params", "invalid params: "+err.Error(), nil)
	}
	return nil
}

func contextOrServiceError(ctx context.Context, err error, kind, service string) *RPCError {
	if ctx.Err() != nil {
		return contextRPCError(ctx)
	}
	return rpcError(CodeServiceError, kind, err.Error(), map[string]any{"service": service})
}

func (s *Server) dispatch(ctx context.Context, req *Request) (any, *RPCError, func()) {
	if !s.handshaked.Load() {
		switch req.Method {
		case "system.handshake", "system.ping", "system.shutdown":
		default:
			return nil, rpcError(CodeHandshakeRequired, "handshake_required",
				"system.handshake must succeed before calling "+req.Method, nil), nil
		}
	}

	if handler, ok := s.extra[req.Method]; ok {
		return handler(ctx, req.Params)
	}
	if result, rpcErr, after, handled := s.dispatchPhase1(ctx, req); handled {
		return result, rpcErr, after
	}

	switch req.Method {
	case "system.handshake":
		return s.handleHandshake(req.Params)
	case "system.ping":
		return map[string]any{
			"pong":      true,
			"timestamp": time.Now().UTC().Format(time.RFC3339Nano),
		}, nil, nil
	case "system.shutdown":
		return map[string]any{"ok": true}, nil, s.requestShutdown
	case "settings.snapshot":
		return s.handleSettingsSnapshot(req.Params)
	case "engine.snapshot":
		return s.handleEngineSnapshot(ctx, req.Params)
	case "adapter.list":
		return s.handleAdapterList(ctx, req.Params)
	case "blockedDomains.list":
		return s.handleBlockedDomainsList(ctx, req.Params)
	case "blockedDomains.remove":
		return s.handleBlockedDomainsRemove(ctx, req.Params)
	case "blockedDomains.clear":
		return s.handleBlockedDomainsClear(ctx, req.Params)
	case "routing.snapshot":
		return s.handleRoutingSnapshot(ctx, req.Params)
	case "appearance.load":
		return s.handleAppearanceLoad(ctx, req.Params)
	default:
		return nil, rpcError(CodeMethodNotFound, "method_not_found", "unknown method: "+req.Method, nil), nil
	}
}

func (s *Server) handleHandshake(params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		ClientName      string `json:"client_name"`
		ClientVersion   string `json:"client_version"`
		ProtocolVersion int    `json:"protocol_version"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	if payload.ProtocolVersion != ProtocolVersion {
		return nil, rpcError(
			CodeProtocolMismatch, "protocol_mismatch",
			fmt.Sprintf("unsupported protocol_version %d; backend speaks %d", payload.ProtocolVersion, ProtocolVersion),
			map[string]any{
				"supported":        []int{ProtocolVersion},
				"protocol_version": ProtocolVersion,
			},
		), nil
	}
	s.handshaked.Store(true)
	s.seedEventBaselines()
	configPath := ""
	if s.services != nil && s.services.Settings != nil {
		configPath = s.services.Settings.ConfigPath()
	}
	return map[string]any{
		"protocol_version": ProtocolVersion,
		"backend_version":  BackendVersion,
		"go_version":       runtime.Version(),
		"os":               runtime.GOOS,
		"arch":             runtime.GOARCH,
		"pid":              currentPID(),
		"started_at":       s.startedAt.Format(time.RFC3339Nano),
		"methods":          s.SupportedMethods(),
		"events":           s.SupportedEvents(),
		"config_path":      configPath,
	}, nil, nil
}

func (s *Server) handleSettingsSnapshot(params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	settings := s.services.Settings
	result := map[string]any{
		"config_path": settings.ConfigPath(),
		"settings":    settings.Get(),
	}
	if err := settings.StartupError(); err != nil {
		result["startup_error"] = err.Error()
		result["startup_error_path"] = settings.StartupErrorPath()
	}
	return result, nil, nil
}

func (s *Server) handleEngineSnapshot(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	snapshot, err := s.services.Engine.Snapshot()
	if err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, rpcError(CodeEngineUnavailable, "engine_unavailable", err.Error(), map[string]any{
			"service": "engine",
		}), nil
	}
	return snapshot, nil, nil
}

func (s *Server) handleAdapterList(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	adapters, err := s.services.Adapters.List()
	if err != nil {
		return nil, contextOrServiceError(ctx, err, "service_error", "adapters"), nil
	}
	return map[string]any{"adapters": adapters}, nil, nil
}

func (s *Server) handleBlockedDomainsList(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	snapshot, err := s.services.BlockedDomains.List()
	if err != nil {
		return nil, contextOrServiceError(ctx, err, "service_error", "blocked_domains"), nil
	}
	return snapshot, nil, nil
}

func (s *Server) handleBlockedDomainsRemove(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Adapter string `json:"adapter"`
		Domain  string `json:"domain"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	if payload.Adapter == "" || payload.Domain == "" {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "adapter and domain are required", nil), nil
	}
	if err := s.services.BlockedDomains.Remove(payload.Adapter, payload.Domain); err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, rpcError(CodeServiceError, "service_error", err.Error(), map[string]any{"service": "blocked_domains"}), nil
	}
	return map[string]any{"ok": true}, nil, s.emitBlockedDomains
}

func (s *Server) handleBlockedDomainsClear(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	if err := s.services.BlockedDomains.Clear(); err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, rpcError(CodeServiceError, "service_error", err.Error(), map[string]any{"service": "blocked_domains"}), nil
	}
	return map[string]any{"ok": true}, nil, s.emitBlockedDomains
}

func (s *Server) emitBlockedDomains() {
	snapshot, err := s.services.BlockedDomains.List()
	if err != nil {
		s.logf("headless: list blocked domains after mutation: %v", err)
		return
	}
	s.Emit("blockedDomains.changed", snapshot)
}

func (s *Server) handleRoutingSnapshot(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	snapshot, err := s.routingSnapshot()
	if err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, rpcError(CodeServiceError, "service_error", err.Error(), map[string]any{"service": "routing"}), nil
	}
	return snapshot, nil, nil
}

func (s *Server) handleAppearanceLoad(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	payload, err := s.services.Appearance.Load()
	if err != nil {
		return nil, contextOrServiceError(ctx, err, "service_error", "appearance"), nil
	}
	return map[string]any{"payload": payload}, nil, nil
}
