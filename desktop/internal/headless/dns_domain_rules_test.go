package headless

import (
	"encoding/json"
	"strings"
	"testing"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/services"
)

func TestHeadlessSettingsDNSDomainRulesRoundTrip(t *testing.T) {
	srv, _ := newTestServices(t)
	session := startSession(t, NewServer(srv, nil))
	session.handshake()

	var snapshot struct {
		Settings services.AppSettings `json:"settings"`
	}
	decodeResult(t, session.call(2, "settings.snapshot", nil, 0), &snapshot)
	if len(snapshot.Settings.DNSDomainRules) != 0 {
		t.Fatalf("default dns_domain_rules = %#v, want empty", snapshot.Settings.DNSDomainRules)
	}

	next := snapshot.Settings
	next.DNSDomainRules = []services.DNSDomainRule{
		{Domain: ".example.com", Server: "udp://9.9.9.9"},
		{Domain: "EXAMPLE.COM.", Server: "1.1.1.1:53", AddressFamily: "ipv4"},
		{Domain: "sub.example.com", Server: "tls://223.5.5.5", AddressFamily: "prefer_ipv6"},
		{Domain: "example.com", Server: "https://1.0.0.1/dns-query", AddressFamily: "prefer_ipv4"},
		{Domain: "blank.example.com", AddressFamily: " ipv4 "},
	}
	var updated struct {
		Settings services.AppSettings `json:"settings"`
	}
	decodeResult(t, session.call(3, "settings.update", map[string]any{
		"settings": next, "fields": []string{"dns_domain_rules"},
	}, 0), &updated)
	want := []services.DNSDomainRule{
		{Domain: "sub.example.com", Server: "tls://223.5.5.5", AddressFamily: "prefer_ipv6"},
		{Domain: "blank.example.com", Server: "", AddressFamily: "ipv4"},
		{Domain: "example.com", Server: "https://1.0.0.1/dns-query", AddressFamily: "prefer_ipv4"},
		{Domain: "*.example.com", Server: "9.9.9.9", AddressFamily: "auto"},
	}
	if len(updated.Settings.DNSDomainRules) != len(want) {
		t.Fatalf("normalized dns_domain_rules = %#v, want %#v", updated.Settings.DNSDomainRules, want)
	}
	for i := range want {
		if updated.Settings.DNSDomainRules[i] != want[i] {
			t.Fatalf("rule %d = %#v, want %#v", i, updated.Settings.DNSDomainRules[i], want[i])
		}
	}

	// Snapshot returns the persisted normalized rules and other updates keep them.
	next = updated.Settings
	next.Language = "zh"
	decodeResult(t, session.call(4, "settings.update", map[string]any{
		"settings": next, "fields": []string{"language"},
	}, 0), &updated)
	if updated.Settings.Language != "zh" || len(updated.Settings.DNSDomainRules) != len(want) {
		t.Fatalf("language update changed rules: %+v", updated.Settings)
	}
	decodeResult(t, session.call(5, "settings.snapshot", nil, 0), &snapshot)
	if len(snapshot.Settings.DNSDomainRules) != len(want) || snapshot.Settings.DNSDomainRules[0] != want[0] {
		t.Fatalf("snapshot dns_domain_rules = %#v", snapshot.Settings.DNSDomainRules)
	}

	// Invalid domain, hostname upstream, address family, or blank Auto upstream
	// is rejected without changing stored rules.
	for _, invalid := range []services.DNSDomainRule{
		{Domain: "bad domain.example", Server: "1.1.1.1"},
		{Domain: "example.com", Server: "dns.google"},
		{Domain: "example.com", Server: "1.1.1.1", AddressFamily: "prefer_v4"},
		{Domain: "blank-auto.example.com", Server: "", AddressFamily: "auto"},
	} {
		bad := updated.Settings
		bad.DNSDomainRules = []services.DNSDomainRule{invalid}
		expectRPCError(t, session.call(6, "settings.update", map[string]any{
			"settings": bad, "fields": []string{"dns_domain_rules"},
		}, 0), CodeServiceError, "service_error")
	}
	decodeResult(t, session.call(7, "settings.snapshot", nil, 0), &updated)
	if len(updated.Settings.DNSDomainRules) != len(want) || updated.Settings.DNSDomainRules[0] != want[0] {
		t.Fatalf("rejected update changed dns_domain_rules = %#v", updated.Settings.DNSDomainRules)
	}

	// Explicit empty list clears rules.
	cleared := updated.Settings
	cleared.DNSDomainRules = []services.DNSDomainRule{}
	var clearedResult struct {
		Settings services.AppSettings `json:"settings"`
	}
	decodeResult(t, session.call(8, "settings.update", map[string]any{
		"settings": cleared, "fields": []string{"dns_domain_rules"},
	}, 0), &clearedResult)
	if len(clearedResult.Settings.DNSDomainRules) != 0 {
		t.Fatalf("cleared dns_domain_rules = %#v", clearedResult.Settings.DNSDomainRules)
	}
	var clearedSnapshot struct {
		Settings services.AppSettings `json:"settings"`
	}
	decodeResult(t, session.call(9, "settings.snapshot", nil, 0), &clearedSnapshot)
	if len(clearedSnapshot.Settings.DNSDomainRules) != 0 {
		t.Fatalf("snapshot after clear dns_domain_rules = %#v", clearedSnapshot.Settings.DNSDomainRules)
	}
}

func TestRoutingSettingsKeyTracksDNSModeAndDomainRules(t *testing.T) {
	base := services.DefaultSettings()
	baseKey := routingSettingsKey(base)

	changedMode := base
	changedMode.DNSMode = services.DNSModeRedirHost
	if routingSettingsKey(changedMode) == baseKey {
		t.Fatal("routingSettingsKey ignored dns_mode")
	}

	changedRules := base
	changedRules.DNSDomainRules = []services.DNSDomainRule{{Domain: "example.com", Server: "1.1.1.1"}}
	if routingSettingsKey(changedRules) == baseKey {
		t.Fatal("routingSettingsKey ignored dns_domain_rules")
	}

	// Reordering rules changes the routing key so a routing.changed event fires.
	otherOrder := base
	otherOrder.DNSDomainRules = []services.DNSDomainRule{
		{Domain: ".cn", Server: "223.5.5.5"},
		{Domain: "example.com", Server: "1.1.1.1"},
	}
	reordered := base
	reordered.DNSDomainRules = []services.DNSDomainRule{
		{Domain: "example.com", Server: "1.1.1.1"},
		{Domain: ".cn", Server: "223.5.5.5"},
	}
	if routingSettingsKey(otherOrder) == routingSettingsKey(reordered) {
		t.Fatal("routingSettingsKey ignored dns_domain_rules order")
	}
}

func TestDNSDomainRulesUpdateEmitsRoutingChanged(t *testing.T) {
	srv, _ := newTestServices(t)
	server := NewServer(srv, nil)
	out := &lockedBuffer{}
	server.writerMu.Lock()
	server.writer = out
	server.writerMu.Unlock()
	server.handshaked.Store(true)
	server.seedEventBaselines()

	server.pollEventState()
	if out.String() != "" {
		t.Fatalf("unchanged poll emitted events:\n%s", out.String())
	}

	next := srv.Settings.Get()
	next.DNSDomainRules = []services.DNSDomainRule{{Domain: "example.com", Server: "1.1.1.1"}}
	if _, err := srv.Settings.UpdateFields(next, []string{"dns_domain_rules"}); err != nil {
		t.Fatalf("UpdateFields: %v", err)
	}
	server.pollEventState()
	server.pollEventState()

	var routingEvents int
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
		if event.Params.Topic == "routing.changed" {
			routingEvents++
		}
	}
	if routingEvents != 1 {
		t.Fatalf("expected exactly one routing.changed event, got %d:\n%s", routingEvents, out.String())
	}
}
