package dns

import (
	"context"
	"crypto/tls"
	"crypto/x509"
	"encoding/binary"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"strconv"
	"sync/atomic"
	"testing"
	"time"
)

func loopbackDNSDial(ctx context.Context, network, address string, _ Binding) (net.Conn, error) {
	var dialer net.Dialer
	return dialer.DialContext(ctx, network, address)
}

type mockDNSUpstream struct {
	addr    string
	answer  string
	queries atomic.Int64
}

func startMockUDPUpstream(t *testing.T, answer string) *mockDNSUpstream {
	t.Helper()
	connection, err := net.ListenUDP("udp4", &net.UDPAddr{IP: net.IPv4(127, 0, 0, 1), Port: 0})
	if err != nil {
		t.Fatal(err)
	}
	upstream := &mockDNSUpstream{addr: connection.LocalAddr().String(), answer: answer}
	t.Cleanup(func() { _ = connection.Close() })
	go func() {
		buffer := make([]byte, 4096)
		for {
			count, remote, readErr := connection.ReadFromUDP(buffer)
			if readErr != nil {
				return
			}
			upstream.queries.Add(1)
			response, answerErr := answerForQueryRaw(append([]byte(nil), buffer[:count]...), dnsTypeA, upstream.answer, 60)
			if answerErr != nil {
				continue
			}
			_, _ = connection.WriteToUDP(response, remote)
		}
	}()
	return upstream
}

func startMockTCPUpstream(t *testing.T, answer string) *mockDNSUpstream {
	t.Helper()
	listener, err := net.Listen("tcp4", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	upstream := &mockDNSUpstream{addr: listener.Addr().String(), answer: answer}
	t.Cleanup(func() { _ = listener.Close() })
	go func() {
		for {
			connection, acceptErr := listener.Accept()
			if acceptErr != nil {
				return
			}
			go func() {
				defer connection.Close()
				_ = connection.SetDeadline(time.Now().Add(5 * time.Second))
				var length uint16
				if binary.Read(connection, binary.BigEndian, &length) != nil {
					return
				}
				packet := make([]byte, int(length))
				if _, readErr := io.ReadFull(connection, packet); readErr != nil {
					return
				}
				upstream.queries.Add(1)
				response, answerErr := answerForQueryRaw(packet, dnsTypeA, upstream.answer, 60)
				if answerErr != nil {
					return
				}
				if binary.Write(connection, binary.BigEndian, uint16(len(response))) != nil {
					return
				}
				_, _ = connection.Write(response)
			}()
		}
	}()
	return upstream
}

func TestDomainRuleServerCanonicalizationAndTransportDispatch(t *testing.T) {
	tests := []struct {
		name      string
		server    string
		canonical string
		transport string
	}{
		{name: "bare IPv4 defaults to UDP", server: "1.1.1.1", canonical: "1.1.1.1", transport: "udp"},
		{name: "port keeps UDP", server: "1.1.1.1:5353", canonical: "1.1.1.1:5353", transport: "udp"},
		{name: "udp scheme elides default port", server: "udp://1.1.1.1", canonical: "1.1.1.1", transport: "udp"},
		{name: "tcp scheme elides default port", server: "tcp://1.1.1.1", canonical: "tcp://1.1.1.1", transport: "tcp"},
		{name: "tcp custom port", server: "tcp://1.1.1.1:5353", canonical: "tcp://1.1.1.1:5353", transport: "tcp"},
		{name: "tls scheme maps to DoT", server: "tls://1.1.1.1", canonical: "tls://1.1.1.1", transport: "dot"},
		{name: "tls custom port maps to DoT", server: "tls://1.1.1.1:8853", canonical: "tls://1.1.1.1:8853", transport: "dot"},
		{name: "https literal maps to DoH", server: "https://1.1.1.1", canonical: "https://1.1.1.1/dns-query", transport: "doh"},
		{name: "https hostname keeps default path", server: "https://DNS.Example.com", canonical: "https://dns.example.com/dns-query", transport: "doh"},
		{name: "https custom port path query", server: "https://dns.example.com:8443/custom?key=1", canonical: "https://dns.example.com:8443/custom?key=1", transport: "doh"},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			normalized, parsed, err := normalizeDomainRuleConfig([]DomainRule{{Domain: "example.test", Server: test.server}})
			if err != nil {
				t.Fatal(err)
			}
			if len(normalized) != 1 || normalized[0].Server != test.canonical {
				t.Fatalf("canonical rule = %#v, want server %q", normalized, test.canonical)
			}
			if len(parsed) != 1 || parsed[0].Transport != test.transport {
				t.Fatalf("parsed transport = %#v, want %q", parsed, test.transport)
			}
		})
	}
}

func TestDomainRulesResolveThroughConfiguredUDPAndTCPUpstreams(t *testing.T) {
	defaultUpstream := startMockUDPUpstream(t, "192.0.2.44")
	ruleUpstream := startMockUDPUpstream(t, "192.0.2.60")
	wildcardUpstream := startMockUDPUpstream(t, "198.51.100.70")
	tcpUpstream := startMockTCPUpstream(t, "192.0.2.61")

	resolver, err := New(context.Background(), Config{
		Policy:        PolicyOff,
		Strict:        true,
		LegacyServers: []string{"127.0.0.1"},
		QueryTimeout:  2 * time.Second,
		CacheTTL:      time.Minute,
		DomainRules: []DomainRule{
			{Domain: "example.test", Server: "udp://" + ruleUpstream.addr},
			{Domain: "*.wild.test", Server: "udp://" + wildcardUpstream.addr},
			{Domain: "tcp.test", Server: "tcp://" + tcpUpstream.addr},
		},
	}, func(ctx context.Context, network, address string, binding Binding) (net.Conn, error) {
		if binding.Name != loopbackBinding.Name {
			return nil, fmt.Errorf("unexpected binding %q", binding.Name)
		}
		return loopbackDNSDial(ctx, network, address, binding)
	})
	if err != nil {
		t.Fatal(err)
	}
	// Redirect the default legacy server (port 53 cannot be bound by the mock)
	// to the local default upstream while keeping the rule endpoints intact.
	originalDial := resolver.dial
	resolver.dial = func(ctx context.Context, network, address string, binding Binding) (net.Conn, error) {
		if address == "127.0.0.1:53" {
			return originalDial(ctx, network, defaultUpstream.addr, binding)
		}
		return originalDial(ctx, network, address, binding)
	}

	tests := []struct {
		domain        string
		address       string
		transport     string
		server        string
		matchedRule   string
		providerLabel string
	}{
		{domain: "example.test", address: "192.0.2.60", transport: "udp", server: ruleUpstream.addr, matchedRule: "example.test", providerLabel: "127.0.0.1"},
		{domain: "api.example.test", address: "192.0.2.60", transport: "udp", server: ruleUpstream.addr, matchedRule: "example.test", providerLabel: "127.0.0.1"},
		{domain: "a.wild.test", address: "198.51.100.70", transport: "udp", server: wildcardUpstream.addr, matchedRule: "*.wild.test", providerLabel: "127.0.0.1"},
		{domain: "wild.test", address: "192.0.2.44", transport: "udp", server: "127.0.0.1:53", matchedRule: ""},
		{domain: "tcp.test", address: "192.0.2.61", transport: "tcp", server: tcpUpstream.addr, matchedRule: "tcp.test", providerLabel: "127.0.0.1"},
		{domain: "unmatched.test", address: "192.0.2.44", transport: "udp", server: "127.0.0.1:53", matchedRule: ""},
	}
	for _, test := range tests {
		t.Run(test.domain, func(t *testing.T) {
			result, record, resolveErr := resolver.ResolveWithRecord(context.Background(), Query{
				Domain: test.domain, RecordType: RecordA, Binding: loopbackBinding,
			})
			if resolveErr != nil {
				t.Fatalf("resolve failed: %v", resolveErr)
			}
			if result.Address != test.address || result.Transport != test.transport ||
				result.Server != test.server || result.MatchedRule != test.matchedRule {
				t.Fatalf("result = %+v, want address=%s transport=%s server=%s rule=%s",
					result, test.address, test.transport, test.server, test.matchedRule)
			}
			if !record.Success || record.Address != test.address || record.Transport != test.transport ||
				record.Server != test.server || record.MatchedRule != test.matchedRule {
				t.Fatalf("record = %+v", record)
			}
			if test.providerLabel != "" && record.Provider != test.providerLabel {
				t.Fatalf("record provider = %q, want %q", record.Provider, test.providerLabel)
			}
		})
	}
	if got := ruleUpstream.queries.Load(); got != 2 {
		t.Fatalf("rule upstream queries = %d, want 2", got)
	}
	if got := wildcardUpstream.queries.Load(); got != 1 {
		t.Fatalf("wildcard upstream queries = %d, want 1", got)
	}
	if got := tcpUpstream.queries.Load(); got != 1 {
		t.Fatalf("tcp upstream queries = %d, want 1", got)
	}
	if got := defaultUpstream.queries.Load(); got != 2 {
		t.Fatalf("default upstream queries = %d, want 2", got)
	}
}

func TestDomainRuleDoHResolvesThroughConfiguredServer(t *testing.T) {
	server := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, request *http.Request) {
		if request.Method != http.MethodPost || request.URL.RequestURI() != "/dns-query" {
			t.Errorf("unexpected DoH request %s %s", request.Method, request.URL.RequestURI())
			http.Error(w, "unexpected request", http.StatusBadRequest)
			return
		}
		packet, err := io.ReadAll(request.Body)
		if err != nil {
			t.Error(err)
			http.Error(w, "read failed", http.StatusBadRequest)
			return
		}
		answer, err := answerForQueryRaw(packet, dnsTypeA, "192.0.2.88", 60)
		if err != nil {
			t.Error(err)
			http.Error(w, "answer failed", http.StatusInternalServerError)
			return
		}
		w.Header().Set("Content-Type", "application/dns-message")
		_, _ = w.Write(answer)
	}))
	defer server.Close()
	port := server.Listener.Addr().(*net.TCPAddr).Port
	ruleServer := "https://127.0.0.1:" + strconv.Itoa(port) + "/dns-query"
	resolver, err := New(context.Background(), Config{
		Policy:       PolicyOff,
		Strict:       true,
		QueryTimeout: 2 * time.Second,
		CacheTTL:     time.Minute,
		DomainRules:  []DomainRule{{Domain: "doh.test", Server: ruleServer}},
	}, loopbackDNSDial)
	if err != nil {
		t.Fatal(err)
	}
	if len(resolver.domainRules) != 1 {
		t.Fatalf("parsed rule = %#v", resolver.domainRules)
	}
	transport, err := resolver.doHTransport(loopbackBinding, resolver.domainRules[0].Endpoint)
	if err != nil {
		t.Fatal(err)
	}
	roots := x509.NewCertPool()
	roots.AddCert(server.Certificate())
	transport.TLSClientConfig.RootCAs = roots

	result, record, err := resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "doh.test", RecordType: RecordA, Binding: loopbackBinding,
	})
	if err != nil {
		t.Fatalf("DoH domain rule failed: %v", err)
	}
	wantServer := "127.0.0.1@127.0.0.1:" + strconv.Itoa(port)
	if result.Address != "192.0.2.88" || result.Transport != "doh" ||
		result.Server != wantServer || result.DoHPath != "/dns-query" || result.MatchedRule != "doh.test" {
		t.Fatalf("DoH result = %+v", result)
	}
	if !record.Success || record.Transport != "doh" || record.Server != wantServer || record.MatchedRule != "doh.test" {
		t.Fatalf("DoH record = %+v", record)
	}
}

func TestDomainRuleDoHPathTokenMatchesExactAndWildcardWithoutFallback(t *testing.T) {
	defaultUpstream := startMockUDPUpstream(t, "192.0.2.44")
	const tokenPath = "/f9b0afc701ae7f6c"
	var tokenRequests atomic.Int64
	tokenServer := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, request *http.Request) {
		tokenRequests.Add(1)
		if request.Method != http.MethodPost || request.URL.RequestURI() != tokenPath {
			t.Errorf("unexpected DoH request %s %s", request.Method, request.URL.RequestURI())
			http.Error(w, "unexpected request", http.StatusBadRequest)
			return
		}
		if request.Header.Get("Content-Type") != "application/dns-message" {
			t.Errorf("unexpected DoH content type %q", request.Header.Get("Content-Type"))
			http.Error(w, "unexpected content type", http.StatusUnsupportedMediaType)
			return
		}
		packet, err := io.ReadAll(request.Body)
		if err != nil {
			t.Error(err)
			http.Error(w, "read failed", http.StatusBadRequest)
			return
		}
		_, recordType := parseFamilyTestQuery(packet)
		answerType, address := uint16(dnsTypeA), "192.0.2.77"
		if recordType == RecordAAAA {
			answerType, address = dnsTypeAAAA, "2001:db8::77"
		}
		answer, err := answerForQueryRaw(packet, answerType, address, 60)
		if err != nil {
			t.Error(err)
			http.Error(w, "answer failed", http.StatusInternalServerError)
			return
		}
		w.Header().Set("Content-Type", "application/dns-message")
		_, _ = w.Write(answer)
	}))
	defer tokenServer.Close()
	var failingRequests atomic.Int64
	failingServer := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, request *http.Request) {
		failingRequests.Add(1)
		if request.URL.RequestURI() != "/broken/token" {
			t.Errorf("unexpected failing DoH path %q", request.URL.RequestURI())
		}
		http.Error(w, "upstream unavailable", http.StatusServiceUnavailable)
	}))
	defer failingServer.Close()

	tokenPort := strconv.Itoa(tokenServer.Listener.Addr().(*net.TCPAddr).Port)
	failingPort := strconv.Itoa(failingServer.Listener.Addr().(*net.TCPAddr).Port)
	tokenRuleServer := "https://127.0.0.1:" + tokenPort + tokenPath
	failingRuleServer := "https://127.0.0.1:" + failingPort + "/broken/token"
	resolver, err := New(context.Background(), Config{
		Policy:        PolicyOff,
		Strict:        true,
		LegacyServers: []string{"127.0.0.1"},
		QueryTimeout:  2 * time.Second,
		CacheTTL:      time.Minute,
		DomainRules: []DomainRule{
			{Domain: "linux.do", Server: tokenRuleServer},
			{Domain: "*.wild.example", Server: tokenRuleServer},
			{Domain: "fail.example", Server: failingRuleServer},
		},
	}, func(ctx context.Context, network, address string, binding Binding) (net.Conn, error) {
		if binding.Name != loopbackBinding.Name {
			return nil, fmt.Errorf("unexpected binding %q", binding.Name)
		}
		return loopbackDNSDial(ctx, network, address, binding)
	})
	if err != nil {
		t.Fatal(err)
	}
	originalDial := resolver.dial
	resolver.dial = func(ctx context.Context, network, address string, binding Binding) (net.Conn, error) {
		if address == "127.0.0.1:53" {
			return originalDial(ctx, network, defaultUpstream.addr, binding)
		}
		return originalDial(ctx, network, address, binding)
	}
	roots := x509.NewCertPool()
	roots.AddCert(tokenServer.Certificate())
	roots.AddCert(failingServer.Certificate())
	if len(resolver.domainRules) != 3 {
		t.Fatalf("parsed rules = %#v, want 3", resolver.domainRules)
	}
	for index := range resolver.domainRules {
		rule := &resolver.domainRules[index]
		if rule.Transport != "doh" {
			t.Fatalf("parsed rule transport = %q, want doh", rule.Transport)
		}
		transport, transportErr := resolver.doHTransport(loopbackBinding, rule.Endpoint)
		if transportErr != nil {
			t.Fatal(transportErr)
		}
		transport.TLSClientConfig.RootCAs = roots
	}
	wantTokenServer := "127.0.0.1@127.0.0.1:" + tokenPort

	result, record, err := resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "linux.do", RecordType: RecordA, Binding: loopbackBinding,
	})
	if err != nil {
		t.Fatalf("DoH path token resolution failed: %v", err)
	}
	if result.Address != "192.0.2.77" || result.Transport != "doh" ||
		result.Server != wantTokenServer || result.DoHPath != tokenPath ||
		result.MatchedRule != "linux.do" {
		t.Fatalf("exact A result = %+v", result)
	}
	if !record.Success || record.Address != "192.0.2.77" || record.Transport != "doh" ||
		record.Server != wantTokenServer || record.DoHPath != tokenPath ||
		record.MatchedRule != "linux.do" {
		t.Fatalf("exact A record = %+v", record)
	}

	result, record, err = resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "linux.do", RecordType: RecordAAAA, Binding: loopbackBinding,
	})
	if err != nil {
		t.Fatalf("DoH path token AAAA resolution failed: %v", err)
	}
	if result.Address != "2001:db8::77" || result.Transport != "doh" ||
		result.Server != wantTokenServer || result.DoHPath != tokenPath ||
		result.MatchedRule != "linux.do" {
		t.Fatalf("exact AAAA result = %+v", result)
	}
	if !record.Success || record.Address != "2001:db8::77" || record.Transport != "doh" ||
		record.Server != wantTokenServer || record.DoHPath != tokenPath ||
		record.MatchedRule != "linux.do" {
		t.Fatalf("exact AAAA record = %+v", record)
	}

	result, record, err = resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "www.wild.example", RecordType: RecordA, Binding: loopbackBinding,
	})
	if err != nil {
		t.Fatalf("wildcard DoH path token resolution failed: %v", err)
	}
	if result.Address != "192.0.2.77" || result.Transport != "doh" ||
		result.Server != wantTokenServer || result.DoHPath != tokenPath ||
		result.MatchedRule != "*.wild.example" {
		t.Fatalf("wildcard A result = %+v", result)
	}
	if record.MatchedRule != "*.wild.example" || record.DoHPath != tokenPath || !record.Success {
		t.Fatalf("wildcard A record = %+v", record)
	}
	if got := defaultUpstream.queries.Load(); got != 0 {
		t.Fatalf("matched DoH rules touched default upstream %d times", got)
	}

	result, record, err = resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "wild.example", RecordType: RecordA, Binding: loopbackBinding,
	})
	if err != nil {
		t.Fatalf("wildcard apex default resolution failed: %v", err)
	}
	if result.Address != "192.0.2.44" || result.MatchedRule != "" {
		t.Fatalf("wildcard apex result = %+v", result)
	}
	if record.MatchedRule != "" || record.Transport != "udp" {
		t.Fatalf("wildcard apex record = %+v", record)
	}
	if got := defaultUpstream.queries.Load(); got != 1 {
		t.Fatalf("default upstream queries after wildcard apex = %d, want 1", got)
	}

	_, record, err = resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "fail.example", RecordType: RecordA, Binding: loopbackBinding,
	})
	if err == nil {
		t.Fatal("failing DoH rule unexpectedly resolved")
	}
	if record.Success || record.MatchedRule != "fail.example" || record.Transport != "doh" ||
		record.Server != failingRuleServer {
		t.Fatalf("failing DoH record = %+v", record)
	}
	if got := failingRequests.Load(); got != 1 {
		t.Fatalf("failing DoH requests = %d, want 1", got)
	}
	if got := tokenRequests.Load(); got != 3 {
		t.Fatalf("token DoH requests = %d, want 3", got)
	}
	if got := defaultUpstream.queries.Load(); got != 1 {
		t.Fatalf("failing DoH rule fell back to default upstream: queries=%d", got)
	}
}

func TestDomainRuleDoTResolvesThroughConfiguredServer(t *testing.T) {
	certificateServer := httptest.NewTLSServer(http.NotFoundHandler())
	certificate := certificateServer.TLS.Certificates[0]
	roots := x509.NewCertPool()
	roots.AddCert(certificateServer.Certificate())
	certificateServer.Close()
	listener, err := tls.Listen("tcp4", "127.0.0.1:0", &tls.Config{
		Certificates: []tls.Certificate{certificate},
		MinVersion:   tls.VersionTLS12,
	})
	if err != nil {
		t.Fatal(err)
	}
	defer listener.Close()
	var queries atomic.Int64
	go func() {
		for {
			connection, acceptErr := listener.Accept()
			if acceptErr != nil {
				return
			}
			go func() {
				defer connection.Close()
				_ = connection.SetDeadline(time.Now().Add(5 * time.Second))
				var length uint16
				if binary.Read(connection, binary.BigEndian, &length) != nil {
					return
				}
				packet := make([]byte, int(length))
				if _, readErr := io.ReadFull(connection, packet); readErr != nil {
					return
				}
				queries.Add(1)
				answer, answerErr := answerForQueryRaw(packet, dnsTypeA, "192.0.2.89", 60)
				if answerErr != nil {
					return
				}
				if binary.Write(connection, binary.BigEndian, uint16(len(answer))) != nil {
					return
				}
				_, _ = connection.Write(answer)
			}()
		}
	}()
	port := listener.Addr().(*net.TCPAddr).Port
	ruleServer := "tls://127.0.0.1:" + strconv.Itoa(port)
	resolver, err := New(context.Background(), Config{
		Policy:       PolicyOff,
		Strict:       true,
		QueryTimeout: 2 * time.Second,
		CacheTTL:     time.Minute,
		DomainRules:  []DomainRule{{Domain: "dot.test", Server: ruleServer}},
	}, loopbackDNSDial)
	if err != nil {
		t.Fatal(err)
	}
	if len(resolver.domainRules) != 1 {
		t.Fatalf("parsed rule = %#v", resolver.domainRules)
	}
	pool, err := resolver.doTPool(loopbackBinding, resolver.domainRules[0].Endpoint)
	if err != nil {
		t.Fatal(err)
	}
	pool.tlsConfig.RootCAs = roots

	result, record, err := resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "dot.test", RecordType: RecordA, Binding: loopbackBinding,
	})
	if err != nil {
		t.Fatalf("DoT domain rule failed: %v", err)
	}
	wantServer := "127.0.0.1@127.0.0.1:" + strconv.Itoa(port)
	if result.Address != "192.0.2.89" || result.Transport != "dot" ||
		result.Server != wantServer || result.MatchedRule != "dot.test" {
		t.Fatalf("DoT result = %+v", result)
	}
	if !record.Success || record.Transport != "dot" || record.Server != wantServer || record.MatchedRule != "dot.test" {
		t.Fatalf("DoT record = %+v", record)
	}
	if queries.Load() != 1 {
		t.Fatalf("DoT upstream queries = %d, want 1", queries.Load())
	}
}
