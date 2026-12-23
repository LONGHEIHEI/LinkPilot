package services

import (
	"testing"
)

func TestDNSDomainRulesManifestHashAndRestartRequirements(t *testing.T) {
	t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
	rules := []DNSDomainRule{
		{Domain: ".cn", Server: "223.5.5.5"},
		{Domain: "example.com", Server: "1.1.1.1:53"},
	}
	outbounds := []string{"aggregation", "direct", OutboundReject}
	if _, err := writeSingBoxRuleSetPlanWithDNSDomainRules(
		nil, nil, outbounds, false, DNSModeRedirHost, rules,
	); err != nil {
		t.Fatal(err)
	}
	manifest, err := readSingBoxRuleSetManifest()
	if err != nil {
		t.Fatal(err)
	}
	if manifest.DNSMode != DNSModeRedirHost || manifest.UsesFakeIP {
		t.Fatalf("redir-host manifest = %+v", manifest)
	}
	if manifest.DNSDomainRulesHash == "" || manifest.DNSDomainRulesHash != dnsDomainRulesFingerprint(rules) {
		t.Fatalf("manifest domain rules hash = %q, want %q", manifest.DNSDomainRulesHash, dnsDomainRulesFingerprint(rules))
	}
	if required, reason := singBoxRuleSetRestartRequirementWithDNSDomainRules(
		nil, nil, DNSModeRedirHost, rules,
	); required {
		t.Fatalf("fresh domain-rules manifest requested restart: %q", reason)
	}
	if required, reason := singBoxRuleSetRestartRequirementWithDNSDomainRules(
		nil, nil, DNSModeRedirHost,
		[]DNSDomainRule{
			{Domain: "cn", Server: "udp://223.5.5.5:53"},
			{Domain: "EXAMPLE.COM.", Server: "1.1.1.1"},
		},
	); required {
		t.Fatalf("equivalent domain rules requested restart: %q", reason)
	}

	changed := []DNSDomainRule{
		{Domain: "*.example.com", Server: "1.1.1.1"},
	}
	// Redir-Host resolves every domain through the engine listener, so domain
	// rule edits hot-reload through dns.configure without restarting TUN.
	if required, reason := singBoxRuleSetRestartRequirementWithDNSDomainRules(
		nil, nil, DNSModeRedirHost, changed,
	); required {
		t.Fatalf("changed redir-host domain rules requested restart: %q", reason)
	}
	if required, reason := singBoxRuleSetRestartRequirementWithDNSDomainRules(
		nil, nil, DNSModeRedirHost, nil,
	); required {
		t.Fatalf("removed redir-host domain rules requested restart: %q", reason)
	}

	// A FakeIP manifest without domain-rule FakeIP combined with a changed
	// domain rule list must report the domain rule change before enable_fakeip.
	if _, err := writeSingBoxRuleSetPlanWithDNSDomainRules(
		nil, nil, outbounds, false, DNSModeFakeIP, rules,
	); err != nil {
		t.Fatal(err)
	}
	routingRules := []RoutingRule{{MatchType: MatchDomain, Value: "example.com", Outbound: "direct"}}
	if required, reason := singBoxRuleSetRestartRequirementWithDNSDomainRules(
		routingRules, nil, DNSModeFakeIP, changed,
	); !required || reason != "dns_domain_rules_changed" {
		t.Fatalf("domain rules vs enable_fakeip priority = %v, %q", required, reason)
	}
	if required, reason := singBoxRuleSetRestartRequirementWithDNSDomainRules(
		routingRules, nil, DNSModeFakeIP, rules,
	); !required || reason != "enable_fakeip" {
		t.Fatalf("unchanged domain rules fakeip requirement = %v, %q", required, reason)
	}

	// Removing every rule clears the manifest hash so a legacy-style manifest
	// without the field compares equal.
	if _, err := writeSingBoxRuleSetPlanWithDNSDomainRules(
		nil, nil, outbounds, false, DNSModeRedirHost, nil,
	); err != nil {
		t.Fatal(err)
	}
	manifest, err = readSingBoxRuleSetManifest()
	if err != nil {
		t.Fatal(err)
	}
	if manifest.DNSDomainRulesHash != "" {
		t.Fatalf("empty domain rules manifest hash = %q", manifest.DNSDomainRulesHash)
	}
	if required, reason := singBoxRuleSetRestartRequirement(nil, nil, DNSModeRedirHost); required {
		t.Fatalf("empty domain rules legacy manifest requested restart: %q", reason)
	}
}

func TestRoutingSnapshotReportsDNSDomainRulesChangeNeedsRestart(t *testing.T) {
	t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
	settings := NewSettingsService()
	service := NewRoutingRuleService(settings, NewAdapterService(settings), nil)
	if _, err := writeSingBoxRuleSetPlanWithDNSDomainRules(
		nil, nil, []string{"aggregation", "direct"}, false, DNSModeFakeIP, nil,
	); err != nil {
		t.Fatal(err)
	}
	before, err := service.Snapshot()
	if err != nil {
		t.Fatal(err)
	}
	if before.RestartRequired {
		t.Fatalf("unchanged domain rules requested restart: %q", before.RestartReason)
	}
	next := settings.Get()
	next.DNSDomainRules = []DNSDomainRule{{Domain: "example.com", Server: "1.1.1.1"}}
	if _, err := settings.UpdateFields(next, []string{"dns_domain_rules"}); err != nil {
		t.Fatal(err)
	}
	after, err := service.Snapshot()
	if err != nil {
		t.Fatal(err)
	}
	if !after.RestartRequired || after.RestartReason != "dns_domain_rules_changed" {
		t.Fatalf("fakeip routing snapshot after domain rule change = %+v", after)
	}

	// Redir-Host edits hot-reload through dns.configure; the manifest mismatch
	// must not surface as a restart requirement.
	if _, err := writeSingBoxRuleSetPlanWithDNSDomainRules(
		nil, nil, []string{"aggregation", "direct"}, false, DNSModeRedirHost, next.DNSDomainRules,
	); err != nil {
		t.Fatal(err)
	}
	next = settings.Get()
	next.DNSMode = DNSModeRedirHost
	if _, err := settings.UpdateFields(next, []string{"dns_mode"}); err != nil {
		t.Fatal(err)
	}
	next = settings.Get()
	next.DNSDomainRules = append(next.DNSDomainRules, DNSDomainRule{Domain: ".cn", Server: "223.5.5.5"})
	if _, err := settings.UpdateFields(next, []string{"dns_domain_rules"}); err != nil {
		t.Fatal(err)
	}
	hot, err := service.Snapshot()
	if err != nil {
		t.Fatal(err)
	}
	if hot.RestartRequired {
		t.Fatalf("redir-host domain rule change requested restart: %q", hot.RestartReason)
	}
}
