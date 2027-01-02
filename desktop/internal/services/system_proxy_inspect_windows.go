//go:build windows

package services

import (
	"encoding/json"
	"fmt"
	"os"
	"strings"

	"golang.org/x/sys/windows/registry"
)

func inspectSystemProxyPlatform() (SystemProxyInspection, error) {
	key, err := registry.OpenKey(
		registry.CURRENT_USER,
		internetSettingsPath,
		registry.QUERY_VALUE,
	)
	if err != nil {
		return SystemProxyInspection{}, fmt.Errorf("打开 Windows 系统代理设置失败：%w", err)
	}
	defer key.Close()
	return inspectSystemProxyWith(proxyMarkerPath(), key)
}

// inspectSystemProxyWith reads the marker and registry without mutating either.
// Ownership uses proxyRestorePlan, the same check restoreProxySnapshot uses.
func inspectSystemProxyWith(
	markerPath string,
	key proxyRegistryKey,
) (SystemProxyInspection, error) {
	current, err := readProxyRegistry(key)
	if err != nil {
		return SystemProxyInspection{}, fmt.Errorf("读取当前系统代理设置失败：%w", err)
	}
	result := SystemProxyInspection{
		Supported:     true,
		Enabled:       current.HasEnable && current.Enable != 0 && current.HasServer && current.Server != "",
		EndpointMatch: current.HasServer && linkpilotProxyServerPattern.MatchString(current.Server),
		MarkerState:   "none",
	}
	data, readErr := os.ReadFile(markerPath)
	switch {
	case os.IsNotExist(readErr):
	case readErr != nil:
		return SystemProxyInspection{}, fmt.Errorf("读取代理恢复点失败：%w", readErr)
	default:
		result.MarkerExists = true
		var snapshot proxySnapshot
		if err := json.Unmarshal(data, &snapshot); err != nil {
			result.MarkerState = "corrupt"
			result.Owned = result.Enabled && result.EndpointMatch
			break
		}
		state := strings.TrimSpace(snapshot.State)
		if state == "" {
			state = "legacy"
		}
		result.MarkerState = state
		_, _, matches, planErr := proxyRestorePlan(current, snapshot)
		if planErr != nil {
			result.MarkerState = "invalid"
			result.MarkerMatches = false
			break
		}
		result.MarkerMatches = matches
		result.Owned = result.Enabled && result.EndpointMatch && matches
	}
	result.Repairable = result.Owned
	return result, nil
}
