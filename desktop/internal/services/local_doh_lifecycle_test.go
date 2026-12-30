package services

import (
	"context"
	"errors"
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"testing"
	"time"
)

func newActivatedLocalDoHForLifecycleTest(t *testing.T, dir string, port int) (*localDoHService, *fakeChromePolicyRegistry) {
	t.Helper()
	registry := newFakeChromePolicyRegistry()
	service := newLocalDoHService(dir, registry)
	withTestUserSID(service.policy, testChromePolicyUserSID)
	service.healthCheck = func(context.Context, string, []byte) error { return nil }
	_, material, err := service.prepareStart(port)
	if err != nil {
		t.Fatal(err)
	}
	if err := service.activate(context.Background(), port, localDoHURL(port), material); err != nil {
		t.Fatal(err)
	}
	return service, registry
}

func newLocalDoHEngineForLifecycleTest(t *testing.T, dir string, localDoH *localDoHService) *EngineService {
	t.Helper()
	t.Setenv("LINKPILOT_DATA_DIR", dir)
	return &EngineService{
		settings:      NewSettingsService(),
		lifecycleGate: make(chan struct{}, 1),
		localDoH:      localDoH,
	}
}

func TestLocalDoHFailedActivationRemovesCertificateChainWithoutPolicyWrites(t *testing.T) {
	dir := t.TempDir()
	registry := newFakeChromePolicyRegistry()
	registry.setExisting(chromePolicyRootHKCU, chromePolicyRegistryPath, chromePolicyModeValue, "automatic", true)
	before := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath)
	service := newLocalDoHService(dir, registry)
	withTestUserSID(service.policy, testChromePolicyUserSID)
	service.healthCheck = func(context.Context, string, []byte) error { return nil }
	_, material, err := service.prepareStart(23010)
	if err != nil {
		t.Fatal(err)
	}
	service.healthCheck = func(context.Context, string, []byte) error {
		return errors.New("handshake failed")
	}
	if err := service.activate(context.Background(), 23010, localDoHURL(23010), material); err == nil {
		t.Fatal("failed activation unexpectedly succeeded")
	}
	if _, statErr := os.Stat(filepath.Join(dir, "local_doh")); !errors.Is(statErr, os.ErrNotExist) {
		t.Fatalf("failed activation left generated certificate directory: %v", statErr)
	}
	status := service.status(AppSettings{LocalDoHEnabled: true, LocalDoHPort: 23010})
	if status == nil || status.Running || status.Error == "" ||
		status.CACertPath != filepath.Join(dir, "local_doh", localDoHRootCertFile) {
		t.Fatalf("status after failed activation = %+v", status)
	}
	if after := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); !reflect.DeepEqual(after, before) {
		t.Fatalf("failed activation changed Chrome policy: before=%#v after=%#v", before, after)
	}
	if lists, deletes := registry.callCounts(); lists != 0 || deletes != 0 {
		t.Fatalf("activation touched legacy registry: lists=%d deletes=%d", lists, deletes)
	}
}

func TestLocalDoHDisableWithLegacyCleanupFailureStillClosesListenerAndRemovesCerts(t *testing.T) {
	dir := t.TempDir()
	const port = 23011
	localDoH, registry := newActivatedLocalDoHForLifecycleTest(t, dir, port)
	seedLegacyOwnedPolicy(t, dir, registry)
	registry.setExisting(chromePolicyRootHKCU, chromePolicyRegistryPath, "HomepageLocation", "https://example.test", true)
	registry.failDelete[chromePolicyModeValue] = errors.New("Access is denied.")
	preExisting := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath)
	_ = preExisting

	activePort := port
	engine := newLocalDoHEngineForLifecycleTest(t, dir, localDoH)
	engine.localDoHConfigure = func(_ context.Context, payload map[string]any) (string, error) {
		if enabled, _ := payload["enabled"].(bool); !enabled {
			activePort = 0
			return "", nil
		}
		next, _ := payload["port"].(int)
		activePort = next
		return localDoHURL(next), nil
	}
	ctx := context.Background()
	if _, _, err := engine.ApplySettingsUpdate(ctx, AppSettings{LocalDoHEnabled: true, LocalDoHPort: port}, []string{"local_doh_enabled", "local_doh_port"}); err != nil {
		t.Fatal(err)
	}
	if _, _, err := engine.ApplySettingsUpdate(ctx, AppSettings{LocalDoHEnabled: false}, []string{"local_doh_enabled"}); err != nil {
		t.Fatalf("disable failed despite legacy cleanup being best-effort: %v", err)
	}
	if engine.settings.Get().LocalDoHEnabled || activePort != 0 {
		t.Fatalf("disable incomplete: enabled=%t activePort=%d", engine.settings.Get().LocalDoHEnabled, activePort)
	}
	if _, err := os.Stat(filepath.Join(dir, "local_doh")); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("disable left certificate directory: %v", err)
	}
	if _, err := os.Stat(filepath.Join(dir, chromePolicyStateFile)); err != nil {
		t.Fatalf("cleanup failure lost ownership state: %v", err)
	}
	snapshot := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath)
	if snapshot[chromePolicyModeValue] != "secure" {
		t.Fatalf("failed delete lost legacy value: %#v", snapshot)
	}
	if snapshot["HomepageLocation"] != "https://example.test" {
		t.Fatalf("unrelated policy changed: %#v", snapshot)
	}

	// Once the helper is available again, cleanup removes remaining owned values
	// and ownership state while preserving unrelated policy.
	delete(registry.failDelete, chromePolicyModeValue)
	if err := localDoH.cleanup(); err != nil {
		t.Fatal(err)
	}
	snapshot = registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath)
	if len(snapshot) != 1 || snapshot["HomepageLocation"] != "https://example.test" {
		t.Fatalf("retry legacy cleanup result = %#v", snapshot)
	}
	checkChromePolicyStateAbsent(t, dir)
}

func TestLocalDoHDisableListenerCloseFailureRollsBackRunningState(t *testing.T) {
	dir := t.TempDir()
	const port = 23012
	localDoH, registry := newActivatedLocalDoHForLifecycleTest(t, dir, port)
	registry.setExisting(chromePolicyRootHKCU, chromePolicyRegistryPath, "HomepageLocation", "https://example.test", true)
	before := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath)

	activePort := port
	failClose := true
	engine := newLocalDoHEngineForLifecycleTest(t, dir, localDoH)
	engine.localDoHConfigure = func(_ context.Context, payload map[string]any) (string, error) {
		if enabled, _ := payload["enabled"].(bool); !enabled {
			if failClose {
				return "", errors.New("listener close failed")
			}
			activePort = 0
			return "", nil
		}
		next, _ := payload["port"].(int)
		activePort = next
		return localDoHURL(next), nil
	}
	ctx := context.Background()
	if _, _, err := engine.ApplySettingsUpdate(ctx, AppSettings{LocalDoHEnabled: true, LocalDoHPort: port}, []string{"local_doh_enabled", "local_doh_port"}); err != nil {
		t.Fatal(err)
	}
	if _, _, err := engine.ApplySettingsUpdate(ctx, AppSettings{LocalDoHEnabled: false}, []string{"local_doh_enabled"}); err == nil {
		t.Fatal("disable with listener close failure unexpectedly succeeded")
	}
	if !engine.settings.Get().LocalDoHEnabled || activePort != port {
		t.Fatalf("failed listener close changed settings/listener: enabled=%t activePort=%d", engine.settings.Get().LocalDoHEnabled, activePort)
	}
	status := localDoH.status(engine.settings.Get())
	if status == nil || !status.Running || !strings.Contains(status.Error, "关闭本地 DoH 监听失败") {
		t.Fatalf("status after listener close failure = %+v", status)
	}
	if _, err := os.Stat(filepath.Join(dir, "local_doh", localDoHRootCertFile)); err != nil {
		t.Fatalf("certificate chain was removed after listener close failure: %v", err)
	}
	if after := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); !reflect.DeepEqual(after, before) {
		t.Fatalf("listener close failure changed Chrome policy: before=%#v after=%#v", before, after)
	}

	failClose = false
	if _, _, err := engine.ApplySettingsUpdate(ctx, AppSettings{LocalDoHEnabled: false}, []string{"local_doh_enabled"}); err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(filepath.Join(dir, "local_doh")); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("certificate directory remained after retry disable: %v", err)
	}
	if after := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); !reflect.DeepEqual(after, before) {
		t.Fatalf("disable changed Chrome policy: before=%#v after=%#v", before, after)
	}
	if lists, deletes := registry.callCounts(); lists != 0 || deletes != 0 {
		t.Fatalf("disable without legacy state touched registry: lists=%d deletes=%d", lists, deletes)
	}
}

func TestLocalDoHCleanupAndStopPathsIgnoreLegacyCleanupFailure(t *testing.T) {
	dir := t.TempDir()
	const port = 23013
	localDoH, registry := newActivatedLocalDoHForLifecycleTest(t, dir, port)
	seedLegacyOwnedPolicy(t, dir, registry)
	registry.failDelete[chromePolicyModeValue] = errors.New("Access is denied.")

	if err := localDoH.cleanup(); err != nil {
		t.Fatalf("cleanup failed on legacy policy cleanup error: %v", err)
	}
	if localDoH.isRunning() {
		t.Fatal("cleanup did not clear running state")
	}
	if _, err := os.Stat(filepath.Join(dir, "local_doh", localDoHRootCertFile)); err != nil {
		t.Fatalf("normal cleanup removed persistent certificate chain: %v", err)
	}
	if _, err := os.Stat(filepath.Join(dir, "local_doh", localDoHRuntimeDirName)); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("normal cleanup left runtime certificate directory: %v", err)
	}
	if _, err := os.Stat(filepath.Join(dir, chromePolicyStateFile)); err != nil {
		t.Fatalf("cleanup failure lost ownership state for retry: %v", err)
	}

	// abortPrepared (start failure rollback) also ignores policy cleanup failure
	// while removing runtime and persistent certificates.
	if err := localDoH.abortPrepared(); err != nil {
		t.Fatalf("abortPrepared failed on legacy policy cleanup error: %v", err)
	}
	if _, err := os.Stat(filepath.Join(dir, "local_doh")); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("abortPrepared left certificate directory: %v", err)
	}
	if _, err := os.Stat(filepath.Join(dir, chromePolicyStateFile)); err != nil {
		t.Fatalf("abortPrepared lost ownership state for retry: %v", err)
	}
}

func TestLocalDoHHotPortChangeUpdatesStatusWithoutPolicyWrites(t *testing.T) {
	dir := t.TempDir()
	const port = 23020
	localDoH, registry := newActivatedLocalDoHForLifecycleTest(t, dir, port)
	registry.setExisting(chromePolicyRootHKCU, chromePolicyRegistryPath, chromePolicyModeValue, "automatic", true)
	before := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath)

	activePort := port
	healthFail := false
	engine := newLocalDoHEngineForLifecycleTest(t, dir, localDoH)
	engine.localDoHConfigure = func(_ context.Context, payload map[string]any) (string, error) {
		if enabled, _ := payload["enabled"].(bool); !enabled {
			activePort = 0
			return "", nil
		}
		next, _ := payload["port"].(int)
		activePort = next
		return localDoHURL(next), nil
	}
	ctx := context.Background()
	if _, _, err := engine.ApplySettingsUpdate(ctx, AppSettings{LocalDoHEnabled: true, LocalDoHPort: port}, []string{"local_doh_enabled", "local_doh_port"}); err != nil {
		t.Fatal(err)
	}
	updated, _, err := engine.ApplySettingsUpdate(ctx, AppSettings{LocalDoHPort: 23021}, []string{"local_doh_port"})
	if err != nil {
		t.Fatal(err)
	}
	if !updated.LocalDoHEnabled || updated.LocalDoHPort != 23021 || activePort != 23021 {
		t.Fatalf("hot port change incomplete: settings=%+v activePort=%d", updated, activePort)
	}
	status := localDoH.status(engine.settings.Get())
	if status == nil || !status.Running || status.Port != 23021 || status.URL != localDoHURL(23021) {
		t.Fatalf("status after hot port change = %+v", status)
	}
	if _, err := os.Stat(filepath.Join(dir, "local_doh", localDoHRuntimeDirName)); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("hot port change left runtime dir: %v", err)
	}

	// A post-configure health failure restores the previous listener/port.
	localDoH.healthCheck = func(context.Context, string, []byte) error {
		if healthFail {
			return errors.New("health failed")
		}
		return nil
	}
	healthFail = true
	if _, _, err := engine.ApplySettingsUpdate(ctx, AppSettings{LocalDoHPort: 23022}, []string{"local_doh_port"}); err == nil {
		t.Fatal("hot port change with health failure unexpectedly succeeded")
	}
	if engine.settings.Get().LocalDoHPort != 23021 || activePort != 23021 {
		t.Fatalf("failed port change incomplete rollback: settingsPort=%d activePort=%d", engine.settings.Get().LocalDoHPort, activePort)
	}
	status = localDoH.status(engine.settings.Get())
	if status == nil || !status.Running || status.Port != 23021 || status.URL != localDoHURL(23021) {
		t.Fatalf("status after failed port change = %+v", status)
	}
	if after := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); !reflect.DeepEqual(after, before) {
		t.Fatalf("hot port change wrote Chrome policy: before=%#v after=%#v", before, after)
	}
	if lists, deletes := registry.callCounts(); lists != 0 || deletes != 0 {
		t.Fatalf("hot port change touched legacy registry: lists=%d deletes=%d", lists, deletes)
	}
}

func TestLocalDoHRenewalReloadsCertificatesWithoutPolicyWrites(t *testing.T) {
	baseDir := t.TempDir()
	registry := newFakeChromePolicyRegistry()
	registry.setExisting(chromePolicyRootHKCU, chromePolicyRegistryPath, chromePolicyModeValue, "automatic", true)
	before := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath)
	localDoH := newLocalDoHService(baseDir, registry)
	withTestUserSID(localDoH.policy, testChromePolicyUserSID)
	localDoH.healthCheck = func(context.Context, string, []byte) error { return nil }
	const port = 23000
	_, material, err := localDoH.prepareStart(port)
	if err != nil {
		t.Fatal(err)
	}
	if err := localDoH.activate(context.Background(), port, localDoHURL(port), material); err != nil {
		t.Fatal(err)
	}
	engine := newLocalDoHEngineForLifecycleTest(t, baseDir, localDoH)
	var reloadPorts []int
	engine.localDoHConfigure = func(_ context.Context, payload map[string]any) (string, error) {
		port, _ := payload["port"].(int)
		reloadPorts = append(reloadPorts, port)
		return localDoHURL(port), nil
	}
	rootBefore, err := os.ReadFile(filepath.Join(baseDir, "local_doh", localDoHRootCertFile))
	if err != nil {
		t.Fatal(err)
	}
	leafBefore, err := os.ReadFile(filepath.Join(baseDir, "local_doh", localDoHLeafCertFile))
	if err != nil {
		t.Fatal(err)
	}
	ctx := context.Background()

	// Leaf rotation reloads the listener without changing the root CA/export.
	later := time.Now().Add(localDoHLeafValidity - localDoHLeafRotateEarly/2)
	localDoH.certs.now = func() time.Time { return later }
	rotated, err := engine.renewLocalDoHIfNeeded(ctx, later)
	if err != nil || !rotated {
		t.Fatalf("leaf renewal = rotated=%t err=%v", rotated, err)
	}
	rootAfterLeaf, err := os.ReadFile(filepath.Join(baseDir, "local_doh", localDoHRootCertFile))
	if err != nil {
		t.Fatal(err)
	}
	leafAfter, err := os.ReadFile(filepath.Join(baseDir, "local_doh", localDoHLeafCertFile))
	if err != nil {
		t.Fatal(err)
	}
	if !reflect.DeepEqual(rootAfterLeaf, rootBefore) {
		t.Fatal("leaf renewal replaced the root CA")
	}
	if reflect.DeepEqual(leafAfter, leafBefore) {
		t.Fatal("leaf renewal did not rotate the leaf certificate")
	}

	// Root rotation exports a new root_ca.der at the same status path.
	rootLater := time.Now().Add(localDoHRootValidity - localDoHRootRotateEarly/2)
	localDoH.certs.now = func() time.Time { return rootLater }
	rotated, err = engine.renewLocalDoHIfNeeded(ctx, rootLater)
	if err != nil || !rotated {
		t.Fatalf("root renewal = rotated=%t err=%v", rotated, err)
	}
	rootAfter, err := os.ReadFile(filepath.Join(baseDir, "local_doh", localDoHRootCertFile))
	if err != nil {
		t.Fatal(err)
	}
	if reflect.DeepEqual(rootAfter, rootBefore) {
		t.Fatal("root renewal did not rotate root_ca.der")
	}
	if len(reloadPorts) != 2 || reloadPorts[0] != port || reloadPorts[1] != port {
		t.Fatalf("listener reload ports = %#v", reloadPorts)
	}
	status := localDoH.status(AppSettings{LocalDoHEnabled: true, LocalDoHPort: port})
	if status == nil || !status.Running || status.CACertPath != filepath.Join(baseDir, "local_doh", localDoHRootCertFile) {
		t.Fatalf("status after renewal = %+v", status)
	}
	if after := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); !reflect.DeepEqual(after, before) {
		t.Fatalf("renewal changed Chrome policy: before=%#v after=%#v", before, after)
	}
	if lists, deletes := registry.callCounts(); lists != 0 || deletes != 0 {
		t.Fatalf("renewal touched legacy registry: lists=%d deletes=%d", lists, deletes)
	}
}

func TestLocalDoHRenewalHealthFailureRollsBackOrRemovesCertificates(t *testing.T) {
	baseDir := t.TempDir()
	localDoH, _ := newActivatedLocalDoHForLifecycleTest(t, baseDir, 23030)
	engine := newLocalDoHEngineForLifecycleTest(t, baseDir, localDoH)
	var reloads []int
	engine.localDoHConfigure = func(_ context.Context, payload map[string]any) (string, error) {
		port, _ := payload["port"].(int)
		reloads = append(reloads, port)
		return localDoHURL(port), nil
	}
	leafBefore, err := os.ReadFile(filepath.Join(baseDir, "local_doh", localDoHLeafCertFile))
	if err != nil {
		t.Fatal(err)
	}
	later := time.Now().Add(localDoHLeafValidity - localDoHLeafRotateEarly/2)
	localDoH.certs.now = func() time.Time { return later }
	localDoH.healthCheck = func(context.Context, string, []byte) error {
		return errors.New("health failed")
	}
	rotated, err := engine.renewLocalDoHIfNeeded(context.Background(), later)
	if err == nil || rotated {
		t.Fatalf("failed renewal = rotated=%t err=%v", rotated, err)
	}
	// First reload uses the rotated new material; rollback reloads the snapshot.
	if len(reloads) < 2 {
		t.Fatalf("failed renewal did not attempt rollback reload: %#v", reloads)
	}
	leafAfter, err := os.ReadFile(filepath.Join(baseDir, "local_doh", localDoHLeafCertFile))
	if err != nil {
		t.Fatal(err)
	}
	if !reflect.DeepEqual(leafAfter, leafBefore) {
		t.Fatal("failed renewal did not restore previous leaf certificate")
	}
	status := localDoH.status(AppSettings{LocalDoHEnabled: true, LocalDoHPort: 23030})
	if status == nil || !status.Running || status.Error == "" {
		t.Fatalf("status after failed renewal = %+v", status)
	}
}
