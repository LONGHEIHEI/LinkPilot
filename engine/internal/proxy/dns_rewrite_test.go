package proxy

import (
	"context"
	"reflect"
	"testing"

	"github.com/LONGHEIHEI/LinkPilot/engine/internal/dns"
)

func TestResolveDNSRewriteOutcomesAndAttribution(t *testing.T) {
	config := dns.Config{
		Policy:        dns.PolicyOff,
		Strict:        true,
		LegacyServers: []string{"192.0.2.53"},
		Rewrites: []dns.RewriteRule{
			{Pattern: "apex.example", Targets: []string{"2001:db8::10", "192.0.2.10"}, Enabled: true},
			{Pattern: "*.wild.example", Targets: []string{"192.0.2.20"}, Enabled: true},
			{Pattern: "v4only.example", Targets: []string{"192.0.2.30"}, Enabled: true},
		},
	}
	server, err := New(Config{
		Adapters: []Adapter{{Name: "dual", SourceIP: "127.0.0.1", SourceIPv6: "::1"}},
		DNS:      config,
	})
	if err != nil {
		t.Fatal(err)
	}
	if _, err := server.Start(); err != nil {
		t.Fatal(err)
	}
	defer stopServer(t, server)
	dialer := installProxyFamilyResolver(t, server, config, map[string]proxyFamilyReply{
		"wild.example": {v4: []string{"192.0.2.40"}},
	})
	server.mu.Lock()
	server.dnsEgressAdapter = "dual"
	server.mu.Unlock()

	apex, err := server.TestResolveDNS(context.Background(), "apex.example", dns.RecordA)
	if err != nil {
		t.Fatal(err)
	}
	if !apex.Success || apex.Address != "192.0.2.10" || apex.Transport != "hosts" ||
		apex.Provider != "Hosts" || apex.Server != "hosts" ||
		apex.RewriteRule != "apex.example" || apex.RewriteMode != dns.RewriteModeExact ||
		!reflect.DeepEqual(apex.RewriteTargets, []string{"192.0.2.10", "2001:db8::10"}) ||
		!apex.Recorded || apex.Blocked {
		t.Fatalf("apex rewrite outcome = %+v", apex)
	}

	sub, err := server.TestResolveDNS(context.Background(), "a.b.wild.example", dns.RecordA)
	if err != nil {
		t.Fatal(err)
	}
	if !sub.Success || sub.Address != "192.0.2.20" || sub.Provider != "Hosts" ||
		sub.RewriteRule != "*.wild.example" || sub.RewriteMode != dns.RewriteModeWildcard ||
		!reflect.DeepEqual(sub.RewriteTargets, []string{"192.0.2.20"}) || !sub.Recorded {
		t.Fatalf("wildcard rewrite outcome = %+v", sub)
	}

	// The wildcard must not match the base domain; that lookup goes upstream.
	base, err := server.TestResolveDNS(context.Background(), "wild.example", dns.RecordA)
	if err != nil {
		t.Fatal(err)
	}
	if !base.Success || base.Address != "192.0.2.40" || base.RewriteRule != "" ||
		base.RewriteMode != "" || len(base.RewriteTargets) != 0 {
		t.Fatalf("wildcard apex outcome = %+v", base)
	}

	nodata, err := server.TestResolveDNS(context.Background(), "v4only.example", dns.RecordAAAA)
	if err != nil {
		t.Fatal(err)
	}
	if !nodata.Success || nodata.Address != "" || len(nodata.Addresses) != 0 || nodata.Blocked ||
		nodata.Provider != "Hosts" || nodata.RewriteRule != "v4only.example" ||
		nodata.RewriteMode != dns.RewriteModeExact ||
		!reflect.DeepEqual(nodata.RewriteTargets, []string{"192.0.2.30"}) || !nodata.Recorded {
		t.Fatalf("NODATA rewrite outcome = %+v", nodata)
	}

	queries := dialer.snapshot()
	if len(queries) != 1 || queries[0].domain != "wild.example" || queries[0].recordType != dns.RecordA {
		t.Fatalf("rewrite lookups leaked upstream: %+v", queries)
	}
	records, ok := server.DNSRecords()
	if !ok || len(records) != 4 {
		t.Fatalf("DNS records = %+v ok=%v", records, ok)
	}
	foundWildcard := false
	for _, record := range records {
		if record.Domain == "a.b.wild.example" {
			if record.Provider != "Hosts" || record.RewriteRule != "*.wild.example" ||
				record.RewriteMode != dns.RewriteModeWildcard ||
				!reflect.DeepEqual(record.RewriteTargets, []string{"192.0.2.20"}) {
				t.Fatalf("wildcard history record = %+v", record)
			}
			foundWildcard = true
		}
	}
	if !foundWildcard {
		t.Fatalf("DNS history missing wildcard record: %+v", records)
	}
}

func TestTestResolveDNSAcceptsRawRecordTypes(t *testing.T) {
	config := dns.Config{
		Policy:        dns.PolicyOff,
		Strict:        true,
		LegacyServers: []string{"192.0.2.53"},
		Rewrites: []dns.RewriteRule{
			{Pattern: "v4only.example", Targets: []string{"192.0.2.30"}, Enabled: true},
		},
	}
	server, err := New(Config{
		Adapters: []Adapter{{Name: "dual", SourceIP: "127.0.0.1", SourceIPv6: "::1"}},
		DNS:      config,
	})
	if err != nil {
		t.Fatal(err)
	}
	if _, err := server.Start(); err != nil {
		t.Fatal(err)
	}
	defer stopServer(t, server)
	dialer := installProxyFamilyResolver(t, server, config, nil)
	server.mu.Lock()
	server.dnsEgressAdapter = "dual"
	server.mu.Unlock()

	for _, recordType := range []dns.RecordType{dns.RecordTXT, dns.RecordSVCB, dns.RecordHTTPS} {
		outcome, err := server.TestResolveDNS(context.Background(), "v4only.example", recordType)
		if err != nil {
			t.Fatalf("%s: %v", recordType, err)
		}
		if !outcome.Success || outcome.RecordType != recordType || outcome.Address != "" ||
			len(outcome.Addresses) != 0 || outcome.Blocked || !outcome.Recorded {
			t.Fatalf("%s outcome = %+v", recordType, outcome)
		}
	}
	if queries := dialer.snapshot(); len(queries) != 0 {
		t.Fatalf("raw record diagnostics leaked upstream: %+v", queries)
	}
	if _, err := server.TestResolveDNS(context.Background(), "v4only.example", dns.RecordType("ANY")); err == nil {
		t.Fatal("unsupported ANY record type unexpectedly accepted")
	}
}
