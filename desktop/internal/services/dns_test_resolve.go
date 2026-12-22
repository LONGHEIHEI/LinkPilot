package services

import (
	"context"
	"errors"
	"fmt"
	"strings"
	"time"
)

const (
	dnsTestResolveMethod  = "dns.testResolve"
	dnsTestResolveTimeout = 8000
)

type engineDNSTestResolveParams struct {
	Domain    string `json:"domain"`
	TimeoutMS int    `json:"timeout_ms,omitempty"`
}

// DNSTestResolveResult is the desktop view of one engine resolver test lookup.
// Resolution failures are represented in-band (success=false) together with the
// history attribution; a stopped engine returns engine_running=false instead of
// an RPC error so the DNS page can explain the state.
type DNSTestResolveResult struct {
	EngineRunning  bool       `json:"engine_running"`
	Phase          string     `json:"phase"`
	Mode           string     `json:"mode"`
	Success        bool       `json:"success"`
	Error          string     `json:"error,omitempty"`
	Domain         string     `json:"domain"`
	RecordType     string     `json:"record_type,omitempty"`
	Address        string     `json:"address,omitempty"`
	Addresses      []string   `json:"addresses,omitempty"`
	Policy         string     `json:"policy,omitempty"`
	Adapter        string     `json:"adapter,omitempty"`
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
	ExpiresAt      *time.Time `json:"expires_at,omitempty"`
	Recorded       bool       `json:"recorded"`
	RecordID       uint64     `json:"record_id,omitempty"`
}

func readDNSTestResolveFlow(
	ctx context.Context,
	request engineRequest,
	domain string,
	mode string,
) (DNSTestResolveResult, error) {
	domain = strings.TrimSpace(domain)
	if domain == "" {
		return DNSTestResolveResult{}, errors.New("请输入要测试解析的域名")
	}
	var status engineStatusResult
	if err := request(ctx, "engine.status", nil, &status); err != nil {
		return DNSTestResolveResult{}, fmt.Errorf("read engine state: %w", err)
	}
	result := DNSTestResolveResult{
		EngineRunning: status.Engine.State == "running",
		Phase:         status.Engine.State,
		Mode:          mode,
		Domain:        domain,
	}
	if !result.EngineRunning {
		return result, nil
	}
	var response DNSTestResolveResult
	if err := request(ctx, dnsTestResolveMethod, engineDNSTestResolveParams{
		Domain:    domain,
		TimeoutMS: dnsTestResolveTimeout,
	}, &response); err != nil {
		return DNSTestResolveResult{}, fmt.Errorf("测试 DNS 解析失败: %w", err)
	}
	response.EngineRunning = true
	if response.Phase == "" {
		response.Phase = status.Engine.State
	}
	response.Mode = mode
	if response.Domain == "" {
		response.Domain = domain
	}
	return response, nil
}

// TestDNSResolve resolves domain through the engine resolver using the same
// policy, upstreams, domain rules and TUN DNS egress adapter as proxy traffic.
// A stopped engine is represented as EngineRunning=false with no error.
func (s *EngineService) TestDNSResolve(domain string) (DNSTestResolveResult, error) {
	domain = strings.TrimSpace(domain)
	if domain == "" {
		return DNSTestResolveResult{}, errors.New("请输入要测试解析的域名")
	}
	mode := ""
	if s.settings != nil {
		mode = s.settings.Get().Mode
	}
	if phase := s.currentTransition(); phase != "" {
		return DNSTestResolveResult{
			Phase: phase, Mode: mode, Domain: domain,
		}, nil
	}
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	if s.client == nil {
		return DNSTestResolveResult{}, errors.New("Core client is unavailable")
	}
	if _, err := s.client.Ensure(ctx); err != nil {
		return DNSTestResolveResult{}, fmt.Errorf("engine unavailable: %w", err)
	}
	return readDNSTestResolveFlow(ctx, s.client.Request, domain, mode)
}
