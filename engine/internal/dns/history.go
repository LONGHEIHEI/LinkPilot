package dns

import (
	"net"
	"strings"
	"time"
)

// maxResolutionRecords bounds the in-memory DNS resolution history so a
// long-running engine never grows without limit.
const maxResolutionRecords = 300

// Record describes one completed resolver-path lookup. Cached hits keep the
// original transport/server attribution from the cached answer.
type Record struct {
	ID             uint64     `json:"id"`
	Timestamp      time.Time  `json:"timestamp"`
	Domain         string     `json:"domain"`
	RecordType     RecordType `json:"record_type"`
	Address        string     `json:"address,omitempty"`
	Addresses      []string   `json:"addresses,omitempty"`
	Adapter        string     `json:"adapter,omitempty"`
	Policy         string     `json:"policy,omitempty"`
	Transport      string     `json:"transport,omitempty"`
	Provider       string     `json:"provider,omitempty"`
	Server         string     `json:"server,omitempty"`
	DoHPath        string     `json:"doh_path,omitempty"`
	MatchedRule    string     `json:"matched_rule,omitempty"`
	AddressFamily  string     `json:"address_family,omitempty"`
	RewriteRule    string     `json:"rewrite_rule,omitempty"`
	RewriteMode    string     `json:"rewrite_mode,omitempty"`
	RewriteTargets []string   `json:"rewrite_targets,omitempty"`
	Blocked        bool       `json:"blocked,omitempty"`
	Cached         bool       `json:"cached"`
	DurationMS     float64    `json:"duration_ms"`
	Success        bool       `json:"success"`
	Error          string     `json:"error,omitempty"`
}

// Records returns captured resolutions newest first. The returned slice and
// address slices are copies safe for callers to retain.
func (r *Resolver) Records() []Record {
	r.historyMu.Lock()
	defer r.historyMu.Unlock()
	records := make([]Record, 0, len(r.history))
	for index := len(r.history) - 1; index >= 0; index-- {
		record := r.history[index]
		record.Addresses = append([]string(nil), record.Addresses...)
		record.RewriteTargets = append([]string(nil), record.RewriteTargets...)
		records = append(records, record)
	}
	return records
}

// ClearRecords drops the captured resolution history and returns how many
// records were removed.
func (r *Resolver) ClearRecords() int {
	r.historyMu.Lock()
	defer r.historyMu.Unlock()
	cleared := len(r.history)
	r.history = nil
	return cleared
}

func (r *Resolver) recordResolution(record Record) Record {
	record.ID = 0
	record.Domain = strings.TrimSpace(record.Domain)
	record.Addresses = append([]string(nil), record.Addresses...)
	record.RewriteTargets = append([]string(nil), record.RewriteTargets...)
	if record.Error != "" {
		record.Error = limitText(record.Error, 512)
	}
	if record.DurationMS < 0 {
		record.DurationMS = 0
	}
	r.historyMu.Lock()
	defer r.historyMu.Unlock()
	r.historySequence++
	record.ID = r.historySequence
	if record.Timestamp.IsZero() {
		record.Timestamp = r.now().UTC()
	}
	if len(r.history) >= maxResolutionRecords {
		drop := len(r.history) - maxResolutionRecords + 1
		copy(r.history, r.history[drop:])
		r.history = r.history[:len(r.history)-drop]
	}
	r.history = append(r.history, record)
	return record
}

func durationMilliseconds(started time.Time) float64 {
	elapsed := time.Since(started)
	if elapsed <= 0 {
		return 0
	}
	return float64(elapsed.Microseconds()) / 1000
}

func resolutionRecord(result Result, binding Binding, policy string, cached bool, durationMS float64) Record {
	addressFamily := result.AddressFamily
	if addressFamily == "" {
		addressFamily = AddressFamilyAuto
	}
	return Record{
		Domain:         result.Domain,
		RecordType:     result.RecordType,
		Address:        result.Address,
		Addresses:      result.Addresses,
		Adapter:        binding.Name,
		Policy:         policy,
		Transport:      result.Transport,
		Provider:       providerLabel(result.Transport, result.Server),
		Server:         result.Server,
		DoHPath:        result.DoHPath,
		MatchedRule:    result.MatchedRule,
		AddressFamily:  addressFamily,
		RewriteRule:    result.RewriteRule,
		RewriteMode:    result.RewriteMode,
		RewriteTargets: append([]string(nil), result.RewriteTargets...),
		Blocked:        result.Blocked,
		Cached:         cached,
		DurationMS:     durationMS,
		Success:        true,
	}
}

func failureResolutionRecord(domain string, recordType RecordType, binding Binding, policy string, durationMS float64, err error) Record {
	transport, provider := failureAttribution(policy)
	record := Record{
		Domain:        domain,
		RecordType:    recordType,
		Adapter:       binding.Name,
		Policy:        policy,
		Transport:     transport,
		Provider:      provider,
		AddressFamily: AddressFamilyAuto,
		DurationMS:    durationMS,
		Success:       false,
	}
	if err != nil {
		record.Error = err.Error()
	}
	return record
}

func providerLabel(transport string, server string) string {
	host := server
	if at := strings.IndexByte(host, '@'); at >= 0 {
		host = host[:at]
	} else if splitHost, _, err := net.SplitHostPort(host); err == nil {
		host = splitHost
	}
	host = strings.TrimSuffix(strings.ToLower(strings.TrimSpace(host)), ".")
	switch strings.ToLower(strings.TrimSpace(transport)) {
	case "doh":
		switch host {
		case "dns.alidns.com":
			return "AliDNS DoH"
		case "doh.pub":
			return "DNSPod DoH"
		case "dns.google":
			return "Google DoH"
		}
		if host != "" {
			return host + " DoH"
		}
		return "DoH"
	case "dot":
		if host != "" {
			return host + " DoT"
		}
		return "DoT"
	case "hosts":
		return "Hosts"
	case "rule":
		return "Domain rule"
	case "udp", "tcp":
		if host != "" {
			return host
		}
	}
	return host
}

func failureAttribution(policy string) (string, string) {
	switch policy {
	case PolicyAliDNS:
		return "doh", "AliDNS DoH"
	case PolicyDNSPod:
		return "doh", "DNSPod DoH"
	case PolicyGoogle:
		return "doh", "Google DoH"
	case PolicyCustom, PolicyDoH:
		return "doh", "Custom DoH"
	case PolicyDoT:
		return "dot", "DoT"
	case PolicySystem, PolicyOff:
		return "udp", "Legacy DNS"
	default:
		return "doh", "DoH / legacy"
	}
}
