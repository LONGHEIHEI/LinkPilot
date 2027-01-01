package main

import (
	"archive/zip"
	"bytes"
	"crypto/ed25519"
	"crypto/rand"
	"crypto/sha256"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"io"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/plugins"
)

func testManifestJSON(id, name, version, command string) []byte {
	manifest := map[string]any{
		"schema_version": 1,
		"id":             id,
		"name":           name,
		"version":        version,
		"description":    name + " test plugin",
		"author":         "LinkPilot",
		"license":        "AGPL-3.0",
		"host_api":       ">=1.0.0 <2.0.0",
		"runtime": map[string]any{
			"type":    "executable",
			"command": command,
		},
		"capabilities": []map[string]any{
			{
				"name":       "routing.rules",
				"kind":       "hook",
				"method":     "hooks/routing.rules",
				"timeout_ms": 5000,
			},
		},
		"permissions": []string{},
	}
	data, err := json.MarshalIndent(manifest, "", "  ")
	if err != nil {
		panic(err)
	}
	return append(data, '\n')
}

func writeTestPlugin(t *testing.T, root, relativeDir, id, name, version, command string) string {
	t.Helper()
	directory := filepath.Join(root, relativeDir)
	if err := os.MkdirAll(directory, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(directory, plugins.ManifestName), testManifestJSON(id, name, version, command), 0o644); err != nil {
		t.Fatal(err)
	}
	return directory
}

func stubBuilder(pluginDir string, manifest plugins.Manifest, target buildTarget, destination string) error {
	output := filepath.Join(destination, filepath.FromSlash(target.executableName(manifest.Runtime.Command)))
	if err := os.MkdirAll(filepath.Dir(output), 0o755); err != nil {
		return err
	}
	payload := []byte("stub-binary:" + manifest.ID + ":" + manifest.Version + ":" + target.String())
	return os.WriteFile(output, payload, 0o755)
}

func readZipEntries(t *testing.T, zipPath string) map[string][]byte {
	t.Helper()
	reader, err := zip.OpenReader(zipPath)
	if err != nil {
		t.Fatalf("open zip %s: %v", zipPath, err)
	}
	defer reader.Close()
	files := map[string][]byte{}
	for _, entry := range reader.File {
		if entry.FileInfo().IsDir() {
			continue
		}
		stream, err := entry.Open()
		if err != nil {
			t.Fatalf("open zip entry %s: %v", entry.Name, err)
		}
		data, readErr := io.ReadAll(stream)
		closeErr := stream.Close()
		if readErr != nil || closeErr != nil {
			t.Fatalf("read zip entry %s: %v / %v", entry.Name, readErr, closeErr)
		}
		files[entry.Name] = data
	}
	return files
}

func fileSHA256(t *testing.T, path string) string {
	t.Helper()
	data, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	sum := sha256.Sum256(data)
	return hex.EncodeToString(sum[:])
}

func TestBuildPluginRepositoryUnsignedPackagesAndIndex(t *testing.T) {
	root := t.TempDir()
	pluginsDir := filepath.Join(root, "plugins")
	alphaDir := writeTestPlugin(t, pluginsDir, "alpha", "linkpilot.alpha", "Alpha Plugin", "1.0.0", "alpha-tool")
	writeTestPlugin(t, pluginsDir, filepath.Join("nested", "beta"), "linkpilot.beta", "Beta Plugin", "1.2.0", "beta-tool")
	overlayDir := filepath.Join(alphaDir, "package", "assets")
	if err := os.MkdirAll(overlayDir, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(overlayDir, "notice.txt"), []byte("hello overlay"), 0o644); err != nil {
		t.Fatal(err)
	}
	outputDir := filepath.Join(root, "out")

	result, err := buildPluginRepository(repositoryBuildOptions{
		PluginsDir:      pluginsDir,
		OutputDir:       outputDir,
		Targets:         []buildTarget{{OS: "windows", Arch: "amd64"}, {OS: "linux", Arch: "arm64"}},
		RepoID:          plugins.OfficialRepositoryID,
		RepoName:        "Test Official Repository",
		RepoDescription: "Test catalog",
		RepoHomepage:    "https://example.com/linkpilot",
		RepoMaintainer:  "LinkPilot Tests",
		UpdatedAt:       "2026-01-02T03:04:05Z",
		Changelog:       "Initial release",
		KeyID:           "ignored-without-key",
		BuildPlugin:     stubBuilder,
	})
	if err != nil {
		t.Fatalf("buildPluginRepository: %v", err)
	}
	if result.Signed {
		t.Fatal("expected unsigned build when no private key is supplied")
	}
	indexPath := filepath.Join(outputDir, repositoryIndexFileName)
	if result.IndexPath != indexPath {
		t.Fatalf("IndexPath = %q, want %q", result.IndexPath, indexPath)
	}
	raw, err := os.ReadFile(indexPath)
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.Contains(raw, []byte(`"url": "linkpilot-plugin-linkpilot.alpha-1.0.0-linux-arm64.zip"`)) {
		t.Fatalf("index should store relative package URLs, got:\n%s", raw)
	}
	index, err := plugins.ParseRepositoryIndex(raw, "https://example.com/releases/v1/linkpilot-plugin-repository.json")
	if err != nil {
		t.Fatalf("ParseRepositoryIndex: %v", err)
	}
	if index.SchemaVersion != plugins.RepositorySchemaVersion || index.Schema != plugins.RepositorySchema {
		t.Fatalf("unexpected schema: %+v", index)
	}
	if index.Metadata.ID != plugins.OfficialRepositoryID || index.Metadata.UpdatedAt != "2026-01-02T03:04:05Z" {
		t.Fatalf("unexpected metadata: %+v", index.Metadata)
	}
	if len(index.Plugins) != 2 || index.Plugins[0].ID != "linkpilot.alpha" || index.Plugins[1].ID != "linkpilot.beta" {
		t.Fatalf("plugins should be sorted by id, got %+v", index.Plugins)
	}
	alpha := index.Plugins[0]
	if alpha.Name != "Alpha Plugin" || alpha.Description != "Alpha Plugin test plugin" {
		t.Fatalf("unexpected plugin metadata: %+v", alpha)
	}
	if len(alpha.Versions) != 1 || alpha.Versions[0].Version != "1.0.0" || alpha.Versions[0].HostAPI != ">=1.0.0 <2.0.0" {
		t.Fatalf("unexpected version metadata: %+v", alpha.Versions)
	}
	if alpha.Versions[0].PublishedAt != "2026-01-02T03:04:05Z" || alpha.Versions[0].Changelog != "Initial release" {
		t.Fatalf("unexpected version publish metadata: %+v", alpha.Versions[0])
	}
	if len(alpha.Versions[0].Packages) != 2 {
		t.Fatalf("expected 2 packages, got %+v", alpha.Versions[0].Packages)
	}
	for _, pkg := range alpha.Versions[0].Packages {
		if pkg.Signature != nil {
			t.Fatalf("unsigned package must not have signature: %+v", pkg)
		}
		wantURL := "https://example.com/releases/v1/linkpilot-plugin-linkpilot.alpha-1.0.0-" + pkg.OS + "-" + pkg.Arch + ".zip"
		if pkg.URL != wantURL {
			t.Fatalf("resolved package URL = %q, want %q", pkg.URL, wantURL)
		}
		fileName := filepath.Base(strings.ReplaceAll(pkg.URL, "/", string(filepath.Separator)))
		zipPath := filepath.Join(outputDir, fileName)
		info, err := os.Stat(zipPath)
		if err != nil {
			t.Fatal(err)
		}
		if info.Size() != pkg.SizeBytes {
			t.Fatalf("size_bytes = %d, actual = %d", pkg.SizeBytes, info.Size())
		}
		if checksum := fileSHA256(t, zipPath); checksum != pkg.SHA256 {
			t.Fatalf("sha256 = %q, actual = %q", pkg.SHA256, checksum)
		}
		files := readZipEntries(t, zipPath)
		binaryName := "alpha-tool"
		if pkg.OS == "windows" {
			binaryName = "alpha-tool.exe"
		}
		if string(files[binaryName]) != "stub-binary:linkpilot.alpha:1.0.0:"+pkg.OS+"/"+pkg.Arch {
			t.Fatalf("unexpected binary contents for %s: %q", binaryName, files[binaryName])
		}
		if string(files["assets/notice.txt"]) != "hello overlay" {
			t.Fatalf("overlay file missing from package: %+v", files)
		}
		if _, ok := files[plugins.SignatureFileName]; ok {
			t.Fatal("unsigned package must not contain signature.json")
		}
		if string(files[plugins.ManifestName]) != string(testManifestJSON("linkpilot.alpha", "Alpha Plugin", "1.0.0", "alpha-tool")) {
			t.Fatal("plugin.json in zip must preserve manifest bytes")
		}
	}
}

func TestBuildPluginRepositorySignedAndDeterministic(t *testing.T) {
	publicKey, privateKey, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	root := t.TempDir()
	pluginsDir := filepath.Join(root, "plugins")
	writeTestPlugin(t, pluginsDir, "alpha", "linkpilot.alpha", "Alpha Plugin", "1.0.0", "alpha-tool")

	options := repositoryBuildOptions{
		PluginsDir:      pluginsDir,
		Targets:         []buildTarget{{OS: "windows", Arch: "amd64"}},
		RepoID:          "official",
		RepoName:        "Official",
		RepoDescription: "Official plugins",
		RepoHomepage:    "https://github.com/LONGHEIHEI/LinkPilot",
		RepoMaintainer:  "LinkPilot",
		UpdatedAt:       "2026-02-03T04:05:06Z",
		KeyID:           "test-key",
		PrivateKey:      privateKey,
		BuildPlugin:     stubBuilder,
	}
	firstOut := filepath.Join(root, "out1")
	options.OutputDir = firstOut
	first, err := buildPluginRepository(options)
	if err != nil {
		t.Fatalf("first build: %v", err)
	}
	if !first.Signed {
		t.Fatal("expected signed build")
	}
	secondOut := filepath.Join(root, "out2")
	options.OutputDir = secondOut
	if _, err := buildPluginRepository(options); err != nil {
		t.Fatalf("second build: %v", err)
	}
	for _, name := range []string{repositoryIndexFileName, "linkpilot-plugin-linkpilot.alpha-1.0.0-windows-amd64.zip"} {
		left, err := os.ReadFile(filepath.Join(firstOut, name))
		if err != nil {
			t.Fatal(err)
		}
		right, err := os.ReadFile(filepath.Join(secondOut, name))
		if err != nil {
			t.Fatal(err)
		}
		if !bytes.Equal(left, right) {
			t.Fatalf("build output %s is not deterministic", name)
		}
	}

	raw, err := os.ReadFile(filepath.Join(firstOut, repositoryIndexFileName))
	if err != nil {
		t.Fatal(err)
	}
	index, err := plugins.ParseRepositoryIndex(raw, "https://example.com/releases/linkpilot-plugin-repository.json")
	if err != nil {
		t.Fatal(err)
	}
	pkg := index.Plugins[0].Versions[0].Packages[0]
	if pkg.Signature == nil || pkg.Signature.KeyID != "test-key" || pkg.Signature.Algorithm != "ed25519" {
		t.Fatalf("missing detached package signature: %+v", pkg.Signature)
	}
	trusted := map[string]ed25519.PublicKey{"test-key": publicKey}
	if err := plugins.VerifyRepositoryPackageSignature(pkg.Signature, pkg.SHA256, trusted); err != nil {
		t.Fatalf("VerifyRepositoryPackageSignature: %v", err)
	}
	if err := plugins.VerifyRepositoryPackageSignature(pkg.Signature, pkg.SHA256, map[string]ed25519.PublicKey{"other": publicKey}); err == nil {
		t.Fatal("expected unknown signer to fail verification")
	}
	zipPath := filepath.Join(firstOut, "linkpilot-plugin-linkpilot.alpha-1.0.0-windows-amd64.zip")
	files := readZipEntries(t, zipPath)
	documentRaw, ok := files[plugins.SignatureFileName]
	if !ok {
		t.Fatal("signed package must contain signature.json")
	}
	var document plugins.SignatureDocument
	if err := json.Unmarshal(documentRaw, &document); err != nil {
		t.Fatal(err)
	}
	if document.Version != 1 || document.Algorithm != "ed25519" || document.KeyID != "test-key" {
		t.Fatalf("unexpected signature document: %+v", document)
	}
	digest := plugins.ComputePackageDigest(files)
	keyID, present, err := plugins.VerifyPackageSignature(files, digest, trusted)
	if err != nil || !present || keyID != "test-key" {
		t.Fatalf("VerifyPackageSignature = %q, %v, %v", keyID, present, err)
	}
	if _, _, err := plugins.VerifyPackageSignature(files, digest, map[string]ed25519.PublicKey{"other": publicKey}); err == nil {
		t.Fatal("expected embedded signature with unknown key to fail")
	}
}

func TestBuildPluginRepositoryWithAbsolutePackageBaseURL(t *testing.T) {
	root := t.TempDir()
	pluginsDir := filepath.Join(root, "plugins")
	writeTestPlugin(t, pluginsDir, "alpha", "linkpilot.alpha", "Alpha Plugin", "1.0.0", "alpha-tool")
	outputDir := filepath.Join(root, "out")
	result, err := buildPluginRepository(repositoryBuildOptions{
		PluginsDir:     pluginsDir,
		OutputDir:      outputDir,
		Targets:        []buildTarget{{OS: "windows", Arch: "amd64"}},
		RepoID:         "official",
		RepoName:       "Official",
		RepoMaintainer: "LinkPilot",
		UpdatedAt:      "2026-01-02T03:04:05Z",
		KeyID:          "unused",
		PackageBaseURL: "https://github.com/example/LinkPilot/releases/download/v9.9.9/",
		BuildPlugin:    stubBuilder,
	})
	if err != nil {
		t.Fatalf("buildPluginRepository: %v", err)
	}
	raw, err := os.ReadFile(result.IndexPath)
	if err != nil {
		t.Fatal(err)
	}
	wantRaw := `"url": "https://github.com/example/LinkPilot/releases/download/v9.9.9/linkpilot-plugin-linkpilot.alpha-1.0.0-windows-amd64.zip"`
	if !bytes.Contains(raw, []byte(wantRaw)) {
		t.Fatalf("index should store absolute package URLs, got:\n%s", raw)
	}
	// Absolute URLs must remain unchanged even when the index URL redirects to
	// a different host/path.
	index, err := plugins.ParseRepositoryIndex(raw,
		"https://release-assets.example.test/github-production-release-asset/123/index.json")
	if err != nil {
		t.Fatalf("ParseRepositoryIndex: %v", err)
	}
	wantURL := "https://github.com/example/LinkPilot/releases/download/v9.9.9/linkpilot-plugin-linkpilot.alpha-1.0.0-windows-amd64.zip"
	if got := index.Plugins[0].Versions[0].Packages[0].URL; got != wantURL {
		t.Fatalf("package URL = %q, want %q", got, wantURL)
	}
	if _, err := buildPluginRepository(repositoryBuildOptions{
		PluginsDir:     pluginsDir,
		OutputDir:      outputDir,
		Targets:        []buildTarget{{OS: "windows", Arch: "amd64"}},
		RepoID:         "official",
		RepoName:       "Official",
		RepoMaintainer: "LinkPilot",
		KeyID:          "unused",
		PackageBaseURL: "http://example.com/base/",
		BuildPlugin:    stubBuilder,
	}); err == nil {
		t.Fatal("expected non-loopback http package base URL rejection")
	}
}

func TestBuildPluginRepositoryRejectsInvalidInputs(t *testing.T) {
	root := t.TempDir()
	pluginsDir := filepath.Join(root, "plugins")
	writeTestPlugin(t, pluginsDir, "alpha", "linkpilot.alpha", "Alpha Plugin", "1.0.0", "alpha-tool")
	base := repositoryBuildOptions{
		PluginsDir:      pluginsDir,
		OutputDir:       filepath.Join(root, "out"),
		Targets:         []buildTarget{{OS: "windows", Arch: "amd64"}},
		RepoID:          "official",
		RepoName:        "Official",
		RepoDescription: "Official plugins",
		RepoHomepage:    "https://github.com/LONGHEIHEI/LinkPilot",
		RepoMaintainer:  "LinkPilot",
		UpdatedAt:       "2026-01-01T00:00:00Z",
		BuildPlugin:     stubBuilder,
	}

	invalidRepo := base
	invalidRepo.RepoID = "Official!"
	if _, err := buildPluginRepository(invalidRepo); err == nil {
		t.Fatal("expected invalid repository id to fail index validation")
	}

	duplicateVersion := base
	duplicateVersion.OutputDir = filepath.Join(root, "dup")
	writeTestPlugin(t, pluginsDir, "alpha-copy", "linkpilot.alpha", "Alpha Plugin", "1.0.0", "alpha-tool")
	if _, err := buildPluginRepository(duplicateVersion); err == nil {
		t.Fatal("expected duplicate plugin version and platform package to fail")
	}

	missingBinary := base
	missingBinary.OutputDir = filepath.Join(root, "missing")
	missingBinary.BuildPlugin = func(string, plugins.Manifest, buildTarget, string) error { return nil }
	if _, err := buildPluginRepository(missingBinary); err == nil || !strings.Contains(err.Error(), "缺少构建出的可执行文件") {
		t.Fatalf("expected missing binary error, got %v", err)
	}

	entries, err := os.ReadDir(base.OutputDir)
	if err == nil {
		for _, entry := range entries {
			if strings.HasSuffix(entry.Name(), ".zip") || entry.Name() == repositoryIndexFileName {
				t.Fatalf("failed build should not publish outputs, found %s", entry.Name())
			}
		}
	}
}

func TestSigningPrivateKeyDecodingAndEnvironment(t *testing.T) {
	_, privateKey, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	encoded := base64.StdEncoding.EncodeToString(privateKey)
	decoded, err := decodeSigningPrivateKey(encoded)
	if err != nil || !bytes.Equal(decoded, privateKey) {
		t.Fatalf("decodeSigningPrivateKey = %v, %v", decoded, err)
	}
	if _, err := decodeSigningPrivateKey(base64.StdEncoding.EncodeToString([]byte("short"))); err == nil {
		t.Fatal("expected short private key rejection")
	}

	t.Setenv("LINKPILOT_UPDATE_MANIFEST_ED25519_PRIVATE_KEY", encoded)
	fromEnv, err := signingPrivateKeyFromEnv()
	if err != nil || !bytes.Equal(fromEnv, privateKey) {
		t.Fatalf("signingPrivateKeyFromEnv canonical = %v, %v", fromEnv, err)
	}
	if err := os.Unsetenv("LINKPILOT_UPDATE_MANIFEST_ED25519_PRIVATE_KEY"); err != nil {
		t.Fatal(err)
	}
	t.Setenv("HYPOMUX_UPDATE_MANIFEST_ED25519_PRIVATE_KEY", encoded)
	fromLegacy, err := signingPrivateKeyFromEnv()
	if err != nil || !bytes.Equal(fromLegacy, privateKey) {
		t.Fatalf("signingPrivateKeyFromEnv legacy fallback = %v, %v", fromLegacy, err)
	}
	t.Setenv("LINKPILOT_UPDATE_MANIFEST_ED25519_PRIVATE_KEY", "")
	if empty, err := signingPrivateKeyFromEnv(); err != nil || empty != nil {
		t.Fatalf("empty canonical key should disable signing, got %v, %v", empty, err)
	}
}

func TestParseTargetsValidatesAndSorts(t *testing.T) {
	if targets, err := parseTargets("windows/amd64,linux/amd64,windows/amd64"); err == nil {
		t.Fatalf("expected duplicate target rejection, got %+v", targets)
	}
	targets, err := parseTargets("windows/amd64,linux/arm64,darwin/amd64")
	if err != nil {
		t.Fatal(err)
	}
	if len(targets) != 3 || targets[0].String() != "darwin/amd64" || targets[1].String() != "linux/arm64" || targets[2].String() != "windows/amd64" {
		t.Fatalf("unexpected sorted targets: %+v", targets)
	}
	if _, err := parseTargets("plan9/amd64"); err == nil {
		t.Fatal("expected unsupported OS rejection")
	}
	if _, err := parseTargets("windows/any"); err == nil {
		t.Fatal("expected any build target rejection")
	}
	if _, err := parseTargets(""); err == nil {
		t.Fatal("expected empty targets rejection")
	}
}
