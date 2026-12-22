//go:build windows

package cpuipackaging

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

type stageManifest struct {
	SchemaVersion int    `json:"schema_version"`
	Product       string `json:"product"`
	Version       string `json:"version"`
	Arch          string `json:"arch"`
	InstallScope  string `json:"install_scope"`
	StagingDir    string `json:"staging_dir"`
	PayloadFiles  []struct {
		Name         string `json:"name"`
		RelativePath string `json:"relative_path"`
		Bytes        int64  `json:"bytes"`
		SHA256       string `json:"sha256"`
	} `json:"payload_files"`
	Installer struct {
		Built  bool   `json:"built"`
		File   string `json:"file"`
		SHA256 string `json:"sha256"`
		Reason string `json:"reason"`
	} `json:"installer"`
	Signing struct {
		CommandConfigured          bool     `json:"command_configured"`
		InstallerCommandConfigured bool     `json:"installer_command_configured"`
		Executed                   bool     `json:"executed"`
		ReservedEnv                []string `json:"reserved_env"`
	} `json:"signing"`
}

func findPowerShell(t *testing.T) string {
	t.Helper()
	path, err := exec.LookPath("powershell.exe")
	if err != nil {
		t.Skipf("powershell.exe not available: %v", err)
	}
	return path
}

func runPowerShell(t *testing.T, script string, args ...string) (string, error) {
	t.Helper()
	ctx, cancel := context.WithTimeout(context.Background(), 120*time.Second)
	defer cancel()
	commandArgs := append([]string{"-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File", script}, args...)
	cmd := exec.CommandContext(ctx, findPowerShell(t), commandArgs...)
	cmd.Dir = repoRoot(t)
	out, err := cmd.CombinedOutput()
	return string(out), err
}

type packageFixture struct {
	dir     string
	paths   map[string]string
	extra   []string
	content map[string][]byte
}

func newPackageFixture(t *testing.T) packageFixture {
	t.Helper()
	dir := t.TempDir()
	contents := map[string][]byte{
		"ui":      []byte("fixture-linkpilot-ui-binary"),
		"backend": []byte("fixture-linkpilot-backend-binary"),
		"helper":  []byte("fixture-linkpilot-setup-binary"),
		"engine":  []byte("fixture-linkpilot-engine-binary"),
		"singbox": []byte("fixture-sing-box-binary"),
		"wintun":  []byte("fixture-wintun-dll"),
	}
	files := map[string]string{
		"ui":      "ui.exe",
		"backend": "backend.exe",
		"helper":  "helper.exe",
		"engine":  "engine.exe",
		"singbox": "sing-box.exe",
		"wintun":  "wintun.dll",
	}
	paths := map[string]string{}
	for key, name := range files {
		path := filepath.Join(dir, name)
		if err := os.WriteFile(path, contents[key], 0o600); err != nil {
			t.Fatal(err)
		}
		paths[key] = path
	}
	return packageFixture{
		dir:     dir,
		paths:   paths,
		content: contents,
		extra: []string{
			"-SkipBuild",
			"-UiBinary", paths["ui"],
			"-BackendBinary", paths["backend"],
			"-HelperBinary", paths["helper"],
			"-EngineBinary", paths["engine"],
			"-SingBoxBinary", paths["singbox"],
			"-WintunDll", paths["wintun"],
		},
	}
}

func scriptPath(t *testing.T, name string) string {
	t.Helper()
	return filepath.Join(repoRoot(t), "desktop", "build", "cpui", name)
}

func sha256File(t *testing.T, path string) string {
	t.Helper()
	data, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	sum := sha256.Sum256(data)
	return hex.EncodeToString(sum[:])
}

func readManifest(t *testing.T, outputRoot string) stageManifest {
	t.Helper()
	data, err := os.ReadFile(filepath.Join(outputRoot, "linkpilot-package-manifest.json"))
	if err != nil {
		t.Fatal(err)
	}
	var manifest stageManifest
	if err := json.Unmarshal(data, &manifest); err != nil {
		t.Fatalf("parse manifest: %v\n%s", err, data)
	}
	return manifest
}

func TestCPUIPackageScriptStagingTempDir(t *testing.T) {
	fixture := newPackageFixture(t)
	outputRoot := filepath.Join(t.TempDir(), "out")
	args := append([]string{"-StagingOnly", "-OutputRoot", outputRoot}, fixture.extra...)
	output, err := runPowerShell(t, scriptPath(t, "package.ps1"), args...)
	if err != nil {
		t.Fatalf("package staging failed: %v\n%s", err, output)
	}

	expectedVersion := strings.TrimSpace(readRepoFile(t, "desktop/VERSION"))
	if expectedVersion == "" {
		t.Fatal("desktop/VERSION is empty")
	}
	expectedStaged := map[string]string{
		"linkpilot-ui.exe":         "ui",
		"linkpilot-backend.exe":    "backend",
		"linkpilot-setup.exe":      "helper",
		"bin/linkpilot-engine.exe": "engine",
		"bin/sing-box.exe":         "singbox",
		"bin/wintun.dll":           "wintun",
	}
	for rel, key := range expectedStaged {
		got, err := os.ReadFile(filepath.Join(outputRoot, "staging", filepath.FromSlash(rel)))
		if err != nil {
			t.Fatalf("staged file %s: %v", rel, err)
		}
		if string(got) != string(fixture.content[key]) {
			t.Fatalf("staged file %s has wrong content: %q", rel, got)
		}
	}
	if _, err := os.Stat(filepath.Join(outputRoot, "LinkPilot-Setup-"+expectedVersion+".exe")); !os.IsNotExist(err) {
		t.Fatalf("staging-only run created an installer: %v", err)
	}

	manifest := readManifest(t, outputRoot)
	if manifest.SchemaVersion != 1 || manifest.Product != "LinkPilot" || manifest.Version != expectedVersion || manifest.Arch != "amd64" || manifest.InstallScope != "machine" {
		t.Fatalf("unexpected manifest header: %+v", manifest)
	}
	if manifest.Installer.Built || manifest.Installer.Reason != "installer_skipped" {
		t.Fatalf("unexpected installer status: %+v", manifest.Installer)
	}
	if len(manifest.PayloadFiles) != len(expectedStaged) {
		t.Fatalf("manifest payload_files = %d, want %d", len(manifest.PayloadFiles), len(expectedStaged))
	}
	seen := map[string]bool{}
	for _, file := range manifest.PayloadFiles {
		seen[file.RelativePath] = true
		stagedPath := filepath.Join(outputRoot, filepath.FromSlash(file.RelativePath))
		if got := sha256File(t, stagedPath); got != file.SHA256 {
			t.Fatalf("manifest sha mismatch for %s: got %s want %s", file.RelativePath, file.SHA256, got)
		}
		info, err := os.Stat(stagedPath)
		if err != nil {
			t.Fatal(err)
		}
		if info.Size() != file.Bytes {
			t.Fatalf("manifest bytes mismatch for %s", file.RelativePath)
		}
	}
	for rel := range expectedStaged {
		if !seen["staging/"+rel] {
			t.Fatalf("manifest missing payload %s", rel)
		}
	}
	if manifest.Signing.CommandConfigured || manifest.Signing.InstallerCommandConfigured || manifest.Signing.Executed {
		t.Fatalf("unexpected signing status: %+v", manifest.Signing)
	}

	sums, err := os.ReadFile(filepath.Join(outputRoot, "SHA256SUMS.txt"))
	if err != nil {
		t.Fatal(err)
	}
	lines := strings.Split(strings.TrimSpace(string(sums)), "\n")
	if len(lines) != len(expectedStaged) {
		t.Fatalf("SHA256SUMS has %d lines, want %d: %s", len(lines), len(expectedStaged), sums)
	}
	for _, line := range lines {
		fields := strings.Fields(line)
		if len(fields) != 2 {
			t.Fatalf("malformed SHA256SUMS line %q", line)
		}
		actual := sha256File(t, filepath.Join(outputRoot, filepath.FromSlash(fields[1])))
		if actual != fields[0] {
			t.Fatalf("SHA256SUMS mismatch for %s", fields[1])
		}
	}

	// The NSIS compile-time digest helper must hash the same staged files and
	// emit the flat names expected by desktop/internal/setup.
	digestFile := filepath.Join(t.TempDir(), "digests.nsh")
	digestOut, err := runPowerShell(t, scriptPath(t, "compute-payload-hashes.ps1"),
		"-StageDir", filepath.Join(outputRoot, "staging"),
		"-OutFile", digestFile)
	if err != nil {
		t.Fatalf("compute-payload-hashes failed: %v\n%s", err, digestOut)
	}
	digestData, err := os.ReadFile(digestFile)
	if err != nil {
		t.Fatal(err)
	}
	digestText := strings.TrimSpace(string(digestData))
	const prefix = `!define LINKPILOT_PAYLOAD_SHA256 "`
	if !strings.HasPrefix(digestText, prefix) || !strings.HasSuffix(digestText, `"`) {
		t.Fatalf("unexpected digest output: %s", digestText)
	}
	digestMap := map[string]string{}
	for _, entry := range strings.Fields(strings.TrimSuffix(strings.TrimPrefix(digestText, prefix), `"`)) {
		name, hash, ok := strings.Cut(entry, "=")
		if !ok {
			t.Fatalf("malformed digest entry %q", entry)
		}
		digestMap[name] = hash
	}
	wantDigestNames := map[string]string{
		"linkpilot-ui.exe":      "linkpilot-ui.exe",
		"linkpilot-backend.exe": "linkpilot-backend.exe",
		"linkpilot-engine.exe":  "bin/linkpilot-engine.exe",
		"sing-box.exe":          "bin/sing-box.exe",
		"wintun.dll":            "bin/wintun.dll",
	}
	if len(digestMap) != len(wantDigestNames) {
		t.Fatalf("digest entries = %d, want %d: %v", len(digestMap), len(wantDigestNames), digestMap)
	}
	for name, rel := range wantDigestNames {
		want := sha256File(t, filepath.Join(outputRoot, "staging", filepath.FromSlash(rel)))
		if digestMap[name] != want {
			t.Fatalf("digest for %s = %q, want %q", name, digestMap[name], want)
		}
	}
	if _, ok := digestMap["linkpilot-setup.exe"]; ok {
		t.Fatal("setup helper must not be part of the payload digest list")
	}
	if _, ok := digestMap["linkpilot-cpui-setup.exe"]; ok {
		t.Fatal("legacy setup helper must not be part of the payload digest list")
	}
}

func TestCPUIPackageScriptWhatIfCreatesNoFiles(t *testing.T) {
	fixture := newPackageFixture(t)
	outputRoot := filepath.Join(t.TempDir(), "whatif-out")
	args := append([]string{
		"-StagingOnly",
		"-OutputRoot", outputRoot,
		"-WhatIf",
		"-SignCommand", `throw "staging sign hook executed"`,
		"-SignInstallerCommand", `throw "installer sign hook executed"`,
	}, fixture.extra...)
	output, err := runPowerShell(t, scriptPath(t, "package.ps1"), args...)
	if err != nil {
		t.Fatalf("WhatIf failed: %v\n%s", err, output)
	}
	if !strings.Contains(output, "WhatIf") {
		t.Fatalf("WhatIf output did not describe the plan:\n%s", output)
	}
	if strings.Contains(output, "hook executed") {
		t.Fatalf("WhatIf executed a signing hook:\n%s", output)
	}
	if _, err := os.Stat(outputRoot); !os.IsNotExist(err) {
		t.Fatalf("WhatIf created output directory %s: %v", outputRoot, err)
	}
}

func TestCPUIPackageScriptMissingMakensis(t *testing.T) {
	fixture := newPackageFixture(t)
	missing := filepath.Join(t.TempDir(), "missing-makensis.exe")

	allowOut := filepath.Join(t.TempDir(), "allow-out")
	allowArgs := append([]string{
		"-OutputRoot", allowOut,
		"-Makensis", missing,
		"-AllowMissingMakensis",
	}, fixture.extra...)
	output, err := runPowerShell(t, scriptPath(t, "package.ps1"), allowArgs...)
	if err != nil {
		t.Fatalf("AllowMissingMakensis staging failed: %v\n%s", err, output)
	}
	if !strings.Contains(output, "makensis was not found") {
		t.Fatalf("missing makensis warning missing:\n%s", output)
	}
	manifest := readManifest(t, allowOut)
	if manifest.Installer.Built || manifest.Installer.Reason != "makensis_not_found" {
		t.Fatalf("unexpected installer status with missing makensis: %+v", manifest.Installer)
	}
	if matches, _ := filepath.Glob(filepath.Join(allowOut, "LinkPilot-Setup-*.exe")); len(matches) != 0 {
		t.Fatalf("unexpected installer files: %v", matches)
	}

	failOut := filepath.Join(t.TempDir(), "fail-out")
	failArgs := append([]string{
		"-OutputRoot", failOut,
		"-Makensis", missing,
	}, fixture.extra...)
	failOutput, err := runPowerShell(t, scriptPath(t, "package.ps1"), failArgs...)
	if err == nil {
		t.Fatalf("missing makensis without AllowMissingMakensis unexpectedly succeeded:\n%s", failOutput)
	}
	if !strings.Contains(failOutput, "makensis was not found") || !strings.Contains(failOutput, "AllowMissingMakensis") {
		t.Fatalf("missing makensis failure did not explain remediation:\n%s", failOutput)
	}
	failManifest := readManifest(t, failOut)
	if failManifest.Installer.Built || failManifest.Installer.Reason != "makensis_not_found" {
		t.Fatalf("unexpected manifest after missing makensis failure: %+v", failManifest.Installer)
	}
}

func TestCPUIPackageScriptRejectsVersionMismatchAndMissingInputs(t *testing.T) {
	out := filepath.Join(t.TempDir(), "mismatch-out")
	output, err := runPowerShell(t, scriptPath(t, "package.ps1"),
		"-SkipBuild", "-StagingOnly", "-Version", "0.0.0", "-OutputRoot", out)
	if err == nil {
		t.Fatalf("version mismatch unexpectedly succeeded:\n%s", output)
	}
	if !strings.Contains(output, "does not match desktop/VERSION") {
		t.Fatalf("version mismatch error not reported:\n%s", output)
	}
	if _, statErr := os.Stat(out); !os.IsNotExist(statErr) {
		t.Fatalf("version mismatch created output directory: %v", statErr)
	}

	missingOut := filepath.Join(t.TempDir(), "missing-input-out")
	missingInput := filepath.Join(t.TempDir(), "does-not-exist.exe")
	output, err = runPowerShell(t, scriptPath(t, "package.ps1"),
		"-SkipBuild", "-StagingOnly", "-OutputRoot", missingOut, "-UiBinary", missingInput)
	if err == nil {
		t.Fatalf("missing fixture unexpectedly succeeded:\n%s", output)
	}
	if !strings.Contains(output, "staging input missing") {
		t.Fatalf("missing fixture error not reported:\n%s", output)
	}
}
