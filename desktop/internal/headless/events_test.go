package headless

import (
	"bytes"
	"encoding/json"
	"io"
	"strings"
	"sync"
	"testing"
	"time"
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
