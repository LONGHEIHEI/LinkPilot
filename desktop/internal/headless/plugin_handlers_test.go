package headless

import (
	"archive/zip"
	"bytes"
	"crypto/ed25519"
	"crypto/rand"
	"crypto/sha256"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"testing"
	"time"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/plugins"
	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/services"
)

func zipHeadlessPackage(t *testing.T, directory string) []byte {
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
		t.Fatalf("zip headless package: %v", err)
	}
	if err := writer.Close(); err != nil {
		t.Fatalf("close headless zip: %v", err)
	}
	return buffer.Bytes()
}

const testReferencePluginID = "linkpilot.docker-registry-rules"

// buildHeadlessReferencePlugin builds the repository's Go reference plugin
// into a package directory using only the local Go toolchain.
func buildHeadlessReferencePlugin(t *testing.T) string {
	t.Helper()
	_, currentFile, _, ok := runtime.Caller(0)
	if !ok {
		t.Fatal("resolve test file path")
	}
	repoRoot := filepath.Clean(filepath.Join(filepath.Dir(currentFile), "..", "..", ".."))
	pluginSource := filepath.Join(repoRoot, "plugins", "docker-registry-rules")
	goBinary, err := exec.LookPath("go")
	if err != nil {
		goBinary = filepath.Join(runtime.GOROOT(), "bin", "go")
		if runtime.GOOS == "windows" {
			goBinary += ".exe"
		}
	}
	directory := filepath.Join(t.TempDir(), testReferencePluginID)
	if err := os.MkdirAll(directory, 0o755); err != nil {
		t.Fatalf("mkdir plugin package: %v", err)
	}
	commandName := "docker-registry-rules"
	if runtime.GOOS == "windows" {
		commandName += ".exe"
	}
	output := filepath.Join(directory, commandName)
	command := exec.Command(goBinary, "build", "-o", output, ".")
	command.Dir = pluginSource
	if combined, err := command.CombinedOutput(); err != nil {
		t.Fatalf("build reference plugin: %v\n%s", err, combined)
	}
	manifest, err := os.ReadFile(filepath.Join(pluginSource, "plugin.json"))
	if err != nil {
		t.Fatalf("read reference manifest: %v", err)
	}
	if err := os.WriteFile(filepath.Join(directory, "plugin.json"), manifest, 0o644); err != nil {
		t.Fatalf("write reference manifest: %v", err)
	}
	return directory
}

func buildHeadlessPluginPackage(t *testing.T, sourceName, commandName string) string {
	t.Helper()
	_, currentFile, _, ok := runtime.Caller(0)
	if !ok {
		t.Fatal("resolve test file path")
	}
	repoRoot := filepath.Clean(filepath.Join(filepath.Dir(currentFile), "..", "..", ".."))
	pluginSource := filepath.Join(repoRoot, "plugins", sourceName)
	goBinary, err := exec.LookPath("go")
	if err != nil {
		goBinary = filepath.Join(runtime.GOROOT(), "bin", "go")
		if runtime.GOOS == "windows" {
			goBinary += ".exe"
		}
	}
	directory := filepath.Join(t.TempDir(), sourceName)
	if err := os.MkdirAll(directory, 0o755); err != nil {
		t.Fatalf("mkdir plugin package: %v", err)
	}
	binaryName := commandName
	if runtime.GOOS == "windows" {
		binaryName += ".exe"
	}
	command := exec.Command(goBinary, "build", "-o", filepath.Join(directory, binaryName), ".")
	command.Dir = pluginSource
	if combined, err := command.CombinedOutput(); err != nil {
		t.Fatalf("build %s plugin: %v\n%s", sourceName, err, combined)
	}
	manifest, err := os.ReadFile(filepath.Join(pluginSource, "plugin.json"))
	if err != nil {
		t.Fatalf("read %s manifest: %v", sourceName, err)
	}
	if err := os.WriteFile(filepath.Join(directory, "plugin.json"), manifest, 0o644); err != nil {
		t.Fatalf("write %s manifest: %v", sourceName, err)
	}
	return directory
}

func TestPluginsHandlersConfigFiles(t *testing.T) {
	srv, _ := newTestServices(t)
	configRoot := filepath.Join(t.TempDir(), "config-root")
	if err := os.MkdirAll(configRoot, 0o755); err != nil {
		t.Fatalf("mkdir config root: %v", err)
	}
	custom, err := services.NewPluginServiceWithOptions(srv.Settings, srv.Routing, services.PluginServiceOptions{
		Root:       filepath.Join(t.TempDir(), "plugins"),
		ConfigRoot: configRoot,
	})
	if err != nil {
		t.Fatalf("NewPluginServiceWithOptions: %v", err)
	}
	srv.Plugins.Close()
	srv.Plugins = custom
	session := startSession(t, NewServer(srv, nil))
	session.handshake()
	const id = "linkpilot.npm-registry"
	packageDir := buildHeadlessPluginPackage(t, "npm-registry", "npm-registry")

	var installed plugins.PluginInfo
	decodeResult(t, session.call(1, "plugins.install", map[string]any{"source": packageDir}, 0), &installed)
	if installed.Manifest.ID != id {
		t.Fatalf("unexpected installed plugin: %+v", installed)
	}
	// Disabled plugin must fail preview/apply through the service error path.
	expectRPCError(t, session.call(2, "plugins.previewConfig", map[string]any{"id": id}, 0), CodeServiceError, "service_error")
	decodeResult(t, session.call(3, "plugins.enable", map[string]any{"id": id}, 0), &installed)

	npmrcPath := filepath.Join(configRoot, ".npmrc")
	original := "legacy-peer-deps=true\n"
	block := "# >>> LinkPilot managed block: linkpilot.npm-registry >>>\n" +
		"# Do not edit this block manually; LinkPilot may replace or remove it.\n" +
		"registry=https://registry.npmmirror.com/\n" +
		"# <<< LinkPilot managed block: linkpilot.npm-registry <<<\n"
	if err := os.WriteFile(npmrcPath, []byte(original), 0o600); err != nil {
		t.Fatalf("seed npmrc: %v", err)
	}
	var preview services.PluginConfigPreview
	decodeResult(t, session.call(4, "plugins.previewConfig", map[string]any{"id": id}, 0), &preview)
	if preview.PluginID != id || len(preview.Files) != 1 {
		t.Fatalf("unexpected preview: %+v", preview)
	}
	file := preview.Files[0]
	if file.Target != "npmrc" || file.Status != "pending" || !file.Exists || !file.DiffersFromCurrent || file.Content != block {
		t.Fatalf("unexpected preview file: %+v", file)
	}
	if current, _ := os.ReadFile(npmrcPath); string(current) != original {
		t.Fatalf("preview mutated package config: %q", current)
	}

	var applied services.PluginConfigApplyResult
	decodeResult(t, session.call(5, "plugins.applyConfig", map[string]any{"id": id}, 0), &applied)
	if len(applied.Files) != 1 || !applied.Files[0].Changed || !applied.Files[0].BackupCreated {
		t.Fatalf("unexpected apply result: %+v", applied)
	}
	if current, _ := os.ReadFile(npmrcPath); string(current) != original+block {
		t.Fatalf("npmrc not applied: %q", current)
	}

	// Drifted file refuses restore without force, then succeeds with force.
	if err := os.WriteFile(npmrcPath, []byte("drifted\n"), 0o600); err != nil {
		t.Fatalf("drift npmrc: %v", err)
	}
	expectRPCError(t, session.call(6, "plugins.restoreConfig", map[string]any{"id": id}, 0), CodeServiceError, "service_error")
	var restored services.PluginConfigRestoreResult
	decodeResult(t, session.call(7, "plugins.restoreConfig", map[string]any{"id": id, "target": "npmrc", "force": true}, 0), &restored)
	if len(restored.Files) != 1 || !restored.Files[0].Restored || !restored.Files[0].RestoredOriginal {
		t.Fatalf("unexpected restore result: %+v", restored)
	}
	if current, _ := os.ReadFile(npmrcPath); string(current) != original {
		t.Fatalf("npmrc not restored: %q", current)
	}
}

func TestPluginsHandlersURLRewrite(t *testing.T) {
	srv, _ := newTestServices(t)
	custom, err := services.NewPluginServiceWithOptions(srv.Settings, srv.Routing, services.PluginServiceOptions{
		Root:       filepath.Join(t.TempDir(), "plugins"),
		ConfigRoot: filepath.Join(t.TempDir(), "config-root"),
	})
	if err != nil {
		t.Fatalf("NewPluginServiceWithOptions: %v", err)
	}
	srv.Plugins.Close()
	srv.Plugins = custom
	session := startSession(t, NewServer(srv, nil))
	session.handshake()
	const id = "linkpilot.github-download"
	packageDir := buildHeadlessPluginPackage(t, "github-download", "github-download")

	var installed plugins.PluginInfo
	decodeResult(t, session.call(1, "plugins.install", map[string]any{"source": packageDir}, 0), &installed)
	if installed.Manifest.ID != id || installed.Manifest.Version != "2.0.0" {
		t.Fatalf("unexpected installed plugin: %+v", installed)
	}
	decodeResult(t, session.call(2, "plugins.enable", map[string]any{"id": id}, 0), &installed)

	const sourceURL = "https://github.com/owner/repo/releases/download/v1.0.0/tool.zip"
	// Without an acceleration prefix the default plugin offers no rewrites.
	var empty services.PluginURLRewritePreview
	decodeResult(t, session.call(3, "plugins.previewUrlRewrite", map[string]any{"url": sourceURL}, 0), &empty)
	if empty.URL != sourceURL || empty.Rewrites == nil || len(empty.Rewrites) != 0 {
		t.Fatalf("expected empty rewrite list, got %+v", empty)
	}

	var configured plugins.PluginInfo
	decodeResult(t, session.call(4, "plugins.configure", map[string]any{
		"id":     id,
		"config": map[string]any{"acceleration_prefix": "https://proxy.example"},
	}, 0), &configured)
	if configured.Config["acceleration_prefix"] != "https://proxy.example" {
		t.Fatalf("unexpected configured prefix: %+v", configured.Config["acceleration_prefix"])
	}

	var preview services.PluginURLRewritePreview
	decodeResult(t, session.call(5, "plugins.previewUrlRewrite", map[string]any{"url": sourceURL}, 0), &preview)
	if preview.URL != sourceURL || len(preview.Rewrites) != 1 {
		t.Fatalf("unexpected rewrite preview: %+v", preview)
	}
	rewrite := preview.Rewrites[0]
	if rewrite.PluginID != id || rewrite.PluginName == "" || rewrite.ID == "" || rewrite.Category != "release-assets" {
		t.Fatalf("unexpected rewrite metadata: %+v", rewrite)
	}
	wantURL := "https://proxy.example/" + sourceURL
	if rewrite.AcceleratedURL != wantURL {
		t.Fatalf("unexpected accelerated url: got %q want %q", rewrite.AcceleratedURL, wantURL)
	}

	// Unsupported URLs still return a stable empty list wrapper.
	var unmatched services.PluginURLRewritePreview
	decodeResult(t, session.call(6, "plugins.previewUrlRewrite", map[string]any{"url": "https://example.com/file.zip"}, 0), &unmatched)
	if unmatched.Rewrites == nil || len(unmatched.Rewrites) != 0 {
		t.Fatalf("expected no rewrites for unsupported host, got %+v", unmatched)
	}
}

func TestPluginsHandlersAdvertisedAndValidateParams(t *testing.T) {
	srv, _ := newTestServices(t)
	session := startSession(t, NewServer(srv, nil))
	handshake := session.handshake()
	var hs struct {
		Methods []string `json:"methods"`
	}
	decodeResult(t, handshake, &hs)
	for _, method := range []string{
		"plugins.list", "plugins.inspect", "plugins.install", "plugins.enable",
		"plugins.disable", "plugins.configure", "plugins.uninstall",
		"plugins.previewRules", "plugins.applyRules", "plugins.previewConfig",
		"plugins.previewUrlRewrite", "plugins.applyConfig", "plugins.restoreConfig",
		"plugins.logs",
		"plugins.trustedKeys", "plugins.trustKey", "plugins.untrustKey",
		"plugins.repositories", "plugins.repositoryAdd", "plugins.repositoryRemove",
		"plugins.refreshRepositories", "plugins.catalog", "plugins.installFromRepository",
		"plugins.upgradeFromRepository", "plugins.checkUpdates", "plugins.previewUninstall",
	} {
		if !containsString(hs.Methods, method) {
			t.Fatalf("handshake methods missing %s", method)
		}
	}

	invalidCalls := []struct {
		method string
		params any
	}{
		{"plugins.inspect", map[string]any{}},
		{"plugins.inspect", map[string]any{"id": "Bad ID"}},
		{"plugins.enable", map[string]any{"id": "ab"}},
		{"plugins.disable", map[string]any{"id": "a..b"}},
		{"plugins.uninstall", map[string]any{"id": "toolong-" + string(make([]byte, 64))}},
		{"plugins.install", map[string]any{"source": "  "}},
		{"plugins.install", map[string]any{"source": "bad\x00path"}},
		{"plugins.configure", map[string]any{"id": testReferencePluginID}},
		{"plugins.configure", map[string]any{"id": testReferencePluginID, "config": nil}},
		{"plugins.configure", map[string]any{"id": testReferencePluginID, "config": []any{1}}},
		{"plugins.previewRules", map[string]any{"id": testReferencePluginID}},
		{"plugins.previewRules", map[string]any{"id": testReferencePluginID, "outbound": "di\trect"}},
		{"plugins.applyRules", map[string]any{"id": testReferencePluginID}},
		{"plugins.previewConfig", map[string]any{}},
		{"plugins.previewConfig", map[string]any{"id": "Bad ID"}},
		{"plugins.previewUrlRewrite", map[string]any{}},
		{"plugins.previewUrlRewrite", map[string]any{"url": "ftp://example.com/file"}},
		{"plugins.previewUrlRewrite", map[string]any{"url": "https://example.com/file#frag"}},
		{"plugins.applyConfig", map[string]any{"id": testReferencePluginID, "force": "yes"}},
		{"plugins.restoreConfig", map[string]any{"id": testReferencePluginID, "target": "../npmrc"}},
		{"plugins.restoreConfig", map[string]any{"id": testReferencePluginID, "force": 1}},
		{"plugins.logs", map[string]any{"id": testReferencePluginID, "tail_bytes": -1}},
		{"plugins.logs", map[string]any{"id": testReferencePluginID, "tail_bytes": pluginLogTailMax + 1}},
		{"plugins.trustKey", map[string]any{"key_id": "", "public_key": "AAAA"}},
		{"plugins.trustKey", map[string]any{"key_id": "release-key", "public_key": "not-base64"}},
		{"plugins.untrustKey", map[string]any{"key_id": "bad key"}},
		{"plugins.repositoryAdd", map[string]any{"url": "ftp://example.com/index.json"}},
		{"plugins.repositoryAdd", map[string]any{"url": "http://example.com/index.json"}},
		{"plugins.repositoryAdd", map[string]any{"url": "https://example.com/index.json", "id": "Bad_ID"}},
		{"plugins.repositoryAdd", map[string]any{"url": "https://example.com/index.json", "name": "bad\nname"}},
		{"plugins.repositoryRemove", map[string]any{}},
		{"plugins.repositoryRemove", map[string]any{"id": "Bad_ID"}},
		{"plugins.refreshRepositories", map[string]any{"id": "Bad_ID"}},
		{"plugins.installFromRepository", map[string]any{"id": "ab"}},
		{"plugins.installFromRepository", map[string]any{"id": testReferencePluginID, "version": "not-semver"}},
		{"plugins.upgradeFromRepository", map[string]any{"id": "ab"}},
		{"plugins.previewUninstall", map[string]any{}},
	}
	for index, call := range invalidCalls {
		msg := session.call(100+index, call.method, call.params, 0)
		if msg.Error == nil || msg.Error.Code != CodeInvalidParams || msg.Error.Data["kind"] != "invalid_params" {
			t.Fatalf("%s(%v): expected invalid_params, got %+v", call.method, call.params, msg.Error)
		}
	}

	// Empty list and trusted keys return stable array wrappers, not null.
	var list struct {
		Plugins []plugins.PluginInfo `json:"plugins"`
	}
	decodeResult(t, session.call(200, "plugins.list", nil, 0), &list)
	if list.Plugins == nil || len(list.Plugins) != 0 {
		t.Fatalf("expected empty plugin list, got %+v", list)
	}
	var keys struct {
		Keys []plugins.TrustedKeyInfo `json:"keys"`
	}
	decodeResult(t, session.call(201, "plugins.trustedKeys", nil, 0), &keys)
	if keys.Keys == nil || len(keys.Keys) != 0 {
		t.Fatalf("expected empty trusted key list, got %+v", keys)
	}

	// Repository/catalog/update wrappers are stable arrays, not null.
	var repositories struct {
		Repositories []services.PluginRepositoryInfo `json:"repositories"`
	}
	decodeResult(t, session.call(203, "plugins.repositories", nil, 0), &repositories)
	if repositories.Repositories == nil || len(repositories.Repositories) != 1 || repositories.Repositories[0].ID != "official" {
		t.Fatalf("unexpected repositories: %+v", repositories)
	}
	var catalog services.PluginCatalog
	decodeResult(t, session.call(204, "plugins.catalog", map[string]any{"refresh": false}, 0), &catalog)
	if catalog.Repositories == nil || catalog.Plugins == nil || catalog.Warnings == nil {
		t.Fatalf("catalog arrays must be non-nil: %+v", catalog)
	}
	var updates struct {
		Updates []services.PluginUpdateInfo `json:"updates"`
	}
	decodeResult(t, session.call(205, "plugins.checkUpdates", nil, 0), &updates)
	if updates.Updates == nil || len(updates.Updates) != 0 {
		t.Fatalf("unexpected updates: %+v", updates)
	}
	var preview services.PluginUninstallPreview
	decodeResult(t, session.call(206, "plugins.previewUninstall", map[string]any{"id": "not.installed"}, 0), &preview)
	if preview.Targets == nil || len(preview.Targets) != 0 {
		t.Fatalf("unexpected preview: %+v", preview)
	}

	// Uninstalling an unknown valid id is idempotent success.
	var uninstalled map[string]any
	decodeResult(t, session.call(202, "plugins.uninstall", map[string]any{"id": "not.installed"}, 0), &uninstalled)
	if uninstalled["uninstalled"] != true || uninstalled["id"] != "not.installed" {
		t.Fatalf("unexpected uninstall result: %+v", uninstalled)
	}
	if restored, ok := uninstalled["restored_targets"].([]any); !ok || len(restored) != 0 {
		t.Fatalf("uninstall restored_targets must be an empty array: %+v", uninstalled)
	}
	if failed, ok := uninstalled["failed_targets"].([]any); !ok || len(failed) != 0 {
		t.Fatalf("uninstall failed_targets must be an empty array: %+v", uninstalled)
	}
}

func TestPluginsHandlersRepositoryInstallAndRestoreUninstall(t *testing.T) {
	const id = "linkpilot.npm-registry"
	packageDir := buildHeadlessPluginPackage(t, "npm-registry", "npm-registry")
	payload := zipHeadlessPackage(t, packageDir)
	sum := sha256.Sum256(payload)
	digest := hex.EncodeToString(sum[:])
	index := map[string]any{
		"schema_version": 1,
		"schema":         plugins.RepositorySchema,
		"metadata": map[string]any{
			"id":          "official",
			"name":        "Test Official",
			"description": "test",
			"maintainer":  "tests",
			"updated_at":  "2026-01-02T03:04:05Z",
		},
		"plugins": []any{map[string]any{
			"id":          id,
			"name":        "NPM Registry",
			"description": "npm registry",
			"versions": []any{map[string]any{
				"version":  "1.1.0",
				"host_api": ">=1.1.0 <2.0.0",
				"packages": []any{map[string]any{
					"os":         runtime.GOOS,
					"arch":       runtime.GOARCH,
					"url":        "pkg.zip",
					"sha256":     digest,
					"size_bytes": len(payload),
				}},
			}},
		}},
	}
	indexBytes, err := json.Marshal(index)
	if err != nil {
		t.Fatalf("marshal index: %v", err)
	}
	server := httptest.NewServer(http.HandlerFunc(func(writer http.ResponseWriter, request *http.Request) {
		switch request.URL.Path {
		case "/index.json":
			writer.Header().Set("ETag", `"v1"`)
			_, _ = writer.Write(indexBytes)
		case "/pkg.zip":
			_, _ = writer.Write(payload)
		default:
			writer.WriteHeader(http.StatusNotFound)
		}
	}))
	defer server.Close()

	srv, _ := newTestServices(t)
	configRoot := filepath.Join(t.TempDir(), "config-root")
	if err := os.MkdirAll(configRoot, 0o755); err != nil {
		t.Fatalf("mkdir config root: %v", err)
	}
	custom, err := services.NewPluginServiceWithOptions(srv.Settings, srv.Routing, services.PluginServiceOptions{
		Root:                  filepath.Join(t.TempDir(), "plugins"),
		ConfigRoot:            configRoot,
		OfficialRepositoryURL: server.URL + "/index.json",
	})
	if err != nil {
		t.Fatalf("NewPluginServiceWithOptions: %v", err)
	}
	srv.Plugins.Close()
	srv.Plugins = custom
	session := startSession(t, NewServer(srv, nil))
	session.handshake()

	var refreshed services.PluginRepositoryRefreshResult
	decodeResult(t, session.call(1, "plugins.refreshRepositories", map[string]any{}, 0), &refreshed)
	if len(refreshed.Repositories) != 1 || !refreshed.Repositories[0].Cached || refreshed.Repositories[0].PluginCount != 1 || len(refreshed.Warnings) != 0 {
		t.Fatalf("unexpected refresh: %+v", refreshed)
	}
	var catalog services.PluginCatalog
	decodeResult(t, session.call(2, "plugins.catalog", map[string]any{"refresh": false}, 0), &catalog)
	if len(catalog.Plugins) != 1 || catalog.Plugins[0].ID != id || !catalog.Plugins[0].Versions[0].Available {
		t.Fatalf("unexpected catalog: %+v", catalog)
	}
	var installed services.PluginRepositoryInstallResult
	decodeResult(t, session.call(3, "plugins.installFromRepository", map[string]any{"id": id}, 0), &installed)
	if installed.Plugin.Manifest.ID != id || installed.Plugin.Enabled || installed.Version != "1.1.0" {
		t.Fatalf("unexpected repository install: %+v", installed)
	}
	decodeResult(t, session.call(4, "plugins.enable", map[string]any{"id": id}, 0), &installed.Plugin)
	npmrcPath := filepath.Join(configRoot, ".npmrc")
	original := []byte("legacy-peer-deps=true\n")
	if err := os.WriteFile(npmrcPath, original, 0o600); err != nil {
		t.Fatalf("seed npmrc: %v", err)
	}
	var applied services.PluginConfigApplyResult
	decodeResult(t, session.call(5, "plugins.applyConfig", map[string]any{"id": id}, 0), &applied)
	if len(applied.Files) != 1 {
		t.Fatalf("unexpected applied: %+v", applied)
	}
	var preview services.PluginUninstallPreview
	decodeResult(t, session.call(6, "plugins.previewUninstall", map[string]any{"id": id}, 0), &preview)
	if !preview.Restorable || len(preview.Targets) != 1 || preview.Targets[0].Target != "npmrc" || !preview.Targets[0].BackupAvailable {
		t.Fatalf("unexpected uninstall preview: %+v", preview)
	}
	var uninstalled struct {
		ID              string                             `json:"id"`
		Uninstalled     bool                               `json:"uninstalled"`
		RestoredTargets []services.PluginConfigRestoreFile `json:"restored_targets"`
		FailedTargets   []services.PluginUninstallFailure  `json:"failed_targets"`
	}
	decodeResult(t, session.call(7, "plugins.uninstall", map[string]any{"id": id, "restore_config": true}, 0), &uninstalled)
	if !uninstalled.Uninstalled || len(uninstalled.RestoredTargets) != 1 || len(uninstalled.FailedTargets) != 0 {
		t.Fatalf("unexpected restore uninstall: %+v", uninstalled)
	}
	if current, err := os.ReadFile(npmrcPath); err != nil || string(current) != string(original) {
		t.Fatalf("npmrc not restored: %q %v", current, err)
	}
}

func TestPluginsHandlersLifecycleRoutingAndKeys(t *testing.T) {
	srv, _ := newTestServices(t)
	session := startSession(t, NewServer(srv, nil))
	session.handshake()
	packageDir := buildHeadlessReferencePlugin(t)

	var installed plugins.PluginInfo
	decodeResult(t, session.call(10, "plugins.install", map[string]any{"source": packageDir}, 0), &installed)
	if installed.Manifest.ID != testReferencePluginID || installed.Enabled || installed.Status != "disabled" {
		t.Fatalf("unexpected installed plugin: %+v", installed)
	}

	var list struct {
		Plugins []plugins.PluginInfo `json:"plugins"`
	}
	decodeResult(t, session.call(11, "plugins.list", nil, 0), &list)
	if len(list.Plugins) != 1 || list.Plugins[0].Manifest.ID != testReferencePluginID {
		t.Fatalf("unexpected list: %+v", list)
	}

	var inspected plugins.PluginInfo
	decodeResult(t, session.call(12, "plugins.inspect", map[string]any{"id": testReferencePluginID}, 0), &inspected)
	if inspected.Manifest.ID != testReferencePluginID || inspected.Config["include_docker_hub"] != true {
		t.Fatalf("unexpected inspect: %+v", inspected)
	}

	// Schema-invalid configuration is rejected as a service error without persisting.
	expectRPCError(t, session.call(13, "plugins.configure", map[string]any{
		"id": testReferencePluginID, "config": map[string]any{"unknown_key": true},
	}, 0), CodeServiceError, "service_error")

	// Preview is refused while disabled and must not mutate routing.
	expectRPCError(t, session.call(14, "plugins.previewRules", map[string]any{
		"id": testReferencePluginID, "outbound": "direct",
	}, 0), CodeServiceError, "service_error")

	logsResult := session.call(15, "plugins.logs", map[string]any{"id": testReferencePluginID}, 0)
	var logs map[string]any
	decodeResult(t, logsResult, &logs)
	if logs["id"] != testReferencePluginID {
		t.Fatalf("unexpected logs result: %+v", logs)
	}

	var enabled plugins.PluginInfo
	decodeResult(t, session.call(16, "plugins.enable", map[string]any{"id": testReferencePluginID}, 0), &enabled)
	if !enabled.Enabled || enabled.Status != "running" || enabled.PID == 0 {
		t.Fatalf("unexpected enabled plugin: %+v", enabled)
	}

	var configured plugins.PluginInfo
	decodeResult(t, session.call(17, "plugins.configure", map[string]any{
		"id": testReferencePluginID,
		"config": map[string]any{
			"include_docker_hub": false,
			"extra_domains":      []any{"extra.example.com"},
		},
	}, 0), &configured)
	if configured.Config["include_docker_hub"] != false || !configured.Enabled {
		t.Fatalf("unexpected configured plugin: %+v", configured)
	}

	var before services.RoutingSnapshot
	decodeResult(t, session.call(18, "routing.snapshot", nil, 0), &before)
	if len(before.Rules) != 0 {
		t.Fatalf("expected no routing rules before apply, got %+v", before.Rules)
	}

	var preview services.PluginRoutingPreview
	decodeResult(t, session.call(19, "plugins.previewRules", map[string]any{
		"id": testReferencePluginID, "outbound": "direct",
	}, 0), &preview)
	variableCount := 0
	sawExtra := false
	for _, rule := range preview.Rules {
		if rule.MatchType != "domain" || rule.Outbound != "direct" {
			t.Fatalf("unexpected preview rule: %+v", rule)
		}
		if rule.Value == "extra.example.com" {
			sawExtra = true
		}
		if rule.Value == "docker.io" {
			t.Fatalf("include_docker_hub=false should exclude docker.io")
		}
		if rule.Value != "extra.example.com" {
			variableCount++
		}
	}
	if !sawExtra || variableCount == 0 {
		t.Fatalf("unexpected preview rules: %+v", preview.Rules)
	}

	var afterPreview services.RoutingSnapshot
	decodeResult(t, session.call(20, "routing.snapshot", nil, 0), &afterPreview)
	if len(afterPreview.Rules) != 0 {
		t.Fatalf("preview must not mutate routing rules: %+v", afterPreview.Rules)
	}

	applyMsg, events := session.callWithEvents(21, "plugins.applyRules", map[string]any{
		"id": testReferencePluginID, "outbound": "direct",
	}, 0)
	var applied services.PluginRoutingApplyResult
	decodeResult(t, applyMsg, &applied)
	if applied.Added != len(preview.Rules) || applied.Duplicate != 0 || applied.Conflict != 0 || len(applied.Snapshot.Rules) != applied.Added {
		t.Fatalf("unexpected apply result: %+v", applied)
	}
	sawRoutingEvent := false
	for _, event := range events {
		topic, _ := eventTopic(t, event)
		if topic == "routing.changed" {
			sawRoutingEvent = true
		}
	}
	if !sawRoutingEvent {
		// The background event pump may claim the routing key between the
		// settings mutation and the handler's inline emission, so the event can
		// arrive just after the response.
		session.waitEvent("routing.changed", 2*time.Second)
	}

	var afterApply services.RoutingSnapshot
	decodeResult(t, session.call(22, "routing.snapshot", nil, 0), &afterApply)
	if len(afterApply.Rules) != applied.Added {
		t.Fatalf("saved rules after apply: %+v", afterApply.Rules)
	}

	var appliedAgain services.PluginRoutingApplyResult
	decodeResult(t, session.call(23, "plugins.applyRules", map[string]any{
		"id": testReferencePluginID, "outbound": "direct",
	}, 0), &appliedAgain)
	if appliedAgain.Added != 0 || appliedAgain.Duplicate != len(preview.Rules) || len(appliedAgain.Rules) != 0 {
		t.Fatalf("unexpected second apply result: %+v", appliedAgain)
	}

	logsResult = session.call(24, "plugins.logs", map[string]any{"id": testReferencePluginID, "tail_bytes": 4096}, 0)
	decodeResult(t, logsResult, &logs)
	if text, _ := logs["log"].(string); text == "" {
		t.Fatalf("expected non-empty plugin log")
	}

	var disabled plugins.PluginInfo
	decodeResult(t, session.call(25, "plugins.disable", map[string]any{"id": testReferencePluginID}, 0), &disabled)
	if disabled.Enabled {
		t.Fatalf("expected disabled plugin: %+v", disabled)
	}

	// Trust key CRUD with a generated Ed25519 public key.
	publicKey, _, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	encodedKey := base64.StdEncoding.EncodeToString(publicKey)
	var trustResult struct {
		Keys []plugins.TrustedKeyInfo `json:"keys"`
	}
	decodeResult(t, session.call(26, "plugins.trustKey", map[string]any{
		"key_id": "test-release", "public_key": encodedKey, "comment": "unit test",
	}, 0), &trustResult)
	if len(trustResult.Keys) != 1 || trustResult.Keys[0].KeyID != "test-release" || trustResult.Keys[0].Comment != "unit test" {
		t.Fatalf("unexpected trust result: %+v", trustResult)
	}
	decodeResult(t, session.call(27, "plugins.trustedKeys", nil, 0), &trustResult)
	if len(trustResult.Keys) != 1 {
		t.Fatalf("unexpected trusted keys: %+v", trustResult)
	}
	decodeResult(t, session.call(28, "plugins.untrustKey", map[string]any{"key_id": "test-release"}, 0), &trustResult)
	if len(trustResult.Keys) != 0 {
		t.Fatalf("expected key removed: %+v", trustResult)
	}

	var uninstalled map[string]any
	decodeResult(t, session.call(29, "plugins.uninstall", map[string]any{"id": testReferencePluginID}, 0), &uninstalled)
	if uninstalled["uninstalled"] != true {
		t.Fatalf("unexpected uninstall result: %+v", uninstalled)
	}
	decodeResult(t, session.call(30, "plugins.list", nil, 0), &list)
	if len(list.Plugins) != 0 {
		t.Fatalf("expected empty list after uninstall, got %+v", list.Plugins)
	}
}
