package dns

import (
	"fmt"
	"net"
	"net/netip"
	"sort"
	"strings"
)

const maxHostMappings = 512

// HostMapping is one custom local DNS override (domain -> IP). Multiple
// mappings may share a domain to return a small address list for the matching
// record family.
type HostMapping struct {
	Domain string `json:"domain"`
	IP     string `json:"ip"`
}

type parsedHostMapping struct {
	addr netip.Addr
}

// normalizeHostMappings validates, canonicalizes and de-duplicates custom
// Hosts entries. Domains are exact (no wildcards) and converted to lowercase
// IDNA form; IPs are restricted to usable unicast addresses.
func normalizeHostMappings(values []HostMapping) ([]HostMapping, map[string][]parsedHostMapping, error) {
	if len(values) > maxHostMappings {
		return nil, nil, fmt.Errorf("at most %d custom hosts entries are supported", maxHostMappings)
	}
	canonical := make([]HostMapping, 0, len(values))
	byDomain := make(map[string][]parsedHostMapping, len(values))
	seen := make(map[string]bool, len(values))
	for index, value := range values {
		domainText := strings.TrimSpace(value.Domain)
		if domainText == "" {
			return nil, nil, fmt.Errorf("hosts entry %d: domain is required", index+1)
		}
		if strings.Contains(domainText, "*") {
			return nil, nil, fmt.Errorf("hosts entry %d: wildcards are not supported; enter an exact domain", index+1)
		}
		if strings.ContainsAny(domainText, " \t\r\n/\\:@?#%") {
			return nil, nil, fmt.Errorf("hosts entry %d: invalid domain", index+1)
		}
		if net.ParseIP(domainText) != nil {
			return nil, nil, fmt.Errorf("hosts entry %d: domain must be a domain name, not an IP address", index+1)
		}
		domain, err := normalizeDomain(domainText)
		if err != nil {
			return nil, nil, fmt.Errorf("hosts entry %d: invalid domain: %w", index+1, err)
		}

		ipText := strings.TrimSpace(value.IP)
		if ipText == "" {
			return nil, nil, fmt.Errorf("hosts entry %d (%s): IP address is required", index+1, domain)
		}
		addr, err := netip.ParseAddr(ipText)
		if err != nil {
			return nil, nil, fmt.Errorf("hosts entry %d (%s): invalid IPv4 or IPv6 address", index+1, domain)
		}
		addr = addr.Unmap()
		if addr.Zone() != "" || addr.IsUnspecified() || addr.IsMulticast() || addr.IsLinkLocalUnicast() {
			return nil, nil, fmt.Errorf("hosts entry %d (%s): IP must be a usable unicast address", index+1, domain)
		}
		ip := addr.String()
		key := domain + "\x00" + ip
		if seen[key] {
			continue
		}
		seen[key] = true
		canonical = append(canonical, HostMapping{Domain: domain, IP: ip})
		byDomain[domain] = append(byDomain[domain], parsedHostMapping{addr: addr})
	}
	sort.SliceStable(canonical, func(i, j int) bool {
		if canonical[i].Domain != canonical[j].Domain {
			return canonical[i].Domain < canonical[j].Domain
		}
		return canonical[i].IP < canonical[j].IP
	})
	return canonical, byDomain, nil
}

// hostsResult returns the matching Hosts addresses for one record family.
// A domain mapped only to the other family falls through to the configured
// upstreams instead of fabricating an empty answer.
func hostsResult(domain string, recordType RecordType, hosts map[string][]parsedHostMapping) (Result, bool) {
	entries := hosts[domain]
	if len(entries) == 0 {
		return Result{}, false
	}
	want6 := recordType == RecordAAAA
	addresses := make([]string, 0, len(entries))
	for _, entry := range entries {
		if entry.addr.Is6() != want6 {
			continue
		}
		addresses = append(addresses, entry.addr.String())
	}
	if len(addresses) == 0 {
		return Result{}, false
	}
	sort.Strings(addresses)
	return Result{
		Domain:     domain,
		RecordType: recordType,
		Address:    addresses[0],
		Addresses:  addresses,
		Transport:  "hosts",
		Server:     "hosts",
	}, true
}
