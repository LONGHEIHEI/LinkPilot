//go:build windows

package setup

import (
	"bytes"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestNormalizeLayout(t *testing.T) {
	for input, want := range map[string]string{
		"":       LayoutWails,
		"wails":  LayoutWails,
		"WAILS":  LayoutWails,
		" cpui ": LayoutCPUI,
		"CPUI":   LayoutCPUI,
	} {
		got, err := normalizeLayout(input)
		if err != nil || got != want {
			t.Fatalf("normalizeLayout(%q) = %q, %v; want %q", input, got, err, want)
		}
	}
	if _, err := normalizeLayout("inno"); err == nil || !strings.Contains(err.Error(), "invalid installer layout") {
		t.Fatalf("unknown layout accepted: %v", err)
	}
	var out bytes.Buffer
	if code := Run([]string{"begin", "--layout", "inno"}, &out); code != 2 || !strings.Contains(out.String(), "invalid installer layout") {
		t.Fatalf("Run invalid layout = %d %q", code, out.String())
	}
}

func writePayload(t *testing.T, dir string, names ...string) {
	t.Helper()
	if err := os.MkdirAll(dir, 0700); err != nil {
		t.Fatal(err)
	}
	for _, name := range names {
		mustWrite(t, filepath.Join(dir, name), "fixture-"+name)
	}
}

func TestCPUIMakePlanInstallsDesktopBackendAndCore(t *testing.T) {
	root := t.TempDir()
	payload := filepath.Join(root, "payload")
	writePayload(t, payload, "linkpilot-ui.exe", "linkpilot-backend.exe", "linkpilot-engine.exe", "sing-box.exe", "wintun.dll")
	install := filepath.Join(root, "installed")
	coreBin := filepath.Join(root, "protected", "Core", "bin")
	platform := windowsPlatform{machine: true, coreBin: coreBin, layout: LayoutCPUI}
	items, err := makePlan(install, payload, platform)
	if err != nil {
		t.Fatal(err)
	}
	targets := make(map[string]string, len(items))
	for _, item := range items {
		targets[strings.ToLower(item.Target)] = item.Source
	}
	for _, name := range []string{"linkpilot-ui.exe", "linkpilot-backend.exe"} {
		target := filepath.Join(install, name)
		if got := targets[strings.ToLower(target)]; !strings.EqualFold(got, filepath.Join(payload, name)) {
			t.Fatalf("plan target %s source = %q", target, got)
		}
	}
	if _, ok := targets[strings.ToLower(filepath.Join(install, "linkpilot.exe"))]; ok {
		t.Fatal("CPUI plan still installs the Wails linkpilot.exe entrypoint")
	}
	if _, ok := targets[strings.ToLower(filepath.Join(install, "uninstall.exe"))]; !ok {
		t.Fatal("CPUI plan does not write the uninstaller target")
	}
	for _, name := range []string{"linkpilot-engine.exe", "sing-box.exe", "wintun.dll"} {
		for _, target := range []string{filepath.Join(install, "bin", name), filepath.Join(coreBin, name)} {
			if got := targets[strings.ToLower(target)]; !strings.EqualFold(got, filepath.Join(payload, name)) {
				t.Fatalf("CPUI plan target %s source = %q", target, got)
			}
		}
	}
}

func TestWailsMakePlanDefaultRemainsUnchanged(t *testing.T) {
	root := t.TempDir()
	payload := filepath.Join(root, "payload")
	writePayload(t, payload, "linkpilot.exe", "linkpilot-engine.exe", "sing-box.exe", "wintun.dll")
	install := filepath.Join(root, "installed")
	items, err := makePlan(install, payload, windowsPlatform{machine: false, coreBin: filepath.Join(root, "protected", "Core", "bin")})
	if err != nil {
		t.Fatal(err)
	}
	targets := make(map[string]bool, len(items))
	for _, item := range items {
		targets[strings.ToLower(item.Target)] = true
	}
	if !targets[strings.ToLower(filepath.Join(install, "linkpilot.exe"))] {
		t.Fatal("default Wails plan lost linkpilot.exe")
	}
	if targets[strings.ToLower(filepath.Join(install, "linkpilot-ui.exe"))] || targets[strings.ToLower(filepath.Join(install, "linkpilot-backend.exe"))] {
		t.Fatal("default Wails plan unexpectedly installs CPUI payloads")
	}
}

func TestCPUIPayloadIntegrityRequiresAllDesktopDigests(t *testing.T) {
	dir := t.TempDir()
	writePayload(t, dir, "linkpilot-ui.exe", "linkpilot-backend.exe", "linkpilot-engine.exe", "sing-box.exe", "wintun.dll")
	var entries []string
	for _, name := range cpuiPayloadDigestNames {
		digest, err := hashFile(filepath.Join(dir, name))
		if err != nil {
			t.Fatal(err)
		}
		entries = append(entries, name+"="+digest)
	}
	expected := strings.Join(entries, " ")
	if err := verifyPayloadIntegrityLayout(dir, expected, false, LayoutCPUI); err != nil {
		t.Fatalf("complete CPUI payload rejected: %v", err)
	}
	// A Wails digest list must not silently accept the CPUI layout and vice versa.
	if err := verifyPayloadIntegrityLayout(dir, expected, false, LayoutWails); err == nil {
		t.Fatal("Wails verification accepted CPUI-only desktop digest names")
	}
	missingBackend := make([]string, 0, len(entries)-1)
	for _, entry := range entries {
		if !strings.HasPrefix(entry, "linkpilot-backend.exe=") {
			missingBackend = append(missingBackend, entry)
		}
	}
	if err := verifyPayloadIntegrityLayout(dir, strings.Join(missingBackend, " "), false, LayoutCPUI); err == nil || !strings.Contains(err.Error(), "linkpilot-backend.exe") {
		t.Fatalf("missing backend digest accepted: %v", err)
	}
	mustWrite(t, filepath.Join(dir, "linkpilot-ui.exe"), "tampered")
	if err := verifyPayloadIntegrityLayout(dir, expected, false, LayoutCPUI); err == nil || !strings.Contains(err.Error(), "linkpilot-ui.exe") {
		t.Fatalf("tampered CPUI desktop accepted: %v", err)
	}
}

func TestWindowsCleanupHandlesCPUIPreviousLayout(t *testing.T) {
	root := t.TempDir()
	old := filepath.Join(root, "old")
	current := filepath.Join(root, "current")
	for _, dir := range []string{old, current} {
		for _, name := range []string{"linkpilot-ui.exe", "linkpilot-backend.exe", "bin/linkpilot-engine.exe", "bin/sing-box.exe", "bin/wintun.dll"} {
			path := filepath.Join(dir, filepath.FromSlash(name))
			if err := os.MkdirAll(filepath.Dir(path), 0700); err != nil {
				t.Fatal(err)
			}
			mustWrite(t, path, "fixture")
		}
	}
	mustWrite(t, filepath.Join(old, "user.txt"), "keep")
	if err := cleanupPrevious(old, current, windowsPlatform{coreBin: filepath.Join(root, "protected"), layout: LayoutCPUI}); err != nil {
		t.Fatal(err)
	}
	mustText(t, filepath.Join(old, "user.txt"), "keep")
	mustText(t, filepath.Join(current, "linkpilot-ui.exe"), "fixture")
	mustText(t, filepath.Join(current, "linkpilot-backend.exe"), "fixture")
	for _, name := range []string{"linkpilot-ui.exe", "linkpilot-backend.exe", "bin/linkpilot-engine.exe"} {
		if _, err := os.Stat(filepath.Join(old, filepath.FromSlash(name))); !os.IsNotExist(err) {
			t.Fatalf("old CPUI file %s remains: %v", name, err)
		}
	}
}

func TestValidateTargetAllowsOwnedCPUINamesOnly(t *testing.T) {
	dir := t.TempDir()
	for _, name := range []string{"linkpilot-ui.exe", "linkpilot-backend.exe", "linkpilot-engine.exe", "sing-box.exe", "wintun.dll"} {
		path := filepath.Join(dir, name)
		mustWrite(t, path, "fixture")
		if err := (windowsPlatform{layout: LayoutCPUI}).ValidateTarget(path); err != nil {
			t.Fatalf("owned CPUI target %s rejected: %v", name, err)
		}
	}
	if err := (windowsPlatform{layout: LayoutCPUI}).ValidateTarget(filepath.Join(dir, "unowned.exe")); err == nil {
		t.Fatal("unowned target accepted for CPUI layout")
	}
}
