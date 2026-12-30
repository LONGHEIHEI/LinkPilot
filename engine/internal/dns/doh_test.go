package dns

import (
	"bytes"
	"context"
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/tls"
	"crypto/x509"
	"crypto/x509/pkix"
	"encoding/base64"
	"encoding/binary"
	"encoding/pem"
	"io"
	"math/big"
	"net"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"sync/atomic"
	"testing"
	"time"
)

func writeDoHTestCertificate(t *testing.T) (certFile, keyFile string, roots *x509.CertPool) {
	t.Helper()
	key, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	serial, err := rand.Int(rand.Reader, new(big.Int).Lsh(big.NewInt(1), 120))
	if err != nil {
		t.Fatal(err)
	}
	now := time.Now()
	template := &x509.Certificate{
		SerialNumber:          serial,
		Subject:               pkix.Name{CommonName: "LinkPilot local DoH test"},
		NotBefore:             now.Add(-time.Hour),
		NotAfter:              now.Add(24 * time.Hour),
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
	certFile = filepath.Join(dir, "leaf.pem")
	keyFile = filepath.Join(dir, "leaf.key")
	if err := os.WriteFile(certFile, pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: der}), 0o600); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(keyFile, pem.EncodeToMemory(&pem.Block{Type: "EC PRIVATE KEY", Bytes: keyDER}), 0o600); err != nil {
		t.Fatal(err)
	}
	certificate, err := x509.ParseCertificate(der)
	if err != nil {
		t.Fatal(err)
	}
	roots = x509.NewCertPool()
	roots.AddCert(certificate)
	return certFile, keyFile, roots
}

func newDoHTestClient(roots *x509.CertPool) *http.Client {
	return &http.Client{
		Timeout: 5 * time.Second,
		Transport: &http.Transport{
			TLSClientConfig: &tls.Config{RootCAs: roots},
		},
	}
}

func doHTestQuery(t *testing.T, domain string, recordType uint16) ([]byte, uint16) {
	t.Helper()
	packet, id, err := buildQuery(domain, recordType)
	if err != nil {
		t.Fatal(err)
	}
	return packet, id
}

func doHPOST(t *testing.T, client *http.Client, url string, packet []byte) (*http.Response, []byte) {
	t.Helper()
	request, err := http.NewRequest(http.MethodPost, url, bytes.NewReader(packet))
	if err != nil {
		t.Fatal(err)
	}
	request.Header.Set("Content-Type", "application/dns-message")
	request.Header.Set("Accept", "application/dns-message")
	response, err := client.Do(request)
	if err != nil {
		t.Fatal(err)
	}
	defer response.Body.Close()
	body, err := io.ReadAll(response.Body)
	if err != nil {
		t.Fatal(err)
	}
	return response, body
}

func doHGET(t *testing.T, client *http.Client, url string, packet []byte) (*http.Response, []byte) {
	t.Helper()
	request, err := http.NewRequest(http.MethodGet, url+"?dns="+base64.RawURLEncoding.EncodeToString(packet), nil)
	if err != nil {
		t.Fatal(err)
	}
	request.Header.Set("Accept", "application/dns-message")
	response, err := client.Do(request)
	if err != nil {
		t.Fatal(err)
	}
	defer response.Body.Close()
	body, err := io.ReadAll(response.Body)
	if err != nil {
		t.Fatal(err)
	}
	return response, body
}

func answeringDoHUpstream(t *testing.T, address string, rdataByType map[uint16][]byte) DialFunc {
	t.Helper()
	return func(_ context.Context, network string, _ string, _ Binding) (net.Conn, error) {
		client, server := net.Pipe()
		go func() {
			defer server.Close()
			var query []byte
			if network == "tcp4" {
				var length uint16
				if err := binary.Read(server, binary.BigEndian, &length); err != nil {
					return
				}
				query = make([]byte, int(length))
				if _, err := io.ReadFull(server, query); err != nil {
					return
				}
			} else {
				buffer := make([]byte, 4096)
				count, err := server.Read(buffer)
				if err != nil {
					return
				}
				query = append([]byte(nil), buffer[:count]...)
			}
			queryType, ok := rawTestQueryType(query)
			if !ok {
				return
			}
			var response []byte
			var err error
			if queryType == dnsTypeA {
				response, err = answerForQueryRaw(query, dnsTypeA, address, 60)
			} else {
				response, err = rawTestResponse(query, queryType, 60, rdataByType[queryType])
			}
			if err != nil {
				return
			}
			if network == "tcp4" {
				_ = binary.Write(server, binary.BigEndian, uint16(len(response)))
			}
			_, _ = server.Write(response)
		}()
		return client, nil
	}
}

func TestNormalizeDoHConfigRejectsUnsafeValues(t *testing.T) {
	valid := DoHConfig{CertFile: "cert.pem", KeyFile: "key.pem"}
	normalized, err := NormalizeDoHConfig(valid)
	if err != nil {
		t.Fatal(err)
	}
	if normalized.ListenHost != "127.0.0.1" || normalized.Path != "/dns-query" {
		t.Fatalf("normalized = %+v", normalized)
	}
	for _, host := range []string{"0.0.0.0", "::1", "127.0.0.2", "192.168.1.2", "localhost"} {
		config := valid
		config.ListenHost = host
		if _, err := NormalizeDoHConfig(config); err == nil {
			t.Errorf("host %q unexpectedly accepted", host)
		}
	}
	for _, mutate := range []func(*DoHConfig){
		func(config *DoHConfig) { config.Port = -1 },
		func(config *DoHConfig) { config.Port = 70000 },
		func(config *DoHConfig) { config.Path = "/other" },
		func(config *DoHConfig) { config.CertFile = "" },
		func(config *DoHConfig) { config.KeyFile = "" },
	} {
		config := valid
		mutate(&config)
		if _, err := NormalizeDoHConfig(config); err == nil {
			t.Errorf("invalid config %+v unexpectedly accepted", config)
		}
	}
}

func TestDoHServesResolverRecordsOverHTTPS(t *testing.T) {
	certFile, keyFile, roots := writeDoHTestCertificate(t)
	httpsRData := testHTTPSRData()
	svcbRData := testSVCBRData()
	txtRData := testTXTRData()
	resolver, err := New(context.Background(), Config{
		Policy:        PolicyOff,
		Strict:        true,
		LegacyServers: []string{"192.0.2.53"},
		QueryTimeout:  time.Second,
		CacheTTL:      time.Minute,
	}, answeringDoHUpstream(t, "192.0.2.44", map[uint16][]byte{
		dnsTypeHTTPS: httpsRData,
		dnsTypeSVCB:  svcbRData,
		dnsTypeTXT:   txtRData,
	}))
	if err != nil {
		t.Fatal(err)
	}
	root, cancel := context.WithCancel(context.Background())
	defer cancel()
	server, err := StartDoH(root, DoHConfig{Port: 0, CertFile: certFile, KeyFile: keyFile}, func(ctx context.Context, domain string, recordType RecordType) (Result, error) {
		return resolver.Resolve(ctx, Query{Domain: domain, RecordType: recordType, Binding: loopbackBinding})
	})
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = server.Close() }()
	if !strings.HasPrefix(server.Addr(), "127.0.0.1:") {
		t.Fatalf("addr = %q", server.Addr())
	}
	if !strings.HasPrefix(server.URL(), "https://127.0.0.1:") || !strings.HasSuffix(server.URL(), "/dns-query") {
		t.Fatalf("url = %q", server.URL())
	}
	client := newDoHTestClient(roots)

	queryA, idA := doHTestQuery(t, "doh.example", dnsTypeA)
	response, body := doHPOST(t, client, server.URL(), queryA)
	if response.StatusCode != http.StatusOK || response.ProtoMajor != 1 || response.ProtoMinor != 1 {
		t.Fatalf("POST status=%d proto=%s", response.StatusCode, response.Proto)
	}
	if response.Header.Get("Content-Type") != "application/dns-message" {
		t.Fatalf("content-type = %q", response.Header.Get("Content-Type"))
	}
	answer, err := parseResponse(body, idA, dnsTypeA)
	if err != nil || answer.Address != "192.0.2.44" {
		t.Fatalf("POST answer=%+v err=%v", answer, err)
	}

	response, body = doHGET(t, client, server.URL(), queryA)
	if response.StatusCode != http.StatusOK {
		t.Fatalf("GET status=%d", response.StatusCode)
	}
	answer, err = parseResponse(body, idA, dnsTypeA)
	if err != nil || answer.Address != "192.0.2.44" {
		t.Fatalf("GET answer=%+v err=%v", answer, err)
	}

	for _, test := range []struct {
		name      string
		queryType uint16
		want      []byte
	}{
		{name: "HTTPS", queryType: dnsTypeHTTPS, want: httpsRData},
		{name: "SVCB", queryType: dnsTypeSVCB, want: svcbRData},
		{name: "TXT", queryType: dnsTypeTXT, want: txtRData},
	} {
		query, id := doHTestQuery(t, "doh.example", test.queryType)
		response, body := doHPOST(t, client, server.URL(), query)
		if response.StatusCode != http.StatusOK {
			t.Fatalf("%s status = %d", test.name, response.StatusCode)
		}
		answer, err := parseResponse(body, id, test.queryType)
		if err != nil || len(answer.Raw) != 1 || !bytes.Equal(answer.Raw[0].Data, test.want) {
			t.Fatalf("%s answer=%+v err=%v", test.name, answer, err)
		}
	}

	records := resolver.Records()
	if len(records) != 5 {
		t.Fatalf("records = %#v", records)
	}
	cachedA := 0
	for _, record := range records {
		if record.Domain == "doh.example" && record.RecordType == RecordA && record.Cached {
			cachedA++
		}
	}
	if cachedA != 1 {
		t.Fatalf("expected GET A query to hit resolver cache, records=%#v", records)
	}
}

func TestDoHRejectsInvalidRequestsAndLimits(t *testing.T) {
	certFile, keyFile, roots := writeDoHTestCertificate(t)
	server, err := StartDoH(context.Background(), DoHConfig{CertFile: certFile, KeyFile: keyFile}, func(context.Context, string, RecordType) (Result, error) {
		return Result{Address: "192.0.2.44"}, nil
	})
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = server.Close() }()
	client := newDoHTestClient(roots)
	validQuery, _ := doHTestQuery(t, "doh.example", dnsTypeA)

	request := func(method, url, contentType string, body io.Reader) *http.Response {
		t.Helper()
		req, err := http.NewRequest(method, url, body)
		if err != nil {
			t.Fatal(err)
		}
		if contentType != "" {
			req.Header.Set("Content-Type", contentType)
		}
		response, err := client.Do(req)
		if err != nil {
			t.Fatal(err)
		}
		_, _ = io.Copy(io.Discard, response.Body)
		_ = response.Body.Close()
		return response
	}
	base := "https://" + server.Addr()
	if response := request(http.MethodPost, base+"/other", "application/dns-message", bytes.NewReader(validQuery)); response.StatusCode != http.StatusNotFound {
		t.Fatalf("wrong path status = %d", response.StatusCode)
	}
	if response := request(http.MethodPut, server.URL(), "application/dns-message", bytes.NewReader(validQuery)); response.StatusCode != http.StatusMethodNotAllowed {
		t.Fatalf("wrong method status = %d", response.StatusCode)
	}
	if response := request(http.MethodPost, server.URL(), "application/json", bytes.NewReader(validQuery)); response.StatusCode != http.StatusUnsupportedMediaType {
		t.Fatalf("wrong content type status = %d", response.StatusCode)
	}
	if response := request(http.MethodPost, server.URL(), "application/dns-message", bytes.NewReader(nil)); response.StatusCode != http.StatusBadRequest {
		t.Fatalf("empty body status = %d", response.StatusCode)
	}
	if response := request(http.MethodPost, server.URL(), "application/dns-message", bytes.NewReader([]byte{1, 2, 3})); response.StatusCode != http.StatusBadRequest {
		t.Fatalf("short query status = %d", response.StatusCode)
	}
	oversized := make([]byte, maxDNSMessageBytes+1)
	if response := request(http.MethodPost, server.URL(), "application/dns-message", bytes.NewReader(oversized)); response.StatusCode != http.StatusRequestEntityTooLarge {
		t.Fatalf("oversized body status = %d", response.StatusCode)
	}
	if response := request(http.MethodGet, server.URL(), "", nil); response.StatusCode != http.StatusBadRequest {
		t.Fatalf("missing dns status = %d", response.StatusCode)
	}
	if response := request(http.MethodGet, server.URL()+"?dns=***", "", nil); response.StatusCode != http.StatusBadRequest {
		t.Fatalf("invalid base64 status = %d", response.StatusCode)
	}
	padded := base64.URLEncoding.EncodeToString(validQuery)
	if response := request(http.MethodGet, server.URL()+"?dns="+padded, "", nil); response.StatusCode != http.StatusOK {
		t.Fatalf("padded GET status = %d", response.StatusCode)
	}
}

func TestDoHBoundsConcurrencyAndReleasesPort(t *testing.T) {
	certFile, keyFile, roots := writeDoHTestCertificate(t)
	started := make(chan struct{}, 1)
	release := make(chan struct{})
	server, err := StartDoH(context.Background(), DoHConfig{CertFile: certFile, KeyFile: keyFile}, func(ctx context.Context, _ string, _ RecordType) (Result, error) {
		select {
		case started <- struct{}{}:
		default:
		}
		select {
		case <-release:
		case <-ctx.Done():
			return Result{}, ctx.Err()
		}
		return Result{Address: "192.0.2.44"}, nil
	})
	if err != nil {
		t.Fatal(err)
	}
	server.semaphore = make(chan struct{}, 1)
	client := newDoHTestClient(roots)
	query, _ := doHTestQuery(t, "slow.example", dnsTypeA)
	var firstStatus atomic.Int64
	firstDone := make(chan struct{})
	go func() {
		defer close(firstDone)
		response, _ := doHPOST(t, client, server.URL(), query)
		firstStatus.Store(int64(response.StatusCode))
	}()
	select {
	case <-started:
	case <-time.After(3 * time.Second):
		t.Fatal("first request did not reach resolver")
	}
	response, _ := doHPOST(t, client, server.URL(), query)
	if response.StatusCode != http.StatusServiceUnavailable {
		t.Fatalf("second status = %d, want 503", response.StatusCode)
	}
	close(release)
	select {
	case <-firstDone:
	case <-time.After(3 * time.Second):
		t.Fatal("first request did not finish")
	}
	if firstStatus.Load() != http.StatusOK {
		t.Fatalf("first status = %d", firstStatus.Load())
	}
	address := server.Addr()
	if err := server.Close(); err != nil {
		t.Fatal(err)
	}
	listener, err := net.Listen("tcp4", address)
	if err != nil {
		t.Fatalf("port was not released after close: %v", err)
	}
	_ = listener.Close()
	if _, err := client.Get(server.URL()); err == nil {
		t.Fatal("request unexpectedly succeeded after close")
	}
}

func doHTestCertificateSerial(t *testing.T, certFile string) *big.Int {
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

func doHPeerSerial(t *testing.T, address string, roots *x509.CertPool) *big.Int {
	t.Helper()
	dialer := &net.Dialer{Timeout: 5 * time.Second}
	connection, err := tls.DialWithDialer(dialer, "tcp", address, &tls.Config{RootCAs: roots})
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

func TestDoHReloadCertificateSwapsNewHandshakes(t *testing.T) {
	certFile, keyFile, roots := writeDoHTestCertificate(t)
	server, err := StartDoH(context.Background(), DoHConfig{CertFile: certFile, KeyFile: keyFile}, func(context.Context, string, RecordType) (Result, error) {
		return Result{Address: "192.0.2.44"}, nil
	})
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = server.Close() }()
	first := doHTestCertificateSerial(t, certFile)
	if got := doHPeerSerial(t, server.Addr(), roots); got.Cmp(first) != 0 {
		t.Fatalf("initial serial = %s, want %s", got, first)
	}

	// A broken reload must leave the previous certificate serving.
	if err := server.ReloadCertificate(certFile+".missing", keyFile); err == nil {
		t.Fatal("missing certificate reload unexpectedly succeeded")
	}
	if got := doHPeerSerial(t, server.Addr(), roots); got.Cmp(first) != 0 {
		t.Fatalf("serial after failed reload = %s, want %s", got, first)
	}

	nextCert, nextKey, nextRoots := writeDoHTestCertificate(t)
	second := doHTestCertificateSerial(t, nextCert)
	if err := server.ReloadCertificate(nextCert, nextKey); err != nil {
		t.Fatal(err)
	}
	if got := doHPeerSerial(t, server.Addr(), nextRoots); got.Cmp(second) != 0 {
		t.Fatalf("reloaded serial = %s, want %s", got, second)
	}
	if second.Cmp(first) == 0 {
		t.Fatal("test certificates unexpectedly share a serial number")
	}
	client := newDoHTestClient(nextRoots)
	query, id := doHTestQuery(t, "reload.example", dnsTypeA)
	response, body := doHPOST(t, client, server.URL(), query)
	if response.StatusCode != http.StatusOK {
		t.Fatalf("query after reload status = %d", response.StatusCode)
	}
	answer, err := parseResponse(body, id, dnsTypeA)
	if err != nil || answer.Address != "192.0.2.44" {
		t.Fatalf("query after reload answer=%+v err=%v", answer, err)
	}
}
