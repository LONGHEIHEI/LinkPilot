package services

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"strings"
)

const (
	tunDNSCacheTTLMS     = 60000
	tunDNSQueryTimeoutMS = 4000
)

var tunDNSSettingFields = map[string]struct{}{
	"dns_mode":         {},
	"dns_domain_rules": {},
	"dns_rewrites":     {},
	"dns_hosts":        {},
	"dns_server":       {},
	"dns_servers":      {},
	"doh_servers":      {},
	"dot_servers":      {},
	"dns_policy":       {},
	"dns_egress_mode":  {},
	"dns_adapter_id":   {},
}

// tunDNSConfigurePayload is the canonical dns.configure request shape. It is
// also used as the startup DNS section so the runtime snapshot and hot updates
// always compare byte-for-byte equivalent configurations.
type tunDNSConfigurePayload struct {
	Policy         string           `json:"policy"`
	LegacyServers  []string         `json:"legacy_servers"`
	DoHServers     []string         `json:"doh_servers"`
	DoTServers     []string         `json:"dot_servers"`
	Hosts          []DNSHost        `json:"hosts"`
	Rewrites       []DNSRewriteRule `json:"rewrites"`
	DomainRules    []DNSDomainRule  `json:"domain_rules"`
	CacheTTLMS     int              `json:"cache_ttl_ms"`
	QueryTimeoutMS int              `json:"query_timeout_ms"`
	Strict         bool             `json:"strict,omitempty"`
	EgressAdapter  string           `json:"egress_adapter,omitempty"`
}

func buildTUNDNSConfigurePayload(
	settings AppSettings,
	effectivePolicy string,
	egressAdapter string,
	strict bool,
) tunDNSConfigurePayload {
	rewrites := cloneDNSRewriteRules(settings.DNSRewrites)
	if rewrites == nil {
		rewrites = []DNSRewriteRule{}
	}
	return tunDNSConfigurePayload{
		Policy:         effectivePolicy,
		LegacyServers:  append([]string{}, settingsDNSServers(settings)...),
		DoHServers:     append([]string{}, settings.DoHServers...),
		DoTServers:     append([]string{}, settings.DoTServers...),
		Hosts:          append([]DNSHost{}, settings.DNSHosts...),
		Rewrites:       rewrites,
		DomainRules:    append([]DNSDomainRule{}, settings.DNSDomainRules...),
		CacheTTLMS:     tunDNSCacheTTLMS,
		QueryTimeoutMS: tunDNSQueryTimeoutMS,
		Strict:         strict,
		EgressAdapter:  strings.TrimSpace(egressAdapter),
	}
}

func (p tunDNSConfigurePayload) fingerprint() string {
	data, err := json.Marshal(p)
	if err != nil {
		return ""
	}
	digest := sha256.Sum256(data)
	return hex.EncodeToString(digest[:])
}

// tunDNSRuntimeState records the DNS configuration the active TUN engine is
// actually running. Hot updates compare the persisted settings against this
// snapshot, and restart-only fields stay pending until TUN restarts.
type tunDNSRuntimeState struct {
	requestedPolicy string
	policy          string
	dnsMode         string
	egressMode      string
	egressAdapterID string
	egressAdapter   string
	usesFakeIP      bool
	domainRulesHash string
	rewritesHash    string
	fingerprint     string
	payload         tunDNSConfigurePayload
}

func desiredEffectiveDNSPolicy(settings AppSettings, dnsFallbackApplied bool) string {
	if dnsFallbackApplied &&
		settings.DNSPolicy != "dot" &&
		settings.DNSPolicy != "custom" &&
		settings.DNSPolicy != "doh" {
		return "off"
	}
	return settings.DNSPolicy
}

func newTUNDNSRuntimeState(
	settings AppSettings,
	effectivePolicy string,
	egressAdapter string,
) *tunDNSRuntimeState {
	mode, err := normalizeDNSMode(settings.DNSMode)
	if err != nil {
		mode = DNSModeFakeIP
	}
	egressMode := settings.DNSEgressMode
	if egressMode == "" {
		egressMode = DNSEgressAuto
	}
	payload := buildTUNDNSConfigurePayload(settings, effectivePolicy, egressAdapter, true)
	return &tunDNSRuntimeState{
		requestedPolicy: settings.DNSPolicy,
		policy:          effectivePolicy,
		dnsMode:         mode,
		egressMode:      egressMode,
		egressAdapterID: strings.TrimSpace(settings.DNSAdapterID),
		egressAdapter:   strings.TrimSpace(egressAdapter),
		usesFakeIP: tunDNSNeedsFakeIP(
			effectivePolicy, settings.RoutingRules, settings.RuleSets, mode,
		),
		domainRulesHash: dnsDomainRulesFingerprint(settings.DNSDomainRules),
		rewritesHash:    dnsRewritesFingerprint(settings.DNSRewrites),
		fingerprint:     payload.fingerprint(),
		payload:         payload,
	}
}

func settingsFieldsAffectTUNDNS(fields []string) bool {
	for _, field := range fields {
		if _, ok := tunDNSSettingFields[field]; ok {
			return true
		}
	}
	return false
}

func requestedTUNDNSFields(fields []string) []string {
	result := make([]string, 0, len(fields))
	seen := make(map[string]struct{}, len(fields))
	for _, field := range fields {
		if _, ok := tunDNSSettingFields[field]; !ok {
			continue
		}
		if _, exists := seen[field]; exists {
			continue
		}
		seen[field] = struct{}{}
		result = append(result, field)
	}
	return result
}

// classifyTUNDNSUpdate compares persisted settings against the active TUN
// runtime. It returns the restart reason first, or the canonical hot payload
// and whether the running resolver actually needs to change.
func classifyTUNDNSUpdate(
	settings AppSettings,
	effectivePolicy string,
	runtime *tunDNSRuntimeState,
) (string, tunDNSConfigurePayload, bool) {
	if runtime == nil {
		return "", tunDNSConfigurePayload{}, false
	}
	mode, err := normalizeDNSMode(settings.DNSMode)
	if err != nil {
		mode = DNSModeFakeIP
	}
	if mode != runtime.dnsMode {
		return "dns_mode_changed", tunDNSConfigurePayload{}, false
	}
	domainRulesHash := dnsDomainRulesFingerprint(settings.DNSDomainRules)
	rewritesHash := dnsRewritesFingerprint(settings.DNSRewrites)
	if mode == DNSModeFakeIP {
		// FakeIP bakes domain/rewrite rules into sing-box's pinned config.
		if domainRulesHash != runtime.domainRulesHash {
			return "dns_domain_rules_changed", tunDNSConfigurePayload{}, false
		}
		if rewritesHash != runtime.rewritesHash {
			return "dns_rewrites_changed", tunDNSConfigurePayload{}, false
		}
	}
	requestedPolicy := settings.DNSPolicy
	runtimeSystem := runtime.requestedPolicy == "system" || runtime.policy == "system"
	desiredSystem := requestedPolicy == "system"
	if runtimeSystem != desiredSystem ||
		(runtime.policy == "system") != (effectivePolicy == "system") {
		return "dns_policy_changed", tunDNSConfigurePayload{}, false
	}
	egressMode := settings.DNSEgressMode
	if egressMode == "" {
		egressMode = DNSEgressAuto
	}
	if egressMode != runtime.egressMode ||
		strings.TrimSpace(settings.DNSAdapterID) != runtime.egressAdapterID {
		return "dns_egress_changed", tunDNSConfigurePayload{}, false
	}
	usesFakeIP := tunDNSNeedsFakeIP(
		effectivePolicy, settings.RoutingRules, settings.RuleSets, mode,
	)
	if usesFakeIP != runtime.usesFakeIP {
		return "enable_fakeip", tunDNSConfigurePayload{}, false
	}
	payload := buildTUNDNSConfigurePayload(settings, effectivePolicy, runtime.egressAdapter, true)
	if payload.fingerprint() == runtime.fingerprint {
		return "", payload, false
	}
	return "", payload, true
}

// SettingsUpdateMeta reports whether a settings save was applied to a running
// TUN resolver or still requires an explicit TUN restart.
type SettingsUpdateMeta struct {
	HotApplied      bool
	RestartRequired bool
	RestartReason   string
	AppliedFields   []string
}

// ApplySettingsUpdate persists settings through SettingsService and, when TUN
// is active, hot-applies hot-reloadable DNS changes. DNS-touching saves share
// lifecycleGate with engine start/stop/restart so a snapshot cannot race a
// lifecycle transition. Restart-only changes are persisted and reported, never
// silently applied to a stale runtime.
func (s *EngineService) ApplySettingsUpdate(
	ctx context.Context,
	values AppSettings,
	fields []string,
) (AppSettings, SettingsUpdateMeta, error) {
	if s == nil || s.settings == nil {
		return AppSettings{}, SettingsUpdateMeta{}, fmt.Errorf("设置服务未初始化")
	}
	affectsTUNDNS := settingsFieldsAffectTUNDNS(fields)
	affectsLocalDoH := settingsFieldsAffectLocalDoH(fields)
	if !affectsTUNDNS && !affectsLocalDoH {
		updated, err := s.settings.UpdateFields(values, fields)
		return updated, SettingsUpdateMeta{}, err
	}
	if ctx == nil {
		ctx = context.Background()
	}
	if err := s.acquireLifecycle(ctx); err != nil {
		return AppSettings{}, SettingsUpdateMeta{}, err
	}
	defer s.releaseLifecycle()

	before := s.settings.Get()
	s.mu.Lock()
	runtime := s.tunDNSRuntime
	fallback := s.dnsFallbackApplied
	s.mu.Unlock()

	updated, err := s.settings.UpdateFields(values, fields)
	if err != nil {
		return AppSettings{}, SettingsUpdateMeta{}, err
	}
	if affectsLocalDoH {
		if localErr := s.reconcileLocalDoHSettings(before, updated, fields); localErr != nil {
			localFields := requestedLocalDoHFields(fields)
			rollbackValues := before
			if _, rollbackErr := s.settings.UpdateFields(rollbackValues, localFields); rollbackErr != nil {
				return AppSettings{}, SettingsUpdateMeta{}, fmt.Errorf("%w；恢复本地 DoH 设置失败：%v", localErr, rollbackErr)
			}
			return AppSettings{}, SettingsUpdateMeta{}, localErr
		}
	}
	meta := SettingsUpdateMeta{AppliedFields: []string{}}
	if runtime == nil {
		return updated, meta, nil
	}
	desiredPolicy := desiredEffectiveDNSPolicy(updated, fallback)
	restartReason, desiredPayload, changed := classifyTUNDNSUpdate(updated, desiredPolicy, runtime)
	if restartReason != "" {
		meta.RestartRequired = true
		meta.RestartReason = restartReason
		return updated, meta, nil
	}
	if !changed {
		return updated, meta, nil
	}
	configure := s.configureDNS
	if configure == nil {
		configure = func(ctx context.Context, payload tunDNSConfigurePayload) error {
			var result any
			return s.client.Request(ctx, "dns.configure", payload, &result)
		}
	}
	if err := configure(ctx, desiredPayload); err != nil {
		if rollbackErr := s.rollbackTUNDNSFields(before, fields); rollbackErr != nil {
			return AppSettings{}, SettingsUpdateMeta{}, fmt.Errorf(
				"DNS 设置热更新失败：%w；恢复原配置失败：%v", err, rollbackErr,
			)
		}
		return AppSettings{}, SettingsUpdateMeta{}, fmt.Errorf("DNS 设置热更新失败：%w", err)
	}
	s.mu.Lock()
	if s.tunDNSRuntime != nil {
		s.tunDNSRuntime = newTUNDNSRuntimeState(updated, desiredPolicy, runtime.egressAdapter)
	}
	s.mu.Unlock()
	meta.HotApplied = true
	meta.AppliedFields = requestedTUNDNSFields(fields)
	return updated, meta, nil
}

func (s *EngineService) rollbackTUNDNSFields(before AppSettings, fields []string) error {
	rollbackFields := requestedTUNDNSFields(fields)
	if len(rollbackFields) == 0 {
		return nil
	}
	rollbackValues := before
	// Defaults and legacy files often leave DNSServers nil while DNSServer holds
	// the active address. UpdateFields("dns_servers") requires an explicit list,
	// so project the effective list before restoring it.
	for _, field := range rollbackFields {
		if field == "dns_servers" && rollbackValues.DNSServers == nil {
			rollbackValues.DNSServers = settingsDNSServers(before)
			break
		}
	}
	_, err := s.settings.UpdateFields(rollbackValues, rollbackFields)
	return err
}

// PendingTUNSRestart reports whether the persisted DNS configuration still
// needs a TUN restart to match the running engine. It only returns restart-only
// reasons; hot-reloadable differences are handled by ApplySettingsUpdate.
func (s *EngineService) PendingTUNSRestart() (bool, string) {
	if s == nil || s.settings == nil {
		return false, ""
	}
	s.mu.Lock()
	runtime := s.tunDNSRuntime
	fallback := s.dnsFallbackApplied
	s.mu.Unlock()
	if runtime == nil {
		return false, ""
	}
	settings := s.settings.Get()
	effectivePolicy := desiredEffectiveDNSPolicy(settings, fallback)
	reason, _, _ := classifyTUNDNSUpdate(settings, effectivePolicy, runtime)
	if reason == "" {
		return false, ""
	}
	return true, reason
}
