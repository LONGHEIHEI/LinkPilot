package dns

import (
	"context"
	"encoding/binary"
	"encoding/json"
	"net"
	"reflect"
	"strings"
	"sync/atomic"
	"testing"
	"time"
)

func TestRewriteRuleJSONEnabledDefaultsAndPreservesFalse(t *testing.T) {
	var defaulted RewriteRule
	if err := json.Unmarshal([]byte(`{"pattern":"example.com","targets":["192.0.2.1"]}`), &defaulted); err != nil {
		t.Fatal(err)
	}
	if !defaulted.Enabled {
		t.Fatalf("omitted enabled must default true: %+v", defaulted)
	}
	var disabled RewriteRule
	if err := json.Unmarshal([]byte(`{"pattern":"example.com","targets":["192.0.2.1"],"enabled":false}`), &disabled); err != nil {
		t.Fatal(err)
	}
	if disabled.Enabled {
		t.Fatalf("explicit false must stay false: %+v", disabled)
	}
	encoded, err := json.Marshal(disabled)
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(encoded), `"enabled":false`) {
		t.Fatalf("disabled rule marshal = %s, want explicit enabled:false", encoded)
	}
}

func TestNormalizeRewriteRulesCanonicalizesAndValidates(t *testing.T) {
	rules := []RewriteRule{
		{Pattern: "Example.COM.", Targets: []string{"2001:db8::1", "192.0.2.2", "192.0.2.2"}, Enabled: true},
		{Pattern: "*.Sub.Example.COM", Targets: []string{"::ffff:192.0.2.3"}, Enabled: true},
		{Pattern: ".Example.NET.", Targets: []string{"192.0.2.4"}, Enabled: false},
	}
	canonical, compiled, err := normalizeRewriteRules(rules)
	if err != nil {
		t.Fatal(err)
	}
	if canonical[0].Pattern != "example.com" ||
		!reflect.DeepEqual(canonical[0].Targets, []string{"192.0.2.2", "2001:db8::1"}) ||
		!canonical[0].Enabled {
		t.Fatalf("exact canonical rule = %+v", canonical[0])
	}
	if canonical[1].Pattern != "*.sub.example.com" ||
		!reflect.DeepEqual(canonical[1].Targets, []string{"192.0.2.3"}) {
		t.Fatalf("wildcard canonical rule = %+v", canonical[1])
	}
	if canonical[2].Pattern != "*.example.net" || canonical[2].Enabled {
		t.Fatalf("leading-dot canonical rule = %+v", canonical[2])
	}
	if !compiled[2].Wildcard || compiled[0].Wildcard {
		t.Fatalf("compiled modes = %+v", compiled)
	}

	duplicates := [][]RewriteRule{
		{
			{Pattern: "example.com", Targets: []string{"192.0.2.1"}, Enabled: true},
			{Pattern: "EXAMPLE.com.", Targets: []string{"192.0.2.2"}, Enabled: true},
		},
		{
			{Pattern: ".example.com", Targets: []string{"192.0.2.1"}, Enabled: true},
			{Pattern: "*.example.com", Targets: []string{"192.0.2.2"}, Enabled: true},
		},
	}
	for _, duplicate := range duplicates {
		if _, _, err := normalizeRewriteRules(duplicate); err == nil {
			t.Fatalf("expected duplicate pattern error for %+v", duplicate)
		}
	}

	invalidPatterns := []string{
		"", "   ", "*", "**.example.com", "*foo.example.com", "foo.*.example.com",
		"10.0.0.1", "::1", "123.456", "bad domain.example", "bad..example.com",
		".", "*..example.com", "-bad.example.com",
	}
	for _, pattern := range invalidPatterns {
		if _, _, _, err := normalizeRewritePattern(pattern); err == nil {
			t.Fatalf("expected invalid pattern %q to be rejected", pattern)
		}
	}

	invalidTargets := [][]string{
		nil, {}, {""}, {"not-an-ip"},
		{"0.0.0.0"}, {"::"}, {"224.0.0.1"}, {"ff02::1"}, {"fe80::1"}, {"169.254.1.1"},
		{"fe80::1%eth0"},
	}
	for _, targets := range invalidTargets {
		if _, _, err := normalizeRewriteTargets(targets); err == nil {
			t.Fatalf("expected invalid targets %#v to be rejected", targets)
		}
	}

	if _, err := New(context.Background(), Config{
		Policy:   PolicyOff,
		Rewrites: []RewriteRule{{Pattern: "example.com", Targets: []string{"192.0.2.1"}, Enabled: true}},
	}, answeringDialer(t, new(atomic.Int64), "192.0.2.99", 60, 0)); err != nil {
		t.Fatalf("valid rewrite config rejected: %v", err)
	}
}

func TestRewritePatternSemanticsPriorityAndDisabledRules(t *testing.T) {
	var dials atomic.Int64
	resolver, err := New(context.Background(), Config{
		Policy:        PolicyOff,
		LegacyServers: []string{"192.0.2.53"},
		Strict:        true,
		Rewrites: []RewriteRule{
			{Pattern: "*.example.com", Targets: []string{"192.0.2.10"}, Enabled: true},
			{Pattern: "*.deep.example.com", Targets: []string{"192.0.2.20"}, Enabled: true},
			{Pattern: "exact.example.com", Targets: []string{"192.0.2.30"}, Enabled: true},
			{Pattern: "*.disabled.example", Targets: []string{"192.0.2.40"}, Enabled: false},
		},
	}, answeringDialer(t, &dials, "192.0.2.99", 60, 0))
	if err != nil {
		t.Fatal(err)
	}

	cases := []struct {
		domain     string
		wantIP     string
		wantRule   string
		wantMode   string
		wantTarget []string
	}{
		{"example.com", "192.0.2.99", "", "", nil}, // wildcard does not match apex -> upstream
		{"www.example.com", "192.0.2.10", "*.example.com", RewriteModeWildcard, []string{"192.0.2.10"}},
		{"a.b.deep.example.com", "192.0.2.20", "*.deep.example.com", RewriteModeWildcard, []string{"192.0.2.20"}},
		{"exact.example.com", "192.0.2.30", "exact.example.com", RewriteModeExact, []string{"192.0.2.30"}},
		{"sub.disabled.example", "192.0.2.99", "", "", nil},
	}
	for _, test := range cases {
		result, record, err := resolver.ResolveWithRecord(context.Background(), Query{
			Domain: test.domain, RecordType: RecordA, Binding: loopbackBinding,
		})
		if err != nil {
			t.Fatalf("%s: %v", test.domain, err)
		}
		if result.Address != test.wantIP || result.RewriteRule != test.wantRule || result.RewriteMode != test.wantMode {
			t.Fatalf("%s result = %+v, want ip=%q rule=%q mode=%q", test.domain, result, test.wantIP, test.wantRule, test.wantMode)
		}
		if test.wantRule != "" {
			if result.Transport != "hosts" || result.Server != "hosts" || record.Transport != "hosts" ||
				record.Provider != "Hosts" || record.RewriteRule != test.wantRule ||
				record.RewriteMode != test.wantMode || !reflect.DeepEqual(record.RewriteTargets, test.wantTarget) {
				t.Fatalf("%s rewrite metadata result=%+v record=%+v", test.domain, result, record)
			}
		}
	}
	// Only the apex and the disabled wildcard hit the upstream.
	if dials.Load() != 2 {
		t.Fatalf("upstream dials = %d, want 2", dials.Load())
	}
	if status := resolver.Status(); status.CacheEntries != 2 {
		t.Fatalf("rewrite answers entered cache: %+v", status)
	}
}

func TestRewriteMultiTargetFamilyNODATAAndNoCache(t *testing.T) {
	var dials atomic.Int64
	resolver, err := New(context.Background(), Config{
		Policy:        PolicyOff,
		LegacyServers: []string{"192.0.2.53"},
		Strict:        true,
		CacheTTL:      time.Minute,
		Rewrites: []RewriteRule{
			{Pattern: "dual.example", Targets: []string{"2001:db8::2", "192.0.2.2", "192.0.2.1", "2001:db8::1"}, Enabled: true},
			{Pattern: "v4.example", Targets: []string{"192.0.2.5"}, Enabled: true},
		},
	}, answeringDialer(t, &dials, "192.0.2.99", 60, 0))
	if err != nil {
		t.Fatal(err)
	}

	a, aRecord, err := resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "dual.example", RecordType: RecordA, Binding: loopbackBinding,
	})
	if err != nil {
		t.Fatal(err)
	}
	if !reflect.DeepEqual(a.Addresses, []string{"192.0.2.1", "192.0.2.2"}) || a.Address != "192.0.2.1" ||
		a.Cached || a.ExpiresAt != nil || a.RewriteRule != "dual.example" ||
		!reflect.DeepEqual(a.RewriteTargets, []string{"192.0.2.1", "192.0.2.2", "2001:db8::1", "2001:db8::2"}) ||
		!reflect.DeepEqual(aRecord.Addresses, []string{"192.0.2.1", "192.0.2.2"}) {
		t.Fatalf("dual A result=%+v record=%+v", a, aRecord)
	}
	aaaa, aaaaRecord, err := resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "dual.example", RecordType: RecordAAAA, Binding: loopbackBinding,
	})
	if err != nil {
		t.Fatal(err)
	}
	if !reflect.DeepEqual(aaaa.Addresses, []string{"2001:db8::1", "2001:db8::2"}) || aaaa.Address != "2001:db8::1" ||
		!reflect.DeepEqual(aaaaRecord.RewriteTargets, a.RewriteTargets) {
		t.Fatalf("dual AAAA result=%+v record=%+v", aaaa, aaaaRecord)
	}

	// A rule with only IPv4 targets answers AAAA with successful empty NODATA.
	// It must not fall through to upstream or populate/consult the cache.
	empty, emptyRecord, err := resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "v4.example", RecordType: RecordAAAA, Binding: loopbackBinding,
	})
	if err != nil {
		t.Fatal(err)
	}
	if !emptyRecord.Success || empty.Address != "" || len(empty.Addresses) != 0 ||
		empty.Transport != "hosts" || empty.RewriteRule != "v4.example" ||
		!reflect.DeepEqual(empty.RewriteTargets, []string{"192.0.2.5"}) || empty.Cached {
		t.Fatalf("v4 NODATA result=%+v record=%+v", empty, emptyRecord)
	}
	if dials.Load() != 0 || resolver.Status().CacheEntries != 0 {
		t.Fatalf("rewrite/NODATA touched upstream or cache: dials=%d status=%+v", dials.Load(), resolver.Status())
	}
	records := resolver.Records()
	if len(records) != 3 {
		t.Fatalf("history = %#v", records)
	}
	nodataRecord := records[0]
	if nodataRecord.Domain != "v4.example" || nodataRecord.RewriteMode != RewriteModeExact ||
		!reflect.DeepEqual(nodataRecord.RewriteTargets, []string{"192.0.2.5"}) ||
		nodataRecord.Provider != "Hosts" || !nodataRecord.Success || nodataRecord.Address != "" {
		t.Fatalf("NODATA history record = %+v", nodataRecord)
	}
}

func TestRewriteStrictAddressFamilyPolicy(t *testing.T) {
	var dials atomic.Int64
	resolver, err := New(context.Background(), Config{
		Policy:        PolicyOff,
		LegacyServers: []string{"192.0.2.53"},
		Strict:        true,
		DomainRules: []DomainRule{
			{Domain: "v4only.example", Server: "", AddressFamily: AddressFamilyIPv4},
			{Domain: "v6only.example", Server: "", AddressFamily: AddressFamilyIPv6},
		},
		Rewrites: []RewriteRule{
			{Pattern: "v4only.example", Targets: []string{"192.0.2.1", "2001:db8::1"}, Enabled: true},
			{Pattern: "v6only.example", Targets: []string{"192.0.2.2", "2001:db8::2"}, Enabled: true},
			{Pattern: "v4rewrite.example", Targets: []string{"192.0.2.3", "2001:db8::3"}, Enabled: true},
		},
	}, answeringDialer(t, &dials, "192.0.2.99", 60, 0))
	if err != nil {
		t.Fatal(err)
	}

	// Strict ipv4 blocks AAAA before rewrite; A returns only IPv4 rewrite targets.
	blocked, blockedRecord, err := resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "v4only.example", RecordType: RecordAAAA, Binding: loopbackBinding,
	})
	if err != nil || !blocked.Blocked || !blockedRecord.Blocked || blocked.Transport != "rule" ||
		blocked.Address != "" || blocked.RewriteRule != "" || blockedRecord.RewriteRule != "" ||
		blocked.AddressFamily != AddressFamilyIPv4 || blocked.MatchedRule != "v4only.example" {
		t.Fatalf("strict ipv4 blocked AAAA = %+v record=%+v err=%v", blocked, blockedRecord, err)
	}
	v4, v4Record, err := resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "v4only.example", RecordType: RecordA, Binding: loopbackBinding,
	})
	if err != nil || !reflect.DeepEqual(v4.Addresses, []string{"192.0.2.1"}) ||
		v4.RewriteRule != "v4only.example" || v4.MatchedRule != "v4only.example" ||
		v4.AddressFamily != AddressFamilyIPv4 || v4Record.Provider != "Hosts" {
		t.Fatalf("strict ipv4 allowed A = %+v record=%+v err=%v", v4, v4Record, err)
	}

	// Strict ipv6 blocks A before rewrite; AAAA returns only IPv6 rewrite targets.
	blocked6, _, err := resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "v6only.example", RecordType: RecordA, Binding: loopbackBinding,
	})
	if err != nil || !blocked6.Blocked || blocked6.Address != "" || blocked6.RewriteRule != "" ||
		blocked6.AddressFamily != AddressFamilyIPv6 {
		t.Fatalf("strict ipv6 blocked A = %+v err=%v", blocked6, err)
	}
	v6, _, err := resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "v6only.example", RecordType: RecordAAAA, Binding: loopbackBinding,
	})
	if err != nil || !reflect.DeepEqual(v6.Addresses, []string{"2001:db8::2"}) ||
		v6.RewriteRule != "v6only.example" || v6.AddressFamily != AddressFamilyIPv6 {
		t.Fatalf("strict ipv6 allowed AAAA = %+v err=%v", v6, err)
	}

	// Even without a per-domain strict rule, rewriteResult filters targets by
	// requested family, so no forbidden-family answer leaks across.
	if a, _, err := resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "v4rewrite.example", RecordType: RecordA, Binding: loopbackBinding,
	}); err != nil || !reflect.DeepEqual(a.Addresses, []string{"192.0.2.3"}) {
		t.Fatalf("filtered A = %+v err=%v", a, err)
	}
	if aaaa, _, err := resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "v4rewrite.example", RecordType: RecordAAAA, Binding: loopbackBinding,
	}); err != nil || !reflect.DeepEqual(aaaa.Addresses, []string{"2001:db8::3"}) {
		t.Fatalf("filtered AAAA = %+v err=%v", aaaa, err)
	}
	if dials.Load() != 0 {
		t.Fatalf("rewrite lookups dialed upstream %d times", dials.Load())
	}
}

func TestRewriteSystemPolicyBypassesRewrites(t *testing.T) {
	var dials atomic.Int64
	resolver, err := New(context.Background(), Config{
		Policy:        PolicySystem,
		LegacyServers: []string{"192.0.2.53"},
		Strict:        true,
		Rewrites: []RewriteRule{
			{Pattern: "host.example", Targets: []string{"10.0.0.1"}, Enabled: true},
			{Pattern: "*.wild.example", Targets: []string{"10.0.0.2"}, Enabled: true},
		},
	}, answeringDialer(t, &dials, "192.0.2.77", 60, 0))
	if err != nil {
		t.Fatal(err)
	}
	for _, domain := range []string{"host.example", "sub.wild.example"} {
		result, record, err := resolver.ResolveWithRecord(context.Background(), Query{
			Domain: domain, RecordType: RecordA, Binding: loopbackBinding,
		})
		if err != nil {
			t.Fatal(err)
		}
		if result.Transport == "hosts" || result.RewriteRule != "" || result.Address != "192.0.2.77" ||
			record.RewriteRule != "" {
			t.Fatalf("system policy applied rewrite for %s: result=%+v record=%+v", domain, result, record)
		}
	}
	if dials.Load() != 2 {
		t.Fatalf("system policy dials = %d, want 2", dials.Load())
	}
}

func TestRewriteLegacyHostsMergeAndExplicitDisabledOverride(t *testing.T) {
	var dials atomic.Int64
	resolver, err := New(context.Background(), Config{
		Policy:        PolicyOff,
		LegacyServers: []string{"192.0.2.53"},
		Strict:        true,
		Hosts: []HostMapping{
			{Domain: "legacy.example", IP: "192.0.2.10"},
			{Domain: "merged.example", IP: "192.0.2.30"},
			{Domain: "disabled.example", IP: "192.0.2.50"},
		},
		Rewrites: []RewriteRule{
			{Pattern: "merged.example", Targets: []string{"192.0.2.20"}, Enabled: true},
			{Pattern: "disabled.example", Targets: []string{"192.0.2.40"}, Enabled: false},
		},
	}, answeringDialer(t, &dials, "192.0.2.99", 60, 0))
	if err != nil {
		t.Fatal(err)
	}

	legacy, record, err := resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "legacy.example", RecordType: RecordA, Binding: loopbackBinding,
	})
	if err != nil || legacy.Address != "192.0.2.10" || legacy.RewriteRule != "legacy.example" ||
		legacy.RewriteMode != RewriteModeExact || record.Provider != "Hosts" {
		t.Fatalf("legacy exact hosts = %+v record=%+v err=%v", legacy, record, err)
	}
	sub, _, err := resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "sub.legacy.example", RecordType: RecordA, Binding: loopbackBinding,
	})
	if err != nil || sub.Address != "192.0.2.99" || sub.RewriteRule != "" {
		t.Fatalf("legacy hosts must stay exact-only: %+v err=%v", sub, err)
	}
	merged, _, err := resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "merged.example", RecordType: RecordA, Binding: loopbackBinding,
	})
	if err != nil || !reflect.DeepEqual(merged.Addresses, []string{"192.0.2.20", "192.0.2.30"}) {
		t.Fatalf("merged rewrite/hosts = %+v err=%v", merged, err)
	}
	disabled, _, err := resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "disabled.example", RecordType: RecordA, Binding: loopbackBinding,
	})
	if err != nil || disabled.Address != "192.0.2.99" || disabled.RewriteRule != "" {
		t.Fatalf("explicit disabled rule must override legacy hosts: %+v err=%v", disabled, err)
	}
	if dials.Load() != 2 {
		t.Fatalf("upstream dials = %d, want 2", dials.Load())
	}
	if status := resolver.Status(); status.CacheEntries != 2 {
		t.Fatalf("legacy/rewrite answers entered cache: %+v", status)
	}
}

func TestWireListenerRewriteAnswersAndNODATA(t *testing.T) {
	var dials atomic.Int64
	resolver, err := New(context.Background(), Config{
		Policy:        PolicyOff,
		LegacyServers: []string{"192.0.2.53"},
		Strict:        true,
		Rewrites: []RewriteRule{
			{Pattern: "*.wild.example", Targets: []string{"192.0.2.20"}, Enabled: true},
		},
	}, answeringDialer(t, &dials, "192.0.2.99", 60, 0))
	if err != nil {
		t.Fatal(err)
	}
	root, cancel := context.WithCancel(context.Background())
	defer cancel()
	listener, err := StartListener(root, func(ctx context.Context, domain string, recordType RecordType) (Result, error) {
		return resolver.Resolve(ctx, Query{Domain: domain, RecordType: recordType, Binding: loopbackBinding})
	})
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = listener.Close() }()

	query := func(domain string, recordType uint16) []byte {
		packet, id, err := buildQuery(domain, recordType)
		if err != nil {
			t.Fatal(err)
		}
		connection, err := net.Dial("udp4", listener.Addr())
		if err != nil {
			t.Fatal(err)
		}
		defer connection.Close()
		_ = connection.SetDeadline(time.Now().Add(3 * time.Second))
		if _, err := connection.Write(packet); err != nil {
			t.Fatal(err)
		}
		response := make([]byte, 4096)
		count, err := connection.Read(response)
		if err != nil {
			t.Fatal(err)
		}
		response = response[:count]
		if binary.BigEndian.Uint16(response[0:2]) != id {
			t.Fatal("response ID mismatch")
		}
		return response
	}

	answer := query("sub.wild.example", dnsTypeA)
	if code := binary.BigEndian.Uint16(answer[2:4]) & 0x000f; code != 0 {
		t.Fatalf("rewrite response code = %d, want NOERROR", code)
	}
	parsed, err := parseResponse(answer, binary.BigEndian.Uint16(answer[0:2]), dnsTypeA)
	if err != nil || parsed.Address != "192.0.2.20" {
		t.Fatalf("rewrite wire answer = %+v err=%v", parsed, err)
	}

	// AAAA for an IPv4-only rewrite must be NOERROR with zero answers and no
	// upstream lookup, preserving NODATA semantics on the TUN listener path.
	nodata := query("sub.wild.example", dnsTypeAAAA)
	if code := binary.BigEndian.Uint16(nodata[2:4]) & 0x000f; code != 0 {
		t.Fatalf("NODATA response code = %d, want NOERROR", code)
	}
	if answers := binary.BigEndian.Uint16(nodata[6:8]); answers != 0 {
		t.Fatalf("NODATA answer count = %d, want 0", answers)
	}
	if dials.Load() != 0 {
		t.Fatalf("wire rewrite/NODATA dialed upstream %d times", dials.Load())
	}
}
