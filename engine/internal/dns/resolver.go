package dns

import (
	"bytes"
	"context"
	"encoding/binary"
	"errors"
	"fmt"
	"io"
	"mime"
	"net"
	"net/http"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/LONGHEIHEI/LinkPilot/engine/internal/expiry"
)

const maxDNSMessageBytes = 64 * 1024

type DialFunc func(
	context.Context,
	string,
	string,
	Binding,
) (net.Conn, error)

type Query struct {
	Domain     string
	RecordType RecordType
	Binding    Binding
	NetworkDNS bool
	LegacyDNS  bool // Bootstrap DoH hostnames through source-bound traditional DNS.
}

type Result struct {
	Addresses      []string   `json:"addresses,omitempty"`
	Domain         string     `json:"domain"`
	Address        string     `json:"address"`
	RecordType     RecordType `json:"record_type"`
	Adapter        string     `json:"adapter"`
	Transport      string     `json:"transport"`
	Server         string     `json:"server"`
	DoHPath        string     `json:"doh_path,omitempty"`
	MatchedRule    string     `json:"matched_rule,omitempty"`
	AddressFamily  string     `json:"address_family,omitempty"`
	RewriteRule    string     `json:"rewrite_rule,omitempty"`
	RewriteMode    string     `json:"rewrite_mode,omitempty"`
	RewriteTargets []string   `json:"rewrite_targets,omitempty"`
	Blocked        bool       `json:"blocked,omitempty"`
	Cached         bool       `json:"cached"`
	ExpiresAt      *time.Time `json:"expires_at,omitempty"`

	// rawRecords stays internal to the DNS package: it carries upstream
	// HTTPS/SVCB/TXT RDATA for the wire listener and is deliberately excluded
	// from JSON/IPC/logs so binary payloads such as ECH configs are not dumped.
	rawRecords []rawRecord
}

type Status struct {
	Policy             string     `json:"policy"`
	Strict             bool       `json:"strict,omitempty"`
	LegacyServers      []string   `json:"legacy_servers"`
	DoHEndpoints       []Endpoint `json:"doh_endpoints,omitempty"`
	DoTEndpoints       []Endpoint `json:"dot_endpoints,omitempty"`
	CacheEntries       int        `json:"cache_entries"`
	Inflight           int        `json:"inflight"`
	Queries            uint64     `json:"queries"`
	CacheHits          uint64     `json:"cache_hits"`
	DoHSuccesses       uint64     `json:"doh_successes"`
	DoHFailures        uint64     `json:"doh_failures"`
	DoTSuccesses       uint64     `json:"dot_successes"`
	DoTFailures        uint64     `json:"dot_failures"`
	LegacySuccesses    uint64     `json:"legacy_successes"`
	LegacyFailures     uint64     `json:"legacy_failures"`
	AutomaticFallbacks uint64     `json:"automatic_fallbacks"`
}

type FallbackEvent struct {
	Adapter string `json:"adapter"`
	Policy  string `json:"policy"`
	Reason  string `json:"reason"`
}

type cacheKey struct {
	adapter     string
	sourceIP    string
	ifIndex     int
	sourceIPv6  string
	ipv6IfIndex int
	dnsServers  string
	networkDNS  bool
	legacyDNS   bool
	domain      string
	recordType  RecordType
}

type cacheEntry struct {
	result    Result
	expiresAt time.Time
}

type lookup struct {
	done       chan struct{}
	result     Result
	record     Record
	err        error
	ctx        context.Context
	cancel     context.CancelFunc
	waiters    int
	generation uint64
}

type resolverState struct {
	config      Config
	domainRules []parsedDomainRule
	rewrites    []compiledRewriteRule
}

func buildResolverState(config Config) (resolverState, error) {
	normalized, err := NormalizeConfig(config)
	if err != nil {
		return resolverState{}, err
	}
	_, domainRules, err := normalizeDomainRuleConfig(normalized.DomainRules)
	if err != nil {
		return resolverState{}, err
	}
	_, hosts, err := normalizeHostMappings(normalized.Hosts)
	if err != nil {
		return resolverState{}, err
	}
	rewrites, err := compileRewriteMatcher(normalized.Rewrites, hosts)
	if err != nil {
		return resolverState{}, err
	}
	return resolverState{config: normalized, domainRules: domainRules, rewrites: rewrites}, nil
}

type Resolver struct {
	root   context.Context
	config Config
	dial   DialFunc
	now    func() time.Time

	// configMu guards published DNS configuration and its compiled rule
	// matchers. Published slices are immutable; readers take a snapshot and use
	// it for a whole lookup so a hot Configure cannot mix two configurations.
	// Never acquire configMu while holding mu.
	configMu    sync.RWMutex
	domainRules []parsedDomainRule
	rewrites    []compiledRewriteRule

	historyMu       sync.Mutex
	historySequence uint64
	history         []Record

	mu              sync.Mutex
	generation      uint64
	cache           map[cacheKey]cacheEntry
	cacheExpiry     expiry.Index[cacheKey]
	inflight        map[cacheKey]*lookup
	strictFailures  map[string]int
	fallbackEmitted map[string]bool
	onFallback      func(FallbackEvent)

	dohMu         sync.Mutex
	dohTransports map[dohPoolKey]*dohPoolEntry
	dohRelays     map[dohPoolKey]net.PacketConn
	dohClosed     bool
	dohSequence   uint64
	dotMu         sync.Mutex
	dotPools      map[dohPoolKey]*dotPoolEntry
	dotSequence   uint64

	queries            atomic.Uint64
	cacheHits          atomic.Uint64
	dohSuccesses       atomic.Uint64
	dohFailures        atomic.Uint64
	dotSuccesses       atomic.Uint64
	dotFailures        atomic.Uint64
	legacySuccesses    atomic.Uint64
	legacyFailures     atomic.Uint64
	automaticFallbacks atomic.Uint64
}

func New(root context.Context, config Config, dial DialFunc) (*Resolver, error) {
	if root == nil {
		root = context.Background()
	}
	if dial == nil {
		return nil, fmt.Errorf("DNS dial function is required")
	}
	state, err := buildResolverState(config)
	if err != nil {
		return nil, err
	}
	resolver := &Resolver{
		root:            root,
		config:          state.config,
		dial:            dial,
		now:             time.Now,
		domainRules:     state.domainRules,
		rewrites:        state.rewrites,
		cache:           make(map[cacheKey]cacheEntry),
		inflight:        make(map[cacheKey]*lookup),
		strictFailures:  make(map[string]int),
		fallbackEmitted: make(map[string]bool),
	}
	context.AfterFunc(root, resolver.closeDoHTransports)
	context.AfterFunc(root, resolver.closeDoTPools)
	return resolver, nil
}

func (r *Resolver) snapshot() resolverState {
	r.configMu.RLock()
	state := resolverState{
		config:      r.config,
		domainRules: r.domainRules,
		rewrites:    r.rewrites,
	}
	r.configMu.RUnlock()
	return state
}

// Configure atomically validates and swaps DNS configuration while the
// resolver is live. Invalid input leaves the previous configuration untouched.
// Cached and in-flight answers from the previous generation are invalidated,
// while history, counters and fallback registration are preserved.
func (r *Resolver) Configure(config Config) error {
	state, err := buildResolverState(config)
	if err != nil {
		return err
	}
	r.configMu.Lock()
	r.config = state.config
	r.domainRules = state.domainRules
	r.rewrites = state.rewrites
	r.configMu.Unlock()

	r.mu.Lock()
	r.cache = make(map[cacheKey]cacheEntry)
	r.cacheExpiry = expiry.Index[cacheKey]{}
	r.inflight = make(map[cacheKey]*lookup)
	r.strictFailures = make(map[string]int)
	r.fallbackEmitted = make(map[string]bool)
	r.generation++
	r.mu.Unlock()

	r.pruneDNSTransports(state)
	return nil
}

func (r *Resolver) SetFallbackHandler(handler func(FallbackEvent)) {
	r.mu.Lock()
	r.onFallback = handler
	r.mu.Unlock()
}

func (r *Resolver) Resolve(ctx context.Context, query Query) (Result, error) {
	result, _, err := r.ResolveWithRecord(ctx, query)
	return result, err
}

// ResolveWithRecord behaves like Resolve and additionally returns the history
// record created (or reused) for this lookup. Setup errors that never reach
// the resolver return a zero record.
func (r *Resolver) ResolveWithRecord(ctx context.Context, query Query) (Result, Record, error) {
	return r.resolveWithRecord(ctx, query, r.snapshot())
}

func (r *Resolver) resolveWithRecord(ctx context.Context, query Query, state resolverState) (Result, Record, error) {
	if ctx == nil {
		ctx = context.Background()
	}
	binding, err := NormalizeBinding(query.Binding)
	if err != nil {
		return Result{}, Record{}, err
	}
	domain, err := normalizeDomain(query.Domain)
	if err != nil {
		return Result{}, Record{}, err
	}
	recordType, _, err := normalizeRecordType(query.RecordType)
	if err != nil {
		return Result{}, Record{}, err
	}
	key := cacheKey{
		adapter:     binding.Name,
		sourceIP:    binding.SourceIP,
		ifIndex:     binding.IfIndex,
		sourceIPv6:  binding.SourceIPv6,
		ipv6IfIndex: binding.IPv6IfIndex,
		dnsServers:  strings.Join(binding.DNSServers, "\x00"),
		networkDNS:  query.NetworkDNS,
		legacyDNS:   query.LegacyDNS,
		domain:      domain,
		recordType:  recordType,
	}
	r.queries.Add(1)

	started := time.Now()
	matchedRule := state.matchDomainRule(domain)
	// Strict address-family rules (ipv4/ipv6) block the disallowed query family
	// before Hosts, cache or any upstream so a blocked AAAA never records an
	// upstream failure, never touches cache/counters and still appears in
	// history/test-resolve as a successful empty rule answer.
	if matchedRule != nil && domainRuleBlocks(matchedRule.AddressFamily, recordType) {
		result := Result{
			Domain:        domain,
			RecordType:    recordType,
			Adapter:       binding.Name,
			Transport:     "rule",
			MatchedRule:   matchedRule.Domain,
			AddressFamily: matchedRule.AddressFamily,
			Blocked:       true,
		}
		record := r.recordResolution(resolutionRecord(result, binding, state.config.Policy, false, durationMilliseconds(started)))
		return result, record, nil
	}
	// DNS rewrites (including legacy exact Hosts) override cache and upstream
	// lookups for every query served by the engine resolver (proxy internals,
	// testResolve and the TUN wire listener). A matching rule is authoritative:
	// a missing target family returns a successful empty/NODATA result and
	// never enters cache. PolicySystem keeps native/system DNS semantics and
	// never consults rewrites; TUN system mode bypasses this listener entirely.
	if state.config.Policy != PolicySystem {
		if rule := state.matchRewrite(domain); rule != nil {
			result := rewriteResult(domain, recordType, rule)
			result.Adapter = binding.Name
			result = applyDomainRuleMetadata(result, matchedRule)
			record := r.recordResolution(resolutionRecord(result, binding, state.config.Policy, false, durationMilliseconds(started)))
			return result, record, nil
		}
	}
	now := r.now().UTC()
	r.mu.Lock()
	if entry, ok := r.cache[key]; ok {
		if !entry.expiresAt.After(now) {
			delete(r.cache, key)
			r.cacheExpiry.Delete(key)
		} else {
			result := entry.result
			result.Addresses = append([]string(nil), result.Addresses...)
			result.rawRecords = cloneRawRecords(result.rawRecords)
			result = applyDomainRuleMetadata(result, matchedRule)
			result.Cached = true
			r.mu.Unlock()
			r.cacheHits.Add(1)
			record := r.recordResolution(resolutionRecord(result, binding, state.config.Policy, true, durationMilliseconds(started)))
			return result, record, nil
		}
	}
	call := r.inflight[key]
	if call == nil {
		lookupCtx, cancel := context.WithTimeout(r.root, state.config.QueryTimeout)
		call = &lookup{done: make(chan struct{}), ctx: lookupCtx, cancel: cancel, generation: r.generation}
		r.inflight[key] = call
		go r.runLookup(key, binding, call, state)
	}
	call.waiters++
	r.mu.Unlock()
	defer func() {
		r.mu.Lock()
		defer r.mu.Unlock()
		call.waiters--
		if call.waiters == 0 {
			call.cancel()
			if r.inflight[key] == call {
				delete(r.inflight, key)
			}
		}
	}()

	select {
	case <-call.done:
		result := call.result
		result.Addresses = append([]string(nil), result.Addresses...)
		result.rawRecords = cloneRawRecords(result.rawRecords)
		record := call.record
		record.Addresses = append([]string(nil), record.Addresses...)
		return result, record, call.err
	case <-ctx.Done():
		return Result{}, Record{}, ctx.Err()
	case <-r.root.Done():
		return Result{}, Record{}, r.root.Err()
	}
}

// ClearCache drops all cached answers and forgets the current in-flight
// lookups. Existing waiters still receive their results, but those lookups
// belong to the previous generation and will not backfill the cache.
func (r *Resolver) ClearCache() int {
	r.mu.Lock()
	defer r.mu.Unlock()
	cleared := len(r.cache)
	r.cache = make(map[cacheKey]cacheEntry)
	r.cacheExpiry = expiry.Index[cacheKey]{}
	r.inflight = make(map[cacheKey]*lookup)
	r.generation++
	return cleared
}

func (r *Resolver) Status() Status {
	state := r.snapshot()
	now := r.now().UTC()
	r.mu.Lock()
	r.removeExpiredLocked(now)
	cacheEntries := len(r.cache)
	inflight := len(r.inflight)
	r.mu.Unlock()
	return Status{
		Policy:             state.config.Policy,
		Strict:             state.config.Strict,
		LegacyServers:      append([]string(nil), state.config.LegacyServers...),
		DoHEndpoints:       ConfigEndpoints(state.config),
		DoTEndpoints:       ConfigDoTEndpoints(state.config),
		CacheEntries:       cacheEntries,
		Inflight:           inflight,
		Queries:            r.queries.Load(),
		CacheHits:          r.cacheHits.Load(),
		DoHSuccesses:       r.dohSuccesses.Load(),
		DoHFailures:        r.dohFailures.Load(),
		DoTSuccesses:       r.dotSuccesses.Load(),
		DoTFailures:        r.dotFailures.Load(),
		LegacySuccesses:    r.legacySuccesses.Load(),
		LegacyFailures:     r.legacyFailures.Load(),
		AutomaticFallbacks: r.automaticFallbacks.Load(),
	}
}

func (r *Resolver) runLookup(key cacheKey, binding Binding, call *lookup, state resolverState) {
	started := time.Now()
	ctx := call.ctx
	var result Result
	var ttl time.Duration
	var err error
	if key.legacyDNS {
		_, wireType, _ := normalizeRecordType(key.recordType)
		result, ttl, err = r.resolveLegacy(ctx, key.domain, wireType, binding, state)
	} else if key.networkDNS {
		_, wireType, typeErr := normalizeRecordType(key.recordType)
		if typeErr != nil {
			err = typeErr
		} else {
			result, ttl, err = r.resolveLegacyUsing(ctx, key.domain, wireType, binding, networkDNSServers(binding), state.config.QueryTimeout)
		}
	} else {
		result, ttl, err = r.resolveUncached(ctx, key.domain, key.recordType, binding, state)
	}
	call.cancel()
	rule := state.matchDomainRule(key.domain)
	if err == nil {
		result = applyDomainRuleMetadata(result, rule)
		result.Domain = key.domain
		result.RecordType = key.recordType
		result.Adapter = binding.Name
		if ttl > state.config.CacheTTL {
			ttl = state.config.CacheTTL
		}
		if ttl > 0 {
			expiresAt := r.now().UTC().Add(ttl)
			result.ExpiresAt = &expiresAt
		}
	}

	durationMS := durationMilliseconds(started)
	var record Record
	if err == nil {
		record = resolutionRecord(result, binding, state.config.Policy, false, durationMS)
	} else {
		record = failureResolutionRecord(key.domain, key.recordType, binding, state.config.Policy, durationMS, err)
		if rule != nil {
			record.MatchedRule = rule.Domain
			record.AddressFamily = rule.AddressFamily
			if rule.Server != "" {
				record.Transport = domainRuleResolvedTransport(rule.Transport)
				record.Provider = "Domain rule"
				record.Server = rule.Server
			}
		}
	}
	r.mu.Lock()
	if err == nil && result.ExpiresAt != nil && call.generation == r.generation {
		r.makeCacheRoomLocked(r.now().UTC(), state.config.MaxCacheEntries)
		r.cache[key] = cacheEntry{result: result, expiresAt: *result.ExpiresAt}
		r.cacheExpiry.Set(key, *result.ExpiresAt)
	}
	call.result = result
	call.err = err
	// Record the history entry before publishing completion so callers that
	// inspect the returned record or the history see a consistent snapshot.
	call.record = r.recordResolution(record)
	if r.inflight[key] == call {
		delete(r.inflight, key)
	}
	close(call.done)
	r.mu.Unlock()
}

func (r *Resolver) resolveUncached(
	ctx context.Context,
	domain string,
	recordType RecordType,
	binding Binding,
	state resolverState,
) (Result, time.Duration, error) {
	rule := state.matchDomainRule(domain)
	result, ttl, err := r.resolveUncachedRule(ctx, domain, recordType, binding, rule, state)
	if err == nil {
		result = applyDomainRuleMetadata(result, rule)
	}
	return result, ttl, err
}

func (r *Resolver) resolveUncachedRule(
	ctx context.Context,
	domain string,
	recordType RecordType,
	binding Binding,
	rule *parsedDomainRule,
	state resolverState,
) (Result, time.Duration, error) {
	_, wireType, _ := normalizeRecordType(recordType)
	// Domain-specific rules are evaluated most-specific first and bypass the
	// global provider/fallback chain so a configured server is authoritative.
	// Policy-only rules (blank server) keep global upstream selection while
	// still enforcing strict blocks and preference metadata.
	if rule != nil && rule.Server != "" {
		return r.resolveDomainRule(ctx, domain, wireType, binding, rule, state)
	}
	if state.config.Policy == PolicyDoT {
		result, ttl, err := r.resolveDoT(ctx, domain, wireType, binding, ConfigDoTEndpoints(state.config), state)
		if err != nil {
			r.dotFailures.Add(1)
			return Result{}, 0, fmt.Errorf("DoT resolution failed: %w", err)
		}
		r.dotSuccesses.Add(1)
		return result, ttl, nil
	}
	// Network-provided DNS preserves the network's DNS64 prefix on IPv6-only
	// links. Explicit provider policies retain their encrypted-only semantics.
	// Strict TUN resolution never binds adapter-provided DNS for Auto.
	if state.config.Policy == PolicyAuto && !state.config.Strict && binding.SourceIP == "" && len(binding.DNSServers) > 0 {
		legacyCtx, cancel := context.WithTimeout(ctx, remainingQueryBudget(ctx, state.config.QueryTimeout)/2)
		result, ttl, err := r.resolveLegacyUsing(legacyCtx, domain, wireType, binding, networkDNSServers(binding), state.config.QueryTimeout)
		cancel()
		if err == nil {
			return result, ttl, nil
		}
		if ctx.Err() != nil {
			return Result{}, 0, ctx.Err()
		}
	}
	if state.config.Policy != PolicyOff && state.config.Policy != PolicySystem {
		// Auto must leave a real deadline budget for source-bound traditional
		// DNS when HTTPS resolvers silently drop packets.
		dohCtx := ctx
		cancelDoH := func() {}
		if state.config.Policy == PolicyAuto {
			dohCtx, cancelDoH = context.WithTimeout(ctx, remainingQueryBudget(ctx, state.config.QueryTimeout)/2)
		}
		result, ttl, err := r.resolveDoH(dohCtx, domain, wireType, binding, state)
		cancelDoH()
		if err == nil {
			r.recordDoHSuccess(binding)
			return result, ttl, nil
		}
		if ctx.Err() != nil {
			return Result{}, 0, ctx.Err()
		}
		r.dohFailures.Add(1)
		if state.config.Policy != PolicyAuto {
			r.recordStrictFailure(state, binding, err)
			return Result{}, 0, fmt.Errorf("DoH resolution failed: %w", err)
		}
		r.automaticFallbacks.Add(1)
		legacyResult, legacyTTL, legacyErr := r.resolveLegacy(ctx, domain, wireType, binding, state)
		if legacyErr == nil {
			return legacyResult, legacyTTL, nil
		}
		return Result{}, 0, errors.Join(
			fmt.Errorf("automatic DoH failed: %w", err),
			fmt.Errorf("traditional DNS fallback failed: %w", legacyErr),
		)
	}
	return r.resolveLegacy(ctx, domain, wireType, binding, state)
}

const (
	// maxDoHRace limits concurrent DoH dials per batch; see resolveDoH.
	maxDoHRace = 2
)

func (r *Resolver) resolveDoH(
	ctx context.Context,
	domain string,
	recordType uint16,
	binding Binding,
	state resolverState,
) (Result, time.Duration, error) {
	var endpoints []Endpoint
	for _, endpoint := range ConfigEndpoints(state.config) {
		if endpoint.IP == "" || supportsEndpoint(binding, endpoint.IP) {
			endpoints = append(endpoints, endpoint)
		}
	}
	if binding.SourceIPv6 != "" && state.config.Policy == PolicyDNSPod {
		return r.resolveDNSPodDualStack(ctx, domain, recordType, binding, endpoints, state)
	}
	if len(endpoints) == 0 {
		return Result{}, 0, fmt.Errorf("no DoH endpoint configured")
	}
	return r.resolveDoHEndpoints(ctx, domain, recordType, binding, endpoints, state)
}

// DNSPod hostname bootstrap runs concurrently with existing IPv4 endpoints.
// Healthy IPv4 must not wait for unavailable IPv6 DNS, and broken IPv4 must
// not prevent an IPv6-capable link from reaching the encrypted provider.
func (r *Resolver) resolveDNSPodDualStack(ctx context.Context, domain string, recordType uint16, binding Binding, endpoints []Endpoint, state resolverState) (Result, time.Duration, error) {
	ctx, cancel := context.WithCancel(ctx)
	defer cancel()
	type outcome struct {
		result Result
		ttl    time.Duration
		err    error
	}
	outcomes := make(chan outcome, 2)
	pending := 1
	if len(endpoints) > 0 {
		pending++
		go func() {
			result, ttl, err := r.resolveDoHEndpoints(ctx, domain, recordType, binding, endpoints, state)
			outcomes <- outcome{result, ttl, err}
		}()
	}
	go func() {
		v6 := binding
		v6.SourceIP = ""
		bootstrapCtx, stop := context.WithTimeout(ctx, remainingQueryBudget(ctx, state.config.QueryTimeout)/2)
		bootstrap, _, err := r.resolveLegacy(bootstrapCtx, "doh.pub", dnsTypeAAAA, v6, state)
		stop()
		if err != nil {
			outcomes <- outcome{err: fmt.Errorf("IPv6 DoH bootstrap: %w", err)}
			return
		}
		var v6Endpoints []Endpoint
		for _, address := range bootstrap.Addresses {
			if supportsEndpoint(v6, address) {
				v6Endpoints = append(v6Endpoints, Endpoint{IP: address, Host: "doh.pub", Path: "/dns-query"})
				if len(v6Endpoints) == 8 {
					break
				}
			}
		}
		if len(v6Endpoints) == 0 {
			outcomes <- outcome{err: errors.New("IPv6 DoH bootstrap returned no usable address")}
			return
		}
		result, ttl, err := r.resolveDoHEndpoints(ctx, domain, recordType, binding, v6Endpoints, state)
		outcomes <- outcome{result, ttl, err}
	}()
	var failures []error
	for range pending {
		select {
		case result := <-outcomes:
			if result.err == nil {
				return result.result, result.ttl, nil
			}
			failures = append(failures, result.err)
		case <-ctx.Done():
			return Result{}, 0, ctx.Err()
		}
	}
	return Result{}, 0, errors.Join(failures...)
}

func (r *Resolver) resolveDoHEndpoints(ctx context.Context, domain string, recordType uint16, binding Binding, endpoints []Endpoint, state resolverState) (Result, time.Duration, error) {
	// Race endpoints in small batches, each with its own bounded time budget.
	// A single shared deadline would let the first endpoints consume the whole
	// budget while blocked, starving later (possibly healthy) endpoints of any
	// attempt; per-batch budgets guarantee every batch gets a real chance.
	batchCount := (len(endpoints) + maxDoHRace - 1) / maxDoHRace
	batchBudget := remainingQueryBudget(ctx, state.config.QueryTimeout) / time.Duration(batchCount)
	var failures []error
	for start := 0; start < len(endpoints); start += maxDoHRace {
		end := start + maxDoHRace
		if end > len(endpoints) {
			end = len(endpoints)
		}
		batch := endpoints[start:end]
		batchCtx, cancel := context.WithTimeout(ctx, batchBudget)
		result, ttl, err := r.raceDoHBatch(
			batchCtx,
			batch,
			domain,
			recordType,
			binding,
			state,
		)
		cancel()
		if err == nil {
			return result, ttl, nil
		}
		failures = append(failures, err)
		if ctx.Err() != nil {
			break
		}
	}
	return Result{}, 0, errors.Join(failures...)
}

func (r *Resolver) raceDoHBatch(
	ctx context.Context,
	batch []Endpoint,
	domain string,
	recordType uint16,
	binding Binding,
	state resolverState,
) (Result, time.Duration, error) {
	type outcome struct {
		result Result
		ttl    time.Duration
		err    error
	}
	outcomes := make(chan outcome, len(batch))
	for _, endpoint := range batch {
		endpoint := endpoint
		go func() {
			result, ttl, err := r.queryDoHWithState(
				ctx,
				domain,
				recordType,
				binding,
				endpoint,
				state,
			)
			outcomes <- outcome{result: result, ttl: ttl, err: err}
		}()
	}
	var failures []error
	for range batch {
		select {
		case outcome := <-outcomes:
			if outcome.err == nil {
				r.dohSuccesses.Add(1)
				return outcome.result, outcome.ttl, nil
			}
			failures = append(failures, outcome.err)
		case <-ctx.Done():
			return Result{}, 0, ctx.Err()
		}
	}
	return Result{}, 0, errors.Join(failures...)
}

func (r *Resolver) resolveLegacy(
	ctx context.Context,
	domain string,
	recordType uint16,
	binding Binding,
	state resolverState,
) (Result, time.Duration, error) {
	servers := LegacyServers(state.config, binding)
	return r.resolveLegacyUsing(ctx, domain, recordType, binding, servers, state.config.QueryTimeout)
}

func networkDNSServers(binding Binding) []string {
	var servers []string
	for _, server := range binding.DNSServers {
		if supportsEndpoint(binding, server) {
			servers = append(servers, server)
		}
	}
	return servers
}

func (r *Resolver) resolveLegacyUsing(ctx context.Context, domain string, recordType uint16, binding Binding, servers []string, queryTimeout time.Duration) (Result, time.Duration, error) {
	var failures []error
	if len(servers) == 0 {
		return Result{}, 0, fmt.Errorf("no DNS server matches adapter %q address families", binding.Name)
	}
	for index, server := range servers {
		// Reserve time for TCP and later servers even when the first DNS
		// server drops UDP instead of returning an error.
		attemptBudget := remainingQueryBudget(ctx, queryTimeout) / time.Duration(2*(len(servers)-index))
		udpCtx, cancelUDP := context.WithTimeout(ctx, attemptBudget)
		result, ttl, err := r.queryUDP(udpCtx, domain, recordType, binding, server)
		cancelUDP()
		if err == nil {
			r.legacySuccesses.Add(1)
			return result, ttl, nil
		}
		failures = append(failures, fmt.Errorf("udp/%s: %w", server, err))
		tcpCtx, cancelTCP := context.WithTimeout(ctx, attemptBudget)
		result, ttl, err = r.queryTCP(tcpCtx, domain, recordType, binding, server)
		cancelTCP()
		if err == nil {
			r.legacySuccesses.Add(1)
			return result, ttl, nil
		}
		failures = append(failures, fmt.Errorf("tcp/%s: %w", server, err))
		if ctx.Err() != nil {
			break
		}
	}
	if ctx.Err() != nil {
		return Result{}, 0, ctx.Err()
	}
	r.legacyFailures.Add(1)
	return Result{}, 0, errors.Join(failures...)
}

func remainingQueryBudget(ctx context.Context, fallback time.Duration) time.Duration {
	if deadline, ok := ctx.Deadline(); ok {
		return max(0, time.Until(deadline))
	}
	return fallback
}

func (r *Resolver) queryUDP(
	ctx context.Context,
	domain string,
	recordType uint16,
	binding Binding,
	server string,
) (Result, time.Duration, error) {
	return r.queryUDPAt(ctx, domain, recordType, binding, server, "53")
}

func (r *Resolver) queryUDPAt(
	ctx context.Context,
	domain string,
	recordType uint16,
	binding Binding,
	server string,
	port string,
) (Result, time.Duration, error) {
	packet, queryID, err := buildQuery(domain, recordType)
	if err != nil {
		return Result{}, 0, err
	}
	address := net.JoinHostPort(server, port)
	connection, err := r.dial(ctx, endpointNetwork("udp", server), address, binding)
	if err != nil {
		return Result{}, 0, err
	}
	defer connection.Close()
	stopCancellation := context.AfterFunc(ctx, func() { _ = connection.Close() })
	defer stopCancellation()
	setContextDeadline(connection, ctx)
	if _, err := connection.Write(packet); err != nil {
		return Result{}, 0, err
	}
	response := make([]byte, 4096)
	count, err := connection.Read(response)
	if err != nil {
		return Result{}, 0, err
	}
	answer, err := parseResponse(response[:count], queryID, recordType)
	if err != nil {
		return Result{}, 0, err
	}
	return Result{
		Address:    answer.Address,
		Addresses:  append([]string(nil), answer.Addresses...),
		Transport:  "udp",
		Server:     address,
		rawRecords: cloneRawRecords(answer.Raw),
	}, answer.TTL, nil
}

func (r *Resolver) queryTCP(
	ctx context.Context,
	domain string,
	recordType uint16,
	binding Binding,
	server string,
) (Result, time.Duration, error) {
	return r.queryTCPAt(ctx, domain, recordType, binding, server, "53")
}

func (r *Resolver) queryTCPAt(
	ctx context.Context,
	domain string,
	recordType uint16,
	binding Binding,
	server string,
	port string,
) (Result, time.Duration, error) {
	packet, queryID, err := buildQuery(domain, recordType)
	if err != nil {
		return Result{}, 0, err
	}
	address := net.JoinHostPort(server, port)
	connection, err := r.dial(ctx, endpointNetwork("tcp", server), address, binding)
	if err != nil {
		return Result{}, 0, err
	}
	defer connection.Close()
	stopCancellation := context.AfterFunc(ctx, func() { _ = connection.Close() })
	defer stopCancellation()
	setContextDeadline(connection, ctx)
	if err := binary.Write(connection, binary.BigEndian, uint16(len(packet))); err != nil {
		return Result{}, 0, err
	}
	if _, err := connection.Write(packet); err != nil {
		return Result{}, 0, err
	}
	var length uint16
	if err := binary.Read(connection, binary.BigEndian, &length); err != nil {
		return Result{}, 0, err
	}
	if length == 0 || int(length) > maxDNSMessageBytes {
		return Result{}, 0, fmt.Errorf("invalid DNS TCP response length %d", length)
	}
	response := make([]byte, int(length))
	if _, err := io.ReadFull(connection, response); err != nil {
		return Result{}, 0, err
	}
	answer, err := parseResponse(response, queryID, recordType)
	if err != nil {
		return Result{}, 0, err
	}
	return Result{
		Address:    answer.Address,
		Addresses:  append([]string(nil), answer.Addresses...),
		Transport:  "tcp",
		Server:     address,
		rawRecords: cloneRawRecords(answer.Raw),
	}, answer.TTL, nil
}

func (r *Resolver) queryDoH(
	ctx context.Context,
	domain string,
	recordType uint16,
	binding Binding,
	endpoint Endpoint,
) (Result, time.Duration, error) {
	return r.queryDoHWithState(ctx, domain, recordType, binding, endpoint, r.snapshot())
}

func (r *Resolver) queryDoHWithState(
	ctx context.Context,
	domain string,
	recordType uint16,
	binding Binding,
	endpoint Endpoint,
	state resolverState,
) (Result, time.Duration, error) {
	if endpoint.IP == "" {
		return r.queryBootstrappedDoH(ctx, domain, recordType, binding, endpoint, state)
	}
	packet, queryID, err := buildQuery(domain, recordType)
	if err != nil {
		return Result{}, 0, err
	}
	address := net.JoinHostPort(endpoint.IP, endpoint.port())
	request, err := http.NewRequestWithContext(
		ctx,
		http.MethodPost,
		"https://"+endpoint.authority()+endpoint.Path,
		bytes.NewReader(packet),
	)
	if err != nil {
		return Result{}, 0, err
	}
	request.Host = endpoint.authority()
	request.Header.Set("Accept", "application/dns-message")
	request.Header.Set("Content-Type", "application/dns-message")
	request.Header.Set("User-Agent", "LinkPilot-Engine/1")
	transport, err := r.doHTransportWithTimeout(binding, endpoint, state.config.QueryTimeout)
	if err != nil {
		return Result{}, 0, err
	}
	// RoundTrip does not follow redirects to unconfigured resolvers.
	response, err := transport.RoundTrip(request)
	if err != nil {
		return Result{}, 0, err
	}
	defer response.Body.Close()
	if response.StatusCode != http.StatusOK {
		return Result{}, 0, fmt.Errorf("DoH HTTP status %d", response.StatusCode)
	}
	if contentType := strings.TrimSpace(response.Header.Get("Content-Type")); contentType != "" {
		mediaType, _, parseErr := mime.ParseMediaType(contentType)
		if parseErr != nil || !strings.EqualFold(mediaType, "application/dns-message") {
			return Result{}, 0, fmt.Errorf("unexpected DoH content type %q", contentType)
		}
	}
	body, err := io.ReadAll(io.LimitReader(response.Body, maxDNSMessageBytes+1))
	if err != nil {
		return Result{}, 0, err
	}
	if len(body) > maxDNSMessageBytes {
		return Result{}, 0, fmt.Errorf("DoH response exceeds %d bytes", maxDNSMessageBytes)
	}
	answer, err := parseResponse(body, queryID, recordType)
	if err != nil {
		return Result{}, 0, err
	}
	return Result{
		Address:    answer.Address,
		Addresses:  append([]string(nil), answer.Addresses...),
		Transport:  "doh",
		Server:     endpoint.Host + "@" + address,
		DoHPath:    endpoint.Path,
		rawRecords: cloneRawRecords(answer.Raw),
	}, answer.TTL, nil
}

func (r *Resolver) recordDoHSuccess(binding Binding) {
	key := bindingKey(binding)
	r.mu.Lock()
	delete(r.strictFailures, key)
	delete(r.fallbackEmitted, key)
	r.mu.Unlock()
}

func (r *Resolver) recordStrictFailure(state resolverState, binding Binding, failure error) {
	// An explicitly custom encrypted-only policy must never request a desktop
	// compatibility restart that silently changes the policy to plaintext.
	if state.config.Policy == PolicyCustom || state.config.Policy == PolicyDoH || state.config.Policy == PolicyDoT {
		return
	}
	key := bindingKey(binding)
	var handler func(FallbackEvent)
	r.mu.Lock()
	r.strictFailures[key]++
	if r.strictFailures[key] >= state.config.FailureThreshold && !r.fallbackEmitted[key] {
		r.fallbackEmitted[key] = true
		handler = r.onFallback
	}
	r.mu.Unlock()
	if handler != nil {
		handler(FallbackEvent{
			Adapter: binding.Name,
			Policy:  state.config.Policy,
			Reason:  limitText(failure.Error(), 512),
		})
	}
}

func (r *Resolver) removeExpiredLocked(now time.Time) {
	for {
		key, ok := r.cacheExpiry.PopExpired(now)
		if !ok {
			return
		}
		delete(r.cache, key)
	}
}

func (r *Resolver) makeCacheRoomLocked(now time.Time, maxEntries int) {
	r.removeExpiredLocked(now)
	for len(r.cache) >= maxEntries {
		oldestKey, _, ok := r.cacheExpiry.First()
		if !ok {
			return
		}
		r.cacheExpiry.Delete(oldestKey)
		delete(r.cache, oldestKey)
	}
}

func bindingKey(binding Binding) string {
	return binding.Name + "\x00" + binding.SourceIP + "\x00" + strconv.Itoa(binding.IfIndex) + "\x00" + binding.SourceIPv6 + "\x00" + strconv.Itoa(binding.IPv6IfIndex) + "\x00" + strings.Join(binding.DNSServers, "\x00")
}

func setContextDeadline(connection net.Conn, ctx context.Context) {
	if deadline, ok := ctx.Deadline(); ok {
		_ = connection.SetDeadline(deadline)
	}
}

func limitText(value string, maximum int) string {
	value = strings.TrimSpace(value)
	if len(value) <= maximum {
		return value
	}
	return value[:maximum]
}
