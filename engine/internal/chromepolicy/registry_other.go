//go:build !windows

package chromepolicy

import "errors"

type unsupportedRegistry struct{}

// DefaultRegistry keeps non-Windows builds portable; legacy Chrome policy
// cleanup is only implemented by the Windows Core Service.
func DefaultRegistry() Registry {
	return unsupportedRegistry{}
}

var errUnsupportedPlatform = errors.New("Chrome 策略管理仅支持 Windows")

func (unsupportedRegistry) ListValues(string, string) ([]RegistryValue, error) {
	return nil, errUnsupportedPlatform
}

func (unsupportedRegistry) DeleteValue(string, string, string) error {
	return errUnsupportedPlatform
}

func (unsupportedRegistry) UserHiveExists(string) bool {
	return false
}
