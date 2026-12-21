package services

import "testing"

func TestIsLinkPilotManagedAdapter(t *testing.T) {
	tests := map[string]bool{
		"LinkPilot-Tun":   true,
		" linkpilot-tun ": true,
		"WLAN":            false,
		"Other TUN":       false,
	}
	for name, expected := range tests {
		if actual := isLinkPilotManagedAdapter(name); actual != expected {
			t.Fatalf("isLinkPilotManagedAdapter(%q) = %v; want %v", name, actual, expected)
		}
	}
}
