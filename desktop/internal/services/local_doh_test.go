package services

import (
	"context"
	"crypto/tls"
	"crypto/x509"
	"encoding/base64"
	"encoding/json"
	"encoding/pem"
	"errors"
	"io"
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
	mu         sync.Mutex
	values     map[string]map[string]chromePolicyRegistryValue
	failSet    map[string]error
	failDelete map[string]error
	failList   error
}

func newFakeChromePolicyRegistry() *fakeChromePolicyRegistry {
	return &fakeChromePolicyRegistry{
		values:     map[string]map[string]chromePolicyRegistryValue{},
		failSet:    map[string]error{},
		failDelete: map[string]error{},
	}
}

func (f *fakeChromePolicyRegistry) setExisting(path, name, data string, isString bool) {
	f.mu.Lock()
	defer f.mu.Unlock()
	if f.values[path] == nil {
		f.values[path] = map[string]chromePolicyRegistryValue{}
	}
	f.values[path][name] = chromePolicyRegistryValue{Name: name, Data: data, IsString: isString}
}

func (f *fakeChromePolicyRegistry) ListValues(path string) ([]chromePolicyRegistryValue, error) {
	f.mu.Lock()
	defer f.mu.Unlock()
	if f.failList != nil {
		return nil, f.failList
	}
	names := make([]string, 0, len(f.values[path]))
	for name := range f.values[path] {
		names = append(names, name)
	}
	sort.Strings(names)
	result := make([]chromePolicyRegistryValue, 0, len(names))
	for _, name := range names {
		result = append(result, f.values[path][name])
	}
	return result, nil
}

func (f *fakeChromePolicyRegistry) SetString(path, name, value string) error {
	f.mu.Lock()
	defer f.mu.Unlock()
	if err := f.failSet[name]; err != nil {
		return err
	}
	if f.values[path] == nil {
		f.values[path] = map[string]chromePolicyRegistryValue{}
	}
	f.values[path][name] = chromePolicyRegistryValue{Name: name, Data: value, IsString: true}
	return nil
}

func (f *fakeChromePolicyRegistry) DeleteValue(path, name string) error {
	f.mu.Lock()
	defer f.mu.Unlock()
	if err := f.failDelete[name]; err != nil {
		return err
	}
	delete(f.values[path], name)
	return nil
}

func (f *fakeChromePolicyRegistry) snapshot(path string) map[string]string {
	f.mu.Lock()
	defer f.mu.Unlock()
	result := map[string]string{}
	for name, value := range f.values[path] {
		result[name] = value.Data
	}
	return result
}

func ensureTestLocalDoHCertificate(t *testing.T, baseDir string) localDoHMaterial {
	t.Helper()
	manager := newLocalDoHCertManager(baseDir)
	material, err := manager.Ensure()
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = manager.RemoveAll() })
	return material
}

func TestGenerateChromePolicyValuesShape(t *testing.T) {
	baseDir := t.TempDir()
	material := ensureTestLocalDoHCertificate(t, baseDir)
	values, err := generateChromePolicyValues(material.CADER, 20853)
	if err != nil {
		t.Fatal(err)
	}
	if values[chromePolicyModeValue] != "secure" {
		t.Fatalf("mode = %q", values[chromePolicyModeValue])
	}
	if values[chromePolicyTemplatesValue] != "https://127.0.0.1:20853/dns-query" {
		t.Fatalf("templates = %q", values[chromePolicyTemplatesValue])
	}
	var decoded []struct {
		Certificate string `json:"certificate"`
		Constraints struct {
			PermittedCIDRs    []string `json:"permitted_cidrs"`
			PermittedDNSNames []string `json:"permitted_dns_names"`
		} `json:"constraints"`
	}
	if err := json.Unmarshal([]byte(values[chromePolicyCACertValue]), &decoded); err != nil {
		t.Fatal(err)
	}
	if len(decoded) != 1 {
		t.Fatalf("CA entries = %d", len(decoded))
	}
	certDER, err := base64.StdEncoding.DecodeString(decoded[0].Certificate)
	if err != nil {
		t.Fatal(err)
	}
	if string(certDER) != string(material.CADER) {
		t.Fatal("policy certificate is not the base64 of the generated CA DER")
	}
	if !reflect.DeepEqual(decoded[0].Constraints.PermittedCIDRs, []string{"127.0.0.1/32"}) ||
		!reflect.DeepEqual(decoded[0].Constraints.PermittedDNSNames, []string{"localhost"}) {
		t.Fatalf("constraints = %+v", decoded[0].Constraints)
	}
}

func TestChromePolicyApplyConflictPreservesUnrelatedAndSelectiveCleanup(t *testing.T) {
	baseDir := t.TempDir()
	material := ensureTestLocalDoHCertificate(t, baseDir)
	registry := newFakeChromePolicyRegistry()
	registry.setExisting(chromePolicyRegistryPath, "HomepageLocation", "https://example.test", true)
	registry.setExisting(chromePolicyRegistryPath, chromePolicyTemplatesValue, "https://dns.example/dns-query", true)
	registry.setExisting(chromePolicyRegistryPath, "DnsOverHttpsSalt", "abc", true)
	manager := newChromePolicyManager(baseDir, registry)
	err := manager.Apply(material.CADER, 20853)
	var conflict *chromePolicyConflictError
	if !errors.As(err, &conflict) {
		t.Fatalf("Apply error = %v, want conflict", err)
	}
	if conflict.Name == "" || !strings.Contains(err.Error(), conflict.Name) {
		t.Fatalf("conflict message lacks value name %q: %v", conflict.Name, err)
	}
	snapshot := registry.snapshot(chromePolicyRegistryPath)
	if len(snapshot) != 3 || snapshot["HomepageLocation"] != "https://example.test" ||
		snapshot[chromePolicyTemplatesValue] != "https://dns.example/dns-query" ||
		snapshot["DnsOverHttpsSalt"] != "abc" {
		t.Fatalf("conflict changed registry: %#v", snapshot)
	}
	if _, err := os.Stat(filepath.Join(baseDir, chromePolicyStateFile)); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("conflict wrote ownership state: %v", err)
	}

	cleanRegistry := newFakeChromePolicyRegistry()
	cleanRegistry.setExisting(chromePolicyRegistryPath, "HomepageLocation", "https://example.test", true)
	cleanManager := newChromePolicyManager(baseDir, cleanRegistry)
	if err := cleanManager.Apply(material.CADER, 20853); err != nil {
		t.Fatal(err)
	}
	snapshot = cleanRegistry.snapshot(chromePolicyRegistryPath)
	if len(snapshot) != 4 || snapshot["HomepageLocation"] != "https://example.test" ||
		snapshot[chromePolicyTemplatesValue] != "https://127.0.0.1:20853/dns-query" {
		t.Fatalf("applied registry = %#v", snapshot)
	}
	cleanRegistry.setExisting(chromePolicyRegistryPath, "CACertificates", "unrelated", true)
	// Simulate an external edit to one LinkPilot value; cleanup must not delete
	// values that no longer match the recorded ownership.
	cleanRegistry.setExisting(chromePolicyRegistryPath, chromePolicyModeValue, "off", true)
	if err := cleanManager.Cleanup(); err != nil {
		t.Fatal(err)
	}
	snapshot = cleanRegistry.snapshot(chromePolicyRegistryPath)
	if len(snapshot) != 3 {
		t.Fatalf("cleanup snapshot = %#v", snapshot)
	}
	if snapshot["HomepageLocation"] != "https://example.test" ||
		snapshot["CACertificates"] != "unrelated" || snapshot[chromePolicyModeValue] != "off" {
		t.Fatalf("cleanup damaged unrelated or externally edited values: %#v", snapshot)
	}
	if _, ok := snapshot[chromePolicyTemplatesValue]; ok {
		t.Fatalf("cleanup did not remove owned template: %#v", snapshot)
	}
	if _, ok := snapshot[chromePolicyCACertValue]; ok {
		t.Fatalf("cleanup did not remove owned CA: %#v", snapshot)
	}
	if _, err := os.Stat(filepath.Join(baseDir, chromePolicyStateFile)); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("ownership state remained after cleanup: %v", err)
	}
}

func TestChromePolicyApplyRollsBackOnWriteFailure(t *testing.T) {
	baseDir := t.TempDir()
	material := ensureTestLocalDoHCertificate(t, baseDir)
	registry := newFakeChromePolicyRegistry()
	registry.failSet[chromePolicyCACertValue] = errors.New("write denied")
	manager := newChromePolicyManager(baseDir, registry)
	if err := manager.Apply(material.CADER, 20853); err == nil {
		t.Fatal("partial write failure was ignored")
	}
	if snapshot := registry.snapshot(chromePolicyRegistryPath); len(snapshot) != 0 {
		t.Fatalf("partial writes were not rolled back: %#v", snapshot)
	}
	if _, err := os.Stat(filepath.Join(baseDir, chromePolicyStateFile)); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("ownership state written after failure: %v", err)
	}
}

func TestLocalDoHCertificateChainAndRotation(t *testing.T) {
	baseDir := t.TempDir()
	manager := newLocalDoHCertManager(baseDir)
	fixed := time.Date(2026, 1, 2, 3, 4, 5, 0, time.UTC)
	manager.now = func() time.Time { return fixed }
	material, err := manager.Ensure()
	if err != nil {
		t.Fatal(err)
	}
	ca, err := x509.ParseCertificate(material.CADER)
	if err != nil {
		t.Fatal(err)
	}
	if !ca.IsCA || ca.KeyUsage&x509.KeyUsageCertSign == 0 || !ca.BasicConstraintsValid {
		t.Fatalf("root CA constraints invalid: %+v", ca)
	}
	readLeaf := func(path string) *x509.Certificate {
		t.Helper()
		data, err := os.ReadFile(path)
		if err != nil {
			t.Fatal(err)
		}
		block, _ := pem.Decode(data)
		if block == nil || block.Type != "CERTIFICATE" {
			t.Fatalf("invalid leaf PEM in %s", path)
		}
		leaf, err := x509.ParseCertificate(block.Bytes)
		if err != nil {
			t.Fatal(err)
		}
		return leaf
	}
	leaf := readLeaf(material.CertFile)
	if err := leaf.CheckSignatureFrom(ca); err != nil {
		t.Fatalf("leaf not signed by root: %v", err)
	}
	if len(leaf.IPAddresses) != 1 || !leaf.IPAddresses[0].Equal(net.ParseIP("127.0.0.1")) ||
		!reflect.DeepEqual(leaf.DNSNames, []string{"localhost"}) {
		t.Fatalf("leaf SANs = ips=%v dns=%v", leaf.IPAddresses, leaf.DNSNames)
	}
	if leaf.KeyUsage&x509.KeyUsageDigitalSignature == 0 || len(leaf.ExtKeyUsage) != 1 ||
		leaf.ExtKeyUsage[0] != x509.ExtKeyUsageServerAuth {
		t.Fatalf("leaf usage = %v eku=%v", leaf.KeyUsage, leaf.ExtKeyUsage)
	}
	roots := x509.NewCertPool()
	roots.AddCert(ca)
	if _, err := leaf.Verify(x509.VerifyOptions{
		Roots: roots, DNSName: "localhost", CurrentTime: fixed,
		KeyUsages: []x509.ExtKeyUsage{x509.ExtKeyUsageServerAuth},
	}); err != nil {
		t.Fatalf("leaf failed verification: %v", err)
	}
	if _, err := leaf.Verify(x509.VerifyOptions{
		Roots: roots, DNSName: "127.0.0.1", CurrentTime: fixed,
		KeyUsages: []x509.ExtKeyUsage{x509.ExtKeyUsageServerAuth},
	}); err != nil {
		t.Fatalf("leaf failed IP verification: %v", err)
	}
	// Persistent private keys are DPAPI-protected, not plaintext PEM/PKCS8.
	for _, name := range []string{localDoHRootKeyFile, localDoHLeafKeyFile} {
		data, err := os.ReadFile(filepath.Join(baseDir, "local_doh", name))
		if err != nil {
			t.Fatal(err)
		}
		if strings.Contains(string(data), "PRIVATE KEY") {
			t.Fatalf("%s contains plaintext PEM", name)
		}
		plain, err := protectLocalDoHSecret(data, false)
		if err != nil {
			t.Fatalf("decrypt %s: %v", name, err)
		}
		if _, err := x509.ParsePKCS8PrivateKey(plain); err != nil {
			t.Fatalf("decrypted %s is not PKCS8: %v", name, err)
		}
	}
	// Runtime key material is readable and then removed by CleanupRuntime.
	if _, err := os.Stat(material.KeyFile); err != nil {
		t.Fatal(err)
	}
	if err := manager.CleanupRuntime(); err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(filepath.Dir(material.KeyFile)); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("runtime directory remained: %v", err)
	}

	// Near leaf expiry only the leaf is rotated; the root CA stays trusted.
	oldLeafSerial := leaf.SerialNumber.String()
	manager.now = func() time.Time { return fixed.Add(80 * 24 * time.Hour) }
	rotatedLeafMaterial, err := manager.Ensure()
	if err != nil {
		t.Fatal(err)
	}
	if string(rotatedLeafMaterial.CADER) != string(material.CADER) {
		t.Fatal("leaf rotation unexpectedly replaced the root CA")
	}
	rotatedLeaf := readLeaf(rotatedLeafMaterial.CertFile)
	if rotatedLeaf.SerialNumber.String() == oldLeafSerial {
		t.Fatal("expiring leaf certificate was not rotated")
	}
	if err := rotatedLeaf.CheckSignatureFrom(ca); err != nil {
		t.Fatal(err)
	}
	if err := manager.CleanupRuntime(); err != nil {
		t.Fatal(err)
	}

	// Near root expiry both root and leaf rotate; the new leaf chains to the
	// new root and the old root no longer verifies it.
	manager.now = func() time.Time { return fixed.Add(1800 * 24 * time.Hour) }
	rotatedRootMaterial, err := manager.Ensure()
	if err != nil {
		t.Fatal(err)
	}
	if string(rotatedRootMaterial.CADER) == string(material.CADER) {
		t.Fatal("expiring root CA was not rotated")
	}
	newRoot, err := x509.ParseCertificate(rotatedRootMaterial.CADER)
	if err != nil {
		t.Fatal(err)
	}
	newLeaf := readLeaf(rotatedRootMaterial.CertFile)
	if err := newLeaf.CheckSignatureFrom(newRoot); err != nil {
		t.Fatalf("new leaf does not chain to new root: %v", err)
	}
	if err := newLeaf.CheckSignatureFrom(ca); err == nil {
		t.Fatal("new leaf still chains to old root")
	}
}

func TestLocalDoHServiceLifecycleAndStaleRecovery(t *testing.T) {
	baseDir := t.TempDir()
	registry := newFakeChromePolicyRegistry()
	registry.setExisting(chromePolicyRegistryPath, "HomepageLocation", "https://example.test", true)
	service := newLocalDoHService(baseDir, registry)
	var healthCalls int
	var healthErr error
	service.healthCheck = func(_ context.Context, endpoint string, caDER []byte) error {
		healthCalls++
		if endpoint != localDoHURL(LocalDoHDefaultPort) {
			t.Fatalf("health endpoint = %q", endpoint)
		}
		if len(caDER) == 0 {
			t.Fatal("health check received empty CA")
		}
		return healthErr
	}
	settings := DefaultSettings()
	settings.LocalDoHEnabled = true
	if status := service.status(settings); status == nil || !status.Enabled || status.Running || status.PolicyApplied {
		t.Fatalf("status before start = %+v, want enabled but not running", status)
	}
	payload, material, err := service.prepareStart(LocalDoHDefaultPort)
	if err != nil {
		t.Fatal(err)
	}
	if payload["listen_host"] != "127.0.0.1" || payload["port"] != LocalDoHDefaultPort ||
		payload["path"] != "/dns-query" || payload["cert_file"] != material.CertFile ||
		payload["key_file"] != material.KeyFile {
		t.Fatalf("start payload = %#v", payload)
	}
	if _, err := os.Stat(material.KeyFile); err != nil {
		t.Fatalf("runtime key was not materialized: %v", err)
	}
	// Wrong endpoint must fail activation, clean runtime material and not write policy.
	if err := service.activate(context.Background(), LocalDoHDefaultPort, "https://127.0.0.1:1/dns-query", material); err == nil {
		t.Fatal("endpoint mismatch was accepted")
	}
	if _, err := os.Stat(material.KeyFile); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("runtime key remained after failed activation: %v", err)
	}
	if snapshot := registry.snapshot(chromePolicyRegistryPath); len(snapshot) != 1 {
		t.Fatalf("policy written after failed activation: %#v", snapshot)
	}
	// Health failure must also prevent policy application.
	payload, material, err = service.prepareStart(LocalDoHDefaultPort)
	if err != nil {
		t.Fatal(err)
	}
	healthErr = errors.New("handshake failed")
	if err := service.activate(context.Background(), LocalDoHDefaultPort, localDoHURL(LocalDoHDefaultPort), material); err == nil {
		t.Fatal("failed health check was accepted")
	}
	if snapshot := registry.snapshot(chromePolicyRegistryPath); len(snapshot) != 1 {
		t.Fatalf("policy written after failed health: %#v", snapshot)
	}
	healthErr = nil
	payload, material, err = service.prepareStart(LocalDoHDefaultPort)
	if err != nil {
		t.Fatal(err)
	}
	if err := service.activate(context.Background(), LocalDoHDefaultPort, localDoHURL(LocalDoHDefaultPort), material); err != nil {
		t.Fatal(err)
	}
	if !service.isRunning() {
		t.Fatal("service is not running after successful activation")
	}
	if healthCalls == 0 {
		t.Fatal("health check was not invoked")
	}
	status := service.status(settings)
	if status == nil || !status.Enabled || !status.Running || !status.PolicyApplied ||
		status.Port != LocalDoHDefaultPort || status.URL != localDoHURL(LocalDoHDefaultPort) || status.Error != "" {
		t.Fatalf("running status = %+v", status)
	}
	snapshot := registry.snapshot(chromePolicyRegistryPath)
	if len(snapshot) != 4 || snapshot["HomepageLocation"] != "https://example.test" {
		t.Fatalf("policy registry after activation = %#v", snapshot)
	}

	// A fresh service instance simulates startup after an unclean exit; it
	// removes owned policy values while preserving unrelated policies.
	restarted := newLocalDoHService(baseDir, registry)
	if err := restarted.recoverStalePolicy(); err != nil {
		t.Fatal(err)
	}
	if snapshot := registry.snapshot(chromePolicyRegistryPath); len(snapshot) != 1 ||
		snapshot["HomepageLocation"] != "https://example.test" {
		t.Fatalf("stale policy cleanup = %#v", snapshot)
	}
	disabled := settings
	disabled.LocalDoHEnabled = false
	if status := restarted.status(disabled); status != nil {
		t.Fatalf("disabled clean status = %+v, want nil", status)
	}
}

func TestLocalDoHHealthCheckVerifiesLoopbackTLS(t *testing.T) {
	baseDir := t.TempDir()
	material := ensureTestLocalDoHCertificate(t, baseDir)
	certPEM, err := os.ReadFile(material.CertFile)
	if err != nil {
		t.Fatal(err)
	}
	keyPEM, err := os.ReadFile(material.KeyFile)
	if err != nil {
		t.Fatal(err)
	}
	certificate, err := tls.X509KeyPair(certPEM, keyPEM)
	if err != nil {
		t.Fatal(err)
	}
	listener, err := tls.Listen("tcp4", "127.0.0.1:0", &tls.Config{
		Certificates: []tls.Certificate{certificate},
		MinVersion:   tls.VersionTLS12,
	})
	if err != nil {
		t.Fatal(err)
	}
	defer listener.Close()
	accepted := make(chan struct{})
	go func() {
		conn, err := listener.Accept()
		if err != nil {
			return
		}
		_, _ = io.Copy(io.Discard, conn)
		_ = conn.Close()
		close(accepted)
	}()
	port := listener.Addr().(*net.TCPAddr).Port
	endpoint := localDoHURL(port)
	ctx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
	defer cancel()
	if err := verifyLocalDoHHealth(ctx, endpoint, material.CADER); err != nil {
		t.Fatalf("healthy endpoint rejected: %v", err)
	}
	other := ensureTestLocalDoHCertificate(t, t.TempDir())
	if err := verifyLocalDoHHealth(ctx, endpoint, other.CADER); err == nil {
		t.Fatal("endpoint accepted with unrelated root CA")
	}
}

func TestLocalDoHSettingsDefaultsValidationAndRoundTrip(t *testing.T) {
	dir := t.TempDir()
	t.Setenv("LINKPILOT_DATA_DIR", dir)
	defaults := DefaultSettings()
	if defaults.LocalDoHEnabled || defaults.LocalDoHPort != LocalDoHDefaultPort {
		t.Fatalf("local DoH defaults = enabled=%t port=%d", defaults.LocalDoHEnabled, defaults.LocalDoHPort)
	}
	legacyPath := filepath.Join(dir, "settings.json")
	if err := os.WriteFile(legacyPath, []byte(`{"mode":"proxy","language":"zh","socks_port":10800,"http_port":10801,"dns_server":"223.5.5.5","dns_policy":"auto"}`), 0o600); err != nil {
		t.Fatal(err)
	}
	service := NewSettingsService()
	legacy := service.Get()
	if legacy.LocalDoHEnabled || legacy.LocalDoHPort != LocalDoHDefaultPort {
		t.Fatalf("legacy loaded local DoH = enabled=%t port=%d", legacy.LocalDoHEnabled, legacy.LocalDoHPort)
	}
	if _, err := service.UpdateFields(AppSettings{LocalDoHEnabled: true, LocalDoHPort: 22000}, []string{"local_doh_enabled", "local_doh_port"}); err != nil {
		t.Fatal(err)
	}
	reloaded := NewSettingsService().Get()
	if !reloaded.LocalDoHEnabled || reloaded.LocalDoHPort != 22000 {
		t.Fatalf("local DoH settings did not round-trip: %+v", reloaded)
	}
	data, err := os.ReadFile(legacyPath)
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(data), `"local_doh_enabled": true`) || !strings.Contains(string(data), `"local_doh_port": 22000`) {
		t.Fatalf("settings JSON missing local DoH fields: %s", data)
	}
	// A legacy full replacement without the new port field preserves it.
	legacyUpdate := reloaded
	legacyUpdate.LocalDoHPort = 0
	updated, err := service.Update(legacyUpdate)
	if err != nil || updated.LocalDoHPort != 22000 {
		t.Fatalf("legacy full update lost port: %+v %v", updated, err)
	}
	for _, invalid := range []struct {
		values AppSettings
		field  string
	}{
		{AppSettings{LocalDoHPort: 0}, "local_doh_port"},
		{AppSettings{LocalDoHPort: 65535}, "local_doh_port"},
		{AppSettings{LocalDoHPort: reloaded.SOCKSPort}, "local_doh_port"},
		{AppSettings{LocalDoHPort: reloaded.HTTPPort}, "local_doh_port"},
	} {
		if _, err := service.UpdateFields(invalid.values, []string{invalid.field}); err == nil {
			t.Fatalf("invalid local DoH port accepted: %+v", invalid.values)
		}
	}
}

func TestLocalDoHDisableAndPortChangeCleanPolicy(t *testing.T) {
	dir := t.TempDir()
	t.Setenv("LINKPILOT_DATA_DIR", dir)
	settings := NewSettingsService()
	registry := newFakeChromePolicyRegistry()
	localDoH := newLocalDoHService(dir, registry)
	localDoH.healthCheck = func(context.Context, string, []byte) error { return nil }
	engine := &EngineService{
		settings:      settings,
		lifecycleGate: make(chan struct{}, 1),
		localDoH:      localDoH,
	}
	ctx := context.Background()
	if _, _, err := engine.ApplySettingsUpdate(ctx, AppSettings{LocalDoHEnabled: true, LocalDoHPort: 21000}, []string{"local_doh_enabled", "local_doh_port"}); err != nil {
		t.Fatal(err)
	}
	if !settings.Get().LocalDoHEnabled || settings.Get().LocalDoHPort != 21000 {
		t.Fatalf("enable not persisted: %+v", settings.Get())
	}
	if snapshot := registry.snapshot(chromePolicyRegistryPath); len(snapshot) != 0 {
		t.Fatalf("policy applied before engine start: %#v", snapshot)
	}
	_, material, err := localDoH.prepareStart(21000)
	if err != nil {
		t.Fatal(err)
	}
	if err := localDoH.activate(ctx, 21000, localDoHURL(21000), material); err != nil {
		t.Fatal(err)
	}
	if len(registry.snapshot(chromePolicyRegistryPath)) != 3 {
		t.Fatal("policy not applied after activation")
	}
	// Changing the port while local DoH is running removes the stale policy
	// immediately and requires a fresh start for the new endpoint.
	updated, _, err := engine.ApplySettingsUpdate(ctx, AppSettings{LocalDoHPort: 21001}, []string{"local_doh_port"})
	if err != nil {
		t.Fatal(err)
	}
	if updated.LocalDoHPort != 21001 || !updated.LocalDoHEnabled {
		t.Fatalf("port update = %+v", updated)
	}
	if snapshot := registry.snapshot(chromePolicyRegistryPath); len(snapshot) != 0 {
		t.Fatalf("stale policy remained after port change: %#v", snapshot)
	}
	if localDoH.status(updated) == nil || localDoH.status(updated).Running {
		t.Fatalf("status after port change = %+v", localDoH.status(updated))
	}
	// Re-activate at the new port, then disable: disabling cleans the policy
	// without waiting for the engine to stop.
	_, material, err = localDoH.prepareStart(21001)
	if err != nil {
		t.Fatal(err)
	}
	if err := localDoH.activate(ctx, 21001, localDoHURL(21001), material); err != nil {
		t.Fatal(err)
	}
	updated, _, err = engine.ApplySettingsUpdate(ctx, AppSettings{LocalDoHEnabled: false}, []string{"local_doh_enabled"})
	if err != nil {
		t.Fatal(err)
	}
	if updated.LocalDoHEnabled {
		t.Fatal("disable not persisted")
	}
	if snapshot := registry.snapshot(chromePolicyRegistryPath); len(snapshot) != 0 {
		t.Fatalf("policy remained after disable: %#v", snapshot)
	}
	if status := localDoH.status(updated); status != nil {
		t.Fatalf("disabled clean status = %+v, want nil", status)
	}
}

func TestLocalDoHStatusJSONContract(t *testing.T) {
	dir := t.TempDir()
	t.Setenv("LINKPILOT_DATA_DIR", dir)
	settings := NewSettingsService()
	localDoH := newLocalDoHService(dir, newFakeChromePolicyRegistry())
	engine := &EngineService{
		settings:        settings,
		transitionPhase: "stopping",
		localDoH:        localDoH,
	}
	if _, err := settings.UpdateFields(AppSettings{LocalDoHEnabled: true, LocalDoHPort: 21000}, []string{"local_doh_enabled", "local_doh_port"}); err != nil {
		t.Fatal(err)
	}
	snapshot, err := engine.DNSStatus()
	if err != nil {
		t.Fatal(err)
	}
	if snapshot.LocalDoH == nil || !snapshot.LocalDoH.Enabled || snapshot.LocalDoH.Running ||
		snapshot.LocalDoH.Port != 21000 || snapshot.LocalDoH.PolicyApplied {
		t.Fatalf("transition snapshot local_doh = %+v", snapshot.LocalDoH)
	}
	data, err := json.Marshal(snapshot)
	if err != nil {
		t.Fatal(err)
	}
	var raw map[string]any
	if err := json.Unmarshal(data, &raw); err != nil {
		t.Fatal(err)
	}
	local, ok := raw["local_doh"].(map[string]any)
	if !ok {
		t.Fatalf("snapshot JSON missing local_doh object: %s", data)
	}
	for _, key := range []string{"enabled", "running", "port", "policy_applied"} {
		if _, ok := local[key]; !ok {
			t.Fatalf("local_doh JSON missing %q: %s", key, data)
		}
	}
	if _, ok := local["url"]; ok {
		t.Fatalf("stopped local_doh unexpectedly includes url: %s", data)
	}
	// Disabled with no error/state must omit the optional block.
	if _, err := settings.UpdateFields(AppSettings{LocalDoHEnabled: false}, []string{"local_doh_enabled"}); err != nil {
		t.Fatal(err)
	}
	clean, err := engine.DNSStatus()
	if err != nil {
		t.Fatal(err)
	}
	if clean.LocalDoH != nil {
		t.Fatalf("disabled local_doh status = %+v, want nil", clean.LocalDoH)
	}
}
