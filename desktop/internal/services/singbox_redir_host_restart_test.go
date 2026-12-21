package services

import (
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestRedirHostRuleSetManifestHotReloadAndRestartRequirements(t *testing.T) {
	t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
	set := RuleSet{
		ID: "steam-id", Name: "Steam", URL: "https://a.example.test/steam.json",
		Outbound: "direct",
	}
	publishExternalRuleSetFixture(t, set, []string{"steamcommunity.com"})
	rules := []RoutingRule{{MatchType: MatchDomain, Value: "example.com", Outbound: "direct"}}

	if _, err := writeSingBoxRuleSetPlan(rules, []RuleSet{set}, []string{"aggregation", "direct"}, false, DNSModeRedirHost); err != nil {
		t.Fatal(err)
	}
	manifest, err := readSingBoxRuleSetManifest()
	if err != nil {
		t.Fatal(err)
	}
	if manifest.UsesFakeIP || manifest.DNSMode != DNSModeRedirHost {
		t.Fatalf("redir-host manifest = %+v", manifest)
	}
	if required, reason := singBoxRuleSetRestartRequirement(rules, []RuleSet{set}, DNSModeRedirHost); required {
		t.Fatalf("fresh redir-host manifest requested restart: %q", reason)
	}

	// Domain rule edits hot-update in redir-host without requesting enable_fakeip.
	updated := []RoutingRule{
		{MatchType: MatchDomain, Value: "example.com", Outbound: "direct"},
		{MatchType: MatchDomain, Value: "new.example.com", Outbound: "direct"},
	}
	if err := refreshSingBoxRuleSets(updated, []RuleSet{set}); err != nil {
		t.Fatal(err)
	}
	if required, reason := singBoxRuleSetRestartRequirement(updated, []RuleSet{set}, DNSModeRedirHost); required {
		t.Fatalf("redir-host domain hot update requested restart: %q", reason)
	}
	domainPath := newSingBoxRuleSetBinding(ruleSetDirectory(), ruleSetScopeDomain, "direct").Path
	domainFile, err := os.ReadFile(domainPath)
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(domainFile), "new.example.com") {
		t.Fatalf("redir-host hot update did not publish new domain rule: %s", domainFile)
	}

	if required, reason := singBoxRuleSetRestartRequirement(updated, []RuleSet{set}, DNSModeFakeIP); !required || reason != "dns_mode_changed" {
		t.Fatalf("switching to fakeip requirement = %v, %q", required, reason)
	}

	if _, err := writeSingBoxRuleSetPlan(rules, nil, []string{"aggregation", "direct"}, true, DNSModeFakeIP); err != nil {
		t.Fatal(err)
	}
	manifest, err = readSingBoxRuleSetManifest()
	if err != nil {
		t.Fatal(err)
	}
	if !manifest.UsesFakeIP || manifest.DNSMode != DNSModeFakeIP {
		t.Fatalf("fakeip manifest = %+v", manifest)
	}
	if required, reason := singBoxRuleSetRestartRequirement(rules, nil, DNSModeRedirHost); !required || reason != "dns_mode_changed" {
		t.Fatalf("switching to redir-host requirement = %v, %q", required, reason)
	}

	// A legacy manifest without dns_mode is inferred as fakeip.
	legacy := singBoxRuleSetManifest{
		Version: singBoxRuleSetManifestVersion, Outbounds: []string{"aggregation", "direct", OutboundReject},
		UsesFakeIP: false, CustomPriority: true,
	}
	payload, err := json.Marshal(legacy)
	if err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(ruleSetDirectory(), singBoxRuleSetManifestName), payload, 0o600); err != nil {
		t.Fatal(err)
	}
	if required, reason := singBoxRuleSetRestartRequirement(rules, nil, DNSModeRedirHost); !required || reason != "dns_mode_changed" {
		t.Fatalf("legacy manifest redir-host requirement = %v, %q", required, reason)
	}
	if required, reason := singBoxRuleSetRestartRequirement(rules, nil, DNSModeFakeIP); !required || reason != "enable_fakeip" {
		t.Fatalf("legacy manifest fakeip requirement = %v, %q", required, reason)
	}
	if required, reason := singBoxRuleSetRestartRequirement(nil, nil, DNSModeFakeIP); required {
		t.Fatalf("legacy manifest without domain rules requested restart: %q", reason)
	}
}

func TestRoutingSnapshotReportsDNSModeChangeNeedsRestart(t *testing.T) {
	t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
	settings := NewSettingsService()
	service := NewRoutingRuleService(settings, NewAdapterService(settings), nil)
	if _, err := writeSingBoxRuleSetPlan(nil, nil, []string{"aggregation", "direct"}, false, DNSModeFakeIP); err != nil {
		t.Fatal(err)
	}
	before, err := service.Snapshot()
	if err != nil {
		t.Fatal(err)
	}
	if before.RestartRequired {
		t.Fatalf("unchanged dns_mode requested restart: %q", before.RestartReason)
	}
	next := settings.Get()
	next.DNSMode = DNSModeRedirHost
	if _, err := settings.UpdateFields(next, []string{"dns_mode"}); err != nil {
		t.Fatal(err)
	}
	after, err := service.Snapshot()
	if err != nil {
		t.Fatal(err)
	}
	if !after.RestartRequired || after.RestartReason != "dns_mode_changed" {
		t.Fatalf("routing snapshot after dns_mode change = %+v", after)
	}
}
