package plugins

import (
	"crypto/ed25519"
	"crypto/rand"
	"encoding/base64"
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func generateTestKey(t *testing.T) (ed25519.PublicKey, ed25519.PrivateKey) {
	t.Helper()
	public, private, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		t.Fatalf("generate key: %v", err)
	}
	return public, private
}

func signPluginDirectory(t *testing.T, directory, keyID string, private ed25519.PrivateKey) {
	t.Helper()
	files, err := readPackageDirectory(directory)
	if err != nil {
		t.Fatalf("read package directory: %v", err)
	}
	digest := ComputePackageDigest(files)
	document := SignatureDocument{
		Version:   1,
		Algorithm: "ed25519",
		KeyID:     keyID,
		Signature: base64.StdEncoding.EncodeToString(ed25519.Sign(private, SignatureMessage(digest))),
	}
	data, err := json.MarshalIndent(document, "", "  ")
	if err != nil {
		t.Fatalf("marshal signature: %v", err)
	}
	if err := os.WriteFile(filepath.Join(directory, SignatureFileName), data, 0o644); err != nil {
		t.Fatalf("write signature: %v", err)
	}
}

func TestComputePackageDigestIgnoresSignatureAndOrder(t *testing.T) {
	filesA := map[string][]byte{"plugin.json": []byte(`{"a":1}`), "bin/app": []byte("data")}
	filesB := map[string][]byte{"bin/app": []byte("data"), "plugin.json": []byte(`{"a":1}`), SignatureFileName: []byte("signature")}
	if ComputePackageDigest(filesA) != ComputePackageDigest(filesB) {
		t.Fatal("digest must ignore signature.json and map order")
	}
	filesC := map[string][]byte{"plugin.json": []byte(`{"a":2}`), "bin/app": []byte("data")}
	if ComputePackageDigest(filesA) == ComputePackageDigest(filesC) {
		t.Fatal("digest must change when file content changes")
	}
	renamed := map[string][]byte{"plugin.json": []byte(`{"a":1}`), "bin/other": []byte("data")}
	if ComputePackageDigest(filesA) == ComputePackageDigest(renamed) {
		t.Fatal("digest must include relative paths")
	}
}

func TestSignatureVerificationAndRequiredMode(t *testing.T) {
	manager := newTestManager(t)
	public, private := generateTestKey(t)
	keyID := "test-key-1"

	// Unsigned packages are accepted by default and rejected when required.
	unsigned := writePluginZip(t, testManifestOptions{ID: "test.unsigned"})
	info, err := manager.Install(unsigned)
	if err != nil {
		t.Fatalf("install unsigned: %v", err)
	}
	if info.Signed {
		t.Fatal("unsigned package reported as signed")
	}

	requiredManager, err := NewManager(Options{Root: filepath.Join(t.TempDir(), "plugins"), RequireSignature: true})
	if err != nil {
		t.Fatalf("NewManager: %v", err)
	}
	t.Cleanup(requiredManager.Close)
	if _, err := requiredManager.Install(unsigned); err == nil || !strings.Contains(err.Error(), "签名") {
		t.Fatalf("expected unsigned package to be rejected, got %v", err)
	}

	// Signed package with an untrusted key is rejected.
	directory := writePluginDirectory(t, testManifestOptions{ID: "test.signed"})
	signPluginDirectory(t, directory, keyID, private)
	signedZip := zipDirectory(t, directory, nil, nil)
	if _, err := requiredManager.Install(signedZip); err == nil || !strings.Contains(err.Error(), "未被信任") {
		t.Fatalf("expected untrusted key error, got %v", err)
	}

	if err := requiredManager.TrustKey(keyID, public, "test key"); err != nil {
		t.Fatalf("TrustKey: %v", err)
	}
	info, err = requiredManager.Install(signedZip)
	if err != nil {
		t.Fatalf("install signed: %v", err)
	}
	if !info.Signed || info.KeyID != keyID {
		t.Fatalf("signed info mismatch: signed=%t key=%q", info.Signed, info.KeyID)
	}

	// Trust store persists across manager instances.
	reopened, err := NewManager(Options{Root: requiredManager.Root(), RequireSignature: true})
	if err != nil {
		t.Fatalf("reopen manager: %v", err)
	}
	t.Cleanup(reopened.Close)
	keys := reopened.ListTrustedKeys()
	if len(keys) != 1 || keys[0].KeyID != keyID || keys[0].Comment != "test key" {
		t.Fatalf("trusted keys not persisted: %+v", keys)
	}
	if _, err := reopened.Get("test.signed"); err != nil {
		t.Fatalf("plugin state not persisted: %v", err)
	}

	// Tampering invalidates the signature.
	tamperedDirectory := writePluginDirectory(t, testManifestOptions{ID: "test.tampered"})
	signPluginDirectory(t, tamperedDirectory, keyID, private)
	if err := os.WriteFile(filepath.Join(tamperedDirectory, "extra.txt"), []byte("injected"), 0o644); err != nil {
		t.Fatalf("write extra: %v", err)
	}
	tamperedZip := zipDirectory(t, tamperedDirectory, nil, nil)
	if _, err := requiredManager.Install(tamperedZip); err == nil || !strings.Contains(err.Error(), "签名校验失败") {
		t.Fatalf("expected tampered package to fail signature, got %v", err)
	}

	// After untrusting, the same signed package is rejected again.
	if err := requiredManager.UntrustKey(keyID); err != nil {
		t.Fatalf("UntrustKey: %v", err)
	}
	otherManager, err := NewManager(Options{Root: filepath.Join(t.TempDir(), "plugins"), RequireSignature: true})
	if err != nil {
		t.Fatalf("NewManager: %v", err)
	}
	t.Cleanup(otherManager.Close)
	if _, err := otherManager.Install(signedZip); err == nil || !strings.Contains(err.Error(), "未被信任") {
		t.Fatalf("expected untrusted after removal, got %v", err)
	}
}

func TestVerifyPackageSignatureMalformedDocuments(t *testing.T) {
	public, _ := generateTestKey(t)
	files := map[string][]byte{ManifestName: []byte("{}")}
	digest := ComputePackageDigest(files)
	keys := map[string]ed25519.PublicKey{"k1": public}
	cases := map[string]string{
		"invalid json":        `{`,
		"unknown field":       `{"version":1,"algorithm":"ed25519","key_id":"k1","signature":"AAAA","extra":true}`,
		"wrong version":       `{"version":2,"algorithm":"ed25519","key_id":"k1","signature":"AAAA"}`,
		"wrong algorithm":     `{"version":1,"algorithm":"rsa","key_id":"k1","signature":"AAAA"}`,
		"bad key id":          `{"version":1,"algorithm":"ed25519","key_id":"../bad","signature":"AAAA"}`,
		"bad base64":          `{"version":1,"algorithm":"ed25519","key_id":"k1","signature":"%%%"}`,
		"wrong signature len": `{"version":1,"algorithm":"ed25519","key_id":"k1","signature":"AAAA"}`,
	}
	for name, raw := range cases {
		t.Run(name, func(t *testing.T) {
			copyFiles := map[string][]byte{ManifestName: files[ManifestName], SignatureFileName: []byte(raw)}
			_, present, err := VerifyPackageSignature(copyFiles, digest, keys)
			if !present || err == nil {
				t.Fatalf("expected malformed signature to fail, present=%t err=%v", present, err)
			}
		})
	}
	_, present, err := VerifyPackageSignature(files, digest, keys)
	if present || err != nil {
		t.Fatalf("unsigned package should report present=false err=nil, got %t %v", present, err)
	}
}
