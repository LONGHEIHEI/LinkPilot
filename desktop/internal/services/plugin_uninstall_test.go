package services

import (
	"context"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestPluginUninstallPreviewRestoreFailureAndRetry(t *testing.T) {
	service, configRoot := newPluginConfigTestService(t)
	packageDir := buildPluginPackage(t, "npm-registry", "npm-registry")
	if _, err := service.Install(packageDir); err != nil {
		t.Fatalf("Install: %v", err)
	}
	if _, err := service.Enable(testNpmPluginID); err != nil {
		t.Fatalf("Enable: %v", err)
	}
	npmrcPath := filepath.Join(configRoot, ".npmrc")
	original := []byte("registry=https://original.example/\n")
	if err := os.WriteFile(npmrcPath, original, 0o600); err != nil {
		t.Fatalf("seed npmrc: %v", err)
	}
	if _, err := service.ApplyConfig(context.Background(), testNpmPluginID, false); err != nil {
		t.Fatalf("ApplyConfig: %v", err)
	}
	appliedContent, err := os.ReadFile(npmrcPath)
	if err != nil {
		t.Fatalf("read applied npmrc: %v", err)
	}
	preview, err := service.PreviewUninstall(testNpmPluginID)
	if err != nil {
		t.Fatalf("PreviewUninstall: %v", err)
	}
	if preview.PluginID != testNpmPluginID || !preview.Restorable || len(preview.Targets) != 1 {
		t.Fatalf("unexpected preview: %+v", preview)
	}
	target := preview.Targets[0]
	if target.Target != "npmrc" || target.DisplayPath != "~/.npmrc" || !target.Applied || target.Status != "applied" ||
		!target.BackupAvailable || !target.Restorable || target.ManagedBlock || target.Reason != "" {
		t.Fatalf("unexpected preview target: %+v", target)
	}

	// User edits drift the file; restore-on-uninstall must fail, keep the
	// plugin installed and preserve records/backups for retry.
	drifted := []byte("# user edit\n")
	if err := os.WriteFile(npmrcPath, drifted, 0o600); err != nil {
		t.Fatalf("drift npmrc: %v", err)
	}
	driftPreview, err := service.PreviewUninstall(testNpmPluginID)
	if err != nil {
		t.Fatalf("PreviewUninstall drift: %v", err)
	}
	if len(driftPreview.Targets) != 1 || driftPreview.Targets[0].Status != "drifted" || driftPreview.Targets[0].Restorable || driftPreview.Targets[0].Reason == "" {
		t.Fatalf("unexpected drift preview: %+v", driftPreview)
	}
	failed, err := service.UninstallWithOptions(testNpmPluginID, PluginUninstallOptions{RestoreConfig: true})
	if err != nil {
		t.Fatalf("UninstallWithOptions drift: %v", err)
	}
	if failed.Uninstalled || len(failed.FailedTargets) != 1 || failed.FailedTargets[0].Target != "npmrc" || len(failed.RestoredTargets) != 0 {
		t.Fatalf("unexpected failed uninstall result: %+v", failed)
	}
	if current, err := os.ReadFile(npmrcPath); err != nil || string(current) != string(drifted) {
		t.Fatalf("failed restore changed user file: %q %v", current, err)
	}
	if _, err := service.Get(testNpmPluginID); err != nil {
		t.Fatalf("plugin should stay installed after failed restore: %v", err)
	}
	if _, err := os.Stat(service.configBackupPath(testNpmPluginID, "npmrc")); err != nil {
		t.Fatalf("backup should be kept for retry: %v", err)
	}
	if _, err := os.Stat(service.configStatePath(testNpmPluginID)); err != nil {
		t.Fatalf("managed record should be kept for retry: %v", err)
	}

	// Restoring the applied content clears the drift and lets uninstall retry
	// successfully, restoring the original backup.
	if err := os.WriteFile(npmrcPath, appliedContent, 0o600); err != nil {
		t.Fatalf("reset npmrc: %v", err)
	}
	result, err := service.UninstallWithOptions(testNpmPluginID, PluginUninstallOptions{RestoreConfig: true})
	if err != nil {
		t.Fatalf("UninstallWithOptions retry: %v", err)
	}
	if !result.Uninstalled || len(result.FailedTargets) != 0 || len(result.RestoredTargets) != 1 ||
		result.RestoredTargets[0].Target != "npmrc" || !result.RestoredTargets[0].RestoredOriginal {
		t.Fatalf("unexpected successful uninstall result: %+v", result)
	}
	if current, err := os.ReadFile(npmrcPath); err != nil || string(current) != string(original) {
		t.Fatalf("original npmrc not restored: %q %v", current, err)
	}
	if _, err := service.Get(testNpmPluginID); err == nil {
		t.Fatal("plugin should be uninstalled after successful restore")
	}
}

func TestPluginUninstallWithoutRestoreConfigKeepsFiles(t *testing.T) {
	service, configRoot := newPluginConfigTestService(t)
	if _, err := service.Install(buildPluginPackage(t, "npm-registry", "npm-registry")); err != nil {
		t.Fatalf("Install: %v", err)
	}
	if _, err := service.Enable(testNpmPluginID); err != nil {
		t.Fatalf("Enable: %v", err)
	}
	npmrcPath := filepath.Join(configRoot, ".npmrc")
	if err := os.WriteFile(npmrcPath, []byte("original\n"), 0o600); err != nil {
		t.Fatalf("seed npmrc: %v", err)
	}
	if _, err := service.ApplyConfig(context.Background(), testNpmPluginID, false); err != nil {
		t.Fatalf("ApplyConfig: %v", err)
	}
	appliedContent, _ := os.ReadFile(npmrcPath)
	result, err := service.UninstallWithOptions(testNpmPluginID, PluginUninstallOptions{})
	if err != nil {
		t.Fatalf("UninstallWithOptions: %v", err)
	}
	if !result.Uninstalled || len(result.RestoredTargets) != 0 || len(result.FailedTargets) != 0 {
		t.Fatalf("unexpected uninstall result without restore: %+v", result)
	}
	if current, err := os.ReadFile(npmrcPath); err != nil || string(current) != string(appliedContent) {
		t.Fatalf("uninstall without restore changed config file: %q %v", current, err)
	}
}

func TestPluginUninstallRestoresManagedGitConfigBlock(t *testing.T) {
	service, configRoot := newPluginConfigTestService(t)
	const id = "linkpilot.git-clone"
	if _, err := service.Install(buildPluginPackage(t, "git-clone", "git-clone")); err != nil {
		t.Fatalf("Install: %v", err)
	}
	if _, err := service.Configure(id, map[string]any{"acceleration_prefix": "https://proxy.example/"}); err != nil {
		t.Fatalf("Configure: %v", err)
	}
	if _, err := service.Enable(id); err != nil {
		t.Fatalf("Enable: %v", err)
	}
	gitconfigPath := filepath.Join(configRoot, ".gitconfig")
	original := []byte("[user]\n\tname = Test User\n")
	if err := os.WriteFile(gitconfigPath, original, 0o600); err != nil {
		t.Fatalf("seed gitconfig: %v", err)
	}
	if _, err := service.ApplyConfig(context.Background(), id, false); err != nil {
		t.Fatalf("ApplyConfig: %v", err)
	}
	applied, err := os.ReadFile(gitconfigPath)
	if err != nil || !strings.Contains(string(applied), "LinkPilot managed block: "+id) || !strings.Contains(string(applied), string(original)) {
		t.Fatalf("managed block not inserted correctly: %q %v", applied, err)
	}
	preview, err := service.PreviewUninstall(id)
	if err != nil {
		t.Fatalf("PreviewUninstall: %v", err)
	}
	var target *PluginUninstallTarget
	for index := range preview.Targets {
		if preview.Targets[index].Target == "git_config" {
			target = &preview.Targets[index]
		}
	}
	if target == nil || !target.ManagedBlock || target.Status != "applied" || !target.Restorable || !target.BackupAvailable {
		t.Fatalf("unexpected gitconfig preview target: %+v (all=%+v)", target, preview.Targets)
	}
	result, err := service.UninstallWithOptions(id, PluginUninstallOptions{RestoreConfig: true})
	if err != nil {
		t.Fatalf("UninstallWithOptions: %v", err)
	}
	if !result.Uninstalled || len(result.FailedTargets) != 0 || len(result.RestoredTargets) != 1 || result.RestoredTargets[0].Target != "git_config" {
		t.Fatalf("unexpected git config uninstall result: %+v", result)
	}
	if current, err := os.ReadFile(gitconfigPath); err != nil || string(current) != string(original) {
		t.Fatalf("gitconfig not restored: %q %v", current, err)
	}
	if _, err := service.Get(id); err == nil {
		t.Fatal("plugin should be uninstalled")
	}
}
