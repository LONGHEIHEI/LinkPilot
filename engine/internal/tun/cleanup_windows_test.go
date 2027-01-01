//go:build windows

package tun

import (
	"context"
	"encoding/base64"
	"encoding/json"
	"errors"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

const emptyTunInventoryJSON = `{
  "adapters": [],
  "devices": [],
  "routes": [],
  "persistent_routes": [],
  "connections": []
}`

const singTunInventoryJSON = `{
  "adapters": [
    {
      "name": "LinkPilot-Tun",
      "description": "sing-tun Tunnel",
      "interface_index": 30,
      "pnp_device_id": "SWD\\Wintun\\{19C986A0-7E72-14B0-A8E1-1FCCC7EAD2C1}",
      "interface_guid": "{19C986A0-7E72-14B0-A8E1-1FCCC7EAD2C1}",
      "status": "Up"
    },
    {
      "name": "Ethernet",
      "description": "Realtek PCIe GbE Family Controller",
      "interface_index": 9,
      "pnp_device_id": "PCI\\VEN_10EC&DEV_8168",
      "interface_guid": "{AAAAAAAA-1111-2222-3333-444444444444}",
      "status": "Up"
    }
  ],
  "devices": [
    {
      "instance_id": "SWD\\Wintun\\{19C986A0-7E72-14B0-A8E1-1FCCC7EAD2C1}",
      "friendly_name": "sing-tun Tunnel",
      "status": "OK",
      "present": true
    },
    {
      "instance_id": "SWD\\Wintun\\{OTHER-APP-WINTUN}",
      "friendly_name": "sing-tun Tunnel",
      "status": "OK",
      "present": true
    },
    {
      "instance_id": "SWD\\MSRRAS\\MS_NDISWANIP",
      "friendly_name": "LinkPilot-Tun",
      "status": "OK",
      "present": true
    }
  ],
  "routes": [
    {
      "destination_prefix": "0.0.0.0/0",
      "address_family": 2,
      "interface_index": 30,
      "interface_alias": "LinkPilot-Tun",
      "next_hop": "0.0.0.0",
      "route_metric": 256,
      "policy_store": "ActiveStore"
    },
    {
      "destination_prefix": "10.0.0.0/8",
      "address_family": 2,
      "interface_index": 30,
      "interface_alias": "LinkPilot-Tun",
      "next_hop": "172.19.0.2",
      "route_metric": 0,
      "policy_store": "ActiveStore"
    },
    {
      "destination_prefix": "::/0",
      "address_family": 23,
      "interface_index": 30,
      "interface_alias": "LinkPilot-Tun",
      "next_hop": "::",
      "route_metric": 256,
      "policy_store": "ActiveStore"
    },
    {
      "destination_prefix": "fd00::/8",
      "address_family": 23,
      "interface_index": 30,
      "interface_alias": "LinkPilot-Tun",
      "next_hop": "fdfe:dcba:9876::2",
      "route_metric": 0,
      "policy_store": "ActiveStore"
    },
    {
      "destination_prefix": "0.0.0.0/0",
      "address_family": 2,
      "interface_index": 9,
      "interface_alias": "Ethernet",
      "next_hop": "0.0.0.0",
      "route_metric": 55,
      "policy_store": "ActiveStore"
    }
  ],
  "persistent_routes": [
    {
      "destination_prefix": "198.51.100.0/24",
      "address_family": 2,
      "interface_index": 30,
      "interface_alias": "LinkPilot-Tun",
      "next_hop": "172.19.0.2",
      "route_metric": 0,
      "policy_store": "PersistentStore"
    },
    {
      "destination_prefix": "203.0.113.0/24",
      "address_family": 2,
      "interface_index": 30,
      "interface_alias": "LinkPilot-Tun",
      "next_hop": "172.19.0.2",
      "route_metric": 0,
      "policy_store": "PersistentStore"
    }
  ],
  "connections": [
    {
      "key": "{19C986A0-7E72-14B0-A8E1-1FCCC7EAD2C1}",
      "name": "LinkPilot-Tun",
      "pnp_instance_id": "SWD\\Wintun\\{19C986A0-7E72-14B0-A8E1-1FCCC7EAD2C1}"
    }
  ]
}`

const legacyTunInventoryJSON = `{
  "adapters": [
    {
      "name": "LinkPilot-Tun",
      "description": "LinkPilot-Tun",
      "interface_index": 31,
      "pnp_device_id": "SWD\\WINTUN\\{LEGACY-TUN}",
      "interface_guid": "{LEGACY-TUN}",
      "status": "Up"
    }
  ],
  "devices": [
    {
      "instance_id": "SWD\\WINTUN\\{LEGACY-TUN}",
      "friendly_name": "LinkPilot-Tun",
      "status": "OK",
      "present": true
    }
  ],
  "routes": [
    {
      "destination_prefix": "0.0.0.0/0",
      "address_family": 2,
      "interface_index": 31,
      "interface_alias": "LinkPilot-Tun",
      "next_hop": "0.0.0.0",
      "route_metric": 0,
      "policy_store": "ActiveStore"
    }
  ],
  "persistent_routes": [],
  "connections": []
}`

const registryAssociatedInventoryJSON = `{
  "adapters": [],
  "devices": [
    {
      "instance_id": "SWD\\Wintun\\{REGISTRY-OWNED}",
      "friendly_name": "sing-tun Tunnel",
      "status": "OK",
      "present": true
    }
  ],
  "routes": [
    {
      "destination_prefix": "198.18.0.0/15",
      "address_family": 2,
      "interface_index": 77,
      "interface_alias": "LinkPilot-Tun",
      "next_hop": "172.19.0.2",
      "route_metric": 0,
      "policy_store": "ActiveStore"
    }
  ],
  "persistent_routes": [],
  "connections": [
    {
      "key": "{REGISTRY-OWNED}",
      "name": "LinkPilot-Tun",
      "pnp_instance_id": "SWD\\Wintun\\{REGISTRY-OWNED}"
    }
  ]
}`

const foreignTunInventoryJSON = `{
  "adapters": [
    {
      "name": "LinkPilot-Tun",
      "description": "Intel(R) Ethernet Connection",
      "interface_index": 50,
      "pnp_device_id": "PCI\\VEN_8086&DEV_15F3",
      "interface_guid": "{FOREIGN-ETHERNET}",
      "status": "Up"
    },
    {
      "name": "OtherVPN",
      "description": "sing-tun Tunnel",
      "interface_index": 40,
      "pnp_device_id": "SWD\\Wintun\\{OTHER-APP-WINTUN}",
      "interface_guid": "{OTHER-APP-WINTUN}",
      "status": "Up"
    }
  ],
  "devices": [
    {
      "instance_id": "SWD\\Wintun\\{OTHER-APP-WINTUN}",
      "friendly_name": "sing-tun Tunnel",
      "status": "OK",
      "present": true
    },
    {
      "instance_id": "SWD\\MSRRAS\\MS_NDISWANIP",
      "friendly_name": "LinkPilot-Tun",
      "status": "OK",
      "present": true
    }
  ],
  "routes": [
    {
      "destination_prefix": "0.0.0.0/0",
      "address_family": 2,
      "interface_index": 50,
      "interface_alias": "LinkPilot-Tun",
      "next_hop": "192.168.1.1",
      "route_metric": 0,
      "policy_store": "ActiveStore"
    },
    {
      "destination_prefix": "0.0.0.0/0",
      "address_family": 2,
      "interface_index": 40,
      "interface_alias": "OtherVPN",
      "next_hop": "10.0.0.1",
      "route_metric": 0,
      "policy_store": "ActiveStore"
    },
    {
      "destination_prefix": "0.0.0.0/0",
      "address_family": 2,
      "interface_index": 9,
      "interface_alias": "Ethernet",
      "next_hop": "192.168.1.1",
      "route_metric": 25,
      "policy_store": "ActiveStore"
    }
  ],
  "persistent_routes": [
    {
      "destination_prefix": "203.0.113.0/24",
      "address_family": 2,
      "interface_index": 40,
      "interface_alias": "OtherVPN",
      "next_hop": "10.0.0.1",
      "route_metric": 0,
      "policy_store": "PersistentStore"
    }
  ],
  "connections": [
    {
      "key": "{FOREIGN-ETHERNET}",
      "name": "LinkPilot-Tun",
      "pnp_instance_id": "PCI\\VEN_8086&DEV_15F3"
    },
    {
      "key": "{OTHER-APP-WINTUN}",
      "name": "OtherVPN",
      "pnp_instance_id": "SWD\\Wintun\\{OTHER-APP-WINTUN}"
    }
  ]
}`

func TestCleanupPowerShellScriptsAreScopedAndPayloadDriven(t *testing.T) {
	requiredInventory := []string{
		"Get-NetAdapter -IncludeHidden",
		"Get-PnpDevice -Class Net",
		"Get-NetRoute -PolicyStore $store",
		"'ActiveStore'",
		"'PersistentStore'",
		`HKLM:\SYSTEM\CurrentControlSet\Control\Network\{4d36e972-e325-11ce-bfc1-08002be10318}`,
		"PnpInstanceId",
		"*WINTUN*",
		"ConvertTo-Json",
	}
	for _, fragment := range requiredInventory {
		if !strings.Contains(cleanupInventoryPowerShell, fragment) {
			t.Fatalf("inventory command is missing %q", fragment)
		}
	}
	requiredCleanup := []string{
		"[Console]::In.ReadToEnd()",
		"FromBase64String",
		"Remove-NetRoute",
		"Get-NetRoute -PolicyStore $store",
		"PersistentStore",
		"Disable-NetAdapter",
		"Disable-PnpDevice",
		"/remove-device",
		"Test-AdapterMatchesTarget",
		"$targetRouteKeys",
		"stale LinkPilot-Tun device still exists",
	}
	for _, fragment := range requiredCleanup {
		if !strings.Contains(cleanupPowerShell, fragment) {
			t.Fatalf("cleanup command is missing %q", fragment)
		}
	}
	for _, forbidden := range []string{
		"taskkill",
		"/IM",
		"Remove-PnpDevice",
		"DestinationPrefix -eq '0.0.0.0/0'",
		"DestinationPrefix -eq '::/0'",
		"FriendlyName -eq 'LinkPilot-Tun'",
	} {
		if strings.Contains(cleanupInventoryPowerShell, forbidden) ||
			strings.Contains(cleanupPowerShell, forbidden) {
			t.Fatalf("cleanup commands contain broad operation %q", forbidden)
		}
	}
}

func TestParseTunCleanupInventoryAcceptsArrayAndSingleObject(t *testing.T) {
	inventory, err := parseTunCleanupInventory(singTunInventoryJSON)
	if err != nil {
		t.Fatalf("parse array inventory: %v", err)
	}
	if len(inventory.Adapters) != 2 || len(inventory.Devices) != 3 ||
		len(inventory.Routes) != 5 || len(inventory.PersistentRoutes) != 2 ||
		len(inventory.Connections) != 1 {
		t.Fatalf("array inventory counts = %#v", inventory)
	}

	singleObject := "\ufeff" + `{
  "adapters": {
    "name": "LinkPilot-Tun",
    "description": "sing-tun Tunnel",
    "interface_index": 30,
    "pnp_device_id": "SWD\\Wintun\\{ONE}",
    "interface_guid": "{ONE}",
    "status": "Up"
  },
  "devices": {
    "instance_id": "SWD\\Wintun\\{ONE}",
    "friendly_name": "sing-tun Tunnel",
    "status": "OK",
    "present": true
  },
  "routes": {
    "destination_prefix": "10.0.0.0/8",
    "address_family": 2,
    "interface_index": 30,
    "interface_alias": "LinkPilot-Tun",
    "next_hop": "172.19.0.2",
    "route_metric": 0,
    "policy_store": "ActiveStore"
  },
  "persistent_routes": null,
  "connections": {
    "key": "{ONE}",
    "name": "LinkPilot-Tun",
    "pnp_instance_id": "SWD\\Wintun\\{ONE}"
  }
}`
	inventory, err = parseTunCleanupInventory(singleObject)
	if err != nil {
		t.Fatalf("parse single-object inventory: %v", err)
	}
	if len(inventory.Adapters) != 1 || inventory.Adapters[0].InterfaceIndex != 30 ||
		len(inventory.Devices) != 1 || len(inventory.Routes) != 1 ||
		len(inventory.PersistentRoutes) != 0 || len(inventory.Connections) != 1 {
		t.Fatalf("single-object inventory = %#v", inventory)
	}
	if _, err := parseTunCleanupInventory("not-json"); err == nil {
		t.Fatal("malformed inventory unexpectedly parsed")
	}
	if _, err := parseTunCleanupInventory("  "); err == nil {
		t.Fatal("empty inventory unexpectedly parsed")
	}
}

func TestSelectTunCleanupTargetsOwnsSingTunAdapterAndAllRoutes(t *testing.T) {
	inventory, err := parseTunCleanupInventory(singTunInventoryJSON)
	if err != nil {
		t.Fatal(err)
	}
	targets := selectTunCleanupTargets(inventory)
	if len(targets.Adapters) != 1 {
		t.Fatalf("owned adapters = %#v", targets.Adapters)
	}
	adapter := targets.Adapters[0]
	if adapter.Name != "LinkPilot-Tun" ||
		adapter.Description != "sing-tun Tunnel" ||
		adapter.InterfaceIndex != 30 ||
		adapter.PNPDeviceID != `SWD\Wintun\{19C986A0-7E72-14B0-A8E1-1FCCC7EAD2C1}` {
		t.Fatalf("owned adapter = %#v", adapter)
	}
	if len(targets.Devices) != 1 ||
		targets.Devices[0].InstanceID != `SWD\Wintun\{19C986A0-7E72-14B0-A8E1-1FCCC7EAD2C1}` {
		t.Fatalf("owned devices = %#v", targets.Devices)
	}
	if len(targets.Routes) != 6 {
		t.Fatalf("owned routes count = %d, want all 4 active + 2 persistent: %#v", len(targets.Routes), targets.Routes)
	}
	seen := map[string]string{}
	for _, route := range targets.Routes {
		seen[route.PolicyStore+"|"+route.DestinationPrefix] = route.InterfaceAlias
		if route.InterfaceIndex != 30 {
			t.Fatalf("route selected from foreign interface: %#v", route)
		}
	}
	for _, expected := range []string{
		"ActiveStore|0.0.0.0/0",
		"ActiveStore|10.0.0.0/8",
		"ActiveStore|::/0",
		"ActiveStore|fd00::/8",
		"PersistentStore|198.51.100.0/24",
		"PersistentStore|203.0.113.0/24",
	} {
		if _, ok := seen[expected]; !ok {
			t.Fatalf("missing selected route %q in %#v", expected, targets.Routes)
		}
	}
	for _, route := range targets.Routes {
		if route.InterfaceIndex == 9 || route.InterfaceAlias == "Ethernet" {
			t.Fatalf("foreign physical route was selected: %#v", route)
		}
	}
}

func TestSelectTunCleanupTargetsSupportsLegacyLinkPilotIdentity(t *testing.T) {
	inventory, err := parseTunCleanupInventory(legacyTunInventoryJSON)
	if err != nil {
		t.Fatal(err)
	}
	targets := selectTunCleanupTargets(inventory)
	if len(targets.Adapters) != 1 || targets.Adapters[0].InterfaceIndex != 31 ||
		len(targets.Devices) != 1 || targets.Devices[0].InstanceID != `SWD\WINTUN\{LEGACY-TUN}` ||
		len(targets.Routes) != 1 {
		t.Fatalf("legacy targets = %#v", targets)
	}
}

func TestSelectTunCleanupTargetsUsesRegistryAssociationAndStaleRoutes(t *testing.T) {
	inventory, err := parseTunCleanupInventory(registryAssociatedInventoryJSON)
	if err != nil {
		t.Fatal(err)
	}
	targets := selectTunCleanupTargets(inventory)
	if len(targets.Adapters) != 0 {
		t.Fatalf("adapter should be absent: %#v", targets.Adapters)
	}
	if len(targets.Devices) != 1 ||
		targets.Devices[0].InstanceID != `SWD\Wintun\{REGISTRY-OWNED}` {
		t.Fatalf("registry-associated device = %#v", targets.Devices)
	}
	if len(targets.Routes) != 1 ||
		targets.Routes[0].DestinationPrefix != "198.18.0.0/15" ||
		targets.Routes[0].InterfaceIndex != 77 {
		t.Fatalf("stale alias route = %#v", targets.Routes)
	}
}

func TestSelectTunCleanupTargetsNeverSelectsForeignAdaptersOrDevices(t *testing.T) {
	inventory, err := parseTunCleanupInventory(foreignTunInventoryJSON)
	if err != nil {
		t.Fatal(err)
	}
	targets := selectTunCleanupTargets(inventory)
	if !targets.empty() {
		t.Fatalf("foreign state was selected for cleanup: %#v", targets)
	}
}

func TestOwnedTunDeviceIdentityMatchesCurrentAndLegacyNames(t *testing.T) {
	tests := []struct {
		name       string
		instanceID string
		names      []string
		want       bool
	}{
		{
			name:       "current sing-tun device",
			instanceID: `SWD\Wintun\{19C986A0-7E72-14B0-A8E1-1FCCC7EAD2C1}`,
			names:      []string{"sing-tun Tunnel"},
			want:       true,
		},
		{
			name:       "legacy LinkPilot device",
			instanceID: `SWD\WINTUN\{LEGACY}`,
			names:      []string{"LinkPilot-Tun"},
			want:       true,
		},
		{
			name:       "device description fallback",
			instanceID: `swd\wintun\{CASE}`,
			names:      []string{"Wintun Userspace Tunnel", "sing-tun Tunnel"},
			want:       true,
		},
		{
			name:       "unrelated wintun name",
			instanceID: `SWD\Wintun\{OTHER}`,
			names:      []string{"OtherVPN"},
			want:       false,
		},
		{
			name:       "non-wintun LinkPilot name",
			instanceID: `PCI\VEN_8086&DEV_15F3`,
			names:      []string{"LinkPilot-Tun"},
			want:       false,
		},
		{
			name:       "empty identity",
			instanceID: "",
			names:      nil,
			want:       false,
		},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			if got := isOwnedTunDeviceIdentity(test.instanceID, test.names...); got != test.want {
				t.Fatalf("isOwnedTunDeviceIdentity(%q, %v) = %v, want %v",
					test.instanceID, test.names, got, test.want)
			}
		})
	}
}

func TestCleanupPlatformRetriesWhenOwnedStateRemains(t *testing.T) {
	remaining := true
	inventoryCalls := 0
	cleanupCalls := 0
	sleepCalls := 0
	var payload tunCleanupTargets
	runner := &tunCleanupRunner{
		hasOwned: func() (bool, error) { return true, nil },
		runPowerShell: func(
			_ context.Context,
			script string,
			stdin []byte,
		) (powerShellResult, error) {
			switch script {
			case cleanupInventoryPowerShell:
				inventoryCalls++
				if remaining {
					return powerShellResult{Stdout: singTunInventoryJSON}, nil
				}
				return powerShellResult{Stdout: emptyTunInventoryJSON}, nil
			case cleanupPowerShell:
				cleanupCalls++
				if len(stdin) == 0 {
					t.Fatal("cleanup script received no stdin payload")
				}
				raw, err := base64.StdEncoding.DecodeString(strings.TrimSpace(string(stdin)))
				if err != nil {
					t.Fatalf("decode cleanup payload: %v", err)
				}
				if err := json.Unmarshal(raw, &payload); err != nil {
					t.Fatalf("parse cleanup payload: %v", err)
				}
				if cleanupCalls == 1 {
					// Exit zero while the adapter is still present: Go must
					// still verify with a fresh inventory and retry.
					return powerShellResult{}, nil
				}
				remaining = false
				return powerShellResult{}, nil
			default:
				t.Fatalf("unexpected PowerShell script")
			}
			return powerShellResult{}, nil
		},
		sleep: func(_ context.Context, delay time.Duration) error {
			if delay != cleanupRetryDelay {
				t.Fatalf("retry delay = %s, want %s", delay, cleanupRetryDelay)
			}
			sleepCalls++
			return nil
		},
		maxAttempts: cleanupMaxAttempts,
	}
	if err := runner.cleanup(context.Background()); err != nil {
		t.Fatalf("cleanup() = %v", err)
	}
	if cleanupCalls != 2 || inventoryCalls != 4 || sleepCalls != 1 {
		t.Fatalf(
			"attempts: cleanup=%d inventory=%d sleep=%d, want 2/4/1",
			cleanupCalls, inventoryCalls, sleepCalls,
		)
	}
	if len(payload.Adapters) != 1 || payload.Adapters[0].InterfaceIndex != 30 ||
		len(payload.Devices) != 1 || len(payload.Routes) != 6 {
		t.Fatalf("cleanup payload did not include every target: %#v", payload)
	}
}

func TestCleanupPlatformReturnsClearErrorWhenAdapterRemains(t *testing.T) {
	inventoryCalls := 0
	cleanupCalls := 0
	sleepCalls := 0
	runner := &tunCleanupRunner{
		hasOwned: func() (bool, error) { return true, nil },
		runPowerShell: func(
			_ context.Context,
			script string,
			_ []byte,
		) (powerShellResult, error) {
			switch script {
			case cleanupInventoryPowerShell:
				inventoryCalls++
				return powerShellResult{Stdout: singTunInventoryJSON}, nil
			case cleanupPowerShell:
				cleanupCalls++
				return powerShellResult{
					Stderr: "synthetic cleanup warning",
				}, errors.New("exit status 1")
			default:
				t.Fatalf("unexpected PowerShell script")
			}
			return powerShellResult{}, nil
		},
		sleep: func(context.Context, time.Duration) error {
			sleepCalls++
			return nil
		},
		maxAttempts: cleanupMaxAttempts,
	}
	err := runner.cleanup(context.Background())
	if err == nil {
		t.Fatal("cleanup() succeeded while owned adapter remained")
	}
	message := err.Error()
	for _, expected := range []string{
		"PowerShell cleanup failed:",
		"stale LinkPilot-Tun device still exists",
		"LinkPilot-Tun",
		"ifIndex=30",
		"203.0.113.0/24",
		"synthetic cleanup warning",
	} {
		if !strings.Contains(message, expected) {
			t.Fatalf("cleanup error %q is missing %q", message, expected)
		}
	}
	if cleanupCalls != 2 || inventoryCalls != 4 || sleepCalls != 1 {
		t.Fatalf(
			"attempts: cleanup=%d inventory=%d sleep=%d, want 2/4/1",
			cleanupCalls, inventoryCalls, sleepCalls,
		)
	}
}

func TestCleanupPlatformSkipsWhenNoOwnedDeviceExists(t *testing.T) {
	runner := &tunCleanupRunner{
		hasOwned: func() (bool, error) { return false, nil },
		runPowerShell: func(context.Context, string, []byte) (powerShellResult, error) {
			t.Fatal("PowerShell ran despite clean fast-path inspection")
			return powerShellResult{}, nil
		},
		maxAttempts: cleanupMaxAttempts,
	}
	if err := runner.cleanup(context.Background()); err != nil {
		t.Fatalf("cleanup() = %v", err)
	}
}

func TestCleanupPlatformFailsSafeOnInspectionError(t *testing.T) {
	inventoryCalls := 0
	runner := &tunCleanupRunner{
		hasOwned: func() (bool, error) { return false, errors.New("SetupAPI unavailable") },
		runPowerShell: func(
			_ context.Context,
			script string,
			_ []byte,
		) (powerShellResult, error) {
			if script != cleanupInventoryPowerShell {
				t.Fatal("cleanup script ran for an empty inventory")
			}
			inventoryCalls++
			return powerShellResult{Stdout: emptyTunInventoryJSON}, nil
		},
		maxAttempts: cleanupMaxAttempts,
	}
	if err := runner.cleanup(context.Background()); err != nil {
		t.Fatalf("cleanup() = %v", err)
	}
	if inventoryCalls != 1 {
		t.Fatalf("inventory calls = %d, want 1", inventoryCalls)
	}
}

func TestCleanupPlatformDoesNotTouchForeignState(t *testing.T) {
	inventoryCalls := 0
	runner := &tunCleanupRunner{
		hasOwned: func() (bool, error) { return true, nil },
		runPowerShell: func(
			_ context.Context,
			script string,
			_ []byte,
		) (powerShellResult, error) {
			if script != cleanupInventoryPowerShell {
				t.Fatal("cleanup script ran without an owned target")
			}
			inventoryCalls++
			return powerShellResult{Stdout: foreignTunInventoryJSON}, nil
		},
		maxAttempts: cleanupMaxAttempts,
	}
	if err := runner.cleanup(context.Background()); err != nil {
		t.Fatalf("cleanup() = %v", err)
	}
	if inventoryCalls != 1 {
		t.Fatalf("inventory calls = %d, want 1", inventoryCalls)
	}
}

func TestCleanupPlatformReportsInventoryFailure(t *testing.T) {
	runner := &tunCleanupRunner{
		hasOwned: func() (bool, error) { return true, nil },
		runPowerShell: func(
			_ context.Context,
			script string,
			_ []byte,
		) (powerShellResult, error) {
			if script != cleanupInventoryPowerShell {
				t.Fatal("cleanup script ran after inventory failure")
			}
			return powerShellResult{Stderr: "synthetic inventory failure"}, errors.New("exit status 1")
		},
		maxAttempts: cleanupMaxAttempts,
	}
	err := runner.cleanup(context.Background())
	if err == nil {
		t.Fatal("cleanup() unexpectedly ignored inventory failure")
	}
	for _, expected := range []string{"PowerShell cleanup failed:", "read LinkPilot TUN inventory", "synthetic inventory failure"} {
		if !strings.Contains(err.Error(), expected) {
			t.Fatalf("inventory error %q is missing %q", err.Error(), expected)
		}
	}
}

func TestCleanupPlatformSucceedsOnlyWhenVerifiedAbsent(t *testing.T) {
	remaining := true
	cleanupCalls := 0
	runner := &tunCleanupRunner{
		hasOwned: func() (bool, error) { return true, nil },
		runPowerShell: func(
			_ context.Context,
			script string,
			_ []byte,
		) (powerShellResult, error) {
			switch script {
			case cleanupInventoryPowerShell:
				if remaining {
					return powerShellResult{Stdout: singTunInventoryJSON}, nil
				}
				return powerShellResult{Stdout: emptyTunInventoryJSON}, nil
			case cleanupPowerShell:
				cleanupCalls++
				remaining = false
				return powerShellResult{Stderr: "transient script error"}, errors.New("exit status 1")
			default:
				t.Fatalf("unexpected PowerShell script")
			}
			return powerShellResult{}, nil
		},
		maxAttempts: cleanupMaxAttempts,
	}
	if err := runner.cleanup(context.Background()); err != nil {
		t.Fatalf("verified absent state should succeed: %v", err)
	}
	if cleanupCalls != 1 {
		t.Fatalf("cleanup calls = %d, want 1", cleanupCalls)
	}
}

func TestResolveWindowsPowerShellDoesNotDependOnPATH(t *testing.T) {
	originalPath := t.TempDir()
	t.Setenv("PATH", originalPath)
	path, err := resolveWindowsPowerShell()
	if err != nil {
		t.Fatal(err)
	}
	if !filepath.IsAbs(path) || !strings.EqualFold(filepath.Base(path), "powershell.exe") {
		t.Fatalf("resolved PowerShell path = %q", path)
	}
}

func TestOwnedTunDeviceInspectionUsesSetupAPIWithoutElevation(t *testing.T) {
	if _, err := hasOwnedTunDevice(); err != nil {
		t.Fatalf("inspect owned TUN device: %v", err)
	}
}
