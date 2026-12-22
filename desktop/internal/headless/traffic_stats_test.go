package headless

import (
	"encoding/json"
	"testing"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/services"
)

func TestPhase1TrafficStatsRPC(t *testing.T) {
	srv, _ := newTestServices(t)
	session := startSession(t, NewServer(srv, nil))
	handshake := session.handshake()
	var hs struct {
		Methods []string `json:"methods"`
	}
	decodeResult(t, handshake, &hs)
	found := false
	for _, method := range hs.Methods {
		if method == "engine.trafficStats" {
			found = true
			break
		}
	}
	if !found {
		t.Fatal("handshake methods missing engine.trafficStats")
	}

	msg := session.call(2, "engine.trafficStats", nil, 12000)
	if msg.Error != nil {
		if msg.Error.Code != CodeEngineUnavailable || msg.Error.Data["kind"] != "engine_unavailable" {
			t.Fatalf("unexpected engine.trafficStats error: %+v", msg.Error)
		}
		return
	}
	var snapshot services.TrafficStatsSnapshot
	if err := json.Unmarshal(msg.Result, &snapshot); err != nil {
		t.Fatal(err)
	}
	if snapshot.Mode != "proxy" || snapshot.Phase == "" {
		t.Fatalf("unexpected traffic stats snapshot: %+v", snapshot)
	}
	if snapshot.RateHistory == nil || snapshot.TopDomains == nil || snapshot.TopProcesses == nil ||
		snapshot.TopOutbounds == nil || snapshot.TopRules == nil || snapshot.RuleStats == nil ||
		snapshot.RecentClosed == nil {
		t.Fatalf("traffic stats arrays must be empty arrays, not null: %+v", snapshot)
	}
}
