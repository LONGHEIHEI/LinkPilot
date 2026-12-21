package services

import (
	"context"
	"errors"
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"testing"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/engineclient"
)

func seedDNSCacheFiles(t *testing.T, cacheDir string) {
	t.Helper()
	if err := os.MkdirAll(cacheDir, 0o700); err != nil {
		t.Fatal(err)
	}
	for _, name := range dnsCacheDBFilenames {
		if err := os.WriteFile(filepath.Join(cacheDir, name), []byte("cached"), 0o600); err != nil {
			t.Fatal(err)
		}
	}
}

func dnsCachePathExists(path string) bool {
	_, err := os.Stat(path)
	return err == nil
}

func dnsCacheStatusRequest(methods *[]string, state string, clearedEntries int, statusErr, clearErr error) engineRequest {
	return func(_ context.Context, method string, _ any, target any) error {
		*methods = append(*methods, method)
		switch method {
		case "engine.status":
			if statusErr != nil {
				return statusErr
			}
			*target.(*engineStatusResult) = engineStatusResult{Engine: engineState{State: state}}
			return nil
		case "dns.clearCache":
			if clearErr != nil {
				return clearErr
			}
			*target.(*engineDNSClearCacheResult) = engineDNSClearCacheResult{ClearedEntries: clearedEntries}
			return nil
		default:
			return errors.New("unexpected method " + method)
		}
	}
}

func TestClearDNSCacheFlowProxyRunningClearsMemoryAndStore(t *testing.T) {
	cacheDir := t.TempDir()
	seedDNSCacheFiles(t, cacheDir)
	var methods []string
	request := dnsCacheStatusRequest(&methods, "running", 5, nil, nil)

	result, err := clearDNSCacheFlow(context.Background(), request, true, []string{"engine.status", "dns.clearCache"}, "proxy", cacheDir)
	if err != nil {
		t.Fatal(err)
	}
	want := DNSCacheClearResult{MemoryCleared: 5, PersistentCleared: true}
	if result != want {
		t.Fatalf("result = %+v, want %+v", result, want)
	}
	if !reflect.DeepEqual(methods, []string{"engine.status", "dns.clearCache"}) {
		t.Fatalf("methods = %v", methods)
	}
	for _, name := range dnsCacheDBFilenames {
		if dnsCachePathExists(filepath.Join(cacheDir, name)) {
			t.Fatalf("%s was not removed", name)
		}
	}
}

func TestClearDNSCacheFlowWithoutCoreDeletesStoreWithoutRPC(t *testing.T) {
	cacheDir := t.TempDir()
	seedDNSCacheFiles(t, cacheDir)
	request := func(context.Context, string, any, any) error {
		t.Fatal("request must not be sent when Core is not connected")
		return nil
	}
	result, err := clearDNSCacheFlow(context.Background(), request, false, nil, "tun", cacheDir)
	if err != nil {
		t.Fatal(err)
	}
	want := DNSCacheClearResult{PersistentCleared: true}
	if result != want {
		t.Fatalf("result = %+v, want %+v", result, want)
	}
	for _, name := range dnsCacheDBFilenames {
		if dnsCachePathExists(filepath.Join(cacheDir, name)) {
			t.Fatalf("%s was not removed", name)
		}
	}
	emptyDir := filepath.Join(t.TempDir(), "missing")
	result, err = clearDNSCacheFlow(context.Background(), request, false, nil, "proxy", emptyDir)
	if err != nil || !result.PersistentCleared || result.PersistentPending {
		t.Fatalf("absent store result = %+v, err = %v", result, err)
	}
}

func TestClearDNSCacheFlowTunActiveDefersPersistentClear(t *testing.T) {
	cacheDir := t.TempDir()
	seedDNSCacheFiles(t, cacheDir)
	var methods []string
	request := dnsCacheStatusRequest(&methods, "running", 4, nil, nil)

	result, err := clearDNSCacheFlow(context.Background(), request, true, []string{"dns.clearCache"}, "tun", cacheDir)
	if err != nil {
		t.Fatal(err)
	}
	want := DNSCacheClearResult{MemoryCleared: 4, PersistentPending: true, TunRunning: true}
	if result != want {
		t.Fatalf("result = %+v, want %+v", result, want)
	}
	if !reflect.DeepEqual(methods, []string{"engine.status", "dns.clearCache"}) {
		t.Fatalf("methods = %v", methods)
	}
	for _, name := range dnsCacheDBFilenames {
		if !dnsCachePathExists(filepath.Join(cacheDir, name)) {
			t.Fatalf("%s was removed while TUN was running", name)
		}
	}
	marker := filepath.Join(cacheDir, dnsCachePendingFilename)
	data, err := os.ReadFile(marker)
	if err != nil || strings.TrimSpace(string(data)) == "" {
		t.Fatalf("pending marker = %q, err = %v", data, err)
	}
}

func TestClearDNSCacheFlowStatusFailureDefersConservatively(t *testing.T) {
	cacheDir := t.TempDir()
	seedDNSCacheFiles(t, cacheDir)
	var methods []string
	request := dnsCacheStatusRequest(&methods, "", 0, errors.New("status timeout"), nil)

	result, err := clearDNSCacheFlow(context.Background(), request, true, []string{"dns.clearCache"}, "proxy", cacheDir)
	if err != nil {
		t.Fatal(err)
	}
	want := DNSCacheClearResult{PersistentPending: true, TunRunning: true}
	if result != want {
		t.Fatalf("result = %+v, want %+v", result, want)
	}
	if !reflect.DeepEqual(methods, []string{"engine.status"}) {
		t.Fatalf("methods = %v", methods)
	}
	if !dnsCachePathExists(filepath.Join(cacheDir, dnsCachePendingFilename)) {
		t.Fatal("pending marker was not written")
	}
	if !dnsCachePathExists(filepath.Join(cacheDir, "sing-box.db")) {
		t.Fatal("store was deleted after unknown status")
	}
}

func TestClearDNSCacheFlowCoreErrors(t *testing.T) {
	t.Run("missing capability", func(t *testing.T) {
		cacheDir := t.TempDir()
		seedDNSCacheFiles(t, cacheDir)
		request := func(context.Context, string, any, any) error {
			t.Fatal("request must not be sent without capability")
			return nil
		}
		if _, err := clearDNSCacheFlow(context.Background(), request, true, []string{"engine.status"}, "proxy", cacheDir); err == nil {
			t.Fatal("missing capability was accepted")
		}
		if !dnsCachePathExists(filepath.Join(cacheDir, "sing-box.db")) {
			t.Fatal("store was deleted after capability error")
		}
	})
	t.Run("clear RPC failure", func(t *testing.T) {
		cacheDir := t.TempDir()
		seedDNSCacheFiles(t, cacheDir)
		var methods []string
		request := dnsCacheStatusRequest(&methods, "running", 0, nil, errors.New("clear failed"))
		if _, err := clearDNSCacheFlow(context.Background(), request, true, []string{"dns.clearCache"}, "proxy", cacheDir); err == nil || !strings.Contains(err.Error(), "clear Core DNS cache") {
			t.Fatalf("error = %v", err)
		}
		if !dnsCachePathExists(filepath.Join(cacheDir, "sing-box.db")) {
			t.Fatal("store was deleted after clear RPC failure")
		}
	})
}

func TestClearDNSCacheFlowStoppedEngineSkipsClearRPC(t *testing.T) {
	cacheDir := t.TempDir()
	seedDNSCacheFiles(t, cacheDir)
	if err := os.WriteFile(filepath.Join(cacheDir, dnsCachePendingFilename), []byte("old"), 0o600); err != nil {
		t.Fatal(err)
	}
	var methods []string
	request := dnsCacheStatusRequest(&methods, "stopped", 99, nil, nil)

	result, err := clearDNSCacheFlow(context.Background(), request, true, []string{"dns.clearCache"}, "tun", cacheDir)
	if err != nil {
		t.Fatal(err)
	}
	want := DNSCacheClearResult{PersistentCleared: true}
	if result != want {
		t.Fatalf("result = %+v, want %+v", result, want)
	}
	if !reflect.DeepEqual(methods, []string{"engine.status"}) {
		t.Fatalf("methods = %v", methods)
	}
	for _, name := range append(append([]string(nil), dnsCacheDBFilenames...), dnsCachePendingFilename) {
		if dnsCachePathExists(filepath.Join(cacheDir, name)) {
			t.Fatalf("%s still exists", name)
		}
	}
}

func TestClearDNSCacheFlowDeleteFailureFallsBackToPending(t *testing.T) {
	cacheDir := t.TempDir()
	if err := os.MkdirAll(filepath.Join(cacheDir, "sing-box.db"), 0o700); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(cacheDir, "sing-box.db", "child"), []byte("busy"), 0o600); err != nil {
		t.Fatal(err)
	}
	var methods []string
	request := dnsCacheStatusRequest(&methods, "stopped", 0, nil, nil)
	result, err := clearDNSCacheFlow(context.Background(), request, true, []string{"dns.clearCache"}, "proxy", cacheDir)
	if err != nil {
		t.Fatal(err)
	}
	want := DNSCacheClearResult{PersistentPending: true}
	if result != want {
		t.Fatalf("result = %+v, want %+v", result, want)
	}
	if !dnsCachePathExists(filepath.Join(cacheDir, dnsCachePendingFilename)) {
		t.Fatal("pending marker was not written after delete failure")
	}
}

func TestApplyPendingDNSCacheClear(t *testing.T) {
	cacheDir := t.TempDir()
	seedDNSCacheFiles(t, cacheDir)
	if err := applyPendingDNSCacheClear(cacheDir); err != nil {
		t.Fatal(err)
	}
	if !dnsCachePathExists(filepath.Join(cacheDir, "sing-box.db")) {
		t.Fatal("store was deleted without a pending marker")
	}
	if err := os.WriteFile(filepath.Join(cacheDir, dnsCachePendingFilename), []byte("pending"), 0o600); err != nil {
		t.Fatal(err)
	}
	if err := applyPendingDNSCacheClear(cacheDir); err != nil {
		t.Fatal(err)
	}
	for _, name := range append(append([]string(nil), dnsCacheDBFilenames...), dnsCachePendingFilename) {
		if dnsCachePathExists(filepath.Join(cacheDir, name)) {
			t.Fatalf("%s still exists", name)
		}
	}
	if err := applyPendingDNSCacheClear(cacheDir); err != nil {
		t.Fatal(err)
	}

	failingDir := t.TempDir()
	if err := os.MkdirAll(filepath.Join(failingDir, "sing-box.db"), 0o700); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(failingDir, "sing-box.db", "child"), []byte("busy"), 0o600); err != nil {
		t.Fatal(err)
	}
	marker := filepath.Join(failingDir, dnsCachePendingFilename)
	if err := os.WriteFile(marker, []byte("pending"), 0o600); err != nil {
		t.Fatal(err)
	}
	if err := applyPendingDNSCacheClear(failingDir); err == nil {
		t.Fatal("pending apply unexpectedly succeeded")
	}
	if !dnsCachePathExists(marker) {
		t.Fatal("marker was removed after delete failure")
	}
}

func TestEngineServiceClearDNSCacheWithoutCore(t *testing.T) {
	dataDir := t.TempDir()
	t.Setenv("LINKPILOT_DATA_DIR", dataDir)
	cacheDir := filepath.Join(dataDir, "cache")
	seedDNSCacheFiles(t, cacheDir)
	service := &EngineService{client: engineclient.New(), lifecycleGate: make(chan struct{}, 1)}
	result, err := service.ClearDNSCache()
	if err != nil {
		t.Fatal(err)
	}
	want := DNSCacheClearResult{PersistentCleared: true}
	if result != want {
		t.Fatalf("result = %+v, want %+v", result, want)
	}
	for _, name := range dnsCacheDBFilenames {
		if dnsCachePathExists(filepath.Join(cacheDir, name)) {
			t.Fatalf("%s was not removed", name)
		}
	}
}
