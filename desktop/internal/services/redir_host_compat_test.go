package services

import (
	"net"
	"testing"
)

func TestConnectivityFakeIPDetectionDoesNotMisclassifyRealIPs(t *testing.T) {
	for _, address := range []string{"203.0.113.7", "8.8.8.8", "2001:db8::1"} {
		if isConnectivityFakeIP(net.ParseIP(address)) {
			t.Fatalf("real IP %s was treated as a connectivity FakeIP", address)
		}
	}
	for _, address := range []string{"198.18.0.7", "198.19.255.254", "fc00::1"} {
		if !isConnectivityFakeIP(net.ParseIP(address)) {
			t.Fatalf("FakeIP %s was not recognized", address)
		}
	}
	got := firstUsableSTUNIP([]net.IP{net.ParseIP("198.18.0.7"), net.ParseIP("203.0.113.7")})
	if got == nil || got.String() != "203.0.113.7" {
		t.Fatalf("real STUN IP after FakeIP = %v", got)
	}
}
