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

// DomainRule binds a domain (or suffix) to an explicit DNS upstream. The
// resolver evaluates rules most-specific first before applying the global DNS
// policy.
type DomainRule struct {
	Domain string `json:"domain"`
	Server string `json:"server"`
}

type parsedDomainRule struct {
	Domain     string
	Base       string
	SuffixOnly bool
	Labels     int
	Server     string
	Transport  string
	Host       string
	Port       int
	Path       string
	Endpoint   Endpoint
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
		server, canonicalServer, err := parseDomainRuleServer(rule.Server)
		if err != nil {
			return nil, nil, fmt.Errorf("domain rule %d (%s): %w", index+1, canonicalDomain, err)
		}
		entry := parsedDomainRule{
			Domain:     canonicalDomain,
			Base:       base,
			SuffixOnly: suffixOnly,
			Labels:     strings.Count(base, ".") + 1,
			Server:     canonicalServer,
			Transport:  server.Transport,
			Host:       server.Host,
			Port:       server.Port,
			Path:       server.Path,
			Endpoint:   server.Endpoint,
		}
		if existing, found := indexByDomain[canonicalDomain]; found {
			entry.Labels = parsed[existing].Labels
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
		canonical = append(canonical, DomainRule{Domain: rule.Domain, Server: rule.Server})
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
	for index := range r.domainRules {
		rule := &r.domainRules[index]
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

func (r *Resolver) resolveDomainRule(
	ctx context.Context,
	domain string,
	recordType uint16,
	binding Binding,
	rule *parsedDomainRule,
) (Result, time.Duration, error) {
	switch rule.Transport {
	case "udp", "tcp":
		if !supportsEndpoint(binding, rule.Host) {
			return Result{}, 0, fmt.Errorf("domain DNS rule server %s is incompatible with adapter %q address families", rule.Host, binding.Name)
		}
		port := strconv.Itoa(rule.Port)
		var result Result
		var ttl time.Duration
		var err error
		if rule.Transport == "udp" {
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
		result, ttl, err := r.queryDoT(ctx, domain, recordType, binding, rule.Endpoint)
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
		result, ttl, err := r.queryDoH(ctx, domain, recordType, binding, rule.Endpoint)
		if err != nil {
			r.dohFailures.Add(1)
			return Result{}, 0, err
		}
		r.dohSuccesses.Add(1)
		return result, ttl, nil
	default:
		return Result{}, 0, fmt.Errorf("unsupported domain DNS rule transport %q", rule.Transport)
	}
}
