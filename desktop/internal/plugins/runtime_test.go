package plugins

import (
	"context"
	"encoding/json"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"testing"
	"time"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/envcompat"
)

func durationPtr(value time.Duration) *time.Duration {
	return &value
}

func cleanPluginRuntimeEnv(t *testing.T) {
	t.Helper()
	for _, suffix := range []string{
		"PLUGIN_IDLE_TIMEOUT_SECONDS",
		"PLUGIN_MEMORY_LIMIT_MB",
		"PLUGIN_MAX_RESTARTS",
		"PLUGIN_RESTART_WINDOW_SECONDS",
	} {
		for _, name := range []string{envcompat.Name(suffix), envcompat.LegacyName(suffix)} {
			name := name
			if old, ok := os.LookupEnv(name); ok {
				old := old
				t.Cleanup(func() { _ = os.Setenv(name, old) })
			} else {
				t.Cleanup(func() { _ = os.Unsetenv(name) })
			}
			if err := os.Unsetenv(name); err != nil {
				t.Fatalf("unset %s: %v", name, err)
			}
		}
	}
}

func stringConfigSchema(keys ...string) map[string]any {
	properties := make(map[string]any, len(keys))
	for _, key := range keys {
		properties[key] = map[string]any{"type": "string", "default": ""}
	}
	return map[string]any{"type": "object", "properties": properties}
}

func countLogEvents(t *testing.T, manager *Manager, id, event string) int {
	t.Helper()
	data, err := manager.ReadLogs(id, 4<<20)
	if err != nil {
		t.Fatalf("ReadLogs: %v", err)
	}
	count := 0
	for _, line := range strings.Split(string(data), "\n") {
		if strings.Contains(line, event) {
			count++
		}
	}
	return count
}

func waitForCondition(t *testing.T, timeout time.Duration, description string, check func() bool) {
	t.Helper()
	deadline := time.Now().Add(timeout)
	for {
		if check() {
			return
		}
		if time.Now().After(deadline) {
			t.Fatalf("timed out waiting for %s", description)
		}
		time.Sleep(15 * time.Millisecond)
	}
}

func waitForIdle(t *testing.T, manager *Manager, id string) PluginInfo {
	t.Helper()
	var info PluginInfo
	waitForCondition(t, 6*time.Second, "plugin status idle", func() bool {
		current, err := manager.Get(id)
		if err != nil {
			return false
		}
		info = current
		return current.Status == "idle"
	})
	return info
}

func waitForProcessExit(t *testing.T, pid int, timeout time.Duration) {
	t.Helper()
	waitForCondition(t, timeout, "process "+strconv.Itoa(pid)+" to exit", func() bool {
		return !processAlive(pid)
	})
}

func readRecordedPIDs(t *testing.T, path string) []int {
	t.Helper()
	data, err := os.ReadFile(path)
	if err != nil {
		t.Fatalf("read pid file: %v", err)
	}
	var pids []int
	for _, line := range strings.Split(strings.TrimSpace(string(data)), "\n") {
		line = strings.TrimSpace(line)
		if line == "" {
			continue
		}
		pid, err := strconv.Atoi(line)
		if err != nil {
			t.Fatalf("parse pid %q: %v", line, err)
		}
		pids = append(pids, pid)
	}
	if len(pids) == 0 {
		t.Fatalf("pid file %s has no recorded pids", path)
	}
	return pids
}

func TestManagerIdleStopAndLazyRestart(t *testing.T) {
	idleTimeout := 800 * time.Millisecond
	manager := newTestManagerWithOptions(t, Options{IdleTimeout: durationPtr(idleTimeout)})
	const id = "test.idle"
	if _, err := manager.Install(writePluginZip(t, testManifestOptions{ID: id})); err != nil {
		t.Fatalf("install: %v", err)
	}
	info, err := manager.Enable(id)
	if err != nil {
		t.Fatalf("enable: %v", err)
	}
	if !info.Enabled || info.Status != "running" || info.PID == 0 || info.IdleSince != "" {
		t.Fatalf("unexpected enabled info: %+v", info)
	}
	firstPID := info.PID
	if domain, err := hookRules(t, manager, id); err != nil || domain != "plugin.example.com" {
		t.Fatalf("hook before idle: %q %v", domain, err)
	}

	idleInfo := waitForIdle(t, manager, id)
	if !idleInfo.Enabled || idleInfo.PID != 0 || idleInfo.LastError != "" || idleInfo.Restarts != 0 || idleInfo.IdleSince == "" {
		t.Fatalf("unexpected idle info: %+v", idleInfo)
	}
	if _, err := time.Parse(time.RFC3339, idleInfo.IdleSince); err != nil {
		t.Fatalf("idle_since not RFC3339: %q %v", idleInfo.IdleSince, err)
	}
	encoded, err := json.Marshal(idleInfo)
	if err != nil {
		t.Fatalf("marshal idle info: %v", err)
	}
	if !strings.Contains(string(encoded), `"status":"idle"`) || !strings.Contains(string(encoded), `"idle_since":"`) {
		t.Fatalf("idle JSON missing fields: %s", encoded)
	}
	if count := countLogEvents(t, manager, id, "idle-stopped after "+idleTimeout.String()); count != 1 {
		t.Fatalf("expected exactly one idle-stopped log event, got %d", count)
	}
	for _, line := range strings.Split(strings.TrimSpace(string(mustReadLogs(t, manager, id))), "\n") {
		if strings.HasSuffix(line, " stopped") {
			t.Fatalf("idle stop must not log generic stopped event: %q", line)
		}
	}

	// A hook after idle stop lazily starts a fresh process without counting a
	// restart or surfacing an error.
	domain, err := hookRules(t, manager, id)
	if err != nil || domain != "plugin.example.com" {
		t.Fatalf("hook after idle: %q %v", domain, err)
	}
	info, err = manager.Get(id)
	if err != nil {
		t.Fatalf("get after restart: %v", err)
	}
	if info.Status != "running" || info.PID == 0 || info.PID == firstPID || info.Restarts != 0 || info.LastError != "" || info.IdleSince != "" {
		t.Fatalf("unexpected info after idle restart: %+v", info)
	}
	encoded, err = json.Marshal(info)
	if err != nil {
		t.Fatalf("marshal running info: %v", err)
	}
	if strings.Contains(string(encoded), "idle_since") {
		t.Fatalf("running JSON should omit idle_since: %s", encoded)
	}

	waitForIdle(t, manager, id)
	if count := countLogEvents(t, manager, id, "idle-stopped after "+idleTimeout.String()); count != 2 {
		t.Fatalf("expected two idle-stopped log events after second idle, got %d", count)
	}
	disabled, err := manager.Disable(id)
	if err != nil || disabled.Status != "disabled" || disabled.PID != 0 {
		t.Fatalf("disable after idle: %+v %v", disabled, err)
	}
}

func mustReadLogs(t *testing.T, manager *Manager, id string) []byte {
	t.Helper()
	data, err := manager.ReadLogs(id, 4<<20)
	if err != nil {
		t.Fatalf("ReadLogs: %v", err)
	}
	return data
}

func TestManagerIdleTimerResetByActivity(t *testing.T) {
	manager := newTestManagerWithOptions(t, Options{IdleTimeout: durationPtr(time.Second)})
	const id = "test.idle-reset"
	if _, err := manager.Install(writePluginZip(t, testManifestOptions{ID: id})); err != nil {
		t.Fatalf("install: %v", err)
	}
	info, err := manager.Enable(id)
	if err != nil {
		t.Fatalf("enable: %v", err)
	}
	pid := info.PID
	for i := 0; i < 4; i++ {
		time.Sleep(250 * time.Millisecond)
		if _, err := hookRules(t, manager, id); err != nil {
			t.Fatalf("activity hook %d: %v", i+1, err)
		}
		current, err := manager.Get(id)
		if err != nil {
			t.Fatalf("get during activity: %v", err)
		}
		if current.Status != "running" || current.PID != pid {
			t.Fatalf("idle stop fired despite activity (iteration %d): %+v", i+1, current)
		}
	}
	waitForIdle(t, manager, id)
}

func TestManagerIdleStopWaitsForInFlightCall(t *testing.T) {
	const id = "test.idle-inflight"
	idleTimeout := 800 * time.Millisecond
	startedFile := filepath.Join(t.TempDir(), "started")
	releaseFile := filepath.Join(t.TempDir(), "release")
	manager := newTestManagerWithOptions(t, Options{IdleTimeout: durationPtr(idleTimeout)})
	options := testManifestOptions{
		ID:        id,
		Mode:      "gate",
		TimeoutMS: 5000,
		Schema:    stringConfigSchema("started_file", "release_file"),
	}
	if _, err := manager.Install(writePluginZip(t, options)); err != nil {
		t.Fatalf("install: %v", err)
	}
	if _, err := manager.Configure(id, map[string]any{"started_file": startedFile, "release_file": releaseFile}); err != nil {
		t.Fatalf("configure: %v", err)
	}
	info, err := manager.Enable(id)
	if err != nil {
		t.Fatalf("enable: %v", err)
	}
	pid := info.PID
	done := make(chan error, 1)
	go func() {
		_, err := manager.InvokeHook(context.Background(), id, HookRoutingRules, map[string]any{
			"config":  map[string]any{},
			"context": map[string]any{},
		})
		done <- err
	}()
	waitForCondition(t, 3*time.Second, "gated hook to start", func() bool {
		_, err := os.Stat(startedFile)
		return err == nil
	})
	// Sleep well past the idle timeout while the hook is still in flight.
	time.Sleep(idleTimeout + 250*time.Millisecond)
	current, err := manager.Get(id)
	if err != nil {
		t.Fatalf("get during in-flight hook: %v", err)
	}
	if current.Status != "running" || current.PID != pid || current.IdleSince != "" {
		t.Fatalf("idle stop fired while hook in flight: %+v", current)
	}
	if err := os.WriteFile(releaseFile, []byte("go"), 0o644); err != nil {
		t.Fatalf("write release file: %v", err)
	}
	select {
	case err := <-done:
		if err != nil {
			t.Fatalf("gated hook failed: %v", err)
		}
	case <-time.After(4 * time.Second):
		t.Fatal("gated hook did not finish")
	}
	current, err = manager.Get(id)
	if err != nil {
		t.Fatalf("get after in-flight hook: %v", err)
	}
	if current.Status != "running" || current.PID != pid {
		t.Fatalf("plugin should still be running right after hook: %+v", current)
	}
	waitForIdle(t, manager, id)
	if count := countLogEvents(t, manager, id, "idle-stopped after "+idleTimeout.String()); count != 1 {
		t.Fatalf("expected one idle-stopped event, got %d", count)
	}
}

func TestManagerIdleTimeoutZeroDisables(t *testing.T) {
	manager := newTestManagerWithOptions(t, Options{IdleTimeout: durationPtr(0)})
	const id = "test.idle-off"
	if _, err := manager.Install(writePluginZip(t, testManifestOptions{ID: id})); err != nil {
		t.Fatalf("install: %v", err)
	}
	info, err := manager.Enable(id)
	if err != nil {
		t.Fatalf("enable: %v", err)
	}
	time.Sleep(350 * time.Millisecond)
	current, err := manager.Get(id)
	if err != nil {
		t.Fatalf("get: %v", err)
	}
	if current.Status != "running" || current.PID != info.PID || current.IdleSince != "" {
		t.Fatalf("idle timeout 0 should disable idle stop: %+v", current)
	}
	if count := countLogEvents(t, manager, id, "idle-stopped"); count != 0 {
		t.Fatalf("unexpected idle-stopped log with timeout 0: %d", count)
	}
}

func TestManagerIdleTimerCancelledOnLifecycleChanges(t *testing.T) {
	idleTimeout := time.Second
	afterIdleTimeout := idleTimeout + 200*time.Millisecond
	t.Run("disable", func(t *testing.T) {
		manager := newTestManagerWithOptions(t, Options{IdleTimeout: durationPtr(idleTimeout)})
		const id = "test.idle-disable"
		if _, err := manager.Install(writePluginZip(t, testManifestOptions{ID: id})); err != nil {
			t.Fatalf("install: %v", err)
		}
		info, err := manager.Enable(id)
		if err != nil {
			t.Fatalf("enable: %v", err)
		}
		if _, err := manager.Disable(id); err != nil {
			t.Fatalf("disable: %v", err)
		}
		waitForProcessExit(t, info.PID, 4*time.Second)
		time.Sleep(afterIdleTimeout)
		if count := countLogEvents(t, manager, id, "idle-stopped"); count != 0 {
			t.Fatalf("disabled runtime logged idle stop: %d", count)
		}
	})

	t.Run("uninstall", func(t *testing.T) {
		manager := newTestManagerWithOptions(t, Options{IdleTimeout: durationPtr(idleTimeout)})
		const id = "test.idle-uninstall"
		if _, err := manager.Install(writePluginZip(t, testManifestOptions{ID: id})); err != nil {
			t.Fatalf("install: %v", err)
		}
		info, err := manager.Enable(id)
		if err != nil {
			t.Fatalf("enable: %v", err)
		}
		if err := manager.Uninstall(id); err != nil {
			t.Fatalf("uninstall: %v", err)
		}
		waitForProcessExit(t, info.PID, 4*time.Second)
		time.Sleep(afterIdleTimeout)
		if _, err := manager.Get(id); err == nil {
			t.Fatal("plugin still installed after uninstall")
		}
	})

	t.Run("close", func(t *testing.T) {
		manager := newTestManagerWithOptions(t, Options{IdleTimeout: durationPtr(idleTimeout)})
		const id = "test.idle-close"
		if _, err := manager.Install(writePluginZip(t, testManifestOptions{ID: id})); err != nil {
			t.Fatalf("install: %v", err)
		}
		info, err := manager.Enable(id)
		if err != nil {
			t.Fatalf("enable: %v", err)
		}
		manager.Close()
		waitForProcessExit(t, info.PID, 4*time.Second)
		time.Sleep(afterIdleTimeout)
		if count := countLogEvents(t, manager, id, "idle-stopped"); count != 0 {
			t.Fatalf("closed manager logged idle stop: %d", count)
		}
	})

	t.Run("configure", func(t *testing.T) {
		manager := newTestManagerWithOptions(t, Options{IdleTimeout: durationPtr(idleTimeout)})
		const id = "test.idle-config"
		if _, err := manager.Install(writePluginZip(t, testManifestOptions{ID: id})); err != nil {
			t.Fatalf("install: %v", err)
		}
		if _, err := manager.Enable(id); err != nil {
			t.Fatalf("enable: %v", err)
		}
		updated, err := manager.Configure(id, map[string]any{"domain": "changed.example.com"})
		if err != nil || updated.Status != "running" || updated.PID == 0 {
			t.Fatalf("configure: %+v %v", updated, err)
		}
		waitForIdle(t, manager, id)
		time.Sleep(150 * time.Millisecond)
		if count := countLogEvents(t, manager, id, "idle-stopped after"); count != 1 {
			t.Fatalf("expected one idle stop after configure, got %d", count)
		}
	})

	t.Run("upgrade", func(t *testing.T) {
		// Package upgrade performs zip/digest/file I/O before retiring the old
		// runtime, so give it a comfortable margin before the old idle timer
		// could fire.
		manager := newTestManagerWithOptions(t, Options{IdleTimeout: durationPtr(2 * time.Second)})
		const id = "test.idle-upgrade"
		if _, err := manager.Install(writePluginZip(t, testManifestOptions{ID: id, Version: "1.0.0"})); err != nil {
			t.Fatalf("install v1: %v", err)
		}
		if _, err := manager.Enable(id); err != nil {
			t.Fatalf("enable v1: %v", err)
		}
		upgraded, err := manager.Install(writePluginZip(t, testManifestOptions{ID: id, Version: "1.1.0"}))
		if err != nil || !upgraded.Enabled || upgraded.Status != "running" {
			t.Fatalf("upgrade: %+v %v", upgraded, err)
		}
		waitForIdle(t, manager, id)
		time.Sleep(150 * time.Millisecond)
		if count := countLogEvents(t, manager, id, "idle-stopped after"); count != 1 {
			t.Fatalf("expected one idle stop after upgrade, got %d", count)
		}
	})
}

func TestManagerProcessTreeCleanup(t *testing.T) {
	schema := stringConfigSchema("pid_file")

	installChildPlugin := func(t *testing.T, manager *Manager, id, mode string, timeoutMS int, pidFile string) {
		t.Helper()
		options := testManifestOptions{ID: id, Mode: mode, TimeoutMS: timeoutMS, Schema: schema}
		if _, err := manager.Install(writePluginZip(t, options)); err != nil {
			t.Fatalf("install: %v", err)
		}
		if _, err := manager.Configure(id, map[string]any{"pid_file": pidFile}); err != nil {
			t.Fatalf("configure: %v", err)
		}
	}

	t.Run("timeout kills tree", func(t *testing.T) {
		manager := newTestManager(t)
		const id = "test.tree-timeout"
		pidFile := filepath.Join(t.TempDir(), "pids")
		installChildPlugin(t, manager, id, "child-hang", 2000, pidFile)
		if _, err := manager.Enable(id); err != nil {
			t.Fatalf("enable: %v", err)
		}
		if _, err := hookRules(t, manager, id); err == nil || !strings.Contains(err.Error(), "超时") {
			t.Fatalf("expected timeout error, got %v", err)
		}
		childPID := readRecordedPIDs(t, pidFile)[0]
		waitForProcessExit(t, childPID, 5*time.Second)
		info, err := manager.Get(id)
		if err != nil || info.Status != "crashed" || info.LastError == "" || info.PID != 0 {
			t.Fatalf("unexpected timeout status: %+v %v", info, err)
		}
	})

	t.Run("crash kills tree", func(t *testing.T) {
		manager := newTestManager(t)
		const id = "test.tree-crash"
		pidFile := filepath.Join(t.TempDir(), "pids")
		installChildPlugin(t, manager, id, "child-crash", 5000, pidFile)
		if _, err := manager.Enable(id); err != nil {
			t.Fatalf("enable: %v", err)
		}
		if _, err := hookRules(t, manager, id); err == nil {
			t.Fatal("expected crash error")
		}
		childPID := readRecordedPIDs(t, pidFile)[0]
		waitForProcessExit(t, childPID, 5*time.Second)
		info, err := manager.Get(id)
		if err != nil || info.Status != "crashed" || info.LastError == "" {
			t.Fatalf("unexpected crash status: %+v %v", info, err)
		}
	})

	t.Run("idle stop kills tree", func(t *testing.T) {
		manager := newTestManagerWithOptions(t, Options{IdleTimeout: durationPtr(1500 * time.Millisecond)})
		const id = "test.tree-idle"
		pidFile := filepath.Join(t.TempDir(), "pids")
		installChildPlugin(t, manager, id, "child", 5000, pidFile)
		if _, err := manager.Enable(id); err != nil {
			t.Fatalf("enable: %v", err)
		}
		if _, err := hookRules(t, manager, id); err != nil {
			t.Fatalf("hook: %v", err)
		}
		childPID := readRecordedPIDs(t, pidFile)[0]
		if !processAlive(childPID) {
			t.Fatalf("child %d should be alive before idle stop", childPID)
		}
		waitForIdle(t, manager, id)
		waitForProcessExit(t, childPID, 5*time.Second)
	})

	t.Run("disable kills tree", func(t *testing.T) {
		manager := newTestManager(t)
		const id = "test.tree-disable"
		pidFile := filepath.Join(t.TempDir(), "pids")
		installChildPlugin(t, manager, id, "child", 5000, pidFile)
		if _, err := manager.Enable(id); err != nil {
			t.Fatalf("enable: %v", err)
		}
		if _, err := hookRules(t, manager, id); err != nil {
			t.Fatalf("hook: %v", err)
		}
		childPID := readRecordedPIDs(t, pidFile)[0]
		if !processAlive(childPID) {
			t.Fatalf("child %d should be alive before disable", childPID)
		}
		if _, err := manager.Disable(id); err != nil {
			t.Fatalf("disable: %v", err)
		}
		waitForProcessExit(t, childPID, 5*time.Second)
	})

	t.Run("close kills tree", func(t *testing.T) {
		manager := newTestManager(t)
		const id = "test.tree-close"
		pidFile := filepath.Join(t.TempDir(), "pids")
		installChildPlugin(t, manager, id, "child", 5000, pidFile)
		if _, err := manager.Enable(id); err != nil {
			t.Fatalf("enable: %v", err)
		}
		if _, err := hookRules(t, manager, id); err != nil {
			t.Fatalf("hook: %v", err)
		}
		childPID := readRecordedPIDs(t, pidFile)[0]
		if !processAlive(childPID) {
			t.Fatalf("child %d should be alive before close", childPID)
		}
		manager.Close()
		waitForProcessExit(t, childPID, 5*time.Second)
	})
}

func TestRuntimePolicyDefaultsOptionsAndEnv(t *testing.T) {
	t.Run("defaults", func(t *testing.T) {
		cleanPluginRuntimeEnv(t)
		policy, err := resolveRuntimePolicy(Options{})
		if err != nil {
			t.Fatalf("resolve defaults: %v", err)
		}
		if policy.idleTimeout != DefaultIdleTimeout {
			t.Fatalf("unexpected default idle timeout: %s", policy.idleTimeout)
		}
		if DefaultIdleTimeout != 120*time.Second {
			t.Fatalf("DefaultIdleTimeout drifted: %s", DefaultIdleTimeout)
		}
		if policy.memoryLimitBytes != uint64(DefaultMemoryLimitMB)<<20 {
			t.Fatalf("unexpected default memory limit: %d", policy.memoryLimitBytes)
		}
		if DefaultMemoryLimitMB != 256 {
			t.Fatalf("DefaultMemoryLimitMB drifted: %d", DefaultMemoryLimitMB)
		}
		if policy.maxRestartsPerWindow != 3 || policy.restartWindow != 60*time.Second {
			t.Fatalf("unexpected default restart policy: %d / %s", policy.maxRestartsPerWindow, policy.restartWindow)
		}
		if policy.maxProcesses != 8 {
			t.Fatalf("unexpected default active process limit: %d", policy.maxProcesses)
		}
	})

	t.Run("options override env", func(t *testing.T) {
		cleanPluginRuntimeEnv(t)
		_ = os.Setenv(envcompat.Name("PLUGIN_IDLE_TIMEOUT_SECONDS"), "0")
		_ = os.Setenv(envcompat.Name("PLUGIN_MEMORY_LIMIT_MB"), "32")
		_ = os.Setenv(envcompat.Name("PLUGIN_MAX_RESTARTS"), "9")
		_ = os.Setenv(envcompat.Name("PLUGIN_RESTART_WINDOW_SECONDS"), "5")
		policy, err := resolveRuntimePolicy(Options{
			IdleTimeout:          durationPtr(5 * time.Second),
			MemoryLimitMB:        64,
			MaxRestartsPerWindow: 5,
			RestartWindow:        10 * time.Second,
		})
		if err != nil {
			t.Fatalf("resolve options: %v", err)
		}
		if policy.idleTimeout != 5*time.Second || policy.memoryLimitBytes != uint64(64)<<20 ||
			policy.maxRestartsPerWindow != 5 || policy.restartWindow != 10*time.Second {
			t.Fatalf("options did not win over env: %+v", policy)
		}
	})

	t.Run("env applied when options unset", func(t *testing.T) {
		cleanPluginRuntimeEnv(t)
		_ = os.Setenv(envcompat.Name("PLUGIN_IDLE_TIMEOUT_SECONDS"), "30")
		_ = os.Setenv(envcompat.Name("PLUGIN_MEMORY_LIMIT_MB"), "128")
		_ = os.Setenv(envcompat.Name("PLUGIN_MAX_RESTARTS"), "5")
		_ = os.Setenv(envcompat.Name("PLUGIN_RESTART_WINDOW_SECONDS"), "90")
		policy, err := resolveRuntimePolicy(Options{})
		if err != nil {
			t.Fatalf("resolve env: %v", err)
		}
		if policy.idleTimeout != 30*time.Second || policy.memoryLimitBytes != uint64(128)<<20 ||
			policy.maxRestartsPerWindow != 5 || policy.restartWindow != 90*time.Second {
			t.Fatalf("unexpected env policy: %+v", policy)
		}
	})

	t.Run("legacy env fallback and canonical priority", func(t *testing.T) {
		cleanPluginRuntimeEnv(t)
		_ = os.Setenv(envcompat.LegacyName("PLUGIN_IDLE_TIMEOUT_SECONDS"), "45")
		policy, err := resolveRuntimePolicy(Options{})
		if err != nil || policy.idleTimeout != 45*time.Second {
			t.Fatalf("legacy env fallback: %+v %v", policy, err)
		}
		_ = os.Setenv(envcompat.Name("PLUGIN_IDLE_TIMEOUT_SECONDS"), "25")
		policy, err = resolveRuntimePolicy(Options{})
		if err != nil || policy.idleTimeout != 25*time.Second {
			t.Fatalf("canonical env should win over legacy: %+v %v", policy, err)
		}
	})

	t.Run("explicit options win over invalid env", func(t *testing.T) {
		cleanPluginRuntimeEnv(t)
		_ = os.Setenv(envcompat.Name("PLUGIN_IDLE_TIMEOUT_SECONDS"), "not-a-number")
		_ = os.Setenv(envcompat.Name("PLUGIN_MEMORY_LIMIT_MB"), "not-a-number")
		_ = os.Setenv(envcompat.Name("PLUGIN_MAX_RESTARTS"), "not-a-number")
		_ = os.Setenv(envcompat.Name("PLUGIN_RESTART_WINDOW_SECONDS"), "not-a-number")
		policy, err := resolveRuntimePolicy(Options{
			IdleTimeout:          durationPtr(2 * time.Second),
			MemoryLimitMB:        64,
			MaxRestartsPerWindow: 4,
			RestartWindow:        20 * time.Second,
		})
		if err != nil {
			t.Fatalf("explicit options should ignore invalid env: %v", err)
		}
		if policy.idleTimeout != 2*time.Second || policy.memoryLimitBytes != uint64(64)<<20 ||
			policy.maxRestartsPerWindow != 4 || policy.restartWindow != 20*time.Second {
			t.Fatalf("unexpected explicit policy: %+v", policy)
		}
	})

	t.Run("disabled idle option overrides env", func(t *testing.T) {
		cleanPluginRuntimeEnv(t)
		_ = os.Setenv(envcompat.Name("PLUGIN_IDLE_TIMEOUT_SECONDS"), "30")
		policy, err := resolveRuntimePolicy(Options{IdleTimeout: durationPtr(0)})
		if err != nil || policy.idleTimeout != 0 {
			t.Fatalf("explicit zero should disable idle timeout: %+v %v", policy, err)
		}
	})

	t.Run("boundary values accepted", func(t *testing.T) {
		cleanPluginRuntimeEnv(t)
		_ = os.Setenv(envcompat.Name("PLUGIN_IDLE_TIMEOUT_SECONDS"), "0")
		_ = os.Setenv(envcompat.Name("PLUGIN_MEMORY_LIMIT_MB"), "16")
		_ = os.Setenv(envcompat.Name("PLUGIN_MAX_RESTARTS"), "1")
		_ = os.Setenv(envcompat.Name("PLUGIN_RESTART_WINDOW_SECONDS"), "1")
		policy, err := resolveRuntimePolicy(Options{})
		if err != nil || policy.idleTimeout != 0 || policy.memoryLimitBytes != uint64(16)<<20 ||
			policy.maxRestartsPerWindow != 1 || policy.restartWindow != time.Second {
			t.Fatalf("lower boundary env rejected: %+v %v", policy, err)
		}
		_ = os.Setenv(envcompat.Name("PLUGIN_IDLE_TIMEOUT_SECONDS"), "86400")
		_ = os.Setenv(envcompat.Name("PLUGIN_MEMORY_LIMIT_MB"), "4096")
		_ = os.Setenv(envcompat.Name("PLUGIN_MAX_RESTARTS"), "100")
		_ = os.Setenv(envcompat.Name("PLUGIN_RESTART_WINDOW_SECONDS"), "86400")
		policy, err = resolveRuntimePolicy(Options{})
		if err != nil || policy.idleTimeout != 24*time.Hour || policy.memoryLimitBytes != uint64(4096)<<20 ||
			policy.maxRestartsPerWindow != 100 || policy.restartWindow != 24*time.Hour {
			t.Fatalf("upper boundary env rejected: %+v %v", policy, err)
		}
	})
}

func TestRuntimePolicyRejectsInvalidValues(t *testing.T) {
	envCase := func(suffix, value string) func(*testing.T) {
		return func(t *testing.T) {
			_ = os.Setenv(envcompat.Name(suffix), value)
		}
	}
	cases := []struct {
		name    string
		setup   func(*testing.T)
		options Options
	}{
		{name: "idle negative option", options: Options{IdleTimeout: durationPtr(-time.Second)}},
		{name: "idle too large option", options: Options{IdleTimeout: durationPtr(MaxIdleTimeout + time.Second)}},
		{name: "memory too small option", options: Options{MemoryLimitMB: 15}},
		{name: "memory too large option", options: Options{MemoryLimitMB: 4097}},
		{name: "memory negative option", options: Options{MemoryLimitMB: -1}},
		{name: "restarts negative option", options: Options{MaxRestartsPerWindow: -1}},
		{name: "restarts too large option", options: Options{MaxRestartsPerWindow: 101}},
		{name: "restart window negative option", options: Options{RestartWindow: -time.Second}},
		{name: "restart window too large option", options: Options{RestartWindow: MaxRestartWindow + time.Second}},
		{name: "idle env negative", setup: envCase("PLUGIN_IDLE_TIMEOUT_SECONDS", "-1")},
		{name: "idle env not integer", setup: envCase("PLUGIN_IDLE_TIMEOUT_SECONDS", "abc")},
		{name: "idle env empty", setup: envCase("PLUGIN_IDLE_TIMEOUT_SECONDS", "")},
		{name: "idle env too large", setup: envCase("PLUGIN_IDLE_TIMEOUT_SECONDS", "86401")},
		{name: "memory env too small", setup: envCase("PLUGIN_MEMORY_LIMIT_MB", "15")},
		{name: "memory env too large", setup: envCase("PLUGIN_MEMORY_LIMIT_MB", "4097")},
		{name: "memory env not integer", setup: envCase("PLUGIN_MEMORY_LIMIT_MB", "x")},
		{name: "restarts env zero", setup: envCase("PLUGIN_MAX_RESTARTS", "0")},
		{name: "restarts env too large", setup: envCase("PLUGIN_MAX_RESTARTS", "101")},
		{name: "restart window env zero", setup: envCase("PLUGIN_RESTART_WINDOW_SECONDS", "0")},
		{name: "restart window env too large", setup: envCase("PLUGIN_RESTART_WINDOW_SECONDS", "86401")},
		{name: "restart window env not integer", setup: envCase("PLUGIN_RESTART_WINDOW_SECONDS", "soon")},
	}
	for _, testCase := range cases {
		t.Run(testCase.name, func(t *testing.T) {
			cleanPluginRuntimeEnv(t)
			if testCase.setup != nil {
				testCase.setup(t)
			}
			if _, err := resolveRuntimePolicy(testCase.options); err == nil {
				t.Fatalf("expected invalid policy error for %+v", testCase.options)
			}
		})
	}
}

func TestNewManagerRejectsInvalidRuntimeOptions(t *testing.T) {
	cleanPluginRuntimeEnv(t)
	root := filepath.Join(t.TempDir(), "plugins")
	if _, err := NewManager(Options{Root: root, MemoryLimitMB: 8}); err == nil {
		t.Fatal("expected invalid memory option to be rejected")
	}
	if _, err := os.Stat(root); !os.IsNotExist(err) {
		t.Fatalf("invalid options should fail before creating plugin root: %v", err)
	}
	t.Setenv(envcompat.Name("PLUGIN_IDLE_TIMEOUT_SECONDS"), "bad")
	if _, err := NewManager(Options{Root: root}); err == nil {
		t.Fatal("expected invalid idle env to be rejected")
	}
	manager, err := NewManager(Options{Root: root, IdleTimeout: durationPtr(time.Second)})
	if err != nil {
		t.Fatalf("explicit option should win over invalid env: %v", err)
	}
	manager.Close()
}

func TestManagerIdleTimeoutEnvDisable(t *testing.T) {
	cleanPluginRuntimeEnv(t)
	t.Setenv(envcompat.Name("PLUGIN_IDLE_TIMEOUT_SECONDS"), "0")
	manager := newTestManager(t)
	const id = "test.idle-env-off"
	if _, err := manager.Install(writePluginZip(t, testManifestOptions{ID: id})); err != nil {
		t.Fatalf("install: %v", err)
	}
	info, err := manager.Enable(id)
	if err != nil {
		t.Fatalf("enable: %v", err)
	}
	time.Sleep(300 * time.Millisecond)
	current, err := manager.Get(id)
	if err != nil || current.Status != "running" || current.PID != info.PID {
		t.Fatalf("env idle timeout 0 should disable idle stop: %+v %v", current, err)
	}
}

func TestPluginInfoJSONStatusFields(t *testing.T) {
	idle := PluginInfo{Status: "idle", IdleSince: "2027-01-02T03:04:05Z"}
	data, err := json.Marshal(idle)
	if err != nil {
		t.Fatalf("marshal idle info: %v", err)
	}
	var decoded map[string]any
	if err := json.Unmarshal(data, &decoded); err != nil {
		t.Fatalf("decode idle info: %v", err)
	}
	if decoded["status"] != "idle" || decoded["idle_since"] != "2027-01-02T03:04:05Z" {
		t.Fatalf("unexpected idle JSON: %s", data)
	}
	running := PluginInfo{Status: "running", PID: 42}
	data, err = json.Marshal(running)
	if err != nil {
		t.Fatalf("marshal running info: %v", err)
	}
	if strings.Contains(string(data), "idle_since") {
		t.Fatalf("running JSON should omit idle_since: %s", data)
	}
}
