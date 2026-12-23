package services

import (
	"context"
	"errors"
	"fmt"
	"strings"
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
// Total/FilteredTotal/Offset/Limit are additive pagination metadata; legacy
// responses without them default to zero.
type DNSRecordsSnapshot struct {
	Phase         string      `json:"phase"`
	Mode          string      `json:"mode"`
	SampledAt     time.Time   `json:"sampled_at"`
	Records       []DNSRecord `json:"records"`
	Total         int         `json:"total"`
	FilteredTotal int         `json:"filtered_total"`
	Offset        int         `json:"offset"`
	Limit         int         `json:"limit"`
}

// DNSRecordsQuery filters and pages resolver history. A non-positive Limit
// requests all retained records, matching the engine's legacy behavior.
type DNSRecordsQuery struct {
	Limit      int    `json:"limit,omitempty"`
	Offset     int    `json:"offset,omitempty"`
	Query      string `json:"query,omitempty"`
	RecordType string `json:"record_type,omitempty"`
	Outcome    string `json:"outcome,omitempty"`
}

// ErrInvalidDNSRecordsQuery marks caller-supplied filter/pagination errors.
var ErrInvalidDNSRecordsQuery = errors.New("invalid DNS records query")

// NormalizeDNSRecordsQuery trims, lowercases and validates filter values while
// capping the page size to the retained history bound.
func NormalizeDNSRecordsQuery(query DNSRecordsQuery) (DNSRecordsQuery, error) {
	if query.Limit < 0 {
		return DNSRecordsQuery{}, fmt.Errorf("%w: limit must not be negative", ErrInvalidDNSRecordsQuery)
	}
	if query.Offset < 0 {
		return DNSRecordsQuery{}, fmt.Errorf("%w: offset must not be negative", ErrInvalidDNSRecordsQuery)
	}
	if query.Limit > dnsRecordsSnapshotMax {
		query.Limit = dnsRecordsSnapshotMax
	}
	query.Query = strings.TrimSpace(query.Query)
	if len(query.Query) > 256 || strings.ContainsRune(query.Query, 0) {
		return DNSRecordsQuery{}, fmt.Errorf("%w: query is too long or invalid", ErrInvalidDNSRecordsQuery)
	}
	query.RecordType = strings.ToLower(strings.TrimSpace(query.RecordType))
	switch query.RecordType {
	case "", "all", "a", "aaaa", "other":
	default:
		return DNSRecordsQuery{}, fmt.Errorf("%w: record_type must be all, a, aaaa or other", ErrInvalidDNSRecordsQuery)
	}
	query.Outcome = strings.ToLower(strings.TrimSpace(query.Outcome))
	switch query.Outcome {
	case "", "all", "success", "cached", "failed":
	default:
		return DNSRecordsQuery{}, fmt.Errorf("%w: outcome must be all, success, cached or failed", ErrInvalidDNSRecordsQuery)
	}
	return query, nil
}

type engineDNSRecordsResult struct {
	Records       []DNSRecord `json:"records"`
	Total         int         `json:"total"`
	FilteredTotal int         `json:"filtered_total"`
	Offset        int         `json:"offset"`
	Limit         int         `json:"limit"`
}

type engineDNSRecordsParams struct {
	Max        int    `json:"max,omitempty"`
	Limit      int    `json:"limit,omitempty"`
	Offset     int    `json:"offset,omitempty"`
	Query      string `json:"query,omitempty"`
	RecordType string `json:"record_type,omitempty"`
	Outcome    string `json:"outcome,omitempty"`
}

type engineDNSClearRecordsResult struct {
	ClearedRecords int `json:"cleared_records"`
}

const dnsRecordsSnapshotMax = 300

func dnsRecordsSnapshotFromResult(base DNSRecordsSnapshot, response engineDNSRecordsResult) DNSRecordsSnapshot {
	snapshot := base
	snapshot.Records = []DNSRecord{}
	if response.Records != nil {
		records := response.Records
		if len(records) > dnsRecordsSnapshotMax {
			records = records[:dnsRecordsSnapshotMax]
		}
		snapshot.Records = records
	}
	snapshot.Total = response.Total
	snapshot.FilteredTotal = response.FilteredTotal
	snapshot.Offset = response.Offset
	snapshot.Limit = response.Limit
	// Legacy engine replies omit pagination metadata; mirror the returned
	// records so older Cores remain compatible.
	if snapshot.Total == 0 && snapshot.FilteredTotal == 0 && snapshot.Offset == 0 &&
		snapshot.Limit == 0 && len(snapshot.Records) > 0 {
		snapshot.Total = len(snapshot.Records)
		snapshot.FilteredTotal = len(snapshot.Records)
	}
	return snapshot
}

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
	return dnsRecordsSnapshotFromResult(snapshot, response), nil
}

func readDNSRecordsPageFlow(
	ctx context.Context,
	request engineRequest,
	mode string,
	query DNSRecordsQuery,
) (DNSRecordsSnapshot, error) {
	normalized, err := NormalizeDNSRecordsQuery(query)
	if err != nil {
		return DNSRecordsSnapshot{}, err
	}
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
	params := engineDNSRecordsParams{
		Limit:      normalized.Limit,
		Offset:     normalized.Offset,
		Query:      normalized.Query,
		RecordType: normalized.RecordType,
		Outcome:    normalized.Outcome,
	}
	if err := request(ctx, dnsRecordsMethod, params, &response); err != nil {
		return DNSRecordsSnapshot{}, fmt.Errorf("read DNS records: %w", err)
	}
	return dnsRecordsSnapshotFromResult(snapshot, response), nil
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

func (s *EngineService) dnsRecordsWithQuery(query *DNSRecordsQuery) (DNSRecordsSnapshot, error) {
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
	if query == nil {
		return readDNSRecordsFlow(ctx, s.client.Request, mode)
	}
	return readDNSRecordsPageFlow(ctx, s.client.Request, mode, *query)
}

// DNSRecords returns the current engine resolver history. A stopped engine is
// represented as an empty snapshot rather than an error.
func (s *EngineService) DNSRecords() (DNSRecordsSnapshot, error) {
	return s.dnsRecordsWithQuery(nil)
}

// DNSRecordsPage returns one filtered/paginated resolver history window.
func (s *EngineService) DNSRecordsPage(query DNSRecordsQuery) (DNSRecordsSnapshot, error) {
	return s.dnsRecordsWithQuery(&query)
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
