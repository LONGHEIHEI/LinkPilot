//go:build windows

package services

import (
	"errors"
	"fmt"

	"golang.org/x/sys/windows/registry"
)

type windowsChromePolicyRegistry struct{}

func defaultChromePolicyRegistry() chromePolicyRegistry {
	return windowsChromePolicyRegistry{}
}

func (windowsChromePolicyRegistry) ListValues(path string) ([]chromePolicyRegistryValue, error) {
	key, err := registry.OpenKey(registry.CURRENT_USER, path, registry.QUERY_VALUE|registry.WOW64_64KEY)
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

func (windowsChromePolicyRegistry) SetString(path, name, value string) error {
	key, _, err := registry.CreateKey(registry.CURRENT_USER, path, registry.SET_VALUE|registry.QUERY_VALUE|registry.WOW64_64KEY)
	if err != nil {
		return err
	}
	defer key.Close()
	return key.SetStringValue(name, value)
}

func (windowsChromePolicyRegistry) DeleteValue(path, name string) error {
	key, err := registry.OpenKey(registry.CURRENT_USER, path, registry.SET_VALUE|registry.WOW64_64KEY)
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
