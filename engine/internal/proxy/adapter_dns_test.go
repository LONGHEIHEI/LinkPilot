package proxy

import "testing"

func TestNormalizeConfigIgnoresLinkLocalAdapterDNS(t *testing.T) {
	config, err := normalizeConfig(Config{
		Adapters: []Adapter{{
			Name:       "Ethernet",
			SourceIP:   "127.0.0.1",
			IfIndex:    14,
			DNSServers: []string{"169.254.169.254", "2606:4700:4700::1111"},
		}},
	})
	if err != nil {
		t.Fatalf("normalizeConfig() failed: %v", err)
	}
	got := config.Adapters[0].DNSServers
	if len(got) != 1 || got[0] != "2606:4700:4700::1111" {
		t.Fatalf("adapter DNSServers = %#v, want only the valid IPv6 server", got)
	}
}
