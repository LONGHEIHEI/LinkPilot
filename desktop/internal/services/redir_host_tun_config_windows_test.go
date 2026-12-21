//go:build windows

package services

import (
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"testing"
)

func TestRedirHostTunConfigAcrossDNSPoliciesAndRuleSets(t *testing.T) {
	t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
	endpoints := map[string]string{
		"nic_ethernet": "127.0.0.1:19601",
		"nic_wifi":     "127.0.0.1:19602",
		"aggregation":  "127.0.0.1:19603",
		"direct":       "127.0.0.1:19604",
	}
	rules, err := normalizeRulesStrict([]RoutingRule{
		{MatchType: MatchProcess, Value: "game.exe", Outbound: "nic_wifi"},
		{MatchType: MatchDomain, Value: "a.example.com", Outbound: "nic_wifi"},
		{MatchType: MatchDomain, Value: "blocked.example.com", Outbound: OutboundReject},
		{MatchType: MatchIP, Value: "203.0.113.0/24", Outbound: "direct"},
	})
	if err != nil {
		t.Fatal(err)
	}
	set := RuleSet{
		ID: "steam-id", Name: "Steam", URL: "https://a.example.test/steam.json",
		Outbound: "direct", Priority: 50,
	}
	publishExternalRuleSetFixture(t, set, []string{"steamcommunity.com"})
	setTag, _ := externalRuleSetBinding(set)
	compatibility := normalizedCompatibilityPlan(
		[]string{`C:\Program Files\V2Ray\v2ray.exe`},
		nil,
	)
	wantCache := filepath.Join(settingsDirectory(), "cache", "sing-box.db")

	dohPool := []dnsResolveResult{
		{Transport: "doh", Server: "dns.example@192.0.2.53:8443"},
		{Transport: "doh", Server: "dns.google@8.8.8.8:443"},
	}
	dotPool := []dnsResolveResult{
		{Transport: "dot", Server: "dns.example@192.0.2.53:8853"},
		{Transport: "dot", Server: "dns.google@8.8.8.8:853"},
	}
	for _, policy := range []string{"auto", "custom", "dot", "off", "system", "alidns"} {
		t.Run(policy, func(t *testing.T) {
			result := dnsResolveResult{Transport: "udp", Server: "1.1.1.1"}
			var pool []dnsResolveResult
			switch policy {
			case "custom":
				pool = dohPool
				result = dohPool[0]
			case "dot":
				pool = dotPool
				result = dotPool[0]
			case "system":
				result = dnsResolveResult{}
			}
			executable, path, _, err := writeSingBoxConfigWithOptions(
				endpoints,
				AdapterView{Name: "Ethernet", Address: "192.0.2.10"},
				result, rules, compatibility, true,
				tunConfigOptions{
					DefaultOutbound: OutboundReject,
					IPv4Address:     "172.19.0.1/30",
					DNSPolicy:       policy,
					DNSMode:         DNSModeRedirHost,
					DNSUpstreams:    pool,
					RuleSets:        []RuleSet{set},
					ConfigName:      fmt.Sprintf("redir-host-%s.json", policy),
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
			lower := strings.ToLower(string(data))
			for _, forbidden := range []string{"fakeip", "reverse_mapping", "store_fakeip"} {
				if strings.Contains(lower, forbidden) {
					t.Fatalf("%s config contains %s: %s", policy, forbidden, data)
				}
			}
			var config struct {
				DNS struct {
					Servers        []map[string]any `json:"servers"`
					ReverseMapping any              `json:"reverse_mapping"`
				} `json:"dns"`
				Inbounds []struct {
					DNSMode any `json:"dns_mode"`
				} `json:"inbounds"`
				Route struct {
					Rules []map[string]any `json:"rules"`
				} `json:"route"`
				Experimental struct {
					Cache struct {
						Enabled     bool   `json:"enabled"`
						Path        string `json:"path"`
						StoreFakeIP bool   `json:"store_fakeip"`
					} `json:"cache_file"`
				} `json:"experimental"`
			}
			if err := json.Unmarshal(data, &config); err != nil {
				t.Fatal(err)
			}
			if config.DNS.ReverseMapping != nil {
				t.Fatalf("%s config set reverse_mapping: %#v", policy, config.DNS.ReverseMapping)
			}
			if len(config.DNS.Servers) == 0 {
				t.Fatalf("%s config has no DNS upstream", policy)
			}
			for _, server := range config.DNS.Servers {
				if server["type"] == "fakeip" {
					t.Fatalf("%s config generated fakeip DNS server: %#v", policy, server)
				}
			}
			if policy == "system" {
				if len(config.DNS.Servers) != 1 || config.DNS.Servers[0]["type"] != "local" {
					t.Fatalf("system policy DNS servers = %#v", config.DNS.Servers)
				}
			}
			cache := config.Experimental.Cache
			if !cache.Enabled || cache.StoreFakeIP || cache.Path != wantCache || !filepath.IsAbs(cache.Path) {
				t.Fatalf("unexpected cache for %s: %#v", policy, cache)
			}
			if len(config.Route.Rules) == 0 || config.Route.Rules[0]["action"] != "sniff" {
				t.Fatalf("sniff must be the first route rule: %#v", config.Route.Rules)
			}
			sniffAt, processPathAt, hijackAt, compatAt, userAt, externalAt, terminalRejectAt := -1, -1, -1, -1, -1, -1, -1
			for index, rule := range config.Route.Rules {
				if rule["action"] == "resolve" {
					t.Fatalf("%s redir-host config retained resolve rule: %#v", policy, rule)
				}
				if rule["action"] == "sniff" && index == 0 {
					sniffAt = index
				}
				if rule["outbound"] == "system-direct" && len(nestedRouteValues(rule, "process_path")) > 0 && processPathAt < 0 {
					processPathAt = index
				}
				if rule["action"] == "hijack-dns" && hijackAt < 0 {
					hijackAt = index
				}
				for _, name := range nestedRouteValues(rule, "process_name") {
					if name == "v2ray.exe" && compatAt < 0 {
						compatAt = index
					}
				}
				if rule["outbound"] == "nic_wifi" {
					for _, tag := range nestedRouteValues(rule, "rule_set") {
						if strings.HasPrefix(fmt.Sprint(tag), "linkpilot-domain-") {
							userAt = index
						}
					}
				}
				for _, tag := range nestedRouteValues(rule, "rule_set") {
					if tag == setTag {
						externalAt = index
					}
				}
				if index == len(config.Route.Rules)-1 && rule["action"] == "reject" && len(nestedRouteValues(rule, "rule_set")) == 0 {
					terminalRejectAt = index
				}
			}
			if sniffAt != 0 || processPathAt <= sniffAt {
				t.Fatalf("sniff/system-direct order wrong for %s: sniff=%d process_path=%d", policy, sniffAt, processPathAt)
			}
			if policy == "system" {
				if hijackAt >= 0 || strings.Contains(lower, "hijack-dns") {
					t.Fatalf("system policy installed DNS hijack in redir-host mode: %s", data)
				}
			} else if hijackAt <= processPathAt {
				t.Fatalf("DNS hijack missing or out of order for %s: hijack=%d", policy, hijackAt)
			}
			if compatAt <= processPathAt || userAt <= compatAt || externalAt <= compatAt {
				t.Fatalf("compatibility/user/external order wrong for %s: compat=%d user=%d external=%d", policy, compatAt, userAt, externalAt)
			}
			if terminalRejectAt != len(config.Route.Rules)-1 {
				t.Fatalf("terminal reject is not last for %s: index=%d total=%d", policy, terminalRejectAt, len(config.Route.Rules))
			}
			manifest, err := readSingBoxRuleSetManifest()
			if err != nil {
				t.Fatal(err)
			}
			if manifest.UsesFakeIP || manifest.DNSMode != DNSModeRedirHost {
				t.Fatalf("redir-host manifest = %+v", manifest)
			}
		})
	}
}

func TestFakeIPModeConfigRemainsUnchangedAndInvalidModeRejected(t *testing.T) {
	t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
	endpoints := map[string]string{
		"nic_ethernet": "127.0.0.1:19701",
		"nic_wifi":     "127.0.0.1:19702",
		"aggregation":  "127.0.0.1:19703",
	}
	rules, err := normalizeRulesStrict([]RoutingRule{
		{MatchType: MatchDomain, Value: "example.com", Outbound: "direct"},
	})
	if err != nil {
		t.Fatal(err)
	}
	adapter := AdapterView{Name: "Ethernet", Address: "192.0.2.10"}
	result := dnsResolveResult{Transport: "udp", Server: "1.1.1.1"}
	clashAPI := clashAPIConfig{Endpoint: "127.0.0.1:19801", Secret: "test-secret"}
	options := func(mode, configName string) tunConfigOptions {
		return tunConfigOptions{
			IPv4Address: "172.19.0.1/30", DNSPolicy: "auto", DNSMode: mode,
			ConfigName: configName, ClashAPI: &clashAPI,
		}
	}
	executable, defaultPath, _, err := writeSingBoxConfigWithOptions(
		endpoints, adapter, result, rules, compatibilityPlan{}, true, options("", "fakeip-default.json"),
	)
	if err != nil {
		t.Fatal(err)
	}
	_, explicitPath, _, err := writeSingBoxConfigWithOptions(
		endpoints, adapter, result, rules, compatibilityPlan{}, true, options(DNSModeFakeIP, "fakeip-explicit.json"),
	)
	if err != nil {
		t.Fatal(err)
	}
	defaultData, err := os.ReadFile(defaultPath)
	if err != nil {
		t.Fatal(err)
	}
	explicitData, err := os.ReadFile(explicitPath)
	if err != nil {
		t.Fatal(err)
	}
	if !reflect.DeepEqual(defaultData, explicitData) {
		t.Fatal("empty dns_mode did not preserve the existing fakeip configuration")
	}
	checkSingBoxConfig(t, executable, defaultPath)
	var config struct {
		DNS struct {
			Servers        []map[string]any `json:"servers"`
			ReverseMapping bool             `json:"reverse_mapping"`
		} `json:"dns"`
		Route struct {
			Rules []map[string]any `json:"rules"`
		} `json:"route"`
		Experimental struct {
			Cache struct {
				StoreFakeIP bool `json:"store_fakeip"`
			} `json:"cache_file"`
		} `json:"experimental"`
	}
	if err := json.Unmarshal(defaultData, &config); err != nil {
		t.Fatal(err)
	}
	hasFakeIP, hasResolve := false, false
	for _, server := range config.DNS.Servers {
		if server["type"] == "fakeip" {
			hasFakeIP = true
		}
	}
	for _, rule := range config.Route.Rules {
		if rule["action"] == "resolve" {
			hasResolve = true
		}
	}
	if !hasFakeIP || !config.DNS.ReverseMapping || !config.Experimental.Cache.StoreFakeIP || !hasResolve {
		t.Fatalf("default fakeip configuration regressed: %s", defaultData)
	}
	if _, _, _, err := writeSingBoxConfigWithOptions(
		endpoints, adapter, result, rules, compatibilityPlan{}, true, options("invalid", "invalid.json"),
	); err == nil {
		t.Fatal("config generator accepted invalid dns_mode")
	}
}

func TestTunDNSNeedsFakeIPRespectsDNSMode(t *testing.T) {
	t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
	rules := []RoutingRule{{MatchType: MatchDomain, Value: "example.com", Outbound: "direct"}}
	for _, policy := range []string{"auto", "custom", "dot", "off", "system", "alidns"} {
		if !tunDNSNeedsFakeIP(policy, rules, nil) || !tunDNSNeedsFakeIP(policy, rules, nil, DNSModeFakeIP) {
			t.Fatalf("fakeip mode stopped requiring FakeIP for %s", policy)
		}
		if tunDNSNeedsFakeIP(policy, rules, nil, DNSModeRedirHost) {
			t.Fatalf("redir-host mode still required FakeIP for %s", policy)
		}
	}
	if !tunDNSNeedsFakeIP("auto", nil, nil) || tunDNSNeedsFakeIP("auto", nil, nil, DNSModeRedirHost) {
		t.Fatal("auto policy FakeIP gating between modes is wrong")
	}
	if tunDNSNeedsFakeIP("off", nil, nil) || tunDNSNeedsFakeIP("system", nil, nil) {
		t.Fatal("off/system without domain rules must not force FakeIP")
	}
}
