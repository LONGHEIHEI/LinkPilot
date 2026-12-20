// Package headless wires the existing HypoMux desktop business services without
// Wails or a WebView. The Rust CPUI front end talks to a Server over stdio.
package headless

import (
	"fmt"

	"github.com/Hypostasis-Cat/HypoMux/desktop/internal/platform"
	"github.com/Hypostasis-Cat/HypoMux/desktop/internal/services"
)

// Services is the subset of HypoMux desktop services exposed by the Phase 0
// headless backend. Every field points at the real desktop/internal/services
// implementation; no business logic is duplicated here.
type Services struct {
	Settings       *services.SettingsService
	Adapters       *services.AdapterService
	BlockedDomains *services.BlockedDomainService
	Engine         *services.EngineService
	Routing        *services.RoutingRuleService
	Appearance     *services.AppearanceService
}

// NewServices constructs the same service graph the Wails entry point builds,
// using a headless DesktopHost for the few host-dependent operations.
func NewServices() *Services {
	settings := services.NewSettingsService()
	adapters := services.NewAdapterService(settings)
	blockedDomains := services.NewBlockedDomainService(settings)
	engine := services.NewEngineServiceWithDomainsAndHostPrivilege(
		settings,
		adapters,
		blockedDomains,
		services.HostPrivilegeCompatibility{},
	)
	routing := services.NewRoutingRuleService(settings, adapters, noopDesktopHost{})
	return &Services{
		Settings:       settings,
		Adapters:       adapters,
		BlockedDomains: blockedDomains,
		Engine:         engine,
		Routing:        routing,
		Appearance:     services.NewAppearanceService(),
	}
}

// Shutdown releases engine resources the same way the Wails entry point does.
func (s *Services) Shutdown() {
	if s == nil {
		return
	}
	if s.Engine != nil {
		s.Engine.Shutdown()
	}
}

// noopDesktopHost satisfies platform.DesktopHost for the headless process.
// Window and file dialog operations belong to the Rust UI host; the only
// methods RoutingRuleService calls are the JSON file dialogs in Import/Export,
// which Phase 0 does not expose.
type noopDesktopHost struct{}

func (noopDesktopHost) Minimise()       {}
func (noopDesktopHost) ToggleMaximise() {}
func (noopDesktopHost) HideToTray()     {}
func (noopDesktopHost) Show()           {}
func (noopDesktopHost) Quit()           {}

func (noopDesktopHost) SetWindowMaterial(string) platform.NativeAppearanceResult {
	return platform.NativeAppearanceResult{Fallback: true, Reason: "headless backend has no window"}
}

func (noopDesktopHost) SetWindowTheme(string) platform.NativeAppearanceResult {
	return platform.NativeAppearanceResult{Fallback: true, Reason: "headless backend has no window"}
}

func (noopDesktopHost) SetWindowAccent(string) platform.NativeAppearanceResult {
	return platform.NativeAppearanceResult{Fallback: true, Reason: "headless backend has no window"}
}

func (noopDesktopHost) OpenJSONFile(string) (string, error) {
	return "", fmt.Errorf("headless backend: open file dialog must be requested from the UI host")
}

func (noopDesktopHost) SaveJSONFile(string, string) (string, error) {
	return "", fmt.Errorf("headless backend: save file dialog must be requested from the UI host")
}

func (noopDesktopHost) SaveTextFile(string, string) (string, error) {
	return "", fmt.Errorf("headless backend: save file dialog must be requested from the UI host")
}

func (noopDesktopHost) OpenDirectory(string) error {
	return fmt.Errorf("headless backend: open directory must be requested from the UI host")
}

var _ platform.DesktopHost = noopDesktopHost{}
