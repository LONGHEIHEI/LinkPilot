package headless

import (
	"testing"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/services"
)

func TestHeadlessSettingsUpdateMetadataAndEventsWithoutActiveTUN(t *testing.T) {
	srv, _ := newTestServices(t)
	session := startSession(t, NewServer(srv, nil))
	session.handshake()

	var snapshot struct {
		ConfigPath string               `json:"config_path"`
		Settings   services.AppSettings `json:"settings"`
	}
	decodeResult(t, session.call(2, "settings.snapshot", nil, 0), &snapshot)

	values := snapshot.Settings
	values.DNSPolicy = "doh"
	values.DoHServers = []string{"https://doh.example.com:8443/custom/query?profile=test"}
	updateMsg, events := session.callWithEvents(3, "settings.update", map[string]any{
		"settings": values,
		"fields":   []string{"dns_policy", "doh_servers"},
	}, 0)
	var result struct {
		ConfigPath      string               `json:"config_path"`
		Settings        services.AppSettings `json:"settings"`
		HotApplied      *bool                `json:"hot_applied"`
		RestartRequired *bool                `json:"restart_required"`
		RestartReason   string               `json:"restart_reason"`
		AppliedFields   []string             `json:"applied_fields"`
	}
	decodeResult(t, updateMsg, &result)
	if result.HotApplied == nil || *result.HotApplied {
		t.Fatalf("hot_applied = %v, want explicit false", result.HotApplied)
	}
	if result.RestartRequired == nil || *result.RestartRequired {
		t.Fatalf("restart_required = %v, want explicit false", result.RestartRequired)
	}
	if result.RestartReason != "" {
		t.Fatalf("restart_reason = %q, want empty", result.RestartReason)
	}
	if result.AppliedFields == nil || len(result.AppliedFields) != 0 {
		t.Fatalf("applied_fields = %#v, want empty non-nil", result.AppliedFields)
	}
	if result.ConfigPath != snapshot.ConfigPath {
		t.Fatalf("config_path = %q, want %q", result.ConfigPath, snapshot.ConfigPath)
	}
	if result.Settings.DNSPolicy != "doh" || len(result.Settings.DoHServers) != 1 ||
		result.Settings.DoHServers[0] != values.DoHServers[0] {
		t.Fatalf("updated DNS settings = %+v", result.Settings)
	}

	topics := map[string]bool{}
	for _, event := range events {
		topic, _ := eventTopic(t, event)
		topics[topic] = true
	}
	for _, topic := range []string{"settings.changed", "routing.changed"} {
		if !topics[topic] {
			t.Fatalf("inline events missing %s; got %v", topic, topics)
		}
	}
	if topics["ruleSets.changed"] {
		t.Fatalf("unchanged rule sets emitted ruleSets.changed")
	}
}

func TestRoutingSettingsKeyTracksDNSPolicyServersAndEgress(t *testing.T) {
	base := services.DefaultSettings()
	baseKey := routingSettingsKey(base)

	policy := base
	policy.DNSPolicy = "custom"
	if routingSettingsKey(policy) == baseKey {
		t.Fatal("routingSettingsKey ignored dns_policy")
	}

	servers := base
	servers.DNSServers = []string{"9.9.9.9", "8.8.8.8"}
	if routingSettingsKey(servers) == baseKey {
		t.Fatal("routingSettingsKey ignored dns_servers")
	}

	doh := base
	doh.DoHServers = []string{"https://dns.example/dns-query"}
	if routingSettingsKey(doh) == baseKey {
		t.Fatal("routingSettingsKey ignored doh_servers")
	}

	dot := base
	dot.DoTServers = []string{"tls://dns.example:853"}
	if routingSettingsKey(dot) == baseKey {
		t.Fatal("routingSettingsKey ignored dot_servers")
	}

	egress := base
	egress.DNSEgressMode = services.DNSEgressAdapter
	egress.DNSAdapterID = "nic-1"
	if routingSettingsKey(egress) == baseKey {
		t.Fatal("routingSettingsKey ignored DNS egress fields")
	}
}
