//go:build windows

package tun

import (
	"context"
	"strings"
)

func inspectPlatform(ctx context.Context) (InspectResult, error) {
	runner := &tunCleanupRunner{
		runPowerShell: runWindowsPowerShell,
	}
	return inspectWithRunner(ctx, runner)
}

// inspectWithRunner reads the same inventory and applies the same strict
// ownership selection as cleanup, so inspection and cleanup cannot disagree.
func inspectWithRunner(ctx context.Context, runner *tunCleanupRunner) (InspectResult, error) {
	inventory, err := runner.readInventory(ctx)
	if err != nil {
		return InspectResult{}, err
	}
	targets := selectTunCleanupTargets(inventory)
	result := newInspectResult(true)
	result.Owned = !targets.empty()
	for _, adapter := range targets.Adapters {
		result.Adapters = append(result.Adapters, InspectAdapter{
			Name:           adapter.Name,
			Description:    adapter.Description,
			InterfaceIndex: adapter.InterfaceIndex,
			PNPDeviceID:    adapter.PNPDeviceID,
			InterfaceGUID:  adapter.InterfaceGUID,
		})
	}
	for _, device := range targets.Devices {
		result.Devices = append(result.Devices, InspectDevice{
			InstanceID:   device.InstanceID,
			FriendlyName: device.FriendlyName,
		})
	}
	for _, route := range targets.Routes {
		if route.PolicyStore == "PersistentStore" {
			result.PersistentRouteCount++
		} else {
			result.ActiveRouteCount++
		}
		prefix := strings.TrimSpace(route.DestinationPrefix)
		if prefix == "0.0.0.0/0" || prefix == "::/0" {
			result.HasDefaultRoute = true
		}
		result.Routes = append(result.Routes, InspectRoute{
			DestinationPrefix: route.DestinationPrefix,
			AddressFamily:     route.AddressFamily,
			InterfaceIndex:    route.InterfaceIndex,
			InterfaceAlias:    route.InterfaceAlias,
			NextHop:           route.NextHop,
			PolicyStore:       route.PolicyStore,
		})
	}
	return result, nil
}
