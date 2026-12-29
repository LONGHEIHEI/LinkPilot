package proxy

import (
	"context"
	"fmt"
	"strings"
	"time"

	"github.com/LONGHEIHEI/LinkPilot/engine/internal/dns"
)

// DNSTestOutcome is the structured result of a diagnostic resolver lookup. It
// mirrors the resolver history entry so the DNS page can show the actual
// upstream, egress adapter, latency, cache state and history attribution.
type DNSTestOutcome struct {
	Success        bool
	Error          string
	Domain         string
	RecordType     dns.RecordType
	Address        string
	Addresses      []string
	Policy         string
	Adapter        string
	Transport      string
	Provider       string
	Server         string
	DoHPath        string
	MatchedRule    string
	AddressFamily  string
	RewriteRule    string
	RewriteMode    string
	RewriteTargets []string
	Blocked        bool
	Cached         bool
	DurationMS     float64
	ExpiresAt      *time.Time
	Recorded       bool
	RecordID       uint64
}

// TestResolveDNS resolves a domain through the same resolver binding the TUN
// DNS listener uses: configured policy/upstreams/domain rules and the active
// DNS egress adapter. Resolution failures are returned in the outcome (and
// recorded in history); setup failures such as a stopped proxy return an
// error. An empty record type probes A first and falls back to AAAA.
func (s *Server) TestResolveDNS(
	ctx context.Context,
	domain string,
	recordType dns.RecordType,
) (DNSTestOutcome, error) {
	s.mu.RLock()
	resolver := s.resolver
	running := s.running
	egressAdapter := s.dnsEgressAdapter
	s.mu.RUnlock()
	if resolver == nil || !running {
		return DNSTestOutcome{}, fmt.Errorf("proxy engine is not running")
	}
	binding, err := s.dnsListenerBinding(egressAdapter)
	if err != nil {
		return DNSTestOutcome{}, err
	}
	policy := resolver.Status().Policy
	domain = strings.TrimSpace(domain)
	recordType = dns.RecordType(strings.ToUpper(strings.TrimSpace(string(recordType))))
	if recordType == "" {
		recordType = dns.RecordA
	}
	switch recordType {
	case dns.RecordA, dns.RecordAAAA, dns.RecordTXT, dns.RecordSVCB, dns.RecordHTTPS:
	default:
		return DNSTestOutcome{}, fmt.Errorf("unsupported DNS record type %q", recordType)
	}

	result, record, resolveErr := resolver.ResolveWithRecord(ctx, dns.Query{
		Domain:     domain,
		RecordType: recordType,
		Binding:    binding,
	})
	if resolveErr != nil && ctx.Err() == nil && recordType == dns.RecordA {
		// Match existing diagnostic behavior: a domain without an A answer may
		// still be reachable over AAAA. Both attempts stay in history.
		altResult, altRecord, altErr := resolver.ResolveWithRecord(ctx, dns.Query{
			Domain:     domain,
			RecordType: dns.RecordAAAA,
			Binding:    binding,
		})
		if altErr == nil && !altRecord.Blocked {
			result, record, resolveErr = altResult, altRecord, nil
		}
	}
	outcome := DNSTestOutcome{
		Success:       resolveErr == nil,
		Domain:        domain,
		RecordType:    recordType,
		Policy:        policy,
		Adapter:       binding.Name,
		AddressFamily: dns.AddressFamilyAuto,
	}
	if resolveErr != nil {
		outcome.Error = resolveErr.Error()
	}
	if record.Domain != "" {
		outcome.Domain = record.Domain
	}
	if record.RecordType != "" {
		outcome.RecordType = record.RecordType
	}
	if record.Adapter != "" {
		outcome.Adapter = record.Adapter
	}
	outcome.Address = result.Address
	if outcome.Address == "" {
		outcome.Address = record.Address
	}
	outcome.Addresses = append([]string(nil), result.Addresses...)
	if len(outcome.Addresses) == 0 {
		outcome.Addresses = append([]string(nil), record.Addresses...)
	}
	outcome.Transport = record.Transport
	if outcome.Transport == "" {
		outcome.Transport = result.Transport
	}
	outcome.Provider = record.Provider
	outcome.Server = record.Server
	if outcome.Server == "" {
		outcome.Server = result.Server
	}
	outcome.DoHPath = record.DoHPath
	if outcome.DoHPath == "" {
		outcome.DoHPath = result.DoHPath
	}
	outcome.MatchedRule = record.MatchedRule
	if outcome.MatchedRule == "" {
		outcome.MatchedRule = result.MatchedRule
	}
	outcome.RewriteRule = record.RewriteRule
	if outcome.RewriteRule == "" {
		outcome.RewriteRule = result.RewriteRule
	}
	outcome.RewriteMode = record.RewriteMode
	if outcome.RewriteMode == "" {
		outcome.RewriteMode = result.RewriteMode
	}
	outcome.RewriteTargets = append([]string(nil), record.RewriteTargets...)
	if len(outcome.RewriteTargets) == 0 {
		outcome.RewriteTargets = append([]string(nil), result.RewriteTargets...)
	}
	if record.AddressFamily != "" {
		outcome.AddressFamily = record.AddressFamily
	} else if result.AddressFamily != "" {
		outcome.AddressFamily = result.AddressFamily
	}
	outcome.Blocked = record.Blocked || result.Blocked
	outcome.Cached = result.Cached
	outcome.DurationMS = record.DurationMS
	outcome.ExpiresAt = result.ExpiresAt
	outcome.Recorded = record.ID != 0
	outcome.RecordID = record.ID
	if outcome.Error == "" && record.Error != "" {
		outcome.Error = record.Error
	}
	if outcome.Policy == "" {
		outcome.Policy = record.Policy
	}
	return outcome, nil
}
