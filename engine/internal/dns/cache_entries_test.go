package dns

import (
	"context"
	"sync/atomic"
	"testing"
	"time"
)

func TestCacheEntriesSnapshotDeleteAndExpiry(t *testing.T) {
	var dials atomic.Int64
	resolver, err := New(context.Background(), Config{
		Policy:          PolicyOff,
		LegacyServers:   []string{"192.0.2.53"},
		Strict:          true,
		CacheTTL:        60 * time.Second,
		MaxCacheEntries: 8,
	}, answeringDialer(t, &dials, "192.0.2.44", 60, 0))
	if err != nil {
		t.Fatal(err)
	}
	now := time.Date(2026, 12, 22, 12, 0, 0, 0, time.UTC)
	resolver.now = func() time.Time { return now }

	for _, domain := range []string{"b.example", "a.example"} {
		if _, err := resolver.Resolve(context.Background(), Query{
			Domain: domain, RecordType: RecordA, Binding: loopbackBinding,
		}); err != nil {
			t.Fatal(err)
		}
	}
	snapshot := resolver.CacheEntries(10)
	if snapshot.Total != 2 || len(snapshot.Entries) != 2 {
		t.Fatalf("snapshot = %+v", snapshot)
	}
	if snapshot.Entries[0].Domain != "a.example" || snapshot.Entries[1].Domain != "b.example" {
		t.Fatalf("entries not sorted by domain: %+v", snapshot.Entries)
	}
	entry := snapshot.Entries[0]
	if entry.ID == "" || entry.RecordType != RecordA || entry.Address != "192.0.2.44" ||
		entry.Adapter != "loopback" || entry.Policy != PolicyOff || entry.Transport == "hosts" ||
		entry.TTLSeconds != 60 || !entry.ExpiresAt.Equal(now.Add(60*time.Second)) ||
		len(entry.Addresses) != 1 || entry.Addresses[0] != "192.0.2.44" {
		t.Fatalf("unexpected cache entry: %+v", entry)
	}
	bounded := resolver.CacheEntries(1)
	if bounded.Total != 2 || len(bounded.Entries) != 1 {
		t.Fatalf("bounded snapshot = %+v", bounded)
	}
	if resolver.CacheEntries(0).Total != 2 {
		t.Fatal("zero max should use default limit")
	}

	before := dials.Load()
	if !resolver.DeleteCacheEntry(snapshot.Entries[0].ID) {
		t.Fatal("delete existing cache entry failed")
	}
	if resolver.DeleteCacheEntry(snapshot.Entries[0].ID) {
		t.Fatal("deleting removed cache entry reported success")
	}
	if resolver.DeleteCacheEntry("missing") {
		t.Fatal("deleting unknown cache entry reported success")
	}
	afterDelete := resolver.CacheEntries(10)
	if afterDelete.Total != 1 || len(afterDelete.Entries) != 1 || afterDelete.Entries[0].Domain != "b.example" {
		t.Fatalf("snapshot after delete = %+v", afterDelete)
	}
	if status := resolver.Status(); status.CacheEntries != 1 {
		t.Fatalf("status after delete = %+v", status)
	}
	if _, err := resolver.Resolve(context.Background(), Query{
		Domain: "a.example", RecordType: RecordA, Binding: loopbackBinding,
	}); err != nil {
		t.Fatal(err)
	}
	if dials.Load() == before {
		t.Fatal("deleted entry was served from cache")
	}

	now = now.Add(61 * time.Second)
	expired := resolver.CacheEntries(10)
	if expired.Total != 0 || len(expired.Entries) != 0 {
		t.Fatalf("expired snapshot = %+v", expired)
	}
}
