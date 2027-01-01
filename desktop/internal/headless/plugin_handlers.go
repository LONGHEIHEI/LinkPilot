package headless

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"io"
	"regexp"
	"strings"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/plugins"
	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/services"
)

const (
	pluginLogTailDefault = 64 << 10
	pluginLogTailMax     = 4 << 20
	pluginConfigMaxBytes = 1 << 20
	pluginOutboundMaxLen = 128
)

var (
	pluginIDPattern             = regexp.MustCompile(`^[a-z0-9]([a-z0-9._-]{1,62}[a-z0-9])?$`)
	pluginKeyPattern            = regexp.MustCompile(`^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$`)
	pluginConfigTargetPattern   = regexp.MustCompile(`^[a-z][a-z0-9_]{1,31}$`)
	pluginRepositoryIDPattern   = regexp.MustCompile(`^[a-z0-9]([a-z0-9._-]{0,62}[a-z0-9])?$`)
	pluginRepositoryIndexMaxLen = 2048
)

func validatePluginRepositoryID(raw string) (string, *RPCError) {
	id := strings.TrimSpace(raw)
	if id == "" || len(id) > 64 || !pluginRepositoryIDPattern.MatchString(id) || strings.Contains(id, "..") {
		return "", rpcError(CodeInvalidParams, "invalid_params", "invalid repository id", nil)
	}
	return id, nil
}

func validatePluginRepositoryName(raw string) (string, *RPCError) {
	name := strings.TrimSpace(raw)
	if len(name) > 120 || strings.ContainsAny(name, "\x00\r\n") {
		return "", rpcError(CodeInvalidParams, "invalid_params", "invalid repository name", nil)
	}
	return name, nil
}

func invalidPluginID(id string) *RPCError {
	if len(id) < 3 || len(id) > 64 || !pluginIDPattern.MatchString(id) || strings.Contains(id, "..") {
		return rpcError(CodeInvalidParams, "invalid_params", "invalid plugin id", nil)
	}
	return nil
}

func invalidPluginKeyID(id string) *RPCError {
	if !pluginKeyPattern.MatchString(id) {
		return rpcError(CodeInvalidParams, "invalid_params", "invalid key_id", nil)
	}
	return nil
}

func validatePluginSourcePath(raw string) (string, *RPCError) {
	path := strings.TrimSpace(raw)
	if path == "" || strings.ContainsRune(path, 0) || len(path) > 4096 {
		return "", rpcError(CodeInvalidParams, "invalid_params", "source path is required and must not contain NUL", nil)
	}
	return path, nil
}

func validatePluginOutbound(raw string) (string, *RPCError) {
	outbound := strings.TrimSpace(raw)
	if outbound == "" || len(outbound) > pluginOutboundMaxLen {
		return "", rpcError(CodeInvalidParams, "invalid_params", "outbound is required", nil)
	}
	for _, r := range outbound {
		if r < 0x20 || r == 0x7f {
			return "", rpcError(CodeInvalidParams, "invalid_params", "outbound contains control characters", nil)
		}
	}
	return outbound, nil
}

func decodePluginConfig(raw json.RawMessage) (map[string]any, *RPCError) {
	trimmed := bytes.TrimSpace(raw)
	if len(trimmed) == 0 || bytes.Equal(trimmed, []byte("null")) {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "config must be a JSON object", nil)
	}
	if len(trimmed) > pluginConfigMaxBytes {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "config exceeds 1 MiB limit", nil)
	}
	decoder := json.NewDecoder(bytes.NewReader(trimmed))
	decoder.UseNumber()
	var config map[string]any
	if err := decoder.Decode(&config); err != nil || config == nil {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "config must be a JSON object", nil)
	}
	var extra any
	if err := decoder.Decode(&extra); !errors.Is(err, io.EOF) {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "config must be a single JSON object", nil)
	}
	return config, nil
}

func pluginIDParams(params json.RawMessage) (string, *RPCError) {
	var payload struct {
		ID string `json:"id"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return "", rpcErr
	}
	id := strings.TrimSpace(payload.ID)
	if rpcErr := invalidPluginID(id); rpcErr != nil {
		return "", rpcErr
	}
	return id, nil
}

func (s *Server) pluginServiceError(ctx context.Context, err error) *RPCError {
	return s.serviceError(ctx, err, "plugins")
}

func (s *Server) handlePluginsList(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	items, err := awaitOp(ctx, s.services.Plugins.List)
	if err != nil {
		return nil, s.pluginServiceError(ctx, err), nil
	}
	if items == nil {
		items = []plugins.PluginInfo{}
	}
	return map[string]any{"plugins": items}, nil, nil
}

func (s *Server) handlePluginsInspect(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	id, rpcErr := pluginIDParams(params)
	if rpcErr != nil {
		return nil, rpcErr, nil
	}
	info, err := awaitOp(ctx, func() (plugins.PluginInfo, error) {
		return s.services.Plugins.Get(id)
	})
	if err != nil {
		return nil, s.pluginServiceError(ctx, err), nil
	}
	return info, nil, nil
}

func (s *Server) handlePluginsInstall(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Source string `json:"source"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	source, rpcErr := validatePluginSourcePath(payload.Source)
	if rpcErr != nil {
		return nil, rpcErr, nil
	}
	info, err := awaitOp(ctx, func() (plugins.PluginInfo, error) {
		return s.services.Plugins.Install(source)
	})
	if err != nil {
		return nil, s.pluginServiceError(ctx, err), nil
	}
	return info, nil, nil
}

func (s *Server) handlePluginsEnable(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	id, rpcErr := pluginIDParams(params)
	if rpcErr != nil {
		return nil, rpcErr, nil
	}
	info, err := awaitOp(ctx, func() (plugins.PluginInfo, error) {
		return s.services.Plugins.Enable(id)
	})
	if err != nil {
		return nil, s.pluginServiceError(ctx, err), nil
	}
	return info, nil, nil
}

func (s *Server) handlePluginsDisable(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	id, rpcErr := pluginIDParams(params)
	if rpcErr != nil {
		return nil, rpcErr, nil
	}
	info, err := awaitOp(ctx, func() (plugins.PluginInfo, error) {
		return s.services.Plugins.Disable(id)
	})
	if err != nil {
		return nil, s.pluginServiceError(ctx, err), nil
	}
	return info, nil, nil
}

func (s *Server) handlePluginsConfigure(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		ID     string          `json:"id"`
		Config json.RawMessage `json:"config"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	id := strings.TrimSpace(payload.ID)
	if rpcErr := invalidPluginID(id); rpcErr != nil {
		return nil, rpcErr, nil
	}
	config, rpcErr := decodePluginConfig(payload.Config)
	if rpcErr != nil {
		return nil, rpcErr, nil
	}
	info, err := awaitOp(ctx, func() (plugins.PluginInfo, error) {
		return s.services.Plugins.Configure(id, config)
	})
	if err != nil {
		return nil, s.pluginServiceError(ctx, err), nil
	}
	return info, nil, nil
}

func (s *Server) handlePluginsUninstall(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		ID                 string `json:"id"`
		RestoreConfig      bool   `json:"restore_config"`
		RestoreConfigCamel bool   `json:"restoreConfig"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	id := strings.TrimSpace(payload.ID)
	if rpcErr := invalidPluginID(id); rpcErr != nil {
		return nil, rpcErr, nil
	}
	restoreConfig := payload.RestoreConfig || payload.RestoreConfigCamel
	result, err := awaitOp(ctx, func() (services.PluginUninstallResult, error) {
		return s.services.Plugins.UninstallWithOptions(id, services.PluginUninstallOptions{RestoreConfig: restoreConfig})
	})
	if err != nil {
		return nil, s.pluginServiceError(ctx, err), nil
	}
	if result.RestoredTargets == nil {
		result.RestoredTargets = []services.PluginConfigRestoreFile{}
	}
	if result.FailedTargets == nil {
		result.FailedTargets = []services.PluginUninstallFailure{}
	}
	return map[string]any{
		"id":               id,
		"uninstalled":      result.Uninstalled,
		"restored_targets": result.RestoredTargets,
		"failed_targets":   result.FailedTargets,
	}, nil, nil
}

func (s *Server) handlePluginsPreviewRules(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		ID       string `json:"id"`
		Outbound string `json:"outbound"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	id := strings.TrimSpace(payload.ID)
	if rpcErr := invalidPluginID(id); rpcErr != nil {
		return nil, rpcErr, nil
	}
	outbound, rpcErr := validatePluginOutbound(payload.Outbound)
	if rpcErr != nil {
		return nil, rpcErr, nil
	}
	preview, err := awaitOp(ctx, func() (services.PluginRoutingPreview, error) {
		return s.services.Plugins.PreviewRoutingRules(ctx, id, outbound)
	})
	if err != nil {
		return nil, s.pluginServiceError(ctx, err), nil
	}
	return preview, nil, nil
}

func (s *Server) handlePluginsApplyRules(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		ID       string `json:"id"`
		Outbound string `json:"outbound"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	id := strings.TrimSpace(payload.ID)
	if rpcErr := invalidPluginID(id); rpcErr != nil {
		return nil, rpcErr, nil
	}
	outbound, rpcErr := validatePluginOutbound(payload.Outbound)
	if rpcErr != nil {
		return nil, rpcErr, nil
	}
	result, err := awaitOp(ctx, func() (services.PluginRoutingApplyResult, error) {
		return s.services.Plugins.ApplyRoutingRules(ctx, id, outbound)
	})
	if err != nil {
		return nil, s.pluginServiceError(ctx, err), nil
	}
	if result.Added > 0 {
		snapshot := s.withPendingTUNSRestart(result.Snapshot)
		result.Snapshot = snapshot
		s.emitRoutingChanged(snapshot)
		s.emitSettingsChanged(s.services.Settings.Get())
	}
	return result, nil, nil
}

func validatePluginConfigTarget(raw string) (string, *RPCError) {
	target := strings.TrimSpace(raw)
	if target == "" {
		return "", nil
	}
	if !pluginConfigTargetPattern.MatchString(target) {
		return "", rpcError(CodeInvalidParams, "invalid_params", "invalid config target", nil)
	}
	return target, nil
}

func (s *Server) handlePluginsPreviewConfig(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	id, rpcErr := pluginIDParams(params)
	if rpcErr != nil {
		return nil, rpcErr, nil
	}
	preview, err := awaitOp(ctx, func() (services.PluginConfigPreview, error) {
		return s.services.Plugins.PreviewConfig(ctx, id)
	})
	if err != nil {
		return nil, s.pluginServiceError(ctx, err), nil
	}
	return preview, nil, nil
}

func (s *Server) handlePluginsApplyConfig(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		ID    string `json:"id"`
		Force bool   `json:"force"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	id := strings.TrimSpace(payload.ID)
	if rpcErr := invalidPluginID(id); rpcErr != nil {
		return nil, rpcErr, nil
	}
	result, err := awaitOp(ctx, func() (services.PluginConfigApplyResult, error) {
		return s.services.Plugins.ApplyConfig(ctx, id, payload.Force)
	})
	if err != nil {
		return nil, s.pluginServiceError(ctx, err), nil
	}
	return result, nil, nil
}

func (s *Server) handlePluginsRestoreConfig(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		ID     string `json:"id"`
		Target string `json:"target"`
		Force  bool   `json:"force"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	id := strings.TrimSpace(payload.ID)
	if rpcErr := invalidPluginID(id); rpcErr != nil {
		return nil, rpcErr, nil
	}
	target, rpcErr := validatePluginConfigTarget(payload.Target)
	if rpcErr != nil {
		return nil, rpcErr, nil
	}
	result, err := awaitOp(ctx, func() (services.PluginConfigRestoreResult, error) {
		return s.services.Plugins.RestoreConfig(ctx, id, target, payload.Force)
	})
	if err != nil {
		return nil, s.pluginServiceError(ctx, err), nil
	}
	return result, nil, nil
}

func (s *Server) handlePluginsPreviewURLRewrite(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		URL string `json:"url"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	if _, err := services.ValidatePluginURLRewriteInput(payload.URL); err != nil {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "invalid url: "+err.Error(), nil), nil
	}
	preview, err := awaitOp(ctx, func() (services.PluginURLRewritePreview, error) {
		return s.services.Plugins.PreviewURLRewrite(ctx, payload.URL)
	})
	if err != nil {
		return nil, s.pluginServiceError(ctx, err), nil
	}
	if preview.Rewrites == nil {
		preview.Rewrites = []services.PluginURLRewrite{}
	}
	return preview, nil, nil
}

func (s *Server) handlePluginsLogs(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		ID        string `json:"id"`
		TailBytes int    `json:"tail_bytes"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	id := strings.TrimSpace(payload.ID)
	if rpcErr := invalidPluginID(id); rpcErr != nil {
		return nil, rpcErr, nil
	}
	tail := payload.TailBytes
	if tail == 0 {
		tail = pluginLogTailDefault
	}
	if tail < 1 || tail > pluginLogTailMax {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "tail_bytes must be between 1 and 4194304", nil), nil
	}
	data, err := awaitOp(ctx, func() ([]byte, error) {
		return s.services.Plugins.Logs(id, tail)
	})
	if err != nil {
		return nil, s.pluginServiceError(ctx, err), nil
	}
	return map[string]any{"id": id, "log": string(data)}, nil, nil
}

func (s *Server) handlePluginsTrustedKeys(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	return s.pluginTrustedKeysResult(ctx)
}

func (s *Server) pluginTrustedKeysResult(ctx context.Context) (any, *RPCError, func()) {
	keys, err := awaitOp(ctx, func() ([]plugins.TrustedKeyInfo, error) {
		return s.services.Plugins.TrustedKeys()
	})
	if err != nil {
		return nil, s.pluginServiceError(ctx, err), nil
	}
	if keys == nil {
		keys = []plugins.TrustedKeyInfo{}
	}
	return map[string]any{"keys": keys}, nil, nil
}

func (s *Server) handlePluginsTrustKey(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		KeyID     string `json:"key_id"`
		PublicKey string `json:"public_key"`
		Comment   string `json:"comment"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	keyID := strings.TrimSpace(payload.KeyID)
	if rpcErr := invalidPluginKeyID(keyID); rpcErr != nil {
		return nil, rpcErr, nil
	}
	publicKey, err := plugins.ParsePublicKey(payload.PublicKey)
	if err != nil {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "public_key must be a base64-encoded 32-byte Ed25519 key", nil), nil
	}
	err = awaitErr(ctx, func() error {
		return s.services.Plugins.TrustKey(keyID, publicKey, payload.Comment)
	})
	if err != nil {
		return nil, s.pluginServiceError(ctx, err), nil
	}
	return s.pluginTrustedKeysResult(ctx)
}

func (s *Server) handlePluginsUntrustKey(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		KeyID string `json:"key_id"`
		ID    string `json:"id"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	keyID := strings.TrimSpace(payload.KeyID)
	if keyID == "" {
		keyID = strings.TrimSpace(payload.ID)
	}
	if rpcErr := invalidPluginKeyID(keyID); rpcErr != nil {
		return nil, rpcErr, nil
	}
	err := awaitErr(ctx, func() error {
		return s.services.Plugins.UntrustKey(keyID)
	})
	if err != nil {
		return nil, s.pluginServiceError(ctx, err), nil
	}
	return s.pluginTrustedKeysResult(ctx)
}

func (s *Server) handlePluginsRepositories(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	repositories, err := awaitOp(ctx, s.services.Plugins.ListRepositories)
	if err != nil {
		return nil, s.pluginServiceError(ctx, err), nil
	}
	if repositories == nil {
		repositories = []services.PluginRepositoryInfo{}
	}
	return map[string]any{"repositories": repositories}, nil, nil
}

func (s *Server) handlePluginsRepositoryAdd(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		URL  string `json:"url"`
		ID   string `json:"id"`
		Name string `json:"name"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	if len(strings.TrimSpace(payload.URL)) > pluginRepositoryIndexMaxLen {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "repository url is too long", nil), nil
	}
	if _, err := plugins.ValidateRepositoryURL(payload.URL); err != nil {
		return nil, rpcError(CodeInvalidParams, "invalid_params", "invalid repository url: "+err.Error(), nil), nil
	}
	id := ""
	if strings.TrimSpace(payload.ID) != "" {
		validated, rpcErr := validatePluginRepositoryID(payload.ID)
		if rpcErr != nil {
			return nil, rpcErr, nil
		}
		id = validated
	}
	name, rpcErr := validatePluginRepositoryName(payload.Name)
	if rpcErr != nil {
		return nil, rpcErr, nil
	}
	repositories, err := awaitOp(ctx, func() ([]services.PluginRepositoryInfo, error) {
		return s.services.Plugins.AddRepository(payload.URL, id, name)
	})
	if err != nil {
		return nil, s.pluginServiceError(ctx, err), nil
	}
	if repositories == nil {
		repositories = []services.PluginRepositoryInfo{}
	}
	return map[string]any{"repositories": repositories}, nil, nil
}

func (s *Server) handlePluginsRepositoryRemove(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		ID string `json:"id"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	id, rpcErr := validatePluginRepositoryID(payload.ID)
	if rpcErr != nil {
		return nil, rpcErr, nil
	}
	repositories, err := awaitOp(ctx, func() ([]services.PluginRepositoryInfo, error) {
		return s.services.Plugins.RemoveRepository(id)
	})
	if err != nil {
		return nil, s.pluginServiceError(ctx, err), nil
	}
	if repositories == nil {
		repositories = []services.PluginRepositoryInfo{}
	}
	return map[string]any{"repositories": repositories}, nil, nil
}

func (s *Server) handlePluginsRefreshRepositories(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		ID string `json:"id"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	id := ""
	if strings.TrimSpace(payload.ID) != "" {
		validated, rpcErr := validatePluginRepositoryID(payload.ID)
		if rpcErr != nil {
			return nil, rpcErr, nil
		}
		id = validated
	}
	result, err := awaitOp(ctx, func() (services.PluginRepositoryRefreshResult, error) {
		return s.services.Plugins.RefreshRepositories(ctx, id)
	})
	if err != nil {
		return nil, s.pluginServiceError(ctx, err), nil
	}
	if result.Repositories == nil {
		result.Repositories = []services.PluginRepositoryInfo{}
	}
	if result.Warnings == nil {
		result.Warnings = []string{}
	}
	return result, nil, nil
}

func (s *Server) handlePluginsCatalog(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Refresh bool `json:"refresh"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	catalog, err := awaitOp(ctx, func() (services.PluginCatalog, error) {
		return s.services.Plugins.Catalog(ctx, payload.Refresh)
	})
	if err != nil {
		return nil, s.pluginServiceError(ctx, err), nil
	}
	if catalog.Repositories == nil {
		catalog.Repositories = []services.PluginRepositoryInfo{}
	}
	if catalog.Plugins == nil {
		catalog.Plugins = []services.PluginCatalogPlugin{}
	}
	if catalog.Warnings == nil {
		catalog.Warnings = []string{}
	}
	return catalog, nil, nil
}

func (s *Server) handlePluginsInstallFromRepository(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		ID      string `json:"id"`
		Version string `json:"version"`
	}
	if rpcErr := decodeParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	id := strings.TrimSpace(payload.ID)
	if rpcErr := invalidPluginID(id); rpcErr != nil {
		return nil, rpcErr, nil
	}
	version := strings.TrimSpace(payload.Version)
	if version != "" {
		if _, err := plugins.ParseVersion(version); err != nil {
			return nil, rpcError(CodeInvalidParams, "invalid_params", "invalid plugin version", nil), nil
		}
	}
	result, err := awaitOp(ctx, func() (services.PluginRepositoryInstallResult, error) {
		return s.services.Plugins.InstallFromRepository(ctx, id, version)
	})
	if err != nil {
		return nil, s.pluginServiceError(ctx, err), nil
	}
	return result, nil, nil
}

func (s *Server) handlePluginsUpgradeFromRepository(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	id, rpcErr := pluginIDParams(params)
	if rpcErr != nil {
		return nil, rpcErr, nil
	}
	result, err := awaitOp(ctx, func() (services.PluginRepositoryInstallResult, error) {
		return s.services.Plugins.UpgradeFromRepository(ctx, id)
	})
	if err != nil {
		return nil, s.pluginServiceError(ctx, err), nil
	}
	return result, nil, nil
}

func (s *Server) handlePluginsCheckUpdates(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var ignored struct{}
	if rpcErr := decodeParams(params, &ignored); rpcErr != nil {
		return nil, rpcErr, nil
	}
	updates, err := awaitOp(ctx, func() ([]services.PluginUpdateInfo, error) {
		return s.services.Plugins.CheckUpdates(ctx)
	})
	if err != nil {
		return nil, s.pluginServiceError(ctx, err), nil
	}
	if updates == nil {
		updates = []services.PluginUpdateInfo{}
	}
	return map[string]any{"updates": updates}, nil, nil
}

func (s *Server) handlePluginsPreviewUninstall(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	id, rpcErr := pluginIDParams(params)
	if rpcErr != nil {
		return nil, rpcErr, nil
	}
	preview, err := awaitOp(ctx, func() (services.PluginUninstallPreview, error) {
		return s.services.Plugins.PreviewUninstall(id)
	})
	if err != nil {
		return nil, s.pluginServiceError(ctx, err), nil
	}
	if preview.Targets == nil {
		preview.Targets = []services.PluginUninstallTarget{}
	}
	return preview, nil, nil
}
