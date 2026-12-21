package headless

import (
	"testing"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/services"
)

func TestHeadlessSettingsDNSModeRoundTrip(t *testing.T) {
	srv, _ := newTestServices(t)
	session := startSession(t, NewServer(srv, nil))
	session.handshake()

	var snapshot struct {
		Settings services.AppSettings `json:"settings"`
	}
	decodeResult(t, session.call(2, "settings.snapshot", nil, 0), &snapshot)
	if snapshot.Settings.DNSMode != services.DNSModeFakeIP {
		t.Fatalf("settings.snapshot dns_mode = %q", snapshot.Settings.DNSMode)
	}
	next := snapshot.Settings
	next.DNSMode = services.DNSModeRedirHost
	var updated struct {
		Settings services.AppSettings `json:"settings"`
	}
	decodeResult(t, session.call(3, "settings.update", map[string]any{
		"settings": next, "fields": []string{"dns_mode"},
	}, 0), &updated)
	if updated.Settings.DNSMode != services.DNSModeRedirHost {
		t.Fatalf("settings.update dns_mode = %q", updated.Settings.DNSMode)
	}
	invalid := next
	invalid.DNSMode = "invalid"
	expectRPCError(t, session.call(4, "settings.update", map[string]any{
		"settings": invalid, "fields": []string{"dns_mode"},
	}, 0), CodeServiceError, "service_error")
	var after struct {
		Settings services.AppSettings `json:"settings"`
	}
	decodeResult(t, session.call(5, "settings.snapshot", nil, 0), &after)
	if after.Settings.DNSMode != services.DNSModeRedirHost {
		t.Fatalf("rejected update changed dns_mode to %q", after.Settings.DNSMode)
	}
}
