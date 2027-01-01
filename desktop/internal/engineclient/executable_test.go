package engineclient

import (
	"os"
	"path/filepath"
	"testing"
)

func writeFakeEngine(t *testing.T, path string) {
	t.Helper()
	if err := os.WriteFile(path, []byte("fake engine"), 0o700); err != nil {
		t.Fatal(err)
	}
}

func TestResolveExecutableExplicitOverrideIsAuthoritative(t *testing.T) {
	fallbackDir := t.TempDir()
	fallback := filepath.Join(fallbackDir, "linkpilot-engine.exe")
	writeFakeEngine(t, fallback)
	t.Chdir(fallbackDir)

	missing := filepath.Join(t.TempDir(), "missing-linkpilot-engine.exe")
	t.Setenv("LINKPILOT_ENGINE_PATH", missing)

	if got, err := ResolveExecutable(); err == nil {
		t.Fatalf("ResolveExecutable() = %q, want error for missing explicit override", got)
	}
}

func TestResolveExecutableUsesExplicitExistingPath(t *testing.T) {
	configured := filepath.Join(t.TempDir(), "custom-engine.exe")
	writeFakeEngine(t, configured)
	t.Setenv("LINKPILOT_ENGINE_PATH", configured)

	got, err := ResolveExecutable()
	if err != nil {
		t.Fatal(err)
	}
	if got != configured {
		t.Fatalf("ResolveExecutable() = %q, want %q", got, configured)
	}
}

func TestResolveExecutableEmptyCanonicalOverrideDisablesFallback(t *testing.T) {
	fallbackDir := t.TempDir()
	fallback := filepath.Join(fallbackDir, "linkpilot-engine.exe")
	writeFakeEngine(t, fallback)
	t.Chdir(fallbackDir)

	t.Setenv("LINKPILOT_ENGINE_PATH", "")
	t.Setenv("HYPOMUX_ENGINE_PATH", fallback)

	if got, err := ResolveExecutable(); err == nil {
		t.Fatalf("ResolveExecutable() = %q, want error for empty explicit override", got)
	}
}
