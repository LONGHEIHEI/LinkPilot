//go:build windows

package services

import (
	"encoding/json"
	"errors"
	"os"
	"path/filepath"
	"testing"
)

func writeInspectMarker(t *testing.T, path string, snapshot proxySnapshot) []byte {
	t.Helper()
	data, err := json.Marshal(snapshot)
	if err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, data, 0o600); err != nil {
		t.Fatal(err)
	}
	return data
}

func TestInspectSystemProxyOwnedMarkerIsReadOnly(t *testing.T) {
	markerPath := filepath.Join(t.TempDir(), "proxy-owned")
	ownedServer := linkpilotProxyServer(10801, 10800)
	snapshot := proxySnapshot{
		Version:          2,
		State:            "active",
		OwnedServer:      ownedServer,
		OwnedOverride:    systemProxyBypass,
		HasProxyEnable:   true,
		ProxyEnable:      0,
		HasProxyServer:   true,
		ProxyServer:      "user-proxy.example:8080",
		HasProxyOverride: true,
		ProxyOverride:    "localhost",
	}
	before := writeInspectMarker(t, markerPath, snapshot)
	key := &fakeProxyRegistry{values: proxyRegistryValues{
		HasEnable: true, Enable: 1,
		HasServer: true, Server: ownedServer,
		HasOverride: true, Override: systemProxyBypass,
	}}
	result, err := inspectSystemProxyWith(markerPath, key)
	if err != nil {
		t.Fatalf("inspect: %v", err)
	}
	if !result.Supported || !result.Enabled || !result.EndpointMatch ||
		!result.MarkerExists || result.MarkerState != "active" ||
		!result.MarkerMatches || !result.Owned || !result.Repairable {
		t.Fatalf("owned inspection = %+v", result)
	}
	if key.writes != 0 {
		t.Fatalf("inspection wrote registry %d times", key.writes)
	}
	after, err := os.ReadFile(markerPath)
	if err != nil {
		t.Fatal(err)
	}
	if string(after) != string(before) {
		t.Fatal("inspection modified the restore marker")
	}
}

func TestInspectSystemProxyDoesNotClaimUnrelatedProxy(t *testing.T) {
	markerPath := filepath.Join(t.TempDir(), "proxy-owned")
	key := &fakeProxyRegistry{values: proxyRegistryValues{
		HasEnable: true, Enable: 1,
		HasServer: true, Server: "http=127.0.0.1:8080;https=127.0.0.1:8080",
	}}
	result, err := inspectSystemProxyWith(markerPath, key)
	if err != nil {
		t.Fatalf("inspect: %v", err)
	}
	if !result.Supported || !result.Enabled || result.EndpointMatch ||
		result.MarkerExists || result.MarkerState != "none" ||
		result.Owned || result.Repairable {
		t.Fatalf("unrelated proxy inspection = %+v", result)
	}
	if key.writes != 0 {
		t.Fatal("unrelated proxy inspection wrote registry")
	}
}

func TestInspectSystemProxyEndpointMatchWithoutMarkerIsNotOwned(t *testing.T) {
	markerPath := filepath.Join(t.TempDir(), "proxy-owned")
	key := &fakeProxyRegistry{values: proxyRegistryValues{
		HasEnable: true, Enable: 1,
		HasServer: true, Server: linkpilotProxyServer(10801, 10800),
	}}
	result, err := inspectSystemProxyWith(markerPath, key)
	if err != nil {
		t.Fatalf("inspect: %v", err)
	}
	if !result.Enabled || !result.EndpointMatch || result.MarkerExists ||
		result.MarkerState != "none" || result.Owned || result.Repairable {
		t.Fatalf("markerless inspection = %+v", result)
	}
}

func TestInspectSystemProxyCorruptMarkerOwnershipUsesStrictEndpoint(t *testing.T) {
	cases := []struct {
		name      string
		server    string
		wantOwned bool
	}{
		{name: "linkpilot endpoint", server: linkpilotProxyServer(10801, 10800), wantOwned: true},
		{name: "unrelated endpoint", server: "http=127.0.0.1:8888", wantOwned: false},
	}
	for _, test := range cases {
		t.Run(test.name, func(t *testing.T) {
			markerPath := filepath.Join(t.TempDir(), "proxy-owned")
			if err := os.WriteFile(markerPath, []byte("{not json"), 0o600); err != nil {
				t.Fatal(err)
			}
			key := &fakeProxyRegistry{values: proxyRegistryValues{
				HasEnable: true, Enable: 1,
				HasServer: true, Server: test.server,
			}}
			result, err := inspectSystemProxyWith(markerPath, key)
			if err != nil {
				t.Fatalf("inspect: %v", err)
			}
			if result.MarkerState != "corrupt" || !result.MarkerExists ||
				result.Owned != test.wantOwned || result.Repairable != test.wantOwned {
				t.Fatalf("corrupt inspection = %+v", result)
			}
		})
	}
}

func TestInspectSystemProxyDetectsMarkerMismatchAndInvalidStates(t *testing.T) {
	ownedServer := linkpilotProxyServer(10801, 10800)
	cases := []struct {
		name      string
		marker    func(proxySnapshot) proxySnapshot
		current   proxyRegistryValues
		wantState string
		wantMatch bool
		wantOwned bool
	}{
		{
			name:   "user changed proxy after active marker",
			marker: func(s proxySnapshot) proxySnapshot { return s },
			current: proxyRegistryValues{
				HasEnable: true, Enable: 1,
				HasServer: true, Server: "user-proxy.example:8080",
				HasOverride: true, Override: systemProxyBypass,
			},
			wantState: "active",
			wantMatch: false,
			wantOwned: false,
		},
		{
			name: "restoring marker without restore_from",
			marker: func(s proxySnapshot) proxySnapshot {
				s.State = "restoring"
				s.RestoreFrom = nil
				return s
			},
			current: proxyRegistryValues{
				HasEnable: true, Enable: 1,
				HasServer: true, Server: ownedServer,
				HasOverride: true, Override: systemProxyBypass,
			},
			wantState: "invalid",
			wantMatch: false,
			wantOwned: false,
		},
		{
			name: "legacy marker",
			marker: func(s proxySnapshot) proxySnapshot {
				s.Version = 0
				s.State = ""
				s.OwnedServer = ""
				s.OwnedOverride = ""
				return s
			},
			current: proxyRegistryValues{
				HasEnable: true, Enable: 1,
				HasServer: true, Server: ownedServer,
				HasOverride: true, Override: legacySystemProxyBypass,
			},
			wantState: "legacy",
			wantMatch: true,
			wantOwned: true,
		},
	}
	for _, test := range cases {
		t.Run(test.name, func(t *testing.T) {
			markerPath := filepath.Join(t.TempDir(), "proxy-owned")
			snapshot := proxySnapshot{
				Version:          2,
				State:            "active",
				OwnedServer:      ownedServer,
				OwnedOverride:    systemProxyBypass,
				HasProxyEnable:   true,
				ProxyEnable:      0,
				HasProxyServer:   true,
				ProxyServer:      "original.example:8080",
				HasProxyOverride: true,
				ProxyOverride:    "localhost",
			}
			writeInspectMarker(t, markerPath, test.marker(snapshot))
			key := &fakeProxyRegistry{values: test.current}
			result, err := inspectSystemProxyWith(markerPath, key)
			if err != nil {
				t.Fatalf("inspect: %v", err)
			}
			if !result.MarkerExists || result.MarkerState != test.wantState ||
				result.MarkerMatches != test.wantMatch || result.Owned != test.wantOwned ||
				result.Repairable != test.wantOwned {
				t.Fatalf("inspection = %+v", result)
			}
			if key.writes != 0 {
				t.Fatal("inspection wrote registry")
			}
		})
	}
}

func TestInspectSystemProxyReadErrors(t *testing.T) {
	markerPath := filepath.Join(t.TempDir(), "proxy-owned")
	key := &fakeProxyRegistry{readErr: errors.New("access denied")}
	if _, err := inspectSystemProxyWith(markerPath, key); err == nil {
		t.Fatal("registry read error ignored")
	}

	markerDir := t.TempDir()
	key = &fakeProxyRegistry{}
	if _, err := inspectSystemProxyWith(markerDir, key); err == nil {
		t.Fatal("marker read error ignored")
	}
}

func TestLinkpilotProxyIdentityStrictPattern(t *testing.T) {
	valid := linkpilotProxyServer(10801, 10800)
	if !linkpilotProxyServerPattern.MatchString(valid) {
		t.Fatalf("generated server %q rejected", valid)
	}
	for _, invalid := range []string{
		"http=127.0.0.1:10801",
		"http=localhost:10801;https=localhost:10801;socks=localhost:10800",
		"http=127.0.0.1:10801;https=127.0.0.1:10801;socks=127.0.0.1:10800;extra=1",
		"http=127.0.0.1:10801;https=127.0.0.1:10801;socks=127.0.0.1:",
		" http=127.0.0.1:10801;https=127.0.0.1:10801;socks=127.0.0.1:10800",
	} {
		if linkpilotProxyServerPattern.MatchString(invalid) {
			t.Fatalf("unrelated server %q accepted as LinkPilot-owned", invalid)
		}
	}
}
