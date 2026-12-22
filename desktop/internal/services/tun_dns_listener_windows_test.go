//go:build windows

package services

import (
	"encoding/json"
	"os"
	"testing"
)

func TestTunConfigUsesEngineDNSListener(t *testing.T) {
	t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
	endpoints := map[string]string{
		"nic_ethernet": "127.0.0.1:19801",
		"nic_wifi":     "127.0.0.1:19802",
		"aggregation":  "127.0.0.1:19803",
		"direct":       "127.0.0.1:19804",
	}
	adapter := AdapterView{Name: "Ethernet", Address: "192.0.2.10"}
	rules := []RoutingRule{{MatchType: MatchProcess, Value: "game.exe", Outbound: "direct"}}
	pool := []dnsResolveResult{
		{Transport: "doh", Server: "dns.example@192.0.2.53:8443"},
		{Transport: "udp", Server: "1.1.1.1:53"},
	}
	domainRules := []DNSDomainRule{{Domain: "example.com", Server: "tls://223.5.5.5"}}
	clashAPI := clashAPIConfig{Endpoint: "127.0.0.1:19899", Secret: "test-listener"}

	for _, mode := range []string{DNSModeFakeIP, DNSModeRedirHost} {
		t.Run(mode, func(t *testing.T) {
			executable, path, _, err := writeSingBoxConfigWithOptions(
				endpoints, adapter, pool[0], rules, compatibilityPlan{}, true,
				tunConfigOptions{
					IPv4Address:    "172.19.0.1/30",
					DNSPolicy:      "doh",
					DNSMode:        mode,
					DNSDomainRules: domainRules,
					DNSUpstreams:   pool,
					DNSListener:    "127.0.0.1:15353",
					ConfigName:     "listener-" + mode + ".json",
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
					Rules                 []map[string]any `json:"rules"`
					DefaultDomainResolver any              `json:"default_domain_resolver"`
				} `json:"route"`
			}
			if err := json.Unmarshal(data, &config); err != nil {
				t.Fatal(err)
			}
			if len(config.DNS.Servers) == 0 {
				t.Fatal("missing DNS servers")
			}
			listener := config.DNS.Servers[0]
			if listener["tag"] != "dns-local" || listener["type"] != "udp" ||
				listener["server"] != "127.0.0.1" || listener["server_port"] != float64(15353) {
				t.Fatalf("listener server = %#v", listener)
			}
			for _, server := range config.DNS.Servers[1:] {
				tag, _ := server["tag"].(string)
				if tag == "dns-fakeip" {
					continue
				}
				if tag == "dns-local" {
					t.Fatalf("duplicate dns-local server: %#v", server)
				}
				t.Fatalf("sing-box selected an extra upstream instead of the engine listener: %#v", server)
			}
			for _, rule := range config.DNS.Rules {
				if server, exists := rule["server"]; exists && server != "dns-fakeip" {
					t.Fatalf("sing-box DNS rule bypassed engine listener: %#v", rule)
				}
			}
			if config.DNS.Final != "dns-local" {
				t.Fatalf("dns final = %v", config.DNS.Final)
			}
			if config.Route.DefaultDomainResolver != "dns-local" {
				t.Fatalf("default_domain_resolver = %#v", config.Route.DefaultDomainResolver)
			}
			hasHijack := false
			hasResolve := false
			for _, rule := range config.Route.Rules {
				if rule["action"] == "hijack-dns" {
					hasHijack = true
				}
				if rule["action"] == "resolve" {
					hasResolve = true
					if _, hasServer := rule["server"]; hasServer && rule["server"] != "dns-local" {
						t.Fatalf("route resolve selected non-listener server: %#v", rule)
					}
				}
			}
			if !hasHijack {
				t.Fatal("missing hijack-dns rule")
			}
			if mode == DNSModeFakeIP && !hasResolve {
				t.Fatal("FakeIP listener config is missing route resolve")
			}
			if mode == DNSModeRedirHost && hasResolve {
				t.Fatal("Redir-Host listener config should not add route resolve")
			}
		})
	}

	t.Run("system policy keeps local resolver", func(t *testing.T) {
		_, path, _, err := writeSingBoxConfigWithOptions(
			endpoints, adapter, dnsResolveResult{}, rules, compatibilityPlan{}, true,
			tunConfigOptions{
				IPv4Address: "172.19.0.1/30",
				DNSPolicy:   "system",
				DNSMode:     DNSModeRedirHost,
				DNSListener: "127.0.0.1:15353",
				ConfigName:  "listener-system.json",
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
		for _, rule := range config.Route.Rules {
			if rule["action"] == "hijack-dns" {
				t.Fatalf("system policy must not hijack DNS: %#v", rule)
			}
		}
	})

	t.Run("rejects non-loopback listener", func(t *testing.T) {
		for _, listener := range []string{"192.0.2.1:15353", "127.0.0.1:0", "127.0.0.1"} {
			if _, _, _, err := writeSingBoxConfigWithOptions(
				endpoints, adapter, pool[0], rules, compatibilityPlan{}, true,
				tunConfigOptions{
					IPv4Address: "172.19.0.1/30",
					DNSPolicy:   "doh",
					DNSMode:     DNSModeRedirHost,
					DNSListener: listener,
					ConfigName:  "listener-invalid.json",
					ClashAPI:    &clashAPI,
				},
			); err == nil {
				t.Fatalf("accepted DNS listener %q", listener)
			}
		}
	})
}
