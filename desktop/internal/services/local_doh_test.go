package services

import (
	"bytes"
	"context"
	"crypto/tls"
	"crypto/x509"
	"encoding/base64"
	"encoding/json"
	"encoding/pem"
	"errors"
	"fmt"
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
	mu          sync.Mutex
	values      map[string]map[string]chromePolicyRegistryValue
	loadedHives map[string]bool
	failSet     map[string]error
	failDelete  map[string]error
	failList    error
	setCalls    []string
	deleteCalls []string
}

func newFakeChromePolicyRegistry() *fakeChromePolicyRegistry {
	return &fakeChromePolicyRegistry{
		values:      map[string]map[string]chromePolicyRegistryValue{},
		loadedHives: map[string]bool{},
		failSet:     map[string]error{},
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
	return table[strings.ToLower(name)]
}

func (f *fakeChromePolicyRegistry) ListValues(root, path string) ([]chromePolicyRegistryValue, error) {
	f.mu.Lock()
	defer f.mu.Unlock()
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

func (f *fakeChromePolicyRegistry) SetString(root, path, name, value string) error {
	f.mu.Lock()
	defer f.mu.Unlock()
	if err := fakeFailure(f.failSet, name); err != nil {
		return err
	}
	if strings.EqualFold(root, chromePolicyRootHKLM) {
		return errors.New("fake registry refuses HKLM writes")
	}
	key := fakeChromeRegistryKey(root, path)
	if f.values[key] == nil {
		f.values[key] = map[string]chromePolicyRegistryValue{}
	}
	normalized := strings.ToLower(name)
	actualName := name
	if existing, ok := f.values[key][normalized]; ok {
		actualName = existing.Name
	}
	f.values[key][normalized] = chromePolicyRegistryValue{Name: actualName, Data: value, IsString: true}
	f.setCalls = append(f.setCalls, strings.ToUpper(root)+`\`+path+`\`+actualName)
	return nil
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
	delete(f.values[fakeChromeRegistryKey(root, path)], strings.ToLower(name))
	f.deleteCalls = append(f.deleteCalls, strings.ToUpper(root)+`\`+path+`\`+name)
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

func (f *fakeChromePolicyRegistry) clearPath(root, path string) {
	f.mu.Lock()
	defer f.mu.Unlock()
	delete(f.values, fakeChromeRegistryKey(root, path))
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

const testChromePolicyUserSID = "S-1-5-21-100-200-300-1001"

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
	registry.setExisting(chromePolicyRootHKCU, chromePolicyRegistryPath, "HomepageLocation", "https://example.test", true)
	registry.setExisting(chromePolicyRootHKCU, chromePolicyRegistryPath, chromePolicyTemplatesValue, "https://dns.example/dns-query", true)
	registry.setExisting(chromePolicyRootHKCU, chromePolicyRegistryPath, "DnsOverHttpsSalt", "abc", true)
	manager := newTestChromePolicyManager(baseDir, registry)
	err := manager.Apply(material.CADER, 20853)
	var conflict *chromePolicyConflictError
	if !errors.As(err, &conflict) {
		t.Fatalf("Apply error = %v, want conflict", err)
	}
	if conflict.Name == "" || !strings.Contains(err.Error(), conflict.Name) {
		t.Fatalf("conflict message lacks value name %q: %v", conflict.Name, err)
	}
	snapshot := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath)
	if len(snapshot) != 3 || snapshot["HomepageLocation"] != "https://example.test" ||
		snapshot[chromePolicyTemplatesValue] != "https://dns.example/dns-query" ||
		snapshot["DnsOverHttpsSalt"] != "abc" {
		t.Fatalf("conflict changed registry: %#v", snapshot)
	}
	if _, err := os.Stat(filepath.Join(baseDir, chromePolicyStateFile)); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("conflict wrote ownership state: %v", err)
	}

	cleanRegistry := newFakeChromePolicyRegistry()
	cleanRegistry.setExisting(chromePolicyRootHKCU, chromePolicyRegistryPath, "HomepageLocation", "https://example.test", true)
	cleanManager := newTestChromePolicyManager(baseDir, cleanRegistry)
	if err := cleanManager.Apply(material.CADER, 20853); err != nil {
		t.Fatal(err)
	}
	snapshot = cleanRegistry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath)
	if len(snapshot) != 4 || snapshot["HomepageLocation"] != "https://example.test" ||
		snapshot[chromePolicyTemplatesValue] != "https://127.0.0.1:20853/dns-query" {
		t.Fatalf("applied registry = %#v", snapshot)
	}
	cleanRegistry.setExisting(chromePolicyRootHKCU, chromePolicyRegistryPath, "CACertificates", "unrelated", true)
	// Simulate an external edit to one LinkPilot value; cleanup must not delete
	// values that no longer match the recorded ownership.
	cleanRegistry.setExisting(chromePolicyRootHKCU, chromePolicyRegistryPath, chromePolicyModeValue, "off", true)
	if err := cleanManager.Cleanup(); err != nil {
		t.Fatal(err)
	}
	snapshot = cleanRegistry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath)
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
	manager := newTestChromePolicyManager(baseDir, registry)
	if err := manager.Apply(material.CADER, 20853); err == nil {
		t.Fatal("partial write failure was ignored")
	}
	if snapshot := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); len(snapshot) != 0 {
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
	registry.setExisting(chromePolicyRootHKCU, chromePolicyRegistryPath, "HomepageLocation", "https://example.test", true)
	service := newLocalDoHService(baseDir, registry)
	withTestUserSID(service.policy, testChromePolicyUserSID)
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
	if _, statErr := os.Stat(filepath.Join(baseDir, "local_doh")); !errors.Is(statErr, os.ErrNotExist) {
		t.Fatalf("generated certificates remained after failed activation: %v", statErr)
	}
	if snapshot := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); len(snapshot) != 1 {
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
	if _, statErr := os.Stat(filepath.Join(baseDir, "local_doh")); !errors.Is(statErr, os.ErrNotExist) {
		t.Fatalf("generated certificates remained after failed health check: %v", statErr)
	}
	if snapshot := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); len(snapshot) != 1 {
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
	snapshot := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath)
	if len(snapshot) != 4 || snapshot["HomepageLocation"] != "https://example.test" {
		t.Fatalf("policy registry after activation = %#v", snapshot)
	}

	// A fresh service instance simulates startup after an unclean exit; it
	// removes owned policy values plus leftover plaintext runtime material
	// while preserving unrelated policies.
	_, runtimeMaterial, err := service.prepareStart(LocalDoHDefaultPort)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(runtimeMaterial.KeyFile); err != nil {
		t.Fatalf("runtime key was not materialized before stale recovery: %v", err)
	}
	restarted := newLocalDoHService(baseDir, registry)
	withTestUserSID(restarted.policy, testChromePolicyUserSID)
	if err := restarted.recoverStalePolicy(); err != nil {
		t.Fatal(err)
	}
	if snapshot := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); len(snapshot) != 1 ||
		snapshot["HomepageLocation"] != "https://example.test" {
		t.Fatalf("stale policy cleanup = %#v", snapshot)
	}
	if _, err := os.Stat(filepath.Dir(runtimeMaterial.KeyFile)); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("stale runtime certificate directory remained after recovery: %v", err)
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
	withTestUserSID(localDoH.policy, testChromePolicyUserSID)
	localDoH.healthCheck = func(_ context.Context, endpoint string, caDER []byte) error {
		if len(caDER) == 0 {
			t.Fatal("health check received empty CA")
		}
		return nil
	}
	activePort := 0
	var configureCalls []map[string]any
	engine := &EngineService{
		settings:      settings,
		lifecycleGate: make(chan struct{}, 1),
		localDoH:      localDoH,
	}
	engine.localDoHConfigure = func(_ context.Context, payload map[string]any) (string, error) {
		configureCalls = append(configureCalls, payload)
		if enabled, _ := payload["enabled"].(bool); !enabled {
			activePort = 0
			return "", nil
		}
		port, _ := payload["port"].(int)
		certFile, _ := payload["cert_file"].(string)
		keyFile, _ := payload["key_file"].(string)
		if _, err := os.Stat(certFile); err != nil {
			return "", fmt.Errorf("runtime cert missing during configure: %w", err)
		}
		if _, err := os.Stat(keyFile); err != nil {
			return "", fmt.Errorf("runtime key missing during configure: %w", err)
		}
		activePort = port
		return localDoHURL(port), nil
	}
	ctx := context.Background()
	if _, _, err := engine.ApplySettingsUpdate(ctx, AppSettings{LocalDoHEnabled: true, LocalDoHPort: 21000}, []string{"local_doh_enabled", "local_doh_port"}); err != nil {
		t.Fatal(err)
	}
	if !settings.Get().LocalDoHEnabled || settings.Get().LocalDoHPort != 21000 {
		t.Fatalf("enable not persisted: %+v", settings.Get())
	}
	if snapshot := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); len(snapshot) != 0 {
		t.Fatalf("policy applied before engine start: %#v", snapshot)
	}
	_, material, err := localDoH.prepareStart(21000)
	if err != nil {
		t.Fatal(err)
	}
	if err := localDoH.activate(ctx, 21000, localDoHURL(21000), material); err != nil {
		t.Fatal(err)
	}
	activePort = 21000
	if len(registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath)) != 3 {
		t.Fatal("policy not applied after activation")
	}
	// Changing the port while local DoH is running hot-rebinds the listener and
	// updates Chrome policy/status to the new endpoint without engine restart.
	updated, _, err := engine.ApplySettingsUpdate(ctx, AppSettings{LocalDoHPort: 21001}, []string{"local_doh_port"})
	if err != nil {
		t.Fatal(err)
	}
	if updated.LocalDoHPort != 21001 || !updated.LocalDoHEnabled {
		t.Fatalf("port update = %+v", updated)
	}
	if activePort != 21001 {
		t.Fatalf("hot port change did not rebind listener: activePort=%d calls=%#v", activePort, configureCalls)
	}
	snapshot := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath)
	if !strings.Contains(snapshot[chromePolicyTemplatesValue], ":21001/") {
		t.Fatalf("policy not updated to new port: %#v", snapshot)
	}
	status := localDoH.status(updated)
	if status == nil || !status.Running || status.Port != 21001 || status.URL != localDoHURL(21001) {
		t.Fatalf("status after hot port change = %+v", status)
	}
	if _, err := os.Stat(filepath.Join(dir, "local_doh", localDoHRuntimeDirName)); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("runtime certificate directory remained after hot port change: %v", err)
	}
	// Disabling while running closes the listener and cleans policy immediately.
	updated, _, err = engine.ApplySettingsUpdate(ctx, AppSettings{LocalDoHEnabled: false}, []string{"local_doh_enabled"})
	if err != nil {
		t.Fatal(err)
	}
	if updated.LocalDoHEnabled {
		t.Fatal("disable not persisted")
	}
	if activePort != 0 {
		t.Fatalf("disable did not close listener: activePort=%d", activePort)
	}
	if snapshot := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); len(snapshot) != 0 {
		t.Fatalf("policy remained after disable: %#v", snapshot)
	}
	if status := localDoH.status(updated); status != nil {
		t.Fatalf("disabled clean status = %+v, want nil", status)
	}
	if _, err := os.Stat(filepath.Join(dir, "local_doh")); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("generated certificate directory remained after explicit disable: %v", err)
	}
	checkChromePolicyStateAbsent(t, dir)
}

func TestLocalDoHHotPortChangeFailuresPreserveActualListener(t *testing.T) {
	dir := t.TempDir()
	t.Setenv("LINKPILOT_DATA_DIR", dir)
	settings := NewSettingsService()
	registry := newFakeChromePolicyRegistry()
	localDoH := newLocalDoHService(dir, registry)
	withTestUserSID(localDoH.policy, testChromePolicyUserSID)
	activePort := 0
	healthErr := error(nil)
	localDoH.healthCheck = func(context.Context, string, []byte) error { return healthErr }
	engine := &EngineService{
		settings:      settings,
		lifecycleGate: make(chan struct{}, 1),
		localDoH:      localDoH,
	}
	blocked := false
	var configurePorts []int
	engine.localDoHConfigure = func(_ context.Context, payload map[string]any) (string, error) {
		if enabled, _ := payload["enabled"].(bool); !enabled {
			activePort = 0
			return "", nil
		}
		port, _ := payload["port"].(int)
		configurePorts = append(configurePorts, port)
		if blocked && port == 22002 {
			return "", errors.New("bind: address already in use")
		}
		activePort = port
		return localDoHURL(port), nil
	}
	ctx := context.Background()
	if _, _, err := engine.ApplySettingsUpdate(ctx, AppSettings{LocalDoHEnabled: true, LocalDoHPort: 22001}, []string{"local_doh_enabled", "local_doh_port"}); err != nil {
		t.Fatal(err)
	}
	_, material, err := localDoH.prepareStart(22001)
	if err != nil {
		t.Fatal(err)
	}
	if err := localDoH.activate(ctx, 22001, localDoHURL(22001), material); err != nil {
		t.Fatal(err)
	}
	activePort = 22001

	// Bind failure keeps the old listener/policy/state; settings roll back.
	blocked = true
	if _, _, err := engine.ApplySettingsUpdate(ctx, AppSettings{LocalDoHPort: 22002}, []string{"local_doh_port"}); err == nil {
		t.Fatal("port change bind failure unexpectedly succeeded")
	}
	if settings.Get().LocalDoHPort != 22001 {
		t.Fatalf("settings were not rolled back after bind failure: %+v", settings.Get())
	}
	if activePort != 22001 {
		t.Fatalf("active port after bind failure = %d, want 22001", activePort)
	}
	status := localDoH.status(settings.Get())
	if status == nil || !status.Running || status.Port != 22001 || status.URL != localDoHURL(22001) {
		t.Fatalf("status after bind failure = %+v", status)
	}
	snapshot := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath)
	if !strings.Contains(snapshot[chromePolicyTemplatesValue], ":22001/") {
		t.Fatalf("policy changed after bind failure: %#v", snapshot)
	}

	// A post-configure health failure restores the previous listener/policy.
	blocked = false
	configurePorts = nil
	healthErr = errors.New("new endpoint handshake failed")
	if _, _, err := engine.ApplySettingsUpdate(ctx, AppSettings{LocalDoHPort: 22003}, []string{"local_doh_port"}); err == nil {
		t.Fatal("port change health failure unexpectedly succeeded")
	}
	if len(configurePorts) != 2 || configurePorts[0] != 22003 || configurePorts[1] != 22001 {
		t.Fatalf("restore configure calls = %v, want [22003 22001]", configurePorts)
	}
	if activePort != 22001 {
		t.Fatalf("active port after health failure = %d, want 22001", activePort)
	}
	if settings.Get().LocalDoHPort != 22001 {
		t.Fatalf("settings were not rolled back after health failure: %+v", settings.Get())
	}
	status = localDoH.status(settings.Get())
	if status == nil || !status.Running || status.Port != 22001 || status.URL != localDoHURL(22001) {
		t.Fatalf("status after health failure = %+v", status)
	}
	snapshot = registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath)
	if !strings.Contains(snapshot[chromePolicyTemplatesValue], ":22001/") {
		t.Fatalf("policy was not restored after health failure: %#v", snapshot)
	}
}

func TestLocalDoHRenewalLeafRotationReloadsWithoutPolicyRewrite(t *testing.T) {
	baseDir := t.TempDir()
	registry := newFakeChromePolicyRegistry()
	localDoH := newLocalDoHService(baseDir, registry)
	withTestUserSID(localDoH.policy, testChromePolicyUserSID)
	now := time.Now().UTC().Truncate(time.Second)
	localDoH.certs.now = func() time.Time { return now }
	localDoH.healthCheck = func(context.Context, string, []byte) error { return nil }
	engine := &EngineService{lifecycleGate: make(chan struct{}, 1), localDoH: localDoH}
	var configureCalls []map[string]any
	engine.localDoHConfigure = func(_ context.Context, payload map[string]any) (string, error) {
		if enabled, _ := payload["enabled"].(bool); !enabled {
			return "", nil
		}
		copyPayload := map[string]any{}
		for key, value := range payload {
			copyPayload[key] = value
		}
		configureCalls = append(configureCalls, copyPayload)
		port, _ := payload["port"].(int)
		return localDoHURL(port), nil
	}
	ctx := context.Background()
	_, material, err := localDoH.prepareStart(23000)
	if err != nil {
		t.Fatal(err)
	}
	if err := localDoH.activate(ctx, 23000, localDoHURL(23000), material); err != nil {
		t.Fatal(err)
	}
	initialLeaf, err := os.ReadFile(filepath.Join(baseDir, "local_doh", localDoHLeafCertFile))
	if err != nil {
		t.Fatal(err)
	}
	rootBefore, err := os.ReadFile(filepath.Join(baseDir, "local_doh", localDoHRootCertFile))
	if err != nil {
		t.Fatal(err)
	}
	policyBefore := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath)
	setCallsBefore := len(registry.setCalls)

	rotated, err := engine.renewLocalDoHIfNeeded(ctx, now)
	if err != nil || rotated {
		t.Fatalf("renewal before window = rotated=%t err=%v", rotated, err)
	}
	if len(configureCalls) != 0 {
		t.Fatalf("unexpected configure calls before renewal window: %#v", configureCalls)
	}

	now = material.LeafNotAfter.Add(-10 * 24 * time.Hour)
	rotated, err = engine.renewLocalDoHIfNeeded(ctx, now)
	if err != nil || !rotated {
		t.Fatalf("leaf renewal = rotated=%t err=%v", rotated, err)
	}
	if len(configureCalls) != 1 {
		t.Fatalf("leaf renewal configure calls = %d, want 1", len(configureCalls))
	}
	if port, _ := configureCalls[0]["port"].(int); port != 23000 {
		t.Fatalf("leaf renewal changed listener port: %#v", configureCalls[0])
	}
	reloadedLeaf, err := os.ReadFile(filepath.Join(baseDir, "local_doh", localDoHLeafCertFile))
	if err != nil {
		t.Fatal(err)
	}
	if bytes.Equal(reloadedLeaf, initialLeaf) {
		t.Fatal("leaf renewal did not replace the leaf certificate")
	}
	rootAfter, err := os.ReadFile(filepath.Join(baseDir, "local_doh", localDoHRootCertFile))
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.Equal(rootAfter, rootBefore) {
		t.Fatal("leaf renewal unexpectedly rotated the root CA")
	}
	if got := len(registry.setCalls); got != setCallsBefore {
		t.Fatalf("leaf renewal rewrote Chrome policy: set calls %d -> %d", setCallsBefore, got)
	}
	if policyAfter := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); !reflect.DeepEqual(policyAfter, policyBefore) {
		t.Fatalf("leaf renewal changed policy: before=%#v after=%#v", policyBefore, policyAfter)
	}
	status := localDoH.status(AppSettings{LocalDoHEnabled: true, LocalDoHPort: 23000})
	if status == nil || !status.Running || status.Error != "" || status.Port != 23000 {
		t.Fatalf("status after leaf renewal = %+v", status)
	}
	if _, err := os.Stat(filepath.Join(baseDir, "local_doh", localDoHRuntimeDirName)); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("runtime material remained after leaf renewal: %v", err)
	}
	// The active certificate fingerprint is updated, so an immediate repeat is
	// a no-op until the next rotation window.
	rotated, err = engine.renewLocalDoHIfNeeded(ctx, now)
	if err != nil || rotated {
		t.Fatalf("immediate repeated renewal = rotated=%t err=%v", rotated, err)
	}
}

func TestLocalDoHRenewalRootRotationUpdatesPolicy(t *testing.T) {
	baseDir := t.TempDir()
	registry := newFakeChromePolicyRegistry()
	localDoH := newLocalDoHService(baseDir, registry)
	withTestUserSID(localDoH.policy, testChromePolicyUserSID)
	now := time.Now().UTC().Truncate(time.Second)
	localDoH.certs.now = func() time.Time { return now }
	localDoH.healthCheck = func(context.Context, string, []byte) error { return nil }
	engine := &EngineService{lifecycleGate: make(chan struct{}, 1), localDoH: localDoH}
	var configureCalls int
	engine.localDoHConfigure = func(_ context.Context, payload map[string]any) (string, error) {
		if enabled, _ := payload["enabled"].(bool); !enabled {
			return "", nil
		}
		configureCalls++
		port, _ := payload["port"].(int)
		return localDoHURL(port), nil
	}
	ctx := context.Background()
	_, material, err := localDoH.prepareStart(24000)
	if err != nil {
		t.Fatal(err)
	}
	if err := localDoH.activate(ctx, 24000, localDoHURL(24000), material); err != nil {
		t.Fatal(err)
	}
	caBefore, err := os.ReadFile(filepath.Join(baseDir, "local_doh", localDoHRootCertFile))
	if err != nil {
		t.Fatal(err)
	}
	policyBefore := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath)
	setCallsBefore := len(registry.setCalls)
	rootCert, err := x509.ParseCertificate(caBefore)
	if err != nil {
		t.Fatal(err)
	}
	now = rootCert.NotAfter.Add(-20 * 24 * time.Hour)
	rotated, err := engine.renewLocalDoHIfNeeded(ctx, now)
	if err != nil || !rotated {
		t.Fatalf("root renewal = rotated=%t err=%v", rotated, err)
	}
	if configureCalls != 1 {
		t.Fatalf("root renewal configure calls = %d, want 1", configureCalls)
	}
	caAfter, err := os.ReadFile(filepath.Join(baseDir, "local_doh", localDoHRootCertFile))
	if err != nil {
		t.Fatal(err)
	}
	if bytes.Equal(caBefore, caAfter) {
		t.Fatal("root renewal did not replace the root CA")
	}
	policyAfter := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath)
	if policyAfter[chromePolicyCACertValue] == policyBefore[chromePolicyCACertValue] {
		t.Fatalf("root renewal did not update policy CA: %#v", policyAfter)
	}
	if policyAfter[chromePolicyTemplatesValue] != policyBefore[chromePolicyTemplatesValue] {
		t.Fatalf("root renewal changed endpoint unexpectedly: %#v", policyAfter)
	}
	if len(registry.setCalls) <= setCallsBefore {
		t.Fatal("root renewal did not rewrite policy values")
	}
	newRoot, err := x509.ParseCertificate(caAfter)
	if err != nil {
		t.Fatal(err)
	}
	leafPEM, err := os.ReadFile(filepath.Join(baseDir, "local_doh", localDoHLeafCertFile))
	if err != nil {
		t.Fatal(err)
	}
	block, _ := pem.Decode(leafPEM)
	if block == nil {
		t.Fatal("persisted leaf is not PEM")
	}
	newLeaf, err := x509.ParseCertificate(block.Bytes)
	if err != nil {
		t.Fatal(err)
	}
	if err := newLeaf.CheckSignatureFrom(newRoot); err != nil {
		t.Fatalf("renewed leaf does not chain to renewed root: %v", err)
	}
	status := localDoH.status(AppSettings{LocalDoHEnabled: true, LocalDoHPort: 24000})
	if status == nil || !status.Running || status.Error != "" || status.PolicyApplied != true {
		t.Fatalf("status after root renewal = %+v", status)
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

func TestChromePolicyOwnershipOnlyRecordsWrittenValues(t *testing.T) {
	baseDir := t.TempDir()
	material := ensureTestLocalDoHCertificate(t, baseDir)
	desired, err := generateChromePolicyValues(material.CADER, 20853)
	if err != nil {
		t.Fatal(err)
	}
	registry := newFakeChromePolicyRegistry()
	registry.setExisting(chromePolicyRootHKCU, chromePolicyRegistryPath, "HomepageLocation", "https://example.test", true)
	registry.setExisting(chromePolicyRootHKCU, chromePolicyRegistryPath, chromePolicyModeValue, desired[chromePolicyModeValue], true)
	registry.setExisting(chromePolicyRootHKCU, chromePolicyRegistryPath, chromePolicyTemplatesValue, desired[chromePolicyTemplatesValue], true)
	manager := newTestChromePolicyManager(baseDir, registry)
	if err := manager.Apply(material.CADER, 20853); err != nil {
		t.Fatal(err)
	}
	ownership := readChromePolicyOwnership(t, baseDir)
	if ownership.Version != chromePolicyStateFileFormat || ownership.OwnerSID != testChromePolicyUserSID {
		t.Fatalf("ownership metadata = %+v", ownership)
	}
	if len(ownership.Values) != 1 {
		t.Fatalf("ownership values should contain only the value LinkPilot wrote: %#v", ownership.Values)
	}
	if ownership.Values[strings.ToLower(chromePolicyCACertValue)] != desired[chromePolicyCACertValue] {
		t.Fatalf("ownership values = %#v", ownership.Values)
	}
	if _, owned := ownership.Values[strings.ToLower(chromePolicyModeValue)]; owned {
		t.Fatalf("pre-existing matching mode was incorrectly claimed: %#v", ownership.Values)
	}
	if _, owned := ownership.Values[strings.ToLower(chromePolicyTemplatesValue)]; owned {
		t.Fatalf("pre-existing matching templates were incorrectly claimed: %#v", ownership.Values)
	}
	if err := manager.Cleanup(); err != nil {
		t.Fatal(err)
	}
	snapshot := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath)
	if len(snapshot) != 3 {
		t.Fatalf("cleanup snapshot = %#v", snapshot)
	}
	if snapshot[chromePolicyModeValue] != desired[chromePolicyModeValue] ||
		snapshot[chromePolicyTemplatesValue] != desired[chromePolicyTemplatesValue] ||
		snapshot["HomepageLocation"] != "https://example.test" {
		t.Fatalf("cleanup damaged pre-existing matching or unrelated values: %#v", snapshot)
	}
	if _, ok := snapshot[chromePolicyCACertValue]; ok {
		t.Fatalf("cleanup did not remove owned CA value: %#v", snapshot)
	}
	checkChromePolicyStateAbsent(t, baseDir)

	// When every desired value already matches a pre-existing policy nothing is
	// owned, so no state file is created and cleanup is a no-op.
	allBaseDir := t.TempDir()
	allRegistry := newFakeChromePolicyRegistry()
	for name, value := range desired {
		allRegistry.setExisting(chromePolicyRootHKCU, chromePolicyRegistryPath, name, value, true)
	}
	allManager := newTestChromePolicyManager(allBaseDir, allRegistry)
	if err := allManager.Apply(material.CADER, 20853); err != nil {
		t.Fatal(err)
	}
	checkChromePolicyStateAbsent(t, allBaseDir)
	if err := allManager.Cleanup(); err != nil {
		t.Fatal(err)
	}
	if snapshot := allRegistry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); len(snapshot) != 3 {
		t.Fatalf("pre-existing matching values were removed: %#v", snapshot)
	}
}

func TestChromePolicyMixedCaseMatchingAndNames(t *testing.T) {
	baseDir := t.TempDir()
	material := ensureTestLocalDoHCertificate(t, baseDir)
	desired, err := generateChromePolicyValues(material.CADER, 20853)
	if err != nil {
		t.Fatal(err)
	}
	registry := newFakeChromePolicyRegistry()
	registry.setExisting(chromePolicyRootHKCU, chromePolicyRegistryPath, "dnsoverhttpsmode", desired[chromePolicyModeValue], true)
	registry.setExisting(chromePolicyRootHKCU, chromePolicyRegistryPath, "DNSOVERHTTPSTEMPLATES", desired[chromePolicyTemplatesValue], true)
	manager := newTestChromePolicyManager(baseDir, registry)
	if err := manager.Apply(material.CADER, 20853); err != nil {
		t.Fatal(err)
	}
	ownership := readChromePolicyOwnership(t, baseDir)
	if len(ownership.Values) != 1 {
		t.Fatalf("mixed-case pre-existing matching values were claimed: %#v", ownership.Values)
	}
	if err := manager.Cleanup(); err != nil {
		t.Fatal(err)
	}
	snapshot := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath)
	if len(snapshot) != 2 {
		t.Fatalf("cleanup snapshot = %#v", snapshot)
	}
	if snapshot["dnsoverhttpsmode"] != desired[chromePolicyModeValue] ||
		snapshot["DNSOVERHTTPSTEMPLATES"] != desired[chromePolicyTemplatesValue] {
		t.Fatalf("cleanup changed preserved registry names: %#v", snapshot)
	}
	if _, ok := snapshot[chromePolicyCACertValue]; ok {
		t.Fatalf("owned CA was not deleted: %#v", snapshot)
	}

	// A mixed-case conflicting value is reported with its actual registry name
	// and blocks Apply without writing anything.
	conflictBaseDir := t.TempDir()
	conflictRegistry := newFakeChromePolicyRegistry()
	conflictRegistry.setExisting(chromePolicyRootHKCU, chromePolicyRegistryPath, "dnsoverhttpssalt", "abc", true)
	conflictManager := newTestChromePolicyManager(conflictBaseDir, conflictRegistry)
	err = conflictManager.Apply(material.CADER, 20853)
	var conflict *chromePolicyConflictError
	if !errors.As(err, &conflict) || conflict.Name != "dnsoverhttpssalt" {
		t.Fatalf("mixed-case conflict error = %v", err)
	}
	if snapshot := conflictRegistry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); len(snapshot) != 1 {
		t.Fatalf("conflict changed registry: %#v", snapshot)
	}
	checkChromePolicyStateAbsent(t, conflictBaseDir)

	// Ownership keys are compared case-insensitively while update/delete use the
	// actual registry value names.
	ownedBaseDir := t.TempDir()
	ownedRegistry := newFakeChromePolicyRegistry()
	ownedRegistry.setExisting(chromePolicyRootHKCU, chromePolicyRegistryPath, "dnSoverhttpsmode", desired[chromePolicyModeValue], true)
	ownedRegistry.setExisting(chromePolicyRootHKCU, chromePolicyRegistryPath, "DNSOVERHTTPSTEMPLATES", desired[chromePolicyTemplatesValue], true)
	ownedRegistry.setExisting(chromePolicyRootHKCU, chromePolicyRegistryPath, "cAcertificateswithconstraints", desired[chromePolicyCACertValue], true)
	ownedState := chromePolicyOwnership{
		Version:  chromePolicyStateFileFormat,
		Path:     chromePolicyRegistryPath,
		OwnerSID: testChromePolicyUserSID,
		Values: map[string]string{
			strings.ToLower(chromePolicyModeValue):      desired[chromePolicyModeValue],
			strings.ToLower(chromePolicyTemplatesValue): desired[chromePolicyTemplatesValue],
			strings.ToLower(chromePolicyCACertValue):    desired[chromePolicyCACertValue],
		},
	}
	stateData, err := json.Marshal(ownedState)
	if err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(ownedBaseDir, chromePolicyStateFile), stateData, 0o600); err != nil {
		t.Fatal(err)
	}
	ownedManager := newTestChromePolicyManager(ownedBaseDir, ownedRegistry)
	if err := ownedManager.Apply(material.CADER, 20853); err != nil {
		t.Fatal(err)
	}
	if err := ownedManager.Cleanup(); err != nil {
		t.Fatal(err)
	}
	if snapshot := ownedRegistry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); len(snapshot) != 0 {
		t.Fatalf("mixed-case owned values were not deleted: %#v", snapshot)
	}
	for _, call := range ownedRegistry.deleteCalls {
		if !strings.Contains(call, "dnSoverhttpsmode") && !strings.Contains(call, "DNSOVERHTTPSTEMPLATES") &&
			!strings.Contains(call, "cAcertificateswithconstraints") {
			t.Fatalf("delete did not use the actual registry value name: %q", call)
		}
	}
	checkChromePolicyStateAbsent(t, ownedBaseDir)
}

func TestChromePolicyMachinePolicyConflict(t *testing.T) {
	baseDir := t.TempDir()
	material := ensureTestLocalDoHCertificate(t, baseDir)
	for _, tc := range []struct {
		path string
		name string
	}{
		{chromePolicyRegistryPath, "DnsOverHttpsTemplatesWithIdentifiers"},
		{chromePolicyRegistryPathWOW6432, "CACertificates"},
	} {
		t.Run(tc.name, func(t *testing.T) {
			registry := newFakeChromePolicyRegistry()
			registry.setExisting(chromePolicyRootHKLM, tc.path, tc.name, "machine-managed", true)
			manager := newTestChromePolicyManager(baseDir, registry)
			err := manager.Apply(material.CADER, 20853)
			var machineConflict *chromePolicyMachineConflictError
			if !errors.As(err, &machineConflict) {
				t.Fatalf("Apply error = %v, want machine conflict", err)
			}
			if machineConflict.Path != tc.path || machineConflict.Name != tc.name {
				t.Fatalf("machine conflict = %+v", machineConflict)
			}
			for _, want := range []string{"HKLM", tc.path, tc.name, "WOW6432Node", "DnsOverHttps*", "CACertificates*"} {
				if !strings.Contains(err.Error(), want) {
					t.Fatalf("machine conflict message missing %q: %v", want, err)
				}
			}
			if snapshot := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); len(snapshot) != 0 {
				t.Fatalf("machine conflict wrote HKCU values: %#v", snapshot)
			}
			if snapshot := registry.snapshot(chromePolicyRootHKLM, tc.path); len(snapshot) != 1 {
				t.Fatalf("machine policy was modified: %#v", snapshot)
			}
			checkChromePolicyStateAbsent(t, baseDir)
		})
	}
}

func TestChromePolicyOwnerSIDAndUninstallHiveTargeting(t *testing.T) {
	const userSID = "S-1-5-21-100-200-300-1001"
	const adminSID = "S-1-5-21-100-200-300-500"

	// Same-user cleanup stays on HKCU.
	sameDir := t.TempDir()
	material := ensureTestLocalDoHCertificate(t, sameDir)
	sameRegistry := newFakeChromePolicyRegistry()
	sameManager := withTestUserSID(newChromePolicyManager(sameDir, sameRegistry), userSID)
	if err := sameManager.Apply(material.CADER, 20853); err != nil {
		t.Fatal(err)
	}
	if ownership := readChromePolicyOwnership(t, sameDir); ownership.OwnerSID != userSID {
		t.Fatalf("owner SID not recorded at apply: %+v", ownership)
	}
	if err := sameManager.Cleanup(); err != nil {
		t.Fatal(err)
	}
	if snapshot := sameRegistry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); len(snapshot) != 0 {
		t.Fatalf("same-user cleanup left HKCU values: %#v", snapshot)
	}
	checkChromePolicyStateAbsent(t, sameDir)

	// A different elevated user targets HKU\<OwnerSID> when that hive is loaded.
	hkuDir := t.TempDir()
	hkuMaterial := ensureTestLocalDoHCertificate(t, hkuDir)
	hkuRegistry := newFakeChromePolicyRegistry()
	hkuManager := withTestUserSID(newChromePolicyManager(hkuDir, hkuRegistry), userSID)
	if err := hkuManager.Apply(hkuMaterial.CADER, 20853); err != nil {
		t.Fatal(err)
	}
	ownership := readChromePolicyOwnership(t, hkuDir)
	hkuPath := userSID + `\` + chromePolicyRegistryPath
	for _, value := range hkuRegistry.values[fakeChromeRegistryKey(chromePolicyRootHKCU, chromePolicyRegistryPath)] {
		hkuRegistry.setExisting(chromePolicyRootHKU, hkuPath, value.Name, value.Data, value.IsString)
	}
	hkuRegistry.clearPath(chromePolicyRootHKCU, chromePolicyRegistryPath)
	hkuRegistry.setUserHive(userSID)
	uninstallManager := withTestUserSID(newChromePolicyManager(hkuDir, hkuRegistry), adminSID)
	if err := uninstallManager.Cleanup(); err != nil {
		t.Fatal(err)
	}
	if snapshot := hkuRegistry.snapshot(chromePolicyRootHKU, hkuPath); len(snapshot) != 0 {
		t.Fatalf("HKU cleanup left owned values: %#v", snapshot)
	}
	if len(hkuRegistry.deleteCalls) != len(ownership.Values) {
		t.Fatalf("HKU cleanup calls = %#v, want %d owned deletes", hkuRegistry.deleteCalls, len(ownership.Values))
	}
	for _, call := range hkuRegistry.deleteCalls {
		if !strings.HasPrefix(call, "HKU\\"+hkuPath+`\`) {
			t.Fatalf("cleanup did not target HKU owner hive: %q", call)
		}
	}
	checkChromePolicyStateAbsent(t, hkuDir)

	// If the owner hive is unavailable, cleanup fails safely and keeps the
	// ownership state for the next start under the original user.
	unavailableDir := t.TempDir()
	unavailableMaterial := ensureTestLocalDoHCertificate(t, unavailableDir)
	unavailableRegistry := newFakeChromePolicyRegistry()
	unavailableManager := withTestUserSID(newChromePolicyManager(unavailableDir, unavailableRegistry), userSID)
	if err := unavailableManager.Apply(unavailableMaterial.CADER, 20853); err != nil {
		t.Fatal(err)
	}
	beforeState := readChromePolicyOwnership(t, unavailableDir)
	otherManager := withTestUserSID(newChromePolicyManager(unavailableDir, unavailableRegistry), adminSID)
	err := otherManager.Cleanup()
	var unavailable *chromePolicyOwnerHiveUnavailableError
	if !errors.As(err, &unavailable) || unavailable.SID != userSID {
		t.Fatalf("unavailable hive cleanup error = %v", err)
	}
	for _, want := range []string{userSID, "保留所有权记录", "下次以该用户启动"} {
		if !strings.Contains(err.Error(), want) {
			t.Fatalf("unavailable hive error missing %q: %v", want, err)
		}
	}
	if snapshot := unavailableRegistry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); len(snapshot) != len(beforeState.Values) {
		t.Fatalf("unavailable cleanup modified HKCU values: %#v", snapshot)
	}
	afterUnavailable := readChromePolicyOwnership(t, unavailableDir)
	if !reflect.DeepEqual(beforeState, afterUnavailable) {
		t.Fatalf("unavailable cleanup changed ownership state: before=%+v after=%+v", beforeState, afterUnavailable)
	}
	// Next start under the original user cleans everything.
	restarted := withTestUserSID(newChromePolicyManager(unavailableDir, unavailableRegistry), userSID)
	if err := restarted.Cleanup(); err != nil {
		t.Fatal(err)
	}
	if snapshot := unavailableRegistry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); len(snapshot) != 0 {
		t.Fatalf("next-start cleanup left values: %#v", snapshot)
	}
	checkChromePolicyStateAbsent(t, unavailableDir)
}

func TestLocalDoHRenewalPolicyFailureRollsBackEngineCertificate(t *testing.T) {
	baseDir := t.TempDir()
	registry := newFakeChromePolicyRegistry()
	localDoH := newLocalDoHService(baseDir, registry)
	withTestUserSID(localDoH.policy, testChromePolicyUserSID)
	now := time.Now().UTC().Truncate(time.Second)
	localDoH.certs.now = func() time.Time { return now }
	localDoH.healthCheck = func(context.Context, string, []byte) error { return nil }
	engine := &EngineService{lifecycleGate: make(chan struct{}, 1), localDoH: localDoH}
	var presentedLeaves [][]byte
	engine.localDoHConfigure = func(_ context.Context, payload map[string]any) (string, error) {
		if enabled, _ := payload["enabled"].(bool); !enabled {
			return "", nil
		}
		certFile, _ := payload["cert_file"].(string)
		data, err := os.ReadFile(certFile)
		if err != nil {
			return "", err
		}
		presentedLeaves = append(presentedLeaves, data)
		port, _ := payload["port"].(int)
		return localDoHURL(port), nil
	}
	ctx := context.Background()
	_, material, err := localDoH.prepareStart(24000)
	if err != nil {
		t.Fatal(err)
	}
	if err := localDoH.activate(ctx, 24000, localDoHURL(24000), material); err != nil {
		t.Fatal(err)
	}
	certDir := filepath.Join(baseDir, "local_doh")
	rootPath := filepath.Join(certDir, localDoHRootCertFile)
	leafPath := filepath.Join(certDir, localDoHLeafCertFile)
	statePath := filepath.Join(baseDir, chromePolicyStateFile)
	initialRoot, err := os.ReadFile(rootPath)
	if err != nil {
		t.Fatal(err)
	}
	initialLeaf, err := os.ReadFile(leafPath)
	if err != nil {
		t.Fatal(err)
	}
	initialState, err := os.ReadFile(statePath)
	if err != nil {
		t.Fatal(err)
	}
	policyBefore := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath)
	setCallsBefore := len(registry.setCalls)
	stateBefore := localDoH.state
	rootCert, err := x509.ParseCertificate(initialRoot)
	if err != nil {
		t.Fatal(err)
	}
	now = rootCert.NotAfter.Add(-20 * 24 * time.Hour)
	registry.failSet[chromePolicyCACertValue] = errors.New("policy write denied")

	rotated, err := engine.renewLocalDoHIfNeeded(ctx, now)
	if err == nil || rotated {
		t.Fatalf("renewal with policy failure = rotated=%t err=%v, want failure", rotated, err)
	}
	if !strings.Contains(err.Error(), "已回滚") {
		t.Fatalf("renewal failure did not report rollback: %v", err)
	}
	if len(presentedLeaves) != 2 {
		t.Fatalf("configure calls during failed root renewal = %d, want 2 (new then restored old)", len(presentedLeaves))
	}
	if bytes.Equal(presentedLeaves[0], initialLeaf) {
		t.Fatal("renewal did not load the rotated leaf before policy update")
	}
	if !bytes.Equal(presentedLeaves[1], initialLeaf) {
		t.Fatal("failed renewal did not reload the previous leaf matching the old Chrome policy")
	}
	restoredRoot, err := os.ReadFile(rootPath)
	if err != nil {
		t.Fatal(err)
	}
	restoredLeaf, err := os.ReadFile(leafPath)
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.Equal(restoredRoot, initialRoot) || !bytes.Equal(restoredLeaf, initialLeaf) {
		t.Fatal("persisted root/leaf were not rolled back after policy failure")
	}
	restoredState, err := os.ReadFile(statePath)
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.Equal(restoredState, initialState) {
		t.Fatal("ownership state changed after failed policy update")
	}
	if policyAfter := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); !reflect.DeepEqual(policyAfter, policyBefore) {
		t.Fatalf("Chrome policy changed after failed renewal: before=%#v after=%#v", policyBefore, policyAfter)
	}
	if len(registry.setCalls) != setCallsBefore {
		t.Fatalf("failed policy update wrote registry values: %#v", registry.setCalls[setCallsBefore:])
	}
	if localDoH.state.running != stateBefore.running ||
		localDoH.state.policyApplied != stateBefore.policyApplied ||
		localDoH.state.port != stateBefore.port ||
		localDoH.state.url != stateBefore.url ||
		localDoH.state.activeCAFingerprint != stateBefore.activeCAFingerprint ||
		localDoH.state.activeLeafFingerprint != stateBefore.activeLeafFingerprint ||
		localDoH.state.lastError == "" {
		t.Fatalf("service state after rollback = %+v, before = %+v", localDoH.state, stateBefore)
	}
	if _, statErr := os.Stat(filepath.Join(certDir, localDoHRuntimeDirName)); !errors.Is(statErr, os.ErrNotExist) {
		t.Fatalf("runtime certificate directory remained after failed renewal: %v", statErr)
	}

	// Once the policy write failure clears, the next renewal attempt succeeds
	// and atomically moves both the engine certificate and Chrome policy.
	delete(registry.failSet, chromePolicyCACertValue)
	rotated, err = engine.renewLocalDoHIfNeeded(ctx, now)
	if err != nil || !rotated {
		t.Fatalf("retry root renewal = rotated=%t err=%v", rotated, err)
	}
	if len(presentedLeaves) != 3 || bytes.Equal(presentedLeaves[2], initialLeaf) {
		t.Fatal("successful retry did not reload the renewed leaf")
	}
	rotatedRoot, err := os.ReadFile(rootPath)
	if err != nil {
		t.Fatal(err)
	}
	if bytes.Equal(rotatedRoot, initialRoot) {
		t.Fatal("successful retry did not persist the rotated root CA")
	}
	policyAfter := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath)
	if policyAfter[chromePolicyCACertValue] == policyBefore[chromePolicyCACertValue] {
		t.Fatalf("successful retry did not update Chrome policy CA: %#v", policyAfter)
	}
	if status := localDoH.status(AppSettings{LocalDoHEnabled: true, LocalDoHPort: 24000}); status == nil ||
		!status.Running || !status.PolicyApplied || status.Error != "" {
		t.Fatalf("status after retry renewal = %+v", status)
	}
}

func seedLocalDoHPolicyInOtherUserHive(t *testing.T, baseDir, userSID string) (*fakeChromePolicyRegistry, string) {
	t.Helper()
	registry := newFakeChromePolicyRegistry()
	material := ensureTestLocalDoHCertificate(t, baseDir)
	manager := withTestUserSID(newChromePolicyManager(baseDir, registry), userSID)
	if err := manager.Apply(material.CADER, LocalDoHDefaultPort); err != nil {
		t.Fatal(err)
	}
	hkuPath := userSID + `\` + chromePolicyRegistryPath
	for _, value := range registry.values[fakeChromeRegistryKey(chromePolicyRootHKCU, chromePolicyRegistryPath)] {
		registry.setExisting(chromePolicyRootHKU, hkuPath, value.Name, value.Data, value.IsString)
	}
	registry.clearPath(chromePolicyRootHKCU, chromePolicyRegistryPath)
	registry.setUserHive(userSID)
	return registry, hkuPath
}

func TestCleanupLocalDoHInstallationTargetsInvokingUserWhenElevated(t *testing.T) {
	const userSID = "S-1-5-21-100-200-300-1001"
	const adminSID = "S-1-5-21-100-200-300-500"

	root := t.TempDir()
	userProfile := filepath.Join(root, "Users", "Standard")
	adminProfile := filepath.Join(root, "Users", "Admin")
	userData := filepath.Join(userProfile, ".linkpilot")
	adminData := filepath.Join(adminProfile, ".linkpilot")
	if err := os.MkdirAll(adminData, 0o700); err != nil {
		t.Fatal(err)
	}
	if _, err := newLocalDoHCertManager(adminData).Ensure(); err != nil {
		t.Fatal(err)
	}
	adminMarker := filepath.Join(adminData, "keep.txt")
	if err := os.WriteFile(adminMarker, []byte("keep"), 0o600); err != nil {
		t.Fatal(err)
	}

	registry, hkuPath := seedLocalDoHPolicyInOtherUserHive(t, userData, userSID)
	registry.setExisting(chromePolicyRootHKCU, chromePolicyRegistryPath, "HomepageLocation", "https://admin.example", true)

	settingsCalled := false
	var preparedDir, preparedOwner string
	prepareCalls := 0
	var warnings []string
	deps := localDoHCleanupDeps{
		registry:       registry,
		currentUserSID: func() (string, error) { return adminSID, nil },
		interactiveUserSID: func() (string, bool) {
			return userSID, true
		},
		userProfileDir: func(sid string) (string, error) {
			if strings.EqualFold(sid, userSID) {
				return userProfile, nil
			}
			return "", fmt.Errorf("unexpected sid %q", sid)
		},
		settingsDir: func() string {
			settingsCalled = true
			return adminData
		},
		prepareCertDir: func(dir, ownerSID string) error {
			prepareCalls++
			preparedDir = dir
			preparedOwner = ownerSID
			return nil
		},
		warnf: func(format string, args ...any) {
			warnings = append(warnings, fmt.Sprintf(format, args...))
		},
	}
	if err := cleanupLocalDoHInstallation(LocalDoHCleanupOptions{}, deps); err != nil {
		t.Fatalf("elevated cleanup targeting invoking user failed: %v", err)
	}
	if settingsCalled {
		t.Fatal("elevated cleanup used the elevated account data directory")
	}
	if prepareCalls != 1 || preparedDir != filepath.Join(userData, "local_doh") ||
		!strings.EqualFold(preparedOwner, userSID) {
		t.Fatalf("cross-user cert ACL preparation = calls=%d dir=%q owner=%q", prepareCalls, preparedDir, preparedOwner)
	}
	if len(warnings) != 0 {
		t.Fatalf("successful elevated cleanup warned: %v", warnings)
	}
	if snapshot := registry.snapshot(chromePolicyRootHKU, hkuPath); len(snapshot) != 0 {
		t.Fatalf("invoking user's HKU policy remained: %#v", snapshot)
	}
	if snapshot := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); len(snapshot) != 1 ||
		snapshot["HomepageLocation"] != "https://admin.example" {
		t.Fatalf("elevated account HKCU policy was modified: %#v", snapshot)
	}
	if len(registry.deleteCalls) != 3 {
		t.Fatalf("delete calls = %#v, want 3 owned values from HKU", registry.deleteCalls)
	}
	for _, call := range registry.deleteCalls {
		if !strings.HasPrefix(call, "HKU\\"+hkuPath+`\`) {
			t.Fatalf("elevated cleanup did not target invoking user's HKU hive: %q", call)
		}
	}
	checkChromePolicyStateAbsent(t, userData)
	if _, statErr := os.Stat(filepath.Join(userData, "local_doh")); !errors.Is(statErr, os.ErrNotExist) {
		t.Fatalf("invoking user's generated certificates remained: %v", statErr)
	}
	if data, err := os.ReadFile(adminMarker); err != nil || string(data) != "keep" {
		t.Fatalf("elevated account data directory was modified: data=%q err=%v", data, err)
	}
	if _, err := os.Stat(filepath.Join(adminData, "local_doh", localDoHRootCertFile)); err != nil {
		t.Fatalf("elevated account certificates were removed: %v", err)
	}

	// Explicit --owner-sid/--data-dir options resolve the same target without
	// relying on shell detection.
	explicitDeps := deps
	explicitDeps.interactiveUserSID = func() (string, bool) { return "", false }
	targetDir, targetOwner, err := resolveLocalDoHCleanupTarget(LocalDoHCleanupOptions{OwnerSID: userSID}, explicitDeps)
	if err != nil || targetDir != userData || !strings.EqualFold(targetOwner, userSID) {
		t.Fatalf("explicit owner target = dir=%q owner=%q err=%v", targetDir, targetOwner, err)
	}
	targetDir, targetOwner, err = resolveLocalDoHCleanupTarget(LocalDoHCleanupOptions{DataDir: userData, OwnerSID: userSID}, explicitDeps)
	if err != nil || targetDir != userData || !strings.EqualFold(targetOwner, userSID) {
		t.Fatalf("explicit data-dir target = dir=%q owner=%q err=%v", targetDir, targetOwner, err)
	}
}

func TestCleanupLocalDoHInstallationPolicyFailureRetainsCertificatesAndState(t *testing.T) {
	const userSID = "S-1-5-21-100-200-300-1001"
	baseDir := t.TempDir()
	registry := newFakeChromePolicyRegistry()
	material := ensureTestLocalDoHCertificate(t, baseDir)
	manager := withTestUserSID(newChromePolicyManager(baseDir, registry), userSID)
	if err := manager.Apply(material.CADER, 20853); err != nil {
		t.Fatal(err)
	}
	ownershipBefore := readChromePolicyOwnership(t, baseDir)
	registry.failDelete[chromePolicyCACertValue] = errors.New("delete denied")

	deps := localDoHCleanupDeps{
		registry:           registry,
		currentUserSID:     func() (string, error) { return userSID, nil },
		interactiveUserSID: func() (string, bool) { return "", false },
		userProfileDir:     func(string) (string, error) { return "", errors.New("not configured") },
		settingsDir:        func() string { return baseDir },
	}
	opts := LocalDoHCleanupOptions{DataDir: baseDir, OwnerSID: userSID}
	err := cleanupLocalDoHInstallation(opts, deps)
	if err == nil {
		t.Fatal("cleanup succeeded despite Chrome policy deletion failure")
	}
	for _, want := range []string{"证书与所有权状态已保留", "下次以该用户启动"} {
		if !strings.Contains(err.Error(), want) {
			t.Fatalf("cleanup failure error missing %q: %v", want, err)
		}
	}
	certDir := filepath.Join(baseDir, "local_doh")
	for _, name := range []string{localDoHRootCertFile, localDoHRootKeyFile, localDoHLeafCertFile, localDoHLeafKeyFile} {
		if _, statErr := os.Stat(filepath.Join(certDir, name)); statErr != nil {
			t.Fatalf("certificate %s was removed after policy failure: %v", name, statErr)
		}
	}
	ownershipAfter := readChromePolicyOwnership(t, baseDir)
	if ownershipAfter.OwnerSID != userSID {
		t.Fatalf("ownership owner changed after policy failure: %+v", ownershipAfter)
	}
	caKey := strings.ToLower(chromePolicyCACertValue)
	if ownershipAfter.Values[caKey] != ownershipBefore.Values[caKey] {
		t.Fatalf("ownership after failure = %#v, want retained CA %q", ownershipAfter.Values, ownershipBefore.Values[caKey])
	}
	if snapshot := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); snapshot[chromePolicyCACertValue] == "" {
		t.Fatalf("failed cleanup deleted the owned CA value: %#v", snapshot)
	}

	var stderr bytes.Buffer
	code := runLocalDoHCleanupHelper(opts, &stderr, func(o LocalDoHCleanupOptions) error {
		return cleanupLocalDoHInstallation(o, deps)
	})
	if code != 1 {
		t.Fatalf("cleanup helper exit code = %d, want 1", code)
	}
	if !strings.Contains(stderr.String(), "cleanup LinkPilot local DoH failed") ||
		!strings.Contains(stderr.String(), "证书与所有权状态已保留") {
		t.Fatalf("cleanup helper stderr = %q, want actionable failure", stderr.String())
	}
	stderr.Reset()
	if code := RunLocalDoHCleanupHelper([]string{"--data-dir"}, &stderr); code != 2 || !strings.Contains(stderr.String(), "缺少值") {
		t.Fatalf("malformed helper args code=%d stderr=%q", code, stderr.String())
	}
	stderr.Reset()
	if code := RunLocalDoHCleanupHelper([]string{"--bogus"}, &stderr); code != 2 {
		t.Fatalf("unknown helper arg code=%d stderr=%q", code, stderr.String())
	}

	// The retained ownership state is still cleaned on the next start under
	// the original user once the registry failure clears.
	delete(registry.failDelete, chromePolicyCACertValue)
	restarted := newLocalDoHService(baseDir, registry)
	withTestUserSID(restarted.policy, userSID)
	if err := restarted.recoverStalePolicy(); err != nil {
		t.Fatalf("next-start stale cleanup after failed uninstall: %v", err)
	}
	if snapshot := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); len(snapshot) != 0 {
		t.Fatalf("next-start cleanup left policy values: %#v", snapshot)
	}
	checkChromePolicyStateAbsent(t, baseDir)
	if _, statErr := os.Stat(filepath.Join(certDir, localDoHRuntimeDirName)); !errors.Is(statErr, os.ErrNotExist) {
		t.Fatalf("next-start cleanup left runtime directory: %v", statErr)
	}
}

func TestCleanupLocalDoHInstallationSameUserSkipsCrossUserACL(t *testing.T) {
	const userSID = "S-1-5-21-100-200-300-1001"
	baseDir := t.TempDir()
	registry := newFakeChromePolicyRegistry()
	material := ensureTestLocalDoHCertificate(t, baseDir)
	manager := withTestUserSID(newChromePolicyManager(baseDir, registry), userSID)
	if err := manager.Apply(material.CADER, LocalDoHDefaultPort); err != nil {
		t.Fatal(err)
	}
	prepareCalls := 0
	var warnings []string
	deps := localDoHCleanupDeps{
		registry:           registry,
		currentUserSID:     func() (string, error) { return userSID, nil },
		interactiveUserSID: func() (string, bool) { return "", false },
		userProfileDir:     func(string) (string, error) { return "", errors.New("unexpected profile lookup") },
		settingsDir:        func() string { return baseDir },
		prepareCertDir: func(string, string) error {
			prepareCalls++
			return errors.New("unexpected ACL preparation")
		},
		warnf: func(format string, args ...any) {
			warnings = append(warnings, fmt.Sprintf(format, args...))
		},
	}
	opts := LocalDoHCleanupOptions{DataDir: baseDir, OwnerSID: userSID}
	if err := cleanupLocalDoHInstallation(opts, deps); err != nil {
		t.Fatalf("same-user cleanup failed: %v", err)
	}
	if prepareCalls != 0 {
		t.Fatalf("same-user cleanup prepared cert ACL %d times, want 0", prepareCalls)
	}
	if len(warnings) != 0 {
		t.Fatalf("same-user cleanup warned: %v", warnings)
	}
	if snapshot := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); len(snapshot) != 0 {
		t.Fatalf("same-user cleanup left policy values: %#v", snapshot)
	}
	checkChromePolicyStateAbsent(t, baseDir)
	if _, err := os.Stat(filepath.Join(baseDir, "local_doh")); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("same-user cleanup left cert directory: %v", err)
	}
}

func TestCleanupLocalDoHInstallationCrossUserCertCleanupFailureWarnsAndSucceeds(t *testing.T) {
	const userSID = "S-1-5-21-100-200-300-1001"
	const adminSID = "S-1-5-21-100-200-300-500"

	baseDir := t.TempDir()
	registry, hkuPath := seedLocalDoHPolicyInOtherUserHive(t, baseDir, userSID)
	certDir := filepath.Join(baseDir, "local_doh")
	var preparedDir, preparedOwner, removedDir string
	prepareCalls, removeCalls := 0, 0
	var warnings []string
	deps := localDoHCleanupDeps{
		registry:           registry,
		currentUserSID:     func() (string, error) { return adminSID, nil },
		interactiveUserSID: func() (string, bool) { return "", false },
		userProfileDir:     func(string) (string, error) { return "", errors.New("unexpected profile lookup") },
		settingsDir:        func() string { return baseDir },
		prepareCertDir: func(dir, ownerSID string) error {
			prepareCalls++
			preparedDir = dir
			preparedOwner = ownerSID
			return nil
		},
		removeCertDir: func(dir string) error {
			removeCalls++
			removedDir = dir
			return errors.New("access denied")
		},
		warnf: func(format string, args ...any) {
			warnings = append(warnings, fmt.Sprintf(format, args...))
		},
	}

	// --data-dir without --owner-sid recovers the owner SID from the policy
	// state before cleanup removes it, so the elevated helper still knows
	// which user's protected cert directory needs ACL preparation.
	opts := LocalDoHCleanupOptions{DataDir: baseDir}
	var stderr bytes.Buffer
	code := runLocalDoHCleanupHelper(opts, &stderr, func(o LocalDoHCleanupOptions) error {
		return cleanupLocalDoHInstallation(o, deps)
	})
	if code != 0 {
		t.Fatalf("cleanup helper exit code = %d, want 0; stderr=%q", code, stderr.String())
	}
	if stderr.Len() != 0 {
		t.Fatalf("residual cert warning should be a warning, not a failure: %q", stderr.String())
	}
	if snapshot := registry.snapshot(chromePolicyRootHKU, hkuPath); len(snapshot) != 0 {
		t.Fatalf("invoking user's HKU policy remained: %#v", snapshot)
	}
	if snapshot := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); len(snapshot) != 0 {
		t.Fatalf("elevated account HKCU was modified: %#v", snapshot)
	}
	if len(registry.deleteCalls) == 0 {
		t.Fatal("policy cleanup did not delete owned HKU values")
	}
	for _, call := range registry.deleteCalls {
		if !strings.HasPrefix(call, "HKU\\"+hkuPath+`\`) {
			t.Fatalf("cleanup did not target owner's HKU hive: %q", call)
		}
	}
	checkChromePolicyStateAbsent(t, baseDir)
	if prepareCalls != 1 || preparedDir != certDir || !strings.EqualFold(preparedOwner, userSID) {
		t.Fatalf("cross-user ACL preparation = calls=%d dir=%q owner=%q", prepareCalls, preparedDir, preparedOwner)
	}
	if removeCalls != 1 || removedDir != certDir {
		t.Fatalf("cert removal = calls=%d dir=%q", removeCalls, removedDir)
	}
	for _, name := range []string{localDoHRootCertFile, localDoHRootKeyFile, localDoHLeafCertFile, localDoHLeafKeyFile} {
		if _, err := os.Stat(filepath.Join(certDir, name)); err != nil {
			t.Fatalf("residual certificate %s was unexpectedly removed: %v", name, err)
		}
	}
	if len(warnings) != 1 {
		t.Fatalf("warnings = %v, want one clear residual-cert warning", warnings)
	}
	for _, want := range []string{
		userSID,
		"策略已清理并验证",
		"移除生成的 local_doh 证书失败",
		"残留证书文件",
		"不再被 Chrome 信任",
		"卸载继续成功",
	} {
		if !strings.Contains(warnings[0], want) {
			t.Fatalf("residual cert warning missing %q: %s", want, warnings[0])
		}
	}
}

func TestCleanupLocalDoHInstallationCrossUserCertCleanupDecision(t *testing.T) {
	const userSID = "S-1-5-21-100-200-300-1001"
	const adminSID = "S-1-5-21-100-200-300-500"

	cases := []struct {
		name              string
		prepareErr        error
		remove            func(string) error
		wantCertRemoved   bool
		wantWarningSubstr []string
	}{
		{
			name:       "prepare failure with residual files warns",
			prepareErr: errors.New("take ownership denied"),
			remove:     func(string) error { return errors.New("delete denied") },
			wantWarningSubstr: []string{
				"接管原用户证书目录权限失败",
				"移除证书目录失败",
				"残留证书文件",
			},
		},
		{
			name:            "prepare failure but successful removal is silent",
			prepareErr:      errors.New("take ownership denied"),
			remove:          os.RemoveAll,
			wantCertRemoved: true,
		},
		{
			name:   "remove no-op verified still present warns",
			remove: func(string) error { return nil },
			wantWarningSubstr: []string{
				"移除后证书目录仍存在",
				"残留证书文件",
			},
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			baseDir := t.TempDir()
			registry, hkuPath := seedLocalDoHPolicyInOtherUserHive(t, baseDir, userSID)
			certDir := filepath.Join(baseDir, "local_doh")
			var warnings []string
			deps := localDoHCleanupDeps{
				registry:           registry,
				currentUserSID:     func() (string, error) { return adminSID, nil },
				interactiveUserSID: func() (string, bool) { return "", false },
				userProfileDir:     func(string) (string, error) { return "", errors.New("unexpected profile lookup") },
				settingsDir:        func() string { return baseDir },
				prepareCertDir:     func(string, string) error { return tc.prepareErr },
				removeCertDir:      tc.remove,
				warnf: func(format string, args ...any) {
					warnings = append(warnings, fmt.Sprintf(format, args...))
				},
			}
			if err := cleanupLocalDoHInstallation(LocalDoHCleanupOptions{DataDir: baseDir}, deps); err != nil {
				t.Fatalf("cleanup returned error for cert cleanup decision: %v", err)
			}
			if snapshot := registry.snapshot(chromePolicyRootHKU, hkuPath); len(snapshot) != 0 {
				t.Fatalf("policy cleanup was not verified: %#v", snapshot)
			}
			checkChromePolicyStateAbsent(t, baseDir)
			_, statErr := os.Stat(certDir)
			if tc.wantCertRemoved {
				if !errors.Is(statErr, os.ErrNotExist) {
					t.Fatalf("cert directory should be removed: %v", statErr)
				}
				if len(warnings) != 0 {
					t.Fatalf("successful removal warned: %v", warnings)
				}
				return
			}
			if statErr != nil {
				t.Fatalf("residual cert directory missing: %v", statErr)
			}
			if len(warnings) != 1 {
				t.Fatalf("warnings = %v, want one warning", warnings)
			}
			for _, want := range tc.wantWarningSubstr {
				if !strings.Contains(warnings[0], want) {
					t.Fatalf("warning missing %q: %s", want, warnings[0])
				}
			}
		})
	}
}

func TestCleanupLocalDoHInstallationMissingDataDirStaysInInjectedTempTarget(t *testing.T) {
	const adminSID = "S-1-5-21-100-200-300-500"

	baseDir := t.TempDir()
	registry := newFakeChromePolicyRegistry()
	profileCalls, settingsCalls, prepareCalls := 0, 0, 0
	var warnings []string
	deps := localDoHCleanupDeps{
		registry:           registry,
		currentUserSID:     func() (string, error) { return adminSID, nil },
		interactiveUserSID: func() (string, bool) { return "", false },
		userProfileDir: func(string) (string, error) {
			profileCalls++
			return "", errors.New("live profile resolution must not run")
		},
		settingsDir: func() string {
			settingsCalls++
			return baseDir
		},
		prepareCertDir: func(string, string) error {
			prepareCalls++
			return nil
		},
		removeCertDir: func(string) error {
			t.Fatal("missing data dir should not remove any cert directory")
			return nil
		},
		warnf: func(format string, args ...any) {
			warnings = append(warnings, fmt.Sprintf(format, args...))
		},
	}

	targetDir, targetOwner, err := resolveLocalDoHCleanupTarget(LocalDoHCleanupOptions{}, deps)
	if err != nil {
		t.Fatalf("resolve injected missing-data-dir target: %v", err)
	}
	if targetDir != filepath.Clean(baseDir) || targetOwner != "" {
		t.Fatalf("missing data dir resolved to dir=%q owner=%q, want temp dir %q", targetDir, targetOwner, filepath.Clean(baseDir))
	}
	if err := cleanupLocalDoHInstallation(LocalDoHCleanupOptions{}, deps); err != nil {
		t.Fatalf("cleanup with injected temp data dir failed: %v", err)
	}
	if settingsCalls == 0 {
		t.Fatal("cleanup did not resolve the injected settings directory")
	}
	if profileCalls != 0 || prepareCalls != 0 {
		t.Fatalf("cleanup touched profile/ACL paths: profileCalls=%d prepareCalls=%d", profileCalls, prepareCalls)
	}
	if len(warnings) != 0 {
		t.Fatalf("no-op cleanup warned: %v", warnings)
	}
	if len(registry.values) != 0 || len(registry.setCalls) != 0 || len(registry.deleteCalls) != 0 || len(registry.loadedHives) != 0 {
		t.Fatalf("no-op cleanup touched fake registry: values=%#v set=%v delete=%v hives=%#v",
			registry.values, registry.setCalls, registry.deleteCalls, registry.loadedHives)
	}
	if _, err := os.Stat(filepath.Join(baseDir, chromePolicyStateFile)); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("no-op cleanup created ownership state: %v", err)
	}
	if _, err := os.Stat(filepath.Join(baseDir, "local_doh")); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("no-op cleanup created cert directory: %v", err)
	}
}

func TestLocalDoHRenewalRepairsMissingOrCorruptPersistedChain(t *testing.T) {
	cases := []struct {
		name              string
		tamper            func(t *testing.T, certDir string)
		wantRootUnchanged bool
		wantPolicyRewrite bool
	}{
		{
			name: "missing leaf certificate",
			tamper: func(t *testing.T, certDir string) {
				t.Helper()
				if err := os.Remove(filepath.Join(certDir, localDoHLeafCertFile)); err != nil {
					t.Fatal(err)
				}
			},
			wantRootUnchanged: true,
		},
		{
			name: "missing leaf key",
			tamper: func(t *testing.T, certDir string) {
				t.Helper()
				if err := os.Remove(filepath.Join(certDir, localDoHLeafKeyFile)); err != nil {
					t.Fatal(err)
				}
			},
			wantRootUnchanged: true,
		},
		{
			name: "missing root certificate",
			tamper: func(t *testing.T, certDir string) {
				t.Helper()
				if err := os.Remove(filepath.Join(certDir, localDoHRootCertFile)); err != nil {
					t.Fatal(err)
				}
			},
			wantPolicyRewrite: true,
		},
		{
			name: "corrupt root certificate",
			tamper: func(t *testing.T, certDir string) {
				t.Helper()
				if err := os.WriteFile(filepath.Join(certDir, localDoHRootCertFile), []byte("not a certificate"), 0o600); err != nil {
					t.Fatal(err)
				}
			},
			wantPolicyRewrite: true,
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			baseDir := t.TempDir()
			registry := newFakeChromePolicyRegistry()
			localDoH := newLocalDoHService(baseDir, registry)
			withTestUserSID(localDoH.policy, testChromePolicyUserSID)
			now := time.Now().UTC().Truncate(time.Second)
			localDoH.certs.now = func() time.Time { return now }
			localDoH.healthCheck = func(context.Context, string, []byte) error { return nil }
			engine := &EngineService{lifecycleGate: make(chan struct{}, 1), localDoH: localDoH}
			var configureCalls []map[string]any
			engine.localDoHConfigure = func(_ context.Context, payload map[string]any) (string, error) {
				if enabled, _ := payload["enabled"].(bool); !enabled {
					return "", nil
				}
				copyPayload := map[string]any{}
				for key, value := range payload {
					copyPayload[key] = value
				}
				configureCalls = append(configureCalls, copyPayload)
				port, _ := payload["port"].(int)
				return localDoHURL(port), nil
			}
			ctx := context.Background()
			_, material, err := localDoH.prepareStart(25000)
			if err != nil {
				t.Fatal(err)
			}
			if err := localDoH.activate(ctx, 25000, localDoHURL(25000), material); err != nil {
				t.Fatal(err)
			}
			certDir := filepath.Join(baseDir, "local_doh")
			initialRoot, err := os.ReadFile(filepath.Join(certDir, localDoHRootCertFile))
			if err != nil {
				t.Fatal(err)
			}
			initialLeaf, err := os.ReadFile(filepath.Join(certDir, localDoHLeafCertFile))
			if err != nil {
				t.Fatal(err)
			}
			policyBefore := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath)
			setCallsBefore := len(registry.setCalls)

			tc.tamper(t, certDir)
			if snapshot := localDoH.certs.snapshotPersistent(); snapshot.valid {
				t.Fatal("tampered persisted chain unexpectedly produced a valid rollback snapshot")
			}
			rotated, err := engine.renewLocalDoHIfNeeded(ctx, now)
			if err != nil || !rotated {
				t.Fatalf("renewal repair = rotated=%t err=%v", rotated, err)
			}
			if len(configureCalls) != 1 {
				t.Fatalf("repair configure calls = %d, want 1", len(configureCalls))
			}
			if port, _ := configureCalls[0]["port"].(int); port != 25000 {
				t.Fatalf("repair changed listener port: %#v", configureCalls[0])
			}
			if snapshot := localDoH.certs.snapshotPersistent(); !snapshot.valid {
				t.Fatal("renewal did not persist a complete valid root/leaf chain")
			}
			repairedRoot, err := os.ReadFile(filepath.Join(certDir, localDoHRootCertFile))
			if err != nil {
				t.Fatal(err)
			}
			repairedLeaf, err := os.ReadFile(filepath.Join(certDir, localDoHLeafCertFile))
			if err != nil {
				t.Fatal(err)
			}
			if tc.wantRootUnchanged {
				if !bytes.Equal(repairedRoot, initialRoot) {
					t.Fatal("leaf/root-key repair unexpectedly rotated the root CA")
				}
			} else if bytes.Equal(repairedRoot, initialRoot) {
				t.Fatal("missing/corrupt root repair did not replace the root CA")
			}
			if bytes.Equal(repairedLeaf, initialLeaf) {
				t.Fatal("missing/corrupt chain repair did not replace the leaf certificate")
			}
			policyAfter := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath)
			if tc.wantPolicyRewrite {
				if policyAfter[chromePolicyCACertValue] == policyBefore[chromePolicyCACertValue] {
					t.Fatalf("root repair did not update Chrome policy CA: %#v", policyAfter)
				}
				if len(registry.setCalls) <= setCallsBefore {
					t.Fatal("root repair did not rewrite Chrome policy")
				}
			} else {
				if got := len(registry.setCalls); got != setCallsBefore {
					t.Fatalf("leaf/root-key repair rewrote Chrome policy: set calls %d -> %d", setCallsBefore, got)
				}
				if !reflect.DeepEqual(policyAfter, policyBefore) {
					t.Fatalf("leaf/root-key repair changed policy: before=%#v after=%#v", policyBefore, policyAfter)
				}
			}
			status := localDoH.status(AppSettings{LocalDoHEnabled: true, LocalDoHPort: 25000})
			if status == nil || !status.Running || !status.PolicyApplied || status.Error != "" || status.Port != 25000 {
				t.Fatalf("status after repair = %+v", status)
			}
			if _, err := os.Stat(filepath.Join(certDir, localDoHRuntimeDirName)); !errors.Is(err, os.ErrNotExist) {
				t.Fatalf("runtime material remained after repair: %v", err)
			}
		})
	}
}

func TestLocalDoHRenewalMissingPersistedChainPolicyFailureDisablesListenerAndCleansPolicy(t *testing.T) {
	baseDir := t.TempDir()
	registry := newFakeChromePolicyRegistry()
	localDoH := newLocalDoHService(baseDir, registry)
	withTestUserSID(localDoH.policy, testChromePolicyUserSID)
	now := time.Now().UTC().Truncate(time.Second)
	localDoH.certs.now = func() time.Time { return now }
	localDoH.healthCheck = func(context.Context, string, []byte) error { return nil }
	engine := &EngineService{lifecycleGate: make(chan struct{}, 1), localDoH: localDoH}
	var configureCalls []map[string]any
	engine.localDoHConfigure = func(_ context.Context, payload map[string]any) (string, error) {
		copyPayload := map[string]any{}
		for key, value := range payload {
			copyPayload[key] = value
		}
		configureCalls = append(configureCalls, copyPayload)
		if enabled, _ := payload["enabled"].(bool); !enabled {
			return "", nil
		}
		port, _ := payload["port"].(int)
		return localDoHURL(port), nil
	}
	ctx := context.Background()
	_, material, err := localDoH.prepareStart(24000)
	if err != nil {
		t.Fatal(err)
	}
	if err := localDoH.activate(ctx, 24000, localDoHURL(24000), material); err != nil {
		t.Fatal(err)
	}
	certDir := filepath.Join(baseDir, "local_doh")
	if err := os.Remove(filepath.Join(certDir, localDoHRootCertFile)); err != nil {
		t.Fatal(err)
	}
	if snapshot := localDoH.certs.snapshotPersistent(); snapshot.valid {
		t.Fatal("missing persisted root unexpectedly produced a valid rollback snapshot")
	}
	registry.failSet[chromePolicyCACertValue] = errors.New("policy write denied")

	rotated, err := engine.renewLocalDoHIfNeeded(ctx, now)
	if err == nil || rotated {
		t.Fatalf("renewal with missing chain and policy failure = rotated=%t err=%v, want failure", rotated, err)
	}
	for _, want := range []string{"轮换根 CA 后应用 Chrome DNS 策略失败", "持久化证书缺失或不完整", "关闭监听并清理策略"} {
		if !strings.Contains(err.Error(), want) {
			t.Fatalf("renewal fallback error missing %q: %v", want, err)
		}
	}
	if len(configureCalls) != 2 {
		t.Fatalf("configure calls during fallback = %d, want 2 (new cert then disable)", len(configureCalls))
	}
	if enabled, _ := configureCalls[0]["enabled"].(bool); !enabled {
		t.Fatalf("first configure call did not load repaired cert: %#v", configureCalls[0])
	}
	if enabled, _ := configureCalls[1]["enabled"].(bool); enabled {
		t.Fatalf("second configure call did not disable listener: %#v", configureCalls[1])
	}
	if snapshot := registry.snapshot(chromePolicyRootHKCU, chromePolicyRegistryPath); len(snapshot) != 0 {
		t.Fatalf("fallback left Chrome policy values: %#v", snapshot)
	}
	checkChromePolicyStateAbsent(t, baseDir)
	status := localDoH.status(AppSettings{LocalDoHEnabled: true, LocalDoHPort: 24000})
	if status == nil || status.Running || status.PolicyApplied || status.Error == "" {
		t.Fatalf("status after consistency fallback = %+v", status)
	}
	if !strings.Contains(status.Error, "关闭监听并清理策略") {
		t.Fatalf("status error missing fallback summary: %s", status.Error)
	}
	if _, statErr := os.Stat(filepath.Join(certDir, localDoHRuntimeDirName)); !errors.Is(statErr, os.ErrNotExist) {
		t.Fatalf("runtime material remained after fallback: %v", statErr)
	}
}
