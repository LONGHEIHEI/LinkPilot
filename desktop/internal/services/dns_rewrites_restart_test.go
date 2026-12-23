package services

import "testing"

func TestDNSRewritesManifestHashAndRestartRequirements(t *testing.T) {
	t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
	rewrites := []DNSRewriteRule{
		{Pattern: "exact.example.com", Targets: []string{"10.0.0.1"}, Enabled: true},
		{Pattern: "*.example.com", Targets: []string{"10.0.0.2", "2001:db8::1"}, Enabled: true},
		{Pattern: "disabled.example.com", Targets: []string{"10.0.0.3"}, Enabled: false},
	}
	outbounds := []string{"aggregation", "direct", OutboundReject}
	if _, err := writeSingBoxRuleSetPlanWithDNSRules(
		nil, nil, outbounds, true, DNSModeFakeIP, nil, rewrites,
	); err != nil {
		t.Fatal(err)
	}
	manifest, err := readSingBoxRuleSetManifest()
	if err != nil {
		t.Fatal(err)
	}
	if manifest.DNSRewritesHash == "" || manifest.DNSRewritesHash != dnsRewritesFingerprint(rewrites) {
		t.Fatalf("manifest rewrites hash = %q, want %q", manifest.DNSRewritesHash, dnsRewritesFingerprint(rewrites))
	}
	if required, reason := singBoxRuleSetRestartRequirementWithDNSRules(
		nil, nil, DNSModeFakeIP, nil, rewrites,
	); required {
		t.Fatalf("fresh rewrite manifest requested restart: %q", reason)
	}
	equivalent := []DNSRewriteRule{
		{Pattern: "Exact.Example.com.", Targets: []string{"10.0.0.1"}, Enabled: true},
		{Pattern: ".example.com", Targets: []string{"2001:db8::1", "10.0.0.2"}, Enabled: true},
		{Pattern: "*.disabled.example.com", Targets: []string{"10.0.0.9"}, Enabled: false},
	}
	if required, reason := singBoxRuleSetRestartRequirementWithDNSRules(
		nil, nil, DNSModeFakeIP, nil, equivalent,
	); required {
		t.Fatalf("equivalent rewrite rules requested restart: %q", reason)
	}
	changed := []DNSRewriteRule{
		{Pattern: "*.example.com", Targets: []string{"10.0.0.2"}, Enabled: true},
	}
	if required, reason := singBoxRuleSetRestartRequirementWithDNSRules(
		nil, nil, DNSModeFakeIP, nil, changed,
	); !required || reason != "dns_rewrites_changed" {
		t.Fatalf("changed rewrite rules = %v, %q; want true, dns_rewrites_changed", required, reason)
	}
	if required, reason := singBoxRuleSetRestartRequirementWithDNSRules(
		nil, nil, DNSModeFakeIP, nil, nil,
	); !required || reason != "dns_rewrites_changed" {
		t.Fatalf("removed rewrite rules = %v, %q; want true, dns_rewrites_changed", required, reason)
	}
	// Domain rule changes are reported before rewrite changes.
	if required, reason := singBoxRuleSetRestartRequirementWithDNSRules(
		nil, nil, DNSModeFakeIP,
		[]DNSDomainRule{{Domain: "example.com", Server: "1.1.1.1"}},
		changed,
	); !required || reason != "dns_domain_rules_changed" {
		t.Fatalf("domain+rewrite change = %v, %q", required, reason)
	}

	// Disabled-only rules clear the hash so legacy manifests compare equal.
	if _, err := writeSingBoxRuleSetPlanWithDNSRules(
		nil, nil, outbounds, false, DNSModeRedirHost, nil,
		[]DNSRewriteRule{{Pattern: "example.com", Targets: []string{"10.0.0.1"}, Enabled: false}},
	); err != nil {
		t.Fatal(err)
	}
	manifest, err = readSingBoxRuleSetManifest()
	if err != nil {
		t.Fatal(err)
	}
	if manifest.DNSRewritesHash != "" {
		t.Fatalf("disabled-only manifest hash = %q", manifest.DNSRewritesHash)
	}
	if required, reason := singBoxRuleSetRestartRequirement(nil, nil, DNSModeRedirHost); required {
		t.Fatalf("empty rewrites legacy manifest requested restart: %q", reason)
	}
}

func TestRoutingSnapshotReportsDNSRewritesChangeNeedsRestart(t *testing.T) {
	t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
	settings := NewSettingsService()
	service := NewRoutingRuleService(settings, NewAdapterService(settings), nil)
	if _, err := writeSingBoxRuleSetPlanWithDNSRules(
		nil, nil, []string{"aggregation", "direct"}, false, DNSModeFakeIP, nil, nil,
	); err != nil {
		t.Fatal(err)
	}
	before, err := service.Snapshot()
	if err != nil {
		t.Fatal(err)
	}
	if before.RestartRequired {
		t.Fatalf("unchanged rewrites requested restart: %q", before.RestartReason)
	}
	next := settings.Get()
	next.DNSRewrites = []DNSRewriteRule{{Pattern: "*.example.com", Targets: []string{"10.0.0.1"}, Enabled: true}}
	if _, err := settings.UpdateFields(next, []string{"dns_rewrites"}); err != nil {
		t.Fatal(err)
	}
	after, err := service.Snapshot()
	if err != nil {
		t.Fatal(err)
	}
	if !after.RestartRequired || after.RestartReason != "dns_rewrites_changed" {
		t.Fatalf("fakeip changed rewrites snapshot = %+v", after)
	}

	// Redir-Host rewrites hot-reload through dns.configure.
	if _, err := writeSingBoxRuleSetPlanWithDNSRules(
		nil, nil, []string{"aggregation", "direct"}, false, DNSModeRedirHost, nil, next.DNSRewrites,
	); err != nil {
		t.Fatal(err)
	}
	next = settings.Get()
	next.DNSMode = DNSModeRedirHost
	if _, err := settings.UpdateFields(next, []string{"dns_mode"}); err != nil {
		t.Fatal(err)
	}
	next = settings.Get()
	next.DNSRewrites = []DNSRewriteRule{{Pattern: "exact.example.com", Targets: []string{"10.0.0.2"}, Enabled: true}}
	if _, err := settings.UpdateFields(next, []string{"dns_rewrites"}); err != nil {
		t.Fatal(err)
	}
	hot, err := service.Snapshot()
	if err != nil {
		t.Fatal(err)
	}
	if hot.RestartRequired {
		t.Fatalf("redir-host rewrite change requested restart: %q", hot.RestartReason)
	}
}
