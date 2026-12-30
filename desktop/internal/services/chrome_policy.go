package services

import (
	"crypto/x509"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"sync"
)

const (
	chromePolicyRegistryPath        = `Software\Policies\Google\Chrome`
	chromePolicyRegistryPathWOW6432 = `Software\WOW6432Node\Policies\Google\Chrome`

	chromePolicyRootHKCU = "HKCU"
	chromePolicyRootHKLM = "HKLM"
	chromePolicyRootHKU  = "HKU"

	chromePolicyModeValue       = "DnsOverHttpsMode"
	chromePolicyTemplatesValue  = "DnsOverHttpsTemplates"
	chromePolicyCACertValue     = "CACertificatesWithConstraints"
	chromePolicyStateFile       = "local_doh_chrome_policy.json"
	chromePolicyStateFileFormat = 2
)

var chromePolicyOwnedOrder = []string{
	chromePolicyModeValue,
	chromePolicyTemplatesValue,
	chromePolicyCACertValue,
}

// chromePolicyRegistryValue is one registry value below the Chrome policy key.
// IsString is false for non-REG_SZ values so conflict checks never coerce them.
type chromePolicyRegistryValue struct {
	Name     string
	Data     string
	IsString bool
}

// chromePolicyRegistry abstracts the Chrome policy registry keys so unit tests
// never write to the real registry. HKLM is readable for machine policy
// conflicts; writes and deletes are only performed for HKCU/HKU.
type chromePolicyRegistry interface {
	ListValues(root, path string) ([]chromePolicyRegistryValue, error)
	SetString(root, path, name, value string) error
	DeleteValue(root, path, name string) error
	UserHiveExists(sid string) bool
}

type chromePolicyOwnership struct {
	Version  int               `json:"version"`
	Path     string            `json:"path"`
	OwnerSID string            `json:"owner_sid,omitempty"`
	Values   map[string]string `json:"values"`
}

type chromePolicyConflictError struct {
	Name string
}

func (e *chromePolicyConflictError) Error() string {
	return fmt.Sprintf("检测到已存在的 Chrome 策略 %s，LinkPilot 不会覆盖它；请先在组策略或注册表中移除 DnsOverHttps* 与 CACertificates* 项后重试", e.Name)
}

type chromePolicyMachineConflictError struct {
	Path string
	Name string
}

func (e *chromePolicyMachineConflictError) Error() string {
	return fmt.Sprintf(
		"检测到计算机级 Chrome 策略 HKLM\\%s\\%s，LinkPilot 不会覆盖或绕过它；请先在组策略或注册表中移除 HKLM\\%s 及其 WOW6432Node/32 位视图中的 DnsOverHttps* 与 CACertificates* 项后重试",
		e.Path, e.Name, e.Path,
	)
}

type chromePolicyOwnerHiveUnavailableError struct {
	SID string
}

func (e *chromePolicyOwnerHiveUnavailableError) Error() string {
	return fmt.Sprintf(
		"无法访问原用户 %s 的注册表配置单元，暂未清理其 Chrome 策略；已保留所有权记录，下次以该用户启动 LinkPilot 时会自动清理，或可在该用户下手动移除 DnsOverHttps* 与 CACertificates*",
		e.SID,
	)
}

type chromePolicyManager struct {
	mu             sync.Mutex
	registry       chromePolicyRegistry
	statePath      string
	currentUserSID func() (string, error)
	// cleanupOwnerSID/cleanupForceHKU are set only by the uninstaller helper
	// to pin cleanup to the invoking user's hive even when the helper runs
	// elevated under a different account.
	cleanupOwnerSID string
	cleanupForceHKU bool
}

func newChromePolicyManager(baseDir string, registry chromePolicyRegistry) *chromePolicyManager {
	if registry == nil {
		registry = defaultChromePolicyRegistry()
	}
	return &chromePolicyManager{
		registry:       registry,
		statePath:      joinSettingsPath(baseDir, chromePolicyStateFile),
		currentUserSID: currentProcessUserSID,
	}
}

func joinSettingsPath(baseDir, name string) string {
	if baseDir == "" {
		baseDir = settingsDirectory()
	}
	return filepath.Join(baseDir, name)
}

// generateChromePolicyValues builds the exact Chrome policy values for the
// loopback DoH endpoint. The CA constraint limits trust to 127.0.0.1 and
// localhost so the per-install root cannot be used for any other origin.
func generateChromePolicyValues(caDER []byte, port int) (map[string]string, error) {
	if port < 1 || port > 65534 {
		return nil, fmt.Errorf("本地 DoH 端口无效：%d", port)
	}
	if len(caDER) == 0 {
		return nil, errors.New("本地 DoH 根 CA 证书为空")
	}
	if _, err := x509.ParseCertificate(caDER); err != nil {
		return nil, fmt.Errorf("本地 DoH 根 CA 证书无效：%w", err)
	}
	type constraints struct {
		PermittedCIDRs    []string `json:"permitted_cidrs"`
		PermittedDNSNames []string `json:"permitted_dns_names"`
	}
	type entry struct {
		Certificate string      `json:"certificate"`
		Constraints constraints `json:"constraints"`
	}
	entries := []entry{{
		Certificate: base64.StdEncoding.EncodeToString(caDER),
		Constraints: constraints{
			PermittedCIDRs:    []string{"127.0.0.1/32"},
			PermittedDNSNames: []string{"localhost"},
		},
	}}
	encoded, err := json.Marshal(entries)
	if err != nil {
		return nil, fmt.Errorf("生成 Chrome CA 策略失败：%w", err)
	}
	return map[string]string{
		chromePolicyModeValue:      "secure",
		chromePolicyTemplatesValue: fmt.Sprintf("https://127.0.0.1:%d/dns-query", port),
		chromePolicyCACertValue:    string(encoded),
	}, nil
}

func hasChromePolicyPrefix(name string) bool {
	lower := strings.ToLower(name)
	return strings.HasPrefix(lower, "dnsoverhttps") || strings.HasPrefix(lower, "cacertificates")
}

func normalizeChromePolicyValueName(name string) string {
	return strings.ToLower(name)
}

func (m *chromePolicyManager) resolveOwnerSID() (string, error) {
	if m.currentUserSID == nil {
		return "", errors.New("未配置当前用户 SID 读取器")
	}
	sid, err := m.currentUserSID()
	if err != nil {
		return "", err
	}
	sid = strings.TrimSpace(sid)
	if sid == "" {
		return "", errors.New("当前用户 SID 为空")
	}
	return sid, nil
}

func (m *chromePolicyManager) checkMachinePolicyConflicts() error {
	for _, path := range []string{chromePolicyRegistryPath, chromePolicyRegistryPathWOW6432} {
		values, err := m.registry.ListValues(chromePolicyRootHKLM, path)
		if err != nil {
			return fmt.Errorf("读取计算机级 Chrome 策略失败：%w", err)
		}
		for _, value := range values {
			if hasChromePolicyPrefix(value.Name) {
				return &chromePolicyMachineConflictError{Path: path, Name: value.Name}
			}
		}
	}
	return nil
}

func (m *chromePolicyManager) Apply(caDER []byte, port int) error {
	desired, err := generateChromePolicyValues(caDER, port)
	if err != nil {
		return err
	}
	ownerSID, err := m.resolveOwnerSID()
	if err != nil {
		return fmt.Errorf("确定当前用户 SID 失败：%w", err)
	}
	m.mu.Lock()
	defer m.mu.Unlock()
	if err := m.checkMachinePolicyConflicts(); err != nil {
		return err
	}
	ownership, _, err := m.loadOwnership()
	if err != nil {
		return err
	}
	existing, err := m.registry.ListValues(chromePolicyRootHKCU, chromePolicyRegistryPath)
	if err != nil {
		return fmt.Errorf("读取 Chrome 策略失败：%w", err)
	}
	existingByNormalized := make(map[string]chromePolicyRegistryValue, len(existing))
	for _, value := range existing {
		existingByNormalized[normalizeChromePolicyValueName(value.Name)] = value
	}
	desiredByNormalized := make(map[string]string, len(desired))
	for name, value := range desired {
		desiredByNormalized[normalizeChromePolicyValueName(name)] = value
	}
	for _, value := range existing {
		if !hasChromePolicyPrefix(value.Name) {
			continue
		}
		normalized := normalizeChromePolicyValueName(value.Name)
		ownedValue, owned := ownership.Values[normalized]
		ownedMatch := owned && ownedValue != "" && value.IsString && value.Data == ownedValue
		desiredValue, desiredOK := desiredByNormalized[normalized]
		desiredMatch := desiredOK && value.IsString && value.Data == desiredValue
		if ownedMatch || desiredMatch {
			continue
		}
		return &chromePolicyConflictError{Name: value.Name}
	}
	type priorValue struct {
		existed  bool
		name     string
		isString bool
		data     string
	}
	type writtenValue struct {
		name  string
		prior priorValue
	}
	previous := make(map[string]priorValue, len(chromePolicyOwnedOrder))
	written := make([]writtenValue, 0, len(chromePolicyOwnedOrder))
	rollback := func() {
		for i := len(written) - 1; i >= 0; i-- {
			entry := written[i]
			if entry.prior.existed && entry.prior.isString {
				_ = m.registry.SetString(chromePolicyRootHKCU, chromePolicyRegistryPath, entry.prior.name, entry.prior.data)
			} else if !entry.prior.existed {
				_ = m.registry.DeleteValue(chromePolicyRootHKCU, chromePolicyRegistryPath, entry.name)
			}
		}
	}
	// Ownership is recorded per value and only for values LinkPilot actually
	// wrote. Pre-existing values that already match the desired policy stay
	// compatible but are never claimed or deleted by cleanup.
	owned := make(map[string]string, len(chromePolicyOwnedOrder))
	for _, canonical := range chromePolicyOwnedOrder {
		normalized := normalizeChromePolicyValueName(canonical)
		priorValueEntry, present := existingByNormalized[normalized]
		prior := priorValue{existed: present, isString: priorValueEntry.IsString, data: priorValueEntry.Data}
		targetName := canonical
		if present {
			prior.name = priorValueEntry.Name
			targetName = priorValueEntry.Name
			previous[normalized] = prior
			if prior.isString && prior.data == desired[canonical] {
				if ownedValue, ownedBefore := ownership.Values[normalized]; ownedBefore && ownedValue == prior.data {
					owned[normalized] = prior.data
				}
				continue
			}
		} else {
			previous[normalized] = priorValue{}
		}
		if err := m.registry.SetString(chromePolicyRootHKCU, chromePolicyRegistryPath, targetName, desired[canonical]); err != nil {
			rollback()
			return fmt.Errorf("写入 Chrome 策略 %s 失败：%w", targetName, err)
		}
		written = append(written, writtenValue{name: targetName, prior: previous[normalized]})
		owned[normalized] = desired[canonical]
	}
	if err := m.saveOwnership(owned, ownerSID); err != nil {
		rollback()
		return fmt.Errorf("保存 Chrome 策略所有权状态失败：%w", err)
	}
	return nil
}

func (m *chromePolicyManager) Cleanup() error {
	m.mu.Lock()
	defer m.mu.Unlock()
	ownership, exists, err := m.loadOwnership()
	if err != nil {
		return err
	}
	if !exists {
		if err := os.Remove(m.statePath); err != nil && !errors.Is(err, os.ErrNotExist) {
			return fmt.Errorf("移除 Chrome 策略所有权状态失败：%w", err)
		}
		return nil
	}
	ownerSID := strings.TrimSpace(ownership.OwnerSID)
	if targetSID := strings.TrimSpace(m.cleanupOwnerSID); targetSID != "" {
		if ownerSID != "" && !strings.EqualFold(ownerSID, targetSID) {
			return fmt.Errorf(
				"Chrome 策略所有权记录属于用户 %s，与清理目标用户 %s 不一致；已保留策略值、证书与所有权状态",
				ownerSID, targetSID,
			)
		}
		ownerSID = targetSID
	}
	targetRoot := chromePolicyRootHKCU
	targetPath := chromePolicyRegistryPath
	if ownerSID != "" {
		currentSID, sidErr := m.resolveOwnerSID()
		if m.cleanupForceHKU || sidErr != nil || !strings.EqualFold(ownerSID, currentSID) {
			if !m.registry.UserHiveExists(ownerSID) {
				return &chromePolicyOwnerHiveUnavailableError{SID: ownerSID}
			}
			targetRoot = chromePolicyRootHKU
			targetPath = ownerSID + `\` + chromePolicyRegistryPath
		}
	}
	existing, err := m.registry.ListValues(targetRoot, targetPath)
	if err != nil {
		return fmt.Errorf("读取 Chrome 策略失败：%w", err)
	}
	existingByNormalized := make(map[string]chromePolicyRegistryValue, len(existing))
	for _, value := range existing {
		existingByNormalized[normalizeChromePolicyValueName(value.Name)] = value
	}
	remaining := map[string]string{}
	var cleanupErrors []error
	for normalizedName, ownedValue := range ownership.Values {
		value, present := existingByNormalized[normalizedName]
		if !present {
			continue
		}
		if !value.IsString || value.Data != ownedValue {
			// The value was modified outside LinkPilot; it is no longer ours.
			continue
		}
		if err := m.registry.DeleteValue(targetRoot, targetPath, value.Name); err != nil {
			remaining[normalizedName] = ownedValue
			cleanupErrors = append(cleanupErrors, fmt.Errorf("清理 Chrome 策略 %s 失败：%w", value.Name, err))
		}
	}
	// Verify the registry actually matches the cleanup result before dropping
	// ownership state, so a silent no-op cannot be reported as success.
	if afterCleanup, listErr := m.registry.ListValues(targetRoot, targetPath); listErr != nil {
		for normalizedName, ownedValue := range ownership.Values {
			remaining[normalizedName] = ownedValue
		}
		cleanupErrors = append(cleanupErrors, fmt.Errorf("验证 Chrome 策略清理结果失败：%w", listErr))
	} else {
		presentAfter := make(map[string]chromePolicyRegistryValue, len(afterCleanup))
		for _, value := range afterCleanup {
			presentAfter[normalizeChromePolicyValueName(value.Name)] = value
		}
		for normalizedName, ownedValue := range ownership.Values {
			if _, alreadyFailed := remaining[normalizedName]; alreadyFailed {
				continue
			}
			if value, stillPresent := presentAfter[normalizedName]; stillPresent &&
				value.IsString && value.Data == ownedValue {
				remaining[normalizedName] = ownedValue
				cleanupErrors = append(cleanupErrors, fmt.Errorf("Chrome 策略 %s 清理后仍然存在", value.Name))
			}
		}
	}
	if err := m.saveOwnership(remaining, ownerSID); err != nil {
		cleanupErrors = append(cleanupErrors, err)
	}
	return errors.Join(cleanupErrors...)
}

func (m *chromePolicyManager) loadOwnership() (chromePolicyOwnership, bool, error) {
	data, err := os.ReadFile(m.statePath)
	if errors.Is(err, os.ErrNotExist) {
		return chromePolicyOwnership{}, false, nil
	}
	if err != nil {
		return chromePolicyOwnership{}, false, fmt.Errorf("读取 Chrome 策略所有权状态失败：%w", err)
	}
	var ownership chromePolicyOwnership
	if err := json.Unmarshal(data, &ownership); err != nil {
		return chromePolicyOwnership{}, false, fmt.Errorf("Chrome 策略所有权状态损坏：%w", err)
	}
	if ownership.Values == nil {
		ownership.Values = map[string]string{}
	}
	ownership.OwnerSID = strings.TrimSpace(ownership.OwnerSID)
	cleaned := make(map[string]string, len(ownership.Values))
	for name, value := range ownership.Values {
		if !hasChromePolicyPrefix(name) || value == "" {
			continue
		}
		cleaned[normalizeChromePolicyValueName(name)] = value
	}
	ownership.Values = cleaned
	return ownership, len(ownership.Values) > 0, nil
}

func (m *chromePolicyManager) saveOwnership(values map[string]string, ownerSID string) error {
	cleaned := make(map[string]string, len(values))
	for name, value := range values {
		if !hasChromePolicyPrefix(name) || value == "" {
			continue
		}
		cleaned[normalizeChromePolicyValueName(name)] = value
	}
	if len(cleaned) == 0 {
		if err := os.Remove(m.statePath); err != nil && !errors.Is(err, os.ErrNotExist) {
			return fmt.Errorf("移除 Chrome 策略所有权状态失败：%w", err)
		}
		return nil
	}
	ownership := chromePolicyOwnership{
		Version:  chromePolicyStateFileFormat,
		Path:     chromePolicyRegistryPath,
		OwnerSID: strings.TrimSpace(ownerSID),
		Values:   cleaned,
	}
	data, err := json.MarshalIndent(ownership, "", "  ")
	if err != nil {
		return fmt.Errorf("序列化 Chrome 策略所有权状态失败：%w", err)
	}
	if err := atomicWriteFile(m.statePath, data, 0o600); err != nil {
		return fmt.Errorf("保存 Chrome 策略所有权状态失败：%w", err)
	}
	return nil
}
