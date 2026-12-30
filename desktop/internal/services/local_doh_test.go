package services

import (
	"context"
	"crypto/tls"
	"crypto/x509"
	"encoding/json"
	"encoding/pem"
	"errors"
	"net"
	"os"
	"path/filepath"
	"reflect"
	"sort"
	"strings"
	"sync"
	"testing"
	"time"
)

type fakeChromePolicyRegistry struct {
	mu          sync.Mutex
	values      map[string]map[string]chromePolicyRegistryValue
	loadedHives map[string]bool
	failDelete  map[string]error
	failList    error
	listCalls   int
	deleteCalls []string
}

func newFakeChromePolicyRegistry() *fakeChromePolicyRegistry {
	return &fakeChromePolicyRegistry{
		values:      map[string]map[string]chromePolicyRegistryValue{},
		loadedHives: map[string]bool{},
		failDelete:  map[string]error{},
	}
}

func fakeChromeRegistryKey(root, path string) string {
	return strings.ToUpper(strings.TrimSpace(root)) + `\` + strings.ToLower(strings.TrimSpace(path))
}

func (f *fakeChromePolicyRegistry) setExisting(root, path, name, data string, isString bool) {
	f.mu.Lock()
	defer f.mu.Unlock()
	key := fakeChromeRegistryKey(root, path)
	if f.values[key] == nil {
		f.values[key] = map[string]chromePolicyRegistryValue{}
	}
	f.values[key][strings.ToLower(name)] = chromePolicyRegistryValue{Name: name, Data: data, IsString: isString}
}

func (f *fakeChromePolicyRegistry) setUserHive(sid string) {
	f.mu.Lock()
	defer f.mu.Unlock()
	f.loadedHives[strings.ToLower(strings.TrimSpace(sid))] = true
}

func fakeFailure(table map[string]error, name string) error {
	if err := table[name]; err != nil {
		return err
	}
	for key, err := range table {
		if strings.EqualFold(key, name) && err != nil {
			return err
		}
	}
	return nil
}

func (f *fakeChromePolicyRegistry) ListValues(root, path string) ([]chromePolicyRegistryValue, error) {
	f.mu.Lock()
	defer f.mu.Unlock()
	f.listCalls++
	if f.failList != nil {
		return nil, f.failList
	}
	values := f.values[fakeChromeRegistryKey(root, path)]
	names := make([]string, 0, len(values))
	for name := range values {
		names = append(names, name)
	}
	sort.Strings(names)
	result := make([]chromePolicyRegistryValue, 0, len(names))
	for _, name := range names {
		result = append(result, values[name])
	}
	return result, nil
}

func (f *fakeChromePolicyRegistry) DeleteValue(root, path, name string) error {
	f.mu.Lock()
	defer f.mu.Unlock()
	if err := fakeFailure(f.failDelete, name); err != nil {
		return err
	}
	if strings.EqualFold(root, chromePolicyRootHKLM) {
		return errors.New("fake registry refuses HKLM deletes")
	}
	f.deleteCalls = append(f.deleteCalls, strings.ToUpper(root)+`\`+path+`\`+name)
	delete(f.values[fakeChromeRegistryKey(root, path)], strings.ToLower(name))
	return nil
}

func (f *fakeChromePolicyRegistry) UserHiveExists(sid string) bool {
	f.mu.Lock()
	defer f.mu.Unlock()
	return f.loadedHives[strings.ToLower(strings.TrimSpace(sid))]
}

func (f *fakeChromePolicyRegistry) snapshot(root, path string) map[string]string {
	f.mu.Lock()
	defer f.mu.Unlock()
	result := map[string]string{}
	for _, value := range f.values[fakeChromeRegistryKey(root, path)] {
		result[value.Name] = value.Data
	}
	return result
}

func (f *fakeChromePolicyRegistry) callCounts() (lists, deletes int) {
	f.mu.Lock()
	defer f.mu.Unlock()
	return f.listCalls, len(f.deleteCalls)
}

func readChromePolicyOwnership(t *testing.T, baseDir string) chromePolicyOwnership {
	t.Helper()
	data, err := os.ReadFile(filepath.Join(baseDir, chromePolicyStateFile))
	if err != nil {
		t.Fatal(err)
	}
	var ownership chromePolicyOwnership
	if err := json.Unmarshal(data, &ownership); err != nil {
		t.Fatal(err)
	}
	return ownership
}

func checkChromePolicyStateAbsent(t *testing.T, baseDir string) {
	t.Helper()
	if _, err := os.Stat(filepath.Join(baseDir, chromePolicyStateFile)); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("ownership state should be absent: %v", err)
	}
}

const testChromePolicyUserSID = "S-1-5-21-1111-2222-3333-4001"

func withTestUserSID(manager *chromePolicyManager, sid string) *chromePolicyManager {
	manager.currentUserSID = func() (string, error) { return sid, nil }
	return manager
}

func newTestChromePolicyManager(baseDir string, registry chromePolicyRegistry) *chromePolicyManager {
	return withTestUserSID(newChromePolicyManager(baseDir, registry), testChromePolicyUserSID)
}

func ensureTestLocalDoHCertificate(t *testing.T, baseDir string) localDoHMaterial {
	t.Helper()
	manager := newLocalDoHCertManager(baseDir)
	manager.protect = func(data []byte, _ bool) ([]byte, error) {
		return append([]byte(nil), data...), nil
	}
	material, err := manager.Ensure()
	if err != nil {
		t.Fatal(err)
	}
	return material
}

// seedLegacyOwnedPolicy writes an ownership state plus matching values in
// HKCU so cleanup tests can verify only LinkPilot-owned legacy values are
// removed while pre-existing and unrelated policy values survive.
func seedLegacyOwnedPolicy(t *testing.T, baseDir string, registry *fakeChromePolicyRegistry) {
	t.Helper()
	owned := map[string]string{
		strings.ToLower(chromePolicyModeValue):      "secure",
		strings.ToLower(chromePolicyTemplatesValue): "https://127.0.0.1:20853/dns-query",
		strings.ToLower(chromePolicyCACertValue):    `[{"legacy":"ca"}]`,
	}
	registry.setExisting(chromePolicyRootHKCU, chromePolicyRegistryPath, chromePolicyModeValue, "secure", true)
	registry.setExisting(chromePolicyRootHKCU, chromePolicyRegistryPath, chromePolicyTemplatesValue, "https://127.0.0.1:20853/dns-query", true)
	registry.setExisting(chromePolicyRootHKCU, chromePolicyRegistryPath, chromePolicyCACertValue, `[{"legacy":"ca"}]`, true)
	manager := newTestChromePolicyManager(baseDir, registry)
	if err := manager.saveOwnership(owned, testChromePolicyUserSID); err != nil {
		t.Fatal(err)
	}
}

func TestLocalDoHCertificateChainAndRotation(t *testing.T) {
	baseDir := t.TempDir()
	manager := newLocalDoHCertManager(baseDir)
	manager.protect = func(data []byte, _ bool) ([]byte, error) {
		return append([]byte(nil), data...), nil
	}
	first, err := manager.Ensure()
	if err != nil {
		t.Fatal(err)
	}
	if !filepath.IsAbs(first.CertFile) || !filepath.IsAbs(first.KeyFile) {
		t.Fatalf("runtime material not absolute: %#v", first)
	}
	rootPath := filepath.Join(baseDir, "local_doh", localDoHRootCertFile)
	rootData, err := os.ReadFile(rootPath)
	if err != nil {
		t.Fatal(err)
	}
	if !reflect.DeepEqual(rootData, first.CADER) {
		t.Fatal("persisted root_ca.der does not match exported CA DER")
	}
	second, err := manager.Ensure()
	if err != nil {
		t.Fatal(err)
	}
	if second.CAFingerprint != first.CAFingerprint || second.LeafFingerprint != first.LeafFingerprint {
		t.Fatal("Ensure rotated a valid certificate chain")
	}
	if err := manager.CleanupRuntime(); err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(filepath.Join(baseDir, "local_doh", localDoHRuntimeDirName)); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("runtime dir remained: %v", err)
	}

	// Near-expiry leaf rotates while the root CA and public export stay usable.
	later := time.Now().Add(localDoHLeafValidity - localDoHLeafRotateEarly/2)
	manager.now = func() time.Time { return later }
	third, err := manager.Ensure()
	if err != nil {
		t.Fatal(err)
	}
	if third.CAFingerprint != first.CAFingerprint {
		t.Fatal("leaf rotation unexpectedly rotated the root CA")
	}
	if third.LeafFingerprint == first.LeafFingerprint {
		t.Fatal("near-expiry leaf was not rotated")
	}
	rootAfterLeaf, err := os.ReadFile(rootPath)
	if err != nil {
		t.Fatal(err)
	}
	if !reflect.DeepEqual(rootAfterLeaf, rootData) {
		t.Fatal("leaf rotation changed root_ca.der")
	}

	// Near-expiry root rotates and the exported DER changes accordingly.
	rootLater := time.Now().Add(localDoHRootValidity - localDoHRootRotateEarly/2)
	manager.now = func() time.Time { return rootLater }
	fourth, err := manager.Ensure()
	if err != nil {
		t.Fatal(err)
	}
	if fourth.CAFingerprint == first.CAFingerprint {
		t.Fatal("near-expiry root CA was not rotated")
	}
	rotatedRoot, err := os.ReadFile(rootPath)
	if err != nil {
		t.Fatal(err)
	}
	if !reflect.DeepEqual(rotatedRoot, fourth.CADER) {
		t.Fatal("rotated root_ca.der does not match exported CA DER")
	}
	ca, err := x509.ParseCertificate(rotatedRoot)
	if err != nil || !ca.IsCA {
		t.Fatalf("rotated root_ca.der is not a CA certificate: %v", err)
	}
	leafBlock, _ := pem.Decode([]byte(readFileString(t, filepath.Join(baseDir, "local_doh", localDoHLeafCertFile))))
	if leafBlock == nil {
		t.Fatal("leaf certificate is not PEM")
	}
}

func readFileString(t *testing.T, path string) string {
	t.Helper()
	data, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	return string(data)
}

func TestLocalDoHServiceLifecycleStatusAndNoPolicyWrites(t *testing.T) {
	baseDir := t.TempDir()
	registry := newFakeChromePolicyRegistry()
	// Pre-existing user policy values must remain untouched on enable, restart,
	// disable and cleanup.
	registry.setExisting(chromePolicyRootHKCU, chromePolicyRegistryPath, chromePolicyModeValue, "automatic", true)
	registry.setExisting(chromePolicyRootHKCU, chromePolicyRegistryPath, "HomepageLocation", "https://example.test", true)
	before := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath)

	service := newLocalDoHService(baseDir, registry)
	withTestUserSID(service.policy, testChromePolicyUserSID)
	service.healthCheck = func(context.Context, string, []byte) error { return nil }
	payload, material, err := service.prepareStart(LocalDoHDefaultPort)
	if err != nil {
		t.Fatal(err)
	}
	if payload["listen_host"] != "127.0.0.1" || payload["port"] != LocalDoHDefaultPort || payload["path"] != "/dns-query" {
		t.Fatalf("start payload = %#v", payload)
	}
	if err := service.activate(context.Background(), LocalDoHDefaultPort, localDoHURL(LocalDoHDefaultPort), material); err != nil {
		t.Fatal(err)
	}
	status := service.status(AppSettings{LocalDoHEnabled: true, LocalDoHPort: LocalDoHDefaultPort})
	wantCAPath := filepath.Join(baseDir, "local_doh", localDoHRootCertFile)
	if status == nil || !status.Enabled || !status.Running || status.Port != LocalDoHDefaultPort ||
		status.URL != localDoHURL(LocalDoHDefaultPort) || status.CACertPath != wantCAPath || status.Error != "" {
		t.Fatalf("running status = %+v", status)
	}
	if _, err := os.Stat(status.CACertPath); err != nil {
		t.Fatalf("exported CA path missing: %v", err)
	}
	if after := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); !reflect.DeepEqual(after, before) {
		t.Fatalf("enable/activate changed Chrome policy: before=%#v after=%#v", before, after)
	}
	if lists, deletes := registry.callCounts(); lists != 0 || deletes != 0 {
		t.Fatalf("enable/activate touched legacy registry: lists=%d deletes=%d", lists, deletes)
	}

	// State JSON contract: includes ca_cert_path, omits removed policy_applied.
	raw, err := json.Marshal(status)
	if err != nil {
		t.Fatal(err)
	}
	var object map[string]any
	if err := json.Unmarshal(raw, &object); err != nil {
		t.Fatal(err)
	}
	for _, key := range []string{"enabled", "running", "port", "url", "ca_cert_path"} {
		if _, ok := object[key]; !ok {
			t.Fatalf("status JSON missing %q: %s", key, raw)
		}
	}
	if _, ok := object["policy_applied"]; ok {
		t.Fatalf("status JSON still exposes policy_applied: %s", raw)
	}

	// Wrong endpoint and health failure remove generated certificates.
	if err := service.activate(context.Background(), LocalDoHDefaultPort, "https://127.0.0.1:1/dns-query", material); err == nil {
		t.Fatal("wrong endpoint unexpectedly activated")
	}
	if _, err := os.Stat(filepath.Join(baseDir, "local_doh")); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("wrong endpoint left certificate directory: %v", err)
	}
	_, material, err = service.prepareStart(LocalDoHDefaultPort)
	if err != nil {
		t.Fatal(err)
	}
	service.healthCheck = func(context.Context, string, []byte) error { return errors.New("handshake failed") }
	if err := service.activate(context.Background(), LocalDoHDefaultPort, localDoHURL(LocalDoHDefaultPort), material); err == nil {
		t.Fatal("failed health check unexpectedly activated")
	}
	if _, err := os.Stat(filepath.Join(baseDir, "local_doh")); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("health failure left certificate directory: %v", err)
	}
	status = service.status(AppSettings{LocalDoHEnabled: true, LocalDoHPort: LocalDoHDefaultPort})
	if status == nil || status.Running || status.CACertPath != wantCAPath || status.Error == "" {
		t.Fatalf("failed activation status = %+v", status)
	}
	if after := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); !reflect.DeepEqual(after, before) {
		t.Fatalf("failed activation changed Chrome policy: before=%#v after=%#v", before, after)
	}

	// Cleanup removes runtime material and leaves persistent certs for reuse;
	// disabled status with no error disappears.
	service.healthCheck = func(context.Context, string, []byte) error { return nil }
	_, material, err = service.prepareStart(LocalDoHDefaultPort)
	if err != nil {
		t.Fatal(err)
	}
	if err := service.activate(context.Background(), LocalDoHDefaultPort, localDoHURL(LocalDoHDefaultPort), material); err != nil {
		t.Fatal(err)
	}
	if err := service.cleanup(); err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(filepath.Join(baseDir, "local_doh", localDoHRootCertFile)); err != nil {
		t.Fatalf("cleanup removed persistent certificate chain: %v", err)
	}
	if _, err := os.Stat(filepath.Join(baseDir, "local_doh", localDoHRuntimeDirName)); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("cleanup left runtime dir: %v", err)
	}
	if status := service.status(AppSettings{LocalDoHEnabled: false}); status != nil {
		t.Fatalf("disabled clean status = %+v, want nil", status)
	}
	if after := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); !reflect.DeepEqual(after, before) {
		t.Fatalf("cleanup changed Chrome policy: before=%#v after=%#v", before, after)
	}
}

func TestChromePolicyCleanupOnlyDeletesLinkPilotOwnedMatchingValues(t *testing.T) {
	baseDir := t.TempDir()
	registry := newFakeChromePolicyRegistry()
	registry.setExisting(chromePolicyRootHKCU, chromePolicyRegistryPath, chromePolicyModeValue, "secure", true)
	// A legacy value modified by the user is no longer LinkPilot-owned.
	registry.setExisting(chromePolicyRootHKCU, chromePolicyRegistryPath, chromePolicyTemplatesValue, "https://user.example/dns-query", true)
	registry.setExisting(chromePolicyRootHKCU, chromePolicyRegistryPath, "HomepageLocation", "https://example.test", true)
	registry.setExisting(chromePolicyRootHKCU, chromePolicyRegistryPath, "DnsOverHttpsUpgrade", "", false)
	manager := newTestChromePolicyManager(baseDir, registry)
	if err := manager.saveOwnership(map[string]string{
		strings.ToLower(chromePolicyModeValue):      "secure",
		strings.ToLower(chromePolicyTemplatesValue): "https://127.0.0.1:20853/dns-query",
		strings.ToLower(chromePolicyCACertValue):    `[{"legacy":"ca"}]`,
	}, testChromePolicyUserSID); err != nil {
		t.Fatal(err)
	}
	if err := manager.Cleanup(); err != nil {
		t.Fatal(err)
	}
	snapshot := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath)
	if _, ok := snapshot[chromePolicyModeValue]; ok {
		t.Fatalf("owned matching mode value was not removed: %#v", snapshot)
	}
	if snapshot[chromePolicyTemplatesValue] != "https://user.example/dns-query" {
		t.Fatalf("user-modified templates value was removed or changed: %#v", snapshot)
	}
	if snapshot["HomepageLocation"] != "https://example.test" {
		t.Fatalf("unrelated policy value changed: %#v", snapshot)
	}
	if value, ok := snapshot["DnsOverHttpsUpgrade"]; !ok || value != "" {
		t.Fatalf("non-string/other related value changed: %#v", snapshot)
	}
	if _, deletes := registry.callCounts(); deletes != 1 {
		t.Fatalf("delete calls = %d, want only the owned matching value", deletes)
	}
	checkChromePolicyStateAbsent(t, baseDir)

	// No ownership record means no registry I/O at all.
	cleanRegistry := newFakeChromePolicyRegistry()
	cleanRegistry.setExisting(chromePolicyRootHKCU, chromePolicyRegistryPath, chromePolicyModeValue, "secure", true)
	cleanManager := newTestChromePolicyManager(t.TempDir(), cleanRegistry)
	if err := cleanManager.Cleanup(); err != nil {
		t.Fatal(err)
	}
	if lists, deletes := cleanRegistry.callCounts(); lists != 0 || deletes != 0 {
		t.Fatalf("cleanup without ownership touched registry: lists=%d deletes=%d", lists, deletes)
	}
	if snapshot := cleanRegistry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); snapshot[chromePolicyModeValue] != "secure" {
		t.Fatalf("cleanup without ownership changed registry: %#v", snapshot)
	}
}

func TestChromePolicyCleanupOwnerHiveAndPreservesUnrelated(t *testing.T) {
	baseDir := t.TempDir()
	userSID := testChromePolicyUserSID
	adminSID := "S-1-5-21-9999-8888-7777-6001"
	ownerPath := userSID + `\` + chromePolicyRegistryPath
	registry := newFakeChromePolicyRegistry()
	registry.setUserHive(userSID)
	registry.setExisting(chromePolicyRootHKU, ownerPath, chromePolicyModeValue, "secure", true)
	registry.setExisting(chromePolicyRootHKU, ownerPath, "HomepageLocation", "https://owner.example", true)
	manager := withTestUserSID(newChromePolicyManager(baseDir, registry), userSID)
	if err := manager.saveOwnership(map[string]string{
		strings.ToLower(chromePolicyModeValue): "secure",
	}, userSID); err != nil {
		t.Fatal(err)
	}
	uninstaller := withTestUserSID(newChromePolicyManager(baseDir, registry), adminSID)
	uninstaller.cleanupOwnerSID = userSID
	uninstaller.cleanupForceHKU = true
	if err := uninstaller.Cleanup(); err != nil {
		t.Fatal(err)
	}
	if snapshot := registry.snapshot(chromePolicyRootHKU, ownerPath); len(snapshot) != 1 || snapshot["HomepageLocation"] != "https://owner.example" {
		t.Fatalf("owner hive after cleanup = %#v", snapshot)
	}
	if snapshot := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); len(snapshot) != 0 {
		t.Fatalf("cleanup touched admin HKCU unexpectedly: %#v", snapshot)
	}
	checkChromePolicyStateAbsent(t, baseDir)

	// Unloaded owner hive fails safely and keeps ownership state for retry.
	unavailableDir := t.TempDir()
	unavailableRegistry := newFakeChromePolicyRegistry()
	unavailableManager := withTestUserSID(newChromePolicyManager(unavailableDir, unavailableRegistry), userSID)
	if err := unavailableManager.saveOwnership(map[string]string{
		strings.ToLower(chromePolicyModeValue): "secure",
	}, userSID); err != nil {
		t.Fatal(err)
	}
	uninstaller = withTestUserSID(newChromePolicyManager(unavailableDir, unavailableRegistry), adminSID)
	uninstaller.cleanupOwnerSID = userSID
	uninstaller.cleanupForceHKU = true
	err := uninstaller.Cleanup()
	var hiveErr *chromePolicyOwnerHiveUnavailableError
	if !errors.As(err, &hiveErr) {
		t.Fatalf("unloaded owner hive error = %v", err)
	}
	if ownership := readChromePolicyOwnership(t, unavailableDir); ownership.Values[strings.ToLower(chromePolicyModeValue)] != "secure" {
		t.Fatalf("failed cleanup did not retain ownership: %#v", ownership)
	}
}

func TestLocalDoHStartupRecoveryCleansOnlyLegacyPolicyAndNeverBlocksCerts(t *testing.T) {
	dir := t.TempDir()
	registry := newFakeChromePolicyRegistry()
	seedLegacyOwnedPolicy(t, dir, registry)
	registry.setExisting(chromePolicyRootHKCU, chromePolicyRegistryPath, "HomepageLocation", "https://example.test", true)
	ensureTestLocalDoHCertificate(t, dir)
	if err := os.MkdirAll(filepath.Join(dir, "local_doh", localDoHRuntimeDirName), 0o700); err != nil {
		t.Fatal(err)
	}

	disabled := newLocalDoHService(dir, registry)
	withTestUserSID(disabled.policy, testChromePolicyUserSID)
	if err := disabled.recoverStartup(false); err != nil {
		t.Fatal(err)
	}
	snapshot := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath)
	if len(snapshot) != 1 || snapshot["HomepageLocation"] != "https://example.test" {
		t.Fatalf("disabled startup cleanup result = %#v", snapshot)
	}
	if _, err := os.Stat(filepath.Join(dir, "local_doh")); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("disabled startup left certificate directory: %v", err)
	}
	checkChromePolicyStateAbsent(t, dir)

	// Policy cleanup failure must not block certificate/runtime cleanup.
	failDir := t.TempDir()
	failRegistry := newFakeChromePolicyRegistry()
	seedLegacyOwnedPolicy(t, failDir, failRegistry)
	failRegistry.failDelete[chromePolicyModeValue] = errors.New("Access is denied.")
	ensureTestLocalDoHCertificate(t, failDir)
	failed := newLocalDoHService(failDir, failRegistry)
	withTestUserSID(failed.policy, testChromePolicyUserSID)
	if err := failed.recoverStartup(false); err == nil {
		t.Fatal("policy cleanup failure was not reported")
	}
	if _, err := os.Stat(filepath.Join(failDir, "local_doh")); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("policy cleanup failure blocked certificate cleanup: %v", err)
	}
	if _, err := os.Stat(filepath.Join(failDir, chromePolicyStateFile)); err != nil {
		t.Fatalf("policy cleanup failure removed ownership state: %v", err)
	}
	if snapshot := failRegistry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); snapshot[chromePolicyModeValue] != "secure" {
		t.Fatalf("failed legacy value unexpectedly removed: %#v", snapshot)
	}

	// Enabled startup retains persistent certificates and cleans stale runtime.
	enabledDir := t.TempDir()
	enabledRegistry := newFakeChromePolicyRegistry()
	seedLegacyOwnedPolicy(t, enabledDir, enabledRegistry)
	ensureTestLocalDoHCertificate(t, enabledDir)
	if err := os.MkdirAll(filepath.Join(enabledDir, "local_doh", localDoHRuntimeDirName), 0o700); err != nil {
		t.Fatal(err)
	}
	enabled := newLocalDoHService(enabledDir, enabledRegistry)
	withTestUserSID(enabled.policy, testChromePolicyUserSID)
	if err := enabled.recoverStartup(true); err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(filepath.Join(enabledDir, "local_doh", localDoHRootCertFile)); err != nil {
		t.Fatalf("enabled startup removed persistent certificate chain: %v", err)
	}
	if _, err := os.Stat(filepath.Join(enabledDir, "local_doh", localDoHRuntimeDirName)); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("enabled startup left runtime directory: %v", err)
	}
	if snapshot := enabledRegistry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); len(snapshot) != 0 {
		t.Fatalf("enabled startup left legacy values: %#v", snapshot)
	}
	checkChromePolicyStateAbsent(t, enabledDir)
}

func TestCleanupLocalDoHInstallationLegacyPolicyAndCertificates(t *testing.T) {
	dir := t.TempDir()
	userSID := testChromePolicyUserSID
	adminSID := "S-1-5-21-9999-8888-7777-6001"
	ownerPath := userSID + `\` + chromePolicyRegistryPath
	registry := newFakeChromePolicyRegistry()
	registry.setUserHive(userSID)
	registry.setExisting(chromePolicyRootHKU, ownerPath, chromePolicyModeValue, "secure", true)
	registry.setExisting(chromePolicyRootHKU, ownerPath, chromePolicyTemplatesValue, "https://127.0.0.1:20853/dns-query", true)
	registry.setExisting(chromePolicyRootHKU, ownerPath, "HomepageLocation", "https://owner.example", true)
	manager := withTestUserSID(newChromePolicyManager(dir, registry), adminSID)
	if err := manager.saveOwnership(map[string]string{
		strings.ToLower(chromePolicyModeValue):      "secure",
		strings.ToLower(chromePolicyTemplatesValue): "https://127.0.0.1:20853/dns-query",
	}, userSID); err != nil {
		t.Fatal(err)
	}
	ensureTestLocalDoHCertificate(t, dir)

	makeDeps := func(reg chromePolicyRegistry) localDoHCleanupDeps {
		return localDoHCleanupDeps{
			registry:       reg,
			currentUserSID: func() (string, error) { return adminSID, nil },
			interactiveUserSID: func() (string, bool) {
				return adminSID, true
			},
			userProfileDir: func(string) (string, error) { return dir, nil },
			settingsDir:    func() string { return dir },
			prepareCertDir: func(string, string) error { return nil },
			removeCertDir:  os.RemoveAll,
			warnf:          func(string, ...any) {},
		}
	}
	if err := cleanupLocalDoHInstallation(LocalDoHCleanupOptions{DataDir: dir, OwnerSID: userSID}, makeDeps(registry)); err != nil {
		t.Fatal(err)
	}
	snapshot := registry.snapshot(chromePolicyRootHKU, ownerPath)
	if len(snapshot) != 1 || snapshot["HomepageLocation"] != "https://owner.example" {
		t.Fatalf("uninstall owner hive result = %#v", snapshot)
	}
	if _, err := os.Stat(filepath.Join(dir, "local_doh")); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("uninstall left certificate dir: %v", err)
	}
	checkChromePolicyStateAbsent(t, dir)

	// Failure to clean legacy policy retains certs and ownership state.
	failDir := t.TempDir()
	failRegistry := newFakeChromePolicyRegistry()
	failRegistry.setUserHive(userSID)
	failRegistry.setExisting(chromePolicyRootHKU, ownerPath, chromePolicyModeValue, "secure", true)
	failRegistry.failDelete[chromePolicyModeValue] = errors.New("Access is denied.")
	failManager := withTestUserSID(newChromePolicyManager(failDir, failRegistry), userSID)
	if err := failManager.saveOwnership(map[string]string{
		strings.ToLower(chromePolicyModeValue): "secure",
	}, userSID); err != nil {
		t.Fatal(err)
	}
	ensureTestLocalDoHCertificate(t, failDir)
	if err := cleanupLocalDoHInstallation(LocalDoHCleanupOptions{DataDir: failDir, OwnerSID: userSID}, makeDeps(failRegistry)); err == nil {
		t.Fatal("uninstall with failing legacy cleanup unexpectedly succeeded")
	}
	if _, err := os.Stat(filepath.Join(failDir, "local_doh", localDoHRootCertFile)); err != nil {
		t.Fatalf("failed uninstall removed certificates: %v", err)
	}
	if _, err := os.Stat(filepath.Join(failDir, chromePolicyStateFile)); err != nil {
		t.Fatalf("failed uninstall removed ownership state: %v", err)
	}
}

func TestLocalDoHHealthCheckVerifiesLoopbackTLS(t *testing.T) {
	baseDir := t.TempDir()
	material := ensureTestLocalDoHCertificate(t, baseDir)
	// Start a TLS listener using the generated runtime material and verify both
	// the matching root CA and a different root CA outcome.
	cert, err := tls.LoadX509KeyPair(material.CertFile, material.KeyFile)
	if err != nil {
		t.Fatal(err)
	}
	listener, err := tls.Listen("tcp4", "127.0.0.1:0", &tls.Config{Certificates: []tls.Certificate{cert}})
	if err != nil {
		t.Fatal(err)
	}
	defer listener.Close()
	go func() {
		for {
			conn, err := listener.Accept()
			if err != nil {
				return
			}
			go func(c net.Conn) {
				defer c.Close()
				if tlsConn, ok := c.(*tls.Conn); ok {
					_ = tlsConn.Handshake()
				}
			}(conn)
		}
	}()
	endpoint := "https://" + listener.Addr().String() + "/dns-query"
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	if err := verifyLocalDoHHealth(ctx, endpoint, material.CADER); err != nil {
		t.Fatalf("health check with matching CA failed: %v", err)
	}
	other := ensureTestLocalDoHCertificate(t, t.TempDir())
	if err := verifyLocalDoHHealth(ctx, endpoint, other.CADER); err == nil {
		t.Fatal("health check accepted a different root CA")
	}
}
