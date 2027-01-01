package plugins

import (
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"sync/atomic"
	"testing"
	"time"
)

func testIndexBytes(t *testing.T, packageURL string, sha string, size int64) []byte {
	t.Helper()
	doc := validRepositoryIndex()
	plugin := doc["plugins"].([]any)[0].(map[string]any)
	version := plugin["versions"].([]any)[2].(map[string]any)
	version["packages"] = []any{map[string]any{
		"os":         "any",
		"arch":       "any",
		"url":        packageURL,
		"sha256":     sha,
		"size_bytes": size,
	}}
	plugin["versions"] = []any{version}
	doc["plugins"] = []any{plugin}
	data, err := json.Marshal(doc)
	if err != nil {
		t.Fatalf("marshal index: %v", err)
	}
	return data
}

func TestRepositoryStoreConfigValidationAndPersistence(t *testing.T) {
	root := filepath.Join(t.TempDir(), "plugins")
	store, err := NewRepositoryStoreWithOfficialURL(root, "https://official.example/index.json")
	if err != nil {
		t.Fatalf("NewRepositoryStoreWithOfficialURL: %v", err)
	}
	sources := store.Sources()
	if len(sources) != 1 || sources[0].ID != OfficialRepositoryID || !sources[0].Official {
		t.Fatalf("unexpected initial sources: %+v", sources)
	}
	if _, err := store.Add("https://user:pw@repo.example/index.json", "", ""); err == nil {
		t.Fatal("expected credential URL rejection")
	}
	if _, err := store.Add("http://repo.example/index.json", "", ""); err == nil {
		t.Fatal("expected non-loopback http rejection")
	}
	if _, err := store.Add("https://repo.example/index.json", OfficialRepositoryID, ""); err == nil {
		t.Fatal("expected reserved official id rejection")
	}
	if _, err := store.Add("https://repo.example/index.json", "Bad_ID", ""); err == nil {
		t.Fatal("expected invalid id rejection")
	}
	added, err := store.Add("https://repo.example/index.json", "", "First Repo")
	if err != nil {
		t.Fatalf("Add: %v", err)
	}
	if len(added) != 1 || !strings.HasPrefix(added[0].ID, "repo-") || added[0].Name != "First Repo" {
		t.Fatalf("unexpected added config: %+v", added)
	}
	if added[0].AddedAt == "" {
		t.Fatal("added_at must be set")
	}
	if _, err := store.Add("HTTPS://REPO.EXAMPLE/index.json", "", ""); err == nil {
		t.Fatal("expected duplicate normalized URL rejection")
	}
	if _, err := store.Add("https://other.example/index.json", added[0].ID, ""); err == nil {
		t.Fatal("expected duplicate id rejection")
	}
	if _, err := store.Add("https://second.example/index.json", "second", ""); err != nil {
		t.Fatalf("add second: %v", err)
	}
	sources = store.Sources()
	if len(sources) != 3 || sources[0].ID != OfficialRepositoryID || sources[1].ID != added[0].ID || sources[2].ID != "second" {
		t.Fatalf("source order unstable: %+v", sources)
	}
	configInfo, err := os.Stat(store.configPath())
	if err != nil {
		t.Fatalf("config file missing: %v", err)
	}
	if runtime.GOOS != "windows" {
		if runtimeMode := configInfo.Mode().Perm(); runtimeMode&0o077 != 0 {
			t.Fatalf("config permissions too broad: %o", runtimeMode)
		}
	}
	// Reload from disk preserves order and validation.
	reloaded, err := NewRepositoryStoreWithOfficialURL(root, "https://official.example/index.json")
	if err != nil {
		t.Fatalf("reload store: %v", err)
	}
	if configs := reloaded.Configs(); len(configs) != 2 || configs[0].ID != added[0].ID || configs[1].ID != "second" {
		t.Fatalf("reloaded order mismatch: %+v", configs)
	}
	if _, err := reloaded.Remove(OfficialRepositoryID); err == nil {
		t.Fatal("expected official removal rejection")
	}
	if _, err := reloaded.Remove("missing"); err == nil {
		t.Fatal("expected missing removal rejection")
	}
	if _, err := reloaded.Remove(added[0].ID); err != nil {
		t.Fatalf("Remove: %v", err)
	}
	if configs := reloaded.Configs(); len(configs) != 1 || configs[0].ID != "second" {
		t.Fatalf("remove changed wrong entry: %+v", configs)
	}
	// Corrupted config must fail closed instead of silently dropping entries.
	if err := os.WriteFile(reloaded.configPath(), []byte(`{"version":2,"repositories":[]}`), 0o600); err != nil {
		t.Fatalf("write bad config: %v", err)
	}
	if _, err := NewRepositoryStoreWithOfficialURL(root, "https://official.example/index.json"); err == nil {
		t.Fatal("expected invalid config version rejection")
	}
}

func TestRepositoryStoreRefreshConditionalCacheAndFallback(t *testing.T) {
	sha := strings.Repeat("d", 64)
	var indexData []byte
	var statusCode atomic.Int32
	var requests atomic.Int32
	var lastIfNoneMatch atomic.Value
	server := httptest.NewServer(http.HandlerFunc(func(writer http.ResponseWriter, request *http.Request) {
		requests.Add(1)
		lastIfNoneMatch.Store(request.Header.Get("If-None-Match"))
		if statusCode.Load() == http.StatusNotModified {
			writer.WriteHeader(http.StatusNotModified)
			return
		}
		if statusCode.Load() != 0 && statusCode.Load() != http.StatusOK {
			writer.WriteHeader(int(statusCode.Load()))
			return
		}
		writer.Header().Set("ETag", `"etag-1"`)
		writer.Header().Set("Last-Modified", "Wed, 01 Jan 2026 00:00:00 GMT")
		_, _ = writer.Write(indexData)
	}))
	defer server.Close()
	indexData = testIndexBytes(t, server.URL+"/pkg.zip", sha, 10)
	root := filepath.Join(t.TempDir(), "plugins")
	store, err := NewRepositoryStoreWithOfficialURL(root, server.URL+"/index.json")
	if err != nil {
		t.Fatalf("NewRepositoryStore: %v", err)
	}
	ctx := context.Background()
	result, err := store.RefreshSource(ctx, store.OfficialSource())
	if err != nil {
		t.Fatalf("first refresh: %v", err)
	}
	if result.NotModified || result.Meta.ETag != `"etag-1"` || result.FinalURL != server.URL+"/index.json" {
		t.Fatalf("unexpected refresh result: %+v", result)
	}
	cached, err := store.LoadCache(OfficialRepositoryID)
	if err != nil || cached == nil || !bytes.Equal(cached.Data, indexData) {
		t.Fatalf("cache not stored: %+v err=%v", cached, err)
	}
	statusCode.Store(http.StatusNotModified)
	notModified, err := store.RefreshSource(ctx, store.OfficialSource())
	if err != nil {
		t.Fatalf("304 refresh: %v", err)
	}
	if !notModified.NotModified || !bytes.Equal(notModified.Data, indexData) {
		t.Fatalf("304 did not reuse cache: %+v", notModified)
	}
	if got, _ := lastIfNoneMatch.Load().(string); got != `"etag-1"` {
		t.Fatalf("conditional GET header missing, got %q", got)
	}
	// Invalid new index must not replace the last good cache.
	statusCode.Store(http.StatusOK)
	indexData = []byte(`{"schema_version":99}`)
	if _, err := store.RefreshSource(ctx, store.OfficialSource()); err == nil {
		t.Fatal("expected invalid index rejection")
	}
	cached, err = store.LoadCache(OfficialRepositoryID)
	if err != nil || cached == nil || !bytes.Contains(cached.Data, []byte("schema_version")) || bytes.Contains(cached.Data, []byte(`"schema_version":99`)) {
		t.Fatalf("invalid refresh damaged cache: %s err=%v", cached.Data, err)
	}
	// HTTP failure also leaves cache intact.
	statusCode.Store(http.StatusInternalServerError)
	if _, err := store.RefreshSource(ctx, store.OfficialSource()); err == nil {
		t.Fatal("expected HTTP 500 failure")
	}
	cached, _ = store.LoadCache(OfficialRepositoryID)
	if cached == nil || !bytes.Equal(cached.Data, testIndexBytes(t, server.URL+"/pkg.zip", sha, 10)) {
		t.Fatal("HTTP failure damaged cache")
	}
}

func TestRepositoryStoreRedirectPolicy(t *testing.T) {
	sha := strings.Repeat("e", 64)
	index := testIndexBytes(t, "https://cdn.example/pkg.zip", sha, 1)
	server := httptest.NewTLSServer(http.HandlerFunc(func(writer http.ResponseWriter, request *http.Request) {
		switch request.URL.Path {
		case "/loop":
			http.Redirect(writer, request, "/loop", http.StatusFound)
		case "/downgrade":
			http.Redirect(writer, request, "http://example.com/index.json", http.StatusFound)
		case "/ok":
			http.Redirect(writer, request, "/index.json", http.StatusFound)
		default:
			_, _ = writer.Write(index)
		}
	}))
	defer server.Close()
	root := filepath.Join(t.TempDir(), "plugins")
	store, err := NewRepositoryStoreWithOfficialURL(root, server.URL+"/index.json")
	if err != nil {
		t.Fatalf("NewRepositoryStore: %v", err)
	}
	client := server.Client()
	client.Timeout = 5 * time.Second
	client.CheckRedirect = checkRepositoryRedirect
	store.catalogClient = client
	for _, path := range []string{"/loop", "/downgrade"} {
		if _, err := store.RefreshSource(context.Background(), RepositorySource{ID: "official", URL: server.URL + path}); err == nil {
			t.Fatalf("expected redirect rejection for %s", path)
		}
		cached, loadErr := store.LoadCache(OfficialRepositoryID)
		if loadErr != nil || cached != nil {
			t.Fatalf("rejected redirect should not cache %s: %+v %v", path, cached, loadErr)
		}
	}
	if _, err := store.RefreshSource(context.Background(), RepositorySource{ID: "official", URL: server.URL + "/ok"}); err != nil {
		t.Fatalf("expected valid redirect to succeed: %v", err)
	}
}

func TestRepositoryStoreDownloadPackageVerification(t *testing.T) {
	payload := bytes.Repeat([]byte("zip-bytes"), 4096)
	sum := sha256.Sum256(payload)
	digest := hex.EncodeToString(sum[:])
	server := httptest.NewServer(http.HandlerFunc(func(writer http.ResponseWriter, request *http.Request) {
		switch request.URL.Path {
		case "/good.zip":
			_, _ = writer.Write(payload)
		case "/short.zip":
			_, _ = writer.Write(payload[:100])
		case "/long.zip":
			_, _ = writer.Write(append(append([]byte(nil), payload...), 'x'))
		case "/wrong-digest.zip":
			corrupted := append([]byte(nil), payload...)
			corrupted[0] ^= 0xff
			_, _ = writer.Write(corrupted)
		default:
			writer.WriteHeader(http.StatusNotFound)
		}
	}))
	defer server.Close()
	root := filepath.Join(t.TempDir(), "plugins")
	store, err := NewRepositoryStoreWithOfficialURL(root, server.URL+"/index.json")
	if err != nil {
		t.Fatalf("NewRepositoryStore: %v", err)
	}
	ctx := context.Background()
	good := RepositoryPackage{OS: "any", Arch: "any", URL: server.URL + "/good.zip", SHA256: digest, SizeBytes: int64(len(payload))}
	path, err := store.DownloadPackage(ctx, good)
	if err != nil {
		t.Fatalf("DownloadPackage good: %v", err)
	}
	downloaded, readErr := os.ReadFile(path)
	if readErr != nil || !bytes.Equal(downloaded, payload) {
		t.Fatalf("downloaded payload mismatch: %v", readErr)
	}
	_ = os.Remove(path)
	downloads, _ := os.ReadDir(store.downloadsDir())
	if len(downloads) != 0 {
		t.Fatalf("removed download left temp files: %+v", downloads)
	}
	failures := []RepositoryPackage{
		{OS: "any", Arch: "any", URL: server.URL + "/short.zip", SHA256: digest, SizeBytes: int64(len(payload))},
		{OS: "any", Arch: "any", URL: server.URL + "/long.zip", SHA256: digest, SizeBytes: int64(len(payload))},
		{OS: "any", Arch: "any", URL: server.URL + "/wrong-digest.zip", SHA256: digest, SizeBytes: int64(len(payload))},
		{OS: "any", Arch: "any", URL: server.URL + "/missing.zip", SHA256: digest, SizeBytes: int64(len(payload))},
		{OS: "any", Arch: "any", URL: server.URL + "/good.zip", SHA256: "BAD", SizeBytes: int64(len(payload))},
		{OS: "any", Arch: "any", URL: server.URL + "/good.zip", SHA256: digest, SizeBytes: 0},
		{OS: "any", Arch: "any", URL: server.URL + "/good.zip", SHA256: digest, SizeBytes: MaxPluginPackageBytes + 1},
	}
	for index, pkg := range failures {
		if path, err := store.DownloadPackage(ctx, pkg); err == nil {
			_ = os.Remove(path)
			t.Fatalf("failure case %d unexpectedly succeeded", index)
		}
	}
	downloads, _ = os.ReadDir(store.downloadsDir())
	if len(downloads) != 0 {
		t.Fatalf("failed downloads left temp files: %+v", downloads)
	}
	if _, err := store.DownloadPackage(ctx, RepositoryPackage{OS: "any", Arch: "any", URL: "http://example.com/a.zip", SHA256: digest, SizeBytes: 1}); err == nil {
		t.Fatal("expected non-loopback http package URL rejection")
	}
}
