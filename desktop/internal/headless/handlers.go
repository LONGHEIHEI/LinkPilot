package headless

import (
	"context"
	"encoding/json"
	"errors"
	"net/url"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"unicode"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/platform"
	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/services"
)

// phase1Handlers maps every Phase 1 protocol method to its handler. The map is
// static and only whitelisted methods are reachable from requests.
var phase1Handlers = map[string]func(*Server, context.Context, json.RawMessage) (any, *RPCError, func()){
	"settings.update":                (*Server).handleSettingsUpdate,
	"settings.setAutostart":          (*Server).handleSettingsSetAutostart,
	"settings.setAutoStartEngine":    (*Server).handleSettingsSetAutoStartEngine,
	"autostart.get":                  (*Server).handleAutostartGet,
	"autostart.set":                  (*Server).handleAutostartSet,
	"engine.start":                   (*Server).handleEngineStart,
	"engine.stop":                    (*Server).handleEngineStop,
	"engine.restart":                 (*Server).handleEngineRestart,
	"engine.connections":             (*Server).handleEngineConnections,
	"engine.trafficStats":            (*Server).handleEngineTrafficStats,
	"engine.exportTrafficStats":      (*Server).handleEngineExportTrafficStats,
	"dns.clearCache":                 (*Server).handleDNSClearCache,
	"dns.cacheEntries":               (*Server).handleDNSCacheEntries,
	"dns.deleteCacheEntry":           (*Server).handleDNSDeleteCacheEntry,
	"dns.records":                    (*Server).handleDNSRecords,
	"dns.status":                     (*Server).handleDNSStatus,
	"dns.clearRecords":               (*Server).handleDNSClearRecords,
	"dns.exportRecords":              (*Server).handleDNSExportRecords,
	"dns.testResolve":                (*Server).handleDNSTestResolve,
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
	"routing.testMatch":              (*Server).handleRoutingTestMatch,
	"routing.analyze":                (*Server).handleRoutingAnalyze,
	"routing.simulate":               (*Server).handleRoutingSimulate,
	"routing.diff":                   (*Server).handleRoutingDiff,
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
	"network.diagnose":               (*Server).handleNetworkDiagnose,
	"network.repair":                 (*Server).handleNetworkRepair,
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
	"updater.backups":                (*Server).handleUpdaterBackups,
	"updater.check":                  (*Server).handleUpdaterCheck,
	"updater.clearHistory":           (*Server).handleUpdaterClearHistory,
	"updater.deleteBackup":           (*Server).handleUpdaterDeleteBackup,
	"updater.download":               (*Server).handleUpdaterDownload,
	"updater.healthCheck":            (*Server).handleUpdaterHealthCheck,
	"updater.history":                (*Server).handleUpdaterHistory,
	"updater.launchInstaller":        (*Server).handleUpdaterLaunchInstaller,
	"updater.partials":               (*Server).handleUpdaterPartials,
	"updater.progress":               (*Server).handleUpdaterProgress,
	"updater.recoveryStatus":         (*Server).handleUpdaterRecoveryStatus,
	"updater.restoreBackup":          (*Server).handleUpdaterRestoreBackup,
	"host.openDirectory":             (*Server).handleHostOpenDirectory,
	"host.openURL":                   (*Server).handleHostOpenURL,
	"host.quit":                      (*Server).handleHostQuit,
	"system.about":                   (*Server).handleSystemAbout,
	"mcp.status":                     (*Server).handleMCPStatus,
	"mcp.enable":                     (*Server).handleMCPEnable,
	"mcp.disable":                    (*Server).handleMCPDisable,
	"mcp.pending":                    (*Server).handleMCPPending,
	"mcp.decide":                     (*Server).handleMCPDecide,
	"plugins.list":                   (*Server).handlePluginsList,
	"plugins.inspect":                (*Server).handlePluginsInspect,
	"plugins.install":                (*Server).handlePluginsInstall,
	"plugins.enable":                 (*Server).handlePluginsEnable,
	"plugins.disable":                (*Server).handlePluginsDisable,
	"plugins.configure":              (*Server).handlePluginsConfigure,
	"plugins.uninstall":              (*Server).handlePluginsUninstall,
	"plugins.previewRules":           (*Server).handlePluginsPreviewRules,
	"plugins.applyRules":             (*Server).handlePluginsApplyRules,
	"plugins.previewConfig":          (*Server).handlePluginsPreviewConfig,
	"plugins.previewUrlRewrite":      (*Server).handlePluginsPreviewURLRewrite,
	"plugins.applyConfig":            (*Server).handlePluginsApplyConfig,
	"plugins.restoreConfig":          (*Server).handlePluginsRestoreConfig,
	"plugins.logs":                   (*Server).handlePluginsLogs,
	"plugins.trustedKeys":            (*Server).handlePluginsTrustedKeys,
	"plugins.trustKey":               (*Server).handlePluginsTrustKey,
	"plugins.untrustKey":             (*Server).handlePluginsUntrustKey,
	"plugins.repositories":           (*Server).handlePluginsRepositories,
	"plugins.repositoryAdd":          (*Server).handlePluginsRepositoryAdd,
	"plugins.repositoryRemove":       (*Server).handlePluginsRepositoryRemove,
	"plugins.refreshRepositories":    (*Server).handlePluginsRefreshRepositories,
	"plugins.catalog":                (*Server).handlePluginsCatalog,
	"plugins.installFromRepository":  (*Server).handlePluginsInstallFromRepository,
	"plugins.upgradeFromRepository":  (*Server).handlePluginsUpgradeFromRepository,
	"plugins.checkUpdates":           (*Server).handlePluginsCheckUpdates,
	"plugins.previewUninstall":       (*Server).handlePluginsPreviewUninstall,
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
	}
}

func (s *Server) emitSettingsChanged(settings services.AppSettings) map[string]any {
	payload := s.settingsEventPayload(settings)
	key := hashJSON(settings)
	s.trackEvent("settings.changed", key, func() any { return payload })
	return payload
}

// withPendingTUNSRestart overlays DNS restart reasons that only exist in the
// active engine runtime onto the settings-derived routing snapshot.
func (s *Server) withPendingTUNSRestart(snapshot services.RoutingSnapshot) services.RoutingSnapshot {
	if s == nil || s.services == nil || s.services.Engine == nil {
		return snapshot
	}
	if required, reason := s.services.Engine.PendingTUNSRestart(); required {
		snapshot.RestartRequired = true
		snapshot.RestartReason = reason
	}
	return snapshot
}

func (s *Server) routingSnapshot() (services.RoutingSnapshot, error) {
	snapshot, err := s.services.Routing.Snapshot()
	if err != nil {
		return snapshot, err
	}
	return s.withPendingTUNSRestart(snapshot), nil
}

func (s *Server) routingEventKey(settings services.AppSettings) string {
	key := routingSettingsKey(settings)
	if s != nil && s.services != nil && s.services.Engine != nil {
		if required, reason := s.services.Engine.PendingTUNSRestart(); required {
			return key + "|" + reason
		}
	}
	return key
}

func (s *Server) emitRoutingChanged(snapshot services.RoutingSnapshot) {
	snapshot = s.withPendingTUNSRestart(snapshot)
	settings := s.services.Settings.Get()
	key := s.routingEventKey(settings)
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
	updated, meta, err := s.services.Engine.ApplySettingsUpdate(ctx, payload.Settings, payload.Fields)
	if err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, s.serviceError(ctx, err, "settings"), nil
	}
	payloadOut := s.emitSettingsChanged(updated)
	payloadOut["hot_applied"] = meta.HotApplied
	payloadOut["restart_required"] = meta.RestartRequired
	if meta.RestartReason != "" {
		payloadOut["restart_reason"] = meta.RestartReason
	}
	applied := append([]string{}, meta.AppliedFields...)
	payloadOut["applied_fields"] = applied
	if snapshot, snapshotErr := s.routingSnapshot(); snapshotErr == nil {
		s.emitRoutingChanged(snapshot)
	}
	if s.services.RuleSets != nil {
		s.emitRuleSetsChanged(s.services.RuleSets.List())
	}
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

func (s *Server) handleEngineRestart(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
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
		return s.services.Engine.Restart(mode)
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

func (s *Server) handleEngineTrafficStats(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	snapshot, err := awaitOp(ctx, s.services.Engine.TrafficStats)
	if err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, rpcError(CodeEngineUnavailable, "engine_unavailable", s.redactPaths(err.Error()), map[string]any{
			"service": "engine",
		}), nil
	}
	return snapshot, nil, nil
}

func (s *Server) handleEngineExportTrafficStats(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Path   string                             `json:"path"`
		Format string                             `json:"format"`
		Rows   []services.TrafficClosedConnection `json:"rows"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	path := strings.TrimSpace(payload.Path)
	if path == "" || strings.ContainsRune(path, 0) || len(path) > 4096 {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "export path is required and must not contain NUL", nil), nil
	}
	format := strings.ToLower(strings.TrimSpace(payload.Format))
	if format != "json" && format != "csv" {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "format must be json or csv", nil), nil
	}
	if len(payload.Rows) > 300 {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "at most 300 traffic rows can be exported", nil), nil
	}
	exported, err := s.services.Engine.ExportTrafficStats(payload.Rows, format, path)
	if err != nil {
		return nil, s.serviceError(ctx, err, "traffic"), nil
	}
	return map[string]any{"path": exported}, nil, nil
}

func (s *Server) handleDNSClearCache(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	result, err := awaitOp(ctx, s.services.Engine.ClearDNSCache)
	if err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, s.serviceError(ctx, err, "dns"), nil
	}
	return result, nil, nil
}

func (s *Server) handleDNSCacheEntries(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	snapshot, err := awaitOp(ctx, s.services.Engine.DNSCacheEntries)
	if err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, s.serviceError(ctx, err, "dns"), nil
	}
	return snapshot, nil, nil
}

func (s *Server) handleDNSStatus(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	snapshot, err := awaitOp(ctx, s.services.Engine.DNSStatus)
	if err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, s.serviceError(ctx, err, "dns"), nil
	}
	return snapshot, nil, nil
}

func (s *Server) handleDNSDeleteCacheEntry(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		ID string `json:"id"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	id := strings.TrimSpace(payload.ID)
	if id == "" || len(id) > 128 || strings.ContainsRune(id, 0) {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "cache entry id is required", nil), nil
	}
	deleted, err := awaitOp(ctx, func() (bool, error) {
		return s.services.Engine.DeleteDNSCacheEntry(id)
	})
	if err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, s.serviceError(ctx, err, "dns"), nil
	}
	return map[string]any{"deleted": deleted}, nil, nil
}

func (s *Server) handleDNSExportRecords(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Path    string               `json:"path"`
		Format  string               `json:"format"`
		Records []services.DNSRecord `json:"records"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	path := strings.TrimSpace(payload.Path)
	if path == "" || strings.ContainsRune(path, 0) || len(path) > 4096 {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "export path is required and must not contain NUL", nil), nil
	}
	format := strings.ToLower(strings.TrimSpace(payload.Format))
	if format != "json" && format != "csv" {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "format must be json or csv", nil), nil
	}
	if len(payload.Records) > 300 {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "at most 300 DNS records can be exported", nil), nil
	}
	exported, err := s.services.Engine.ExportDNSRecords(payload.Records, format, path)
	if err != nil {
		return nil, s.serviceError(ctx, err, "dns"), nil
	}
	return map[string]any{"path": exported}, nil, nil
}

func (s *Server) handleDNSRecords(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Max        *int    `json:"max"`
		Limit      *int    `json:"limit"`
		Offset     *int    `json:"offset"`
		Query      *string `json:"query"`
		RecordType *string `json:"record_type"`
		Outcome    *string `json:"outcome"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	paged := payload.Limit != nil || payload.Max != nil || payload.Offset != nil ||
		payload.Query != nil || payload.RecordType != nil || payload.Outcome != nil
	if !paged {
		snapshot, err := awaitOp(ctx, s.services.Engine.DNSRecords)
		if err != nil {
			if ctx.Err() != nil {
				return nil, contextRPCError(ctx), nil
			}
			return nil, s.serviceError(ctx, err, "dns"), nil
		}
		return snapshot, nil, nil
	}
	query := services.DNSRecordsQuery{}
	if payload.Limit != nil {
		query.Limit = *payload.Limit
	} else if payload.Max != nil {
		query.Limit = *payload.Max
	}
	if payload.Offset != nil {
		query.Offset = *payload.Offset
	}
	if payload.Query != nil {
		query.Query = *payload.Query
	}
	if payload.RecordType != nil {
		query.RecordType = *payload.RecordType
	}
	if payload.Outcome != nil {
		query.Outcome = *payload.Outcome
	}
	normalized, err := services.NormalizeDNSRecordsQuery(query)
	if err != nil {
		return nil, rpcError(CodeInvalidParams, "invalid_params", err.Error(), nil), nil
	}
	snapshot, err := awaitOp(ctx, func() (services.DNSRecordsSnapshot, error) {
		return s.services.Engine.DNSRecordsPage(normalized)
	})
	if err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, s.serviceError(ctx, err, "dns"), nil
	}
	return snapshot, nil, nil
}

func (s *Server) handleDNSClearRecords(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	cleared, err := awaitOp(ctx, s.services.Engine.ClearDNSRecords)
	if err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, s.serviceError(ctx, err, "dns"), nil
	}
	return map[string]any{"cleared_records": cleared}, nil, nil
}

func (s *Server) handleDNSTestResolve(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Domain string `json:"domain"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	domain := strings.TrimSpace(payload.Domain)
	if domain == "" {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "domain is required", nil), nil
	}
	if len(domain) > 253 || strings.ContainsAny(domain, " \t\r\n") {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "domain is invalid", nil), nil
	}
	result, err := awaitOp(ctx, func() (services.DNSTestResolveResult, error) {
		return s.services.Engine.TestDNSResolve(domain)
	})
	if err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, s.serviceError(ctx, err, "dns"), nil
	}
	return result, nil, nil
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
	snapshot = s.withPendingTUNSRestart(snapshot)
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

func (s *Server) handleRoutingTestMatch(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Domain      string `json:"domain"`
		IP          string `json:"ip"`
		ProcessName string `json:"process_name"`
		Port        *int   `json:"port"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	result, err := s.services.Routing.TestMatch(services.RoutingTestMatchInput{
		Domain: payload.Domain, IP: payload.IP, ProcessName: payload.ProcessName, Port: payload.Port,
	})
	if err != nil {
		var inputErr *services.RoutingTestMatchInputError
		if errors.As(err, &inputErr) {
			return nil, rpcError(CodeInvalidParams, "invalid_params", inputErr.Message, nil), nil
		}
		return nil, s.serviceError(ctx, err, "routing"), nil
	}
	return result, nil, nil
}

func (s *Server) handleRoutingAnalyze(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var request services.RoutingAnalyzeRequest
	if rpcErr := decodeParams(params, &request); rpcErr != nil {
		return nil, rpcErr, nil
	}
	result, err := s.services.Routing.Analyze(request)
	if err != nil {
		return nil, s.routingToolsError(ctx, err), nil
	}
	return result, nil, nil
}

func (s *Server) handleRoutingSimulate(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var request services.RoutingSimulateRequest
	if rpcErr := decodeParams(params, &request); rpcErr != nil {
		return nil, rpcErr, nil
	}
	result, err := s.services.Routing.Simulate(request)
	if err != nil {
		return nil, s.routingToolsError(ctx, err), nil
	}
	return result, nil, nil
}

func (s *Server) handleRoutingDiff(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var request services.RoutingDiffRequest
	if rpcErr := decodeParams(params, &request); rpcErr != nil {
		return nil, rpcErr, nil
	}
	result, err := s.services.Routing.Diff(request)
	if err != nil {
		return nil, s.routingToolsError(ctx, err), nil
	}
	return result, nil, nil
}

func (s *Server) routingToolsError(ctx context.Context, err error) *RPCError {
	var toolsErr *services.RoutingToolsInputError
	if errors.As(err, &toolsErr) {
		return rpcError(CodeInvalidParams, "invalid_params", toolsErr.Message, nil)
	}
	var testErr *services.RoutingTestMatchInputError
	if errors.As(err, &testErr) {
		return rpcError(CodeInvalidParams, "invalid_params", testErr.Message, nil)
	}
	return s.serviceError(ctx, err, "routing")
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
	snapshot = s.withPendingTUNSRestart(snapshot)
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

func (s *Server) handleUpdaterHealthCheck(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Release *services.ReleaseInfo `json:"release"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	result, err := s.services.Updater.CheckHealth(ctx, payload.Release)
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
		Release         services.ReleaseInfo `json:"release"`
		SkipHealthCheck bool                 `json:"skip_health_check"`
		Restart         bool                 `json:"restart"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	if strings.TrimSpace(payload.Release.TagName) == "" {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "release is required", nil), nil
	}
	// DownloadWithOptions is cancel-aware: waiting for it to return before
	// replying guarantees partial-state cleanup has finished when a request is
	// canceled or times out.
	result, err := s.services.Updater.DownloadWithOptions(ctx, payload.Release, services.DownloadOptions{
		SkipHealthCheck: payload.SkipHealthCheck,
		Restart:         payload.Restart,
	})
	if err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, s.serviceError(ctx, err, "updater"), nil
	}
	return result, nil, nil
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

func (s *Server) handleUpdaterHistory(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	result, err := s.services.Updater.History()
	if err != nil {
		return nil, s.serviceError(ctx, err, "updater"), nil
	}
	return result, nil, nil
}

func (s *Server) handleUpdaterClearHistory(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	result, err := s.services.Updater.ClearHistory()
	if err != nil {
		return nil, s.serviceError(ctx, err, "updater"), nil
	}
	return result, nil, nil
}

func (s *Server) handleUpdaterBackups(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	result, err := s.services.Updater.Backups()
	if err != nil {
		return nil, s.serviceError(ctx, err, "updater"), nil
	}
	return result, nil, nil
}

func (s *Server) handleUpdaterRestoreBackup(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		ID string `json:"id"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	id := strings.TrimSpace(payload.ID)
	if id == "" || len(id) > 128 {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "id is required", nil), nil
	}
	result, err := s.services.Updater.RestoreBackup(id)
	if err != nil {
		return nil, s.serviceError(ctx, err, "updater"), nil
	}
	if result.RestoredSettings && s.services.Settings != nil {
		return result, nil, func() { s.emitSettingsChanged(s.services.Settings.Get()) }
	}
	return result, nil, nil
}

func (s *Server) handleUpdaterDeleteBackup(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		ID string `json:"id"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	id := strings.TrimSpace(payload.ID)
	if id == "" || len(id) > 128 {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "id is required", nil), nil
	}
	if err := s.services.Updater.DeleteBackup(id); err != nil {
		return nil, s.serviceError(ctx, err, "updater"), nil
	}
	return map[string]any{"ok": true}, nil, nil
}

func (s *Server) handleUpdaterPartials(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	result, err := s.services.Updater.Partials()
	if err != nil {
		return nil, s.serviceError(ctx, err, "updater"), nil
	}
	return result, nil, nil
}

func (s *Server) handleUpdaterRecoveryStatus(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	result, err := s.services.Updater.RecoveryStatus()
	if err != nil {
		return nil, s.serviceError(ctx, err, "updater"), nil
	}
	return result, nil, nil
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
		"name":             "LinkPilot",
		"version":          services.CurrentVersion,
		"backend_version":  BackendVersion,
		"protocol_version": ProtocolVersion,
		"repository":       "https://github.com/LONGHEIHEI/LinkPilot",
		"releases":         "https://github.com/LONGHEIHEI/LinkPilot/releases/latest",
		"license":          "GPL-3.0",
	}, nil, nil
}

// ---- MCP ----------------------------------------------------------------

func (s *Server) handleMCPStatus(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	return s.services.AI.MCPStatus(), nil, nil
}

func (s *Server) handleMCPEnable(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Port     int  `json:"port"`
		ReadOnly bool `json:"read_only"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	connection, err := s.services.AI.EnableMCP(payload.Port, payload.ReadOnly)
	if err != nil {
		return nil, s.serviceError(ctx, err, "mcp"), nil
	}
	return connection, nil, nil
}

func (s *Server) handleMCPDisable(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	s.services.AI.DisableMCP()
	return map[string]any{"ok": true}, nil, nil
}

func (s *Server) handleMCPPending(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	pending := s.services.AI.MCPPending()
	if pending == nil {
		pending = []services.MCPPendingApproval{}
	}
	return pending, nil, nil
}

func (s *Server) handleMCPDecide(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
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
		return nil, s.serviceError(ctx, err, "mcp"), nil
	}
	return map[string]any{"ok": true}, nil, nil
}
