package dns

import (
	"context"
	"sync/atomic"
	"testing"
)

func TestNormalizeConfigHostsValidatesCanonicalizesAndDeduplicates(t *testing.T) {
	config, err := NormalizeConfig(Config{
		Policy: PolicyOff,
		Hosts: []HostMapping{
			{Domain: "B.Example.COM.", IP: "10.0.0.2"},
			{Domain: "b.example.com", IP: "10.0.0.2"},
			{Domain: "a.example.com", IP: "2001:db8::1"},
			{Domain: "a.example.com", IP: "10.0.0.1"},
		},
	})
	if err != nil {
		t.Fatal(err)
	}
	if len(config.Hosts) != 3 {
		t.Fatalf("hosts = %#v, want 3 deduplicated entries", config.Hosts)
	}
	if config.Hosts[0] != (HostMapping{Domain: "a.example.com", IP: "10.0.0.1"}) ||
		config.Hosts[1] != (HostMapping{Domain: "a.example.com", IP: "2001:db8::1"}) ||
		config.Hosts[2] != (HostMapping{Domain: "b.example.com", IP: "10.0.0.2"}) {
		t.Fatalf("unexpected canonical hosts order: %#v", config.Hosts)
	}

	invalid := [][]HostMapping{
		{{Domain: "", IP: "10.0.0.1"}},
		{{Domain: "10.0.0.1", IP: "10.0.0.2"}},
		{{Domain: "*.example.com", IP: "10.0.0.1"}},
		{{Domain: "bad domain.com", IP: "10.0.0.1"}},
		{{Domain: "example.com", IP: "not-an-ip"}},
		{{Domain: "example.com", IP: "0.0.0.0"}},
		{{Domain: "example.com", IP: "224.0.0.1"}},
		{{Domain: "example.com", IP: "fe80::1"}},
	}
	for _, hosts := range invalid {
		if _, err := NormalizeConfig(Config{Policy: PolicyOff, Hosts: hosts}); err == nil {
			t.Fatalf("expected error for hosts %#v", hosts)
		}
	}
}

func TestResolverPrioritizesHostsBeforeUpstreamAndHistory(t *testing.T) {
	var dials atomic.Int64
	resolver, err := New(context.Background(), Config{
		Policy:        PolicyOff,
		LegacyServers: []string{"192.0.2.53"},
		Strict:        true,
		Hosts: []HostMapping{
			{Domain: "host.example", IP: "10.0.0.2"},
			{Domain: "host.example", IP: "10.0.0.1"},
			{Domain: "v6.example", IP: "2001:db8::10"},
		},
	}, answeringDialer(t, &dials, "192.0.2.99", 60, 0))
	if err != nil {
		t.Fatal(err)
	}

	result, record, err := resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "HOST.example.", RecordType: RecordA, Binding: loopbackBinding,
	})
	if err != nil {
		t.Fatal(err)
	}
	if dials.Load() != 0 {
		t.Fatalf("hosts lookup dialed upstream %d times", dials.Load())
	}
	if result.Transport != "hosts" || result.Server != "hosts" || result.Cached ||
		result.ExpiresAt != nil || result.Address != "10.0.0.1" ||
		len(result.Addresses) != 2 || result.Addresses[1] != "10.0.0.2" {
		t.Fatalf("unexpected hosts result: %+v", result)
	}
	if record.Transport != "hosts" || record.Provider != "Hosts" || record.Server != "hosts" ||
		record.Cached || !record.Success || record.Address != "10.0.0.1" || record.Domain != "host.example" {
		t.Fatalf("unexpected hosts history record: %+v", record)
	}
	// Hosts answers are deliberately not cached, so repeat lookups still record
	// Hosts attribution and never enter the resolver cache.
	if status := resolver.Status(); status.CacheEntries != 0 {
		t.Fatalf("hosts answer entered cache: %+v", status)
	}
	if records := resolver.Records(); len(records) != 1 || records[0].Provider != "Hosts" {
		t.Fatalf("history = %#v", records)
	}

	// The mapped domain has only an IPv6 target; an A lookup is authoritative
	// NODATA instead of falling through to the configured upstream.
	fallback, err := resolver.Resolve(context.Background(), Query{
		Domain: "v6.example", RecordType: RecordA, Binding: loopbackBinding,
	})
	if err != nil {
		t.Fatal(err)
	}
	if dials.Load() != 0 || fallback.Transport != "hosts" || fallback.Server != "hosts" ||
		fallback.Address != "" || len(fallback.Addresses) != 0 ||
		fallback.RewriteRule != "v6.example" || fallback.RewriteMode != RewriteModeExact ||
		len(fallback.RewriteTargets) != 1 || fallback.RewriteTargets[0] != "2001:db8::10" {
		t.Fatalf("A should be authoritative NODATA: dials=%d result=%+v", dials.Load(), fallback)
	}
	if status := resolver.Status(); status.CacheEntries != 0 {
		t.Fatalf("NODATA hosts answer entered cache: %+v", status)
	}

	v6Result, err := resolver.Resolve(context.Background(), Query{
		Domain: "v6.example", RecordType: RecordAAAA, Binding: loopbackBinding,
	})
	if err != nil || v6Result.Transport != "hosts" || v6Result.Address != "2001:db8::10" {
		t.Fatalf("IPv6 hosts lookup = %+v, err=%v", v6Result, err)
	}
}

func TestResolverSkipsHostsForSystemPolicy(t *testing.T) {
	var dials atomic.Int64
	resolver, err := New(context.Background(), Config{
		Policy:        PolicySystem,
		LegacyServers: []string{"192.0.2.53"},
		Strict:        true,
		Hosts:         []HostMapping{{Domain: "host.example", IP: "10.0.0.1"}},
	}, answeringDialer(t, &dials, "192.0.2.77", 60, 0))
	if err != nil {
		t.Fatal(err)
	}
	result, err := resolver.Resolve(context.Background(), Query{
		Domain: "host.example", RecordType: RecordA, Binding: loopbackBinding,
	})
	if err != nil {
		t.Fatal(err)
	}
	if result.Transport == "hosts" || result.Address != "192.0.2.77" || dials.Load() == 0 {
		t.Fatalf("system policy must bypass hosts: dials=%d result=%+v", dials.Load(), result)
	}
}
