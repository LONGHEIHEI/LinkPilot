package services

import (
	"context"
	"fmt"
	"net"
	"sort"
	"strings"
	"time"
)

const (
	trafficRateHistoryLimit = 120
	trafficRankLimit        = 8
	trafficCacheLimit       = 1500
)

// TrafficRatePoint is one sampled aggregate throughput value for the recent
// Overview speed curve.
type TrafficRatePoint struct {
	At          time.Time `json:"at"`
	DownloadBPS float64   `json:"download_bps"`
	UploadBPS   float64   `json:"upload_bps"`
}

// TrafficTotals is a cumulative upload/download/total byte summary.
type TrafficTotals struct {
	DownloadBytes int64 `json:"download_bytes"`
	UploadBytes   int64 `json:"upload_bytes"`
	TotalBytes    int64 `json:"total_bytes"`
}

// TrafficRankItem is one aggregated row in a session traffic ranking. Key is
// the stable identity (empty means unknown, "default" is the default rule for
// the rules ranking); Label carries the technical rule description when set.
type TrafficRankItem struct {
	Key           string `json:"key"`
	Detail        string `json:"detail,omitempty"`
	Label         string `json:"label,omitempty"`
	UploadBytes   int64  `json:"upload_bytes"`
	DownloadBytes int64  `json:"download_bytes"`
	TotalBytes    int64  `json:"total_bytes"`
	Connections   int64  `json:"connections"`
}

// TrafficClosedConnection describes one completed engine connection with the
// desktop-side process/domain/rule attribution that was available.
type TrafficClosedConnection struct {
	ID              uint64                  `json:"id"`
	Process         string                  `json:"process,omitempty"`
	Protocol        string                  `json:"protocol"`
	Client          string                  `json:"client,omitempty"`
	Target          string                  `json:"target,omitempty"`
	Domain          string                  `json:"domain,omitempty"`
	RemoteIP        string                  `json:"remote_ip,omitempty"`
	RemotePort      string                  `json:"remote_port,omitempty"`
	Adapter         string                  `json:"adapter,omitempty"`
	Outbound        string                  `json:"outbound"`
	OutboundDetail  string                  `json:"outbound_detail,omitempty"`
	MatchedBy       string                  `json:"matched_by"`
	MatchedRule     string                  `json:"matched_rule,omitempty"`
	RuleAttribution *TrafficRuleAttribution `json:"rule_attribution,omitempty"`
	StartedAt       time.Time               `json:"started_at"`
	EndedAt         time.Time               `json:"ended_at"`
	DurationMS      int64                   `json:"duration_ms"`
	BytesUp         int64                   `json:"bytes_up"`
	BytesDown       int64                   `json:"bytes_down"`
}

// TrafficStatsSnapshot is the `engine.trafficStats` response. Retention is
// bounded in the engine rings and the desktop cache; day totals reset on a new
// local day, engine run, or backend restart.
type TrafficStatsSnapshot struct {
	Phase             string                    `json:"phase"`
	Mode              string                    `json:"mode"`
	SampledAt         time.Time                 `json:"sampled_at"`
	EngineStartedAt   time.Time                 `json:"engine_started_at,omitempty"`
	RateHistory       []TrafficRatePoint        `json:"rate_history"`
	Session           TrafficTotals             `json:"session"`
	Today             TrafficTotals             `json:"today"`
	ActiveConnections int                       `json:"active_connections"`
	TopDomains        []TrafficRankItem         `json:"top_domains"`
	TopProcesses      []TrafficRankItem         `json:"top_processes"`
	TopOutbounds      []TrafficRankItem         `json:"top_outbounds"`
	TopRules          []TrafficRankItem         `json:"top_rules"`
	RuleStats         []TrafficRuleStat         `json:"rule_stats"`
	RecentClosed      []TrafficClosedConnection `json:"recent_closed"`
}

type trafficEnrichment struct {
	Process     string
	Domain      string
	MatchedBy   string
	MatchedRule string
	Attribution TrafficRuleAttribution
}

type trafficStatsState struct {
	engineStartedAt  time.Time
	day              string
	lastDown         int64
	lastUp           int64
	todayDown        int64
	todayUp          int64
	cache            map[uint64]trafficEnrichment
	ruleSession      map[string]trafficRuleTotals
	ruleToday        map[string]trafficRuleTotals
	ruleAccounts     map[uint64]*trafficRuleAccount
	ruleAccountMaxID uint64
}

type trafficFlow struct {
	Domain         string
	RemoteIP       string
	Process        string
	Outbound       string
	OutboundDetail string
	MatchedBy      string
	MatchedRule    string
	Upload         int64
	Download       int64
}

func newTrafficStatsSnapshot(phase, mode string) TrafficStatsSnapshot {
	return TrafficStatsSnapshot{
		Phase:        phase,
		Mode:         mode,
		SampledAt:    time.Now().UTC(),
		RateHistory:  []TrafficRatePoint{},
		TopDomains:   []TrafficRankItem{},
		TopProcesses: []TrafficRankItem{},
		TopOutbounds: []TrafficRankItem{},
		TopRules:     []TrafficRankItem{},
		RuleStats:    []TrafficRuleStat{},
		RecentClosed: []TrafficClosedConnection{},
	}
}

func recentTrafficRatePoints(points []TrafficRatePoint, limit int) []TrafficRatePoint {
	if len(points) == 0 {
		return []TrafficRatePoint{}
	}
	if limit > 0 && len(points) > limit {
		points = points[len(points)-limit:]
	}
	result := make([]TrafficRatePoint, len(points))
	copy(result, points)
	return result
}

type trafficStatsDeps struct {
	settings       AppSettings
	directory      string
	now            func() time.Time
	resolveProcess func([]connectionTelemetry) map[uint64]string
	resolveClash   func(context.Context, []connectionTelemetry) map[uint64]clashConnectionDetails
}

// TrafficStats returns bounded session/day traffic totals, rankings, recent
// completed connections and recent rate history. It works while the engine is
// stopped (reporting the stopped phase and retained day totals).
func (s *EngineService) TrafficStats() (TrafficStatsSnapshot, error) {
	settings := s.settings.Get()
	if phase := s.currentTransition(); phase != "" {
		now := time.Now()
		result := newTrafficStatsSnapshot(phase, settings.Mode)
		result.Today = s.trafficTodayTotals(now)
		result.RuleStats = s.stoppedTrafficRuleStats(settings, ruleSetDirectory(), now)
		return result, nil
	}
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	if _, err := s.client.Ensure(ctx); err != nil {
		return TrafficStatsSnapshot{}, fmt.Errorf("无法连接聚合核心：%w", err)
	}
	s.mu.Lock()
	clashAPI := s.clashAPI
	s.mu.Unlock()
	return s.readTrafficStatsFlow(ctx, s.client.Request, trafficStatsDeps{
		settings:       settings,
		directory:      ruleSetDirectory(),
		now:            time.Now,
		resolveProcess: resolveConnectionProcesses,
		resolveClash: func(ctx context.Context, connections []connectionTelemetry) map[uint64]clashConnectionDetails {
			return fetchClashConnectionDetails(ctx, clashAPI, connections)
		},
	})
}

func (s *EngineService) readTrafficStatsFlow(
	ctx context.Context,
	request func(context.Context, string, any, any) error,
	deps trafficStatsDeps,
) (TrafficStatsSnapshot, error) {
	now := time.Now
	if deps.now != nil {
		now = deps.now
	}
	sampleNow := now()
	sampledAt := sampleNow
	result := newTrafficStatsSnapshot("stopped", deps.settings.Mode)
	result.SampledAt = sampledAt.UTC()
	result.Today = s.trafficTodayTotals(sampledAt)
	var status engineStatusResult
	if err := request(ctx, "engine.status", nil, &status); err != nil {
		return TrafficStatsSnapshot{}, fmt.Errorf("读取聚合核心状态失败：%w", err)
	}
	result.Phase = status.Engine.State
	if result.Phase != "running" {
		result.RuleStats = s.stoppedTrafficRuleStats(deps.settings, deps.directory, sampleNow)
		return result, nil
	}

	var telemetry telemetryResult
	if err := request(ctx, "engine.telemetry", map[string]any{
		"include_connections":        true,
		"include_closed_connections": true,
		"include_rate_history":       true,
	}, &telemetry); err != nil {
		return TrafficStatsSnapshot{}, fmt.Errorf("读取流量统计失败：%w", err)
	}
	result.SampledAt = telemetry.SampledAt
	result.EngineStartedAt = telemetry.StartedAt
	result.RateHistory = recentTrafficRatePoints(telemetry.RateHistory, trafficRateHistoryLimit)

	processes := map[uint64]string{}
	if deps.resolveProcess != nil {
		processes = deps.resolveProcess(telemetry.Connections)
	}
	clashDetails := map[uint64]clashConnectionDetails{}
	if deps.resolveClash != nil {
		clashDetails = deps.resolveClash(ctx, telemetry.Connections)
	}
	for id, details := range clashDetails {
		if details.Process != "" {
			processes[id] = details.Process
		}
	}

	activeViews := make([]ConnectionView, 0, len(telemetry.Connections))
	for _, item := range telemetry.Connections {
		if strings.TrimSpace(item.Target) == "" {
			continue
		}
		clash := clashDetails[item.ID]
		process := connectionProcessCandidate(item, processes[item.ID], clash)
		activeViews = append(activeViews, connectionViewFromTelemetry(item, process, clash))
	}
	sortConnectionViews(activeViews)

	down, up := telemetry.Total.BytesDown, telemetry.Total.BytesUp
	if down < 0 {
		down = 0
	}
	if up < 0 {
		up = 0
	}
	todayDown, todayUp := s.updateTrafficDay(telemetry, sampleNow)
	result.Session = TrafficTotals{DownloadBytes: down, UploadBytes: up, TotalBytes: down + up}
	result.Today = TrafficTotals{DownloadBytes: todayDown, UploadBytes: todayUp, TotalBytes: todayDown + todayUp}
	result.ActiveConnections = len(activeViews)

	catalog := s.trafficRuleCatalog(deps.settings, deps.directory)
	cache := s.trafficCacheSnapshot()
	updates := make(map[uint64]trafficEnrichment)
	rankings := newTrafficRankings()
	observations := make([]trafficRuleObservation, 0, len(activeViews)+len(telemetry.ClosedConnections))

	for _, view := range activeViews {
		enriched, changed := enrichTrafficConnection(
			deps.settings, deps.directory, catalog, cache, view.ID, &view, clashDetails[view.ID], true,
		)
		if changed {
			updates[view.ID] = enriched
		}
		view.RuleAttribution = attributionPointer(enriched.Attribution)
		rankings.add(flowFromView(view, enriched))
		observations = append(observations, trafficRuleObservation{
			ID: view.ID, Key: enriched.Attribution.RuleKey, Up: view.BytesUp, Down: view.BytesDown,
		})
	}

	result.RecentClosed = make([]TrafficClosedConnection, 0, len(telemetry.ClosedConnections))
	for index := len(telemetry.ClosedConnections) - 1; index >= 0; index-- {
		item := telemetry.ClosedConnections[index]
		if strings.TrimSpace(item.Target) == "" {
			continue
		}
		view := connectionViewFromTelemetry(connectionTelemetry{
			ID: item.ID, Protocol: item.Protocol, Channel: item.Channel,
			Client: item.Client, Listener: item.Listener, Target: item.Target,
			Remote: item.Remote, Adapter: item.Adapter, PID: item.PID, Process: item.Process,
			StartedAt: item.StartedAt, BytesUp: item.BytesUp, BytesDown: item.BytesDown,
		}, item.Process, clashConnectionDetails{})
		enriched, changed := enrichTrafficConnection(
			deps.settings, deps.directory, catalog, cache, item.ID, &view, clashConnectionDetails{}, false,
		)
		if changed {
			updates[item.ID] = enriched
		}
		observations = append(observations, trafficRuleObservation{
			ID: item.ID, Key: enriched.Attribution.RuleKey, Up: view.BytesUp, Down: view.BytesDown,
		})
		rankings.add(flowFromView(view, enriched))
		result.RecentClosed = append(result.RecentClosed, TrafficClosedConnection{
			ID: item.ID, Process: view.Process, Protocol: view.Protocol,
			Client: view.Client, Target: view.Target, Domain: view.Domain,
			RemoteIP: view.RemoteIP, RemotePort: view.RemotePort,
			Adapter: view.Adapter, Outbound: view.Outbound, OutboundDetail: view.OutboundDetail,
			MatchedBy: enriched.MatchedBy, MatchedRule: enriched.MatchedRule,
			RuleAttribution: attributionPointer(enriched.Attribution),
			StartedAt:       item.StartedAt, EndedAt: item.EndedAt, DurationMS: item.DurationMS,
			BytesUp: view.BytesUp, BytesDown: view.BytesDown,
		})
	}
	// Newest completed connections first, regardless of ring append order.
	sort.SliceStable(result.RecentClosed, func(left, right int) bool {
		if result.RecentClosed[left].EndedAt.Equal(result.RecentClosed[right].EndedAt) {
			return result.RecentClosed[left].ID > result.RecentClosed[right].ID
		}
		return result.RecentClosed[left].EndedAt.After(result.RecentClosed[right].EndedAt)
	})
	result.TopDomains, result.TopProcesses, result.TopOutbounds, result.TopRules = rankings.snapshot()
	ruleSession, ruleToday := s.accumulateTrafficRules(sampleNow, catalog, observations)
	result.RuleStats = catalog.stats(ruleSession, ruleToday)
	s.storeTrafficCache(telemetry.StartedAt, updates)
	return result, nil
}

func (s *EngineService) updateTrafficDay(telemetry telemetryResult, now time.Time) (int64, int64) {
	down, up := telemetry.Total.BytesDown, telemetry.Total.BytesUp
	if down < 0 {
		down = 0
	}
	if up < 0 {
		up = 0
	}
	day := now.Format("2006-01-02")
	s.trafficMu.Lock()
	defer s.trafficMu.Unlock()
	state := &s.traffic
	if state.cache == nil {
		state.cache = make(map[uint64]trafficEnrichment)
	}
	resetDay := func(todayDown, todayUp int64) {
		state.day = day
		state.lastDown, state.lastUp = down, up
		state.todayDown, state.todayUp = todayDown, todayUp
	}
	clearSessionRules := func() {
		state.ruleSession = make(map[string]trafficRuleTotals)
		state.ruleToday = make(map[string]trafficRuleTotals)
		state.ruleAccounts = make(map[uint64]*trafficRuleAccount)
		state.ruleAccountMaxID = 0
	}
	clearTodayRules := func() {
		state.ruleToday = make(map[string]trafficRuleTotals)
	}
	switch {
	case !telemetry.StartedAt.IsZero() && !state.engineStartedAt.IsZero() &&
		!telemetry.StartedAt.Equal(state.engineStartedAt):
		state.engineStartedAt = telemetry.StartedAt
		state.cache = make(map[uint64]trafficEnrichment)
		clearSessionRules()
		resetDay(down, up)
	case !telemetry.StartedAt.IsZero() && state.engineStartedAt.IsZero():
		state.engineStartedAt = telemetry.StartedAt
		clearSessionRules()
		resetDay(down, up)
	case state.day == "":
		clearSessionRules()
		resetDay(down, up)
	case state.day != day:
		clearTodayRules()
		resetDay(0, 0)
	default:
		if down >= state.lastDown {
			state.todayDown += down - state.lastDown
		}
		if up >= state.lastUp {
			state.todayUp += up - state.lastUp
		}
		state.lastDown, state.lastUp = down, up
	}
	return state.todayDown, state.todayUp
}

func (s *EngineService) trafficTodayTotals(now time.Time) TrafficTotals {
	day := now.Format("2006-01-02")
	s.trafficMu.Lock()
	defer s.trafficMu.Unlock()
	if s.traffic.day != day {
		return TrafficTotals{}
	}
	return TrafficTotals{
		DownloadBytes: s.traffic.todayDown,
		UploadBytes:   s.traffic.todayUp,
		TotalBytes:    s.traffic.todayDown + s.traffic.todayUp,
	}
}

func (s *EngineService) trafficCacheSnapshot() map[uint64]trafficEnrichment {
	s.trafficMu.Lock()
	defer s.trafficMu.Unlock()
	result := make(map[uint64]trafficEnrichment, len(s.traffic.cache))
	for id, entry := range s.traffic.cache {
		result[id] = entry
	}
	return result
}

func (s *EngineService) storeTrafficCache(
	startedAt time.Time,
	updates map[uint64]trafficEnrichment,
) {
	if len(updates) == 0 {
		return
	}
	s.trafficMu.Lock()
	defer s.trafficMu.Unlock()
	state := &s.traffic
	if !state.engineStartedAt.IsZero() && !startedAt.IsZero() && !state.engineStartedAt.Equal(startedAt) {
		return
	}
	if state.cache == nil {
		state.cache = make(map[uint64]trafficEnrichment, len(updates))
	}
	var maxID uint64
	for id, entry := range updates {
		state.cache[id] = entry
		if id > maxID {
			maxID = id
		}
	}
	if len(state.cache) > trafficCacheLimit && maxID > uint64(trafficCacheLimit) {
		cutoff := maxID - uint64(trafficCacheLimit)
		for id := range state.cache {
			if id < cutoff {
				delete(state.cache, id)
			}
		}
	}
}

func enrichTrafficConnection(
	settings AppSettings,
	directory string,
	catalog *trafficRuleCatalog,
	cache map[uint64]trafficEnrichment,
	id uint64,
	view *ConnectionView,
	clash clashConnectionDetails,
	active bool,
) (trafficEnrichment, bool) {
	enriched, exists := cache[id]
	changed := false
	if view.Process != "" && view.Process != enriched.Process {
		enriched.Process = view.Process
		changed = true
	}
	if view.Domain != "" && view.Domain != enriched.Domain {
		enriched.Domain = view.Domain
		changed = true
	}
	if view.Process == "" && enriched.Process != "" {
		view.Process = enriched.Process
	}
	if view.Domain == "" && enriched.Domain != "" {
		view.Domain = enriched.Domain
	}
	if active && clash.Rule != "" {
		by, rule := clashMatchedRule(clash)
		if by != enriched.MatchedBy || rule != enriched.MatchedRule {
			enriched.MatchedBy, enriched.MatchedRule = by, rule
			changed = true
		}
	}
	if enriched.MatchedBy == "" {
		enriched.MatchedBy, enriched.MatchedRule = trafficRoutingFallbackCatalog(catalog, settings, directory, view)
		changed = true
	}
	var attribution TrafficRuleAttribution
	if active {
		attribution = catalog.attributionForActive(view, clash)
	} else {
		attribution = catalog.attributionForClosed(view, enriched.Attribution)
	}
	if attribution != enriched.Attribution {
		enriched.Attribution = attribution
		changed = true
	}
	if !exists {
		changed = true
	}
	return enriched, changed
}

func clashMatchedRule(details clashConnectionDetails) (string, string) {
	rule := strings.TrimSpace(details.Rule)
	if rule == "" {
		return "default", ""
	}
	lowered := strings.ToLower(rule)
	if lowered == "match" || lowered == "final" {
		// Clash's final catch-all rule corresponds to the routing default.
		return "default", ""
	}
	matchedBy := "rule"
	if strings.Contains(lowered, "ruleset") || strings.Contains(lowered, "rule_set") || strings.Contains(lowered, "rule-set") {
		matchedBy = "rule_set"
	}
	label := rule
	if payload := strings.TrimSpace(details.RulePayload); payload != "" {
		label = rule + " " + payload
	}
	return matchedBy, label
}

// trafficRoutingFallbackIn reuses the saved routing-evaluation implementation
// (the same semantics as the routing match tester) for TUN connections whose
// Clash rule metadata was not observed. Proxy mode does not apply routing rules.
func trafficRoutingFallbackIn(settings AppSettings, directory string, view *ConnectionView) (string, string) {
	if settings.Mode != "tun" {
		return "default", ""
	}
	input := RoutingTestMatchInput{
		Domain:      strings.TrimSpace(view.Domain),
		ProcessName: strings.TrimSpace(view.Process),
	}
	if ip := normalizeConnectionHost(view.RemoteIP); ip != "" && net.ParseIP(ip) != nil {
		input.IP = ip
	}
	if input.Domain == "" && input.IP == "" && input.ProcessName == "" {
		return "default", ""
	}
	result, err := evaluateRoutingMatchIn(settings, directory, input)
	if err != nil || !result.Matched {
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
		return "default", ""
	}
}

func flowFromView(view ConnectionView, enriched trafficEnrichment) trafficFlow {
	return trafficFlow{
		Domain: view.Domain, RemoteIP: view.RemoteIP, Process: view.Process,
		Outbound: view.Outbound, OutboundDetail: view.OutboundDetail,
		MatchedBy: enriched.MatchedBy, MatchedRule: enriched.MatchedRule,
		Upload: view.BytesUp, Download: view.BytesDown,
	}
}

type trafficRankAccumulator struct {
	key           string
	detail        string
	label         string
	uploadBytes   int64
	downloadBytes int64
	connections   int64
}

type trafficRankGroup struct {
	entries map[string]*trafficRankAccumulator
}

func newTrafficRankGroup() *trafficRankGroup {
	return &trafficRankGroup{entries: make(map[string]*trafficRankAccumulator)}
}

func (g *trafficRankGroup) add(groupKey, key, detail, label string, upload, download int64) {
	entry := g.entries[groupKey]
	if entry == nil {
		entry = &trafficRankAccumulator{key: key, detail: detail, label: label}
		g.entries[groupKey] = entry
	}
	if upload > 0 {
		entry.uploadBytes += upload
	}
	if download > 0 {
		entry.downloadBytes += download
	}
	entry.connections++
}

func (g *trafficRankGroup) items(
	project func(*trafficRankAccumulator) (string, string, string),
) []TrafficRankItem {
	entries := make([]*trafficRankAccumulator, 0, len(g.entries))
	for _, entry := range g.entries {
		entries = append(entries, entry)
	}
	sort.SliceStable(entries, func(left, right int) bool {
		leftTotal := entries[left].uploadBytes + entries[left].downloadBytes
		rightTotal := entries[right].uploadBytes + entries[right].downloadBytes
		if leftTotal != rightTotal {
			return leftTotal > rightTotal
		}
		if entries[left].connections != entries[right].connections {
			return entries[left].connections > entries[right].connections
		}
		if entries[left].label != entries[right].label {
			return entries[left].label < entries[right].label
		}
		return entries[left].key < entries[right].key
	})
	if len(entries) > trafficRankLimit {
		entries = entries[:trafficRankLimit]
	}
	result := make([]TrafficRankItem, 0, len(entries))
	for _, entry := range entries {
		key, detail, label := project(entry)
		upload := entry.uploadBytes
		download := entry.downloadBytes
		result = append(result, TrafficRankItem{
			Key: key, Detail: detail, Label: label,
			UploadBytes: upload, DownloadBytes: download, TotalBytes: upload + download,
			Connections: entry.connections,
		})
	}
	return result
}

type trafficRankings struct {
	domains   *trafficRankGroup
	processes *trafficRankGroup
	outbounds *trafficRankGroup
	rules     *trafficRankGroup
}

func newTrafficRankings() *trafficRankings {
	return &trafficRankings{
		domains:   newTrafficRankGroup(),
		processes: newTrafficRankGroup(),
		outbounds: newTrafficRankGroup(),
		rules:     newTrafficRankGroup(),
	}
}

func (r *trafficRankings) snapshot() (
	domains []TrafficRankItem,
	processes []TrafficRankItem,
	outbounds []TrafficRankItem,
	rules []TrafficRankItem,
) {
	domains = r.domains.items(func(entry *trafficRankAccumulator) (string, string, string) {
		return entry.key, "", ""
	})
	processes = r.processes.items(func(entry *trafficRankAccumulator) (string, string, string) {
		return entry.key, "", ""
	})
	outbounds = r.outbounds.items(func(entry *trafficRankAccumulator) (string, string, string) {
		return entry.key, entry.detail, ""
	})
	rules = r.rules.items(func(entry *trafficRankAccumulator) (string, string, string) {
		return entry.key, "", entry.label
	})
	return domains, processes, outbounds, rules
}

func (r *trafficRankings) add(flow trafficFlow) {
	domain := strings.TrimSpace(flow.Domain)
	if domain == "" {
		domain = strings.TrimSpace(flow.RemoteIP)
	}
	domainKey := "\x00unknown"
	if domain != "" {
		domainKey = domain
	}
	r.domains.add(domainKey, domain, "", "", flow.Upload, flow.Download)

	processKey := "\x00unknown"
	if flow.Process != "" {
		processKey = flow.Process
	}
	r.processes.add(processKey, flow.Process, "", "", flow.Upload, flow.Download)

	outboundGroup := flow.Outbound + "\x00" + flow.OutboundDetail
	r.outbounds.add(outboundGroup, flow.Outbound, flow.OutboundDetail, "", flow.Upload, flow.Download)

	ruleGroup := "default"
	ruleKey := "default"
	ruleLabel := ""
	if flow.MatchedBy != "" && flow.MatchedBy != "default" && flow.MatchedRule != "" {
		ruleGroup = flow.MatchedBy + "\x00" + flow.MatchedRule
		ruleKey = flow.MatchedBy
		ruleLabel = flow.MatchedRule
	}
	r.rules.add(ruleGroup, ruleKey, "", ruleLabel, flow.Upload, flow.Download)
}
