package services

import (
	"context"
	"errors"
	"testing"
)

func TestDNSTestResolveFlowStoppedSkipsEngineProbe(t *testing.T) {
	var methods []string
	request := func(_ context.Context, method string, _ any, target any) error {
		methods = append(methods, method)
		switch method {
		case "engine.status":
			*target.(*engineStatusResult) = engineStatusResult{Engine: engineState{State: "stopped"}}
			return nil
		default:
			return errors.New("unexpected method " + method)
		}
	}
	result, err := readDNSTestResolveFlow(context.Background(), request, " example.com ", "proxy")
	if err != nil {
		t.Fatal(err)
	}
	if result.EngineRunning || result.Phase != "stopped" || result.Mode != "proxy" || result.Domain != "example.com" {
		t.Fatalf("result = %+v", result)
	}
	if len(methods) != 1 || methods[0] != "engine.status" {
		t.Fatalf("methods = %v", methods)
	}
}

func TestDNSTestResolveFlowRunningForwardsParamsAndResult(t *testing.T) {
	var methods []string
	var got engineDNSTestResolveParams
	request := func(_ context.Context, method string, params any, target any) error {
		methods = append(methods, method)
		switch method {
		case "engine.status":
			*target.(*engineStatusResult) = engineStatusResult{Engine: engineState{State: "running"}}
			return nil
		case "dns.testResolve":
			got = params.(engineDNSTestResolveParams)
			*target.(*DNSTestResolveResult) = DNSTestResolveResult{
				Success: true, Domain: "example.com", RecordType: "A",
				Address: "192.0.2.44", Addresses: []string{"192.0.2.44"},
				Policy: "auto", Adapter: "Ethernet", Transport: "doh",
				Provider: "AliDNS DoH", Server: "223.5.5.5:443",
				MatchedRule: "example.com", AddressFamily: "prefer_ipv6",
				RewriteRule: "*.example.com", RewriteMode: "wildcard",
				RewriteTargets: []string{"192.0.2.44"},
				Cached:         true, DurationMS: 1.5, Recorded: true, RecordID: 9,
			}
			return nil
		default:
			return errors.New("unexpected method " + method)
		}
	}
	result, err := readDNSTestResolveFlow(context.Background(), request, "example.com", "tun")
	if err != nil {
		t.Fatal(err)
	}
	if !result.EngineRunning || result.Phase != "running" || result.Mode != "tun" {
		t.Fatalf("result = %+v", result)
	}
	if result.Address != "192.0.2.44" || !result.Cached || !result.Recorded || result.RecordID != 9 ||
		result.Policy != "auto" || result.Adapter != "Ethernet" || result.Transport != "doh" ||
		result.MatchedRule != "example.com" || result.AddressFamily != "prefer_ipv6" ||
		result.RewriteRule != "*.example.com" || result.RewriteMode != "wildcard" ||
		len(result.RewriteTargets) != 1 || result.RewriteTargets[0] != "192.0.2.44" {
		t.Fatalf("result = %+v", result)
	}
	if got.Domain != "example.com" || got.TimeoutMS != dnsTestResolveTimeout {
		t.Fatalf("params = %+v", got)
	}
	if len(methods) != 2 || methods[0] != "engine.status" || methods[1] != dnsTestResolveMethod {
		t.Fatalf("methods = %v", methods)
	}
}

func TestDNSTestResolveFlowRejectsEmptyDomain(t *testing.T) {
	request := func(context.Context, string, any, any) error {
		t.Fatal("request must not be called for an empty domain")
		return nil
	}
	if _, err := readDNSTestResolveFlow(context.Background(), request, "  ", "proxy"); err == nil {
		t.Fatal("expected empty-domain error")
	}
}

func TestTestDNSResolveCoreUnavailableReturnsError(t *testing.T) {
	service := &EngineService{}
	if _, err := service.TestDNSResolve("example.com"); err == nil {
		t.Fatal("TestDNSResolve succeeded with an unavailable Core")
	}
	if _, err := service.TestDNSResolve(" "); err == nil {
		t.Fatal("TestDNSResolve accepted an empty domain")
	}
}
