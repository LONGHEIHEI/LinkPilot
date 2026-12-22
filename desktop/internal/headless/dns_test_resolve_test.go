package headless

import "testing"

func TestPhase1DNSTestResolveValidatesDomain(t *testing.T) {
	srv, _ := newTestServices(t)
	session := startSession(t, NewServer(srv, nil))
	session.handshake()
	expectRPCError(t, session.call(2, "dns.testResolve", map[string]any{}, 0), CodeInvalidParams, "invalid_params")
	expectRPCError(t, session.call(3, "dns.testResolve", map[string]any{"domain": "  "}, 0), CodeInvalidParams, "invalid_params")
}
