package dns

import (
	"context"
	"crypto/x509"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"strconv"
	"strings"
	"sync"
	"testing"
	"time"
)

func redirectLegacyDial(resolver *Resolver, target string) {
	originalDial := resolver.dial
	resolver.dial = func(ctx context.Context, network, address string, binding Binding) (net.Conn, error) {
		if address == "127.0.0.1:53" {
			return originalDial(ctx, network, target, binding)
		}
		return originalDial(ctx, network, address, binding)
	}
}

func TestResolverConfigureHotSwapsConfigurationAndPreservesHistory(t *testing.T) {
	defaultUpstream := startMockUDPUpstream(t, "192.0.2.44")
	ruleUpstream := startMockUDPUpstream(t, "192.0.2.60")
	resolver, err := New(context.Background(), Config{
		Policy:        PolicyOff,
		Strict:        true,
		LegacyServers: []string{"127.0.0.1"},
		QueryTimeout:  2 * time.Second,
		CacheTTL:      time.Minute,
	}, func(ctx context.Context, network, address string, binding Binding) (net.Conn, error) {
		return loopbackDNSDial(ctx, network, address, binding)
	})
	if err != nil {
		t.Fatal(err)
	}
	redirectLegacyDial(resolver, defaultUpstream.addr)

	query := Query{Domain: "plain.test", RecordType: RecordA, Binding: loopbackBinding}
	first, firstRecord, err := resolver.ResolveWithRecord(context.Background(), query)
	if err != nil {
		t.Fatalf("initial resolve failed: %v", err)
	}
	if first.Address != "192.0.2.44" || !firstRecord.Success {
		t.Fatalf("initial result = %+v record = %+v", first, firstRecord)
	}
	historyBefore := len(resolver.Records())

	invalid := Config{
		Policy:        PolicyOff,
		Strict:        true,
		LegacyServers: []string{"127.0.0.1"},
		QueryTimeout:  2 * time.Second,
		DomainRules:   []DomainRule{{Domain: "invalid.test"}},
	}
	if err := resolver.Configure(invalid); err == nil {
		t.Fatal("invalid hot configuration unexpectedly accepted")
	}
	cached, cachedRecord, err := resolver.ResolveWithRecord(context.Background(), query)
	if err != nil {
		t.Fatalf("cached resolve after rejected configure failed: %v", err)
	}
	if !cached.Cached || cached.Address != "192.0.2.44" || !cachedRecord.Cached {
		t.Fatalf("rejected configure disturbed cache: result=%+v record=%+v", cached, cachedRecord)
	}
	if got := defaultUpstream.queries.Load(); got != 1 {
		t.Fatalf("default upstream queries after rejected configure = %d, want 1", got)
	}

	beforeStatus := resolver.Status()
	updated := Config{
		Policy:        PolicyOff,
		Strict:        true,
		LegacyServers: []string{"127.0.0.1"},
		QueryTimeout:  2 * time.Second,
		CacheTTL:      time.Minute,
		DomainRules: []DomainRule{
			{Domain: "example.test", Server: "udp://" + ruleUpstream.addr},
			{Domain: "dead.test", Server: "https://127.0.0.1:1/dns-query"},
		},
		Rewrites: []RewriteRule{{Pattern: "rewrite.example", Targets: []string{"203.0.113.9"}, Enabled: true}},
	}
	if err := resolver.Configure(updated); err != nil {
		t.Fatalf("hot configure failed: %v", err)
	}
	if snapshot := resolver.CacheEntries(10); snapshot.Total != 0 || len(snapshot.Entries) != 0 {
		t.Fatalf("cache was not invalidated: %+v", snapshot)
	}
	if got := len(resolver.Records()); got < historyBefore {
		t.Fatalf("history shrank from %d to %d", historyBefore, got)
	}
	afterStatus := resolver.Status()
	if afterStatus.Policy != PolicyOff || !afterStatus.Strict || len(afterStatus.LegacyServers) != 1 || afterStatus.LegacyServers[0] != "127.0.0.1" {
		t.Fatalf("status after configure = %+v", afterStatus)
	}
	if afterStatus.Queries < beforeStatus.Queries || afterStatus.CacheHits < beforeStatus.CacheHits {
		t.Fatalf("status counters regressed: before=%+v after=%+v", beforeStatus, afterStatus)
	}

	ruleResult, ruleRecord, err := resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "api.example.test", RecordType: RecordA, Binding: loopbackBinding,
	})
	if err != nil {
		t.Fatalf("hot domain rule resolve failed: %v", err)
	}
	if ruleResult.Address != "192.0.2.60" || ruleResult.MatchedRule != "example.test" ||
		!ruleRecord.Success || ruleRecord.MatchedRule != "example.test" || ruleRecord.Server != ruleUpstream.addr {
		t.Fatalf("hot domain rule result = %+v record = %+v", ruleResult, ruleRecord)
	}

	rewriteResult, rewriteRecord, err := resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "rewrite.example", RecordType: RecordA, Binding: loopbackBinding,
	})
	if err != nil {
		t.Fatalf("hot rewrite resolve failed: %v", err)
	}
	if rewriteResult.Address != "203.0.113.9" || rewriteResult.RewriteRule != "rewrite.example" ||
		!rewriteRecord.Success || rewriteRecord.RewriteRule != "rewrite.example" {
		t.Fatalf("hot rewrite result = %+v record = %+v", rewriteResult, rewriteRecord)
	}

	defaultQueries := defaultUpstream.queries.Load()
	if _, failedRecord, err := resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "dead.test", RecordType: RecordA, Binding: loopbackBinding,
	}); err == nil {
		t.Fatal("unreachable authoritative domain rule unexpectedly resolved")
	} else if failedRecord.MatchedRule != "dead.test" || failedRecord.Provider != "Domain rule" {
		t.Fatalf("failed domain rule attribution = %+v", failedRecord)
	}
	if got := defaultUpstream.queries.Load(); got != defaultQueries {
		t.Fatalf("authoritative domain rule fell back to global upstream: queries %d -> %d", defaultQueries, got)
	}
}

func TestResolverConfigureHotSwapsDoHPathAndPrunesOldEndpoint(t *testing.T) {
	const firstPath = "/first?profile=one"
	const secondPath = "/second%2Fquery?profile=test&key=a%2Bb"
	var mu sync.Mutex
	seen := map[string]int{}
	server := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		uri := r.RequestURI
		if uri != firstPath && uri != secondPath {
			http.Error(w, "unexpected path", http.StatusNotFound)
			return
		}
		packet, err := io.ReadAll(r.Body)
		if err != nil {
			http.Error(w, "read failed", http.StatusBadRequest)
			return
		}
		address := "192.0.2.88"
		if uri == secondPath {
			address = "192.0.2.89"
		}
		answer, err := answerForQueryRaw(packet, dnsTypeA, address, 60)
		if err != nil {
			http.Error(w, "answer failed", http.StatusInternalServerError)
			return
		}
		mu.Lock()
		seen[uri]++
		mu.Unlock()
		w.Header().Set("Content-Type", "application/dns-message")
		_, _ = w.Write(answer)
	}))
	defer server.Close()
	port := strconv.Itoa(server.Listener.Addr().(*net.TCPAddr).Port)
	initial := Config{
		Policy:       PolicyDoH,
		DoHServers:   []string{"https://127.0.0.1:" + port + firstPath},
		QueryTimeout: 2 * time.Second,
		CacheTTL:     time.Minute,
	}
	resolver, err := New(context.Background(), initial, loopbackDNSDial)
	if err != nil {
		t.Fatal(err)
	}
	trustDoHServer := func(config Config) {
		t.Helper()
		endpoint := ConfigEndpoints(config)[0]
		transport, err := resolver.doHTransport(loopbackBinding, endpoint)
		if err != nil {
			t.Fatal(err)
		}
		roots := x509.NewCertPool()
		roots.AddCert(server.Certificate())
		transport.TLSClientConfig.RootCAs = roots
	}
	normalizedInitial, err := NormalizeConfig(initial)
	if err != nil {
		t.Fatal(err)
	}
	oldEndpoint := ConfigEndpoints(normalizedInitial)[0]
	trustDoHServer(normalizedInitial)
	result, record, err := resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "path.test", RecordType: RecordA, Binding: loopbackBinding,
	})
	if err != nil {
		t.Fatalf("initial DoH resolve failed: %v", err)
	}
	if result.Address != "192.0.2.88" || result.DoHPath != firstPath || record.DoHPath != firstPath {
		t.Fatalf("initial DoH result = %+v record = %+v", result, record)
	}

	updated := Config{
		Policy:       PolicyDoH,
		DoHServers:   []string{"https://127.0.0.1:" + port + secondPath},
		QueryTimeout: 2 * time.Second,
		CacheTTL:     time.Minute,
	}
	if err := resolver.Configure(updated); err != nil {
		t.Fatalf("hot DoH configure failed: %v", err)
	}
	normalizedUpdated, err := NormalizeConfig(updated)
	if err != nil {
		t.Fatal(err)
	}
	trustDoHServer(normalizedUpdated)
	if len(resolver.dohTransports) != 1 {
		t.Fatalf("DoH transport pool = %d entries, want 1 after pruning", len(resolver.dohTransports))
	}
	if _, stale := resolver.dohTransports[dohPoolKey{binding: bindingKey(loopbackBinding), endpoint: oldEndpoint}]; stale {
		t.Fatal("old DoH endpoint transport was not pruned")
	}
	result, record, err = resolver.ResolveWithRecord(context.Background(), Query{
		Domain: "path.test", RecordType: RecordA, Binding: loopbackBinding,
	})
	if err != nil {
		t.Fatalf("updated DoH resolve failed: %v", err)
	}
	if result.Address != "192.0.2.89" || result.DoHPath != secondPath || record.DoHPath != secondPath {
		t.Fatalf("updated DoH result = %+v record = %+v", result, record)
	}
	mu.Lock()
	firstSeen, secondSeen := seen[firstPath], seen[secondPath]
	mu.Unlock()
	if firstSeen != 1 || secondSeen != 1 {
		t.Fatalf("DoH requests = first:%d second:%d, want 1 each", firstSeen, secondSeen)
	}
}

func TestResolverConfigureRetiresUnusedDoTIdlePools(t *testing.T) {
	f := newDoTFixture(t, false, nil)
	endpoint := f.endpoint
	f.trust(t, loopbackBinding, endpoint)
	result, err := f.resolver.Resolve(context.Background(), Query{
		Domain: "secure.example", RecordType: RecordA, Binding: loopbackBinding,
	})
	if err != nil || result.Address != "192.0.2.44" || result.Transport != "dot" {
		t.Fatalf("initial DoT result = %+v err=%v", result, err)
	}
	if got := f.queries.Load(); got != 1 {
		t.Fatalf("initial DoT queries = %d, want 1", got)
	}
	if err := f.resolver.Configure(Config{
		Policy:        PolicyOff,
		Strict:        true,
		LegacyServers: []string{"127.0.0.1"},
		QueryTimeout:  time.Second,
	}); err != nil {
		t.Fatalf("hot configure away from DoT failed: %v", err)
	}
	if len(f.resolver.dotPools) != 0 {
		t.Fatalf("DoT pools after configure = %d, want 0", len(f.resolver.dotPools))
	}
	if f.closed.Load() == 0 {
		t.Fatal("retired DoT idle connection was not closed")
	}
	result, err = f.resolver.Resolve(context.Background(), Query{
		Domain: "legacy.example", RecordType: RecordA, Binding: loopbackBinding,
	})
	if err != nil || result.Transport != "udp" {
		t.Fatalf("post-configure resolve = %+v err=%v, want legacy UDP", result, err)
	}
	if got := f.queries.Load(); got != 1 {
		t.Fatalf("retired DoT endpoint still queried: %d", got)
	}
}

func TestResolverConfigureConcurrentWithResolve(t *testing.T) {
	ruleA := startMockUDPUpstream(t, "192.0.2.60")
	ruleB := startMockUDPUpstream(t, "192.0.2.61")
	resolver, err := New(context.Background(), Config{
		Policy:        PolicyOff,
		Strict:        true,
		LegacyServers: []string{"127.0.0.1"},
		QueryTimeout:  time.Second,
		DomainRules:   []DomainRule{{Domain: "race.test", Server: "udp://" + ruleA.addr}},
	}, loopbackDNSDial)
	if err != nil {
		t.Fatal(err)
	}
	configFor := func(server string) Config {
		return Config{
			Policy:        PolicyOff,
			Strict:        true,
			LegacyServers: []string{"127.0.0.1"},
			QueryTimeout:  time.Second,
			DomainRules:   []DomainRule{{Domain: "race.test", Server: "udp://" + server}},
		}
	}
	var wg sync.WaitGroup
	errs := make(chan error, 16)
	for worker := 0; worker < 4; worker++ {
		wg.Add(1)
		go func(index int) {
			defer wg.Done()
			for iteration := 0; iteration < 25; iteration++ {
				config := configFor(ruleA.addr)
				if (index+iteration)%2 == 1 {
					config = configFor(ruleB.addr)
				}
				if err := resolver.Configure(config); err != nil {
					errs <- fmt.Errorf("configure: %w", err)
					return
				}
				result, err := resolver.Resolve(context.Background(), Query{
					Domain: "race.test", RecordType: RecordA, Binding: loopbackBinding,
				})
				if err != nil {
					errs <- fmt.Errorf("resolve: %w", err)
					return
				}
				if result.Address != "192.0.2.60" && result.Address != "192.0.2.61" {
					errs <- fmt.Errorf("unexpected race answer %q", result.Address)
					return
				}
				if result.MatchedRule != "race.test" {
					errs <- fmt.Errorf("unexpected matched rule %q", result.MatchedRule)
					return
				}
			}
		}(worker)
	}
	wg.Wait()
	close(errs)
	for err := range errs {
		if err != nil && !strings.Contains(err.Error(), "context canceled") {
			t.Fatal(err)
		}
	}
}
