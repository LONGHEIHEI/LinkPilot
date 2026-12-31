package headless

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"time"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/services"
)

const (
	eventPollInterval  = time.Second
	enginePollInterval = 2 * time.Second

	// logs.changed is an internal refresh signal; coalesce rapid app.log writes
	// so it cannot flood the JSONL stream while logs.entry carries the readable
	// structured records instead.
	logsChangedMinInterval = 3 * time.Second

	logEntryDedupeWindow = 10 * time.Second
	logEntryRateCapacity = 128
	logEntryQueueSize    = 64
)

func hashJSON(value any) string {
	data, err := json.Marshal(value)
	if err != nil {
		return fmt.Sprintf("marshal-error:%v", err)
	}
	digest := sha256.Sum256(data)
	return hex.EncodeToString(digest[:])
}

func hashString(value string) string {
	digest := sha256.Sum256([]byte(value))
	return hex.EncodeToString(digest[:])
}

func routingSettingsKey(settings services.AppSettings) string {
	return hashJSON(struct {
		Rules          []services.RoutingRule
		Order          []string
		DNSMode        string
		DNSDomainRules []services.DNSDomainRule
		DNSRewrites    []services.DNSRewriteRule
		DNSPolicy      string
		DNSServer      string
		DNSServers     []string
		DoHServers     []string
		DoTServers     []string
		DNSEgressMode  string
		DNSAdapterID   string
	}{
		settings.RoutingRules, settings.RoutingMatchOrder,
		settings.DNSMode, settings.DNSDomainRules, settings.DNSRewrites,
		settings.DNSPolicy, settings.DNSServer, settings.DNSServers,
		settings.DoHServers, settings.DoTServers, settings.DNSEgressMode, settings.DNSAdapterID,
	})
}

func diagnosticProgressKey(snapshot services.DiagnosticSnapshot) string {
	return fmt.Sprintf("%s|%s|%d|%d|%s", snapshot.State, snapshot.RunID, snapshot.Completed, snapshot.Total, snapshot.Error)
}

func diagnosticResultKey(snapshot services.DiagnosticSnapshot) string {
	if snapshot.RunID == "" || snapshot.State == "" || snapshot.State == "idle" || snapshot.State == "running" {
		return "none"
	}
	return fmt.Sprintf("%s|%s|%d", snapshot.State, snapshot.RunID, snapshot.Completed)
}

func updaterProgressKey(progress services.UpdateProgress) string {
	return fmt.Sprintf("%s|%d|%d|%s|%s|%t|%t|%t",
		progress.State, progress.Downloaded, progress.Total, progress.Message,
		progress.Stage, progress.Resumed, progress.FromPartial, progress.Retryable)
}

// logFileState captures the cheap stat result for app.log. The JSON payload is
// materialized only when the key actually changes, so unchanged poll ticks do
// not allocate a map.
type logFileState struct {
	key      string
	exists   bool
	size     int64
	modified time.Time
}

func statLogFile(directory string) logFileState {
	path := filepath.Join(directory, "app.log")
	info, err := os.Stat(path)
	if err != nil {
		return logFileState{key: "absent"}
	}
	return logFileState{
		key:      fmt.Sprintf("%d|%d", info.Size(), info.ModTime().UnixNano()),
		exists:   true,
		size:     info.Size(),
		modified: info.ModTime(),
	}
}

func (s logFileState) payload() map[string]any {
	if !s.exists {
		return map[string]any{"exists": false}
	}
	return map[string]any{
		"exists":      true,
		"size":        s.size,
		"modified_at": s.modified.UTC().Format(time.RFC3339Nano),
	}
}

// eventPollState stores the last revision/state seen by the event pump. Dirty
// tracking keys off these cheap cursors so unchanged ticks avoid cloning
// snapshots, hashing large settings graphs or reading the wallpaper file.
type eventPollState struct {
	settingsRevision    uint64
	diagnosticsRevision uint64
	appearanceState     string
	updaterProgress     services.UpdateProgress
	updaterSeeded       bool
	enginePhase         string
	engineMode          string
	engineSeeded        bool
	logsLastKey         string
	logsPending         bool
	logsEmittedAt       time.Time
}

// seedEventBaselines records the current state of every tracked topic without
// emitting, so the first real change after handshake produces one event.
func (s *Server) seedEventBaselines() {
	if s == nil || s.services == nil || s.services.Settings == nil {
		return
	}
	svc := s.services
	type baseline struct {
		topic string
		key   string
	}
	baselines := make([]baseline, 0, 11)
	add := func(topic, key string) {
		baselines = append(baselines, baseline{topic: topic, key: key})
	}

	settingsRevision := svc.Settings.Revision()
	settings := svc.Settings.Get()
	add("settings.changed", hashJSON(settings))
	add("routing.changed", s.routingEventKey(settings))
	add("ruleSets.changed", hashJSON(settings.RuleSets))

	var poll eventPollState
	poll.settingsRevision = settingsRevision

	if svc.Appearance != nil {
		if payload, err := svc.Appearance.Load(); err == nil {
			add("appearance.changed", hashString(payload))
		}
		poll.appearanceState = svc.Appearance.StateKey()
	}
	if svc.Diagnostics != nil {
		poll.diagnosticsRevision = svc.Diagnostics.Revision()
		latest := svc.Diagnostics.Latest()
		add("diagnostics.progress", diagnosticProgressKey(latest))
		add("diagnostics.result", diagnosticResultKey(latest))
		logKey := statLogFile(svc.Diagnostics.LogDirectory()).key
		add("logs.changed", logKey)
		poll.logsLastKey = logKey
	}
	if svc.Updater != nil {
		progress := svc.Updater.Progress()
		add("updater.progress", updaterProgressKey(progress))
		poll.updaterProgress = progress
		poll.updaterSeeded = true
	}

	s.pollMu.Lock()
	s.poll = poll
	s.pollMu.Unlock()

	s.trackMu.Lock()
	if s.lastKeys == nil {
		s.lastKeys = map[string]string{}
	}
	for _, entry := range baselines {
		if _, exists := s.lastKeys[entry.topic]; !exists {
			s.lastKeys[entry.topic] = entry.key
		}
	}
	s.trackMu.Unlock()
}

// trackEvent emits topic with the payload from data() only when key changed
// since the last recorded value. The first observation is a silent baseline.
// The payload is built and written outside trackMu so a slow snapshot or a
// blocked client pipe cannot stall unrelated handlers.
func (s *Server) trackEvent(topic, key string, data func() any) {
	if s == nil {
		return
	}
	s.trackMu.Lock()
	if s.lastKeys == nil {
		s.lastKeys = map[string]string{}
	}
	prev, exists := s.lastKeys[topic]
	if exists && prev == key {
		s.trackMu.Unlock()
		return
	}
	s.lastKeys[topic] = key
	s.trackMu.Unlock()
	if !exists {
		return
	}
	var payload any
	if data != nil {
		payload = data()
	}
	s.Emit(topic, payload)
}

// startEventPump launches one background state poller for one Serve session.
// Event state is polled every second and engine status every second tick.
func (s *Server) startEventPump(ctx context.Context) {
	if s == nil || s.services == nil {
		return
	}
	go func() {
		ticker := time.NewTicker(eventPollInterval)
		defer ticker.Stop()
		ticks := 0
		for {
			select {
			case <-ctx.Done():
				return
			case <-ticker.C:
				s.pollEventState()
				ticks++
				if ticks%2 == 0 {
					s.pollEngineStatus()
				}
			}
		}
	}()
}

func (s *Server) consumeSettingsRevision(revision uint64) bool {
	s.pollMu.Lock()
	defer s.pollMu.Unlock()
	if s.poll.settingsRevision == revision {
		return false
	}
	s.poll.settingsRevision = revision
	return true
}

func (s *Server) consumeDiagnosticsRevision(revision uint64) bool {
	s.pollMu.Lock()
	defer s.pollMu.Unlock()
	if s.poll.diagnosticsRevision == revision {
		return false
	}
	s.poll.diagnosticsRevision = revision
	return true
}

func (s *Server) consumeAppearanceState(state string) bool {
	s.pollMu.Lock()
	defer s.pollMu.Unlock()
	if s.poll.appearanceState == state && state != "" {
		return false
	}
	s.poll.appearanceState = state
	return true
}

func (s *Server) consumeUpdaterProgress(progress services.UpdateProgress) bool {
	s.pollMu.Lock()
	defer s.pollMu.Unlock()
	if s.poll.updaterSeeded && s.poll.updaterProgress == progress {
		return false
	}
	s.poll.updaterProgress = progress
	s.poll.updaterSeeded = true
	return true
}

func (s *Server) consumeEngineStatus(phase, mode string) bool {
	s.pollMu.Lock()
	defer s.pollMu.Unlock()
	if s.poll.engineSeeded && s.poll.enginePhase == phase && s.poll.engineMode == mode {
		return false
	}
	s.poll.enginePhase = phase
	s.poll.engineMode = mode
	s.poll.engineSeeded = true
	return true
}

func (s *Server) nowTime() time.Time {
	if s != nil && s.now != nil {
		return s.now()
	}
	return time.Now()
}

// consumeLogsChanged reports whether a stat change should emit logs.changed
// now. The first change is immediate; rapid follow-up writes coalesce until
// logsChangedMinInterval elapses, then one event carries the latest file state.
func (s *Server) consumeLogsChanged(key string) bool {
	s.pollMu.Lock()
	defer s.pollMu.Unlock()
	if s.poll.logsLastKey != key {
		s.poll.logsLastKey = key
		s.poll.logsPending = true
	}
	if !s.poll.logsPending {
		return false
	}
	now := s.nowTime()
	if !s.poll.logsEmittedAt.IsZero() && now.Sub(s.poll.logsEmittedAt) < logsChangedMinInterval {
		return false
	}
	s.poll.logsPending = false
	s.poll.logsEmittedAt = now
	return true
}

// startLogEventForwarder subscribes to the support log store and forwards
// structured entries as logs.entry events. The observer only enqueues into a
// bounded channel so slow clients can never block log writers; the worker and
// subscription share the Serve context lifetime.
func (s *Server) startLogEventForwarder(ctx context.Context) {
	if s == nil || s.services == nil || s.services.SupportLogs == nil {
		return
	}
	entries := make(chan services.SupportLogRecord, logEntryQueueSize)
	unsubscribe := s.services.SupportLogs.Subscribe(func(record services.SupportLogRecord) {
		if !s.handshaked.Load() || !s.acceptLogEntry(record) {
			return
		}
		select {
		case entries <- record:
		default:
			// Bounded queue: drop under pressure instead of blocking callers.
		}
	})
	go func() {
		defer unsubscribe()
		for {
			select {
			case <-ctx.Done():
				return
			case record := <-entries:
				s.emitLogEntry(record)
			}
		}
	}()
}

// acceptLogEntry drops high-frequency telemetry samples and deduplicates
// identical entries within a short window, keeping the rate map bounded.
func (s *Server) acceptLogEntry(record services.SupportLogRecord) bool {
	if dropNoisySupportLog(record) {
		return false
	}
	key := record.Source + "|" + record.Event + "|" + record.Level
	if record.Event == "" {
		key += "|" + record.Message
	}
	now := s.nowTime()
	s.logRateMu.Lock()
	defer s.logRateMu.Unlock()
	if s.logRateSeen == nil {
		s.logRateSeen = map[string]time.Time{}
	}
	for entryKey, seen := range s.logRateSeen {
		if now.Sub(seen) >= logEntryDedupeWindow {
			delete(s.logRateSeen, entryKey)
		}
	}
	if seen, exists := s.logRateSeen[key]; exists && now.Sub(seen) < logEntryDedupeWindow {
		return false
	}
	if len(s.logRateSeen) >= logEntryRateCapacity {
		var oldestKey string
		var oldest time.Time
		for entryKey, seen := range s.logRateSeen {
			if oldestKey == "" || seen.Before(oldest) {
				oldestKey, oldest = entryKey, seen
			}
		}
		delete(s.logRateSeen, oldestKey)
	}
	s.logRateSeen[key] = now
	return true
}

func dropNoisySupportLog(record services.SupportLogRecord) bool {
	switch record.Source {
	case "performance":
		return record.Event == "throughput_sample"
	case "steam_cdn":
		return record.Event == "runtime"
	case "tun_connectivity":
		return record.Event == "watchdog_check" && record.Level == "info"
	default:
		return false
	}
}

func (s *Server) emitLogEntry(record services.SupportLogRecord) {
	if !s.handshaked.Load() {
		return
	}
	data := map[string]any{
		"time":    record.Time.UTC().Format(time.RFC3339Nano),
		"level":   record.Level,
		"source":  record.Source,
		"message": record.Message,
	}
	if record.Event != "" {
		data["event"] = record.Event
	}
	s.Emit("logs.entry", data)
}

func (s *Server) pollEventState() {
	if !s.handshaked.Load() {
		return
	}
	svc := s.services
	if svc == nil || svc.Settings == nil {
		return
	}

	if s.consumeSettingsRevision(svc.Settings.Revision()) {
		settings := svc.Settings.Get()
		settingsKey := hashJSON(settings)
		s.trackEvent("settings.changed", settingsKey, func() any {
			return map[string]any{
				"config_path": svc.Settings.ConfigPath(),
				"settings":    settings,
			}
		})

		routingKey := s.routingEventKey(settings)
		s.trackEvent("routing.changed", routingKey, func() any {
			if snapshot, err := s.routingSnapshot(); err == nil {
				return snapshot
			}
			rules := append([]services.RoutingRule(nil), settings.RoutingRules...)
			order := append([]string(nil), settings.RoutingMatchOrder...)
			return map[string]any{"rules": rules, "match_order": order}
		})

		ruleSetsKey := hashJSON(settings.RuleSets)
		s.trackEvent("ruleSets.changed", ruleSetsKey, func() any {
			if svc.RuleSets == nil {
				return []services.RuleSet{}
			}
			return svc.RuleSets.List()
		})
	}

	if svc.Appearance != nil {
		state := svc.Appearance.StateKey()
		if s.consumeAppearanceState(state) {
			if payload, err := svc.Appearance.Load(); err == nil {
				key := hashString(payload)
				s.trackEvent("appearance.changed", key, func() any {
					return map[string]any{"payload": payload}
				})
			}
		}
	}

	if svc.Diagnostics != nil {
		if s.consumeDiagnosticsRevision(svc.Diagnostics.Revision()) {
			latest := svc.Diagnostics.Latest()
			progressKey := diagnosticProgressKey(latest)
			s.trackEvent("diagnostics.progress", progressKey, func() any { return latest })
			resultKey := diagnosticResultKey(latest)
			if resultKey != "none" {
				s.trackEvent("diagnostics.result", resultKey, func() any { return latest })
			}
		}
		logState := statLogFile(svc.Diagnostics.LogDirectory())
		if s.consumeLogsChanged(logState.key) {
			s.trackEvent("logs.changed", logState.key, func() any { return logState.payload() })
		}
	}

	if svc.Updater != nil {
		progress := svc.Updater.Progress()
		if s.consumeUpdaterProgress(progress) {
			key := updaterProgressKey(progress)
			s.trackEvent("updater.progress", key, func() any { return progress })
		}
	}
}

func (s *Server) pollEngineStatus() {
	if s == nil || !s.handshaked.Load() || s.services == nil || s.services.Engine == nil {
		return
	}
	status, err := s.services.Engine.TrayStatus()
	if err != nil {
		return
	}
	if !s.consumeEngineStatus(status.Phase, status.Mode) {
		return
	}
	key := status.Phase + "|" + status.Mode
	s.trackEvent("engine.status", key, func() any { return status })
}

// The phase-1 handler methods are implemented in handlers.go. Keeping the
// dispatch table here makes the supported method list easy to audit.
func (s *Server) dispatchPhase1(ctx context.Context, req *Request) (any, *RPCError, func(), bool) {
	method, ok := phase1Handlers[req.Method]
	if !ok {
		return nil, nil, nil, false
	}
	result, rpcErr, after := method(s, ctx, req.Params)
	return result, rpcErr, after, true
}
