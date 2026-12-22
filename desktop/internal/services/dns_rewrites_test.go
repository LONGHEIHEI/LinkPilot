package services

import (
	"encoding/json"
	"os"
	"path/filepath"
	"reflect"
	"testing"
)

func TestDNSRewriteRuleJSONEnabledDefaultAndPreservation(t *testing.T) {
	var omitted DNSRewriteRule
	if err := json.Unmarshal([]byte(`{"pattern":"example.com","targets":["10.0.0.1"]}`), &omitted); err != nil {
		t.Fatal(err)
	}
	if !omitted.Enabled {
		t.Fatalf("omitted enabled defaulted false: %+v", omitted)
	}
	var explicitFalse DNSRewriteRule
	if err := json.Unmarshal([]byte(`{"pattern":"example.com","targets":["10.0.0.1"],"enabled":false}`), &explicitFalse); err != nil {
		t.Fatal(err)
	}
	if explicitFalse.Enabled {
		t.Fatalf("explicit false enabled = %+v", explicitFalse)
	}
	data, err := json.Marshal(explicitFalse)
	if err != nil {
		t.Fatal(err)
	}
	var fields map[string]json.RawMessage
	if err := json.Unmarshal(data, &fields); err != nil {
		t.Fatal(err)
	}
	if string(fields["enabled"]) != "false" {
		t.Fatalf("disabled rule marshaled without enabled=false: %s", data)
	}
}

func TestNormalizeDNSRewriteValidationAndCanonicalization(t *testing.T) {
	rules, err := normalizeDNSRewrites([]DNSRewriteRule{
		{Pattern: " *.Example.COM. ", Targets: []string{"2001:0db8::1", "10.0.0.2", "10.0.0.2"}, Enabled: true},
		{Pattern: ".Sub.Example.com", Targets: []string{"10.0.0.3"}, Enabled: true},
		{Pattern: "Exact.Example.com", Targets: []string{"10.0.0.1", "10.0.0.1"}, Enabled: true},
		{Pattern: "disabled.example.com", Targets: []string{"10.0.0.9"}, Enabled: false},
	})
	if err != nil {
		t.Fatal(err)
	}
	want := []DNSRewriteRule{
		{Pattern: "*.example.com", Targets: []string{"10.0.0.2", "2001:db8::1"}, Enabled: true},
		{Pattern: "*.sub.example.com", Targets: []string{"10.0.0.3"}, Enabled: true},
		{Pattern: "exact.example.com", Targets: []string{"10.0.0.1"}, Enabled: true},
		{Pattern: "disabled.example.com", Targets: []string{"10.0.0.9"}, Enabled: false},
	}
	if !reflect.DeepEqual(rules, want) {
		t.Fatalf("normalized rules = %#v, want %#v", rules, want)
	}

	invalidRules := []DNSRewriteRule{
		{Pattern: "", Targets: []string{"10.0.0.1"}, Enabled: true},
		{Pattern: "*", Targets: []string{"10.0.0.1"}, Enabled: true},
		{Pattern: "*example.com", Targets: []string{"10.0.0.1"}, Enabled: true},
		{Pattern: "**.example.com", Targets: []string{"10.0.0.1"}, Enabled: true},
		{Pattern: "a.*.example.com", Targets: []string{"10.0.0.1"}, Enabled: true},
		{Pattern: "10.0.0.1", Targets: []string{"10.0.0.1"}, Enabled: true},
		{Pattern: "-bad.example.com", Targets: []string{"10.0.0.1"}, Enabled: true},
		{Pattern: "bad..example.com", Targets: []string{"10.0.0.1"}, Enabled: true},
		{Pattern: "bad domain", Targets: []string{"10.0.0.1"}, Enabled: true},
		{Pattern: "example.com", Targets: nil, Enabled: true},
		{Pattern: "example.com", Targets: []string{""}, Enabled: true},
		{Pattern: "example.com", Targets: []string{"not-an-ip"}, Enabled: true},
		{Pattern: "example.com", Targets: []string{"0.0.0.0"}, Enabled: true},
		{Pattern: "example.com", Targets: []string{"224.0.0.1"}, Enabled: true},
		{Pattern: "example.com", Targets: []string{"fe80::1"}, Enabled: true},
		{Pattern: "example.com", Targets: []string{"10.0.0.1%eth0"}, Enabled: true},
	}
	for _, rule := range invalidRules {
		if _, err := normalizeDNSRewrites([]DNSRewriteRule{rule}); err == nil {
			t.Fatalf("accepted invalid rule %#v", rule)
		}
	}

	duplicates := [][]DNSRewriteRule{
		{
			{Pattern: "example.com", Targets: []string{"10.0.0.1"}, Enabled: true},
			{Pattern: "EXAMPLE.COM.", Targets: []string{"10.0.0.2"}, Enabled: true},
		},
		{
			{Pattern: ".example.com", Targets: []string{"10.0.0.1"}, Enabled: true},
			{Pattern: "*.Example.com", Targets: []string{"10.0.0.2"}, Enabled: false},
		},
	}
	for _, rules := range duplicates {
		if _, err := normalizeDNSRewrites(rules); err == nil {
			t.Fatalf("accepted duplicate patterns %#v", rules)
		}
	}
	tooMany := make([]DNSRewriteRule, maxDNSRewrites+1)
	for index := range tooMany {
		tooMany[index] = DNSRewriteRule{Pattern: "example.com", Targets: []string{"10.0.0.1"}, Enabled: true}
	}
	if _, err := normalizeDNSRewrites(tooMany); err == nil {
		t.Fatal("over-limit rewrite rules accepted")
	}
}

func TestDNSRewritesSettingsPersistenceProjectionAndMigration(t *testing.T) {
	t.Run("canonical persistence and legacy projection", func(t *testing.T) {
		t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
		if rewrites := DefaultSettings().DNSRewrites; rewrites == nil || len(rewrites) != 0 {
			t.Fatalf("default dns_rewrites = %#v, want empty non-nil list", rewrites)
		}
		service := NewSettingsService()
		next := service.Get()
		next.DNSRewrites = []DNSRewriteRule{
			{Pattern: "Exact.Example.COM", Targets: []string{"10.0.0.1", "2001:db8::1"}, Enabled: true},
			{Pattern: ".Wild.Example.com", Targets: []string{"10.0.0.2"}, Enabled: true},
			{Pattern: "disabled.example.com", Targets: []string{"10.0.0.3"}, Enabled: false},
		}
		saved, err := service.UpdateFields(next, []string{"dns_rewrites"})
		if err != nil {
			t.Fatal(err)
		}
		wantRules := []DNSRewriteRule{
			{Pattern: "exact.example.com", Targets: []string{"10.0.0.1", "2001:db8::1"}, Enabled: true},
			{Pattern: "*.wild.example.com", Targets: []string{"10.0.0.2"}, Enabled: true},
			{Pattern: "disabled.example.com", Targets: []string{"10.0.0.3"}, Enabled: false},
		}
		if !reflect.DeepEqual(saved.DNSRewrites, wantRules) {
			t.Fatalf("saved rewrites = %#v, want %#v", saved.DNSRewrites, wantRules)
		}
		wantHosts := []DNSHost{
			{Domain: "exact.example.com", IP: "10.0.0.1"},
			{Domain: "exact.example.com", IP: "2001:db8::1"},
		}
		if !reflect.DeepEqual(saved.DNSHosts, wantHosts) {
			t.Fatalf("projected dns_hosts = %#v, want %#v", saved.DNSHosts, wantHosts)
		}
		reloaded := NewSettingsService()
		if err := reloaded.StartupError(); err != nil {
			t.Fatal(err)
		}
		if !reflect.DeepEqual(reloaded.Get().DNSRewrites, wantRules) ||
			!reflect.DeepEqual(reloaded.Get().DNSHosts, wantHosts) {
			t.Fatalf("reloaded settings rewrites=%#v hosts=%#v", reloaded.Get().DNSRewrites, reloaded.Get().DNSHosts)
		}
		data, err := os.ReadFile(filepath.Join(settingsDirectory(), "settings.json"))
		if err != nil {
			t.Fatal(err)
		}
		var stored map[string]json.RawMessage
		if err := json.Unmarshal(data, &stored); err != nil {
			t.Fatal(err)
		}
		if _, exists := stored["dns_rewrites"]; !exists {
			t.Fatalf("settings.json did not persist dns_rewrites: %s", data)
		}
		if _, exists := stored["dns_hosts"]; !exists {
			t.Fatalf("settings.json did not persist legacy dns_hosts projection: %s", data)
		}
	})

	t.Run("empty canonical list persisted explicitly", func(t *testing.T) {
		t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
		service := NewSettingsService()
		next := service.Get()
		next.Language = "en"
		if _, err := service.UpdateFields(next, []string{"language"}); err != nil {
			t.Fatal(err)
		}
		data, err := os.ReadFile(filepath.Join(settingsDirectory(), "settings.json"))
		if err != nil {
			t.Fatal(err)
		}
		var stored map[string]json.RawMessage
		if err := json.Unmarshal(data, &stored); err != nil {
			t.Fatal(err)
		}
		raw, exists := stored["dns_rewrites"]
		if !exists || string(raw) != "[]" {
			t.Fatalf("empty dns_rewrites = %s exists=%v, want []", raw, exists)
		}
	})

	t.Run("legacy dns_hosts migrates when dns_rewrites absent", func(t *testing.T) {
		t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
		settings := DefaultSettings()
		data, err := json.Marshal(settings)
		if err != nil {
			t.Fatal(err)
		}
		var fields map[string]json.RawMessage
		if err := json.Unmarshal(data, &fields); err != nil {
			t.Fatal(err)
		}
		delete(fields, "dns_rewrites")
		fields["dns_hosts"], _ = json.Marshal([]DNSHost{
			{Domain: " B.Example.COM. ", IP: "10.0.0.2"},
			{Domain: "b.example.com", IP: "10.0.0.2"},
			{Domain: "a.example.com", IP: "2001:db8::1"},
			{Domain: "a.example.com", IP: "10.0.0.1"},
		})
		legacy, _ := json.Marshal(fields)
		path := filepath.Join(settingsDirectory(), "settings.json")
		if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, legacy, 0o600); err != nil {
			t.Fatal(err)
		}
		service := NewSettingsService()
		if err := service.StartupError(); err != nil {
			t.Fatal(err)
		}
		wantRules := []DNSRewriteRule{
			{Pattern: "a.example.com", Targets: []string{"10.0.0.1", "2001:db8::1"}, Enabled: true},
			{Pattern: "b.example.com", Targets: []string{"10.0.0.2"}, Enabled: true},
		}
		if !reflect.DeepEqual(service.Get().DNSRewrites, wantRules) {
			t.Fatalf("migrated rewrites = %#v, want %#v", service.Get().DNSRewrites, wantRules)
		}
		wantHosts := []DNSHost{
			{Domain: "a.example.com", IP: "10.0.0.1"},
			{Domain: "a.example.com", IP: "2001:db8::1"},
			{Domain: "b.example.com", IP: "10.0.0.2"},
		}
		if !reflect.DeepEqual(service.Get().DNSHosts, wantHosts) {
			t.Fatalf("migrated hosts = %#v, want %#v", service.Get().DNSHosts, wantHosts)
		}
	})

	t.Run("legacy dns_hosts update preserves wildcard and disabled rules", func(t *testing.T) {
		t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
		service := NewSettingsService()
		current := service.Get()
		current.DNSRewrites = []DNSRewriteRule{
			{Pattern: "replace.example.com", Targets: []string{"10.0.0.1"}, Enabled: true},
			{Pattern: "disabled.example.com", Targets: []string{"10.0.0.2"}, Enabled: false},
			{Pattern: "*.wild.example.com", Targets: []string{"10.0.0.3"}, Enabled: true},
		}
		if _, err := service.UpdateFields(current, []string{"dns_rewrites"}); err != nil {
			t.Fatal(err)
		}
		legacy := service.Get()
		legacy.DNSRewrites = nil
		legacy.DNSHosts = []DNSHost{{Domain: "new.example.com", IP: "10.0.0.4"}}
		saved, err := service.Update(legacy)
		if err != nil {
			t.Fatal(err)
		}
		want := []DNSRewriteRule{
			{Pattern: "disabled.example.com", Targets: []string{"10.0.0.2"}, Enabled: false},
			{Pattern: "*.wild.example.com", Targets: []string{"10.0.0.3"}, Enabled: true},
			{Pattern: "new.example.com", Targets: []string{"10.0.0.4"}, Enabled: true},
		}
		if !reflect.DeepEqual(saved.DNSRewrites, want) {
			t.Fatalf("legacy translated rewrites = %#v, want %#v", saved.DNSRewrites, want)
		}
		if wantHosts := []DNSHost{{Domain: "new.example.com", IP: "10.0.0.4"}}; !reflect.DeepEqual(saved.DNSHosts, wantHosts) {
			t.Fatalf("legacy translated hosts = %#v, want %#v", saved.DNSHosts, wantHosts)
		}

		// Partial legacy field update has the same translation behavior.
		next := service.Get()
		next.DNSHosts = []DNSHost{{Domain: "partial.example.com", IP: "10.0.0.5"}}
		saved, err = service.UpdateFields(next, []string{"dns_hosts"})
		if err != nil {
			t.Fatal(err)
		}
		want = []DNSRewriteRule{
			{Pattern: "disabled.example.com", Targets: []string{"10.0.0.2"}, Enabled: false},
			{Pattern: "*.wild.example.com", Targets: []string{"10.0.0.3"}, Enabled: true},
			{Pattern: "partial.example.com", Targets: []string{"10.0.0.5"}, Enabled: true},
		}
		if !reflect.DeepEqual(saved.DNSRewrites, want) {
			t.Fatalf("partial legacy rewrites = %#v, want %#v", saved.DNSRewrites, want)
		}
	})

	t.Run("canonical rewrites win when both fields supplied", func(t *testing.T) {
		t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
		service := NewSettingsService()
		next := service.Get()
		next.DNSRewrites = []DNSRewriteRule{{Pattern: "canonical.example.com", Targets: []string{"10.0.0.1"}, Enabled: true}}
		next.DNSHosts = []DNSHost{{Domain: "legacy.example.com", IP: "10.0.0.2"}}
		saved, err := service.UpdateFields(next, []string{"dns_hosts", "dns_rewrites"})
		if err != nil {
			t.Fatal(err)
		}
		want := []DNSRewriteRule{{Pattern: "canonical.example.com", Targets: []string{"10.0.0.1"}, Enabled: true}}
		if !reflect.DeepEqual(saved.DNSRewrites, want) {
			t.Fatalf("both-fields rewrites = %#v, want %#v", saved.DNSRewrites, want)
		}
		if _, err := service.UpdateFields(next, []string{"dns_rewrites"}); err != nil {
			t.Fatal(err)
		}
		both := service.Get()
		both.DNSRewrites = []DNSRewriteRule{{Pattern: "full.example.com", Targets: []string{"10.0.0.3"}, Enabled: true}}
		both.DNSHosts = []DNSHost{{Domain: "stale.example.com", IP: "10.0.0.4"}}
		saved, err = service.Update(both)
		if err != nil {
			t.Fatal(err)
		}
		want = []DNSRewriteRule{{Pattern: "full.example.com", Targets: []string{"10.0.0.3"}, Enabled: true}}
		if !reflect.DeepEqual(saved.DNSRewrites, want) {
			t.Fatalf("full both-fields rewrites = %#v, want %#v", saved.DNSRewrites, want)
		}
	})

	t.Run("invalid updates rejected without changing state", func(t *testing.T) {
		t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
		service := NewSettingsService()
		initial := service.Get()
		initial.DNSRewrites = []DNSRewriteRule{{Pattern: "example.com", Targets: []string{"10.0.0.1"}, Enabled: true}}
		if _, err := service.UpdateFields(initial, []string{"dns_rewrites"}); err != nil {
			t.Fatal(err)
		}
		before := service.Get().DNSRewrites
		invalid := service.Get()
		invalid.DNSRewrites = []DNSRewriteRule{{Pattern: "example.com", Targets: []string{}, Enabled: true}}
		if _, err := service.UpdateFields(invalid, []string{"dns_rewrites"}); err == nil {
			t.Fatal("empty targets accepted")
		}
		invalid.DNSRewrites = []DNSRewriteRule{
			{Pattern: "example.com", Targets: []string{"10.0.0.1"}, Enabled: true},
			{Pattern: "*.example.com", Targets: []string{"10.0.0.2"}, Enabled: true},
			{Pattern: "example.com", Targets: []string{"10.0.0.3"}, Enabled: false},
		}
		if _, err := service.UpdateFields(invalid, []string{"dns_rewrites"}); err == nil {
			t.Fatal("duplicate exact pattern accepted")
		}
		if !reflect.DeepEqual(service.Get().DNSRewrites, before) {
			t.Fatalf("rejected update changed state: %#v", service.Get().DNSRewrites)
		}
		// Mutating a cloned snapshot cannot corrupt persisted service state.
		snapshot := service.Get()
		snapshot.DNSRewrites[0].Targets[0] = "10.9.9.9"
		if service.Get().DNSRewrites[0].Targets[0] != "10.0.0.1" {
			t.Fatal("Get returned shared target slice")
		}
	})
}

func TestDNSRewriteOrderingAndFingerprint(t *testing.T) {
	rules := []DNSRewriteRule{
		{Pattern: "*.example.com", Targets: []string{"10.0.0.1"}, Enabled: true},
		{Pattern: "exact-b.example.com", Targets: []string{"10.0.0.2"}, Enabled: true},
		{Pattern: "*.b.example.com", Targets: []string{"10.0.0.3"}, Enabled: true},
		{Pattern: "*.a.example.com", Targets: []string{"10.0.0.4"}, Enabled: true},
		{Pattern: "exact-a.example.com", Targets: []string{"10.0.0.5"}, Enabled: true},
		{Pattern: "*.disabled.example.com", Targets: []string{"10.0.0.6"}, Enabled: false},
	}
	ordered := sortDNSRewriteRulesForMatch(rules)
	gotPatterns := make([]string, 0, len(ordered))
	for _, rule := range ordered {
		gotPatterns = append(gotPatterns, rule.Pattern)
	}
	wantPatterns := []string{
		"exact-b.example.com",
		"exact-a.example.com",
		"*.b.example.com",
		"*.a.example.com",
		"*.example.com",
	}
	if !reflect.DeepEqual(gotPatterns, wantPatterns) {
		t.Fatalf("ordered patterns = %v, want %v", gotPatterns, wantPatterns)
	}

	base := []DNSRewriteRule{
		{Pattern: "*.b.example.com", Targets: []string{"10.0.0.3"}, Enabled: true},
		{Pattern: "*.a.example.com", Targets: []string{"10.0.0.4"}, Enabled: true},
		{Pattern: "example.com", Targets: []string{"10.0.0.1", "2001:db8::1"}, Enabled: true},
	}
	equivalent := []DNSRewriteRule{
		{Pattern: "Example.com.", Targets: []string{"10.0.0.1", "2001:db8::1"}, Enabled: true},
		{Pattern: ".b.example.com", Targets: []string{"10.0.0.3"}, Enabled: true},
		{Pattern: "*.a.example.com", Targets: []string{"10.0.0.4"}, Enabled: true},
		{Pattern: "*.ignored.example.com", Targets: []string{"10.0.0.9"}, Enabled: false},
	}
	baseHash := dnsRewritesFingerprint(base)
	if baseHash == "" || baseHash != dnsRewritesFingerprint(equivalent) {
		t.Fatalf("fingerprint equivalent = %q, want %q", dnsRewritesFingerprint(equivalent), baseHash)
	}
	// Equal-length wildcard order is first-match significant.
	reordered := []DNSRewriteRule{
		{Pattern: "*.a.example.com", Targets: []string{"10.0.0.4"}, Enabled: true},
		{Pattern: "*.b.example.com", Targets: []string{"10.0.0.3"}, Enabled: true},
		{Pattern: "example.com", Targets: []string{"10.0.0.1", "2001:db8::1"}, Enabled: true},
	}
	if dnsRewritesFingerprint(reordered) == baseHash {
		t.Fatal("fingerprint ignored equal-length wildcard order")
	}
	changed := append([]DNSRewriteRule{}, base...)
	changed[0].Targets = []string{"10.0.0.99"}
	if dnsRewritesFingerprint(changed) == baseHash {
		t.Fatal("fingerprint ignored target change")
	}
	if dnsRewritesFingerprint([]DNSRewriteRule{{Pattern: "example.com", Targets: []string{"10.0.0.1"}, Enabled: false}}) != "" {
		t.Fatal("disabled-only rules should fingerprint empty")
	}
	if dnsRewritesFingerprint(nil) != "" {
		t.Fatal("empty rules should fingerprint empty")
	}
}
