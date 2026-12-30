package services

import (
	"context"
	"errors"
	"fmt"
	"time"
)

const dnsStatusMethod = "dns.status"

// DNSEndpoint mirrors one engine resolver DoH/DoT upstream endpoint.
type DNSEndpoint struct {
	IP   string `json:"ip"`
	Host string `json:"host"`
	Path string `json:"path"`
	Port int    `json:"port,omitempty"`
}

// DNSResolverStatus mirrors the engine resolver's cumulative observability
// snapshot. All counters and endpoints are preserved so clients can compute
// hit rates and upstream health without re-querying the engine.
type DNSResolverStatus struct {
	Policy             string        `json:"policy"`
	Strict             bool          `json:"strict"`
	LegacyServers      []string      `json:"legacy_servers"`
	DoHEndpoints       []DNSEndpoint `json:"doh_endpoints"`
	DoTEndpoints       []DNSEndpoint `json:"dot_endpoints"`
	CacheEntries       int           `json:"cache_entries"`
	Inflight           int           `json:"inflight"`
	Queries            uint64        `json:"queries"`
	CacheHits          uint64        `json:"cache_hits"`
	DoHSuccesses       uint64        `json:"doh_successes"`
	DoHFailures        uint64        `json:"doh_failures"`
	DoTSuccesses       uint64        `json:"dot_successes"`
	DoTFailures        uint64        `json:"dot_failures"`
	LegacySuccesses    uint64        `json:"legacy_successes"`
	LegacyFailures     uint64        `json:"legacy_failures"`
	AutomaticFallbacks uint64        `json:"automatic_fallbacks"`
}

// DNSStatusSnapshot is the backend-facing DNS observability view. Status is
// nil when the engine is not running or is transitioning.
type DNSStatusSnapshot struct {
	Phase     string             `json:"phase"`
	Mode      string             `json:"mode"`
	SampledAt time.Time          `json:"sampled_at"`
	Status    *DNSResolverStatus `json:"status"`
	LocalDoH  *LocalDoHStatus    `json:"local_doh,omitempty"`
}

func normalizeDNSResolverStatus(status DNSResolverStatus) DNSResolverStatus {
	if status.LegacyServers == nil {
		status.LegacyServers = []string{}
	}
	if status.DoHEndpoints == nil {
		status.DoHEndpoints = []DNSEndpoint{}
	}
	if status.DoTEndpoints == nil {
		status.DoTEndpoints = []DNSEndpoint{}
	}
	return status
}

func readDNSStatusFlow(ctx context.Context, request engineRequest, mode string) (DNSStatusSnapshot, error) {
	var engineStatus engineStatusResult
	if err := request(ctx, "engine.status", nil, &engineStatus); err != nil {
		return DNSStatusSnapshot{}, fmt.Errorf("read engine state: %w", err)
	}
	snapshot := DNSStatusSnapshot{
		Phase:     engineStatus.Engine.State,
		Mode:      mode,
		SampledAt: time.Now(),
	}
	if engineStatus.Engine.State != "running" {
		return snapshot, nil
	}
	var status DNSResolverStatus
	if err := request(ctx, dnsStatusMethod, nil, &status); err != nil {
		return DNSStatusSnapshot{}, fmt.Errorf("read DNS status: %w", err)
	}
	status = normalizeDNSResolverStatus(status)
	snapshot.Status = &status
	return snapshot, nil
}

// DNSStatus returns the engine resolver's observability snapshot. A stopped
// engine is represented as a stopped snapshot with a null status rather than
// an error.
func (s *EngineService) DNSStatus() (DNSStatusSnapshot, error) {
	mode := ""
	if s.settings != nil {
		mode = s.settings.Get().Mode
	}
	if phase := s.currentTransition(); phase != "" {
		snapshot := DNSStatusSnapshot{Phase: phase, Mode: mode, SampledAt: time.Now()}
		snapshot.LocalDoH = s.localDoHStatus()
		return snapshot, nil
	}
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	if s.client == nil {
		return DNSStatusSnapshot{}, errors.New("Core client is unavailable")
	}
	if _, err := s.client.Ensure(ctx); err != nil {
		return DNSStatusSnapshot{}, fmt.Errorf("engine unavailable: %w", err)
	}
	snapshot, err := readDNSStatusFlow(ctx, s.client.Request, mode)
	if err != nil {
		return DNSStatusSnapshot{}, err
	}
	snapshot.LocalDoH = s.localDoHStatus()
	return snapshot, nil
}
