package services

import (
	"reflect"
	"testing"
)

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

func TestAppendUniqueAddress(t *testing.T) {
	var addresses []string
	for _, value := range []string{"10.0.0.143", " ", "10.0.0.143", "fe80::1"} {
		addresses = appendUniqueAddress(addresses, value)
	}
	want := []string{"10.0.0.143", "fe80::1"}
	if !reflect.DeepEqual(addresses, want) {
		t.Fatalf("appendUniqueAddress = %#v; want %#v", addresses, want)
	}
}
