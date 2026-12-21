package headless

import (
	"bytes"
	"encoding/json"
	"image"
	"image/color"
	"image/png"
	"net"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/services"
)

// Phase 1 protocol tests use a temporary LINKPILOT_DATA_DIR (newTestServices) and
// only invalid/no-op parameters for host-mutating methods. Do not add calls
// that start/stop the real engine or TUN, change WFP/firewall/system proxy/
// adapters/DNS/autostart, or otherwise risk disconnecting a cloud-host RDP
// session; use fakes, fixtures, or an isolated test machine instead.

func decodeResult(t *testing.T, msg rpcMessage, out any) {
	t.Helper()
	if msg.Error != nil {
		t.Fatalf("unexpected RPC error: %+v", msg.Error)
	}
	if out == nil {
		return
	}
	if err := json.Unmarshal(msg.Result, out); err != nil {
		t.Fatalf("decode result %s: %v", string(msg.Result), err)
	}
}

func expectRPCError(t *testing.T, msg rpcMessage, code int, kind string) *RPCError {
	t.Helper()
	if msg.Error == nil {
		t.Fatalf("expected RPC error %d, got result %s", code, string(msg.Result))
	}
	if msg.Error.Code != code {
		t.Fatalf("expected error code %d, got %+v", code, msg.Error)
	}
	if kind != "" && msg.Error.Data["kind"] != kind {
		t.Fatalf("expected error kind %q, got %+v", kind, msg.Error.Data)
	}
	return msg.Error
}

func eventTopic(t *testing.T, msg rpcMessage) (string, json.RawMessage) {
	t.Helper()
	if msg.Method != "event" {
		t.Fatalf("expected event notification, got %+v", msg)
	}
	var params struct {
		Topic string          `json:"topic"`
		Data  json.RawMessage `json:"data"`
	}
	if err := json.Unmarshal(msg.Params, &params); err != nil {
		t.Fatalf("decode event params: %v", err)
	}
	return params.Topic, params.Data
}

func (s *testSession) callWithEvents(id int, method string, params any, timeoutMS int) (rpcMessage, []rpcMessage) {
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
	var events []rpcMessage
	for {
		msg := s.read(time.Until(deadline))
		if msg.Method == "event" {
			events = append(events, msg)
			continue
		}
		return msg, events
	}
}

func (s *testSession) waitEvent(topic string, timeout time.Duration) json.RawMessage {
	s.t.Helper()
	deadline := time.Now().Add(timeout)
	for {
		remaining := time.Until(deadline)
		if remaining <= 0 {
			s.t.Fatalf("timed out waiting for event %s", topic)
		}
		msg := s.read(remaining)
		if msg.Method != "event" {
			continue
		}
		got, data := eventTopic(s.t, msg)
		if got == topic {
			return data
		}
	}
}

func containsString(values []string, want string) bool {
	for _, value := range values {
		if value == want {
			return true
		}
	}
	return false
}

func testPNG(t *testing.T) []byte {
	t.Helper()
	img := image.NewRGBA(image.Rect(0, 0, 1, 1))
	img.Set(0, 0, color.RGBA{R: 32, G: 64, B: 128, A: 255})
	var buf bytes.Buffer
	if err := png.Encode(&buf, img); err != nil {
		t.Fatal(err)
	}
	return buf.Bytes()
}

func TestPhase1HandshakeSettingsAppearanceAndHost(t *testing.T) {
	srv, dir := newTestServices(t)
	session := startSession(t, NewServer(srv, nil))
	handshake := session.handshake()

	var hs struct {
		Methods []string `json:"methods"`
		Events  []string `json:"events"`
	}
	decodeResult(t, handshake, &hs)
	for _, method := range []string{
		"settings.update", "engine.start", "engine.stop", "adapter.refresh", "adapter.saveSelection",
		"blockedDomains.add", "blockedDomains.replaceRuntime", "routing.save", "routing.validate",
		"routing.listProcesses", "routing.import", "routing.export", "diagnostics.run", "diagnostics.cancel",
		"diagnostics.nat.run", "diagnostics.nat.servers", "dns.clearCache", "mtu.detect", "tun.preflight", "wfp.repair",
		"appearance.update", "appearance.importWallpaper", "autostart.get", "autostart.set",
		"updater.check", "updater.download", "updater.launchInstaller", "updater.progress",
		"host.openDirectory", "host.openURL", "host.quit", "system.about", "mcp.status", "mcp.enable",
		"mcp.disable", "mcp.pending", "mcp.decide", "ruleSets.list", "ruleSets.entries",
	} {
		if !containsString(hs.Methods, method) {
			t.Fatalf("handshake methods missing %s", method)
		}
	}
	for _, method := range hs.Methods {
		if strings.HasPrefix(method, "ai.") {
			t.Fatalf("handshake must not advertise legacy AI method %s", method)
		}
	}
	for _, topic := range []string{
		"engine.status", "blockedDomains.changed", "logs.changed", "diagnostics.progress",
		"diagnostics.result", "updater.progress", "settings.changed", "appearance.changed",
		"routing.changed", "ruleSets.changed", "nat.changed",
	} {
		if !containsString(hs.Events, topic) {
			t.Fatalf("handshake events missing %s", topic)
		}
	}

	var snapshot struct {
		Settings services.AppSettings `json:"settings"`
	}
	decodeResult(t, session.call(2, "settings.snapshot", nil, 0), &snapshot)
	updatedSettings := snapshot.Settings
	updatedSettings.Language = "zh"
	updateMsg, events := session.callWithEvents(3, "settings.update", map[string]any{
		"settings": updatedSettings, "fields": []string{"language"},
	}, 0)
	var updateResult struct {
		Settings services.AppSettings `json:"settings"`
	}
	decodeResult(t, updateMsg, &updateResult)
	if updateResult.Settings.Language != "zh" {
		t.Fatalf("settings.update did not persist language: %+v", updateResult.Settings)
	}
	sawSettingsEvent := false
	for _, event := range events {
		topic, _ := eventTopic(t, event)
		if topic == "settings.changed" {
			sawSettingsEvent = true
		}
	}
	if !sawSettingsEvent {
		// Inline event emission can also arrive just after the response.
		session.waitEvent("settings.changed", 2*time.Second)
	}
	// A direct service mutation is picked up by the background pump.
	direct := srv.Settings.Get()
	direct.Language = "en"
	if _, err := srv.Settings.UpdateFields(direct, []string{"language"}); err != nil {
		t.Fatalf("direct UpdateFields: %v", err)
	}
	session.waitEvent("settings.changed", 3*time.Second)

	// Invalid field and path redaction.
	badUpdate := session.call(4, "settings.update", map[string]any{
		"settings": updatedSettings, "fields": []string{"not_a_field"},
	}, 0)
	expectRPCError(t, badUpdate, CodeServiceError, "service_error")
	missingImport := session.call(5, "routing.import", map[string]any{"path": filepath.Join(dir, "missing-rules.json")}, 0)
	importErr := expectRPCError(t, missingImport, CodeServiceError, "service_error")
	if strings.Contains(importErr.Message, dir) {
		t.Fatalf("error message leaked local path: %s", importErr.Message)
	}
	if !strings.Contains(importErr.Message, "<data>") && !strings.Contains(importErr.Message, "<temp>") {
		t.Fatalf("error message was not redacted: %s", importErr.Message)
	}

	// Appearance snapshot/update/wallpaper import.
	var appearance struct {
		Payload string `json:"payload"`
	}
	decodeResult(t, session.call(6, "appearance.snapshot", nil, 0), &appearance)
	if !strings.Contains(appearance.Payload, "fluent-solid") {
		t.Fatalf("unexpected appearance snapshot: %q", appearance.Payload)
	}
	appearanceMsg, events := session.callWithEvents(7, "appearance.update", map[string]any{
		"payload": `{"preset":"fluent-solid","material":"mica"}`,
	}, 0)
	decodeResult(t, appearanceMsg, &appearance)
	if !strings.Contains(appearance.Payload, `"material":"mica"`) {
		t.Fatalf("appearance.update result missing material: %q", appearance.Payload)
	}
	sawAppearanceEvent := false
	for _, event := range events {
		if topic, _ := eventTopic(t, event); topic == "appearance.changed" {
			sawAppearanceEvent = true
		}
	}
	if !sawAppearanceEvent {
		session.waitEvent("appearance.changed", 2*time.Second)
	}

	imagePath := filepath.Join(dir, "wallpaper.png")
	if err := os.WriteFile(imagePath, testPNG(t), 0o600); err != nil {
		t.Fatal(err)
	}
	importMsg := session.call(8, "appearance.importWallpaper", map[string]any{
		"path": imagePath, "payload": `{"preset":"glass"}`,
	}, 0)
	decodeResult(t, importMsg, &appearance)
	if !strings.Contains(appearance.Payload, `"backgroundSource":"local"`) ||
		!strings.Contains(appearance.Payload, `"localBackgroundMime":"image/png"`) ||
		!strings.Contains(appearance.Payload, "/linkpilot/appearance/background?v=") {
		t.Fatalf("importWallpaper payload unexpected: %q", appearance.Payload)
	}
	backgrounds, err := os.ReadDir(filepath.Join(dir, "appearance"))
	if err != nil || len(backgrounds) == 0 {
		t.Fatalf("background file not created: entries=%v err=%v", backgrounds, err)
	}
	missingWallpaper := session.call(9, "appearance.importWallpaper", map[string]any{
		"path": filepath.Join(dir, "missing.png"),
	}, 0)
	wallpaperErr := expectRPCError(t, missingWallpaper, CodeServiceError, "service_error")
	if strings.Contains(wallpaperErr.Message, dir) {
		t.Fatalf("wallpaper error leaked local path: %s", wallpaperErr.Message)
	}

	// Host validation and product metadata.
	expectRPCError(t, session.call(10, "host.openDirectory", map[string]any{"path": "relative/dir"}, 0), CodeInvalidParams, "invalid_params")
	expectRPCError(t, session.call(11, "host.openURL", map[string]any{"url": "javascript:alert(1)"}, 0), CodeInvalidParams, "invalid_params")
	expectRPCError(t, session.call(12, "host.openURL", map[string]any{"url": "https://user:pass@example.com"}, 0), CodeInvalidParams, "invalid_params")
	var about struct {
		Name            string `json:"name"`
		Version         string `json:"version"`
		ProtocolVersion int    `json:"protocol_version"`
		Website         string `json:"website"`
		Repository      string `json:"repository"`
		Releases        string `json:"releases"`
		License         string `json:"license"`
	}
	decodeResult(t, session.call(13, "system.about", nil, 0), &about)
	if about.Name != "LinkPilot" || about.Version != services.CurrentVersion || about.ProtocolVersion != ProtocolVersion ||
		about.Website != "https://linkpilot.com" || about.License != "GPL-3.0" || about.Repository == "" || about.Releases == "" {
		t.Fatalf("unexpected about: %+v", about)
	}
	var autostart struct {
		Enabled    bool `json:"enabled"`
		Configured bool `json:"configured"`
	}
	decodeResult(t, session.call(14, "autostart.get", nil, 0), &autostart)
	var progress services.UpdateProgress
	decodeResult(t, session.call(15, "updater.progress", nil, 0), &progress)
	if progress.State == "" {
		t.Fatalf("updater.progress returned empty state: %+v", progress)
	}
	expectRPCError(t, session.call(16, "updater.download", map[string]any{"release": map[string]any{}}, 0), CodeInvalidParams, "invalid_params")
	expectRPCError(t, session.call(17, "updater.launchInstaller", map[string]any{"path": ""}, 0), CodeInvalidParams, "invalid_params")
}

func TestPhase1RoutingRuleSetsAndBlockedDomains(t *testing.T) {
	srv, dir := newTestServices(t)
	session := startSession(t, NewServer(srv, nil))
	session.handshake()

	// Blocked domains add and runtime replacement both emit the direct event.
	addMsg, _ := session.callWithEvents(2, "blockedDomains.add", map[string]any{
		"adapter": "Ethernet", "domain": "added.example.org",
	}, 0)
	if addMsg.Error != nil {
		t.Fatalf("blockedDomains.add: %+v", addMsg.Error)
	}
	session.waitEvent("blockedDomains.changed", 2*time.Second)
	expectRPCError(t, session.call(3, "blockedDomains.add", map[string]any{
		"adapter": "Ethernet", "domain": "bad/domain",
	}, 0), CodeServiceError, "service_error")
	var blocked services.BlockedDomainSnapshot
	decodeResult(t, session.call(4, "blockedDomains.list", nil, 0), &blocked)
	foundAdded := false
	for _, entry := range blocked.Entries {
		if entry.Domain == "added.example.org" {
			foundAdded = true
		}
	}
	if !foundAdded {
		t.Fatalf("added domain missing from list: %+v", blocked.Entries)
	}
	replaceMsg := session.call(5, "blockedDomains.replaceRuntime", map[string]any{
		"entries": []map[string]any{{
			"adapter": "Ethernet", "domain": "runtime.example.com", "permanent": true,
			"expires_at": time.Now().Add(30 * time.Minute).UTC().Format(time.RFC3339),
		}},
	}, 0)
	if replaceMsg.Error != nil {
		t.Fatalf("blockedDomains.replaceRuntime: %+v", replaceMsg.Error)
	}

	// Routing validation, batch preview, save, stale revision, export and import.
	var snapshot services.RoutingSnapshot
	decodeResult(t, session.call(6, "routing.snapshot", nil, 0), &snapshot)
	var validation services.RoutingValidation
	decodeResult(t, session.call(7, "routing.validate", map[string]any{
		"rule": map[string]any{"match_type": "domain", "value": "example.com", "outbound": "direct"}, "existing": []any{},
	}, 0), &validation)
	if !validation.Valid || validation.Rule.Value != "example.com" {
		t.Fatalf("unexpected validation: %+v", validation)
	}
	var duplicateValidation services.RoutingValidation
	decodeResult(t, session.call(8, "routing.validate", map[string]any{
		"rule":     map[string]any{"match_type": "domain", "value": "example.com", "outbound": "direct"},
		"existing": []map[string]any{{"match_type": "domain", "value": "example.com", "outbound": "direct"}},
	}, 0), &duplicateValidation)
	if duplicateValidation.Valid || !duplicateValidation.Duplicate {
		t.Fatalf("expected duplicate validation: %+v", duplicateValidation)
	}
	var preview services.RoutingBatchPreview
	decodeResult(t, session.call(9, "routing.previewBatch", map[string]any{
		"match_type": "domain", "values": []string{"a.example.com", "A.EXAMPLE.COM"}, "outbound": "direct", "existing": []any{},
	}, 0), &preview)
	if preview.AddCount != 1 || preview.DuplicateCount != 1 || len(preview.Items) != 2 {
		t.Fatalf("unexpected preview: %+v", preview)
	}

	rules := []services.RoutingRule{{MatchType: "domain", Value: "blocked.example", Outbound: "reject"}}
	order := []string{"process", "domain", "ip"}
	saveMsg, events := session.callWithEvents(10, "routing.save", map[string]any{"rules": rules, "order": order}, 0)
	var saved services.RoutingSnapshot
	decodeResult(t, saveMsg, &saved)
	if len(saved.Rules) != 1 || saved.Rules[0].Value != "blocked.example" {
		t.Fatalf("routing.save unexpected snapshot: %+v", saved)
	}
	topics := map[string]bool{}
	for _, event := range events {
		topic, _ := eventTopic(t, event)
		topics[topic] = true
	}
	if !topics["routing.changed"] {
		session.waitEvent("routing.changed", 2*time.Second)
	}
	stale := session.call(11, "routing.save", map[string]any{
		"rules": rules, "order": order, "revision": "stale-revision",
	}, 0)
	expectRPCError(t, stale, CodeServiceError, "service_error")

	exportPath := filepath.Join(dir, "export", "rules-backup")
	var exported struct {
		Path string `json:"path"`
	}
	decodeResult(t, session.call(12, "routing.export", map[string]any{
		"rules": rules, "order": order, "path": exportPath,
	}, 0), &exported)
	if !strings.HasSuffix(exported.Path, ".json") {
		t.Fatalf("export path missing .json: %q", exported.Path)
	}
	if _, err := os.Stat(exported.Path); err != nil {
		t.Fatalf("exported file missing: %v", err)
	}
	var imported services.RoutingSnapshot
	decodeResult(t, session.call(13, "routing.import", map[string]any{"path": exported.Path}, 0), &imported)
	if len(imported.Rules) != 1 || imported.Rules[0].Value != "blocked.example" {
		t.Fatalf("routing.import unexpected snapshot: %+v", imported)
	}
	var processes []string
	decodeResult(t, session.call(14, "routing.listProcesses", nil, 0), &processes)
	if processes == nil {
		t.Fatal("routing.listProcesses returned null instead of an array")
	}

	// Rule sets: list, validation and error paths.
	var sets []services.RuleSet
	decodeResult(t, session.call(15, "ruleSets.list", nil, 0), &sets)
	if sets == nil || len(sets) != 0 {
		t.Fatalf("expected empty rule set list, got %+v", sets)
	}
	expectRPCError(t, session.call(16, "ruleSets.entries", map[string]any{"id": ""}, 0), CodeInvalidParams, "invalid_params")
	expectRPCError(t, session.call(17, "ruleSets.entries", map[string]any{"id": "missing"}, 0), CodeServiceError, "service_error")
	expectRPCError(t, session.call(18, "ruleSets.save", map[string]any{
		"sets": []map[string]any{{"id": "bad-set", "name": "", "url": "https://example.com/list.json", "outbound": "direct"}},
	}, 0), CodeServiceError, "service_error")
	expectRPCError(t, session.call(19, "ruleSets.update", map[string]any{"id": "missing"}, 0), CodeServiceError, "service_error")
}

func TestPhase1DiagnosticsNATMTUAndAI(t *testing.T) {
	srv, dir := newTestServices(t)
	session := startSession(t, NewServer(srv, nil))
	session.handshake()

	var latest services.DiagnosticSnapshot
	decodeResult(t, session.call(2, "diagnostics.latest", nil, 0), &latest)
	if latest.State != "idle" || latest.Results == nil {
		t.Fatalf("unexpected diagnostics.latest: %+v", latest)
	}
	var logs services.SupportLogSnapshot
	decodeResult(t, session.call(3, "diagnostics.logs", nil, 0), &logs)
	if logs.Path == "" || !strings.HasPrefix(logs.Path, dir) {
		t.Fatalf("unexpected diagnostics.logs: %+v", logs)
	}
	var exportedLogs struct {
		Path string `json:"path"`
	}
	decodeResult(t, session.call(4, "diagnostics.exportLogs", map[string]any{"path": filepath.Join(dir, "exported", "support")}, 0), &exportedLogs)
	if !strings.HasSuffix(exportedLogs.Path, ".log") {
		t.Fatalf("exported log path missing extension: %q", exportedLogs.Path)
	}
	if _, err := os.Stat(exportedLogs.Path); err != nil {
		t.Fatalf("exported log missing: %v", err)
	}
	expectRPCError(t, session.call(5, "diagnostics.run", map[string]any{}, 8000), CodeServiceError, "service_error")
	var cancelled services.DiagnosticSnapshot
	decodeResult(t, session.call(6, "diagnostics.cancel", nil, 0), &cancelled)
	if cancelled.State == "" {
		t.Fatalf("diagnostics.cancel returned empty snapshot")
	}

	// NAT server CRUD and result baseline.
	var servers services.NATServerSnapshot
	decodeResult(t, session.call(7, "diagnostics.nat.servers", nil, 0), &servers)
	if len(servers.Servers) != 3 || servers.SelectedID != "auto" {
		t.Fatalf("unexpected default NAT servers: %+v", servers)
	}
	var added services.NATServerSnapshot
	decodeResult(t, session.call(8, "diagnostics.nat.addServer", map[string]any{
		"name": "Test STUN", "address": "stun.example.com:3478",
	}, 0), &added)
	if len(added.Servers) != 4 {
		t.Fatalf("custom NAT server not added: %+v", added)
	}
	customID := ""
	for _, server := range added.Servers {
		if server.Name == "Test STUN" {
			customID = server.ID
		}
	}
	if customID == "" {
		t.Fatalf("custom NAT server missing id: %+v", added.Servers)
	}
	expectRPCError(t, session.call(9, "diagnostics.nat.addServer", map[string]any{
		"name": "Bad", "address": "not an address",
	}, 0), CodeServiceError, "service_error")
	expectRPCError(t, session.call(10, "diagnostics.nat.selectServer", map[string]any{"id": "missing"}, 0), CodeServiceError, "service_error")
	var selected services.NATServerSnapshot
	decodeResult(t, session.call(11, "diagnostics.nat.selectServer", map[string]any{"id": customID}, 0), &selected)
	if selected.SelectedID != customID {
		t.Fatalf("NAT server not selected: %+v", selected)
	}
	var removed services.NATServerSnapshot
	decodeResult(t, session.call(12, "diagnostics.nat.removeServer", map[string]any{"id": customID}, 0), &removed)
	if len(removed.Servers) != 3 {
		t.Fatalf("NAT server not removed: %+v", removed)
	}
	var reset services.NATServerSnapshot
	decodeResult(t, session.call(13, "diagnostics.nat.resetServers", nil, 0), &reset)
	if len(reset.Servers) != 3 || reset.SelectedID != "auto" {
		t.Fatalf("NAT servers not reset: %+v", reset)
	}
	var natLatest services.NATDetectionResult
	decodeResult(t, session.call(14, "diagnostics.nat.latest", nil, 0), &natLatest)
	if natLatest.State == "" {
		t.Fatalf("empty nat.latest: %+v", natLatest)
	}
	expectRPCError(t, session.call(15, "diagnostics.nat.run", map[string]any{"adapter_id": ""}, 0), CodeInvalidParams, "invalid_params")
	expectRPCError(t, session.call(16, "diagnostics.nat.run", map[string]any{"adapter_id": "no-such-adapter"}, 8000), CodeServiceError, "service_error")
	var natCancelled services.NATDetectionResult
	decodeResult(t, session.call(17, "diagnostics.nat.cancel", nil, 0), &natCancelled)
	_ = natCancelled

	// MTU validation and cancel.
	expectRPCError(t, session.call(18, "mtu.current", map[string]any{}, 0), CodeInvalidParams, "invalid_params")
	expectRPCError(t, session.call(19, "mtu.detect", map[string]any{"adapter_id": "", "target": "223.5.5.5"}, 0), CodeInvalidParams, "invalid_params")
	expectRPCError(t, session.call(20, "mtu.detect", map[string]any{"adapter_id": "no-such", "target": "not-an-ip"}, 0), CodeServiceError, "service_error")
	expectRPCError(t, session.call(21, "mtu.apply", map[string]any{}, 0), CodeInvalidParams, "invalid_params")
	expectRPCError(t, session.call(22, "mtu.restore", map[string]any{"adapter_id": ""}, 0), CodeInvalidParams, "invalid_params")
	cancelMTU := session.call(23, "mtu.cancel", nil, 0)
	if cancelMTU.Error != nil {
		t.Fatalf("mtu.cancel: %+v", cancelMTU.Error)
	}
	var tunLatest services.TunPreflightSnapshot
	decodeResult(t, session.call(24, "tun.latest", nil, 0), &tunLatest)
	if tunLatest.Issues == nil {
		t.Fatalf("tun.latest issues must be an array: %+v", tunLatest)
	}

	// MCP is exposed independently of the legacy AI assistant switch.
	_, _ = srv.Settings.UpdateFields(services.AppSettings{AIEnabled: false}, []string{"ai_enabled"})
	var mcpStatus services.AIMCPStatus
	decodeResult(t, session.call(25, "mcp.status", nil, 0), &mcpStatus)
	if mcpStatus.Enabled {
		t.Fatalf("MCP unexpectedly enabled: %+v", mcpStatus)
	}
	var pending []services.MCPPendingApproval
	decodeResult(t, session.call(26, "mcp.pending", nil, 0), &pending)
	if pending == nil || len(pending) != 0 {
		t.Fatalf("pending must be a non-nil empty array: %+v", pending)
	}
	expectRPCError(t, session.call(27, "mcp.enable", map[string]any{"port": 80}, 0), CodeServiceError, "service_error")
	expectRPCError(t, session.call(28, "mcp.decide", map[string]any{"id": ""}, 0), CodeInvalidParams, "invalid_params")
	expectRPCError(t, session.call(29, "mcp.decide", map[string]any{"id": "missing"}, 0), CodeServiceError, "service_error")
	listener, listenErr := net.Listen("tcp4", "127.0.0.1:0")
	if listenErr != nil {
		t.Fatal(listenErr)
	}
	port := listener.Addr().(*net.TCPAddr).Port
	listener.Close()
	var enableMCP rpcMessage
	enableMCP = session.call(30, "mcp.enable", map[string]any{"port": port, "read_only": true}, 0)
	if enableMCP.Error != nil {
		t.Fatalf("mcp.enable while ai_enabled=false: %+v", enableMCP.Error)
	}
	var connection services.AIMCPConnection
	decodeResult(t, enableMCP, &connection)
	if !connection.Status.Enabled || connection.Token == "" || !strings.Contains(connection.Status.URL, "127.0.0.1") {
		t.Fatalf("unexpected MCP connection: %+v", connection)
	}
	var disableMCP rpcMessage
	disableMCP = session.call(31, "mcp.disable", nil, 0)
	if disableMCP.Error != nil {
		t.Fatalf("mcp.disable: %+v", disableMCP.Error)
	}
	decodeResult(t, session.call(32, "mcp.status", nil, 0), &mcpStatus)
	if mcpStatus.Enabled {
		t.Fatalf("MCP still enabled after disable: %+v", mcpStatus)
	}
}

func TestPhase1DNSClearCache(t *testing.T) {
	srv, dir := newTestServices(t)
	cacheDir := filepath.Join(dir, "cache")
	if err := os.MkdirAll(cacheDir, 0o700); err != nil {
		t.Fatal(err)
	}
	storePath := filepath.Join(cacheDir, "sing-box.db")
	if err := os.WriteFile(storePath, []byte("cached"), 0o600); err != nil {
		t.Fatal(err)
	}
	session := startSession(t, NewServer(srv, nil))
	session.handshake()

	var result struct {
		MemoryCleared     int  `json:"memory_cleared"`
		PersistentCleared bool `json:"persistent_cleared"`
		PersistentPending bool `json:"persistent_pending"`
		TunRunning        bool `json:"tun_running"`
	}
	decodeResult(t, session.call(2, "dns.clearCache", nil, 0), &result)
	if result.MemoryCleared != 0 || !result.PersistentCleared || result.PersistentPending || result.TunRunning {
		t.Fatalf("dns.clearCache result = %+v", result)
	}
	if _, err := os.Stat(storePath); !os.IsNotExist(err) {
		t.Fatalf("sing-box store was not removed: %v", err)
	}
}

func TestHostQuitEndsServe(t *testing.T) {
	srv, _ := newTestServices(t)
	session := startSession(t, NewServer(srv, nil))
	session.handshake()
	msg := session.call(2, "host.quit", nil, 0)
	if msg.Error != nil {
		t.Fatalf("host.quit: %+v", msg.Error)
	}
	select {
	case err := <-session.done:
		if err != nil {
			t.Fatalf("Serve returned error after host.quit: %v", err)
		}
	case <-time.After(5 * time.Second):
		t.Fatal("Serve did not stop after host.quit")
	}
}
