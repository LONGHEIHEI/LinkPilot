package services

import (
	"encoding/json"
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"testing"
)

func TestDNSDomainRulesSettingsDefaultsCompatibilityAndPersistence(t *testing.T) {
	t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
	if rules := DefaultSettings().DNSDomainRules; rules == nil || len(rules) != 0 {
		t.Fatalf("default dns_domain_rules = %#v, want empty non-nil list", rules)
	}
	service := NewSettingsService()
	if rules := service.Get().DNSDomainRules; len(rules) != 0 {
		t.Fatalf("fresh install dns_domain_rules = %#v", rules)
	}

	next := service.Get()
	next.DNSDomainRules = []DNSDomainRule{
		{Domain: " Example.COM. ", Server: "1.1.1.1:53"},
		{Domain: ".CN", Server: "udp://223.5.5.5"},
		{Domain: "*.Sub.Example.com", Server: "tcp://1.1.1.1:53"},
		{Domain: "example.com", Server: "tls://1.0.0.1:853"},
	}
	saved, err := service.UpdateFields(next, []string{"dns_domain_rules"})
	if err != nil {
		t.Fatal(err)
	}
	want := []DNSDomainRule{
		{Domain: "*.sub.example.com", Server: "tcp://1.1.1.1", AddressFamily: DNSAddressFamilyAuto},
		{Domain: "example.com", Server: "tls://1.0.0.1", AddressFamily: DNSAddressFamilyAuto},
		{Domain: "*.cn", Server: "223.5.5.5", AddressFamily: DNSAddressFamilyAuto},
	}
	if !reflect.DeepEqual(saved.DNSDomainRules, want) {
		t.Fatalf("saved dns_domain_rules = %#v, want %#v", saved.DNSDomainRules, want)
	}
	reloaded := NewSettingsService()
	if err := reloaded.StartupError(); err != nil {
		t.Fatal(err)
	}
	if !reflect.DeepEqual(reloaded.Get().DNSDomainRules, want) {
		t.Fatalf("reloaded dns_domain_rules = %#v, want %#v", reloaded.Get().DNSDomainRules, want)
	}
	data, err := os.ReadFile(filepath.Join(settingsDirectory(), "settings.json"))
	if err != nil {
		t.Fatal(err)
	}
	var stored map[string]json.RawMessage
	if err := json.Unmarshal(data, &stored); err != nil {
		t.Fatal(err)
	}
	if _, exists := stored["dns_domain_rules"]; !exists {
		t.Fatalf("settings.json did not persist dns_domain_rules: %s", data)
	}

	// A legacy full write that omits the field must preserve saved rules.
	legacyFull := service.Get()
	legacyFull.DNSDomainRules = nil
	legacyFull.Language = "en"
	saved, err = service.Update(legacyFull)
	if err != nil {
		t.Fatal(err)
	}
	if !reflect.DeepEqual(saved.DNSDomainRules, want) {
		t.Fatalf("legacy full update lost dns_domain_rules: %#v", saved.DNSDomainRules)
	}

	// A partial update with an omitted/empty value clears the list.
	saved, err = service.UpdateFields(AppSettings{}, []string{"dns_domain_rules"})
	if err != nil {
		t.Fatal(err)
	}
	if len(saved.DNSDomainRules) != 0 {
		t.Fatalf("partial clear left dns_domain_rules: %#v", saved.DNSDomainRules)
	}

	// A full write with an explicit empty slice also clears the list after
	// restoring rules first.
	next = service.Get()
	next.DNSDomainRules = []DNSDomainRule{{Domain: "example.org", Server: "1.1.1.1"}}
	if _, err := service.UpdateFields(next, []string{"dns_domain_rules"}); err != nil {
		t.Fatal(err)
	}
	cleared := service.Get()
	cleared.DNSDomainRules = []DNSDomainRule{}
	saved, err = service.Update(cleared)
	if err != nil {
		t.Fatal(err)
	}
	if len(saved.DNSDomainRules) != 0 {
		t.Fatalf("explicit empty full update kept dns_domain_rules: %#v", saved.DNSDomainRules)
	}

	// Invalid rules are rejected without changing persisted state.
	before := service.Get().DNSDomainRules
	invalid := service.Get()
	invalid.DNSDomainRules = []DNSDomainRule{{Domain: "bad domain", Server: "1.1.1.1"}}
	if _, err := service.UpdateFields(invalid, []string{"dns_domain_rules"}); err == nil {
		t.Fatal("invalid dns_domain_rules was accepted")
	}
	if !reflect.DeepEqual(service.Get().DNSDomainRules, before) {
		t.Fatalf("rejected update changed dns_domain_rules: %#v", service.Get().DNSDomainRules)
	}
}

func TestDNSDomainRulesReloadCompatibilityAndValidation(t *testing.T) {
	t.Run("missing field defaults empty", func(t *testing.T) {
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
		delete(fields, "dns_domain_rules")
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
		if rules := service.Get().DNSDomainRules; len(rules) != 0 {
			t.Fatalf("legacy settings loaded dns_domain_rules = %#v", rules)
		}
	})

	t.Run("stored rules normalize on load", func(t *testing.T) {
		t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
		settings := DefaultSettings()
		settings.DNSDomainRules = []DNSDomainRule{
			{Domain: ".example.com", Server: "1.1.1.1:53"},
			{Domain: "Example.com", Server: "tls://223.5.5.5:853"},
		}
		path := filepath.Join(settingsDirectory(), "settings.json")
		if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
			t.Fatal(err)
		}
		data, err := json.Marshal(settings)
		if err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, data, 0o600); err != nil {
			t.Fatal(err)
		}
		service := NewSettingsService()
		if err := service.StartupError(); err != nil {
			t.Fatal(err)
		}
		want := []DNSDomainRule{
			{Domain: "example.com", Server: "tls://223.5.5.5", AddressFamily: DNSAddressFamilyAuto},
			{Domain: "*.example.com", Server: "1.1.1.1", AddressFamily: DNSAddressFamilyAuto},
		}
		if got := service.Get().DNSDomainRules; !reflect.DeepEqual(got, want) {
			t.Fatalf("loaded dns_domain_rules = %#v, want %#v", got, want)
		}
	})

	t.Run("invalid stored rules fail load", func(t *testing.T) {
		t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
		settings := DefaultSettings()
		settings.DNSDomainRules = []DNSDomainRule{{Domain: "example.com", Server: "dns.google"}}
		path := filepath.Join(settingsDirectory(), "settings.json")
		if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
			t.Fatal(err)
		}
		data, err := json.Marshal(settings)
		if err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, data, 0o600); err != nil {
			t.Fatal(err)
		}
		service := NewSettingsService()
		if err := service.StartupError(); err == nil {
			t.Fatal("invalid stored dns_domain_rules did not fail load")
		}
	})
}

func TestDNSDomainRuleDomainNormalizationAndValidation(t *testing.T) {
	valid := []struct {
		input      string
		want       string
		suffixOnly bool
	}{
		{"example.com", "example.com", false},
		{"  EXAMPLE.COM. ", "example.com", false},
		{"*.example.com", "*.example.com", true},
		{".example.com", "*.example.com", true},
		{".cn", "*.cn", true},
		{"cn", "*.cn", true},
		{"BÜCHER.Example", "xn--bcher-kva.example", false},
		{"a-b.example.com", "a-b.example.com", false},
	}
	for _, tc := range valid {
		base, suffixOnly, canonical, err := normalizeDNSDomainPattern(tc.input)
		if err != nil {
			t.Fatalf("normalizeDNSDomainPattern(%q): %v", tc.input, err)
		}
		if canonical != tc.want || suffixOnly != tc.suffixOnly {
			t.Fatalf("normalizeDNSDomainPattern(%q) = %q suffix=%v (base=%q), want %q suffix=%v", tc.input, canonical, suffixOnly, base, tc.want, tc.suffixOnly)
		}
	}

	invalid := []string{
		"", "   ", ".", "*.", "**example.com", "*example.com", "a.*.example.com",
		"1.1.1.1", "::1", "bad domain.com", "bad_domain.com", "bad/example.com",
		"-bad.example.com", "bad-.example.com", "foo..example.com",
		strings.Repeat("a", 64) + ".example.com",
		strings.Repeat("a.", 127) + "com",
	}
	for _, input := range invalid {
		if _, _, _, err := normalizeDNSDomainPattern(input); err == nil {
			t.Fatalf("normalizeDNSDomainPattern(%q) was accepted", input)
		}
	}

	tooMany := make([]DNSDomainRule, maxDNSDomainRules+1)
	for index := range tooMany {
		tooMany[index] = DNSDomainRule{Domain: "example.com", Server: "1.1.1.1"}
	}
	if _, err := normalizeDNSDomainRules(tooMany); err == nil {
		t.Fatal("over-limit dns_domain_rules were accepted")
	}
}

func TestDNSDomainRuleServerFormatsAndValidation(t *testing.T) {
	valid := []struct {
		input string
		want  string
		typ   string
	}{
		{"1.1.1.1", "1.1.1.1", "udp"},
		{"1.1.1.1:5353", "1.1.1.1:5353", "udp"},
		{"udp://1.1.1.1:53", "1.1.1.1", "udp"},
		{"udp://1.1.1.1:5353", "1.1.1.1:5353", "udp"},
		{"tcp://1.1.1.1", "tcp://1.1.1.1", "tcp"},
		{"tcp://1.1.1.1:5353", "tcp://1.1.1.1:5353", "tcp"},
		{"tls://1.1.1.1", "tls://1.1.1.1", "tls"},
		{"tls://1.1.1.1:8853", "tls://1.1.1.1:8853", "tls"},
		{"https://1.1.1.1", "https://1.1.1.1/dns-query", "https"},
		{"https://1.1.1.1/dns-query", "https://1.1.1.1/dns-query", "https"},
		{"https://1.1.1.1:8443/custom/query?profile=test", "https://1.1.1.1:8443/custom/query?profile=test", "https"},
		{"https://dns.google/dns-query", "https://dns.google/dns-query", "https"},
		{"https://dns.google", "https://dns.google/dns-query", "https"},
		{" https://DNS.Google.:443/dns-query ", "https://dns.google/dns-query", "https"},
		{"HTTPS://DoH.Example.COM:8443/custom/query?profile=test", "https://doh.example.com:8443/custom/query?profile=test", "https"},
		{"[2001:db8::1]", "2001:db8::1", "udp"},
		{"[2001:db8::1]:5353", "[2001:db8::1]:5353", "udp"},
		{"tls://[2001:db8::1]", "tls://[2001:db8::1]", "tls"},
		{"https://[2001:db8::1]/dns-query", "https://[2001:db8::1]/dns-query", "https"},
		{"[::ffff:1.1.1.1]", "1.1.1.1", "udp"},
	}
	for _, tc := range valid {
		parsed, err := parseDNSDomainRuleServer(tc.input)
		if err != nil {
			t.Fatalf("parseDNSDomainRuleServer(%q): %v", tc.input, err)
		}
		if got := parsed.canonical(); got != tc.want {
			t.Fatalf("parseDNSDomainRuleServer(%q) canonical = %q, want %q", tc.input, got, tc.want)
		}
		if parsed.Transport != tc.typ {
			t.Fatalf("parseDNSDomainRuleServer(%q) transport = %q, want %q", tc.input, parsed.Transport, tc.typ)
		}
	}

	invalid := []string{
		"", "   ", "dns.google", "dns.google:5353", "tls://dns.google",
		"tcp://dns.google", "udp://dns.google", "1.1.1.1:0", "1.1.1.1:65536",
		"https://1.1.1.1:abc/dns-query", "udp://1.1.1.1/path", "tcp://1.1.1.1?x=1",
		"tls://user@1.1.1.1", "https://1.1.1.1/dns-query#frag", "ftp://1.1.1.1",
		"0.0.0.0", "::", "224.0.0.1", "169.254.1.1", strings.Repeat("a", 513),
		"https://123.456/dns-query", "https://1.2.3.4.5/dns-query",
		"https://-bad.example/dns-query", "https://bad-.example/dns-query",
		"https://bad_host.example/dns-query", "https://dns..google/dns-query",
		"https://dns.google../dns-query", "https://[dns.google]/dns-query",
		"https://user@dns.google/dns-query", "https://dns.google/dns-query#frag",
		"https://dns.google/dns-query with space", "https://dns.google:0/dns-query",
	}
	for _, input := range invalid {
		if _, err := parseDNSDomainRuleServer(input); err == nil {
			t.Fatalf("parseDNSDomainRuleServer(%q) was accepted", input)
		}
	}
	if _, err := parseDNSDomainRuleServer("tls://dns.google"); err == nil ||
		!strings.Contains(err.Error(), "IP 字面量") {
		t.Fatalf("non-https hostname upstream error = %v, want IP literal rejection", err)
	}
	if _, err := parseDNSDomainRuleServer("https://123.456/dns-query"); err == nil ||
		!strings.Contains(err.Error(), "纯数字") {
		t.Fatalf("numeric DoH hostname error = %v, want numeric-host rejection", err)
	}
}

func TestDNSDomainRulesDedupeOrderingAndFingerprint(t *testing.T) {
	rules := []DNSDomainRule{
		{Domain: ".example.com", Server: "223.5.5.5"},
		{Domain: "example.com", Server: "1.1.1.1"},
		{Domain: "a.example.com", Server: "1.0.0.1"},
		{Domain: "b.a.example.com", Server: "9.9.9.9"},
		{Domain: "*.a.example.com", Server: "8.8.8.8"},
		{Domain: "sub.example.com", Server: "203.0.113.53"},
		{Domain: "EXAMPLE.com", Server: "udp://9.9.9.9:53"},
	}
	normalized, err := normalizeDNSDomainRules(rules)
	if err != nil {
		t.Fatal(err)
	}
	want := []DNSDomainRule{
		{Domain: "b.a.example.com", Server: "9.9.9.9", AddressFamily: DNSAddressFamilyAuto},
		{Domain: "a.example.com", Server: "1.0.0.1", AddressFamily: DNSAddressFamilyAuto},
		{Domain: "sub.example.com", Server: "203.0.113.53", AddressFamily: DNSAddressFamilyAuto},
		{Domain: "*.a.example.com", Server: "8.8.8.8", AddressFamily: DNSAddressFamilyAuto},
		{Domain: "example.com", Server: "9.9.9.9", AddressFamily: DNSAddressFamilyAuto},
		{Domain: "*.example.com", Server: "223.5.5.5", AddressFamily: DNSAddressFamilyAuto},
	}
	if !reflect.DeepEqual(normalized, want) {
		t.Fatalf("normalized rules = %#v, want %#v", normalized, want)
	}

	if got := dnsDomainRulesFingerprint(nil); got != "" {
		t.Fatalf("empty fingerprint = %q", got)
	}
	base := dnsDomainRulesFingerprint([]DNSDomainRule{
		{Domain: "example.com", Server: "1.1.1.1"},
		{Domain: ".cn", Server: "223.5.5.5"},
	})
	equivalent := dnsDomainRulesFingerprint([]DNSDomainRule{
		{Domain: "cn", Server: "udp://223.5.5.5:53"},
		{Domain: "EXAMPLE.COM.", Server: "1.1.1.1:53"},
	})
	if base == "" || base != equivalent {
		t.Fatalf("equivalent fingerprints differ: %q vs %q", base, equivalent)
	}
	changed := dnsDomainRulesFingerprint([]DNSDomainRule{
		{Domain: "example.com", Server: "tls://1.1.1.1"},
		{Domain: ".cn", Server: "223.5.5.5"},
	})
	if changed == base {
		t.Fatalf("changed server kept fingerprint %q", base)
	}
	dohHost := dnsDomainRulesFingerprint([]DNSDomainRule{
		{Domain: "example.com", Server: "https://DNS.Google./dns-query"},
	})
	dohHostEquivalent := dnsDomainRulesFingerprint([]DNSDomainRule{
		{Domain: "EXAMPLE.com", Server: "https://dns.google:443/dns-query"},
	})
	if dohHost == "" || dohHost != dohHostEquivalent {
		t.Fatalf("equivalent DoH host fingerprints differ: %q vs %q", dohHost, dohHostEquivalent)
	}
}

func TestBuildDNSDomainRoutingServersRulesAndAvailability(t *testing.T) {
	adapter := AdapterView{Name: "Ethernet", Address: "192.0.2.10"}
	rules := []DNSDomainRule{
		{Domain: "sub.example.com", Server: "udp://1.1.1.1:53"},
		{Domain: "example.com", Server: "tcp://1.1.1.1:5353"},
		{Domain: "*.example.com", Server: "1.1.1.1"},
		{Domain: "doh.example", Server: "https://1.1.1.1/dns-query"},
		{Domain: "dot.example", Server: "tls://223.5.5.5:853"},
	}
	routing, err := buildDNSDomainRouting(adapter, rules, nil)
	if err != nil {
		t.Fatal(err)
	}
	if len(routing.Servers) != 4 {
		t.Fatalf("designated servers = %d, want 4: %#v", len(routing.Servers), routing.Servers)
	}
	if routing.Fingerprint == "" {
		t.Fatal("domain routing fingerprint is empty")
	}
	tags := []string{}
	for _, raw := range routing.Servers {
		server := raw.(map[string]any)
		tags = append(tags, server["tag"].(string))
		if server["bind_interface"] != "Ethernet" || server["inet4_bind_address"] != "192.0.2.10" {
			t.Fatalf("designated server lost adapter binding: %#v", server)
		}
	}
	wantTags := []string{"dns-rule-1", "dns-rule-2", "dns-rule-3", "dns-rule-4"}
	if !reflect.DeepEqual(tags, wantTags) {
		t.Fatalf("designated server tags = %#v, want %#v", tags, wantTags)
	}
	udp := routing.Servers[0].(map[string]any)
	if udp["type"] != "udp" || udp["server"] != "1.1.1.1" || udp["server_port"] != 53 {
		t.Fatalf("udp designated server = %#v", udp)
	}
	tcp := routing.Servers[1].(map[string]any)
	if tcp["type"] != "tcp" || tcp["server"] != "1.1.1.1" || tcp["server_port"] != 5353 {
		t.Fatalf("tcp designated server = %#v", tcp)
	}
	doh := routing.Servers[2].(map[string]any)
	if doh["type"] != "https" || doh["server"] != "1.1.1.1" || doh["server_port"] != 443 || doh["path"] != "/dns-query" {
		t.Fatalf("doh designated server = %#v", doh)
	}
	tls := routing.Servers[3].(map[string]any)
	if tls["type"] != "tls" || tls["server"] != "223.5.5.5" || tls["server_port"] != 853 {
		t.Fatalf("dot designated server = %#v", tls)
	}
	if len(routing.Rules) != len(rules) {
		t.Fatalf("designated rules = %d, want %d", len(routing.Rules), len(rules))
	}
	first := routing.Rules[0].(map[string]any)
	if first["server"] != "dns-rule-1" || !reflect.DeepEqual(first["domain"], []string{"sub.example.com"}) ||
		!reflect.DeepEqual(first["domain_suffix"], []string{".sub.example.com"}) {
		t.Fatalf("plain domain rule = %#v", first)
	}
	var suffix map[string]any
	for _, raw := range routing.Rules {
		entry := raw.(map[string]any)
		if reflect.DeepEqual(entry["domain_suffix"], []string{".example.com"}) {
			suffix = entry
		}
	}
	if suffix == nil || suffix["server"] != "dns-rule-1" || suffix["domain"] != nil {
		t.Fatalf("suffix-only domain rule = %#v", suffix)
	}
	wantExclusions := []string{"1.1.1.1/32", "223.5.5.5/32"}
	if !reflect.DeepEqual(routing.Exclusions, wantExclusions) {
		t.Fatalf("route exclusions = %#v, want %#v", routing.Exclusions, wantExclusions)
	}

	if _, err := buildDNSDomainRouting(
		AdapterView{Name: "Ethernet", Address: "192.0.2.10"},
		[]DNSDomainRule{{Domain: "v6.example", Server: "2001:db8::1"}},
		nil,
	); err == nil {
		t.Fatal("IPv6 designated server accepted without IPv6 adapter address")
	}
	if _, err := buildDNSDomainRouting(
		AdapterView{Name: "Ethernet", SourceIPv6: "2001:db8::10"},
		[]DNSDomainRule{{Domain: "v4.example", Server: "1.1.1.1"}},
		nil,
	); err == nil {
		t.Fatal("IPv4 designated server accepted without IPv4 adapter address")
	}
	ipv6Routing, err := buildDNSDomainRouting(
		AdapterView{Name: "Ethernet", SourceIPv6: "2001:db8::10"},
		[]DNSDomainRule{{Domain: "v6.example", Server: "https://[2001:db8::2]/dns-query"}},
		nil,
	)
	if err != nil {
		t.Fatal(err)
	}
	if !reflect.DeepEqual(ipv6Routing.Exclusions, []string{"2001:db8::2/128"}) {
		t.Fatalf("IPv6 exclusions = %#v", ipv6Routing.Exclusions)
	}
}

func TestBuildDNSDomainRoutingBootstrapsDoHHostname(t *testing.T) {
	dualStack := AdapterView{Name: "Ethernet", Address: "192.0.2.10", SourceIPv6: "2001:db8::10"}
	rules := []DNSDomainRule{
		{Domain: "sub.example.com", Server: "tcp://1.1.1.1:5353"},
		{Domain: "example.com", Server: "https://DNS.Google./dns-query"},
	}
	resolved := map[string][]string{
		"dns.google": {"8.8.8.8", "2001:4860:4860::8888"},
	}
	routing, err := buildDNSDomainRouting(dualStack, rules, resolved)
	if err != nil {
		t.Fatal(err)
	}
	if len(routing.Servers) != 2 {
		t.Fatalf("designated servers = %d, want 2: %#v", len(routing.Servers), routing.Servers)
	}
	doh := routing.Servers[1].(map[string]any)
	if doh["tag"] != "dns-rule-2" || doh["type"] != "https" || doh["server"] != "8.8.8.8" ||
		doh["server_port"] != 443 || doh["path"] != "/dns-query" ||
		doh["bind_interface"] != "Ethernet" || doh["inet4_bind_address"] != "192.0.2.10" ||
		doh["inet6_bind_address"] != "2001:db8::10" {
		t.Fatalf("domain DoH designated server = %#v", doh)
	}
	tlsConfig, ok := doh["tls"].(map[string]any)
	if !ok || tlsConfig["enabled"] != true || tlsConfig["server_name"] != "dns.google" {
		t.Fatalf("domain DoH tls = %#v", doh["tls"])
	}
	wantExclusions := []string{"1.1.1.1/32", "8.8.8.8/32", "2001:4860:4860::8888/128"}
	if !reflect.DeepEqual(routing.Exclusions, wantExclusions) {
		t.Fatalf("domain DoH exclusions = %#v, want %#v", routing.Exclusions, wantExclusions)
	}
	if want := dnsDomainRulesFingerprint(rules); routing.Fingerprint != want {
		t.Fatalf("fingerprint = %q, want canonical rule hash %q", routing.Fingerprint, want)
	}

	ipv4 := AdapterView{Name: "Ethernet", Address: "192.0.2.10"}
	ipv4Routing, err := buildDNSDomainRouting(ipv4, []DNSDomainRule{{Domain: "example.com", Server: "https://dns.google/dns-query"}}, map[string][]string{
		"dns.google": {"2001:4860:4860::8888", "8.8.8.8"},
	})
	if err != nil {
		t.Fatal(err)
	}
	if server := ipv4Routing.Servers[0].(map[string]any); server["server"] != "8.8.8.8" {
		t.Fatalf("IPv4 adapter selected %#v", server["server"])
	}

	ipv6 := AdapterView{Name: "Ethernet", SourceIPv6: "2001:db8::10"}
	ipv6Routing, err := buildDNSDomainRouting(ipv6, []DNSDomainRule{{Domain: "example.com", Server: "https://dns.google/dns-query"}}, resolved)
	if err != nil {
		t.Fatal(err)
	}
	ipv6Server := ipv6Routing.Servers[0].(map[string]any)
	if ipv6Server["server"] != "2001:4860:4860::8888" {
		t.Fatalf("IPv6 adapter selected %#v", ipv6Server["server"])
	}
	if tlsConfig, ok := ipv6Server["tls"].(map[string]any); !ok || tlsConfig["server_name"] != "dns.google" {
		t.Fatalf("IPv6 domain DoH tls = %#v", ipv6Server["tls"])
	}

	for _, tc := range []struct {
		name     string
		adapter  AdapterView
		resolved map[string][]string
		wantErr  string
	}{
		{
			name:     "missing resolved host",
			adapter:  dualStack,
			resolved: nil,
			wantErr:  "缺少引导解析地址",
		},
		{
			name:     "incompatible family",
			adapter:  ipv4,
			resolved: map[string][]string{"dns.google": {"2001:4860:4860::8888"}},
			wantErr:  "不支持当前网卡地址族",
		},
	} {
		t.Run(tc.name, func(t *testing.T) {
			if _, err := buildDNSDomainRouting(tc.adapter, []DNSDomainRule{{Domain: "example.com", Server: "https://dns.google/dns-query"}}, tc.resolved); err == nil ||
				!strings.Contains(err.Error(), tc.wantErr) {
				t.Fatalf("error = %v, want %q", err, tc.wantErr)
			}
		})
	}
}
