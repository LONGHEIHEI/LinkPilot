package headless

import (
	"strings"
	"testing"
)

func TestPhase1DNSStatusUnavailableCore(t *testing.T) {
	srv, dir := newTestServices(t)
	session := startSession(t, NewServer(srv, nil))
	session.handshake()
	msg := session.call(2, "dns.status", nil, 0)
	rpcErr := expectRPCError(t, msg, CodeServiceError, "service_error")
	if rpcErr.Message == "" {
		t.Fatal("dns.status error message is empty")
	}
	if strings.Contains(rpcErr.Message, dir) {
		t.Fatalf("dns.status error leaked local path: %s", rpcErr.Message)
	}
}
