package services

import (
	"net/netip"
	"strings"
)

type adapterMetadata struct {
	IsTunnel       bool
	Description    string
	Gateway        string
	DNSServers     []string
	Metric         int
	AutoMetric     bool
	IPv6IfIndex    int
	IPv6Gateway    string
	IPv6Metric     int
	IPv6AutoMetric bool
	PreferredIPv6  string
}

// normalizeAdapterDNSServers drops adapter-provided DNS entries the engine
// cannot use, such as link-local IPv4 metadata addresses, unspecified or
// multicast addresses, and malformed values. Valid IPv6 link-local resolvers
// remain supported because the Windows collector scopes them to the adapter.
func normalizeAdapterDNSServers(values []string) []string {
	var result []string
	seen := make(map[string]struct{}, len(values))
	for _, raw := range values {
		text := strings.TrimSpace(raw)
		if text == "" {
			continue
		}
		ip, err := netip.ParseAddr(text)
		if err != nil || ip.IsUnspecified() || ip.IsMulticast() {
			continue
		}
		ip = ip.Unmap()
		if ip.Is4() && ip.IsLinkLocalUnicast() {
			continue
		}
		normalized := ip.String()
		if _, exists := seen[normalized]; exists {
			continue
		}
		seen[normalized] = struct{}{}
		result = append(result, normalized)
	}
	return result
}
