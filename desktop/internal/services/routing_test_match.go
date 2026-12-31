package services

import (
	"errors"
	"fmt"
	"net"
	"os"
	"regexp"
	"strings"

	"golang.org/x/net/idna"
)

// RoutingTestMatchInput is the connection context a user wants to evaluate
// against the saved routing configuration. Every field is optional, but at
// least one of Domain, IP or ProcessName must be present. Port is accepted for
// completeness even though current routing rules have no port dimension.
type RoutingTestMatchInput struct {
	Domain      string `json:"domain,omitempty"`
	IP          string `json:"ip,omitempty"`
	ProcessName string `json:"process_name,omitempty"`
	Port        *int   `json:"port,omitempty"`
}

// RoutingTestRuleSetIssue explains why one configured rule set could not take
// part in a test match. Reason is a stable code localized by the UI:
// disabled, not_downloaded, unreadable or invalid_payload.
type RoutingTestRuleSetIssue struct {
	ID     string `json:"id"`
	Name   string `json:"name"`
	Reason string `json:"reason"`
}

// RoutingTestMatchResult reports the first effective routing decision for a
// test connection using the same rule order, rule-set precedence and manual
// carve-outs as the generated TUN configuration. It is read-only and works
// whether or not the engine is running.
type RoutingTestMatchResult struct {
	Matched             bool                      `json:"matched"`
	MatchedBy           string                    `json:"matched_by"`
	Outbound            string                    `json:"outbound"`
	DefaultOutbound     string                    `json:"default_outbound"`
	MatchOrder          []string                  `json:"match_order"`
	RuleIndex           int                       `json:"rule_index,omitempty"`
	Rule                *RoutingRule              `json:"rule,omitempty"`
	RuleSetID           string                    `json:"rule_set_id,omitempty"`
	RuleSetName         string                    `json:"rule_set_name,omitempty"`
	RuleSetEntryKind    string                    `json:"rule_set_entry_kind,omitempty"`
	RuleSetEntryValue   string                    `json:"rule_set_entry_value,omitempty"`
	ReasonCode          string                    `json:"reason_code"`
	Reason              string                    `json:"reason"`
	PortIgnored         bool                      `json:"port_ignored,omitempty"`
	UnavailableRuleSets []RoutingTestRuleSetIssue `json:"unavailable_rule_sets"`
}

// RoutingTestMatchInputError marks validation failures in the test input so
// the RPC layer can report invalid_params instead of a service failure.
type RoutingTestMatchInputError struct {
	Message string
}

func (e *RoutingTestMatchInputError) Error() string { return e.Message }

func newRoutingTestInputError(message string) error {
	return &RoutingTestMatchInputError{Message: message}
}

type normalizedRoutingTestInput struct {
	domain      string
	ip          net.IP
	processName string
	port        *int
}

type liveRuleSet struct {
	set     RuleSet
	entries []map[string]any
}

// preparedRoutingMatch is the immutable routing decision table built once from
// saved settings and rule-set payloads. Traffic statistics reuse it so live
// attribution follows exactly the same rule order, carve-outs and rule-set
// precedence as the routing match tester without re-reading files per
// connection.
type preparedRoutingMatch struct {
	defaultOutbound string
	matchOrder      []string
	candidates      []routingCandidate
	liveSets        []liveRuleSet
	issues          []RoutingTestRuleSetIssue
}

// TestMatch evaluates saved routing rules and rule-set payloads without
// starting the engine or touching any network state.
func (s *RoutingRuleService) TestMatch(input RoutingTestMatchInput) (RoutingTestMatchResult, error) {
	if s == nil || s.settings == nil {
		return RoutingTestMatchResult{}, errors.New("分流规则服务不可用")
	}
	return evaluateRoutingMatchIn(s.settings.Get(), ruleSetDirectory(), input)
}

func prepareRoutingMatchInputs(settings AppSettings, strict bool) ([]string, []RoutingRule, string, error) {
	order := routingMatchOrder(settings)
	sourceRules := settings.RoutingRules
	if validMatchOrder(settings.RoutingMatchOrder) {
		sourceRules = rulesWithMatchOrder(sourceRules, order)
	}
	var rules []RoutingRule
	var err error
	if strict {
		rules, err = normalizeRulesStrict(sourceRules)
	} else {
		rules, err = normalizeRules(sourceRules)
	}
	if err != nil {
		return nil, nil, "", err
	}
	defaultOutbound, err := normalizeDefaultOutbound(settings.DefaultOutbound)
	if err != nil {
		return nil, nil, "", err
	}
	return order, rules, defaultOutbound, nil
}

func newPreparedRoutingMatch(
	order []string,
	rules []RoutingRule,
	defaultOutbound string,
	liveSets []liveRuleSet,
	issues []RoutingTestRuleSetIssue,
) preparedRoutingMatch {
	candidates := manualRoutingCandidates(rules)
	sortCandidates(candidates)
	if issues == nil {
		issues = []RoutingTestRuleSetIssue{}
	}
	if order == nil {
		order = []string{MatchProcess, MatchDomain, MatchIP}
	}
	return preparedRoutingMatch{
		defaultOutbound: defaultOutbound,
		matchOrder:      order,
		candidates:      candidates,
		liveSets:        liveSets,
		issues:          issues,
	}
}

func prepareRoutingMatch(settings AppSettings, directory string, strict bool) (preparedRoutingMatch, error) {
	order, rules, defaultOutbound, err := prepareRoutingMatchInputs(settings, strict)
	if err != nil {
		return preparedRoutingMatch{}, err
	}
	liveSets, issues, err := loadRoutingTestRuleSets(directory, settings.RuleSets)
	if err != nil {
		return preparedRoutingMatch{}, err
	}
	return newPreparedRoutingMatch(order, rules, defaultOutbound, liveSets, issues), nil
}

func evaluateRoutingMatchIn(settings AppSettings, directory string, input RoutingTestMatchInput) (RoutingTestMatchResult, error) {
	normalized, err := normalizeRoutingTestInput(input)
	if err != nil {
		return RoutingTestMatchResult{}, err
	}
	prepared, err := prepareRoutingMatch(settings, directory, true)
	if err != nil {
		return RoutingTestMatchResult{}, err
	}
	return prepared.match(normalized), nil
}

func (p preparedRoutingMatch) match(normalized normalizedRoutingTestInput) RoutingTestMatchResult {
	result := RoutingTestMatchResult{
		DefaultOutbound:     p.defaultOutbound,
		MatchOrder:          append([]string(nil), p.matchOrder...),
		Outbound:            p.defaultOutbound,
		MatchedBy:           "default",
		ReasonCode:          "default",
		PortIgnored:         normalized.port != nil,
		UnavailableRuleSets: append([]RoutingTestRuleSetIssue{}, p.issues...),
	}

	for index, set := range p.liveSets {
		entryKind, entryValue, matched := matchRuleSetEntries(set.entries, normalized)
		if !matched {
			continue
		}
		if ruleSetBlockedByHigherSet(p.liveSets[:index], set, normalized) {
			continue
		}
		if _, ok := manualCarveOutForRuleSet(p.candidates, set, normalized); ok {
			continue
		}
		result.Matched = true
		result.MatchedBy = "rule_set"
		result.Outbound = set.set.Outbound
		result.RuleSetID = set.set.ID
		result.RuleSetName = set.set.Name
		result.RuleSetEntryKind = entryKind
		result.RuleSetEntryValue = entryValue
		result.ReasonCode = "rule_set"
		result.Reason = fmt.Sprintf("rule set %q matched %s %q", set.set.Name, entryKind, entryValue)
		return result
	}

	for index, candidate := range p.candidates {
		if candidate.Disabled || !candidateMatchesTestInput(candidate, normalized) {
			continue
		}
		if candidateBlockedByEarlier(p.candidates[:index], candidate, normalized) {
			continue
		}
		rule := candidate.rule
		result.Matched = true
		result.MatchedBy = "rule"
		result.Outbound = candidate.Outbound
		result.RuleIndex = index + 1
		result.Rule = &rule
		result.ReasonCode = "manual_rule"
		result.Reason = fmt.Sprintf("manual rule #%d matched %s %q", index+1, candidate.MatchType, candidate.Value)
		return result
	}

	result.Reason = fmt.Sprintf("no routing rule or rule set matched; using default outbound %q", p.defaultOutbound)
	return result
}

func normalizeRoutingTestInput(input RoutingTestMatchInput) (normalizedRoutingTestInput, error) {
	var result normalizedRoutingTestInput
	result.processName = strings.TrimSpace(input.ProcessName)
	rawDomain := strings.TrimSpace(input.Domain)
	rawIP := strings.TrimSpace(input.IP)
	if rawDomain == "" && rawIP == "" && result.processName == "" {
		return result, newRoutingTestInputError("请至少填写域名、IP 或进程名之一")
	}
	if rawDomain != "" {
		domain, err := normalizeRoutingTestDomain(rawDomain)
		if err != nil {
			return result, err
		}
		result.domain = domain
	}
	if rawIP != "" {
		ip := net.ParseIP(rawIP)
		if ip == nil {
			return result, newRoutingTestInputError("请输入有效的单个 IP 地址")
		}
		result.ip = ip
	}
	if result.processName != "" {
		if len(result.processName) > 260 || strings.ContainsAny(result.processName, "/\\:\x00") ||
			strings.IndexFunc(result.processName, func(r rune) bool { return r < 0x20 || r == 0x7f }) >= 0 {
			return result, newRoutingTestInputError("进程名不能包含路径、冒号或控制字符")
		}
	}
	if input.Port != nil {
		if *input.Port < 1 || *input.Port > 65535 {
			return result, newRoutingTestInputError("端口必须是 1–65535 的整数")
		}
		result.port = input.Port
	}
	return result, nil
}

func normalizeRoutingTestDomain(raw string) (string, error) {
	value := strings.ToLower(strings.TrimSpace(raw))
	value = strings.TrimSuffix(value, ".")
	if value == "" || len(value) > 253 || strings.ContainsAny(value, "/\\:\x00?#@ *") || net.ParseIP(value) != nil {
		return "", newRoutingTestInputError("请输入有效域名，不要包含协议、端口、路径或通配符")
	}
	ascii, err := idna.Lookup.ToASCII(value)
	if err != nil || len(ascii) > 253 {
		return "", newRoutingTestInputError("域名格式无效")
	}
	for _, label := range strings.Split(ascii, ".") {
		if label == "" || len(label) > 63 || strings.HasPrefix(label, "-") || strings.HasSuffix(label, "-") {
			return "", newRoutingTestInputError("域名标签格式无效")
		}
	}
	return strings.ToLower(ascii), nil
}

func candidateMatchesTestInput(candidate routingCandidate, input normalizedRoutingTestInput) bool {
	switch candidate.MatchType {
	case MatchProcess:
		return input.processName != "" && strings.EqualFold(input.processName, candidate.Value)
	case MatchDomain:
		if input.domain == "" {
			return false
		}
		value := strings.TrimPrefix(strings.ToLower(candidate.Value), ".")
		return input.domain == value || strings.HasSuffix(input.domain, "."+value)
	case MatchIP:
		if input.ip == nil {
			return false
		}
		_, network, err := net.ParseCIDR(candidate.Value)
		return err == nil && network.Contains(input.ip)
	default:
		return false
	}
}

// candidateBlockedByEarlier mirrors buildSingBoxSourceRules: a candidate only
// emits an exclusion for an earlier candidate of a different outbound when it
// overlaps the same field, or when a different field has strictly higher
// priority. The exclusion only fires when the earlier rule itself matches the
// tested connection, so iterating in sortCandidates order yields the same first
// match as the generated route rules.
func candidateBlockedByEarlier(earlier []routingCandidate, candidate routingCandidate, input normalizedRoutingTestInput) bool {
	return candidateBlockerIndex(earlier, candidate, input) >= 0
}

func candidateBlockerIndex(earlier []routingCandidate, candidate routingCandidate, input normalizedRoutingTestInput) int {
	for index, other := range earlier {
		if other.Disabled || other.Outbound == candidate.Outbound {
			continue
		}
		if !candidateMatchesTestInput(other, input) {
			continue
		}
		if (other.MatchType != candidate.MatchType && other.Priority > candidate.Priority) ||
			routingRulesCanOverlap(other.rule, candidate.rule) {
			return index
		}
	}
	return -1
}

func loadRoutingTestRuleSets(directory string, sets []RuleSet) ([]liveRuleSet, []RoutingTestRuleSetIssue, error) {
	issues := make([]RoutingTestRuleSetIssue, 0)
	live := make([]liveRuleSet, 0, len(sets))
	for _, set := range sets {
		if set.Disabled {
			issues = append(issues, RoutingTestRuleSetIssue{ID: set.ID, Name: set.Name, Reason: "disabled"})
			continue
		}
		path := externalRuleSetSourcePathIn(directory, set)
		data, err := os.ReadFile(path)
		if err != nil {
			reason := "unreadable"
			if errors.Is(err, os.ErrNotExist) {
				reason = "not_downloaded"
			}
			issues = append(issues, RoutingTestRuleSetIssue{ID: set.ID, Name: set.Name, Reason: reason})
			continue
		}
		entries, err := decodeExternalRuleSetPayload(data)
		if err != nil {
			issues = append(issues, RoutingTestRuleSetIssue{ID: set.ID, Name: set.Name, Reason: "invalid_payload"})
			continue
		}
		live = append(live, liveRuleSet{set: set, entries: entries})
	}
	ordered := make([]RuleSet, len(live))
	for index := range live {
		ordered[index] = live[index].set
	}
	sorted := sortedExternalRuleSets(ordered)
	byID := make(map[string]liveRuleSet, len(live))
	for _, item := range live {
		byID[item.set.ID] = item
	}
	result := make([]liveRuleSet, 0, len(sorted))
	for _, set := range sorted {
		result = append(result, byID[set.ID])
	}
	return result, issues, nil
}

func matchRuleSetEntries(entries []map[string]any, input normalizedRoutingTestInput) (string, string, bool) {
	for _, entry := range entries {
		kind, value, ok := matchRuleSetEntry(entry, input)
		if ok {
			return kind, value, true
		}
	}
	return "", "", false
}

// matchRuleSetEntry evaluates one flat sing-box headless rule. Fields inside a
// rule are AND-ed and values inside one field are OR-ed, matching sing-box.
func matchRuleSetEntry(entry map[string]any, input normalizedRoutingTestInput) (string, string, bool) {
	if len(entry) == 0 {
		return "", "", false
	}
	matchedKind, matchedValue := "", ""
	for _, kind := range externalRuleSetKinds {
		raw, exists := entry[kind]
		if !exists {
			continue
		}
		values := ruleSetEntryValues(raw)
		matched := false
		for _, value := range values {
			if externalRuleSetValueMatches(kind, value, input) {
				matched = true
				if matchedKind == "" {
					matchedKind, matchedValue = kind, value
				}
				break
			}
		}
		if !matched {
			return "", "", false
		}
	}
	if matchedKind == "" {
		return "", "", false
	}
	return matchedKind, matchedValue, true
}

func ruleSetEntryValues(raw any) []string {
	switch values := raw.(type) {
	case []string:
		return values
	case []any:
		result := make([]string, 0, len(values))
		for _, item := range values {
			if text, ok := item.(string); ok {
				result = append(result, strings.TrimSpace(text))
			}
		}
		return result
	case string:
		return []string{strings.TrimSpace(values)}
	default:
		return nil
	}
}

func externalRuleSetValueMatches(kind, value string, input normalizedRoutingTestInput) bool {
	value = strings.ToLower(strings.TrimSpace(value))
	if value == "" {
		return false
	}
	switch kind {
	case "domain":
		if input.domain == "" {
			return false
		}
		return input.domain == strings.TrimSuffix(value, ".")
	case "domain_suffix":
		if input.domain == "" {
			return false
		}
		if strings.HasPrefix(value, ".") {
			return strings.HasSuffix(input.domain, value)
		}
		return input.domain == value || strings.HasSuffix(input.domain, "."+value)
	case "domain_keyword":
		return input.domain != "" && strings.Contains(input.domain, value)
	case "domain_regex":
		if input.domain == "" {
			return false
		}
		pattern, err := regexp.Compile(value)
		return err == nil && pattern.MatchString(input.domain)
	case "ip_cidr":
		if input.ip == nil {
			return false
		}
		if ip := net.ParseIP(value); ip != nil {
			return ip.Equal(input.ip)
		}
		_, network, err := net.ParseCIDR(value)
		return err == nil && network.Contains(input.ip)
	default:
		return false
	}
}

func ruleSetBlockedByHigherSet(higher []liveRuleSet, set liveRuleSet, input normalizedRoutingTestInput) bool {
	return ruleSetBlockerIndex(higher, set, input) >= 0
}

func ruleSetBlockerIndex(higher []liveRuleSet, set liveRuleSet, input normalizedRoutingTestInput) int {
	for index, other := range higher {
		if other.set.Outbound == set.set.Outbound {
			continue
		}
		if _, _, matched := matchRuleSetEntries(other.entries, input); matched {
			return index
		}
	}
	return -1
}

// manualCarveOutForRuleSet mirrors composeExternalRuleSetFile: a manual rule of
// a different outbound outranks a subscribed list when its priority is greater
// or equal for process/domain rules, and strictly greater for IP rules.
func manualCarveOutForRuleSet(candidates []routingCandidate, set liveRuleSet, input normalizedRoutingTestInput) (routingCandidate, bool) {
	if index := manualCarveOutIndexForRuleSet(candidates, set, input); index >= 0 {
		return candidates[index], true
	}
	return routingCandidate{}, false
}

func manualCarveOutIndexForRuleSet(candidates []routingCandidate, set liveRuleSet, input normalizedRoutingTestInput) int {
	for index, candidate := range candidates {
		if candidate.Disabled || candidate.Outbound == set.set.Outbound {
			continue
		}
		ranksAhead := candidate.Priority >= set.set.Priority
		if candidate.MatchType == MatchIP {
			ranksAhead = candidate.Priority > set.set.Priority
		}
		if !ranksAhead {
			continue
		}
		if candidateMatchesTestInput(candidate, input) {
			return index
		}
	}
	return -1
}
