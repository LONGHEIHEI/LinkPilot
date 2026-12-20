//go:build windows

package setup

import (
	"fmt"
	"strings"
)

// Installer layouts share the same durable transaction and Core payload, but
// the desktop entrypoints differ. Wails installs linkpilot.exe; the CPUI shell
// installs linkpilot-ui.exe beside its headless linkpilot-backend.exe.
const (
	LayoutWails = "wails"
	LayoutCPUI  = "cpui"
)

func normalizeLayout(value string) (string, error) {
	switch strings.ToLower(strings.TrimSpace(value)) {
	case "", LayoutWails:
		return LayoutWails, nil
	case LayoutCPUI:
		return LayoutCPUI, nil
	default:
		return "", fmt.Errorf("invalid installer layout: %s", value)
	}
}

func (p windowsPlatform) installLayout() string {
	layout, err := normalizeLayout(p.layout)
	if err != nil {
		return LayoutWails
	}
	return layout
}
