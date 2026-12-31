package services

import (
	"crypto/sha256"
	"errors"
	"fmt"
	"net"
	"net/url"
	"sort"
	"strconv"
	"strings"
)

const (
	// RoutingToolsMaxRules bounds draft and saved rule configurations accepted by
	// the read-only analysis, simulation and diff tools.
	RoutingToolsMaxRules = 2000
	// RoutingToolsMaxConflicts bounds stored conflict details. Conflict counts
	// keep scanning beyond this cap so totals stay accurate.
	RoutingToolsMaxConflicts = 500
	// RoutingToolsMaxRuleSetDescriptors bounds conservative single-field
	// descriptors read from one rule-set payload for overlap analysis.
	RoutingToolsMaxRuleSetDescriptors  = 500
	routingToolsMaxDiffEntries         = 500
	routingToolsMaxDiffConflictDetails = 100
	routingToolsMaxDiffRuleIDLen       = 128
)

// RoutingToolsInputError marks invalid request/config/user input so RPC
// handlers can report invalid_params instead of a service failure.
type RoutingToolsInputError struct {
	Message string
}

func (e *RoutingToolsInputError) Error() string { return e.Message }

func newRoutingToolsInputError(format string, args ...any) error {
	return &RoutingToolsInputError{Message: fmt.Sprintf(format, args...)}
}

// RoutingConfigInput is the optional read-only draft configuration shared by
// routing.analyze and routing.simulate. A nil field falls back to the saved
// setting of the same name; this never persists anything.
type RoutingConfigInput struct {
	Rules           *[]RoutingRule `json:"rules,omitempty"`
	MatchOrder      *[]string      `json:"match_order,omitempty"`
	DefaultOutbound *string        `json:"default_outbound,omitempty"`
	RuleSets        *[]RuleSet     `json:"rule_sets,omitempty"`
}

type RoutingAnalyzeRequest struct {
	Config *RoutingConfigInput `json:"config,omitempty"`
}

type RoutingConflictCounts struct {
	Total               int `json:"total"`
	ErrorCount          int `json:"error_count"`
	WarningCount        int `json:"warning_count"`
	InfoCount           int `json:"info_count"`
	DuplicateCount      int `json:"duplicate_count"`
	ShadowedCount       int `json:"shadowed_count"`
	OverlapCount        int `json:"overlap_count"`
	RuleSetOverlapCount int `json:"rule_set_overlap_count"`
}

// RoutingConflict describes one conservative conflict between canonical rules
// or active rule sets. Rule indexes are 1-based positions in the canonical
// evaluated ordering returned by routing.analyze.
type RoutingConflict struct {
	ID             string       `json:"id"`
	Kind           string       `json:"kind"`
	Severity       string       `json:"severity"`
	Code           string       `json:"code"`
	Resolution     string       `json:"resolution"`
	RuleIndex      int          `json:"rule_index,omitempty"`
	OtherRuleIndex int          `json:"other_rule_index,omitempty"`
	Rule           *RoutingRule `json:"rule,omitempty"`
	OtherRule      *RoutingRule `json:"other_rule,omitempty"`
	Outbound       string       `json:"outbound,omitempty"`
	OtherOutbound  string       `json:"other_outbound,omitempty"`

	RuleSetID            string `json:"rule_set_id,omitempty"`
	RuleSetName          string `json:"rule_set_name,omitempty"`
	RuleSetPriority      int    `json:"rule_set_priority,omitempty"`
	OtherRuleSetID       string `json:"other_rule_set_id,omitempty"`
	OtherRuleSetName     string `json:"other_rule_set_name,omitempty"`
	OtherRuleSetPriority int    `json:"other_rule_set_priority,omitempty"`
	EntryKind            string `json:"entry_kind,omitempty"`
	EntryValue           string `json:"entry_value,omitempty"`
	OtherEntryKind       string `json:"other_entry_kind,omitempty"`
	OtherEntryValue      string `json:"other_entry_value,omitempty"`
}

type RoutingRuleAnalysisEntry struct {
	Index       int         `json:"index"`
	Rule        RoutingRule `json:"rule"`
	Priority    int         `json:"priority"`
	Evaluated   bool        `json:"evaluated"`
	ConflictIDs []string    `json:"conflict_ids"`
}

type RoutingRuleSetAnalysisEntry struct {
	ID              string `json:"id"`
	Name            string `json:"name"`
	Outbound        string `json:"outbound"`
	Priority        int    `json:"priority"`
	Disabled        bool   `json:"disabled"`
	Evaluated       bool   `json:"evaluated"`
	EvaluationOrder int    `json:"evaluation_order,omitempty"`
	Status          string `json:"status"`
}

type RoutingAnalyzeResult struct {
	ConfigSource       string                        `json:"config_source"`
	MatchOrder         []string                      `json:"match_order"`
	DefaultOutbound    string                        `json:"default_outbound"`
	Rules              []RoutingRuleAnalysisEntry    `json:"rules"`
	RuleSets           []RoutingRuleSetAnalysisEntry `json:"rule_sets"`
	Conflicts          []RoutingConflict             `json:"conflicts"`
	ConflictCounts     RoutingConflictCounts         `json:"conflict_counts"`
	ConflictsTruncated bool                          `json:"conflicts_truncated"`
}

type RoutingSimulateRequest struct {
	Config *RoutingConfigInput   `json:"config,omitempty"`
	Input  RoutingTestMatchInput `json:"input"`
}

type RoutingNormalizedInput struct {
	Domain      string `json:"domain,omitempty"`
	IP          string `json:"ip,omitempty"`
	ProcessName string `json:"process_name,omitempty"`
	Port        *int   `json:"port,omitempty"`
}

// RoutingSimulationStep explains one evaluated rule-set or manual-rule step.
type RoutingSimulationStep struct {
	Sequence              int          `json:"sequence"`
	Kind                  string       `json:"kind"`
	Outcome               string       `json:"outcome"`
	Outbound              string       `json:"outbound"`
	RuleIndex             int          `json:"rule_index,omitempty"`
	Rule                  *RoutingRule `json:"rule,omitempty"`
	RuleSetID             string       `json:"rule_set_id,omitempty"`
	RuleSetName           string       `json:"rule_set_name,omitempty"`
	RuleSetPriority       int          `json:"rule_set_priority,omitempty"`
	EntryKind             string       `json:"entry_kind,omitempty"`
	EntryValue            string       `json:"entry_value,omitempty"`
	BlockedByRuleIndex    int          `json:"blocked_by_rule_index,omitempty"`
	BlockedByRuleSetIndex int          `json:"blocked_by_rule_set_index,omitempty"`
	BlockedByRuleSetID    string       `json:"blocked_by_rule_set_id,omitempty"`
	BlockedByRuleSetName  string       `json:"blocked_by_rule_set_name,omitempty"`
}

type RoutingSimulateResult struct {
	RoutingTestMatchResult
	ConfigSource    string                  `json:"config_source"`
	NormalizedInput RoutingNormalizedInput  `json:"normalized_input"`
	Steps           []RoutingSimulationStep `json:"steps"`
}

// RoutingDiffRule adds an optional stable client-side id to a draft rule so
// edits that change match_type/value can still be paired with their before
// entry.
type RoutingDiffRule struct {
	ID        string `json:"id,omitempty"`
	Disabled  bool   `json:"disabled,omitempty"`
	Priority  int    `json:"priority,omitempty"`
	MatchType string `json:"match_type"`
	Value     string `json:"value"`
	Outbound  string `json:"outbound"`
}

type RoutingDiffConfigInput struct {
	Rules           *[]RoutingDiffRule `json:"rules,omitempty"`
	MatchOrder      *[]string          `json:"match_order,omitempty"`
	DefaultOutbound *string            `json:"default_outbound,omitempty"`
	RuleSets        *[]RuleSet         `json:"rule_sets,omitempty"`
}

type RoutingDiffRequest struct {
	Before *RoutingDiffConfigInput `json:"before,omitempty"`
	After  *RoutingDiffConfigInput `json:"after"`
}

type RoutingDiffSummary struct {
	RuleCount       int      `json:"rule_count"`
	EnabledCount    int      `json:"enabled_count"`
	DisabledCount   int      `json:"disabled_count"`
	RuleSetCount    int      `json:"rule_set_count"`
	MatchOrder      []string `json:"match_order"`
	DefaultOutbound string   `json:"default_outbound"`
}

type RoutingDiffRuleChange struct {
	Status      string       `json:"status"`
	ID          string       `json:"id,omitempty"`
	Before      *RoutingRule `json:"before,omitempty"`
	After       *RoutingRule `json:"after,omitempty"`
	BeforeIndex int          `json:"before_index,omitempty"`
	AfterIndex  int          `json:"after_index,omitempty"`
	Changes     []string     `json:"changes,omitempty"`
}

type RoutingDiffMovedRule struct {
	ID          string       `json:"id,omitempty"`
	Before      *RoutingRule `json:"before"`
	After       *RoutingRule `json:"after"`
	BeforeIndex int          `json:"before_index"`
	AfterIndex  int          `json:"after_index"`
	Changes     []string     `json:"changes,omitempty"`
}

type RoutingDiffConflictDelta struct {
	Before            RoutingConflictCounts `json:"before"`
	After             RoutingConflictCounts `json:"after"`
	NewCount          int                   `json:"new_count"`
	ResolvedCount     int                   `json:"resolved_count"`
	NewConflicts      []RoutingConflict     `json:"new_conflicts"`
	ResolvedConflicts []RoutingConflict     `json:"resolved_conflicts"`
	Truncated         bool                  `json:"truncated"`
}

type RoutingDiffResult struct {
	BeforeSource           string                   `json:"before_source"`
	AfterSource            string                   `json:"after_source"`
	Before                 RoutingDiffSummary       `json:"before"`
	After                  RoutingDiffSummary       `json:"after"`
	Rules                  []RoutingDiffRuleChange  `json:"rules"`
	AddedCount             int                      `json:"added_count"`
	RemovedCount           int                      `json:"removed_count"`
	ModifiedCount          int                      `json:"modified_count"`
	RulesTruncated         bool                     `json:"rules_truncated"`
	Moved                  []RoutingDiffMovedRule   `json:"moved"`
	MovedCount             int                      `json:"moved_count"`
	MovedTruncated         bool                     `json:"moved_truncated"`
	Reordered              bool                     `json:"reordered"`
	MatchOrderChanged      bool                     `json:"match_order_changed"`
	DefaultOutboundChanged bool                     `json:"default_outbound_changed"`
	Conflicts              RoutingDiffConflictDelta `json:"conflicts"`
}

type routingInputRule struct {
	id   string
	rule RoutingRule
}

type routingConfigSource struct {
	explicit        bool
	rulesProvided   bool
	rawRules        []routingInputRule
	order           *[]string
	defaultOutbound *string
	ruleSets        *[]RuleSet
}

type resolvedRoutingConfig struct {
	source          string
	rules           []RoutingRule
	ids             []string
	order           []string
	matchOrderInput []string
	defaultOutbound string
	ruleSets        []RuleSet
}

type routingIndexedCandidate struct {
	candidate routingCandidate
	id        string
}

func routingSourceFromConfig(cfg *RoutingConfigInput) routingConfigSource {
	var source routingConfigSource
	if cfg == nil {
		return source
	}
	source.explicit = cfg.Rules != nil || cfg.MatchOrder != nil || cfg.DefaultOutbound != nil || cfg.RuleSets != nil
	source.order = cfg.MatchOrder
	source.defaultOutbound = cfg.DefaultOutbound
	source.ruleSets = cfg.RuleSets
	if cfg.Rules != nil {
		source.rulesProvided = true
		source.rawRules = make([]routingInputRule, 0, len(*cfg.Rules))
		for _, rule := range *cfg.Rules {
			source.rawRules = append(source.rawRules, routingInputRule{rule: rule})
		}
	}
	return source
}

func routingSourceFromDiffConfig(cfg *RoutingDiffConfigInput) (routingConfigSource, error) {
	var source routingConfigSource
	if cfg == nil {
		return source, nil
	}
	source.explicit = cfg.Rules != nil || cfg.MatchOrder != nil || cfg.DefaultOutbound != nil || cfg.RuleSets != nil
	source.order = cfg.MatchOrder
	source.defaultOutbound = cfg.DefaultOutbound
	source.ruleSets = cfg.RuleSets
	if cfg.Rules != nil {
		source.rulesProvided = true
		source.rawRules = make([]routingInputRule, 0, len(*cfg.Rules))
		seenIDs := make(map[string]struct{}, len(*cfg.Rules))
		for index, raw := range *cfg.Rules {
			id := raw.ID
			if id != "" {
				if len(id) > routingToolsMaxDiffRuleIDLen ||
					strings.IndexFunc(id, func(r rune) bool { return r < 0x20 || r == 0x7f }) >= 0 {
					return routingConfigSource{}, newRoutingToolsInputError("第 %d 条规则的 id 无效", index+1)
				}
				if _, duplicate := seenIDs[id]; duplicate {
					return routingConfigSource{}, newRoutingToolsInputError("规则 id 重复：%s", id)
				}
				seenIDs[id] = struct{}{}
			}
			source.rawRules = append(source.rawRules, routingInputRule{
				id: id,
				rule: RoutingRule{
					Disabled:  raw.Disabled,
					Priority:  raw.Priority,
					MatchType: raw.MatchType,
					Value:     raw.Value,
					Outbound:  raw.Outbound,
				},
			})
		}
	}
	return source, nil
}

func (source routingConfigSource) resolve(settings AppSettings) (resolvedRoutingConfig, error) {
	result := resolvedRoutingConfig{source: "saved"}
	if source.explicit {
		result.source = "draft"
	}
	inputRules := make([]routingInputRule, 0, len(source.rawRules))
	if source.rulesProvided {
		if len(source.rawRules) > RoutingToolsMaxRules {
			return resolvedRoutingConfig{}, newRoutingToolsInputError(
				"分流规则最多 %d 条，当前 %d 条", RoutingToolsMaxRules, len(source.rawRules),
			)
		}
		inputRules = append(inputRules, source.rawRules...)
	} else {
		inputRules = append(inputRules, make([]routingInputRule, 0, len(settings.RoutingRules))...)
		for _, rule := range settings.RoutingRules {
			inputRules = append(inputRules, routingInputRule{rule: rule})
		}
	}

	storedOrder := append([]string(nil), settings.RoutingMatchOrder...)
	if source.order != nil {
		if !validMatchOrder(*source.order) {
			return resolvedRoutingConfig{}, newRoutingToolsInputError("匹配顺序必须包含进程、域名、IP，且不能重复")
		}
		storedOrder = append([]string(nil), (*source.order)...)
	}
	rawRules := make([]RoutingRule, len(inputRules))
	for index := range inputRules {
		rawRules[index] = inputRules[index].rule
	}
	order := routingMatchOrder(AppSettings{RoutingRules: rawRules, RoutingMatchOrder: storedOrder})
	if validMatchOrder(storedOrder) {
		ordered := rulesWithMatchOrder(rawRules, order)
		for index := range inputRules {
			inputRules[index].rule = ordered[index]
		}
	}

	normalizedRules := make([]RoutingRule, 0, len(inputRules))
	normalizedIDs := make([]string, 0, len(inputRules))
	for index, item := range inputRules {
		normalized, err := normalizeRule(item.rule)
		if err != nil {
			message := fmt.Sprintf("第 %d 条分流规则无效：%v", index+1, err)
			if source.rulesProvided {
				return resolvedRoutingConfig{}, &RoutingToolsInputError{Message: message}
			}
			return resolvedRoutingConfig{}, errors.New(message)
		}
		normalizedRules = append(normalizedRules, normalized)
		normalizedIDs = append(normalizedIDs, item.id)
	}

	indexed := make([]routingIndexedCandidate, len(normalizedRules))
	for index, rule := range normalizedRules {
		candidate := manualRoutingCandidates([]RoutingRule{rule})[0]
		indexed[index] = routingIndexedCandidate{candidate: candidate, id: normalizedIDs[index]}
	}
	sort.SliceStable(indexed, func(i, j int) bool {
		return routingCandidateLess(indexed[i].candidate, indexed[j].candidate)
	})
	result.rules = make([]RoutingRule, len(indexed))
	result.ids = make([]string, len(indexed))
	for index, item := range indexed {
		result.rules[index] = item.candidate.rule
		result.ids[index] = item.id
	}

	if source.defaultOutbound != nil {
		value, err := normalizeDefaultOutbound(*source.defaultOutbound)
		if err != nil {
			return resolvedRoutingConfig{}, &RoutingToolsInputError{Message: err.Error()}
		}
		result.defaultOutbound = value
	} else {
		value, err := normalizeDefaultOutbound(settings.DefaultOutbound)
		if err != nil {
			return resolvedRoutingConfig{}, err
		}
		result.defaultOutbound = value
	}

	if source.ruleSets != nil {
		sets := append([]RuleSet(nil), (*source.ruleSets)...)
		if err := validateRuleSets(sets); err != nil {
			return resolvedRoutingConfig{}, &RoutingToolsInputError{Message: err.Error()}
		}
		result.ruleSets = sets
	} else {
		result.ruleSets = append([]RuleSet(nil), settings.RuleSets...)
	}

	result.order = append([]string{}, order...)
	result.matchOrderInput = storedOrder
	return result, nil
}

func resolveRoutingConfig(settings AppSettings, cfg *RoutingConfigInput) (resolvedRoutingConfig, error) {
	return routingSourceFromConfig(cfg).resolve(settings)
}

func (s *RoutingRuleService) Analyze(req RoutingAnalyzeRequest) (RoutingAnalyzeResult, error) {
	if s == nil || s.settings == nil {
		return RoutingAnalyzeResult{}, errors.New("分流规则服务不可用")
	}
	settings := s.settings.Get()
	resolved, err := resolveRoutingConfig(settings, req.Config)
	if err != nil {
		return RoutingAnalyzeResult{}, err
	}
	liveSets, issues, err := loadRoutingTestRuleSets(ruleSetDirectory(), resolved.ruleSets)
	if err != nil {
		return RoutingAnalyzeResult{}, err
	}
	scan := scanRoutingConflicts(resolved.rules, liveSets)

	rules := make([]RoutingRuleAnalysisEntry, len(resolved.rules))
	for index, rule := range resolved.rules {
		ids := scan.ruleConflictIDs[index]
		if ids == nil {
			ids = []string{}
		}
		rules[index] = RoutingRuleAnalysisEntry{
			Index: index + 1, Rule: rule, Priority: rule.Priority,
			Evaluated: !rule.Disabled, ConflictIDs: ids,
		}
	}

	ruleSets := make([]RoutingRuleSetAnalysisEntry, 0, len(resolved.ruleSets))
	evaluationOrder := 1
	for _, live := range liveSets {
		ruleSets = append(ruleSets, RoutingRuleSetAnalysisEntry{
			ID: live.set.ID, Name: live.set.Name, Outbound: live.set.Outbound,
			Priority: live.set.Priority, Disabled: false, Evaluated: true,
			EvaluationOrder: evaluationOrder, Status: "active",
		})
		evaluationOrder++
	}
	issueByID := make(map[string]string, len(issues))
	for _, issue := range issues {
		issueByID[issue.ID] = issue.Reason
	}
	for _, set := range resolved.ruleSets {
		reason, inactive := issueByID[set.ID]
		if !inactive {
			continue
		}
		ruleSets = append(ruleSets, RoutingRuleSetAnalysisEntry{
			ID: set.ID, Name: set.Name, Outbound: set.Outbound, Priority: set.Priority,
			Disabled: set.Disabled, Evaluated: false, Status: reason,
		})
	}

	conflicts := scan.stored
	if conflicts == nil {
		conflicts = []RoutingConflict{}
	}
	return RoutingAnalyzeResult{
		ConfigSource:       resolved.source,
		MatchOrder:         append([]string{}, resolved.order...),
		DefaultOutbound:    resolved.defaultOutbound,
		Rules:              rules,
		RuleSets:           ruleSets,
		Conflicts:          conflicts,
		ConflictCounts:     scan.counts,
		ConflictsTruncated: scan.truncated,
	}, nil
}

func (s *RoutingRuleService) Simulate(req RoutingSimulateRequest) (RoutingSimulateResult, error) {
	if s == nil || s.settings == nil {
		return RoutingSimulateResult{}, errors.New("分流规则服务不可用")
	}
	normalized, normalizedOut, err := normalizeRoutingSimulationInput(req.Input)
	if err != nil {
		return RoutingSimulateResult{}, err
	}
	settings := s.settings.Get()
	resolved, err := resolveRoutingConfig(settings, req.Config)
	if err != nil {
		return RoutingSimulateResult{}, err
	}
	draftSettings := AppSettings{
		RoutingRules:      resolved.rules,
		RoutingMatchOrder: append([]string(nil), resolved.matchOrderInput...),
		DefaultOutbound:   resolved.defaultOutbound,
		RuleSets:          resolved.ruleSets,
	}
	prepared, err := prepareRoutingMatch(draftSettings, ruleSetDirectory(), true)
	if err != nil {
		return RoutingSimulateResult{}, err
	}
	matchResult := prepared.match(normalized)
	steps := buildRoutingSimulationSteps(prepared, normalized)
	return RoutingSimulateResult{
		RoutingTestMatchResult: matchResult,
		ConfigSource:           resolved.source,
		NormalizedInput:        normalizedOut,
		Steps:                  steps,
	}, nil
}

func normalizeRoutingSimulationInput(input RoutingTestMatchInput) (normalizedRoutingTestInput, RoutingNormalizedInput, error) {
	var output RoutingNormalizedInput
	rawDomain := strings.TrimSpace(input.Domain)
	rawIP := strings.TrimSpace(input.IP)
	rawProcess := strings.TrimSpace(input.ProcessName)

	if rawProcess != "" {
		if len(rawProcess) > 4096 ||
			strings.IndexFunc(rawProcess, func(r rune) bool { return r < 0x20 || r == 0x7f }) >= 0 {
			return normalizedRoutingTestInput{}, output, newRoutingToolsInputError("进程名或路径包含控制字符或过长")
		}
		if strings.ContainsAny(rawProcess, "/\\") {
			if strings.HasSuffix(rawProcess, "/") || strings.HasSuffix(rawProcess, "\\") {
				return normalizedRoutingTestInput{}, output, newRoutingToolsInputError("进程路径必须指向具体的可执行文件")
			}
			separator := strings.LastIndexAny(rawProcess, "/\\")
			rawProcess = rawProcess[separator+1:]
			if rawProcess == "" {
				return normalizedRoutingTestInput{}, output, newRoutingToolsInputError("进程路径缺少进程名")
			}
		}
		input.ProcessName = rawProcess
	}

	if rawDomain != "" {
		if strings.Contains(rawDomain, "://") {
			if len(rawDomain) > 2048 {
				return normalizedRoutingTestInput{}, output, newRoutingToolsInputError("URL 长度不能超过 2048 个字符")
			}
			parsed, err := url.Parse(rawDomain)
			if err != nil {
				return normalizedRoutingTestInput{}, output, newRoutingToolsInputError("请输入有效的 HTTP 或 HTTPS URL")
			}
			scheme := strings.ToLower(parsed.Scheme)
			if scheme != "http" && scheme != "https" {
				return normalizedRoutingTestInput{}, output, newRoutingToolsInputError("仅支持 HTTP 或 HTTPS URL")
			}
			if parsed.User != nil {
				return normalizedRoutingTestInput{}, output, newRoutingToolsInputError("URL 不能包含凭据")
			}
			if parsed.Opaque != "" || parsed.Host == "" {
				return normalizedRoutingTestInput{}, output, newRoutingToolsInputError("URL 缺少主机名")
			}
			host := parsed.Hostname()
			if host == "" {
				return normalizedRoutingTestInput{}, output, newRoutingToolsInputError("URL 缺少主机名")
			}
			if portText := parsed.Port(); portText != "" {
				portValue, err := strconv.Atoi(portText)
				if err != nil || portValue < 1 || portValue > 65535 {
					return normalizedRoutingTestInput{}, output, newRoutingToolsInputError("端口必须是 1–65535 的整数")
				}
				if input.Port != nil && *input.Port != portValue {
					return normalizedRoutingTestInput{}, output, newRoutingToolsInputError("URL 端口与端口字段不一致")
				}
				if input.Port == nil {
					value := portValue
					input.Port = &value
				}
			}
			if parsedIP := net.ParseIP(host); parsedIP != nil {
				if rawIP != "" {
					existing := net.ParseIP(rawIP)
					if existing == nil {
						return normalizedRoutingTestInput{}, output, newRoutingToolsInputError("请输入有效的单个 IP 地址")
					}
					if !existing.Equal(parsedIP) {
						return normalizedRoutingTestInput{}, output, newRoutingToolsInputError("URL 主机 IP 与 IP 字段不一致")
					}
				} else {
					input.IP = host
				}
				input.Domain = ""
			} else {
				input.Domain = host
			}
		}
	}

	normalized, err := normalizeRoutingTestInput(input)
	if err != nil {
		return normalizedRoutingTestInput{}, output, &RoutingToolsInputError{Message: err.Error()}
	}
	output.Domain = normalized.domain
	if normalized.ip != nil {
		output.IP = normalized.ip.String()
	}
	output.ProcessName = normalized.processName
	if normalized.port != nil {
		value := *normalized.port
		output.Port = &value
	}
	return normalized, output, nil
}

func buildRoutingSimulationSteps(prepared preparedRoutingMatch, normalized normalizedRoutingTestInput) []RoutingSimulationStep {
	steps := make([]RoutingSimulationStep, 0, len(prepared.liveSets)+len(prepared.candidates)+1)
	sequence := 0
	appendStep := func(step RoutingSimulationStep) {
		sequence++
		step.Sequence = sequence
		steps = append(steps, step)
	}

	for index, set := range prepared.liveSets {
		entryKind, entryValue, matched := matchRuleSetEntries(set.entries, normalized)
		step := RoutingSimulationStep{
			Kind: "rule_set", Outbound: set.set.Outbound,
			RuleSetID: set.set.ID, RuleSetName: set.set.Name, RuleSetPriority: set.set.Priority,
		}
		if !matched {
			step.Outcome = "no_match"
			appendStep(step)
			continue
		}
		step.EntryKind = entryKind
		step.EntryValue = entryValue
		if blocker := ruleSetBlockerIndex(prepared.liveSets[:index], set, normalized); blocker >= 0 {
			blocking := prepared.liveSets[blocker].set
			step.Outcome = "blocked_by_higher_rule_set"
			step.BlockedByRuleSetIndex = blocker + 1
			step.BlockedByRuleSetID = blocking.ID
			step.BlockedByRuleSetName = blocking.Name
			appendStep(step)
			continue
		}
		if carve := manualCarveOutIndexForRuleSet(prepared.candidates, set, normalized); carve >= 0 {
			step.Outcome = "carved_out_by_manual_rule"
			step.BlockedByRuleIndex = carve + 1
			appendStep(step)
			continue
		}
		step.Outcome = "matched"
		appendStep(step)
		return steps
	}

	for index, candidate := range prepared.candidates {
		if candidate.Disabled || !candidateMatchesTestInput(candidate, normalized) {
			continue
		}
		rule := candidate.rule
		step := RoutingSimulationStep{
			Kind: "rule", Outbound: candidate.Outbound,
			RuleIndex: index + 1, Rule: &rule,
		}
		if blocker := candidateBlockerIndex(prepared.candidates[:index], candidate, normalized); blocker >= 0 {
			step.Outcome = "blocked_by_earlier_rule"
			step.BlockedByRuleIndex = blocker + 1
			appendStep(step)
			continue
		}
		step.Outcome = "matched"
		appendStep(step)
		return steps
	}

	appendStep(RoutingSimulationStep{
		Kind: "default", Outcome: "default", Outbound: prepared.defaultOutbound,
	})
	return steps
}

type routingConflictScan struct {
	counts          RoutingConflictCounts
	stored          []RoutingConflict
	truncated       bool
	ordinals        map[string]int
	ruleConflictIDs map[int][]string
}

func newRoutingConflictScan(ruleCount int) *routingConflictScan {
	return &routingConflictScan{
		stored:          make([]RoutingConflict, 0),
		ordinals:        make(map[string]int),
		ruleConflictIDs: make(map[int][]string, ruleCount),
	}
}

func (scan *routingConflictScan) add(conflict RoutingConflict, base string) {
	ordinal := scan.ordinals[base] + 1
	scan.ordinals[base] = ordinal
	digest := sha256.Sum256([]byte(base + "\x00" + strconv.Itoa(ordinal)))
	conflict.ID = fmt.Sprintf("c-%x", digest[:8])

	scan.counts.Total++
	switch conflict.Severity {
	case "error":
		scan.counts.ErrorCount++
	case "warning":
		scan.counts.WarningCount++
	case "info":
		scan.counts.InfoCount++
	}
	switch conflict.Kind {
	case "duplicate":
		scan.counts.DuplicateCount++
	case "shadowed":
		scan.counts.ShadowedCount++
	case "overlap":
		scan.counts.OverlapCount++
	case "rule_set_overlap":
		scan.counts.RuleSetOverlapCount++
	}

	if len(scan.stored) >= RoutingToolsMaxConflicts {
		scan.truncated = true
		return
	}
	scan.stored = append(scan.stored, conflict)
	if conflict.RuleIndex > 0 {
		index := conflict.RuleIndex - 1
		scan.ruleConflictIDs[index] = append(scan.ruleConflictIDs[index], conflict.ID)
	}
	if conflict.OtherRuleIndex > 0 {
		index := conflict.OtherRuleIndex - 1
		scan.ruleConflictIDs[index] = append(scan.ruleConflictIDs[index], conflict.ID)
	}
}

func routingRuleCopyPtr(rule RoutingRule) *RoutingRule {
	copy := rule
	return &copy
}

func routingRuleContains(outer, inner RoutingRule) bool {
	if outer.MatchType != inner.MatchType {
		return false
	}
	switch outer.MatchType {
	case MatchProcess:
		return strings.EqualFold(outer.Value, inner.Value)
	case MatchDomain:
		outerValue := strings.TrimPrefix(strings.ToLower(outer.Value), ".")
		innerValue := strings.TrimPrefix(strings.ToLower(inner.Value), ".")
		return innerValue == outerValue || strings.HasSuffix(innerValue, "."+outerValue)
	case MatchIP:
		_, outerNetwork, outerErr := net.ParseCIDR(outer.Value)
		_, innerNetwork, innerErr := net.ParseCIDR(inner.Value)
		if outerErr != nil || innerErr != nil {
			return false
		}
		outerBits, _ := outerNetwork.Mask.Size()
		innerBits, _ := innerNetwork.Mask.Size()
		return outerBits <= innerBits && outerNetwork.Contains(innerNetwork.IP)
	default:
		return false
	}
}

func scanRoutingConflicts(rules []RoutingRule, liveSets []liveRuleSet) *routingConflictScan {
	scan := newRoutingConflictScan(len(rules))

	groups := make(map[string][]int)
	groupOrder := make([]string, 0)
	for index, rule := range rules {
		if rule.Disabled {
			continue
		}
		identity := ruleIdentity(rule)
		if _, exists := groups[identity]; !exists {
			groupOrder = append(groupOrder, identity)
		}
		groups[identity] = append(groups[identity], index)
	}
	for _, identity := range groupOrder {
		indexes := groups[identity]
		for left := 0; left < len(indexes); left++ {
			for right := left + 1; right < len(indexes); right++ {
				earlierIndex, laterIndex := indexes[left], indexes[right]
				earlier, later := rules[earlierIndex], rules[laterIndex]
				severity := "warning"
				code := "duplicate_same_outbound"
				resolution := "remove_duplicate"
				if earlier.Outbound != later.Outbound {
					severity = "error"
					code = "duplicate_different_outbound"
					resolution = "remove_or_match_outbound"
				}
				conflict := RoutingConflict{
					Kind: "duplicate", Severity: severity, Code: code, Resolution: resolution,
					RuleIndex: laterIndex + 1, OtherRuleIndex: earlierIndex + 1,
					Rule: routingRuleCopyPtr(later), OtherRule: routingRuleCopyPtr(earlier),
					Outbound: later.Outbound, OtherOutbound: earlier.Outbound,
				}
				base := fmt.Sprintf("duplicate\x00%s\x00%s\x00%s", identity, earlier.Outbound, later.Outbound)
				scan.add(conflict, base)
			}
		}
	}

	for first := 0; first < len(rules); first++ {
		earlier := rules[first]
		if earlier.Disabled {
			continue
		}
		for second := first + 1; second < len(rules); second++ {
			later := rules[second]
			if later.Disabled || earlier.MatchType != later.MatchType {
				continue
			}
			if ruleIdentity(earlier) == ruleIdentity(later) {
				continue
			}
			if !routingRulesCanOverlap(earlier, later) {
				continue
			}
			kind := "overlap"
			severity := "warning"
			code := "overlap_different_outbound"
			resolution := "reorder_or_narrow"
			if routingRuleContains(earlier, later) && earlier.Outbound != later.Outbound {
				kind = "shadowed"
				severity = "error"
				code = "shadowed_by_earlier"
				resolution = "remove_or_reorder"
			} else if earlier.Outbound == later.Outbound {
				kind = "overlap"
				severity = "info"
				code = "redundant_same_outbound"
				resolution = "merge_or_remove"
			}
			conflict := RoutingConflict{
				Kind: kind, Severity: severity, Code: code, Resolution: resolution,
				RuleIndex: second + 1, OtherRuleIndex: first + 1,
				Rule: routingRuleCopyPtr(later), OtherRule: routingRuleCopyPtr(earlier),
				Outbound: later.Outbound, OtherOutbound: earlier.Outbound,
			}
			base := fmt.Sprintf("%s\x00%s\x00%s\x00%s\x00%s",
				kind, ruleIdentity(earlier), earlier.Outbound, ruleIdentity(later), later.Outbound)
			scan.add(conflict, base)
		}
	}

	descriptors := make([][]ruleSetDescriptor, len(liveSets))
	for index, set := range liveSets {
		descriptors[index] = routingRuleSetDescriptors(set.entries)
	}
	for higherIndex := 0; higherIndex < len(liveSets); higherIndex++ {
		higher := liveSets[higherIndex]
		for lowerIndex := higherIndex + 1; lowerIndex < len(liveSets); lowerIndex++ {
			lower := liveSets[lowerIndex]
			if higher.set.Outbound == lower.set.Outbound {
				continue
			}
			found := false
			for _, higherDescriptor := range descriptors[higherIndex] {
				for _, lowerDescriptor := range descriptors[lowerIndex] {
					if !ruleSetDescriptorsOverlap(higherDescriptor, lowerDescriptor) {
						continue
					}
					conflict := RoutingConflict{
						Kind: "rule_set_overlap", Severity: "warning",
						Code: "rule_set_shadowed", Resolution: "reorder_or_remove",
						RuleSetID: lower.set.ID, RuleSetName: lower.set.Name,
						RuleSetPriority: lower.set.Priority,
						OtherRuleSetID:  higher.set.ID, OtherRuleSetName: higher.set.Name,
						OtherRuleSetPriority: higher.set.Priority,
						Outbound:             lower.set.Outbound, OtherOutbound: higher.set.Outbound,
						EntryKind: lowerDescriptor.Kind, EntryValue: lowerDescriptor.Value,
						OtherEntryKind: higherDescriptor.Kind, OtherEntryValue: higherDescriptor.Value,
					}
					base := fmt.Sprintf("rule_set_overlap\x00%s\x00%s\x00%s\x00%s\x00%s\x00%s",
						higher.set.ID, lower.set.ID,
						higherDescriptor.Kind, higherDescriptor.Value,
						lowerDescriptor.Kind, lowerDescriptor.Value)
					scan.add(conflict, base)
					found = true
					break
				}
				if found {
					break
				}
			}
		}
	}
	return scan
}

type ruleSetDescriptor struct {
	Kind  string
	Value string
}

func routingRuleSetDescriptors(entries []map[string]any) []ruleSetDescriptor {
	result := make([]ruleSetDescriptor, 0)
	seen := make(map[string]struct{})
	for _, entry := range entries {
		if len(entry) != 1 {
			continue
		}
		for kind, raw := range entry {
			if kind != "domain" && kind != "domain_suffix" && kind != "ip_cidr" {
				continue
			}
			for _, value := range ruleSetEntryValues(raw) {
				value = strings.ToLower(strings.TrimSpace(value))
				switch kind {
				case "domain":
					value = strings.TrimSuffix(value, ".")
				case "domain_suffix":
					if strings.TrimPrefix(value, ".") == "" {
						continue
					}
				case "ip_cidr":
					value = canonicalRuleSetIPDescriptor(value)
					if value == "" {
						continue
					}
				}
				if value == "" {
					continue
				}
				key := kind + "\x00" + value
				if _, duplicate := seen[key]; duplicate {
					continue
				}
				seen[key] = struct{}{}
				result = append(result, ruleSetDescriptor{Kind: kind, Value: value})
				if len(result) >= RoutingToolsMaxRuleSetDescriptors {
					return result
				}
			}
		}
	}
	return result
}

func canonicalRuleSetIPDescriptor(value string) string {
	value = strings.TrimSpace(value)
	if strings.Contains(value, "/") {
		_, network, err := net.ParseCIDR(value)
		if err != nil {
			return ""
		}
		return network.String()
	}
	ip := net.ParseIP(value)
	if ip == nil {
		return ""
	}
	return ip.String()
}

func ruleSetDescriptorsOverlap(left, right ruleSetDescriptor) bool {
	switch {
	case left.Kind == "domain" && right.Kind == "domain":
		return left.Value == right.Value
	case left.Kind == "domain" && right.Kind == "domain_suffix":
		return ruleSetDomainMatchesSuffix(left.Value, right.Value)
	case left.Kind == "domain_suffix" && right.Kind == "domain":
		return ruleSetDomainMatchesSuffix(right.Value, left.Value)
	case left.Kind == "domain_suffix" && right.Kind == "domain_suffix":
		return ruleSetSuffixOverlapsSuffix(left.Value, right.Value)
	case left.Kind == "ip_cidr" && right.Kind == "ip_cidr":
		return ruleSetCIDROverlaps(left.Value, right.Value)
	default:
		return false
	}
}

func ruleSetDomainMatchesSuffix(domain, suffix string) bool {
	if strings.HasPrefix(suffix, ".") {
		return strings.HasSuffix(domain, suffix)
	}
	return domain == suffix || strings.HasSuffix(domain, "."+suffix)
}

func ruleSetSuffixOverlapsSuffix(left, right string) bool {
	left = strings.TrimPrefix(left, ".")
	right = strings.TrimPrefix(right, ".")
	if left == "" || right == "" {
		return false
	}
	return left == right || strings.HasSuffix(left, "."+right) || strings.HasSuffix(right, "."+left)
}

func ruleSetCIDROverlaps(left, right string) bool {
	leftIP, leftNetwork, leftErr := parseRuleSetCIDR(left)
	rightIP, rightNetwork, rightErr := parseRuleSetCIDR(right)
	if leftErr || rightErr {
		return false
	}
	if leftNetwork == nil && rightNetwork == nil {
		return leftIP.Equal(rightIP)
	}
	if leftNetwork == nil {
		return rightNetwork.Contains(leftIP)
	}
	if rightNetwork == nil {
		return leftNetwork.Contains(rightIP)
	}
	return leftNetwork.Contains(rightIP) || rightNetwork.Contains(leftIP)
}

func parseRuleSetCIDR(value string) (net.IP, *net.IPNet, bool) {
	if strings.Contains(value, "/") {
		_, network, err := net.ParseCIDR(value)
		if err != nil {
			return nil, nil, true
		}
		return network.IP, network, false
	}
	ip := net.ParseIP(value)
	if ip == nil {
		return nil, nil, true
	}
	return ip, nil, false
}

func (s *RoutingRuleService) Diff(req RoutingDiffRequest) (RoutingDiffResult, error) {
	if s == nil || s.settings == nil {
		return RoutingDiffResult{}, errors.New("分流规则服务不可用")
	}
	if req.After == nil {
		return RoutingDiffResult{}, newRoutingToolsInputError("缺少 after 配置")
	}
	beforeSource, err := routingSourceFromDiffConfig(req.Before)
	if err != nil {
		return RoutingDiffResult{}, err
	}
	afterSource, err := routingSourceFromDiffConfig(req.After)
	if err != nil {
		return RoutingDiffResult{}, err
	}
	settings := s.settings.Get()
	before, err := beforeSource.resolve(settings)
	if err != nil {
		return RoutingDiffResult{}, err
	}
	after, err := afterSource.resolve(settings)
	if err != nil {
		return RoutingDiffResult{}, err
	}
	return buildRoutingDiff(before, after)
}

type routingDiffCommonEntry struct {
	beforeIndex int
	afterIndex  int
	changes     []string
}

func buildRoutingDiff(before, after resolvedRoutingConfig) (RoutingDiffResult, error) {
	beforePaired := make([]int, len(before.rules))
	for index := range beforePaired {
		beforePaired[index] = -1
	}
	afterPaired := make([]int, len(after.rules))
	for index := range afterPaired {
		afterPaired[index] = -1
	}

	beforeByID := make(map[string]int)
	for index, id := range before.ids {
		if id != "" {
			beforeByID[id] = index
		}
	}
	for afterIndex, id := range after.ids {
		if id == "" {
			continue
		}
		beforeIndex, exists := beforeByID[id]
		if !exists || beforePaired[beforeIndex] >= 0 {
			continue
		}
		beforePaired[beforeIndex] = afterIndex
		afterPaired[afterIndex] = beforeIndex
	}

	buckets := make(map[string][]int)
	bucketOrder := make([]string, 0)
	for beforeIndex, rule := range before.rules {
		if beforePaired[beforeIndex] >= 0 {
			continue
		}
		identity := ruleIdentity(rule)
		if _, exists := buckets[identity]; !exists {
			bucketOrder = append(bucketOrder, identity)
		}
		buckets[identity] = append(buckets[identity], beforeIndex)
	}
	for afterIndex, rule := range after.rules {
		if afterPaired[afterIndex] >= 0 {
			continue
		}
		identity := ruleIdentity(rule)
		queue := buckets[identity]
		if len(queue) == 0 {
			continue
		}
		beforeIndex := queue[0]
		buckets[identity] = queue[1:]
		beforePaired[beforeIndex] = afterIndex
		afterPaired[afterIndex] = beforeIndex
	}

	common := make([]routingDiffCommonEntry, 0, len(after.rules))
	for beforeIndex := range before.rules {
		afterIndex := beforePaired[beforeIndex]
		if afterIndex < 0 {
			continue
		}
		changes := routingDiffRuleChanges(before.rules[beforeIndex], after.rules[afterIndex])
		common = append(common, routingDiffCommonEntry{
			beforeIndex: beforeIndex, afterIndex: afterIndex, changes: changes,
		})
	}

	// Longest increasing subsequence of after positions over common entries:
	// entries outside one maximal ordered chain were reordered.
	n := len(common)
	keep := make([]bool, n)
	if n > 0 {
		dp := make([]int, n)
		prev := make([]int, n)
		best := 0
		for i := 0; i < n; i++ {
			dp[i] = 1
			prev[i] = -1
			for j := 0; j < i; j++ {
				if common[j].afterIndex < common[i].afterIndex && dp[j]+1 > dp[i] {
					dp[i] = dp[j] + 1
					prev[i] = j
				}
			}
			if dp[i] > dp[best] {
				best = i
			}
		}
		for cursor := best; cursor >= 0; cursor = prev[cursor] {
			keep[cursor] = true
		}
	}

	addedCount := 0
	removedCount := 0
	modifiedCount := 0
	for afterIndex := range after.rules {
		if afterPaired[afterIndex] < 0 {
			addedCount++
			continue
		}
		beforeIndex := afterPaired[afterIndex]
		if len(routingDiffRuleChanges(before.rules[beforeIndex], after.rules[afterIndex])) > 0 {
			modifiedCount++
		}
	}
	for beforeIndex := range before.rules {
		if beforePaired[beforeIndex] < 0 {
			removedCount++
		}
	}

	totalChanged := addedCount + removedCount + modifiedCount
	changes := make([]RoutingDiffRuleChange, 0)
	for afterIndex := range after.rules {
		if len(changes) >= routingToolsMaxDiffEntries {
			break
		}
		rule := after.rules[afterIndex]
		beforeIndex := afterPaired[afterIndex]
		if beforeIndex < 0 {
			changes = append(changes, RoutingDiffRuleChange{
				Status: "added", ID: after.ids[afterIndex], After: routingRuleCopyPtr(rule),
				AfterIndex: afterIndex + 1,
			})
			continue
		}
		ruleChanges := routingDiffRuleChanges(before.rules[beforeIndex], rule)
		if len(ruleChanges) == 0 {
			continue
		}
		id := after.ids[afterIndex]
		if id == "" {
			id = before.ids[beforeIndex]
		}
		changes = append(changes, RoutingDiffRuleChange{
			Status: "modified", ID: id,
			Before:      routingRuleCopyPtr(before.rules[beforeIndex]),
			After:       routingRuleCopyPtr(rule),
			BeforeIndex: beforeIndex + 1, AfterIndex: afterIndex + 1,
			Changes: ruleChanges,
		})
	}
	for beforeIndex := range before.rules {
		if len(changes) >= routingToolsMaxDiffEntries {
			break
		}
		if beforePaired[beforeIndex] >= 0 {
			continue
		}
		changes = append(changes, RoutingDiffRuleChange{
			Status: "removed", ID: before.ids[beforeIndex],
			Before:      routingRuleCopyPtr(before.rules[beforeIndex]),
			BeforeIndex: beforeIndex + 1,
		})
	}

	movedCount := 0
	moved := make([]RoutingDiffMovedRule, 0)
	for index, entry := range common {
		if keep[index] {
			continue
		}
		movedCount++
		if len(moved) >= routingToolsMaxDiffEntries {
			continue
		}
		beforeRule := before.rules[entry.beforeIndex]
		afterRule := after.rules[entry.afterIndex]
		id := after.ids[entry.afterIndex]
		if id == "" {
			id = before.ids[entry.beforeIndex]
		}
		movedEntry := RoutingDiffMovedRule{
			ID:     id,
			Before: routingRuleCopyPtr(beforeRule), After: routingRuleCopyPtr(afterRule),
			BeforeIndex: entry.beforeIndex + 1, AfterIndex: entry.afterIndex + 1,
		}
		if len(entry.changes) > 0 {
			movedEntry.Changes = append([]string(nil), entry.changes...)
		}
		moved = append(moved, movedEntry)
	}

	directory := ruleSetDirectory()
	beforeLive, _, err := loadRoutingTestRuleSets(directory, before.ruleSets)
	if err != nil {
		return RoutingDiffResult{}, err
	}
	afterLive, _, err := loadRoutingTestRuleSets(directory, after.ruleSets)
	if err != nil {
		return RoutingDiffResult{}, err
	}
	beforeScan := scanRoutingConflicts(before.rules, beforeLive)
	afterScan := scanRoutingConflicts(after.rules, afterLive)
	beforeConflictIDs := make(map[string]struct{}, len(beforeScan.stored))
	for _, conflict := range beforeScan.stored {
		beforeConflictIDs[conflict.ID] = struct{}{}
	}
	afterConflictIDs := make(map[string]struct{}, len(afterScan.stored))
	for _, conflict := range afterScan.stored {
		afterConflictIDs[conflict.ID] = struct{}{}
	}
	newConflicts := make([]RoutingConflict, 0)
	newCount := 0
	for _, conflict := range afterScan.stored {
		if _, existed := beforeConflictIDs[conflict.ID]; existed {
			continue
		}
		newCount++
		if len(newConflicts) < routingToolsMaxDiffConflictDetails {
			newConflicts = append(newConflicts, conflict)
		}
	}
	resolvedConflicts := make([]RoutingConflict, 0)
	resolvedCount := 0
	for _, conflict := range beforeScan.stored {
		if _, remains := afterConflictIDs[conflict.ID]; remains {
			continue
		}
		resolvedCount++
		if len(resolvedConflicts) < routingToolsMaxDiffConflictDetails {
			resolvedConflicts = append(resolvedConflicts, conflict)
		}
	}
	conflictDelta := RoutingDiffConflictDelta{
		Before:            beforeScan.counts,
		After:             afterScan.counts,
		NewCount:          newCount,
		ResolvedCount:     resolvedCount,
		NewConflicts:      newConflicts,
		ResolvedConflicts: resolvedConflicts,
		Truncated: beforeScan.truncated || afterScan.truncated ||
			newCount > routingToolsMaxDiffConflictDetails ||
			resolvedCount > routingToolsMaxDiffConflictDetails,
	}

	return RoutingDiffResult{
		BeforeSource:           before.source,
		AfterSource:            after.source,
		Before:                 routingDiffSummary(before),
		After:                  routingDiffSummary(after),
		Rules:                  changes,
		AddedCount:             addedCount,
		RemovedCount:           removedCount,
		ModifiedCount:          modifiedCount,
		RulesTruncated:         totalChanged > routingToolsMaxDiffEntries,
		Moved:                  moved,
		MovedCount:             movedCount,
		MovedTruncated:         movedCount > routingToolsMaxDiffEntries,
		Reordered:              movedCount > 0,
		MatchOrderChanged:      !routingStringSlicesEqual(before.order, after.order),
		DefaultOutboundChanged: before.defaultOutbound != after.defaultOutbound,
		Conflicts:              conflictDelta,
	}, nil
}

func routingDiffRuleChanges(before, after RoutingRule) []string {
	changes := make([]string, 0, 4)
	if before.MatchType != after.MatchType {
		changes = append(changes, "match_type")
	}
	if before.Value != after.Value {
		changes = append(changes, "value")
	}
	if before.Outbound != after.Outbound {
		changes = append(changes, "outbound")
	}
	if before.Disabled != after.Disabled {
		changes = append(changes, "disabled")
	}
	return changes
}

func routingDiffSummary(config resolvedRoutingConfig) RoutingDiffSummary {
	enabled := 0
	disabled := 0
	for _, rule := range config.rules {
		if rule.Disabled {
			disabled++
		} else {
			enabled++
		}
	}
	return RoutingDiffSummary{
		RuleCount:    len(config.rules),
		EnabledCount: enabled, DisabledCount: disabled,
		RuleSetCount:    len(config.ruleSets),
		MatchOrder:      append([]string{}, config.order...),
		DefaultOutbound: config.defaultOutbound,
	}
}

func routingStringSlicesEqual(left, right []string) bool {
	if len(left) != len(right) {
		return false
	}
	for index := range left {
		if left[index] != right[index] {
			return false
		}
	}
	return true
}
