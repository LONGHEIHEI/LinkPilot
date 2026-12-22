package proxy

import (
	"context"
	"encoding/binary"
	"net"
	"strings"
	"testing"
	"time"

	"github.com/LONGHEIHEI/LinkPilot/engine/internal/dns"
)

func buildTestDNSQuery(domain string) []byte {
	packet := make([]byte, 12)
	binary.BigEndian.PutUint16(packet[0:2], 0x1234)
	binary.BigEndian.PutUint16(packet[2:4], 0x0100)
	binary.BigEndian.PutUint16(packet[4:6], 1)
	for _, label := range strings.Split(domain, ".") {
		packet = append(packet, byte(len(label)))
		packet = append(packet, label...)
	}
	packet = append(packet, 0, 0, 1, 0, 1)
	return packet
}

func TestProxyExposesLoopbackDNSListenerAndRecordsWireQueries(t *testing.T) {
	server, err := New(Config{
		ListenHost: "127.0.0.1",
		Adapters:   []Adapter{{Name: "loopback", SourceIP: "127.0.0.1"}},
		DNS: dns.Config{
			Policy:        dns.PolicyOff,
			Strict:        true,
			LegacyServers: []string{"192.0.2.53"},
			QueryTimeout:  150 * time.Millisecond,
		},
	})
	if err != nil {
		t.Fatal(err)
	}
	endpoints, err := server.Start()
	if err != nil {
		t.Fatal(err)
	}
	defer func() {
		ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
		defer cancel()
		_ = server.Stop(ctx)
	}()
	if endpoints.DNS == "" {
		t.Fatal("proxy start did not expose a DNS listener endpoint")
	}
	host, _, err := net.SplitHostPort(endpoints.DNS)
	if err != nil || host != "127.0.0.1" {
		t.Fatalf("DNS endpoint is not loopback: %q (%v)", endpoints.DNS, err)
	}
	if err := server.SetDNSEgressAdapter("unknown"); err == nil {
		t.Fatal("accepted unknown DNS egress adapter")
	}
	if err := server.SetDNSEgressAdapter("loopback"); err != nil {
		t.Fatalf("set loopback egress failed: %v", err)
	}
	connection, err := net.Dial("udp4", endpoints.DNS)
	if err != nil {
		t.Fatal(err)
	}
	defer connection.Close()
	_ = connection.SetDeadline(time.Now().Add(3 * time.Second))
	if _, err := connection.Write(buildTestDNSQuery("wire.example")); err != nil {
		t.Fatal(err)
	}
	response := make([]byte, 4096)
	count, err := connection.Read(response)
	if err != nil {
		t.Fatal(err)
	}
	if count < 12 || binary.BigEndian.Uint16(response[0:2]) != 0x1234 {
		t.Fatalf("unexpected DNS response: %v", response[:count])
	}
	if binary.BigEndian.Uint16(response[2:4])&0x8000 == 0 {
		t.Fatal("wire response is not marked as a response")
	}
	if binary.BigEndian.Uint16(response[2:4])&0x000f == 0 {
		t.Fatal("failed resolution response must carry a non-NOERROR RCODE")
	}
	deadline := time.Now().Add(2 * time.Second)
	for {
		records, ok := server.DNSRecords()
		if ok && len(records) == 1 {
			if records[0].Domain != "wire.example" || records[0].Adapter != "loopback" ||
				records[0].Policy != dns.PolicyOff || records[0].RecordType != dns.RecordA {
				t.Fatalf("wire DNS record = %+v", records[0])
			}
			return
		}
		if time.Now().After(deadline) {
			t.Fatalf("wire DNS query was not recorded: %#v", records)
		}
		time.Sleep(10 * time.Millisecond)
	}
}
