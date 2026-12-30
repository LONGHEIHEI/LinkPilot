package services

import (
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

// chromePolicyRegistryValue is one registry value below the Chrome policy key.
// IsString is false for non-REG_SZ values so cleanup never coerces them.
type chromePolicyRegistryValue struct {
	Name     string
	Data     string
	IsString bool
}

// chromePolicyRegistry abstracts the Chrome policy registry keys so unit tests
// never touch the real registry. LinkPilot only reads and deletes legacy
// policy values it recorded as its own; there is no write operation.
type chromePolicyRegistry interface {
	ListValues(root, path string) ([]chromePolicyRegistryValue, error)
	DeleteValue(root, path, name string) error
	UserHiveExists(sid string) bool
}

type chromePolicyOwnership struct {
	Version  int               `json:"version"`
	Path     string            `json:"path"`
	OwnerSID string            `json:"owner_sid,omitempty"`
	Values   map[string]string `json:"values"`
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

// Cleanup deletes only legacy LinkPilot-owned Chrome policy values recorded in
// the ownership state and verifies they are gone. Without an ownership record
// no registry access occurs. Pre-existing or user-modified values are left
// untouched, and failures retain ownership state for a later retry.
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
