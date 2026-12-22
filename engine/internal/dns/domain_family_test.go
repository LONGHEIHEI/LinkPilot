package dns

import (
	"context"
	"encoding/binary"
	"io"
	"net"
	"strings"
	"sync"
	"testing"
	"time"
)

type domainFamilyReply struct {
	v4    []string
	v6    []string
	fail  bool
	fail4 bool
}

type domainFamilyDialer struct {
	mu      sync.Mutex
	dials   []string
	replies map[string]domainFamilyReply
}

func (d *domainFamilyDialer) dial(_ context.Context, network, address string, _ Binding) (net.Conn, error) {
	if _, _, err := net.SplitHostPort(address); err != nil {
		return nil, err
	}
	d.mu.Lock()
	d.dials = append(d.dials, network+"/"+address)
	d.mu.Unlock()
	client, server := net.Pipe()
	go func() {
		defer server.Close()
		server.SetDeadline(time.Now().Add(2 * time.Second))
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
		domain, recordType := parseFamilyTestQuery(query)
		d.mu.Lock()
		reply, found := d.replies[domain]
		d.mu.Unlock()
		addresses := []string(nil)
		fail := !found || reply.fail || (recordType == RecordA && reply.fail4)
		if found && !fail {
			if recordType == RecordAAAA {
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
			typeID := uint16(dnsTypeA)
			if recordType == RecordAAAA {
				typeID = dnsTypeAAAA
			}
			for _, text := range addresses {
				ip := net.ParseIP(text)
				if typeID == dnsTypeA {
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

func parseFamilyTestQuery(query []byte) (string, RecordType) {
	if len(query) < 12 {
		return "", RecordA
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
			return "", RecordA
		}
		labels = append(labels, strings.ToLower(string(query[offset:offset+length])))
		offset += length
	}
	if offset+4 > len(query) {
		return strings.Join(labels, "."), RecordA
	}
	if binary.BigEndian.Uint16(query[offset:offset+2]) == dnsTypeAAAA {
		return strings.Join(labels, "."), RecordAAAA
	}
	return strings.Join(labels, "."), RecordA
}

func TestDomainFamilyRuleValidationAndPrecedence(t *testing.T) {
	normalized, err := NormalizeConfig(Config{
		Policy: PolicyOff,
		DomainRules: []DomainRule{
			{Domain: "Example.COM.", Server: "", AddressFamily: " IPv6 "},
			{Domain: "api.example.com", Server: "1.1.1.1"},
			{Domain: "b.example.com", Server: "1.1.1.1", AddressFamily: "prefer_ipv4"},
			{Domain: "a.example.com", Server: "1.1.1.1", AddressFamily: "prefer_ipv6"},
			{Domain: "same.example.com", Server: "1.1.1.1"},
			{Domain: "same.example.com.", Server: "223.5.5.5", AddressFamily: "ipv4"},
		},
	})
	if err != nil {
		t.Fatal(err)
	}
	if len(normalized.DomainRules) != 5 {
		t.Fatalf("normalized domain rules = %#v", normalized.DomainRules)
	}
	byDomain := map[string]DomainRule{}
	for _, rule := range normalized.DomainRules {
		byDomain[rule.Domain] = rule
	}
	if got := byDomain["example.com"]; got.AddressFamily != AddressFamilyIPv6 || got.Server != "" {
		t.Fatalf("blank-server family rule = %#v", got)
	}
	if got := byDomain["api.example.com"]; got.AddressFamily != AddressFamilyAuto || got.Server != "1.1.1.1" {
		t.Fatalf("legacy rule did not normalize auto = %#v", got)
	}
	if got := byDomain["same.example.com"]; got.Server != "223.5.5.5" || got.AddressFamily != AddressFamilyIPv4 {
		t.Fatalf("duplicate domain override = %#v", got)
	}
	order := make([]string, 0, len(normalized.DomainRules))
	for _, rule := range normalized.DomainRules {
		order = append(order, rule.Domain)
	}
	// More labels win; equal label counts preserve add order.
	wantPrefix := []string{"api.example.com", "b.example.com", "a.example.com"}
	if strings.Join(order[:3], ",") != strings.Join(wantPrefix, ",") {
		t.Fatalf("rule order = %v, want prefix %v", order, wantPrefix)
	}

	for _, rule := range []DomainRule{
		{Domain: "blank.example", Server: "", AddressFamily: "auto"},
		{Domain: "blank.example", Server: "  "},
		{Domain: "bad.example", Server: "1.1.1.1", AddressFamily: "prefer_v4"},
	} {
		if _, err := NormalizeConfig(Config{Policy: PolicyOff, DomainRules: []DomainRule{rule}}); err == nil {
			t.Fatalf("rule %#v was accepted", rule)
		}
	}
	for _, family := range []string{AddressFamilyIPv4, AddressFamilyIPv6, AddressFamilyPreferIPv4, AddressFamilyPreferIPv6} {
		if _, err := NormalizeConfig(Config{Policy: PolicyOff, DomainRules: []DomainRule{{Domain: "ok.example", AddressFamily: family}}}); err != nil {
			t.Fatalf("blank-server family %q rejected: %v", family, err)
		}
	}

	dialer := &domainFamilyDialer{}
	resolver, err := New(context.Background(), Config{
		Policy: PolicyOff,
		DomainRules: []DomainRule{
			{Domain: "example.com", Server: "", AddressFamily: AddressFamilyIPv4},
			{Domain: "sub.example.com", Server: "", AddressFamily: AddressFamilyIPv6},
		},
	}, dialer.dial)
	if err != nil {
		t.Fatal(err)
	}
	if policy := resolver.DomainPolicy("deep.sub.example.com"); policy.AddressFamily != AddressFamilyIPv6 || policy.MatchedRule != "sub.example.com" {
		t.Fatalf("most specific policy = %+v", policy)
	}
	if policy := resolver.DomainPolicy("www.example.com"); policy.AddressFamily != AddressFamilyIPv4 || policy.MatchedRule != "example.com" {
		t.Fatalf("suffix policy = %+v", policy)
	}
	if policy := resolver.DomainPolicy("unmatched.example"); policy.AddressFamily != AddressFamilyAuto || policy.MatchedRule != "" {
		t.Fatalf("unmatched policy = %+v", policy)
	}
}

func TestDomainFamilyStrictBlockBypassesHostsCacheAndUpstream(t *testing.T) {
	dialer := &domainFamilyDialer{replies: map[string]domainFamilyReply{
		"v4only.example": {v4: []string{"192.0.2.80"}, v6: []string{"2001:db8::80"}},
		"v6only.example": {v4: []string{"192.0.2.81"}, v6: []string{"2001:db8::81"}},
		"prefer.example": {v4: []string{"192.0.2.82"}, v6: []string{"2001:db8::82"}},
	}}
	resolver, err := New(context.Background(), Config{
		Policy:        PolicyOff,
		Strict:        true,
		LegacyServers: []string{"192.0.2.53"},
		QueryTimeout:  time.Second,
		CacheTTL:      time.Minute,
		DomainRules: []DomainRule{
			{Domain: "v4only.example", Server: "", AddressFamily: AddressFamilyIPv4},
			{Domain: "v6only.example", Server: "", AddressFamily: AddressFamilyIPv6},
			{Domain: "prefer.example", Server: "", AddressFamily: AddressFamilyPreferIPv4},
		},
		Hosts: []HostMapping{
			{Domain: "v4only.example", IP: "10.0.0.1"},
			{Domain: "v4only.example", IP: "2001:db8::1"},
			{Domain: "v6only.example", IP: "10.0.0.2"},
			{Domain: "v6only.example", IP: "2001:db8::2"},
			{Domain: "prefer.example", IP: "2001:db8::3"},
		},
	}, dialer.dial)
	if err != nil {
		t.Fatal(err)
	}

	for attempt := 0; attempt < 2; attempt++ {
		result, record, err := resolver.ResolveWithRecord(context.Background(), Query{
			Domain: "v4only.example", RecordType: RecordAAAA, Binding: loopbackBinding,
		})
		if err != nil {
			t.Fatal(err)
		}
		if !result.Blocked || result.Transport != "rule" || result.MatchedRule != "v4only.example" ||
			result.AddressFamily != AddressFamilyIPv4 || result.Address != "" || len(result.Addresses) != 0 {
			t.Fatalf("blocked AAAA result = %+v", result)
		}
		if !record.Blocked || !record.Success || record.Transport != "rule" || record.Provider != "Domain rule" ||
			record.MatchedRule != "v4only.example" || record.AddressFamily != AddressFamilyIPv4 {
			t.Fatalf("blocked AAAA record = %+v", record)
		}
	}
	result, record, err := resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "v4only.example", RecordType: RecordA, Binding: loopbackBinding,
	})
	if err != nil {
		t.Fatal(err)
	}
	if result.Address != "10.0.0.1" || result.Transport != "hosts" || result.MatchedRule != "v4only.example" ||
		result.AddressFamily != AddressFamilyIPv4 || result.Blocked {
		t.Fatalf("Hosts A result = %+v", result)
	}
	if record.Provider != "Hosts" || record.AddressFamily != AddressFamilyIPv4 || record.MatchedRule != "v4only.example" {
		t.Fatalf("Hosts A record = %+v", record)
	}

	result, _, err = resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "v6only.example", RecordType: RecordA, Binding: loopbackBinding,
	})
	if err != nil || !result.Blocked || result.AddressFamily != AddressFamilyIPv6 || result.MatchedRule != "v6only.example" {
		t.Fatalf("blocked A result = %+v, err=%v", result, err)
	}
	result, _, err = resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "v6only.example", RecordType: RecordAAAA, Binding: loopbackBinding,
	})
	if err != nil || result.Address != "2001:db8::2" || result.Blocked || result.AddressFamily != AddressFamilyIPv6 {
		t.Fatalf("Hosts AAAA result = %+v, err=%v", result, err)
	}

	// Preference rules never strict-block; a matched Hosts/rewrite rule stays
	// authoritative for both families, returning NODATA for a missing family
	// instead of falling through to the upstream.
	result, record, err = resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "prefer.example", RecordType: RecordAAAA, Binding: loopbackBinding,
	})
	if err != nil || result.Address != "2001:db8::3" || result.Blocked || result.AddressFamily != AddressFamilyPreferIPv4 {
		t.Fatalf("prefer Hosts AAAA = %+v, err=%v", result, err)
	}
	result, record, err = resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "prefer.example", RecordType: RecordA, Binding: loopbackBinding,
	})
	if err != nil || result.Address != "" || len(result.Addresses) != 0 || result.Transport != "hosts" ||
		result.MatchedRule != "prefer.example" || result.AddressFamily != AddressFamilyPreferIPv4 ||
		result.RewriteRule != "prefer.example" || record.MatchedRule != "prefer.example" ||
		record.AddressFamily != AddressFamilyPreferIPv4 || !record.Success {
		t.Fatalf("prefer NODATA A = %+v record=%+v err=%v", result, record, err)
	}

	status := resolver.Status()
	if status.CacheEntries != 0 || status.CacheHits != 0 || status.LegacyFailures != 0 || status.LegacySuccesses != 0 {
		t.Fatalf("strict/rewrite lookups touched cache/counters: %+v", status)
	}
	dialer.mu.Lock()
	dials := append([]string(nil), dialer.dials...)
	dialer.mu.Unlock()
	if len(dials) != 0 {
		t.Fatalf("unexpected upstream dials for strict/rewrite rules: %#v", dials)
	}
	if status.Queries != 7 {
		t.Fatalf("queries = %d, want 7", status.Queries)
	}
}

func TestDomainFamilyUpstreamAndFailureMetadata(t *testing.T) {
	dialer := &domainFamilyDialer{replies: map[string]domainFamilyReply{
		"rule.example":       {v4: []string{"192.0.2.90"}, v6: []string{"2001:db8::90"}},
		"policy.example":     {v4: []string{"192.0.2.91"}},
		"fail.example":       {fail: true},
		"policyfail.example": {fail: true},
	}}
	resolver, err := New(context.Background(), Config{
		Policy:        PolicyOff,
		Strict:        true,
		LegacyServers: []string{"192.0.2.53"},
		QueryTimeout:  time.Second,
		DomainRules: []DomainRule{
			{Domain: "rule.example", Server: "192.0.2.60", AddressFamily: AddressFamilyPreferIPv6},
			{Domain: "policy.example", Server: "", AddressFamily: AddressFamilyPreferIPv4},
			{Domain: "fail.example", Server: "192.0.2.61", AddressFamily: AddressFamilyIPv4},
			{Domain: "policyfail.example", Server: "", AddressFamily: AddressFamilyPreferIPv6},
		},
	}, dialer.dial)
	if err != nil {
		t.Fatal(err)
	}

	result, record, err := resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "rule.example", RecordType: RecordA, Binding: loopbackBinding,
	})
	if err != nil {
		t.Fatal(err)
	}
	if result.Address != "192.0.2.90" || result.MatchedRule != "rule.example" || result.AddressFamily != AddressFamilyPreferIPv6 {
		t.Fatalf("explicit rule result = %+v", result)
	}
	if record.Provider != "192.0.2.60" || record.Server != "192.0.2.60:53" || record.MatchedRule != "rule.example" ||
		record.AddressFamily != AddressFamilyPreferIPv6 {
		t.Fatalf("explicit rule record = %+v", record)
	}

	result, record, err = resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "policy.example", RecordType: RecordA, Binding: loopbackBinding,
	})
	if err != nil {
		t.Fatal(err)
	}
	if result.Address != "192.0.2.91" || result.MatchedRule != "policy.example" || result.AddressFamily != AddressFamilyPreferIPv4 {
		t.Fatalf("policy-only result = %+v", result)
	}
	if record.Server != "192.0.2.53:53" || record.MatchedRule != "policy.example" || record.AddressFamily != AddressFamilyPreferIPv4 {
		t.Fatalf("policy-only record = %+v", record)
	}

	_, failedRecord, err := resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "fail.example", RecordType: RecordA, Binding: loopbackBinding,
	})
	if err == nil {
		t.Fatal("expected explicit rule failure")
	}
	if failedRecord.Success || failedRecord.MatchedRule != "fail.example" || failedRecord.AddressFamily != AddressFamilyIPv4 ||
		failedRecord.Provider != "Domain rule" || failedRecord.Transport != "udp" || failedRecord.Server != "192.0.2.61" {
		t.Fatalf("explicit rule failure record = %+v", failedRecord)
	}

	_, policyFailedRecord, err := resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "policyfail.example", RecordType: RecordA, Binding: loopbackBinding,
	})
	if err == nil {
		t.Fatal("expected policy-only failure")
	}
	if policyFailedRecord.MatchedRule != "policyfail.example" || policyFailedRecord.AddressFamily != AddressFamilyPreferIPv6 ||
		policyFailedRecord.Provider != "Legacy DNS" || policyFailedRecord.Transport != "udp" || policyFailedRecord.Server != "" {
		t.Fatalf("policy-only failure record = %+v", policyFailedRecord)
	}
}

func TestDomainFamilyWireListenerReportsBlockedNodata(t *testing.T) {
	dialer := &domainFamilyDialer{replies: map[string]domainFamilyReply{
		"blocked.example": {v4: []string{"192.0.2.77"}, v6: []string{"2001:db8::77"}},
	}}
	resolver, err := New(context.Background(), Config{
		Policy:        PolicyOff,
		Strict:        true,
		LegacyServers: []string{"192.0.2.53"},
		QueryTimeout:  time.Second,
		CacheTTL:      time.Minute,
		DomainRules:   []DomainRule{{Domain: "blocked.example", Server: "", AddressFamily: AddressFamilyIPv4}},
	}, dialer.dial)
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

	queryWire := func(recordType uint16) []byte {
		packet, _, err := buildQuery("blocked.example", recordType)
		if err != nil {
			t.Fatal(err)
		}
		connection, err := net.Dial("udp4", listener.Addr())
		if err != nil {
			t.Fatal(err)
		}
		defer connection.Close()
		_ = connection.SetDeadline(time.Now().Add(2 * time.Second))
		if _, err := connection.Write(packet); err != nil {
			t.Fatal(err)
		}
		response := make([]byte, 4096)
		count, err := connection.Read(response)
		if err != nil {
			t.Fatal(err)
		}
		return response[:count]
	}

	blockedResponse := queryWire(dnsTypeAAAA)
	if len(blockedResponse) < 12 {
		t.Fatalf("short blocked response: %x", blockedResponse)
	}
	if flags := binary.BigEndian.Uint16(blockedResponse[2:4]); flags&0x000f != 0 || flags&0x8000 == 0 {
		t.Fatalf("blocked response flags = %#x", flags)
	}
	if answers := binary.BigEndian.Uint16(blockedResponse[6:8]); answers != 0 {
		t.Fatalf("blocked response answers = %d", answers)
	}

	allowedResponse := queryWire(dnsTypeA)
	if flags := binary.BigEndian.Uint16(allowedResponse[2:4]); flags&0x000f != 0 {
		t.Fatalf("allowed response flags = %#x", flags)
	}
	if answers := binary.BigEndian.Uint16(allowedResponse[6:8]); answers != 1 {
		t.Fatalf("allowed response answers = %d", answers)
	}

	records := resolver.Records()
	if len(records) != 2 {
		t.Fatalf("records = %#v", records)
	}
	allowedRecord, blockedRecord := records[0], records[1]
	if allowedRecord.Blocked || !allowedRecord.Success || allowedRecord.Address != "192.0.2.77" ||
		allowedRecord.MatchedRule != "blocked.example" || allowedRecord.AddressFamily != AddressFamilyIPv4 {
		t.Fatalf("allowed wire record = %+v", allowedRecord)
	}
	if !blockedRecord.Blocked || !blockedRecord.Success || blockedRecord.RecordType != RecordAAAA ||
		blockedRecord.MatchedRule != "blocked.example" || blockedRecord.AddressFamily != AddressFamilyIPv4 ||
		blockedRecord.Provider != "Domain rule" || blockedRecord.Transport != "rule" {
		t.Fatalf("blocked wire record = %+v", blockedRecord)
	}
	dialer.mu.Lock()
	dials := append([]string(nil), dialer.dials...)
	dialer.mu.Unlock()
	if len(dials) != 1 || !strings.Contains(dials[0], "192.0.2.53:53") {
		t.Fatalf("wire listener dialed upstream for blocked query: %#v", dials)
	}
}
