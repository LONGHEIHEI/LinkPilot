package services

import (
	"errors"
	"reflect"
	"strconv"
	"strings"
	"testing"
)

func newRoutingToolsService(t *testing.T) (*SettingsService, *RoutingRuleService) {
	t.Helper()
	t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
	settings := NewSettingsService()
	return settings, NewRoutingRuleService(settings, NewAdapterService(settings), nil)
}

func requireRoutingToolsInputError(t *testing.T, err error) {
	t.Helper()
	var inputErr *RoutingToolsInputError
	if !errors.As(err, &inputErr) {
		t.Fatalf("expected RoutingToolsInputError, got %T: %v", err, err)
	}
}

func conflictByKind(t *testing.T, conflicts []RoutingConflict, kind, code string) RoutingConflict {
	t.Helper()
	for _, conflict := range conflicts {
		if conflict.Kind == kind && conflict.Code == code {
			return conflict
		}
	}
	t.Fatalf("missing conflict kind=%s code=%s in %#v", kind, code, conflicts)
	return RoutingConflict{}
}

func TestRoutingAnalyzeSavedLegacyPriority(t *testing.T) {
	_, service := newRoutingToolsService(t)
	if _, err := service.SaveOrdered([]RoutingRule{
		{MatchType: MatchDomain, Value: "example.com", Outbound: "direct"},
		{MatchType: MatchProcess, Value: "chrome.exe", Outbound: "aggregation"},
		{MatchType: MatchIP, Value: "203.0.113.0/24", Outbound: "reject"},
	}, []string{MatchProcess, MatchDomain, MatchIP}); err != nil {
		t.Fatal(err)
	}

	result, err := service.Analyze(RoutingAnalyzeRequest{})
	if err != nil {
		t.Fatal(err)
	}
	if result.ConfigSource != "saved" {
		t.Fatalf("config_source = %q", result.ConfigSource)
	}
	if !reflect.DeepEqual(result.MatchOrder, []string{MatchProcess, MatchDomain, MatchIP}) {
		t.Fatalf("match_order = %#v", result.MatchOrder)
	}
	if result.DefaultOutbound != "aggregation" {
		t.Fatalf("default_outbound = %q", result.DefaultOutbound)
	}
	if len(result.Rules) != 3 {
		t.Fatalf("rules = %#v", result.Rules)
	}
	wantOrder := []struct {
		matchType string
		priority  int
	}{
		{MatchProcess, 2},
		{MatchDomain, 1},
		{MatchIP, 0},
	}
	for index, want := range wantOrder {
		entry := result.Rules[index]
		if entry.Index != index+1 || entry.Rule.MatchType != want.matchType || entry.Priority != want.priority || !entry.Evaluated {
			t.Fatalf("rule %d = %+v, want %+v", index, entry, want)
		}
		if entry.ConflictIDs == nil {
			t.Fatalf("rule %d conflict_ids must be an empty array, not null", index)
		}
	}
	if result.Conflicts == nil || len(result.Conflicts) != 0 || result.ConflictCounts.Total != 0 {
		t.Fatalf("unexpected conflicts: %#v %+v", result.Conflicts, result.ConflictCounts)
	}
	if result.RuleSets == nil {
		t.Fatal("rule_sets must be an empty array, not null")
	}

	// A config object without any override fields still reflects the saved
	// configuration rather than a draft.
	result, err = service.Analyze(RoutingAnalyzeRequest{Config: &RoutingConfigInput{}})
	if err != nil || result.ConfigSource != "saved" {
		t.Fatalf("empty config should use saved source: %+v %v", result, err)
	}
}

func TestRoutingAnalyzeConflictsAndDeterministicIDs(t *testing.T) {
	_, service := newRoutingToolsService(t)
	order := []string{MatchProcess, MatchDomain, MatchIP}

	t.Run("duplicate different outbound", func(t *testing.T) {
		rules := []RoutingRule{
			{MatchType: MatchDomain, Value: "Dup.Example", Outbound: "direct"},
			{MatchType: MatchDomain, Value: "dup.example", Outbound: "reject"},
		}
		result, err := service.Analyze(RoutingAnalyzeRequest{Config: &RoutingConfigInput{
			Rules: &rules, MatchOrder: &order,
		}})
		if err != nil {
			t.Fatal(err)
		}
		if result.ConfigSource != "draft" || len(result.Rules) != 2 {
			t.Fatalf("unexpected draft result: %+v", result)
		}
		conflict := conflictByKind(t, result.Conflicts, "duplicate", "duplicate_different_outbound")
		if conflict.Severity != "error" || conflict.Resolution != "remove_or_match_outbound" {
			t.Fatalf("unexpected duplicate severity/resolution: %+v", conflict)
		}
		if conflict.RuleIndex != 2 || conflict.OtherRuleIndex != 1 ||
			conflict.Outbound != "reject" || conflict.OtherOutbound != "direct" {
			t.Fatalf("unexpected duplicate indexes/outbounds: %+v", conflict)
		}
		if conflict.Rule == nil || conflict.OtherRule == nil || conflict.Rule.Value != "dup.example" {
			t.Fatalf("duplicate descriptors missing: %+v", conflict)
		}
		if !strings.HasPrefix(conflict.ID, "c-") || len(conflict.ID) != 18 {
			t.Fatalf("unexpected conflict id: %q", conflict.ID)
		}
		if len(result.Conflicts) != 1 {
			t.Fatalf("exactly one conflict expected: %#v", result.Conflicts)
		}
		if result.ConflictCounts.Total != 1 || result.ConflictCounts.ErrorCount != 1 || result.ConflictCounts.DuplicateCount != 1 {
			t.Fatalf("unexpected counts: %+v", result.ConflictCounts)
		}
		if !reflect.DeepEqual(result.Rules[0].ConflictIDs, []string{conflict.ID}) ||
			!reflect.DeepEqual(result.Rules[1].ConflictIDs, []string{conflict.ID}) {
			t.Fatalf("rule conflict ids not linked: %+v", result.Rules)
		}

		again, err := service.Analyze(RoutingAnalyzeRequest{Config: &RoutingConfigInput{
			Rules: &rules, MatchOrder: &order,
		}})
		if err != nil {
			t.Fatal(err)
		}
		if !reflect.DeepEqual(again.Conflicts, result.Conflicts) {
			t.Fatalf("conflict scan is not deterministic:\n%#v\n%#v", result.Conflicts, again.Conflicts)
		}
	})

	t.Run("duplicate same outbound", func(t *testing.T) {
		rules := []RoutingRule{
			{MatchType: MatchDomain, Value: "same.example", Outbound: "direct"},
			{MatchType: MatchDomain, Value: "same.example", Outbound: "direct"},
		}
		result, err := service.Analyze(RoutingAnalyzeRequest{Config: &RoutingConfigInput{
			Rules: &rules, MatchOrder: &order,
		}})
		if err != nil {
			t.Fatal(err)
		}
		conflict := conflictByKind(t, result.Conflicts, "duplicate", "duplicate_same_outbound")
		if conflict.Severity != "warning" || conflict.Resolution != "remove_duplicate" {
			t.Fatalf("unexpected duplicate: %+v", conflict)
		}
	})

	t.Run("shadowed by earlier higher priority rule", func(t *testing.T) {
		rules := []RoutingRule{
			{MatchType: MatchDomain, Value: "child.parent.example", Outbound: "reject", Priority: 5},
			{MatchType: MatchDomain, Value: "parent.example", Outbound: "direct", Priority: 10},
		}
		result, err := service.Analyze(RoutingAnalyzeRequest{Config: &RoutingConfigInput{Rules: &rules}})
		if err != nil {
			t.Fatal(err)
		}
		if result.Rules[0].Rule.Value != "parent.example" || result.Rules[1].Rule.Value != "child.parent.example" {
			t.Fatalf("canonical priority ordering lost: %+v", result.Rules)
		}
		conflict := conflictByKind(t, result.Conflicts, "shadowed", "shadowed_by_earlier")
		if conflict.Severity != "error" || conflict.Resolution != "remove_or_reorder" {
			t.Fatalf("unexpected shadowed conflict: %+v", conflict)
		}
		if conflict.RuleIndex != 2 || conflict.OtherRuleIndex != 1 {
			t.Fatalf("shadowed indexes = %d/%d", conflict.RuleIndex, conflict.OtherRuleIndex)
		}
		if result.ConflictCounts.ShadowedCount != 1 || result.ConflictCounts.ErrorCount != 1 {
			t.Fatalf("unexpected counts: %+v", result.ConflictCounts)
		}
	})

	t.Run("overlap different and same outbound", func(t *testing.T) {
		rules := []RoutingRule{
			{MatchType: MatchDomain, Value: "over.example", Outbound: "direct", Priority: 3},
			{MatchType: MatchDomain, Value: "api.over.example", Outbound: "aggregation", Priority: 3},
		}
		result, err := service.Analyze(RoutingAnalyzeRequest{Config: &RoutingConfigInput{Rules: &rules}})
		if err != nil {
			t.Fatal(err)
		}
		// The narrower child sorts first, so the pair is an overlap rather
		// than a parent shadowing its child.
		if result.Rules[0].Rule.Value != "api.over.example" || result.Rules[1].Rule.Value != "over.example" {
			t.Fatalf("narrower domain should sort first: %+v", result.Rules)
		}
		conflict := conflictByKind(t, result.Conflicts, "overlap", "overlap_different_outbound")
		if conflict.Severity != "warning" || conflict.Resolution != "reorder_or_narrow" {
			t.Fatalf("unexpected overlap conflict: %+v", conflict)
		}
		if conflict.RuleIndex != 2 || conflict.OtherRuleIndex != 1 ||
			conflict.Outbound != "direct" || conflict.OtherOutbound != "aggregation" {
			t.Fatalf("unexpected overlap indexes: %+v", conflict)
		}

		same := []RoutingRule{
			{MatchType: MatchDomain, Value: "over.example", Outbound: "direct", Priority: 3},
			{MatchType: MatchDomain, Value: "api.over.example", Outbound: "direct", Priority: 3},
		}
		result, err = service.Analyze(RoutingAnalyzeRequest{Config: &RoutingConfigInput{Rules: &same}})
		if err != nil {
			t.Fatal(err)
		}
		conflict = conflictByKind(t, result.Conflicts, "overlap", "redundant_same_outbound")
		if conflict.Severity != "info" || conflict.Resolution != "merge_or_remove" {
			t.Fatalf("unexpected same-outbound overlap: %+v", conflict)
		}
		if result.ConflictCounts.OverlapCount != 1 || result.ConflictCounts.InfoCount != 1 {
			t.Fatalf("unexpected counts: %+v", result.ConflictCounts)
		}
	})

	t.Run("disabled rules are not evaluated or conflicted", func(t *testing.T) {
		rules := []RoutingRule{
			{MatchType: MatchDomain, Value: "off.example", Outbound: "direct", Disabled: true},
			{MatchType: MatchDomain, Value: "off.example", Outbound: "reject"},
			{MatchType: MatchDomain, Value: "shown.example", Outbound: "direct"},
			{MatchType: MatchDomain, Value: "shown.example", Outbound: "reject"},
		}
		result, err := service.Analyze(RoutingAnalyzeRequest{Config: &RoutingConfigInput{
			Rules: &rules, MatchOrder: &order,
		}})
		if err != nil {
			t.Fatal(err)
		}
		if result.ConflictCounts.Total != 1 || result.ConflictCounts.DuplicateCount != 1 {
			t.Fatalf("disabled rule conflicts should be skipped: %+v", result.ConflictCounts)
		}
		sawDisabled := false
		for _, entry := range result.Rules {
			if entry.Rule.Disabled {
				sawDisabled = true
				if entry.Evaluated {
					t.Fatalf("disabled rule marked evaluated: %+v", entry)
				}
			}
		}
		if !sawDisabled {
			t.Fatalf("disabled rule missing from analysis: %+v", result.Rules)
		}
	})
}

func TestRoutingAnalyzeValidationAndTruncationCaps(t *testing.T) {
	_, service := newRoutingToolsService(t)
	order := []string{MatchProcess, MatchDomain, MatchIP}

	badOrder := []string{MatchDomain, MatchDomain}
	_, err := service.Analyze(RoutingAnalyzeRequest{Config: &RoutingConfigInput{MatchOrder: &badOrder}})
	requireRoutingToolsInputError(t, err)

	emptyOrder := []string{}
	_, err = service.Analyze(RoutingAnalyzeRequest{Config: &RoutingConfigInput{MatchOrder: &emptyOrder}})
	requireRoutingToolsInputError(t, err)

	invalidRule := []RoutingRule{{MatchType: MatchDomain, Value: "not a domain/", Outbound: "direct"}}
	_, err = service.Analyze(RoutingAnalyzeRequest{Config: &RoutingConfigInput{Rules: &invalidRule}})
	requireRoutingToolsInputError(t, err)

	tooMany := make([]RoutingRule, RoutingToolsMaxRules+1)
	for index := range tooMany {
		tooMany[index] = RoutingRule{MatchType: MatchDomain, Value: "cap.example", Outbound: "direct"}
	}
	_, err = service.Analyze(RoutingAnalyzeRequest{Config: &RoutingConfigInput{Rules: &tooMany}})
	requireRoutingToolsInputError(t, err)

	_, err = service.Analyze(RoutingAnalyzeRequest{Config: &RoutingConfigInput{Rules: &tooMany, MatchOrder: &order}})
	requireRoutingToolsInputError(t, err)

	emptyRules := []RoutingRule{}
	result, err := service.Analyze(RoutingAnalyzeRequest{Config: &RoutingConfigInput{
		Rules: &emptyRules, MatchOrder: &order,
	}})
	if err != nil {
		t.Fatal(err)
	}
	if result.ConfigSource != "draft" || len(result.Rules) != 0 || result.Rules == nil {
		t.Fatalf("empty draft rules should be an empty evaluated list: %+v", result)
	}
}

func TestRoutingAnalyzeConflictDetailsTruncated(t *testing.T) {
	_, service := newRoutingToolsService(t)
	order := []string{MatchProcess, MatchDomain, MatchIP}
	rules := make([]RoutingRule, 0, 40)
	for index := 0; index < 40; index++ {
		rules = append(rules,
			RoutingRule{MatchType: MatchDomain, Value: "same.example", Outbound: "direct"},
			RoutingRule{MatchType: MatchDomain, Value: "same.example", Outbound: "reject"},
		)
	}
	result, err := service.Analyze(RoutingAnalyzeRequest{Config: &RoutingConfigInput{
		Rules: &rules, MatchOrder: &order,
	}})
	if err != nil {
		t.Fatal(err)
	}
	if !result.ConflictsTruncated || len(result.Conflicts) != RoutingToolsMaxConflicts {
		t.Fatalf("detail cap not applied: truncated=%v len=%d", result.ConflictsTruncated, len(result.Conflicts))
	}
	if result.ConflictCounts.Total <= RoutingToolsMaxConflicts || result.ConflictCounts.DuplicateCount <= RoutingToolsMaxConflicts {
		t.Fatalf("counts stopped at the detail cap: %+v", result.ConflictCounts)
	}
	for _, entry := range result.Rules {
		for _, id := range entry.ConflictIDs {
			if len(entry.ConflictIDs) == 0 || id == "" {
				t.Fatalf("unexpected empty conflict id: %+v", entry)
			}
		}
	}
}

func TestRoutingAnalyzeRuleSetOverlapAndStatuses(t *testing.T) {
	_, service := newRoutingToolsService(t)
	high := RuleSet{ID: "high", Name: "High list", URL: "https://example.com/high", Outbound: "direct", Priority: 10}
	low := RuleSet{ID: "low", Name: "Low list", URL: "https://example.com/low", Outbound: "reject", Priority: 5}
	disabled := RuleSet{ID: "off", Name: "Disabled list", URL: "https://example.com/off", Outbound: "aggregation", Priority: 3, Disabled: true}
	missing := RuleSet{ID: "missing", Name: "Missing list", URL: "https://example.com/missing", Outbound: "aggregation", Priority: 1}
	writeRoutingTestSource(t, ruleSetDirectory(), high, `{"version":3,"rules":[{"domain_suffix":["example.com"]}]}`)
	writeRoutingTestSource(t, ruleSetDirectory(), low, `{"version":3,"rules":[{"domain_suffix":["api.example.com"]}]}`)
	writeRoutingTestSource(t, ruleSetDirectory(), disabled, `{"version":3,"rules":[{"domain":["off.example"]}]}`)
	sets := []RuleSet{disabled, low, missing, high}
	order := []string{MatchProcess, MatchDomain, MatchIP}

	result, err := service.Analyze(RoutingAnalyzeRequest{Config: &RoutingConfigInput{
		RuleSets: &sets, MatchOrder: &order,
	}})
	if err != nil {
		t.Fatal(err)
	}
	if result.ConfigSource != "draft" {
		t.Fatalf("config_source = %q", result.ConfigSource)
	}
	if len(result.RuleSets) != 4 {
		t.Fatalf("rule_sets = %#v", result.RuleSets)
	}
	// Live sets are ordered by descending priority while inactive sets keep
	// their configured order so the UI can still explain why they are skipped.
	if result.RuleSets[0].ID != "high" || !result.RuleSets[0].Evaluated || result.RuleSets[0].Status != "active" || result.RuleSets[0].EvaluationOrder != 1 {
		t.Fatalf("first live set = %+v", result.RuleSets[0])
	}
	if result.RuleSets[1].ID != "low" || result.RuleSets[1].EvaluationOrder != 2 || !result.RuleSets[1].Evaluated {
		t.Fatalf("second live set = %+v", result.RuleSets[1])
	}
	statusByID := map[string]RoutingRuleSetAnalysisEntry{}
	for _, entry := range result.RuleSets {
		statusByID[entry.ID] = entry
	}
	if entry := statusByID["off"]; entry.Evaluated || entry.Status != "disabled" || !entry.Disabled {
		t.Fatalf("disabled set = %+v", entry)
	}
	if entry := statusByID["missing"]; entry.Evaluated || entry.Status != "not_downloaded" || entry.Disabled {
		t.Fatalf("missing set = %+v", entry)
	}

	if len(result.Conflicts) != 1 {
		t.Fatalf("expected one rule-set overlap: %#v", result.Conflicts)
	}
	conflict := result.Conflicts[0]
	if conflict.Kind != "rule_set_overlap" || conflict.Code != "rule_set_shadowed" || conflict.Severity != "warning" ||
		conflict.Resolution != "reorder_or_remove" {
		t.Fatalf("unexpected rule-set conflict: %+v", conflict)
	}
	if conflict.RuleSetID != "low" || conflict.RuleSetName != "Low list" || conflict.RuleSetPriority != 5 ||
		conflict.OtherRuleSetID != "high" || conflict.OtherRuleSetName != "High list" || conflict.OtherRuleSetPriority != 10 {
		t.Fatalf("unexpected rule-set attribution: %+v", conflict)
	}
	if conflict.EntryKind != "domain_suffix" || conflict.EntryValue != "api.example.com" ||
		conflict.OtherEntryKind != "domain_suffix" || conflict.OtherEntryValue != "example.com" {
		t.Fatalf("unexpected rule-set descriptor: %+v", conflict)
	}
	if conflict.Outbound != "reject" || conflict.OtherOutbound != "direct" {
		t.Fatalf("unexpected rule-set outbounds: %+v", conflict)
	}
	if result.ConflictCounts.RuleSetOverlapCount != 1 || result.ConflictCounts.WarningCount != 1 {
		t.Fatalf("unexpected counts: %+v", result.ConflictCounts)
	}

	sameOutbound := []RuleSet{high, {ID: "low", Name: "Low list", URL: "https://example.com/low", Outbound: "direct", Priority: 5}}
	result, err = service.Analyze(RoutingAnalyzeRequest{Config: &RoutingConfigInput{RuleSets: &sameOutbound}})
	if err != nil {
		t.Fatal(err)
	}
	if len(result.Conflicts) != 0 {
		t.Fatalf("same-outbound rule sets must not conflict: %#v", result.Conflicts)
	}

	keyword := RuleSet{ID: "kw", Name: "Keyword list", URL: "https://example.com/kw", Outbound: "aggregation", Priority: 2}
	writeRoutingTestSource(t, ruleSetDirectory(), keyword, `{"version":3,"rules":[{"domain_keyword":["example"]}]}`)
	opaque := []RuleSet{high, keyword}
	result, err = service.Analyze(RoutingAnalyzeRequest{Config: &RoutingConfigInput{RuleSets: &opaque}})
	if err != nil {
		t.Fatal(err)
	}
	if len(result.Conflicts) != 0 {
		t.Fatalf("non-conservative descriptors must not be reported as conflicts: %#v", result.Conflicts)
	}
}

func TestRoutingSimulateURLProcessTraceAndNoPersistence(t *testing.T) {
	settings, service := newRoutingToolsService(t)
	order := []string{MatchProcess, MatchDomain, MatchIP}
	rules := []RoutingRule{
		{MatchType: MatchDomain, Value: "example.com", Outbound: "direct"},
		{MatchType: MatchDomain, Value: "api.example.com", Outbound: "reject"},
		{MatchType: MatchProcess, Value: "chrome.exe", Outbound: "aggregation"},
		{MatchType: MatchIP, Value: "203.0.113.0/24", Outbound: "reject"},
	}
	config := &RoutingConfigInput{Rules: &rules, MatchOrder: &order}

	result, err := service.Simulate(RoutingSimulateRequest{
		Config: config,
		Input: RoutingTestMatchInput{
			Domain:      "https://API.Example.com:8443/some/path?x=1",
			ProcessName: `C:\Program Files\Google\Chrome\Application\chrome.exe`,
		},
	})
	if err != nil {
		t.Fatal(err)
	}
	if result.ConfigSource != "draft" || !result.Matched || result.MatchedBy != "rule" || result.Outbound != "aggregation" {
		t.Fatalf("unexpected simulate result: %+v", result)
	}
	if result.NormalizedInput.Domain != "api.example.com" || result.NormalizedInput.ProcessName != "chrome.exe" ||
		result.NormalizedInput.IP != "" || result.NormalizedInput.Port == nil || *result.NormalizedInput.Port != 8443 {
		t.Fatalf("unexpected normalized input: %+v", result.NormalizedInput)
	}
	if result.Rule == nil || result.Rule.MatchType != MatchProcess || result.RuleIndex != 1 {
		t.Fatalf("process rule should win: %+v", result)
	}
	if len(result.Steps) != 1 || result.Steps[0].Kind != "rule" || result.Steps[0].Outcome != "matched" ||
		result.Steps[0].RuleIndex != 1 || result.Steps[0].Outbound != "aggregation" || result.Steps[0].Rule == nil {
		t.Fatalf("unexpected trace: %#v", result.Steps)
	}

	// Domain-only URL input exercises port filling and host normalization
	// without any process match.
	result, err = service.Simulate(RoutingSimulateRequest{
		Config: config,
		Input:  RoutingTestMatchInput{Domain: "https://api.example.com:8443/x"},
	})
	if err != nil {
		t.Fatal(err)
	}
	if !result.Matched || result.Outbound != "reject" || result.Rule == nil || result.Rule.MatchType != MatchDomain ||
		result.RuleIndex != 2 || result.NormalizedInput.Port == nil || *result.NormalizedInput.Port != 8443 {
		t.Fatalf("unexpected domain simulate result: %+v", result)
	}

	// A URL whose host is an IP feeds the IP dimension instead of the domain
	// dimension, and its port still fills the optional port field.
	result, err = service.Simulate(RoutingSimulateRequest{
		Config: config,
		Input:  RoutingTestMatchInput{Domain: "http://203.0.113.7:8080/x"},
	})
	if err != nil {
		t.Fatal(err)
	}
	if result.NormalizedInput.IP != "203.0.113.7" || result.NormalizedInput.Domain != "" ||
		result.NormalizedInput.Port == nil || *result.NormalizedInput.Port != 8080 {
		t.Fatalf("IP URL normalization failed: %+v", result.NormalizedInput)
	}
	if !result.Matched || result.Outbound != "reject" || result.Rule == nil || result.Rule.MatchType != MatchIP {
		t.Fatalf("IP URL should match IP rule: %+v", result)
	}

	// Read-only tools must never persist draft rules or order.
	if saved := settings.Get(); len(saved.RoutingRules) != 0 || len(saved.RoutingMatchOrder) != 0 {
		t.Fatalf("simulation persisted a draft: %+v", saved.RoutingRules)
	}
}

func TestRoutingSimulateTraceCarveOutBlockedRuleSetAndDefault(t *testing.T) {
	_, service := newRoutingToolsService(t)
	order := []string{MatchProcess, MatchDomain, MatchIP}
	high := RuleSet{ID: "high", Name: "High list", URL: "https://example.com/high", Outbound: "direct", Priority: 1}
	low := RuleSet{ID: "low", Name: "Low list", URL: "https://example.com/low", Outbound: "aggregation", Priority: 0}
	highPriority := high
	highPriority.Priority = 5
	writeRoutingTestSource(t, ruleSetDirectory(), high, `{"version":3,"rules":[{"domain_suffix":["example.com"]}]}`)
	writeRoutingTestSource(t, ruleSetDirectory(), low, `{"version":3,"rules":[{"domain_suffix":["example.com"]}]}`)
	writeRoutingTestSource(t, ruleSetDirectory(), highPriority, `{"version":3,"rules":[{"domain_suffix":["example.com"]}]}`)

	rules := []RoutingRule{{MatchType: MatchDomain, Value: "api.example.com", Outbound: "reject"}}
	sets := []RuleSet{low, high}
	result, err := service.Simulate(RoutingSimulateRequest{
		Config: &RoutingConfigInput{Rules: &rules, RuleSets: &sets, MatchOrder: &order},
		Input:  RoutingTestMatchInput{Domain: "api.example.com"},
	})
	if err != nil {
		t.Fatal(err)
	}
	if !result.Matched || result.MatchedBy != "rule" || result.Outbound != "reject" ||
		result.RuleSetID != "" || result.Rule == nil || result.RuleIndex != 1 {
		t.Fatalf("manual carve-out should win: %+v", result)
	}
	if len(result.Steps) != 3 {
		t.Fatalf("expected three trace steps, got %#v", result.Steps)
	}
	carve := result.Steps[0]
	if carve.Kind != "rule_set" || carve.Outcome != "carved_out_by_manual_rule" ||
		carve.RuleSetID != "high" || carve.Outbound != "direct" ||
		carve.EntryKind != "domain_suffix" || carve.EntryValue != "example.com" ||
		carve.BlockedByRuleIndex != 1 || carve.Sequence != 1 {
		t.Fatalf("unexpected carve-out step: %+v", carve)
	}
	blocked := result.Steps[1]
	if blocked.Kind != "rule_set" || blocked.Outcome != "blocked_by_higher_rule_set" ||
		blocked.RuleSetID != "low" || blocked.Outbound != "aggregation" ||
		blocked.BlockedByRuleSetIndex != 1 || blocked.BlockedByRuleSetID != "high" ||
		blocked.BlockedByRuleSetName != "High list" || blocked.Sequence != 2 {
		t.Fatalf("unexpected blocked step: %+v", blocked)
	}
	matched := result.Steps[2]
	if matched.Kind != "rule" || matched.Outcome != "matched" || matched.RuleIndex != 1 ||
		matched.Outbound != "reject" || matched.Rule == nil || matched.Sequence != 3 {
		t.Fatalf("unexpected rule step: %+v", matched)
	}

	// A higher-priority set outranks the manual carve-out threshold and
	// becomes the first effective match.
	sets = []RuleSet{highPriority}
	result, err = service.Simulate(RoutingSimulateRequest{
		Config: &RoutingConfigInput{Rules: &rules, RuleSets: &sets, MatchOrder: &order},
		Input:  RoutingTestMatchInput{Domain: "api.example.com"},
	})
	if err != nil {
		t.Fatal(err)
	}
	if !result.Matched || result.MatchedBy != "rule_set" || result.Outbound != "direct" ||
		result.RuleSetID != "high" || result.Rule != nil || len(result.Steps) != 1 {
		t.Fatalf("higher priority set should match: %+v", result)
	}
	if step := result.Steps[0]; step.Kind != "rule_set" || step.Outcome != "matched" ||
		step.RuleSetID != "high" || step.EntryKind != "domain_suffix" || step.EntryValue != "example.com" {
		t.Fatalf("unexpected rule-set match step: %+v", step)
	}

	// Empty config falls through to the configured default outbound.
	emptyRules := []RoutingRule{}
	emptySets := []RuleSet{}
	defaultOutbound := "reject"
	result, err = service.Simulate(RoutingSimulateRequest{
		Config: &RoutingConfigInput{
			Rules: &emptyRules, RuleSets: &emptySets, MatchOrder: &order,
			DefaultOutbound: &defaultOutbound,
		},
		Input: RoutingTestMatchInput{Domain: "unmatched.example"},
	})
	if err != nil {
		t.Fatal(err)
	}
	if result.Matched || result.MatchedBy != "default" || result.Outbound != "reject" ||
		result.DefaultOutbound != "reject" || len(result.Steps) != 1 {
		t.Fatalf("unexpected default result: %+v", result)
	}
	step := result.Steps[0]
	if step.Kind != "default" || step.Outcome != "default" || step.Outbound != "reject" || step.Sequence != 1 {
		t.Fatalf("unexpected default step: %+v", step)
	}
}

func TestRoutingSimulateMatchesTestMatchOnSavedConfig(t *testing.T) {
	_, service := newRoutingToolsService(t)
	if _, err := service.SaveOrdered([]RoutingRule{
		{MatchType: MatchDomain, Value: "example.com", Outbound: "direct"},
		{MatchType: MatchDomain, Value: "api.example.com", Outbound: "reject"},
		{MatchType: MatchProcess, Value: "chrome.exe", Outbound: "aggregation"},
		{MatchType: MatchIP, Value: "203.0.113.0/24", Outbound: "reject"},
	}, []string{MatchProcess, MatchDomain, MatchIP}); err != nil {
		t.Fatal(err)
	}
	inputs := []RoutingTestMatchInput{
		{Domain: "api.example.com"},
		{Domain: "www.example.com", ProcessName: "chrome.exe"},
		{IP: "203.0.113.9"},
		{Domain: "unmatched.example"},
		{ProcessName: "other.exe"},
	}
	for _, input := range inputs {
		want, err := service.TestMatch(input)
		if err != nil {
			t.Fatal(err)
		}
		got, err := service.Simulate(RoutingSimulateRequest{Input: input})
		if err != nil {
			t.Fatal(err)
		}
		if got.ConfigSource != "saved" {
			t.Fatalf("config_source = %q", got.ConfigSource)
		}
		if !reflect.DeepEqual(got.RoutingTestMatchResult, want) {
			t.Fatalf("simulate diverged from testMatch for %+v:\n got %#v\nwant %#v", input, got.RoutingTestMatchResult, want)
		}
	}
}

func TestRoutingSimulateInputValidation(t *testing.T) {
	_, service := newRoutingToolsService(t)
	order := []string{MatchProcess, MatchDomain, MatchIP}
	rules := []RoutingRule{}
	config := &RoutingConfigInput{Rules: &rules, MatchOrder: &order}
	port8444 := 8444
	ipMismatch := "203.0.113.8"
	portOutOfRange := 70000
	longURL := "https://example.com/" + strings.Repeat("a", 2048)

	cases := []struct {
		name  string
		input RoutingTestMatchInput
	}{
		{"empty", RoutingTestMatchInput{}},
		{"non http scheme", RoutingTestMatchInput{Domain: "ftp://example.com"}},
		{"credentials", RoutingTestMatchInput{Domain: "https://user:demo-password@example.com"}},
		{"missing host", RoutingTestMatchInput{Domain: "http:///path"}},
		{"too long url", RoutingTestMatchInput{Domain: longURL}},
		{"url port mismatch", RoutingTestMatchInput{Domain: "https://example.com:8443/x", Port: &port8444}},
		{"url ip mismatch", RoutingTestMatchInput{Domain: "https://203.0.113.7/x", IP: ipMismatch}},
		{"process trailing slash", RoutingTestMatchInput{ProcessName: `C:\Program Files\Chrome\`}},
		{"process colon basename", RoutingTestMatchInput{ProcessName: `C:\dir\bad:name.exe`}},
		{"process control char", RoutingTestMatchInput{ProcessName: "bad\x01.exe"}},
		{"port out of range", RoutingTestMatchInput{Domain: "example.com", Port: &portOutOfRange}},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			_, err := service.Simulate(RoutingSimulateRequest{Config: config, Input: tc.input})
			requireRoutingToolsInputError(t, err)
		})
	}

	// Forward-slash paths and matching explicit URL/IP fields are accepted.
	result, err := service.Simulate(RoutingSimulateRequest{
		Config: config,
		Input:  RoutingTestMatchInput{ProcessName: "/opt/app/chrome.exe", Domain: "https://203.0.113.7:8443/x", IP: "203.0.113.7"},
	})
	if err != nil {
		t.Fatal(err)
	}
	if result.NormalizedInput.ProcessName != "chrome.exe" || result.NormalizedInput.IP != "203.0.113.7" ||
		result.NormalizedInput.Domain != "" || result.NormalizedInput.Port == nil || *result.NormalizedInput.Port != 8443 {
		t.Fatalf("unexpected normalized input: %+v", result.NormalizedInput)
	}
}

func TestRoutingDiffPairingModificationAndReorder(t *testing.T) {
	_, service := newRoutingToolsService(t)
	orderProcessDomainIP := []string{MatchProcess, MatchDomain, MatchIP}
	orderProcessIPDomain := []string{MatchProcess, MatchIP, MatchDomain}

	if _, err := service.SaveOrdered([]RoutingRule{
		{MatchType: MatchDomain, Value: "example.com", Outbound: "direct"},
		{MatchType: MatchIP, Value: "10.0.0.0/8", Outbound: "aggregation"},
	}, orderProcessDomainIP); err != nil {
		t.Fatal(err)
	}

	t.Run("saved before vs reordered draft after", func(t *testing.T) {
		afterRules := []RoutingDiffRule{
			{MatchType: MatchDomain, Value: "example.com", Outbound: "direct"},
			{MatchType: MatchIP, Value: "10.0.0.0/8", Outbound: "aggregation"},
		}
		result, err := service.Diff(RoutingDiffRequest{
			After: &RoutingDiffConfigInput{Rules: &afterRules, MatchOrder: &orderProcessIPDomain},
		})
		if err != nil {
			t.Fatal(err)
		}
		if result.BeforeSource != "saved" || result.AfterSource != "draft" {
			t.Fatalf("sources = %q/%q", result.BeforeSource, result.AfterSource)
		}
		if result.AddedCount != 0 || result.RemovedCount != 0 || result.ModifiedCount != 0 || len(result.Rules) != 0 {
			t.Fatalf("rule order change should not count as edit: %+v", result)
		}
		if !result.Reordered || result.MovedCount != 1 || result.MovedTruncated || len(result.Moved) != 1 {
			t.Fatalf("unexpected moved fields: %+v", result)
		}
		if moved := result.Moved[0]; moved.Before.Value != "10.0.0.0/8" ||
			moved.BeforeIndex != 2 || moved.AfterIndex != 1 {
			t.Fatalf("unexpected moved rule: %+v", moved)
		}
		if !result.MatchOrderChanged || result.DefaultOutboundChanged {
			t.Fatalf("unexpected flag state: %+v", result)
		}
		if !reflect.DeepEqual(result.Before.MatchOrder, orderProcessDomainIP) ||
			!reflect.DeepEqual(result.After.MatchOrder, orderProcessIPDomain) {
			t.Fatalf("summary orders wrong: %+v %+v", result.Before, result.After)
		}
		if result.Before.RuleCount != 2 || result.After.RuleCount != 2 || result.Before.EnabledCount != 2 || result.After.RuleSetCount != 0 {
			t.Fatalf("summary counts wrong: %+v %+v", result.Before, result.After)
		}
	})

	t.Run("moved detection uses longest increasing subsequence", func(t *testing.T) {
		// A fresh service without a saved match order keeps explicit
		// priorities, so changing one priority moves it across the others.
		_, local := newRoutingToolsService(t)
		beforeRules := []RoutingDiffRule{
			{MatchType: "domain", Value: "a.example", Outbound: "direct", Priority: 4},
			{MatchType: "domain", Value: "b.example", Outbound: "direct", Priority: 3},
			{MatchType: "domain", Value: "c.example", Outbound: "direct", Priority: 2},
			{MatchType: "domain", Value: "d.example", Outbound: "direct", Priority: 1},
		}
		afterRules := []RoutingDiffRule{
			{MatchType: "domain", Value: "a.example", Outbound: "direct", Priority: 4},
			{MatchType: "domain", Value: "b.example", Outbound: "direct", Priority: 3},
			{MatchType: "domain", Value: "c.example", Outbound: "direct", Priority: 2},
			{MatchType: "domain", Value: "d.example", Outbound: "direct", Priority: 5},
		}
		result, err := local.Diff(RoutingDiffRequest{
			Before: &RoutingDiffConfigInput{Rules: &beforeRules},
			After:  &RoutingDiffConfigInput{Rules: &afterRules},
		})
		if err != nil {
			t.Fatal(err)
		}
		if result.AddedCount != 0 || result.RemovedCount != 0 || result.ModifiedCount != 0 {
			t.Fatalf("reorder must not count as add/remove/modify: %+v", result)
		}
		if !result.Reordered || result.MovedCount != 1 || len(result.Moved) != 1 {
			t.Fatalf("unexpected moved result: %+v", result)
		}
		moved := result.Moved[0]
		if moved.After.Value != "d.example" || moved.BeforeIndex != 4 || moved.AfterIndex != 1 {
			t.Fatalf("unexpected moved entry: %+v", moved)
		}
	})

	t.Run("ids pair modifications additions removals", func(t *testing.T) {
		before := []RoutingDiffRule{
			{ID: "a", MatchType: "domain", Value: "one.example", Outbound: "direct"},
			{ID: "b", MatchType: "ip", Value: "192.0.2.0/24", Outbound: "aggregation"},
			{ID: "c", MatchType: "process", Value: "old.exe", Outbound: "aggregation"},
			{ID: "e", MatchType: "process", Value: "gone.exe", Outbound: "aggregation"},
		}
		after := []RoutingDiffRule{
			{ID: "a", MatchType: "domain", Value: "two.example", Outbound: "reject"},
			{ID: "b", MatchType: "ip", Value: "192.0.2.0/24", Outbound: "aggregation"},
			{ID: "c", MatchType: "process", Value: "new.exe", Outbound: "aggregation"},
			{ID: "d", MatchType: "domain", Value: "add.example", Outbound: "direct"},
		}
		result, err := service.Diff(RoutingDiffRequest{
			Before: &RoutingDiffConfigInput{Rules: &before, MatchOrder: &orderProcessDomainIP},
			After:  &RoutingDiffConfigInput{Rules: &after, MatchOrder: &orderProcessDomainIP},
		})
		if err != nil {
			t.Fatal(err)
		}
		if result.AddedCount != 1 || result.RemovedCount != 1 || result.ModifiedCount != 2 {
			t.Fatalf("unexpected diff counts: %+v", result)
		}
		byID := map[string]RoutingDiffRuleChange{}
		for _, change := range result.Rules {
			if change.ID != "" {
				byID[change.ID] = change
			}
		}
		if change, ok := byID["a"]; !ok || change.Status != "modified" ||
			!reflect.DeepEqual(change.Changes, []string{"value", "outbound"}) ||
			change.Before == nil || change.After == nil ||
			change.Before.Value != "one.example" || change.After.Outbound != "reject" {
			t.Fatalf("unexpected id a change: %+v", change)
		}
		if change, ok := byID["c"]; !ok || change.Status != "modified" ||
			!reflect.DeepEqual(change.Changes, []string{"value"}) {
			t.Fatalf("unexpected id c change: %+v", change)
		}
		if change, ok := byID["d"]; !ok || change.Status != "added" || change.After == nil || change.Before != nil || change.AfterIndex == 0 {
			t.Fatalf("unexpected added rule: %+v", change)
		}
		if change, ok := byID["e"]; !ok || change.Status != "removed" || change.Before == nil || change.After != nil || change.BeforeIndex == 0 {
			t.Fatalf("unexpected removed rule: %+v", change)
		}
		if _, exists := byID["b"]; exists {
			t.Fatalf("unchanged rule must not be listed: %+v", byID["b"])
		}
	})

	t.Run("priority-only change is ignored", func(t *testing.T) {
		// Fresh service without a saved match order keeps explicit priorities,
		// letting us prove priority alone is not reported as a content change.
		_, local := newRoutingToolsService(t)
		before := []RoutingDiffRule{{MatchType: "domain", Value: "same.example", Outbound: "direct", Priority: 2}}
		after := []RoutingDiffRule{{MatchType: "domain", Value: "same.example", Outbound: "direct", Priority: 7}}
		result, err := local.Diff(RoutingDiffRequest{
			Before: &RoutingDiffConfigInput{Rules: &before},
			After:  &RoutingDiffConfigInput{Rules: &after},
		})
		if err != nil {
			t.Fatal(err)
		}
		if result.ModifiedCount != 0 || len(result.Rules) != 0 || result.MovedCount != 0 || result.Reordered {
			t.Fatalf("priority-only change should be ignored: %+v", result)
		}
	})

	t.Run("duplicate identity multiplicity pairs one to one", func(t *testing.T) {
		before := []RoutingDiffRule{
			{MatchType: "domain", Value: "dup.example", Outbound: "direct"},
			{MatchType: "domain", Value: "dup.example", Outbound: "direct"},
		}
		after := []RoutingDiffRule{{MatchType: "domain", Value: "dup.example", Outbound: "direct"}}
		result, err := service.Diff(RoutingDiffRequest{
			Before: &RoutingDiffConfigInput{Rules: &before, MatchOrder: &orderProcessDomainIP},
			After:  &RoutingDiffConfigInput{Rules: &after, MatchOrder: &orderProcessDomainIP},
		})
		if err != nil {
			t.Fatal(err)
		}
		if result.RemovedCount != 1 || result.AddedCount != 0 || len(result.Rules) != 1 || result.Rules[0].Status != "removed" {
			t.Fatalf("unexpected multiplicity diff: %+v", result)
		}
	})
}

func TestRoutingDiffDisableChangeConflictDeltaAndValidation(t *testing.T) {
	_, service := newRoutingToolsService(t)
	order := []string{MatchProcess, MatchDomain, MatchIP}

	t.Run("disable is a modification", func(t *testing.T) {
		before := []RoutingDiffRule{{ID: "a", MatchType: "domain", Value: "x.example", Outbound: "direct"}}
		after := []RoutingDiffRule{{ID: "a", MatchType: "domain", Value: "x.example", Outbound: "direct", Disabled: true}}
		result, err := service.Diff(RoutingDiffRequest{
			Before: &RoutingDiffConfigInput{Rules: &before, MatchOrder: &order},
			After:  &RoutingDiffConfigInput{Rules: &after, MatchOrder: &order},
		})
		if err != nil {
			t.Fatal(err)
		}
		if result.ModifiedCount != 1 || len(result.Rules) != 1 || !reflect.DeepEqual(result.Rules[0].Changes, []string{"disabled"}) {
			t.Fatalf("unexpected disabled change: %+v", result)
		}
		if result.Before.EnabledCount != 1 || result.Before.DisabledCount != 0 ||
			result.After.EnabledCount != 0 || result.After.DisabledCount != 1 {
			t.Fatalf("disabled counts wrong: %+v %+v", result.Before, result.After)
		}
	})

	t.Run("resolved and new conflicts", func(t *testing.T) {
		duplicate := []RoutingDiffRule{
			{MatchType: "domain", Value: "dup.example", Outbound: "direct"},
			{MatchType: "domain", Value: "dup.example", Outbound: "reject"},
		}
		single := []RoutingDiffRule{{MatchType: "domain", Value: "dup.example", Outbound: "direct"}}
		resolved, err := service.Diff(RoutingDiffRequest{
			Before: &RoutingDiffConfigInput{Rules: &duplicate, MatchOrder: &order},
			After:  &RoutingDiffConfigInput{Rules: &single, MatchOrder: &order},
		})
		if err != nil {
			t.Fatal(err)
		}
		if resolved.Conflicts.Before.Total != 1 || resolved.Conflicts.Before.ErrorCount != 1 ||
			resolved.Conflicts.After.Total != 0 || resolved.Conflicts.NewCount != 0 ||
			resolved.Conflicts.ResolvedCount != 1 || len(resolved.Conflicts.ResolvedConflicts) != 1 ||
			resolved.Conflicts.Truncated {
			t.Fatalf("unexpected resolved conflict delta: %+v", resolved.Conflicts)
		}
		if code := resolved.Conflicts.ResolvedConflicts[0].Code; code != "duplicate_different_outbound" {
			t.Fatalf("resolved conflict code = %q", code)
		}

		introduced, err := service.Diff(RoutingDiffRequest{
			Before: &RoutingDiffConfigInput{Rules: &single, MatchOrder: &order},
			After:  &RoutingDiffConfigInput{Rules: &duplicate, MatchOrder: &order},
		})
		if err != nil {
			t.Fatal(err)
		}
		if introduced.Conflicts.NewCount != 1 || introduced.Conflicts.ResolvedCount != 0 ||
			len(introduced.Conflicts.NewConflicts) != 1 || len(introduced.Conflicts.ResolvedConflicts) != 0 ||
			introduced.Conflicts.NewConflicts[0].Code != "duplicate_different_outbound" {
			t.Fatalf("unexpected new conflict delta: %+v", introduced.Conflicts)
		}

		same := []RoutingDiffRule{
			{MatchType: "domain", Value: "dup.example", Outbound: "direct"},
			{MatchType: "domain", Value: "dup.example", Outbound: "direct"},
		}
		warning, err := service.Diff(RoutingDiffRequest{
			Before: &RoutingDiffConfigInput{Rules: &single, MatchOrder: &order},
			After:  &RoutingDiffConfigInput{Rules: &same, MatchOrder: &order},
		})
		if err != nil {
			t.Fatal(err)
		}
		if warning.Conflicts.After.WarningCount != 1 || warning.Conflicts.NewCount != 1 ||
			warning.Conflicts.NewConflicts[0].Code != "duplicate_same_outbound" {
			t.Fatalf("unexpected warning conflict delta: %+v", warning.Conflicts)
		}
	})

	t.Run("validation errors", func(t *testing.T) {
		_, err := service.Diff(RoutingDiffRequest{})
		requireRoutingToolsInputError(t, err)

		longID := strings.Repeat("a", routingToolsMaxDiffRuleIDLen+1)
		afterLongID := []RoutingDiffRule{{ID: longID, MatchType: "domain", Value: "x.example", Outbound: "direct"}}
		_, err = service.Diff(RoutingDiffRequest{After: &RoutingDiffConfigInput{Rules: &afterLongID}})
		requireRoutingToolsInputError(t, err)

		afterControlID := []RoutingDiffRule{{ID: "bad\nid", MatchType: "domain", Value: "x.example", Outbound: "direct"}}
		_, err = service.Diff(RoutingDiffRequest{After: &RoutingDiffConfigInput{Rules: &afterControlID}})
		requireRoutingToolsInputError(t, err)

		afterDuplicateID := []RoutingDiffRule{
			{ID: "dup", MatchType: "domain", Value: "a.example", Outbound: "direct"},
			{ID: "dup", MatchType: "domain", Value: "b.example", Outbound: "direct"},
		}
		_, err = service.Diff(RoutingDiffRequest{After: &RoutingDiffConfigInput{Rules: &afterDuplicateID}})
		requireRoutingToolsInputError(t, err)

		afterInvalidRule := []RoutingDiffRule{{MatchType: "domain", Value: "https://invalid/path", Outbound: "direct"}}
		_, err = service.Diff(RoutingDiffRequest{After: &RoutingDiffConfigInput{Rules: &afterInvalidRule}})
		requireRoutingToolsInputError(t, err)
	})

	t.Run("rule change cap", func(t *testing.T) {
		empty := []RoutingDiffRule{}
		after := make([]RoutingDiffRule, 0, routingToolsMaxDiffEntries+1)
		for index := 0; index < routingToolsMaxDiffEntries+1; index++ {
			after = append(after, RoutingDiffRule{
				MatchType: "domain",
				Value:     "cap" + strconv.Itoa(index) + ".example",
				Outbound:  "direct",
			})
		}
		result, err := service.Diff(RoutingDiffRequest{
			Before: &RoutingDiffConfigInput{Rules: &empty, MatchOrder: &order},
			After:  &RoutingDiffConfigInput{Rules: &after, MatchOrder: &order},
		})
		if err != nil {
			t.Fatal(err)
		}
		if result.AddedCount != routingToolsMaxDiffEntries+1 || len(result.Rules) != routingToolsMaxDiffEntries || !result.RulesTruncated {
			t.Fatalf("change cap not applied: count=%d len=%d truncated=%v", result.AddedCount, len(result.Rules), result.RulesTruncated)
		}
	})
}
