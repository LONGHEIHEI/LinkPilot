package headless

import (
	"testing"
)

func TestEngineRestartRejectsUnknownModeWithoutChangingSettings(t *testing.T) {
	srv, _ := newTestServices(t)
	session := startSession(t, NewServer(srv, nil))
	session.handshake()
	before := srv.Settings.Get()
	msg := session.call(2, "engine.restart", map[string]any{"mode": "invalid"}, 0)
	expectRPCError(t, msg, CodeServiceError, "service_error")
	after := srv.Settings.Get()
	if before.Mode != after.Mode || before.Weighted != after.Weighted || before.Strategy != after.Strategy {
		t.Fatalf("invalid engine.restart changed settings: before=%+v after=%+v", before, after)
	}
}
