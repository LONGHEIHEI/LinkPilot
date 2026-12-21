package proxy

import (
	"context"
	"testing"

	"github.com/LONGHEIHEI/LinkPilot/engine/internal/dns"
)

func TestClearDNSCacheClearsResolverOnlyWhileRunning(t *testing.T) {
	server, err := New(Config{Adapters: []Adapter{{Name: "v6", SourceIPv6: "::1"}}})
	if err != nil {
		t.Fatal(err)
	}
	if cleared, ok := server.ClearDNSCache(); ok || cleared != 0 {
		t.Fatalf("ClearDNSCache before start = (%d, %v), want (0, false)", cleared, ok)
	}
	if _, err := server.Start(); err != nil {
		t.Fatal(err)
	}
	defer stopServer(t, server)
	dualStackTestResolver(t, server, []string{"192.0.2.44"}, []string{"2001:db8::44"}, 0)
	result, err := server.ResolveDNS(context.Background(), "clear.example", "v6", dns.RecordA)
	if err != nil || result.Cached {
		t.Fatalf("initial resolve = %+v, err = %v", result, err)
	}
	if status, ok := server.DNSStatus(); !ok || status.CacheEntries != 1 {
		t.Fatalf("DNSStatus before clear = (%+v, %v)", status, ok)
	}
	cleared, ok := server.ClearDNSCache()
	if !ok || cleared != 1 {
		t.Fatalf("ClearDNSCache = (%d, %v), want (1, true)", cleared, ok)
	}
	if status, ok := server.DNSStatus(); !ok || status.CacheEntries != 0 {
		t.Fatalf("DNSStatus after clear = (%+v, %v)", status, ok)
	}
	if cleared, ok := server.ClearDNSCache(); !ok || cleared != 0 {
		t.Fatalf("second ClearDNSCache = (%d, %v), want (0, true)", cleared, ok)
	}
	result, err = server.ResolveDNS(context.Background(), "clear.example", "v6", dns.RecordA)
	if err != nil || result.Cached {
		t.Fatalf("resolve after clear = %+v, err = %v", result, err)
	}
}
