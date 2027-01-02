package services

// SystemProxyInspection is a read-only snapshot of Windows system proxy state.
// It never exposes the raw proxy server value so callers cannot leak unrelated
// user proxy endpoints into diagnostics or logs.
type SystemProxyInspection struct {
	Supported     bool   `json:"supported"`
	Enabled       bool   `json:"enabled"`
	EndpointMatch bool   `json:"endpoint_match"`
	MarkerExists  bool   `json:"marker_exists"`
	MarkerState   string `json:"marker_state"`
	MarkerMatches bool   `json:"marker_matches"`
	Owned         bool   `json:"owned"`
	Repairable    bool   `json:"repairable"`
}

func inspectSystemProxy() (SystemProxyInspection, error) {
	return inspectSystemProxyPlatform()
}
