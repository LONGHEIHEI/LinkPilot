package proxy

import (
	"net"
	"testing"
	"time"
)

func TestRateHistoryIsBoundedAndComputesRates(t *testing.T) {
	adapter := Adapter{Name: "wired", SourceIP: "127.0.0.1", IfIndex: 1}
	registry := newRegistry([]Adapter{adapter})
	base := time.Date(2026, 12, 22, 12, 0, 0, 0, time.UTC)
	registry.resetRateBaseline(base)

	client, server := net.Pipe()
	defer client.Close()
	defer server.Close()
	session := registry.BeginAddress("socks5", "", "127.0.0.1:50000", client)
	registry.Attach(session, server, "203.0.113.9:443", adapter)
	registry.AddDown(session, 2048)
	registry.AddUp(session, 1024)
	registry.Finish(session)

	registry.recordRateSample(base.Add(time.Second))
	history := registry.SnapshotWithOptions(SnapshotOptions{IncludeRateHistory: true}).RateHistory
	if len(history) != 1 {
		t.Fatalf("rate history = %#v", history)
	}
	if history[0].DownloadBPS != 2048 || history[0].UploadBPS != 1024 {
		t.Fatalf("rate point = %#v", history[0])
	}
	if got := registry.Snapshot(false).RateHistory; len(got) != 0 {
		t.Fatalf("default snapshot must omit rate history: %#v", got)
	}
	// A reset counter must never produce a negative or huge bogus rate.
	for index := 2; index < rateHistoryLimit+30; index++ {
		registry.recordRateSample(base.Add(time.Duration(index) * time.Second))
	}
	history = registry.SnapshotWithOptions(SnapshotOptions{IncludeRateHistory: true}).RateHistory
	if len(history) != rateHistoryLimit {
		t.Fatalf("rate history length = %d, want %d", len(history), rateHistoryLimit)
	}
	for _, point := range history {
		if point.DownloadBPS < 0 || point.UploadBPS < 0 {
			t.Fatalf("negative rate point: %#v", point)
		}
	}
}

func TestClosedConnectionHistoryIsBoundedAndCarriesEndedFields(t *testing.T) {
	adapter := Adapter{Name: "wired", SourceIP: "127.0.0.1", IfIndex: 1}
	registry := newRegistry([]Adapter{adapter})
	for index := 0; index < closedHistoryLimit+25; index++ {
		client, server := net.Pipe()
		session := registry.BeginAddress("socks5", "aggregation", "127.0.0.1:50000", client)
		registry.Attach(session, server, "example.com:443", adapter)
		registry.AddUp(session, 10)
		registry.AddDown(session, 20)
		registry.Finish(session)
		client.Close()
		server.Close()
	}
	if got := registry.Snapshot(false).ClosedConnections; len(got) != 0 {
		t.Fatalf("default snapshot must omit closed connections: %#v", got)
	}
	closed := registry.SnapshotWithOptions(SnapshotOptions{IncludeClosedConnections: true}).ClosedConnections
	if len(closed) != closedHistoryLimit {
		t.Fatalf("closed history length = %d, want %d", len(closed), closedHistoryLimit)
	}
	if closed[0].ID != 26 || closed[len(closed)-1].ID != uint64(closedHistoryLimit+25) {
		t.Fatalf("closed history IDs not trimmed oldest-first: first=%d last=%d", closed[0].ID, closed[len(closed)-1].ID)
	}
	last := closed[len(closed)-1]
	if last.Target != "example.com:443" || last.Channel != "aggregation" || last.Adapter != "wired" {
		t.Fatalf("closed connection metadata = %#v", last)
	}
	if last.BytesUp != 10 || last.BytesDown != 20 || last.DurationMS < 0 || last.EndedAt.IsZero() {
		t.Fatalf("closed connection byte/duration fields = %#v", last)
	}
}
