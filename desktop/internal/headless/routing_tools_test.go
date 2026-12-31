package headless

import (
	"testing"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/services"
)

func TestPhase1RoutingToolsHandlers(t *testing.T) {
	srv, _ := newTestServices(t)
	session := startSession(t, NewServer(srv, nil))
	session.handshake()

	order := []string{"process", "domain", "ip"}
	expectRPCError(t, session.call(2, "routing.analyze", map[string]any{
		"config": map[string]any{"match_order": []string{"domain"}},
	}, 0), CodeInvalidParams, "invalid_params")
	expectRPCError(t, session.call(3, "routing.simulate", map[string]any{
		"input": map[string]any{"domain": "ftp://example.com"},
	}, 0), CodeInvalidParams, "invalid_params")
	expectRPCError(t, session.call(4, "routing.diff", map[string]any{}, 0), CodeInvalidParams, "invalid_params")
	expectRPCError(t, session.call(5, "routing.analyze", map[string]any{
		"config": map[string]any{"rules": "not-an-array"},
	}, 0), CodeInvalidParams, "invalid_params")

	draftRules := []services.RoutingRule{
		{MatchType: "domain", Value: "api.example.com", Outbound: "reject"},
		{MatchType: "domain", Value: "example.com", Outbound: "direct"},
		{MatchType: "domain", Value: "dup.example", Outbound: "direct"},
		{MatchType: "domain", Value: "dup.example", Outbound: "reject"},
		{MatchType: "process", Value: "chrome.exe", Outbound: "aggregation"},
	}
	var analysis services.RoutingAnalyzeResult
	decodeResult(t, session.call(6, "routing.analyze", map[string]any{
		"config": map[string]any{"rules": draftRules, "match_order": order},
	}, 0), &analysis)
	if analysis.ConfigSource != "draft" || len(analysis.Rules) != 5 {
		t.Fatalf("unexpected draft analysis: %+v", analysis)
	}
	if analysis.ConflictCounts.DuplicateCount != 1 || analysis.ConflictCounts.ErrorCount != 1 {
		t.Fatalf("unexpected draft conflict counts: %+v", analysis.ConflictCounts)
	}
	if len(analysis.Conflicts) == 0 || analysis.Conflicts[0].ID == "" {
		t.Fatalf("missing conflict details: %+v", analysis.Conflicts)
	}

	// Draft tools must not persist anything; the saved snapshot stays empty.
	var snapshot services.RoutingSnapshot
	decodeResult(t, session.call(7, "routing.snapshot", nil, 0), &snapshot)
	if len(snapshot.Rules) != 0 {
		t.Fatalf("draft analysis saved rules: %+v", snapshot.Rules)
	}

	var simulated services.RoutingSimulateResult
	decodeResult(t, session.call(8, "routing.simulate", map[string]any{
		"config": map[string]any{"rules": draftRules, "match_order": order},
		"input": map[string]any{
			"domain":       "https://api.example.com:8443/path",
			"process_name": `C:\Program Files\Chrome\chrome.exe`,
		},
	}, 0), &simulated)
	if simulated.ConfigSource != "draft" || !simulated.Matched || simulated.MatchedBy != "rule" ||
		simulated.Outbound != "aggregation" || simulated.NormalizedInput.Domain != "api.example.com" ||
		simulated.NormalizedInput.ProcessName != "chrome.exe" ||
		simulated.NormalizedInput.Port == nil || *simulated.NormalizedInput.Port != 8443 ||
		len(simulated.Steps) == 0 {
		t.Fatalf("unexpected simulation: %+v", simulated)
	}

	var diff services.RoutingDiffResult
	decodeResult(t, session.call(9, "routing.diff", map[string]any{
		"after": map[string]any{
			"rules": []services.RoutingRule{
				{MatchType: "domain", Value: "new.example", Outbound: "direct"},
			},
			"match_order": order,
		},
	}, 0), &diff)
	if diff.BeforeSource != "saved" || diff.AfterSource != "draft" ||
		diff.AddedCount != 1 || diff.RemovedCount != 0 || len(diff.Rules) != 1 ||
		diff.Rules[0].Status != "added" {
		t.Fatalf("unexpected diff: %+v", diff)
	}

	// Saving afterwards is still an explicit separate step.
	savedRules := []services.RoutingRule{
		{MatchType: "domain", Value: "example.com", Outbound: "direct"},
		{MatchType: "ip", Value: "203.0.113.0/24", Outbound: "reject"},
	}
	saved := session.call(10, "routing.save", map[string]any{
		"rules": savedRules, "order": order,
	}, 0)
	if saved.Error != nil {
		t.Fatalf("routing.save: %+v", saved.Error)
	}
	var savedAnalysis services.RoutingAnalyzeResult
	decodeResult(t, session.call(11, "routing.analyze", map[string]any{}, 0), &savedAnalysis)
	if savedAnalysis.ConfigSource != "saved" || len(savedAnalysis.Rules) != 2 || savedAnalysis.ConflictCounts.Total != 0 {
		t.Fatalf("unexpected saved analysis: %+v", savedAnalysis)
	}
}
