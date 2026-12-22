package headless

import (
	"testing"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/services"
)

func TestHeadlessSettingsDNSRewritesRoundTrip(t *testing.T) {
	srv, _ := newTestServices(t)
	session := startSession(t, NewServer(srv, nil))
	session.handshake()

	var snapshot struct {
		Settings services.AppSettings `json:"settings"`
	}
	decodeResult(t, session.call(2, "settings.snapshot", nil, 0), &snapshot)
	if snapshot.Settings.DNSRewrites == nil || len(snapshot.Settings.DNSRewrites) != 0 {
		t.Fatalf("default dns_rewrites = %#v, want empty non-nil list", snapshot.Settings.DNSRewrites)
	}

	// Wire JSON omits legacy dns_hosts and enabled; omitted enabled defaults true.
	var updated struct {
		Settings services.AppSettings `json:"settings"`
	}
	decodeResult(t, session.call(3, "settings.update", map[string]any{
		"settings": map[string]any{
			"dns_rewrites": []map[string]any{
				{"pattern": "*.Example.COM.", "targets": []string{"203.0.113.7", "2001:db8::7", "203.0.113.7"}},
				{"pattern": "apex.example", "targets": []string{"203.0.113.9"}},
				{"pattern": "off.example", "targets": []string{"198.51.100.1"}, "enabled": false},
			},
		},
		"fields": []string{"dns_rewrites"},
	}, 0), &updated)
	if len(updated.Settings.DNSRewrites) != 3 {
		t.Fatalf("normalized dns_rewrites = %#v", updated.Settings.DNSRewrites)
	}
	first := updated.Settings.DNSRewrites[0]
	if first.Pattern != "*.example.com" || !first.Enabled ||
		len(first.Targets) != 2 || first.Targets[0] != "2001:db8::7" || first.Targets[1] != "203.0.113.7" {
		t.Fatalf("canonical wildcard rule = %#v", first)
	}
	if updated.Settings.DNSRewrites[1].Pattern != "apex.example" || !updated.Settings.DNSRewrites[1].Enabled {
		t.Fatalf("canonical exact rule = %#v", updated.Settings.DNSRewrites[1])
	}
	if updated.Settings.DNSRewrites[2].Pattern != "off.example" || updated.Settings.DNSRewrites[2].Enabled {
		t.Fatalf("disabled rule = %#v", updated.Settings.DNSRewrites[2])
	}
	wantHosts := []services.DNSHost{{Domain: "apex.example", IP: "203.0.113.9"}}
	if len(updated.Settings.DNSHosts) != 1 || updated.Settings.DNSHosts[0] != wantHosts[0] {
		t.Fatalf("projected dns_hosts = %#v, want %#v", updated.Settings.DNSHosts, wantHosts)
	}

	// Invalid pattern/target/duplicate/empty is rejected without changing rules.
	for _, invalid := range [][]map[string]any{
		{{"pattern": "*", "targets": []string{"203.0.113.7"}}},
		{{"pattern": "example.com", "targets": []string{"not-an-ip"}}},
		{{"pattern": "dup.example", "targets": []string{"203.0.113.7"}}, {"pattern": "DUP.example.", "targets": []string{"203.0.113.8"}}},
		{{"pattern": "empty.example", "targets": []string{}}},
	} {
		expectRPCError(t, session.call(4, "settings.update", map[string]any{
			"settings": map[string]any{"dns_rewrites": invalid},
			"fields":   []string{"dns_rewrites"},
		}, 0), CodeServiceError, "service_error")
	}
	decodeResult(t, session.call(5, "settings.snapshot", nil, 0), &snapshot)
	if len(snapshot.Settings.DNSRewrites) != 3 || snapshot.Settings.DNSRewrites[0].Pattern != "*.example.com" {
		t.Fatalf("rejected update changed dns_rewrites = %#v", snapshot.Settings.DNSRewrites)
	}

	// Explicit empty list clears rules and their projected legacy Hosts.
	cleared := updated.Settings
	cleared.DNSRewrites = []services.DNSRewriteRule{}
	var clearedResult struct {
		Settings services.AppSettings `json:"settings"`
	}
	decodeResult(t, session.call(6, "settings.update", map[string]any{
		"settings": cleared, "fields": []string{"dns_rewrites"},
	}, 0), &clearedResult)
	if len(clearedResult.Settings.DNSRewrites) != 0 || len(clearedResult.Settings.DNSHosts) != 0 {
		t.Fatalf("cleared rewrites=%#v hosts=%#v", clearedResult.Settings.DNSRewrites, clearedResult.Settings.DNSHosts)
	}
	var clearedSnapshot struct {
		Settings services.AppSettings `json:"settings"`
	}
	decodeResult(t, session.call(7, "settings.snapshot", nil, 0), &clearedSnapshot)
	if len(clearedSnapshot.Settings.DNSRewrites) != 0 || len(clearedSnapshot.Settings.DNSHosts) != 0 {
		t.Fatalf("snapshot after clear rewrites=%#v hosts=%#v", clearedSnapshot.Settings.DNSRewrites, clearedSnapshot.Settings.DNSHosts)
	}
}

func TestRoutingSettingsKeyTracksDNSRewrites(t *testing.T) {
	base := services.DefaultSettings()
	baseKey := routingSettingsKey(base)

	changed := base
	changed.DNSRewrites = []services.DNSRewriteRule{
		{Pattern: "*.example.com", Targets: []string{"203.0.113.7"}, Enabled: true},
	}
	if routingSettingsKey(changed) == baseKey {
		t.Fatal("routingSettingsKey ignored dns_rewrites")
	}

	disabled := changed
	disabled.DNSRewrites = []services.DNSRewriteRule{
		{Pattern: "*.example.com", Targets: []string{"203.0.113.7"}, Enabled: false},
	}
	if routingSettingsKey(disabled) == routingSettingsKey(changed) {
		t.Fatal("routingSettingsKey ignored dns_rewrites enabled state")
	}

	otherOrder := base
	otherOrder.DNSRewrites = []services.DNSRewriteRule{
		{Pattern: "*.a.example", Targets: []string{"203.0.113.7"}, Enabled: true},
		{Pattern: "*.b.example", Targets: []string{"203.0.113.8"}, Enabled: true},
	}
	reordered := base
	reordered.DNSRewrites = []services.DNSRewriteRule{
		{Pattern: "*.b.example", Targets: []string{"203.0.113.8"}, Enabled: true},
		{Pattern: "*.a.example", Targets: []string{"203.0.113.7"}, Enabled: true},
	}
	if routingSettingsKey(otherOrder) == routingSettingsKey(reordered) {
		t.Fatal("routingSettingsKey ignored dns_rewrites order")
	}
}
