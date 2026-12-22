//go:build windows

package services

import (
	"encoding/json"
	"os"
	"reflect"
	"strings"
	"testing"
)

func TestTUNDNSRewriteRulesConfigMatrix(t *testing.T) {
	endpoints := map[string]string{
		"nic_ethernet": "127.0.0.1:19601",
		"nic_wifi":     "127.0.0.1:19602",
		"aggregation":  "127.0.0.1:19603",
		"direct":       "127.0.0.1:19604",
	}
	adapter := AdapterView{Name: "Ethernet", Address: "192.0.2.10", SourceIPv6: "2001:db8::10"}
	routingRules := []RoutingRule{{MatchType: MatchProcess, Value: "game.exe", Outbound: "direct"}}
	domainRules := []DNSDomainRule{
		{Domain: "strict.example.com", Server: "", AddressFamily: DNSAddressFamilyIPv4},
	}
	rewrites := []DNSRewriteRule{
		{Pattern: "*.example.com", Targets: []string{"10.0.0.1"}, Enabled: true},
		{Pattern: "exact-b.example.com", Targets: []string{"10.0.0.2"}, Enabled: true},
		{Pattern: "*.b.example.com", Targets: []string{"10.0.0.3"}, Enabled: true},
		{Pattern: "*.a.example.com", Targets: []string{"10.0.0.4"}, Enabled: true},
		{Pattern: "Exact-A.Example.Com.", Targets: []string{"10.0.0.5", "2001:db8::5"}, Enabled: true},
		{Pattern: "*.disabled.example.com", Targets: []string{"10.0.0.9"}, Enabled: false},
		{Pattern: "strict.example.com", Targets: []string{"10.0.0.7"}, Enabled: true},
	}
	pool := []dnsResolveResult{{Transport: "udp", Server: "1.1.1.1:53"}}
	clashAPI := clashAPIConfig{Endpoint: "127.0.0.1:19699", Secret: "test-rewrites"}

	type rewriteWant struct {
		base     string
		wildcard bool
	}
	orderedRewrites := []rewriteWant{
		{base: "exact-b.example.com"},
		{base: "exact-a.example.com"},
		{base: "strict.example.com"},
		{base: "b.example.com", wildcard: true},
		{base: "a.example.com", wildcard: true},
		{base: "example.com", wildcard: true},
	}

	for _, mode := range []string{DNSModeFakeIP, DNSModeRedirHost} {
		t.Run(mode, func(t *testing.T) {
			t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
			configName := "rewrites-" + mode + ".json"
			executable, path, _, err := writeSingBoxConfigWithOptions(
				endpoints, adapter, pool[0], routingRules, compatibilityPlan{}, true,
				tunConfigOptions{
					IPv4Address:    "172.19.0.1/30",
					DNSPolicy:      "auto",
					DNSMode:        mode,
					DNSDomainRules: domainRules,
					DNSRewrites:    rewrites,
					DNSUpstreams:   pool,
					DNSListener:    "127.0.0.1:15353",
					IPv6Available:  true,
					ConfigName:     configName,
					ClashAPI:       &clashAPI,
				},
			)
			if err != nil {
				t.Fatal(err)
			}
			checkSingBoxConfig(t, executable, path)
			data, err := os.ReadFile(path)
			if err != nil {
				t.Fatal(err)
			}
			if strings.Contains(string(data), "disabled.example.com") {
				t.Fatalf("disabled rewrite leaked into config: %s", data)
			}
			var config struct {
				DNS struct {
					Servers []map[string]any `json:"servers"`
					Rules   []map[string]any `json:"rules"`
					Final   string           `json:"final"`
				} `json:"dns"`
				Route struct {
					Rules []map[string]any `json:"rules"`
				} `json:"route"`
			}
			if err := json.Unmarshal(data, &config); err != nil {
				t.Fatal(err)
			}
			if len(config.DNS.Servers) == 0 || config.DNS.Servers[0]["tag"] != "dns-local" {
				t.Fatalf("DNS servers = %#v", config.DNS.Servers)
			}

			rewriteStart := 0
			if mode == DNSModeFakeIP {
				// Strict family block precedes rewrite rules so a strict IPv4
				// rule refuses AAAA before rewrite forwarding.
				block := config.DNS.Rules[0]
				if block["server"] != "dns-local" ||
					!reflect.DeepEqual(stringSliceValues(block["domain"]), []string{"strict.example.com"}) ||
					!reflect.DeepEqual(stringSliceValues(block["query_type"]), []string{"AAAA"}) {
					t.Fatalf("strict block = %#v", block)
				}
				rewriteStart = 1
			}
			for offset, want := range orderedRewrites {
				rule := config.DNS.Rules[rewriteStart+offset]
				if rule["server"] != "dns-local" {
					t.Fatalf("rewrite rule %d server = %#v", offset, rule)
				}
				if _, hasQueryType := rule["query_type"]; hasQueryType {
					t.Fatalf("rewrite rule %d restricts query type: %#v", offset, rule)
				}
				if _, hasProtocol := rule["protocol"]; hasProtocol {
					t.Fatalf("rewrite rule %d restricts protocol: %#v", offset, rule)
				}
				if want.wildcard {
					if _, hasDomain := rule["domain"]; hasDomain {
						t.Fatalf("wildcard rule %d has domain field: %#v", offset, rule)
					}
					if !reflect.DeepEqual(stringSliceValues(rule["domain_suffix"]), []string{"." + want.base}) {
						t.Fatalf("wildcard rule %d suffix = %#v, want .%s", offset, rule["domain_suffix"], want.base)
					}
				} else {
					if _, hasSuffix := rule["domain_suffix"]; hasSuffix {
						t.Fatalf("exact rule %d has domain_suffix field: %#v", offset, rule)
					}
					if !reflect.DeepEqual(stringSliceValues(rule["domain"]), []string{want.base}) {
						t.Fatalf("exact rule %d domain = %#v, want %s", offset, rule["domain"], want.base)
					}
				}
			}
			if mode == DNSModeFakeIP {
				fakeRule := config.DNS.Rules[rewriteStart+len(orderedRewrites)]
				if fakeRule["server"] != "dns-fakeip" ||
					!reflect.DeepEqual(stringSliceValues(fakeRule["query_type"]), []string{"A", "AAAA"}) ||
					!reflect.DeepEqual(stringSliceValues(fakeRule["protocol"]), []string{"dns"}) {
					t.Fatalf("fakeip catch-all = %#v", fakeRule)
				}
				if len(config.DNS.Rules) != rewriteStart+len(orderedRewrites)+1 {
					t.Fatalf("unexpected extra DNS rules: %#v", config.DNS.Rules)
				}
			} else if len(config.DNS.Rules) != len(orderedRewrites) {
				t.Fatalf("redir-host DNS rules = %#v", config.DNS.Rules)
			}

			resolveCount := 0
			for _, rule := range config.Route.Rules {
				if rule["action"] != "resolve" {
					continue
				}
				resolveCount++
				if mode == DNSModeFakeIP {
					if rule["server"] != "dns-local" {
						t.Fatalf("fakeip route resolve bypassed engine listener: %#v", rule)
					}
				}
			}
			if mode == DNSModeFakeIP && resolveCount == 0 {
				t.Fatal("fakeip config missing route resolve")
			}
			if mode == DNSModeRedirHost && resolveCount != 0 {
				t.Fatalf("redir-host config has route resolve: %#v", config.Route.Rules)
			}
			if config.DNS.Final != "dns-local" {
				t.Fatalf("DNS final = %#v", config.DNS.Final)
			}

			manifest, err := readSingBoxRuleSetManifest()
			if err != nil {
				t.Fatal(err)
			}
			if manifest.DNSRewritesHash != dnsRewritesFingerprint(rewrites) {
				t.Fatalf("manifest rewrites hash = %q, want %q", manifest.DNSRewritesHash, dnsRewritesFingerprint(rewrites))
			}
		})
	}

	t.Run("system policy never applies rewrites", func(t *testing.T) {
		t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
		_, path, _, err := writeSingBoxConfigWithOptions(
			endpoints, adapter, dnsResolveResult{}, routingRules, compatibilityPlan{}, false,
			tunConfigOptions{
				IPv4Address: "172.19.0.1/30",
				DNSPolicy:   "system",
				DNSMode:     DNSModeFakeIP,
				DNSRewrites: rewrites,
				DNSListener: "127.0.0.1:15353",
				ConfigName:  "rewrites-system.json",
				ClashAPI:    &clashAPI,
			},
		)
		if err != nil {
			t.Fatal(err)
		}
		data, err := os.ReadFile(path)
		if err != nil {
			t.Fatal(err)
		}
		var config struct {
			DNS struct {
				Servers []map[string]any `json:"servers"`
				Rules   []map[string]any `json:"rules"`
			} `json:"dns"`
			Route struct {
				Rules []map[string]any `json:"rules"`
			} `json:"route"`
		}
		if err := json.Unmarshal(data, &config); err != nil {
			t.Fatal(err)
		}
		if len(config.DNS.Servers) != 1 || config.DNS.Servers[0]["type"] != "local" {
			t.Fatalf("system DNS servers = %#v", config.DNS.Servers)
		}
		if len(config.DNS.Rules) != 0 {
			t.Fatalf("system policy emitted rewrite DNS rules: %#v", config.DNS.Rules)
		}
		for _, rule := range config.Route.Rules {
			if rule["action"] == "resolve" || rule["action"] == "hijack-dns" {
				t.Fatalf("system policy emitted DNS route rule: %#v", rule)
			}
		}
	})

	t.Run("non-system rewrites require engine listener", func(t *testing.T) {
		t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
		if _, _, _, err := writeSingBoxConfigWithOptions(
			endpoints, adapter, pool[0], routingRules, compatibilityPlan{}, false,
			tunConfigOptions{
				IPv4Address: "172.19.0.1/30",
				DNSPolicy:   "auto",
				DNSMode:     DNSModeRedirHost,
				DNSRewrites: rewrites,
				ConfigName:  "rewrites-no-listener.json",
				ClashAPI:    &clashAPI,
			},
		); err == nil {
			t.Fatal("rewrites without engine listener were accepted")
		}
	})

	t.Run("invalid rewrites rejected", func(t *testing.T) {
		t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
		if _, _, _, err := writeSingBoxConfigWithOptions(
			endpoints, adapter, pool[0], routingRules, compatibilityPlan{}, false,
			tunConfigOptions{
				IPv4Address: "172.19.0.1/30",
				DNSPolicy:   "auto",
				DNSMode:     DNSModeRedirHost,
				DNSRewrites: []DNSRewriteRule{{Pattern: "example.com", Targets: nil, Enabled: true}},
				DNSListener: "127.0.0.1:15353",
				ConfigName:  "rewrites-invalid.json",
				ClashAPI:    &clashAPI,
			},
		); err == nil {
			t.Fatal("invalid rewrites accepted in TUN config")
		}
	})
}

func TestTUNDNSRewriteConfigIPv6TargetFakeIPNotLeaked(t *testing.T) {
	t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
	endpoints := map[string]string{
		"nic_ethernet": "127.0.0.1:19501",
		"nic_wifi":     "127.0.0.1:19502",
		"aggregation":  "127.0.0.1:19503",
		"direct":       "127.0.0.1:19504",
	}
	adapter := AdapterView{Name: "Ethernet", Address: "192.0.2.10", SourceIPv6: "2001:db8::10"}
	clashAPI := clashAPIConfig{Endpoint: "127.0.0.1:19599", Secret: "test-ipv6-rewrite"}
	executable, path, _, err := writeSingBoxConfigWithOptions(
		endpoints, adapter, dnsResolveResult{Transport: "udp", Server: "1.1.1.1"}, nil, compatibilityPlan{}, true,
		tunConfigOptions{
			IPv4Address: "172.19.0.1/30",
			DNSPolicy:   "auto",
			DNSMode:     DNSModeFakeIP,
			DNSRewrites: []DNSRewriteRule{
				{Pattern: "v6.example.com", Targets: []string{"2001:db8::44"}, Enabled: true},
			},
			DNSListener:   "127.0.0.1:15353",
			IPv6Available: true,
			ConfigName:    "rewrites-v6.json",
			ClashAPI:      &clashAPI,
		},
	)
	if err != nil {
		t.Fatal(err)
	}
	checkSingBoxConfig(t, executable, path)
	data, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	var config struct {
		DNS struct {
			Rules []map[string]any `json:"rules"`
		} `json:"dns"`
	}
	if err := json.Unmarshal(data, &config); err != nil {
		t.Fatal(err)
	}
	if len(config.DNS.Rules) < 2 {
		t.Fatalf("rules = %#v", config.DNS.Rules)
	}
	rewrite := config.DNS.Rules[0]
	if rewrite["server"] != "dns-local" ||
		!reflect.DeepEqual(stringSliceValues(rewrite["domain"]), []string{"v6.example.com"}) {
		t.Fatalf("IPv6 rewrite rule = %#v", rewrite)
	}
	if _, hasQueryType := rewrite["query_type"]; hasQueryType {
		t.Fatalf("IPv6 rewrite rule must route both families: %#v", rewrite)
	}
	fake := config.DNS.Rules[1]
	if fake["server"] != "dns-fakeip" {
		t.Fatalf("fakeip catch-all = %#v", fake)
	}
	wantTypes := []string{"A", "AAAA"}
	if !reflect.DeepEqual(stringSliceValues(fake["query_type"]), wantTypes) {
		t.Fatalf("fakeip query types = %#v, want %v", fake["query_type"], wantTypes)
	}
}
