package services

// buildTUNDNSRewriteRules emits first-match sing-box DNS rules that forward
// rewritten names to the engine DNS listener. Pattern semantics and priority
// mirror engine/internal/dns/rewrites.go: exact patterns match only the exact
// domain, wildcard patterns match subdomains at any depth but not the apex,
// exact rules come before wildcard rules, and longer wildcard suffixes come
// first. Disabled rules are omitted.
//
// Both A and AAAA queries are routed so the engine resolver can apply strict
// address-family policy and return authoritative NODATA when the allowed family
// has no rewrite target, rather than falling through to the FakeIP catch-all.
func buildTUNDNSRewriteRules(rules []DNSRewriteRule) ([]any, error) {
	normalized, err := normalizeDNSRewrites(rules)
	if err != nil {
		return nil, err
	}
	ordered := sortDNSRewriteRulesForMatch(normalized)
	result := make([]any, 0, len(ordered))
	for _, rule := range ordered {
		base, wildcard, _, patternErr := normalizeDNSRewritePattern(rule.Pattern)
		if patternErr != nil {
			return nil, patternErr
		}
		entry := map[string]any{"server": "dns-local"}
		if wildcard {
			entry["domain_suffix"] = []string{"." + base}
		} else {
			entry["domain"] = []string{base}
		}
		result = append(result, entry)
	}
	return result, nil
}
