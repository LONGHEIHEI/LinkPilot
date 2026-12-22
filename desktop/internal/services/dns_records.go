package services

import (
	"context"
	"errors"
	"fmt"
	"time"
)

const (
	dnsRecordsMethod      = "dns.records"
	dnsClearRecordsMethod = "dns.clearRecords"
)

// DNSRecord mirrors one engine resolver history entry.
type DNSRecord struct {
	ID             uint64    `json:"id"`
	Timestamp      time.Time `json:"timestamp"`
	Domain         string    `json:"domain"`
	RecordType     string    `json:"record_type"`
	Address        string    `json:"address,omitempty"`
	Addresses      []string  `json:"addresses,omitempty"`
	Adapter        string    `json:"adapter,omitempty"`
	Policy         string    `json:"policy,omitempty"`
	Transport      string    `json:"transport,omitempty"`
	Provider       string    `json:"provider,omitempty"`
	Server         string    `json:"server,omitempty"`
	DoHPath        string    `json:"doh_path,omitempty"`
	MatchedRule    string    `json:"matched_rule,omitempty"`
	AddressFamily  string    `json:"address_family,omitempty"`
	RewriteRule    string    `json:"rewrite_rule,omitempty"`
	RewriteMode    string    `json:"rewrite_mode,omitempty"`
	RewriteTargets []string  `json:"rewrite_targets,omitempty"`
	Blocked        bool      `json:"blocked,omitempty"`
	Cached         bool      `json:"cached"`
	DurationMS     float64   `json:"duration_ms"`
	Success        bool      `json:"success"`
	Error          string    `json:"error,omitempty"`
}

// DNSRecordsSnapshot is the backend-facing view of the engine resolver history.
type DNSRecordsSnapshot struct {
	Phase     string      `json:"phase"`
	Mode      string      `json:"mode"`
	SampledAt time.Time   `json:"sampled_at"`
	Records   []DNSRecord `json:"records"`
}

type engineDNSRecordsResult struct {
	Records []DNSRecord `json:"records"`
}

type engineDNSRecordsParams struct {
	Max int `json:"max,omitempty"`
}

type engineDNSClearRecordsResult struct {
	ClearedRecords int `json:"cleared_records"`
}

const dnsRecordsSnapshotMax = 300

func readDNSRecordsFlow(ctx context.Context, request engineRequest, mode string) (DNSRecordsSnapshot, error) {
	var status engineStatusResult
	if err := request(ctx, "engine.status", nil, &status); err != nil {
		return DNSRecordsSnapshot{}, fmt.Errorf("read engine state: %w", err)
	}
	snapshot := DNSRecordsSnapshot{
		Phase:     status.Engine.State,
		Mode:      mode,
		SampledAt: time.Now(),
		Records:   []DNSRecord{},
	}
	if status.Engine.State != "running" {
		return snapshot, nil
	}
	var response engineDNSRecordsResult
	if err := request(ctx, dnsRecordsMethod, engineDNSRecordsParams{Max: dnsRecordsSnapshotMax}, &response); err != nil {
		return DNSRecordsSnapshot{}, fmt.Errorf("read DNS records: %w", err)
	}
	if response.Records != nil {
		if len(response.Records) > dnsRecordsSnapshotMax {
			response.Records = response.Records[:dnsRecordsSnapshotMax]
		}
		snapshot.Records = response.Records
	}
	return snapshot, nil
}

func clearDNSRecordsFlow(ctx context.Context, request engineRequest) (int, error) {
	var status engineStatusResult
	if err := request(ctx, "engine.status", nil, &status); err != nil {
		return 0, fmt.Errorf("read engine state: %w", err)
	}
	if status.Engine.State != "running" {
		return 0, nil
	}
	var response engineDNSClearRecordsResult
	if err := request(ctx, dnsClearRecordsMethod, nil, &response); err != nil {
		return 0, fmt.Errorf("clear DNS records: %w", err)
	}
	return response.ClearedRecords, nil
}

// DNSRecords returns the current engine resolver history. A stopped engine is
// represented as an empty snapshot rather than an error.
func (s *EngineService) DNSRecords() (DNSRecordsSnapshot, error) {
	mode := ""
	if s.settings != nil {
		mode = s.settings.Get().Mode
	}
	if phase := s.currentTransition(); phase != "" {
		return DNSRecordsSnapshot{
			Phase: phase, Mode: mode, SampledAt: time.Now(), Records: []DNSRecord{},
		}, nil
	}
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	if s.client == nil {
		return DNSRecordsSnapshot{}, errors.New("Core client is unavailable")
	}
	if _, err := s.client.Ensure(ctx); err != nil {
		return DNSRecordsSnapshot{}, fmt.Errorf("engine unavailable: %w", err)
	}
	return readDNSRecordsFlow(ctx, s.client.Request, mode)
}

// ClearDNSRecords clears the engine resolver history when the engine is
// running. A stopped engine has no history to clear.
func (s *EngineService) ClearDNSRecords() (int, error) {
	if s.currentTransition() != "" {
		return 0, nil
	}
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	if s.client == nil {
		return 0, errors.New("Core client is unavailable")
	}
	if _, err := s.client.Ensure(ctx); err != nil {
		return 0, fmt.Errorf("engine unavailable: %w", err)
	}
	return clearDNSRecordsFlow(ctx, s.client.Request)
}
