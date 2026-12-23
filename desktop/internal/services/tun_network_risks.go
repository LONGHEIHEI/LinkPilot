package services

import (
	"fmt"
	"regexp"
	"strings"
)

// inspectedNetworkAdapter is one active adapter reported by the read-only
// Windows preflight. Classification stays in Go so all callers and tests use
// one rule set instead of a second PowerShell regex.
type inspectedNetworkAdapter struct {
	Name        string `json:"name"`
	Description string `json:"description"`
}

var foreignAdapterPattern = regexp.MustCompile(`(?i)(tun|tap|wintun|wireguard|tailscale|vpn|virtual|vgate)`)

const icsServiceRisk = "Internet Connection Sharing service is running"

// benignSystemVirtualAdapterDescriptions lists adapters shipped with Windows
// that contain broad virtual/tunnel words but do not indicate a competing
// VPN, proxy or accelerator. Match the driver description rather than the
// user-renamable connection name so a renamed third-party adapter is still
// reported.
var benignSystemVirtualAdapterDescriptions = []string{
	"hyper-v virtual ethernet", // Virtual Ethernet Adapter and Container Adapter (#2, WSL, Default Switch)
	"microsoft wi-fi direct virtual adapter",
	"microsoft hosted network virtual adapter",
	"microsoft virtual wifi miniport adapter",
	// Windows automatic IPv6 transition interfaces are not VPN evidence; the
	// route preflight applies the same distinction for interface type 131.
	"teredo tunneling pseudo-interface",
	"microsoft teredo tunneling adapter",
	"microsoft isatap adapter",
	"microsoft 6to4 adapter",
}

// benignSystemVirtualAdapterNames covers Windows transition pseudo-interfaces
// whose Get-NetAdapter InterfaceDescription is empty. Only consulted when the
// description is absent so a renamed third-party adapter still gets reported.
var benignSystemVirtualAdapterNames = map[string]struct{}{
	"teredo tunneling pseudo-interface": {},
	"6to4 adapter":                      {},
	"isatap":                            {},
}

func isBenignSystemVirtualAdapter(name, description string) bool {
	value := strings.ToLower(strings.TrimSpace(description))
	if value == "" {
		_, ok := benignSystemVirtualAdapterNames[strings.ToLower(strings.TrimSpace(name))]
		return ok
	}
	for _, marker := range benignSystemVirtualAdapterDescriptions {
		if strings.Contains(value, marker) {
			return true
		}
	}
	return false
}

func isHyperVVirtualEthernetAdapter(description string) bool {
	return strings.Contains(
		strings.ToLower(strings.TrimSpace(description)),
		"hyper-v virtual ethernet",
	)
}

// activeForeignAdapterRisks reports active third-party TUN/TAP/VPN/virtual
// adapters while excluding known Windows system virtual adapters. It also
// reports whether an active Hyper-V virtual Ethernet adapter was observed,
// because the Hyper-V Default Switch relies on the ICS service.
func activeForeignAdapterRisks(adapters []inspectedNetworkAdapter) (risks []string, hyperVActive bool) {
	for _, adapter := range adapters {
		name := strings.TrimSpace(adapter.Name)
		description := strings.TrimSpace(adapter.Description)
		if name == "" && description == "" {
			continue
		}
		if strings.EqualFold(name, "LinkPilot-Tun") {
			continue
		}
		if isBenignSystemVirtualAdapter(name, description) {
			if isHyperVVirtualEthernetAdapter(description) {
				hyperVActive = true
			}
			continue
		}
		if foreignAdapterPattern.MatchString(name) || foreignAdapterPattern.MatchString(description) {
			risks = append(risks, fmt.Sprintf(
				"active foreign virtual adapter: %s [%s]", name, description,
			))
		}
	}
	return risks, hyperVActive
}

func preflightNetworkRisks(
	adapters []inspectedNetworkAdapter,
	serviceRisks []string,
	icsRunning bool,
) []string {
	adapterRisks, hyperVActive := activeForeignAdapterRisks(adapters)
	risks := make([]string, 0, len(adapterRisks)+len(serviceRisks)+1)
	risks = append(risks, adapterRisks...)
	risks = append(risks, serviceRisks...)
	if icsRunning && !hyperVActive {
		// Hyper-V Default Switch normally starts SharedAccess, so a running ICS
		// service alongside an active Hyper-V adapter is not actionable noise.
		// Without Hyper-V, keep the check for ordinary sharing setups.
		risks = append(risks, icsServiceRisk)
	}
	return risks
}
