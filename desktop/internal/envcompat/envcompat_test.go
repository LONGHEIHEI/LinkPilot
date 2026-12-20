package envcompat

import (
	"os"
	"testing"
)

func unsetForTest(name string) error {
	return os.Unsetenv(name)
}

func TestLookupPrefersCanonicalNameOverLegacy(t *testing.T) {
	t.Setenv("LINKPILOT_EDITION", "cpui")
	t.Setenv("HYPOMUX_EDITION", "wails")
	value, ok := Lookup("EDITION")
	if !ok || value != "cpui" {
		t.Fatalf("Lookup(EDITION) = %q, %v; want canonical value", value, ok)
	}
	if got := Getenv("EDITION"); got != "cpui" {
		t.Fatalf("Getenv(EDITION) = %q; want canonical value", got)
	}
}

func TestLookupFallsBackToLegacyName(t *testing.T) {
	t.Setenv("LINKPILOT_TEST_ONLY_LEGACY", "")
	if err := unsetForTest("LINKPILOT_TEST_ONLY_LEGACY"); err != nil {
		t.Fatal(err)
	}
	t.Setenv("HYPOMUX_TEST_ONLY_LEGACY", "legacy-value")
	value, ok := Lookup("TEST_ONLY_LEGACY")
	if !ok || value != "legacy-value" {
		t.Fatalf("Lookup fallback = %q, %v; want legacy value", value, ok)
	}
}

func TestLookupCanonicalEmptyStillWinsOverLegacy(t *testing.T) {
	t.Setenv("LINKPILOT_TEST_EMPTY", "")
	t.Setenv("HYPOMUX_TEST_EMPTY", "legacy-value")
	value, ok := Lookup("TEST_EMPTY")
	if !ok || value != "" {
		t.Fatalf("Lookup empty canonical = %q, %v; want explicit empty canonical", value, ok)
	}
}

func TestLookupUnsetReturnsFalse(t *testing.T) {
	if err := unsetForTest("LINKPILOT_TEST_UNSET"); err != nil {
		t.Fatal(err)
	}
	if err := unsetForTest("HYPOMUX_TEST_UNSET"); err != nil {
		t.Fatal(err)
	}
	if value, ok := Lookup("TEST_UNSET"); ok || value != "" {
		t.Fatalf("Lookup unset = %q, %v; want missing", value, ok)
	}
}
