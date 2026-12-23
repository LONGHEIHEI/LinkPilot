package dns

import (
	"context"
	"errors"
	"fmt"
	"net"
	"net/http"
	"sync"
	"sync/atomic"
	"testing"
	"time"
)

func TestResolverRecordsLegacyLookupAndCacheAttribution(t *testing.T) {
	var dials atomic.Int64
	resolver, err := New(context.Background(), Config{
		Policy:          PolicyOff,
		LegacyServers:   []string{"192.0.2.53"},
		CacheTTL:        time.Minute,
		QueryTimeout:    time.Second,
		MaxCacheEntries: 16,
	}, answeringDialer(t, &dials, "192.0.2.44", 60, 10*time.Millisecond))
	if err != nil {
		t.Fatal(err)
	}
	query := Query{Domain: "legacy.example", RecordType: RecordA, Binding: loopbackBinding}
	if _, err := resolver.Resolve(context.Background(), query); err != nil {
		t.Fatal(err)
	}
	cached, err := resolver.Resolve(context.Background(), query)
	if err != nil || !cached.Cached {
		t.Fatalf("expected cache hit: %+v %v", cached, err)
	}
	records := resolver.Records()
	if len(records) != 2 {
		t.Fatalf("records = %#v", records)
	}
	// Newest first: cache hit keeps the original resolver attribution.
	newest, original := records[0], records[1]
	if newest.ID != 2 || original.ID != 1 || !newest.Cached || original.Cached {
		t.Fatalf("ordering/cache flags: newest=%+v original=%+v", newest, original)
	}
	for _, record := range records {
		if record.Domain != "legacy.example" || record.RecordType != RecordA ||
			record.Adapter != "loopback" || record.Policy != PolicyOff ||
			record.Transport != "udp" || record.Server != "192.0.2.53:53" ||
			record.Provider != "192.0.2.53" || !record.Success ||
			record.Address != "192.0.2.44" || len(record.Addresses) != 1 ||
			record.Addresses[0] != "192.0.2.44" || record.Error != "" {
			t.Fatalf("legacy record = %+v", record)
		}
	}
	if original.DurationMS < 5 {
		t.Fatalf("original duration = %v ms, want >= 5", original.DurationMS)
	}
	if newest.Timestamp.IsZero() {
		t.Fatal("record timestamp is zero")
	}
}

func TestResolverResolveWithRecordReturnsRecordedAttribution(t *testing.T) {
	var dials atomic.Int64
	resolver, err := New(context.Background(), Config{
		Policy:          PolicyOff,
		LegacyServers:   []string{"192.0.2.53"},
		CacheTTL:        time.Minute,
		QueryTimeout:    time.Second,
		MaxCacheEntries: 16,
	}, answeringDialer(t, &dials, "192.0.2.44", 60, 10*time.Millisecond))
	if err != nil {
		t.Fatal(err)
	}
	query := Query{Domain: "record.example", RecordType: RecordA, Binding: loopbackBinding}
	result, record, err := resolver.ResolveWithRecord(context.Background(), query)
	if err != nil || result.Address != "192.0.2.44" {
		t.Fatalf("result=%+v record=%+v err=%v", result, record, err)
	}
	if record.ID == 0 || !record.Success || record.Domain != "record.example" ||
		record.Address != result.Address || record.Cached {
		t.Fatalf("record=%+v", record)
	}
	records := resolver.Records()
	if len(records) != 1 || records[0].ID != record.ID {
		t.Fatalf("history=%+v record=%+v", records, record)
	}
	cachedResult, cachedRecord, err := resolver.ResolveWithRecord(context.Background(), query)
	if err != nil || !cachedResult.Cached {
		t.Fatalf("cached result=%+v err=%v", cachedResult, err)
	}
	if cachedRecord.ID <= record.ID || !cachedRecord.Cached || cachedRecord.Address != "192.0.2.44" {
		t.Fatalf("cached record=%+v", cachedRecord)
	}
}

func TestResolverRecordsDoHAttributionAndProviderLabels(t *testing.T) {
	f := newDoHFixture(t, true, func(w http.ResponseWriter, req *http.Request) {
		serveDoHAnswer(t, w, req)
	})
	// Keep the fixture's trusted endpoint reachable through the provider policy.
	original := providerEndpoints[PolicyAliDNS]
	providerEndpoints[PolicyAliDNS] = []Endpoint{f.endpoint}
	t.Cleanup(func() { providerEndpoints[PolicyAliDNS] = original })

	result, err := f.resolver.Resolve(context.Background(), Query{
		Domain: "doh.example", RecordType: RecordA, Binding: loopbackBinding,
	})
	if err != nil || result.Transport != "doh" {
		t.Fatalf("result=%+v err=%v", result, err)
	}
	records := f.resolver.Records()
	if len(records) != 1 {
		t.Fatalf("records = %#v", records)
	}
	row := records[0]
	if row.Domain != "doh.example" || row.Transport != "doh" ||
		row.Server != "example.com@192.0.2.53:443" ||
		row.DoHPath != "/dns-query" || row.Provider != "example.com DoH" ||
		row.Cached || !row.Success || row.Address != "192.0.2.44" ||
		row.Adapter != "loopback" || row.Policy != PolicyAliDNS {
		t.Fatalf("DoH record = %+v", row)
	}

	labels := map[string]string{
		"AliDNS DoH": providerLabel("doh", "dns.alidns.com@223.5.5.5:443"),
		"DNSPod DoH": providerLabel("doh", "doh.pub@1.12.12.12:443"),
		"Google DoH": providerLabel("doh", "dns.google@8.8.8.8:443"),
		"DNSPod DoT": providerLabel("dot", "doh.pub@1.12.12.12:853"),
		"223.5.5.5":  providerLabel("udp", "223.5.5.5:53"),
	}
	want := map[string]string{
		"AliDNS DoH": "AliDNS DoH", "DNSPod DoH": "DNSPod DoH", "Google DoH": "Google DoH",
		"DNSPod DoT": "doh.pub DoT", "223.5.5.5": "223.5.5.5",
	}
	for key, got := range labels {
		if got != want[key] {
			t.Fatalf("providerLabel(%s) = %q, want %q", key, got, want[key])
		}
	}
}

func TestResolverRecordsFailuresAndClearing(t *testing.T) {
	failing := func(context.Context, string, string, Binding) (net.Conn, error) {
		return nil, errors.New("dial refused")
	}
	resolver, err := New(context.Background(), Config{
		Policy:        PolicyOff,
		LegacyServers: []string{"192.0.2.53"},
		QueryTimeout:  100 * time.Millisecond,
	}, failing)
	if err != nil {
		t.Fatal(err)
	}
	_, err = resolver.Resolve(context.Background(), Query{
		Domain: "fail.example", RecordType: RecordAAAA, Binding: loopbackBinding,
	})
	if err == nil {
		t.Fatal("expected resolution failure")
	}
	records := resolver.Records()
	if len(records) != 1 {
		t.Fatalf("records = %#v", records)
	}
	row := records[0]
	if row.Success || row.Error == "" || row.Domain != "fail.example" ||
		row.RecordType != RecordAAAA || row.Transport != "udp" ||
		row.Provider != "Legacy DNS" || row.Cached {
		t.Fatalf("failure record = %+v", row)
	}
	if cleared := resolver.ClearRecords(); cleared != 1 {
		t.Fatalf("cleared = %d, want 1", cleared)
	}
	if records := resolver.Records(); len(records) != 0 {
		t.Fatalf("records after clear = %#v", records)
	}
	if cleared := resolver.ClearRecords(); cleared != 0 {
		t.Fatalf("second clear = %d, want 0", cleared)
	}
}

func TestResolverRecordsRingBoundAndConcurrency(t *testing.T) {
	resolver, err := New(context.Background(), Config{
		Policy:        PolicyOff,
		LegacyServers: []string{"192.0.2.53"},
	}, func(context.Context, string, string, Binding) (net.Conn, error) {
		return nil, errors.New("unused")
	})
	if err != nil {
		t.Fatal(err)
	}
	for index := 0; index < maxResolutionRecords+25; index++ {
		resolver.recordResolution(Record{
			Domain: fmt.Sprintf("d%03d.example", index), RecordType: RecordA,
			Address: "192.0.2.1", Addresses: []string{"192.0.2.1"}, Success: true,
		})
	}
	records := resolver.Records()
	if len(records) != maxResolutionRecords {
		t.Fatalf("len = %d, want %d", len(records), maxResolutionRecords)
	}
	if records[0].Domain != fmt.Sprintf("d%03d.example", maxResolutionRecords+24) {
		t.Fatalf("newest domain = %q", records[0].Domain)
	}
	if records[len(records)-1].Domain != "d025.example" {
		t.Fatalf("oldest retained domain = %q", records[len(records)-1].Domain)
	}
	if records[0].ID <= records[len(records)-1].ID {
		t.Fatalf("ids not increasing newest-first: %d .. %d", records[0].ID, records[len(records)-1].ID)
	}

	var wg sync.WaitGroup
	for worker := 0; worker < 8; worker++ {
		wg.Add(1)
		go func(worker int) {
			defer wg.Done()
			for index := 0; index < 60; index++ {
				resolver.recordResolution(Record{
					Domain: fmt.Sprintf("w%d-%d.example", worker, index), RecordType: RecordA, Success: true,
				})
				_ = resolver.Records()
			}
		}(worker)
	}
	wg.Wait()
	records = resolver.Records()
	if len(records) != maxResolutionRecords {
		t.Fatalf("len after concurrent writers = %d", len(records))
	}
	for index := 1; index < len(records); index++ {
		if records[index].ID >= records[index-1].ID {
			t.Fatalf("ids out of order at %d: %d >= %d", index, records[index].ID, records[index-1].ID)
		}
	}
}

func TestResolverRecordsPageFiltersAndPaginatesNewestFirst(t *testing.T) {
	resolver, err := New(context.Background(), Config{
		Policy:        PolicyOff,
		LegacyServers: []string{"192.0.2.53"},
	}, func(context.Context, string, string, Binding) (net.Conn, error) {
		return nil, errors.New("unused")
	})
	if err != nil {
		t.Fatal(err)
	}
	for _, record := range []Record{
		{Domain: "example.com", RecordType: RecordA, Success: true, Addresses: []string{"192.0.2.1"}},
		{Domain: "api.example.com", RecordType: RecordAAAA, Success: true, Cached: true, Addresses: []string{"2001:db8::1"}},
		{Domain: "fail.test", RecordType: RecordA, Success: false, Error: "timeout"},
		{Domain: "Mail.Example.com", RecordType: RecordType("TXT"), Success: true},
	} {
		resolver.recordResolution(record)
	}

	page := resolver.RecordsPage(RecordQuery{Limit: 2, Offset: 0})
	if page.Total != 4 || page.FilteredTotal != 4 || page.Limit != 2 || page.Offset != 0 ||
		len(page.Records) != 2 {
		t.Fatalf("first page = %+v", page)
	}
	if page.Records[0].Domain != "Mail.Example.com" || page.Records[1].Domain != "fail.test" {
		t.Fatalf("first page order = %+v", page.Records)
	}
	if len(page.Records[0].Addresses) != 0 || page.Records[0].Addresses != nil {
		t.Fatalf("copied addresses = %#v", page.Records[0].Addresses)
	}

	second := resolver.RecordsPage(RecordQuery{Limit: 2, Offset: 2})
	if second.Total != 4 || second.FilteredTotal != 4 || second.Offset != 2 ||
		len(second.Records) != 2 || second.Records[0].Domain != "api.example.com" ||
		second.Records[1].Domain != "example.com" {
		t.Fatalf("second page = %+v", second)
	}
	if second.Records[0].Addresses[0] != "2001:db8::1" {
		t.Fatalf("second page addresses = %+v", second.Records[0])
	}

	legacy := resolver.RecordsPage(RecordQuery{})
	if legacy.Total != 4 || legacy.FilteredTotal != 4 || legacy.Limit != 0 ||
		len(legacy.Records) != 4 {
		t.Fatalf("legacy all page = %+v", legacy)
	}

	filtered := resolver.RecordsPage(RecordQuery{
		Query:      " EXAMPLE ",
		RecordType: "a",
		Outcome:    "success",
		Limit:      1,
	})
	if filtered.Total != 4 || filtered.FilteredTotal != 1 || filtered.Limit != 1 ||
		len(filtered.Records) != 1 || filtered.Records[0].Domain != "example.com" {
		t.Fatalf("filtered page = %+v", filtered)
	}
	other := resolver.RecordsPage(RecordQuery{RecordType: "other"})
	if other.FilteredTotal != 1 || other.Records[0].Domain != "Mail.Example.com" {
		t.Fatalf("other type page = %+v", other)
	}
	cached := resolver.RecordsPage(RecordQuery{Outcome: "cached"})
	if cached.FilteredTotal != 1 || cached.Records[0].Domain != "api.example.com" {
		t.Fatalf("cached page = %+v", cached)
	}
	failed := resolver.RecordsPage(RecordQuery{Outcome: "failed"})
	if failed.FilteredTotal != 1 || failed.Records[0].Domain != "fail.test" {
		t.Fatalf("failed page = %+v", failed)
	}
	empty := resolver.RecordsPage(RecordQuery{Query: "missing", Limit: 5})
	if empty.Total != 4 || empty.FilteredTotal != 0 || len(empty.Records) != 0 {
		t.Fatalf("empty filtered page = %+v", empty)
	}
	beyond := resolver.RecordsPage(RecordQuery{Offset: 10, Limit: 5})
	if beyond.Total != 4 || beyond.FilteredTotal != 4 || len(beyond.Records) != 0 {
		t.Fatalf("offset beyond page = %+v", beyond)
	}
}
