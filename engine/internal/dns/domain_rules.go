package dns

import (
	"context"
	"fmt"
	"net"
	"net/url"
	"sort"
	"strconv"
	"strings"
	"time"
)

// Address-family policies attached to per-domain DNS rules. Strict policies
// (ipv4/ipv6) block the other query family at the resolver boundary so both
// DNS answers and engine-internal dialing stay in the selected family.
// Preference policies return normal A/AAAA answers and only influence engine
// internal dual-stack resolution/dial order.
const (
	AddressFamilyAuto       = "auto"
	AddressFamilyIPv4       = "ipv4"
	AddressFamilyIPv6       = "ipv6"
	AddressFamilyPreferIPv4 = "prefer_ipv4"
	AddressFamilyPreferIPv6 = "prefer_ipv6"
)

// NormalizeAddressFamily validates and canonicalizes a persisted address-family
// policy. Empty/legacy values normalize to "auto".
func NormalizeAddressFamily(value string) (string, error) {
	switch normalized := strings.ToLower(strings.TrimSpace(value)); normalized {
	case "", AddressFamilyAuto:
		return AddressFamilyAuto, nil
	case AddressFamilyIPv4, AddressFamilyIPv6, AddressFamilyPreferIPv4, AddressFamilyPreferIPv6:
		return normalized, nil
	default:
		return "", fmt.Errorf("unsupported DNS address family %q", value)
	}
}

// DomainPolicy is the effective per-domain address-family policy matched by
// the resolver. Proxy dialing reads it through Resolver.DomainPolicy.
type DomainPolicy struct {
	MatchedRule   string
	AddressFamily string
}

func (r *Resolver) DomainPolicy(value string) DomainPolicy {
	domain, err := normalizeDomain(value)
	if err != nil {
		return DomainPolicy{AddressFamily: AddressFamilyAuto}
	}
	rule := r.snapshot().matchDomainRule(domain)
	if rule == nil {
		return DomainPolicy{AddressFamily: AddressFamilyAuto}
	}
	return DomainPolicy{MatchedRule: rule.Domain, AddressFamily: rule.AddressFamily}
}

func domainRuleBlocks(family string, recordType RecordType) bool {
	switch family {
	case AddressFamilyIPv4:
		return recordType == RecordAAAA
	case AddressFamilyIPv6:
		return recordType == RecordA
	default:
		return false
	}
}

// domainRuleResolvedTransport maps configured URL schemes to resolver
// transport identifiers. Rule dispatch and history attribution share this
// mapping so tls:// reaches DoT and https:// reaches DoH instead of falling
// through to the unsupported-transport error.
func domainRuleResolvedTransport(transport string) string {
	switch transport {
	case "https":
		return "doh"
	case "tls":
		return "dot"
	default:
		return transport
	}
}

// DomainRule binds a domain (or suffix) to an explicit DNS upstream and/or an
// address-family policy. The server may be blank only when the rule carries a
// non-auto address-family policy. The resolver evaluates rules most-specific
// first before applying the global DNS policy.
type DomainRule struct {
	Domain        string `json:"domain"`
	Server        string `json:"server"`
	AddressFamily string `json:"address_family"`
}

type parsedDomainRule struct {
	Domain        string
	Base          string
	SuffixOnly    bool
	Labels        int
	Server        string
	AddressFamily string
	Transport     string
	Host          string
	Port          int
	Path          string
	Endpoint      Endpoint
}

func normalizeDomainRuleConfig(rules []DomainRule) ([]DomainRule, []parsedDomainRule, error) {
	if len(rules) > 64 {
		return nil, nil, fmt.Errorf("at most 64 domain DNS rules are supported")
	}
	parsed := make([]parsedDomainRule, 0, len(rules))
	indexByDomain := make(map[string]int, len(rules))
	for index, rule := range rules {
		base, suffixOnly, canonicalDomain, err := normalizeDomainRulePattern(rule.Domain)
		if err != nil {
			return nil, nil, fmt.Errorf("domain rule %d: %w", index+1, err)
		}
		addressFamily, err := NormalizeAddressFamily(rule.AddressFamily)
		if err != nil {
			return nil, nil, fmt.Errorf("domain rule %d (%s): %w", index+1, canonicalDomain, err)
		}
		serverText := strings.TrimSpace(rule.Server)
		if serverText == "" && addressFamily == AddressFamilyAuto {
			return nil, nil, fmt.Errorf("domain rule %d (%s): DNS server is required unless address family policy is not auto", index+1, canonicalDomain)
		}
		var server parsedDomainRuleServer
		canonicalServer := ""
		if serverText != "" {
			server, canonicalServer, err = parseDomainRuleServer(serverText)
			if err != nil {
				return nil, nil, fmt.Errorf("domain rule %d (%s): %w", index+1, canonicalDomain, err)
			}
		}
		entry := parsedDomainRule{
			Domain:        canonicalDomain,
			Base:          base,
			SuffixOnly:    suffixOnly,
			Labels:        strings.Count(base, ".") + 1,
			Server:        canonicalServer,
			AddressFamily: addressFamily,
			Transport:     domainRuleResolvedTransport(server.Transport),
			Host:          server.Host,
			Port:          server.Port,
			Path:          server.Path,
			Endpoint:      server.Endpoint,
		}
		if existing, found := indexByDomain[canonicalDomain]; found {
			entry.Labels = parsed[existing].Labels
			entry.Base = parsed[existing].Base
			entry.SuffixOnly = parsed[existing].SuffixOnly
			parsed[existing] = entry
			continue
		}
		indexByDomain[canonicalDomain] = len(parsed)
		parsed = append(parsed, entry)
	}
	sort.SliceStable(parsed, func(i, j int) bool {
		if parsed[i].Labels != parsed[j].Labels {
			return parsed[i].Labels > parsed[j].Labels
		}
		if parsed[i].SuffixOnly != parsed[j].SuffixOnly {
			return !parsed[i].SuffixOnly
		}
		return false
	})
	canonical := make([]DomainRule, 0, len(parsed))
	for _, rule := range parsed {
		canonical = append(canonical, DomainRule{Domain: rule.Domain, Server: rule.Server, AddressFamily: rule.AddressFamily})
	}
	return canonical, parsed, nil
}

func normalizeDomainRulePattern(value string) (base string, suffixOnly bool, canonical string, err error) {
	value = strings.TrimSpace(value)
	if value == "" {
		return "", false, "", fmt.Errorf("domain is required")
	}
	rest := value
	if strings.HasPrefix(rest, "*.") {
		suffixOnly = true
		rest = rest[2:]
	} else if strings.HasPrefix(rest, "*") {
		return "", false, "", fmt.Errorf("unsupported wildcard; use *.example.com")
	}
	if strings.HasPrefix(rest, ".") {
		suffixOnly = true
		rest = rest[1:]
	}
	rest = strings.Trim(rest, ".")
	if rest == "" {
		return "", false, "", fmt.Errorf("domain is required")
	}
	if strings.Contains(rest, "*") {
		return "", false, "", fmt.Errorf("unsupported wildcard; use *.example.com")
	}
	if strings.ContainsAny(rest, " \t\r\n/\\:@?#%") {
		return "", false, "", fmt.Errorf("invalid domain")
	}
	if net.ParseIP(rest) != nil {
		return "", false, "", fmt.Errorf("domain rule requires a domain name, not an IP address")
	}
	ascii, err := normalizeDomain(rest)
	if err != nil {
		return "", false, "", fmt.Errorf("invalid domain: %w", err)
	}
	if !strings.Contains(ascii, ".") {
		suffixOnly = true
	}
	if suffixOnly {
		return ascii, true, "*." + ascii, nil
	}
	return ascii, false, ascii, nil
}

type parsedDomainRuleServer struct {
	Transport string
	Host      string
	Port      int
	Path      string
	Endpoint  Endpoint
}

func parseDomainRuleServer(value string) (parsedDomainRuleServer, string, error) {
	original := strings.TrimSpace(value)
	if original == "" {
		return parsedDomainRuleServer{}, "", fmt.Errorf("DNS server is required")
	}
	if len(original) > 512 || strings.ContainsAny(original, " \t\r\n\x00") {
		return parsedDomainRuleServer{}, "", fmt.Errorf("invalid DNS server")
	}
	if strings.Contains(original, "://") {
		u, err := url.Parse(original)
		if err != nil || u.Opaque != "" || u.Host == "" || u.User != nil || u.Fragment != "" {
			return parsedDomainRuleServer{}, "", fmt.Errorf("invalid DNS server %q", original)
		}
		scheme := strings.ToLower(u.Scheme)
		switch scheme {
		case "udp", "tcp", "tls", "https":
		default:
			return parsedDomainRuleServer{}, "", fmt.Errorf("unsupported DNS server scheme %q", scheme)
		}
		hostText := u.Hostname()
		host, isIP := canonicalRuleHost(hostText)
		if !isIP {
			if scheme != "https" {
				return parsedDomainRuleServer{}, "", fmt.Errorf("%s:// servers require an IP literal", scheme)
			}
			if strings.HasPrefix(u.Host, "[") {
				return parsedDomainRuleServer{}, "", fmt.Errorf("invalid DoH hostname %q", hostText)
			}
			normalized, err := normalizeDomain(hostText)
			if err != nil {
				return parsedDomainRuleServer{}, "", fmt.Errorf("invalid DoH hostname: %w", err)
			}
			host = normalized
		}
		defaultPort := 53
		switch scheme {
		case "tls":
			defaultPort = 853
		case "https":
			defaultPort = 443
		}
		port := defaultPort
		if portText := u.Port(); portText != "" {
			parsedPort, err := strconv.Atoi(portText)
			if err != nil || parsedPort < 1 || parsedPort > 65535 {
				return parsedDomainRuleServer{}, "", fmt.Errorf("invalid DNS server port")
			}
			port = parsedPort
		}
		parsed := parsedDomainRuleServer{Transport: scheme, Host: host, Port: port}
		switch scheme {
		case "udp", "tcp":
			if u.Path != "" || u.RawQuery != "" || u.ForceQuery {
				return parsedDomainRuleServer{}, "", fmt.Errorf("%s:// server cannot include a path or query", scheme)
			}
			parsed.Endpoint = Endpoint{IP: host, Host: host, Port: port}
		case "tls":
			if u.Path != "" || u.RawQuery != "" || u.ForceQuery {
				return parsedDomainRuleServer{}, "", fmt.Errorf("tls:// server cannot include a path or query")
			}
			endpoint := Endpoint{Host: host, Port: port}
			if isIP {
				endpoint.IP = host
			}
			parsed.Endpoint = endpoint
		case "https":
			path := u.EscapedPath()
			if path == "" {
				path = "/dns-query"
			}
			if !strings.HasPrefix(path, "/") {
				return parsedDomainRuleServer{}, "", fmt.Errorf("DoH path must start with /")
			}
			if u.RawQuery != "" {
				path += "?" + u.RawQuery
			} else if u.ForceQuery {
				path += "?"
			}
			parsed.Path = path
			endpoint := Endpoint{Host: host, Path: path, Port: port}
			if isIP {
				endpoint.IP = host
			}
			parsed.Endpoint = endpoint
		}
		return parsed, canonicalDomainRuleServer(parsed), nil
	}
	if ip := net.ParseIP(original); ip != nil {
		host := canonicalRuleIP(ip)
		parsed := parsedDomainRuleServer{Transport: "udp", Host: host, Port: 53}
		parsed.Endpoint = Endpoint{IP: host, Host: host, Port: 53}
		return parsed, host, nil
	}
	hostText, portText, err := net.SplitHostPort(original)
	if err != nil {
		return parsedDomainRuleServer{}, "", fmt.Errorf("DNS server must be an IP literal or supported URL")
	}
	ip := net.ParseIP(hostText)
	if ip == nil || ip.IsUnspecified() || ip.IsMulticast() || ip.IsLinkLocalUnicast() {
		return parsedDomainRuleServer{}, "", fmt.Errorf("invalid DNS server IP address")
	}
	port, err := strconv.Atoi(portText)
	if err != nil || port < 1 || port > 65535 {
		return parsedDomainRuleServer{}, "", fmt.Errorf("invalid DNS server port")
	}
	host := canonicalRuleIP(ip)
	parsed := parsedDomainRuleServer{Transport: "udp", Host: host, Port: port}
	parsed.Endpoint = Endpoint{IP: host, Host: host, Port: port}
	return parsed, net.JoinHostPort(host, strconv.Itoa(port)), nil
}

func canonicalRuleHost(value string) (string, bool) {
	if ip := net.ParseIP(strings.TrimSpace(value)); ip != nil {
		if ip.IsUnspecified() || ip.IsMulticast() || ip.IsLinkLocalUnicast() {
			return "", false
		}
		if ipv4 := ip.To4(); ipv4 != nil {
			return ipv4.String(), true
		}
		return ip.String(), true
	}
	return "", false
}

func canonicalRuleIP(ip net.IP) string {
	if ip.IsUnspecified() || ip.IsMulticast() || ip.IsLinkLocalUnicast() {
		return ""
	}
	if ipv4 := ip.To4(); ipv4 != nil {
		return ipv4.String()
	}
	return ip.String()
}

func canonicalDomainRuleServer(server parsedDomainRuleServer) string {
	host := server.Host
	switch server.Transport {
	case "udp":
		if server.Port == 53 {
			return host
		}
		return net.JoinHostPort(host, strconv.Itoa(server.Port))
	case "tcp":
		if server.Port == 53 {
			return "tcp://" + formatRuleURLHost(host)
		}
		return "tcp://" + net.JoinHostPort(host, strconv.Itoa(server.Port))
	case "tls":
		if server.Port == 853 {
			return "tls://" + formatRuleURLHost(host)
		}
		return "tls://" + net.JoinHostPort(host, strconv.Itoa(server.Port))
	case "https":
		authority := formatRuleURLHost(host)
		if server.Port != 443 {
			authority = net.JoinHostPort(host, strconv.Itoa(server.Port))
		}
		return "https://" + authority + server.Path
	default:
		return host
	}
}

func formatRuleURLHost(host string) string {
	if strings.Contains(host, ":") {
		return "[" + host + "]"
	}
	return host
}

func (r *Resolver) matchDomainRule(domain string) *parsedDomainRule {
	return r.snapshot().matchDomainRule(domain)
}

func (state resolverState) matchDomainRule(domain string) *parsedDomainRule {
	for index := range state.domainRules {
		rule := &state.domainRules[index]
		if rule.SuffixOnly {
			if strings.HasSuffix(domain, "."+rule.Base) {
				return rule
			}
			continue
		}
		if domain == rule.Base || strings.HasSuffix(domain, "."+rule.Base) {
			return rule
		}
	}
	return nil
}

func applyDomainRuleMetadata(result Result, rule *parsedDomainRule) Result {
	if rule == nil {
		if result.AddressFamily == "" {
			result.AddressFamily = AddressFamilyAuto
		}
		return result
	}
	result.MatchedRule = rule.Domain
	result.AddressFamily = rule.AddressFamily
	return result
}

func (r *Resolver) resolveDomainRule(
	ctx context.Context,
	domain string,
	recordType uint16,
	binding Binding,
	rule *parsedDomainRule,
	state resolverState,
) (Result, time.Duration, error) {
	switch transport := domainRuleResolvedTransport(rule.Transport); transport {
	case "udp", "tcp":
		if !supportsEndpoint(binding, rule.Host) {
			return Result{}, 0, fmt.Errorf("domain DNS rule server %s is incompatible with adapter %q address families", rule.Host, binding.Name)
		}
		port := strconv.Itoa(rule.Port)
		var result Result
		var ttl time.Duration
		var err error
		if transport == "udp" {
			result, ttl, err = r.queryUDPAt(ctx, domain, recordType, binding, rule.Host, port)
		} else {
			result, ttl, err = r.queryTCPAt(ctx, domain, recordType, binding, rule.Host, port)
		}
		if err != nil {
			r.legacyFailures.Add(1)
			return Result{}, 0, err
		}
		r.legacySuccesses.Add(1)
		return result, ttl, nil
	case "dot":
		result, ttl, err := r.queryDoTWithState(ctx, domain, recordType, binding, rule.Endpoint, state)
		if err != nil {
			r.dotFailures.Add(1)
			return Result{}, 0, err
		}
		r.dotSuccesses.Add(1)
		return result, ttl, nil
	case "doh":
		if rule.Endpoint.IP != "" && !supportsEndpoint(binding, rule.Endpoint.IP) {
			return Result{}, 0, fmt.Errorf("domain DNS rule server %s is incompatible with adapter %q address families", rule.Endpoint.IP, binding.Name)
		}
		result, ttl, err := r.queryDoHWithState(ctx, domain, recordType, binding, rule.Endpoint, state)
		if err != nil {
			r.dohFailures.Add(1)
			return Result{}, 0, err
		}
		r.dohSuccesses.Add(1)
		return result, ttl, nil
	default:
		return Result{}, 0, fmt.Errorf("unsupported domain DNS rule transport %q", transport)
	}
}
