package services

import (
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/sha256"
	"crypto/x509"
	"crypto/x509/pkix"
	"encoding/hex"
	"encoding/pem"
	"errors"
	"fmt"
	"math/big"
	"net"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"time"
)

const (
	localDoHRootValidity    = 5 * 365 * 24 * time.Hour
	localDoHLeafValidity    = 90 * 24 * time.Hour
	localDoHRootRotateEarly = 30 * 24 * time.Hour
	localDoHLeafRotateEarly = 14 * 24 * time.Hour

	localDoHRootCertFile    = "root_ca.der"
	localDoHRootKeyFile     = "root_ca_key.dpapi"
	localDoHLeafCertFile    = "leaf_cert.pem"
	localDoHLeafKeyFile     = "leaf_key.dpapi"
	localDoHRuntimeDirName  = "runtime"
	localDoHRuntimeCertFile = "leaf_cert.pem"
	localDoHRuntimeKeyFile  = "leaf_key.pem"
)

// localDoHMaterial carries the paths and trust anchor the engine needs for one
// start. The runtime key file is short-lived and removed once the engine has
// loaded it.
type localDoHMaterial struct {
	CertFile        string
	KeyFile         string
	CADER           []byte
	CAFingerprint   string
	LeafFingerprint string
	LeafNotAfter    time.Time
}

// localDoHCertManager owns the per-install private root CA and leaf
// certificate for the loopback DoH endpoint. Persistent private keys are
// DPAPI-protected and every persistent file gets a current-user-only ACL.
type localDoHCertManager struct {
	mu      sync.Mutex
	dir     string
	now     func() time.Time
	protect func([]byte, bool) ([]byte, error)
}

func newLocalDoHCertManager(baseDir string) *localDoHCertManager {
	return &localDoHCertManager{
		dir:     filepath.Join(baseDir, "local_doh"),
		now:     time.Now,
		protect: protectLocalDoHSecret,
	}
}

// rootCertPath is the DER root CA file users import manually into their
// browser or OS trust store.
func (m *localDoHCertManager) rootCertPath() string {
	return filepath.Join(m.dir, localDoHRootCertFile)
}

func (m *localDoHCertManager) Ensure() (localDoHMaterial, error) {
	m.mu.Lock()
	defer m.mu.Unlock()
	if err := os.MkdirAll(m.dir, 0o700); err != nil {
		return localDoHMaterial{}, fmt.Errorf("创建本地 DoH 证书目录失败：%w", err)
	}
	if err := secureLocalDoHPath(m.dir, false); err != nil {
		return localDoHMaterial{}, fmt.Errorf("保护本地 DoH 证书目录失败：%w", err)
	}
	now := m.now()
	caCert, caKey, err := m.loadOrCreateRoot(now)
	if err != nil {
		return localDoHMaterial{}, err
	}
	leafCert, leafKey, err := m.loadOrCreateLeaf(now, caCert, caKey)
	if err != nil {
		return localDoHMaterial{}, err
	}
	return m.materializeRuntime(leafCert, leafKey, caCert)
}

func (m *localDoHCertManager) CleanupRuntime() error {
	m.mu.Lock()
	defer m.mu.Unlock()
	return os.RemoveAll(filepath.Join(m.dir, localDoHRuntimeDirName))
}

// rotationStatus reports whether the persisted root/leaf chain needs renewal
// at now, together with the currently persisted certificate fingerprints.
// Missing, unreadable, mismatched or soon-expiring material needs rotation.
func (m *localDoHCertManager) rotationStatus(now time.Time) (bool, string, string) {
	m.mu.Lock()
	defer m.mu.Unlock()
	caData, err := os.ReadFile(filepath.Join(m.dir, localDoHRootCertFile))
	if err != nil {
		return true, "", ""
	}
	ca, err := x509.ParseCertificate(caData)
	if err != nil {
		return true, "", ""
	}
	caHash := sha256.Sum256(ca.Raw)
	caFingerprint := hex.EncodeToString(caHash[:])
	if !validLocalDoHRoot(now, ca) {
		return true, caFingerprint, ""
	}
	caKey, err := m.readPrivateKey(filepath.Join(m.dir, localDoHRootKeyFile))
	if err != nil || !privateKeyMatches(ca, caKey) {
		return true, caFingerprint, ""
	}
	leafData, err := os.ReadFile(filepath.Join(m.dir, localDoHLeafCertFile))
	if err != nil {
		return true, caFingerprint, ""
	}
	block, _ := pem.Decode(leafData)
	if block == nil || block.Type != "CERTIFICATE" {
		return true, caFingerprint, ""
	}
	leaf, err := x509.ParseCertificate(block.Bytes)
	if err != nil {
		return true, caFingerprint, ""
	}
	leafHash := sha256.Sum256(leaf.Raw)
	leafFingerprint := hex.EncodeToString(leafHash[:])
	if !validLocalDoHLeaf(now, leaf, ca) {
		return true, caFingerprint, leafFingerprint
	}
	leafKey, err := m.readPrivateKey(filepath.Join(m.dir, localDoHLeafKeyFile))
	if err != nil || !privateKeyMatches(leaf, leafKey) {
		return true, caFingerprint, leafFingerprint
	}
	return false, caFingerprint, leafFingerprint
}

func (m *localDoHCertManager) RemoveAll() error {
	m.mu.Lock()
	defer m.mu.Unlock()
	return os.RemoveAll(m.dir)
}

var localDoHPersistentFiles = []struct {
	name string
	mode os.FileMode
}{
	{localDoHRootCertFile, 0o644},
	{localDoHRootKeyFile, 0o600},
	{localDoHLeafCertFile, 0o644},
	{localDoHLeafKeyFile, 0o600},
}

type localDoHPersistedSnapshot struct {
	files map[string][]byte
	valid bool
}

// snapshotPersistent captures a complete, structurally valid persistent
// root/leaf chain before a renewal mutates it so a failed renewal can restore
// the exact certificate the running listener was serving. Missing or
// unreadable material yields an invalid snapshot: renewal still proceeds to
// repair the chain, and falls back to stopping the listener and removing
// generated certificates if that repair cannot be applied atomically.
func (m *localDoHCertManager) snapshotPersistent() localDoHPersistedSnapshot {
	m.mu.Lock()
	defer m.mu.Unlock()
	snapshot := localDoHPersistedSnapshot{files: make(map[string][]byte, len(localDoHPersistentFiles))}
	for _, file := range localDoHPersistentFiles {
		data, err := os.ReadFile(filepath.Join(m.dir, file.name))
		if err != nil {
			return localDoHPersistedSnapshot{}
		}
		snapshot.files[file.name] = data
	}
	if !m.validPersistentSnapshotLocked(snapshot) {
		return localDoHPersistedSnapshot{}
	}
	snapshot.valid = true
	return snapshot
}

func (m *localDoHCertManager) validPersistentSnapshotLocked(snapshot localDoHPersistedSnapshot) bool {
	caData, ok := snapshot.files[localDoHRootCertFile]
	if !ok {
		return false
	}
	ca, err := x509.ParseCertificate(caData)
	if err != nil || !ca.IsCA || !ca.BasicConstraintsValid || ca.KeyUsage&x509.KeyUsageCertSign == 0 {
		return false
	}
	rootKeyData, ok := snapshot.files[localDoHRootKeyFile]
	if !ok {
		return false
	}
	rootKey, err := m.decryptPrivateKey(rootKeyData)
	if err != nil || !privateKeyMatches(ca, rootKey) {
		return false
	}
	leafData, ok := snapshot.files[localDoHLeafCertFile]
	if !ok {
		return false
	}
	block, _ := pem.Decode(leafData)
	if block == nil || block.Type != "CERTIFICATE" {
		return false
	}
	leaf, err := x509.ParseCertificate(block.Bytes)
	if err != nil || leaf.IsCA || leaf.CheckSignatureFrom(ca) != nil {
		return false
	}
	leafKeyData, ok := snapshot.files[localDoHLeafKeyFile]
	if !ok {
		return false
	}
	leafKey, err := m.decryptPrivateKey(leafKeyData)
	if err != nil || !privateKeyMatches(leaf, leafKey) {
		return false
	}
	return true
}

func (m *localDoHCertManager) restorePersistent(snapshot localDoHPersistedSnapshot) error {
	m.mu.Lock()
	defer m.mu.Unlock()
	if !snapshot.valid {
		return errors.New("没有可回滚的有效本地 DoH 证书快照")
	}
	if err := os.MkdirAll(m.dir, 0o700); err != nil {
		return fmt.Errorf("创建本地 DoH 证书目录失败：%w", err)
	}
	if err := secureLocalDoHPath(m.dir, false); err != nil {
		return fmt.Errorf("保护本地 DoH 证书目录失败：%w", err)
	}
	var restoreErrors []error
	for _, file := range localDoHPersistentFiles {
		data, ok := snapshot.files[file.name]
		if !ok {
			restoreErrors = append(restoreErrors, fmt.Errorf("证书快照缺少 %s", file.name))
			continue
		}
		if err := m.writeProtectedFile(filepath.Join(m.dir, file.name), data, file.mode, false); err != nil {
			restoreErrors = append(restoreErrors, fmt.Errorf("恢复本地 DoH 证书 %s 失败：%w", file.name, err))
		}
	}
	return errors.Join(restoreErrors...)
}

// MaterializePersisted writes runtime files for the currently persisted chain
// without rotating near-expiry certificates. Renewal rollback uses it to
// reload the exact certificate the previous listener was serving.
func (m *localDoHCertManager) MaterializePersisted() (localDoHMaterial, error) {
	m.mu.Lock()
	defer m.mu.Unlock()
	caData, err := os.ReadFile(filepath.Join(m.dir, localDoHRootCertFile))
	if err != nil {
		return localDoHMaterial{}, fmt.Errorf("读取本地 DoH 根证书失败：%w", err)
	}
	ca, err := x509.ParseCertificate(caData)
	if err != nil {
		return localDoHMaterial{}, fmt.Errorf("解析本地 DoH 根证书失败：%w", err)
	}
	leafData, err := os.ReadFile(filepath.Join(m.dir, localDoHLeafCertFile))
	if err != nil {
		return localDoHMaterial{}, fmt.Errorf("读取本地 DoH 叶证书失败：%w", err)
	}
	block, _ := pem.Decode(leafData)
	if block == nil || block.Type != "CERTIFICATE" {
		return localDoHMaterial{}, errors.New("本地 DoH 叶证书不是有效 PEM")
	}
	leaf, err := x509.ParseCertificate(block.Bytes)
	if err != nil {
		return localDoHMaterial{}, fmt.Errorf("解析本地 DoH 叶证书失败：%w", err)
	}
	leafKey, err := m.readPrivateKey(filepath.Join(m.dir, localDoHLeafKeyFile))
	if err != nil {
		return localDoHMaterial{}, fmt.Errorf("读取本地 DoH 叶私钥失败：%w", err)
	}
	if !privateKeyMatches(leaf, leafKey) || leaf.CheckSignatureFrom(ca) != nil {
		return localDoHMaterial{}, errors.New("本地 DoH 叶证书与私钥或根 CA 不匹配")
	}
	return m.materializeRuntime(leaf, leafKey, ca)
}

func (m *localDoHCertManager) loadOrCreateRoot(now time.Time) (*x509.Certificate, *ecdsa.PrivateKey, error) {
	certPath := filepath.Join(m.dir, localDoHRootCertFile)
	keyPath := filepath.Join(m.dir, localDoHRootKeyFile)
	der, readErr := os.ReadFile(certPath)
	if readErr == nil {
		if ca, err := x509.ParseCertificate(der); err == nil && validLocalDoHRoot(now, ca) {
			if key, err := m.readPrivateKey(keyPath); err == nil && privateKeyMatches(ca, key) {
				return ca, key, nil
			}
		}
	}
	ca, key, der, err := generateLocalDoHRoot(now)
	if err != nil {
		return nil, nil, err
	}
	keyDER, err := x509.MarshalPKCS8PrivateKey(key)
	if err != nil {
		return nil, nil, fmt.Errorf("编码本地 DoH 根密钥失败：%w", err)
	}
	protectedKey, err := m.protect(keyDER, true)
	if err != nil {
		return nil, nil, fmt.Errorf("加密本地 DoH 根密钥失败：%w", err)
	}
	for _, stale := range []string{localDoHLeafCertFile, localDoHLeafKeyFile} {
		_ = os.Remove(filepath.Join(m.dir, stale))
	}
	if err := m.writeProtectedFile(certPath, der, 0o644, false); err != nil {
		return nil, nil, fmt.Errorf("保存本地 DoH 根证书失败：%w", err)
	}
	if err := m.writeProtectedFile(keyPath, protectedKey, 0o600, false); err != nil {
		return nil, nil, fmt.Errorf("保存本地 DoH 根密钥失败：%w", err)
	}
	return ca, key, nil
}

func (m *localDoHCertManager) loadOrCreateLeaf(now time.Time, ca *x509.Certificate, caKey *ecdsa.PrivateKey) (*x509.Certificate, *ecdsa.PrivateKey, error) {
	certPath := filepath.Join(m.dir, localDoHLeafCertFile)
	keyPath := filepath.Join(m.dir, localDoHLeafKeyFile)
	if data, err := os.ReadFile(certPath); err == nil {
		if block, _ := pem.Decode(data); block != nil && block.Type == "CERTIFICATE" {
			if leaf, err := x509.ParseCertificate(block.Bytes); err == nil &&
				validLocalDoHLeaf(now, leaf, ca) {
				if key, err := m.readPrivateKey(keyPath); err == nil &&
					privateKeyMatches(leaf, key) && leaf.CheckSignatureFrom(ca) == nil {
					return leaf, key, nil
				}
			}
		}
	}
	leaf, key, der, err := generateLocalDoHLeaf(now, ca, caKey)
	if err != nil {
		return nil, nil, err
	}
	keyDER, err := x509.MarshalPKCS8PrivateKey(key)
	if err != nil {
		return nil, nil, fmt.Errorf("编码本地 DoH 叶密钥失败：%w", err)
	}
	protectedKey, err := m.protect(keyDER, true)
	if err != nil {
		return nil, nil, fmt.Errorf("加密本地 DoH 叶密钥失败：%w", err)
	}
	certPEM := pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: der})
	if err := m.writeProtectedFile(certPath, certPEM, 0o644, false); err != nil {
		return nil, nil, fmt.Errorf("保存本地 DoH 叶证书失败：%w", err)
	}
	if err := m.writeProtectedFile(keyPath, protectedKey, 0o600, false); err != nil {
		return nil, nil, fmt.Errorf("保存本地 DoH 叶密钥失败：%w", err)
	}
	return leaf, key, nil
}

func (m *localDoHCertManager) materializeRuntime(leaf *x509.Certificate, key *ecdsa.PrivateKey, ca *x509.Certificate) (localDoHMaterial, error) {
	runtimeDir := filepath.Join(m.dir, localDoHRuntimeDirName)
	if err := os.MkdirAll(runtimeDir, 0o700); err != nil {
		return localDoHMaterial{}, fmt.Errorf("创建本地 DoH 运行目录失败：%w", err)
	}
	if err := secureLocalDoHPath(runtimeDir, true); err != nil {
		return localDoHMaterial{}, fmt.Errorf("保护本地 DoH 运行目录失败：%w", err)
	}
	keyDER, err := x509.MarshalPKCS8PrivateKey(key)
	if err != nil {
		return localDoHMaterial{}, fmt.Errorf("编码本地 DoH 运行密钥失败：%w", err)
	}
	certPEM := pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: leaf.Raw})
	keyPEM := pem.EncodeToMemory(&pem.Block{Type: "PRIVATE KEY", Bytes: keyDER})
	certFile := filepath.Join(runtimeDir, localDoHRuntimeCertFile)
	keyFile := filepath.Join(runtimeDir, localDoHRuntimeKeyFile)
	if err := m.writeProtectedFile(certFile, certPEM, 0o600, true); err != nil {
		return localDoHMaterial{}, fmt.Errorf("写入本地 DoH 运行证书失败：%w", err)
	}
	if err := m.writeProtectedFile(keyFile, keyPEM, 0o600, true); err != nil {
		_ = os.Remove(certFile)
		return localDoHMaterial{}, fmt.Errorf("写入本地 DoH 运行密钥失败：%w", err)
	}
	caFingerprint := sha256.Sum256(ca.Raw)
	leafFingerprint := sha256.Sum256(leaf.Raw)
	return localDoHMaterial{
		CertFile:        certFile,
		KeyFile:         keyFile,
		CADER:           append([]byte(nil), ca.Raw...),
		CAFingerprint:   hex.EncodeToString(caFingerprint[:]),
		LeafFingerprint: hex.EncodeToString(leafFingerprint[:]),
		LeafNotAfter:    leaf.NotAfter,
	}, nil
}

func (m *localDoHCertManager) readPrivateKey(path string) (*ecdsa.PrivateKey, error) {
	data, err := os.ReadFile(path)
	if err != nil {
		return nil, err
	}
	return m.decryptPrivateKey(data)
}

func (m *localDoHCertManager) decryptPrivateKey(data []byte) (*ecdsa.PrivateKey, error) {
	plain, err := m.protect(data, false)
	if err != nil {
		return nil, err
	}
	key, err := x509.ParsePKCS8PrivateKey(plain)
	if err != nil {
		return nil, err
	}
	ecdsaKey, ok := key.(*ecdsa.PrivateKey)
	if !ok {
		return nil, errors.New("local DoH key is not ECDSA")
	}
	return ecdsaKey, nil
}

func (m *localDoHCertManager) writeProtectedFile(path string, data []byte, mode os.FileMode, allowSystem bool) error {
	if err := atomicWriteFile(path, data, mode); err != nil {
		return err
	}
	return secureLocalDoHPath(path, allowSystem)
}

func generateLocalDoHRoot(now time.Time) (*x509.Certificate, *ecdsa.PrivateKey, []byte, error) {
	key, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		return nil, nil, nil, fmt.Errorf("生成本地 DoH 根密钥失败：%w", err)
	}
	serial, err := randomSerial()
	if err != nil {
		return nil, nil, nil, err
	}
	template := &x509.Certificate{
		SerialNumber:          serial,
		Subject:               pkix.Name{CommonName: "LinkPilot Local DoH Root CA", Organization: []string{"LinkPilot"}},
		NotBefore:             now.Add(-5 * time.Minute),
		NotAfter:              now.Add(localDoHRootValidity),
		KeyUsage:              x509.KeyUsageCertSign | x509.KeyUsageCRLSign,
		BasicConstraintsValid: true,
		IsCA:                  true,
		MaxPathLen:            0,
		MaxPathLenZero:        true,
	}
	der, err := x509.CreateCertificate(rand.Reader, template, template, &key.PublicKey, key)
	if err != nil {
		return nil, nil, nil, fmt.Errorf("生成本地 DoH 根证书失败：%w", err)
	}
	cert, err := x509.ParseCertificate(der)
	if err != nil {
		return nil, nil, nil, err
	}
	return cert, key, der, nil
}

func generateLocalDoHLeaf(now time.Time, ca *x509.Certificate, caKey *ecdsa.PrivateKey) (*x509.Certificate, *ecdsa.PrivateKey, []byte, error) {
	key, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		return nil, nil, nil, fmt.Errorf("生成本地 DoH 叶密钥失败：%w", err)
	}
	serial, err := randomSerial()
	if err != nil {
		return nil, nil, nil, err
	}
	template := &x509.Certificate{
		SerialNumber:          serial,
		Subject:               pkix.Name{CommonName: "LinkPilot Local DoH (127.0.0.1)", Organization: []string{"LinkPilot"}},
		NotBefore:             now.Add(-5 * time.Minute),
		NotAfter:              now.Add(localDoHLeafValidity),
		KeyUsage:              x509.KeyUsageDigitalSignature,
		ExtKeyUsage:           []x509.ExtKeyUsage{x509.ExtKeyUsageServerAuth},
		BasicConstraintsValid: true,
		IsCA:                  false,
		DNSNames:              []string{"localhost"},
		IPAddresses:           []net.IP{net.ParseIP("127.0.0.1")},
	}
	der, err := x509.CreateCertificate(rand.Reader, template, ca, &key.PublicKey, caKey)
	if err != nil {
		return nil, nil, nil, fmt.Errorf("生成本地 DoH 叶证书失败：%w", err)
	}
	cert, err := x509.ParseCertificate(der)
	if err != nil {
		return nil, nil, nil, err
	}
	return cert, key, der, nil
}

func randomSerial() (*big.Int, error) {
	serial, err := rand.Int(rand.Reader, new(big.Int).Lsh(big.NewInt(1), 128))
	if err != nil {
		return nil, fmt.Errorf("生成证书序列号失败：%w", err)
	}
	return serial, nil
}

func validLocalDoHRoot(now time.Time, ca *x509.Certificate) bool {
	if ca == nil || !ca.IsCA || !ca.BasicConstraintsValid || ca.KeyUsage&x509.KeyUsageCertSign == 0 {
		return false
	}
	if now.Add(5 * time.Minute).Before(ca.NotBefore) {
		return false
	}
	return now.Add(localDoHRootRotateEarly).Before(ca.NotAfter)
}

func validLocalDoHLeaf(now time.Time, leaf *x509.Certificate, ca *x509.Certificate) bool {
	if leaf == nil || ca == nil || leaf.IsCA {
		return false
	}
	if now.Add(5*time.Minute).Before(leaf.NotBefore) || !now.Add(localDoHLeafRotateEarly).Before(leaf.NotAfter) {
		return false
	}
	if leaf.KeyUsage&x509.KeyUsageDigitalSignature == 0 {
		return false
	}
	serverAuth := false
	for _, usage := range leaf.ExtKeyUsage {
		if usage == x509.ExtKeyUsageServerAuth {
			serverAuth = true
			break
		}
	}
	if !serverAuth {
		return false
	}
	hasIP := false
	for _, ip := range leaf.IPAddresses {
		if ip.Equal(net.ParseIP("127.0.0.1")) {
			hasIP = true
			break
		}
	}
	hasDNS := false
	for _, name := range leaf.DNSNames {
		if strings.EqualFold(name, "localhost") {
			hasDNS = true
			break
		}
	}
	return hasIP && hasDNS && leaf.CheckSignatureFrom(ca) == nil
}

func privateKeyMatches(cert *x509.Certificate, key *ecdsa.PrivateKey) bool {
	if cert == nil || key == nil {
		return false
	}
	publicKey, ok := cert.PublicKey.(*ecdsa.PublicKey)
	return ok && publicKey.Equal(&key.PublicKey)
}
