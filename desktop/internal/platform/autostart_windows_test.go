//go:build windows

package platform

import (
	"os"
	"path/filepath"
	"testing"
)

func TestAutostartExecutableResolvesCPUIUI(t *testing.T) {
	dir := t.TempDir()
	backend := filepath.Join(dir, "linkpilot-backend.exe")
	ui := filepath.Join(dir, "linkpilot-ui.exe")
	if err := os.WriteFile(backend, []byte("x"), 0o600); err != nil {
		t.Fatal(err)
	}
	if got := autostartExecutable(backend); got != backend {
		t.Fatalf("missing UI fallback = %q, want %q", got, backend)
	}
	if err := os.WriteFile(ui, []byte("x"), 0o600); err != nil {
		t.Fatal(err)
	}
	if got := autostartExecutable(backend); got != ui {
		t.Fatalf("backend autostart target = %q, want %q", got, ui)
	}
	legacy := filepath.Join(dir, "linkpilot.exe")
	if got := autostartExecutable(legacy); got != legacy {
		t.Fatalf("non-CPUI executable changed: got %q, want %q", got, legacy)
	}
}

func TestAutostartCommandQuotesCustomInstallPath(t *testing.T) {
	executable := `D:\My Apps\LinkPilot 测试\linkpilot.exe`
	want := `"D:\My Apps\LinkPilot 测试\linkpilot.exe" --silent`
	if got := autostartCommand(executable); got != want {
		t.Fatalf("autostart command = %q, want %q", got, want)
	}
}

func TestAutostartCommandRejectsStaleInstallPath(t *testing.T) {
	current := `D:\Current\linkpilot.exe`
	if autostartCommandMatches(`"C:\Old\linkpilot.exe" --silent`, current) {
		t.Fatal("a Run entry pointing at a removed installation was reported enabled")
	}
	if !autostartCommandMatches(`"d:\current\LINKPILOT.EXE" --silent`, current) {
		t.Fatal("Windows path casing should not change autostart state")
	}
}

func TestStartupApprovalDisabledState(t *testing.T) {
	if startupApprovalAllows([]byte{3, 0, 0, 0}) {
		t.Fatal("Task Manager disabled entry was reported enabled")
	}
	if !startupApprovalAllows([]byte{2, 0, 0, 0}) {
		t.Fatal("Task Manager enabled entry was reported disabled")
	}
	if !startupApprovalAllows(nil) {
		t.Fatal("missing Task Manager approval should default to enabled")
	}
}

func TestAutostartValuesCoverOnlyCanonical(t *testing.T) {
	if autostartValueName != "LinkPilot" {
		t.Fatalf("canonical autostart value = %q, want LinkPilot", autostartValueName)
	}
	if len(autostartValueNames) != 1 || autostartValueNames[0] != "LinkPilot" {
		t.Fatalf("unexpected autostart cleanup values: %q", autostartValueNames)
	}
	for _, name := range autostartValueNames {
		if name == "HypoMux" {
			t.Fatal("autostart cleanup must not include HypoMux")
		}
	}
}
