package services

import (
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"net"
	"net/netip"
	"sort"
	"strings"

	"golang.org/x/net/idna"
)

const (
	maxDNSRewrites      = 512
	maxDNSRewriteDomain = 253
	maxDNSRewriteLabel  = 63
)

// DNSRewriteRule is one local DNS rewrite / automatic Hosts rule. An omitted
// JSON "enabled" field defaults to true; marshal always writes it so a
// disabled rule cannot silently re-enable after reload.
type DNSRewriteRule struct {
	Pattern string   `json:"pattern"`
	Targets []string `json:"targets"`
	Enabled bool     `json:"enabled"`
}

func (r *DNSRewriteRule) UnmarshalJSON(data []byte) error {
	var raw struct {
		Pattern string   `json:"pattern"`
		Targets []string `json:"targets"`
		Enabled *bool    `json:"enabled"`
	}
	if err := json.Unmarshal(data, &raw); err != nil {
		return err
	}
	enabled := true
	if raw.Enabled != nil {
		enabled = *raw.Enabled
	}
	*r = DNSRewriteRule{Pattern: raw.Pattern, Targets: raw.Targets, Enabled: enabled}
	return nil
}

func cloneDNSRewriteRules(values []DNSRewriteRule) []DNSRewriteRule {
	if values == nil {
		return nil
	}
	result := make([]DNSRewriteRule, len(values))
	for index, rule := range values {
		result[index] = DNSRewriteRule{Pattern: rule.Pattern, Enabled: rule.Enabled}
		if rule.Targets != nil {
			result[index].Targets = append([]string{}, rule.Targets...)
		}
	}
	return result
}

func normalizeDNSRewritePattern(value string) (base string, wildcard bool, canonical string, err error) {
	value = strings.TrimSpace(value)
	if value == "" {
		return "", false, "", fmt.Errorf("域名不能为空")
	}
	rest := value
	switch {
	case strings.HasPrefix(rest, "*."):
		wildcard = true
		rest = rest[2:]
		if rest == "" || strings.HasPrefix(rest, ".") {
			return "", false, "", fmt.Errorf("域名通配符格式无效，仅支持 *.example.com（匹配任意层级子域名，不含根域名）")
		}
	case strings.HasPrefix(rest, "*"):
		return "", false, "", fmt.Errorf("域名通配符格式无效，仅支持 *.example.com（匹配任意层级子域名，不含根域名）")
	case strings.HasPrefix(rest, "."):
		wildcard = true
		rest = rest[1:]
	}
	rest = strings.TrimSuffix(rest, ".")
	if rest == "" {
		return "", false, "", fmt.Errorf("域名不能为空")
	}
	if strings.HasPrefix(rest, ".") || strings.HasSuffix(rest, ".") {
		return "", false, "", fmt.Errorf("域名格式无效")
	}
	if strings.Contains(rest, "*") {
		return "", false, "", fmt.Errorf("域名通配符格式无效，仅支持 *.example.com（匹配任意层级子域名，不含根域名）")
	}
	if strings.ContainsAny(rest, " \t\r\n/\\:@?#%") {
		return "", false, "", fmt.Errorf("域名格式无效")
	}
	if net.ParseIP(rest) != nil || strings.Trim(rest, "0123456789.") == "" {
		return "", false, "", fmt.Errorf("请输入域名而不是 IP 地址")
	}
	ascii, err := idna.Lookup.ToASCII(rest)
	if err != nil {
		return "", false, "", fmt.Errorf("域名格式无效")
	}
	domain := strings.ToLower(ascii)
	if domain == "" || len(domain) > maxDNSRewriteDomain {
		return "", false, "", fmt.Errorf("域名长度不能超过 %d 个字符", maxDNSRewriteDomain)
	}
	if net.ParseIP(domain) != nil || strings.Trim(domain, "0123456789.") == "" {
		return "", false, "", fmt.Errorf("请输入域名而不是 IP 地址")
	}
	for _, label := range strings.Split(domain, ".") {
		if label == "" || len(label) > maxDNSRewriteLabel ||
			strings.HasPrefix(label, "-") || strings.HasSuffix(label, "-") {
			return "", false, "", fmt.Errorf("域名标签格式无效")
		}
		for _, r := range label {
			if (r < 'a' || r > 'z') && (r < '0' || r > '9') && r != '-' {
				return "", false, "", fmt.Errorf("域名格式无效")
			}
		}
	}
	if wildcard {
		return domain, true, "*." + domain, nil
	}
	return domain, false, domain, nil
}

func normalizeDNSRewriteTargets(values []string) ([]string, error) {
	if len(values) == 0 {
		return nil, fmt.Errorf("至少需要填写一个 IPv4 或 IPv6 目标地址")
	}
	byIP := make(map[string]struct{}, len(values))
	for _, value := range values {
		text := strings.TrimSpace(value)
		if text == "" {
			return nil, fmt.Errorf("目标 IP 地址不能为空")
		}
		addr, err := netip.ParseAddr(text)
		if err != nil {
			return nil, fmt.Errorf("目标 IP 地址无效：%s", text)
		}
		addr = addr.Unmap()
		if addr.Zone() != "" || addr.IsUnspecified() || addr.IsMulticast() || addr.IsLinkLocalUnicast() {
			return nil, fmt.Errorf("目标 IP 地址必须是可用的单播 IPv4 或 IPv6 地址：%s", text)
		}
		byIP[addr.String()] = struct{}{}
	}
	targets := make([]string, 0, len(byIP))
	for target := range byIP {
		targets = append(targets, target)
	}
	sort.Strings(targets)
	return targets, nil
}

// normalizeDNSRewrites validates and canonicalizes the persisted rule list while
// preserving add order for equal-priority wildcard rules. At least one target
// is required per rule, including disabled rules.
func normalizeDNSRewrites(values []DNSRewriteRule) ([]DNSRewriteRule, error) {
	if len(values) > maxDNSRewrites {
		return nil, fmt.Errorf("最多可配置 %d 条 DNS 重写规则", maxDNSRewrites)
	}
	result := make([]DNSRewriteRule, 0, len(values))
	seen := make(map[string]bool, len(values))
	for index, value := range values {
		_, _, pattern, err := normalizeDNSRewritePattern(value.Pattern)
		if err != nil {
			return nil, fmt.Errorf("第 %d 条 DNS 重写规则无效：%w", index+1, err)
		}
		if seen[pattern] {
			return nil, fmt.Errorf("第 %d 条 DNS 重写规则（%s）与已有规则冲突：相同域名规则只能保留一条", index+1, pattern)
		}
		targets, err := normalizeDNSRewriteTargets(value.Targets)
		if err != nil {
			return nil, fmt.Errorf("第 %d 条 DNS 重写规则（%s）无效：%w", index+1, pattern, err)
		}
		seen[pattern] = true
		result = append(result, DNSRewriteRule{Pattern: pattern, Targets: targets, Enabled: value.Enabled})
	}
	return result, nil
}

// projectDNSHostsFromRewrites derives the legacy exact dns_hosts list from
// enabled exact rewrite rules. Wildcard and disabled rules never appear there.
func projectDNSHostsFromRewrites(rules []DNSRewriteRule) []DNSHost {
	result := make([]DNSHost, 0)
	for _, rule := range rules {
		if !rule.Enabled {
			continue
		}
		base, wildcard, _, err := normalizeDNSRewritePattern(rule.Pattern)
		if err != nil || wildcard {
			continue
		}
		for _, target := range rule.Targets {
			result = append(result, DNSHost{Domain: base, IP: target})
		}
	}
	sort.SliceStable(result, func(i, j int) bool {
		if result[i].Domain != result[j].Domain {
			return result[i].Domain < result[j].Domain
		}
		return result[i].IP < result[j].IP
	})
	return result
}

// migrateDNSHostsToRewrites converts legacy exact Hosts mappings into one
// enabled exact rewrite rule per domain with all targets preserved.
func migrateDNSHostsToRewrites(hosts []DNSHost) ([]DNSRewriteRule, error) {
	normalized, err := normalizeDNSHosts(hosts)
	if err != nil {
		return nil, err
	}
	targetsByDomain := map[string][]string{}
	domains := make([]string, 0)
	for _, host := range normalized {
		if _, exists := targetsByDomain[host.Domain]; !exists {
			domains = append(domains, host.Domain)
		}
		targetsByDomain[host.Domain] = append(targetsByDomain[host.Domain], host.IP)
	}
	sort.Strings(domains)
	result := make([]DNSRewriteRule, 0, len(domains))
	for _, domain := range domains {
		targets, err := normalizeDNSRewriteTargets(targetsByDomain[domain])
		if err != nil {
			return nil, err
		}
		result = append(result, DNSRewriteRule{Pattern: domain, Targets: targets, Enabled: true})
	}
	return result, nil
}

// updateDNSRewritesFromLegacyHosts applies a legacy dns_hosts edit by replacing
// enabled exact rules with the submitted Hosts mappings while preserving every
// wildcard rule and every disabled rule.
func updateDNSRewritesFromLegacyHosts(existing []DNSRewriteRule, hosts []DNSHost) ([]DNSRewriteRule, error) {
	normalizedExisting, err := normalizeDNSRewrites(existing)
	if err != nil {
		return nil, err
	}
	legacyRewrites, err := migrateDNSHostsToRewrites(hosts)
	if err != nil {
		return nil, err
	}
	result := make([]DNSRewriteRule, 0, len(normalizedExisting)+len(legacyRewrites))
	for _, rule := range normalizedExisting {
		_, wildcard, _, patternErr := normalizeDNSRewritePattern(rule.Pattern)
		if patternErr != nil {
			return nil, patternErr
		}
		if wildcard || !rule.Enabled {
			result = append(result, rule)
		}
	}
	result = append(result, legacyRewrites...)
	return result, nil
}

// sortDNSRewriteRulesForMatch orders enabled rules for first-match consumers
// (fingerprints and sing-box DNS rules): exact before wildcard, longer wildcard
// suffix first, equal length keeps input order. Disabled rules are dropped.
func sortDNSRewriteRulesForMatch(rules []DNSRewriteRule) []DNSRewriteRule {
	type meta struct {
		rule     DNSRewriteRule
		wildcard bool
		labels   int
	}
	entries := make([]meta, 0, len(rules))
	for _, rule := range rules {
		if !rule.Enabled {
			continue
		}
		base, wildcard, _, err := normalizeDNSRewritePattern(rule.Pattern)
		if err != nil {
			continue
		}
		entries = append(entries, meta{
			rule: rule, wildcard: wildcard, labels: strings.Count(base, ".") + 1,
		})
	}
	sort.SliceStable(entries, func(i, j int) bool {
		if entries[i].wildcard != entries[j].wildcard {
			return !entries[i].wildcard
		}
		if entries[i].wildcard && entries[i].labels != entries[j].labels {
			return entries[i].labels > entries[j].labels
		}
		return false
	})
	result := make([]DNSRewriteRule, 0, len(entries))
	for _, entry := range entries {
		result = append(result, entry.rule)
	}
	return result
}

// dnsRewritesFingerprint hashes the effective (enabled, canonically ordered)
// rewrite rules that are baked into the pinned sing-box TUN configuration.
func dnsRewritesFingerprint(rules []DNSRewriteRule) string {
	normalized, err := normalizeDNSRewrites(rules)
	if err != nil {
		return ""
	}
	effective := sortDNSRewriteRulesForMatch(normalized)
	if len(effective) == 0 {
		return ""
	}
	digest := sha256.New()
	for _, rule := range effective {
		digest.Write([]byte(rule.Pattern))
		digest.Write([]byte{0})
		digest.Write([]byte(strings.Join(rule.Targets, ",")))
		digest.Write([]byte{'\n'})
	}
	return hex.EncodeToString(digest.Sum(nil))
}
