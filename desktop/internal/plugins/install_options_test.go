package plugins

import (
	"crypto/ed25519"
	"crypto/rand"
	"crypto/sha256"
	"encoding/base64"
	"encoding/hex"
	"os"
	"path/filepath"
	"testing"
)

func signedPackageDescriptor(t *testing.T, zipPath string, private ed25519.PrivateKey, keyID string) (string, *RepositoryPackageSignature) {
	t.Helper()
	data, err := os.ReadFile(zipPath)
	if err != nil {
		t.Fatalf("read zip: %v", err)
	}
	sum := sha256.Sum256(data)
	digest := hex.EncodeToString(sum[:])
	signature := ed25519.Sign(private, PackageFileSignatureMessage(digest))
	return digest, &RepositoryPackageSignature{
		KeyID:     keyID,
		Algorithm: "ed25519",
		Signature: base64.StdEncoding.EncodeToString(signature),
	}
}

func TestManagerInstallWithOptionsExpectedFieldsAndSignature(t *testing.T) {
	manager := newTestManager(t)
	source := writePluginZip(t, testManifestOptions{ID: "test.options", Version: "1.0.0"})
	if _, err := manager.InstallWithOptions(source, InstallOptions{ExpectedID: "test.other"}); err == nil {
		t.Fatal("expected expected id mismatch rejection")
	}
	if _, err := manager.InstallWithOptions(source, InstallOptions{ExpectedVersion: "9.9.9"}); err == nil {
		t.Fatal("expected expected version mismatch rejection")
	}
	if _, err := manager.InstallWithOptions(source, InstallOptions{ExpectedHostAPI: ">=9.0.0 <10.0.0"}); err == nil {
		t.Fatal("expected incompatible expected host api rejection")
	}
	if _, err := manager.InstallWithOptions(source, InstallOptions{ExpectedHostAPI: ">=1.0.0 <1.5.0"}); err == nil {
		t.Fatal("expected non-equivalent host api rejection")
	}
	public, private, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		t.Fatalf("generate key: %v", err)
	}
	digest, signature := signedPackageDescriptor(t, source, private, "release-key")
	options := InstallOptions{
		ExpectedID:        "test.options",
		ExpectedVersion:   "1.0.0",
		ExpectedHostAPI:   "<2.0.0 >=1.0.0",
		PackageSHA256:     digest,
		DetachedSignature: signature,
	}
	if err := manager.VerifyDetachedSignature(signature, digest); err == nil {
		t.Fatal("expected untrusted detached signature rejection")
	}
	if _, err := manager.InstallWithOptions(source, options); err == nil {
		t.Fatal("expected install to reject untrusted signer")
	}
	if _, err := manager.Get("test.options"); err == nil {
		t.Fatal("failed signature install must not create plugin state")
	}
	if err := manager.TrustKey("release-key", public, "test key"); err != nil {
		t.Fatalf("TrustKey: %v", err)
	}
	if err := manager.VerifyDetachedSignature(signature, digest); err != nil {
		t.Fatalf("VerifyDetachedSignature after trust: %v", err)
	}
	info, err := manager.InstallWithOptions(source, options)
	if err != nil {
		t.Fatalf("InstallWithOptions signed: %v", err)
	}
	if !info.Signed || info.KeyID != "release-key" || info.Manifest.ID != "test.options" {
		t.Fatalf("unexpected signed install info: %+v", info)
	}
	// Reinstall with expected fields is idempotent.
	again, err := manager.InstallWithOptions(source, options)
	if err != nil || again.Digest != info.Digest {
		t.Fatalf("idempotent repository install failed: %+v %v", again, err)
	}
}

func TestManagerRequireSignatureAcceptsDetachedSignature(t *testing.T) {
	root := filepath.Join(t.TempDir(), "plugins")
	manager, err := NewManager(Options{Root: root, RequireSignature: true})
	if err != nil {
		t.Fatalf("NewManager: %v", err)
	}
	t.Cleanup(manager.Close)
	public, private, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		t.Fatalf("generate key: %v", err)
	}
	if err := manager.TrustKey("release-key", public, "required"); err != nil {
		t.Fatalf("TrustKey: %v", err)
	}
	source := writePluginZip(t, testManifestOptions{ID: "test.required", Version: "1.0.0"})
	if _, err := manager.Install(source); err == nil {
		t.Fatal("expected unsigned package rejection when signatures are required")
	}
	digest, signature := signedPackageDescriptor(t, source, private, "release-key")
	info, err := manager.InstallWithOptions(source, InstallOptions{PackageSHA256: digest, DetachedSignature: signature})
	if err != nil {
		t.Fatalf("signed install should satisfy requirement: %v", err)
	}
	if !info.Signed || info.KeyID != "release-key" {
		t.Fatalf("unexpected info: %+v", info)
	}
}

func TestManagerEnabledUpgradePreservesConfigAndRollsBackOnStartupFailure(t *testing.T) {
	manager := newTestManager(t)
	const id = "test.upgrade-rollback"
	if _, err := manager.Install(writePluginZip(t, testManifestOptions{ID: id, Version: "1.0.0"})); err != nil {
		t.Fatalf("install v1: %v", err)
	}
	if _, err := manager.Configure(id, map[string]any{"domain": "kept.example.com"}); err != nil {
		t.Fatalf("configure v1: %v", err)
	}
	enabled, err := manager.Enable(id)
	if err != nil || !enabled.Enabled {
		t.Fatalf("enable v1: %+v %v", enabled, err)
	}
	oldPID := enabled.PID
	// A v2 that fails initialization must roll back to v1 with config and
	// running state intact.
	broken := writePluginZip(t, testManifestOptions{ID: id, Version: "2.0.0", Mode: "init-fail"})
	if _, err := manager.Install(broken); err == nil {
		t.Fatal("expected broken v2 startup failure")
	}
	restored, err := manager.Get(id)
	if err != nil {
		t.Fatalf("Get after rollback: %v", err)
	}
	if restored.Manifest.Version != "1.0.0" || !restored.Enabled || restored.Status != "running" || restored.Config["domain"] != "kept.example.com" {
		t.Fatalf("rollback did not restore v1 state: %+v", restored)
	}
	if _, err := os.Stat(manager.installedPath(id, "2.0.0")); !os.IsNotExist(err) {
		t.Fatalf("broken v2 directory left behind: %v", err)
	}
	if _, err := os.Stat(manager.installedPath(id, "1.0.0")); err != nil {
		t.Fatalf("v1 directory missing after rollback: %v", err)
	}
	if domain, err := hookRules(t, manager, id); err != nil || domain != "kept.example.com" {
		t.Fatalf("restored runtime failed: %q %v", domain, err)
	}
	_ = oldPID
	// A valid v2 upgrade preserves config and keeps the plugin enabled on a new process.
	upgraded, err := manager.Install(writePluginZip(t, testManifestOptions{ID: id, Version: "2.0.0"}))
	if err != nil {
		t.Fatalf("upgrade v2: %v", err)
	}
	if upgraded.Manifest.Version != "2.0.0" || !upgraded.Enabled || upgraded.Status != "running" || upgraded.PID == 0 {
		t.Fatalf("upgrade did not keep plugin running: %+v", upgraded)
	}
	if upgraded.Config["domain"] != "kept.example.com" {
		t.Fatalf("upgrade lost config: %+v", upgraded.Config)
	}
	if domain, err := hookRules(t, manager, id); err != nil || domain != "kept.example.com" {
		t.Fatalf("hook after upgrade failed: %q %v", domain, err)
	}
	// Disabled plugins stay disabled across upgrades.
	if _, err := manager.Disable(id); err != nil {
		t.Fatalf("disable: %v", err)
	}
	if _, err := manager.Install(writePluginZip(t, testManifestOptions{ID: id, Version: "2.1.0"})); err != nil {
		t.Fatalf("upgrade v2.1: %v", err)
	}
	disabled, err := manager.Get(id)
	if err != nil || disabled.Enabled || disabled.Status != "disabled" || disabled.PID != 0 {
		t.Fatalf("disabled plugin was enabled by upgrade: %+v %v", disabled, err)
	}
}
