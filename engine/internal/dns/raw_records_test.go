package dns

import (
	"bytes"
	"context"
	"encoding/binary"
	"errors"
	"io"
	"net"
	"net/http"
	"strings"
	"sync"
	"testing"
	"time"
)

func rawTestWireName(domain string) []byte {
	var name []byte
	for _, label := range strings.Split(domain, ".") {
		name = append(name, byte(len(label)))
		name = append(name, label...)
	}
	return append(name, 0)
}

func appendSVCBParam(data []byte, key uint16, value []byte) []byte {
	data = binary.BigEndian.AppendUint16(data, key)
	data = binary.BigEndian.AppendUint16(data, uint16(len(value)))
	return append(data, value...)
}

func testHTTPSRData() []byte {
	// priority 1, target "." + alpn=h2,h3, ipv4hint, binary ECH config, ipv6hint.
	data := []byte{0x00, 0x01, 0x00}
	data = appendSVCBParam(data, 1, []byte{2, 'h', '2', 2, 'h', '3'})
	data = appendSVCBParam(data, 4, []byte{192, 0, 2, 1})
	data = appendSVCBParam(data, 5, []byte{0xfe, 0x0d, 0x01, 0x02, 0x00, 0x03, 0xff, 0x00, 0x7f})
	data = appendSVCBParam(data, 6, bytes.Repeat([]byte{0x20, 0x01, 0x0d, 0xb8}, 4))
	return data
}

func testSVCBRData() []byte {
	data := []byte{0x00, 0x01}
	data = append(data, rawTestWireName("svc.example")...)
	data = appendSVCBParam(data, 1, []byte{2, 'h', '2'})
	return data
}

func testTXTRData() []byte {
	return []byte{5, 'h', 'e', 'l', 'l', 'o', 3, 'd', 'n', 's'}
}

func appendRawTestAnswer(response []byte, recordType uint16, ttl uint32, rdata []byte) []byte {
	response = append(response, 0xc0, 0x0c)
	response = binary.BigEndian.AppendUint16(response, recordType)
	response = binary.BigEndian.AppendUint16(response, 1)
	response = binary.BigEndian.AppendUint32(response, ttl)
	response = binary.BigEndian.AppendUint16(response, uint16(len(rdata)))
	return append(response, rdata...)
}

func rawTestResponse(query []byte, recordType uint16, ttl uint32, rdatas ...[]byte) ([]byte, error) {
	if len(query) < 12 {
		return nil, errors.New("short test query")
	}
	response := make([]byte, 12, 64)
	copy(response[0:2], query[0:2])
	binary.BigEndian.PutUint16(response[2:4], 0x8180)
	binary.BigEndian.PutUint16(response[4:6], 1)
	binary.BigEndian.PutUint16(response[6:8], uint16(len(rdatas)))
	response = append(response, query[12:]...)
	for _, rdata := range rdatas {
		response = appendRawTestAnswer(response, recordType, ttl, rdata)
	}
	return response, nil
}

func rawTestQueryType(packet []byte) (uint16, bool) {
	if len(packet) < 12 {
		return 0, false
	}
	offset := 12
	for offset < len(packet) {
		length := int(packet[offset])
		if length == 0 {
			offset++
			break
		}
		if length&0xc0 != 0 || length > 63 {
			return 0, false
		}
		offset += 1 + length
		if offset > len(packet) {
			return 0, false
		}
	}
	if offset+4 > len(packet) {
		return 0, false
	}
	return binary.BigEndian.Uint16(packet[offset : offset+2]), true
}

func sendRawTestUDP(t *testing.T, address string, packet []byte) []byte {
	t.Helper()
	connection, err := net.Dial("udp4", address)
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
	return response[:count]
}

func sendRawTestTCP(t *testing.T, address string, packet []byte) []byte {
	t.Helper()
	connection, err := net.Dial("tcp4", address)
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
	return response
}

func TestNormalizeRecordTypeSupportsRawTypes(t *testing.T) {
	cases := []struct {
		input string
		want  RecordType
		wire  uint16
	}{
		{"", RecordA, dnsTypeA},
		{"a", RecordA, dnsTypeA},
		{"AAAA", RecordAAAA, dnsTypeAAAA},
		{"txt", RecordTXT, dnsTypeTXT},
		{"SVCB", RecordSVCB, dnsTypeSVCB},
		{" https ", RecordHTTPS, dnsTypeHTTPS},
	}
	for _, test := range cases {
		recordType, wireType, err := normalizeRecordType(RecordType(test.input))
		if err != nil || recordType != test.want || wireType != test.wire {
			t.Fatalf("normalizeRecordType(%q) = %q/%d/%v, want %q/%d", test.input, recordType, wireType, err, test.want, test.wire)
		}
	}
	for _, invalid := range []RecordType{"ANY", "MX", "NS"} {
		if _, _, err := normalizeRecordType(invalid); err == nil {
			t.Fatalf("normalizeRecordType(%q) unexpectedly succeeded", invalid)
		}
	}
}

func TestParseRawRecordResponsesAndValidation(t *testing.T) {
	httpsData := testHTTPSRData()
	query, queryID, err := buildQuery("linux.do", dnsTypeHTTPS)
	if err != nil {
		t.Fatal(err)
	}
	response, err := rawTestResponse(query, dnsTypeHTTPS, 120, httpsData)
	if err != nil {
		t.Fatal(err)
	}
	answer, err := parseResponse(response, queryID, dnsTypeHTTPS)
	if err != nil {
		t.Fatal(err)
	}
	if answer.Address != "" || len(answer.Addresses) != 0 || len(answer.Raw) != 1 ||
		answer.TTL != 120*time.Second {
		t.Fatalf("HTTPS answer = %+v", answer)
	}
	record := answer.Raw[0]
	if record.Type != dnsTypeHTTPS || record.TTL != 120*time.Second ||
		!bytes.Equal(record.Data, httpsData) ||
		!bytes.Equal(record.Name, rawTestWireName("linux.do")) {
		t.Fatalf("HTTPS record = %+v", record)
	}

	svcbData := testSVCBRData()
	query, queryID, err = buildQuery("example.com", dnsTypeSVCB)
	if err != nil {
		t.Fatal(err)
	}
	response, err = rawTestResponse(query, dnsTypeSVCB, 300, svcbData)
	if err != nil {
		t.Fatal(err)
	}
	answer, err = parseResponse(response, queryID, dnsTypeSVCB)
	if err != nil || len(answer.Raw) != 1 || !bytes.Equal(answer.Raw[0].Data, svcbData) {
		t.Fatalf("SVCB answer = %+v err=%v", answer, err)
	}

	txtData := testTXTRData()
	query, queryID, err = buildQuery("example.com", dnsTypeTXT)
	if err != nil {
		t.Fatal(err)
	}
	response, err = rawTestResponse(query, dnsTypeTXT, 30, txtData)
	if err != nil {
		t.Fatal(err)
	}
	answer, err = parseResponse(response, queryID, dnsTypeTXT)
	if err != nil || len(answer.Raw) != 1 || !bytes.Equal(answer.Raw[0].Data, txtData) {
		t.Fatalf("TXT answer = %+v err=%v", answer, err)
	}

	// Multiple raw records keep their order and use the minimum TTL.
	query, queryID, err = buildQuery("linux.do", dnsTypeHTTPS)
	if err != nil {
		t.Fatal(err)
	}
	response = make([]byte, 12, 256)
	copy(response[0:2], query[0:2])
	binary.BigEndian.PutUint16(response[2:4], 0x8180)
	binary.BigEndian.PutUint16(response[4:6], 1)
	binary.BigEndian.PutUint16(response[6:8], 2)
	response = append(response, query[12:]...)
	response = appendRawTestAnswer(response, dnsTypeHTTPS, 300, httpsData)
	response = appendRawTestAnswer(response, dnsTypeHTTPS, 60, httpsData)
	answer, err = parseResponse(response, queryID, dnsTypeHTTPS)
	if err != nil || len(answer.Raw) != 2 || answer.TTL != 60*time.Second {
		t.Fatalf("multi HTTPS answer = %+v err=%v", answer, err)
	}

	// NOERROR with no matching raw records is a valid NODATA answer.
	query, queryID, err = buildQuery("nodata.example", dnsTypeHTTPS)
	if err != nil {
		t.Fatal(err)
	}
	response, err = rawTestResponse(query, dnsTypeHTTPS, 60)
	if err != nil {
		t.Fatal(err)
	}
	answer, err = parseResponse(response, queryID, dnsTypeHTTPS)
	if err != nil || len(answer.Raw) != 0 || answer.Address != "" {
		t.Fatalf("NODATA answer = %+v err=%v", answer, err)
	}

	// Compressed SVCB TargetName pointers and malformed params/TXT framing are
	// rejected instead of being copied into a response they cannot reference.
	badCases := []struct {
		name       string
		recordType uint16
		data       []byte
	}{
		{"svcb-compressed-target", dnsTypeHTTPS, []byte{0x00, 0x01, 0xc0, 0x0c}},
		{"svcb-truncated-param", dnsTypeSVCB, append([]byte{0x00, 0x01, 0x00, 0x00, 0x01, 0x00, 0x05}, 'a')},
		{"txt-truncated-string", dnsTypeTXT, []byte{0x02, 'a'}},
	}
	for _, test := range badCases {
		query, queryID, err := buildQuery("bad.example", test.recordType)
		if err != nil {
			t.Fatal(err)
		}
		response, err := rawTestResponse(query, test.recordType, 60, test.data)
		if err != nil {
			t.Fatal(err)
		}
		answer, err := parseResponse(response, queryID, test.recordType)
		if err != nil || len(answer.Raw) != 0 {
			t.Fatalf("%s: answer = %+v err=%v", test.name, answer, err)
		}
	}
}

func TestListenerPassesThroughRawRecords(t *testing.T) {
	httpsData := testHTTPSRData()
	svcbData := testSVCBRData()
	txtData := testTXTRData()
	listener, err := StartListener(context.Background(), func(_ context.Context, domain string, recordType RecordType) (Result, error) {
		expires := time.Now().Add(2 * time.Minute)
		result := Result{Domain: domain, RecordType: recordType, ExpiresAt: &expires}
		switch recordType {
		case RecordHTTPS:
			result.rawRecords = []rawRecord{{
				Name: rawTestWireName("cdn.linux.do"),
				Type: dnsTypeHTTPS,
				TTL:  120 * time.Second,
				Data: append([]byte(nil), httpsData...),
			}}
		case RecordSVCB:
			// Empty Name exercises the question-name pointer fallback.
			result.rawRecords = []rawRecord{{
				Type: dnsTypeSVCB,
				TTL:  90 * time.Second,
				Data: append([]byte(nil), svcbData...),
			}}
		case RecordTXT:
			result.rawRecords = []rawRecord{{
				Name: rawTestWireName("linux.do"),
				Type: dnsTypeTXT,
				TTL:  45 * time.Second,
				Data: append([]byte(nil), txtData...),
			}}
		case RecordA:
			result.Address = "192.0.2.44"
			result.Addresses = []string{"192.0.2.44"}
		default:
			return Result{}, errors.New("unexpected record type")
		}
		return result, nil
	})
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = listener.Close() }()

	cases := []struct {
		name       string
		recordType uint16
		wantName   []byte
		wantData   []byte
	}{
		{"HTTPS", dnsTypeHTTPS, rawTestWireName("cdn.linux.do"), httpsData},
		{"SVCB", dnsTypeSVCB, rawTestWireName("linux.do"), svcbData},
		{"TXT", dnsTypeTXT, rawTestWireName("linux.do"), txtData},
	}
	for _, test := range cases {
		t.Run(test.name, func(t *testing.T) {
			packet, id, err := buildQuery("linux.do", test.recordType)
			if err != nil {
				t.Fatal(err)
			}
			response := sendRawTestUDP(t, listener.Addr(), packet)
			if code := binary.BigEndian.Uint16(response[2:4]) & 0x000f; code != 0 {
				t.Fatalf("rcode = %d, want 0", code)
			}
			if answers := binary.BigEndian.Uint16(response[6:8]); answers != 1 {
				t.Fatalf("answer count = %d, want 1", answers)
			}
			parsed, err := parseResponse(response, id, test.recordType)
			if err != nil {
				t.Fatal(err)
			}
			if len(parsed.Raw) != 1 || parsed.Raw[0].Type != test.recordType ||
				!bytes.Equal(parsed.Raw[0].Data, test.wantData) ||
				!bytes.Equal(parsed.Raw[0].Name, test.wantName) {
				t.Fatalf("parsed = %+v", parsed)
			}
			if parsed.Raw[0].TTL <= 0 || parsed.Raw[0].TTL > 120*time.Second {
				t.Fatalf("TTL = %s", parsed.Raw[0].TTL)
			}
		})
	}

	tcpPacket, tcpID, err := buildQuery("linux.do", dnsTypeHTTPS)
	if err != nil {
		t.Fatal(err)
	}
	tcpResponse := sendRawTestTCP(t, listener.Addr(), tcpPacket)
	tcpParsed, err := parseResponse(tcpResponse, tcpID, dnsTypeHTTPS)
	if err != nil || len(tcpParsed.Raw) != 1 || !bytes.Equal(tcpParsed.Raw[0].Data, httpsData) {
		t.Fatalf("TCP HTTPS response = %+v err=%v", tcpParsed, err)
	}

	aPacket, aID, err := buildQuery("linux.do", dnsTypeA)
	if err != nil {
		t.Fatal(err)
	}
	aResponse := sendRawTestUDP(t, listener.Addr(), aPacket)
	aParsed, err := parseResponse(aResponse, aID, dnsTypeA)
	if err != nil || aParsed.Address != "192.0.2.44" {
		t.Fatalf("A response = %+v err=%v", aParsed, err)
	}

	for _, unsupported := range []uint16{2, 255} {
		packet, _, err := buildQuery("linux.do", unsupported)
		if err != nil {
			t.Fatal(err)
		}
		response := sendRawTestUDP(t, listener.Addr(), packet)
		if code := binary.BigEndian.Uint16(response[2:4]) & 0x000f; code != 4 {
			t.Fatalf("qtype %d rcode = %d, want NOTIMP 4", unsupported, code)
		}
	}
}

func TestResolverLegacyUDPPassesThroughRawRecords(t *testing.T) {
	httpsData := testHTTPSRData()
	var dials int
	dial := func(_ context.Context, network string, _ string, _ Binding) (net.Conn, error) {
		dials++
		client, server := net.Pipe()
		go func() {
			defer server.Close()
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
			recordType, ok := rawTestQueryType(query)
			if !ok || recordType != dnsTypeHTTPS {
				return
			}
			response, err := rawTestResponse(query, dnsTypeHTTPS, 120, httpsData)
			if err != nil {
				return
			}
			if strings.HasPrefix(network, "tcp") {
				_ = binary.Write(server, binary.BigEndian, uint16(len(response)))
			}
			_, _ = server.Write(response)
		}()
		return client, nil
	}
	resolver, err := New(context.Background(), Config{
		Policy:        PolicyOff,
		LegacyServers: []string{"192.0.2.53"},
		Strict:        true,
		CacheTTL:      time.Minute,
		QueryTimeout:  time.Second,
	}, dial)
	if err != nil {
		t.Fatal(err)
	}
	result, err := resolver.Resolve(context.Background(), Query{
		Domain: "linux.do", RecordType: RecordHTTPS, Binding: loopbackBinding,
	})
	if err != nil {
		t.Fatal(err)
	}
	if result.Transport != "udp" || len(result.rawRecords) != 1 ||
		!bytes.Equal(result.rawRecords[0].Data, httpsData) || dials != 1 {
		t.Fatalf("result = %+v dials=%d", result, dials)
	}
}

func TestResolverRawRecordsViaDoHAndAddressFamilyRule(t *testing.T) {
	httpsData := testHTTPSRData()
	svcbData := testSVCBRData()
	txtData := testTXTRData()
	var mu sync.Mutex
	var requested []uint16
	recordQueryType := func(qtype uint16) {
		mu.Lock()
		requested = append(requested, qtype)
		mu.Unlock()
	}
	takeRequested := func() []uint16 {
		mu.Lock()
		defer mu.Unlock()
		result := append([]uint16(nil), requested...)
		requested = nil
		return result
	}
	f := newDoHFixture(t, true, func(w http.ResponseWriter, req *http.Request) {
		packet, err := io.ReadAll(req.Body)
		if err != nil {
			t.Errorf("read DoH request: %v", err)
			return
		}
		qtype, ok := rawTestQueryType(packet)
		if !ok {
			t.Errorf("malformed DoH query")
			return
		}
		recordQueryType(qtype)
		var response []byte
		switch qtype {
		case dnsTypeHTTPS:
			response, err = rawTestResponse(packet, dnsTypeHTTPS, 120, httpsData)
		case dnsTypeSVCB:
			response, err = rawTestResponse(packet, dnsTypeSVCB, 90, svcbData)
		case dnsTypeTXT:
			response, err = rawTestResponse(packet, dnsTypeTXT, 45, txtData)
		case dnsTypeA:
			response, err = answerForQueryRaw(packet, dnsTypeA, "192.0.2.44", 60)
		case dnsTypeAAAA:
			response, err = answerForQueryRaw(packet, dnsTypeAAAA, "2001:db8::44", 60)
		default:
			t.Errorf("unexpected DoH qtype %d", qtype)
			return
		}
		if err != nil {
			t.Errorf("build DoH response: %v", err)
			return
		}
		w.Header().Set("Content-Type", "application/dns-message")
		_, _ = w.Write(response)
	})
	original := providerEndpoints[PolicyAliDNS]
	providerEndpoints[PolicyAliDNS] = []Endpoint{f.endpoint}
	t.Cleanup(func() { providerEndpoints[PolicyAliDNS] = original })
	if err := f.resolver.Configure(Config{
		Policy:       PolicyAliDNS,
		QueryTimeout: time.Second,
		CacheTTL:     time.Minute,
		DomainRules:  []DomainRule{{Domain: "linux.do", AddressFamily: AddressFamilyIPv4}},
	}); err != nil {
		t.Fatal(err)
	}
	f.trust(t, loopbackBinding, f.endpoint)

	query := func(recordType RecordType) (Result, Record, error) {
		return f.resolver.ResolveWithRecord(context.Background(), Query{
			Domain: "linux.do", RecordType: recordType, Binding: loopbackBinding,
		})
	}

	https, httpsRecord, err := query(RecordHTTPS)
	if err != nil {
		t.Fatal(err)
	}
	if https.RecordType != RecordHTTPS || https.Transport != "doh" || https.Blocked ||
		https.AddressFamily != AddressFamilyIPv4 || https.MatchedRule != "linux.do" ||
		len(https.Addresses) != 0 || len(https.rawRecords) != 1 ||
		!bytes.Equal(https.rawRecords[0].Data, httpsData) || https.ExpiresAt == nil {
		t.Fatalf("HTTPS result = %+v", https)
	}
	if !httpsRecord.Success || httpsRecord.RecordType != RecordHTTPS ||
		httpsRecord.MatchedRule != "linux.do" || httpsRecord.AddressFamily != AddressFamilyIPv4 ||
		len(httpsRecord.Addresses) != 0 {
		t.Fatalf("HTTPS record = %+v", httpsRecord)
	}
	if got := takeRequested(); len(got) != 1 || got[0] != dnsTypeHTTPS {
		t.Fatalf("HTTPS upstream qtypes = %v", got)
	}

	svcb, _, err := query(RecordSVCB)
	if err != nil || len(svcb.rawRecords) != 1 || !bytes.Equal(svcb.rawRecords[0].Data, svcbData) {
		t.Fatalf("SVCB result = %+v err=%v", svcb, err)
	}
	if got := takeRequested(); len(got) != 1 || got[0] != dnsTypeSVCB {
		t.Fatalf("SVCB upstream qtypes = %v", got)
	}

	txt, _, err := query(RecordTXT)
	if err != nil || len(txt.rawRecords) != 1 || !bytes.Equal(txt.rawRecords[0].Data, txtData) {
		t.Fatalf("TXT result = %+v err=%v", txt, err)
	}
	if got := takeRequested(); len(got) != 1 || got[0] != dnsTypeTXT {
		t.Fatalf("TXT upstream qtypes = %v", got)
	}

	a, _, err := query(RecordA)
	if err != nil || a.Address != "192.0.2.44" || a.Blocked {
		t.Fatalf("A result = %+v err=%v", a, err)
	}
	if got := takeRequested(); len(got) != 1 || got[0] != dnsTypeA {
		t.Fatalf("A upstream qtypes = %v", got)
	}

	aaaa, aaaaRecord, err := query(RecordAAAA)
	if err != nil || !aaaa.Blocked || !aaaaRecord.Blocked || aaaaRecord.RecordType != RecordAAAA {
		t.Fatalf("AAAA result = %+v record=%+v err=%v", aaaa, aaaaRecord, err)
	}
	if got := takeRequested(); len(got) != 0 {
		t.Fatalf("blocked AAAA reached upstream: %v", got)
	}

	cached, _, err := query(RecordHTTPS)
	if err != nil || !cached.Cached || len(cached.rawRecords) != 1 ||
		!bytes.Equal(cached.rawRecords[0].Data, httpsData) {
		t.Fatalf("cached HTTPS result = %+v err=%v", cached, err)
	}
	if got := takeRequested(); len(got) != 0 {
		t.Fatalf("cached HTTPS reached upstream: %v", got)
	}
	cached.rawRecords[0].Data[0] ^= 0xff
	again, _, err := query(RecordHTTPS)
	if err != nil || !bytes.Equal(again.rawRecords[0].Data, httpsData) {
		t.Fatalf("cache payload was mutated through result: %+v err=%v", again, err)
	}

	// Full wire listener -> resolver -> DoH passthrough.
	f.resolver.ClearCache()
	listener, err := StartListener(context.Background(), func(ctx context.Context, domain string, recordType RecordType) (Result, error) {
		return f.resolver.Resolve(ctx, Query{Domain: domain, RecordType: recordType, Binding: loopbackBinding})
	})
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = listener.Close() }()
	packet, id, err := buildQuery("linux.do", dnsTypeHTTPS)
	if err != nil {
		t.Fatal(err)
	}
	response := sendRawTestUDP(t, listener.Addr(), packet)
	if code := binary.BigEndian.Uint16(response[2:4]) & 0x000f; code != 0 {
		t.Fatalf("wire HTTPS rcode = %d", code)
	}
	parsed, err := parseResponse(response, id, dnsTypeHTTPS)
	if err != nil || len(parsed.Raw) != 1 || !bytes.Equal(parsed.Raw[0].Data, httpsData) {
		t.Fatalf("wire HTTPS response = %+v err=%v", parsed, err)
	}
	if got := takeRequested(); len(got) != 1 || got[0] != dnsTypeHTTPS {
		t.Fatalf("wire HTTPS upstream qtypes = %v", got)
	}
}

func TestRewriteNonAddressTypesReturnNodata(t *testing.T) {
	dial := func(context.Context, string, string, Binding) (net.Conn, error) {
		t.Fatal("rewrite lookup dialed upstream")
		return nil, errors.New("unreachable")
	}
	resolver, err := New(context.Background(), Config{
		Policy:        PolicyOff,
		LegacyServers: []string{"192.0.2.53"},
		Rewrites: []RewriteRule{
			{Pattern: "v4.example", Targets: []string{"192.0.2.5"}, Enabled: true},
		},
	}, dial)
	if err != nil {
		t.Fatal(err)
	}
	result, record, err := resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "v4.example", RecordType: RecordHTTPS, Binding: loopbackBinding,
	})
	if err != nil || !record.Success || result.Blocked || result.Address != "" ||
		len(result.Addresses) != 0 || len(result.rawRecords) != 0 ||
		result.Transport != "hosts" || result.RewriteRule != "v4.example" {
		t.Fatalf("rewrite HTTPS result=%+v record=%+v err=%v", result, record, err)
	}
}
