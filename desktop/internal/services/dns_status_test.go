package services

import (
	"context"
	"encoding/json"
	"errors"
	"reflect"
	"testing"
	"time"
)

func TestReadDNSStatusFlowStoppedAndRunning(t *testing.T) {
	state := "stopped"
	var methods []string
	var dnsStatusParams any
	request := func(_ context.Context, method string, params any, target any) error {
		methods = append(methods, method)
		switch method {
		case "engine.status":
			*target.(*engineStatusResult) = engineStatusResult{Engine: engineState{State: state}}
			return nil
		case "dns.status":
			dnsStatusParams = params
			*target.(*DNSResolverStatus) = DNSResolverStatus{
				Policy:        "auto",
				Strict:        true,
				LegacyServers: []string{"223.5.5.5", "119.29.29.29"},
				DoHEndpoints: []DNSEndpoint{
					{IP: "223.5.5.5", Host: "dns.alidns.com", Path: "/dns-query"},
					{IP: "8.8.8.8", Host: "dns.google", Path: "/dns-query", Port: 8443},
				},
				DoTEndpoints: []DNSEndpoint{
					{IP: "2001:db8::53", Host: "dot.example", Port: 853},
				},
				CacheEntries:       7,
				Inflight:           2,
				Queries:            100,
				CacheHits:          40,
				DoHSuccesses:       50,
				DoHFailures:        5,
				DoTSuccesses:       30,
				DoTFailures:        3,
				LegacySuccesses:    8,
				LegacyFailures:     4,
				AutomaticFallbacks: 6,
			}
			return nil
		default:
			return errors.New("unexpected method " + method)
		}
	}

	stopped, err := readDNSStatusFlow(context.Background(), request, "proxy")
	if err != nil {
		t.Fatal(err)
	}
	if stopped.Phase != "stopped" || stopped.Mode != "proxy" || stopped.Status != nil ||
		stopped.SampledAt.IsZero() {
		t.Fatalf("stopped snapshot = %+v", stopped)
	}
	if len(methods) != 1 || methods[0] != "engine.status" {
		t.Fatalf("stopped methods = %v", methods)
	}

	state = "running"
	methods = nil
	running, err := readDNSStatusFlow(context.Background(), request, "tun")
	if err != nil {
		t.Fatal(err)
	}
	if running.Phase != "running" || running.Mode != "tun" || running.SampledAt.IsZero() {
		t.Fatalf("running metadata = %+v", running)
	}
	want := DNSResolverStatus{
		Policy:        "auto",
		Strict:        true,
		LegacyServers: []string{"223.5.5.5", "119.29.29.29"},
		DoHEndpoints: []DNSEndpoint{
			{IP: "223.5.5.5", Host: "dns.alidns.com", Path: "/dns-query"},
			{IP: "8.8.8.8", Host: "dns.google", Path: "/dns-query", Port: 8443},
		},
		DoTEndpoints: []DNSEndpoint{
			{IP: "2001:db8::53", Host: "dot.example", Port: 853},
		},
		CacheEntries:       7,
		Inflight:           2,
		Queries:            100,
		CacheHits:          40,
		DoHSuccesses:       50,
		DoHFailures:        5,
		DoTSuccesses:       30,
		DoTFailures:        3,
		LegacySuccesses:    8,
		LegacyFailures:     4,
		AutomaticFallbacks: 6,
	}
	if running.Status == nil || !reflect.DeepEqual(*running.Status, want) {
		t.Fatalf("running status = %+v, want %+v", running.Status, want)
	}
	if len(methods) != 2 || methods[0] != "engine.status" || methods[1] != "dns.status" {
		t.Fatalf("running methods = %v", methods)
	}
	if dnsStatusParams != nil {
		t.Fatalf("dns.status params = %#v, want nil", dnsStatusParams)
	}
}

func TestReadDNSStatusFlowNormalizesMissingLists(t *testing.T) {
	request := func(_ context.Context, method string, _ any, target any) error {
		switch method {
		case "engine.status":
			*target.(*engineStatusResult) = engineStatusResult{Engine: engineState{State: "running"}}
		case "dns.status":
			*target.(*DNSResolverStatus) = DNSResolverStatus{Policy: "off"}
		default:
			return errors.New("unexpected method " + method)
		}
		return nil
	}
	snapshot, err := readDNSStatusFlow(context.Background(), request, "proxy")
	if err != nil {
		t.Fatal(err)
	}
	if snapshot.Status == nil {
		t.Fatal("running status must not be nil")
	}
	if snapshot.Status.LegacyServers == nil || snapshot.Status.DoHEndpoints == nil ||
		snapshot.Status.DoTEndpoints == nil {
		t.Fatalf("lists must be empty arrays, not nil: %+v", snapshot.Status)
	}
	if len(snapshot.Status.LegacyServers) != 0 || len(snapshot.Status.DoHEndpoints) != 0 ||
		len(snapshot.Status.DoTEndpoints) != 0 {
		t.Fatalf("lists must be empty: %+v", snapshot.Status)
	}
}

func TestDNSStatusSnapshotJSONContract(t *testing.T) {
	stopped := DNSStatusSnapshot{
		Phase:     "stopped",
		Mode:      "proxy",
		SampledAt: time.Date(2026, 12, 24, 1, 2, 3, 0, time.UTC),
	}
	data, err := json.Marshal(stopped)
	if err != nil {
		t.Fatal(err)
	}
	var raw map[string]any
	if err := json.Unmarshal(data, &raw); err != nil {
		t.Fatal(err)
	}
	for _, key := range []string{"phase", "mode", "sampled_at", "status"} {
		if _, ok := raw[key]; !ok {
			t.Fatalf("stopped JSON missing %q: %s", key, data)
		}
	}
	if raw["status"] != nil {
		t.Fatalf("stopped status = %#v, want null", raw["status"])
	}
	if _, err := time.Parse(time.RFC3339Nano, raw["sampled_at"].(string)); err != nil {
		t.Fatalf("sampled_at is not RFC3339: %v", err)
	}

	running := stopped
	running.Phase = "running"
	running.Status = &DNSResolverStatus{
		Policy:             "auto",
		Strict:             true,
		LegacyServers:      []string{"223.5.5.5"},
		DoHEndpoints:       []DNSEndpoint{{IP: "223.5.5.5", Host: "dns.alidns.com", Path: "/dns-query", Port: 443}},
		DoTEndpoints:       []DNSEndpoint{{IP: "2001:db8::53", Host: "dot.example", Port: 853}},
		CacheEntries:       7,
		Inflight:           2,
		Queries:            100,
		CacheHits:          40,
		DoHSuccesses:       50,
		DoHFailures:        5,
		DoTSuccesses:       30,
		DoTFailures:        3,
		LegacySuccesses:    8,
		LegacyFailures:     4,
		AutomaticFallbacks: 6,
	}
	data, err = json.Marshal(running)
	if err != nil {
		t.Fatal(err)
	}
	if err := json.Unmarshal(data, &raw); err != nil {
		t.Fatal(err)
	}
	status, ok := raw["status"].(map[string]any)
	if !ok {
		t.Fatalf("running status is not an object: %s", data)
	}
	expectedKeys := []string{
		"policy", "strict", "legacy_servers", "doh_endpoints", "dot_endpoints",
		"cache_entries", "inflight", "queries", "cache_hits",
		"doh_successes", "doh_failures", "dot_successes", "dot_failures",
		"legacy_successes", "legacy_failures", "automatic_fallbacks",
	}
	if len(status) != len(expectedKeys) {
		t.Fatalf("status field count = %d, want %d: %s", len(status), len(expectedKeys), data)
	}
	for _, key := range expectedKeys {
		if _, ok := status[key]; !ok {
			t.Fatalf("status JSON missing %q: %s", key, data)
		}
	}
	if status["queries"] != float64(100) || status["automatic_fallbacks"] != float64(6) {
		t.Fatalf("status counters = %#v", status)
	}
}

func TestDNSStatusCoreUnavailableAndTransition(t *testing.T) {
	service := &EngineService{}
	if _, err := service.DNSStatus(); err == nil {
		t.Fatal("DNSStatus succeeded with an unavailable Core")
	}
	transition := &EngineService{transitionPhase: "stopping"}
	snapshot, err := transition.DNSStatus()
	if err != nil {
		t.Fatal(err)
	}
	if snapshot.Phase != "stopping" || snapshot.Status != nil || snapshot.SampledAt.IsZero() {
		t.Fatalf("transition snapshot = %+v", snapshot)
	}
}
