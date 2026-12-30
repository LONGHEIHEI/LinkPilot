package services

import (
	"context"
	"errors"
	"os"
	"path/filepath"
	"strings"
	"testing"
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

func TestLocalDoHFailedActivationPolicyFailureRemovesCertificateChain(t *testing.T) {
	dir := t.TempDir()
	registry := newFakeChromePolicyRegistry()
	service := newLocalDoHService(dir, registry)
	withTestUserSID(service.policy, testChromePolicyUserSID)
	service.healthCheck = func(context.Context, string, []byte) error { return nil }
	_, material, err := service.prepareStart(23010)
	if err != nil {
		t.Fatal(err)
	}
	registry.failSet[chromePolicyTemplatesValue] = errors.New("Access is denied.")
	if err := service.activate(context.Background(), 23010, localDoHURL(23010), material); err == nil {
		t.Fatal("activation with policy write failure unexpectedly succeeded")
	}
	if _, statErr := os.Stat(filepath.Join(dir, "local_doh")); !errors.Is(statErr, os.ErrNotExist) {
		t.Fatalf("failed activation left generated certificate directory: %v", statErr)
	}
	checkChromePolicyStateAbsent(t, dir)
	if snapshot := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); len(snapshot) != 0 {
		t.Fatalf("failed activation left policy values: %#v", snapshot)
	}
	if status := service.status(AppSettings{LocalDoHEnabled: true, LocalDoHPort: 23010}); status == nil || status.Running || status.PolicyApplied || status.Error == "" {
		t.Fatalf("status after failed activation = %+v", status)
	}
}

func TestLocalDoHActivationCleanupFailureRetainsOwnershipAndCertificates(t *testing.T) {
	dir := t.TempDir()
	const port = 23015
	localDoH, registry := newActivatedLocalDoHForLifecycleTest(t, dir, port)
	registry.failDelete[chromePolicyModeValue] = errors.New("Access is denied.")
	localDoH.healthCheck = func(context.Context, string, []byte) error {
		return errors.New("handshake failed")
	}
	_, material, err := localDoH.prepareStart(port)
	if err != nil {
		t.Fatal(err)
	}
	if err := localDoH.activate(context.Background(), port, localDoHURL(port), material); err == nil {
		t.Fatal("activation with policy cleanup failure unexpectedly succeeded")
	}
	if snapshot := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); snapshot[chromePolicyModeValue] != "secure" {
		t.Fatalf("policy cleanup failure lost ownership values: %#v", snapshot)
	}
	if _, err := os.Stat(filepath.Join(dir, chromePolicyStateFile)); err != nil {
		t.Fatalf("policy cleanup failure removed ownership state: %v", err)
	}
	if _, err := os.Stat(filepath.Join(dir, "local_doh", localDoHRootCertFile)); err != nil {
		t.Fatalf("policy cleanup failure removed certificate chain: %v", err)
	}
	if status := localDoH.status(AppSettings{LocalDoHEnabled: true, LocalDoHPort: port}); status == nil || status.PolicyApplied || status.Error == "" {
		t.Fatalf("status after activation cleanup failure = %+v", status)
	}

	// Once the helper is available, stop cleanup succeeds and removes policy.
	delete(registry.failDelete, chromePolicyModeValue)
	if err := localDoH.cleanupPolicyForStop(); err != nil {
		t.Fatal(err)
	}
	if snapshot := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); len(snapshot) != 0 {
		t.Fatalf("policy remained after retry cleanup: %#v", snapshot)
	}
}

func TestLocalDoHRollbackRetentionKeepsListenerStateForRetry(t *testing.T) {
	dir := t.TempDir()
	localDoH, registry := newActivatedLocalDoHForLifecycleTest(t, dir, 23016)
	registry.failDelete[chromePolicyModeValue] = errors.New("Access is denied.")
	if err := localDoH.cleanupPolicyForStop(); err == nil {
		t.Fatal("policy cleanup failure unexpectedly succeeded")
	}
	localDoH.retainRunningAfterRollback(23016)
	if !localDoH.isRunning() {
		t.Fatal("rollback retention did not keep local DoH marked running")
	}
	status := localDoH.status(AppSettings{LocalDoHEnabled: true, LocalDoHPort: 23016})
	if status == nil || !status.Running || status.Error == "" {
		t.Fatalf("status after rollback retention = %+v", status)
	}
	delete(registry.failDelete, chromePolicyModeValue)
	if err := localDoH.cleanupPolicyForStop(); err != nil {
		t.Fatal(err)
	}
	if err := localDoH.cleanup(); err != nil {
		t.Fatal(err)
	}
}

func TestLocalDoHDisablePolicyFailureKeepsListenerAndCertificates(t *testing.T) {
	dir := t.TempDir()
	const port = 23011
	localDoH, registry := newActivatedLocalDoHForLifecycleTest(t, dir, port)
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
	registry.failDelete[chromePolicyModeValue] = errors.New("Access is denied.")
	if _, _, err := engine.ApplySettingsUpdate(ctx, AppSettings{LocalDoHEnabled: false}, []string{"local_doh_enabled"}); err == nil {
		t.Fatal("disable with policy cleanup failure unexpectedly succeeded")
	}
	if !engine.settings.Get().LocalDoHEnabled {
		t.Fatalf("settings rolled back past failed policy cleanup: %+v", engine.settings.Get())
	}
	if activePort != port {
		t.Fatalf("listener was closed despite policy cleanup failure: activePort=%d", activePort)
	}
	status := localDoH.status(engine.settings.Get())
	if status == nil || !status.Running || !status.PolicyApplied || status.Error == "" {
		t.Fatalf("status after policy cleanup failure = %+v", status)
	}
	if snapshot := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); snapshot[chromePolicyModeValue] != "secure" {
		t.Fatalf("failed policy cleanup left mode value missing: %#v", snapshot)
	}
	if _, err := os.Stat(filepath.Join(dir, "local_doh", localDoHRootCertFile)); err != nil {
		t.Fatalf("certificate chain was removed despite policy cleanup failure: %v", err)
	}
	if _, err := os.Stat(filepath.Join(dir, chromePolicyStateFile)); err != nil {
		t.Fatalf("ownership state was removed despite policy cleanup failure: %v", err)
	}

	// Once policy cleanup succeeds, retry completes the disable and removes certificates.
	delete(registry.failDelete, chromePolicyModeValue)
	if _, _, err := engine.ApplySettingsUpdate(ctx, AppSettings{LocalDoHEnabled: false}, []string{"local_doh_enabled"}); err != nil {
		t.Fatal(err)
	}
	if engine.settings.Get().LocalDoHEnabled || activePort != 0 {
		t.Fatalf("retry disable incomplete: enabled=%t activePort=%d", engine.settings.Get().LocalDoHEnabled, activePort)
	}
	if snapshot := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); len(snapshot) != 0 {
		t.Fatalf("policy remained after retry disable: %#v", snapshot)
	}
	if _, err := os.Stat(filepath.Join(dir, "local_doh")); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("certificate directory remained after retry disable: %v", err)
	}
	checkChromePolicyStateAbsent(t, dir)
}

func TestLocalDoHDisableListenerCloseFailureRestoresPolicy(t *testing.T) {
	dir := t.TempDir()
	const port = 23012
	localDoH, registry := newActivatedLocalDoHForLifecycleTest(t, dir, port)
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
	if status == nil || !status.Running || !status.PolicyApplied || !strings.Contains(status.Error, "关闭本地 DoH 监听失败") {
		t.Fatalf("status after listener close failure = %+v", status)
	}
	snapshot := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath)
	if len(snapshot) != 3 || !strings.Contains(snapshot[chromePolicyTemplatesValue], ":23012/") {
		t.Fatalf("policy was not restored for the running listener: %#v", snapshot)
	}
	if _, err := os.Stat(filepath.Join(dir, "local_doh", localDoHRootCertFile)); err != nil {
		t.Fatalf("certificate chain was removed after listener close failure: %v", err)
	}
	if _, err := os.Stat(filepath.Join(dir, chromePolicyStateFile)); err != nil {
		t.Fatalf("ownership state was not restored after listener close failure: %v", err)
	}

	failClose = false
	if _, _, err := engine.ApplySettingsUpdate(ctx, AppSettings{LocalDoHEnabled: false}, []string{"local_doh_enabled"}); err != nil {
		t.Fatal(err)
	}
	if snapshot := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); len(snapshot) != 0 {
		t.Fatalf("policy remained after retry disable: %#v", snapshot)
	}
	if _, err := os.Stat(filepath.Join(dir, "local_doh")); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("certificate directory remained after retry disable: %v", err)
	}
}

func TestLocalDoHStopAbortsBeforeStoppingEngineWhenPolicyCleanupFails(t *testing.T) {
	dir := t.TempDir()
	const port = 23013
	localDoH, registry := newActivatedLocalDoHForLifecycleTest(t, dir, port)
	registry.failDelete[chromePolicyModeValue] = errors.New("Access is denied.")
	engine := &EngineService{localDoH: localDoH}

	// A nil client proves stopLocked aborts before any TUN/engine stop RPC.
	if _, err := engine.stopLocked(context.Background()); err == nil {
		t.Fatal("stop with policy cleanup failure unexpectedly succeeded")
	}
	if !localDoH.isRunning() {
		t.Fatal("local DoH listener state was discarded despite policy cleanup failure")
	}
	if snapshot := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); snapshot[chromePolicyModeValue] != "secure" {
		t.Fatalf("failing policy value disappeared: %#v", snapshot)
	}
	if _, err := os.Stat(filepath.Join(dir, "local_doh", localDoHRootCertFile)); err != nil {
		t.Fatalf("certificate chain was removed despite failed stop: %v", err)
	}

	delete(registry.failDelete, chromePolicyModeValue)
	if err := localDoH.cleanupPolicyForStop(); err != nil {
		t.Fatal(err)
	}
	if snapshot := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); len(snapshot) != 0 {
		t.Fatalf("policy remained after stop cleanup retry: %#v", snapshot)
	}
	if err := localDoH.cleanup(); err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(filepath.Join(dir, "local_doh", localDoHRootCertFile)); err != nil {
		t.Fatalf("normal stop removed persistent certificate chain: %v", err)
	}
	if _, err := os.Stat(filepath.Join(dir, "local_doh", localDoHRuntimeDirName)); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("normal stop left runtime certificate directory: %v", err)
	}
}

func TestLocalDoHStartupDisabledRemovesCertificateChainAndEnabledRetainsIt(t *testing.T) {
	dir := t.TempDir()
	const port = 23014
	_, registry := newActivatedLocalDoHForLifecycleTest(t, dir, port)
	if snapshot := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); len(snapshot) != 3 {
		t.Fatalf("setup policy = %#v", snapshot)
	}

	disabled := newLocalDoHService(dir, registry)
	withTestUserSID(disabled.policy, testChromePolicyUserSID)
	if err := disabled.recoverStartup(false); err != nil {
		t.Fatal(err)
	}
	if snapshot := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); len(snapshot) != 0 {
		t.Fatalf("stale policy remained after disabled startup: %#v", snapshot)
	}
	if _, err := os.Stat(filepath.Join(dir, "local_doh")); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("disabled startup left certificate directory: %v", err)
	}
	checkChromePolicyStateAbsent(t, dir)

	// Populate a persistent chain again; enabled startup keeps the chain while
	// cleaning stale runtime material.
	ensureTestLocalDoHCertificate(t, dir)
	enabled := newLocalDoHService(dir, registry)
	withTestUserSID(enabled.policy, testChromePolicyUserSID)
	if err := enabled.recoverStartup(true); err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(filepath.Join(dir, "local_doh", localDoHRootCertFile)); err != nil {
		t.Fatalf("enabled startup removed persistent certificate chain: %v", err)
	}
	if _, err := os.Stat(filepath.Join(dir, "local_doh", localDoHRuntimeDirName)); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("enabled startup left runtime certificate directory: %v", err)
	}
}
