package dns

import (
	"slices"
	"testing"
)

func TestNormalizeBindingIgnoresUnusableAdapterDNS(t *testing.T) {
	binding, err := NormalizeBinding(Binding{
		Name:     "Ethernet",
		SourceIP: "10.0.0.143",
		IfIndex:  14,
		DNSServers: []string{
			"169.254.169.254",
			"0.0.0.0",
			"224.0.0.1",
			"not-an-ip",
			"fe80::1%8",
			"2606:4700:4700::1111",
			"2001:4860:4860::8888",
			"2606:4700:4700::1111",
		},
	})
	if err != nil {
		t.Fatalf("NormalizeBinding() failed: %v", err)
	}
	want := []string{"2606:4700:4700::1111", "2001:4860:4860::8888"}
	if !slices.Equal(binding.DNSServers, want) {
		t.Fatalf("DNSServers = %#v, want %#v", binding.DNSServers, want)
	}

	config := DefaultConfig()
	config.Policy = PolicyAuto
	config.LegacyServers = []string{"223.5.5.5"}
	servers := LegacyServers(config, binding)
	if !slices.Contains(servers, "223.5.5.5") {
		t.Fatalf("configured fallback DNS missing from %#v", servers)
	}
	if slices.Contains(servers, "169.254.169.254") {
		t.Fatalf("link-local IPv4 DNS leaked into %#v", servers)
	}
}

func TestNormalizeBindingAcceptsOnlyLinkLocalIPv4AdapterDNS(t *testing.T) {
	binding, err := NormalizeBinding(Binding{
		Name:       "Ethernet",
		SourceIP:   "10.0.0.143",
		IfIndex:    14,
		DNSServers: []string{"169.254.169.254"},
	})
	if err != nil {
		t.Fatalf("NormalizeBinding() failed: %v", err)
	}
	if len(binding.DNSServers) != 0 {
		t.Fatalf("DNSServers = %#v, want empty", binding.DNSServers)
	}
}
