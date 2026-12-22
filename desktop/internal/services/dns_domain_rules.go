package services

import (
	"crypto/sha256"
	"encoding/hex"
	"fmt"
	"net"
	"net/url"
	"sort"
	"strconv"
	"strings"

	"golang.org/x/net/idna"
)

const (
	maxDNSDomainRules        = 64
	maxDNSDomainRuleDomain   = 253
	maxDNSDomainRuleLabel    = 63
	maxDNSDomainRuleServer   = 512
	defaultDNSDomainRuleUDP  = 53
	defaultDNSDomainRuleTCP  = 53
	defaultDNSDomainRuleTLS  = 853
	defaultDNSDomainRuleDoH  = 443
	defaultDNSDomainRuleDoHP = "/dns-query"

	DNSAddressFamilyAuto       = "auto"
	DNSAddressFamilyIPv4       = "ipv4"
	DNSAddressFamilyIPv6       = "ipv6"
	DNSAddressFamilyPreferIPv4 = "prefer_ipv4"
	DNSAddressFamilyPreferIPv6 = "prefer_ipv6"
)

// normalizeDNSDomainAddressFamily validates the per-domain address-family
// policy. Missing/legacy values persist as explicit "auto".
func normalizeDNSDomainAddressFamily(value string) (string, error) {
	switch normalized := strings.ToLower(strings.TrimSpace(value)); normalized {
	case "", DNSAddressFamilyAuto:
		return DNSAddressFamilyAuto, nil
	case DNSAddressFamilyIPv4, DNSAddressFamilyIPv6, DNSAddressFamilyPreferIPv4, DNSAddressFamilyPreferIPv6:
		return normalized, nil
	default:
		return "", fmt.Errorf("不支持的 DNS 地址族策略：%s", value)
	}
}

// DNSDomainRule binds a domain (or suffix) to an explicit DNS upstream and/or
// an address-family policy. The server may be blank only when address family is
// not auto. The server is canonicalized when settings are saved; an empty rule
// list preserves the existing DNS policy and pool behavior. Only https:// DoH
// accepts a domain hostname; its address is bootstrapped at TUN startup.
type DNSDomainRule struct {
	Domain        string `json:"domain"`
	Server        string `json:"server"`
	AddressFamily string `json:"address_family"`
}

type normalizedDNSDomainRule struct {
	Domain        string
	Server        string
	Base          string
	SuffixOnly    bool
	Labels        int
	AddressFamily string
	Parsed        parsedDNSDomainRuleServer
}

type parsedDNSDomainRuleServer struct {
	Transport string // udp, tcp, tls, https
	Host      string // canonical IP literal, or lowercase hostname for https DoH
	Port      int
	Path      string // DoH only
}

func (s parsedDNSDomainRuleServer) canonical() string {
	host := s.Host
	switch s.Transport {
	case "udp":
		if s.Port == defaultDNSDomainRuleUDP {
			return host
		}
		return net.JoinHostPort(host, strconv.Itoa(s.Port))
	case "tcp":
		if s.Port == defaultDNSDomainRuleTCP {
			return "tcp://" + formatURLHost(host)
		}
		return "tcp://" + formatURLHostPort(host, s.Port)
	case "tls":
		if s.Port == defaultDNSDomainRuleTLS {
			return "tls://" + formatURLHost(host)
		}
		return "tls://" + formatURLHostPort(host, s.Port)
	case "https":
		authority := formatURLHost(host)
		if s.Port != defaultDNSDomainRuleDoH {
			authority = formatURLHostPort(host, s.Port)
		}
		return "https://" + authority + s.Path
	default:
		return ""
	}
}

func formatURLHost(host string) string {
	if strings.Contains(host, ":") {
		return "[" + host + "]"
	}
	return host
}

func formatURLHostPort(host string, port int) string {
	return net.JoinHostPort(host, strconv.Itoa(port))
}

// normalizeDNSDomainRules validates, canonicalizes, de-duplicates and orders the
// persisted rule list. The most specific suffix sorts first so sing-box's
// first-match DNS rules cannot let a broader rule hide a narrower one. Later
// duplicates replace the earlier server while keeping the first position.
func normalizeDNSDomainRules(rules []DNSDomainRule) ([]DNSDomainRule, error) {
	compiled, err := compileDNSDomainRules(rules)
	if err != nil {
		return nil, err
	}
	result := make([]DNSDomainRule, 0, len(compiled))
	for _, rule := range compiled {
		result = append(result, DNSDomainRule{Domain: rule.Domain, Server: rule.Server, AddressFamily: rule.AddressFamily})
	}
	return result, nil
}

func compileDNSDomainRules(rules []DNSDomainRule) ([]normalizedDNSDomainRule, error) {
	if len(rules) > maxDNSDomainRules {
		return nil, fmt.Errorf("域名指定 DNS 规则最多 %d 条", maxDNSDomainRules)
	}
	compiled := make([]normalizedDNSDomainRule, 0, len(rules))
	indexByDomain := make(map[string]int, len(rules))
	for index, rule := range rules {
		base, suffixOnly, canonicalDomain, err := normalizeDNSDomainPattern(rule.Domain)
		if err != nil {
			return nil, fmt.Errorf("第 %d 条域名规则无效：%w", index+1, err)
		}
		addressFamily, err := normalizeDNSDomainAddressFamily(rule.AddressFamily)
		if err != nil {
			return nil, fmt.Errorf("第 %d 条域名规则（%s）无效：%w", index+1, canonicalDomain, err)
		}
		serverText := strings.TrimSpace(rule.Server)
		if serverText == "" && addressFamily == DNSAddressFamilyAuto {
			return nil, fmt.Errorf("第 %d 条域名规则（%s）无效：地址族策略为自动时必须填写 DNS 服务器", index+1, canonicalDomain)
		}
		var server parsedDNSDomainRuleServer
		canonicalServer := ""
		if serverText != "" {
			server, err = parseDNSDomainRuleServer(serverText)
			if err != nil {
				return nil, fmt.Errorf("第 %d 条域名规则（%s）无效：%w", index+1, canonicalDomain, err)
			}
			canonicalServer = server.canonical()
		}
		entry := normalizedDNSDomainRule{
			Domain:        canonicalDomain,
			Server:        canonicalServer,
			Base:          base,
			SuffixOnly:    suffixOnly,
			Labels:        strings.Count(base, ".") + 1,
			AddressFamily: addressFamily,
			Parsed:        server,
		}
		if existing, found := indexByDomain[canonicalDomain]; found {
			entry.Labels = compiled[existing].Labels
			entry.Base = compiled[existing].Base
			entry.SuffixOnly = compiled[existing].SuffixOnly
			compiled[existing] = entry
			continue
		}
		indexByDomain[canonicalDomain] = len(compiled)
		compiled = append(compiled, entry)
	}
	sort.SliceStable(compiled, func(i, j int) bool {
		if compiled[i].Labels != compiled[j].Labels {
			return compiled[i].Labels > compiled[j].Labels
		}
		if compiled[i].SuffixOnly != compiled[j].SuffixOnly {
			return !compiled[i].SuffixOnly
		}
		return false
	})
	return compiled, nil
}

func normalizeDNSDomainPattern(value string) (base string, suffixOnly bool, canonical string, err error) {
	value = strings.TrimSpace(value)
	if value == "" {
		return "", false, "", fmt.Errorf("域名不能为空")
	}
	rest := value
	if strings.HasPrefix(rest, "*.") {
		suffixOnly = true
		rest = rest[2:]
	} else if strings.HasPrefix(rest, "*") {
		return "", false, "", fmt.Errorf("域名通配符格式无效，仅支持 *.example.com")
	}
	if strings.HasPrefix(rest, ".") {
		suffixOnly = true
		rest = rest[1:]
	}
	rest = strings.Trim(rest, ".")
	if rest == "" {
		return "", false, "", fmt.Errorf("域名不能为空")
	}
	if strings.Contains(rest, "*") {
		return "", false, "", fmt.Errorf("域名通配符格式无效，仅支持 *.example.com")
	}
	if strings.ContainsAny(rest, " \t\r\n/\\:@?#%") {
		return "", false, "", fmt.Errorf("域名格式无效")
	}
	if net.ParseIP(rest) != nil {
		return "", false, "", fmt.Errorf("请输入域名，不要填写 IP 地址")
	}
	ascii, err := idna.Lookup.ToASCII(rest)
	if err != nil {
		return "", false, "", fmt.Errorf("域名格式无效")
	}
	ascii = strings.ToLower(ascii)
	if ascii == "" || len(ascii) > maxDNSDomainRuleDomain {
		return "", false, "", fmt.Errorf("域名长度不能超过 %d 个字符", maxDNSDomainRuleDomain)
	}
	if net.ParseIP(ascii) != nil {
		return "", false, "", fmt.Errorf("请输入域名，不要填写 IP 地址")
	}
	labels := strings.Split(ascii, ".")
	for _, label := range labels {
		if label == "" || len(label) > maxDNSDomainRuleLabel ||
			strings.HasPrefix(label, "-") || strings.HasSuffix(label, "-") {
			return "", false, "", fmt.Errorf("域名标签格式无效")
		}
		for _, r := range label {
			if (r < 'a' || r > 'z') && (r < '0' || r > '9') && r != '-' {
				return "", false, "", fmt.Errorf("域名格式无效")
			}
		}
	}
	if len(labels) == 1 {
		suffixOnly = true
	}
	if suffixOnly {
		return ascii, true, "*." + ascii, nil
	}
	return ascii, false, ascii, nil
}

func parseDNSDomainRuleServer(value string) (parsedDNSDomainRuleServer, error) {
	original := strings.TrimSpace(value)
	if original == "" {
		return parsedDNSDomainRuleServer{}, fmt.Errorf("DNS 服务器不能为空")
	}
	if len(original) > maxDNSDomainRuleServer {
		return parsedDNSDomainRuleServer{}, fmt.Errorf("DNS 服务器长度不能超过 %d 个字符", maxDNSDomainRuleServer)
	}
	if strings.ContainsAny(original, " \t\r\n\x00") {
		return parsedDNSDomainRuleServer{}, fmt.Errorf("DNS 服务器格式无效")
	}
	if strings.Contains(original, "://") {
		parsedURL, err := url.Parse(original)
		if err != nil || parsedURL.Opaque != "" || parsedURL.Host == "" || parsedURL.User != nil || parsedURL.Fragment != "" {
			return parsedDNSDomainRuleServer{}, fmt.Errorf("DNS 服务器格式无效：%s", original)
		}
		scheme := strings.ToLower(parsedURL.Scheme)
		if scheme != "udp" && scheme != "tcp" && scheme != "tls" && scheme != "https" {
			return parsedDNSDomainRuleServer{}, fmt.Errorf("DNS 服务器仅支持 IP、udp://、tcp://、tls://、https://（https:// DoH 支持域名）：%s", original)
		}
		hostText := parsedURL.Hostname()
		host, ipErr := canonicalDNSRuleIP(hostText)
		if ipErr != nil {
			bracketed := strings.HasPrefix(parsedURL.Host, "[")
			if scheme != "https" || bracketed {
				return parsedDNSDomainRuleServer{}, fmt.Errorf("%s:// 服务器仅支持 IP 字面量：%s", scheme, original)
			}
			host, err = canonicalDNSRuleDoHHost(hostText)
			if err != nil {
				return parsedDNSDomainRuleServer{}, fmt.Errorf("DoH 服务器域名无效（仅 https:// 支持域名，不能使用纯数字地址或非法标签）：%s", original)
			}
		}
		defaultPort := defaultDNSDomainRuleUDP
		switch scheme {
		case "tcp":
			defaultPort = defaultDNSDomainRuleTCP
		case "tls":
			defaultPort = defaultDNSDomainRuleTLS
		case "https":
			defaultPort = defaultDNSDomainRuleDoH
		}
		port := defaultPort
		if portText := parsedURL.Port(); portText != "" {
			parsedPort, err := strconv.Atoi(portText)
			if err != nil || parsedPort < 1 || parsedPort > 65535 {
				return parsedDNSDomainRuleServer{}, fmt.Errorf("DNS 服务器端口无效：%s", original)
			}
			port = parsedPort
		}
		server := parsedDNSDomainRuleServer{Transport: scheme, Host: host, Port: port}
		if scheme == "https" {
			path := parsedURL.EscapedPath()
			if path == "" {
				path = defaultDNSDomainRuleDoHP
			}
			if !strings.HasPrefix(path, "/") {
				return parsedDNSDomainRuleServer{}, fmt.Errorf("DoH 路径必须以 / 开头：%s", original)
			}
			if parsedURL.RawQuery != "" {
				path += "?" + parsedURL.RawQuery
			}
			if parsedURL.ForceQuery && parsedURL.RawQuery == "" {
				path += "?"
			}
			server.Path = path
		} else if parsedURL.Path != "" || parsedURL.RawQuery != "" || parsedURL.ForceQuery {
			return parsedDNSDomainRuleServer{}, fmt.Errorf("%s:// 服务器不能包含路径或查询参数：%s", scheme, original)
		}
		return server, nil
	}
	if ip := net.ParseIP(original); ip != nil {
		host, err := canonicalDNSRuleIP(original)
		if err != nil {
			return parsedDNSDomainRuleServer{}, err
		}
		return parsedDNSDomainRuleServer{Transport: "udp", Host: host, Port: defaultDNSDomainRuleUDP}, nil
	}
	if strings.HasPrefix(original, "[") && strings.HasSuffix(original, "]") {
		host, err := canonicalDNSRuleIP(original[1 : len(original)-1])
		if err != nil {
			return parsedDNSDomainRuleServer{}, fmt.Errorf("DNS 服务器仅支持 IP 字面量：%s", original)
		}
		return parsedDNSDomainRuleServer{Transport: "udp", Host: host, Port: defaultDNSDomainRuleUDP}, nil
	}
	hostText, portText, err := net.SplitHostPort(original)
	if err != nil {
		return parsedDNSDomainRuleServer{}, fmt.Errorf("DNS 服务器仅支持 IP 字面量（https:// DoH 可填写域名）：%s", original)
	}
	host, err := canonicalDNSRuleIP(hostText)
	if err != nil {
		return parsedDNSDomainRuleServer{}, fmt.Errorf("DNS 服务器仅支持 IP 字面量（https:// DoH 可填写域名）：%s", original)
	}
	port, err := strconv.Atoi(portText)
	if err != nil || port < 1 || port > 65535 {
		return parsedDNSDomainRuleServer{}, fmt.Errorf("DNS 服务器端口无效：%s", original)
	}
	return parsedDNSDomainRuleServer{Transport: "udp", Host: host, Port: port}, nil
}

func canonicalDNSRuleIP(value string) (string, error) {
	ip := net.ParseIP(strings.TrimSpace(value))
	if ip == nil || ip.IsUnspecified() || ip.IsMulticast() || ip.IsLinkLocalUnicast() {
		return "", fmt.Errorf("DNS 服务器 IP 地址无效")
	}
	if ipv4 := ip.To4(); ipv4 != nil {
		return ipv4.String(), nil
	}
	return ip.String(), nil
}

func canonicalDNSRuleDoHHost(value string) (string, error) {
	host := strings.ToLower(strings.TrimSpace(value))
	if host == "" {
		return "", fmt.Errorf("DoH 服务器域名无效")
	}
	host = strings.TrimSuffix(host, ".")
	if host == "" || strings.HasSuffix(host, ".") ||
		strings.Trim(host, "0123456789.") == "" || !validDoHHostname(host) {
		return "", fmt.Errorf("DoH 服务器域名无效")
	}
	return host, nil
}

func dnsDomainRulesFingerprint(rules []DNSDomainRule) string {
	compiled, err := compileDNSDomainRules(rules)
	if err != nil || len(compiled) == 0 {
		return ""
	}
	return compiledDNSDomainRulesFingerprint(compiled)
}

func compiledDNSDomainRulesFingerprint(rules []normalizedDNSDomainRule) string {
	if len(rules) == 0 {
		return ""
	}
	digest := sha256.New()
	for _, rule := range rules {
		digest.Write([]byte(rule.Domain))
		digest.Write([]byte{0})
		digest.Write([]byte(rule.Server))
		digest.Write([]byte{0})
		digest.Write([]byte(rule.AddressFamily))
		digest.Write([]byte{'\n'})
	}
	return hex.EncodeToString(digest.Sum(nil))
}

type dnsDomainRouting struct {
	Servers     []any
	Rules       []any
	Compiled    []normalizedDNSDomainRule
	Exclusions  []string
	Fingerprint string
}

func buildDNSDomainRouting(adapter AdapterView, rules []DNSDomainRule, resolvedHosts map[string][]string) (dnsDomainRouting, error) {
	compiled, err := compileDNSDomainRules(rules)
	if err != nil {
		return dnsDomainRouting{}, err
	}
	routing := dnsDomainRouting{
		Compiled:    compiled,
		Fingerprint: compiledDNSDomainRulesFingerprint(compiled),
	}
	if len(compiled) == 0 {
		return routing, nil
	}
	tagByServer := make(map[string]string, len(compiled))
	exclusions := make([]string, 0, len(compiled))
	for _, rule := range compiled {
		// Policy-only rules have no upstream server to allocate. Strict-family
		// blocking and route-dial preference are emitted separately by the TUN
		// config builder from the full compiled rule list so more-specific
		// rules keep their precedence over broader strict blocks.
		if rule.Server == "" {
			continue
		}
		tag, exists := tagByServer[rule.Server]
		if !exists {
			connectHost := rule.Parsed.Host
			ruleExclusions := []string{rule.Parsed.Host}
			if net.ParseIP(connectHost) == nil {
				resolved := resolvedTUNDNSHostAddresses(rule.Parsed.Host, resolvedHosts)
				if len(resolved) == 0 {
					return dnsDomainRouting{}, fmt.Errorf("域名 %s 指定的 DoH 服务器 %s 缺少引导解析地址", rule.Domain, rule.Server)
				}
				connectHost = ""
				for _, address := range resolved {
					if usableTUNDNSAddress(adapter, address) {
						connectHost = address
						break
					}
				}
				if connectHost == "" {
					if strings.TrimSpace(adapter.Address) != "" || strings.TrimSpace(adapter.SourceIPv6) != "" {
						return dnsDomainRouting{}, fmt.Errorf("域名 %s 指定的 DoH 服务器 %s 解析地址不支持当前网卡地址族", rule.Domain, rule.Server)
					}
					connectHost = resolved[0]
				}
				ruleExclusions = resolved
			} else if (strings.TrimSpace(adapter.Address) != "" || strings.TrimSpace(adapter.SourceIPv6) != "") &&
				!usableTUNDNSAddress(adapter, connectHost) {
				return dnsDomainRouting{}, fmt.Errorf("域名 %s 指定的 DNS 服务器 %s 不支持当前网卡地址族", rule.Domain, rule.Server)
			}
			tag = fmt.Sprintf("dns-rule-%d", len(routing.Servers)+1)
			upstream, err := buildDNSDomainRuleUpstream(adapter, rule.Parsed, connectHost, tag)
			if err != nil {
				return dnsDomainRouting{}, fmt.Errorf("生成域名 %s 的 DNS 服务器失败：%w", rule.Domain, err)
			}
			routing.Servers = append(routing.Servers, upstream)
			tagByServer[rule.Server] = tag
			for _, address := range ruleExclusions {
				exclusions = append(exclusions, dnsBootstrapRouteExclusions(dnsResolveResult{Server: address})...)
			}
		}
		entry := map[string]any{"server": tag}
		if rule.SuffixOnly {
			entry["domain_suffix"] = []string{"." + rule.Base}
		} else {
			entry["domain"] = []string{rule.Base}
			entry["domain_suffix"] = []string{"." + rule.Base}
		}
		// Strict-family domain servers only answer the allowed query family;
		// the disallowed family is blocked before reaching them.
		switch rule.AddressFamily {
		case DNSAddressFamilyIPv4:
			entry["query_type"] = []string{"A"}
		case DNSAddressFamilyIPv6:
			entry["query_type"] = []string{"AAAA"}
		}
		routing.Rules = append(routing.Rules, entry)
	}
	routing.Exclusions = uniqueNonEmpty(exclusions)
	return routing, nil
}

func resolvedTUNDNSHostAddresses(host string, resolvedHosts map[string][]string) []string {
	result := make([]string, 0, len(resolvedHosts[host]))
	for _, value := range resolvedHosts[host] {
		if address, err := canonicalDNSRuleIP(value); err == nil {
			result = append(result, address)
		}
	}
	return uniqueNonEmpty(result)
}

func buildDNSDomainRuleUpstream(adapter AdapterView, server parsedDNSDomainRuleServer, connectHost, tag string) (map[string]any, error) {
	if connectHost == "" {
		connectHost = server.Host
	}
	endpoint := net.JoinHostPort(connectHost, strconv.Itoa(server.Port))
	result := dnsResolveResult{}
	switch server.Transport {
	case "udp", "tcp":
		result.Transport = server.Transport
		result.Server = endpoint
	case "tls":
		result.Transport = "dot"
		result.Server = endpoint
	case "https":
		result.Transport = "doh"
		result.Server = server.Host + "@" + endpoint
		result.DoHPath = server.Path
	default:
		return nil, fmt.Errorf("不支持的 DNS 传输：%s", server.Transport)
	}
	upstream, err := buildDNSUpstream(adapter, result)
	if err != nil {
		return nil, err
	}
	upstream["tag"] = tag
	return upstream, nil
}
