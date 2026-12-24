package proxy

import (
	"net"
	"strconv"
	"strings"
	"sync"
	"time"
)

const (
	// processTableCacheTTL avoids re-querying the full Windows owner tables for
	// bursts of short-lived connections while still refreshing on a lookup miss.
	processTableCacheTTL  = 250 * time.Millisecond
	processNameCacheLimit = 1024
)

type clientProcessIdentity struct {
	PID  uint32
	Name string
}

type tcpOwnerEndpoint struct {
	LocalPort  uint16
	RemotePort uint16
	PID        uint32
}

type udpOwnerEndpoint struct {
	LocalPort uint16
	PID       uint32
}

// processTableSource supplies owner-table snapshots and process image names
// for the current platform. Tests inject deterministic sources.
type processTableSource struct {
	tcp4      func() []tcpOwnerEndpoint
	tcp6      func() []tcpOwnerEndpoint
	udp4      func() []udpOwnerEndpoint
	udp6      func() []udpOwnerEndpoint
	imageName func(pid uint32) string
}

type ownerTables struct {
	tcp4 []tcpOwnerEndpoint
	tcp6 []tcpOwnerEndpoint
	udp4 []udpOwnerEndpoint
	udp6 []udpOwnerEndpoint
}

type clientProcessResolver struct {
	mu     sync.Mutex
	source processTableSource
	names  map[uint32]string

	tables      ownerTables
	tablesAt    time.Time
	tablesValid bool
}

func newClientProcessResolver(source processTableSource) *clientProcessResolver {
	return &clientProcessResolver{
		source: source,
		names:  make(map[uint32]string),
	}
}

func (r *clientProcessResolver) lookup(protocol, clientAddress, listenerAddress string) clientProcessIdentity {
	clientPort, ok := endpointPort(clientAddress)
	if !ok {
		return clientProcessIdentity{}
	}
	preferIPv6 := endpointIsIPv6(clientAddress)
	udp := strings.Contains(strings.ToLower(protocol), "udp")
	listenerPort := uint16(0)
	if !udp {
		listenerPort, _ = endpointPort(listenerAddress)
	}

	tables, cached := r.tablesSnapshot()
	if !cached {
		tables = r.refreshTables()
	}
	pid, found := findOwnerPID(tables, preferIPv6, udp, clientPort, listenerPort)
	if !found && cached {
		tables = r.refreshTables()
		pid, found = findOwnerPID(tables, preferIPv6, udp, clientPort, listenerPort)
	}
	if !found || pid == 0 {
		return clientProcessIdentity{}
	}
	return clientProcessIdentity{PID: pid, Name: r.processName(pid)}
}

func (r *clientProcessResolver) tablesSnapshot() (ownerTables, bool) {
	r.mu.Lock()
	defer r.mu.Unlock()
	if r.tablesValid && time.Since(r.tablesAt) < processTableCacheTTL {
		return r.tables, true
	}
	return ownerTables{}, false
}

func (r *clientProcessResolver) refreshTables() ownerTables {
	tables := ownerTables{
		tcp4: callTableSource(r.source.tcp4),
		tcp6: callTableSource(r.source.tcp6),
		udp4: callUDPTableSource(r.source.udp4),
		udp6: callUDPTableSource(r.source.udp6),
	}
	r.mu.Lock()
	r.tables = tables
	r.tablesAt = time.Now()
	r.tablesValid = true
	r.mu.Unlock()
	return tables
}

func callTableSource(source func() []tcpOwnerEndpoint) []tcpOwnerEndpoint {
	if source == nil {
		return nil
	}
	return source()
}

func callUDPTableSource(source func() []udpOwnerEndpoint) []udpOwnerEndpoint {
	if source == nil {
		return nil
	}
	return source()
}

func (r *clientProcessResolver) processName(pid uint32) string {
	r.mu.Lock()
	name, exists := r.names[pid]
	r.mu.Unlock()
	if exists {
		return name
	}
	if r.source.imageName != nil {
		name = r.source.imageName(pid)
	}
	r.mu.Lock()
	if len(r.names) >= processNameCacheLimit {
		clear(r.names)
	}
	r.names[pid] = name
	r.mu.Unlock()
	return name
}

func findOwnerPID(
	tables ownerTables,
	preferIPv6 bool,
	udp bool,
	clientPort uint16,
	listenerPort uint16,
) (uint32, bool) {
	if udp {
		pid, ok := findUDPOwnerPID(tables, preferIPv6, clientPort)
		if ok {
			return pid, true
		}
		return findUDPOwnerPID(tables, !preferIPv6, clientPort)
	}
	pid, ok := findTCPOwnerPID(tables, preferIPv6, clientPort, listenerPort)
	if ok {
		return pid, true
	}
	return findTCPOwnerPID(tables, !preferIPv6, clientPort, listenerPort)
}

func findTCPOwnerPID(
	tables ownerTables,
	ipv6 bool,
	clientPort uint16,
	listenerPort uint16,
) (uint32, bool) {
	rows := tables.tcp4
	if ipv6 {
		rows = tables.tcp6
	}
	for _, row := range rows {
		if row.PID == 0 || row.LocalPort != clientPort {
			continue
		}
		if listenerPort != 0 && row.RemotePort != listenerPort {
			continue
		}
		return row.PID, true
	}
	return 0, false
}

func findUDPOwnerPID(tables ownerTables, ipv6 bool, clientPort uint16) (uint32, bool) {
	rows := tables.udp4
	if ipv6 {
		rows = tables.udp6
	}
	for _, row := range rows {
		if row.PID != 0 && row.LocalPort == clientPort {
			return row.PID, true
		}
	}
	return 0, false
}

func endpointPort(address string) (uint16, bool) {
	_, portText, err := net.SplitHostPort(strings.TrimSpace(address))
	if err != nil {
		return 0, false
	}
	value, err := strconv.ParseUint(portText, 10, 16)
	if err != nil || value == 0 {
		return 0, false
	}
	return uint16(value), true
}

func endpointIsIPv6(address string) bool {
	host, _, err := net.SplitHostPort(strings.TrimSpace(address))
	if err != nil {
		return false
	}
	if index := strings.LastIndexByte(host, '%'); index >= 0 {
		host = host[:index]
	}
	ip := net.ParseIP(host)
	return ip != nil && ip.To4() == nil
}
