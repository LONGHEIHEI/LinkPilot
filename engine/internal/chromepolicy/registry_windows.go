//go:build windows

package chromepolicy

import (
	"errors"
	"fmt"
	"strings"

	"golang.org/x/sys/windows/registry"
)

const (
	chromePolicyKeyPath        = `Software\Policies\Google\Chrome`
	chromePolicyKeyPathWOW6432 = `Software\WOW6432Node\Policies\Google\Chrome`
)

type windowsRegistry struct{}

// DefaultRegistry returns the real privileged Windows registry implementation.
// The service runs as LocalSystem, so user scope always targets HKU\<SID> and
// never HKCU (which would resolve to SYSTEM's own hive).
func DefaultRegistry() Registry {
	return windowsRegistry{}
}

func registryLocation(scope, sid string) (registry.Key, string, error) {
	switch scope {
	case ScopeUser:
		sid = strings.TrimSpace(sid)
		if !validCanonicalSID(sid) {
			return 0, "", errors.New("目标用户 SID 无效")
		}
		return registry.USERS, sid + `\` + chromePolicyKeyPath, nil
	case ScopeMachine:
		return registry.LOCAL_MACHINE, chromePolicyKeyPath, nil
	case ScopeMachineWOW6432:
		return registry.LOCAL_MACHINE, chromePolicyKeyPathWOW6432, nil
	default:
		return 0, "", fmt.Errorf("不支持的 Chrome 策略作用域：%s", scope)
	}
}

func (windowsRegistry) ListValues(scope, sid string) ([]RegistryValue, error) {
	root, path, err := registryLocation(scope, sid)
	if err != nil {
		return nil, err
	}
	key, err := registry.OpenKey(root, path, registry.QUERY_VALUE|registry.WOW64_64KEY)
	if errors.Is(err, registry.ErrNotExist) {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	defer key.Close()
	names, err := key.ReadValueNames(-1)
	if err != nil {
		if errors.Is(err, registry.ErrNotExist) {
			return nil, nil
		}
		return nil, err
	}
	values := make([]RegistryValue, 0, len(names))
	for _, name := range names {
		_, valueType, err := key.GetValue(name, nil)
		if err != nil {
			return nil, err
		}
		value := RegistryValue{Name: name}
		if valueType == registry.SZ || valueType == registry.EXPAND_SZ {
			data, _, err := key.GetStringValue(name)
			if err != nil {
				return nil, fmt.Errorf("读取 Chrome 策略 %s 失败：%w", name, err)
			}
			value.Data = data
			value.IsString = true
		}
		values = append(values, value)
	}
	return values, nil
}

func (windowsRegistry) SetString(scope, sid, name, value string) error {
	if scope != ScopeUser {
		return errors.New("拒绝写入计算机级 Chrome 策略")
	}
	root, path, err := registryLocation(scope, sid)
	if err != nil {
		return err
	}
	key, _, err := registry.CreateKey(root, path, registry.SET_VALUE|registry.QUERY_VALUE|registry.WOW64_64KEY)
	if err != nil {
		return err
	}
	defer key.Close()
	return key.SetStringValue(name, value)
}

func (windowsRegistry) DeleteValue(scope, sid, name string) error {
	if scope != ScopeUser {
		return errors.New("拒绝删除计算机级 Chrome 策略")
	}
	root, path, err := registryLocation(scope, sid)
	if err != nil {
		return err
	}
	key, err := registry.OpenKey(root, path, registry.SET_VALUE|registry.WOW64_64KEY)
	if errors.Is(err, registry.ErrNotExist) {
		return nil
	}
	if err != nil {
		return err
	}
	defer key.Close()
	if err := key.DeleteValue(name); err != nil && !errors.Is(err, registry.ErrNotExist) {
		return err
	}
	return nil
}

func (windowsRegistry) UserHiveExists(sid string) bool {
	sid = strings.TrimSpace(sid)
	if !validCanonicalSID(sid) {
		return false
	}
	key, err := registry.OpenKey(registry.USERS, sid, registry.QUERY_VALUE|registry.WOW64_64KEY)
	if err != nil {
		return false
	}
	_ = key.Close()
	return true
}
