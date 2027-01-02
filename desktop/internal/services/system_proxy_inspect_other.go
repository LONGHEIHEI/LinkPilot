//go:build !windows

package services

func inspectSystemProxyPlatform() (SystemProxyInspection, error) {
	return SystemProxyInspection{Supported: false, MarkerState: "none"}, nil
}
