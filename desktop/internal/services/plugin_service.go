package services

import (
	"bytes"
	"context"
	"crypto/ed25519"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"path/filepath"
	"strings"
	"sync"
	"time"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/plugins"
)

const (
	pluginHookRoutingRules = plugins.HookRoutingRules
	maxPluginHookRules     = 256
	maxPluginHookOutput    = 256 << 10
)

// PluginServiceOptions overrides plugin storage defaults (used by tests and
// the standalone CLI).
type PluginServiceOptions struct {
	Root             string
	RequireSignature bool
	// ConfigRoot overrides the user home/config directory for config.files
	// targets. It is intended for tests and isolated CLI runs; production
	// callers leave it empty so real user config paths are resolved.
	ConfigRoot string
	// OfficialRepositoryURL overrides the built-in official plugin
	// repository index URL. It is intended for tests and isolated mirrors;
	// production callers leave it empty.
	OfficialRepositoryURL string
	// IdleTimeout, MemoryLimitMB, MaxRestartsPerWindow and RestartWindow are
	// forwarded to plugins.Options; zero/nil values use environment overrides
	// and the plugin runtime defaults.
	IdleTimeout          *time.Duration
	MemoryLimitMB        int
	MaxRestartsPerWindow int
	RestartWindow        time.Duration
}

// PluginService connects the generic plugin manager to LinkPilot's routing
// domain. Network semantics stay canonical: plugin rules pass through
// normalizeRule/normalizeRulesStrict and RoutingRuleService's own save path.
type PluginService struct {
	settings     *SettingsService
	routing      *RoutingRuleService
	manager      *plugins.Manager
	repositories *plugins.RepositoryStore
	configRoot   string
	configMu     sync.Mutex
	repositoryMu sync.Mutex
	initErr      error
}

// NewPluginService creates the service rooted at <data-dir>/plugins. Errors are
// retained and returned by every operation so the headless service graph keeps
// its existing constructor signature.
func NewPluginService(settings *SettingsService, routing *RoutingRuleService) *PluginService {
	service, err := NewPluginServiceWithOptions(settings, routing, PluginServiceOptions{})
	if err != nil {
		return &PluginService{settings: settings, routing: routing, initErr: err}
	}
	return service
}

// NewPluginServiceWithOptions creates a plugin service with an explicit root.
func NewPluginServiceWithOptions(settings *SettingsService, routing *RoutingRuleService, options PluginServiceOptions) (*PluginService, error) {
	root := strings.TrimSpace(options.Root)
	if root == "" {
		root = filepath.Join(DataDirectory(), "plugins")
	}
	manager, err := plugins.NewManager(plugins.Options{
		Root:                     root,
		RequireSignature:         options.RequireSignature,
		OfficialSigningKeyID:     plugins.OfficialSigningKeyID,
		OfficialSigningPublicKey: mustUpdateManifestPublicKey(),
		IdleTimeout:              options.IdleTimeout,
		MemoryLimitMB:            options.MemoryLimitMB,
		MaxRestartsPerWindow:     options.MaxRestartsPerWindow,
		RestartWindow:            options.RestartWindow,
	})
	if err != nil {
		return nil, err
	}
	officialURL := strings.TrimSpace(options.OfficialRepositoryURL)
	if officialURL == "" {
		officialURL = plugins.OfficialRepositoryURL
	}
	repositoryStore, err := plugins.NewRepositoryStoreWithOfficialURL(root, officialURL)
	if err != nil {
		return nil, err
	}
	return &PluginService{
		settings:     settings,
		routing:      routing,
		manager:      manager,
		repositories: repositoryStore,
		configRoot:   strings.TrimSpace(options.ConfigRoot),
	}, nil
}

func (s *PluginService) requireRepositories() (*plugins.RepositoryStore, error) {
	if s == nil {
		return nil, errors.New("插件服务不可用")
	}
	if s.initErr != nil {
		return nil, s.initErr
	}
	if s.repositories == nil {
		return nil, errors.New("插件仓库未初始化")
	}
	return s.repositories, nil
}

func (s *PluginService) requireManager() (*plugins.Manager, error) {
	if s == nil {
		return nil, errors.New("插件服务不可用")
	}
	if s.initErr != nil {
		return nil, s.initErr
	}
	if s.manager == nil {
		return nil, errors.New("插件服务未初始化")
	}
	return s.manager, nil
}

// Root returns the plugin data directory.
func (s *PluginService) Root() string {
	if s == nil || s.manager == nil {
		return ""
	}
	return s.manager.Root()
}

// Close stops all running plugin processes.
func (s *PluginService) Close() {
	if s != nil && s.manager != nil {
		s.manager.Close()
	}
}

// List returns installed plugins.
func (s *PluginService) List() ([]plugins.PluginInfo, error) {
	manager, err := s.requireManager()
	if err != nil {
		return nil, err
	}
	return manager.List()
}

// Get returns one installed plugin.
func (s *PluginService) Get(id string) (plugins.PluginInfo, error) {
	manager, err := s.requireManager()
	if err != nil {
		return plugins.PluginInfo{}, err
	}
	return manager.Get(id)
}

// Install installs a plugin package from a zip or directory.
func (s *PluginService) Install(source string) (plugins.PluginInfo, error) {
	manager, err := s.requireManager()
	if err != nil {
		return plugins.PluginInfo{}, err
	}
	return manager.Install(source)
}

// Enable enables an installed plugin after validating its manifest and config.
func (s *PluginService) Enable(id string) (plugins.PluginInfo, error) {
	manager, err := s.requireManager()
	if err != nil {
		return plugins.PluginInfo{}, err
	}
	return manager.Enable(id)
}

// Disable stops and disables an installed plugin.
func (s *PluginService) Disable(id string) (plugins.PluginInfo, error) {
	manager, err := s.requireManager()
	if err != nil {
		return plugins.PluginInfo{}, err
	}
	return manager.Disable(id)
}

// Configure validates, persists and applies plugin configuration.
func (s *PluginService) Configure(id string, config map[string]any) (plugins.PluginInfo, error) {
	manager, err := s.requireManager()
	if err != nil {
		return plugins.PluginInfo{}, err
	}
	return manager.Configure(id, config)
}

// Uninstall removes an installed plugin and its private data.
func (s *PluginService) Uninstall(id string) error {
	manager, err := s.requireManager()
	if err != nil {
		return err
	}
	return manager.Uninstall(id)
}

// TrustKey registers a trusted Ed25519 package-signing key.
func (s *PluginService) TrustKey(keyID string, publicKey ed25519.PublicKey, comment string) error {
	manager, err := s.requireManager()
	if err != nil {
		return err
	}
	return manager.TrustKey(keyID, publicKey, comment)
}

// UntrustKey removes a trusted signing key.
func (s *PluginService) UntrustKey(keyID string) error {
	manager, err := s.requireManager()
	if err != nil {
		return err
	}
	return manager.UntrustKey(keyID)
}

// TrustedKeys lists configured trust anchors.
func (s *PluginService) TrustedKeys() ([]plugins.TrustedKeyInfo, error) {
	manager, err := s.requireManager()
	if err != nil {
		return nil, err
	}
	return manager.ListTrustedKeys(), nil
}

// Logs returns the tail of the plugin log.
func (s *PluginService) Logs(id string, maxBytes int) ([]byte, error) {
	manager, err := s.requireManager()
	if err != nil {
		return nil, err
	}
	return manager.ReadLogs(id, maxBytes)
}

// PluginRoutingRule is one validated rule produced by a plugin for a target
// outbound. Disabled and Priority are intentionally not accepted from plugins.
type PluginRoutingRule struct {
	MatchType string `json:"match_type"`
	Value     string `json:"value"`
	Outbound  string `json:"outbound"`
}

// PluginRoutingPreview is the validated, read-only output of a routing.rules
// hook for a specific outbound.
type PluginRoutingPreview struct {
	PluginID string              `json:"plugin_id"`
	Outbound string              `json:"outbound"`
	Rules    []PluginRoutingRule `json:"rules"`
}

// PluginRoutingApplyResult reports how plugin rules merged into user routing.
type PluginRoutingApplyResult struct {
	PluginID  string              `json:"plugin_id"`
	Outbound  string              `json:"outbound"`
	Added     int                 `json:"added"`
	Duplicate int                 `json:"duplicate"`
	Conflict  int                 `json:"conflict"`
	Rules     []PluginRoutingRule `json:"rules"`
	Snapshot  RoutingSnapshot     `json:"snapshot"`
}

type routingHookRule struct {
	MatchType string `json:"match_type"`
	Value     string `json:"value"`
}

type routingHookOutput struct {
	Rules []routingHookRule `json:"rules"`
}

// ValidatePluginRoutingOutput strictly decodes and semantically validates a
// routing.rules hook result using the canonical routing parser.
func ValidatePluginRoutingOutput(raw json.RawMessage, outbound string) ([]RoutingRule, error) {
	if len(bytes.TrimSpace(raw)) == 0 {
		return nil, errors.New("插件返回了空结果")
	}
	if len(raw) > maxPluginHookOutput {
		return nil, fmt.Errorf("插件规则输出超过 %d KiB 上限", maxPluginHookOutput>>10)
	}
	decoder := json.NewDecoder(bytes.NewReader(raw))
	decoder.DisallowUnknownFields()
	var output routingHookOutput
	if err := decoder.Decode(&output); err != nil {
		return nil, fmt.Errorf("插件返回的规则格式无效：%w", err)
	}
	var extra any
	if err := decoder.Decode(&extra); !errors.Is(err, io.EOF) {
		return nil, errors.New("插件返回的规则格式无效：包含多余内容")
	}
	if output.Rules == nil {
		return nil, errors.New("插件返回的规则格式无效：缺少 rules 数组")
	}
	if len(output.Rules) > maxPluginHookRules {
		return nil, fmt.Errorf("插件返回的规则数量超过 %d 条上限", maxPluginHookRules)
	}
	rules := make([]RoutingRule, 0, len(output.Rules))
	seen := map[string]struct{}{}
	for index, item := range output.Rules {
		matchType := canonicalMatchType(item.MatchType)
		if matchType != MatchDomain && matchType != MatchIP {
			return nil, fmt.Errorf("插件返回的第 %d 条规则使用了不支持的匹配类型：%q", index+1, item.MatchType)
		}
		normalized, err := normalizeRule(RoutingRule{
			MatchType: matchType,
			Value:     item.Value,
			Outbound:  outbound,
		})
		if err != nil {
			return nil, fmt.Errorf("插件返回的第 %d 条规则无效：%w", index+1, err)
		}
		identity := ruleIdentity(normalized)
		if _, duplicate := seen[identity]; duplicate {
			continue
		}
		seen[identity] = struct{}{}
		rules = append(rules, normalized)
	}
	sortRules(rules)
	return rules, nil
}

func (s *PluginService) invokeRoutingHook(ctx context.Context, id, outbound string) ([]RoutingRule, error) {
	if s == nil || s.routing == nil {
		return nil, errors.New("路由服务不可用")
	}
	outbound = strings.TrimSpace(outbound)
	if !isValidOutbound(outbound) {
		return nil, errors.New("未知出口通道")
	}
	if err := s.routing.validateSelectedOutbounds([]RoutingRule{{Outbound: outbound}}); err != nil {
		return nil, err
	}
	manager, err := s.requireManager()
	if err != nil {
		return nil, err
	}
	info, err := manager.Get(id)
	if err != nil {
		return nil, err
	}
	result, err := manager.InvokeHook(ctx, id, pluginHookRoutingRules, map[string]any{
		"config":  info.Config,
		"context": map[string]any{},
	})
	if err != nil {
		return nil, err
	}
	rules, err := ValidatePluginRoutingOutput(result, outbound)
	if err != nil {
		return nil, err
	}
	if err := s.routing.validateSelectedOutbounds(rules); err != nil {
		return nil, err
	}
	return rules, nil
}

// PreviewRoutingRules runs a plugin's routing.rules hook without persisting
// anything. The returned rules are canonicalized and validated against the
// requested outbound.
func (s *PluginService) PreviewRoutingRules(ctx context.Context, id, outbound string) (PluginRoutingPreview, error) {
	rules, err := s.invokeRoutingHook(ctx, id, outbound)
	if err != nil {
		return PluginRoutingPreview{}, err
	}
	preview := PluginRoutingPreview{
		PluginID: id,
		Outbound: strings.TrimSpace(outbound),
		Rules:    make([]PluginRoutingRule, 0, len(rules)),
	}
	for _, rule := range rules {
		preview.Rules = append(preview.Rules, PluginRoutingRule{
			MatchType: rule.MatchType,
			Value:     rule.Value,
			Outbound:  rule.Outbound,
		})
	}
	return preview, nil
}

// ApplyRoutingRules merges a plugin's routing rules into the user's saved
// routing rules under the same mutation lock used by every other routing
// edit. Existing rules always win: same match+outbound is counted as duplicate
// and same match with a different outbound is counted as conflict; neither is
// overwritten. The save itself goes through refreshSingBoxRuleSetsAndCommit so
// runtime rule-set generation stays consistent.
func (s *PluginService) ApplyRoutingRules(ctx context.Context, id, outbound string) (PluginRoutingApplyResult, error) {
	rules, err := s.invokeRoutingHook(ctx, id, outbound)
	if err != nil {
		return PluginRoutingApplyResult{}, err
	}
	if s.settings == nil || s.routing == nil {
		return PluginRoutingApplyResult{}, errors.New("设置或路由服务不可用")
	}
	routingMutationMu.Lock()
	defer routingMutationMu.Unlock()
	current := s.settings.Get()
	existing, err := normalizeRulesStrict(current.RoutingRules)
	if err != nil {
		return PluginRoutingApplyResult{}, fmt.Errorf("现有分流规则无效，无法合并插件规则：%w", err)
	}
	existingByIdentity := make(map[string]RoutingRule, len(existing))
	for _, rule := range existing {
		existingByIdentity[ruleIdentity(rule)] = rule
	}
	merged := append(append([]RoutingRule(nil), existing...), rules...)
	result := PluginRoutingApplyResult{
		PluginID: id,
		Outbound: strings.TrimSpace(outbound),
		Rules:    []PluginRoutingRule{},
	}
	for _, rule := range rules {
		existingRule, exists := existingByIdentity[ruleIdentity(rule)]
		if exists {
			if existingRule.Outbound == rule.Outbound {
				result.Duplicate++
			} else {
				result.Conflict++
			}
			continue
		}
		result.Added++
		result.Rules = append(result.Rules, PluginRoutingRule{
			MatchType: rule.MatchType,
			Value:     rule.Value,
			Outbound:  rule.Outbound,
		})
	}
	if result.Added == 0 {
		snapshot, err := s.routing.Snapshot()
		if err != nil {
			return PluginRoutingApplyResult{}, err
		}
		result.Snapshot = snapshot
		return result, nil
	}
	snapshot, err := s.routing.saveOrderedUnlocked(merged, routingMatchOrder(current))
	if err != nil {
		return PluginRoutingApplyResult{}, err
	}
	result.Snapshot = snapshot
	return result, nil
}
