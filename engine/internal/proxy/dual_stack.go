package proxy

import (
	"context"
	"errors"
	"fmt"
	"net"
	"time"

	"github.com/LONGHEIHEI/LinkPilot/engine/internal/dns"
)

const connectionAttemptDelay = 250 * time.Millisecond
const nat64AttemptDelay = 2 * time.Second
const maxTargetAddressesPerFamily = 8

func adapterConnectionBudget(config Config, adapter Adapter, literal net.IP) time.Duration {
	budget := config.ConnectTimeout
	if literal == nil || (literal.To4() != nil && adapter.SourceIP == "") {
		budget += config.DNS.QueryTimeout
	}
	if literal == nil && adapter.SourceIP == "" && len(adapter.DNSServers) > 0 {
		budget += config.DNS.QueryTimeout + nat64AttemptDelay
	}
	return budget
}

type targetBatch struct {
	addresses []net.IP
	err       error
}
type targetDialResult struct {
	connection net.Conn
	ip         net.IP
	err        error
}

// DNS and dials overlap: a slow A/AAAA lookup cannot hold up the other family.
// Two in-flight sockets and eight addresses per family bound each attempt.
func (s *Server) dialAdapterTargets(ctx context.Context, adapter Adapter, host, port string, literal net.IP, scheduler *scheduler, tune bool) (net.Conn, error) {
	ctx, cancel := context.WithTimeout(ctx, adapterConnectionBudget(s.config, adapter, literal))
	defer cancel()
	if literal == nil {
		if s.resolver == nil {
			return nil, errors.New("DNS resolver is unavailable")
		}
		policy := s.resolver.DomainPolicy(host).AddressFamily
		if policy != dns.AddressFamilyAuto {
			return s.dialPolicyTargets(ctx, adapter, host, port, scheduler, tune, policy)
		}
	}
	batches := make(chan targetBatch, 2)
	resolving := 0
	var queue []net.IP
	var requestNAT64 chan struct{}
	if literal != nil {
		if literal.To4() != nil && adapter.SourceIP == "" {
			translated, err := s.resolver.TranslateIPv4(ctx, adapterDNSBinding(adapter), literal)
			if err != nil {
				return nil, err
			}
			literal = translated
		}
		queue = append(queue, literal)
	} else {
		ready4 := adapter.SourceIP != "" && scheduler.health.familyAvailable(adapter, "tcp4")
		ready6 := adapter.SourceIPv6 != "" && scheduler.health.familyAvailable(adapter, "tcp6")
		if adapter.SourceIP == "" && adapter.SourceIPv6 != "" && len(adapter.DNSServers) > 0 {
			// RFC 8305: let native IPv6 win, then synthesize A records using
			// this network's prefix when a public resolver does not do DNS64.
			requestNAT64 = make(chan struct{}, 1)
			resolving++
			go func() {
				timer := time.NewTimer(nat64AttemptDelay)
				defer timer.Stop()
				select {
				case <-timer.C:
				case <-requestNAT64:
				case <-ctx.Done():
					return
				}
				answer, err := s.resolver.Resolve(ctx, dns.Query{Domain: host, RecordType: dns.RecordA, Binding: adapterDNSBinding(adapter)})
				batch := targetBatch{err: err}
				if err == nil {
					addresses := answer.Addresses
					if len(addresses) == 0 {
						addresses = []string{answer.Address}
					}
					for _, address := range addresses {
						ip := net.ParseIP(address)
						if ip == nil || ip.To4() == nil || ip.IsUnspecified() || ip.IsMulticast() || ip.IsLinkLocalUnicast() {
							continue
						}
						translated, err := s.resolver.TranslateIPv4(ctx, adapterDNSBinding(adapter), ip)
						if err != nil {
							batch.err = err
							break
						}
						batch.addresses = append(batch.addresses, translated)
						if len(batch.addresses) == maxTargetAddressesPerFamily {
							break
						}
					}
					if len(batch.addresses) == 0 && batch.err == nil {
						batch.err = errors.New("no IPv4 target available for NAT64")
					}
				}
				select {
				case batches <- batch:
				case <-ctx.Done():
				}
			}()
		}
		for _, record := range []dns.RecordType{dns.RecordA, dns.RecordAAAA} {
			if (record == dns.RecordA && adapter.SourceIP == "") || (record == dns.RecordAAAA && adapter.SourceIPv6 == "") {
				continue
			}
			if (ready4 || ready6) && ((record == dns.RecordA && !ready4) || (record == dns.RecordAAAA && !ready6)) {
				continue
			}
			resolving++
			go func(record dns.RecordType) {
				answer, err := s.resolver.Resolve(ctx, dns.Query{Domain: host, RecordType: record, Binding: adapterDNSBinding(adapter)})
				batch := targetBatch{err: err}
				if err == nil {
					addresses := answer.Addresses
					if len(addresses) == 0 {
						addresses = []string{answer.Address}
					}
					seen := make(map[string]bool)
					for _, text := range addresses {
						ip := net.ParseIP(text)
						if ip == nil || ip.IsUnspecified() || ip.IsMulticast() || ip.IsLinkLocalUnicast() || seen[ip.String()] || (record == dns.RecordA) != (ip.To4() != nil) {
							continue
						}
						seen[ip.String()] = true
						batch.addresses = append(batch.addresses, ip)
						if len(batch.addresses) == maxTargetAddressesPerFamily {
							break
						}
					}
					if len(batch.addresses) == 0 {
						batch.err = fmt.Errorf("no usable %s target address", record)
					}
				}
				select {
				case batches <- batch:
				case <-ctx.Done():
				}
			}(record)
		}
	}
	results := make(chan targetDialResult)
	active := 0
	lastAttempt := time.Time{}
	timer := time.NewTimer(connectionAttemptDelay)
	if !timer.Stop() {
		<-timer.C
	}
	defer timer.Stop()
	var failures []error
	launch := func() {
		ip := queue[0]
		queue = queue[1:]
		active++
		lastAttempt = time.Now()
		go func() {
			network := networkForIP("tcp", ip)
			dialer, err := boundNetworkDialer(adapter, s.config.ConnectTimeout, network)
			var connection net.Conn
			if err == nil {
				if tune {
					enableTCPDialerTuning(dialer)
				}
				dialCtx, stop := context.WithTimeout(ctx, s.config.ConnectTimeout)
				connection, err = s.dialTCP(dialCtx, dialer, net.JoinHostPort(ip.String(), port))
				stop()
			}
			outcome := targetDialResult{connection, ip, err}
			select {
			case results <- outcome:
			case <-ctx.Done():
				if connection != nil {
					connection.Close()
				}
			}
		}()
	}
	for resolving > 0 || active > 0 || len(queue) > 0 {
		var tick <-chan time.Time
		// Reserve the second socket while another DNS family or NAT64 is
		// pending; two blackholed same-family addresses must not starve it.
		if len(queue) > 0 && active < 2 && (active == 0 || resolving == 0) {
			wait := time.Until(lastAttempt.Add(connectionAttemptDelay))
			if active == 0 || wait <= 0 {
				launch()
				continue
			}
			timer.Reset(wait)
			tick = timer.C
		}
		select {
		case batch := <-batches:
			resolving--
			if batch.err != nil {
				failures = append(failures, batch.err)
			}
			// Put the newly available family first instead of exhausting one
			// family's list before giving the other family a chance.
			queue = append(batch.addresses, queue...)
		case result := <-results:
			active--
			if result.err == nil && result.connection != nil {
				scheduler.health.recordFamily(adapter, networkForIP("tcp", result.ip), true)
				if tune {
					tuneTCPConnection(result.connection)
				}
				scheduler.watchLatency(result.ip.String())
				return result.connection, nil
			}
			if result.connection != nil {
				result.connection.Close()
			}
			if ctx.Err() == nil && isLocalConnectFailure(result.err) {
				scheduler.health.recordFamily(adapter, networkForIP("tcp", result.ip), false)
			}
			failures = append(failures, fmt.Errorf("%s: %w", result.ip, result.err))
		case <-tick:
			launch()
		case <-ctx.Done():
			return nil, errors.Join(append(failures, ctx.Err())...)
		}
		if requestNAT64 != nil && active == 0 && len(queue) == 0 && resolving == 1 {
			select {
			case requestNAT64 <- struct{}{}:
			default:
			}
		}
		if !timer.Stop() {
			select {
			case <-timer.C:
			default:
			}
		}
	}
	if len(failures) == 0 {
		return nil, errors.New("no target address matches the selected adapter")
	}
	return nil, errors.Join(failures...)
}

// dialPolicyTargets enforces per-domain strict address-family rules and
// preferred-family order for engine-internal hostname dials. It resolves and
// dials the preferred family first and only falls back to the other family
// when the preferred family has no usable address or fails to connect.
func (s *Server) dialPolicyTargets(ctx context.Context, adapter Adapter, host, port string, scheduler *scheduler, tune bool, family string) (net.Conn, error) {
	nat64 := adapter.SourceIP == "" && adapter.SourceIPv6 != "" && len(adapter.DNSServers) > 0
	candidates := domainPolicyFamilyCandidates(adapter, family)
	if len(candidates) == 0 {
		return nil, errors.New("no target address matches the selected adapter")
	}
	ready4 := adapter.SourceIP != "" && scheduler.health.familyAvailable(adapter, "tcp4")
	ready6 := adapter.SourceIPv6 != "" && scheduler.health.familyAvailable(adapter, "tcp6")
	anyReady := ready4 || ready6
	var failures []error
	for _, record := range candidates {
		if record == dns.RecordA && adapter.SourceIP == "" && !nat64 {
			continue
		}
		if (record == dns.RecordA && adapter.SourceIP != "" && !ready4) || (record == dns.RecordAAAA && !ready6) {
			if anyReady {
				continue
			}
		}
		connection, err := s.dialPolicyFamily(ctx, adapter, host, port, record, scheduler, tune)
		if err == nil {
			return connection, nil
		}
		failures = append(failures, err)
		if ctx.Err() != nil {
			return nil, errors.Join(append(failures, ctx.Err())...)
		}
	}
	if len(failures) == 0 {
		return nil, errors.New("no target address matches the selected adapter")
	}
	return nil, errors.Join(failures...)
}

func domainPolicyFamilyCandidates(adapter Adapter, family string) []dns.RecordType {
	canIPv4 := adapter.SourceIP != "" || (adapter.SourceIPv6 != "" && len(adapter.DNSServers) > 0)
	canIPv6 := adapter.SourceIPv6 != ""
	available := func(record dns.RecordType) bool {
		if record == dns.RecordA {
			return canIPv4
		}
		return canIPv6
	}
	switch family {
	case dns.AddressFamilyIPv4:
		if canIPv4 {
			return []dns.RecordType{dns.RecordA}
		}
	case dns.AddressFamilyIPv6:
		if canIPv6 {
			return []dns.RecordType{dns.RecordAAAA}
		}
	case dns.AddressFamilyPreferIPv4:
		result := make([]dns.RecordType, 0, 2)
		for _, record := range []dns.RecordType{dns.RecordA, dns.RecordAAAA} {
			if available(record) {
				result = append(result, record)
			}
		}
		return result
	case dns.AddressFamilyPreferIPv6:
		result := make([]dns.RecordType, 0, 2)
		for _, record := range []dns.RecordType{dns.RecordAAAA, dns.RecordA} {
			if available(record) {
				result = append(result, record)
			}
		}
		return result
	}
	return nil
}

func (s *Server) dialPolicyFamily(ctx context.Context, adapter Adapter, host, port string, record dns.RecordType, scheduler *scheduler, tune bool) (net.Conn, error) {
	binding := adapterDNSBinding(adapter)
	answer, err := s.resolver.Resolve(ctx, dns.Query{Domain: host, RecordType: record, Binding: binding})
	if err != nil {
		return nil, err
	}
	addresses := append([]string(nil), answer.Addresses...)
	if len(addresses) == 0 && answer.Address != "" {
		addresses = append(addresses, answer.Address)
	}
	translate := record == dns.RecordA && adapter.SourceIP == ""
	var targets []net.IP
	seen := map[string]bool{}
	for _, text := range addresses {
		ip := net.ParseIP(text)
		if ip == nil || ip.IsUnspecified() || ip.IsMulticast() || ip.IsLinkLocalUnicast() {
			continue
		}
		if record == dns.RecordA {
			ipv4 := ip.To4()
			if ipv4 == nil {
				continue
			}
			ip = ipv4
			if translate {
				translated, translateErr := s.resolver.TranslateIPv4(ctx, binding, ip)
				if translateErr != nil {
					return nil, translateErr
				}
				ip = translated
			}
		} else {
			if ip.To4() != nil {
				continue
			}
			ip = ip.To16()
		}
		if ip == nil || seen[ip.String()] {
			continue
		}
		seen[ip.String()] = true
		targets = append(targets, ip)
		if len(targets) == maxTargetAddressesPerFamily {
			break
		}
	}
	if len(targets) == 0 {
		return nil, fmt.Errorf("no usable %s target address", record)
	}
	return s.dialTargetAddresses(ctx, adapter, targets, port, scheduler, tune)
}

// dialTargetAddresses dials one family's bounded address list with at most two
// concurrent sockets and a stagger between attempts.
func (s *Server) dialTargetAddresses(ctx context.Context, adapter Adapter, addresses []net.IP, port string, scheduler *scheduler, tune bool) (net.Conn, error) {
	dialCtx, cancel := context.WithCancel(ctx)
	defer cancel()
	results := make(chan targetDialResult)
	remaining := append([]net.IP(nil), addresses...)
	active := 0
	lastAttempt := time.Time{}
	timer := time.NewTimer(connectionAttemptDelay)
	if !timer.Stop() {
		<-timer.C
	}
	defer timer.Stop()
	var failures []error
	launch := func(ip net.IP) {
		active++
		lastAttempt = time.Now()
		go func() {
			network := networkForIP("tcp", ip)
			dialer, err := boundNetworkDialer(adapter, s.config.ConnectTimeout, network)
			var connection net.Conn
			if err == nil {
				if tune {
					enableTCPDialerTuning(dialer)
				}
				attemptCtx, stop := context.WithTimeout(dialCtx, s.config.ConnectTimeout)
				connection, err = s.dialTCP(attemptCtx, dialer, net.JoinHostPort(ip.String(), port))
				stop()
			}
			outcome := targetDialResult{connection, ip, err}
			select {
			case results <- outcome:
			case <-dialCtx.Done():
				if connection != nil {
					connection.Close()
				}
			}
		}()
	}
	finish := func(result targetDialResult) (net.Conn, bool) {
		active--
		if result.err == nil && result.connection != nil {
			scheduler.health.recordFamily(adapter, networkForIP("tcp", result.ip), true)
			if tune {
				tuneTCPConnection(result.connection)
			}
			scheduler.watchLatency(result.ip.String())
			return result.connection, true
		}
		if result.connection != nil {
			result.connection.Close()
		}
		if ctx.Err() == nil && isLocalConnectFailure(result.err) {
			scheduler.health.recordFamily(adapter, networkForIP("tcp", result.ip), false)
		}
		failures = append(failures, fmt.Errorf("%s: %w", result.ip, result.err))
		return nil, false
	}
	for len(remaining) > 0 || active > 0 {
		if active < 2 && len(remaining) > 0 {
			wait := time.Until(lastAttempt.Add(connectionAttemptDelay))
			if active == 0 || wait <= 0 {
				ip := remaining[0]
				remaining = remaining[1:]
				launch(ip)
				continue
			}
			timer.Reset(wait)
			select {
			case result := <-results:
				if connection, ok := finish(result); ok {
					return connection, nil
				}
			case <-timer.C:
			case <-dialCtx.Done():
				return nil, errors.Join(append(failures, dialCtx.Err())...)
			}
			continue
		}
		select {
		case result := <-results:
			if connection, ok := finish(result); ok {
				return connection, nil
			}
		case <-dialCtx.Done():
			return nil, errors.Join(append(failures, dialCtx.Err())...)
		}
	}
	return nil, errors.Join(failures...)
}
