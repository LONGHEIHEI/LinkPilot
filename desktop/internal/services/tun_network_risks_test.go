package services

import (
	"strings"
	"testing"
)

func TestForeignVirtualAdapterClassificationExcludesSystemAdapters(t *testing.T) {
	for _, tc := range []struct {
		name, description string
		wantRisk          bool
	}{
		{"vEthernet (FSE HostVnic)", "Hyper-V Virtual Ethernet Container Adapter", false},
		{"vEthernet (Default Switch)", "Hyper-V Virtual Ethernet Adapter", false},
		{"vEthernet (WSL)", "Hyper-V Virtual Ethernet Adapter", false},
		{"vEthernet (External)", "Hyper-V Virtual Ethernet Adapter #2", false},
		{"Local Area Connection* 1", "Microsoft Wi-Fi Direct Virtual Adapter #2", false},
		{"Local Area Connection* 2", "Microsoft Hosted Network Virtual Adapter", false},
		{"Wireless Network Connection", "Microsoft Virtual WiFi Miniport Adapter", false},
		{"Teredo Tunneling Pseudo-Interface", "", false},
		{"6to4 Adapter", "", false},
		{"6to4 Adapter", "Microsoft 6to4 Adapter", false},
		{"isatap", "Microsoft ISATAP Adapter", false},
		{"LinkPilot-Tun", "Wintun Userspace Tunnel", false},
		{"Ethernet", "Red Hat VirtIO Ethernet Adapter", false},
		{"Renamed Hyper-V", "WireGuard Tunnel", true},
		{"Teredo Tunneling Pseudo-Interface", "WireGuard Tunnel", true},
		{"Hyper-V Virtual Ethernet Adapter", "VMware Virtual Ethernet Adapter for VMnet8", true},
		{"WireGuard", "WireGuard Tunnel", true},
		{"VPN", "TAP-Windows Adapter V9", true},
		{"Tailscale", "Tailscale Tunnel", true},
		{"Ethernet 2", "VMware Virtual Ethernet Adapter for VMnet8", true},
		{"Ethernet 3", "VirtualBox Host-Only Ethernet Adapter", true},
		{"Mihomo", "Wintun Userspace Tunnel", true},
		{"vgate0", "", true},
		{"Game VPN Accelerator", "", true},
		{"", "", false},
	} {
		t.Run(tc.name+" / "+tc.description, func(t *testing.T) {
			risks, _ := activeForeignAdapterRisks([]inspectedNetworkAdapter{{
				Name: tc.name, Description: tc.description,
			}})
			if (len(risks) > 0) != tc.wantRisk {
				t.Fatalf("risks = %v, wantRisk=%t", risks, tc.wantRisk)
			}
			if tc.wantRisk && (!strings.Contains(risks[0], tc.name) || !strings.Contains(risks[0], tc.description)) {
				t.Fatalf("risk lost adapter identity: %v", risks)
			}
		})
	}
}

func TestPreflightNetworkRisksKeepsIcsCheckUnlessHyperVExplainsIt(t *testing.T) {
	hyperV := []inspectedNetworkAdapter{{
		Name: "vEthernet (Default Switch)", Description: "Hyper-V Virtual Ethernet Adapter",
	}}
	thirdParty := []inspectedNetworkAdapter{{Name: "VPN", Description: "WireGuard Tunnel"}}

	if risks := preflightNetworkRisks(hyperV, nil, true); len(risks) != 0 {
		t.Fatalf("Hyper-V Default Switch and ICS should not alert: %v", risks)
	}
	if risks := preflightNetworkRisks(hyperV, []string{"IPv4 forwarding enabled: Ethernet"}, true); len(risks) != 1 ||
		risks[0] != "IPv4 forwarding enabled: Ethernet" {
		t.Fatalf("Hyper-V suppression hid other evidence: %v", risks)
	}
	if risks := preflightNetworkRisks(nil, nil, true); len(risks) != 1 || risks[0] != icsServiceRisk {
		t.Fatalf("ICS check without Hyper-V was lost: %v", risks)
	}
	if risks := preflightNetworkRisks(thirdParty, nil, true); len(risks) != 2 ||
		!strings.Contains(risks[0], "WireGuard Tunnel") || risks[1] != icsServiceRisk {
		t.Fatalf("third-party adapter or ICS evidence was lost: %v", risks)
	}
}
