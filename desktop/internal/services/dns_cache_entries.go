package services

import (
	"context"
	"errors"
	"fmt"
	"strings"
	"time"
)

const (
	dnsCacheEntriesMethod     = "dns.cacheEntries"
	dnsDeleteCacheEntryMethod = "dns.deleteCacheEntry"
	dnsCacheSnapshotMax       = 500
)

// DNSCacheEntry mirrors one engine resolver cache entry.
type DNSCacheEntry struct {
	ID         string    `json:"id"`
	Domain     string    `json:"domain"`
	RecordType string    `json:"record_type"`
	Address    string    `json:"address,omitempty"`
	Addresses  []string  `json:"addresses,omitempty"`
	Adapter    string    `json:"adapter,omitempty"`
	Policy     string    `json:"policy,omitempty"`
	Transport  string    `json:"transport,omitempty"`
	Provider   string    `json:"provider,omitempty"`
	Server     string    `json:"server,omitempty"`
	DoHPath    string    `json:"doh_path,omitempty"`
	ExpiresAt  time.Time `json:"expires_at"`
	TTLSeconds int       `json:"ttl_seconds"`
}

// DNSCacheSnapshot is the desktop view of the engine resolver cache.
type DNSCacheSnapshot struct {
	Phase     string          `json:"phase"`
	Mode      string          `json:"mode"`
	SampledAt time.Time       `json:"sampled_at"`
	Entries   []DNSCacheEntry `json:"entries"`
	Total     int             `json:"total"`
}

type engineDNSCacheEntriesParams struct {
	Max int `json:"max,omitempty"`
}

type engineDNSCacheEntriesResult struct {
	Entries   []DNSCacheEntry `json:"entries"`
	Total     int             `json:"total"`
	SampledAt time.Time       `json:"sampled_at"`
}

type engineDNSDeleteCacheEntryResult struct {
	Deleted bool `json:"deleted"`
}

func readDNSCacheEntriesFlow(ctx context.Context, request engineRequest, mode string) (DNSCacheSnapshot, error) {
	var status engineStatusResult
	if err := request(ctx, "engine.status", nil, &status); err != nil {
		return DNSCacheSnapshot{}, fmt.Errorf("read engine state: %w", err)
	}
	snapshot := DNSCacheSnapshot{
		Phase:     status.Engine.State,
		Mode:      mode,
		SampledAt: time.Now(),
		Entries:   []DNSCacheEntry{},
	}
	if status.Engine.State != "running" {
		return snapshot, nil
	}
	var response engineDNSCacheEntriesResult
	if err := request(ctx, dnsCacheEntriesMethod, engineDNSCacheEntriesParams{Max: dnsCacheSnapshotMax}, &response); err != nil {
		return DNSCacheSnapshot{}, fmt.Errorf("read DNS cache: %w", err)
	}
	if len(response.Entries) > dnsCacheSnapshotMax {
		response.Entries = response.Entries[:dnsCacheSnapshotMax]
	}
	if response.Entries != nil {
		snapshot.Entries = response.Entries
	}
	snapshot.Total = response.Total
	if snapshot.Total < len(snapshot.Entries) {
		snapshot.Total = len(snapshot.Entries)
	}
	if !response.SampledAt.IsZero() {
		snapshot.SampledAt = response.SampledAt
	}
	return snapshot, nil
}

func deleteDNSCacheEntryFlow(ctx context.Context, request engineRequest, id string) (bool, error) {
	var status engineStatusResult
	if err := request(ctx, "engine.status", nil, &status); err != nil {
		return false, fmt.Errorf("read engine state: %w", err)
	}
	if status.Engine.State != "running" {
		return false, nil
	}
	var response engineDNSDeleteCacheEntryResult
	if err := request(ctx, dnsDeleteCacheEntryMethod, engineDNSDeleteCacheEntryParams{ID: id}, &response); err != nil {
		return false, fmt.Errorf("delete DNS cache entry: %w", err)
	}
	return response.Deleted, nil
}

type engineDNSDeleteCacheEntryParams struct {
	ID string `json:"id"`
}

// DNSCacheEntries returns a bounded snapshot of the engine resolver cache. A
// stopped engine is represented as an empty snapshot rather than an error.
func (s *EngineService) DNSCacheEntries() (DNSCacheSnapshot, error) {
	mode := ""
	if s.settings != nil {
		mode = s.settings.Get().Mode
	}
	if phase := s.currentTransition(); phase != "" {
		return DNSCacheSnapshot{
			Phase: phase, Mode: mode, SampledAt: time.Now(), Entries: []DNSCacheEntry{},
		}, nil
	}
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	if s.client == nil {
		return DNSCacheSnapshot{}, errors.New("Core client is unavailable")
	}
	if _, err := s.client.Ensure(ctx); err != nil {
		return DNSCacheSnapshot{}, fmt.Errorf("engine unavailable: %w", err)
	}
	return readDNSCacheEntriesFlow(ctx, s.client.Request, mode)
}

// DeleteDNSCacheEntry removes one resolver cache entry by snapshot ID. A
// stopped engine has no cache entries to remove.
func (s *EngineService) DeleteDNSCacheEntry(id string) (bool, error) {
	id = strings.TrimSpace(id)
	if id == "" || len(id) > 128 || strings.ContainsRune(id, 0) {
		return false, errors.New("DNS 缓存项 ID 无效")
	}
	if s.currentTransition() != "" {
		return false, nil
	}
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	if s.client == nil {
		return false, errors.New("Core client is unavailable")
	}
	if _, err := s.client.Ensure(ctx); err != nil {
		return false, fmt.Errorf("engine unavailable: %w", err)
	}
	return deleteDNSCacheEntryFlow(ctx, s.client.Request, id)
}
