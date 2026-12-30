package main

import (
	"io"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestRunNativeHelperRejectsUnknownAndMalformedUpdateArgs(t *testing.T) {
	if code, handled := runNativeHelper(nil); handled || code != 0 {
		t.Fatalf("empty args handled=%t code=%d", handled, code)
	}
	if code, handled := runNativeHelper([]string{"--unknown-helper"}); handled || code != 0 {
		t.Fatalf("unknown helper handled=%t code=%d", handled, code)
	}
	// Malformed helper arguments must fail before touching any file or network.
	if code, handled := runNativeHelper([]string{"--run-update"}); !handled || code != 2 {
		t.Fatalf("missing update args handled=%t code=%d", handled, code)
	}
}

func TestRunNativeHelperCleanupLocalDoHIsNoOpWithoutState(t *testing.T) {
	dir := t.TempDir()
	t.Setenv("LINKPILOT_DATA_DIR", dir)
	// Always pass an explicit data dir in tests: omitting it makes the elevated
	// helper target the live interactive desktop user's profile/hive, which may
	// differ from the account running tests.
	if code, handled := runNativeHelper([]string{"--cleanup-local-doh", "--data-dir", dir}); !handled || code != 0 {
		t.Fatalf("cleanup-local-doh handled=%t code=%d", handled, code)
	}
	if _, err := os.Stat(dir); err != nil {
		t.Fatalf("cleanup-local-doh unexpectedly removed test data dir: %v", err)
	}
}

func TestRunNativeHelperCleanupLocalDoHPropagatesFailureAndRetainsState(t *testing.T) {
	dir := t.TempDir()
	if err := os.WriteFile(filepath.Join(dir, "local_doh_chrome_policy.json"), []byte("{not-json"), 0o600); err != nil {
		t.Fatal(err)
	}
	certDir := filepath.Join(dir, "local_doh")
	if err := os.MkdirAll(certDir, 0o700); err != nil {
		t.Fatal(err)
	}
	marker := filepath.Join(certDir, "root_ca.der")
	if err := os.WriteFile(marker, []byte("certificate"), 0o600); err != nil {
		t.Fatal(err)
	}
	if code, handled := runNativeHelper([]string{"--cleanup-local-doh", "--data-dir", dir}); !handled || code != 1 {
		t.Fatalf("failed cleanup-local-doh handled=%t code=%d, want handled exit 1", handled, code)
	}
	if _, err := os.Stat(marker); err != nil {
		t.Fatalf("generated certificate was removed despite cleanup failure: %v", err)
	}
	if code, handled := runNativeHelper([]string{"--cleanup-local-doh", "--unknown"}); !handled || code != 2 {
		t.Fatalf("invalid cleanup-local-doh args handled=%t code=%d, want handled exit 2", handled, code)
	}
}

func TestRunRejectsInvalidEditionBeforeStartingServices(t *testing.T) {
	t.Setenv("LINKPILOT_EDITION", "inno")
	if code := run(strings.NewReader(""), io.Discard, io.Discard); code != 2 {
		t.Fatalf("invalid edition exit code = %d", code)
	}
}
