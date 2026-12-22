package services

import (
	"os"
	"path/filepath"
	"testing"
)

func intPtr(value int) *int { return &value }

func writeRoutingTestSource(t *testing.T, dir string, set RuleSet, payload string) {
	t.Helper()
	path := externalRuleSetSourcePathIn(dir, set)
	if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
		t.Fatalf("mkdir rule set dir: %v", err)
	}
	if err := os.WriteFile(path, []byte(payload), 0o600); err != nil {
		t.Fatalf("write rule set source: %v", err)
	}
}

func TestRoutingTestMatchManualDomainSuffixPriorityAndOrder(t *testing.T) {
	settings := AppSettings{
		RoutingMatchOrder: []string{MatchProcess, MatchDomain, MatchIP},
		RoutingRules: []RoutingRule{
			{MatchType: MatchDomain, Value: "example.com", Outbound: "direct"},
			{MatchType: MatchDomain, Value: "api.example.com", Outbound: OutboundReject},
			{MatchType: MatchProcess, Value: "chrome.exe", Outbound: "aggregation"},
			{MatchType: MatchIP, Value: "203.0.113.0/24", Outbound: "nic_wifi"},
		},
	}
	dir := t.TempDir()

	result, err := evaluateRoutingMatchIn(settings, dir, RoutingTestMatchInput{Domain: "a.api.example.com"})
	if err != nil {
		t.Fatal(err)
	}
	if !result.Matched || result.MatchedBy != "rule" || result.Outbound != OutboundReject {
		t.Fatalf("child domain should win: %+v", result)
	}
	if result.Rule == nil || result.Rule.Value != "api.example.com" || result.RuleIndex == 0 {
		t.Fatalf("missing matched rule attribution: %+v", result)
	}
	if result.RuleSetID != "" || result.ReasonCode != "manual_rule" || result.Reason == "" {
		t.Fatalf("unexpected rule attribution: %+v", result)
	}

	result, err = evaluateRoutingMatchIn(settings, dir, RoutingTestMatchInput{Domain: "example.com"})
	if err != nil {
		t.Fatal(err)
	}
	if result.Outbound != "direct" || result.Rule == nil || result.Rule.Value != "example.com" {
		t.Fatalf("exact domain should match parent rule: %+v", result)
	}

	result, err = evaluateRoutingMatchIn(settings, dir, RoutingTestMatchInput{
		Domain: "example.com", ProcessName: "Chrome.EXE", IP: "203.0.113.7",
	})
	if err != nil {
		t.Fatal(err)
	}
	if result.Outbound != "aggregation" || result.Rule == nil || result.Rule.MatchType != MatchProcess {
		t.Fatalf("process should outrank domain at equal order priority: %+v", result)
	}

	settings.RoutingMatchOrder = []string{MatchDomain, MatchProcess, MatchIP}
	result, err = evaluateRoutingMatchIn(settings, dir, RoutingTestMatchInput{
		Domain: "example.com", ProcessName: "chrome.exe",
	})
	if err != nil {
		t.Fatal(err)
	}
	if result.Outbound != "direct" || result.Rule == nil || result.Rule.MatchType != MatchDomain {
		t.Fatalf("changed match order should put domain first: %+v", result)
	}

	result, err = evaluateRoutingMatchIn(settings, dir, RoutingTestMatchInput{IP: "203.0.113.9"})
	if err != nil {
		t.Fatal(err)
	}
	if result.Outbound != "nic_wifi" || result.Rule == nil || result.Rule.MatchType != MatchIP {
		t.Fatalf("CIDR rule should match: %+v", result)
	}

	result, err = evaluateRoutingMatchIn(settings, dir, RoutingTestMatchInput{
		Domain: "unmatched.example", ProcessName: "other.exe", IP: "192.0.2.1",
	})
	if err != nil {
		t.Fatal(err)
	}
	if result.Matched || result.MatchedBy != "default" || result.Outbound != "aggregation" ||
		result.ReasonCode != "default" || result.Rule != nil {
		t.Fatalf("unmatched input should fall back to default: %+v", result)
	}
}

func TestRoutingTestMatchRuleSetEntriesAndPriority(t *testing.T) {
	dir := t.TempDir()
	high := RuleSet{ID: "high", Name: "High list", URL: "https://example.com/high", Outbound: "direct", Priority: 5}
	low := RuleSet{ID: "low", Name: "Keyword list", URL: "https://example.com/low", Outbound: "nic_wifi", Priority: 2}
	regexSet := RuleSet{ID: "regex", Name: "Regex list", URL: "https://example.com/regex", Outbound: "aggregation", Priority: 1}
	ipSet := RuleSet{ID: "ip", Name: "IP list", URL: "https://example.com/ip", Outbound: OutboundReject, Priority: 1}
	writeRoutingTestSource(t, dir, high, `{"version":3,"rules":[{"domain":["exact.example"]},{"domain_suffix":["example.com"]},{"domain_suffix":[".only-sub.example"]}]}`)
	writeRoutingTestSource(t, dir, low, `{"version":3,"rules":[{"domain_suffix":["example.com"]},{"domain_keyword":["tracker"]}]}`)
	writeRoutingTestSource(t, dir, regexSet, `{"version":3,"rules":[{"domain_regex":["^ads-[0-9]+\\.test$"]}]}`)
	writeRoutingTestSource(t, dir, ipSet, `{"version":3,"rules":[{"ip_cidr":["198.51.100.0/24","2001:db8::/32"]}]}`)
	settings := AppSettings{RuleSets: []RuleSet{low, ipSet, regexSet, high}}

	cases := []struct {
		name       string
		input      RoutingTestMatchInput
		outbound   string
		setName    string
		entryKind  string
		entryValue string
	}{
		{"subdomain suffix", RoutingTestMatchInput{Domain: "sub.example.com"}, "direct", "High list", "domain_suffix", "example.com"},
		{"leading dot suffix child", RoutingTestMatchInput{Domain: "x.only-sub.example"}, "direct", "High list", "domain_suffix", ".only-sub.example"},
		{"leading dot suffix root does not match", RoutingTestMatchInput{Domain: "only-sub.example"}, "aggregation", "Regex list", "", ""},
		{"keyword", RoutingTestMatchInput{Domain: "my-tracker-host.test"}, "nic_wifi", "Keyword list", "domain_keyword", "tracker"},
		{"regex", RoutingTestMatchInput{Domain: "ads-42.test"}, "aggregation", "Regex list", "domain_regex", `^ads-[0-9]+\.test$`},
		{"ipv4 cidr high priority set", RoutingTestMatchInput{IP: "198.51.100.7"}, OutboundReject, "IP list", "ip_cidr", "198.51.100.0/24"},
		{"ipv6 cidr", RoutingTestMatchInput{IP: "2001:db8::5"}, OutboundReject, "IP list", "ip_cidr", "2001:db8::/32"},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			result, err := evaluateRoutingMatchIn(settings, dir, tc.input)
			if err != nil {
				t.Fatal(err)
			}
			// The leading-dot root case falls through both priority-1 sets and
			// reaches the default outbound; adjust its expectations separately.
			if tc.name == "leading dot suffix root does not match" {
				if result.Matched || result.Outbound != "aggregation" || result.MatchedBy != "default" {
					t.Fatalf("leading-dot suffix must not match root: %+v", result)
				}
				return
			}
			if !result.Matched || result.MatchedBy != "rule_set" || result.Outbound != tc.outbound {
				t.Fatalf("unexpected set match: %+v", result)
			}
			if result.RuleSetName != tc.setName || result.RuleSetEntryKind != tc.entryKind || result.RuleSetEntryValue != tc.entryValue {
				t.Fatalf("unexpected set attribution: %+v", result)
			}
		})
	}

	settings.RuleSets = []RuleSet{low, high}
	settings.DefaultOutbound = "reject"
	result, err := evaluateRoutingMatchIn(settings, dir, RoutingTestMatchInput{Domain: "sub.example.com"})
	if err != nil {
		t.Fatal(err)
	}
	if result.Outbound != "direct" || result.RuleSetName != "High list" {
		t.Fatalf("higher priority set should win: %+v", result)
	}
	result, err = evaluateRoutingMatchIn(settings, dir, RoutingTestMatchInput{Domain: "nothing.test"})
	if err != nil {
		t.Fatal(err)
	}
	if result.Matched || result.MatchedBy != "default" || result.Outbound != "reject" || result.DefaultOutbound != "reject" {
		t.Fatalf("configured default outbound should be used: %+v", result)
	}
}

func TestRoutingTestMatchRuleSetManualCarveOuts(t *testing.T) {
	dir := t.TempDir()
	set := RuleSet{ID: "set", Name: "List", URL: "https://example.com/list", Outbound: "direct", Priority: 2}
	writeRoutingTestSource(t, dir, set, `{"version":3,"rules":[{"domain_suffix":["example.com"]},{"ip_cidr":["203.0.113.0/24"]}]}`)

	// Domain rules rank 2 when domain is first in the match order, so an equal
	// priority domain rule carves out the list. A priority 3 list wins.
	settings := AppSettings{
		RoutingMatchOrder: []string{MatchDomain, MatchProcess, MatchIP},
		RoutingRules:      []RoutingRule{{MatchType: MatchDomain, Value: "example.com", Outbound: OutboundReject}},
		RuleSets:          []RuleSet{set},
	}
	result, err := evaluateRoutingMatchIn(settings, dir, RoutingTestMatchInput{Domain: "a.example.com"})
	if err != nil {
		t.Fatal(err)
	}
	if result.Outbound != OutboundReject || result.MatchedBy != "rule" {
		t.Fatalf("equal-priority domain rule should carve out list: %+v", result)
	}
	set.Priority = 3
	settings.RuleSets = []RuleSet{set}
	result, err = evaluateRoutingMatchIn(settings, dir, RoutingTestMatchInput{Domain: "a.example.com"})
	if err != nil {
		t.Fatal(err)
	}
	if result.Outbound != "direct" || result.MatchedBy != "rule_set" {
		t.Fatalf("higher-priority list should outrank manual domain rule: %+v", result)
	}

	// IP carve-out requires strictly higher priority. With IP first (rank 2)
	// an equal priority list wins; lowering the list priority lets IP win.
	set.Priority = 2
	settings = AppSettings{
		RoutingMatchOrder: []string{MatchIP, MatchDomain, MatchProcess},
		RoutingRules:      []RoutingRule{{MatchType: MatchIP, Value: "203.0.113.0/24", Outbound: OutboundReject}},
		RuleSets:          []RuleSet{set},
	}
	result, err = evaluateRoutingMatchIn(settings, dir, RoutingTestMatchInput{IP: "203.0.113.5"})
	if err != nil {
		t.Fatal(err)
	}
	if result.Outbound != "direct" || result.MatchedBy != "rule_set" {
		t.Fatalf("equal-priority IP rule must not carve out list: %+v", result)
	}
	set.Priority = 1
	settings.RuleSets = []RuleSet{set}
	result, err = evaluateRoutingMatchIn(settings, dir, RoutingTestMatchInput{IP: "203.0.113.5"})
	if err != nil {
		t.Fatal(err)
	}
	if result.Outbound != OutboundReject || result.MatchedBy != "rule" {
		t.Fatalf("higher-priority IP rule should carve out lower list: %+v", result)
	}
}

func TestRoutingTestMatchExplainsUnavailableRuleSets(t *testing.T) {
	dir := t.TempDir()
	disabled := RuleSet{ID: "disabled", Name: "Disabled", URL: "https://example.com/d", Outbound: "direct", Disabled: true}
	missing := RuleSet{ID: "missing", Name: "Missing", URL: "https://example.com/m", Outbound: "direct"}
	invalid := RuleSet{ID: "invalid", Name: "Invalid", URL: "https://example.com/i", Outbound: "direct"}
	unreadable := RuleSet{ID: "unreadable", Name: "Unreadable", URL: "https://example.com/u", Outbound: "direct"}
	writeRoutingTestSource(t, dir, invalid, `{"version":99,"rules":[]}`)
	unreadablePath := externalRuleSetSourcePathIn(dir, unreadable)
	if err := os.MkdirAll(unreadablePath, 0o700); err != nil {
		t.Fatal(err)
	}
	settings := AppSettings{
		RoutingRules: []RoutingRule{{MatchType: MatchDomain, Value: "example.com", Outbound: "direct"}},
		RuleSets:     []RuleSet{disabled, missing, invalid, unreadable},
	}
	result, err := evaluateRoutingMatchIn(settings, dir, RoutingTestMatchInput{Domain: "www.example.com"})
	if err != nil {
		t.Fatal(err)
	}
	if !result.Matched || result.Outbound != "direct" {
		t.Fatalf("manual rule should still match with unavailable sets: %+v", result)
	}
	reasons := map[string]string{}
	for _, issue := range result.UnavailableRuleSets {
		reasons[issue.ID] = issue.Reason
	}
	expected := map[string]string{
		"disabled": "disabled", "missing": "not_downloaded",
		"invalid": "invalid_payload", "unreadable": "unreadable",
	}
	for id, want := range expected {
		if reasons[id] != want {
			t.Fatalf("issue %s = %q, want %q (%+v)", id, reasons[id], want, result.UnavailableRuleSets)
		}
	}
}

func TestRoutingTestMatchValidationAndPort(t *testing.T) {
	settings := AppSettings{
		RoutingRules: []RoutingRule{{MatchType: MatchDomain, Value: "example.com", Outbound: "direct"}},
	}
	dir := t.TempDir()
	invalid := []RoutingTestMatchInput{
		{},
		{Port: intPtr(443)},
		{Domain: "https://example.com/path"},
		{Domain: "203.0.113.7"},
		{Domain: "bad domain"},
		{IP: "203.0.113.0/24"},
		{IP: "not-an-ip"},
		{ProcessName: "C:\\Program Files\\app.exe"},
		{ProcessName: "bad:name"},
		{Domain: "example.com", Port: intPtr(0)},
		{Domain: "example.com", Port: intPtr(65536)},
	}
	for _, input := range invalid {
		if _, err := evaluateRoutingMatchIn(settings, dir, input); err == nil {
			t.Fatalf("expected validation error for %+v", input)
		}
	}
	result, err := evaluateRoutingMatchIn(settings, dir, RoutingTestMatchInput{Domain: " EXAMPLE.COM. ", Port: intPtr(443)})
	if err != nil {
		t.Fatal(err)
	}
	if !result.Matched || result.Outbound != "direct" || !result.PortIgnored {
		t.Fatalf("normalized domain and ignored port expected: %+v", result)
	}
	result, err = evaluateRoutingMatchIn(settings, dir, RoutingTestMatchInput{Domain: "example.com"})
	if err != nil {
		t.Fatal(err)
	}
	if result.PortIgnored {
		t.Fatalf("port_ignored should only be set when a port was supplied: %+v", result)
	}
}
