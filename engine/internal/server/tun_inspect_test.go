package server

import (
	"context"
	"errors"
	"io"
	"strings"
	"testing"

	api "github.com/LONGHEIHEI/LinkPilot/engine/internal/api/v1"
	"github.com/LONGHEIHEI/LinkPilot/engine/internal/protocol"
	engineRuntime "github.com/LONGHEIHEI/LinkPilot/engine/internal/runtime"
	"github.com/LONGHEIHEI/LinkPilot/engine/internal/tun"
)

func TestTunInspectIsClassifiedAsSlowReadOnly(t *testing.T) {
	cases := []struct {
		line string
		want bool
	}{
		{line: `{"protocol":1,"id":"1","method":"tun.inspect"}`, want: true},
		{line: `{"protocol":1,"id":"1","method":"hotspot.inspect"}`, want: true},
		{line: `{"protocol":1,"id":"1","method":"tun.recover"}`, want: false},
		{line: `{"protocol":1,"id":"1","method":"engine.status"}`, want: false},
		{line: `not json`, want: false},
	}
	for _, test := range cases {
		if got := isSlowReadOnlyRequest([]byte(test.line)); got != test.want {
			t.Fatalf("isSlowReadOnlyRequest(%s) = %v, want %v", test.line, got, test.want)
		}
	}
}

func TestTunInspectReportsOwnedStateWithoutElevation(t *testing.T) {
	s := newTestServer(strings.NewReader(""), io.Discard, Metadata{})
	s.identity.Elevated = false
	calls := 0
	s.inspectTun = func(context.Context) (tun.InspectResult, error) {
		calls++
		return tun.InspectResult{
			Supported:        true,
			Owned:            true,
			Adapters:         []tun.InspectAdapter{{Name: "LinkPilot-Tun", InterfaceIndex: 30}},
			Devices:          []tun.InspectDevice{{InstanceID: "dev-1", FriendlyName: "sing-tun Tunnel"}},
			Routes:           []tun.InspectRoute{{DestinationPrefix: "0.0.0.0/0", InterfaceIndex: 30}},
			ActiveRouteCount: 1,
			HasDefaultRoute:  true,
		}, nil
	}
	response, shutdown := s.handle(
		context.Background(),
		[]byte(`{"protocol":1,"id":"inspect","method":"tun.inspect"}`),
	)
	if shutdown || response.Error != nil {
		t.Fatalf("unexpected response: %+v", response)
	}
	result, ok := response.Result.(tun.InspectResult)
	if !ok {
		t.Fatalf("result = %#v", response.Result)
	}
	if calls != 1 || !result.Supported || !result.Owned || len(result.Adapters) != 1 ||
		len(result.Routes) != 1 || result.ActiveRouteCount != 1 || !result.HasDefaultRoute {
		t.Fatalf("inspection result = %+v calls=%d", result, calls)
	}
}

func TestTunInspectFailureIsStructured(t *testing.T) {
	s := newTestServer(strings.NewReader(""), io.Discard, Metadata{})
	s.inspectTun = func(context.Context) (tun.InspectResult, error) {
		return tun.InspectResult{}, errors.New("inventory unavailable")
	}
	response, shutdown := s.handle(
		context.Background(),
		[]byte(`{"protocol":1,"id":"inspect","method":"tun.inspect"}`),
	)
	if shutdown || response.Error == nil || response.Error.Code != "tun_inspection_failed" {
		t.Fatalf("unexpected response: %+v", response)
	}
	if detail, ok := response.Error.Details["message"].(string); !ok || !strings.Contains(detail, "inventory unavailable") {
		t.Fatalf("failure details = %+v", response.Error.Details)
	}
}

func TestTunRecoverRequiresElevationAndStoppedEngine(t *testing.T) {
	t.Run("unprivileged", func(t *testing.T) {
		s := newTestServer(strings.NewReader(""), io.Discard, Metadata{})
		s.identity.Elevated = false
		recoverCalls := 0
		s.recoverTun = func(context.Context) error {
			recoverCalls++
			return nil
		}
		response := handleTunRecover(s)
		if response.Error == nil || response.Error.Code != "elevation_required" || recoverCalls != 0 {
			t.Fatalf("unexpected response: %+v recoverCalls=%d", response, recoverCalls)
		}
	})

	t.Run("engine running", func(t *testing.T) {
		s := newTestServer(strings.NewReader(""), io.Discard, Metadata{})
		s.identity.Elevated = true
		recoverCalls := 0
		s.recoverTun = func(context.Context) error {
			recoverCalls++
			return nil
		}
		if _, err := s.runtime.Transition(engineRuntime.StateStarting, "test"); err != nil {
			t.Fatal(err)
		}
		response := handleTunRecover(s)
		if response.Error == nil || response.Error.Code != "engine_running" || recoverCalls != 0 {
			t.Fatalf("unexpected response: %+v recoverCalls=%d", response, recoverCalls)
		}
	})

	t.Run("tun session running", func(t *testing.T) {
		controller := &fakeTunController{status: tun.Status{State: tun.StateRunning}}
		s := newServer(strings.NewReader(""), io.Discard, Metadata{}, controller)
		s.identity.Elevated = true
		recoverCalls := 0
		s.recoverTun = func(context.Context) error {
			recoverCalls++
			return nil
		}
		response := handleTunRecover(s)
		if response.Error == nil || response.Error.Code != "tun_running" || recoverCalls != 0 {
			t.Fatalf("unexpected response: %+v recoverCalls=%d", response, recoverCalls)
		}
	})
}

func TestTunRecoverExecutesCleanupThenVerifiesInspection(t *testing.T) {
	s := newTestServer(strings.NewReader(""), io.Discard, Metadata{})
	s.identity.Elevated = true
	steps := []string{}
	s.recoverTun = func(context.Context) error {
		steps = append(steps, "recover")
		return nil
	}
	s.inspectTun = func(context.Context) (tun.InspectResult, error) {
		steps = append(steps, "inspect")
		return tun.InspectResult{
			Supported: true,
			Adapters:  []tun.InspectAdapter{},
			Devices:   []tun.InspectDevice{},
			Routes:    []tun.InspectRoute{},
		}, nil
	}
	response, shutdown := s.handle(
		context.Background(),
		[]byte(`{"protocol":1,"id":"recover","method":"tun.recover"}`),
	)
	if shutdown || response.Error != nil {
		t.Fatalf("unexpected response: %+v", response)
	}
	if strings.Join(steps, ",") != "recover,inspect" {
		t.Fatalf("steps = %v", steps)
	}
	result, ok := response.Result.(api.TunRecoverResult)
	if !ok || !result.Recovered || !result.Inspection.Supported || result.Inspection.Owned {
		t.Fatalf("recover result = %#v", response.Result)
	}
}

func TestTunRecoverFailureIsStructuredAndSkipsVerification(t *testing.T) {
	s := newTestServer(strings.NewReader(""), io.Discard, Metadata{})
	s.identity.Elevated = true
	inspectCalls := 0
	s.recoverTun = func(context.Context) error {
		return errors.New("cleanup failed")
	}
	s.inspectTun = func(context.Context) (tun.InspectResult, error) {
		inspectCalls++
		return tun.InspectResult{}, nil
	}
	response := handleTunRecover(s)
	if response.Error == nil || response.Error.Code != "tun_recovery_failed" || inspectCalls != 0 {
		t.Fatalf("unexpected response: %+v inspectCalls=%d", response, inspectCalls)
	}
	if detail, ok := response.Error.Details["message"].(string); !ok || !strings.Contains(detail, "cleanup failed") {
		t.Fatalf("failure details = %+v", response.Error.Details)
	}
}

func TestTunRecoverVerificationFailureIsStructured(t *testing.T) {
	s := newTestServer(strings.NewReader(""), io.Discard, Metadata{})
	s.identity.Elevated = true
	s.recoverTun = func(context.Context) error { return nil }
	s.inspectTun = func(context.Context) (tun.InspectResult, error) {
		return tun.InspectResult{}, errors.New("verify failed")
	}
	response := handleTunRecover(s)
	if response.Error == nil || response.Error.Code != "tun_inspection_failed" {
		t.Fatalf("unexpected response: %+v", response)
	}
}

func handleTunRecover(s *Server) protocol.Response {
	response, _ := s.handle(
		context.Background(),
		[]byte(`{"protocol":1,"id":"recover","method":"tun.recover"}`),
	)
	return response
}
