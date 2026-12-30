//go:build windows

package services

import (
	"errors"
	"fmt"
	"strings"

	"golang.org/x/sys/windows"
	"golang.org/x/sys/windows/registry"
)

type windowsChromePolicyRegistry struct{}

func defaultChromePolicyRegistry() chromePolicyRegistry {
	return windowsChromePolicyRegistry{}
}

func currentProcessUserSID() (string, error) {
	token := windows.GetCurrentProcessToken()
	user, err := token.GetTokenUser()
	if err != nil {
		return "", err
	}
	if user == nil || user.User.Sid == nil {
		return "", errors.New("无法读取当前用户令牌")
	}
	return user.User.Sid.String(), nil
}

func chromePolicyRootKey(root string) (registry.Key, error) {
	switch root {
	case chromePolicyRootHKCU:
		return registry.CURRENT_USER, nil
	case chromePolicyRootHKLM:
		return registry.LOCAL_MACHINE, nil
	case chromePolicyRootHKU:
		return registry.USERS, nil
	default:
		return 0, fmt.Errorf("不支持的 Chrome 策略注册表根：%s", root)
	}
}

func (windowsChromePolicyRegistry) ListValues(root, path string) ([]chromePolicyRegistryValue, error) {
	rootKey, err := chromePolicyRootKey(root)
	if err != nil {
		return nil, err
	}
	key, err := registry.OpenKey(rootKey, path, registry.QUERY_VALUE|registry.WOW64_64KEY)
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
	values := make([]chromePolicyRegistryValue, 0, len(names))
	for _, name := range names {
		_, valueType, err := key.GetValue(name, nil)
		if err != nil {
			return nil, err
		}
		value := chromePolicyRegistryValue{Name: name}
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

func (windowsChromePolicyRegistry) SetString(root, path, name, value string) error {
	if root == chromePolicyRootHKLM {
		return errors.New("拒绝写入计算机级 Chrome 策略")
	}
	rootKey, err := chromePolicyRootKey(root)
	if err != nil {
		return err
	}
	key, _, err := registry.CreateKey(rootKey, path, registry.SET_VALUE|registry.QUERY_VALUE|registry.WOW64_64KEY)
	if err != nil {
		return err
	}
	defer key.Close()
	return key.SetStringValue(name, value)
}

func (windowsChromePolicyRegistry) DeleteValue(root, path, name string) error {
	if root == chromePolicyRootHKLM {
		return errors.New("拒绝删除计算机级 Chrome 策略")
	}
	rootKey, err := chromePolicyRootKey(root)
	if err != nil {
		return err
	}
	key, err := registry.OpenKey(rootKey, path, registry.SET_VALUE|registry.WOW64_64KEY)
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

func (windowsChromePolicyRegistry) UserHiveExists(sid string) bool {
	sid = strings.TrimSpace(sid)
	if sid == "" || strings.ContainsAny(sid, `\/`) {
		return false
	}
	key, err := registry.OpenKey(registry.USERS, sid, registry.QUERY_VALUE|registry.WOW64_64KEY)
	if err != nil {
		return false
	}
	_ = key.Close()
	return true
}
