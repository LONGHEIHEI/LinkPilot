package services

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestSettingsStartupErrorIdentifiesAndPreservesFile(t *testing.T) {
	t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
	path := filepath.Join(settingsDirectory(), "settings.json")
	if err := os.MkdirAll(filepath.Dir(path), 0700); err != nil {
		t.Fatal(err)
	}
	data := []byte(`{"dns_domain_rules":[{"domain":"not a domain","server":"1.1.1.1"}]}`)
	if err := os.WriteFile(path, data, 0600); err != nil {
		t.Fatal(err)
	}
	s := NewSettingsService()
	if s.StartupError() == nil || s.StartupErrorPath() != path || !strings.Contains(s.StartupError().Error(), "DNS 域名规则无效") {
		t.Fatalf("incorrect startup guidance: %s / %v", s.StartupErrorPath(), s.StartupError())
	}
	if _, err := s.Update(DefaultSettings()); err == nil {
		t.Fatal("failed load allowed overwrite")
	}
	after, err := os.ReadFile(path)
	if err != nil || string(after) != string(data) {
		t.Fatal("settings input changed")
	}
}

func TestDuplicateAdapterSourcesAreActionable(t *testing.T) {
	adapters := []AdapterView{
		{Name: "Ethernet", IfIndex: 7, Address: "172.22.63.37"},
		{Name: "WLAN", IfIndex: 9, Address: "172.22.63.37"},
	}
	err := validateAdapterSources(adapters)
	if err == nil || !strings.Contains(err.Error(), "Ethernet") || !strings.Contains(err.Error(), "WLAN") || !strings.Contains(err.Error(), "172.22.63.37") {
		t.Fatalf("missing conflict detail: %v", err)
	}
	if err := validateAdapterSources(adapters[:1]); err != nil {
		t.Fatal(err)
	}
	adapters[1].Address = "172.22.63.38"
	if err := validateAdapterSources(adapters); err != nil {
		t.Fatal(err)
	}
	adapters[0].SourceIPv6 = "2001:db8::1"
	adapters[1].SourceIPv6 = "2001:db8:0:0::1"
	if err := validateAdapterSources(adapters); err == nil {
		t.Fatal("equivalent IPv6 sources accepted")
	}
}

func TestPreflightEnvironmentAllowsStartButInvalidSourcesStillBlock(t *testing.T) {
	platform := tunPlatformSnapshot{PrivilegeBrokerAvailable: true, WFPReady: true,
		RouteScanError: "timeout", NetworkRisks: []string{"Hyper-V virtual adapter", "ICS running"}}
	s := testTunService(t, platform)
	snapshot, err := s.Preflight([]string{"ethernet"})
	if err != nil || !snapshot.Ready {
		t.Fatalf("unexpected failure: %v %+v", err, snapshot)
	}
	for _, issue := range snapshot.Issues {
		if issue.Level != "info" {
			t.Fatalf("environment raised a warning: %+v", issue)
		}
	}
	platform.DefaultRouteAliases = []string{"Clash"}
	s.inspectPlatform = func(bool) tunPlatformSnapshot { return platform }
	snapshot, _ = s.Preflight([]string{"ethernet"})
	if !snapshot.Ready || !hasTunIssue(snapshot, "foreign_tun") {
		t.Fatal("route overlap should be visible without vetoing startup")
	}
	s.listAdapters = func() ([]AdapterView, error) {
		return []AdapterView{
			{ID: "ethernet", Name: "Ethernet", Address: "172.22.63.37"},
			{ID: "wlan", Name: "WLAN", Address: "172.22.63.37"},
		}, nil
	}
	snapshot, _ = s.Preflight([]string{"ethernet", "wlan"})
	if snapshot.Ready || !hasTunIssue(snapshot, "duplicate_source_ip") {
		t.Fatal("duplicate source passed preflight")
	}
}
