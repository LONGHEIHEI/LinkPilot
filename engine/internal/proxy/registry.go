package proxy

import (
	"context"
	"net"
	"sync"
	"sync/atomic"
	"time"

	"github.com/LONGHEIHEI/LinkPilot/engine/internal/dns"
)

type AdapterTelemetry struct {
	Name                string               `json:"name"`
	SourceIP            string               `json:"source_ip"`
	IfIndex             int                  `json:"if_index"`
	SourceIPv6          string               `json:"source_ipv6,omitempty"`
	IPv6IfIndex         int                  `json:"ipv6_if_index,omitempty"`
	Connections         uint64               `json:"connections"`
	BytesUp             uint64               `json:"bytes_up"`
	BytesDown           uint64               `json:"bytes_down"`
	HealthState         string               `json:"health_state"`
	ConsecutiveFailures int                  `json:"consecutive_failures"`
	HealthSuccesses     uint64               `json:"health_successes"`
	HealthFailures      uint64               `json:"health_failures"`
	LastSuccessAt       *time.Time           `json:"last_success_at,omitempty"`
	LastFailureAt       *time.Time           `json:"last_failure_at,omitempty"`
	CooldownUntil       *time.Time           `json:"cooldown_until,omitempty"`
	DomainQuarantines   int                  `json:"domain_quarantines"`
	IPv4Health          FamilyHealthSnapshot `json:"ipv4_health"`
	IPv6Health          FamilyHealthSnapshot `json:"ipv6_health"`
}

type DomainQuarantineTelemetry struct {
	Adapter   string    `json:"adapter"`
	Domain    string    `json:"domain"`
	Evidence  int       `json:"evidence"`
	ExpiresAt time.Time `json:"expires_at"`
}

type ConnectionSnapshot struct {
	ID        uint64    `json:"id"`
	Protocol  string    `json:"protocol"`
	Channel   string    `json:"channel,omitempty"`
	Client    string    `json:"client"`
	Listener  string    `json:"listener,omitempty"`
	Target    string    `json:"target,omitempty"`
	Remote    string    `json:"remote,omitempty"`
	Adapter   string    `json:"adapter,omitempty"`
	PID       uint32    `json:"pid,omitempty"`
	Process   string    `json:"process,omitempty"`
	StartedAt time.Time `json:"started_at"`
	BytesUp   uint64    `json:"bytes_up"`
	BytesDown uint64    `json:"bytes_down"`
}

// ClosedConnectionSnapshot describes a completed proxy connection retained in
// the bounded closed-history ring for session statistics.
type ClosedConnectionSnapshot struct {
	ID         uint64    `json:"id"`
	Protocol   string    `json:"protocol"`
	Channel    string    `json:"channel,omitempty"`
	Client     string    `json:"client"`
	Listener   string    `json:"listener,omitempty"`
	Target     string    `json:"target,omitempty"`
	Remote     string    `json:"remote,omitempty"`
	Adapter    string    `json:"adapter,omitempty"`
	PID        uint32    `json:"pid,omitempty"`
	Process    string    `json:"process,omitempty"`
	StartedAt  time.Time `json:"started_at"`
	EndedAt    time.Time `json:"ended_at"`
	DurationMS int64     `json:"duration_ms"`
	BytesUp    uint64    `json:"bytes_up"`
	BytesDown  uint64    `json:"bytes_down"`
}

// RatePoint is one sampled aggregate throughput value for the bounded recent
// rate history exposed to the desktop UI.
type RatePoint struct {
	At          time.Time `json:"at"`
	DownloadBPS float64   `json:"download_bps"`
	UploadBPS   float64   `json:"upload_bps"`
}

// TelemetrySnapshot is the engine telemetry payload. History slices are only
// populated when the request asks for them so high-frequency status polling
// stays small.
type TelemetrySnapshot struct {
	Scheduling        SchedulingTelemetry         `json:"scheduling"`
	SteamCDN          SteamCDNStatus              `json:"steam_cdn"`
	StartedAt         time.Time                   `json:"started_at"`
	SampledAt         time.Time                   `json:"sampled_at"`
	TCPProfile        string                      `json:"tcp_profile,omitempty"`
	UDPProfile        string                      `json:"udp_profile,omitempty"`
	Adapters          []AdapterTelemetry          `json:"adapters"`
	Connections       []ConnectionSnapshot        `json:"active_connections,omitempty"`
	ClosedConnections []ClosedConnectionSnapshot  `json:"closed_connections,omitempty"`
	RateHistory       []RatePoint                 `json:"rate_history,omitempty"`
	DomainQuarantines []DomainQuarantineTelemetry `json:"domain_quarantines,omitempty"`
	// DomainIsolationExpiry is the policy this run currently applies, so the
	// desktop can detect a settings change the engine has not received yet.
	DomainIsolationExpiry *bool       `json:"domain_isolation_expiry,omitempty"`
	DNS                   *dns.Status `json:"dns,omitempty"`
	Total                 struct {
		Connections uint64 `json:"connections"`
		BytesUp     uint64 `json:"bytes_up"`
		BytesDown   uint64 `json:"bytes_down"`
	} `json:"total"`
}

type adapterCounters struct {
	adapter   Adapter
	active    atomic.Uint64
	bytesUp   atomic.Uint64
	bytesDown atomic.Uint64
}

type connection struct {
	cdnResponseFailed bool
	cdnTrial          bool
	cdnObserver       *steamHTTPObserver
	cdnKey            cdnKey
	cdnGeneration     uint64
	id                uint64
	protocol          string
	channel           string
	client            string
	listener          string
	pid               uint32
	process           string
	startedAt         time.Time
	clientConn        net.Conn

	mu        sync.RWMutex
	upstream  net.Conn
	target    string
	remote    string
	adapter   string
	counters  atomic.Pointer[adapterCounters]
	direct    atomic.Bool
	finished  atomic.Bool
	bytesUp   atomic.Uint64
	bytesDown atomic.Uint64
}

const (
	// rateHistoryLimit keeps roughly two minutes of one-second rate samples.
	rateHistoryLimit = 120
	// closedHistoryLimit bounds memory and payload for completed-connection stats.
	closedHistoryLimit = 500
)

// SnapshotOptions selects optional telemetry sections. High-frequency status
// readers leave history off to keep responses small.
type SnapshotOptions struct {
	IncludeConnections       bool
	IncludeClosedConnections bool
	IncludeRateHistory       bool
}

type registry struct {
	mu              sync.RWMutex
	nextID          atomic.Uint64
	startedAt       time.Time
	connections     map[uint64]*connection
	adapters        map[string]*adapterCounters
	order           []string
	directActive    atomic.Uint64
	directBytesUp   atomic.Uint64
	directBytesDown atomic.Uint64

	historyMu     sync.Mutex
	lastRateAt    time.Time
	lastRateDown  uint64
	lastRateUp    uint64
	rateHistory   []RatePoint
	closedHistory []ClosedConnectionSnapshot

	lookupProcess func(protocol, clientAddress, listenerAddress string) clientProcessIdentity
}

func newRegistry(adapters []Adapter) *registry {
	result := &registry{
		startedAt:   time.Now().UTC(),
		connections: make(map[uint64]*connection),
		adapters:    make(map[string]*adapterCounters, len(adapters)),
		order:       make([]string, 0, len(adapters)),
	}
	for _, adapter := range adapters {
		result.adapters[adapter.Name] = &adapterCounters{adapter: adapter}
		result.order = append(result.order, adapter.Name)
	}
	resolver := newClientProcessResolver(defaultProcessTableSource())
	result.lookupProcess = resolver.lookup
	return result
}

func (r *registry) Begin(protocol string, channel string, client net.Conn) *connection {
	clientAddress := ""
	listenerAddress := ""
	if address := client.RemoteAddr(); address != nil {
		clientAddress = address.String()
	}
	if address := client.LocalAddr(); address != nil {
		listenerAddress = address.String()
	}
	return r.beginAddress(protocol, channel, clientAddress, listenerAddress, client)
}

func (r *registry) BeginAddress(
	protocol string,
	channel string,
	clientAddress string,
	client net.Conn,
) *connection {
	return r.beginAddress(protocol, channel, clientAddress, "", client)
}

func (r *registry) beginAddress(
	protocol string,
	channel string,
	clientAddress string,
	listenerAddress string,
	client net.Conn,
) *connection {
	session := &connection{
		id:         r.nextID.Add(1),
		protocol:   protocol,
		channel:    channel,
		client:     clientAddress,
		listener:   listenerAddress,
		startedAt:  time.Now().UTC(),
		clientConn: client,
	}
	if r.lookupProcess != nil && clientAddress != "" {
		identity := r.lookupProcess(protocol, clientAddress, listenerAddress)
		session.pid = identity.PID
		session.process = identity.Name
	}
	r.mu.Lock()
	r.connections[session.id] = session
	r.mu.Unlock()
	return session
}

func (r *registry) Attach(session *connection, upstream net.Conn, target string, adapter Adapter) {
	r.mu.Lock()
	counters := r.adapters[adapter.Name]
	if counters == nil {
		counters = &adapterCounters{adapter: adapter}
		r.adapters[adapter.Name] = counters
		r.order = append(r.order, adapter.Name)
	}
	r.mu.Unlock()
	session.mu.Lock()
	session.upstream = upstream
	session.target = target
	if address := upstream.RemoteAddr(); address != nil {
		session.remote = address.String()
	}
	session.adapter = adapter.Name
	session.mu.Unlock()
	if counters != nil {
		session.counters.Store(counters)
		counters.active.Add(1)
	}
}

func (r *registry) AttachDirect(session *connection, upstream net.Conn, target string) {
	session.mu.Lock()
	session.upstream = upstream
	session.target = target
	if address := upstream.RemoteAddr(); address != nil {
		session.remote = address.String()
	}
	session.adapter = ""
	session.mu.Unlock()
	session.direct.Store(true)
	r.directActive.Add(1)
}

func (r *registry) AddUp(session *connection, amount uint64) {
	if amount == 0 {
		return
	}
	session.bytesUp.Add(amount)
	counters := session.counters.Load()
	if counters != nil {
		counters.bytesUp.Add(amount)
	} else if session.direct.Load() {
		r.directBytesUp.Add(amount)
	}
}

func (r *registry) AddDown(session *connection, amount uint64) {
	if amount == 0 {
		return
	}
	session.bytesDown.Add(amount)
	counters := session.counters.Load()
	if counters != nil {
		counters.bytesDown.Add(amount)
	} else if session.direct.Load() {
		r.directBytesDown.Add(amount)
	}
}

func (r *registry) Finish(session *connection) {
	// 防止重复 Finish 导致活跃连接计数下溢为巨大值。
	if !session.finished.CompareAndSwap(false, true) {
		return
	}
	r.mu.Lock()
	delete(r.connections, session.id)
	r.mu.Unlock()

	if counters := session.counters.Load(); counters != nil {
		counters.active.Add(^uint64(0))
	} else if session.direct.Load() {
		r.directActive.Add(^uint64(0))
	}
	endedAt := time.Now().UTC()
	session.mu.RLock()
	closed := ClosedConnectionSnapshot{
		ID:         session.id,
		Protocol:   session.protocol,
		Channel:    session.channel,
		Client:     session.client,
		Listener:   session.listener,
		Target:     session.target,
		Remote:     session.remote,
		Adapter:    session.adapter,
		PID:        session.pid,
		Process:    session.process,
		StartedAt:  session.startedAt,
		EndedAt:    endedAt,
		DurationMS: endedAt.Sub(session.startedAt).Milliseconds(),
		BytesUp:    session.bytesUp.Load(),
		BytesDown:  session.bytesDown.Load(),
	}
	session.mu.RUnlock()
	if closed.DurationMS < 0 {
		closed.DurationMS = 0
	}
	r.historyMu.Lock()
	r.closedHistory = append(r.closedHistory, closed)
	if overflow := len(r.closedHistory) - closedHistoryLimit; overflow > 0 {
		r.closedHistory = append([]ClosedConnectionSnapshot(nil), r.closedHistory[overflow:]...)
	}
	r.historyMu.Unlock()
}

func (r *registry) totalBytes() (down uint64, up uint64) {
	r.mu.RLock()
	for _, counters := range r.adapters {
		down += counters.bytesDown.Load()
		up += counters.bytesUp.Load()
	}
	r.mu.RUnlock()
	down += r.directBytesDown.Load()
	up += r.directBytesUp.Load()
	return down, up
}

func (r *registry) resetRateBaseline(now time.Time) {
	down, up := r.totalBytes()
	r.historyMu.Lock()
	r.lastRateAt = now
	r.lastRateDown = down
	r.lastRateUp = up
	r.historyMu.Unlock()
}

// recordRateSample converts the cumulative byte counters into one bounded rate
// point. It is called once per second by the proxy server's context-bound
// sampler goroutine.
func (r *registry) recordRateSample(now time.Time) {
	down, up := r.totalBytes()
	r.historyMu.Lock()
	defer r.historyMu.Unlock()
	if r.lastRateAt.IsZero() || !now.After(r.lastRateAt) {
		r.lastRateAt = now
		r.lastRateDown = down
		r.lastRateUp = up
		return
	}
	elapsed := now.Sub(r.lastRateAt).Seconds()
	point := RatePoint{At: now}
	if down >= r.lastRateDown {
		point.DownloadBPS = float64(down-r.lastRateDown) / elapsed
	}
	if up >= r.lastRateUp {
		point.UploadBPS = float64(up-r.lastRateUp) / elapsed
	}
	r.rateHistory = append(r.rateHistory, point)
	if overflow := len(r.rateHistory) - rateHistoryLimit; overflow > 0 {
		r.rateHistory = append([]RatePoint(nil), r.rateHistory[overflow:]...)
	}
	r.lastRateAt = now
	r.lastRateDown = down
	r.lastRateUp = up
}

// runRateSampler is bound to the proxy server context and stops with it.
func (r *registry) runRateSampler(ctx context.Context) {
	ticker := time.NewTicker(time.Second)
	defer ticker.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case now := <-ticker.C:
			r.recordRateSample(now.UTC())
		}
	}
}

func (r *registry) CloseAll() {
	r.mu.RLock()
	sessions := make([]*connection, 0, len(r.connections))
	for _, session := range r.connections {
		sessions = append(sessions, session)
	}
	r.mu.RUnlock()
	for _, session := range sessions {
		_ = session.clientConn.Close()
		session.mu.RLock()
		upstream := session.upstream
		session.mu.RUnlock()
		if upstream != nil {
			_ = upstream.Close()
		}
	}
}

func (r *registry) Snapshot(includeConnections bool) TelemetrySnapshot {
	return r.SnapshotWithOptions(SnapshotOptions{IncludeConnections: includeConnections})
}

func (r *registry) SnapshotWithOptions(options SnapshotOptions) TelemetrySnapshot {
	r.mu.RLock()
	result := TelemetrySnapshot{
		StartedAt: r.startedAt,
		SampledAt: time.Now().UTC(),
		Adapters:  make([]AdapterTelemetry, 0, len(r.order)),
	}
	for _, name := range r.order {
		counters := r.adapters[name]
		item := AdapterTelemetry{
			Name:        counters.adapter.Name,
			SourceIP:    counters.adapter.SourceIP,
			IfIndex:     counters.adapter.IfIndex,
			SourceIPv6:  counters.adapter.SourceIPv6,
			IPv6IfIndex: counters.adapter.IPv6IfIndex,
			Connections: counters.active.Load(),
			BytesUp:     counters.bytesUp.Load(),
			BytesDown:   counters.bytesDown.Load(),
		}
		result.Adapters = append(result.Adapters, item)
		result.Total.Connections += item.Connections
		result.Total.BytesUp += item.BytesUp
		result.Total.BytesDown += item.BytesDown
	}
	r.mu.RUnlock()
	result.Total.Connections += r.directActive.Load()
	result.Total.BytesUp += r.directBytesUp.Load()
	result.Total.BytesDown += r.directBytesDown.Load()
	if options.IncludeRateHistory || options.IncludeClosedConnections {
		r.historyMu.Lock()
		if options.IncludeRateHistory && len(r.rateHistory) > 0 {
			result.RateHistory = append([]RatePoint(nil), r.rateHistory...)
		}
		if options.IncludeClosedConnections && len(r.closedHistory) > 0 {
			result.ClosedConnections = append([]ClosedConnectionSnapshot(nil), r.closedHistory...)
		}
		r.historyMu.Unlock()
	}
	if !options.IncludeConnections {
		return result
	}

	r.mu.RLock()
	sessions := make([]*connection, 0, len(r.connections))
	for _, session := range r.connections {
		sessions = append(sessions, session)
	}
	r.mu.RUnlock()
	result.Connections = make([]ConnectionSnapshot, 0, len(sessions))
	for _, session := range sessions {
		session.mu.RLock()
		item := ConnectionSnapshot{
			ID:        session.id,
			Protocol:  session.protocol,
			Channel:   session.channel,
			Client:    session.client,
			Listener:  session.listener,
			Target:    session.target,
			Remote:    session.remote,
			Adapter:   session.adapter,
			PID:       session.pid,
			Process:   session.process,
			StartedAt: session.startedAt,
			BytesUp:   session.bytesUp.Load(),
			BytesDown: session.bytesDown.Load(),
		}
		session.mu.RUnlock()
		result.Connections = append(result.Connections, item)
	}
	return result
}
