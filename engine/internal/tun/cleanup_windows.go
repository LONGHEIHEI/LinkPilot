//go:build windows

package tun

import (
	"bytes"
	"context"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"sort"
	"strings"
	"time"

	"golang.org/x/sys/windows"
)

const (
	cleanupMaxAttempts = 2
	cleanupRetryDelay  = 300 * time.Millisecond
	singTunDeviceName  = "sing-tun Tunnel"
)

// cleanupInventoryPowerShell is read-only. Go selects owned adapters, devices,
// and routes from this inventory before any network state is changed.
const cleanupInventoryPowerShell = `
$ErrorActionPreference = 'Stop'
$tunName = 'LinkPilot-Tun'
$adapters = @(
  Get-NetAdapter -IncludeHidden -ErrorAction SilentlyContinue |
    ForEach-Object {
      [pscustomobject]@{
        name = [string]$_.Name
        description = [string]$_.InterfaceDescription
        interface_index = [int]$_.InterfaceIndex
        pnp_device_id = [string]$_.PnPDeviceID
        interface_guid = [string]$_.InterfaceGuid
        status = [string]$_.Status
      }
    }
)
$tunIndexes = @($adapters | Where-Object { $_.name -eq $tunName } | ForEach-Object { [int]$_.interface_index })
$devices = @(
  Get-PnpDevice -Class Net -ErrorAction SilentlyContinue |
    Where-Object {
      ($_.InstanceId -like '*WINTUN*') -or ($_.FriendlyName -eq $tunName) -or ($_.FriendlyName -eq 'sing-tun Tunnel')
    } |
    ForEach-Object {
      [pscustomobject]@{
        instance_id = [string]$_.InstanceId
        friendly_name = [string]$_.FriendlyName
        status = [string]$_.Status
        present = [bool]$_.Present
      }
    }
)
$routes = @()
$persistentRoutes = @()
foreach ($store in @('ActiveStore', 'PersistentStore')) {
  $collected = @()
  foreach ($route in @(Get-NetRoute -PolicyStore $store -ErrorAction SilentlyContinue)) {
    if ($null -eq $route) { continue }
    $alias = [string]$route.InterfaceAlias
    $index = [int]$route.InterfaceIndex
    $aliasMatches = [string]::Equals($alias, $tunName, [System.StringComparison]::OrdinalIgnoreCase)
    if (-not $aliasMatches -and -not ($tunIndexes -contains $index)) { continue }
    $collected += [pscustomobject]@{
      destination_prefix = [string]$route.DestinationPrefix
      address_family = [int]$route.AddressFamily
      interface_index = $index
      interface_alias = $alias
      next_hop = [string]$route.NextHop
      route_metric = [int]$route.RouteMetric
      policy_store = $store
    }
  }
  if ($store -eq 'ActiveStore') {
    $routes = $collected
  } else {
    $persistentRoutes = $collected
  }
}
$networkRoot = 'HKLM:\SYSTEM\CurrentControlSet\Control\Network\{4d36e972-e325-11ce-bfc1-08002be10318}'
$connections = @()
if (Test-Path -LiteralPath $networkRoot) {
  foreach ($key in @(Get-ChildItem -LiteralPath $networkRoot -ErrorAction SilentlyContinue)) {
    $connectionPath = Join-Path $key.PSPath 'Connection'
    if (-not (Test-Path -LiteralPath $connectionPath)) { continue }
    $properties = Get-ItemProperty -LiteralPath $connectionPath -ErrorAction SilentlyContinue
    if ($null -eq $properties) { continue }
    $connectionName = [string]$properties.Name
    $pnpInstanceId = [string]$properties.PnpInstanceId
    if (-not [string]::Equals($connectionName, $tunName, [System.StringComparison]::OrdinalIgnoreCase)) { continue }
    if ($pnpInstanceId -notlike '*WINTUN*') { continue }
    $connections += [pscustomobject]@{
      key = [string]$key.PSChildName
      name = $connectionName
      pnp_instance_id = $pnpInstanceId
    }
  }
}
[pscustomobject]@{
  adapters = $adapters
  devices = $devices
  routes = $routes
  persistent_routes = $persistentRoutes
  connections = $connections
} | ConvertTo-Json -Depth 6 -Compress
`

// cleanupPowerShell consumes a base64-encoded JSON cleanup payload on stdin.
// The payload carries only targets selected in Go; PowerShell never scans for
// unrelated Wintun/VPN devices or broad route sets on its own.
const cleanupPowerShell = `
$ErrorActionPreference = 'Stop'
$raw = [Console]::In.ReadToEnd()
if ([string]::IsNullOrWhiteSpace($raw)) { throw 'cleanup payload is empty' }
$payload = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($raw.Trim())) | ConvertFrom-Json
$tunName = 'LinkPilot-Tun'
$adapterTargets = @()
if ($null -ne $payload.adapters) { $adapterTargets = @($payload.adapters) }
$deviceTargets = @()
if ($null -ne $payload.devices) { $deviceTargets = @($payload.devices) }
$routeTargets = @()
if ($null -ne $payload.routes) { $routeTargets = @($payload.routes) }
$targetAdapterIndexes = @()
foreach ($target in $adapterTargets) {
  $index = [int]$target.interface_index
  if ($index -gt 0) { $targetAdapterIndexes += $index }
}
$targetRouteKeys = @{}
foreach ($route in $routeTargets) {
  $store = [string]$route.policy_store
  if ($store -ne 'PersistentStore') { $store = 'ActiveStore' }
  $key = $store + '|' + (([string]$route.destination_prefix).Trim().ToLowerInvariant()) + '|' + [string]([int]$route.interface_index) + '|' + [string]([int]$route.address_family)
  $targetRouteKeys[$key] = $true
}
function Get-NormalizedStore {
  param([string]$Store)
  if ($Store -eq 'PersistentStore') { return 'PersistentStore' }
  return 'ActiveStore'
}
function Test-AdapterMatchesTarget {
  param($Adapter, $Target)
  if ($null -eq $Adapter) { return $false }
  if ([int]$Adapter.InterfaceIndex -ne [int]$Target.interface_index) { return $false }
  if (-not [string]::Equals([string]$Adapter.Name, $tunName, [System.StringComparison]::OrdinalIgnoreCase)) { return $false }
  $targetPnp = ([string]$Target.pnp_device_id).Trim()
  $targetGuid = ([string]$Target.interface_guid).Trim().Trim('{', '}')
  $adapterPnp = ([string]$Adapter.PnPDeviceID).Trim()
  $adapterGuid = ([string]$Adapter.InterfaceGuid).Trim().Trim('{', '}')
  if (($targetPnp -ne '') -and [string]::Equals($adapterPnp, $targetPnp, [System.StringComparison]::OrdinalIgnoreCase)) { return $true }
  if (($targetGuid -ne '') -and [string]::Equals($adapterGuid, $targetGuid, [System.StringComparison]::OrdinalIgnoreCase)) { return $true }
  if (($targetPnp -eq '') -and ($targetGuid -eq '')) { return $true }
  return $false
}
function Remove-TargetRoutes {
  if ($targetRouteKeys.Count -eq 0) { return }
  foreach ($store in @('ActiveStore', 'PersistentStore')) {
    $selected = @()
    foreach ($route in @(Get-NetRoute -PolicyStore $store -ErrorAction SilentlyContinue)) {
      if ($null -eq $route) { continue }
      $key = $store + '|' + (([string]$route.DestinationPrefix).Trim().ToLowerInvariant()) + '|' + [string]([int]$route.InterfaceIndex) + '|' + [string]([int]$route.AddressFamily)
      if ($targetRouteKeys.ContainsKey($key)) { $selected += $route }
    }
    if ($selected.Count -eq 0) { continue }
    if ($store -eq 'ActiveStore') {
      try {
        Remove-NetRoute -InputObject $selected -Confirm:$false -ErrorAction SilentlyContinue
      } catch {
      }
    } else {
      foreach ($route in $selected) {
        $parameters = @{
          DestinationPrefix = [string]$route.DestinationPrefix
          InterfaceIndex = [int]$route.InterfaceIndex
          PolicyStore = 'PersistentStore'
          Confirm = $false
          ErrorAction = 'SilentlyContinue'
        }
        $nextHop = ([string]$route.NextHop).Trim()
        if (-not [string]::IsNullOrWhiteSpace($nextHop)) { $parameters['NextHop'] = $nextHop }
        try {
          Remove-NetRoute @parameters
        } catch {
        }
      }
    }
  }
}
function Get-RemainingTargets {
  $remainingAdapters = @()
  if ($adapterTargets.Count -gt 0) {
    $currentAdapters = @(Get-NetAdapter -IncludeHidden -ErrorAction SilentlyContinue)
    foreach ($target in $adapterTargets) {
      foreach ($adapter in $currentAdapters) {
        if (Test-AdapterMatchesTarget $adapter $target) { $remainingAdapters += $adapter }
      }
    }
  }
  $remainingDevices = @()
  if ($deviceTargets.Count -gt 0) {
    $currentDevices = @(Get-PnpDevice -Class Net -ErrorAction SilentlyContinue)
    foreach ($target in $deviceTargets) {
      $instanceId = ([string]$target.instance_id).Trim()
      if ($instanceId -eq '') { continue }
      foreach ($device in $currentDevices) {
        if ($null -eq $device) { continue }
        if ([string]::Equals([string]$device.InstanceId, $instanceId, [System.StringComparison]::OrdinalIgnoreCase)) {
          $remainingDevices += $device
        }
      }
    }
  }
  $remainingRoutes = @()
  if ($targetRouteKeys.Count -gt 0) {
    foreach ($store in @('ActiveStore', 'PersistentStore')) {
      foreach ($route in @(Get-NetRoute -PolicyStore $store -ErrorAction SilentlyContinue)) {
        if ($null -eq $route) { continue }
        $aliasMatches = [string]::Equals([string]$route.InterfaceAlias, $tunName, [System.StringComparison]::OrdinalIgnoreCase)
        $indexMatches = $targetAdapterIndexes -contains [int]$route.InterfaceIndex
        if (-not $aliasMatches -and -not $indexMatches) { continue }
        $key = $store + '|' + (([string]$route.DestinationPrefix).Trim().ToLowerInvariant()) + '|' + [string]([int]$route.InterfaceIndex) + '|' + [string]([int]$route.AddressFamily)
        if ($targetRouteKeys.ContainsKey($key)) { $remainingRoutes += $route }
      }
    }
  }
  return [pscustomobject]@{
    Adapters = $remainingAdapters
    Devices = $remainingDevices
    Routes = $remainingRoutes
  }
}
Remove-TargetRoutes
if ($adapterTargets.Count -gt 0) {
  $currentAdapters = @(Get-NetAdapter -IncludeHidden -ErrorAction SilentlyContinue)
  foreach ($target in $adapterTargets) {
    foreach ($adapter in $currentAdapters) {
      if (-not (Test-AdapterMatchesTarget $adapter $target)) { continue }
      try {
        Disable-NetAdapter -InputObject $adapter -Confirm:$false -ErrorAction SilentlyContinue
      } catch {
      }
    }
  }
}
foreach ($target in $deviceTargets) {
  $instanceId = ([string]$target.instance_id).Trim()
  if ($instanceId -eq '') { continue }
  try {
    Disable-PnpDevice -InstanceId $instanceId -Confirm:$false -ErrorAction SilentlyContinue
  } catch {
  }
}
if ($adapterTargets.Count -gt 0 -or $deviceTargets.Count -gt 0) {
  Start-Sleep -Milliseconds 600
}
$pnputil = Join-Path $env:SystemRoot 'System32\pnputil.exe'
foreach ($target in $deviceTargets) {
  $instanceId = ([string]$target.instance_id).Trim()
  if ($instanceId -eq '') { continue }
  try {
    & $pnputil /remove-device $instanceId 2>&1 | Out-Null
  } catch {
  }
}
$deadline = [DateTime]::UtcNow.AddSeconds(4)
while ($true) {
  $remaining = Get-RemainingTargets
  if ($remaining.Adapters.Count -eq 0 -and $remaining.Devices.Count -eq 0 -and $remaining.Routes.Count -eq 0) {
    break
  }
  if ($remaining.Routes.Count -gt 0) {
    Remove-TargetRoutes
  }
  if ([DateTime]::UtcNow -ge $deadline) {
    $parts = @()
    foreach ($adapter in $remaining.Adapters) {
      $parts += ('adapter ' + [string]$adapter.Name + ' ifIndex=' + [string]$adapter.InterfaceIndex)
    }
    foreach ($device in $remaining.Devices) {
      $parts += ('device ' + [string]$device.InstanceId)
    }
    foreach ($route in $remaining.Routes) {
      $parts += ('route ' + [string]$route.DestinationPrefix + ' ifIndex=' + [string]$route.InterfaceIndex)
    }
    throw ('stale LinkPilot-Tun device still exists: ' + ($parts -join ', '))
  }
  Start-Sleep -Milliseconds 200
}
`

type tunAdapterInfo struct {
	Name           string `json:"name"`
	Description    string `json:"description"`
	InterfaceIndex int    `json:"interface_index"`
	PNPDeviceID    string `json:"pnp_device_id"`
	InterfaceGUID  string `json:"interface_guid"`
	Status         string `json:"status"`
}

type tunDeviceInfo struct {
	InstanceID   string `json:"instance_id"`
	FriendlyName string `json:"friendly_name"`
	Status       string `json:"status"`
	Present      bool   `json:"present"`
}

type tunRouteInfo struct {
	DestinationPrefix string `json:"destination_prefix"`
	AddressFamily     int    `json:"address_family"`
	InterfaceIndex    int    `json:"interface_index"`
	InterfaceAlias    string `json:"interface_alias"`
	NextHop           string `json:"next_hop"`
	RouteMetric       int    `json:"route_metric"`
	PolicyStore       string `json:"policy_store"`
}

type tunRegistryConnection struct {
	Key           string `json:"key"`
	Name          string `json:"name"`
	PNPInstanceID string `json:"pnp_instance_id"`
}

type tunCleanupInventory struct {
	Adapters         []tunAdapterInfo
	Devices          []tunDeviceInfo
	Routes           []tunRouteInfo
	PersistentRoutes []tunRouteInfo
	Connections      []tunRegistryConnection
}

type tunInventoryWire struct {
	Adapters         json.RawMessage `json:"adapters"`
	Devices          json.RawMessage `json:"devices"`
	Routes           json.RawMessage `json:"routes"`
	PersistentRoutes json.RawMessage `json:"persistent_routes"`
	Connections      json.RawMessage `json:"connections"`
}

type tunAdapterTarget struct {
	Name           string `json:"name"`
	Description    string `json:"description"`
	InterfaceIndex int    `json:"interface_index"`
	PNPDeviceID    string `json:"pnp_device_id"`
	InterfaceGUID  string `json:"interface_guid"`
}

type tunDeviceTarget struct {
	InstanceID   string `json:"instance_id"`
	FriendlyName string `json:"friendly_name"`
}

type tunRouteTarget struct {
	DestinationPrefix string `json:"destination_prefix"`
	AddressFamily     int    `json:"address_family"`
	InterfaceIndex    int    `json:"interface_index"`
	InterfaceAlias    string `json:"interface_alias"`
	NextHop           string `json:"next_hop"`
	PolicyStore       string `json:"policy_store"`
}

type tunCleanupTargets struct {
	Adapters []tunAdapterTarget `json:"adapters"`
	Devices  []tunDeviceTarget  `json:"devices"`
	Routes   []tunRouteTarget   `json:"routes"`
}

func (t tunCleanupTargets) empty() bool {
	return len(t.Adapters) == 0 && len(t.Devices) == 0 && len(t.Routes) == 0
}

type powerShellResult struct {
	Stdout string
	Stderr string
}

type tunCleanupRunner struct {
	hasOwned      func() (bool, error)
	runPowerShell func(context.Context, string, []byte) (powerShellResult, error)
	sleep         func(context.Context, time.Duration) error
	maxAttempts   int
}

func cleanupPlatform(ctx context.Context) error {
	runner := &tunCleanupRunner{
		hasOwned:      hasOwnedTunDevice,
		runPowerShell: runWindowsPowerShell,
		sleep:         waitForCleanupRetry,
		maxAttempts:   cleanupMaxAttempts,
	}
	return runner.cleanup(ctx)
}

func (r *tunCleanupRunner) cleanup(ctx context.Context) error {
	// A clean stopped state has no owned PnP device. SetupAPI is intentionally
	// queried without DIGCF_PRESENT so hidden, disabled, and non-present ghost
	// devices are included. This fast in-process check can safely avoid a
	// PowerShell startup while still sending genuine stale Wintun state through
	// the complete route/PnP cleanup below. On inspection errors we fail safe by
	// retaining the full cleanup path.
	if present, inspectErr := r.hasOwned(); inspectErr == nil && !present {
		return nil
	}
	attempts := r.maxAttempts
	if attempts <= 0 {
		attempts = cleanupMaxAttempts
	}
	var lastProblem string
	for attempt := 1; attempt <= attempts; attempt++ {
		inventory, err := r.readInventory(ctx)
		if err != nil {
			return fmt.Errorf("PowerShell cleanup failed: %w", err)
		}
		targets := selectTunCleanupTargets(inventory)
		if targets.empty() {
			return nil
		}
		payload, err := encodeTunCleanupTargets(targets)
		if err != nil {
			return fmt.Errorf("PowerShell cleanup failed: encode cleanup request: %w", err)
		}
		result, runErr := r.runPowerShell(ctx, cleanupPowerShell, payload)
		scriptErr := ""
		if runErr != nil {
			scriptErr = powerShellFailureDetail(result, runErr)
		}
		verified, verifyErr := r.readInventory(ctx)
		if verifyErr != nil {
			if scriptErr != "" {
				return fmt.Errorf("PowerShell cleanup failed: %s; verify: %w", scriptErr, verifyErr)
			}
			return fmt.Errorf("PowerShell cleanup failed: %w", verifyErr)
		}
		remaining := selectTunCleanupTargets(verified)
		if remaining.empty() {
			return nil
		}
		lastProblem = describeTunCleanupTargets(remaining)
		if scriptErr != "" {
			lastProblem = scriptErr + "; " + lastProblem
		}
		if attempt < attempts {
			if r.sleep != nil {
				if sleepErr := r.sleep(ctx, cleanupRetryDelay); sleepErr != nil {
					return fmt.Errorf(
						"PowerShell cleanup failed: stale LinkPilot-Tun device still exists: %s (%v)",
						lastProblem,
						sleepErr,
					)
				}
			}
		}
	}
	return fmt.Errorf(
		"PowerShell cleanup failed: stale LinkPilot-Tun device still exists: %s",
		lastProblem,
	)
}

func (r *tunCleanupRunner) readInventory(ctx context.Context) (tunCleanupInventory, error) {
	result, err := r.runPowerShell(ctx, cleanupInventoryPowerShell, nil)
	if err != nil {
		return tunCleanupInventory{}, fmt.Errorf(
			"read LinkPilot TUN inventory: %s",
			powerShellFailureDetail(result, err),
		)
	}
	inventory, err := parseTunCleanupInventory(result.Stdout)
	if err != nil {
		detail := strings.TrimSpace(result.Stderr)
		if detail != "" {
			return tunCleanupInventory{}, fmt.Errorf("%w (%s)", err, detail)
		}
		return tunCleanupInventory{}, err
	}
	return inventory, nil
}

func parseTunCleanupInventory(output string) (tunCleanupInventory, error) {
	trimmed := strings.TrimSpace(strings.TrimPrefix(output, "\ufeff"))
	if trimmed == "" {
		return tunCleanupInventory{}, errors.New("parse LinkPilot TUN inventory: empty PowerShell output")
	}
	var wire tunInventoryWire
	if err := json.Unmarshal([]byte(trimmed), &wire); err != nil {
		return tunCleanupInventory{}, fmt.Errorf("parse LinkPilot TUN inventory: %w", err)
	}
	adapters, err := decodeJSONArrayOrSingle[tunAdapterInfo](wire.Adapters)
	if err != nil {
		return tunCleanupInventory{}, fmt.Errorf("parse LinkPilot TUN adapters: %w", err)
	}
	devices, err := decodeJSONArrayOrSingle[tunDeviceInfo](wire.Devices)
	if err != nil {
		return tunCleanupInventory{}, fmt.Errorf("parse LinkPilot TUN devices: %w", err)
	}
	routes, err := decodeJSONArrayOrSingle[tunRouteInfo](wire.Routes)
	if err != nil {
		return tunCleanupInventory{}, fmt.Errorf("parse LinkPilot TUN routes: %w", err)
	}
	persistentRoutes, err := decodeJSONArrayOrSingle[tunRouteInfo](wire.PersistentRoutes)
	if err != nil {
		return tunCleanupInventory{}, fmt.Errorf("parse LinkPilot persistent TUN routes: %w", err)
	}
	connections, err := decodeJSONArrayOrSingle[tunRegistryConnection](wire.Connections)
	if err != nil {
		return tunCleanupInventory{}, fmt.Errorf("parse LinkPilot TUN connection registry: %w", err)
	}
	return tunCleanupInventory{
		Adapters:         adapters,
		Devices:          devices,
		Routes:           routes,
		PersistentRoutes: persistentRoutes,
		Connections:      connections,
	}, nil
}

func decodeJSONArrayOrSingle[T any](raw json.RawMessage) ([]T, error) {
	trimmed := bytes.TrimSpace(raw)
	if len(trimmed) == 0 || bytes.Equal(trimmed, []byte("null")) {
		return nil, nil
	}
	if trimmed[0] == '[' {
		var items []T
		if err := json.Unmarshal(trimmed, &items); err != nil {
			return nil, err
		}
		return items, nil
	}
	var item T
	if err := json.Unmarshal(trimmed, &item); err != nil {
		return nil, err
	}
	return []T{item}, nil
}

func selectTunCleanupTargets(inventory tunCleanupInventory) tunCleanupTargets {
	registryGUIDs := map[string]struct{}{}
	registryInstances := map[string]string{}
	for _, connection := range inventory.Connections {
		if !strings.EqualFold(strings.TrimSpace(connection.Name), tunInterfaceName) {
			continue
		}
		instanceID := strings.TrimSpace(connection.PNPInstanceID)
		if !isWintunInstanceID(instanceID) {
			continue
		}
		registryInstances[normalizeInstanceID(instanceID)] = instanceID
		if guid := normalizeGUID(connection.Key); guid != "" {
			registryGUIDs[guid] = struct{}{}
		}
	}

	ownedAdapterIndexes := map[int]struct{}{}
	ownedDeviceIDs := map[string]string{}
	allAdapterIndexes := map[int]struct{}{}
	for _, adapter := range inventory.Adapters {
		if adapter.InterfaceIndex > 0 {
			allAdapterIndexes[adapter.InterfaceIndex] = struct{}{}
		}
	}
	adapterSeen := map[string]struct{}{}
	var adapterTargets []tunAdapterTarget
	for _, adapter := range inventory.Adapters {
		name := strings.TrimSpace(adapter.Name)
		if !strings.EqualFold(name, tunInterfaceName) {
			continue
		}
		pnpID := strings.TrimSpace(adapter.PNPDeviceID)
		owned := isWintunInstanceID(pnpID)
		if !owned && pnpID == "" {
			_, owned = registryGUIDs[normalizeGUID(adapter.InterfaceGUID)]
		}
		if !owned {
			continue
		}
		key := fmt.Sprintf(
			"%d|%s|%s",
			adapter.InterfaceIndex,
			normalizeGUID(adapter.InterfaceGUID),
			normalizeInstanceID(pnpID),
		)
		if _, seen := adapterSeen[key]; seen {
			continue
		}
		adapterSeen[key] = struct{}{}
		adapterTargets = append(adapterTargets, tunAdapterTarget{
			Name:           name,
			Description:    strings.TrimSpace(adapter.Description),
			InterfaceIndex: adapter.InterfaceIndex,
			PNPDeviceID:    pnpID,
			InterfaceGUID:  strings.TrimSpace(adapter.InterfaceGUID),
		})
		if adapter.InterfaceIndex > 0 {
			ownedAdapterIndexes[adapter.InterfaceIndex] = struct{}{}
		}
		if pnpID != "" {
			ownedDeviceIDs[normalizeInstanceID(pnpID)] = pnpID
		}
	}
	// Registry Connection entries bind a LinkPilot-Tun adapter name to its
	// Wintun PnP instance. They keep ownership strict when the adapter is hidden
	// or temporarily absent, without treating every sing-tun Tunnel device as
	// ours.
	for normalized, canonical := range registryInstances {
		if _, exists := ownedDeviceIDs[normalized]; !exists {
			ownedDeviceIDs[normalized] = canonical
		}
	}
	for _, device := range inventory.Devices {
		instanceID := strings.TrimSpace(device.InstanceID)
		if !isWintunInstanceID(instanceID) {
			continue
		}
		// Legacy LinkPilot installs used LinkPilot-Tun as the Wintun friendly
		// name. Current sing-tun installs use sing-tun Tunnel, which is only
		// owned when an adapter or registry entry associates it with LinkPilot.
		if strings.EqualFold(strings.TrimSpace(device.FriendlyName), tunInterfaceName) {
			if _, exists := ownedDeviceIDs[normalizeInstanceID(instanceID)]; !exists {
				ownedDeviceIDs[normalizeInstanceID(instanceID)] = instanceID
			}
		}
	}
	deviceSeen := map[string]struct{}{}
	var deviceTargets []tunDeviceTarget
	for _, device := range inventory.Devices {
		instanceID := strings.TrimSpace(device.InstanceID)
		if !isWintunInstanceID(instanceID) {
			continue
		}
		if _, owned := ownedDeviceIDs[normalizeInstanceID(instanceID)]; !owned {
			continue
		}
		key := normalizeInstanceID(instanceID)
		if _, seen := deviceSeen[key]; seen {
			continue
		}
		deviceSeen[key] = struct{}{}
		deviceTargets = append(deviceTargets, tunDeviceTarget{
			InstanceID:   instanceID,
			FriendlyName: strings.TrimSpace(device.FriendlyName),
		})
	}

	routeSeen := map[string]struct{}{}
	var routeTargets []tunRouteTarget
	appendRoutes := func(routes []tunRouteInfo, defaultStore string) {
		for _, route := range routes {
			prefix := strings.TrimSpace(route.DestinationPrefix)
			if prefix == "" {
				continue
			}
			store := canonicalPolicyStore(route.PolicyStore)
			if store == "" {
				store = canonicalPolicyStore(defaultStore)
			}
			if store == "" {
				continue
			}
			alias := strings.TrimSpace(route.InterfaceAlias)
			_, ownedIndex := ownedAdapterIndexes[route.InterfaceIndex]
			_, anyAdapterIndex := allAdapterIndexes[route.InterfaceIndex]
			staleAliasRoute := strings.EqualFold(alias, tunInterfaceName) && !anyAdapterIndex
			if !ownedIndex && !staleAliasRoute {
				continue
			}
			key := fmt.Sprintf(
				"%s|%s|%d|%d",
				store,
				strings.ToLower(prefix),
				route.InterfaceIndex,
				route.AddressFamily,
			)
			if _, seen := routeSeen[key]; seen {
				continue
			}
			routeSeen[key] = struct{}{}
			routeTargets = append(routeTargets, tunRouteTarget{
				DestinationPrefix: prefix,
				AddressFamily:     route.AddressFamily,
				InterfaceIndex:    route.InterfaceIndex,
				InterfaceAlias:    alias,
				NextHop:           strings.TrimSpace(route.NextHop),
				PolicyStore:       store,
			})
		}
	}
	appendRoutes(inventory.Routes, "ActiveStore")
	appendRoutes(inventory.PersistentRoutes, "PersistentStore")

	sort.Slice(adapterTargets, func(i, j int) bool {
		if adapterTargets[i].InterfaceIndex != adapterTargets[j].InterfaceIndex {
			return adapterTargets[i].InterfaceIndex < adapterTargets[j].InterfaceIndex
		}
		if adapterTargets[i].InterfaceGUID != adapterTargets[j].InterfaceGUID {
			return adapterTargets[i].InterfaceGUID < adapterTargets[j].InterfaceGUID
		}
		return adapterTargets[i].PNPDeviceID < adapterTargets[j].PNPDeviceID
	})
	sort.Slice(deviceTargets, func(i, j int) bool {
		return strings.ToLower(deviceTargets[i].InstanceID) <
			strings.ToLower(deviceTargets[j].InstanceID)
	})
	sort.Slice(routeTargets, func(i, j int) bool {
		if routeTargets[i].PolicyStore != routeTargets[j].PolicyStore {
			return routeTargets[i].PolicyStore < routeTargets[j].PolicyStore
		}
		left := strings.ToLower(routeTargets[i].DestinationPrefix)
		right := strings.ToLower(routeTargets[j].DestinationPrefix)
		if left != right {
			return left < right
		}
		if routeTargets[i].InterfaceIndex != routeTargets[j].InterfaceIndex {
			return routeTargets[i].InterfaceIndex < routeTargets[j].InterfaceIndex
		}
		return routeTargets[i].AddressFamily < routeTargets[j].AddressFamily
	})
	return tunCleanupTargets{
		Adapters: adapterTargets,
		Devices:  deviceTargets,
		Routes:   routeTargets,
	}
}

func encodeTunCleanupTargets(targets tunCleanupTargets) ([]byte, error) {
	raw, err := json.Marshal(targets)
	if err != nil {
		return nil, err
	}
	encoded := make([]byte, base64.StdEncoding.EncodedLen(len(raw)))
	base64.StdEncoding.Encode(encoded, raw)
	return encoded, nil
}

func canonicalPolicyStore(value string) string {
	switch {
	case strings.EqualFold(strings.TrimSpace(value), "PersistentStore"):
		return "PersistentStore"
	case strings.EqualFold(strings.TrimSpace(value), "ActiveStore"):
		return "ActiveStore"
	default:
		return ""
	}
}

func normalizeGUID(value string) string {
	trimmed := strings.TrimSpace(value)
	trimmed = strings.TrimPrefix(trimmed, "{")
	trimmed = strings.TrimSuffix(trimmed, "}")
	if trimmed == "" {
		return ""
	}
	return strings.ToUpper(trimmed)
}

func normalizeInstanceID(value string) string {
	return strings.ToUpper(strings.TrimSpace(value))
}

func isWintunInstanceID(value string) bool {
	return strings.HasPrefix(normalizeInstanceID(value), `SWD\WINTUN\`)
}

func isOwnedTunDeviceIdentity(instanceID string, names ...string) bool {
	if !isWintunInstanceID(instanceID) {
		return false
	}
	for _, name := range names {
		trimmed := strings.TrimSpace(name)
		if strings.EqualFold(trimmed, tunInterfaceName) ||
			strings.EqualFold(trimmed, singTunDeviceName) {
			return true
		}
	}
	return false
}

func describeTunCleanupTargets(targets tunCleanupTargets) string {
	var parts []string
	for _, adapter := range targets.Adapters {
		parts = append(parts, fmt.Sprintf(
			"adapter %s (ifIndex=%d, pnp=%s)",
			adapter.Name,
			adapter.InterfaceIndex,
			adapter.PNPDeviceID,
		))
	}
	for _, device := range targets.Devices {
		parts = append(parts, fmt.Sprintf(
			"device %s (%s)",
			device.InstanceID,
			device.FriendlyName,
		))
	}
	const maxReportedRoutes = 6
	for index, route := range targets.Routes {
		if index >= maxReportedRoutes {
			parts = append(parts, fmt.Sprintf(
				"... and %d more routes",
				len(targets.Routes)-maxReportedRoutes,
			))
			break
		}
		parts = append(parts, fmt.Sprintf(
			"route %s on ifIndex=%d (%s)",
			route.DestinationPrefix,
			route.InterfaceIndex,
			route.PolicyStore,
		))
	}
	return strings.Join(parts, ", ")
}

func powerShellFailureDetail(result powerShellResult, err error) string {
	var parts []string
	if detail := strings.TrimSpace(result.Stderr); detail != "" {
		parts = append(parts, detail)
	}
	if detail := strings.TrimSpace(result.Stdout); detail != "" {
		parts = append(parts, detail)
	}
	if len(parts) == 0 && err != nil {
		parts = append(parts, err.Error())
	}
	detail := strings.Join(parts, " ")
	if len(detail) > 4096 {
		detail = detail[len(detail)-4096:]
	}
	return detail
}

func runWindowsPowerShell(
	ctx context.Context,
	script string,
	stdin []byte,
) (powerShellResult, error) {
	powerShell, err := resolveWindowsPowerShell()
	if err != nil {
		return powerShellResult{}, err
	}
	command := exec.CommandContext(
		ctx,
		powerShell,
		"-NoProfile",
		"-NonInteractive",
		"-Command",
		script,
	)
	configureProcess(command)
	if len(stdin) > 0 {
		command.Stdin = bytes.NewReader(stdin)
	}
	stdout := &tailBuffer{limit: 32 * 1024}
	stderr := &tailBuffer{limit: 32 * 1024}
	command.Stdout = stdout
	command.Stderr = stderr
	err = command.Run()
	return powerShellResult{
		Stdout: stdout.String(),
		Stderr: stderr.String(),
	}, err
}

func waitForCleanupRetry(ctx context.Context, delay time.Duration) error {
	if delay <= 0 {
		return ctx.Err()
	}
	timer := time.NewTimer(delay)
	defer timer.Stop()
	select {
	case <-ctx.Done():
		return ctx.Err()
	case <-timer.C:
		return nil
	}
}

var networkDeviceClassGUID = &windows.GUID{
	Data1: 0x4d36e972,
	Data2: 0xe325,
	Data3: 0x11ce,
	Data4: [8]byte{0xbf, 0xc1, 0x08, 0x00, 0x2b, 0xe1, 0x03, 0x18},
}

func hasOwnedTunDevice() (bool, error) {
	devices, err := windows.SetupDiGetClassDevsEx(
		networkDeviceClassGUID, "", 0, 0, 0, "",
	)
	if err != nil {
		return false, err
	}
	defer devices.Close()
	for index := 0; ; index++ {
		device, enumErr := devices.EnumDeviceInfo(index)
		if errors.Is(enumErr, windows.ERROR_NO_MORE_ITEMS) {
			return false, nil
		}
		if enumErr != nil {
			continue
		}
		instanceID, idErr := devices.DeviceInstanceID(device)
		if idErr != nil {
			return false, idErr
		}
		if !isWintunInstanceID(instanceID) {
			continue
		}
		var names []string
		for _, property := range []windows.SPDRP{
			windows.SPDRP_FRIENDLYNAME,
			windows.SPDRP_DEVICEDESC,
		} {
			value, propertyErr := devices.DeviceRegistryProperty(device, property)
			if propertyErr != nil {
				continue
			}
			if name, ok := value.(string); ok {
				names = append(names, name)
			}
		}
		if isOwnedTunDeviceIdentity(instanceID, names...) {
			return true, nil
		}
	}
}

func resolveWindowsPowerShell() (string, error) {
	seen := map[string]struct{}{}
	candidates := make([]string, 0, 5)
	for _, root := range []string{os.Getenv("SystemRoot"), os.Getenv("WINDIR")} {
		root = strings.TrimSpace(root)
		if root == "" {
			continue
		}
		candidates = append(candidates,
			filepath.Join(root, "System32", "WindowsPowerShell", "v1.0", "powershell.exe"),
			filepath.Join(root, "Sysnative", "WindowsPowerShell", "v1.0", "powershell.exe"),
		)
	}
	if path, err := exec.LookPath("powershell.exe"); err == nil {
		candidates = append(candidates, path)
	}
	for _, candidate := range candidates {
		candidate = filepath.Clean(candidate)
		key := strings.ToLower(candidate)
		if _, exists := seen[key]; exists {
			continue
		}
		seen[key] = struct{}{}
		info, statErr := os.Stat(candidate)
		if statErr == nil && info.Mode().IsRegular() {
			absolute, absoluteErr := filepath.Abs(candidate)
			if absoluteErr == nil {
				return absolute, nil
			}
		}
	}
	return "", errors.New("Windows PowerShell is unavailable from System32, Sysnative, and PATH")
}
