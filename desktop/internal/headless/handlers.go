package headless

import (
	"context"
	"encoding/json"
	"net/url"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"unicode"

	"github.com/Hypostasis-Cat/HypoMux/desktop/internal/platform"
	"github.com/Hypostasis-Cat/HypoMux/desktop/internal/services"
)

// phase1Handlers maps every Phase 1 protocol method to its handler. The map is
// static and only whitelisted methods are reachable from requests.
var phase1Handlers = map[string]func(*Server, context.Context, json.RawMessage) (any, *RPCError, func()){
	"settings.update":                (*Server).handleSettingsUpdate,
	"settings.setAutostart":          (*Server).handleSettingsSetAutostart,
	"settings.setAutoStartEngine":    (*Server).handleSettingsSetAutoStartEngine,
	"settings.migrateLegacy":         (*Server).handleSettingsMigrateLegacy,
	"settings.rollbackLegacy":        (*Server).handleSettingsRollbackLegacy,
	"autostart.get":                  (*Server).handleAutostartGet,
	"autostart.set":                  (*Server).handleAutostartSet,
	"engine.start":                   (*Server).handleEngineStart,
	"engine.stop":                    (*Server).handleEngineStop,
	"engine.connections":             (*Server).handleEngineConnections,
	"engine.trayStatus":              (*Server).handleEngineTrayStatus,
	"engine.saveScheduling":          (*Server).handleEngineSaveScheduling,
	"engine.hotspot.adapters":        (*Server).handleEngineHotspotAdapters,
	"engine.hotspot.status":          (*Server).handleEngineHotspotStatus,
	"engine.hotspot.preferences":     (*Server).handleEngineHotspotPreferences,
	"engine.hotspot.savePreferences": (*Server).handleEngineSaveHotspotPreferences,
	"engine.hotspot.sessionConfig":   (*Server).handleEngineHotspotSessionConfig,
	"engine.hotspot.start":           (*Server).handleEngineStartHotspot,
	"engine.hotspot.stop":            (*Server).handleEngineStopHotspot,
	"engine.steamCdn.status":         (*Server).handleEngineSteamCDNStatus,
	"engine.steamCdn.setEnabled":     (*Server).handleEngineSetSteamCDNEnabled,
	"adapter.refresh":                (*Server).handleAdapterRefresh,
	"adapter.saveSelection":          (*Server).handleAdapterSaveSelection,
	"blockedDomains.add":             (*Server).handleBlockedDomainsAdd,
	"blockedDomains.replaceRuntime":  (*Server).handleBlockedDomainsReplaceRuntime,
	"routing.save":                   (*Server).handleRoutingSave,
	"routing.validate":               (*Server).handleRoutingValidate,
	"routing.previewBatch":           (*Server).handleRoutingPreviewBatch,
	"routing.listProcesses":          (*Server).handleRoutingListProcesses,
	"routing.listProcessChoices":     (*Server).handleRoutingListProcessChoices,
	"routing.import":                 (*Server).handleRoutingImport,
	"routing.export":                 (*Server).handleRoutingExport,
	"ruleSets.list":                  (*Server).handleRuleSetsList,
	"ruleSets.entries":               (*Server).handleRuleSetsEntries,
	"ruleSets.save":                  (*Server).handleRuleSetsSave,
	"ruleSets.update":                (*Server).handleRuleSetsUpdate,
	"diagnostics.latest":             (*Server).handleDiagnosticsLatest,
	"diagnostics.run":                (*Server).handleDiagnosticsRun,
	"diagnostics.cancel":             (*Server).handleDiagnosticsCancel,
	"diagnostics.logs":               (*Server).handleDiagnosticsLogs,
	"diagnostics.exportLogs":         (*Server).handleDiagnosticsExportLogs,
	"diagnostics.openLogDirectory":   (*Server).handleDiagnosticsOpenLogDirectory,
	"diagnostics.nat.latest":         (*Server).handleDiagnosticsNATLatest,
	"diagnostics.nat.run":            (*Server).handleDiagnosticsNATRun,
	"diagnostics.nat.cancel":         (*Server).handleDiagnosticsNATCancel,
	"diagnostics.nat.servers":        (*Server).handleDiagnosticsNATServers,
	"diagnostics.nat.selectServer":   (*Server).handleDiagnosticsNATSelectServer,
	"diagnostics.nat.addServer":      (*Server).handleDiagnosticsNATAddServer,
	"diagnostics.nat.removeServer":   (*Server).handleDiagnosticsNATRemoveServer,
	"diagnostics.nat.resetServers":   (*Server).handleDiagnosticsNATResetServers,
	"diagnostics.nat.firewallState":  (*Server).handleDiagnosticsNATFirewallState,
	"diagnostics.nat.allowFirewall":  (*Server).handleDiagnosticsNATAllowFirewall,
	"mtu.current":                    (*Server).handleMTUCurrent,
	"mtu.detect":                     (*Server).handleMTUDetect,
	"mtu.cancel":                     (*Server).handleMTUCancel,
	"mtu.apply":                      (*Server).handleMTUApply,
	"mtu.restore":                    (*Server).handleMTURestore,
	"tun.preflight":                  (*Server).handleTunPreflight,
	"tun.latest":                     (*Server).handleTunLatest,
	"wfp.repair":                     (*Server).handleWFPRepair,
	"appearance.snapshot":            (*Server).handleAppearanceSnapshot,
	"appearance.update":              (*Server).handleAppearanceUpdate,
	"appearance.importWallpaper":     (*Server).handleAppearanceImportWallpaper,
	"updater.check":                  (*Server).handleUpdaterCheck,
	"updater.download":               (*Server).handleUpdaterDownload,
	"updater.launchInstaller":        (*Server).handleUpdaterLaunchInstaller,
	"updater.progress":               (*Server).handleUpdaterProgress,
	"host.openDirectory":             (*Server).handleHostOpenDirectory,
	"host.openURL":                   (*Server).handleHostOpenURL,
	"host.quit":                      (*Server).handleHostQuit,
	"system.about":                   (*Server).handleSystemAbout,
	"ai.config":                      (*Server).handleAIConfig,
	"ai.saveConfig":                  (*Server).handleAISaveConfig,
	"ai.models":                      (*Server).handleAIModels,
	"ai.snapshot":                    (*Server).handleAISnapshot,
	"ai.send":                        (*Server).handleAISend,
	"ai.cancel":                      (*Server).handleAICancel,
	"ai.decide":                      (*Server).handleAIDecide,
	"ai.clearHistory":                (*Server).handleAIClearHistory,
	"ai.testConnection":              (*Server).handleAITestConnection,
	"ai.mcpStatus":                   (*Server).handleAIMCPStatus,
	"ai.enableMcp":                   (*Server).handleAIEnableMCP,
	"ai.disableMcp":                  (*Server).handleAIDisableMCP,
}

type opResult[T any] struct {
	value T
	err   error
}

func awaitOp[T any](ctx context.Context, op func() (T, error)) (T, error) {
	ch := make(chan opResult[T], 1)
	go func() {
		value, err := op()
		ch <- opResult[T]{value: value, err: err}
	}()
	select {
	case result := <-ch:
		return result.value, result.err
	case <-ctx.Done():
		var zero T
		return zero, ctx.Err()
	}
}

func awaitErr(ctx context.Context, op func() error) error {
	_, err := awaitOp(ctx, func() (struct{}, error) { return struct{}{}, op() })
	return err
}

func (s *Server) redactPaths(message string) string {
	type rootLabel struct {
		root  string
		label string
	}
	roots := make([]rootLabel, 0, 4)
	if home, err := os.UserHomeDir(); err == nil && len(home) > 3 {
		roots = append(roots, rootLabel{root: home, label: "<home>"})
	}
	if temp := os.TempDir(); len(temp) > 3 {
		roots = append(roots, rootLabel{root: temp, label: "<temp>"})
	}
	if s != nil && s.services != nil && s.services.Settings != nil {
		if configPath := s.services.Settings.ConfigPath(); configPath != "" {
			roots = append(roots, rootLabel{root: filepath.Dir(configPath), label: "<data>"})
		}
	}
	// Longest paths first so a temp directory nested under the home directory
	// is reported as <temp>/... rather than <home>/AppData/.../Temp/...
	sort.SliceStable(roots, func(i, j int) bool { return len(roots[i].root) > len(roots[j].root) })
	pairs := make([]string, 0, len(roots)*4)
	seen := map[string]bool{}
	for _, entry := range roots {
		for _, value := range []string{entry.root, filepath.ToSlash(entry.root)} {
			value = strings.TrimSpace(value)
			if value == "" || len(value) <= 3 || seen[value] {
				continue
			}
			seen[value] = true
			pairs = append(pairs, value, entry.label)
		}
	}
	if len(pairs) == 0 {
		return message
	}
	return strings.NewReplacer(pairs...).Replace(message)
}

func (s *Server) serviceError(ctx context.Context, err error, service string) *RPCError {
	if err == nil {
		err = os.ErrInvalid
	}
	if ctx != nil && ctx.Err() != nil {
		return contextRPCError(ctx)
	}
	return rpcError(CodeServiceError, "service_error", s.redactPaths(err.Error()), map[string]any{"service": service})
}

func (s *Server) settingsEventPayload(settings services.AppSettings) map[string]any {
	return map[string]any{
		"config_path": s.services.Settings.ConfigPath(),
		"settings":    settings,
		"migration":   s.services.Settings.MigrationStatus(),
	}
}

func (s *Server) emitSettingsChanged(settings services.AppSettings) map[string]any {
	payload := s.settingsEventPayload(settings)
	key := hashJSON(settings)
	s.trackEvent("settings.changed", key, func() any { return payload })
	return payload
}

func (s *Server) emitRoutingChanged(snapshot services.RoutingSnapshot) {
	settings := s.services.Settings.Get()
	key := routingSettingsKey(settings)
	s.trackEvent("routing.changed", key, func() any { return snapshot })
}

func (s *Server) emitRuleSetsChanged(list []services.RuleSet) []services.RuleSet {
	if list == nil {
		list = []services.RuleSet{}
	}
	key := hashJSON(list)
	s.trackEvent("ruleSets.changed", key, func() any { return list })
	return list
}

func (s *Server) emitAppearanceChanged(payload string) {
	key := hashString(payload)
	s.trackEvent("appearance.changed", key, func() any {
		return map[string]any{"payload": payload}
	})
}

// ---- settings -----------------------------------------------------------

func (s *Server) handleSettingsUpdate(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Settings services.AppSettings `json:"settings"`
		Fields   []string             `json:"fields"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	if len(payload.Fields) == 0 {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "fields must not be empty", nil), nil
	}
	updated, err := s.services.Settings.UpdateFields(payload.Settings, payload.Fields)
	if err != nil {
		return nil, s.serviceError(ctx, err, "settings"), nil
	}
	payloadOut := s.emitSettingsChanged(updated)
	return payloadOut, nil, nil
}

func (s *Server) handleSettingsSetAutostart(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Enabled bool `json:"enabled"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	updated, err := s.services.Settings.SetAutostart(payload.Enabled)
	if err != nil {
		return nil, s.serviceError(ctx, err, "settings"), nil
	}
	return s.emitSettingsChanged(updated), nil, nil
}

func (s *Server) handleSettingsSetAutoStartEngine(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Enabled bool `json:"enabled"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	updated, err := s.services.Settings.SetAutoStartEngine(payload.Enabled)
	if err != nil {
		return nil, s.serviceError(ctx, err, "settings"), nil
	}
	return s.emitSettingsChanged(updated), nil, nil
}

func (s *Server) handleSettingsMigrateLegacy(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	updated, err := s.services.Settings.MigrateLegacy()
	if err != nil {
		return nil, s.serviceError(ctx, err, "settings"), nil
	}
	return s.emitSettingsChanged(updated), nil, nil
}

func (s *Server) handleSettingsRollbackLegacy(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	updated, err := s.services.Settings.RollbackLegacyMigration()
	if err != nil {
		return nil, s.serviceError(ctx, err, "settings"), nil
	}
	return s.emitSettingsChanged(updated), nil, nil
}

// ---- autostart ----------------------------------------------------------

func (s *Server) handleAutostartGet(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	enabled, err := platform.AutostartEnabled()
	if err != nil {
		return nil, s.serviceError(ctx, err, "autostart"), nil
	}
	settings := s.services.Settings.Get()
	return map[string]any{
		"enabled":           enabled,
		"configured":        settings.Autostart,
		"auto_start_engine": settings.AutoStartEngine,
	}, nil, nil
}

func (s *Server) handleAutostartSet(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Enabled bool `json:"enabled"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	updated, err := s.services.Settings.SetAutostart(payload.Enabled)
	if err != nil {
		return nil, s.serviceError(ctx, err, "autostart"), nil
	}
	return s.emitSettingsChanged(updated), nil, nil
}

// ---- engine -------------------------------------------------------------

func (s *Server) handleEngineStart(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Mode string `json:"mode"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	mode := strings.TrimSpace(payload.Mode)
	if mode == "" {
		mode = s.services.Settings.Get().Mode
	}
	snapshot, err := awaitOp(ctx, func() (services.EngineSnapshot, error) {
		return s.services.Engine.Start(mode)
	})
	if err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, s.serviceError(ctx, err, "engine"), nil
	}
	return snapshot, nil, nil
}

func (s *Server) handleEngineStop(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	snapshot, err := awaitOp(ctx, func() (services.EngineSnapshot, error) {
		return s.services.Engine.Stop()
	})
	if err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, s.serviceError(ctx, err, "engine"), nil
	}
	return snapshot, nil, nil
}

func (s *Server) handleEngineConnections(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	snapshot, err := awaitOp(ctx, s.services.Engine.Connections)
	if err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, s.serviceError(ctx, err, "engine"), nil
	}
	return snapshot, nil, nil
}

func (s *Server) handleEngineTrayStatus(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	status, err := awaitOp(ctx, s.services.Engine.TrayStatus)
	if err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, s.serviceError(ctx, err, "engine"), nil
	}
	return status, nil, nil
}

func (s *Server) handleEngineSaveScheduling(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Mode     string                 `json:"mode"`
		Strategy string                 `json:"strategy"`
		Adapters []services.AdapterView `json:"adapters"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	if strings.TrimSpace(payload.Mode) == "" {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "mode is required", nil), nil
	}
	list, err := awaitOp(ctx, func() ([]services.AdapterView, error) {
		return s.services.Engine.SaveScheduling(payload.Mode, payload.Strategy, payload.Adapters)
	})
	if err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, s.serviceError(ctx, err, "engine"), nil
	}
	s.emitSettingsChanged(s.services.Settings.Get())
	if list == nil {
		list = []services.AdapterView{}
	}
	return map[string]any{"adapters": list}, nil, nil
}

func (s *Server) handleEngineHotspotAdapters(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	list, err := s.services.Engine.HotspotAdapters()
	if err != nil {
		return nil, s.serviceError(ctx, err, "engine"), nil
	}
	if list == nil {
		list = []services.HotspotAdapter{}
	}
	return list, nil, nil
}

func (s *Server) handleEngineHotspotStatus(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	return s.services.Engine.HotspotStatus(), nil, nil
}

func (s *Server) handleEngineHotspotPreferences(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	config, err := s.services.Engine.HotspotPreferences()
	if err != nil {
		return nil, s.serviceError(ctx, err, "engine"), nil
	}
	return config, nil, nil
}

func (s *Server) handleEngineSaveHotspotPreferences(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Config services.HotspotConfig `json:"config"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	if err := s.services.Engine.SaveHotspotPreferences(payload.Config); err != nil {
		return nil, s.serviceError(ctx, err, "engine"), nil
	}
	return map[string]any{"ok": true}, nil, nil
}

func (s *Server) handleEngineHotspotSessionConfig(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		SessionID string `json:"session_id"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	if strings.TrimSpace(payload.SessionID) == "" {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "session_id is required", nil), nil
	}
	config, err := s.services.Engine.HotspotSessionConfig(payload.SessionID)
	if err != nil {
		return nil, s.serviceError(ctx, err, "engine"), nil
	}
	return config, nil, nil
}

func (s *Server) handleEngineStartHotspot(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Config services.HotspotConfig `json:"config"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	status, err := awaitOp(ctx, func() (services.HotspotStatus, error) {
		return s.services.Engine.StartHotspot(payload.Config)
	})
	if err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, s.serviceError(ctx, err, "engine"), nil
	}
	return status, nil, nil
}

func (s *Server) handleEngineStopHotspot(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	status, err := awaitOp(ctx, s.services.Engine.StopHotspot)
	if err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, s.serviceError(ctx, err, "engine"), nil
	}
	return status, nil, nil
}

func (s *Server) handleEngineSteamCDNStatus(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Reset bool `json:"reset"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	status, err := s.services.Engine.SteamCDNStatus(payload.Reset)
	if err != nil {
		return nil, s.serviceError(ctx, err, "engine"), nil
	}
	return status, nil, nil
}

func (s *Server) handleEngineSetSteamCDNEnabled(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Enabled bool `json:"enabled"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	updated, err := s.services.Engine.SetSteamCDNEnabled(payload.Enabled)
	if err != nil {
		return nil, s.serviceError(ctx, err, "engine"), nil
	}
	s.emitSettingsChanged(updated)
	return updated, nil, nil
}

// ---- adapters -----------------------------------------------------------

func (s *Server) handleAdapterRefresh(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	list, err := s.services.Adapters.Refresh()
	if err != nil {
		return nil, s.serviceError(ctx, err, "adapters"), nil
	}
	if list == nil {
		list = []services.AdapterView{}
	}
	return map[string]any{"adapters": list}, nil, nil
}

func (s *Server) handleAdapterSaveSelection(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Mode     string                 `json:"mode"`
		Weighted bool                   `json:"weighted"`
		Strategy string                 `json:"strategy"`
		Adapters []services.AdapterView `json:"adapters"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	if strings.TrimSpace(payload.Mode) == "" {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "mode is required", nil), nil
	}
	list, err := awaitOp(ctx, func() ([]services.AdapterView, error) {
		if strings.TrimSpace(payload.Strategy) != "" {
			return s.services.Engine.SaveScheduling(payload.Mode, payload.Strategy, payload.Adapters)
		}
		return s.services.Adapters.SaveSelection(payload.Mode, payload.Weighted, payload.Adapters)
	})
	if err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, s.serviceError(ctx, err, "adapters"), nil
	}
	s.emitSettingsChanged(s.services.Settings.Get())
	if list == nil {
		list = []services.AdapterView{}
	}
	return map[string]any{"adapters": list}, nil, nil
}

// ---- blocked domains ----------------------------------------------------

func (s *Server) handleBlockedDomainsAdd(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Adapter string `json:"adapter"`
		Domain  string `json:"domain"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	if strings.TrimSpace(payload.Adapter) == "" || strings.TrimSpace(payload.Domain) == "" {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "adapter and domain are required", nil), nil
	}
	if err := s.services.BlockedDomains.Add(payload.Adapter, payload.Domain); err != nil {
		return nil, s.serviceError(ctx, err, "blocked_domains"), nil
	}
	return map[string]any{"ok": true}, nil, s.emitBlockedDomains
}

func (s *Server) handleBlockedDomainsReplaceRuntime(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Entries []services.BlockedDomainEntry `json:"entries"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	if err := s.services.BlockedDomains.ReplaceRuntime(payload.Entries); err != nil {
		return nil, s.serviceError(ctx, err, "blocked_domains"), nil
	}
	return map[string]any{"ok": true}, nil, s.emitBlockedDomains
}

// ---- routing ------------------------------------------------------------

func (s *Server) handleRoutingSave(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Rules    []services.RoutingRule `json:"rules"`
		Order    []string               `json:"order"`
		Revision *string                `json:"revision"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	if len(payload.Order) == 0 {
		payload.Order = []string{"process", "domain", "ip"}
	}
	snapshot, err := awaitOp(ctx, func() (services.RoutingSnapshot, error) {
		if payload.Revision != nil {
			return s.services.Routing.SaveOrderedChecked(payload.Rules, payload.Order, *payload.Revision)
		}
		return s.services.Routing.SaveOrdered(payload.Rules, payload.Order)
	})
	if err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, s.serviceError(ctx, err, "routing"), nil
	}
	s.emitRoutingChanged(snapshot)
	s.emitSettingsChanged(s.services.Settings.Get())
	return snapshot, nil, nil
}

func (s *Server) handleRoutingValidate(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Rule     services.RoutingRule   `json:"rule"`
		Existing []services.RoutingRule `json:"existing"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	return s.services.Routing.Validate(payload.Rule, payload.Existing), nil, nil
}

func (s *Server) handleRoutingPreviewBatch(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		MatchType string                 `json:"match_type"`
		Values    []string               `json:"values"`
		Outbound  string                 `json:"outbound"`
		Existing  []services.RoutingRule `json:"existing"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	preview, err := s.services.Routing.PreviewBatch(payload.MatchType, payload.Values, payload.Outbound, payload.Existing)
	if err != nil {
		return nil, s.serviceError(ctx, err, "routing"), nil
	}
	return preview, nil, nil
}

func (s *Server) handleRoutingListProcesses(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	processes, err := s.services.Routing.ListProcesses()
	if err != nil {
		return nil, s.serviceError(ctx, err, "routing"), nil
	}
	if processes == nil {
		processes = []string{}
	}
	return processes, nil, nil
}

func (s *Server) handleRoutingListProcessChoices(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	choices, err := s.services.Routing.ListProcessChoices()
	if err != nil {
		return nil, s.serviceError(ctx, err, "routing"), nil
	}
	if choices == nil {
		choices = []services.RunningProcess{}
	}
	return choices, nil, nil
}

func (s *Server) handleRoutingImport(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Path string `json:"path"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	path := strings.TrimSpace(payload.Path)
	if path == "" || strings.ContainsRune(path, 0) || len(path) > 4096 {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "path is required and must not contain NUL", nil), nil
	}
	snapshot, err := awaitOp(ctx, func() (services.RoutingSnapshot, error) {
		return s.services.Routing.ImportPath(path)
	})
	if err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, s.serviceError(ctx, err, "routing"), nil
	}
	s.emitRoutingChanged(snapshot)
	s.emitSettingsChanged(s.services.Settings.Get())
	return snapshot, nil, nil
}

func (s *Server) handleRoutingExport(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Rules []services.RoutingRule `json:"rules"`
		Order []string               `json:"order"`
		Path  string                 `json:"path"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	path := strings.TrimSpace(payload.Path)
	if path == "" || strings.ContainsRune(path, 0) || len(path) > 4096 {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "export path is required and must not contain NUL", nil), nil
	}
	if len(payload.Order) == 0 {
		payload.Order = []string{"process", "domain", "ip"}
	}
	exported, err := s.services.Routing.ExportPath(payload.Rules, payload.Order, path)
	if err != nil {
		return nil, s.serviceError(ctx, err, "routing"), nil
	}
	return map[string]any{"path": exported}, nil, nil
}

// ---- rule sets ----------------------------------------------------------

func (s *Server) handleRuleSetsList(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	list := s.services.RuleSets.List()
	if list == nil {
		list = []services.RuleSet{}
	}
	return list, nil, nil
}

func (s *Server) handleRuleSetsEntries(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		ID     string `json:"id"`
		Query  string `json:"query"`
		Offset int    `json:"offset"`
		Limit  int    `json:"limit"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	if strings.TrimSpace(payload.ID) == "" {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "id is required", nil), nil
	}
	if payload.Offset < 0 || payload.Limit < 0 {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "offset and limit must not be negative", nil), nil
	}
	entries, err := s.services.RuleSets.Entries(payload.ID, payload.Query, payload.Offset, payload.Limit)
	if err != nil {
		return nil, s.serviceError(ctx, err, "rule_sets"), nil
	}
	return entries, nil, nil
}

func (s *Server) handleRuleSetsSave(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Sets []services.RuleSet `json:"sets"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	list, err := awaitOp(ctx, func() ([]services.RuleSet, error) {
		return s.services.RuleSets.Save(payload.Sets)
	})
	if err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, s.serviceError(ctx, err, "rule_sets"), nil
	}
	s.emitRuleSetsChanged(list)
	s.emitSettingsChanged(s.services.Settings.Get())
	return list, nil, nil
}

func (s *Server) handleRuleSetsUpdate(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		ID string `json:"id"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	if strings.TrimSpace(payload.ID) == "" {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "id is required", nil), nil
	}
	list, err := awaitOp(ctx, func() ([]services.RuleSet, error) {
		return s.services.RuleSets.Update(payload.ID)
	})
	if err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, s.serviceError(ctx, err, "rule_sets"), nil
	}
	s.emitRuleSetsChanged(list)
	s.emitSettingsChanged(s.services.Settings.Get())
	return list, nil, nil
}

// ---- diagnostics --------------------------------------------------------

func (s *Server) handleDiagnosticsLatest(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	return s.services.Diagnostics.Latest(), nil, nil
}

func (s *Server) handleDiagnosticsRun(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		AdapterIDs []string `json:"adapter_ids"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	ch := make(chan opResult[services.DiagnosticSnapshot], 1)
	go func() {
		snapshot, err := s.services.Diagnostics.Run(payload.AdapterIDs)
		ch <- opResult[services.DiagnosticSnapshot]{value: snapshot, err: err}
	}()
	select {
	case result := <-ch:
		if result.err != nil {
			return nil, s.serviceError(ctx, result.err, "diagnostics"), nil
		}
		return result.value, nil, nil
	case <-ctx.Done():
		s.services.Diagnostics.Cancel()
		return nil, contextRPCError(ctx), nil
	}
}

func (s *Server) handleDiagnosticsCancel(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	return s.services.Diagnostics.Cancel(), nil, nil
}

func (s *Server) handleDiagnosticsLogs(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	return s.services.Diagnostics.Logs(), nil, nil
}

func (s *Server) handleDiagnosticsExportLogs(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Path string `json:"path"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	path := strings.TrimSpace(payload.Path)
	if path == "" || strings.ContainsRune(path, 0) || len(path) > 4096 {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "path is required", nil), nil
	}
	exported, err := s.services.Diagnostics.ExportLogsTo(path)
	if err != nil {
		return nil, s.serviceError(ctx, err, "diagnostics"), nil
	}
	return map[string]any{"path": exported}, nil, nil
}

func (s *Server) handleDiagnosticsOpenLogDirectory(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	if err := s.services.Diagnostics.OpenLogDirectory(); err != nil {
		return nil, s.serviceError(ctx, err, "diagnostics"), nil
	}
	return map[string]any{"ok": true}, nil, nil
}

func (s *Server) handleDiagnosticsNATLatest(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	return s.services.Diagnostics.NATLatest(), nil, nil
}

func (s *Server) handleDiagnosticsNATRun(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		AdapterID string `json:"adapter_id"`
		ServerID  string `json:"server_id"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	if strings.TrimSpace(payload.AdapterID) == "" {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "adapter_id is required", nil), nil
	}
	ch := make(chan opResult[services.NATDetectionResult], 1)
	go func() {
		result, err := s.services.Diagnostics.RunNAT(payload.AdapterID, payload.ServerID)
		ch <- opResult[services.NATDetectionResult]{value: result, err: err}
	}()
	select {
	case result := <-ch:
		if result.err != nil {
			return nil, s.serviceError(ctx, result.err, "diagnostics"), nil
		}
		return result.value, nil, nil
	case <-ctx.Done():
		s.services.Diagnostics.CancelNAT()
		return nil, contextRPCError(ctx), nil
	}
}

func (s *Server) handleDiagnosticsNATCancel(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	return s.services.Diagnostics.CancelNAT(), nil, nil
}

func (s *Server) handleDiagnosticsNATServers(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	return s.services.Diagnostics.NATServers(), nil, nil
}

func (s *Server) handleDiagnosticsNATSelectServer(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		ID string `json:"id"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	if strings.TrimSpace(payload.ID) == "" {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "id is required", nil), nil
	}
	snapshot, err := s.services.Diagnostics.SelectNATServer(payload.ID)
	if err != nil {
		return nil, s.serviceError(ctx, err, "diagnostics"), nil
	}
	return snapshot, nil, nil
}

func (s *Server) handleDiagnosticsNATAddServer(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Name    string `json:"name"`
		Address string `json:"address"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	snapshot, err := s.services.Diagnostics.AddNATServer(payload.Name, payload.Address)
	if err != nil {
		return nil, s.serviceError(ctx, err, "diagnostics"), nil
	}
	return snapshot, nil, nil
}

func (s *Server) handleDiagnosticsNATRemoveServer(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		ID string `json:"id"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	if strings.TrimSpace(payload.ID) == "" {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "id is required", nil), nil
	}
	snapshot, err := s.services.Diagnostics.RemoveNATServer(payload.ID)
	if err != nil {
		return nil, s.serviceError(ctx, err, "diagnostics"), nil
	}
	return snapshot, nil, nil
}

func (s *Server) handleDiagnosticsNATResetServers(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	snapshot, err := s.services.Diagnostics.ResetNATServers()
	if err != nil {
		return nil, s.serviceError(ctx, err, "diagnostics"), nil
	}
	return snapshot, nil, nil
}

func (s *Server) handleDiagnosticsNATFirewallState(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	return s.services.Diagnostics.NATFirewallState(), nil, nil
}

func (s *Server) handleDiagnosticsNATAllowFirewall(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	state, err := s.services.Diagnostics.AllowNATFirewallTraffic()
	if err != nil {
		return nil, s.serviceError(ctx, err, "diagnostics"), nil
	}
	return state, nil, nil
}

// ---- MTU ----------------------------------------------------------------

func (s *Server) handleMTUCurrent(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		AdapterID string `json:"adapter_id"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	if strings.TrimSpace(payload.AdapterID) == "" {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "adapter_id is required", nil), nil
	}
	info, err := awaitOp(ctx, func() (services.MTUInfo, error) {
		return s.services.MTU.Current(payload.AdapterID)
	})
	if err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, s.serviceError(ctx, err, "mtu"), nil
	}
	return info, nil, nil
}

func (s *Server) handleMTUDetect(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		AdapterID string `json:"adapter_id"`
		Target    string `json:"target"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	if strings.TrimSpace(payload.AdapterID) == "" || strings.TrimSpace(payload.Target) == "" {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "adapter_id and target are required", nil), nil
	}
	ch := make(chan opResult[services.MTUResult], 1)
	go func() {
		result, err := s.services.MTU.Detect(payload.AdapterID, payload.Target)
		ch <- opResult[services.MTUResult]{value: result, err: err}
	}()
	select {
	case result := <-ch:
		if result.err != nil {
			return nil, s.serviceError(ctx, result.err, "mtu"), nil
		}
		return result.value, nil, nil
	case <-ctx.Done():
		s.services.MTU.Cancel()
		return nil, contextRPCError(ctx), nil
	}
}

func (s *Server) handleMTUCancel(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	s.services.MTU.Cancel()
	return map[string]any{"ok": true}, nil, nil
}

func (s *Server) handleMTUApply(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		AdapterID string `json:"adapter_id"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	if strings.TrimSpace(payload.AdapterID) == "" {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "adapter_id is required", nil), nil
	}
	info, err := awaitOp(ctx, func() (services.MTUInfo, error) {
		return s.services.MTU.Apply(payload.AdapterID)
	})
	if err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, s.serviceError(ctx, err, "mtu"), nil
	}
	return info, nil, nil
}

func (s *Server) handleMTURestore(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		AdapterID string `json:"adapter_id"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	if strings.TrimSpace(payload.AdapterID) == "" {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "adapter_id is required", nil), nil
	}
	info, err := awaitOp(ctx, func() (services.MTUInfo, error) {
		return s.services.MTU.Restore(payload.AdapterID)
	})
	if err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, s.serviceError(ctx, err, "mtu"), nil
	}
	return info, nil, nil
}

// ---- TUN / WFP ----------------------------------------------------------

func (s *Server) handleTunPreflight(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		AdapterIDs []string `json:"adapter_ids"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	snapshot, err := awaitOp(ctx, func() (services.TunPreflightSnapshot, error) {
		return s.services.Tun.Preflight(payload.AdapterIDs)
	})
	if err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, s.serviceError(ctx, err, "tun"), nil
	}
	return snapshot, nil, nil
}

func (s *Server) handleTunLatest(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	return s.services.Tun.Latest(), nil, nil
}

func (s *Server) handleWFPRepair(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	result, err := awaitOp(ctx, s.services.Engine.RepairWFP)
	if err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, s.serviceError(ctx, err, "wfp"), nil
	}
	return result, nil, nil
}

// ---- appearance ---------------------------------------------------------

func (s *Server) handleAppearanceSnapshot(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	payload, err := s.services.Appearance.Load()
	if err != nil {
		return nil, s.serviceError(ctx, err, "appearance"), nil
	}
	return map[string]any{"payload": payload}, nil, nil
}

func (s *Server) handleAppearanceUpdate(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Payload string `json:"payload"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	if strings.TrimSpace(payload.Payload) == "" {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "payload is required", nil), nil
	}
	updated, err := s.services.Appearance.Save(payload.Payload)
	if err != nil {
		return nil, s.serviceError(ctx, err, "appearance"), nil
	}
	s.emitAppearanceChanged(updated)
	return map[string]any{"payload": updated}, nil, nil
}

func (s *Server) handleAppearanceImportWallpaper(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Path    string `json:"path"`
		Payload string `json:"payload"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	path := strings.TrimSpace(payload.Path)
	if path == "" || strings.ContainsRune(path, 0) || len(path) > 4096 {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "path is required", nil), nil
	}
	updated, err := s.services.Appearance.ImportBackground(path, payload.Payload)
	if err != nil {
		return nil, s.serviceError(ctx, err, "appearance"), nil
	}
	s.emitAppearanceChanged(updated)
	return map[string]any{"payload": updated}, nil, nil
}

// ---- updater ------------------------------------------------------------

func (s *Server) handleUpdaterCheck(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	result, err := awaitOp(ctx, s.services.Updater.Check)
	if err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, s.serviceError(ctx, err, "updater"), nil
	}
	return result, nil, nil
}

func (s *Server) handleUpdaterDownload(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Release services.ReleaseInfo `json:"release"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	if strings.TrimSpace(payload.Release.TagName) == "" {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "release is required", nil), nil
	}
	path, err := awaitOp(ctx, func() (string, error) {
		return s.services.Updater.Download(payload.Release)
	})
	if err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, s.serviceError(ctx, err, "updater"), nil
	}
	return map[string]any{"path": path}, nil, nil
}

func (s *Server) handleUpdaterLaunchInstaller(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Path string `json:"path"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	path := strings.TrimSpace(payload.Path)
	if path == "" || strings.ContainsRune(path, 0) || len(path) > 4096 {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "path is required", nil), nil
	}
	if err := s.services.Updater.InstallAndQuit(path); err != nil {
		return nil, s.serviceError(ctx, err, "updater"), nil
	}
	return map[string]any{"ok": true}, nil, nil
}

func (s *Server) handleUpdaterProgress(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	return s.services.Updater.Progress(), nil, nil
}

// ---- host / system ------------------------------------------------------

func (s *Server) handleHostOpenDirectory(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Path string `json:"path"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	path := strings.TrimSpace(payload.Path)
	if path == "" || len(path) > 4096 || strings.ContainsRune(path, 0) || !filepath.IsAbs(path) {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "path must be an absolute directory path", nil), nil
	}
	info, err := os.Stat(path)
	if err != nil || !info.IsDir() {
		return nil, rpcError(CodeServiceError, "host_error", "directory does not exist or is not accessible", map[string]any{"service": "host"}), nil
	}
	if err := openLocalDirectory(path); err != nil {
		return nil, s.serviceError(ctx, err, "host"), nil
	}
	return map[string]any{"ok": true}, nil, nil
}

func (s *Server) handleHostOpenURL(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		URL string `json:"url"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	raw := strings.TrimSpace(payload.URL)
	if raw == "" || len(raw) > 2048 {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "url is required", nil), nil
	}
	for _, r := range raw {
		if unicode.IsControl(r) || unicode.IsSpace(r) {
			return nil, rpcError(CodeInvalidParams, "invalid_params", "url contains invalid characters", nil), nil
		}
	}
	parsed, err := url.Parse(raw)
	if err != nil || (parsed.Scheme != "http" && parsed.Scheme != "https") || parsed.Host == "" || parsed.User != nil {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "url must be an http(s) URL without credentials", nil), nil
	}
	if err := openExternalURL(parsed.String()); err != nil {
		return nil, s.serviceError(ctx, err, "host"), nil
	}
	return map[string]any{"ok": true}, nil, nil
}

func (s *Server) handleHostQuit(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	return map[string]any{"ok": true}, nil, s.requestShutdown
}

func (s *Server) handleSystemAbout(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	return map[string]any{
		"name":             "HypoMux",
		"version":          services.CurrentVersion,
		"backend_version":  BackendVersion,
		"protocol_version": ProtocolVersion,
		"website":          "https://hypomux.com",
		"repository":       "https://github.com/Hypostasis-Cat/HypoMux",
		"releases":         "https://github.com/Hypostasis-Cat/HypoMux/releases/latest",
		"license":          "GPL-3.0",
	}, nil, nil
}

// ---- AI -----------------------------------------------------------------

func (s *Server) handleAIConfig(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	return s.services.AI.Config(), nil, nil
}

func (s *Server) handleAISaveConfig(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Config   services.AIConfig `json:"config"`
		Key      string            `json:"key"`
		ClearKey bool              `json:"clear_key"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	config, err := s.services.AI.SaveConfig(payload.Config, payload.Key, payload.ClearKey)
	if err != nil {
		return nil, s.serviceError(ctx, err, "ai"), nil
	}
	return config, nil, nil
}

func (s *Server) handleAIModels(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Config   services.AIConfig `json:"config"`
		Key      string            `json:"key"`
		ClearKey bool              `json:"clear_key"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	models, err := awaitOp(ctx, func() ([]services.AIModel, error) {
		return s.services.AI.ListModels(payload.Config, payload.Key, payload.ClearKey)
	})
	if err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, s.serviceError(ctx, err, "ai"), nil
	}
	if models == nil {
		models = []services.AIModel{}
	}
	return models, nil, nil
}

func (s *Server) handleAISnapshot(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		EntriesVersion uint64 `json:"entries_version"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	if payload.EntriesVersion == 0 {
		return s.services.AI.Snapshot(), nil, nil
	}
	return s.services.AI.SnapshotSince(payload.EntriesVersion), nil, nil
}

func (s *Server) handleAISend(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Text    string `json:"text"`
		Context string `json:"context"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	var err error
	if payload.Context != "" {
		err = s.services.AI.SendWithContext(payload.Text, payload.Context)
	} else {
		err = s.services.AI.Send(payload.Text)
	}
	if err != nil {
		return nil, s.serviceError(ctx, err, "ai"), nil
	}
	return map[string]any{"ok": true}, nil, nil
}

func (s *Server) handleAICancel(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	s.services.AI.Cancel()
	return map[string]any{"ok": true}, nil, nil
}

func (s *Server) handleAIDecide(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		ID    string `json:"id"`
		Allow bool   `json:"allow"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	if strings.TrimSpace(payload.ID) == "" {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "id is required", nil), nil
	}
	if err := s.services.AI.Decide(payload.ID, payload.Allow); err != nil {
		return nil, s.serviceError(ctx, err, "ai"), nil
	}
	return map[string]any{"ok": true}, nil, nil
}

func (s *Server) handleAIClearHistory(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	if err := s.services.AI.ClearHistory(); err != nil {
		return nil, s.serviceError(ctx, err, "ai"), nil
	}
	return map[string]any{"ok": true}, nil, nil
}

func (s *Server) handleAITestConnection(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	message, err := awaitOp(ctx, s.services.AI.TestConnection)
	if err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, s.serviceError(ctx, err, "ai"), nil
	}
	return message, nil, nil
}

func (s *Server) handleAIMCPStatus(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	return s.services.AI.MCPStatus(), nil, nil
}

func (s *Server) handleAIEnableMCP(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Port     int  `json:"port"`
		ReadOnly bool `json:"read_only"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	connection, err := s.services.AI.EnableMCP(payload.Port, payload.ReadOnly)
	if err != nil {
		return nil, s.serviceError(ctx, err, "ai"), nil
	}
	return connection, nil, nil
}

func (s *Server) handleAIDisableMCP(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	s.services.AI.DisableMCP()
	return map[string]any{"ok": true}, nil, nil
}
