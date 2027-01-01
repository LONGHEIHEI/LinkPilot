package headless

import (
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/services"
)

type rpcMessage struct {
	JSONRPC string          `json:"jsonrpc"`
	ID      json.RawMessage `json:"id"`
	Method  string          `json:"method"`
	Result  json.RawMessage `json:"result"`
	Error   *RPCError       `json:"error"`
	Params  json.RawMessage `json:"params"`
}

type testSession struct {
	t       *testing.T
	input   *io.PipeWriter
	server  *Server
	cancel  context.CancelFunc
	done    chan error
	replies chan rpcMessage
}

func startSession(t *testing.T, srv *Server) *testSession {
	t.Helper()
	inReader, inWriter := io.Pipe()
	outReader, outWriter := io.Pipe()
	ctx, cancel := context.WithCancel(context.Background())
	done := make(chan error, 1)
	go func() {
		done <- srv.Serve(ctx, inReader, outWriter)
		_ = outWriter.Close()
	}()
	replies := make(chan rpcMessage, 64)
	go func() {
		scanner := bufio.NewScanner(outReader)
		scanner.Buffer(make([]byte, 64*1024), MaxRequestBytes+1024)
		for scanner.Scan() {
			line := strings.TrimSpace(scanner.Text())
			if line == "" {
				continue
			}
			var msg rpcMessage
			if err := json.Unmarshal([]byte(line), &msg); err != nil {
				t.Errorf("server wrote invalid JSON: %q: %v", line, err)
				continue
			}
			replies <- msg
		}
	}()
	session := &testSession{t: t, input: inWriter, server: srv, cancel: cancel, done: done, replies: replies}
	t.Cleanup(func() {
		cancel()
		_ = inWriter.Close()
	})
	return session
}

func (s *testSession) sendRaw(line string) {
	s.t.Helper()
	if _, err := io.WriteString(s.input, line+"\n"); err != nil {
		s.t.Fatalf("write request: %v", err)
	}
}

func (s *testSession) send(value any) {
	s.t.Helper()
	data, err := json.Marshal(value)
	if err != nil {
		s.t.Fatalf("marshal request: %v", err)
	}
	s.sendRaw(string(data))
}

func (s *testSession) read(timeout time.Duration) rpcMessage {
	s.t.Helper()
	select {
	case msg := <-s.replies:
		return msg
	case <-time.After(timeout):
		s.t.Fatalf("timed out waiting for server message after %s", timeout)
		return rpcMessage{}
	}
}

func (s *testSession) call(id int, method string, params any, timeoutMS int) rpcMessage {
	s.t.Helper()
	req := map[string]any{"jsonrpc": "2.0", "id": id, "method": method}
	if params != nil {
		req["params"] = params
	}
	if timeoutMS > 0 {
		req["timeout_ms"] = timeoutMS
	}
	s.send(req)
	deadline := time.Now().Add(10 * time.Second)
	for {
		msg := s.read(time.Until(deadline))
		// Background state events may interleave with a response; callers that
		// assert on events use read() directly.
		if msg.Method == "event" {
			continue
		}
		return msg
	}
}

func (s *testSession) handshake() rpcMessage {
	s.t.Helper()
	msg := s.call(1, "system.handshake", map[string]any{
		"client_name": "headless-test", "client_version": "0.0.0", "protocol_version": ProtocolVersion,
	}, 0)
	if msg.Error != nil {
		s.t.Fatalf("handshake failed: %+v", msg.Error)
	}
	return msg
}

func newTestServices(t *testing.T) (*Services, string) {
	t.Helper()
	dir := t.TempDir()
	t.Setenv("LINKPILOT_DATA_DIR", dir)
	// Keep headless tests isolated from any locally built engine binary so
	// "Core unavailable" assertions are deterministic.
	t.Setenv("LINKPILOT_ENGINE_PATH", filepath.Join(dir, "missing-linkpilot-engine.exe"))
	defaults := services.DefaultSettings()
	defaults.Language = "en"
	defaults.Mode = "proxy"
	defaults.SOCKSPort = 12345
	defaults.HTTPPort = 12346
	settingsData, err := json.MarshalIndent(defaults, "", "  ")
	if err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dir, "settings.json"), settingsData, 0o600); err != nil {
		t.Fatal(err)
	}
	expiry := time.Now().Add(30 * time.Minute).Unix()
	blocked := map[string]map[string]float64{
		"Ethernet": {"ads.example.com": float64(expiry), "tracker.example.net": float64(expiry)},
	}
	blockedData, err := json.Marshal(blocked)
	if err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dir, "blocked_domains.json"), blockedData, 0o600); err != nil {
		t.Fatal(err)
	}
	appearance := `{"version":1,"settings":{"preset":"fluent-solid"}}`
	if err := os.WriteFile(filepath.Join(dir, "appearance.json"), []byte(appearance), 0o600); err != nil {
		t.Fatal(err)
	}

	srv := NewServices()
	t.Cleanup(srv.Shutdown)
	return srv, dir
}

func TestHandshakeAndPreHandshakeGuard(t *testing.T) {
	srv, _ := newTestServices(t)
	session := startSession(t, NewServer(srv, nil))

	// A method before handshake is rejected with a structured error.
	early := session.call(7, "settings.snapshot", nil, 0)
	if early.Error == nil || early.Error.Code != CodeHandshakeRequired {
		t.Fatalf("expected handshake_required, got %+v", early)
	}
	if string(early.ID) != "7" {
		t.Fatalf("id not echoed: %s", early.ID)
	}

	// Version mismatch is rejected with supported versions in data.
	bad := session.call(8, "system.handshake", map[string]any{"protocol_version": 99}, 0)
	if bad.Error == nil || bad.Error.Code != CodeProtocolMismatch {
		t.Fatalf("expected protocol_mismatch, got %+v", bad)
	}
	if bad.Error.Data["kind"] != "protocol_mismatch" {
		t.Fatalf("missing structured kind: %+v", bad.Error.Data)
	}

	ok := session.handshake()
	var result struct {
		ProtocolVersion int      `json:"protocol_version"`
		BackendVersion  string   `json:"backend_version"`
		GoVersion       string   `json:"go_version"`
		PID             int      `json:"pid"`
		Methods         []string `json:"methods"`
		Events          []string `json:"events"`
	}
	if err := json.Unmarshal(ok.Result, &result); err != nil {
		t.Fatal(err)
	}
	if result.ProtocolVersion != ProtocolVersion || result.BackendVersion == "" || result.GoVersion == "" || result.PID == 0 {
		t.Fatalf("unexpected handshake result: %+v", result)
	}
	for _, method := range []string{"settings.snapshot", "engine.snapshot", "adapter.list", "blockedDomains.list", "routing.snapshot"} {
		found := false
		for _, entry := range result.Methods {
			if entry == method {
				found = true
				break
			}
		}
		if !found {
			t.Fatalf("handshake methods missing %s: %v", method, result.Methods)
		}
	}
}

func TestRealServiceSnapshots(t *testing.T) {
	srv, dir := newTestServices(t)
	session := startSession(t, NewServer(srv, nil))
	session.handshake()

	settingsMsg := session.call(2, "settings.snapshot", nil, 0)
	if settingsMsg.Error != nil {
		t.Fatalf("settings.snapshot: %+v", settingsMsg.Error)
	}
	var settingsResult struct {
		ConfigPath string               `json:"config_path"`
		Settings   services.AppSettings `json:"settings"`
		Migration  json.RawMessage      `json:"migration"`
	}
	if err := json.Unmarshal(settingsMsg.Result, &settingsResult); err != nil {
		t.Fatal(err)
	}
	if len(settingsResult.Migration) != 0 {
		t.Fatalf("settings.snapshot must not expose legacy migration state: %s", settingsResult.Migration)
	}
	if settingsResult.Settings.Language != "en" || settingsResult.Settings.Mode != "proxy" || settingsResult.Settings.SOCKSPort != 12345 {
		t.Fatalf("settings not read from real file: %+v", settingsResult.Settings)
	}
	if !strings.HasPrefix(settingsResult.ConfigPath, dir) {
		t.Fatalf("config path %q outside temp data dir %q", settingsResult.ConfigPath, dir)
	}

	blockedMsg := session.call(3, "blockedDomains.list", nil, 0)
	if blockedMsg.Error != nil {
		t.Fatalf("blockedDomains.list: %+v", blockedMsg.Error)
	}
	var blocked services.BlockedDomainSnapshot
	if err := json.Unmarshal(blockedMsg.Result, &blocked); err != nil {
		t.Fatal(err)
	}
	if len(blocked.Entries) != 2 {
		t.Fatalf("expected 2 blocked domains from fixture, got %+v", blocked.Entries)
	}

	adapterMsg := session.call(4, "adapter.list", nil, 0)
	if adapterMsg.Error != nil {
		t.Fatalf("adapter.list: %+v", adapterMsg.Error)
	}
	var adapterResult struct {
		Adapters []services.AdapterView `json:"adapters"`
	}
	if err := json.Unmarshal(adapterMsg.Result, &adapterResult); err != nil {
		t.Fatal(err)
	}
	if adapterResult.Adapters == nil {
		t.Fatal("adapter.list must return an array, not null")
	}

	routingMsg := session.call(5, "routing.snapshot", nil, 0)
	if routingMsg.Error != nil {
		t.Fatalf("routing.snapshot: %+v", routingMsg.Error)
	}
	var routing services.RoutingSnapshot
	if err := json.Unmarshal(routingMsg.Result, &routing); err != nil {
		t.Fatal(err)
	}
	if routing.Revision == "" || len(routing.Outbounds) == 0 {
		t.Fatalf("unexpected routing snapshot: %+v", routing)
	}

	appearanceMsg := session.call(6, "appearance.load", nil, 0)
	if appearanceMsg.Error != nil {
		t.Fatalf("appearance.load: %+v", appearanceMsg.Error)
	}
	var appearance struct {
		Payload string `json:"payload"`
	}
	if err := json.Unmarshal(appearanceMsg.Result, &appearance); err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(appearance.Payload, "fluent-solid") {
		t.Fatalf("appearance payload missing fixture preset: %q", appearance.Payload)
	}

	// engine.snapshot depends on the LinkPilotCore service. In an environment
	// without it the call must fail with the structured engine_unavailable
	// error rather than crash or hang the protocol.
	engineMsg := session.call(9, "engine.snapshot", nil, 12000)
	if engineMsg.Error != nil {
		if engineMsg.Error.Code != CodeEngineUnavailable || engineMsg.Error.Data["kind"] != "engine_unavailable" {
			t.Fatalf("unexpected engine.snapshot error: %+v", engineMsg.Error)
		}
	} else {
		var snapshot services.EngineSnapshot
		if err := json.Unmarshal(engineMsg.Result, &snapshot); err != nil {
			t.Fatal(err)
		}
		if snapshot.Mode != "proxy" {
			t.Fatalf("engine snapshot did not read settings mode: %+v", snapshot)
		}
	}
}

func TestEngineSnapshotAdapterRateWireContract(t *testing.T) {
	snapshot := services.EngineSnapshot{
		Phase: "running",
		Mode:  "proxy",
		Adapters: []services.AdapterRuntime{{
			ID:            "Ethernet",
			DownloadBPS:   4096,
			UploadBPS:     1024,
			RateAvailable: true,
			Connections:   1,
			BytesDown:     3072,
			BytesUp:       768,
			HealthState:   "healthy",
		}},
	}
	var out bytes.Buffer
	srv := &Server{writer: &out}
	if err := srv.writeJSON(response{JSONRPC: "2.0", ID: json.RawMessage("1"), Result: snapshot}); err != nil {
		t.Fatal(err)
	}
	var envelope struct {
		Result struct {
			Adapters []map[string]any `json:"adapters"`
		} `json:"result"`
	}
	if err := json.Unmarshal(out.Bytes(), &envelope); err != nil {
		t.Fatal(err)
	}
	if len(envelope.Result.Adapters) != 1 {
		t.Fatalf("unexpected adapters payload: %s", out.Bytes())
	}
	adapter := envelope.Result.Adapters[0]
	if adapter["id"] != "Ethernet" || adapter["download_bps"] != float64(4096) ||
		adapter["upload_bps"] != float64(1024) || adapter["rate_available"] != true {
		t.Fatalf("headless engine.snapshot adapter mapping missing rate fields: %s", out.Bytes())
	}
}

func TestBlockedDomainsMutationAndEvents(t *testing.T) {
	srv, dir := newTestServices(t)
	session := startSession(t, NewServer(srv, nil))
	session.handshake()

	removeMsg := session.call(2, "blockedDomains.remove", map[string]any{
		"adapter": "Ethernet", "domain": "ADS.example.com.",
	}, 0)
	if removeMsg.Error != nil {
		t.Fatalf("blockedDomains.remove: %+v", removeMsg.Error)
	}
	event := session.read(5 * time.Second)
	if event.Method != "event" {
		t.Fatalf("expected event notification, got %+v", event)
	}
	var params struct {
		Topic string          `json:"topic"`
		Seq   uint64          `json:"seq"`
		Data  json.RawMessage `json:"data"`
	}
	if err := json.Unmarshal(event.Params, &params); err != nil {
		t.Fatal(err)
	}
	if params.Topic != "blockedDomains.changed" || params.Seq != 1 {
		t.Fatalf("unexpected event params: %+v", params)
	}
	var snapshot services.BlockedDomainSnapshot
	if err := json.Unmarshal(params.Data, &snapshot); err != nil {
		t.Fatal(err)
	}
	if len(snapshot.Entries) != 1 || snapshot.Entries[0].Domain != "tracker.example.net" {
		t.Fatalf("unexpected snapshot after remove: %+v", snapshot.Entries)
	}

	// Invalid params return invalid_params.
	invalid := session.call(3, "blockedDomains.remove", map[string]any{"adapter": "Ethernet"}, 0)
	if invalid.Error == nil || invalid.Error.Code != CodeInvalidParams {
		t.Fatalf("expected invalid_params, got %+v", invalid)
	}

	// Persistent file reflects the removal.
	data, err := os.ReadFile(filepath.Join(dir, "blocked_domains.json"))
	if err != nil {
		t.Fatal(err)
	}
	if strings.Contains(string(data), "ads.example.com") {
		t.Fatalf("removed domain still on disk: %s", data)
	}

	clearMsg := session.call(4, "blockedDomains.clear", nil, 0)
	if clearMsg.Error != nil {
		t.Fatalf("blockedDomains.clear: %+v", clearMsg.Error)
	}
	cleared := session.read(5 * time.Second)
	if cleared.Method != "event" {
		t.Fatalf("expected clear event, got %+v", cleared)
	}
	if err := json.Unmarshal(cleared.Params, &params); err != nil {
		t.Fatal(err)
	}
	if params.Seq != 2 {
		t.Fatalf("expected seq 2, got %d", params.Seq)
	}
}

func TestErrorHandlingTimeoutAndCancel(t *testing.T) {
	srv, _ := newTestServices(t)
	server := NewServer(srv, nil)
	server.extra = map[string]methodHandler{
		"test.slow": func(ctx context.Context, _ json.RawMessage) (any, *RPCError, func()) {
			select {
			case <-ctx.Done():
			case <-time.After(2 * time.Second):
			}
			if ctx.Err() != nil {
				return nil, contextRPCError(ctx), nil
			}
			return map[string]any{"done": true}, nil, nil
		},
	}
	session := startSession(t, server)
	session.handshake()

	session.sendRaw("{not json")
	parseErr := session.read(5 * time.Second)
	if parseErr.Error == nil || parseErr.Error.Code != CodeParseError || string(parseErr.ID) != "null" {
		t.Fatalf("expected parse_error with null id, got %+v", parseErr)
	}

	unknown := session.call(2, "does.not.exist", nil, 0)
	if unknown.Error == nil || unknown.Error.Code != CodeMethodNotFound {
		t.Fatalf("expected method_not_found, got %+v", unknown)
	}

	// Per-request timeout_ms produces a structured timeout error.
	started := time.Now()
	timedOut := session.call(3, "test.slow", nil, 80)
	if timedOut.Error == nil || timedOut.Error.Code != CodeTimeout {
		t.Fatalf("expected timeout error, got %+v", timedOut)
	}
	if elapsed := time.Since(started); elapsed > time.Second {
		t.Fatalf("timeout took too long: %s", elapsed)
	}

	// A $/cancel notification cancels the in-flight request by id.
	slowID := 4
	session.send(map[string]any{"jsonrpc": "2.0", "id": slowID, "method": "test.slow", "timeout_ms": 5000})
	time.Sleep(30 * time.Millisecond)
	session.send(map[string]any{"jsonrpc": "2.0", "method": "$/cancel", "params": map[string]any{"id": slowID}})
	canceled := session.read(5 * time.Second)
	if canceled.Error == nil || canceled.Error.Code != CodeCanceled {
		t.Fatalf("expected canceled error, got %+v", canceled)
	}
	if string(canceled.ID) != fmt.Sprint(slowID) {
		t.Fatalf("canceled response id = %s", canceled.ID)
	}

	// Pending requests fail cleanly when stdin reaches EOF.
	_ = session.input.Close()
	select {
	case err := <-session.done:
		if err != nil {
			t.Fatalf("Serve returned error on EOF: %v", err)
		}
	case <-time.After(5 * time.Second):
		t.Fatal("Serve did not stop on EOF")
	}
}

func TestSystemShutdownEndsServe(t *testing.T) {
	srv, _ := newTestServices(t)
	session := startSession(t, NewServer(srv, nil))
	session.handshake()
	msg := session.call(2, "system.shutdown", nil, 0)
	if msg.Error != nil {
		t.Fatalf("system.shutdown: %+v", msg.Error)
	}
	select {
	case err := <-session.done:
		if err != nil {
			t.Fatalf("Serve returned error after shutdown: %v", err)
		}
	case <-time.After(5 * time.Second):
		t.Fatal("Serve did not stop after system.shutdown")
	}
}

func TestLineTooLongIsRejectedThenProtocolContinues(t *testing.T) {
	srv, _ := newTestServices(t)
	session := startSession(t, NewServer(srv, nil))
	oversized := `{"jsonrpc":"2.0","id":1,"method":"system.ping","params":{"pad":"` +
		strings.Repeat("x", MaxRequestBytes+16) + `"}}`
	session.sendRaw(oversized)
	msg := session.read(10 * time.Second)
	if msg.Error == nil || msg.Error.Data["kind"] != "request_too_large" {
		t.Fatalf("expected request_too_large, got %+v", msg)
	}
	pong := session.call(2, "system.ping", nil, 0)
	if pong.Error != nil {
		t.Fatalf("ping after oversized line failed: %+v", pong.Error)
	}
}
