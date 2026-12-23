package dns

import (
	"context"
	"encoding/binary"
	"errors"
	"io"
	"net"
	"strings"
	"sync"
	"testing"
	"time"
)

func recordingDialer(t *testing.T, ipByHost map[string]string, seen *[]string, mu *sync.Mutex) DialFunc {
	t.Helper()
	return func(_ context.Context, network, address string, _ Binding) (net.Conn, error) {
		mu.Lock()
		*seen = append(*seen, address)
		mu.Unlock()
		host, _, err := net.SplitHostPort(address)
		if err != nil {
			return nil, err
		}
		answer := ipByHost[host]
		if answer == "" {
			answer = "192.0.2.99"
		}
		return answeringConnection(t, answer, 60, 0, network), nil
	}
}

func TestStrictResolverNeverInjectsOrBindsSystemDNS(t *testing.T) {
	normalized, err := NormalizeConfig(Config{Policy: PolicyOff, Strict: true})
	if err != nil {
		t.Fatal(err)
	}
	if len(normalized.LegacyServers) != 0 {
		t.Fatalf("strict config injected defaults: %#v", normalized.LegacyServers)
	}
	binding := Binding{Name: "Ethernet", SourceIP: "127.0.0.1", IfIndex: 1, DNSServers: []string{"192.0.2.99"}}
	if servers := LegacyServers(normalized, binding); len(servers) != 0 {
		t.Fatalf("strict legacy servers included adapter DNS: %#v", servers)
	}
	systemConfig, err := NormalizeConfig(Config{Policy: PolicySystem, Strict: true})
	if err != nil {
		t.Fatal(err)
	}
	if servers := LegacyServers(systemConfig, binding); len(servers) != 1 || servers[0] != "192.0.2.99" {
		t.Fatalf("explicit system policy binding DNS = %#v", servers)
	}

	var seen []string
	var mu sync.Mutex
	resolver, err := New(context.Background(), Config{
		Policy:        PolicyOff,
		Strict:        true,
		LegacyServers: []string{"192.0.2.53"},
		QueryTimeout:  500 * time.Millisecond,
		CacheTTL:      time.Minute,
		DomainRules:   []DomainRule{{Domain: "example.com", Server: "192.0.2.60"}},
	}, recordingDialer(t, map[string]string{"192.0.2.53": "192.0.2.44"}, &seen, &mu))
	if err != nil {
		t.Fatal(err)
	}
	result, err := resolver.Resolve(context.Background(), Query{
		Domain: "strict.example", RecordType: RecordA, Binding: binding,
	})
	if err != nil || result.Address != "192.0.2.44" {
		t.Fatalf("result=%+v err=%v", result, err)
	}
	if len(seen) != 1 || seen[0] != "192.0.2.53:53" {
		t.Fatalf("dialed addresses = %#v, want configured DNS only", seen)
	}
}

func TestStrictAutoSkipsNetworkProvidedDNS(t *testing.T) {
	var seen []string
	var mu sync.Mutex
	resolver, err := New(context.Background(), Config{
		Policy:       PolicyAuto,
		Strict:       true,
		QueryTimeout: 150 * time.Millisecond,
	}, func(_ context.Context, _, address string, _ Binding) (net.Conn, error) {
		mu.Lock()
		seen = append(seen, address)
		mu.Unlock()
		return nil, errors.New("offline")
	})
	if err != nil {
		t.Fatal(err)
	}
	_, _ = resolver.Resolve(context.Background(), Query{
		Domain: "auto.example", RecordType: RecordA,
		Binding: Binding{Name: "Ethernet", DNSServers: []string{"192.0.2.99"}},
	})
	for _, address := range seen {
		if strings.HasPrefix(address, "192.0.2.99:") {
			t.Fatalf("strict auto bound network DNS: %#v", seen)
		}
	}
}

func TestDomainRulesApplyMostSpecificAndRecordHistory(t *testing.T) {
	var seen []string
	var mu sync.Mutex
	answers := map[string]string{
		"192.0.2.53": "192.0.2.44",
		"192.0.2.60": "192.0.2.60",
		"192.0.2.61": "192.0.2.61",
	}
	resolver, err := New(context.Background(), Config{
		Policy:        PolicyOff,
		Strict:        true,
		LegacyServers: []string{"192.0.2.53"},
		QueryTimeout:  500 * time.Millisecond,
		CacheTTL:      time.Minute,
		DomainRules: []DomainRule{
			{Domain: "example.com", Server: "192.0.2.60"},
			{Domain: "api.example.com", Server: "192.0.2.61:5353"},
			{Domain: "*.example.com", Server: "192.0.2.62"},
		},
	}, recordingDialer(t, answers, &seen, &mu))
	if err != nil {
		t.Fatal(err)
	}
	for domain, want := range map[string]string{
		"api.example.com": "192.0.2.61",
		"www.example.com": "192.0.2.60",
		"other.org":       "192.0.2.44",
	} {
		result, resolveErr := resolver.Resolve(context.Background(), Query{
			Domain: domain, RecordType: RecordA, Binding: loopbackBinding,
		})
		if resolveErr != nil || result.Address != want {
			t.Fatalf("%s result=%+v err=%v", domain, result, resolveErr)
		}
	}
	mu.Lock()
	dialed := append([]string(nil), seen...)
	mu.Unlock()
	wantAddresses := map[string]bool{
		"192.0.2.61:5353": true,
		"192.0.2.60:53":   true,
		"192.0.2.53:53":   true,
	}
	for _, address := range dialed {
		if !wantAddresses[address] {
			t.Fatalf("unexpected dial %q in %#v", address, dialed)
		}
	}
	if len(dialed) != 3 {
		t.Fatalf("dialed = %#v", dialed)
	}
	records := resolver.Records()
	if len(records) != 3 {
		t.Fatalf("records = %#v", records)
	}
	foundCustomPort := false
	for _, record := range records {
		if record.Policy != PolicyOff || !record.Success || record.Adapter != loopbackBinding.Name {
			t.Fatalf("record = %+v", record)
		}
		if record.Domain == "api.example.com" && record.Server == "192.0.2.61:5353" {
			foundCustomPort = true
		}
	}
	if !foundCustomPort {
		t.Fatalf("missing custom-port domain rule record: %#v", records)
	}
}

func TestDomainRuleDoHBootstrapNeverUsesAdapterDNSInStrictMode(t *testing.T) {
	var seen []string
	var mu sync.Mutex
	resolver, err := New(context.Background(), Config{
		Policy:       PolicyOff,
		Strict:       true,
		QueryTimeout: 200 * time.Millisecond,
		DomainRules:  []DomainRule{{Domain: "doh.example", Server: "https://dns.example/dns-query"}},
	}, recordingDialer(t, nil, &seen, &mu))
	if err != nil {
		t.Fatal(err)
	}
	_, record, err := resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "doh.example", RecordType: RecordA,
		Binding: Binding{Name: "Ethernet", SourceIP: "127.0.0.1", IfIndex: 1, DNSServers: []string{"192.0.2.99"}},
	})
	if err == nil {
		t.Fatal("expected DoH bootstrap failure without configured legacy DNS")
	}
	if !strings.Contains(err.Error(), "DoH hostname bootstrap failed") || strings.Contains(err.Error(), "unsupported domain DNS rule transport") {
		t.Fatalf("unexpected DoH rule error: %v", err)
	}
	if record.Success || record.MatchedRule != "doh.example" || record.Transport != "doh" ||
		record.Provider != "Domain rule" || record.Server != "https://dns.example/dns-query" {
		t.Fatalf("DoH rule failure record = %+v", record)
	}
	mu.Lock()
	dialed := append([]string(nil), seen...)
	mu.Unlock()
	for _, address := range dialed {
		if strings.HasPrefix(address, "192.0.2.99:") {
			t.Fatalf("DoH bootstrap used adapter DNS: %#v", dialed)
		}
	}
}

func TestPolicyDoHRequiresServersAndSkipsFallback(t *testing.T) {
	if _, err := NormalizeConfig(Config{Policy: PolicyDoH}); err == nil {
		t.Fatal("accepted DoH policy without servers")
	}
	config, err := NormalizeConfig(Config{
		Policy:     PolicyDoH,
		DoHServers: []string{"https://dns.google/dns-query"},
		Strict:     true,
	})
	if err != nil {
		t.Fatal(err)
	}
	if endpoints := ConfigEndpoints(config); len(endpoints) != 1 || endpoints[0].Host != "dns.google" {
		t.Fatalf("endpoints = %#v", endpoints)
	}
	fallbackCalled := false
	resolver, err := New(context.Background(), Config{
		Policy:           PolicyDoH,
		Strict:           true,
		DoHServers:       []string{"https://dns.google/dns-query"},
		QueryTimeout:     100 * time.Millisecond,
		FailureThreshold: 1,
	}, func(context.Context, string, string, Binding) (net.Conn, error) {
		return nil, errors.New("offline")
	})
	if err != nil {
		t.Fatal(err)
	}
	resolver.SetFallbackHandler(func(FallbackEvent) { fallbackCalled = true })
	if _, err := resolver.Resolve(context.Background(), Query{
		Domain: "doh.example", RecordType: RecordA, Binding: loopbackBinding,
	}); err == nil {
		t.Fatal("expected DoH failure")
	}
	if fallbackCalled || resolver.Status().AutomaticFallbacks != 0 {
		t.Fatal("DoH-only policy requested a plaintext fallback")
	}
}

func TestWireListenerUsesResolverAndRecordsHistory(t *testing.T) {
	var seen []string
	var mu sync.Mutex
	resolver, err := New(context.Background(), Config{
		Policy:        PolicyOff,
		Strict:        true,
		LegacyServers: []string{"192.0.2.53"},
		QueryTimeout:  time.Second,
		CacheTTL:      time.Minute,
	}, recordingDialer(t, map[string]string{"192.0.2.53": "192.0.2.44"}, &seen, &mu))
	if err != nil {
		t.Fatal(err)
	}
	root, cancel := context.WithCancel(context.Background())
	defer cancel()
	listener, err := StartListener(root, func(ctx context.Context, domain string, recordType RecordType) (Result, error) {
		return resolver.Resolve(ctx, Query{Domain: domain, RecordType: recordType, Binding: loopbackBinding})
	})
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = listener.Close() }()

	queryUDP := func() wireAnswer {
		packet, id, err := buildQuery("listener.example", dnsTypeA)
		if err != nil {
			t.Fatal(err)
		}
		connection, err := net.Dial("udp4", listener.Addr())
		if err != nil {
			t.Fatal(err)
		}
		defer connection.Close()
		_ = connection.SetDeadline(time.Now().Add(3 * time.Second))
		if _, err := connection.Write(packet); err != nil {
			t.Fatal(err)
		}
		response := make([]byte, 4096)
		count, err := connection.Read(response)
		if err != nil {
			t.Fatal(err)
		}
		answer, err := parseResponse(response[:count], id, dnsTypeA)
		if err != nil {
			t.Fatalf("parse UDP response: %v", err)
		}
		return answer
	}
	answer := queryUDP()
	if answer.Address != "192.0.2.44" {
		t.Fatalf("UDP answer = %+v", answer)
	}

	packet, id, err := buildQuery("listener.example", dnsTypeA)
	if err != nil {
		t.Fatal(err)
	}
	connection, err := net.Dial("tcp4", listener.Addr())
	if err != nil {
		t.Fatal(err)
	}
	defer connection.Close()
	_ = connection.SetDeadline(time.Now().Add(3 * time.Second))
	if err := binary.Write(connection, binary.BigEndian, uint16(len(packet))); err != nil {
		t.Fatal(err)
	}
	if _, err := connection.Write(packet); err != nil {
		t.Fatal(err)
	}
	var length uint16
	if err := binary.Read(connection, binary.BigEndian, &length); err != nil {
		t.Fatal(err)
	}
	response := make([]byte, int(length))
	if _, err := io.ReadFull(connection, response); err != nil {
		t.Fatal(err)
	}
	tcpAnswer, err := parseResponse(response, id, dnsTypeA)
	if err != nil || tcpAnswer.Address != "192.0.2.44" {
		t.Fatalf("TCP answer=%+v err=%v", tcpAnswer, err)
	}

	records := resolver.Records()
	if len(records) != 2 {
		t.Fatalf("records = %#v", records)
	}
	if records[0].Domain != "listener.example" || !records[0].Cached || records[1].Cached {
		t.Fatalf("history = %#v", records)
	}
}

func TestWireListenerPreservesResponseCode(t *testing.T) {
	listener, err := StartListener(context.Background(), func(context.Context, string, RecordType) (Result, error) {
		return Result{}, responseCodeError{Code: 3}
	})
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = listener.Close() }()
	packet, id, err := buildQuery("missing.example", dnsTypeA)
	if err != nil {
		t.Fatal(err)
	}
	connection, err := net.Dial("udp4", listener.Addr())
	if err != nil {
		t.Fatal(err)
	}
	defer connection.Close()
	_ = connection.SetDeadline(time.Now().Add(3 * time.Second))
	if _, err := connection.Write(packet); err != nil {
		t.Fatal(err)
	}
	response := make([]byte, 4096)
	if _, err := connection.Read(response); err != nil {
		t.Fatal(err)
	}
	if binary.BigEndian.Uint16(response[0:2]) != id {
		t.Fatal("response ID mismatch")
	}
	if code := binary.BigEndian.Uint16(response[2:4]) & 0x000f; code != 3 {
		t.Fatalf("response code = %d, want 3", code)
	}
}
