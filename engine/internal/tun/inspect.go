package tun

import "context"

// InspectResult is a read-only snapshot of LinkPilot-owned TUN state. Only
// adapters, devices, and routes selected by selectTunCleanupTargets are
// reported, so unrelated VPN adapters and Wintun devices never appear here.
type InspectResult struct {
	Supported            bool             `json:"supported"`
	Owned                bool             `json:"owned"`
	Adapters             []InspectAdapter `json:"adapters"`
	Devices              []InspectDevice  `json:"devices"`
	Routes               []InspectRoute   `json:"routes"`
	ActiveRouteCount     int              `json:"active_route_count"`
	PersistentRouteCount int              `json:"persistent_route_count"`
	HasDefaultRoute      bool             `json:"has_default_route"`
}

type InspectAdapter struct {
	Name           string `json:"name"`
	Description    string `json:"description"`
	InterfaceIndex int    `json:"interface_index"`
	PNPDeviceID    string `json:"pnp_device_id"`
	InterfaceGUID  string `json:"interface_guid"`
}

type InspectDevice struct {
	InstanceID   string `json:"instance_id"`
	FriendlyName string `json:"friendly_name"`
}

type InspectRoute struct {
	DestinationPrefix string `json:"destination_prefix"`
	AddressFamily     int    `json:"address_family"`
	InterfaceIndex    int    `json:"interface_index"`
	InterfaceAlias    string `json:"interface_alias"`
	NextHop           string `json:"next_hop"`
	PolicyStore       string `json:"policy_store"`
}

// Inspect reports stale or active LinkPilot TUN state without changing it.
func Inspect(ctx context.Context) (InspectResult, error) {
	return inspectPlatform(ctx)
}

func newInspectResult(supported bool) InspectResult {
	return InspectResult{
		Supported: supported,
		Adapters:  []InspectAdapter{},
		Devices:   []InspectDevice{},
		Routes:    []InspectRoute{},
	}
}
