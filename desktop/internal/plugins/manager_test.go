package plugins

import (
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func TestManagerLifecycleIdempotency(t *testing.T) {
	manager := newTestManager(t)
	source := writePluginZip(t, testManifestOptions{ID: "test.lifecycle"})
	info, err := manager.Install(source)
	if err != nil {
		t.Fatalf("Install: %v", err)
	}
	if info.Manifest.ID != "test.lifecycle" || info.Status != "disabled" || info.Enabled {
		t.Fatalf("unexpected installed info: %+v", info)
	}
	// Same version + same digest is idempotent.
	again, err := manager.Install(source)
	if err != nil {
		t.Fatalf("idempotent Install: %v", err)
	}
	if again.Digest != info.Digest || again.InstalledAt != info.InstalledAt {
		t.Fatalf("idempotent install changed state: %+v vs %+v", info, again)
	}
	// Disable on a disabled plugin is a no-op.
	disabled, err := manager.Disable("test.lifecycle")
	if err != nil || disabled.Enabled || disabled.Status != "disabled" {
		t.Fatalf("Disable disabled plugin: %+v %v", disabled, err)
	}
	enabled, err := manager.Enable("test.lifecycle")
	if err != nil {
		t.Fatalf("Enable: %v", err)
	}
	if !enabled.Enabled || enabled.Status != "running" || enabled.PID == 0 {
		t.Fatalf("expected running plugin, got %+v", enabled)
	}
	if len(enabled.Config) != 1 || enabled.Config["domain"] != "plugin.example.com" {
		t.Fatalf("config defaults not applied: %+v", enabled.Config)
	}
	enabledAgain, err := manager.Enable("test.lifecycle")
	if err != nil || enabledAgain.PID != enabled.PID {
		t.Fatalf("Enable should be idempotent, got %+v err=%v", enabledAgain, err)
	}
	domain, err := hookRules(t, manager, "test.lifecycle")
	if err != nil || domain != "plugin.example.com" {
		t.Fatalf("hook result %q err=%v", domain, err)
	}
	disabled, err = manager.Disable("test.lifecycle")
	if err != nil || disabled.Enabled || disabled.Status != "disabled" || disabled.PID != 0 {
		t.Fatalf("Disable: %+v %v", disabled, err)
	}
	if _, err := manager.InvokeHook(t.Context(), "test.lifecycle", HookRoutingRules, map[string]any{}); err == nil || !strings.Contains(err.Error(), "未启用") {
		t.Fatalf("expected disabled hook error, got %v", err)
	}

	// Uninstall removes package, logs and storage; repeated Uninstall is a no-op.
	if err := manager.Uninstall("test.lifecycle"); err != nil {
		t.Fatalf("Uninstall: %v", err)
	}
	if _, err := manager.Get("test.lifecycle"); err == nil {
		t.Fatal("expected Get after uninstall to fail")
	}
	if err := manager.Uninstall("test.lifecycle"); err != nil {
		t.Fatalf("idempotent Uninstall: %v", err)
	}
	if _, err := os.Stat(filepath.Join(manager.Root(), installedDir, "test.lifecycle")); !os.IsNotExist(err) {
		t.Fatalf("installed directory still exists: %v", err)
	}
	if items, err := manager.List(); err != nil || len(items) != 0 {
		t.Fatalf("list after uninstall: %v %v", items, err)
	}
}

func TestManagerUpgradeDowngradeAndSameVersionDigest(t *testing.T) {
	manager := newTestManager(t)
	if _, err := manager.Install(writePluginZip(t, testManifestOptions{ID: "test.upgrade", Version: "1.0.0"})); err != nil {
		t.Fatalf("install v1: %v", err)
	}
	if _, err := manager.Enable("test.upgrade"); err != nil {
		t.Fatalf("enable v1: %v", err)
	}
	sameVersionDifferent := writePluginZip(t, testManifestOptions{ID: "test.upgrade", Version: "1.0.0", Mode: "normal"})
	// Mode changes runtime args and therefore the digest while version stays.
	if _, err := manager.Install(sameVersionDifferent); err == nil || !strings.Contains(err.Error(), "相同") && !strings.Contains(err.Error(), "内容不同") {
		t.Fatalf("expected same-version different digest rejection, got %v", err)
	}

	v2, err := manager.Install(writePluginZip(t, testManifestOptions{ID: "test.upgrade", Version: "1.1.0"}))
	if err != nil {
		t.Fatalf("upgrade: %v", err)
	}
	if v2.Manifest.Version != "1.1.0" || !v2.Enabled {
		t.Fatalf("upgrade did not preserve enabled state: %+v", v2)
	}
	if _, err := os.Stat(manager.installedPath("test.upgrade", "1.0.0")); !os.IsNotExist(err) {
		t.Fatalf("old version directory should be removed: %v", err)
	}
	domain, err := hookRules(t, manager, "test.upgrade")
	if err != nil || domain != "plugin.example.com" {
		t.Fatalf("hook after upgrade: %q %v", domain, err)
	}
	if _, err := manager.Install(writePluginZip(t, testManifestOptions{ID: "test.upgrade", Version: "1.0.0"})); err == nil || !strings.Contains(err.Error(), "降级") {
		t.Fatalf("expected downgrade rejection, got %v", err)
	}
}

func TestManagerConfigureRestartAndRollback(t *testing.T) {
	manager := newTestManager(t)
	if _, err := manager.Install(writePluginZip(t, testManifestOptions{ID: "test.config"})); err != nil {
		t.Fatalf("install: %v", err)
	}
	// Invalid config on a disabled plugin is rejected without persisting.
	if _, err := manager.Configure("test.config", map[string]any{"unknown": true}); err == nil {
		t.Fatal("expected unknown config key to fail")
	}
	info, err := manager.Get("test.config")
	if err != nil || info.Config["domain"] != "plugin.example.com" {
		t.Fatalf("failed configure changed state: %+v %v", info, err)
	}
	if _, err := manager.Configure("test.config", map[string]any{"domain": "changed.example.com"}); err != nil {
		t.Fatalf("configure disabled: %v", err)
	}
	if _, err := manager.Enable("test.config"); err != nil {
		t.Fatalf("enable: %v", err)
	}
	domain, err := hookRules(t, manager, "test.config")
	if err != nil || domain != "changed.example.com" {
		t.Fatalf("hook before reconfigure: %q %v", domain, err)
	}
	info, err = manager.Configure("test.config", map[string]any{"domain": "reconfigured.example.com"})
	if err != nil || !info.Enabled || info.Status != "running" {
		t.Fatalf("configure enabled: %+v %v", info, err)
	}
	domain, err = hookRules(t, manager, "test.config")
	if err != nil || domain != "reconfigured.example.com" {
		t.Fatalf("hook after reconfigure: %q %v", domain, err)
	}
	// Same config is idempotent and does not restart the process.
	same, err := manager.Configure("test.config", map[string]any{"domain": "reconfigured.example.com"})
	if err != nil || same.PID != info.PID {
		t.Fatalf("no-op configure restarted process: %+v %v", same, err)
	}
}

func TestManagerConfigureRollbackOnInitializeFailure(t *testing.T) {
	manager := newTestManager(t)
	options := testManifestOptions{ID: "test.rollback", Mode: "fail-config"}
	if _, err := manager.Install(writePluginZip(t, options)); err != nil {
		t.Fatalf("install: %v", err)
	}
	if _, err := manager.Enable("test.rollback"); err != nil {
		t.Fatalf("enable: %v", err)
	}
	if _, err := manager.Configure("test.rollback", map[string]any{"domain": "bad.example.com"}); err == nil || !strings.Contains(err.Error(), "新配置启动插件失败") {
		t.Fatalf("expected initialize failure, got %v", err)
	}
	info, err := manager.Get("test.rollback")
	if err != nil {
		t.Fatalf("Get: %v", err)
	}
	if info.Config["domain"] != "plugin.example.com" || !info.Enabled {
		t.Fatalf("failed configure must restore old config/enabled: %+v", info)
	}
	domain, err := hookRules(t, manager, "test.rollback")
	if err != nil || domain != "plugin.example.com" {
		t.Fatalf("old config should still work after rollback: %q %v", domain, err)
	}
}

func TestManagerEnableFailureLeavesPluginDisabled(t *testing.T) {
	manager := newTestManager(t)
	if _, err := manager.Install(writePluginZip(t, testManifestOptions{ID: "test.initfail", Mode: "init-fail"})); err != nil {
		t.Fatalf("install: %v", err)
	}
	if _, err := manager.Enable("test.initfail"); err == nil || !strings.Contains(err.Error(), "初始化") {
		t.Fatalf("expected initialize failure, got %v", err)
	}
	info, err := manager.Get("test.initfail")
	if err != nil || info.Enabled || info.Status != "disabled" {
		t.Fatalf("plugin should remain disabled: %+v %v", info, err)
	}
}

func TestManagerCrashIsolationAndRestartPolicy(t *testing.T) {
	manager := newTestManager(t)
	if _, err := manager.Install(writePluginZip(t, testManifestOptions{ID: "test.crash", Mode: "crash"})); err != nil {
		t.Fatalf("install: %v", err)
	}
	if _, err := manager.Enable("test.crash"); err != nil {
		t.Fatalf("enable: %v", err)
	}
	var lastErr error
	for i := 0; i < 3; i++ {
		if _, err := hookRules(t, manager, "test.crash"); err == nil {
			t.Fatalf("crash call %d unexpectedly succeeded", i+1)
		} else {
			lastErr = err
		}
	}
	if lastErr == nil || !strings.Contains(lastErr.Error(), "插件进程") {
		t.Fatalf("unexpected crash error: %v", lastErr)
	}
	// Fourth call exceeds 3 starts in the rolling window.
	if _, err := hookRules(t, manager, "test.crash"); err == nil || !strings.Contains(err.Error(), "暂停自动重启") {
		t.Fatalf("expected restart pause, got %v", err)
	}
	info, err := manager.Get("test.crash")
	if err != nil {
		t.Fatalf("Get: %v", err)
	}
	if info.Status != "crashed" || info.LastError == "" || info.PID != 0 {
		t.Fatalf("unexpected crashed info: %+v", info)
	}
	// Explicit disable/enable resets the restart budget.
	if _, err := manager.Disable("test.crash"); err != nil {
		t.Fatalf("disable: %v", err)
	}
	if _, err := manager.Enable("test.crash"); err != nil {
		t.Fatalf("re-enable: %v", err)
	}
}

func TestManagerHookTimeoutAndMalformedProtocol(t *testing.T) {
	t.Run("timeout", func(t *testing.T) {
		manager := newTestManager(t)
		if _, err := manager.Install(writePluginZip(t, testManifestOptions{ID: "test.timeout", Mode: "hang", TimeoutMS: 100})); err != nil {
			t.Fatalf("install: %v", err)
		}
		if _, err := manager.Enable("test.timeout"); err != nil {
			t.Fatalf("enable: %v", err)
		}
		start := time.Now()
		_, err := hookRules(t, manager, "test.timeout")
		elapsed := time.Since(start)
		if err == nil || !strings.Contains(err.Error(), "超时") {
			t.Fatalf("expected timeout error, got %v", err)
		}
		if elapsed > 3*time.Second {
			t.Fatalf("timeout took too long: %s", elapsed)
		}
		info, err := manager.Get("test.timeout")
		if err != nil || info.PID != 0 || !strings.Contains(info.LastError, "超时") {
			t.Fatalf("timeout process not cleaned up: %+v %v", info, err)
		}
	})
	t.Run("malformed json", func(t *testing.T) {
		manager := newTestManager(t)
		if _, err := manager.Install(writePluginZip(t, testManifestOptions{ID: "test.malformed", Mode: "malformed", TimeoutMS: 5000})); err != nil {
			t.Fatalf("install: %v", err)
		}
		if _, err := manager.Enable("test.malformed"); err != nil {
			t.Fatalf("enable: %v", err)
		}
		_, err := hookRules(t, manager, "test.malformed")
		if err == nil || !strings.Contains(err.Error(), "协议") {
			t.Fatalf("expected protocol violation error, got %v", err)
		}
		info, err := manager.Get("test.malformed")
		if err != nil || info.PID != 0 || !strings.Contains(info.LastError, "协议") {
			t.Fatalf("malformed process not cleaned up: %+v %v", info, err)
		}
	})
	t.Run("oversized line", func(t *testing.T) {
		manager := newTestManager(t)
		if _, err := manager.Install(writePluginZip(t, testManifestOptions{ID: "test.oversize", Mode: "oversize", TimeoutMS: 5000})); err != nil {
			t.Fatalf("install: %v", err)
		}
		if _, err := manager.Enable("test.oversize"); err != nil {
			t.Fatalf("enable: %v", err)
		}
		_, err := hookRules(t, manager, "test.oversize")
		if err == nil || !strings.Contains(err.Error(), "1 MiB") {
			t.Fatalf("expected message size error, got %v", err)
		}
	})
	t.Run("plugin error response keeps process alive", func(t *testing.T) {
		manager := newTestManager(t)
		if _, err := manager.Install(writePluginZip(t, testManifestOptions{ID: "test.pluginerror", Mode: "error"})); err != nil {
			t.Fatalf("install: %v", err)
		}
		info, err := manager.Enable("test.pluginerror")
		if err != nil {
			t.Fatalf("enable: %v", err)
		}
		if _, err := hookRules(t, manager, "test.pluginerror"); err == nil || !strings.Contains(err.Error(), "boom") {
			t.Fatalf("expected plugin error, got %v", err)
		}
		after, err := manager.Get("test.pluginerror")
		if err != nil || after.PID != info.PID || after.Status != "running" {
			t.Fatalf("application error should not kill process: before=%+v after=%+v err=%v", info, after, err)
		}
	})
}

func TestManagerReverseHostCallsAndPermissions(t *testing.T) {
	t.Run("storage granted", func(t *testing.T) {
		manager := newTestManager(t)
		options := testManifestOptions{ID: "test.storage", Mode: "storage", Permissions: []string{PermissionStorage}}
		if _, err := manager.Install(writePluginZip(t, options)); err != nil {
			t.Fatalf("install: %v", err)
		}
		if _, err := manager.Enable("test.storage"); err != nil {
			t.Fatalf("enable: %v", err)
		}
		domain, err := hookRules(t, manager, "test.storage")
		if err != nil || domain != "plugin.example.com" {
			t.Fatalf("storage hook: %q %v", domain, err)
		}
		storageData, err := os.ReadFile(manager.storagePath("test.storage"))
		if err != nil {
			t.Fatalf("read storage: %v", err)
		}
		if !strings.Contains(string(storageData), `"last_domain":"plugin.example.com"`) {
			t.Fatalf("unexpected storage content: %s", storageData)
		}
		logData, err := manager.ReadLogs("test.storage", 1<<20)
		if err != nil {
			t.Fatalf("ReadLogs: %v", err)
		}
		if !strings.Contains(string(logData), "[log] storage hook running") {
			t.Fatalf("hook log missing: %s", logData)
		}
	})
	t.Run("storage denied without permission", func(t *testing.T) {
		manager := newTestManager(t)
		options := testManifestOptions{ID: "test.nostorage", Mode: "storage", Permissions: []string{}}
		if _, err := manager.Install(writePluginZip(t, options)); err != nil {
			t.Fatalf("install: %v", err)
		}
		if _, err := manager.Enable("test.nostorage"); err != nil {
			t.Fatalf("enable: %v", err)
		}
		_, err := hookRules(t, manager, "test.nostorage")
		if err == nil || !strings.Contains(err.Error(), "permission_denied") {
			t.Fatalf("expected permission_denied, got %v", err)
		}
		if _, statErr := os.Stat(manager.storagePath("test.nostorage")); !os.IsNotExist(statErr) {
			t.Fatalf("denied storage should not create a file: %v", statErr)
		}
	})
}

func TestManagerIntegrityAndDiscovery(t *testing.T) {
	manager := newTestManager(t)
	if _, err := manager.Install(writePluginZip(t, testManifestOptions{ID: "test.integrity"})); err != nil {
		t.Fatalf("install: %v", err)
	}
	if _, err := manager.Enable("test.integrity"); err != nil {
		t.Fatalf("enable: %v", err)
	}
	if _, err := manager.Disable("test.integrity"); err != nil {
		t.Fatalf("disable: %v", err)
	}
	command := "helper"
	if os.PathSeparator == '\\' {
		command += ".exe"
	}
	target := filepath.Join(manager.installedPath("test.integrity", "1.0.0"), command)
	file, err := os.OpenFile(target, os.O_APPEND|os.O_WRONLY, 0o755)
	if err != nil {
		t.Fatalf("open installed command: %v", err)
	}
	_, _ = file.Write([]byte("tamper"))
	_ = file.Close()
	if _, err := manager.Enable("test.integrity"); err == nil || !strings.Contains(err.Error(), "完整性校验失败") {
		t.Fatalf("expected integrity failure, got %v", err)
	}

	// Manually copied packages are discovered as disabled on manager startup.
	root := filepath.Join(t.TempDir(), "plugins")
	source := writePluginDirectory(t, testManifestOptions{ID: "test.discovered"})
	targetDirectory := filepath.Join(root, installedDir, "test.discovered", "1.0.0")
	if err := os.MkdirAll(filepath.Dir(targetDirectory), 0o755); err != nil {
		t.Fatalf("mkdir: %v", err)
	}
	copyDirectory(t, source, targetDirectory)
	discovered, err := NewManager(Options{Root: root})
	if err != nil {
		t.Fatalf("NewManager discovery: %v", err)
	}
	t.Cleanup(discovered.Close)
	items, err := discovered.List()
	if err != nil || len(items) != 1 || items[0].Manifest.ID != "test.discovered" || items[0].Enabled || items[0].Status != "disabled" {
		t.Fatalf("discovery failed: %+v %v", items, err)
	}
	if _, err := discovered.Enable("test.discovered"); err != nil {
		t.Fatalf("enable discovered: %v", err)
	}
	if _, err := hookRules(t, discovered, "test.discovered"); err != nil {
		t.Fatalf("hook discovered: %v", err)
	}
	discovered.Close()
	if items, _ := discovered.List(); len(items) != 1 || items[0].Status == "running" {
		t.Fatalf("Close did not stop runtime: %+v", items)
	}
}

func TestManagerHostAPICompatibility(t *testing.T) {
	directory := writePluginDirectory(t, testManifestOptions{ID: "test.future"})
	manifestPath := filepath.Join(directory, ManifestName)
	data, err := os.ReadFile(manifestPath)
	if err != nil {
		t.Fatalf("read manifest: %v", err)
	}
	var decoded map[string]any
	if err := json.Unmarshal(data, &decoded); err != nil {
		t.Fatalf("decode manifest: %v", err)
	}
	decoded["host_api"] = ">=9.0.0"
	replaced, err := json.Marshal(decoded)
	if err != nil {
		t.Fatalf("encode manifest: %v", err)
	}
	if err := os.WriteFile(manifestPath, replaced, 0o644); err != nil {
		t.Fatalf("write manifest: %v", err)
	}
	manager := newTestManager(t)
	if _, err := manager.Install(directory); err == nil || !strings.Contains(err.Error(), "宿主 API") {
		t.Fatalf("expected host API incompatibility error, got %v", err)
	}
}

func copyDirectory(t *testing.T, source, target string) {
	t.Helper()
	err := filepath.WalkDir(source, func(current string, entry os.DirEntry, walkErr error) error {
		if walkErr != nil {
			return walkErr
		}
		relative, err := filepath.Rel(source, current)
		if err != nil {
			return err
		}
		destination := filepath.Join(target, relative)
		if entry.IsDir() {
			return os.MkdirAll(destination, 0o755)
		}
		data, err := os.ReadFile(current)
		if err != nil {
			return err
		}
		return os.WriteFile(destination, data, 0o755)
	})
	if err != nil {
		t.Fatalf("copy directory: %v", err)
	}
}
