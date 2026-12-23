package services

import (
	"context"
	"errors"
	"testing"
	"time"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/engineclient"
)

func TestReadDNSRecordsFlowStoppedSkipsRecordsRPC(t *testing.T) {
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
	snapshot, err := readDNSRecordsFlow(context.Background(), request, "proxy")
	if err != nil {
		t.Fatal(err)
	}
	if snapshot.Phase != "stopped" || snapshot.Mode != "proxy" || snapshot.Records == nil || len(snapshot.Records) != 0 {
		t.Fatalf("snapshot = %+v", snapshot)
	}
	if len(methods) != 1 || methods[0] != "engine.status" {
		t.Fatalf("methods = %v", methods)
	}
}

func TestReadDNSRecordsFlowRunningForwardsAndCaps(t *testing.T) {
	var methods []string
	var gotMax int
	now := time.Date(2026, 12, 22, 1, 2, 3, 0, time.UTC)
	request := func(_ context.Context, method string, params any, target any) error {
		methods = append(methods, method)
		switch method {
		case "engine.status":
			*target.(*engineStatusResult) = engineStatusResult{Engine: engineState{State: "running"}}
			return nil
		case "dns.records":
			if value, ok := params.(engineDNSRecordsParams); ok {
				gotMax = value.Max
			}
			*target.(*engineDNSRecordsResult) = engineDNSRecordsResult{Records: []DNSRecord{
				{ID: 2, Timestamp: now, Domain: "cached.example", Address: "192.0.2.2", Addresses: []string{"192.0.2.2"},
					Transport: "doh", Provider: "AliDNS DoH", Server: "dns.alidns.com@223.5.5.5:443",
					MatchedRule: "example.com", AddressFamily: "prefer_ipv4",
					Cached: true, DurationMS: 0.5, Success: true},
				{ID: 1, Timestamp: now.Add(-time.Second), Domain: "legacy.example", Address: "192.0.2.1", Addresses: []string{"192.0.2.1"},
					Transport: "udp", Provider: "223.5.5.5", Server: "223.5.5.5:53", Success: true},
			}}
			return nil
		default:
			return errors.New("unexpected method " + method)
		}
	}
	snapshot, err := readDNSRecordsFlow(context.Background(), request, "tun")
	if err != nil {
		t.Fatal(err)
	}
	if snapshot.Phase != "running" || snapshot.Mode != "tun" || len(snapshot.Records) != 2 {
		t.Fatalf("snapshot = %+v", snapshot)
	}
	if snapshot.Records[0].Domain != "cached.example" || !snapshot.Records[0].Cached ||
		snapshot.Records[0].Transport != "doh" || snapshot.Records[0].Provider != "AliDNS DoH" ||
		snapshot.Records[0].MatchedRule != "example.com" || snapshot.Records[0].AddressFamily != "prefer_ipv4" {
		t.Fatalf("first record = %+v", snapshot.Records[0])
	}
	if snapshot.Records[1].Domain != "legacy.example" || snapshot.Records[1].Transport != "udp" {
		t.Fatalf("second record = %+v", snapshot.Records[1])
	}
	if gotMax != 300 {
		t.Fatalf("dns.records max = %d, want 300", gotMax)
	}
	if len(methods) != 2 || methods[0] != "engine.status" || methods[1] != "dns.records" {
		t.Fatalf("methods = %v", methods)
	}
}

func TestClearDNSRecordsFlowOnlyClearsRunningEngine(t *testing.T) {
	state := "stopped"
	var methods []string
	request := func(_ context.Context, method string, _ any, target any) error {
		methods = append(methods, method)
		switch method {
		case "engine.status":
			*target.(*engineStatusResult) = engineStatusResult{Engine: engineState{State: state}}
			return nil
		case "dns.clearRecords":
			*target.(*engineDNSClearRecordsResult) = engineDNSClearRecordsResult{ClearedRecords: 7}
			return nil
		default:
			return errors.New("unexpected method " + method)
		}
	}
	cleared, err := clearDNSRecordsFlow(context.Background(), request)
	if err != nil || cleared != 0 {
		t.Fatalf("stopped clear = %d, %v", cleared, err)
	}
	if len(methods) != 1 || methods[0] != "engine.status" {
		t.Fatalf("stopped methods = %v", methods)
	}
	state = "running"
	methods = nil
	cleared, err = clearDNSRecordsFlow(context.Background(), request)
	if err != nil || cleared != 7 {
		t.Fatalf("running clear = %d, %v", cleared, err)
	}
	if len(methods) != 2 || methods[1] != "dns.clearRecords" {
		t.Fatalf("running methods = %v", methods)
	}
}

func TestDNSRecordsCoreUnavailableReturnsError(t *testing.T) {
	service := &EngineService{client: engineclient.New()}
	service.client.Close()
	if _, err := service.DNSRecords(); err == nil {
		t.Fatal("DNSRecords succeeded with an unavailable Core")
	}
	if _, err := service.ClearDNSRecords(); err == nil {
		t.Fatal("ClearDNSRecords succeeded with an unavailable Core")
	}
}

func TestReadDNSRecordsPageFlowForwardsFiltersAndPagination(t *testing.T) {
	var methods []string
	var got engineDNSRecordsParams
	now := time.Date(2026, 12, 22, 1, 2, 3, 0, time.UTC)
	request := func(_ context.Context, method string, params any, target any) error {
		methods = append(methods, method)
		switch method {
		case "engine.status":
			*target.(*engineStatusResult) = engineStatusResult{Engine: engineState{State: "running"}}
			return nil
		case "dns.records":
			value, ok := params.(engineDNSRecordsParams)
			if !ok {
				t.Fatalf("params = %#v", params)
			}
			got = value
			*target.(*engineDNSRecordsResult) = engineDNSRecordsResult{
				Records: []DNSRecord{
					{ID: 7, Timestamp: now, Domain: "api.example.com", RecordType: "A",
						Address: "192.0.2.7", Addresses: []string{"192.0.2.7"}, Success: true},
				},
				Total:         57,
				FilteredTotal: 23,
				Offset:        20,
				Limit:         20,
			}
			return nil
		default:
			return errors.New("unexpected method " + method)
		}
	}
	snapshot, err := readDNSRecordsPageFlow(context.Background(), request, "proxy", DNSRecordsQuery{
		Limit:      20,
		Offset:     20,
		Query:      "  Example  ",
		RecordType: " A ",
		Outcome:    " Success ",
	})
	if err != nil {
		t.Fatal(err)
	}
	if got.Limit != 20 || got.Offset != 20 || got.Query != "Example" ||
		got.RecordType != "a" || got.Outcome != "success" || got.Max != 0 {
		t.Fatalf("forwarded params = %+v", got)
	}
	if snapshot.Total != 57 || snapshot.FilteredTotal != 23 || snapshot.Offset != 20 ||
		snapshot.Limit != 20 || len(snapshot.Records) != 1 ||
		snapshot.Records[0].Domain != "api.example.com" {
		t.Fatalf("snapshot = %+v", snapshot)
	}
	if len(methods) != 2 || methods[0] != "engine.status" || methods[1] != "dns.records" {
		t.Fatalf("methods = %v", methods)
	}
}

func TestNormalizeDNSRecordsQueryValidatesAndCaps(t *testing.T) {
	query, err := NormalizeDNSRecordsQuery(DNSRecordsQuery{
		Limit:      999,
		Offset:     40,
		Query:      "  EXAMPLE  ",
		RecordType: " AAAA ",
		Outcome:    " Cached ",
	})
	if err != nil {
		t.Fatal(err)
	}
	if query.Limit != dnsRecordsSnapshotMax || query.Offset != 40 || query.Query != "EXAMPLE" ||
		query.RecordType != "aaaa" || query.Outcome != "cached" {
		t.Fatalf("normalized = %+v", query)
	}
	for _, bad := range []DNSRecordsQuery{
		{Limit: -1},
		{Offset: -1},
		{RecordType: "mx"},
		{Outcome: "blocked"},
		{Query: "bad\x00term"},
		{Query: string(make([]byte, 257))},
	} {
		if _, err := NormalizeDNSRecordsQuery(bad); !errors.Is(err, ErrInvalidDNSRecordsQuery) {
			t.Fatalf("NormalizeDNSRecordsQuery(%+v) error = %v", bad, err)
		}
	}
}
