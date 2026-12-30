package proxy

import (
	"bufio"
	"context"
	"errors"
	"fmt"
	"io"
	"net"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/LONGHEIHEI/LinkPilot/engine/internal/dns"
)

type Server struct {
	cdn              *steamCDN
	config           Config
	tcpTuningMode    tcpTuningMode
	udpTuningMode    udpTuningMode
	udpPerformance   *performanceTable
	performance      *performanceTable
	scheduler        *scheduler
	schedulers       map[string]*scheduler
	health           *healthTable
	registry         *registry
	resolver         *dns.Resolver
	dialTCP          func(context.Context, *net.Dialer, string) (net.Conn, error)
	dialUDP          func(context.Context, *net.Dialer, string) (net.Conn, error)
	listenTCP        func(string, string) (net.Listener, error)
	listenUDP        func(string, *net.UDPAddr) (*net.UDPConn, error)
	udpFlowLimit     int
	udpIdleTimeout   time.Duration
	udpSweepInterval time.Duration

	mu                        sync.RWMutex
	ctx                       context.Context
	cancel                    context.CancelFunc
	listeners                 []net.Listener
	dnsListener               *dns.Listener
	localDoH                  *dns.DoHServer
	dnsEgressAdapter          string
	endpoints                 Endpoints
	running                   bool
	wg                        sync.WaitGroup
	dnsFallbackHandler        func(dns.FallbackEvent)
	connectFailureHandler     func(string)
	lastConnectFailureLog     time.Time
	suppressedConnectFailures uint64
}

func (s *Server) SetConnectFailureHandler(handler func(string)) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.connectFailureHandler = handler
}

// Keep raw adapter/dial errors available to support logs without flooding the
// event transport when many applications retry together. reply describes the
// protocol-level failure returned to the client (for example socks_reply=5 or
// http_status=502).
func (s *Server) reportConnectFailure(channel, target, reply string, err error) {
	s.mu.Lock()
	handler := s.connectFailureHandler
	if handler == nil {
		s.mu.Unlock()
		return
	}
	if time.Since(s.lastConnectFailureLog) < time.Second {
		s.suppressedConnectFailures++
		s.mu.Unlock()
		return
	}
	suppressed := s.suppressedConnectFailures
	s.suppressedConnectFailures = 0
	s.lastConnectFailureLog = time.Now()
	s.mu.Unlock()
	handler(fmt.Sprintf("connect_failed channel=%q target=%q %s suppressed=%d error=%v", channel, target, reply, suppressed, err))
}

func New(config Config) (*Server, error) {
	normalized, err := normalizeConfig(config)
	if err != nil {
		return nil, err
	}
	health := newHealthTableConfigured(
		normalized.Adapters,
		*normalized.DomainIsolation,
		*normalized.DomainIsolationExpiry,
		normalized.DomainQuarantines,
	)
	server := &Server{
		config:        normalized,
		tcpTuningMode: tcpTuningModeFromEnvironment(),
		udpTuningMode: udpTuningModeFromEnvironment(),
		scheduler:     newScheduler(normalized.Adapters, normalized.Weighted, health),
		schedulers:    make(map[string]*scheduler, len(normalized.Channels)),
		health:        health,
		registry:      newRegistry(normalized.Adapters),
	}
	for _, channel := range normalized.Channels {
		if channel.Name == ChannelDirect {
			continue
		}
		if channel.Name == ChannelAggregation {
			server.scheduler = newScheduler(adaptersForChannel(normalized.Adapters, channel), normalized.Weighted, health)
			server.schedulers[channel.Name] = server.scheduler
			continue
		}
		server.schedulers[channel.Name] = newScheduler(
			adaptersForChannel(normalized.Adapters, channel),
			normalized.Weighted,
			health,
		)
	}
	server.performance = newPerformanceTable()
	server.udpPerformance = newUDPPerformanceTable()
	server.scheduler.setLatency(newLatencyTable())
	server.scheduler.setStrategy(normalized.Strategy)
	server.scheduler.performance = server.performance
	server.scheduler.udpPerformance = server.udpPerformance
	for _, scheduler := range server.schedulers {
		scheduler.performance = server.performance
		scheduler.udpPerformance = server.udpPerformance
	}
	server.dialTCP = func(
		ctx context.Context,
		dialer *net.Dialer,
		target string,
	) (net.Conn, error) {
		network := "tcp4"
		if local, ok := dialer.LocalAddr.(*net.TCPAddr); ok && local.IP.To4() == nil {
			network = "tcp6"
		}
		return dialer.DialContext(ctx, network, target)
	}
	server.listenTCP = net.Listen
	server.dialUDP = func(
		ctx context.Context,
		dialer *net.Dialer,
		target string,
	) (net.Conn, error) {
		network := "udp4"
		if local, ok := dialer.LocalAddr.(*net.UDPAddr); ok && local.IP.To4() == nil {
			network = "udp6"
		}
		return dialer.DialContext(ctx, network, target)
	}
	server.listenUDP = net.ListenUDP
	server.udpFlowLimit = defaultUDPFlowLimit
	server.udpIdleTimeout = defaultUDPFlowIdleTimeout
	server.udpSweepInterval = defaultUDPFlowSweepInterval
	return server, nil
}

func (s *Server) Start() (Endpoints, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.running {
		return s.endpoints, nil
	}

	s.ctx, s.cancel = context.WithCancel(context.Background())
	resolver, err := dns.New(s.ctx, s.config.DNS, s.dialDNS)
	if err != nil {
		s.cancel()
		return Endpoints{}, fmt.Errorf("create DNS resolver: %w", err)
	}
	resolver.SetFallbackHandler(s.dnsFallbackHandler)
	s.resolver = resolver
	s.dnsEgressAdapter = s.config.DNSEgressAdapter
	dnsListener, err := dns.StartListener(s.ctx, s.resolveWireDNS)
	if err != nil {
		s.cancel()
		s.resolver = nil
		return Endpoints{}, err
	}
	s.dnsListener = dnsListener
	var localDoH *dns.DoHServer
	if s.config.LocalDoH != nil {
		localDoH, err = dns.StartDoH(s.ctx, *s.config.LocalDoH, s.resolveWireDNS)
		if err != nil {
			_ = s.closeDNSListener()
			s.cancel()
			s.resolver = nil
			return Endpoints{}, fmt.Errorf("start local DoH: %w", err)
		}
		s.localDoH = localDoH
	}
	s.cdn = newSteamCDN(s.ctx, s.config.SteamCDNEnabled)
	s.wg.Add(1)
	go func(ctx context.Context) { defer s.wg.Done(); s.scheduler.latency.run(ctx, s.scheduler) }(s.ctx)
	s.wg.Add(1)
	go func(ctx context.Context) { defer s.wg.Done(); s.performance.run(ctx) }(s.ctx)
	s.wg.Add(1)
	go func(ctx context.Context) { defer s.wg.Done(); s.udpPerformance.run(ctx) }(s.ctx)
	s.registry.resetRateBaseline(time.Now().UTC())
	s.wg.Add(1)
	go func(ctx context.Context) { defer s.wg.Done(); s.registry.runRateSampler(ctx) }(s.ctx)

	if len(s.config.Channels) > 0 {
		return s.startChannelListeners()
	}
	socks, err := s.listenTCP("tcp4", listenAddress(s.config.ListenHost, s.config.SOCKSPort))
	if err != nil {
		_ = s.closeLocalDoH()
		_ = s.closeDNSListener()
		s.cancel()
		s.resolver = nil
		return Endpoints{}, fmt.Errorf("listen SOCKS: %w", err)
	}
	httpListener, err := s.listenTCP("tcp4", listenAddress(s.config.ListenHost, s.config.HTTPPort))
	if err != nil {
		_ = socks.Close()
		_ = s.closeLocalDoH()
		_ = s.closeDNSListener()
		s.cancel()
		s.resolver = nil
		return Endpoints{}, fmt.Errorf("listen HTTP: %w", err)
	}
	s.listeners = []net.Listener{socks, httpListener}
	localDoHEndpoint := ""
	if localDoH != nil {
		localDoHEndpoint = localDoH.URL()
	}
	s.endpoints = Endpoints{
		SOCKS:    socks.Addr().String(),
		HTTP:     httpListener.Addr().String(),
		DNS:      dnsListener.Addr(),
		LocalDoH: localDoHEndpoint,
	}
	s.running = true
	s.wg.Add(2)
	go s.acceptLoop(socks, "socks5", "")
	go s.acceptLoop(httpListener, "http", "")
	return s.endpoints, nil
}

func (s *Server) startChannelListeners() (Endpoints, error) {
	listeners := make([]net.Listener, 0, len(s.config.Channels))
	endpoints := make(map[string]string, len(s.config.Channels))
	for _, channel := range s.config.Channels {
		listener, err := s.listenTCP(
			"tcp4",
			listenAddress(s.config.ListenHost, channel.Port),
		)
		if err != nil && channel.Port != 0 {
			listener, err = s.listenTCP("tcp4", listenAddress(s.config.ListenHost, 0))
		}
		if err != nil {
			for _, opened := range listeners {
				_ = opened.Close()
			}
			_ = s.closeLocalDoH()
			_ = s.closeDNSListener()
			s.cancel()
			s.resolver = nil
			return Endpoints{}, fmt.Errorf("listen channel %q: %w", channel.Name, err)
		}
		listeners = append(listeners, listener)
		endpoints[channel.Name] = listener.Addr().String()
	}
	s.listeners = listeners
	localDoHEndpoint := ""
	if s.localDoH != nil {
		localDoHEndpoint = s.localDoH.URL()
	}
	s.endpoints = Endpoints{Channels: endpoints, DNS: s.dnsListener.Addr(), LocalDoH: localDoHEndpoint}
	s.running = true
	for index, listener := range listeners {
		channel := s.config.Channels[index].Name
		s.wg.Add(1)
		go s.acceptLoop(listener, "socks5", channel)
	}
	return s.endpoints, nil
}

func (s *Server) Stop(ctx context.Context) error {
	s.mu.Lock()
	if !s.running {
		s.mu.Unlock()
		return nil
	}
	s.running = false
	if s.cancel != nil {
		s.cancel()
	}
	listeners := append([]net.Listener(nil), s.listeners...)
	s.listeners = nil
	dnsListener := s.dnsListener
	s.dnsListener = nil
	localDoH := s.localDoH
	s.localDoH = nil
	s.mu.Unlock()

	var closeErrors []error
	for _, listener := range listeners {
		if err := listener.Close(); err != nil && !errors.Is(err, net.ErrClosed) {
			closeErrors = append(closeErrors, err)
		}
	}
	if localDoH != nil {
		if err := localDoH.Close(); err != nil && !errors.Is(err, net.ErrClosed) {
			closeErrors = append(closeErrors, err)
		}
	}
	if dnsListener != nil {
		if err := dnsListener.Close(); err != nil && !errors.Is(err, net.ErrClosed) {
			closeErrors = append(closeErrors, err)
		}
	}
	s.registry.CloseAll()
	done := make(chan struct{})
	go func() {
		s.wg.Wait()
		close(done)
	}()
	select {
	case <-done:
	case <-ctx.Done():
		return fmt.Errorf("stop proxy: %w", ctx.Err())
	}
	return errors.Join(closeErrors...)
}

func (s *Server) Running() bool {
	s.mu.RLock()
	defer s.mu.RUnlock()
	return s.running
}

func (s *Server) Endpoints() Endpoints {
	s.mu.RLock()
	defer s.mu.RUnlock()
	return s.endpoints
}

// UpdateDomainQuarantines applies a live quarantine change without restarting.
func (s *Server) UpdateDomainQuarantines(update DomainQuarantineUpdate) {
	s.health.updateDomainQuarantines(update)
}

func (s *Server) Snapshot(includeConnections bool) TelemetrySnapshot {
	return s.SnapshotWithOptions(SnapshotOptions{IncludeConnections: includeConnections})
}

func (s *Server) SnapshotWithOptions(options SnapshotOptions) TelemetrySnapshot {
	result := s.registry.SnapshotWithOptions(options)
	domainExpiry := s.health.domainExpiryEnabled()
	result.DomainIsolationExpiry = &domainExpiry
	result.Scheduling = s.scheduler.performanceSnapshot()
	result.TCPProfile = s.tcpProfileName()
	result.UDPProfile = s.udpProfileName()
	result.SteamCDN = s.cdn.snapshot()
	health, quarantines := s.health.snapshot()
	for index := range result.Adapters {
		telemetry := result.Adapters[index]
		adapter := Adapter{Name: telemetry.Name, SourceIP: telemetry.SourceIP, IfIndex: telemetry.IfIndex, SourceIPv6: telemetry.SourceIPv6, IPv6IfIndex: telemetry.IPv6IfIndex}
		result.Adapters[index].IPv4Health = s.health.familySnapshot(adapter, "tcp4")
		result.Adapters[index].IPv6Health = s.health.familySnapshot(adapter, "tcp6")
		item := health[result.Adapters[index].Name]
		result.Adapters[index].HealthState = item.State
		result.Adapters[index].ConsecutiveFailures = item.ConsecutiveFailures
		result.Adapters[index].HealthSuccesses = item.Successes
		result.Adapters[index].HealthFailures = item.Failures
		result.Adapters[index].DomainQuarantines = item.DomainQuarantines
		result.Adapters[index].LastSuccessAt = timePointer(item.LastSuccessAt)
		result.Adapters[index].LastFailureAt = timePointer(item.LastFailureAt)
		result.Adapters[index].CooldownUntil = timePointer(item.CooldownUntil)
	}
	result.DomainQuarantines = make(
		[]DomainQuarantineTelemetry,
		0,
		len(quarantines),
	)
	for _, quarantine := range quarantines {
		result.DomainQuarantines = append(
			result.DomainQuarantines,
			DomainQuarantineTelemetry{
				Adapter:   quarantine.Adapter,
				Domain:    quarantine.Domain,
				Evidence:  quarantine.Evidence,
				ExpiresAt: quarantine.ExpiresAt,
			},
		)
	}
	s.mu.RLock()
	resolver := s.resolver
	s.mu.RUnlock()
	if resolver != nil {
		status := resolver.Status()
		result.DNS = &status
	}
	return result
}

func timePointer(value time.Time) *time.Time {
	if value.IsZero() {
		return nil
	}
	result := value
	return &result
}

func (s *Server) DNSStatus() (dns.Status, bool) {
	s.mu.RLock()
	resolver := s.resolver
	running := s.running
	s.mu.RUnlock()
	if resolver == nil || !running {
		return dns.Status{}, false
	}
	return resolver.Status(), true
}

func (s *Server) ClearDNSCache() (int, bool) {
	s.mu.RLock()
	resolver := s.resolver
	running := s.running
	s.mu.RUnlock()
	if resolver == nil || !running {
		return 0, false
	}
	return resolver.ClearCache(), true
}

// DNSCacheEntries returns a bounded snapshot of the running resolver cache.
func (s *Server) DNSCacheEntries(max int) (dns.CacheSnapshot, bool) {
	s.mu.RLock()
	resolver := s.resolver
	running := s.running
	s.mu.RUnlock()
	if resolver == nil || !running {
		return dns.CacheSnapshot{}, false
	}
	return resolver.CacheEntries(max), true
}

// DeleteDNSCacheEntry removes one running resolver cache entry by snapshot ID.
func (s *Server) DeleteDNSCacheEntry(id string) (bool, bool) {
	s.mu.RLock()
	resolver := s.resolver
	running := s.running
	s.mu.RUnlock()
	if resolver == nil || !running {
		return false, false
	}
	return resolver.DeleteCacheEntry(id), true
}

// DNSRecords returns the captured resolver history while the proxy is
// running. The history is owned by the current resolver generation.
func (s *Server) DNSRecords() ([]dns.Record, bool) {
	s.mu.RLock()
	resolver := s.resolver
	running := s.running
	s.mu.RUnlock()
	if resolver == nil || !running {
		return nil, false
	}
	return resolver.Records(), true
}

// DNSRecordsPage returns one filtered/paginated resolver history window.
func (s *Server) DNSRecordsPage(query dns.RecordQuery) (dns.RecordPage, bool) {
	s.mu.RLock()
	resolver := s.resolver
	running := s.running
	s.mu.RUnlock()
	if resolver == nil || !running {
		return dns.RecordPage{}, false
	}
	return resolver.RecordsPage(query), true
}

func (s *Server) ClearDNSRecords() (int, bool) {
	s.mu.RLock()
	resolver := s.resolver
	running := s.running
	s.mu.RUnlock()
	if resolver == nil || !running {
		return 0, false
	}
	return resolver.ClearRecords(), true
}

func (s *Server) ResolveDNS(
	ctx context.Context,
	domain string,
	adapterName string,
	recordType dns.RecordType,
	bootstrap ...bool,
) (dns.Result, error) {
	resolver, selected, err := s.dnsResolverAdapter(adapterName)
	if err != nil {
		return dns.Result{}, err
	}
	binding := adapterDNSBinding(*selected)
	legacy := len(bootstrap) > 0 && bootstrap[0]
	if recordType != "" {
		return resolver.Resolve(ctx, dns.Query{Domain: domain, RecordType: recordType, Binding: binding, LegacyDNS: legacy})
	}
	policy := resolver.DomainPolicy(domain)
	var candidates []dns.RecordType
	switch policy.AddressFamily {
	case dns.AddressFamilyIPv4:
		candidates = []dns.RecordType{dns.RecordA}
	case dns.AddressFamilyIPv6:
		candidates = []dns.RecordType{dns.RecordAAAA}
	case dns.AddressFamilyPreferIPv4:
		candidates = emptyTypeCandidates(selected, []dns.RecordType{dns.RecordA, dns.RecordAAAA})
	case dns.AddressFamilyPreferIPv6:
		candidates = emptyTypeCandidates(selected, []dns.RecordType{dns.RecordAAAA, dns.RecordA})
	default:
		// Preserve the existing bootstrap default: IPv6-only adapters probe
		// AAAA before A; other adapters resolve A.
		if selected.SourceIP == "" && selected.SourceIPv6 != "" {
			candidates = []dns.RecordType{dns.RecordAAAA, dns.RecordA}
		} else {
			candidates = []dns.RecordType{dns.RecordA}
		}
	}
	prefer := policy.AddressFamily == dns.AddressFamilyPreferIPv4 || policy.AddressFamily == dns.AddressFamilyPreferIPv6
	var lastErr error
	var emptyResult *dns.Result
	for _, candidate := range candidates {
		result, resolveErr := resolver.Resolve(ctx, dns.Query{Domain: domain, RecordType: candidate, Binding: binding, LegacyDNS: legacy})
		if resolveErr == nil {
			if !prefer || result.Address != "" || len(result.Addresses) > 0 {
				return result, nil
			}
			emptyCopy := result
			emptyResult = &emptyCopy
			continue
		}
		lastErr = resolveErr
		if ctx.Err() != nil {
			return dns.Result{}, resolveErr
		}
	}
	if emptyResult != nil {
		return *emptyResult, nil
	}
	if lastErr == nil {
		lastErr = fmt.Errorf("no DNS address family matches adapter %q", selected.Name)
	}
	return dns.Result{}, lastErr
}

// emptyTypeCandidates keeps only families the selected adapter can use while
// preserving the requested preference order.
func emptyTypeCandidates(selected *Adapter, order []dns.RecordType) []dns.RecordType {
	if selected == nil {
		return order
	}
	canV4 := selected.SourceIP != "" || (selected.SourceIPv6 != "" && len(selected.DNSServers) > 0)
	canV6 := selected.SourceIPv6 != ""
	result := make([]dns.RecordType, 0, len(order))
	for _, record := range order {
		if (record == dns.RecordA && !canV4) || (record == dns.RecordAAAA && !canV6) {
			continue
		}
		result = append(result, record)
	}
	if len(result) == 0 && len(order) > 0 {
		return order[:1]
	}
	return result
}

func (s *Server) StartDNSDoHRelay(adapterName string, endpoint dns.Endpoint) (string, error) {
	resolver, adapter, err := s.dnsResolverAdapter(adapterName)
	if err != nil {
		return "", err
	}
	return resolver.StartDoHRelay(adapterDNSBinding(*adapter), endpoint)
}

func (s *Server) dnsResolverAdapter(adapterName string) (*dns.Resolver, *Adapter, error) {
	s.mu.RLock()
	resolver := s.resolver
	running := s.running
	s.mu.RUnlock()
	if resolver == nil || !running {
		return nil, nil, fmt.Errorf("proxy engine is not running")
	}
	var selected *Adapter
	adapters := s.scheduler.snapshot().Adapters
	for index := range adapters {
		adapter := &adapters[index]
		if adapterName == "" || adapter.Name == adapterName {
			selected = adapter
			break
		}
	}
	// Explicit NIC channels keep their startup bindings when the aggregation
	// pool changes. Keep those bindings addressable by named DNS queries too.
	if selected == nil && adapterName != "" {
		for index := range s.config.Adapters {
			if s.config.Adapters[index].Name == adapterName {
				selected = &s.config.Adapters[index]
				break
			}
		}
	}
	if selected == nil {
		return nil, nil, fmt.Errorf("unknown adapter %q", adapterName)
	}
	return resolver, selected, nil
}

// closeDNSListener is called only while s.mu is held.
func (s *Server) closeDNSListener() error {
	listener := s.dnsListener
	s.dnsListener = nil
	if listener == nil {
		return nil
	}
	return listener.Close()
}

// ConfigureLocalDoH hot-applies a local DoH listener change while the proxy is
// running. A nil config disables the listener. Changing to the same bound
// endpoint reloads the certificate atomically; changing ports starts the new
// listener before closing the old one so a bind failure preserves the current
// endpoint.
func (s *Server) ConfigureLocalDoH(config *dns.DoHConfig) (string, error) {
	var desired *dns.DoHConfig
	if config != nil {
		normalized, err := dns.NormalizeDoHConfig(*config)
		if err != nil {
			return "", err
		}
		desired = &normalized
	}
	s.mu.Lock()
	if !s.running {
		s.mu.Unlock()
		return "", errors.New("proxy engine is not running")
	}
	if desired != nil {
		if err := validateLocalDoHPort(s.config, desired.Port); err != nil {
			s.mu.Unlock()
			return "", err
		}
	}
	current := s.localDoH
	if desired == nil {
		s.localDoH = nil
		s.config.LocalDoH = nil
		s.endpoints.LocalDoH = ""
		s.mu.Unlock()
		if current != nil {
			if err := current.Close(); err != nil && !errors.Is(err, net.ErrClosed) {
				return "", fmt.Errorf("close local DoH: %w", err)
			}
		}
		return "", nil
	}
	if current != nil && desired.Port != 0 {
		expected := net.JoinHostPort(desired.ListenHost, strconv.Itoa(desired.Port))
		if current.Addr() == expected {
			if err := current.ReloadCertificate(desired.CertFile, desired.KeyFile); err != nil {
				s.mu.Unlock()
				return "", fmt.Errorf("reload local DoH certificate: %w", err)
			}
			s.config.LocalDoH = desired
			endpoint := current.URL()
			s.endpoints.LocalDoH = endpoint
			s.mu.Unlock()
			return endpoint, nil
		}
	}
	next, err := dns.StartDoH(s.ctx, *desired, s.resolveWireDNS)
	if err != nil {
		s.mu.Unlock()
		return "", fmt.Errorf("start local DoH: %w", err)
	}
	s.localDoH = next
	s.config.LocalDoH = desired
	endpoint := next.URL()
	s.endpoints.LocalDoH = endpoint
	s.mu.Unlock()
	if current != nil {
		if err := current.Close(); err != nil && !errors.Is(err, net.ErrClosed) {
			return endpoint, fmt.Errorf("close previous local DoH: %w", err)
		}
	}
	return endpoint, nil
}

func validateLocalDoHPort(config Config, port int) error {
	if port == 0 {
		return nil
	}
	for _, existing := range []int{config.SOCKSPort, config.HTTPPort} {
		if existing != 0 && existing == port {
			return fmt.Errorf("local DoH port must differ from SOCKS and HTTP ports")
		}
	}
	for _, channel := range config.Channels {
		if channel.Port != 0 && channel.Port == port {
			return fmt.Errorf("local DoH port must differ from channel port %d", channel.Port)
		}
	}
	return nil
}

// closeLocalDoH is called only while s.mu is held.
func (s *Server) closeLocalDoH() error {
	server := s.localDoH
	s.localDoH = nil
	if server == nil {
		return nil
	}
	return server.Close()
}

// SetDNSEgressAdapter updates which physical adapter answers system DNS
// queries routed through the engine loopback listener. TUN startup calls this
// again after egress probe fallback so the listener binds the verified adapter.
func (s *Server) SetDNSEgressAdapter(name string) error {
	name = strings.TrimSpace(name)
	if name != "" {
		known := false
		for _, adapter := range s.config.Adapters {
			if adapter.Name == name {
				known = true
				break
			}
		}
		if !known {
			return fmt.Errorf("unknown DNS egress adapter %q", name)
		}
	}
	s.mu.Lock()
	s.dnsEgressAdapter = name
	s.mu.Unlock()
	return nil
}

// ConfigureDNS validates and hot-swaps resolver policy, upstreams, domain
// rules, rewrites and the DNS egress binding without restarting listeners.
func (s *Server) ConfigureDNS(config dns.Config, egressAdapter string) error {
	normalized, err := dns.NormalizeConfig(config)
	if err != nil {
		return err
	}
	egress := strings.TrimSpace(egressAdapter)
	s.mu.Lock()
	defer s.mu.Unlock()
	if !s.running || s.resolver == nil {
		return fmt.Errorf("proxy engine is not running")
	}
	if egress != "" {
		known := false
		for _, adapter := range s.config.Adapters {
			if adapter.Name == egress {
				known = true
				break
			}
		}
		if !known {
			return fmt.Errorf("unknown DNS egress adapter %q", egress)
		}
	}
	if err := s.resolver.Configure(normalized); err != nil {
		return err
	}
	s.config.DNS = normalized
	s.dnsEgressAdapter = egress
	return nil
}

func (s *Server) dnsListenerBinding(egressAdapter string) (dns.Binding, error) {
	adapters := s.scheduler.snapshot().Adapters
	selectAdapter := func(name string) *Adapter {
		for index := range adapters {
			if adapters[index].Name == name {
				adapter := adapters[index]
				return &adapter
			}
		}
		for index := range s.config.Adapters {
			if s.config.Adapters[index].Name == name {
				adapter := s.config.Adapters[index]
				return &adapter
			}
		}
		return nil
	}
	if egressAdapter != "" {
		if adapter := selectAdapter(egressAdapter); adapter != nil {
			return adapterDNSBinding(*adapter), nil
		}
		return dns.Binding{}, fmt.Errorf("unknown DNS egress adapter %q", egressAdapter)
	}
	if len(adapters) > 0 {
		return adapterDNSBinding(adapters[0]), nil
	}
	if len(s.config.Adapters) > 0 {
		return adapterDNSBinding(s.config.Adapters[0]), nil
	}
	return dns.Binding{}, fmt.Errorf("no adapter is available for DNS resolution")
}

func (s *Server) resolveWireDNS(ctx context.Context, domain string, recordType dns.RecordType) (dns.Result, error) {
	s.mu.RLock()
	resolver := s.resolver
	running := s.running
	egressAdapter := s.dnsEgressAdapter
	s.mu.RUnlock()
	if resolver == nil || !running {
		return dns.Result{}, fmt.Errorf("proxy engine is not running")
	}
	binding, err := s.dnsListenerBinding(egressAdapter)
	if err != nil {
		return dns.Result{}, err
	}
	return resolver.Resolve(ctx, dns.Query{
		Domain:     domain,
		RecordType: recordType,
		Binding:    binding,
	})
}

func (s *Server) SetDNSFallbackHandler(handler func(dns.FallbackEvent)) {
	s.mu.Lock()
	s.dnsFallbackHandler = handler
	resolver := s.resolver
	s.mu.Unlock()
	if resolver != nil {
		resolver.SetFallbackHandler(handler)
	}
}

func (s *Server) dialDNS(
	ctx context.Context,
	network string,
	address string,
	binding dns.Binding,
) (net.Conn, error) {
	adapter := Adapter{
		Name:        binding.Name,
		SourceIP:    binding.SourceIP,
		IfIndex:     binding.IfIndex,
		SourceIPv6:  binding.SourceIPv6,
		IPv6IfIndex: binding.IPv6IfIndex,
	}
	s.mu.RLock()
	queryTimeout := s.config.DNS.QueryTimeout
	s.mu.RUnlock()
	dialer, err := boundNetworkDialer(adapter, queryTimeout, network)
	if err != nil {
		return nil, err
	}
	return dialer.DialContext(ctx, network, address)
}

func (s *Server) acceptLoop(listener net.Listener, protocol string, channel string) {
	defer s.wg.Done()
	// Windows listeners surface aborted client connections (connect followed
	// by an immediate RST) as Accept errors. Proxy workloads produce them in
	// bursts, so back off instead of spinning on a ready-to-fail socket.
	var acceptBackoff time.Duration
	for {
		client, err := listener.Accept()
		if err != nil {
			if errors.Is(err, net.ErrClosed) {
				return
			}
			select {
			case <-s.ctx.Done():
				return
			default:
			}
			if acceptBackoff == 0 {
				acceptBackoff = time.Millisecond
			} else if acceptBackoff < 100*time.Millisecond {
				acceptBackoff *= 2
			}
			timer := time.NewTimer(acceptBackoff)
			select {
			case <-s.ctx.Done():
				timer.Stop()
				return
			case <-timer.C:
			}
			continue
		}
		acceptBackoff = 0
		_ = client.SetDeadline(time.Time{})
		if s.shouldTuneTCP(channel) {
			tuneTCPConnection(client)
		}
		s.mu.RLock()
		if !s.running {
			s.mu.RUnlock()
			_ = client.Close()
			return
		}
		session := s.registry.Begin(protocol, channel, client)
		s.wg.Add(1)
		s.mu.RUnlock()
		go s.handleClient(protocol, client, session)
	}
}

func (s *Server) handleClient(protocol string, client net.Conn, session *connection) {
	defer s.wg.Done()
	defer client.Close()
	defer func() {
		if session.cdnTrial {
			s.cdn.releaseTrial(session.cdnKey, session.cdnGeneration)
		}
	}()
	defer s.registry.Finish(session)

	reader := bufio.NewReaderSize(client, 64*1024)
	var adapter *Adapter
	if protocol == "socks5" {
		adapter = s.handleSOCKS(reader, client, session)
	} else {
		adapter = s.handleHTTP(reader, client, session)
	}
	_ = adapter
}

func (s *Server) connect(session *connection, target string) (net.Conn, Adapter, error) {
	budget := s.config.ConnectTimeout
	if session.channel != ChannelDirect {
		host, _, _ := net.SplitHostPort(target)
		literal := net.ParseIP(host)
		for _, adapter := range s.config.Adapters {
			budget = max(budget, adapterConnectionBudget(s.config, adapter, literal))
		}
	}
	ctx, cancel := context.WithTimeout(s.ctx, budget)
	defer cancel()
	if session.channel == ChannelDirect {
		upstream, err := s.dialDirectTCP(ctx, target)
		if err != nil {
			return nil, Adapter{}, err
		}
		s.registry.AttachDirect(session, upstream, target)
		return upstream, Adapter{}, nil
	}
	channelScheduler := s.scheduler
	literalIPOnly := false
	if session.channel != "" {
		channelScheduler = s.schedulers[session.channel]
		literalIPOnly = true
	}
	if channelScheduler == nil {
		return nil, Adapter{}, fmt.Errorf("unknown channel %q", session.channel)
	}
	upstream, adapter, err := s.dialUpstream(
		ctx,
		target,
		channelScheduler,
		literalIPOnly,
		s.shouldTuneTCP(session.channel),
	)
	if err != nil {
		return nil, Adapter{}, err
	}
	s.registry.Attach(session, upstream, target, adapter)
	return upstream, adapter, nil
}

func (s *Server) dialDirectTCP(ctx context.Context, target string) (net.Conn, error) {
	host, _, err := net.SplitHostPort(target)
	if err != nil {
		return nil, fmt.Errorf("direct target: %w", err)
	}
	dialer := &net.Dialer{Timeout: s.config.ConnectTimeout}
	if ip := net.ParseIP(host); ip != nil && ip.To4() == nil {
		dialer.LocalAddr = &net.TCPAddr{IP: net.IPv6unspecified}
	}
	if s.tcpTuningMode == tcpTuningForce {
		enableTCPDialerTuning(dialer)
	}
	connection, err := s.dialTCP(ctx, dialer, target)
	if err != nil {
		return nil, fmt.Errorf("direct connect: %w", err)
	}
	if s.tcpTuningMode == tcpTuningForce {
		tuneTCPConnection(connection)
	}
	return connection, nil
}

func (s *Server) relay(clientReader io.Reader, client net.Conn, upstream net.Conn, session *connection) {
	s.relayTransfers(client, upstream, session,
		func(writer io.Writer, buffer []byte) error {
			_, err := io.CopyBuffer(writer, readerOnly{Reader: clientReader}, buffer)
			return err
		},
		func(writer io.Writer, buffer []byte) error {
			_, err := io.CopyBuffer(writer, readerOnly{Reader: upstream}, buffer)
			return err
		})
}

// HTTP framing and byte tunnels share the same accounting and CDN observation
// boundary. Transfers may finish at a message boundary rather than TCP EOF.
func (s *Server) relayTransfers(client net.Conn, upstream net.Conn, session *connection,
	upload, download func(io.Writer, []byte) error,
) {
	if session.cdnObserver == nil {
		session.cdnObserver = s.newSteamObserver(session)
	}
	defer session.cdnObserver.close()
	if session.cdnKey.domain != "" {
		s.cdn.trafficChange(session.cdnKey, session.cdnGeneration, 1, 0, false, session.cdnTrial)
		defer s.cdn.trafficChange(session.cdnKey, session.cdnGeneration, -1, 0, false, session.cdnTrial)
	}
	var relay sync.WaitGroup
	relay.Add(2)
	go func() {
		defer relay.Done()
		pooled, buffer := acquireTCPRelayBuffer()
		defer releaseTCPRelayBuffer(pooled)
		var writer io.Writer = upstream
		if session.cdnObserver != nil {
			writer = steamObserverWriter{Writer: upstream, observer: session.cdnObserver, up: true}
		}
		_ = upload(accountingWriter{
			Writer: writer,
			add:    func(amount uint64) { s.registry.AddUp(session, amount) },
		}, buffer)
		closeWrite(upstream)
	}()
	go func() {
		defer relay.Done()
		pooled, buffer := acquireTCPRelayBuffer()
		defer releaseTCPRelayBuffer(pooled)
		sampleAt := time.Now()
		sampleIdle := session.cdnObserver.idleTime(sampleAt)
		var sampleBytes uint64
		effectiveRecorded := false
		var transferBytes uint64
		var blocked time.Duration
		var clientWriteFailed bool
		observe := func() {
			now := time.Now()
			idle := session.cdnObserver.idleTime(now)
			if session.cdnKey.domain != "" {
				elapsed := steamActiveElapsed(sampleAt, now, sampleIdle, idle)
				if elapsed > 0 && blocked < elapsed/2 {
					s.cdn.observe(session.cdnKey, session.cdnGeneration, sampleBytes, elapsed)
				} else if elapsed > 0 {
					s.cdn.note(session.cdnGeneration, session.cdnKey.domain, session.cdnKey.adapter, session.cdnKey.ip, "client_backpressure")
				}
				blocked = 0
			}
			sampleAt, sampleIdle, sampleBytes = now, idle, 0
		}
		defer observe()
		var writer io.Writer = client
		if session.cdnKey.domain != "" {
			writer = steamTimedWriter{Writer: steamObserverWriter{Writer: client, observer: session.cdnObserver}, blocked: &blocked, failed: &clientWriteFailed}
		}
		if tracked, ok := upstream.(*leasedConn); ok {
			writer = performanceWriter{writer: writer, lease: tracked.lease}
		}
		copyErr := download(accountingWriter{
			Writer: writer,
			add: func(amount uint64) {
				s.registry.AddDown(session, amount)
				if session.cdnKey.domain != "" {
					s.cdn.trafficChange(session.cdnKey, session.cdnGeneration, 0, amount, false, session.cdnTrial)
					sampleBytes += amount
					transferBytes += amount
					if session.cdnTrial && !effectiveRecorded && transferBytes >= 64*1024 {
						s.cdn.mu.Lock()
						if s.cdn.generation == session.cdnGeneration {
							s.cdn.effective++
						}
						s.cdn.mu.Unlock()
						effectiveRecorded = true
					}
					// Close a sample after one second of transfer; a mostly idle
					// keep-alive connection still reports within five seconds.
					if now := time.Now(); now.Sub(sampleAt) >= time.Second &&
						(now.Sub(sampleAt) >= 5*time.Second || steamActiveElapsed(sampleAt, now, sampleIdle, session.cdnObserver.idleTime(now)) >= time.Second) {
						observe()
					}
				}
			},
		}, buffer)
		if session.cdnKey.domain != "" {
			failed := steamUpstreamFailed(copyErr, clientWriteFailed, session.cdnResponseFailed) && session.cdnTrial
			s.cdn.accountTransfer(session.cdnKey, session.cdnGeneration, 0, 0, session.cdnTrial, failed)
			if clientWriteFailed {
				s.cdn.note(session.cdnGeneration, session.cdnKey.domain, session.cdnKey.adapter, session.cdnKey.ip, "client_write_closed")
			}
			// A client cancellation is neither a successful transfer nor proof of
			// CDN failure. Explicit invalid upstream responses still count.
			if !clientWriteFailed || failed {
				s.cdn.finishTransfer(session.cdnKey, session.cdnGeneration, transferBytes, failed)
			}
		}
		closeWrite(client)
	}()
	relay.Wait()
	_ = upstream.Close()
}

type accountingWriter struct {
	io.Writer
	add func(uint64)
}

func (w accountingWriter) Write(payload []byte) (int, error) {
	written, err := w.Writer.Write(payload)
	if written > 0 {
		w.add(uint64(written))
	}
	return written, err
}

func closeWrite(connection net.Conn) {
	if tcp, ok := connection.(interface{ CloseWrite() error }); ok {
		_ = tcp.CloseWrite()
	}
}

func listenAddress(host string, port int) string {
	return net.JoinHostPort(host, strconv.Itoa(port))
}

type steamTimedWriter struct {
	io.Writer
	blocked *time.Duration
	failed  *bool
}

func steamUpstreamFailed(copyErr error, clientWriteFailed, responseFailed bool) bool {
	return responseFailed || copyErr != nil && !clientWriteFailed
}

func (w steamTimedWriter) Write(p []byte) (int, error) {
	start := time.Now()
	n, e := w.Writer.Write(p)
	if w.failed != nil && (e != nil || n != len(p)) {
		*w.failed = true
	}
	elapsed := time.Since(start)
	if elapsed > 20*time.Millisecond {
		*w.blocked += elapsed
	}
	return n, e
}
