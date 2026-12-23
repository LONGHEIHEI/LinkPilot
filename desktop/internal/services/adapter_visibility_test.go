package services

import (
	"os"
	"path/filepath"
	"testing"
)

func TestVirtualAdapterClassification(t *testing.T) {
	for _, tc := range []struct {
		name, description string
		virtual           bool
	}{
		{"Ethernet 2", "VMware Virtual Ethernet Adapter for VMnet8", true},
		{"Renamed", "Hyper-V Virtual Ethernet Adapter", true},
		{"vEthernet (Default Switch)", "", true},
		{"Ethernet", "VirtualBox Host-Only Ethernet Adapter", true},
		{"vEthernet (WSL)", "Hyper-V Virtual Ethernet Adapter", true},
		{"Work", "WireGuard Tunnel", true},
		{"Wintun", "Wintun Userspace Tunnel", true},
		{"TAP", "TAP Adapter V9", true},
		{"TUN", "TUN Adapter", true},
		{"VPN", "TAP-Windows Adapter V9", true},
		{"Cisco", "Cisco AnyConnect Secure Mobility Client Virtual Miniport Adapter for Windows", true},
		{"OpenVPN", "OpenVPN Data Channel Offload", true},
		{"Corporate VPN", "Contoso VPN Client", true},
		{"Loopback", "Microsoft KM-TEST Loopback Adapter", true},
		{"Bluetooth", "Bluetooth Device (Personal Area Network)", true},
		{"蓝牙网络", "Bluetooth PAN", true},
		{"Renamed", "Meta Tunnel", true},
		{"Mihomo", "", true},
		{"Clash", "", true},
		{"Radmin VPN", "", true},
		{"Ethernet 3", "Famatech Radmin VPN Ethernet Adapter", true},
		{"rAdMiN vPn", "", true},
		{"Teredo Tunneling Pseudo-Interface", "", true},
		{"Renamed", "Microsoft Teredo Tunneling Adapter", true},
		{"Renamed", "Microsoft ISATAP Adapter", true},
		{"Renamed", "Microsoft 6to4 Adapter", true},
		{"以太网", "Realtek PCIe GbE Family Controller", false},
		{"WLAN", "Intel(R) Wi-Fi 6 AX201 160MHz", false},
		{"USB Ethernet", "Remote NDIS based Internet Sharing Device", false},
		{"VirtIO", "Red Hat VirtIO Ethernet Adapter", false},
		{"Unknown", "", false},
	} {
		if got := isVirtualAdapter(tc.name, tc.description); got != tc.virtual {
			t.Errorf("%q / %q: virtual=%t", tc.name, tc.description, got)
		}
	}
}

func TestHideVirtualAdaptersDefaultsAndPersistence(t *testing.T) {
	t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
	if !DefaultSettings().HideVirtualAdapters {
		t.Fatal("fresh default should hide virtual adapters")
	}
	path := filepath.Join(settingsDirectory(), "settings.json")
	if err := os.WriteFile(path, []byte(`{"mode":"proxy","socks_port":10800,"http_port":10801}`), 0600); err != nil {
		t.Fatal(err)
	}
	s := NewSettingsService()
	if !s.Get().HideVirtualAdapters {
		t.Fatal("older settings did not get the default")
	}
	next := s.Get()
	next.HideVirtualAdapters = false
	if _, err := s.Update(next); err != nil {
		t.Fatal(err)
	}
	if NewSettingsService().Get().HideVirtualAdapters {
		t.Fatal("explicit false did not persist")
	}
	reloaded := NewSettingsService().Get()
	reloaded.HideVirtualAdapters = true
	if got, err := NewSettingsService().UpdateFields(reloaded, []string{"hide_virtual_adapters"}); err != nil || !got.HideVirtualAdapters {
		t.Fatalf("toggle on failed: %+v %v", got, err)
	}
	if !NewSettingsService().Get().HideVirtualAdapters {
		t.Fatal("explicit true did not persist")
	}
}
