package proxy

import (
	"context"
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/x509"
	"crypto/x509/pkix"
	"encoding/json"
	"encoding/pem"
	"math/big"
	"net"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/LONGHEIHEI/LinkPilot/engine/internal/dns"
)

func writeProxyDoHCertificate(t *testing.T) (string, string) {
	t.Helper()
	key, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	serial, err := rand.Int(rand.Reader, new(big.Int).Lsh(big.NewInt(1), 120))
	if err != nil {
		t.Fatal(err)
	}
	template := &x509.Certificate{
		SerialNumber:          serial,
		Subject:               pkix.Name{CommonName: "LinkPilot proxy DoH test"},
		NotBefore:             time.Now().Add(-time.Hour),
		NotAfter:              time.Now().Add(time.Hour),
		KeyUsage:              x509.KeyUsageDigitalSignature,
		ExtKeyUsage:           []x509.ExtKeyUsage{x509.ExtKeyUsageServerAuth},
		BasicConstraintsValid: true,
		DNSNames:              []string{"localhost"},
		IPAddresses:           []net.IP{net.ParseIP("127.0.0.1")},
	}
	der, err := x509.CreateCertificate(rand.Reader, template, template, &key.PublicKey, key)
	if err != nil {
		t.Fatal(err)
	}
	keyDER, err := x509.MarshalECPrivateKey(key)
	if err != nil {
		t.Fatal(err)
	}
	dir := t.TempDir()
	certFile := filepath.Join(dir, "cert.pem")
	keyFile := filepath.Join(dir, "key.pem")
	if err := os.WriteFile(certFile, pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: der}), 0o600); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(keyFile, pem.EncodeToMemory(&pem.Block{Type: "EC PRIVATE KEY", Bytes: keyDER}), 0o600); err != nil {
		t.Fatal(err)
	}
	return certFile, keyFile
}

func TestNormalizeConfigValidatesLocalDoH(t *testing.T) {
	certFile, keyFile := writeProxyDoHCertificate(t)
	base := Config{
		SOCKSPort: 10800,
		HTTPPort:  10801,
		Adapters:  []Adapter{{Name: "loopback", SourceIP: "127.0.0.1"}},
	}
	config := base
	config.LocalDoH = &dns.DoHConfig{Port: 20853, CertFile: certFile, KeyFile: keyFile}
	normalized, err := normalizeConfig(config)
	if err != nil {
		t.Fatal(err)
	}
	if normalized.LocalDoH == nil || normalized.LocalDoH.ListenHost != "127.0.0.1" {
		t.Fatalf("normalized LocalDoH = %+v", normalized.LocalDoH)
	}
	for _, port := range []int{10800, 10801} {
		config := base
		config.LocalDoH = &dns.DoHConfig{Port: port, CertFile: certFile, KeyFile: keyFile}
		if _, err := normalizeConfig(config); err == nil {
			t.Errorf("port collision %d unexpectedly accepted", port)
		}
	}
	config = base
	config.LocalDoH = &dns.DoHConfig{ListenHost: "0.0.0.0", CertFile: certFile, KeyFile: keyFile}
	if _, err := normalizeConfig(config); err == nil {
		t.Fatal("non-loopback local DoH unexpectedly accepted")
	}
}

func TestProxyStartReportsAndStopsLocalDoH(t *testing.T) {
	certFile, keyFile := writeProxyDoHCertificate(t)
	server, err := New(Config{
		SOCKSPort:      0,
		HTTPPort:       0,
		Adapters:       []Adapter{{Name: "loopback", SourceIP: "127.0.0.1"}},
		DNS:            dns.Config{Policy: dns.PolicyOff, Strict: true, QueryTimeout: time.Second},
		LocalDoH:       &dns.DoHConfig{Port: 0, CertFile: certFile, KeyFile: keyFile},
		ConnectTimeout: time.Second,
	})
	if err != nil {
		t.Fatal(err)
	}
	endpoints, err := server.Start()
	if err != nil {
		t.Fatal(err)
	}
	if !strings.HasPrefix(endpoints.LocalDoH, "https://127.0.0.1:") || !strings.HasSuffix(endpoints.LocalDoH, "/dns-query") {
		t.Fatalf("LocalDoH endpoint = %q", endpoints.LocalDoH)
	}
	raw, err := json.Marshal(endpoints)
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(raw), `"local_doh":"`+endpoints.LocalDoH+`"`) {
		t.Fatalf("endpoints JSON missing local_doh: %s", raw)
	}
	address := strings.TrimPrefix(strings.TrimSuffix(endpoints.LocalDoH, "/dns-query"), "https://")
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	if err := server.Stop(ctx); err != nil {
		t.Fatal(err)
	}
	listener, err := net.Listen("tcp4", address)
	if err != nil {
		t.Fatalf("local DoH port was not released: %v", err)
	}
	_ = listener.Close()
}
