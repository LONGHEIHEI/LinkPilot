package services

import (
	"context"
	"errors"
	"testing"
	"time"
)

func TestReadDNSCacheEntriesFlowStoppedAndRunning(t *testing.T) {
	state := "stopped"
	var methods []string
	var gotMax int
	var gotID string
	now := time.Date(2026, 12, 22, 1, 2, 3, 0, time.UTC)
	request := func(_ context.Context, method string, params any, target any) error {
		methods = append(methods, method)
		switch method {
		case "engine.status":
			*target.(*engineStatusResult) = engineStatusResult{Engine: engineState{State: state}}
			return nil
		case "dns.cacheEntries":
			if value, ok := params.(engineDNSCacheEntriesParams); ok {
				gotMax = value.Max
			}
			*target.(*engineDNSCacheEntriesResult) = engineDNSCacheEntriesResult{
				Entries: []DNSCacheEntry{{
					ID: "entry-1", Domain: "example.com", RecordType: "A",
					Address: "192.0.2.44", Addresses: []string{"192.0.2.44"},
					Adapter: "Ethernet", Policy: "auto", Transport: "doh",
					Provider: "AliDNS DoH", Server: "dns.alidns.com@223.5.5.5:443",
					DoHPath: "/dns-query", ExpiresAt: now.Add(time.Minute), TTLSeconds: 60,
				}},
				Total: 1, SampledAt: now,
			}
			return nil
		case "dns.deleteCacheEntry":
			if value, ok := params.(engineDNSDeleteCacheEntryParams); ok {
				gotID = value.ID
			}
			*target.(*engineDNSDeleteCacheEntryResult) = engineDNSDeleteCacheEntryResult{Deleted: true}
			return nil
		default:
			return errors.New("unexpected method " + method)
		}
	}

	snapshot, err := readDNSCacheEntriesFlow(context.Background(), request, "proxy")
	if err != nil {
		t.Fatal(err)
	}
	if snapshot.Phase != "stopped" || snapshot.Mode != "proxy" || snapshot.Entries == nil || len(snapshot.Entries) != 0 {
		t.Fatalf("stopped snapshot = %+v", snapshot)
	}
	if len(methods) != 1 || methods[0] != "engine.status" {
		t.Fatalf("stopped methods = %v", methods)
	}

	state = "running"
	methods = nil
	snapshot, err = readDNSCacheEntriesFlow(context.Background(), request, "tun")
	if err != nil {
		t.Fatal(err)
	}
	if snapshot.Phase != "running" || snapshot.Mode != "tun" || snapshot.Total != 1 ||
		len(snapshot.Entries) != 1 || snapshot.Entries[0].ID != "entry-1" ||
		snapshot.Entries[0].Provider != "AliDNS DoH" || snapshot.Entries[0].TTLSeconds != 60 ||
		!snapshot.SampledAt.Equal(now) {
		t.Fatalf("running snapshot = %+v", snapshot)
	}
	if gotMax != dnsCacheSnapshotMax {
		t.Fatalf("dns.cacheEntries max = %d", gotMax)
	}
	if len(methods) != 2 || methods[1] != "dns.cacheEntries" {
		t.Fatalf("running methods = %v", methods)
	}

	deleted, err := deleteDNSCacheEntryFlow(context.Background(), request, "entry-1")
	if err != nil || !deleted || gotID != "entry-1" {
		t.Fatalf("delete = %v, %v, id=%q", deleted, err, gotID)
	}
	state = "stopped"
	if deleted, err := deleteDNSCacheEntryFlow(context.Background(), request, "entry-1"); err != nil || deleted {
		t.Fatalf("stopped delete = %v, %v", deleted, err)
	}
}
