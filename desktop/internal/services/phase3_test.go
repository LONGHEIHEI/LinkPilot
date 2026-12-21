package services

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func TestSettingsAutostartCacheAndRevision(t *testing.T) {
	t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
	service := NewSettingsService()
	calls := 0
	enabled := false
	service.autostartEnabled = func() (bool, error) {
		calls++
		return enabled, nil
	}

	if got := service.Get(); got.Autostart {
		t.Fatal("autostart should start disabled")
	}
	if got := service.Get(); got.Autostart {
		t.Fatal("cached autostart should stay disabled")
	}
	if calls != 1 {
		t.Fatalf("expected one registry read within cache TTL, got %d", calls)
	}
	revision := service.Revision()
	if service.Mode() != DefaultSettings().Mode {
		t.Fatalf("unexpected mode from Mode(): %q", service.Mode())
	}
	if calls != 1 {
		t.Fatalf("Mode() must not touch the autostart registry, calls=%d", calls)
	}

	// Simulate an external registry edit after the cache window expires.
	enabled = true
	service.autostartMu.Lock()
	service.autostartChecked = time.Now().Add(-autostartCacheTTL - time.Second)
	service.autostartMu.Unlock()
	if got := service.Get(); !got.Autostart {
		t.Fatal("expired cache did not observe external autostart change")
	}
	if service.Revision() <= revision {
		t.Fatal("observed autostart change did not bump settings revision")
	}
}

func TestAppearanceStateKeyAndCacheInvalidation(t *testing.T) {
	dir := t.TempDir()
	t.Setenv("LINKPILOT_DATA_DIR", dir)
	service := NewAppearanceService()
	path := filepath.Join(dir, "appearance.json")
	if err := os.WriteFile(path, []byte(`{"version":1,"settings":{"preset":"one"}}`), 0o600); err != nil {
		t.Fatal(err)
	}
	key := service.StateKey()
	payload, err := service.Load()
	if err != nil {
		t.Fatal(err)
	}
	if payload == "" || service.StateKey() != key {
		t.Fatalf("unexpected initial appearance state: key=%q payload=%q", key, payload)
	}
	// Repeated Load on unchanged files returns the cached payload.
	again, err := service.Load()
	if err != nil || again != payload {
		t.Fatalf("cached load mismatch: %q vs %q (%v)", again, payload, err)
	}

	// External rewrite invalidates the cache and changes the cheap state key.
	if err := os.WriteFile(path, []byte(`{"version":1,"settings":{"preset":"two","extra":true}}`), 0o600); err != nil {
		t.Fatal(err)
	}
	if service.StateKey() == key {
		t.Fatal("state key did not change after external appearance rewrite")
	}
	updated, err := service.Load()
	if err != nil {
		t.Fatal(err)
	}
	if updated == payload || !strings.Contains(updated, "two") {
		t.Fatalf("load did not observe external appearance rewrite: %q", updated)
	}

	// Save bumps revision/state immediately and returns the new payload.
	saved, err := service.Save(`{"preset":"three","material":"mica"}`)
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(saved, "mica") || service.StateKey() == key {
		t.Fatalf("save did not update appearance state: %q", saved)
	}
	loaded, err := service.Load()
	if err != nil || loaded != saved {
		t.Fatalf("cache after save mismatch: %q vs %q (%v)", loaded, saved, err)
	}
}

func TestDiagnosticsRevisionAdvancesOnRun(t *testing.T) {
	service := newTestDiagnostics(t, &fakeDiagnosticProbe{
		icmp:  icmpProbeResult{Status: "available", Sent: 5, Received: 5},
		tcpOK: true, tlsOK: true, tcpDetail: "ok",
	})
	before := service.Revision()
	if _, err := service.Run([]string{"ethernet"}); err != nil {
		t.Fatal(err)
	}
	if service.Revision() <= before {
		t.Fatalf("diagnostics run did not bump revision: before=%d after=%d", before, service.Revision())
	}
}
