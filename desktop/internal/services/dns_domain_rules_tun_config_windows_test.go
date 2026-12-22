//go:build windows

package services

import (
	"encoding/json"
	"fmt"
	"os"
	"reflect"
	"slices"
	"strings"
	"testing"
)

func TestDNSDomainRulesTunConfigMatrix(t *testing.T) {
	endpoints := map[string]string{
		"nic_ethernet": "127.0.0.1:19901",
		"nic_wifi":     "127.0.0.1:19902",
		"aggregation":  "127.0.0.1:19903",
		"direct":       "127.0.0.1:19904",
	}
	adapter := AdapterView{Name: "Ethernet", Address: "192.0.2.10"}
	routingRules := []RoutingRule{{MatchType: MatchProcess, Value: "game.exe", Outbound: "direct"}}
	dohPool := []dnsResolveResult{
		{Transport: "doh", Server: "dns.example@192.0.2.53:8443"},
		{Transport: "doh", Server: "dns.google@8.8.8.8:443"},
	}
	dotPool := []dnsResolveResult{
		{Transport: "dot", Server: "dns.example@192.0.2.53:8853"},
		{Transport: "dot", Server: "dns.google@8.8.8.8:853"},
	}
	udpPool := []dnsResolveResult{
		{Transport: "udp", Server: "1.1.1.1:53"},
		{Transport: "udp", Server: "223.5.5.5:53"},
	}
	domainRules := []DNSDomainRule{
		{Domain: "sub.example.com", Server: "tcp://1.1.1.1:5353"},
		{Domain: "sub.example.com", Server: "1.1.1.1"},
		{Domain: "example.com", Server: "tls://223.5.5.5:853"},
		{Domain: ".cn", Server: "https://1.1.1.1/dns-query"},
	}
	expectedDomainRules := []struct {
		domain       []string
		domainSuffix []string
		server       string
	}{
		{domain: []string{"sub.example.com"}, domainSuffix: []string{".sub.example.com"}, server: "dns-rule-1"},
		{domain: []string{"example.com"}, domainSuffix: []string{".example.com"}, server: "dns-rule-2"},
		{domainSuffix: []string{".cn"}, server: "dns-rule-3"},
	}
	clashAPI := clashAPIConfig{Endpoint: "127.0.0.1:19999", Secret: "test-domain-dns"}

	for _, mode := range []string{DNSModeFakeIP, DNSModeRedirHost} {
		for _, policy := range []string{"auto", "custom", "dot", "off", "system", "alidns"} {
			for _, usePool := range []bool{false, true} {
				for _, hasRules := range []bool{false, true} {
					name := fmt.Sprintf("%s/%s/pool=%t/rules=%t", mode, policy, usePool, hasRules)
					t.Run(name, func(t *testing.T) {
						t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
						result := dnsResolveResult{Transport: "udp", Server: "1.1.1.1"}
						var pool []dnsResolveResult
						switch policy {
						case "custom":
							result = dohPool[0]
							pool = dohPool
						case "dot":
							result = dotPool[0]
							pool = dotPool
						case "auto":
							pool = append(append([]dnsResolveResult{}, dohPool...), dnsResolveResult{Transport: "udp", Server: "9.9.9.9:53"})
						case "system":
							result = dnsResolveResult{}
							pool = udpPool
						default:
							pool = udpPool
						}
						if !usePool {
							pool = nil
						}
						var rules []DNSDomainRule
						if hasRules {
							rules = append([]DNSDomainRule(nil), domainRules...)
						}
						configName := fmt.Sprintf("domain-rules-%s-%s-pool-%t-rules-%t.json", mode, policy, usePool, hasRules)
						executable, path, _, err := writeSingBoxConfigWithOptions(
							endpoints, adapter, result, routingRules, compatibilityPlan{}, true,
							tunConfigOptions{
								IPv4Address:    "172.19.0.1/30",
								DNSPolicy:      policy,
								DNSMode:        mode,
								DNSDomainRules: rules,
								DNSUpstreams:   pool,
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
								Servers        []map[string]any `json:"servers"`
								Rules          []map[string]any `json:"rules"`
								Final          string           `json:"final"`
								ReverseMapping any              `json:"reverse_mapping"`
							} `json:"dns"`
							Inbounds []struct {
								DNSMode       any      `json:"dns_mode"`
								RouteExcludes []string `json:"route_exclude_address"`
							} `json:"inbounds"`
							Route struct {
								DefaultDomainResolver any              `json:"default_domain_resolver"`
								Rules                 []map[string]any `json:"rules"`
							} `json:"route"`
							Experimental struct {
								Cache struct {
									StoreFakeIP bool `json:"store_fakeip"`
								} `json:"cache_file"`
							} `json:"experimental"`
						}
						if err := json.Unmarshal(data, &config); err != nil {
							t.Fatal(err)
						}

						wantFakeIP := mode == DNSModeFakeIP && tunDNSNeedsFakeIP(policy, routingRules, nil)
						wantServers := 1
						if usePool {
							wantServers = len(pool)
						}
						if hasRules {
							wantServers += 3
						}
						if wantFakeIP {
							wantServers++
						}
						if len(config.DNS.Servers) != wantServers {
							t.Fatalf("DNS server count = %d, want %d: %#v", len(config.DNS.Servers), wantServers, config.DNS.Servers)
						}
						byTag := map[string]map[string]any{}
						for _, server := range config.DNS.Servers {
							tag := fmt.Sprint(server["tag"])
							if _, duplicate := byTag[tag]; duplicate {
								t.Fatalf("duplicate DNS server tag %q: %#v", tag, config.DNS.Servers)
							}
							byTag[tag] = server
						}
						if !usePool {
							if _, ok := byTag["dns-local"]; !ok {
								t.Fatalf("single-upstream config missing dns-local: %#v", config.DNS.Servers)
							}
						} else {
							for index := range pool {
								if _, ok := byTag[fmt.Sprintf("dns-pool-%d", index)]; !ok {
									t.Fatalf("pool config missing dns-pool-%d: %#v", index, config.DNS.Servers)
								}
							}
						}
						if hasRules {
							udp := byTag["dns-rule-1"]
							if udp == nil || udp["type"] != "udp" || udp["server"] != "1.1.1.1" || udp["server_port"] != float64(53) ||
								udp["bind_interface"] != "Ethernet" || udp["inet4_bind_address"] != "192.0.2.10" {
								t.Fatalf("dns-rule-1 = %#v", udp)
							}
							tls := byTag["dns-rule-2"]
							if tls == nil || tls["type"] != "tls" || tls["server"] != "223.5.5.5" || tls["server_port"] != float64(853) {
								t.Fatalf("dns-rule-2 = %#v", tls)
							}
							tlsConfig, _ := tls["tls"].(map[string]any)
							if tlsConfig == nil || tlsConfig["enabled"] != true || tlsConfig["server_name"] != "223.5.5.5" {
								t.Fatalf("dns-rule-2 tls = %#v", tls["tls"])
							}
							doh := byTag["dns-rule-3"]
							if doh == nil || doh["type"] != "https" || doh["server"] != "1.1.1.1" || doh["server_port"] != float64(443) ||
								doh["path"] != "/dns-query" {
								t.Fatalf("dns-rule-3 = %#v", doh)
							}
						} else {
							for tag := range byTag {
								if strings.HasPrefix(tag, "dns-rule-") {
									t.Fatalf("config without rules generated %q: %#v", tag, config.DNS.Servers)
								}
							}
						}
						if wantFakeIP {
							fake := byTag["dns-fakeip"]
							if fake == nil || fake["type"] != "fakeip" {
								t.Fatalf("missing fakeip DNS server: %#v", config.DNS.Servers)
							}
							if config.DNS.ReverseMapping != true || !config.Experimental.Cache.StoreFakeIP {
								t.Fatalf("fakeip flags reverse=%#v store=%v", config.DNS.ReverseMapping, config.Experimental.Cache.StoreFakeIP)
							}
						} else {
							if config.DNS.ReverseMapping != nil || config.Experimental.Cache.StoreFakeIP {
								t.Fatalf("non-fakeip config set fakeip state: reverse=%#v store=%v", config.DNS.ReverseMapping, config.Experimental.Cache.StoreFakeIP)
							}
						}

						rulesStart := 0
						if wantFakeIP {
							if len(config.DNS.Rules) == 0 {
								t.Fatalf("fakeip config has no DNS rules: %#v", config.DNS)
							}
							fakeRule := config.DNS.Rules[0]
							if fakeRule["server"] != "dns-fakeip" ||
								!reflect.DeepEqual(stringSliceValues(fakeRule["query_type"]), []string{"A"}) ||
								!reflect.DeepEqual(stringSliceValues(fakeRule["protocol"]), []string{"dns"}) {
								t.Fatalf("fakeip DNS rule = %#v", fakeRule)
							}
							if _, hasV6Range := byTag["dns-fakeip"]["inet6_range"]; hasV6Range {
								t.Fatalf("IPv6-less fakeip server configured inet6_range: %#v", byTag["dns-fakeip"])
							}
							rulesStart = 1
						}
						if hasRules {
							if len(config.DNS.Rules) < rulesStart+len(expectedDomainRules) {
								t.Fatalf("missing domain DNS rules: %#v", config.DNS.Rules)
							}
							for offset, want := range expectedDomainRules {
								got := config.DNS.Rules[rulesStart+offset]
								if got["server"] != want.server {
									t.Fatalf("domain rule %d server = %#v, want %s", offset, got, want.server)
								}
								if want.domain != nil {
									if !reflect.DeepEqual(stringSliceValues(got["domain"]), want.domain) {
										t.Fatalf("domain rule %d domain = %#v, want %v", offset, got["domain"], want.domain)
									}
								} else if _, exists := got["domain"]; exists {
									t.Fatalf("suffix-only rule %d has domain: %#v", offset, got)
								}
								if !reflect.DeepEqual(stringSliceValues(got["domain_suffix"]), want.domainSuffix) {
									t.Fatalf("domain rule %d suffix = %#v, want %v", offset, got["domain_suffix"], want.domainSuffix)
								}
							}
						}
						firstPoolRule := -1
						for index, rule := range config.DNS.Rules {
							if rule["action"] == "evaluate" || rule["action"] == "respond" ||
								strings.HasPrefix(fmt.Sprint(rule["server"]), "dns-pool-") {
								firstPoolRule = index
								break
							}
						}
						if usePool {
							if firstPoolRule < 0 {
								t.Fatalf("pool config missing pool DNS rules: %#v", config.DNS.Rules)
							}
							if hasRules {
								lastDomainRule := rulesStart + len(expectedDomainRules) - 1
								if firstPoolRule <= lastDomainRule {
									t.Fatalf("pool rule %d precedes domain rule %d: %#v", firstPoolRule, lastDomainRule, config.DNS.Rules)
								}
							}
						} else if firstPoolRule >= 0 {
							t.Fatalf("single-upstream config has pool DNS rules: %#v", config.DNS.Rules)
						}
						if !wantFakeIP && !hasRules && !usePool && len(config.DNS.Rules) != 0 {
							t.Fatalf("default single-upstream config changed DNS rules: %#v", config.DNS.Rules)
						}

						resolveCount := 0
						hijackCount := 0
						for _, rule := range config.Route.Rules {
							if rule["action"] == "resolve" {
								resolveCount++
								if mode != DNSModeFakeIP || policy == "system" {
									t.Fatalf("unexpected resolve rule for %s/%s: %#v", mode, policy, rule)
								}
								if _, hasServer := rule["server"]; (usePool || hasRules) && hasServer {
									t.Fatalf("resolve rule pinned server despite rules/pool: %#v", rule)
								}
								if !usePool && !hasRules && rule["server"] != "dns-local" {
									t.Fatalf("default resolve rule server = %#v", rule["server"])
								}
								if rule["strategy"] != "prefer_ipv4" {
									t.Fatalf("resolve strategy = %#v", rule["strategy"])
								}
							}
							if rule["action"] == "hijack-dns" {
								hijackCount++
							}
						}
						if mode == DNSModeFakeIP && policy != "system" {
							if resolveCount != 1 {
								t.Fatalf("resolve rule count = %d, want 1", resolveCount)
							}
						} else if resolveCount != 0 {
							t.Fatalf("resolve rule count = %d, want 0", resolveCount)
						}
						if policy == "system" {
							if hijackCount != 0 || strings.Contains(strings.ToLower(string(data)), "hijack-dns") {
								t.Fatalf("system policy installed DNS hijack: %s", data)
							}
						} else if hijackCount < 2 {
							t.Fatalf("DNS hijack rules = %d, want 2", hijackCount)
						}

						expectedExclusions := tunRouteExclusions(result, policy, false)
						for _, upstream := range pool {
							expectedExclusions = append(expectedExclusions, dnsBootstrapRouteExclusions(upstream)...)
						}
						if hasRules {
							expectedExclusions = append(expectedExclusions, "1.1.1.1/32", "223.5.5.5/32")
						}
						if usePool || hasRules {
							expectedExclusions = uniqueNonEmpty(expectedExclusions)
						}
						if !reflect.DeepEqual(config.Inbounds[0].RouteExcludes, expectedExclusions) {
							t.Fatalf("route exclusions = %#v, want %#v", config.Inbounds[0].RouteExcludes, expectedExclusions)
						}
						if usePool {
							if config.Route.DefaultDomainResolver != config.DNS.Final {
								t.Fatalf("default resolver = %#v, DNS final = %q", config.Route.DefaultDomainResolver, config.DNS.Final)
							}
						} else if config.Route.DefaultDomainResolver != "dns-local" {
							t.Fatalf("single-upstream default resolver = %#v", config.Route.DefaultDomainResolver)
						}

						manifest, err := readSingBoxRuleSetManifest()
						if err != nil {
							t.Fatal(err)
						}
						if manifest.UsesFakeIP != wantFakeIP || manifest.DNSMode != mode {
							t.Fatalf("manifest mode/fakeip = %+v, want mode=%s fakeip=%v", manifest, mode, wantFakeIP)
						}
						if manifest.DNSDomainRulesHash != dnsDomainRulesFingerprint(rules) {
							t.Fatalf("manifest domain rules hash = %q, want %q", manifest.DNSDomainRulesHash, dnsDomainRulesFingerprint(rules))
						}
					})
				}
			}
		}
	}
}

func TestDNSDomainRulesDomainDoHConfigBootstrapsHost(t *testing.T) {
	endpoints := map[string]string{
		"nic_ethernet": "127.0.0.1:19901",
		"nic_wifi":     "127.0.0.1:19902",
		"aggregation":  "127.0.0.1:19903",
		"direct":       "127.0.0.1:19904",
	}
	adapter := AdapterView{Name: "Ethernet", Address: "192.0.2.10", SourceIPv6: "2001:db8::10"}
	rules := []DNSDomainRule{
		{Domain: "example.com", Server: "https://DNS.Google./dns-query"},
		{Domain: "sub.example.com", Server: "https://dns.google:8443/custom/query"},
	}
	resolved := map[string][]string{
		"dns.google": {"8.8.8.8", "2001:4860:4860::8888"},
	}
	clashAPI := clashAPIConfig{Endpoint: "127.0.0.1:19999", Secret: "test-domain-doh"}
	for _, ipv6Available := range []bool{true, false} {
		t.Run(fmt.Sprintf("ipv6=%t", ipv6Available), func(t *testing.T) {
			t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
			configName := fmt.Sprintf("domain-doh-ipv6-%t.json", ipv6Available)
			executable, path, _, err := writeSingBoxConfigWithOptions(
				endpoints, adapter, dnsResolveResult{Transport: "udp", Server: "1.1.1.1"},
				[]RoutingRule{{MatchType: MatchProcess, Value: "game.exe", Outbound: "direct"}},
				compatibilityPlan{}, true,
				tunConfigOptions{
					IPv4Address:        "172.19.0.1/30",
					DNSPolicy:          "auto",
					DNSMode:            DNSModeFakeIP,
					DNSDomainRules:     rules,
					DNSDomainRuleHosts: resolved,
					IPv6Available:      ipv6Available,
					ConfigName:         configName,
					ClashAPI:           &clashAPI,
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
				} `json:"dns"`
				Inbounds []struct {
					RouteExcludes []string `json:"route_exclude_address"`
				} `json:"inbounds"`
			}
			if err := json.Unmarshal(data, &config); err != nil {
				t.Fatal(err)
			}
			byTag := map[string]map[string]any{}
			for _, server := range config.DNS.Servers {
				byTag[fmt.Sprint(server["tag"])] = server
			}
			for index, port := range []float64{8443, 443} {
				tag := fmt.Sprintf("dns-rule-%d", index+1)
				server := byTag[tag]
				if server == nil || server["type"] != "https" || server["server"] != "8.8.8.8" ||
					server["server_port"] != port || server["bind_interface"] != "Ethernet" ||
					server["inet4_bind_address"] != "192.0.2.10" ||
					(ipv6Available && server["inet6_bind_address"] != "2001:db8::10") {
					t.Fatalf("%s = %#v", tag, server)
				}
				tlsConfig, _ := server["tls"].(map[string]any)
				if tlsConfig == nil || tlsConfig["enabled"] != true || tlsConfig["server_name"] != "dns.google" {
					t.Fatalf("%s tls = %#v", tag, server["tls"])
				}
			}
			if byTag["dns-rule-1"]["path"] != "/custom/query" || byTag["dns-rule-2"]["path"] != "/dns-query" {
				t.Fatalf("domain DoH paths = %#v / %#v", byTag["dns-rule-1"], byTag["dns-rule-2"])
			}
			domainServers := map[string]string{}
			for _, rule := range config.DNS.Rules {
				if domains := stringSliceValues(rule["domain"]); len(domains) == 1 {
					domainServers[domains[0]] = fmt.Sprint(rule["server"])
				}
			}
			if domainServers["sub.example.com"] != "dns-rule-1" || domainServers["example.com"] != "dns-rule-2" {
				t.Fatalf("domain DNS rules = %#v", config.DNS.Rules)
			}
			excludes := config.Inbounds[0].RouteExcludes
			for _, want := range []string{"8.8.8.8/32", "2001:4860:4860::8888/128"} {
				if !slices.Contains(excludes, want) {
					t.Fatalf("route exclusions = %#v, missing %s", excludes, want)
				}
			}
			if strings.Contains(string(data), `"server": "dns.google"`) {
				t.Fatalf("sing-box server must use bootstrapped IP, not hostname: %s", data)
			}
			manifest, err := readSingBoxRuleSetManifest()
			if err != nil {
				t.Fatal(err)
			}
			if manifest.DNSDomainRulesHash != dnsDomainRulesFingerprint(rules) {
				t.Fatalf("manifest domain rules hash = %q, want %q", manifest.DNSDomainRulesHash, dnsDomainRulesFingerprint(rules))
			}
		})
	}
}

func stringSliceValues(value any) []string {
	switch typed := value.(type) {
	case []any:
		result := make([]string, 0, len(typed))
		for _, item := range typed {
			result = append(result, fmt.Sprint(item))
		}
		return result
	case []string:
		return typed
	default:
		return nil
	}
}
