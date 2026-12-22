package headless

import (
	"testing"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/services"
)

func TestPhase1RoutingTestMatchWorksWhileStopped(t *testing.T) {
	srv, _ := newTestServices(t)
	session := startSession(t, NewServer(srv, nil))
	session.handshake()

	expectRPCError(t, session.call(2, "routing.testMatch", map[string]any{}, 0), CodeInvalidParams, "invalid_params")
	expectRPCError(t, session.call(3, "routing.testMatch", map[string]any{"port": 443}, 0), CodeInvalidParams, "invalid_params")
	expectRPCError(t, session.call(4, "routing.testMatch", map[string]any{"ip": "not-an-ip"}, 0), CodeInvalidParams, "invalid_params")
	expectRPCError(t, session.call(5, "routing.testMatch", map[string]any{"domain": "example.com", "port": 70000}, 0), CodeInvalidParams, "invalid_params")

	// No engine is started here: the match tester must work from saved settings.
	var fallback services.RoutingTestMatchResult
	decodeResult(t, session.call(6, "routing.testMatch", map[string]any{"domain": "example.com", "port": 443}, 0), &fallback)
	if fallback.Matched || fallback.MatchedBy != "default" || fallback.Outbound != "aggregation" ||
		!fallback.PortIgnored || fallback.UnavailableRuleSets == nil {
		t.Fatalf("unexpected default result: %+v", fallback)
	}

	rules := []services.RoutingRule{
		{MatchType: "domain", Value: "example.com", Outbound: "direct"},
		{MatchType: "ip", Value: "203.0.113.0/24", Outbound: "reject"},
	}
	saved := session.call(7, "routing.save", map[string]any{
		"rules": rules, "order": []string{"process", "domain", "ip"},
	}, 0)
	if saved.Error != nil {
		t.Fatalf("routing.save: %+v", saved.Error)
	}

	var matched services.RoutingTestMatchResult
	decodeResult(t, session.call(8, "routing.testMatch", map[string]any{"domain": "www.example.com"}, 0), &matched)
	if !matched.Matched || matched.MatchedBy != "rule" || matched.Outbound != "direct" ||
		matched.Rule == nil || matched.Rule.Value != "example.com" || matched.RuleIndex != 1 {
		t.Fatalf("unexpected matched result: %+v", matched)
	}
	var ipMatched services.RoutingTestMatchResult
	decodeResult(t, session.call(9, "routing.testMatch", map[string]any{"ip": "203.0.113.7"}, 0), &ipMatched)
	if !ipMatched.Matched || ipMatched.Outbound != "reject" || ipMatched.Rule == nil {
		t.Fatalf("unexpected IP result: %+v", ipMatched)
	}
}
