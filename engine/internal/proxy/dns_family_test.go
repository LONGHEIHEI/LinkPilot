package proxy

import (
	"context"
	"encoding/binary"
	"errors"
	"io"
	"net"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"github.com/LONGHEIHEI/LinkPilot/engine/internal/dns"
)

type proxyFamilyReply struct {
	v4   []string
	v6   []string
	fail bool
}

type proxyFamilyQuery struct {
	address    string
	domain     string
	recordType dns.RecordType
}

type proxyFamilyDialer struct {
	mu      sync.Mutex
	queries []proxyFamilyQuery
	replies map[string]proxyFamilyReply
}

func (d *proxyFamilyDialer) dial(_ context.Context, network, address string, _ dns.Binding) (net.Conn, error) {
	client, server := net.Pipe()
	go func() {
		defer server.Close()
		_ = server.SetDeadline(time.Now().Add(2 * time.Second))
		var query []byte
		if strings.HasPrefix(network, "tcp") {
			var length uint16
			if binary.Read(server, binary.BigEndian, &length) != nil {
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
		domain, recordType := parseProxyFamilyQuery(query)
		d.mu.Lock()
		d.queries = append(d.queries, proxyFamilyQuery{address: address, domain: domain, recordType: recordType})
		reply, found := d.replies[domain]
		d.mu.Unlock()
		fail := !found || reply.fail
		var addresses []string
		if !fail {
			if recordType == dns.RecordAAAA {
				addresses = reply.v6
			} else {
				addresses = reply.v4
			}
		}
		response := append([]byte(nil), query...)
		if len(response) >= 12 {
			if fail {
				response[2], response[3], response[6], response[7] = 0x81, 0x82, 0, 0
			} else {
				response[2], response[3], response[6], response[7] = 0x81, 0x80, 0, byte(len(addresses))
			}
			typeID := uint16(1)
			if recordType == dns.RecordAAAA {
				typeID = 28
			}
			for _, text := range addresses {
				ip := net.ParseIP(text)
				if typeID == 1 {
					ip = ip.To4()
				} else {
					ip = ip.To16()
				}
				response = append(response, 0xc0, 0x0c)
				response = binary.BigEndian.AppendUint16(response, typeID)
				response = append(response, 0, 1, 0, 0, 0, 60)
				response = binary.BigEndian.AppendUint16(response, uint16(len(ip)))
				response = append(response, ip...)
			}
		}
		if strings.HasPrefix(network, "tcp") {
			_ = binary.Write(server, binary.BigEndian, uint16(len(response)))
		}
		_, _ = server.Write(response)
	}()
	return client, nil
}

func (d *proxyFamilyDialer) snapshot() []proxyFamilyQuery {
	d.mu.Lock()
	defer d.mu.Unlock()
	return append([]proxyFamilyQuery(nil), d.queries...)
}

func (d *proxyFamilyDialer) reset() {
	d.mu.Lock()
	d.queries = nil
	d.mu.Unlock()
}

func parseProxyFamilyQuery(query []byte) (string, dns.RecordType) {
	if len(query) < 12 {
		return "", dns.RecordA
	}
	offset := 12
	var labels []string
	for offset < len(query) {
		length := int(query[offset])
		offset++
		if length == 0 {
			break
		}
		if length > 63 || offset+length > len(query) {
			return "", dns.RecordA
		}
		labels = append(labels, strings.ToLower(string(query[offset:offset+length])))
		offset += length
	}
	if offset+4 > len(query) {
		return strings.Join(labels, "."), dns.RecordA
	}
	if binary.BigEndian.Uint16(query[offset:offset+2]) == 28 {
		return strings.Join(labels, "."), dns.RecordAAAA
	}
	return strings.Join(labels, "."), dns.RecordA
}

func installProxyFamilyResolver(t *testing.T, server *Server, config dns.Config, replies map[string]proxyFamilyReply) *proxyFamilyDialer {
	t.Helper()
	if config.Policy == "" {
		config.Policy = dns.PolicyOff
	}
	if config.QueryTimeout <= 0 {
		config.QueryTimeout = 2 * time.Second
	}
	if config.CacheTTL <= 0 {
		config.CacheTTL = time.Minute
	}
	dialer := &proxyFamilyDialer{replies: replies}
	root, cancel := context.WithCancel(context.Background())
	t.Cleanup(cancel)
	resolver, err := dns.New(root, config, dialer.dial)
	if err != nil {
		t.Fatal(err)
	}
	server.resolver = resolver
	return dialer
}

func TestResolveDNSAddressFamilyPolicyOutcomes(t *testing.T) {
	rules := []dns.DomainRule{
		{Domain: "block4.example", Server: "", AddressFamily: dns.AddressFamilyIPv4},
		{Domain: "prefer6.example", Server: "192.0.2.60", AddressFamily: dns.AddressFamilyPreferIPv6},
		{Domain: "prefer4-fallback.example", Server: "", AddressFamily: dns.AddressFamilyPreferIPv4},
		{Domain: "auto.example", Server: "192.0.2.60", AddressFamily: dns.AddressFamilyAuto},
	}
	server, err := New(Config{
		Adapters: []Adapter{{Name: "dual", SourceIP: "127.0.0.1", SourceIPv6: "::1"}},
		DNS: dns.Config{
			Policy:        dns.PolicyOff,
			Strict:        true,
			LegacyServers: []string{"192.0.2.53"},
			DomainRules:   rules,
		},
	})
	if err != nil {
		t.Fatal(err)
	}
	if _, err := server.Start(); err != nil {
		t.Fatal(err)
	}
	defer stopServer(t, server)
	dialer := installProxyFamilyResolver(t, server, dns.Config{
		Policy:        dns.PolicyOff,
		Strict:        true,
		LegacyServers: []string{"192.0.2.53"},
		DomainRules:   rules,
	}, map[string]proxyFamilyReply{
		"block4.example":           {v4: []string{"192.0.2.44"}, v6: []string{"2001:db8::44"}},
		"prefer6.example":          {v4: []string{"192.0.2.45"}, v6: []string{"2001:db8::45"}},
		"prefer4-fallback.example": {v6: []string{"2001:db8::46"}},
		"auto.example":             {v4: []string{"192.0.2.47"}, v6: []string{"2001:db8::47"}},
	})
	server.mu.Lock()
	server.dnsEgressAdapter = "dual"
	server.mu.Unlock()

	blocked, err := server.TestResolveDNS(context.Background(), "block4.example", dns.RecordAAAA)
	if err != nil {
		t.Fatal(err)
	}
	if !blocked.Success || !blocked.Blocked || blocked.MatchedRule != "block4.example" ||
		blocked.AddressFamily != dns.AddressFamilyIPv4 || blocked.Transport != "rule" ||
		blocked.Provider != "Domain rule" || blocked.Address != "" || len(blocked.Addresses) != 0 || !blocked.Recorded {
		t.Fatalf("blocked test resolve outcome = %+v", blocked)
	}

	allowed, err := server.TestResolveDNS(context.Background(), "block4.example", dns.RecordA)
	if err != nil {
		t.Fatal(err)
	}
	if !allowed.Success || allowed.Blocked || allowed.Address != "192.0.2.44" ||
		allowed.MatchedRule != "block4.example" || allowed.AddressFamily != dns.AddressFamilyIPv4 ||
		allowed.Server != "192.0.2.53:53" || allowed.Provider != "192.0.2.53" {
		t.Fatalf("allowed test resolve outcome = %+v", allowed)
	}

	preferred, err := server.TestResolveDNS(context.Background(), "prefer6.example", dns.RecordA)
	if err != nil {
		t.Fatal(err)
	}
	if preferred.Address != "192.0.2.45" || preferred.MatchedRule != "prefer6.example" ||
		preferred.AddressFamily != dns.AddressFamilyPreferIPv6 || preferred.Server != "192.0.2.60:53" {
		t.Fatalf("prefer6 A outcome = %+v", preferred)
	}

	// ResolveDNS with an empty record type follows the rule's preferred family
	// order while strict rules only query the selected family.
	familyOrder, err := server.ResolveDNS(context.Background(), "prefer6.example", "dual", "")
	if err != nil || familyOrder.RecordType != dns.RecordAAAA || familyOrder.Address != "2001:db8::45" ||
		familyOrder.MatchedRule != "prefer6.example" || familyOrder.AddressFamily != dns.AddressFamilyPreferIPv6 {
		t.Fatalf("prefer6 empty-type resolve = %+v err=%v", familyOrder, err)
	}
	fallback, err := server.ResolveDNS(context.Background(), "prefer4-fallback.example", "dual", "")
	if err != nil || fallback.RecordType != dns.RecordAAAA || fallback.Address != "2001:db8::46" ||
		fallback.MatchedRule != "prefer4-fallback.example" || fallback.AddressFamily != dns.AddressFamilyPreferIPv4 {
		t.Fatalf("prefer4 fallback resolve = %+v err=%v", fallback, err)
	}
	strict, err := server.ResolveDNS(context.Background(), "block4.example", "dual", "")
	if err != nil || strict.RecordType != dns.RecordA || strict.Address != "192.0.2.44" {
		t.Fatalf("strict empty-type resolve = %+v err=%v", strict, err)
	}
	strictBlocked, err := server.ResolveDNS(context.Background(), "block4.example", "dual", dns.RecordAAAA, false)
	if err != nil || !strictBlocked.Blocked || strictBlocked.MatchedRule != "block4.example" ||
		strictBlocked.AddressFamily != dns.AddressFamilyIPv4 || strictBlocked.Transport != "rule" {
		t.Fatalf("strict explicit blocked resolve = %+v err=%v", strictBlocked, err)
	}
	auto, err := server.TestResolveDNS(context.Background(), "auto.example", dns.RecordA)
	if err != nil || auto.Address != "192.0.2.47" || auto.MatchedRule != "auto.example" ||
		auto.AddressFamily != dns.AddressFamilyAuto || auto.Blocked {
		t.Fatalf("auto rule outcome = %+v err=%v", auto, err)
	}

	queries := dialer.snapshot()
	for _, query := range queries {
		if query.domain == "block4.example" && query.recordType == dns.RecordAAAA {
			t.Fatalf("strict block leaked AAAA upstream: %+v", queries)
		}
	}
	records, ok := server.DNSRecords()
	foundBlocked := false
	for _, record := range records {
		if record.Domain == "block4.example" && record.RecordType == dns.RecordAAAA && record.Blocked && record.MatchedRule == "block4.example" {
			foundBlocked = true
		}
	}
	if !ok || !foundBlocked {
		t.Fatalf("DNS history missing blocked record: %+v ok=%v", records, ok)
	}
}

func TestProxyDialEnforcesStrictAndPreferredAddressFamily(t *testing.T) {
	type dialCall struct {
		family string
		target string
	}
	newServer := func(t *testing.T, rules []dns.DomainRule, adapter Adapter, replies map[string]proxyFamilyReply) (*Server, *proxyFamilyDialer) {
		t.Helper()
		server, err := New(Config{
			Adapters: []Adapter{adapter},
			DNS: dns.Config{
				Policy:        dns.PolicyOff,
				Strict:        true,
				LegacyServers: []string{"192.0.2.53"},
				DomainRules:   rules,
			},
		})
		if err != nil {
			t.Fatal(err)
		}
		dialer := installProxyFamilyResolver(t, server, dns.Config{
			Policy:        dns.PolicyOff,
			Strict:        true,
			LegacyServers: []string{"192.0.2.53"},
			DomainRules:   rules,
		}, replies)
		return server, dialer
	}
	dualAdapter := Adapter{Name: "dual", SourceIP: "127.0.0.1", SourceIPv6: "::1"}
	replies := map[string]proxyFamilyReply{
		"v4.example":        {v4: []string{"192.0.2.51"}, v6: []string{"2001:db8::51"}},
		"v6.example":        {v4: []string{"192.0.2.52"}, v6: []string{"2001:db8::52"}},
		"p4.example":        {v4: []string{"192.0.2.53"}, v6: []string{"2001:db8::53"}},
		"p6.example":        {v4: []string{"192.0.2.54"}, v6: []string{"2001:db8::54"}},
		"p4-health.example": {v4: []string{"192.0.2.55"}, v6: []string{"2001:db8::55"}},
	}
	rules := []dns.DomainRule{
		{Domain: "v4.example", AddressFamily: dns.AddressFamilyIPv4},
		{Domain: "v6.example", AddressFamily: dns.AddressFamilyIPv6},
		{Domain: "p4.example", AddressFamily: dns.AddressFamilyPreferIPv4},
		{Domain: "p6.example", AddressFamily: dns.AddressFamilyPreferIPv6},
		{Domain: "p4-health.example", AddressFamily: dns.AddressFamilyPreferIPv4},
	}
	recordDial := func(failFamily string, calls *[]dialCall) func(context.Context, *net.Dialer, string) (net.Conn, error) {
		return func(_ context.Context, dialer *net.Dialer, target string) (net.Conn, error) {
			family := "4"
			if dialer.LocalAddr.(*net.TCPAddr).IP.To4() == nil {
				family = "6"
			}
			*calls = append(*calls, dialCall{family: family, target: target})
			if family == failFamily {
				return nil, errors.New("destination connection refused")
			}
			client, peer := net.Pipe()
			peer.Close()
			return client, nil
		}
	}

	t.Run("strict ipv4 only queries and dials A", func(t *testing.T) {
		server, dialer := newServer(t, rules, dualAdapter, replies)
		var calls []dialCall
		server.dialTCP = recordDial("", &calls)
		connection, _, err := server.dialUpstream(context.Background(), "v4.example:443", server.scheduler, false, false)
		if err != nil {
			t.Fatal(err)
		}
		connection.Close()
		if len(calls) != 1 || calls[0].family != "4" || calls[0].target != "192.0.2.51:443" {
			t.Fatalf("strict ipv4 dials = %+v", calls)
		}
		for _, query := range dialer.snapshot() {
			if query.recordType != dns.RecordA {
				t.Fatalf("strict ipv4 queried AAAA: %+v", dialer.snapshot())
			}
		}
	})

	t.Run("strict ipv4 failure never falls back to IPv6", func(t *testing.T) {
		server, dialer := newServer(t, rules, dualAdapter, replies)
		var calls []dialCall
		server.dialTCP = recordDial("4", &calls)
		if conn, _, err := server.dialUpstream(context.Background(), "v4.example:443", server.scheduler, false, false); err == nil {
			conn.Close()
			t.Fatal("strict ipv4 unexpectedly fell back")
		}
		if len(calls) != 1 || calls[0].family != "4" {
			t.Fatalf("strict ipv4 fallback dials = %+v", calls)
		}
		for _, query := range dialer.snapshot() {
			if query.recordType != dns.RecordA {
				t.Fatalf("strict ipv4 failure queried AAAA: %+v", dialer.snapshot())
			}
		}
	})

	t.Run("strict ipv6 only queries and dials AAAA", func(t *testing.T) {
		server, dialer := newServer(t, rules, dualAdapter, replies)
		var calls []dialCall
		server.dialTCP = recordDial("", &calls)
		connection, _, err := server.dialUpstream(context.Background(), "v6.example:443", server.scheduler, false, false)
		if err != nil {
			t.Fatal(err)
		}
		connection.Close()
		if len(calls) != 1 || calls[0].family != "6" || calls[0].target != "[2001:db8::52]:443" {
			t.Fatalf("strict ipv6 dials = %+v", calls)
		}
		for _, query := range dialer.snapshot() {
			if query.recordType != dns.RecordAAAA {
				t.Fatalf("strict ipv6 queried A: %+v", dialer.snapshot())
			}
		}
	})

	t.Run("prefer_ipv4 dials IPv4 first", func(t *testing.T) {
		server, _ := newServer(t, rules, dualAdapter, replies)
		var calls []dialCall
		server.dialTCP = recordDial("", &calls)
		connection, _, err := server.dialUpstream(context.Background(), "p4.example:443", server.scheduler, false, false)
		if err != nil {
			t.Fatal(err)
		}
		connection.Close()
		if len(calls) != 1 || calls[0].family != "4" {
			t.Fatalf("prefer_ipv4 first dial = %+v", calls)
		}
	})

	t.Run("prefer_ipv4 falls back after connect failure", func(t *testing.T) {
		server, _ := newServer(t, rules, dualAdapter, replies)
		var calls []dialCall
		server.dialTCP = recordDial("4", &calls)
		connection, _, err := server.dialUpstream(context.Background(), "p4.example:443", server.scheduler, false, false)
		if err != nil {
			t.Fatal(err)
		}
		connection.Close()
		if len(calls) != 2 || calls[0].family != "4" || calls[1].family != "6" {
			t.Fatalf("prefer_ipv4 fallback dials = %+v", calls)
		}
	})

	t.Run("prefer_ipv6 dials IPv6 first and falls back to IPv4", func(t *testing.T) {
		server, _ := newServer(t, rules, dualAdapter, replies)
		var calls []dialCall
		server.dialTCP = recordDial("6", &calls)
		connection, _, err := server.dialUpstream(context.Background(), "p6.example:443", server.scheduler, false, false)
		if err != nil {
			t.Fatal(err)
		}
		connection.Close()
		if len(calls) != 2 || calls[0].family != "6" || calls[1].family != "4" {
			t.Fatalf("prefer_ipv6 fallback dials = %+v", calls)
		}
	})

	t.Run("prefer_ipv4 skips a cooling-down family without querying it", func(t *testing.T) {
		server, dialer := newServer(t, rules, dualAdapter, replies)
		adapter := server.scheduler.snapshot().Adapters[0]
		server.scheduler.health.recordFamily(adapter, "tcp4", false)
		var calls []dialCall
		server.dialTCP = recordDial("", &calls)
		connection, _, err := server.dialUpstream(context.Background(), "p4-health.example:443", server.scheduler, false, false)
		if err != nil {
			t.Fatal(err)
		}
		connection.Close()
		if len(calls) != 1 || calls[0].family != "6" {
			t.Fatalf("cooling family dials = %+v", calls)
		}
		for _, query := range dialer.snapshot() {
			if query.domain == "p4-health.example" && query.recordType == dns.RecordA {
				t.Fatalf("cooling IPv4 family was queried: %+v", dialer.snapshot())
			}
		}
	})

	t.Run("strict ipv4 unavailable on IPv4-less adapter", func(t *testing.T) {
		v6Only := Adapter{Name: "v6", SourceIPv6: "::1"}
		server, dialer := newServer(t, rules, v6Only, replies)
		var calls []dialCall
		server.dialTCP = recordDial("", &calls)
		if conn, _, err := server.dialUpstream(context.Background(), "v4.example:443", server.scheduler, false, false); err == nil {
			conn.Close()
			t.Fatal("strict ipv4 succeeded without IPv4 or NAT64 capability")
		}
		if len(calls) != 0 || len(dialer.snapshot()) != 0 {
			t.Fatalf("unavailable strict ipv4 dialed/queries: calls=%+v queries=%+v", calls, dialer.snapshot())
		}
	})
}

func TestProxyDialPolicyNAT64PreferenceAndFallback(t *testing.T) {
	rules := []dns.DomainRule{
		{Domain: "nat64.example", AddressFamily: dns.AddressFamilyPreferIPv4},
		{Domain: "strict4.example", AddressFamily: dns.AddressFamilyIPv4},
	}
	replies := map[string]proxyFamilyReply{
		"nat64.example":   {v4: []string{"192.0.2.33"}, v6: []string{"2001:db8::33"}},
		"strict4.example": {v4: []string{"192.0.2.34"}, v6: []string{"2001:db8::34"}},
		"ipv4only.arpa":   {v4: []string{"192.0.0.170"}, v6: []string{"64:ff9b::c000:aa"}},
	}
	adapter := Adapter{Name: "v6", SourceIPv6: "::1", DNSServers: []string{"::1"}}
	server, err := New(Config{
		Adapters: []Adapter{adapter},
		DNS: dns.Config{
			Policy:        dns.PolicyOff,
			Strict:        true,
			LegacyServers: []string{"::1"},
			DomainRules:   rules,
		},
	})
	if err != nil {
		t.Fatal(err)
	}
	installProxyFamilyResolver(t, server, dns.Config{
		Policy:        dns.PolicyOff,
		Strict:        true,
		LegacyServers: []string{"::1"},
		DomainRules:   rules,
	}, replies)
	var mu sync.Mutex
	var targets []string
	var failTranslated atomic.Bool
	failTranslated.Store(true)
	server.dialTCP = func(_ context.Context, dialer *net.Dialer, target string) (net.Conn, error) {
		if dialer.LocalAddr.(*net.TCPAddr).IP.To4() != nil {
			t.Error("NAT64 dial escaped onto IPv4")
		}
		mu.Lock()
		targets = append(targets, target)
		shouldFail := failTranslated.Load() && target == "[64:ff9b::c000:221]:443"
		mu.Unlock()
		if shouldFail {
			return nil, errors.New("destination connection refused")
		}
		client, peer := net.Pipe()
		peer.Close()
		return client, nil
	}

	connection, _, err := server.dialUpstream(context.Background(), "nat64.example:443", server.scheduler, false, false)
	if err != nil {
		t.Fatal(err)
	}
	connection.Close()
	mu.Lock()
	gotTargets := append([]string(nil), targets...)
	mu.Unlock()
	if len(gotTargets) != 2 || gotTargets[0] != "[64:ff9b::c000:221]:443" || gotTargets[1] != "[2001:db8::33]:443" {
		t.Fatalf("NAT64 preference/fallback targets = %#v", gotTargets)
	}

	failTranslated.Store(false)
	mu.Lock()
	targets = nil
	mu.Unlock()
	connection, _, err = server.dialUpstream(context.Background(), "strict4.example:443", server.scheduler, false, false)
	if err != nil {
		t.Fatal(err)
	}
	connection.Close()
	mu.Lock()
	gotTargets = append([]string(nil), targets...)
	mu.Unlock()
	if len(gotTargets) != 1 || gotTargets[0] != "[64:ff9b::c000:222]:443" {
		t.Fatalf("strict IPv4 NAT64 target = %#v", gotTargets)
	}
}

func TestProxyDialPolicyCancelsLoserSockets(t *testing.T) {
	rules := []dns.DomainRule{{Domain: "cancel.example", AddressFamily: dns.AddressFamilyIPv4}}
	server, err := New(Config{
		Adapters: []Adapter{{Name: "v4", SourceIP: "127.0.0.1"}},
		DNS: dns.Config{
			Policy:        dns.PolicyOff,
			Strict:        true,
			LegacyServers: []string{"192.0.2.53"},
			DomainRules:   rules,
		},
	})
	if err != nil {
		t.Fatal(err)
	}
	installProxyFamilyResolver(t, server, dns.Config{
		Policy:        dns.PolicyOff,
		Strict:        true,
		LegacyServers: []string{"192.0.2.53"},
		DomainRules:   rules,
	}, map[string]proxyFamilyReply{
		"cancel.example": {v4: []string{"192.0.2.1", "192.0.2.2"}},
	})
	loserCanceled := make(chan struct{})
	server.dialTCP = func(ctx context.Context, _ *net.Dialer, target string) (net.Conn, error) {
		if strings.HasPrefix(target, "192.0.2.1:") {
			<-ctx.Done()
			close(loserCanceled)
			return nil, ctx.Err()
		}
		client, peer := net.Pipe()
		peer.Close()
		return client, nil
	}
	connection, _, err := server.dialUpstream(context.Background(), "cancel.example:443", server.scheduler, false, false)
	if err != nil {
		t.Fatal(err)
	}
	connection.Close()
	select {
	case <-loserCanceled:
	case <-time.After(2 * time.Second):
		t.Fatal("losing policy dial was not cancelled")
	}
}
