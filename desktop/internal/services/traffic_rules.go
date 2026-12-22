package services

import (
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"net"
	"os"
	"path"
	"strings"
	"time"
)

const (
	TrafficRuleKindManual  = "manual_rule"
	TrafficRuleKindRuleSet = "rule_set"
	TrafficRuleKindDefault = "default"

	TrafficRuleStatusEnabled     = "enabled"
	TrafficRuleStatusDisabled    = "disabled"
	TrafficRuleStatusUnavailable = "unavailable"
)

// TrafficRuleMetrics is one rule's cumulative hit and traffic counters.
type TrafficRuleMetrics struct {
	Hits          int64 `json:"hits"`
	UploadBytes   int64 `json:"upload_bytes"`
	DownloadBytes int64 `json:"download_bytes"`
	TotalBytes    int64 `json:"total_bytes"`
}

// TrafficRuleAttribution identifies the saved routing rule, rule-set entry or
// default outbound that handled one connection. MatchedBy uses the same
// "rule" / "rule_set" / "default" vocabulary as the routing match tester.
type TrafficRuleAttribution struct {
	MatchedBy         string `json:"matched_by"`
	RuleKey           string `json:"rule_key"`
	RuleIndex         int    `json:"rule_index,omitempty"`
	MatchType         string `json:"match_type,omitempty"`
	Value             string `json:"value,omitempty"`
	Description       string `json:"description,omitempty"`
	RuleSetID         string `json:"rule_set_id,omitempty"`
	RuleSetName       string `json:"rule_set_name,omitempty"`
	RuleSetEntryKind  string `json:"rule_set_entry_kind,omitempty"`
	RuleSetEntryValue string `json:"rule_set_entry_value,omitempty"`
	Outbound          string `json:"outbound,omitempty"`
}

// TrafficRuleStat is one configured rule, configured rule set (including
// disabled and unavailable lists) or the default outbound with its cumulative
// session/today hit count and traffic.
type TrafficRuleStat struct {
	Key          string             `json:"key"`
	Kind         string             `json:"kind"`
	RuleIndex    int                `json:"rule_index,omitempty"`
	MatchType    string             `json:"match_type,omitempty"`
	Value        string             `json:"value,omitempty"`
	Description  string             `json:"description,omitempty"`
	Outbound     string             `json:"outbound"`
	RuleSetID    string             `json:"rule_set_id,omitempty"`
	RuleSetName  string             `json:"rule_set_name,omitempty"`
	Disabled     bool               `json:"disabled,omitempty"`
	Status       string             `json:"status"`
	StatusReason string             `json:"status_reason,omitempty"`
	Session      TrafficRuleMetrics `json:"session"`
	Today        TrafficRuleMetrics `json:"today"`
}

type trafficRuleTotals struct {
	hits     int64
	upload   int64
	download int64
}

type trafficRuleAccount struct {
	Key        string
	MaxUp      int64
	MaxDown    int64
	Day        string
	DayUp      int64
	DayDown    int64
	DayCounted bool
}

type trafficRuleObservation struct {
	ID   uint64
	Key  string
	Up   int64
	Down int64
}

// trafficRuleCatalog is the immutable per-settings snapshot shared by active
// connection attribution and the Statistics rule-hit table. It reuses the
// routing match tester's prepared evaluator so hit attribution follows the
// exact rule order, rule-set precedence and manual carve-outs.
type trafficRuleCatalog struct {
	mode               string
	defaultOutbound    string
	defaultAttribution TrafficRuleAttribution
	prepared           *preparedRoutingMatch
	candidates         []routingCandidate
	entries            []TrafficRuleStat
	entriesByKey       map[string]TrafficRuleStat
	ruleSetByTag       map[string]TrafficRuleStat
	ruleSetByID        map[string]TrafficRuleStat
	ruleSetByName      map[string]TrafficRuleStat
	validKeys          map[string]struct{}
}

type trafficRuleSourceSignature struct {
	Path    string
	Exists  bool
	Size    int64
	ModTime int64
	Err     bool
}

type trafficRuleCatalogSignatureInput struct {
	Mode              string
	DefaultOutbound   string
	RoutingRules      []RoutingRule
	RoutingMatchOrder []string
	RuleSets          []RuleSet
	Sources           []trafficRuleSourceSignature
}

func trafficManualRuleKey(matchType, value string) string {
	return "manual:" + matchType + ":" + strings.ToLower(strings.TrimSpace(value))
}

func trafficRuleSetKey(id string) string {
	return "rule_set:" + id
}

func defaultTrafficRuleAttribution(defaultOutbound string) TrafficRuleAttribution {
	if strings.TrimSpace(defaultOutbound) == "" {
		defaultOutbound = "aggregation"
	}
	return TrafficRuleAttribution{
		MatchedBy: "default",
		RuleKey:   "default",
		Outbound:  defaultOutbound,
	}
}

func normalizedTrafficDefaultOutbound(value string) string {
	outbound, err := normalizeDefaultOutbound(value)
	if err != nil || outbound == "" {
		return "aggregation"
	}
	return outbound
}

func trafficRuleCatalogSignature(settings AppSettings, directory string) string {
	input := trafficRuleCatalogSignatureInput{
		Mode:              settings.Mode,
		DefaultOutbound:   settings.DefaultOutbound,
		RoutingRules:      settings.RoutingRules,
		RoutingMatchOrder: settings.RoutingMatchOrder,
		RuleSets:          settings.RuleSets,
		Sources:           make([]trafficRuleSourceSignature, 0, len(settings.RuleSets)),
	}
	for _, set := range settings.RuleSets {
		path := externalRuleSetSourcePathIn(directory, set)
		signature := trafficRuleSourceSignature{Path: path}
		if info, err := os.Stat(path); err == nil {
			signature.Exists = true
			signature.Size = info.Size()
			signature.ModTime = info.ModTime().UnixNano()
		} else {
			signature.Err = true
		}
		input.Sources = append(input.Sources, signature)
	}
	data, err := json.Marshal(input)
	if err != nil {
		return ""
	}
	digest := sha256.Sum256(data)
	return hex.EncodeToString(digest[:])
}

func (s *EngineService) trafficRuleCatalog(settings AppSettings, directory string) *trafficRuleCatalog {
	signature := trafficRuleCatalogSignature(settings, directory)
	s.catalogMu.Lock()
	defer s.catalogMu.Unlock()
	if s.catalog != nil && s.catalogSignature == signature {
		return s.catalog
	}
	catalog := buildTrafficRuleCatalog(settings, directory)
	s.catalog = catalog
	s.catalogSignature = signature
	return catalog
}

func buildTrafficRuleCatalog(settings AppSettings, directory string) *trafficRuleCatalog {
	catalog := &trafficRuleCatalog{
		mode:          settings.Mode,
		entries:       []TrafficRuleStat{},
		entriesByKey:  make(map[string]TrafficRuleStat),
		ruleSetByTag:  make(map[string]TrafficRuleStat),
		ruleSetByID:   make(map[string]TrafficRuleStat),
		ruleSetByName: make(map[string]TrafficRuleStat),
		validKeys:     make(map[string]struct{}),
	}
	var candidates []routingCandidate
	var issues []RoutingTestRuleSetIssue
	strictPrepared, strictErr := prepareRoutingMatch(settings, directory, true)
	if strictErr == nil {
		catalog.prepared = &strictPrepared
		catalog.defaultOutbound = strictPrepared.defaultOutbound
		candidates = strictPrepared.candidates
		issues = strictPrepared.issues
	} else {
		catalog.defaultOutbound = normalizedTrafficDefaultOutbound(settings.DefaultOutbound)
		if _, rules, _, err := prepareRoutingMatchInputs(settings, false); err == nil {
			candidates = manualRoutingCandidates(rules)
			sortCandidates(candidates)
		}
		if _, loadedIssues, err := loadRoutingTestRuleSets(directory, settings.RuleSets); err == nil {
			issues = loadedIssues
		}
	}
	catalog.candidates = candidates
	issueByID := make(map[string]RoutingTestRuleSetIssue, len(issues))
	for _, issue := range issues {
		issueByID[issue.ID] = issue
	}

	for index, candidate := range candidates {
		key := trafficManualRuleKey(candidate.MatchType, candidate.Value)
		status := TrafficRuleStatusEnabled
		reason := ""
		if candidate.Disabled {
			status = TrafficRuleStatusDisabled
			reason = "disabled"
		}
		entry := TrafficRuleStat{
			Key:          key,
			Kind:         TrafficRuleKindManual,
			RuleIndex:    index + 1,
			MatchType:    candidate.MatchType,
			Value:        candidate.Value,
			Description:  fmt.Sprintf("#%d %s %s -> %s", index+1, candidate.MatchType, candidate.Value, candidate.Outbound),
			Outbound:     candidate.Outbound,
			Disabled:     candidate.Disabled,
			Status:       status,
			StatusReason: reason,
		}
		catalog.addEntry(entry)
	}

	for _, set := range settings.RuleSets {
		status := TrafficRuleStatusEnabled
		reason := ""
		switch {
		case set.Disabled:
			status = TrafficRuleStatusDisabled
			reason = "disabled"
		default:
			if issue, exists := issueByID[set.ID]; exists {
				status = TrafficRuleStatusUnavailable
				reason = issue.Reason
			}
		}
		name := strings.TrimSpace(set.Name)
		entry := TrafficRuleStat{
			Key:          trafficRuleSetKey(set.ID),
			Kind:         TrafficRuleKindRuleSet,
			Description:  name,
			Outbound:     set.Outbound,
			RuleSetID:    set.ID,
			RuleSetName:  name,
			Disabled:     set.Disabled,
			Status:       status,
			StatusReason: reason,
		}
		catalog.addEntry(entry)
		if status == TrafficRuleStatusEnabled {
			tag, _ := externalRuleSetBindingIn(directory, set)
			if strings.TrimSpace(tag) != "" {
				catalog.ruleSetByTag[strings.ToLower(tag)] = entry
			}
			if id := strings.ToLower(strings.TrimSpace(set.ID)); id != "" {
				catalog.ruleSetByID[id] = entry
			}
			if lowered := strings.ToLower(name); lowered != "" {
				catalog.ruleSetByName[lowered] = entry
			}
		}
	}

	catalog.defaultAttribution = defaultTrafficRuleAttribution(catalog.defaultOutbound)
	catalog.addEntry(TrafficRuleStat{
		Key:      "default",
		Kind:     TrafficRuleKindDefault,
		Outbound: catalog.defaultOutbound,
		Status:   TrafficRuleStatusEnabled,
	})
	return catalog
}

func (c *trafficRuleCatalog) addEntry(entry TrafficRuleStat) {
	c.entries = append(c.entries, entry)
	c.entriesByKey[entry.Key] = entry
	c.validKeys[entry.Key] = struct{}{}
}

func (c *trafficRuleCatalog) stats(
	session map[string]trafficRuleTotals,
	today map[string]trafficRuleTotals,
) []TrafficRuleStat {
	if c == nil {
		return []TrafficRuleStat{}
	}
	result := make([]TrafficRuleStat, 0, len(c.entries))
	for _, entry := range c.entries {
		stat := entry
		stat.Session = trafficRuleMetricsFor(session[entry.Key])
		stat.Today = trafficRuleMetricsFor(today[entry.Key])
		result = append(result, stat)
	}
	return result
}

func trafficRuleMetricsFor(totals trafficRuleTotals) TrafficRuleMetrics {
	return TrafficRuleMetrics{
		Hits:          totals.hits,
		UploadBytes:   totals.upload,
		DownloadBytes: totals.download,
		TotalBytes:    totals.upload + totals.download,
	}
}

func manualTrafficAttributionFromStat(base TrafficRuleStat) TrafficRuleAttribution {
	return TrafficRuleAttribution{
		MatchedBy:   "rule",
		RuleKey:     base.Key,
		RuleIndex:   base.RuleIndex,
		MatchType:   base.MatchType,
		Value:       base.Value,
		Description: base.Description,
		Outbound:    base.Outbound,
	}
}

func ruleSetTrafficAttributionFromStat(base TrafficRuleStat) TrafficRuleAttribution {
	return TrafficRuleAttribution{
		MatchedBy:   "rule_set",
		RuleKey:     base.Key,
		RuleSetID:   base.RuleSetID,
		RuleSetName: base.RuleSetName,
		Outbound:    base.Outbound,
	}
}

func (c *trafficRuleCatalog) attributionFromMatch(result RoutingTestMatchResult) TrafficRuleAttribution {
	switch result.MatchedBy {
	case "rule_set":
		key := trafficRuleSetKey(result.RuleSetID)
		base, exists := c.entriesByKey[key]
		if !exists {
			base = TrafficRuleStat{
				Key: key, Kind: TrafficRuleKindRuleSet,
				RuleSetID: result.RuleSetID, RuleSetName: result.RuleSetName,
				Outbound: result.Outbound,
			}
		}
		attribution := ruleSetTrafficAttributionFromStat(base)
		if attribution.RuleSetName == "" {
			attribution.RuleSetName = result.RuleSetName
		}
		if attribution.RuleSetID == "" {
			attribution.RuleSetID = result.RuleSetID
		}
		if attribution.Outbound == "" {
			attribution.Outbound = result.Outbound
		}
		attribution.RuleSetEntryKind = result.RuleSetEntryKind
		attribution.RuleSetEntryValue = result.RuleSetEntryValue
		return attribution
	case "rule":
		if result.Rule != nil {
			key := trafficManualRuleKey(result.Rule.MatchType, result.Rule.Value)
			if base, exists := c.entriesByKey[key]; exists {
				return manualTrafficAttributionFromStat(base)
			}
			return TrafficRuleAttribution{
				MatchedBy: "rule",
				RuleKey:   key,
				RuleIndex: result.RuleIndex,
				MatchType: result.Rule.MatchType,
				Value:     result.Rule.Value,
				Description: fmt.Sprintf(
					"#%d %s %s -> %s",
					result.RuleIndex, result.Rule.MatchType, result.Rule.Value, result.Rule.Outbound,
				),
				Outbound: result.Rule.Outbound,
			}
		}
		return c.defaultAttribution
	default:
		attribution := c.defaultAttribution
		if result.DefaultOutbound != "" {
			attribution.Outbound = result.DefaultOutbound
		}
		return attribution
	}
}

func trafficAttributionInput(view *ConnectionView) (normalizedRoutingTestInput, bool) {
	if view == nil {
		return normalizedRoutingTestInput{}, false
	}
	input := RoutingTestMatchInput{
		Domain:      strings.TrimSpace(view.Domain),
		ProcessName: strings.TrimSpace(view.Process),
	}
	if ip := normalizeConnectionHost(view.RemoteIP); ip != "" && net.ParseIP(ip) != nil {
		input.IP = ip
	}
	normalized, err := normalizeRoutingTestInput(input)
	if err != nil {
		return normalizedRoutingTestInput{}, false
	}
	return normalized, true
}

func (c *trafficRuleCatalog) attributionFromRouting(view *ConnectionView) (TrafficRuleAttribution, bool) {
	if c == nil || c.prepared == nil {
		return TrafficRuleAttribution{}, false
	}
	input, ok := trafficAttributionInput(view)
	if !ok {
		return TrafficRuleAttribution{}, false
	}
	result := c.prepared.match(input)
	if !result.Matched {
		return TrafficRuleAttribution{}, false
	}
	return c.attributionFromMatch(result), true
}

func (c *trafficRuleCatalog) findEnabledRuleSet(value string) (TrafficRuleStat, bool) {
	needle := strings.ToLower(strings.TrimSpace(value))
	if needle == "" {
		return TrafficRuleStat{}, false
	}
	if base, ok := c.ruleSetByTag[needle]; ok {
		return base, true
	}
	if base, ok := c.ruleSetByID[needle]; ok {
		return base, true
	}
	if base, ok := c.ruleSetByName[needle]; ok {
		return base, true
	}
	return TrafficRuleStat{}, false
}

func (c *trafficRuleCatalog) manualCandidateForClash(ruleLower, payload string) (int, bool) {
	if payload == "" {
		return 0, false
	}
	switch {
	case strings.Contains(ruleLower, "process"):
		name := strings.TrimSpace(payload)
		if strings.ContainsAny(name, `/\`) {
			name = path.Base(strings.ReplaceAll(name, `\`, "/"))
		}
		name = strings.ToLower(name)
		for index, candidate := range c.candidates {
			if candidate.Disabled || candidate.MatchType != MatchProcess {
				continue
			}
			if strings.ToLower(strings.TrimSpace(candidate.Value)) == name {
				return index, true
			}
		}
	case strings.Contains(ruleLower, "domain"):
		normalized, err := normalizeRoutingTestDomain(payload)
		if err != nil {
			normalized = strings.ToLower(strings.TrimSpace(payload))
			normalized = strings.TrimSuffix(normalized, ".")
			normalized = strings.TrimPrefix(strings.TrimPrefix(normalized, "*."), ".")
		}
		if normalized == "" {
			return 0, false
		}
		bestIndex := -1
		bestLength := -1
		for index, candidate := range c.candidates {
			if candidate.Disabled || candidate.MatchType != MatchDomain {
				continue
			}
			value := strings.ToLower(strings.TrimPrefix(candidate.Value, "."))
			if value == normalized || strings.HasSuffix(normalized, "."+value) {
				if len(value) > bestLength {
					bestIndex, bestLength = index, len(value)
				}
			}
		}
		if bestIndex >= 0 {
			return bestIndex, true
		}
	case strings.Contains(ruleLower, "ip") || strings.Contains(ruleLower, "cidr"):
		ip := clashRuleIP(payload)
		if ip == nil {
			return 0, false
		}
		bestIndex := -1
		bestBits := -1
		for index, candidate := range c.candidates {
			if candidate.Disabled || candidate.MatchType != MatchIP {
				continue
			}
			_, network, err := net.ParseCIDR(candidate.Value)
			if err != nil || !network.Contains(ip) {
				continue
			}
			bits, _ := network.Mask.Size()
			if bits > bestBits {
				bestIndex, bestBits = index, bits
			}
		}
		if bestIndex >= 0 {
			return bestIndex, true
		}
	}
	return 0, false
}

func clashRuleIP(value string) net.IP {
	value = strings.TrimSpace(value)
	if value == "" {
		return nil
	}
	if ip := net.ParseIP(value); ip != nil {
		return ip
	}
	ip, _, err := net.ParseCIDR(value)
	if err != nil {
		return nil
	}
	return ip
}

// attributionFromClash maps Clash API rule metadata onto configured entries
// when the saved evaluator could not run on incomplete connection context.
func (c *trafficRuleCatalog) attributionFromClash(clash clashConnectionDetails) (TrafficRuleAttribution, bool) {
	rule := strings.TrimSpace(clash.Rule)
	if rule == "" {
		return TrafficRuleAttribution{}, false
	}
	lowered := strings.ToLower(rule)
	if lowered == "match" || lowered == "final" {
		return TrafficRuleAttribution{}, false
	}
	payload := strings.TrimSpace(clash.RulePayload)
	if strings.Contains(lowered, "ruleset") || strings.Contains(lowered, "rule_set") || strings.Contains(lowered, "rule-set") {
		base, ok := c.findEnabledRuleSet(payload)
		if !ok {
			return TrafficRuleAttribution{}, false
		}
		return ruleSetTrafficAttributionFromStat(base), true
	}
	if index, ok := c.manualCandidateForClash(lowered, payload); ok {
		key := trafficManualRuleKey(c.candidates[index].MatchType, c.candidates[index].Value)
		if base, exists := c.entriesByKey[key]; exists {
			return manualTrafficAttributionFromStat(base), true
		}
		candidate := c.candidates[index]
		return TrafficRuleAttribution{
			MatchedBy: "rule",
			RuleKey:   key,
			RuleIndex: index + 1,
			MatchType: candidate.MatchType,
			Value:     candidate.Value,
			Description: fmt.Sprintf(
				"#%d %s %s -> %s",
				index+1, candidate.MatchType, candidate.Value, candidate.Outbound,
			),
			Outbound: candidate.Outbound,
		}, true
	}
	return TrafficRuleAttribution{}, false
}

func (c *trafficRuleCatalog) refreshAttribution(attr TrafficRuleAttribution) (TrafficRuleAttribution, bool) {
	if c == nil || attr.RuleKey == "" {
		return TrafficRuleAttribution{}, false
	}
	base, ok := c.entriesByKey[attr.RuleKey]
	if !ok {
		return TrafficRuleAttribution{}, false
	}
	switch base.Kind {
	case TrafficRuleKindManual:
		return manualTrafficAttributionFromStat(base), true
	case TrafficRuleKindRuleSet:
		refreshed := ruleSetTrafficAttributionFromStat(base)
		refreshed.RuleSetEntryKind = attr.RuleSetEntryKind
		refreshed.RuleSetEntryValue = attr.RuleSetEntryValue
		return refreshed, true
	default:
		return c.defaultAttribution, true
	}
}

func (c *trafficRuleCatalog) attributionForActive(
	view *ConnectionView,
	clash clashConnectionDetails,
) TrafficRuleAttribution {
	if c == nil {
		return defaultTrafficRuleAttribution("aggregation")
	}
	if c.mode == "tun" {
		if attribution, ok := c.attributionFromRouting(view); ok {
			return attribution
		}
		if attribution, ok := c.attributionFromClash(clash); ok {
			return attribution
		}
	}
	return c.defaultAttribution
}

func (c *trafficRuleCatalog) attributionForClosed(
	view *ConnectionView,
	cached TrafficRuleAttribution,
) TrafficRuleAttribution {
	if c == nil {
		return defaultTrafficRuleAttribution("aggregation")
	}
	if refreshed, ok := c.refreshAttribution(cached); ok {
		return refreshed
	}
	if c.mode == "tun" {
		if attribution, ok := c.attributionFromRouting(view); ok {
			return attribution
		}
	}
	return c.defaultAttribution
}

func trafficRoutingFallbackCatalog(
	catalog *trafficRuleCatalog,
	settings AppSettings,
	directory string,
	view *ConnectionView,
) (string, string) {
	if settings.Mode != "tun" {
		return "default", ""
	}
	if catalog != nil && catalog.prepared != nil {
		input, ok := trafficAttributionInput(view)
		if !ok {
			return "default", ""
		}
		result := catalog.prepared.match(input)
		if !result.Matched {
			return "default", ""
		}
		switch result.MatchedBy {
		case "rule_set":
			label := result.RuleSetName
			if label == "" {
				label = result.RuleSetID
			}
			if result.RuleSetEntryKind != "" && result.RuleSetEntryValue != "" {
				label = fmt.Sprintf("%s (%s %s)", label, result.RuleSetEntryKind, result.RuleSetEntryValue)
			}
			return "rule_set", label
		default:
			if result.Rule != nil {
				return "rule", fmt.Sprintf(
					"#%d %s %s -> %s",
					result.RuleIndex, result.Rule.MatchType, result.Rule.Value, result.Rule.Outbound,
				)
			}
		}
		return "default", ""
	}
	return trafficRoutingFallbackIn(settings, directory, view)
}

// Rule-hit accounting helpers. Every connection observation is keyed by its
// attribution key; repeated ring observations add only byte deltas, hits are
// counted once per connection/session and once per local day, and
// re-attribution moves the connection's existing hit and bytes.
func (s *EngineService) accumulateTrafficRules(
	now time.Time,
	catalog *trafficRuleCatalog,
	observations []trafficRuleObservation,
) (map[string]trafficRuleTotals, map[string]trafficRuleTotals) {
	day := now.Format("2006-01-02")
	s.trafficMu.Lock()
	defer s.trafficMu.Unlock()
	state := &s.traffic
	if state.ruleSession == nil {
		state.ruleSession = make(map[string]trafficRuleTotals)
	}
	if state.ruleToday == nil {
		state.ruleToday = make(map[string]trafficRuleTotals)
	}
	if state.ruleAccounts == nil {
		state.ruleAccounts = make(map[uint64]*trafficRuleAccount)
	}
	if state.day != "" && state.day != day {
		state.ruleToday = make(map[string]trafficRuleTotals)
	}
	if catalog != nil {
		pruneTrafficRuleMap(state.ruleSession, catalog.validKeys)
		pruneTrafficRuleMap(state.ruleToday, catalog.validKeys)
	}
	for _, observation := range observations {
		key := observation.Key
		if key == "" {
			key = "default"
		}
		if catalog != nil {
			if _, valid := catalog.validKeys[key]; !valid {
				key = "default"
			}
		}
		applyTrafficRuleObservation(state, day, trafficRuleObservation{
			ID: observation.ID, Key: key, Up: observation.Up, Down: observation.Down,
		})
		if observation.ID > state.ruleAccountMaxID {
			state.ruleAccountMaxID = observation.ID
		}
	}
	if len(state.ruleAccounts) > trafficCacheLimit && state.ruleAccountMaxID > uint64(trafficCacheLimit) {
		cutoff := state.ruleAccountMaxID - uint64(trafficCacheLimit) + 1
		for id := range state.ruleAccounts {
			if id < cutoff {
				delete(state.ruleAccounts, id)
			}
		}
	}
	return copyTrafficRuleTotals(state.ruleSession), copyTrafficRuleTotals(state.ruleToday)
}

func pruneTrafficRuleMap(target map[string]trafficRuleTotals, valid map[string]struct{}) {
	for key := range target {
		if _, ok := valid[key]; !ok {
			delete(target, key)
		}
	}
}

func applyTrafficRuleObservation(state *trafficStatsState, day string, observation trafficRuleObservation) {
	up, down := observation.Up, observation.Down
	if up < 0 {
		up = 0
	}
	if down < 0 {
		down = 0
	}
	key := observation.Key
	if key == "" {
		key = "default"
	}
	account := state.ruleAccounts[observation.ID]
	if account == nil {
		account = &trafficRuleAccount{
			Key: key, MaxUp: up, MaxDown: down,
			Day: day, DayUp: up, DayDown: down, DayCounted: true,
		}
		state.ruleAccounts[observation.ID] = account
		addTrafficRuleTotals(state.ruleSession, key, 1, up, down)
		addTrafficRuleTotals(state.ruleToday, key, 1, up, down)
		return
	}

	oldKey := account.Key
	oldMaxUp, oldMaxDown := account.MaxUp, account.MaxDown
	dayRolled := account.Day != day
	hadTodayContribution := !dayRolled && account.DayCounted && oldKey != ""
	if hadTodayContribution && oldKey != key {
		removeTrafficRuleTotals(state.ruleToday, oldKey, 1, account.DayUp, account.DayDown)
		account.DayCounted = false
	}
	if oldKey != key {
		removeTrafficRuleTotals(state.ruleSession, oldKey, 1, oldMaxUp, oldMaxDown)
		account.Key = key
	}
	if up > account.MaxUp {
		account.MaxUp = up
	}
	if down > account.MaxDown {
		account.MaxDown = down
	}
	deltaUp := account.MaxUp - oldMaxUp
	deltaDown := account.MaxDown - oldMaxDown
	if oldKey != key {
		addTrafficRuleTotals(state.ruleSession, key, 1, account.MaxUp, account.MaxDown)
	} else {
		addTrafficRuleTotals(state.ruleSession, key, 0, deltaUp, deltaDown)
	}
	if dayRolled {
		account.Day = day
		account.DayUp = 0
		account.DayDown = 0
		account.DayCounted = true
		addTrafficRuleTotals(state.ruleToday, key, 1, 0, 0)
		return
	}
	account.DayUp += deltaUp
	account.DayDown += deltaDown
	if hadTodayContribution && oldKey == key {
		addTrafficRuleTotals(state.ruleToday, key, 0, deltaUp, deltaDown)
	} else {
		account.DayCounted = true
		addTrafficRuleTotals(state.ruleToday, key, 1, account.DayUp, account.DayDown)
	}
}

func addTrafficRuleTotals(target map[string]trafficRuleTotals, key string, hits, upload, download int64) {
	if hits == 0 && upload <= 0 && download <= 0 {
		return
	}
	totals := target[key]
	totals.hits += hits
	totals.upload += upload
	totals.download += download
	if totals.hits < 0 {
		totals.hits = 0
	}
	if totals.upload < 0 {
		totals.upload = 0
	}
	if totals.download < 0 {
		totals.download = 0
	}
	if totals.hits == 0 && totals.upload == 0 && totals.download == 0 {
		delete(target, key)
		return
	}
	target[key] = totals
}

func removeTrafficRuleTotals(target map[string]trafficRuleTotals, key string, hits, upload, download int64) {
	totals, exists := target[key]
	if !exists {
		return
	}
	totals.hits -= hits
	totals.upload -= upload
	totals.download -= download
	if totals.hits <= 0 {
		totals.hits = 0
	}
	if totals.upload <= 0 {
		totals.upload = 0
	}
	if totals.download <= 0 {
		totals.download = 0
	}
	if totals.hits == 0 && totals.upload == 0 && totals.download == 0 {
		delete(target, key)
		return
	}
	target[key] = totals
}

func copyTrafficRuleTotals(source map[string]trafficRuleTotals) map[string]trafficRuleTotals {
	result := make(map[string]trafficRuleTotals, len(source))
	for key, totals := range source {
		result[key] = totals
	}
	return result
}

func (s *EngineService) stoppedTrafficRuleStats(
	settings AppSettings,
	directory string,
	now time.Time,
) []TrafficRuleStat {
	catalog := s.trafficRuleCatalog(settings, directory)
	day := now.Format("2006-01-02")
	s.trafficMu.Lock()
	var today map[string]trafficRuleTotals
	if s.traffic.day == day {
		today = copyTrafficRuleTotals(s.traffic.ruleToday)
	}
	s.trafficMu.Unlock()
	return catalog.stats(map[string]trafficRuleTotals{}, today)
}

func attributionPointer(attribution TrafficRuleAttribution) *TrafficRuleAttribution {
	copy := attribution
	return &copy
}
