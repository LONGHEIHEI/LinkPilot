package services

import (
	"os"
	"path/filepath"
	"testing"
)

func TestHypoMuxConfigIsNotImportedIntoLinkPilot(t *testing.T) {
	home := t.TempDir()
	t.Setenv("USERPROFILE", home)
	t.Setenv("HOME", home)
	t.Setenv("LINKPILOT_DATA_DIR", "")
	legacyDir := filepath.Join(home, ".hypomux")
	legacyPath := filepath.Join(legacyDir, "config.json")
	legacyData := []byte(`{"run_mode":"tun","socks_port":13080,"http_port":13081}`)
	if err := os.MkdirAll(legacyDir, 0700); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(legacyPath, legacyData, 0o600); err != nil {
		t.Fatal(err)
	}

	service := NewSettingsService()
	if err := service.StartupError(); err != nil {
		t.Fatalf("legacy HypoMux file must not block LinkPilot startup: %v", err)
	}
	wantPath := filepath.Join(home, ".linkpilot", "settings.json")
	if service.ConfigPath() != wantPath {
		t.Fatalf("ConfigPath() = %q, want LinkPilot path %q", service.ConfigPath(), wantPath)
	}
	if service.StartupErrorPath() != wantPath {
		t.Fatalf("StartupErrorPath() = %q, want %q", service.StartupErrorPath(), wantPath)
	}
	defaults := DefaultSettings()
	if got := service.Get(); got.SOCKSPort != defaults.SOCKSPort || got.HTTPPort != defaults.HTTPPort {
		t.Fatalf("HypoMux config was imported into LinkPilot defaults: %+v", got)
	}

	if _, err := service.Update(defaults); err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(wantPath); err != nil {
		t.Fatalf("LinkPilot settings were not written to its namespace: %v", err)
	}
	for _, name := range []string{"settings.before-legacy-migration.json", "legacy-data-migration.json"} {
		if _, err := os.Stat(filepath.Join(home, ".linkpilot", name)); !os.IsNotExist(err) {
			t.Fatalf("unexpected legacy migration artifact %s: %v", name, err)
		}
	}
	after, err := os.ReadFile(legacyPath)
	if err != nil || string(after) != string(legacyData) {
		t.Fatal("LinkPilot modified the HypoMux config file")
	}
}
