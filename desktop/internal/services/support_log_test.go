package services

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
	"unicode/utf8"
)

func TestSupportLogKeepsThreeSessionsAndRedactsSecrets(t *testing.T) {
	path := filepath.Join(t.TempDir(), "logs", "app.log")
	store := newSupportLogStore(path)
	for index := 0; index < 4; index++ {
		if !store.Start("proxy", []string{"Ethernet"}, map[string]any{
			"token": "secret-value",
			"path":  `C:\Users\Alice\LinkPilot`,
		}) {
			t.Fatal("expected a new log session")
		}
		store.RecordEvent("test", "complete", map[string]any{"index": index})
		store.Finish("test")
	}
	snapshot := store.Snapshot()
	if len(snapshot.Sessions) != 3 {
		t.Fatalf("expected 3 sessions, got %d", len(snapshot.Sessions))
	}
	data, err := store.Raw()
	if err != nil {
		t.Fatal(err)
	}
	text := string(data)
	if strings.Contains(text, "secret-value") || strings.Contains(text, `C:\Users\Alice`) {
		t.Fatalf("sensitive value was not redacted: %s", text)
	}
	if !strings.Contains(text, "[REDACTED]") || !strings.Contains(text, `%USERPROFILE%`) {
		t.Fatalf("redaction markers missing: %s", text)
	}
}

func TestSupportLogEnforcesFiveMiBLimit(t *testing.T) {
	path := filepath.Join(t.TempDir(), "app.log")
	content := supportLogMarker + " id=large | started=2026-07-31T09:00:00+08:00 | mode=test ===\n" +
		"selected_adapters=Ethernet\n" + strings.Repeat("x", supportLogMaxBytes+4096)
	if err := os.WriteFile(path, []byte(content), 0o600); err != nil {
		t.Fatal(err)
	}
	store := newSupportLogStore(path)
	info, err := os.Stat(path)
	if err != nil {
		t.Fatal(err)
	}
	if info.Size() > supportLogMaxBytes {
		t.Fatalf("log size %d exceeds %d", info.Size(), supportLogMaxBytes)
	}
	data, _ := store.Raw()
	if !strings.Contains(string(data), supportLogTruncated) {
		t.Fatal("expected truncation marker")
	}
}

func TestSupportLogAggregatesRepeatedEvents(t *testing.T) {
	path := filepath.Join(t.TempDir(), "app.log")
	store := newSupportLogStore(path)
	now := time.Date(2026, 7, 31, 10, 0, 0, 0, time.Local)
	store.now = func() time.Time { return now }
	if !store.Start("proxy", []string{"Ethernet"}, nil) {
		t.Fatal("expected a new log session")
	}
	for index := 0; index < 3; index++ {
		store.Record("event [socket-bind] ready", false)
	}
	store.Finish("test")

	data, err := store.Raw()
	if err != nil {
		t.Fatal(err)
	}
	text := string(data)
	if strings.Count(text, "[socket-bind] ready") != 1 {
		t.Fatalf("expected one retained event, got: %s", text)
	}
	if !strings.Contains(text, "socket-bind ready") {
		t.Fatalf("expected an aggregation summary, got: %s", text)
	}
}

func TestSupportLogRateLimitsCoreConnectFailures(t *testing.T) {
	path := filepath.Join(t.TempDir(), "app.log")
	store := newSupportLogStore(path)
	now := time.Date(2026, 7, 31, 10, 0, 0, 0, time.Local)
	store.now = func() time.Time { return now }
	var published int
	unsubscribe := store.Subscribe(func(SupportLogRecord) { published++ })
	defer unsubscribe()
	if !store.Start("proxy", []string{"Ethernet"}, nil) {
		t.Fatal("expected a new log session")
	}
	store.Record(`[Core/proxy] connect_failed target="10.0.0.2:443" http_status=502`, false)
	store.Record(`[Core/proxy] connect_failed target="10.0.0.2:443" http_status=502`, false)
	store.Record(`[Core/proxy] connect_failed target="10.0.0.2:443" socks_reply=5`, false)
	now = now.Add(11 * time.Second)
	store.Record(`[Core/proxy] connect_failed target="10.0.0.2:443" socks_reply=5`, false)
	store.Record(`[Core/proxy] connect_failed target="10.0.0.2:443" socks_reply=5`, false)
	store.Finish("test")

	data, err := store.Raw()
	if err != nil {
		t.Fatal(err)
	}
	text := string(data)
	if got := strings.Count(text, "[Core/proxy] connect_failed"); got != 2 {
		t.Fatalf("expected one retained connect_failed line per 10s window, got %d: %s", got, text)
	}
	if got := strings.Count(text, "[日志聚合] 出站连通失败在 10 秒窗口内重复"); got != 2 {
		t.Fatalf("expected two aggregation summaries, got %d: %s", got, text)
	}
	if !strings.Contains(text, "重复 2 次") || !strings.Contains(text, "重复 1 次") {
		t.Fatalf("unexpected aggregation counts: %s", text)
	}
	if published != 2 {
		t.Fatalf("expected only retained entries to be published, got %d", published)
	}
}

func TestSupportLogPublishesStructuredRecords(t *testing.T) {
	path := filepath.Join(t.TempDir(), "logs", "app.log")
	store := newSupportLogStore(path)
	now := time.Date(2026, 7, 31, 10, 0, 0, 0, time.Local)
	store.now = func() time.Time { return now }
	var records []SupportLogRecord
	unsubscribe := store.Subscribe(func(record SupportLogRecord) {
		records = append(records, record)
	})

	// Writes while no session is active do not notify.
	store.RecordEvent("engine", "started", map[string]any{"mode": "proxy"})
	if len(records) != 0 {
		t.Fatalf("inactive record notified observers: %+v", records)
	}
	if !store.Start("proxy", []string{"Ethernet"}, nil) {
		t.Fatal("expected a new log session")
	}
	store.RecordEvent("engine", "started", map[string]any{
		"mode": "proxy", "adapters": []string{"Ethernet"},
	})
	store.Record(`[Core/sing-box] connect failed for C:\Users\alice\LinkPilot token=secret`, false)
	store.Record("routine non-key line", false)

	if len(records) != 2 {
		t.Fatalf("expected 2 structured records, got %+v", records)
	}
	started := records[0]
	if !started.Time.Equal(now) || started.Level != "info" || started.Source != "engine" ||
		started.Event != "started" || started.Message != "engine.started mode=proxy" {
		t.Fatalf("unexpected started record: %+v", started)
	}
	failure := records[1]
	if failure.Level != "error" || failure.Source != "Core/sing-box" || failure.Event != "" {
		t.Fatalf("unexpected failure record: %+v", failure)
	}
	if strings.Contains(failure.Message, "secret") || strings.Contains(failure.Message, `C:\Users\alice`) ||
		!strings.Contains(failure.Message, "[REDACTED]") || !strings.Contains(failure.Message, "%USERPROFILE%") {
		t.Fatalf("failure record was not sanitized: %q", failure.Message)
	}

	store.Finish("test")
	unsubscribe()
	if !store.Start("proxy", []string{"Ethernet"}, nil) {
		t.Fatal("expected a new log session")
	}
	store.RecordEvent("engine", "stopped", map[string]any{"mode": "proxy"})
	if len(records) != 2 {
		t.Fatalf("unsubscribed observer was still notified: %+v", records)
	}
	store.Finish("test")
}

func TestSupportLogWritesChineseAdapterAndErrorTextAsUTF8(t *testing.T) {
	path := filepath.Join(t.TempDir(), "app.log")
	store := newSupportLogStore(path)
	if !store.Start("tun", []string{"以太网"}, nil) {
		t.Fatal("expected a new log session")
	}
	store.RecordEvent("tun_preflight", "completed", map[string]any{
		"message": "网卡绑定失败：Element not found",
	})
	store.Finish("失败")
	data, err := store.Raw()
	if err != nil {
		t.Fatal(err)
	}
	if !utf8.Valid(data) || !strings.Contains(string(data), "以太网") || !strings.Contains(string(data), "网卡绑定失败") {
		t.Fatalf("support log is not valid UTF-8 or lost Chinese text: %q", string(data))
	}
}
