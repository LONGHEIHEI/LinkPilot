package services

import (
	"os"
	"strings"
	"testing"
)

func clearEditionEnv(t *testing.T) {
	t.Helper()
	for _, name := range []string{EditionEnv, "HYPOMUX_EDITION"} {
		t.Setenv(name, "")
		if err := os.Unsetenv(name); err != nil {
			t.Fatal(err)
		}
	}
}

func TestEditionFromEnvironmentCanonicalPriority(t *testing.T) {
	clearEditionEnv(t)
	t.Setenv("LINKPILOT_EDITION", "cpui")
	t.Setenv("HYPOMUX_EDITION", "wails")
	edition, err := EditionFromEnvironment()
	if err != nil || edition != EditionCPUI {
		t.Fatalf("EditionFromEnvironment() = %q, %v; want cpui", edition, err)
	}
}

func TestEditionFromEnvironmentLegacyFallback(t *testing.T) {
	clearEditionEnv(t)
	t.Setenv("HYPOMUX_EDITION", "cpui")
	edition, err := EditionFromEnvironment()
	if err != nil || edition != EditionCPUI {
		t.Fatalf("EditionFromEnvironment() = %q, %v; want legacy cpui fallback", edition, err)
	}
}

func TestEditionFromEnvironmentCanonicalEmptyOverridesLegacy(t *testing.T) {
	clearEditionEnv(t)
	t.Setenv("LINKPILOT_EDITION", "")
	t.Setenv("HYPOMUX_EDITION", "cpui")
	edition, err := EditionFromEnvironment()
	if err != nil || edition != EditionWails {
		t.Fatalf("EditionFromEnvironment() = %q, %v; want Wails default when canonical is explicit empty", edition, err)
	}
}

func TestEditionFromEnvironmentInvalidFailsClosed(t *testing.T) {
	clearEditionEnv(t)
	t.Setenv("LINKPILOT_EDITION", "unknown")
	if _, err := EditionFromEnvironment(); err == nil || !strings.Contains(err.Error(), EditionEnv) {
		t.Fatalf("invalid edition not rejected: %v", err)
	}
}
