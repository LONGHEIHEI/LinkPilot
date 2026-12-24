package services

import (
	"context"
	"errors"
	"strings"
	"testing"
	"time"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/engineclient"
)

func trafficTestTelemetry(now time.Time, startedAt time.Time, up int64, down int64) telemetryResult {
	telemetry := telemetryResult{StartedAt: startedAt, SampledAt: now}
	telemetry.Total.BytesUp = up
	telemetry.Total.BytesDown = down
	return telemetry
}

func TestTrafficStatsFlowAggregatesRankingsAndClosedHistory(t *testing.T) {
	settings := AppSettings{Mode: "proxy"}
	dir := t.TempDir()
	now := time.Date(2026, 12, 22, 10, 0, 0, 0, time.UTC)
	startedAt := now.Add(-time.Hour)

	telemetry := trafficTestTelemetry(now, startedAt, 1500, 6000)
	telemetry.Connections = []connectionTelemetry{
		{
			ID: 1, Protocol: "socks5", Channel: "aggregation", Client: "127.0.0.1:50001",
			Target: "api.example.com:443", Remote: "203.0.113.10:443", Adapter: "Ethernet",
			StartedAt: now.Add(-30 * time.Second), BytesUp: 1000, BytesDown: 4000,
		},
		{
			ID: 2, Protocol: "socks5", Channel: "aggregation", Client: "127.0.0.1:50002",
			Target: "cdn.example.com:443", Remote: "203.0.113.11:443", Adapter: "Ethernet",
			StartedAt: now.Add(-20 * time.Second), BytesUp: 500, BytesDown: 2000,
		},
		{
			ID: 3, Protocol: "socks5-udp", Client: "127.0.0.1:50003", StartedAt: now.Add(-10 * time.Second),
		},
	}
	telemetry.ClosedConnections = []closedConnectionTelemetry{
		{
			ID: 4, Protocol: "socks5", Channel: "aggregation", Client: "127.0.0.1:50004",
			Target: "closed.example.com:443", Remote: "203.0.113.12:443", Adapter: "Ethernet",
			StartedAt: now.Add(-2 * time.Minute), EndedAt: now.Add(-5 * time.Second),
			DurationMS: 115000, BytesUp: 250, BytesDown: 750,
		},
		{
			ID: 5, Protocol: "socks5", Channel: "aggregation", Client: "127.0.0.1:50005",
			Target: "new.example.com:443", Remote: "203.0.113.13:443", Adapter: "Ethernet",
			StartedAt: now.Add(-15 * time.Second), EndedAt: now.Add(-time.Second),
			DurationMS: 14000, BytesUp: 10, BytesDown: 20,
		},
		{
			ID: 6, Protocol: "socks5", Channel: "aggregation", Client: "127.0.0.1:50006",
			Target: "newer.example.com:443", Remote: "203.0.113.14:443", Adapter: "Ethernet",
			StartedAt: now.Add(-12 * time.Second), EndedAt: now.Add(-time.Second),
			DurationMS: 11000, BytesUp: 5, BytesDown: 5,
		},
	}
	for index := 0; index < 130; index++ {
		telemetry.RateHistory = append(telemetry.RateHistory, TrafficRatePoint{
			At:          now.Add(time.Duration(index-130) * time.Second),
			DownloadBPS: float64(index),
			UploadBPS:   float64(index) / 2,
		})
	}

	service := &EngineService{}
	service.traffic.cache = map[uint64]trafficEnrichment{
		4: {Process: "msedge.exe", MatchedBy: "rule", MatchedRule: "DOMAIN-SUFFIX closed.example.com"},
	}
	var requestedMethods []string
	request := func(_ context.Context, method string, params any, target any) error {
		requestedMethods = append(requestedMethods, method)
		switch method {
		case "engine.status":
			target.(*engineStatusResult).Engine.State = "running"
			return nil
		case "engine.telemetry":
			payload := params.(map[string]any)
			for _, key := range []string{"include_connections", "include_closed_connections", "include_rate_history"} {
				if payload[key] != true {
					t.Fatalf("engine.telemetry %s = %v, want true", key, payload[key])
				}
			}
			*target.(*telemetryResult) = telemetry
			return nil
		default:
			return errors.New("unexpected method " + method)
		}
	}
	deps := trafficStatsDeps{
		settings:  settings,
		directory: dir,
		now:       func() time.Time { return now },
		resolveProcess: func(connections []connectionTelemetry) map[uint64]string {
			result := make(map[uint64]string)
			for _, item := range connections {
				if item.ID == 1 {
					result[item.ID] = "chrome.exe"
				}
			}
			return result
		},
		resolveClash: func(_ context.Context, _ []connectionTelemetry) map[uint64]clashConnectionDetails {
			return map[uint64]clashConnectionDetails{
				1: {Rule: "DomainSuffix", RulePayload: "example.com"},
				2: {Process: `C:\Program Files\Firefox\firefox.exe`, Rule: "RuleSet", RulePayload: "Ads"},
			}
		},
	}

	snapshot, err := service.readTrafficStatsFlow(context.Background(), request, deps)
	if err != nil {
		t.Fatal(err)
	}
	if snapshot.Phase != "running" || snapshot.Mode != "proxy" {
		t.Fatalf("snapshot phase/mode = %+v", snapshot)
	}
	if len(requestedMethods) != 2 || requestedMethods[0] != "engine.status" || requestedMethods[1] != "engine.telemetry" {
		t.Fatalf("requested methods = %v", requestedMethods)
	}
	if snapshot.Session != (TrafficTotals{DownloadBytes: 6000, UploadBytes: 1500, TotalBytes: 7500}) {
		t.Fatalf("session totals = %+v", snapshot.Session)
	}
	if snapshot.Today != snapshot.Session {
		t.Fatalf("first poll today totals = %+v, want session totals", snapshot.Today)
	}
	if snapshot.ActiveConnections != 2 {
		t.Fatalf("active connections = %d, want 2", snapshot.ActiveConnections)
	}
	if len(snapshot.RateHistory) != trafficRateHistoryLimit {
		t.Fatalf("rate history length = %d, want %d", len(snapshot.RateHistory), trafficRateHistoryLimit)
	}
	if snapshot.RateHistory[0].DownloadBPS != 10 || snapshot.RateHistory[len(snapshot.RateHistory)-1].DownloadBPS != 129 {
		t.Fatalf("rate history was not the most recent bounded window: first=%+v last=%+v",
			snapshot.RateHistory[0], snapshot.RateHistory[len(snapshot.RateHistory)-1])
	}

	if len(snapshot.RecentClosed) != 3 {
		t.Fatalf("recent closed = %+v", snapshot.RecentClosed)
	}
	for index, wantID := range []uint64{6, 5, 4} {
		if snapshot.RecentClosed[index].ID != wantID {
			t.Fatalf("recent closed order = %+v, want ids [6 5 4]", snapshot.RecentClosed)
		}
	}
	closedFour := snapshot.RecentClosed[2]
	if closedFour.Process != "msedge.exe" || closedFour.MatchedBy != "rule" ||
		closedFour.MatchedRule != "DOMAIN-SUFFIX closed.example.com" ||
		closedFour.Domain != "closed.example.com" || closedFour.Outbound != "aggregation" ||
		closedFour.DurationMS != 115000 || closedFour.BytesUp != 250 || closedFour.BytesDown != 750 {
		t.Fatalf("closed connection enrichment = %+v", closedFour)
	}
	closedFive := snapshot.RecentClosed[1]
	if closedFive.Process != "" || closedFive.MatchedBy != "default" || closedFive.MatchedRule != "" {
		t.Fatalf("proxy mode closed connection should default without a rule: %+v", closedFive)
	}

	assertRankKeys(t, snapshot.TopDomains, []string{"api.example.com", "cdn.example.com", "closed.example.com", "new.example.com", "newer.example.com"})
	if snapshot.TopDomains[0].TotalBytes != 5000 || snapshot.TopDomains[0].UploadBytes != 1000 || snapshot.TopDomains[0].DownloadBytes != 4000 {
		t.Fatalf("top domain totals = %+v", snapshot.TopDomains[0])
	}
	if snapshot.TopProcesses[0].Key != "chrome.exe" || snapshot.TopProcesses[0].TotalBytes != 5000 {
		t.Fatalf("top process = %+v", snapshot.TopProcesses[0])
	}
	if snapshot.TopProcesses[1].Key != "firefox.exe" || snapshot.TopProcesses[2].Key != "msedge.exe" {
		t.Fatalf("top processes = %+v", snapshot.TopProcesses)
	}
	if len(snapshot.TopOutbounds) != 1 || snapshot.TopOutbounds[0].Key != "aggregation" ||
		snapshot.TopOutbounds[0].Detail != "Ethernet" || snapshot.TopOutbounds[0].TotalBytes != 8540 ||
		snapshot.TopOutbounds[0].Connections != 5 {
		t.Fatalf("top outbounds = %+v", snapshot.TopOutbounds)
	}
	if len(snapshot.TopRules) != 4 || snapshot.TopRules[0].Key != "rule" ||
		snapshot.TopRules[0].Label != "DomainSuffix example.com" || snapshot.TopRules[0].TotalBytes != 5000 {
		t.Fatalf("top rules = %+v", snapshot.TopRules)
	}
	if snapshot.TopRules[1].Key != "rule_set" || snapshot.TopRules[1].Label != "RuleSet Ads" {
		t.Fatalf("second top rule = %+v", snapshot.TopRules[1])
	}
	if snapshot.TopRules[2].Key != "rule" || snapshot.TopRules[2].Label != "DOMAIN-SUFFIX closed.example.com" {
		t.Fatalf("third top rule = %+v", snapshot.TopRules[2])
	}
	if snapshot.TopRules[3].Key != "default" || snapshot.TopRules[3].Label != "" || snapshot.TopRules[3].TotalBytes != 40 {
		t.Fatalf("default top rule = %+v", snapshot.TopRules[3])
	}

	// Second poll accumulates only the delta into today's totals.
	telemetry = trafficTestTelemetry(now.Add(time.Second), startedAt, 1600, 6100)
	telemetry.Connections = nil
	telemetry.ClosedConnections = nil
	second, err := service.readTrafficStatsFlow(context.Background(), request, deps)
	if err != nil {
		t.Fatal(err)
	}
	if second.Today != (TrafficTotals{DownloadBytes: 6100, UploadBytes: 1600, TotalBytes: 7700}) {
		t.Fatalf("second poll today totals = %+v", second.Today)
	}
	if second.Session != (TrafficTotals{DownloadBytes: 6100, UploadBytes: 1600, TotalBytes: 7700}) {
		t.Fatalf("second poll session totals = %+v", second.Session)
	}
}

func TestTrafficStatsUsesEngineProcessForActiveAndClosedConnections(t *testing.T) {
	settings := AppSettings{Mode: "proxy"}
	now := time.Date(2026, 12, 22, 10, 0, 0, 0, time.UTC)
	startedAt := now.Add(-time.Hour)
	telemetry := trafficTestTelemetry(now, startedAt, 130, 240)
	telemetry.Connections = []connectionTelemetry{
		{
			ID: 1, Protocol: "socks5", Channel: "aggregation", Client: "127.0.0.1:51001",
			Listener: "127.0.0.1:1080", Target: "api.example.com:443", Remote: "203.0.113.10:443",
			Adapter: "Ethernet", PID: 4242, Process: "engine-client.exe",
			StartedAt: now.Add(-30 * time.Second), BytesUp: 100, BytesDown: 200,
		},
	}
	telemetry.ClosedConnections = []closedConnectionTelemetry{
		{
			ID: 2, Protocol: "socks5_udp", Channel: "aggregation", Client: "127.0.0.1:51002",
			Target: "game.example.com:443", Remote: "203.0.113.11:443", Adapter: "Ethernet",
			PID: 4343, Process: "game.exe", StartedAt: now.Add(-2 * time.Minute),
			EndedAt: now.Add(-10 * time.Second), DurationMS: 110000, BytesUp: 30, BytesDown: 40,
		},
	}
	request := func(_ context.Context, method string, _ any, target any) error {
		switch method {
		case "engine.status":
			target.(*engineStatusResult).Engine.State = "running"
			return nil
		case "engine.telemetry":
			*target.(*telemetryResult) = telemetry
			return nil
		default:
			return errors.New("unexpected method " + method)
		}
	}
	deps := trafficStatsDeps{
		settings: settings, directory: t.TempDir(),
		now: func() time.Time { return now },
		resolveProcess: func(connections []connectionTelemetry) map[uint64]string {
			return map[uint64]string{1: "resolver-stale.exe", 2: "resolver-stale.exe"}
		},
	}
	service := &EngineService{}
	snapshot, err := service.readTrafficStatsFlow(context.Background(), request, deps)
	if err != nil {
		t.Fatal(err)
	}
	if len(snapshot.RecentClosed) != 1 {
		t.Fatalf("recent closed = %+v", snapshot.RecentClosed)
	}
	if closed := snapshot.RecentClosed[0]; closed.ID != 2 || closed.Process != "game.exe" {
		t.Fatalf("closed engine process = %+v, want game.exe", closed)
	}
	assertRankKeys(t, snapshot.TopProcesses, []string{"engine-client.exe", "game.exe"})
	if cached := service.trafficCacheSnapshot(); cached[1].Process != "engine-client.exe" || cached[2].Process != "game.exe" {
		t.Fatalf("traffic process cache = %+v", cached)
	}
}

func assertRankKeys(t *testing.T, items []TrafficRankItem, want []string) {
	t.Helper()
	if len(items) != len(want) {
		t.Fatalf("rankings = %+v, want keys %v", items, want)
	}
	for index, key := range want {
		if items[index].Key != key {
			t.Fatalf("rankings[%d].Key = %q, want %q (%+v)", index, items[index].Key, key, items)
		}
	}
}

func TestTrafficStatsFlowStoppedRetainsTodayAndSkipsTelemetry(t *testing.T) {
	settings := AppSettings{Mode: "proxy"}
	now := time.Date(2026, 12, 22, 10, 0, 0, 0, time.UTC)
	startedAt := now.Add(-time.Hour)
	service := &EngineService{}

	status := "running"
	telemetry := trafficTestTelemetry(now, startedAt, 500, 1500)
	var methods []string
	request := func(_ context.Context, method string, _ any, target any) error {
		methods = append(methods, method)
		switch method {
		case "engine.status":
			target.(*engineStatusResult).Engine.State = status
			return nil
		case "engine.telemetry":
			*target.(*telemetryResult) = telemetry
			return nil
		default:
			return errors.New("unexpected method " + method)
		}
	}
	deps := trafficStatsDeps{settings: settings, directory: t.TempDir(), now: func() time.Time { return now }}
	if _, err := service.readTrafficStatsFlow(context.Background(), request, deps); err != nil {
		t.Fatal(err)
	}

	status = "stopped"
	methods = nil
	stopped, err := service.readTrafficStatsFlow(context.Background(), request, deps)
	if err != nil {
		t.Fatal(err)
	}
	if stopped.Phase != "stopped" || stopped.Mode != "proxy" {
		t.Fatalf("stopped snapshot = %+v", stopped)
	}
	if len(methods) != 1 || methods[0] != "engine.status" {
		t.Fatalf("stopped flow requested %v, want only engine.status", methods)
	}
	if stopped.Today != (TrafficTotals{DownloadBytes: 1500, UploadBytes: 500, TotalBytes: 2000}) {
		t.Fatalf("stopped today totals = %+v", stopped.Today)
	}
	if stopped.Session != (TrafficTotals{}) || stopped.ActiveConnections != 0 {
		t.Fatalf("stopped snapshot leaked live data: %+v", stopped)
	}

	// A new local day clears the retained day total even while stopped.
	nextDay := now.Add(24 * time.Hour)
	deps.now = func() time.Time { return nextDay }
	stoppedNextDay, err := service.readTrafficStatsFlow(context.Background(), request, deps)
	if err != nil {
		t.Fatal(err)
	}
	if stoppedNextDay.Today != (TrafficTotals{}) {
		t.Fatalf("new day stopped today totals = %+v, want zero", stoppedNextDay.Today)
	}
}

func TestTrafficStatsTransitionReturnsWithoutCoreRequest(t *testing.T) {
	today := time.Now()
	service := &EngineService{settings: testTrafficSettings(), client: engineclient.New()}
	service.client.Close()
	service.traffic.day = today.Format("2006-01-02")
	service.traffic.todayDown = 40
	service.traffic.todayUp = 20
	service.transitionPhase = "starting"

	snapshot, err := service.TrafficStats()
	if err != nil {
		t.Fatal(err)
	}
	if snapshot.Phase != "starting" || snapshot.Today.TotalBytes != 60 {
		t.Fatalf("transition snapshot = %+v", snapshot)
	}
}

func testTrafficSettings() *SettingsService {
	return &SettingsService{
		settings:         DefaultSettings(),
		autostartEnabled: func() (bool, error) { return false, nil },
	}
}

func TestTrafficStatsCoreUnavailableIsNotReportedAsStopped(t *testing.T) {
	service := &EngineService{settings: testTrafficSettings(), client: engineclient.New()}
	service.client.Close()
	snapshot, err := service.TrafficStats()
	if err == nil || snapshot.Phase == "stopped" {
		t.Fatalf("unavailable Core must return an error, not stopped: %+v, %v", snapshot, err)
	}
}

func TestTrafficDayTotalsAccumulateResetOnDayAndEngineRestart(t *testing.T) {
	service := &EngineService{}
	now := time.Date(2026, 12, 22, 10, 0, 0, 0, time.UTC)
	startedAt := now.Add(-time.Hour)
	telemetry := trafficTestTelemetry(now, startedAt, 50, 100)
	if down, up := service.updateTrafficDay(telemetry, now); down != 100 || up != 50 {
		t.Fatalf("initial today totals = down %d up %d, want 100/50", down, up)
	}
	telemetry = trafficTestTelemetry(now.Add(time.Minute), startedAt, 80, 250)
	if down, up := service.updateTrafficDay(telemetry, now.Add(time.Minute)); down != 250 || up != 80 {
		t.Fatalf("accumulated today totals = down %d up %d, want 250/80", down, up)
	}
	// A counter reset within the same engine run must not underflow.
	telemetry = trafficTestTelemetry(now.Add(2*time.Minute), startedAt, 10, 20)
	service.trafficMu.Lock()
	service.traffic.cache[77] = trafficEnrichment{Process: "old.exe"}
	service.trafficMu.Unlock()
	if down, up := service.updateTrafficDay(telemetry, now.Add(2*time.Minute)); down != 250 || up != 80 {
		t.Fatalf("counter reset today totals = down %d up %d, want 250/80", down, up)
	}
	if _, ok := service.trafficCacheSnapshot()[77]; !ok {
		t.Fatal("same engine run should keep the enrichment cache")
	}

	// A new local day resets today's totals while the engine keeps running.
	nextDay := now.Add(24 * time.Hour)
	telemetry = trafficTestTelemetry(nextDay, startedAt, 120, 300)
	if down, up := service.updateTrafficDay(telemetry, nextDay); down != 0 || up != 0 {
		t.Fatalf("new day totals = down %d up %d, want 0/0", down, up)
	}
	telemetry = trafficTestTelemetry(nextDay.Add(time.Minute), startedAt, 140, 350)
	if down, up := service.updateTrafficDay(telemetry, nextDay.Add(time.Minute)); down != 50 || up != 20 {
		t.Fatalf("new day accumulated totals = down %d up %d, want 50/20", down, up)
	}

	// A new engine run resets day totals to the new engine's baseline and drops
	// cached attribution from the previous run.
	restartedAt := nextDay.Add(2 * time.Minute)
	telemetry = trafficTestTelemetry(nextDay.Add(2*time.Minute), restartedAt, 5, 15)
	if down, up := service.updateTrafficDay(telemetry, nextDay.Add(2*time.Minute)); down != 15 || up != 5 {
		t.Fatalf("restart day totals = down %d up %d, want 15/5", down, up)
	}
	if len(service.trafficCacheSnapshot()) != 0 {
		t.Fatalf("engine restart must clear enrichment cache: %+v", service.trafficCacheSnapshot())
	}
	// Cached updates from a stale engine run are ignored.
	service.storeTrafficCache(startedAt, map[uint64]trafficEnrichment{99: {Process: "stale.exe"}})
	if _, ok := service.trafficCacheSnapshot()[99]; ok {
		t.Fatal("stale engine cache update was stored")
	}
}

func TestTrafficTodayTotalsRequiresSameDay(t *testing.T) {
	service := &EngineService{}
	now := time.Date(2026, 12, 22, 10, 0, 0, 0, time.UTC)
	service.traffic.day = now.Format("2006-01-02")
	service.traffic.todayDown = 300
	service.traffic.todayUp = 100
	if got := service.trafficTodayTotals(now); got.TotalBytes != 400 {
		t.Fatalf("same day totals = %+v", got)
	}
	if got := service.trafficTodayTotals(now.Add(24 * time.Hour)); got != (TrafficTotals{}) {
		t.Fatalf("next day totals = %+v, want zero", got)
	}
}

func TestClashMatchedRuleMapping(t *testing.T) {
	cases := []struct {
		name     string
		details  clashConnectionDetails
		wantBy   string
		wantRule string
	}{
		{"empty", clashConnectionDetails{}, "default", ""},
		{"final match", clashConnectionDetails{Rule: "Match"}, "default", ""},
		{"final lower", clashConnectionDetails{Rule: "final", RulePayload: "ignored"}, "default", ""},
		{"plain rule", clashConnectionDetails{Rule: "DomainSuffix", RulePayload: "example.com"}, "rule", "DomainSuffix example.com"},
		{"rule set", clashConnectionDetails{Rule: "RuleSet", RulePayload: "Ads"}, "rule_set", "RuleSet Ads"},
		{"rule set snake", clashConnectionDetails{Rule: "rule_set", RulePayload: "CN"}, "rule_set", "rule_set CN"},
	}
	for _, test := range cases {
		by, rule := clashMatchedRule(test.details)
		if by != test.wantBy || rule != test.wantRule {
			t.Fatalf("%s: clashMatchedRule(%+v) = %q, %q; want %q, %q",
				test.name, test.details, by, rule, test.wantBy, test.wantRule)
		}
	}
}

func TestTrafficRoutingFallbackUsesSavedRulesOnlyInTunMode(t *testing.T) {
	dir := t.TempDir()
	set := RuleSet{
		ID: "tracker", Name: "Tracker list", URL: "https://example.com/tracker",
		Outbound: "nic_wifi", Priority: 1,
	}
	writeRoutingTestSource(t, dir, set, `{"version":3,"rules":[{"domain_keyword":["tracker"]}]}`)
	settings := AppSettings{
		Mode:              "tun",
		DefaultOutbound:   "aggregation",
		RoutingMatchOrder: []string{"process", "domain", "ip"},
		RoutingRules: []RoutingRule{
			{MatchType: MatchDomain, Value: "example.com", Outbound: "direct"},
		},
		RuleSets: []RuleSet{set},
	}
	by, rule := trafficRoutingFallbackIn(settings, dir, &ConnectionView{Domain: "www.example.com", RemoteIP: "203.0.113.9"})
	if by != "rule" || !strings.Contains(rule, "example.com") || !strings.Contains(rule, "direct") {
		t.Fatalf("manual rule fallback = %q, %q", by, rule)
	}
	by, rule = trafficRoutingFallbackIn(settings, dir, &ConnectionView{Domain: "my-tracker.test"})
	if by != "rule_set" || rule != "Tracker list (domain_keyword tracker)" {
		t.Fatalf("rule-set fallback = %q, %q", by, rule)
	}
	by, rule = trafficRoutingFallbackIn(settings, dir, &ConnectionView{Domain: "unmatched.test", RemoteIP: "192.0.2.1"})
	if by != "default" || rule != "" {
		t.Fatalf("unmatched fallback = %q, %q", by, rule)
	}

	proxySettings := settings
	proxySettings.Mode = "proxy"
	by, rule = trafficRoutingFallbackIn(proxySettings, dir, &ConnectionView{Domain: "www.example.com"})
	if by != "default" || rule != "" {
		t.Fatalf("proxy mode must not apply routing rules: %q, %q", by, rule)
	}
}

func findTrafficRuleStat(t *testing.T, stats []TrafficRuleStat, key string) TrafficRuleStat {
	t.Helper()
	for _, stat := range stats {
		if stat.Key == key {
			return stat
		}
	}
	t.Fatalf("rule stat %q not found in %+v", key, stats)
	return TrafficRuleStat{}
}

func TestTrafficRuleStatsAttributionCarveOutsAndZeroHitCatalog(t *testing.T) {
	dir := t.TempDir()
	adsSet := RuleSet{
		ID: "ads", Name: "Ads list", URL: "https://example.com/ads",
		Outbound: "aggregation", Priority: 0,
	}
	offSet := RuleSet{
		ID: "off", Name: "Off list", URL: "https://example.com/off",
		Outbound: "direct", Priority: 1, Disabled: true,
	}
	missingSet := RuleSet{
		ID: "missing", Name: "Missing list", URL: "https://example.com/missing",
		Outbound: "nic_wifi", Priority: 2,
	}
	writeRoutingTestSource(t, dir, adsSet, `{"version":3,"rules":[{"domain_suffix":["example.com"]},{"domain_keyword":["tracker"]}]}`)
	settings := AppSettings{
		Mode:              "tun",
		DefaultOutbound:   "aggregation",
		RoutingMatchOrder: []string{MatchProcess, MatchDomain, MatchIP},
		RoutingRules: []RoutingRule{
			{MatchType: MatchDomain, Value: "api.example.com", Outbound: OutboundReject},
			{MatchType: MatchDomain, Value: "example.com", Outbound: "direct"},
			{MatchType: MatchProcess, Value: "chrome.exe", Outbound: "nic_wifi"},
			{MatchType: MatchDomain, Value: "disabled.test", Outbound: "direct", Disabled: true},
		},
		RuleSets: []RuleSet{adsSet, offSet, missingSet},
	}
	now := time.Date(2026, 12, 22, 10, 0, 0, 0, time.UTC)
	startedAt := now.Add(-time.Hour)

	telemetry := trafficTestTelemetry(now, startedAt, 1000, 2000)
	telemetry.Connections = []connectionTelemetry{
		{ID: 1, Protocol: "http", Target: "api.example.com:443", Remote: "203.0.113.1:443", BytesUp: 100, BytesDown: 200},
		{ID: 2, Protocol: "socks5", Target: "www.example.com:443", Remote: "203.0.113.2:443", BytesUp: 10, BytesDown: 20},
		{ID: 3, Protocol: "socks5", Target: "api.example.com:443", Remote: "203.0.113.3:443", BytesUp: 30, BytesDown: 40},
		{ID: 4, Protocol: "socks5", Target: "my-tracker.test:443", Remote: "203.0.113.4:443", BytesUp: 50, BytesDown: 60},
		{ID: 5, Protocol: "socks5", Target: "unmatched.test:443", Remote: "203.0.113.5:443", BytesUp: 70, BytesDown: 80},
		{ID: 6, Protocol: "socks5", Target: "disabled.test:443", Remote: "203.0.113.6:443", BytesUp: 5, BytesDown: 6},
	}
	telemetry.ClosedConnections = []closedConnectionTelemetry{
		{
			ID: 7, Protocol: "socks5", Target: "closed.example.com:443", Remote: "203.0.113.7:443",
			StartedAt: now.Add(-2 * time.Minute), EndedAt: now.Add(-3 * time.Second), BytesUp: 300, BytesDown: 400,
		},
		{
			ID: 8, Protocol: "http", Target: "tracker-closed.test:443", Remote: "203.0.113.8:443",
			StartedAt: now.Add(-time.Minute), EndedAt: now.Add(-time.Second), BytesUp: 7, BytesDown: 8,
		},
	}

	status := "running"
	request := func(_ context.Context, method string, _ any, target any) error {
		switch method {
		case "engine.status":
			target.(*engineStatusResult).Engine.State = status
			return nil
		case "engine.telemetry":
			*target.(*telemetryResult) = telemetry
			return nil
		default:
			return errors.New("unexpected method " + method)
		}
	}
	deps := trafficStatsDeps{
		settings:  settings,
		directory: dir,
		now:       func() time.Time { return now },
		resolveProcess: func(connections []connectionTelemetry) map[uint64]string {
			return map[uint64]string{1: "chrome.exe"}
		},
	}
	service := &EngineService{}
	snapshot, err := service.readTrafficStatsFlow(context.Background(), request, deps)
	if err != nil {
		t.Fatal(err)
	}
	if len(snapshot.RuleStats) != 8 {
		t.Fatalf("rule stats count = %d, want 8 (4 manual + 3 rule sets + default): %+v", len(snapshot.RuleStats), snapshot.RuleStats)
	}
	manualChrome := findTrafficRuleStat(t, snapshot.RuleStats, "manual:process:chrome.exe")
	if manualChrome.Kind != TrafficRuleKindManual || manualChrome.Status != TrafficRuleStatusEnabled ||
		manualChrome.Outbound != "nic_wifi" || manualChrome.RuleIndex == 0 ||
		manualChrome.Session != (TrafficRuleMetrics{Hits: 1, UploadBytes: 100, DownloadBytes: 200, TotalBytes: 300}) ||
		manualChrome.Today != manualChrome.Session {
		t.Fatalf("chrome manual rule stat = %+v", manualChrome)
	}
	manualDomain := findTrafficRuleStat(t, snapshot.RuleStats, "manual:domain:example.com")
	if manualDomain.Session != (TrafficRuleMetrics{Hits: 2, UploadBytes: 310, DownloadBytes: 420, TotalBytes: 730}) {
		t.Fatalf("example.com manual rule stat = %+v (child rules and carve-out expected)", manualDomain)
	}
	manualReject := findTrafficRuleStat(t, snapshot.RuleStats, "manual:domain:api.example.com")
	if manualReject.Outbound != OutboundReject || manualReject.Session != (TrafficRuleMetrics{Hits: 1, UploadBytes: 30, DownloadBytes: 40, TotalBytes: 70}) {
		t.Fatalf("reject manual rule stat = %+v", manualReject)
	}
	manualDisabled := findTrafficRuleStat(t, snapshot.RuleStats, "manual:domain:disabled.test")
	if !manualDisabled.Disabled || manualDisabled.Status != TrafficRuleStatusDisabled ||
		manualDisabled.StatusReason != "disabled" || manualDisabled.Session.Hits != 0 || manualDisabled.Today.Hits != 0 {
		t.Fatalf("disabled manual rule stat = %+v", manualDisabled)
	}
	adsStat := findTrafficRuleStat(t, snapshot.RuleStats, "rule_set:ads")
	if adsStat.RuleSetName != "Ads list" || adsStat.Status != TrafficRuleStatusEnabled ||
		adsStat.Session != (TrafficRuleMetrics{Hits: 2, UploadBytes: 57, DownloadBytes: 68, TotalBytes: 125}) {
		t.Fatalf("ads rule set stat = %+v", adsStat)
	}
	offStat := findTrafficRuleStat(t, snapshot.RuleStats, "rule_set:off")
	if offStat.Status != TrafficRuleStatusDisabled || offStat.StatusReason != "disabled" || offStat.Session != (TrafficRuleMetrics{}) {
		t.Fatalf("disabled rule set stat = %+v", offStat)
	}
	missingStat := findTrafficRuleStat(t, snapshot.RuleStats, "rule_set:missing")
	if missingStat.Status != TrafficRuleStatusUnavailable || missingStat.StatusReason != "not_downloaded" ||
		missingStat.Session != (TrafficRuleMetrics{}) {
		t.Fatalf("unavailable rule set stat = %+v", missingStat)
	}
	defaultStat := findTrafficRuleStat(t, snapshot.RuleStats, "default")
	if defaultStat.Kind != TrafficRuleKindDefault || defaultStat.Outbound != "aggregation" ||
		defaultStat.Session != (TrafficRuleMetrics{Hits: 2, UploadBytes: 75, DownloadBytes: 86, TotalBytes: 161}) {
		t.Fatalf("default rule stat = %+v", defaultStat)
	}

	if len(snapshot.RecentClosed) != 2 {
		t.Fatalf("recent closed = %+v", snapshot.RecentClosed)
	}
	closedTracker := snapshot.RecentClosed[0]
	if closedTracker.ID != 8 || closedTracker.RuleAttribution == nil ||
		closedTracker.RuleAttribution.MatchedBy != "rule_set" ||
		closedTracker.RuleAttribution.RuleKey != "rule_set:ads" ||
		closedTracker.RuleAttribution.RuleSetName != "Ads list" ||
		closedTracker.RuleAttribution.RuleSetEntryKind != "domain_keyword" ||
		closedTracker.RuleAttribution.RuleSetEntryValue != "tracker" {
		t.Fatalf("closed rule-set attribution = %+v", closedTracker)
	}
	closedManual := snapshot.RecentClosed[1]
	if closedManual.ID != 7 || closedManual.RuleAttribution == nil ||
		closedManual.RuleAttribution.MatchedBy != "rule" ||
		closedManual.RuleAttribution.RuleKey != "manual:domain:example.com" ||
		closedManual.RuleAttribution.Outbound != "direct" {
		t.Fatalf("closed manual attribution = %+v", closedManual)
	}

	// Clash metadata fallback maps saved configurations without a full context.
	catalog := service.catalog
	if catalog == nil {
		t.Fatal("expected cached rule catalog")
	}
	if attr := catalog.attributionForActive(&ConnectionView{}, clashConnectionDetails{Rule: "RuleSet", RulePayload: "Ads list"}); attr.RuleKey != "rule_set:ads" {
		t.Fatalf("clash rule-set fallback = %+v", attr)
	}
	if attr := catalog.attributionForActive(&ConnectionView{}, clashConnectionDetails{Rule: "DomainSuffix", RulePayload: "example.com"}); attr.RuleKey != "manual:domain:example.com" {
		t.Fatalf("clash manual fallback = %+v", attr)
	}

	// Re-reading the same active and closed rings is idempotent.
	repeated, err := service.readTrafficStatsFlow(context.Background(), request, deps)
	if err != nil {
		t.Fatal(err)
	}
	for _, key := range []string{"manual:process:chrome.exe", "manual:domain:example.com", "rule_set:ads", "default"} {
		before := findTrafficRuleStat(t, snapshot.RuleStats, key)
		after := findTrafficRuleStat(t, repeated.RuleStats, key)
		if before.Session != after.Session || before.Today != after.Today {
			t.Fatalf("repeated closed/active observation changed %s: before=%+v after=%+v", key, before, after)
		}
	}

	// Active byte growth updates bytes without double-counting the hit.
	telemetry.Connections[0].BytesUp = 120
	telemetry.Connections[0].BytesDown = 250
	grown, err := service.readTrafficStatsFlow(context.Background(), request, deps)
	if err != nil {
		t.Fatal(err)
	}
	chromeGrown := findTrafficRuleStat(t, grown.RuleStats, "manual:process:chrome.exe")
	if chromeGrown.Session != (TrafficRuleMetrics{Hits: 1, UploadBytes: 120, DownloadBytes: 250, TotalBytes: 370}) {
		t.Fatalf("grown chrome stat = %+v", chromeGrown)
	}

	// Stopping the engine zeroes session rule stats but retains today's hits.
	status = "stopped"
	stopped, err := service.readTrafficStatsFlow(context.Background(), request, deps)
	if err != nil {
		t.Fatal(err)
	}
	stoppedChrome := findTrafficRuleStat(t, stopped.RuleStats, "manual:process:chrome.exe")
	if stoppedChrome.Session != (TrafficRuleMetrics{}) || stoppedChrome.Today != chromeGrown.Today {
		t.Fatalf("stopped rule stats = %+v, want session zero and today %+v", stoppedChrome, chromeGrown.Today)
	}
}

func TestTrafficRuleAccountingReattributionPruningAndDayReset(t *testing.T) {
	now := time.Date(2026, 12, 22, 10, 0, 0, 0, time.UTC)
	service := &EngineService{}
	service.traffic.day = now.Format("2006-01-02")
	catalog := &trafficRuleCatalog{validKeys: map[string]struct{}{
		"manual:domain:a.test": {},
		"manual:domain:b.test": {},
		"default":              {},
	}}
	obs := func(id uint64, key string, up, down int64) trafficRuleObservation {
		return trafficRuleObservation{ID: id, Key: key, Up: up, Down: down}
	}
	session, today := service.accumulateTrafficRules(now, catalog, []trafficRuleObservation{
		obs(1, "manual:domain:a.test", 10, 20),
	})
	if session["manual:domain:a.test"] != (trafficRuleTotals{hits: 1, upload: 10, download: 20}) ||
		today["manual:domain:a.test"] != session["manual:domain:a.test"] {
		t.Fatalf("initial accounting session=%+v today=%+v", session, today)
	}
	session, today = service.accumulateTrafficRules(now, catalog, []trafficRuleObservation{
		obs(1, "manual:domain:a.test", 10, 20),
	})
	if session["manual:domain:a.test"].hits != 1 || today["manual:domain:a.test"].hits != 1 {
		t.Fatalf("repeated observation double-counted: session=%+v today=%+v", session, today)
	}
	// Re-attribution moves the hit and bytes to the new rule.
	session, today = service.accumulateTrafficRules(now, catalog, []trafficRuleObservation{
		obs(1, "manual:domain:b.test", 10, 20),
	})
	if _, exists := session["manual:domain:a.test"]; exists {
		t.Fatalf("old attribution retained after reattribution: %+v", session)
	}
	if session["manual:domain:b.test"] != (trafficRuleTotals{hits: 1, upload: 10, download: 20}) ||
		today["manual:domain:b.test"] != session["manual:domain:b.test"] {
		t.Fatalf("reattributed accounting session=%+v today=%+v", session, today)
	}
	session, today = service.accumulateTrafficRules(now, catalog, []trafficRuleObservation{
		obs(1, "manual:domain:b.test", 15, 30),
	})
	if session["manual:domain:b.test"] != (trafficRuleTotals{hits: 1, upload: 15, download: 30}) ||
		today["manual:domain:b.test"] != session["manual:domain:b.test"] {
		t.Fatalf("reattributed growth session=%+v today=%+v", session, today)
	}
	// Unknown keys degrade to the default bucket.
	session, _ = service.accumulateTrafficRules(now, catalog, []trafficRuleObservation{
		obs(2, "stale:key", 1, 2),
	})
	if session["default"] != (trafficRuleTotals{hits: 1, upload: 1, download: 2}) {
		t.Fatalf("unknown attribution should fall into default: %+v", session)
	}

	// New local day clears today's rule totals while keeping session totals.
	nextDay := now.Add(24 * time.Hour)
	_, today = service.accumulateTrafficRules(nextDay, catalog, nil)
	if len(today) != 0 {
		t.Fatalf("new day today rule totals = %+v, want empty", today)
	}
	if service.traffic.ruleSession["manual:domain:b.test"].hits != 1 {
		t.Fatalf("new day cleared session rule totals: %+v", service.traffic.ruleSession)
	}

	// Account map stays bounded by the newest connection ids.
	pruneService := &EngineService{}
	for id := uint64(1); id <= 1605; id++ {
		pruneService.accumulateTrafficRules(now, catalog, []trafficRuleObservation{obs(id, "default", 1, 0)})
	}
	if len(pruneService.traffic.ruleAccounts) > trafficCacheLimit {
		t.Fatalf("rule accounts not bounded: %d > %d", len(pruneService.traffic.ruleAccounts), trafficCacheLimit)
	}
	if pruneService.traffic.ruleSession["default"].hits != 1605 {
		t.Fatalf("pruned account map lost cumulative hits: %+v", pruneService.traffic.ruleSession["default"])
	}
}

func TestTrafficRuleStateResetsOnEngineRestart(t *testing.T) {
	service := &EngineService{}
	now := time.Date(2026, 12, 22, 10, 0, 0, 0, time.UTC)
	startedAt := now.Add(-time.Hour)
	service.traffic.engineStartedAt = startedAt
	service.traffic.ruleSession = map[string]trafficRuleTotals{"default": {hits: 3, upload: 10, download: 20}}
	service.traffic.ruleToday = map[string]trafficRuleTotals{"default": {hits: 2, upload: 5, download: 5}}
	service.traffic.ruleAccounts = map[uint64]*trafficRuleAccount{9: {Key: "default", MaxUp: 10, MaxDown: 20}}
	service.traffic.ruleAccountMaxID = 9
	service.traffic.day = now.Format("2006-01-02")
	service.updateTrafficDay(trafficTestTelemetry(now, startedAt, 50, 100), now)
	nextDay := now.Add(24 * time.Hour)
	service.updateTrafficDay(trafficTestTelemetry(nextDay, startedAt, 60, 120), nextDay)
	if len(service.traffic.ruleSession) == 0 {
		t.Fatal("new day should keep session rule totals")
	}
	if len(service.traffic.ruleToday) != 0 {
		t.Fatalf("new day should clear today rule totals: %+v", service.traffic.ruleToday)
	}
	restartedAt := nextDay.Add(time.Minute)
	service.updateTrafficDay(trafficTestTelemetry(restartedAt, restartedAt, 5, 15), restartedAt)
	if len(service.traffic.ruleSession) != 0 || len(service.traffic.ruleToday) != 0 ||
		len(service.traffic.ruleAccounts) != 0 || service.traffic.ruleAccountMaxID != 0 {
		t.Fatalf("engine restart should clear rule accounting state: %+v", service.traffic)
	}
}

func TestTrafficRankingsBoundTopEightWithTieBreaks(t *testing.T) {
	rankings := newTrafficRankings()
	for index := 0; index < 10; index++ {
		rankings.add(trafficFlow{
			Domain:      "domain-" + string(rune('a'+index)) + ".test",
			Process:     "process.exe",
			Outbound:    "aggregation",
			MatchedBy:   "rule",
			MatchedRule: "loop-rule",
			Upload:      int64((index + 1) * 10),
		})
	}
	// Equal totals are ordered by connection count, then label/key.
	extra := func(matchedBy, rule string, upload int64) trafficFlow {
		return trafficFlow{
			Domain: "domain-j.test", Process: "process.exe", Outbound: "aggregation",
			MatchedBy: matchedBy, MatchedRule: rule, Upload: upload,
		}
	}
	rankings.add(extra("rule", "z-rule", 500))
	rankings.add(extra("rule", "a-rule", 500))
	rankings.add(extra("rule", "a-rule", 0))
	rankings.add(extra("default", "", 1))
	domains, processes, outbounds, rules := rankings.snapshot()
	if len(domains) != trafficRankLimit || len(rules) != 4 {
		t.Fatalf("bounded rankings domains=%d rules=%d", len(domains), len(rules))
	}
	if domains[0].Key != "domain-j.test" || domains[0].TotalBytes != 1101 || domains[0].Connections != 5 {
		t.Fatalf("top domain = %+v", domains[0])
	}
	if domains[len(domains)-1].Key != "domain-c.test" {
		t.Fatalf("rankings were not bounded to top eight: %+v", domains)
	}
	if len(processes) != 1 || processes[0].Key != "process.exe" || processes[0].Connections != 14 {
		t.Fatalf("process ranking = %+v", processes)
	}
	if len(outbounds) != 1 || outbounds[0].Key != "aggregation" || outbounds[0].Connections != 14 {
		t.Fatalf("outbound ranking = %+v", outbounds)
	}
	// a-rule: 500 bytes across 2 connections beats z-rule's 500 bytes / 1 connection.
	if rules[0].Label != "loop-rule" || rules[0].TotalBytes != 550 {
		t.Fatalf("top rule = %+v", rules[0])
	}
	if rules[1].Label != "a-rule" || rules[1].Key != "rule" || rules[1].TotalBytes != 500 || rules[1].Connections != 2 {
		t.Fatalf("second rule = %+v", rules[1])
	}
	if rules[2].Label != "z-rule" || rules[2].Connections != 1 ||
		rules[3].Key != "default" || rules[3].Label != "" || rules[3].TotalBytes != 1 {
		t.Fatalf("remaining rules = %+v", rules)
	}
}
