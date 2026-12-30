//go:build !windows

package services

import "errors"

type unsupportedChromePolicyRegistry struct{}

func defaultChromePolicyRegistry() chromePolicyRegistry {
	return unsupportedChromePolicyRegistry{}
}

func currentProcessUserSID() (string, error) {
	return "", errors.New("Chrome 策略仅支持 Windows")
}

func (unsupportedChromePolicyRegistry) ListValues(string, string) ([]chromePolicyRegistryValue, error) {
	return nil, errors.New("Chrome 策略仅支持 Windows")
}

func (unsupportedChromePolicyRegistry) SetString(string, string, string, string) error {
	return errors.New("Chrome 策略仅支持 Windows")
}

func (unsupportedChromePolicyRegistry) DeleteValue(string, string, string) error {
	return errors.New("Chrome 策略仅支持 Windows")
}

func (unsupportedChromePolicyRegistry) UserHiveExists(string) bool {
	return false
}
