// Package headless wires the existing LinkPilot desktop business services without
// Wails or a WebView. The Rust CPUI front end talks to a Server over stdio.
package headless

import (
	"fmt"
	"sync"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/platform"
	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/services"
)

// Services is the full LinkPilot desktop service graph exposed by the headless
// backend. Every field points at the real desktop/internal/services
// implementation; no business logic is duplicated here.
type Services struct {
	Settings       *services.SettingsService
	Adapters       *services.AdapterService
	SupportLogs    *services.SupportLogStore
	Tun            *services.TunService
	BlockedDomains *services.BlockedDomainService
	Engine         *services.EngineService
	Diagnostics    *services.DiagnosticsService
	Network        *services.NetworkCheckService
	Routing        *services.RoutingRuleService
	RuleSets       *services.RuleSetService
	Plugins        *services.PluginService
	MTU            *services.MTUService
	Appearance     *services.AppearanceService
	Updater        *services.UpdaterService
	AI             *services.AIService
	Host           platform.DesktopHost

	quitMu sync.RWMutex
	quit   func()
}

// NewServices constructs the same service graph the Wails entry point builds,
// using a headless DesktopHost for the few host-dependent operations.
func NewServices() *Services {
	return NewServicesWithEdition(services.EditionWails)
}

// NewServicesWithEdition constructs the service graph for the requested
// edition. Wails remains the default; CPUI passes EditionCPUI so its updater
// checks and downloads only CPUI assets.
func NewServicesWithEdition(edition services.Edition) *Services {
	settings := services.NewSettingsService()
	adapters := services.NewAdapterService(settings)
	supportLogs := services.NewSupportLogStore()
	tun := services.NewTunService(settings, adapters)
	blockedDomains := services.NewBlockedDomainService(settings)
	engine := services.NewEngineServiceWithDomainsAndHostPrivilege(
		settings,
		adapters,
		blockedDomains,
		services.HostPrivilegeCompatibility{},
		supportLogs,
	)
	host := headlessDesktopHost{}
	diagnostics := services.NewDiagnosticsService(
		settings, adapters, host, supportLogs,
	)
	routing := services.NewRoutingRuleService(settings, adapters, host)
	ruleSets := services.NewRuleSetService(settings, adapters)
	pluginService := services.NewPluginService(settings, routing)
	mtu := services.NewMTUService(engine, settings)
	appearance := services.NewAppearanceService()

	result := &Services{
		Settings:       settings,
		Adapters:       adapters,
		SupportLogs:    supportLogs,
		Tun:            tun,
		BlockedDomains: blockedDomains,
		Engine:         engine,
		Diagnostics:    diagnostics,
		Network:        services.NewNetworkCheckService(engine, settings),
		Routing:        routing,
		RuleSets:       ruleSets,
		Plugins:        pluginService,
		MTU:            mtu,
		Appearance:     appearance,
		Host:           host,
	}
	result.Updater = services.NewUpdaterServiceWithSettingsForEdition(settings, edition, func() {
		result.requestQuit()
	})
	// Resolve an interrupted update before serving any UI or IPC request so a
	// pending journal can never trigger repeated restart loops or leave the
	// pre-update config backup unrestored.
	_, _ = result.Updater.RecoverPendingUpdate()
	result.AI = services.NewAIService(settings, adapters, engine, routing, diagnostics, tun, supportLogs)
	return result
}

// SetQuit installs the callback used by updater.launchInstaller and host.quit
// to leave the process through the server's normal shutdown path.
func (s *Services) SetQuit(quit func()) {
	if s == nil {
		return
	}
	s.quitMu.Lock()
	s.quit = quit
	s.quitMu.Unlock()
}

func (s *Services) requestQuit() {
	if s == nil {
		return
	}
	s.quitMu.RLock()
	quit := s.quit
	s.quitMu.RUnlock()
	if quit != nil {
		quit()
	}
}

// Shutdown releases engine, diagnostics and AI resources the same way the
// Wails entry point does.
func (s *Services) Shutdown() {
	if s == nil {
		return
	}
	if s.Plugins != nil {
		s.Plugins.Close()
	}
	if s.AI != nil {
		s.AI.Shutdown()
	}
	if s.Diagnostics != nil {
		s.Diagnostics.Shutdown()
	}
	if s.Engine != nil {
		s.Engine.Shutdown()
	}
}

// headlessDesktopHost satisfies platform.DesktopHost for the headless process.
// Window and file dialog operations belong to the Rust UI host; the background
// services may only open an already validated directory or external URL.
type headlessDesktopHost struct{}

func (headlessDesktopHost) Minimise()       {}
func (headlessDesktopHost) ToggleMaximise() {}
func (headlessDesktopHost) HideToTray()     {}
func (headlessDesktopHost) Show()           {}
func (headlessDesktopHost) Quit()           {}

func (headlessDesktopHost) SetWindowMaterial(string) platform.NativeAppearanceResult {
	return platform.NativeAppearanceResult{Fallback: true, Reason: "headless backend has no window"}
}

func (headlessDesktopHost) SetWindowTheme(string) platform.NativeAppearanceResult {
	return platform.NativeAppearanceResult{Fallback: true, Reason: "headless backend has no window"}
}

func (headlessDesktopHost) SetWindowAccent(string) platform.NativeAppearanceResult {
	return platform.NativeAppearanceResult{Fallback: true, Reason: "headless backend has no window"}
}

func (headlessDesktopHost) OpenJSONFile(string) (string, error) {
	return "", fmt.Errorf("headless backend: open file dialog must be requested from the UI host")
}

func (headlessDesktopHost) SaveJSONFile(string, string) (string, error) {
	return "", fmt.Errorf("headless backend: save file dialog must be requested from the UI host")
}

func (headlessDesktopHost) SaveTextFile(string, string) (string, error) {
	return "", fmt.Errorf("headless backend: save file dialog must be requested from the UI host")
}

func (headlessDesktopHost) OpenDirectory(path string) error {
	return openLocalDirectory(path)
}

var _ platform.DesktopHost = headlessDesktopHost{}
