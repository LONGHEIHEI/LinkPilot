package services

import (
	"encoding/json"
	"os"
	"path/filepath"
	"reflect"
	"testing"
)

func TestDNSHostsSettingsDefaultsCompatibilityAndPersistence(t *testing.T) {
	t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
	if hosts := DefaultSettings().DNSHosts; hosts == nil || len(hosts) != 0 {
		t.Fatalf("default dns_hosts = %#v, want empty non-nil list", hosts)
	}
	service := NewSettingsService()
	next := service.Get()
	next.DNSHosts = []DNSHost{
		{Domain: " B.Example.COM. ", IP: "10.0.0.2"},
		{Domain: "b.example.com", IP: "10.0.0.2"},
		{Domain: "a.example.com", IP: "2001:db8::1"},
		{Domain: "a.example.com", IP: "10.0.0.1"},
	}
	saved, err := service.UpdateFields(next, []string{"dns_hosts"})
	if err != nil {
		t.Fatal(err)
	}
	want := []DNSHost{
		{Domain: "a.example.com", IP: "10.0.0.1"},
		{Domain: "a.example.com", IP: "2001:db8::1"},
		{Domain: "b.example.com", IP: "10.0.0.2"},
	}
	if !reflect.DeepEqual(saved.DNSHosts, want) {
		t.Fatalf("saved dns_hosts = %#v, want %#v", saved.DNSHosts, want)
	}
	reloaded := NewSettingsService()
	if err := reloaded.StartupError(); err != nil {
		t.Fatal(err)
	}
	if !reflect.DeepEqual(reloaded.Get().DNSHosts, want) {
		t.Fatalf("reloaded dns_hosts = %#v, want %#v", reloaded.Get().DNSHosts, want)
	}
	data, err := os.ReadFile(filepath.Join(settingsDirectory(), "settings.json"))
	if err != nil {
		t.Fatal(err)
	}
	var stored map[string]json.RawMessage
	if err := json.Unmarshal(data, &stored); err != nil {
		t.Fatal(err)
	}
	if _, exists := stored["dns_hosts"]; !exists {
		t.Fatalf("settings.json did not persist dns_hosts: %s", data)
	}

	// Legacy full writes that omit both canonical rewrites and dns_hosts keep
	// persisted mappings.
	legacy := service.Get()
	legacy.DNSRewrites = nil
	legacy.DNSHosts = nil
	legacy.Language = "en"
	saved, err = service.Update(legacy)
	if err != nil {
		t.Fatal(err)
	}
	if !reflect.DeepEqual(saved.DNSHosts, want) {
		t.Fatalf("legacy update lost dns_hosts: %#v", saved.DNSHosts)
	}
	// Explicit [] from a legacy client clears enabled exact rules.
	cleared := service.Get()
	cleared.DNSRewrites = nil
	cleared.DNSHosts = []DNSHost{}
	saved, err = service.Update(cleared)
	if err != nil {
		t.Fatal(err)
	}
	if len(saved.DNSHosts) != 0 {
		t.Fatalf("explicit clear kept dns_hosts: %#v", saved.DNSHosts)
	}
	// Invalid entries are rejected without changing persisted state.
	if _, err := service.UpdateFields(next, []string{"dns_hosts"}); err != nil {
		t.Fatal(err)
	}
	before := service.Get().DNSHosts
	invalid := service.Get()
	invalid.DNSHosts = []DNSHost{{Domain: "bad domain", IP: "10.0.0.1"}}
	if _, err := service.UpdateFields(invalid, []string{"dns_hosts"}); err == nil {
		t.Fatal("invalid dns_hosts was accepted")
	}
	if !reflect.DeepEqual(service.Get().DNSHosts, before) {
		t.Fatalf("rejected update changed dns_hosts: %#v", service.Get().DNSHosts)
	}
}

func TestNormalizeDNSHostsValidation(t *testing.T) {
	valid, err := normalizeDNSHosts([]DNSHost{
		{Domain: "LOCAL.Test.", IP: "127.0.0.1"},
		{Domain: "local.test", IP: "::1"},
	})
	if err != nil {
		t.Fatal(err)
	}
	if len(valid) != 2 || valid[0].Domain != "local.test" || valid[0].IP != "127.0.0.1" || valid[1].IP != "::1" {
		t.Fatalf("valid hosts = %#v", valid)
	}
	invalid := [][]DNSHost{
		{{Domain: "", IP: "10.0.0.1"}},
		{{Domain: "10.0.0.1", IP: "10.0.0.2"}},
		{{Domain: "999.1.1.1", IP: "10.0.0.2"}},
		{{Domain: "*.example.com", IP: "10.0.0.1"}},
		{{Domain: "example.com", IP: "not-an-ip"}},
		{{Domain: "example.com", IP: "0.0.0.0"}},
		{{Domain: "example.com", IP: "224.0.0.1"}},
		{{Domain: "example.com", IP: "fe80::1"}},
	}
	for _, hosts := range invalid {
		if _, err := normalizeDNSHosts(hosts); err == nil {
			t.Fatalf("expected error for hosts %#v", hosts)
		}
	}
	tooMany := make([]DNSHost, maxDNSHosts+1)
	for index := range tooMany {
		tooMany[index] = DNSHost{Domain: "example.com", IP: "10.0.0.1"}
	}
	if _, err := normalizeDNSHosts(tooMany); err == nil {
		t.Fatal("over-limit hosts were accepted")
	}
}
