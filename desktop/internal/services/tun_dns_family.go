package services

import "strings"

const (
	tunDNSQueryA    = "A"
	tunDNSQueryAAAA = "AAAA"
)

// dnsDomainRuleFamilyBlocks reports whether a strict address-family rule
// refuses the given query family. Preference rules never block a family.
func dnsDomainRuleFamilyBlocks(family, queryType string) bool {
	switch family {
	case DNSAddressFamilyIPv4:
		return queryType == tunDNSQueryAAAA
	case DNSAddressFamilyIPv6:
		return queryType == tunDNSQueryA
	default:
		return false
	}
}

func dnsDomainRuleFamilyPermits(family, queryType string) bool {
	if queryType != tunDNSQueryA && queryType != tunDNSQueryAAAA {
		return true
	}
	return !dnsDomainRuleFamilyBlocks(family, queryType)
}

func dnsDomainRuleMatchFields(rule normalizedDNSDomainRule) map[string]any {
	fields := map[string]any{}
	if rule.SuffixOnly {
		fields["domain_suffix"] = []string{"." + rule.Base}
		return fields
	}
	fields["domain"] = []string{rule.Base}
	fields["domain_suffix"] = []string{"." + rule.Base}
	return fields
}

// dnsDomainRulePatternMatchesBase reports whether rule can match a domain at
// or below base. Compiled rules are ordered most-specific first, so an earlier
// permitting rule is always within the later strict rule's match set when this
// returns true.
func dnsDomainRulePatternMatchesBase(rule normalizedDNSDomainRule, base string) bool {
	return base == rule.Base || strings.HasSuffix(base, "."+rule.Base)
}

// buildTUNDomainBlockRules emits first-match DNS blocks for strict family
// rules while preserving resolver precedence: a more-specific permitting rule
// is excluded from every broader strict block so sing-box cannot refuse a
// query the resolver would allow. With the engine listener the refused query
// is forwarded to dns-local so the resolver records the matched rule and
// blocked answer; without it sing-box answers an empty NOERROR directly.
func buildTUNDomainBlockRules(rules []normalizedDNSDomainRule, useEngineDNSListener bool) []any {
	var result []any
	for index, rule := range rules {
		if rule.AddressFamily != DNSAddressFamilyIPv4 && rule.AddressFamily != DNSAddressFamilyIPv6 {
			continue
		}
		blockedType := tunDNSQueryAAAA
		if rule.AddressFamily == DNSAddressFamilyIPv6 {
			blockedType = tunDNSQueryA
		}
		fields := dnsDomainRuleMatchFields(rule)
		fields["query_type"] = []string{blockedType}
		var exclusions []any
		seen := map[string]bool{}
		for earlier := 0; earlier < index; earlier++ {
			candidate := rules[earlier]
			if !dnsDomainRuleFamilyPermits(candidate.AddressFamily, blockedType) {
				continue
			}
			if !dnsDomainRulePatternMatchesBase(rule, candidate.Base) || seen[candidate.Domain] {
				continue
			}
			seen[candidate.Domain] = true
			exclusions = append(exclusions, dnsDomainRuleMatchFields(candidate))
		}
		var entry map[string]any
		if len(exclusions) == 0 {
			entry = fields
		} else {
			entry = map[string]any{
				"type": "logical",
				"mode": "and",
				"rules": []any{
					fields,
					map[string]any{
						"type":   "logical",
						"mode":   "or",
						"invert": true,
						"rules":  exclusions,
					},
				},
			}
		}
		if useEngineDNSListener {
			entry["server"] = "dns-local"
		} else {
			entry["action"] = "predefined"
			entry["rcode"] = "NOERROR"
		}
		result = append(result, entry)
	}
	return result
}

// buildTUNDomainResolveRules maps per-domain family policies onto FakeIP route
// resolve strategies. Only FakeIP consumes resolved destinations; Redir-Host
// already carries real addresses. Preference strategies fall back to the
// available adapter family instead of requesting an unusable address family.
func buildTUNDomainResolveRules(
	rules []normalizedDNSDomainRule,
	omitServer bool,
	ipv6Available bool,
	ipv4Unavailable bool,
) []any {
	var result []any
	for _, rule := range rules {
		if rule.AddressFamily == DNSAddressFamilyAuto {
			continue
		}
		entry := dnsDomainRuleMatchFields(rule)
		entry["action"] = "resolve"
		entry["strategy"] = tunDomainResolveStrategy(rule.AddressFamily, ipv6Available, ipv4Unavailable)
		if !omitServer {
			entry["server"] = "dns-local"
		}
		result = append(result, entry)
	}
	return result
}

func tunDomainResolveStrategy(family string, ipv6Available, ipv4Unavailable bool) string {
	switch family {
	case DNSAddressFamilyIPv4:
		return "ipv4_only"
	case DNSAddressFamilyIPv6:
		return "ipv6_only"
	case DNSAddressFamilyPreferIPv4:
		if ipv4Unavailable {
			return "ipv6_only"
		}
		return "prefer_ipv4"
	case DNSAddressFamilyPreferIPv6:
		if !ipv6Available {
			return "ipv4_only"
		}
		return "prefer_ipv6"
	default:
		if ipv6Available && ipv4Unavailable {
			return "prefer_ipv6"
		}
		return "prefer_ipv4"
	}
}
