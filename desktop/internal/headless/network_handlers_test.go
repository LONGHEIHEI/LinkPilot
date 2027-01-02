package headless

import (
	"context"
	"encoding/json"
	"testing"
)

func directNetworkDiagnose(t *testing.T, s *Server, params string) *RPCError {
	t.Helper()
	_, rpcErr, _ := s.handleNetworkDiagnose(context.Background(), json.RawMessage(params))
	return rpcErr
}

func directNetworkRepair(t *testing.T, s *Server, params string) *RPCError {
	t.Helper()
	_, rpcErr, _ := s.handleNetworkRepair(context.Background(), json.RawMessage(params))
	return rpcErr
}

func assertRPCError(t *testing.T, rpcErr *RPCError, code int, kind string) {
	t.Helper()
	if rpcErr == nil || rpcErr.Code != code {
		t.Fatalf("rpc error = %+v, want code %d", rpcErr, code)
	}
	if rpcErr.Data == nil || rpcErr.Data["kind"] != kind {
		t.Fatalf("rpc error data = %+v, want kind %q", rpcErr.Data, kind)
	}
}

func TestNetworkMethodsAreWhitelisted(t *testing.T) {
	s := NewServer(&Services{}, nil)
	methods := s.SupportedMethods()
	want := map[string]bool{"network.diagnose": false, "network.repair": false}
	for _, method := range methods {
		if _, ok := want[method]; ok {
			want[method] = true
		}
	}
	for method, found := range want {
		if !found {
			t.Fatalf("method %q missing from whitelist", method)
		}
	}
	for _, method := range []string{"network.diagnose", "network.repair"} {
		if _, ok := phase1Handlers[method]; !ok {
			t.Fatalf("handler missing for %q", method)
		}
	}
}

func TestNetworkDiagnoseRejectsInvalidParamsAndUnavailableService(t *testing.T) {
	s := NewServer(&Services{}, nil)
	for _, test := range []struct {
		name   string
		params string
	}{
		{name: "unknown scope", params: `{"scope":"everything"}`},
		{name: "unknown field with scope", params: `{"scope":"local","extra":true}`},
		{name: "trailing json", params: `{"scope":"all"} {"scope":"local"}`},
		{name: "wrong shape", params: `[]`},
		{name: "unknown only", params: `{"unexpected":1}`},
	} {
		t.Run(test.name, func(t *testing.T) {
			assertRPCError(t, directNetworkDiagnose(t, s, test.params), CodeInvalidParams, "invalid_params")
		})
	}

	for _, params := range []string{``, `null`, `{}`, `{"scope":""}`, `{"scope":"all"}`, `{"scope":"local"}`, `{"scope":"connectivity"}`} {
		if rpcErr := directNetworkDiagnose(t, s, params); rpcErr == nil ||
			rpcErr.Code != CodeServiceError || rpcErr.Data["kind"] != "service_error" {
			t.Fatalf("params %q error = %+v", params, rpcErr)
		}
	}

	nilServices := NewServer(nil, nil)
	assertRPCError(t, directNetworkDiagnose(t, nilServices, `{"scope":"all"}`), CodeServiceError, "service_error")
}

func TestNetworkRepairRejectsInvalidParamsAndUnavailableService(t *testing.T) {
	s := NewServer(&Services{}, nil)
	for _, test := range []struct {
		name   string
		params string
	}{
		{name: "unknown action", params: `{"actions":["shell.exec"],"confirm":true}`},
		{name: "empty action", params: `{"actions":[" "],"confirm":true}`},
		{name: "duplicate action", params: `{"actions":["tun.cleanup_stale"," tun.cleanup_stale "],"confirm":true}`},
		{name: "empty params", params: ``},
		{name: "null params", params: `null`},
		{name: "missing confirm", params: `{"actions":["tun.cleanup_stale"]}`},
		{name: "confirm false", params: `{"actions":["tun.cleanup_stale"],"confirm":false}`},
		{name: "confirm wrong type", params: `{"actions":["tun.cleanup_stale"],"confirm":"yes"}`},
		{name: "unknown field", params: `{"actions":["tun.cleanup_stale"],"confirm":true,"extra":1}`},
		{name: "trailing json", params: `{"actions":["tun.cleanup_stale"],"confirm":true} {}`},
		{name: "wrong shape", params: `{"actions":"tun.cleanup_stale","confirm":true}`},
	} {
		t.Run(test.name, func(t *testing.T) {
			assertRPCError(t, directNetworkRepair(t, s, test.params), CodeInvalidParams, "invalid_params")
		})
	}

	for _, params := range []string{
		`{"confirm":true}`,
		`{"actions":["tun.cleanup_stale"],"confirm":true}`,
		`{"actions":[],"dry_run":true}`,
	} {
		if rpcErr := directNetworkRepair(t, s, params); rpcErr == nil ||
			rpcErr.Code != CodeServiceError || rpcErr.Data["kind"] != "service_error" {
			t.Fatalf("params %q error = %+v", params, rpcErr)
		}
	}

	nilServices := NewServer(nil, nil)
	assertRPCError(
		t,
		directNetworkRepair(t, nilServices, `{"actions":["tun.cleanup_stale"],"confirm":true}`),
		CodeServiceError,
		"service_error",
	)
}

func TestNetworkHandlersThroughSessionRejectWithoutTouchingSystem(t *testing.T) {
	srv, _ := newTestServices(t)
	session := startSession(t, NewServer(srv, nil))
	handshake := session.handshake()
	var hello struct {
		Methods []string `json:"methods"`
		Events  []string `json:"events"`
	}
	decodeResult(t, handshake, &hello)
	found := map[string]bool{}
	for _, method := range hello.Methods {
		found[method] = true
	}
	if !found["network.diagnose"] || !found["network.repair"] {
		t.Fatalf("handshake methods missing network methods: %#v", hello.Methods)
	}

	expectRPCError(t, session.call(2, "network.diagnose", map[string]any{"scope": "bad"}, 0), CodeInvalidParams, "invalid_params")
	expectRPCError(t, session.call(3, "network.diagnose", map[string]any{"scope": "all", "extra": 1}, 0), CodeInvalidParams, "invalid_params")
	expectRPCError(t, session.call(4, "network.repair", map[string]any{
		"actions": []string{"shell.exec"}, "confirm": true,
	}, 0), CodeInvalidParams, "invalid_params")
	expectRPCError(t, session.call(5, "network.repair", map[string]any{
		"actions": []string{"tun.cleanup_stale"},
	}, 0), CodeInvalidParams, "invalid_params")
}
