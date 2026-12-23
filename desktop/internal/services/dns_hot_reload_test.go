package services

import (
	"context"
	"errors"
	"strings"
	"testing"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/engineclient"
)

func newHotReloadTestEngine(t *testing.T) (*EngineService, *SettingsService) {
	t.Helper()
	t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
	settings := NewSettingsService()
	engine := &EngineService{
		settings:      settings,
		client:        engineclient.New(),
		lifecycleGate: make(chan struct{}, 1),
	}
	return engine, settings
}

func installHotReloadRuntime(engine *EngineService, settings AppSettings, fallback bool, egressAdapter string) {
	runtime := newTUNDNSRuntimeState(
		settings, desiredEffectiveDNSPolicy(settings, fallback), egressAdapter,
	)
	engine.mu.Lock()
	engine.dnsFallbackApplied = fallback
	engine.tunDNSRuntime = runtime
	engine.mu.Unlock()
}

func TestApplySettingsUpdateHotAppliesDNSInRunningTUN(t *testing.T) {
	engine, settings := newHotReloadTestEngine(t)
	initial := settings.Get()
	initial.DNSMode = DNSModeRedirHost
	if _, err := settings.UpdateFields(initial, []string{"dns_mode"}); err != nil {
		t.Fatal(err)
	}
	installHotReloadRuntime(engine, settings.Get(), false, "Ethernet")

	var configured []tunDNSConfigurePayload
	engine.configureDNS = func(_ context.Context, payload tunDNSConfigurePayload) error {
		configured = append(configured, payload)
		return nil
	}

	values := settings.Get()
	values.DNSPolicy = "doh"
	values.DNSServers = []string{"9.9.9.9", "8.8.8.8"}
	values.DoHServers = []string{"https://doh.example.com:8443/custom/query?profile=test"}
	values.DNSDomainRules = []DNSDomainRule{
		{Domain: "example.com", Server: "https://dns.example.com/dns-query", AddressFamily: "auto"},
	}
	values.DNSRewrites = []DNSRewriteRule{
		{Pattern: "exact.example.com", Targets: []string{"10.0.0.1"}, Enabled: true},
	}
	fields := []string{"dns_policy", "dns_servers", "doh_servers", "dns_domain_rules", "dns_rewrites"}
	updated, meta, err := engine.ApplySettingsUpdate(context.Background(), values, fields)
	if err != nil {
		t.Fatalf("ApplySettingsUpdate: %v", err)
	}
	if !meta.HotApplied || meta.RestartRequired || meta.RestartReason != "" {
		t.Fatalf("meta = %+v, want hot applied without restart", meta)
	}
	if len(meta.AppliedFields) != len(fields) {
		t.Fatalf("applied_fields = %v, want %v", meta.AppliedFields, fields)
	}
	if len(configured) != 1 {
		t.Fatalf("dns.configure calls = %d, want 1", len(configured))
	}
	payload := configured[0]
	if payload.Policy != "doh" || payload.Strict != true || payload.EgressAdapter != "Ethernet" {
		t.Fatalf("payload = %+v", payload)
	}
	if payload.CacheTTLMS != tunDNSCacheTTLMS || payload.QueryTimeoutMS != tunDNSQueryTimeoutMS {
		t.Fatalf("payload timing = %+v", payload)
	}
	if len(payload.LegacyServers) != 2 || payload.LegacyServers[0] != "9.9.9.9" {
		t.Fatalf("legacy servers = %v", payload.LegacyServers)
	}
	if len(payload.DoHServers) != 1 || !strings.Contains(payload.DoHServers[0], "/custom/query?profile=test") {
		t.Fatalf("doh servers lost path: %v", payload.DoHServers)
	}
	if len(payload.DomainRules) != 1 || payload.DomainRules[0].Server != "https://dns.example.com/dns-query" {
		t.Fatalf("domain rules = %+v", payload.DomainRules)
	}
	if len(payload.Rewrites) != 1 || payload.Rewrites[0].Pattern != "exact.example.com" {
		t.Fatalf("rewrites = %+v", payload.Rewrites)
	}
	if len(payload.Hosts) != 1 || payload.Hosts[0].Domain != "exact.example.com" || payload.Hosts[0].IP != "10.0.0.1" {
		t.Fatalf("hosts = %+v", payload.Hosts)
	}
	if updated.DNSPolicy != "doh" || len(updated.DoHServers) != 1 {
		t.Fatalf("updated settings = %+v", updated)
	}
	if required, reason := engine.PendingTUNSRestart(); required {
		t.Fatalf("pending restart after hot apply: %q", reason)
	}

	// Saving the same canonical configuration again must not re-send dns.configure.
	if _, meta, err = engine.ApplySettingsUpdate(context.Background(), updated, fields); err != nil {
		t.Fatal(err)
	}
	if meta.HotApplied || meta.RestartRequired || len(configured) != 1 {
		t.Fatalf("no-op save meta=%+v calls=%d", meta, len(configured))
	}
}

func TestApplySettingsUpdateRestartRequiredCases(t *testing.T) {
	cases := []struct {
		name          string
		initialPolicy string
		mutate        func(*AppSettings)
		fields        []string
		wantReason    string
	}{
		{
			name: "dns mode",
			mutate: func(values *AppSettings) {
				values.DNSMode = DNSModeRedirHost
			},
			fields:     []string{"dns_mode"},
			wantReason: "dns_mode_changed",
		},
		{
			name: "fakeip domain rules",
			mutate: func(values *AppSettings) {
				values.DNSDomainRules = []DNSDomainRule{{Domain: "example.com", Server: "1.1.1.1"}}
			},
			fields:     []string{"dns_domain_rules"},
			wantReason: "dns_domain_rules_changed",
		},
		{
			name: "fakeip rewrites",
			mutate: func(values *AppSettings) {
				values.DNSRewrites = []DNSRewriteRule{{Pattern: "*.example.com", Targets: []string{"10.0.0.1"}, Enabled: true}}
			},
			fields:     []string{"dns_rewrites"},
			wantReason: "dns_rewrites_changed",
		},
		{
			name: "system policy",
			mutate: func(values *AppSettings) {
				values.DNSPolicy = "system"
			},
			fields:     []string{"dns_policy"},
			wantReason: "dns_policy_changed",
		},
		{
			name: "egress fields",
			mutate: func(values *AppSettings) {
				values.DNSEgressMode = DNSEgressAdapter
				values.DNSAdapterID = "nic-1"
			},
			fields:     []string{"dns_egress_mode", "dns_adapter_id"},
			wantReason: "dns_egress_changed",
		},
		{
			name:          "fakeip flip",
			initialPolicy: "off",
			mutate: func(values *AppSettings) {
				values.DNSPolicy = "auto"
			},
			fields:     []string{"dns_policy"},
			wantReason: "enable_fakeip",
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			engine, settings := newHotReloadTestEngine(t)
			if tc.initialPolicy != "" {
				initial := settings.Get()
				initial.DNSPolicy = tc.initialPolicy
				if _, err := settings.UpdateFields(initial, []string{"dns_policy"}); err != nil {
					t.Fatal(err)
				}
			}
			installHotReloadRuntime(engine, settings.Get(), false, "Ethernet")
			configureCalls := 0
			engine.configureDNS = func(context.Context, tunDNSConfigurePayload) error {
				configureCalls++
				return nil
			}
			values := settings.Get()
			tc.mutate(&values)
			updated, meta, err := engine.ApplySettingsUpdate(context.Background(), values, tc.fields)
			if err != nil {
				t.Fatalf("ApplySettingsUpdate: %v", err)
			}
			if meta.HotApplied || !meta.RestartRequired || meta.RestartReason != tc.wantReason {
				t.Fatalf("meta = %+v, want restart %q", meta, tc.wantReason)
			}
			if configureCalls != 0 {
				t.Fatalf("restart-required update called dns.configure %d times", configureCalls)
			}
			if required, reason := engine.PendingTUNSRestart(); !required || reason != tc.wantReason {
				t.Fatalf("PendingTUNSRestart = %v, %q; want true, %q", required, reason, tc.wantReason)
			}
			if tc.wantReason == "dns_mode_changed" && updated.DNSMode != DNSModeRedirHost {
				t.Fatalf("settings not persisted on restart-only update: %+v", updated)
			}
		})
	}
}

func TestApplySettingsUpdateRollbackPreservesUnrelatedChanges(t *testing.T) {
	engine, settings := newHotReloadTestEngine(t)
	initial := settings.Get()
	initial.DNSMode = DNSModeRedirHost
	initial.Language = "en"
	if _, err := settings.UpdateFields(initial, []string{"dns_mode", "language"}); err != nil {
		t.Fatal(err)
	}
	before := settings.Get()
	installHotReloadRuntime(engine, before, false, "Ethernet")
	engine.configureDNS = func(context.Context, tunDNSConfigurePayload) error {
		// Simulate an unrelated save racing the hot update.
		concurrent := settings.Get()
		concurrent.Language = "zh"
		if _, err := settings.UpdateFields(concurrent, []string{"language"}); err != nil {
			t.Errorf("concurrent language update: %v", err)
		}
		return errors.New("resolver rejected configuration")
	}

	values := before
	values.DNSPolicy = "off"
	values.DNSServers = []string{"9.9.9.9"}
	_, meta, err := engine.ApplySettingsUpdate(
		context.Background(), values, []string{"dns_policy", "dns_servers"},
	)
	if err == nil || !strings.Contains(err.Error(), "DNS 设置热更新失败") {
		t.Fatalf("err = %v, want hot-update failure", err)
	}
	if meta.HotApplied || meta.RestartRequired {
		t.Fatalf("failed update meta = %+v", meta)
	}
	after := settings.Get()
	if after.DNSPolicy != before.DNSPolicy || after.DNSServer != before.DNSServer {
		t.Fatalf("DNS fields not rolled back: before=%+v after=%+v", before, after)
	}
	if len(settingsDNSServers(after)) != 1 || settingsDNSServers(after)[0] != "223.5.5.5" {
		t.Fatalf("rolled back DNS servers = %v", settingsDNSServers(after))
	}
	if after.Language != "zh" {
		t.Fatalf("unrelated concurrent change was lost: language=%q", after.Language)
	}
	if required, reason := engine.PendingTUNSRestart(); required {
		t.Fatalf("failed hot update left pending restart: %q", reason)
	}
}

func TestApplySettingsUpdateNonDNSDoesNotWaitForLifecycle(t *testing.T) {
	engine, settings := newHotReloadTestEngine(t)
	// Simulate an engine lifecycle operation owning the gate. A non-DNS save
	// must complete without waiting on it or touching dns.configure.
	engine.lifecycleGate <- struct{}{}
	defer func() { <-engine.lifecycleGate }()
	configureCalls := 0
	engine.configureDNS = func(context.Context, tunDNSConfigurePayload) error {
		configureCalls++
		return nil
	}
	values := settings.Get()
	values.Language = "en"
	if values.Language == settings.Get().Language {
		values.Language = "zh"
	}
	updated, meta, err := engine.ApplySettingsUpdate(
		context.Background(), values, []string{"language"},
	)
	if err != nil {
		t.Fatalf("ApplySettingsUpdate non-DNS: %v", err)
	}
	if updated.Language != values.Language || meta.HotApplied || meta.RestartRequired {
		t.Fatalf("updated=%+v meta=%+v", updated, meta)
	}
	if configureCalls != 0 {
		t.Fatalf("non-DNS update called dns.configure %d times", configureCalls)
	}
}

func TestPendingTUNSRestartClearsWhenRuntimeStops(t *testing.T) {
	engine, settings := newHotReloadTestEngine(t)
	installHotReloadRuntime(engine, settings.Get(), false, "Ethernet")
	values := settings.Get()
	values.DNSPolicy = "system"
	if _, err := settings.UpdateFields(values, []string{"dns_policy"}); err != nil {
		t.Fatal(err)
	}
	if required, reason := engine.PendingTUNSRestart(); !required || reason != "dns_policy_changed" {
		t.Fatalf("PendingTUNSRestart = %v, %q", required, reason)
	}
	engine.mu.Lock()
	engine.tunDNSRuntime = nil
	engine.mu.Unlock()
	if required, reason := engine.PendingTUNSRestart(); required {
		t.Fatalf("stopped runtime still pending restart: %q", reason)
	}
}
