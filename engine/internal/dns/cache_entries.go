package dns

import (
	"crypto/sha256"
	"encoding/hex"
	"math"
	"sort"
	"strconv"
	"time"
)

const (
	// DefaultCacheSnapshotLimit bounds the list returned to the UI while the
	// total count still reflects the full resolver cache.
	DefaultCacheSnapshotLimit = 500
	MaxCacheSnapshotLimit     = 1000
)

// CacheEntry is one inspectable resolver cache record. It intentionally omits
// binding-specific cache key noise while keeping source attribution visible.
type CacheEntry struct {
	ID         string     `json:"id"`
	Domain     string     `json:"domain"`
	RecordType RecordType `json:"record_type"`
	Address    string     `json:"address,omitempty"`
	Addresses  []string   `json:"addresses,omitempty"`
	Adapter    string     `json:"adapter,omitempty"`
	Policy     string     `json:"policy,omitempty"`
	Transport  string     `json:"transport,omitempty"`
	Provider   string     `json:"provider,omitempty"`
	Server     string     `json:"server,omitempty"`
	DoHPath    string     `json:"doh_path,omitempty"`
	ExpiresAt  time.Time  `json:"expires_at"`
	TTLSeconds int        `json:"ttl_seconds"`
}

// CacheSnapshot is a bounded, deterministically ordered cache listing.
type CacheSnapshot struct {
	Entries   []CacheEntry `json:"entries"`
	Total     int          `json:"total"`
	SampledAt time.Time    `json:"sampled_at"`
}

func cacheEntryID(key cacheKey) string {
	digest := sha256.New()
	writeField := func(value string) {
		digest.Write([]byte(strconv.Itoa(len(value))))
		digest.Write([]byte{':'})
		digest.Write([]byte(value))
	}
	writeField(key.adapter)
	writeField(key.sourceIP)
	writeField(strconv.Itoa(key.ifIndex))
	writeField(key.sourceIPv6)
	writeField(strconv.Itoa(key.ipv6IfIndex))
	writeField(key.dnsServers)
	if key.networkDNS {
		writeField("network")
	}
	if key.legacyDNS {
		writeField("legacy")
	}
	writeField(key.domain)
	writeField(string(key.recordType))
	return hex.EncodeToString(digest.Sum(nil)[:16])
}

// CacheEntries returns a bounded snapshot of live cache entries (newest
// expiry-independent deterministic order) after pruning expired records.
func (r *Resolver) CacheEntries(max int) CacheSnapshot {
	if max <= 0 {
		max = DefaultCacheSnapshotLimit
	}
	if max > MaxCacheSnapshotLimit {
		max = MaxCacheSnapshotLimit
	}
	state := r.snapshot()
	now := r.now().UTC()
	r.mu.Lock()
	r.removeExpiredLocked(now)
	total := len(r.cache)
	entries := make([]CacheEntry, 0, total)
	for key, entry := range r.cache {
		result := entry.result
		ttlSeconds := int(math.Ceil(entry.expiresAt.Sub(now).Seconds()))
		if ttlSeconds < 1 {
			ttlSeconds = 1
		}
		entries = append(entries, CacheEntry{
			ID:         cacheEntryID(key),
			Domain:     key.domain,
			RecordType: key.recordType,
			Address:    result.Address,
			Addresses:  append([]string(nil), result.Addresses...),
			Adapter:    result.Adapter,
			Policy:     state.config.Policy,
			Transport:  result.Transport,
			Provider:   providerLabel(result.Transport, result.Server),
			Server:     result.Server,
			DoHPath:    result.DoHPath,
			ExpiresAt:  entry.expiresAt.UTC(),
			TTLSeconds: ttlSeconds,
		})
	}
	r.mu.Unlock()
	sort.Slice(entries, func(i, j int) bool {
		if entries[i].Domain != entries[j].Domain {
			return entries[i].Domain < entries[j].Domain
		}
		if entries[i].RecordType != entries[j].RecordType {
			return entries[i].RecordType < entries[j].RecordType
		}
		if entries[i].Adapter != entries[j].Adapter {
			return entries[i].Adapter < entries[j].Adapter
		}
		return entries[i].ID < entries[j].ID
	})
	if len(entries) > max {
		entries = entries[:max]
	}
	return CacheSnapshot{Entries: entries, Total: total, SampledAt: now}
}

// DeleteCacheEntry removes one cache entry by its snapshot ID. It returns
// whether a live entry was removed.
func (r *Resolver) DeleteCacheEntry(id string) bool {
	if id == "" {
		return false
	}
	now := r.now().UTC()
	r.mu.Lock()
	defer r.mu.Unlock()
	r.removeExpiredLocked(now)
	for key := range r.cache {
		if cacheEntryID(key) != id {
			continue
		}
		delete(r.cache, key)
		r.cacheExpiry.Delete(key)
		return true
	}
	return false
}
