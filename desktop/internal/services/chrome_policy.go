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
	chromePolicyRegistryPath = `Software\Policies\Google\Chrome`

	chromePolicyModeValue       = "DnsOverHttpsMode"
	chromePolicyTemplatesValue  = "DnsOverHttpsTemplates"
	chromePolicyCACertValue     = "CACertificatesWithConstraints"
	chromePolicyStateFile       = "local_doh_chrome_policy.json"
	chromePolicyStateFileFormat = 1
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

// chromePolicyRegistry abstracts HKCU\Software\Policies\Google\Chrome so unit
// tests never write to the real registry.
type chromePolicyRegistry interface {
	ListValues(path string) ([]chromePolicyRegistryValue, error)
	SetString(path, name, value string) error
	DeleteValue(path, name string) error
}

type chromePolicyOwnership struct {
	Version int               `json:"version"`
	Path    string            `json:"path"`
	Values  map[string]string `json:"values"`
}

type chromePolicyConflictError struct {
	Name string
}

func (e *chromePolicyConflictError) Error() string {
	return fmt.Sprintf("检测到已存在的 Chrome 策略 %s，LinkPilot 不会覆盖它；请先在组策略或注册表中移除 DnsOverHttps* 与 CACertificates* 项后重试", e.Name)
}

type chromePolicyManager struct {
	mu        sync.Mutex
	registry  chromePolicyRegistry
	statePath string
}

func newChromePolicyManager(baseDir string, registry chromePolicyRegistry) *chromePolicyManager {
	if registry == nil {
		registry = defaultChromePolicyRegistry()
	}
	return &chromePolicyManager{
		registry:  registry,
		statePath: joinSettingsPath(baseDir, chromePolicyStateFile),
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
	return strings.HasPrefix(name, "DnsOverHttps") || strings.HasPrefix(name, "CACertificates")
}

func (m *chromePolicyManager) Apply(caDER []byte, port int) error {
	desired, err := generateChromePolicyValues(caDER, port)
	if err != nil {
		return err
	}
	m.mu.Lock()
	defer m.mu.Unlock()
	ownership, _, err := m.loadOwnership()
	if err != nil {
		return err
	}
	existing, err := m.registry.ListValues(chromePolicyRegistryPath)
	if err != nil {
		return fmt.Errorf("读取 Chrome 策略失败：%w", err)
	}
	existingByName := make(map[string]chromePolicyRegistryValue, len(existing))
	for _, value := range existing {
		existingByName[value.Name] = value
	}
	for _, value := range existing {
		if !hasChromePolicyPrefix(value.Name) {
			continue
		}
		ownedMatch := ownership.Values[value.Name] != "" && ownership.Values[value.Name] == value.Data && value.IsString
		desiredValue, desiredOK := desired[value.Name]
		desiredMatch := desiredOK && value.IsString && value.Data == desiredValue
		if ownedMatch || desiredMatch {
			continue
		}
		return &chromePolicyConflictError{Name: value.Name}
	}
	type priorValue struct {
		existed  bool
		isString bool
		data     string
	}
	previous := make(map[string]priorValue, len(chromePolicyOwnedOrder))
	written := make([]string, 0, len(chromePolicyOwnedOrder))
	rollback := func() {
		for i := len(written) - 1; i >= 0; i-- {
			name := written[i]
			prior := previous[name]
			if prior.existed && prior.isString {
				_ = m.registry.SetString(chromePolicyRegistryPath, name, prior.data)
			} else {
				_ = m.registry.DeleteValue(chromePolicyRegistryPath, name)
			}
		}
	}
	for _, name := range chromePolicyOwnedOrder {
		if prior, exists := existingByName[name]; exists {
			previous[name] = priorValue{existed: true, isString: prior.IsString, data: prior.Data}
			if prior.IsString && prior.Data == desired[name] {
				continue
			}
		} else {
			previous[name] = priorValue{}
		}
		if err := m.registry.SetString(chromePolicyRegistryPath, name, desired[name]); err != nil {
			rollback()
			return fmt.Errorf("写入 Chrome 策略 %s 失败：%w", name, err)
		}
		written = append(written, name)
	}
	if err := m.saveOwnership(desired); err != nil {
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
		return nil
	}
	existing, err := m.registry.ListValues(chromePolicyRegistryPath)
	if err != nil {
		return fmt.Errorf("读取 Chrome 策略失败：%w", err)
	}
	existingByName := make(map[string]chromePolicyRegistryValue, len(existing))
	for _, value := range existing {
		existingByName[value.Name] = value
	}
	remaining := map[string]string{}
	var cleanupErrors []error
	for name, ownedValue := range ownership.Values {
		value, present := existingByName[name]
		if !present {
			continue
		}
		if !value.IsString || value.Data != ownedValue {
			// The value was modified outside LinkPilot; it is no longer ours.
			continue
		}
		if err := m.registry.DeleteValue(chromePolicyRegistryPath, name); err != nil {
			remaining[name] = ownedValue
			cleanupErrors = append(cleanupErrors, fmt.Errorf("清理 Chrome 策略 %s 失败：%w", name, err))
		}
	}
	if err := m.saveOwnership(remaining); err != nil {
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
	cleaned := make(map[string]string, len(ownership.Values))
	for name, value := range ownership.Values {
		if !hasChromePolicyPrefix(name) || value == "" {
			continue
		}
		cleaned[name] = value
	}
	ownership.Values = cleaned
	return ownership, len(ownership.Values) > 0, nil
}

func (m *chromePolicyManager) saveOwnership(values map[string]string) error {
	if len(values) == 0 {
		if err := os.Remove(m.statePath); err != nil && !errors.Is(err, os.ErrNotExist) {
			return fmt.Errorf("移除 Chrome 策略所有权状态失败：%w", err)
		}
		return nil
	}
	ownership := chromePolicyOwnership{
		Version: chromePolicyStateFileFormat,
		Path:    chromePolicyRegistryPath,
		Values:  values,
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

// CleanupLocalDoHInstallation removes only LinkPilot-owned Chrome policy
// values and the generated local DoH certificate files. It is invoked by the
// uninstaller helper and never touches the Windows certificate stores.
func CleanupLocalDoHInstallation() error {
	base := settingsDirectory()
	policy := newChromePolicyManager(base, nil)
	cleanupErr := policy.Cleanup()
	certs := newLocalDoHCertManager(base)
	certErr := certs.RemoveAll()
	return errors.Join(cleanupErr, certErr)
}
