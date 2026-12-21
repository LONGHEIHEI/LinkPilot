package services

import (
	"context"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"slices"
	"time"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/engineclient"
)

const (
	dnsCacheClearMethod     = "dns.clearCache"
	dnsCachePendingFilename = "dns-cache-clear.pending"
)

var dnsCacheDBFilenames = []string{
	"sing-box.db",
	"sing-box.db-wal",
	"sing-box.db-shm",
}

type DNSCacheClearResult struct {
	MemoryCleared     int  `json:"memory_cleared"`
	PersistentCleared bool `json:"persistent_cleared"`
	PersistentPending bool `json:"persistent_pending"`
	TunRunning        bool `json:"tun_running"`
}

type engineDNSClearCacheResult struct {
	ClearedEntries int `json:"cleared_entries"`
}

func dnsCacheDirectory() string {
	return filepath.Join(settingsDirectory(), "cache")
}

func (s *EngineService) ClearDNSCache() (DNSCacheClearResult, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	if err := s.acquireLifecycle(ctx); err != nil {
		return DNSCacheClearResult{}, err
	}
	defer s.releaseLifecycle()
	if s.client == nil {
		return DNSCacheClearResult{}, errors.New("Core client is unavailable")
	}
	s.mu.Lock()
	closing := s.closing
	s.mu.Unlock()
	if closing {
		return DNSCacheClearResult{}, errors.New("LinkPilot is closing")
	}
	hello := s.client.Hello()
	mode := ""
	if s.settings != nil {
		mode = s.settings.Get().Mode
	}
	return clearDNSCacheFlow(
		ctx,
		s.client.Request,
		hello.ProtocolVersion != 0,
		hello.Capabilities,
		mode,
		dnsCacheDirectory(),
	)
}

func (s *EngineService) applyPendingDNSCacheClear(stage string) {
	if err := applyPendingDNSCacheClear(dnsCacheDirectory()); err != nil && s.logs != nil {
		s.logs.RecordEvent("dns_cache", "pending_apply_failed", map[string]any{
			"stage": stage, "message": err.Error(),
		})
	}
}

func clearDNSCacheFlow(
	ctx context.Context,
	request engineRequest,
	connected bool,
	capabilities []string,
	mode string,
	cacheDir string,
) (DNSCacheClearResult, error) {
	var result DNSCacheClearResult
	if connected {
		if !slices.Contains(capabilities, dnsCacheClearMethod) {
			return DNSCacheClearResult{}, errors.New("connected Core does not support dns.clearCache")
		}
		var status engineStatusResult
		if err := request(ctx, "engine.status", nil, &status); err != nil {
			// The Core is reachable but its lifecycle is unknown. Be
			// conservative and defer deleting the sing-box store.
			result.TunRunning = true
			result.PersistentPending = true
			if markerErr := writeDNSCacheClearPending(cacheDir); markerErr != nil {
				return DNSCacheClearResult{}, fmt.Errorf("persist DNS cache clear: %w", markerErr)
			}
			return result, nil
		}
		result.TunRunning = dnsCacheTunRunning(status.Engine.State, mode)
		if dnsCacheEngineActive(status.Engine.State) {
			var cleared engineDNSClearCacheResult
			if err := request(ctx, dnsCacheClearMethod, nil, &cleared); err != nil {
				return DNSCacheClearResult{}, fmt.Errorf("clear Core DNS cache: %w", err)
			}
			result.MemoryCleared = cleared.ClearedEntries
		}
	}
	if result.TunRunning {
		if err := writeDNSCacheClearPending(cacheDir); err != nil {
			return DNSCacheClearResult{}, fmt.Errorf("persist DNS cache clear: %w", err)
		}
		result.PersistentPending = true
		return result, nil
	}
	if err := removeDNSCacheDBFiles(cacheDir); err != nil {
		if markerErr := writeDNSCacheClearPending(cacheDir); markerErr != nil {
			return DNSCacheClearResult{}, fmt.Errorf("persist DNS cache clear: %w", markerErr)
		}
		result.PersistentPending = true
		return result, nil
	}
	if err := removeDNSCachePendingMarker(cacheDir); err != nil {
		return DNSCacheClearResult{}, fmt.Errorf("remove DNS cache clear marker: %w", err)
	}
	result.PersistentCleared = true
	return result, nil
}

func dnsCacheTunRunning(state string, mode string) bool {
	if mode != "tun" {
		return false
	}
	return state != "stopped" && state != "failed"
}

func dnsCacheEngineActive(state string) bool {
	return state == "running" || state == "degraded"
}

func writeDNSCacheClearPending(cacheDir string) error {
	if err := os.MkdirAll(cacheDir, 0o700); err != nil {
		return err
	}
	content := time.Now().UTC().Format(time.RFC3339Nano) + "\n"
	return os.WriteFile(filepath.Join(cacheDir, dnsCachePendingFilename), []byte(content), 0o600)
}

func removeDNSCacheDBFiles(cacheDir string) error {
	var failures []error
	for _, name := range dnsCacheDBFilenames {
		if err := os.Remove(filepath.Join(cacheDir, name)); err != nil && !errors.Is(err, os.ErrNotExist) {
			failures = append(failures, err)
		}
	}
	return errors.Join(failures...)
}

func removeDNSCachePendingMarker(cacheDir string) error {
	if err := os.Remove(filepath.Join(cacheDir, dnsCachePendingFilename)); err != nil && !errors.Is(err, os.ErrNotExist) {
		return err
	}
	return nil
}

func applyPendingDNSCacheClear(cacheDir string) error {
	marker := filepath.Join(cacheDir, dnsCachePendingFilename)
	if _, err := os.Stat(marker); err != nil {
		if errors.Is(err, os.ErrNotExist) {
			return nil
		}
		return err
	}
	if err := removeDNSCacheDBFiles(cacheDir); err != nil {
		return err
	}
	return removeDNSCachePendingMarker(cacheDir)
}

func engineStateRequestSucceeded(err error) bool {
	if err == nil {
		return true
	}
	var remote *engineclient.RemoteError
	return errors.As(err, &remote) && remote.Code == "invalid_state"
}
