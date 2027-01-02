//go:build windows

package tun

import (
	"context"
	"errors"
	"strings"
	"testing"
)

func TestInspectWithRunnerReportsOwnedSingTunState(t *testing.T) {
	runner := &tunCleanupRunner{
		runPowerShell: func(
			_ context.Context,
			script string,
			_ []byte,
		) (powerShellResult, error) {
			if script != cleanupInventoryPowerShell {
				t.Fatal("inspect must only run the read-only inventory script")
			}
			return powerShellResult{Stdout: singTunInventoryJSON}, nil
		},
	}
	result, err := inspectWithRunner(context.Background(), runner)
	if err != nil {
		t.Fatalf("inspect: %v", err)
	}
	if !result.Supported || !result.Owned {
		t.Fatalf("ownership flags = supported:%v owned:%v", result.Supported, result.Owned)
	}
	if len(result.Adapters) != 1 || result.Adapters[0].InterfaceIndex != 30 ||
		result.Adapters[0].PNPDeviceID != `SWD\Wintun\{19C986A0-7E72-14B0-A8E1-1FCCC7EAD2C1}` {
		t.Fatalf("owned adapters = %#v", result.Adapters)
	}
	if len(result.Devices) != 1 ||
		result.Devices[0].InstanceID != `SWD\Wintun\{19C986A0-7E72-14B0-A8E1-1FCCC7EAD2C1}` {
		t.Fatalf("owned devices = %#v", result.Devices)
	}
	if result.ActiveRouteCount != 4 || result.PersistentRouteCount != 2 ||
		len(result.Routes) != 6 {
		t.Fatalf(
			"routes active=%d persistent=%d total=%d",
			result.ActiveRouteCount,
			result.PersistentRouteCount,
			len(result.Routes),
		)
	}
	if !result.HasDefaultRoute {
		t.Fatal("default route flag is false")
	}
	for _, route := range result.Routes {
		if route.InterfaceIndex == 9 || route.InterfaceAlias == "Ethernet" {
			t.Fatalf("foreign route leaked into inspection: %#v", route)
		}
	}
}

func TestInspectWithRunnerReportsCleanState(t *testing.T) {
	runner := &tunCleanupRunner{
		runPowerShell: func(context.Context, string, []byte) (powerShellResult, error) {
			return powerShellResult{Stdout: emptyTunInventoryJSON}, nil
		},
	}
	result, err := inspectWithRunner(context.Background(), runner)
	if err != nil {
		t.Fatalf("inspect: %v", err)
	}
	if !result.Supported || result.Owned || len(result.Adapters) != 0 ||
		len(result.Devices) != 0 || len(result.Routes) != 0 ||
		result.ActiveRouteCount != 0 || result.PersistentRouteCount != 0 ||
		result.HasDefaultRoute {
		t.Fatalf("clean inspection = %#v", result)
	}
}

func TestInspectWithRunnerNeverReportsForeignState(t *testing.T) {
	runner := &tunCleanupRunner{
		runPowerShell: func(context.Context, string, []byte) (powerShellResult, error) {
			return powerShellResult{Stdout: foreignTunInventoryJSON}, nil
		},
	}
	result, err := inspectWithRunner(context.Background(), runner)
	if err != nil {
		t.Fatalf("inspect: %v", err)
	}
	if result.Owned || len(result.Adapters) != 0 || len(result.Devices) != 0 ||
		len(result.Routes) != 0 {
		t.Fatalf("foreign state was reported as owned: %#v", result)
	}
}

func TestInspectWithRunnerReportsRegistryAssociatedStaleRoutes(t *testing.T) {
	runner := &tunCleanupRunner{
		runPowerShell: func(context.Context, string, []byte) (powerShellResult, error) {
			return powerShellResult{Stdout: registryAssociatedInventoryJSON}, nil
		},
	}
	result, err := inspectWithRunner(context.Background(), runner)
	if err != nil {
		t.Fatalf("inspect: %v", err)
	}
	if !result.Owned || len(result.Devices) != 1 ||
		len(result.Routes) != 1 ||
		result.Routes[0].DestinationPrefix != "198.18.0.0/15" ||
		result.Routes[0].PolicyStore != "ActiveStore" ||
		result.ActiveRouteCount != 1 || result.PersistentRouteCount != 0 {
		t.Fatalf("registry-associated inspection = %#v", result)
	}
}

func TestInspectWithRunnerAcceptsSingleObjectInventory(t *testing.T) {
	runner := &tunCleanupRunner{
		runPowerShell: func(context.Context, string, []byte) (powerShellResult, error) {
			return powerShellResult{Stdout: legacyTunInventoryJSON}, nil
		},
	}
	result, err := inspectWithRunner(context.Background(), runner)
	if err != nil {
		t.Fatalf("inspect: %v", err)
	}
	if !result.Owned || len(result.Adapters) != 1 ||
		result.Adapters[0].InterfaceIndex != 31 || !result.HasDefaultRoute {
		t.Fatalf("legacy inspection = %#v", result)
	}
}

func TestInspectWithRunnerSurfacesInventoryFailure(t *testing.T) {
	runner := &tunCleanupRunner{
		runPowerShell: func(context.Context, string, []byte) (powerShellResult, error) {
			return powerShellResult{Stderr: "synthetic inventory failure"}, errors.New("exit status 1")
		},
	}
	_, err := inspectWithRunner(context.Background(), runner)
	if err == nil || !strings.Contains(err.Error(), "synthetic inventory failure") {
		t.Fatalf("inventory failure = %v", err)
	}
}
