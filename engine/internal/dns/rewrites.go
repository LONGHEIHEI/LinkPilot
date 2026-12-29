package dns

import (
	"encoding/json"
	"fmt"
	"net"
	"net/netip"
	"sort"
	"strings"
)

const (
	maxRewriteRules = 512

	RewriteModeExact    = "exact"
	RewriteModeWildcard = "wildcard"
)

// RewriteRule is one local DNS rewrite rule (domain pattern -> IPv4/IPv6
// targets). An omitted JSON "enabled" field defaults to true; marshal always
// writes it so a disabled rule cannot silently re-enable after reload.
type RewriteRule struct {
	Pattern string   `json:"pattern"`
	Targets []string `json:"targets"`
	Enabled bool     `json:"enabled"`
}

func (r *RewriteRule) UnmarshalJSON(data []byte) error {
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
	*r = RewriteRule{Pattern: raw.Pattern, Targets: raw.Targets, Enabled: enabled}
	return nil
}

type compiledRewriteRule struct {
	Pattern   string
	Base      string
	Wildcard  bool
	Labels    int
	Enabled   bool
	Targets   []string
	Addresses []netip.Addr
}

// normalizeRewriteRules validates explicit rewrite rules, preserving their
// input order (equal-length wildcard precedence uses add order) while
// canonicalizing patterns and sorting/de-duplicating each rule's targets.
func normalizeRewriteRules(values []RewriteRule) ([]RewriteRule, []compiledRewriteRule, error) {
	if len(values) > maxRewriteRules {
		return nil, nil, fmt.Errorf("at most %d DNS rewrite rules are supported", maxRewriteRules)
	}
	canonical := make([]RewriteRule, 0, len(values))
	compiled := make([]compiledRewriteRule, 0, len(values))
	seen := make(map[string]int, len(values))
	for index, value := range values {
		base, wildcard, pattern, err := normalizeRewritePattern(value.Pattern)
		if err != nil {
			return nil, nil, fmt.Errorf("rewrite rule %d: %w", index+1, err)
		}
		targets, addresses, err := normalizeRewriteTargets(value.Targets)
		if err != nil {
			return nil, nil, fmt.Errorf("rewrite rule %d (%s): %w", index+1, pattern, err)
		}
		if _, exists := seen[pattern]; exists {
			return nil, nil, fmt.Errorf("rewrite rule %d (%s): duplicate pattern", index+1, pattern)
		}
		seen[pattern] = len(compiled)
		canonical = append(canonical, RewriteRule{
			Pattern: pattern,
			Targets: targets,
			Enabled: value.Enabled,
		})
		compiled = append(compiled, compiledRewriteRule{
			Pattern:   pattern,
			Base:      base,
			Wildcard:  wildcard,
			Labels:    strings.Count(base, ".") + 1,
			Enabled:   value.Enabled,
			Targets:   targets,
			Addresses: addresses,
		})
	}
	return canonical, compiled, nil
}

func normalizeRewritePattern(value string) (base string, wildcard bool, canonical string, err error) {
	value = strings.TrimSpace(value)
	if value == "" {
		return "", false, "", fmt.Errorf("pattern is required")
	}
	rest := value
	switch {
	case strings.HasPrefix(rest, "*."):
		wildcard = true
		rest = rest[2:]
		if rest == "" || strings.HasPrefix(rest, ".") {
			return "", false, "", fmt.Errorf("unsupported wildcard; use *.example.com")
		}
	case strings.HasPrefix(rest, "*"):
		return "", false, "", fmt.Errorf("unsupported wildcard; use *.example.com")
	case strings.HasPrefix(rest, "."):
		wildcard = true
		rest = rest[1:]
	}
	rest = strings.TrimSuffix(rest, ".")
	if rest == "" {
		return "", false, "", fmt.Errorf("domain is required")
	}
	if strings.HasPrefix(rest, ".") || strings.HasSuffix(rest, ".") {
		return "", false, "", fmt.Errorf("invalid domain")
	}
	if strings.Contains(rest, "*") {
		return "", false, "", fmt.Errorf("unsupported wildcard; use *.example.com")
	}
	if strings.ContainsAny(rest, " \t\r\n/\\:@?#%") {
		return "", false, "", fmt.Errorf("invalid domain")
	}
	if net.ParseIP(rest) != nil || strings.Trim(rest, "0123456789.") == "" {
		return "", false, "", fmt.Errorf("pattern must be a domain name, not an IP address")
	}
	domain, err := normalizeDomain(rest)
	if err != nil {
		return "", false, "", fmt.Errorf("invalid domain: %w", err)
	}
	if strings.Trim(domain, "0123456789.") == "" {
		return "", false, "", fmt.Errorf("pattern must be a domain name, not an IP address")
	}
	if wildcard {
		return domain, true, "*." + domain, nil
	}
	return domain, false, domain, nil
}

func normalizeRewriteTargets(values []string) ([]string, []netip.Addr, error) {
	if len(values) == 0 {
		return nil, nil, fmt.Errorf("at least one target IP address is required")
	}
	byIP := make(map[string]netip.Addr, len(values))
	for _, value := range values {
		text := strings.TrimSpace(value)
		if text == "" {
			return nil, nil, fmt.Errorf("target IP address is required")
		}
		addr, err := netip.ParseAddr(text)
		if err != nil {
			return nil, nil, fmt.Errorf("invalid target IPv4 or IPv6 address %q", text)
		}
		addr = addr.Unmap()
		if addr.Zone() != "" || addr.IsUnspecified() || addr.IsMulticast() || addr.IsLinkLocalUnicast() {
			return nil, nil, fmt.Errorf("target IP %q must be a usable unicast address", text)
		}
		byIP[addr.String()] = addr
	}
	if len(byIP) == 0 {
		return nil, nil, fmt.Errorf("at least one target IP address is required")
	}
	targets := make([]string, 0, len(byIP))
	for value := range byIP {
		targets = append(targets, value)
	}
	sort.Strings(targets)
	addresses := make([]netip.Addr, 0, len(targets))
	for _, target := range targets {
		addresses = append(addresses, byIP[target])
	}
	return targets, addresses, nil
}

// compileRewriteMatcher combines explicit rewrite rules with legacy exact
// Hosts entries. Legacy Hosts remain valid as exact enabled rules; when an
// explicit rule already owns the same exact pattern it is authoritative,
// while enabled rules merge duplicate targets consistently.
func compileRewriteMatcher(rules []RewriteRule, legacyHosts map[string][]parsedHostMapping) ([]compiledRewriteRule, error) {
	_, compiled, err := normalizeRewriteRules(rules)
	if err != nil {
		return nil, err
	}
	indexByPattern := make(map[string]int, len(compiled))
	for index := range compiled {
		indexByPattern[compiled[index].Pattern] = index
	}
	domains := make([]string, 0, len(legacyHosts))
	for domain, entries := range legacyHosts {
		if len(entries) > 0 {
			domains = append(domains, domain)
		}
	}
	sort.Strings(domains)
	for _, domain := range domains {
		entries := legacyHosts[domain]
		targets := make([]string, 0, len(entries))
		for _, entry := range entries {
			targets = append(targets, entry.addr.String())
		}
		targets, addresses, err := normalizeRewriteTargets(targets)
		if err != nil {
			return nil, fmt.Errorf("legacy hosts (%s): %w", domain, err)
		}
		if existing, found := indexByPattern[domain]; found {
			if !compiled[existing].Enabled {
				continue
			}
			mergedTargets := append(append([]string(nil), compiled[existing].Targets...), targets...)
			mergedTargets, mergedAddresses, err := normalizeRewriteTargets(mergedTargets)
			if err != nil {
				return nil, err
			}
			compiled[existing].Targets = mergedTargets
			compiled[existing].Addresses = mergedAddresses
			continue
		}
		indexByPattern[domain] = len(compiled)
		compiled = append(compiled, compiledRewriteRule{
			Pattern:   domain,
			Base:      domain,
			Wildcard:  false,
			Labels:    strings.Count(domain, ".") + 1,
			Enabled:   true,
			Targets:   targets,
			Addresses: addresses,
		})
	}
	// Exact rules win over wildcards; among wildcards a longer suffix wins.
	// Equal-length wildcards keep add order.
	sort.SliceStable(compiled, func(i, j int) bool {
		if compiled[i].Wildcard != compiled[j].Wildcard {
			return !compiled[i].Wildcard
		}
		if compiled[i].Wildcard && compiled[i].Labels != compiled[j].Labels {
			return compiled[i].Labels > compiled[j].Labels
		}
		return false
	})
	return compiled, nil
}

func (r *Resolver) matchRewrite(domain string) *compiledRewriteRule {
	return r.snapshot().matchRewrite(domain)
}

func (state resolverState) matchRewrite(domain string) *compiledRewriteRule {
	for index := range state.rewrites {
		rule := &state.rewrites[index]
		if !rule.Enabled {
			continue
		}
		if rule.Wildcard {
			if strings.HasSuffix(domain, "."+rule.Base) {
				return rule
			}
			continue
		}
		if domain == rule.Base {
			return rule
		}
	}
	return nil
}

// rewriteResult returns the matched rule's targets for the requested family.
// A matching rule with no target in that family still succeeds with an empty
// answer (NODATA) and never falls through to cache/upstream.
func rewriteResult(domain string, recordType RecordType, rule *compiledRewriteRule) Result {
	result := Result{
		Domain:         domain,
		RecordType:     recordType,
		Transport:      "hosts",
		Server:         "hosts",
		RewriteRule:    rule.Pattern,
		RewriteMode:    RewriteModeExact,
		RewriteTargets: append([]string(nil), rule.Targets...),
	}
	if recordType != RecordA && recordType != RecordAAAA {
		// Address rewrites cannot synthesize non-address records; a matched
		// rule remains authoritative and returns NODATA for other types.
		if rule.Wildcard {
			result.RewriteMode = RewriteModeWildcard
		}
		return result
	}
	want6 := recordType == RecordAAAA
	addresses := make([]string, 0, len(rule.Addresses))
	for _, address := range rule.Addresses {
		if address.Is6() != want6 {
			continue
		}
		addresses = append(addresses, address.String())
	}
	sort.Strings(addresses)
	if rule.Wildcard {
		result.RewriteMode = RewriteModeWildcard
	}
	if len(addresses) > 0 {
		result.Address = addresses[0]
		result.Addresses = addresses
	}
	return result
}
