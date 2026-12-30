package proxy

import (
	"context"
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/tls"
	"crypto/x509"
	"crypto/x509/pkix"
	"encoding/json"
	"encoding/pem"
	"math/big"
	"net"
	"os"
	"path/filepath"
	"strconv"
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

func proxyDoHCertificateSerial(t *testing.T, certFile string) *big.Int {
	t.Helper()
	data, err := os.ReadFile(certFile)
	if err != nil {
		t.Fatal(err)
	}
	block, _ := pem.Decode(data)
	if block == nil {
		t.Fatal("certificate PEM is invalid")
	}
	certificate, err := x509.ParseCertificate(block.Bytes)
	if err != nil {
		t.Fatal(err)
	}
	return certificate.SerialNumber
}

func proxyDoHPeerSerial(t *testing.T, address string) *big.Int {
	t.Helper()
	dialer := &net.Dialer{Timeout: time.Second}
	connection, err := tls.DialWithDialer(dialer, "tcp", address, &tls.Config{InsecureSkipVerify: true}) //nolint:gosec // loopback test certificate
	if err != nil {
		t.Fatalf("TLS dial %s: %v", address, err)
	}
	defer connection.Close()
	state := connection.ConnectionState()
	if len(state.PeerCertificates) == 0 {
		t.Fatal("TLS handshake reported no peer certificate")
	}
	return state.PeerCertificates[0].SerialNumber
}

func reserveProxyTestPort(t *testing.T) (int, string) {
	t.Helper()
	listener, err := net.Listen("tcp4", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	address := listener.Addr().String()
	port := listener.Addr().(*net.TCPAddr).Port
	if err := listener.Close(); err != nil {
		t.Fatal(err)
	}
	return port, address
}

func TestProxyConfigureLocalDoHHotAppliesWhileRunning(t *testing.T) {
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
	if _, err := server.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
		defer cancel()
		_ = server.Stop(ctx)
	})
	initial := server.Endpoints().LocalDoH
	if !strings.HasPrefix(initial, "https://127.0.0.1:") {
		t.Fatalf("initial endpoint = %q", initial)
	}
	initialAddr := strings.TrimPrefix(strings.TrimSuffix(initial, "/dns-query"), "https://")
	_, portText, err := net.SplitHostPort(initialAddr)
	if err != nil {
		t.Fatal(err)
	}
	initialPortNumber, err := strconv.Atoi(portText)
	if err != nil {
		t.Fatal(err)
	}

	// Same-port configuration reloads the certificate atomically.
	secondCert, secondKey := writeProxyDoHCertificate(t)
	firstSerial := proxyDoHCertificateSerial(t, certFile)
	secondSerial := proxyDoHCertificateSerial(t, secondCert)
	reloaded, err := server.ConfigureLocalDoH(&dns.DoHConfig{Port: initialPortNumber, CertFile: secondCert, KeyFile: secondKey})
	if err != nil {
		t.Fatal(err)
	}
	if reloaded != initial || server.Endpoints().LocalDoH != initial {
		t.Fatalf("reload endpoint = %q / %q, want %q", reloaded, server.Endpoints().LocalDoH, initial)
	}
	if got := proxyDoHPeerSerial(t, initialAddr); got.Cmp(secondSerial) != 0 || secondSerial.Cmp(firstSerial) == 0 {
		t.Fatalf("serial after same-port reload = %s, want %s (initial %s)", got, secondSerial, firstSerial)
	}

	// A port change binds the new endpoint and releases the previous one.
	nextPort, nextAddr := reserveProxyTestPort(t)
	changed, err := server.ConfigureLocalDoH(&dns.DoHConfig{Port: nextPort, CertFile: secondCert, KeyFile: secondKey})
	if err != nil {
		t.Fatal(err)
	}
	wantChanged := "https://" + nextAddr + "/dns-query"
	if changed != wantChanged || server.Endpoints().LocalDoH != wantChanged {
		t.Fatalf("changed endpoint = %q / %q, want %q", changed, server.Endpoints().LocalDoH, wantChanged)
	}
	if connection, err := net.DialTimeout("tcp", initialAddr, 300*time.Millisecond); err == nil {
		_ = connection.Close()
		t.Fatalf("old local DoH address %s still accepts connections", initialAddr)
	}
	if got := proxyDoHPeerSerial(t, nextAddr); got.Cmp(secondSerial) != 0 {
		t.Fatalf("serial on new port = %s, want %s", got, secondSerial)
	}

	// A bind failure preserves the current listener and endpoint.
	blocker, err := net.Listen("tcp4", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	blockedPort := blocker.Addr().(*net.TCPAddr).Port
	err = func() error {
		defer blocker.Close()
		_, err := server.ConfigureLocalDoH(&dns.DoHConfig{Port: blockedPort, CertFile: secondCert, KeyFile: secondKey})
		return err
	}()
	if err == nil {
		t.Fatal("configure to an occupied port unexpectedly succeeded")
	}
	if server.Endpoints().LocalDoH != wantChanged {
		t.Fatalf("endpoint after failed port change = %q, want %q", server.Endpoints().LocalDoH, wantChanged)
	}
	if got := proxyDoHPeerSerial(t, nextAddr); got.Cmp(secondSerial) != 0 {
		t.Fatalf("serial after failed port change = %s, want %s", got, secondSerial)
	}

	// Disabling closes the listener but leaves the engine running.
	disabled, err := server.ConfigureLocalDoH(nil)
	if err != nil || disabled != "" {
		t.Fatalf("disable result = %q, %v", disabled, err)
	}
	if server.Endpoints().LocalDoH != "" || !server.Running() {
		t.Fatalf("after disable endpoints=%+v running=%v", server.Endpoints(), server.Running())
	}
	if connection, err := net.DialTimeout("tcp", nextAddr, 300*time.Millisecond); err == nil {
		_ = connection.Close()
		t.Fatalf("disabled local DoH address %s still accepts connections", nextAddr)
	}

	// Re-enabling with port 0 binds a fresh endpoint.
	reenabled, err := server.ConfigureLocalDoH(&dns.DoHConfig{Port: 0, CertFile: secondCert, KeyFile: secondKey})
	if err != nil {
		t.Fatal(err)
	}
	if !strings.HasPrefix(reenabled, "https://127.0.0.1:") || server.Endpoints().LocalDoH != reenabled {
		t.Fatalf("re-enabled endpoint = %q / %q", reenabled, server.Endpoints().LocalDoH)
	}
}
