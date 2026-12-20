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

	"github.com/Hypostasis-Cat/HypoMux/desktop/internal/services"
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
		Rules []services.RoutingRule
		Order []string
	}{settings.RoutingRules, settings.RoutingMatchOrder})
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
	return fmt.Sprintf("%s|%d|%d|%s", progress.State, progress.Downloaded, progress.Total, progress.Message)
}

func logFileState(directory string) (string, map[string]any) {
	path := filepath.Join(directory, "app.log")
	info, err := os.Stat(path)
	if err != nil {
		return "absent", map[string]any{"exists": false}
	}
	key := fmt.Sprintf("%d|%d", info.Size(), info.ModTime().UnixNano())
	return key, map[string]any{
		"exists":      true,
		"size":        info.Size(),
		"modified_at": info.ModTime().UTC().Format(time.RFC3339Nano),
	}
}

// seedEventBaselines records the current state of every tracked topic without
// emitting, so the first real change after handshake produces one event.
func (s *Server) seedEventBaselines() {
	if s == nil || s.services == nil || s.services.Settings == nil {
		return
	}
	svc := s.services
	s.trackMu.Lock()
	defer s.trackMu.Unlock()
	set := func(topic, key string) {
		if _, exists := s.lastKeys[topic]; !exists {
			s.lastKeys[topic] = key
		}
	}
	settings := svc.Settings.Get()
	set("settings.changed", hashJSON(settings))
	set("routing.changed", routingSettingsKey(settings))
	set("ruleSets.changed", hashJSON(settings.RuleSets))
	if svc.Appearance != nil {
		if payload, err := svc.Appearance.Load(); err == nil {
			set("appearance.changed", hashString(payload))
		}
	}
	if svc.Diagnostics != nil {
		latest := svc.Diagnostics.Latest()
		set("diagnostics.progress", diagnosticProgressKey(latest))
		set("diagnostics.result", diagnosticResultKey(latest))
		set("nat.changed", hashJSON(svc.Diagnostics.NATLatest()))
		set("logs.changed", func() string {
			key, _ := logFileState(svc.Diagnostics.LogDirectory())
			return key
		}())
	}
	if svc.Updater != nil {
		set("updater.progress", updaterProgressKey(svc.Updater.Progress()))
	}
}

// trackEvent emits topic with the payload from data() only when key changed
// since the last recorded value. The first observation is a silent baseline.
func (s *Server) trackEvent(topic, key string, data func() any) {
	if s == nil {
		return
	}
	s.trackMu.Lock()
	defer s.trackMu.Unlock()
	if s.lastKeys == nil {
		s.lastKeys = map[string]string{}
	}
	prev, exists := s.lastKeys[topic]
	if !exists {
		s.lastKeys[topic] = key
		return
	}
	if prev == key {
		return
	}
	s.lastKeys[topic] = key
	s.Emit(topic, data())
}

// startEventPump launches the background state pollers for one Serve session.
func (s *Server) startEventPump(ctx context.Context) {
	if s == nil || s.services == nil {
		return
	}
	go func() {
		ticker := time.NewTicker(400 * time.Millisecond)
		defer ticker.Stop()
		for {
			select {
			case <-ctx.Done():
				return
			case <-ticker.C:
				s.pollEventState()
			}
		}
	}()
	go func() {
		ticker := time.NewTicker(2 * time.Second)
		defer ticker.Stop()
		for {
			select {
			case <-ctx.Done():
				return
			case <-ticker.C:
				s.pollEngineStatus()
			}
		}
	}()
}

func (s *Server) pollEventState() {
	if !s.handshaked.Load() {
		return
	}
	svc := s.services
	if svc == nil || svc.Settings == nil {
		return
	}
	settings := svc.Settings.Get()

	settingsKey := hashJSON(settings)
	if settingsKey != s.trackedKey("settings.changed") {
		s.trackEvent("settings.changed", settingsKey, func() any {
			return map[string]any{
				"config_path": svc.Settings.ConfigPath(),
				"settings":    settings,
				"migration":   svc.Settings.MigrationStatus(),
			}
		})
	}

	routingKey := routingSettingsKey(settings)
	if routingKey != s.trackedKey("routing.changed") {
		rules := append([]services.RoutingRule(nil), settings.RoutingRules...)
		order := append([]string(nil), settings.RoutingMatchOrder...)
		s.trackEvent("routing.changed", routingKey, func() any {
			if snapshot, err := svc.Routing.Snapshot(); err == nil {
				return snapshot
			}
			return map[string]any{"rules": rules, "match_order": order}
		})
	}

	ruleSetsKey := hashJSON(settings.RuleSets)
	if ruleSetsKey != s.trackedKey("ruleSets.changed") {
		s.trackEvent("ruleSets.changed", ruleSetsKey, func() any {
			return svc.RuleSets.List()
		})
	}

	if svc.Appearance != nil {
		if payload, err := svc.Appearance.Load(); err == nil {
			key := hashString(payload)
			if key != s.trackedKey("appearance.changed") {
				s.trackEvent("appearance.changed", key, func() any {
					return map[string]any{"payload": payload}
				})
			}
		}
	}

	if svc.Diagnostics != nil {
		latest := svc.Diagnostics.Latest()
		progressKey := diagnosticProgressKey(latest)
		if progressKey != s.trackedKey("diagnostics.progress") {
			s.trackEvent("diagnostics.progress", progressKey, func() any { return latest })
		}
		resultKey := diagnosticResultKey(latest)
		if resultKey != "none" && resultKey != s.trackedKey("diagnostics.result") {
			s.trackEvent("diagnostics.result", resultKey, func() any { return latest })
		}
		nat := svc.Diagnostics.NATLatest()
		natKey := hashJSON(nat)
		if natKey != s.trackedKey("nat.changed") {
			s.trackEvent("nat.changed", natKey, func() any { return nat })
		}
		logKey, logData := logFileState(svc.Diagnostics.LogDirectory())
		if logKey != s.trackedKey("logs.changed") {
			s.trackEvent("logs.changed", logKey, func() any { return logData })
		}
	}

	if svc.Updater != nil {
		progress := svc.Updater.Progress()
		key := updaterProgressKey(progress)
		if key != s.trackedKey("updater.progress") {
			s.trackEvent("updater.progress", key, func() any { return progress })
		}
	}
}

func (s *Server) trackedKey(topic string) string {
	s.trackMu.Lock()
	defer s.trackMu.Unlock()
	return s.lastKeys[topic]
}

func (s *Server) pollEngineStatus() {
	if s == nil || !s.handshaked.Load() || s.services == nil || s.services.Engine == nil {
		return
	}
	status, err := s.services.Engine.TrayStatus()
	if err != nil {
		return
	}
	key := status.Phase + "|" + status.Mode
	if key == s.trackedKey("engine.status") {
		return
	}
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
