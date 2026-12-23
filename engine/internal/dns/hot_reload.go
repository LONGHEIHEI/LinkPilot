package dns

// pruneDNSTransports releases idle encrypted-DNS resources that the new
// configuration no longer authorizes. Active queries keep their transport or
// pool until they finish; retired DoT pools never return connections to idle.
func (r *Resolver) pruneDNSTransports(state resolverState) {
	r.dohMu.Lock()
	for key, entry := range r.dohTransports {
		if doHEndpointAllowed(state, key.endpoint) {
			continue
		}
		entry.transport.CloseIdleConnections()
		delete(r.dohTransports, key)
	}
	for key, relay := range r.dohRelays {
		if doHEndpointAllowed(state, key.endpoint) {
			continue
		}
		_ = relay.Close()
		delete(r.dohRelays, key)
	}
	r.dohMu.Unlock()

	r.dotMu.Lock()
	for key, entry := range r.dotPools {
		if dotEndpointAllowed(state, key.endpoint) {
			continue
		}
		entry.retire()
		delete(r.dotPools, key)
	}
	r.dotMu.Unlock()
}

func doHEndpointAllowed(state resolverState, endpoint Endpoint) bool {
	for _, configured := range ConfigEndpoints(state.config) {
		if sameDoHEndpoint(configured, endpoint) {
			return true
		}
	}
	for _, rule := range state.domainRules {
		if rule.Transport != "doh" {
			continue
		}
		if sameDoHEndpoint(rule.Endpoint, endpoint) {
			return true
		}
	}
	return false
}

func sameDoHEndpoint(configured, endpoint Endpoint) bool {
	return configured.Host == endpoint.Host &&
		configured.Path == endpoint.Path &&
		configured.port() == endpoint.port() &&
		(configured.IP == "" || configured.IP == endpoint.IP)
}

func dotEndpointAllowed(state resolverState, endpoint Endpoint) bool {
	for _, configured := range ConfigDoTEndpoints(state.config) {
		if sameDoTEndpoint(configured, endpoint) {
			return true
		}
	}
	for _, rule := range state.domainRules {
		if rule.Transport != "dot" {
			continue
		}
		if sameDoTEndpoint(rule.Endpoint, endpoint) {
			return true
		}
	}
	return false
}

func sameDoTEndpoint(configured, endpoint Endpoint) bool {
	return configured.Host == endpoint.Host &&
		configured.port() == endpoint.port() &&
		(configured.IP == "" || configured.IP == endpoint.IP)
}
