//go:build windows

package services

import (
	"encoding/json"
	"fmt"
	"os"
	"reflect"
	"testing"
)

func TestTUNDomainFamilyPolicyConfigMatrix(t *testing.T) {
	endpoints := map[string]string{
		"nic_ethernet": "127.0.0.1:19701",
		"nic_wifi":     "127.0.0.1:19702",
		"aggregation":  "127.0.0.1:19703",
		"direct":       "127.0.0.1:19704",
	}
	adapter := AdapterView{Name: "Ethernet", Address: "192.0.2.10", SourceIPv6: "2001:db8::10"}
	routingRules := []RoutingRule{{MatchType: MatchProcess, Value: "game.exe", Outbound: "direct"}}
	domainRules := []DNSDomainRule{
		{Domain: "example.com", Server: "1.1.1.1", AddressFamily: DNSAddressFamilyIPv4},
		{Domain: "sub.example.com", Server: "", AddressFamily: DNSAddressFamilyPreferIPv6},
		{Domain: "*.cn", Server: "", AddressFamily: DNSAddressFamilyIPv6},
	}
	clashAPI := clashAPIConfig{Endpoint: "127.0.0.1:19799", Secret: "test-family-policy"}

	for _, mode := range []string{DNSModeFakeIP, DNSModeRedirHost} {
		for _, listener := range []string{"", "127.0.0.1:15353"} {
			for _, ipv6Available := range []bool{false, true} {
				name := fmt.Sprintf("%s/listener=%t/ipv6=%t", mode, listener != "", ipv6Available)
				t.Run(name, func(t *testing.T) {
					t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
					adapterView := adapter
					if !ipv6Available {
						adapterView.SourceIPv6 = ""
					}
					configName := fmt.Sprintf("family-%s-%t-%t.json", mode, listener != "", ipv6Available)
					executable, path, _, err := writeSingBoxConfigWithOptions(
						endpoints, adapterView, dnsResolveResult{Transport: "udp", Server: "223.5.5.5"},
						routingRules, compatibilityPlan{}, false,
						tunConfigOptions{
							IPv4Address:    "172.19.0.1/30",
							DNSPolicy:      "alidns",
							DNSMode:        mode,
							DNSDomainRules: domainRules,
							DNSListener:    listener,
							IPv6Available:  ipv6Available,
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
					byTag := map[string]map[string]any{}
					for _, server := range config.DNS.Servers {
						byTag[fmt.Sprint(server["tag"])] = server
					}

					useListener := listener != ""
					usesFakeIP := mode == DNSModeFakeIP
					blockCount := 2
					fakeRuleIndex := -1
					domainRuleIndex := -1
					if useListener {
						if usesFakeIP {
							fakeRuleIndex = 2
							// Listener-backed Redir-Host has no sing-box rules.
						} else {
							blockCount = 0
						}
					} else {
						if usesFakeIP {
							fakeRuleIndex = 2
							domainRuleIndex = 3
						} else {
							domainRuleIndex = 2
						}
					}
					if len(config.DNS.Rules) == 0 && blockCount == 0 && fakeRuleIndex < 0 && domainRuleIndex < 0 {
						// Expected listener-backed Redir-Host shape.
					} else {
						if len(config.DNS.Rules) < blockCount {
							t.Fatalf("DNS rules = %#v, want %d blocks", config.DNS.Rules, blockCount)
						}
						for index := 0; index < blockCount; index++ {
							block := config.DNS.Rules[index]
							if useListener {
								if block["server"] != "dns-local" {
									t.Fatalf("listener block %d = %#v", index, block)
								}
								if _, ok := block["action"]; ok {
									t.Fatalf("listener block %d has action: %#v", index, block)
								}
							} else if block["action"] != "predefined" || block["rcode"] != "NOERROR" {
								t.Fatalf("non-listener block %d = %#v", index, block)
							}
						}
						if blockCount > 0 {
							// *.cn (strict IPv6) blocks A; sub.example.com is not
							// within *.cn so no exclusions are needed.
							if got := config.DNS.Rules[1]; got["domain_suffix"] == nil && got["query_type"] == nil {
								t.Fatalf("second block = %#v", got)
							}
						}
						if fakeRuleIndex >= 0 {
							fakeRule := config.DNS.Rules[fakeRuleIndex]
							wantTypes := []string{"A"}
							if ipv6Available {
								wantTypes = []string{"A", "AAAA"}
							}
							if fakeRule["server"] != "dns-fakeip" ||
								!reflect.DeepEqual(stringSliceValues(fakeRule["query_type"]), wantTypes) {
								t.Fatalf("fake rule = %#v, want query types %v", fakeRule, wantTypes)
							}
							fake := byTag["dns-fakeip"]
							if fake == nil || fake["inet4_range"] != "198.18.0.0/15" {
								t.Fatalf("fakeip server = %#v", fake)
							}
							_, hasV6 := fake["inet6_range"]
							if hasV6 != ipv6Available {
								t.Fatalf("fakeip inet6_range present=%v, want %v: %#v", hasV6, ipv6Available, fake)
							}
						}
						if domainRuleIndex >= 0 {
							rule := config.DNS.Rules[domainRuleIndex]
							if rule["server"] != "dns-rule-1" ||
								!reflect.DeepEqual(stringSliceValues(rule["query_type"]), []string{"A"}) {
								t.Fatalf("strict domain server rule = %#v", rule)
							}
						}
					}

					resolveCount := 0
					if mode == DNSModeFakeIP {
						resolveCount = 4
					}
					gotResolve := 0
					for _, rule := range config.Route.Rules {
						if rule["action"] != "resolve" {
							continue
						}
						gotResolve++
						if useListener {
							if rule["server"] != "dns-local" {
								t.Fatalf("listener resolve rule = %#v", rule)
							}
						} else if _, exists := rule["server"]; exists {
							t.Fatalf("non-listener resolve rule pinned server despite domain rules: %#v", rule)
						}
						if _, hasDomain := rule["domain"]; !hasDomain {
							if _, hasSuffix := rule["domain_suffix"]; !hasSuffix && rule["strategy"] != "prefer_ipv4" {
								t.Fatalf("generic resolve strategy = %#v, want prefer_ipv4", rule["strategy"])
							}
						}
					}
					if gotResolve != resolveCount {
						t.Fatalf("resolve rule count = %d, want %d: %#v", gotResolve, resolveCount, config.Route.Rules)
					}
					if mode == DNSModeFakeIP {
						wantStrategies := map[string]string{
							"example.com":     "ipv4_only",
							"sub.example.com": "prefer_ipv6",
							"cn":              "ipv6_only",
						}
						if !ipv6Available {
							wantStrategies["sub.example.com"] = "ipv4_only"
						}
						strategyByDomain := map[string]string{}
						for _, rule := range config.Route.Rules {
							if rule["action"] != "resolve" {
								continue
							}
							if domains := stringSliceValues(rule["domain"]); len(domains) == 1 {
								strategyByDomain[domains[0]] = fmt.Sprint(rule["strategy"])
							}
							if suffixes := stringSliceValues(rule["domain_suffix"]); len(suffixes) == 1 {
								strategyByDomain[suffixes[0][1:]] = fmt.Sprint(rule["strategy"])
							}
						}
						for domain, want := range wantStrategies {
							if strategyByDomain[domain] != want {
								t.Fatalf("resolve strategy for %s = %#v, want %s (all=%#v)", domain, strategyByDomain[domain], want, config.Route.Rules)
							}
						}
					}
				})
			}
		}
	}

	t.Run("system policy skips family block and resolve rules", func(t *testing.T) {
		t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
		_, path, _, err := writeSingBoxConfigWithOptions(
			endpoints, adapter, dnsResolveResult{}, routingRules, compatibilityPlan{}, false,
			tunConfigOptions{
				IPv4Address:    "172.19.0.1/30",
				DNSPolicy:      "system",
				DNSMode:        DNSModeFakeIP,
				DNSDomainRules: domainRules,
				ConfigName:     "family-system.json",
				ClashAPI:       &clashAPI,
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
		if len(config.DNS.Servers) == 0 || config.DNS.Servers[0]["type"] != "local" {
			t.Fatalf("system DNS servers = %#v", config.DNS.Servers)
		}
		for _, rule := range config.DNS.Rules {
			if rule["action"] == "predefined" {
				t.Fatalf("system policy emitted family block: %#v", rule)
			}
		}
		for _, rule := range config.Route.Rules {
			if rule["action"] == "resolve" || rule["action"] == "hijack-dns" {
				t.Fatalf("system policy emitted DNS route rule: %#v", rule)
			}
		}
	})
}
