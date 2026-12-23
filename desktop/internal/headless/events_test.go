package headless

import (
	"bytes"
	"encoding/json"
	"io"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/services"
)

func TestTrackEventSkipsUnchangedAndBuildsOutsideLock(t *testing.T) {
	server := NewServer(nil, nil)
	server.writer = io.Discard
	calls := 0
	// First observation is a silent baseline and must not build a payload.
	server.trackEvent("test.topic", "key-1", func() any {
		calls++
		return map[string]any{"value": 1}
	})
	if calls != 0 {
		t.Fatalf("baseline observation built payload: calls=%d", calls)
	}
	server.trackEvent("test.topic", "key-1", func() any {
		calls++
		return map[string]any{"value": 2}
	})
	if calls != 0 {
		t.Fatalf("unchanged observation built payload: calls=%d", calls)
	}
	server.trackEvent("test.topic", "key-2", func() any {
		calls++
		return map[string]any{"value": 3}
	})
	if calls != 1 {
		t.Fatalf("changed observation expected one payload build, got %d", calls)
	}

	// A slow data closure must not hold trackMu.
	fast := NewServer(nil, nil)
	fast.writer = io.Discard
	fast.trackEvent("test.topic", "baseline", nil)
	started := make(chan struct{})
	release := make(chan struct{})
	done := make(chan struct{})
	go func() {
		fast.trackEvent("test.topic", "slow", func() any {
			close(started)
			<-release
			return "slow"
		})
		close(done)
	}()
	<-started
	locked := make(chan struct{})
	go func() {
		fast.trackEvent("other.topic", "baseline", nil)
		fast.trackMu.Lock()
		fast.trackMu.Unlock()
		close(locked)
	}()
	select {
	case <-locked:
	case <-time.After(time.Second):
		t.Fatal("trackMu remained held while data closure ran")
	}
	close(release)
	select {
	case <-done:
	case <-time.After(time.Second):
		t.Fatal("trackEvent did not finish after data closure returned")
	}
}

type lockedBuffer struct {
	mu  sync.Mutex
	buf bytes.Buffer
}

func (b *lockedBuffer) Write(p []byte) (int, error) {
	b.mu.Lock()
	defer b.mu.Unlock()
	return b.buf.Write(p)
}

func (b *lockedBuffer) String() string {
	b.mu.Lock()
	defer b.mu.Unlock()
	return b.buf.String()
}

func TestEventPollStateSkipsUnchangedAndEmitsChanges(t *testing.T) {
	srv, _ := newTestServices(t)
	server := NewServer(srv, nil)
	out := &lockedBuffer{}
	server.writerMu.Lock()
	server.writer = out
	server.writerMu.Unlock()
	server.handshaked.Store(true)
	server.seedEventBaselines()

	server.pollEventState()
	server.pollEngineStatus()
	server.pollEngineStatus()
	if out.String() != "" {
		t.Fatalf("unchanged poll emitted events:\n%s", out.String())
	}

	direct := srv.Settings.Get()
	direct.Language = "zh"
	if _, err := srv.Settings.UpdateFields(direct, []string{"language"}); err != nil {
		t.Fatalf("UpdateFields: %v", err)
	}
	server.pollEventState()
	server.pollEventState()
	var topics []string
	for _, line := range strings.Split(strings.TrimSpace(out.String()), "\n") {
		if line == "" {
			continue
		}
		var event struct {
			Params struct {
				Topic string `json:"topic"`
			} `json:"params"`
		}
		if err := json.Unmarshal([]byte(line), &event); err != nil {
			t.Fatalf("invalid event line %q: %v", line, err)
		}
		topics = append(topics, event.Params.Topic)
	}
	settingsEvents := 0
	for _, topic := range topics {
		if topic == "settings.changed" {
			settingsEvents++
		}
	}
	if settingsEvents != 1 {
		t.Fatalf("expected exactly one settings.changed event, got %v", topics)
	}

	before := out.String()
	if _, err := srv.Appearance.Save(`{"preset":"fluent-solid","material":"acrylic"}`); err != nil {
		t.Fatalf("Appearance.Save: %v", err)
	}
	server.pollEventState()
	server.pollEventState()
	after := out.String()
	if strings.Count(after, `"topic":"appearance.changed"`) != 1 || !strings.HasPrefix(after, before) {
		t.Fatalf("expected one appearance.changed event after save, got:\n%s", after)
	}
}

func TestLogsChangedCoalescesRapidWrites(t *testing.T) {
	srv, _ := newTestServices(t)
	server := NewServer(srv, nil)
	out := &lockedBuffer{}
	server.writerMu.Lock()
	server.writer = out
	server.writerMu.Unlock()
	now := time.Date(2026, 7, 31, 10, 0, 0, 0, time.UTC)
	server.now = func() time.Time { return now }
	server.handshaked.Store(true)
	server.seedEventBaselines()

	server.pollEventState()
	if out.String() != "" {
		t.Fatalf("unchanged poll emitted events:\n%s", out.String())
	}
	if !srv.SupportLogs.Start("proxy", []string{"Ethernet"}, nil) {
		t.Fatal("expected a log session")
	}
	server.pollEventState()
	server.pollEventState()
	if got := strings.Count(out.String(), `"topic":"logs.changed"`); got != 1 {
		t.Fatalf("expected one immediate logs.changed event, got %d:\n%s", got, out.String())
	}

	srv.SupportLogs.RecordEvent("engine", "started", map[string]any{"mode": "proxy"})
	server.pollEventState()
	if got := strings.Count(out.String(), `"topic":"logs.changed"`); got != 1 {
		t.Fatalf("rapid logs.changed was not coalesced, got %d:\n%s", got, out.String())
	}
	now = now.Add(logsChangedMinInterval)
	server.pollEventState()
	server.pollEventState()
	if got := strings.Count(out.String(), `"topic":"logs.changed"`); got != 2 {
		t.Fatalf("expected coalesced logs.changed after interval, got %d:\n%s", got, out.String())
	}
	if !strings.Contains(out.String(), `"modified_at"`) || !strings.Contains(out.String(), `"size"`) {
		t.Fatalf("logs.changed lost legacy payload fields:\n%s", out.String())
	}
	srv.SupportLogs.Finish("test")
}

func TestAcceptLogEntryFiltersNoisyAndDuplicateRecords(t *testing.T) {
	server := NewServer(nil, nil)
	now := time.Date(2026, 7, 31, 10, 0, 0, 0, time.UTC)
	server.now = func() time.Time { return now }
	record := services.SupportLogRecord{
		Time: now, Level: "info", Source: "engine", Event: "started", Message: "engine.started mode=proxy",
	}
	if !server.acceptLogEntry(record) {
		t.Fatal("first log entry was rejected")
	}
	if server.acceptLogEntry(record) {
		t.Fatal("duplicate log entry was not deduplicated")
	}
	noisy := []services.SupportLogRecord{
		{Source: "performance", Event: "throughput_sample", Level: "info", Message: "sample"},
		{Source: "steam_cdn", Event: "runtime", Level: "info", Message: "runtime"},
		{Source: "tun_connectivity", Event: "watchdog_check", Level: "info", Message: "ok"},
	}
	for _, entry := range noisy {
		if server.acceptLogEntry(entry) {
			t.Fatalf("noisy record was accepted: %+v", entry)
		}
	}
	watchdogFailure := services.SupportLogRecord{
		Source: "tun_connectivity", Event: "watchdog_check", Level: "error", Message: "watchdog failed",
	}
	if !server.acceptLogEntry(watchdogFailure) {
		t.Fatal("failed watchdog check should be reported")
	}
	now = now.Add(logEntryDedupeWindow)
	if !server.acceptLogEntry(record) {
		t.Fatal("entry should be accepted again after dedupe window")
	}
}

func TestLogsEntryEventDeliveredWithStructuredPayload(t *testing.T) {
	srv, _ := newTestServices(t)
	session := startSession(t, NewServer(srv, nil))
	session.handshake()
	if !srv.SupportLogs.Start("proxy", []string{"Ethernet"}, nil) {
		t.Fatal("expected a log session")
	}
	srv.SupportLogs.RecordEvent("engine", "start_failed", map[string]any{
		"message": "绑定失败", "mode": "proxy", "token": "secret-value",
	})
	data := session.waitEvent("logs.entry", 3*time.Second)
	var entry struct {
		Time    string `json:"time"`
		Level   string `json:"level"`
		Source  string `json:"source"`
		Event   string `json:"event"`
		Message string `json:"message"`
	}
	if err := json.Unmarshal(data, &entry); err != nil {
		t.Fatalf("decode logs.entry: %v (%s)", err, data)
	}
	if entry.Time == "" || entry.Level != "error" || entry.Source != "engine" || entry.Event != "start_failed" {
		t.Fatalf("unexpected logs.entry payload: %+v", entry)
	}
	if !strings.Contains(entry.Message, "engine.start_failed") || strings.Contains(entry.Message, "secret-value") {
		t.Fatalf("unexpected logs.entry message: %q", entry.Message)
	}
	srv.SupportLogs.Finish("test")
}
