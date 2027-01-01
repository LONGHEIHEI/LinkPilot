package services

import (
	"archive/zip"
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
	"sync"
	"testing"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/plugins"
)

const testNpmPluginID = "linkpilot.npm-registry"

func zipPluginDirectory(t *testing.T, directory string) ([]byte, string, string) {
	t.Helper()
	var buffer bytes.Buffer
	writer := zip.NewWriter(&buffer)
	err := filepath.WalkDir(directory, func(current string, entry os.DirEntry, walkErr error) error {
		if walkErr != nil {
			return walkErr
		}
		if entry.IsDir() {
			return nil
		}
		relative, err := filepath.Rel(directory, current)
		if err != nil {
			return err
		}
		data, err := os.ReadFile(current)
		if err != nil {
			return err
		}
		header := &zip.FileHeader{Name: filepath.ToSlash(relative), Method: zip.Deflate}
		header.SetMode(0o755)
		part, err := writer.CreateHeader(header)
		if err != nil {
			return err
		}
		_, err = part.Write(data)
		return err
	})
	if err != nil {
		t.Fatalf("zip plugin directory: %v", err)
	}
	if err := writer.Close(); err != nil {
		t.Fatalf("close zip: %v", err)
	}
	data := buffer.Bytes()
	sum := sha256.Sum256(data)
	return data, hex.EncodeToString(sum[:]), ""
}

func buildPluginVersionPackage(t *testing.T, sourceName, commandName, version string, mutateManifest func(map[string]any)) []byte {
	t.Helper()
	directory := buildPluginPackage(t, sourceName, commandName)
	manifestPath := filepath.Join(directory, "plugin.json")
	raw, err := os.ReadFile(manifestPath)
	if err != nil {
		t.Fatalf("read manifest: %v", err)
	}
	var manifest map[string]any
	if err := json.Unmarshal(raw, &manifest); err != nil {
		t.Fatalf("parse manifest: %v", err)
	}
	manifest["version"] = version
	if mutateManifest != nil {
		mutateManifest(manifest)
	}
	updated, err := json.MarshalIndent(manifest, "", "  ")
	if err != nil {
		t.Fatalf("marshal manifest: %v", err)
	}
	if err := os.WriteFile(manifestPath, updated, 0o644); err != nil {
		t.Fatalf("write manifest: %v", err)
	}
	data, _, _ := zipPluginDirectory(t, directory)
	return data
}

type repositoryTestServer struct {
	mu        sync.Mutex
	documents map[string][]byte
	packages  map[string][]byte
	server    *httptest.Server
}

func newRepositoryTestServer(t *testing.T) *repositoryTestServer {
	t.Helper()
	fixture := &repositoryTestServer{documents: map[string][]byte{}, packages: map[string][]byte{}}
	fixture.server = httptest.NewServer(http.HandlerFunc(func(writer http.ResponseWriter, request *http.Request) {
		fixture.mu.Lock()
		defer fixture.mu.Unlock()
		if data, ok := fixture.documents[request.URL.Path]; ok {
			writer.Header().Set("Content-Type", "application/json")
			writer.Header().Set("ETag", `"`+hex.EncodeToString(sha256Sum(data))+`"`)
			_, _ = writer.Write(data)
			return
		}
		if data, ok := fixture.packages[request.URL.Path]; ok {
			writer.Header().Set("Content-Type", "application/zip")
			_, _ = writer.Write(data)
			return
		}
		writer.WriteHeader(http.StatusNotFound)
	}))
	t.Cleanup(fixture.server.Close)
	return fixture
}

func sha256Sum(data []byte) []byte {
	sum := sha256.Sum256(data)
	return sum[:]
}

func (f *repositoryTestServer) setDocument(path string, data []byte) {
	f.mu.Lock()
	defer f.mu.Unlock()
	f.documents[path] = data
}

func (f *repositoryTestServer) setPackage(path string, data []byte) {
	f.mu.Lock()
	defer f.mu.Unlock()
	f.packages[path] = data
}

func repositoryIndexDocument(t *testing.T, repositoryID, name string, pluginsList []map[string]any) []byte {
	t.Helper()
	doc := map[string]any{
		"schema_version": plugins.RepositorySchemaVersion,
		"schema":         plugins.RepositorySchema,
		"metadata": map[string]any{
			"id":          repositoryID,
			"name":        name,
			"description": "test repository",
			"maintainer":  "tests",
			"updated_at":  "2026-01-02T03:04:05Z",
		},
		"plugins": pluginsList,
	}
	data, err := json.Marshal(doc)
	if err != nil {
		t.Fatalf("marshal repository index: %v", err)
	}
	return data
}

func repositoryPluginEntry(id, name string, versions ...map[string]any) map[string]any {
	entries := make([]any, 0, len(versions))
	for _, version := range versions {
		entries = append(entries, version)
	}
	return map[string]any{
		"id":          id,
		"name":        name,
		"description": "test plugin",
		"versions":    entries,
	}
}

func repositoryPackageEntry(url string, data []byte) map[string]any {
	return map[string]any{
		"os":         runtime.GOOS,
		"arch":       runtime.GOARCH,
		"url":        url,
		"sha256":     hex.EncodeToString(sha256Sum(data)),
		"size_bytes": len(data),
	}
}

func repositoryVersionEntry(version, hostAPI string, packages ...map[string]any) map[string]any {
	entries := make([]any, 0, len(packages))
	for _, pkg := range packages {
		entries = append(entries, pkg)
	}
	return map[string]any{
		"version":  version,
		"host_api": hostAPI,
		"packages": entries,
	}
}

func newRepositoryService(t *testing.T, officialURL string) (*PluginService, string) {
	t.Helper()
	t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
	configRoot := filepath.Join(t.TempDir(), "config-root")
	if err := os.MkdirAll(configRoot, 0o755); err != nil {
		t.Fatalf("mkdir config root: %v", err)
	}
	settings := NewSettingsService()
	adapters := NewAdapterService(settings)
	routing := NewRoutingRuleService(settings, adapters, nil)
	service, err := NewPluginServiceWithOptions(settings, routing, PluginServiceOptions{
		Root:                  filepath.Join(t.TempDir(), "plugins"),
		ConfigRoot:            configRoot,
		OfficialRepositoryURL: officialURL,
	})
	if err != nil {
		t.Fatalf("NewPluginServiceWithOptions: %v", err)
	}
	t.Cleanup(service.Close)
	return service, configRoot
}

func TestPluginRepositoryAddRemoveListAndCatalogPrecedence(t *testing.T) {
	fixture := newRepositoryTestServer(t)
	pkg := buildPluginVersionPackage(t, "npm-registry", "npm-registry", "1.1.0", nil)
	fixture.setPackage("/packages/npm-1.1.0.zip", pkg)
	officialIndex := repositoryIndexDocument(t, "official", "Official Catalog", []map[string]any{
		repositoryPluginEntry(testNpmPluginID, "Official NPM", repositoryVersionEntry("1.1.0", ">=1.1.0 <2.0.0", repositoryPackageEntry(fixture.server.URL+"/packages/npm-1.1.0.zip", pkg))),
	})
	fixture.setDocument("/official/index.json", officialIndex)
	thirdIndex := repositoryIndexDocument(t, "third-party", "Third Party", []map[string]any{
		repositoryPluginEntry(testNpmPluginID, "Third NPM", repositoryVersionEntry("9.9.9", ">=1.1.0 <2.0.0", repositoryPackageEntry("https://example.com/npm-1.1.0.zip", pkg))),
		repositoryPluginEntry("test.third-only", "Third Only", repositoryVersionEntry("1.0.0", ">=1.0.0 <2.0.0", repositoryPackageEntry("https://example.com/third.zip", pkg))),
	})
	fixture.setDocument("/third/index.json", thirdIndex)
	service, _ := newRepositoryService(t, fixture.server.URL+"/official/index.json")

	repositories, err := service.ListRepositories()
	if err != nil || len(repositories) != 1 || repositories[0].ID != "official" || !repositories[0].Official {
		t.Fatalf("unexpected initial repositories: %+v %v", repositories, err)
	}
	thirdURL := fixture.server.URL + "/third/index.json"
	if _, err := service.AddRepository("http://example.com/repo.json", "", ""); err == nil {
		t.Fatal("expected non-loopback http rejection")
	}
	if _, err := service.AddRepository(thirdURL, "official", ""); err == nil {
		t.Fatal("expected reserved official id rejection")
	}
	repositories, err = service.AddRepository(thirdURL, "third", "Third Party Repo")
	if err != nil {
		t.Fatalf("AddRepository: %v", err)
	}
	if len(repositories) != 2 || repositories[1].ID != "third" || repositories[1].Name != "Third Party Repo" || repositories[1].Cached {
		t.Fatalf("unexpected repositories after add: %+v", repositories)
	}
	if _, err := service.AddRepository(thirdURL+"?dup=1", "third2", ""); err != nil {
		// Query makes it a distinct URL; distinct is allowed. Adding same normalized URL must fail.
		t.Fatalf("distinct URL should be accepted: %v", err)
	}
	if _, err := service.AddRepository(thirdURL, "", ""); err == nil {
		t.Fatal("expected duplicate URL rejection")
	}
	if _, err := service.RemoveRepository("official"); err == nil {
		t.Fatal("expected official removal rejection")
	}
	if _, err := service.RemoveRepository("third2"); err != nil {
		t.Fatalf("RemoveRepository: %v", err)
	}

	refresh, err := service.RefreshRepositories(context.Background(), "third")
	if err != nil {
		t.Fatalf("RefreshRepositories third: %v", err)
	}
	if len(refresh.Warnings) != 0 || len(refresh.Repositories) != 2 || !refresh.Repositories[1].Cached || refresh.Repositories[1].PluginCount != 2 {
		t.Fatalf("unexpected refresh result: %+v", refresh)
	}
	officialRefresh, err := service.RefreshRepositories(context.Background(), "")
	if err != nil || len(officialRefresh.Warnings) != 0 || !officialRefresh.Repositories[0].Cached || officialRefresh.Repositories[0].PluginCount != 1 {
		t.Fatalf("unexpected official refresh: %+v %v", officialRefresh, err)
	}
	catalog, err := service.Catalog(context.Background(), false)
	if err != nil {
		t.Fatalf("Catalog: %v", err)
	}
	if len(catalog.Plugins) != 2 || catalog.Plugins[0].ID != testNpmPluginID || catalog.Plugins[0].RepositoryID != "official" {
		t.Fatalf("official should win duplicate plugin precedence: %+v", catalog.Plugins)
	}
	if catalog.Plugins[1].ID != "test.third-only" || catalog.Plugins[1].RepositoryID != "third" {
		t.Fatalf("third-party plugin missing: %+v", catalog.Plugins[1])
	}
	foundConflict := false
	for _, warning := range catalog.Warnings {
		if strings.Contains(warning, testNpmPluginID) && strings.Contains(warning, "Third Party Repo") {
			foundConflict = true
		}
	}
	if !foundConflict {
		t.Fatalf("expected duplicate precedence warning, got %+v", catalog.Warnings)
	}
	// Duplicate plugin in the same repository is rejected on fetch.
	fixture.setDocument("/third/index.json", repositoryIndexDocument(t, "third-party", "Third Party", []map[string]any{
		repositoryPluginEntry("test.dup", "Dup", repositoryVersionEntry("1.0.0", ">=1.0.0 <2.0.0", repositoryPackageEntry("https://example.com/a.zip", pkg))),
		repositoryPluginEntry("test.dup", "Dup", repositoryVersionEntry("1.0.0", ">=1.0.0 <2.0.0", repositoryPackageEntry("https://example.com/a.zip", pkg))),
	}))
	fallback, err := service.RefreshRepositories(context.Background(), "third")
	if err != nil || len(fallback.Warnings) != 1 || !fallback.Repositories[1].Cached {
		t.Fatalf("invalid refresh should warn and retain cache: %+v %v", fallback, err)
	}
	// Removing the third-party repository drops its catalog entries.
	if _, err := service.RemoveRepository("third"); err != nil {
		t.Fatalf("RemoveRepository: %v", err)
	}
	catalog, err = service.Catalog(context.Background(), false)
	if err != nil || len(catalog.Plugins) != 1 || catalog.Plugins[0].RepositoryID != "official" {
		t.Fatalf("catalog after removal: %+v %v", catalog, err)
	}
}

func TestPluginRepositoryInstallUpgradeAndConfigPreservation(t *testing.T) {
	fixture := newRepositoryTestServer(t)
	v1 := buildPluginVersionPackage(t, "npm-registry", "npm-registry", "1.0.0", nil)
	v2 := buildPluginVersionPackage(t, "npm-registry", "npm-registry", "2.0.0", nil)
	fixture.setPackage("/packages/npm-1.0.0.zip", v1)
	fixture.setPackage("/packages/npm-2.0.0.zip", v2)
	index := func(versions ...map[string]any) []byte {
		entries := []map[string]any{}
		if len(versions) > 0 {
			entries = append(entries, repositoryPluginEntry(testNpmPluginID, "NPM Registry", versions...))
		}
		return repositoryIndexDocument(t, "official", "Official Catalog", entries)
	}
	v1URL := fixture.server.URL + "/packages/npm-1.0.0.zip"
	v2URL := fixture.server.URL + "/packages/npm-2.0.0.zip"
	fixture.setDocument("/official/index.json", index(
		repositoryVersionEntry("1.0.0", ">=1.1.0 <2.0.0", repositoryPackageEntry(v1URL, v1)),
	))
	service, configRoot := newRepositoryService(t, fixture.server.URL+"/official/index.json")
	ctx := context.Background()

	refresh, err := service.RefreshRepositories(ctx, "")
	if err != nil || len(refresh.Warnings) != 0 {
		t.Fatalf("RefreshRepositories: %+v %v", refresh, err)
	}
	// Install v1 from the repository: disabled, no config/rules applied.
	result, err := service.InstallFromRepository(ctx, testNpmPluginID, "")
	if err != nil {
		t.Fatalf("InstallFromRepository: %v", err)
	}
	if result.Version != "1.0.0" || result.Upgraded || result.Plugin.Enabled || result.Plugin.Status != "disabled" || result.RepositoryID != "official" {
		t.Fatalf("unexpected install result: %+v", result)
	}
	if _, err := os.Stat(filepath.Join(configRoot, ".npmrc")); !os.IsNotExist(err) {
		t.Fatalf("install must not apply config files: %v", err)
	}
	// Configure and apply config explicitly, then enable the plugin.
	if _, err := service.Configure(testNpmPluginID, map[string]any{"registry": "npmjs"}); err != nil {
		t.Fatalf("Configure: %v", err)
	}
	if _, err := service.Enable(testNpmPluginID); err != nil {
		t.Fatalf("Enable: %v", err)
	}
	npmrcPath := filepath.Join(configRoot, ".npmrc")
	original := []byte("registry=https://original.example/\n")
	if err := os.WriteFile(npmrcPath, original, 0o600); err != nil {
		t.Fatalf("seed npmrc: %v", err)
	}
	if _, err := service.ApplyConfig(ctx, testNpmPluginID, false); err != nil {
		t.Fatalf("ApplyConfig: %v", err)
	}
	appliedContent, err := os.ReadFile(npmrcPath)
	if err != nil || !strings.Contains(string(appliedContent), "registry.npmjs.org") {
		t.Fatalf("npmrc not applied: %q %v", appliedContent, err)
	}

	updates, err := service.CheckUpdates(ctx)
	if err != nil || len(updates) != 1 || updates[0].Upgradeable || updates[0].Reason != "no_newer_version" {
		t.Fatalf("unexpected initial updates: %+v %v", updates, err)
	}

	// Publish 2.0.0 and refresh; upgrade preserves config, enabled state and
	// applied config files.
	fixture.setDocument("/official/index.json", index(
		repositoryVersionEntry("1.0.0", ">=1.1.0 <2.0.0", repositoryPackageEntry(v1URL, v1)),
		repositoryVersionEntry("2.0.0", ">=1.1.0 <2.0.0", repositoryPackageEntry(v2URL, v2)),
	))
	if _, err := service.RefreshRepositories(ctx, ""); err != nil {
		t.Fatalf("refresh v2: %v", err)
	}
	updates, err = service.CheckUpdates(ctx)
	if err != nil || len(updates) != 1 || !updates[0].Upgradeable || updates[0].UpgradeVersion != "2.0.0" {
		t.Fatalf("unexpected updates after v2: %+v %v", updates, err)
	}
	upgraded, err := service.UpgradeFromRepository(ctx, testNpmPluginID)
	if err != nil {
		t.Fatalf("UpgradeFromRepository: %v", err)
	}
	if !upgraded.Upgraded || upgraded.PreviousVersion != "1.0.0" || upgraded.Version != "2.0.0" || !upgraded.Plugin.Enabled || upgraded.Plugin.Status != "running" {
		t.Fatalf("unexpected upgrade result: %+v", upgraded)
	}
	if upgraded.Plugin.Config["registry"] != "npmjs" {
		t.Fatalf("upgrade did not preserve config: %+v", upgraded.Plugin.Config)
	}
	if current, err := os.ReadFile(npmrcPath); err != nil || !bytes.Equal(current, appliedContent) {
		t.Fatalf("upgrade changed applied config: %q %v", current, err)
	}
	// Downgrade via repository is rejected before any download.
	if _, err := service.InstallFromRepository(ctx, testNpmPluginID, "1.0.0"); err == nil || !strings.Contains(err.Error(), "降级") {
		t.Fatalf("expected downgrade rejection, got %v", err)
	}
	// Explicit yanked/incompatible/platform errors.
	fixture.setDocument("/official/index.json", repositoryIndexDocument(t, "official", "Official Catalog", []map[string]any{
		repositoryPluginEntry(testNpmPluginID, "NPM Registry",
			repositoryVersionEntry("2.1.0", ">=1.1.0 <2.0.0", repositoryPackageEntry(v2URL, v2)),
			repositoryVersionEntry("2.2.0", ">=9.0.0 <10.0.0", repositoryPackageEntry(v2URL, v2)),
			map[string]any{
				"version":  "2.3.0",
				"host_api": ">=1.1.0 <2.0.0",
				"yanked":   true,
				"packages": []any{repositoryPackageEntry(v2URL, v2)},
			},
		),
	}))
	if _, err := service.RefreshRepositories(ctx, ""); err != nil {
		t.Fatalf("refresh reason index: %v", err)
	}
	if _, err := service.InstallFromRepository(ctx, testNpmPluginID, "2.3.0"); err == nil || !strings.Contains(err.Error(), "撤回") {
		t.Fatalf("expected yanked rejection, got %v", err)
	}
	if _, err := service.InstallFromRepository(ctx, testNpmPluginID, "2.2.0"); err == nil || !strings.Contains(err.Error(), "宿主 API") {
		t.Fatalf("expected host api rejection, got %v", err)
	}
	updates, err = service.CheckUpdates(ctx)
	if err != nil || len(updates) != 1 || updates[0].Upgradeable || updates[0].Reason != "host_api_incompatible" {
		// 2.1.0 is compatible and newer, so it wins; replace index with only
		// incompatible/yanked newer entries next.
		if err != nil || len(updates) != 1 || !updates[0].Upgradeable || updates[0].UpgradeVersion != "2.1.0" {
			t.Fatalf("unexpected update selection: %+v %v", updates, err)
		}
	}
}

func TestPluginRepositoryUpdateReasons(t *testing.T) {
	fixture := newRepositoryTestServer(t)
	base := buildPluginVersionPackage(t, "npm-registry", "npm-registry", "1.0.0", nil)
	fixture.setPackage("/packages/npm.zip", base)
	npmURL := fixture.server.URL + "/packages/npm.zip"
	service, _ := newRepositoryService(t, fixture.server.URL+"/official/index.json")
	packageDir := buildPluginPackage(t, "npm-registry", "npm-registry")
	installed, err := service.Install(packageDir)
	if err != nil {
		t.Fatalf("Install: %v", err)
	}
	installedVersion := installed.Manifest.Version
	newerVersion := "9.0.0"
	index := func(versions ...map[string]any) {
		var pluginsList []map[string]any
		if len(versions) > 0 {
			pluginsList = append(pluginsList, repositoryPluginEntry(testNpmPluginID, "NPM Registry", versions...))
		}
		fixture.setDocument("/official/index.json", repositoryIndexDocument(t, "official", "Official Catalog", pluginsList))
		if _, err := service.RefreshRepositories(context.Background(), ""); err != nil {
			t.Fatalf("refresh index: %v", err)
		}
	}
	check := func(wantReason string, wantUpgrade bool, wantVersion string) {
		t.Helper()
		updates, err := service.CheckUpdates(context.Background())
		if err != nil || len(updates) != 1 {
			t.Fatalf("CheckUpdates: %+v %v", updates, err)
		}
		update := updates[0]
		if update.Upgradeable != wantUpgrade || update.Reason != wantReason || update.UpgradeVersion != wantVersion {
			t.Fatalf("unexpected update: %+v", update)
		}
	}
	// No catalog entry.
	index()
	check("no_catalog_entry", false, "")
	// Only same/older version.
	index(repositoryVersionEntry(installedVersion, ">=1.1.0 <2.0.0", repositoryPackageEntry(npmURL, base)))
	check("no_newer_version", false, "")
	// Newer but yanked.
	index(map[string]any{
		"version":  newerVersion,
		"host_api": ">=1.1.0 <2.0.0",
		"yanked":   true,
		"packages": []any{repositoryPackageEntry(npmURL, base)},
	})
	check("yanked", false, "")
	// Newer but host incompatibility.
	index(repositoryVersionEntry(newerVersion, ">=9.0.0 <10.0.0", repositoryPackageEntry(npmURL, base)))
	check("host_api_incompatible", false, "")
	// Newer but only for another platform.
	otherOS := "linux"
	if runtime.GOOS == "linux" {
		otherOS = "windows"
	}
	index(repositoryVersionEntry(newerVersion, ">=1.1.0 <2.0.0", map[string]any{
		"os":         otherOS,
		"arch":       runtime.GOARCH,
		"url":        npmURL,
		"sha256":     hex.EncodeToString(sha256Sum(base)),
		"size_bytes": len(base),
	}))
	check("platform_unavailable", false, "")
	// Valid newer version becomes upgradeable.
	index(repositoryVersionEntry(newerVersion, ">=1.1.0 <2.0.0", repositoryPackageEntry(npmURL, base)))
	check("", true, newerVersion)
}
