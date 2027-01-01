package services

import (
	"context"
	"encoding/json"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
	"testing"
)

func buildPluginPackage(t *testing.T, sourceName, commandName string) string {
	t.Helper()
	_, currentFile, _, ok := runtime.Caller(0)
	if !ok {
		t.Fatal("resolve test file path")
	}
	repoRoot := filepath.Clean(filepath.Join(filepath.Dir(currentFile), "..", "..", ".."))
	pluginSource := filepath.Join(repoRoot, "plugins", sourceName)
	goBinary, err := exec.LookPath("go")
	if err != nil {
		goBinary = filepath.Join(runtime.GOROOT(), "bin", "go")
		if runtime.GOOS == "windows" {
			goBinary += ".exe"
		}
	}
	directory := filepath.Join(t.TempDir(), sourceName)
	if err := os.MkdirAll(directory, 0o755); err != nil {
		t.Fatalf("mkdir plugin package: %v", err)
	}
	binaryName := commandName
	if runtime.GOOS == "windows" {
		binaryName += ".exe"
	}
	command := exec.Command(goBinary, "build", "-o", filepath.Join(directory, binaryName), ".")
	command.Dir = pluginSource
	if combined, err := command.CombinedOutput(); err != nil {
		t.Fatalf("build %s plugin: %v\n%s", sourceName, err, combined)
	}
	manifest, err := os.ReadFile(filepath.Join(pluginSource, "plugin.json"))
	if err != nil {
		t.Fatalf("read %s manifest: %v", sourceName, err)
	}
	if err := os.WriteFile(filepath.Join(directory, "plugin.json"), manifest, 0o644); err != nil {
		t.Fatalf("write %s manifest: %v", sourceName, err)
	}
	return directory
}

func newPluginConfigTestService(t *testing.T) (*PluginService, string) {
	t.Helper()
	t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
	configRoot := filepath.Join(t.TempDir(), "config-root")
	if err := os.MkdirAll(configRoot, 0o755); err != nil {
		t.Fatalf("mkdir config root: %v", err)
	}
	settings := NewSettingsService()
	adapters := NewAdapterService(settings)
	routing := NewRoutingRuleService(settings, adapters, nil)
	service, err := NewPluginServiceWithOptions(settings, routing, PluginServiceOptions{
		Root:       filepath.Join(t.TempDir(), "plugins"),
		ConfigRoot: configRoot,
	})
	if err != nil {
		t.Fatalf("NewPluginServiceWithOptions: %v", err)
	}
	t.Cleanup(service.Close)
	return service, configRoot
}

func TestPluginConfigPreviewApplyRestoreBackupAndConflicts(t *testing.T) {
	service, configRoot := newPluginConfigTestService(t)
	packageDir := buildPluginPackage(t, "npm-registry", "npm-registry")
	const id = "linkpilot.npm-registry"
	if _, err := service.Install(packageDir); err != nil {
		t.Fatalf("Install: %v", err)
	}
	// Disabled plugins must refuse config hooks.
	if _, err := service.PreviewConfig(context.Background(), id); err == nil || !strings.Contains(err.Error(), "未启用") {
		t.Fatalf("expected disabled error, got %v", err)
	}
	if _, err := service.Enable(id); err != nil {
		t.Fatalf("Enable: %v", err)
	}
	npmrcPath := filepath.Join(configRoot, ".npmrc")
	original := []byte("# user token should stay only in backup\nlegacy-peer-deps=true\n")
	if err := os.WriteFile(npmrcPath, original, 0o600); err != nil {
		t.Fatalf("seed existing npmrc: %v", err)
	}
	block := string(wrapManagedBlock(id, "registry=https://registry.npmmirror.com/\n", "\n"))

	preview, err := service.PreviewConfig(context.Background(), id)
	if err != nil {
		t.Fatalf("PreviewConfig: %v", err)
	}
	if preview.PluginID != id || len(preview.Files) != 1 {
		t.Fatalf("unexpected preview: %+v", preview)
	}
	file := preview.Files[0]
	if file.Target != "npmrc" || file.DisplayPath != "~/.npmrc" || file.Status != "pending" || !file.Exists || !file.DiffersFromCurrent || file.Applied || file.BackupAvailable {
		t.Fatalf("unexpected preview file: %+v", file)
	}
	if file.Content != block {
		t.Fatalf("unexpected preview content: %q", file.Content)
	}
	if len(file.Conflicts) != 0 || len(file.Warnings) != 0 {
		t.Fatalf("unexpected preview diagnostics: %+v", file)
	}
	// Preview must not touch the existing file.
	current, err := os.ReadFile(npmrcPath)
	if err != nil || string(current) != string(original) {
		t.Fatalf("preview changed file: %q err=%v", current, err)
	}

	applied, err := service.ApplyConfig(context.Background(), id, false)
	if err != nil {
		t.Fatalf("ApplyConfig: %v", err)
	}
	if applied.PluginID != id || len(applied.Files) != 1 || !applied.Files[0].Changed || !applied.Files[0].BackupCreated {
		t.Fatalf("unexpected apply result: %+v", applied)
	}
	current, err = os.ReadFile(npmrcPath)
	if err != nil || string(current) != string(original)+block {
		t.Fatalf("apply did not write expected merged content: %q err=%v", current, err)
	}
	backup, err := os.ReadFile(service.configBackupPath(id, "npmrc"))
	if err != nil || string(backup) != string(original) {
		t.Fatalf("backup missing or wrong: %q err=%v", backup, err)
	}
	if _, err := os.Stat(service.configStatePath(id)); err != nil {
		t.Fatalf("managed state missing: %v", err)
	}
	// Preview never exposes original backup/content.
	previewAfter, err := service.PreviewConfig(context.Background(), id)
	if err != nil {
		t.Fatalf("PreviewConfig after apply: %v", err)
	}
	if previewAfter.Files[0].Status != "applied" || previewAfter.Files[0].DiffersFromCurrent || !previewAfter.Files[0].BackupAvailable || !previewAfter.Files[0].Applied {
		t.Fatalf("unexpected preview after apply: %+v", previewAfter.Files[0])
	}

	// Second apply is a no-op and must not recreate/overwrite the first backup.
	again, err := service.ApplyConfig(context.Background(), id, false)
	if err != nil {
		t.Fatalf("second ApplyConfig: %v", err)
	}
	if again.Files[0].Changed || again.Files[0].BackupCreated {
		t.Fatalf("expected idempotent apply, got %+v", again.Files)
	}
	backup, err = os.ReadFile(service.configBackupPath(id, "npmrc"))
	if err != nil || string(backup) != string(original) {
		t.Fatalf("second apply damaged backup: %q err=%v", backup, err)
	}

	// User edits drift the target; preview reports drifted and apply/restore
	// refuse without force.
	drifted := []byte("# user edited after apply\n")
	if err := os.WriteFile(npmrcPath, drifted, 0o600); err != nil {
		t.Fatalf("drift npmrc: %v", err)
	}
	previewDrift, err := service.PreviewConfig(context.Background(), id)
	if err != nil {
		t.Fatalf("PreviewConfig drifted: %v", err)
	}
	if previewDrift.Files[0].Status != "drifted" || !previewDrift.Files[0].DiffersFromCurrent {
		t.Fatalf("unexpected drifted preview: %+v", previewDrift.Files[0])
	}
	if _, err := service.ApplyConfig(context.Background(), id, false); err == nil || !strings.Contains(err.Error(), "强制") {
		t.Fatalf("expected apply conflict error, got %v", err)
	}
	if _, err := service.RestoreConfig(context.Background(), id, "", false); err == nil || !strings.Contains(err.Error(), "强制") {
		t.Fatalf("expected restore conflict error, got %v", err)
	}
	// Conflict failures leave both the target and the backup untouched.
	if current, _ := os.ReadFile(npmrcPath); string(current) != string(drifted) {
		t.Fatalf("failed apply/restore changed target: %q", current)
	}
	applied, err = service.ApplyConfig(context.Background(), id, true)
	if err != nil || !applied.Files[0].Changed || applied.Files[0].BackupCreated {
		t.Fatalf("forced ApplyConfig: result=%+v err=%v", applied, err)
	}
	backup, err = os.ReadFile(service.configBackupPath(id, "npmrc"))
	if err != nil || string(backup) != string(original) {
		t.Fatalf("force apply replaced original backup: %q err=%v", backup, err)
	}

	// Forced apply merged the block into the drifted file; restore removes only
	// the managed block and preserves the user's edited line.
	restored, err := service.RestoreConfig(context.Background(), id, "npmrc", true)
	if err != nil {
		t.Fatalf("RestoreConfig: %v", err)
	}
	if len(restored.Files) != 1 || !restored.Files[0].Restored || restored.Files[0].RestoredOriginal || restored.Files[0].RemovedFile {
		t.Fatalf("unexpected restore result: %+v", restored)
	}
	if current, _ := os.ReadFile(npmrcPath); string(current) != string(drifted) {
		t.Fatalf("restore did not preserve user content: %q", current)
	}
	if _, err := os.Stat(service.configBackupPath(id, "npmrc")); !os.IsNotExist(err) {
		t.Fatalf("backup should be removed after restore, err=%v", err)
	}
	// Restore is idempotent when unmanaged.
	noop, err := service.RestoreConfig(context.Background(), id, "", false)
	if err != nil {
		t.Fatalf("no-op RestoreConfig: %v", err)
	}
	if len(noop.Files) != 0 {
		t.Fatalf("expected no managed targets, got %+v", noop.Files)
	}
}

func TestPluginConfigPackageMirrorsRemovesNewlyCreatedFilesOnRestore(t *testing.T) {
	service, configRoot := newPluginConfigTestService(t)
	packageDir := buildPluginPackage(t, "pkg-mirrors", "pkg-mirrors")
	const id = "linkpilot.pkg-mirrors"
	if _, err := service.Install(packageDir); err != nil {
		t.Fatalf("Install: %v", err)
	}
	if _, err := service.Enable(id); err != nil {
		t.Fatalf("Enable: %v", err)
	}
	if _, err := service.Configure(id, map[string]any{
		"python_mirror":       "custom",
		"python_custom_index": "https://pypi.example.com/simple",
		"rust_mirror":         "official",
	}); err != nil {
		t.Fatalf("Configure: %v", err)
	}
	preview, err := service.PreviewConfig(context.Background(), id)
	if err != nil {
		t.Fatalf("PreviewConfig: %v", err)
	}
	if len(preview.Files) != 3 {
		t.Fatalf("expected 3 config files, got %+v", preview.Files)
	}
	for _, file := range preview.Files {
		if file.Exists || file.Status != "pending" || !file.DiffersFromCurrent {
			t.Fatalf("unexpected initial preview file: %+v", file)
		}
	}
	// Seed only pip config to check mixed restore behavior (original exists vs
	// absent).
	pipPath, _, err := resolvePluginConfigTargetPath("pip_conf", configRoot)
	if err != nil {
		t.Fatalf("resolve pip path: %v", err)
	}
	if err := os.MkdirAll(filepath.Dir(pipPath), 0o755); err != nil {
		t.Fatalf("mkdir pip dir: %v", err)
	}
	originalPip := []byte("[install]\nno-deps = true\n")
	if err := os.WriteFile(pipPath, originalPip, 0o600); err != nil {
		t.Fatalf("seed pip config: %v", err)
	}
	applied, err := service.ApplyConfig(context.Background(), id, false)
	if err != nil {
		t.Fatalf("ApplyConfig: %v", err)
	}
	backupFlags := map[string]bool{}
	for _, file := range applied.Files {
		backupFlags[file.Target] = file.BackupCreated
		if !file.Changed {
			t.Fatalf("expected changed file: %+v", file)
		}
	}
	if !backupFlags["pip_conf"] || backupFlags["uv_toml"] || backupFlags["cargo_config"] {
		t.Fatalf("unexpected backup flags: %+v", backupFlags)
	}
	uvPath, _, _ := resolvePluginConfigTargetPath("uv_toml", configRoot)
	cargoPath, _, _ := resolvePluginConfigTargetPath("cargo_config", configRoot)
	if data, err := os.ReadFile(uvPath); err != nil || !strings.Contains(string(data), "pypi.example.com") {
		t.Fatalf("uv config missing: %q err=%v", data, err)
	}
	if data, err := os.ReadFile(cargoPath); err != nil || !strings.Contains(string(data), "官方 crates.io") {
		t.Fatalf("cargo config missing: %q err=%v", data, err)
	}
	// Restoring a single target leaves the others managed.
	single, err := service.RestoreConfig(context.Background(), id, "uv_toml", false)
	if err != nil {
		t.Fatalf("RestoreConfig uv_toml: %v", err)
	}
	if len(single.Files) != 1 || !single.Files[0].Restored || single.Files[0].RestoredOriginal || !single.Files[0].RemovedFile {
		t.Fatalf("unexpected single restore: %+v", single)
	}
	if _, err := os.Stat(uvPath); !os.IsNotExist(err) {
		t.Fatalf("uv config should be removed: err=%v", err)
	}
	rest, err := service.RestoreConfig(context.Background(), id, "", false)
	if err != nil {
		t.Fatalf("RestoreConfig all: %v", err)
	}
	if len(rest.Files) != 2 {
		t.Fatalf("expected 2 remaining targets, got %+v", rest.Files)
	}
	if current, _ := os.ReadFile(pipPath); string(current) != string(originalPip) {
		t.Fatalf("pip restore wrong: %q", current)
	}
	if _, err := os.Stat(cargoPath); !os.IsNotExist(err) {
		t.Fatalf("cargo config should be removed: err=%v", err)
	}
}

func TestPluginConfigRejectsSymlinkTarget(t *testing.T) {
	service, configRoot := newPluginConfigTestService(t)
	packageDir := buildPluginPackage(t, "npm-registry", "npm-registry")
	const id = "linkpilot.npm-registry"
	if _, err := service.Install(packageDir); err != nil {
		t.Fatalf("Install: %v", err)
	}
	if _, err := service.Enable(id); err != nil {
		t.Fatalf("Enable: %v", err)
	}
	target := filepath.Join(t.TempDir(), "real-npmrc")
	if err := os.WriteFile(target, []byte("secret\n"), 0o600); err != nil {
		t.Fatalf("write target: %v", err)
	}
	if err := os.MkdirAll(configRoot, 0o755); err != nil {
		t.Fatalf("mkdir config root: %v", err)
	}
	link := filepath.Join(configRoot, ".npmrc")
	if err := os.Symlink(target, link); err != nil {
		t.Skipf("symlink not available: %v", err)
	}
	if _, err := service.PreviewConfig(context.Background(), id); err == nil || !strings.Contains(err.Error(), "符号链接") {
		t.Fatalf("expected symlink rejection on preview, got %v", err)
	}
	if _, err := service.ApplyConfig(context.Background(), id, true); err == nil || !strings.Contains(err.Error(), "符号链接") {
		t.Fatalf("expected symlink rejection on apply, got %v", err)
	}
	if data, _ := os.ReadFile(target); string(data) != "secret\n" {
		t.Fatalf("symlink target changed: %q", data)
	}
}

func TestPluginConfigRejectsDirectoryTarget(t *testing.T) {
	service, configRoot := newPluginConfigTestService(t)
	packageDir := buildPluginPackage(t, "npm-registry", "npm-registry")
	const id = "linkpilot.npm-registry"
	if _, err := service.Install(packageDir); err != nil {
		t.Fatalf("Install: %v", err)
	}
	if _, err := service.Enable(id); err != nil {
		t.Fatalf("Enable: %v", err)
	}
	if err := os.Mkdir(filepath.Join(configRoot, ".npmrc"), 0o755); err != nil {
		t.Fatalf("mkdir fake npmrc: %v", err)
	}
	if _, err := service.PreviewConfig(context.Background(), id); err == nil || !strings.Contains(err.Error(), "不是普通文件") {
		t.Fatalf("expected directory target rejection on preview, got %v", err)
	}
	if _, err := service.ApplyConfig(context.Background(), id, true); err == nil || !strings.Contains(err.Error(), "不是普通文件") {
		t.Fatalf("expected directory target rejection on apply, got %v", err)
	}
}

func TestValidatePluginConfigFilesOutput(t *testing.T) {
	valid := json.RawMessage(`{"files":[{"target":"npmrc","content":"registry=https://a.example/\n"},{"target":"pip_conf","content":"[global]\nindex-url = https://b.example/\n"}]}`)
	files, err := ValidatePluginConfigFilesOutput(valid)
	if err != nil {
		t.Fatalf("valid output rejected: %v", err)
	}
	if len(files) != 2 || files[0].Target != "npmrc" || files[1].Target != "pip_conf" {
		t.Fatalf("unexpected sorted files: %+v", files)
	}
	empty, err := ValidatePluginConfigFilesOutput(json.RawMessage(`{"files":[]}`))
	if err != nil || len(empty) != 0 {
		t.Fatalf("empty files should be accepted: files=%+v err=%v", empty, err)
	}
	cases := map[string]string{
		"empty":              ``,
		"missing files":      `{}`,
		"null files":         `{"files":null}`,
		"unknown field":      `{"files":[],"extra":true}`,
		"trailing":           `{"files":[]}{}`,
		"unknown target":     `{"files":[{"target":"ssh_config","content":"x"}]}`,
		"bad target":         `{"files":[{"target":"../npmrc","content":"x"}]}`,
		"duplicate target":   `{"files":[{"target":"npmrc","content":"a"},{"target":"npmrc","content":"b"}]}`,
		"empty content":      `{"files":[{"target":"npmrc","content":""}]}`,
		"control char":       "{\"files\":[{\"target\":\"npmrc\",\"content\":\"a\\u0001b\"}]}",
		"nul":                "{\"files\":[{\"target\":\"npmrc\",\"content\":\"a\\u0000b\"}]}",
		"too many files":     `{"files":[` + strings.Repeat(`{"target":"npmrc","content":"x"},`, 16) + `{"target":"npmrc","content":"x"}]}`,
		"unknown file field": `{"files":[{"target":"npmrc","content":"x","path":"/etc/passwd"}]}`,
	}
	for name, raw := range cases {
		if _, err := ValidatePluginConfigFilesOutput(json.RawMessage(raw)); err == nil {
			t.Fatalf("%s: expected validation error", name)
		}
	}
	tooLarge := `{"files":[{"target":"npmrc","content":"` + strings.Repeat("a", pluginConfigFileMaxBytes+1) + `"}]}`
	if _, err := ValidatePluginConfigFilesOutput(json.RawMessage(tooLarge)); err == nil {
		t.Fatal("expected oversized file content error")
	}
}
