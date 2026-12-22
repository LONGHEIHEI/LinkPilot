package services

import (
	"reflect"
	"testing"
)

func TestDNSDomainRuleAddressFamilyValidationAndFingerprint(t *testing.T) {
	normalized, err := normalizeDNSDomainRules([]DNSDomainRule{
		{Domain: "example.com", Server: "1.1.1.1", AddressFamily: " IPv4 "},
		{Domain: "*.cn", Server: "", AddressFamily: DNSAddressFamilyPreferIPv6},
		{Domain: "legacy.example", Server: "223.5.5.5"},
	})
	if err != nil {
		t.Fatal(err)
	}
	want := []DNSDomainRule{
		{Domain: "example.com", Server: "1.1.1.1", AddressFamily: DNSAddressFamilyIPv4},
		{Domain: "legacy.example", Server: "223.5.5.5", AddressFamily: DNSAddressFamilyAuto},
		{Domain: "*.cn", Server: "", AddressFamily: DNSAddressFamilyPreferIPv6},
	}
	if !reflect.DeepEqual(normalized, want) {
		t.Fatalf("normalized rules = %#v, want %#v", normalized, want)
	}

	for _, input := range []DNSDomainRule{
		{Domain: "example.com", Server: "", AddressFamily: DNSAddressFamilyAuto},
		{Domain: "example.com", Server: "  ", AddressFamily: ""},
		{Domain: "example.com", Server: "1.1.1.1", AddressFamily: "prefer_v4"},
	} {
		if _, err := normalizeDNSDomainRules([]DNSDomainRule{input}); err == nil {
			t.Fatalf("rule %#v was accepted", input)
		}
	}
	for _, family := range []string{"ipv4", "ipv6", "prefer_ipv4", "prefer_ipv6"} {
		if _, err := normalizeDNSDomainRules([]DNSDomainRule{{Domain: "example.com", AddressFamily: family}}); err != nil {
			t.Fatalf("blank-server family %q rejected: %v", family, err)
		}
	}

	base := dnsDomainRulesFingerprint([]DNSDomainRule{{Domain: "example.com", Server: "1.1.1.1", AddressFamily: "auto"}})
	same := dnsDomainRulesFingerprint([]DNSDomainRule{{Domain: "EXAMPLE.com.", Server: "udp://1.1.1.1:53"}})
	if base == "" || base != same {
		t.Fatalf("default auto fingerprints differ: %q vs %q", base, same)
	}
	changed := dnsDomainRulesFingerprint([]DNSDomainRule{{Domain: "example.com", Server: "1.1.1.1", AddressFamily: "prefer_ipv4"}})
	if changed == base {
		t.Fatalf("address family change kept fingerprint %q", base)
	}
}

func TestTUNDomainBlockRulesPreserveRulePrecedence(t *testing.T) {
	compiled, err := compileDNSDomainRules([]DNSDomainRule{
		{Domain: "example.com", Server: "1.1.1.1", AddressFamily: DNSAddressFamilyIPv4},
		{Domain: "sub.example.com", Server: "", AddressFamily: DNSAddressFamilyIPv6},
		{Domain: "deep.sub.example.com", Server: "", AddressFamily: DNSAddressFamilyPreferIPv4},
	})
	if err != nil {
		t.Fatal(err)
	}
	if len(compiled) != 3 || compiled[0].Domain != "deep.sub.example.com" || compiled[1].Domain != "sub.example.com" || compiled[2].Domain != "example.com" {
		t.Fatalf("compiled order = %#v", compiled)
	}

	for _, listener := range []bool{false, true} {
		blocks := buildTUNDomainBlockRules(compiled, listener)
		if len(blocks) != 2 {
			t.Fatalf("listener=%v block count = %d: %#v", listener, len(blocks), blocks)
		}
		// sub.example.com is the first strict rule (IPv6 -> blocks A) and has
		// the earlier permitting deep.sub.example.com exclusion.
		sub := blocks[0].(map[string]any)
		if sub["type"] != "logical" || sub["mode"] != "and" {
			t.Fatalf("nested sub block = %#v", sub)
		}
		parts := sub["rules"].([]any)
		fields := parts[0].(map[string]any)
		if !reflect.DeepEqual(fields["query_type"], []string{"A"}) || !reflect.DeepEqual(fields["domain"], []string{"sub.example.com"}) {
			t.Fatalf("sub block fields = %#v", fields)
		}
		invert := parts[1].(map[string]any)
		if invert["invert"] != true || invert["mode"] != "or" {
			t.Fatalf("sub block exclusion = %#v", invert)
		}
		exclusions := invert["rules"].([]any)
		if len(exclusions) != 1 {
			t.Fatalf("sub block exclusions = %#v", exclusions)
		}
		excluded := exclusions[0].(map[string]any)
		if !reflect.DeepEqual(excluded["domain"], []string{"deep.sub.example.com"}) {
			t.Fatalf("sub block exclusion fields = %#v", excluded)
		}

		// example.com (IPv4 -> blocks AAAA) excludes both earlier rules that
		// permit AAAA while preserving first-match precedence.
		example := blocks[1].(map[string]any)
		parts = example["rules"].([]any)
		fields = parts[0].(map[string]any)
		if !reflect.DeepEqual(fields["query_type"], []string{"AAAA"}) || !reflect.DeepEqual(fields["domain"], []string{"example.com"}) {
			t.Fatalf("example block fields = %#v", fields)
		}
		exclusions = parts[1].(map[string]any)["rules"].([]any)
		if len(exclusions) != 2 {
			t.Fatalf("example block exclusions = %#v", exclusions)
		}
		for _, raw := range blocks {
			entry := raw.(map[string]any)
			if listener {
				if entry["server"] != "dns-local" {
					t.Fatalf("listener block = %#v, want dns-local", entry)
				}
				if _, ok := entry["action"]; ok {
					t.Fatalf("listener block has action: %#v", entry)
				}
			} else {
				if entry["action"] != "predefined" || entry["rcode"] != "NOERROR" {
					t.Fatalf("non-listener block = %#v", entry)
				}
				if _, ok := entry["server"]; ok {
					t.Fatalf("non-listener block has server: %#v", entry)
				}
			}
		}
	}

	// A broader strict rule does not exclude a narrower rule that blocks the
	// same query family.
	compiled, err = compileDNSDomainRules([]DNSDomainRule{
		{Domain: "example.com", Server: "1.1.1.1", AddressFamily: DNSAddressFamilyIPv4},
		{Domain: "sub.example.com", Server: "1.1.1.1", AddressFamily: DNSAddressFamilyIPv4},
	})
	if err != nil {
		t.Fatal(err)
	}
	blocks := buildTUNDomainBlockRules(compiled, false)
	if len(blocks) != 2 {
		t.Fatalf("same-family block count = %d", len(blocks))
	}
	broad := blocks[1].(map[string]any)
	if broad["domain"] == nil {
		t.Fatalf("same-family broad block unexpectedly nested: %#v", broad)
	}
}

func TestTUNDomainResolveRulesAndCapabilityFallback(t *testing.T) {
	compiled, err := compileDNSDomainRules([]DNSDomainRule{
		{Domain: "auto.example", Server: "1.1.1.1", AddressFamily: DNSAddressFamilyAuto},
		{Domain: "v4.example", Server: "1.1.1.1", AddressFamily: DNSAddressFamilyIPv4},
		{Domain: "v6.example", Server: "", AddressFamily: DNSAddressFamilyIPv6},
		{Domain: "p4.example", Server: "", AddressFamily: DNSAddressFamilyPreferIPv4},
		{Domain: "p6.example", Server: "", AddressFamily: DNSAddressFamilyPreferIPv6},
	})
	if err != nil {
		t.Fatal(err)
	}
	for _, tc := range []struct {
		family string
		ipv6   bool
		noIPv4 bool
		want   string
	}{
		{DNSAddressFamilyAuto, true, false, "prefer_ipv4"},
		{DNSAddressFamilyAuto, true, true, "prefer_ipv6"},
		{DNSAddressFamilyAuto, false, false, "prefer_ipv4"},
		{DNSAddressFamilyIPv4, true, false, "ipv4_only"},
		{DNSAddressFamilyIPv6, false, false, "ipv6_only"},
		{DNSAddressFamilyPreferIPv4, true, false, "prefer_ipv4"},
		{DNSAddressFamilyPreferIPv4, true, true, "ipv6_only"},
		{DNSAddressFamilyPreferIPv6, true, false, "prefer_ipv6"},
		{DNSAddressFamilyPreferIPv6, false, false, "ipv4_only"},
	} {
		if got := tunDomainResolveStrategy(tc.family, tc.ipv6, tc.noIPv4); got != tc.want {
			t.Fatalf("strategy(%s, v6=%v, noV4=%v) = %q, want %q", tc.family, tc.ipv6, tc.noIPv4, got, tc.want)
		}
	}

	rules := buildTUNDomainResolveRules(compiled, false, true, false)
	if len(rules) != 4 {
		t.Fatalf("resolve rule count = %d, want 4: %#v", len(rules), rules)
	}
	wantDomains := []string{"v4.example", "v6.example", "p4.example", "p6.example"}
	wantStrategies := []string{"ipv4_only", "ipv6_only", "prefer_ipv4", "prefer_ipv6"}
	for index, raw := range rules {
		entry := raw.(map[string]any)
		domains := entry["domain"].([]string)
		if domains[0] != wantDomains[index] || entry["strategy"] != wantStrategies[index] ||
			entry["server"] != "dns-local" || entry["action"] != "resolve" {
			t.Fatalf("resolve rule %d = %#v", index, entry)
		}
	}
	omitted := buildTUNDomainResolveRules(compiled, true, false, false)
	for _, raw := range omitted {
		if _, ok := raw.(map[string]any)["server"]; ok {
			t.Fatalf("omitted-server resolve rule kept server: %#v", raw)
		}
	}
	if got := buildTUNDomainResolveRules(compiled, true, false, false)[3].(map[string]any)["strategy"]; got != "ipv4_only" {
		t.Fatalf("IPv6-less prefer_ipv6 strategy = %#v, want ipv4_only", got)
	}
}

func TestBuildDNSDomainRoutingPolicyOnlyRules(t *testing.T) {
	adapter := AdapterView{Name: "Ethernet", Address: "192.0.2.10"}
	routing, err := buildDNSDomainRouting(adapter, []DNSDomainRule{
		{Domain: "policy.example", Server: "", AddressFamily: DNSAddressFamilyIPv6},
		{Domain: "server.example", Server: "1.1.1.1", AddressFamily: DNSAddressFamilyIPv4},
	}, nil)
	if err != nil {
		t.Fatal(err)
	}
	if len(routing.Servers) != 1 || len(routing.Rules) != 1 {
		t.Fatalf("policy-only rule allocated server: servers=%#v rules=%#v", routing.Servers, routing.Rules)
	}
	rule := routing.Rules[0].(map[string]any)
	if !reflect.DeepEqual(rule["domain"], []string{"server.example"}) ||
		!reflect.DeepEqual(rule["query_type"], []string{"A"}) {
		t.Fatalf("strict server rule = %#v", rule)
	}
	if len(routing.Compiled) != 2 {
		t.Fatalf("compiled rules = %#v", routing.Compiled)
	}
}
