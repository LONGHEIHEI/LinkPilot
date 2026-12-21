package services

import (
	"encoding/json"
	"os"
	"path/filepath"
	"testing"
)

func TestDNSModeSettingsDefaultsCompatibilityAndValidation(t *testing.T) {
	t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
	service := NewSettingsService()
	if service.Get().DNSMode != DNSModeFakeIP {
		t.Fatalf("fresh install dns_mode = %q, want fakeip", service.Get().DNSMode)
	}
	if DefaultSettings().DNSMode != DNSModeFakeIP {
		t.Fatalf("default dns_mode = %q", DefaultSettings().DNSMode)
	}

	next := service.Get()
	next.DNSMode = " REDIR-HOST "
	saved, err := service.UpdateFields(next, []string{"dns_mode"})
	if err != nil {
		t.Fatal(err)
	}
	if saved.DNSMode != DNSModeRedirHost || NewSettingsService().Get().DNSMode != DNSModeRedirHost {
		t.Fatalf("dns_mode was not normalized and persisted: %+v", saved)
	}

	// A partial update with an empty value, and a legacy full write that omits
	// the field, must not reset an explicit redir-host selection.
	saved, err = service.UpdateFields(AppSettings{DNSMode: ""}, []string{"dns_mode"})
	if err != nil || saved.DNSMode != DNSModeRedirHost {
		t.Fatalf("empty partial update reset dns_mode: %+v %v", saved, err)
	}
	legacy := service.Get()
	legacy.DNSMode = ""
	saved, err = service.Update(legacy)
	if err != nil || saved.DNSMode != DNSModeRedirHost {
		t.Fatalf("legacy full update reset dns_mode: %+v %v", saved, err)
	}

	before, _ := os.ReadFile(service.path)
	if _, err := service.UpdateFields(AppSettings{DNSMode: "invalid"}, []string{"dns_mode"}); err == nil {
		t.Fatal("invalid dns_mode accepted")
	}
	after, _ := os.ReadFile(service.path)
	if string(before) != string(after) || service.Get().DNSMode != DNSModeRedirHost {
		t.Fatal("rejected dns_mode changed persisted or in-memory settings")
	}
	invalid := DefaultSettings()
	invalid.DNSMode = "invalid"
	if err := validateSettings(invalid); err == nil {
		t.Fatal("validateSettings accepted invalid dns_mode")
	}

	// Older settings files and corrupted values fall back to fakeip.
	path := filepath.Join(settingsDirectory(), "settings.json")
	for _, body := range []string{`{}`, `{"dns_mode":""}`, `{"dns_mode":"bogus"}`} {
		if err := os.WriteFile(path, []byte(body), 0o600); err != nil {
			t.Fatal(err)
		}
		if got := NewSettingsService().Get().DNSMode; got != DNSModeFakeIP {
			t.Fatalf("settings %s loaded dns_mode %q, want fakeip", body, got)
		}
	}

	migrated, err := migrateLegacySettings([]byte(`{"run_mode":"tun"}`))
	if err != nil {
		t.Fatal(err)
	}
	if migrated.DNSMode != DNSModeFakeIP {
		t.Fatalf("legacy migration dns_mode = %q", migrated.DNSMode)
	}
}

func TestDNSModeLegacyRollbackDefaultsToFakeIP(t *testing.T) {
	t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
	fields := map[string]any{}
	data, _ := json.Marshal(DefaultSettings())
	if err := json.Unmarshal(data, &fields); err != nil {
		t.Fatal(err)
	}
	delete(fields, "dns_mode")
	legacy, _ := json.Marshal(fields)
	backup := filepath.Join(settingsDirectory(), "backup.json")
	if err := os.WriteFile(backup, legacy, 0o600); err != nil {
		t.Fatal(err)
	}
	service := NewSettingsService()
	next := service.Get()
	next.DNSMode = DNSModeRedirHost
	if _, err := service.UpdateFields(next, []string{"dns_mode"}); err != nil {
		t.Fatal(err)
	}
	service.migration = ConfigMigrationStatus{Applied: true, BackupPath: backup}
	rolledBack, err := service.RollbackLegacyMigration()
	if err != nil || rolledBack.DNSMode != DNSModeFakeIP {
		t.Fatalf("legacy rollback = %#v, %v", rolledBack, err)
	}
}
