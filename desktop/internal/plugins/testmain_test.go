package plugins

import (
	"archive/zip"
	"bytes"
	"encoding/json"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
	"sync"
	"testing"
)

var (
	helperOnce sync.Once
	helperPath string
	helperTemp string
	helperErr  error
)

func TestMain(m *testing.M) {
	code := m.Run()
	if helperTemp != "" {
		_ = os.RemoveAll(helperTemp)
	}
	os.Exit(code)
}

func requireHelper(t *testing.T) string {
	t.Helper()
	helperOnce.Do(func() {
		goBinary, err := exec.LookPath("go")
		if err != nil {
			goBinary = filepath.Join(runtime.GOROOT(), "bin", "go")
			if runtime.GOOS == "windows" {
				goBinary += ".exe"
			}
		}
		directory, err := os.MkdirTemp("", "linkpilot-plugin-helper-")
		if err != nil {
			helperErr = err
			return
		}
		helperTemp = directory
		name := "helper"
		if runtime.GOOS == "windows" {
			name += ".exe"
		}
		output := filepath.Join(directory, name)
		command := exec.Command(goBinary, "build", "-o", output, "./testdata/helper")
		combined, err := command.CombinedOutput()
		if err != nil {
			helperErr = err
			t.Logf("build helper output: %s", string(combined))
			return
		}
		helperPath = output
	})
	if helperErr != nil {
		t.Fatalf("build helper plugin: %v", helperErr)
	}
	return helperPath
}

type testManifestOptions struct {
	ID             string
	Version        string
	Mode           string
	Permissions    []string
	TimeoutMS      int
	Schema         map[string]any
	ExtraJSON      map[string]any
	RawManifest    []byte
	NoRuntimeFile  bool
	RuntimeCommand string
}

func testManifest(t *testing.T, options testManifestOptions) map[string]any {
	t.Helper()
	if options.ID == "" {
		options.ID = "test.plugin"
	}
	if options.Version == "" {
		options.Version = "1.0.0"
	}
	if options.RuntimeCommand == "" {
		options.RuntimeCommand = "helper"
	}
	if options.TimeoutMS == 0 {
		options.TimeoutMS = 5000
	}
	if options.Permissions == nil {
		options.Permissions = []string{}
	}
	args := []string{}
	if options.Mode != "" {
		args = append(args, options.Mode)
	}
	if options.Schema == nil {
		options.Schema = map[string]any{
			"type": "object",
			"properties": map[string]any{
				"domain": map[string]any{"type": "string", "default": "plugin.example.com"},
			},
		}
	}
	manifest := map[string]any{
		"schema_version": 1,
		"id":             options.ID,
		"name":           "Test Plugin",
		"version":        options.Version,
		"description":    "测试插件",
		"author":         "LinkPilot Tests",
		"host_api":       ">=1.0.0 <2.0.0",
		"runtime": map[string]any{
			"type":    "executable",
			"command": options.RuntimeCommand,
			"args":    args,
		},
		"capabilities": []map[string]any{{
			"name":       "routing.rules",
			"kind":       "hook",
			"method":     "hooks/routing.rules",
			"timeout_ms": options.TimeoutMS,
		}},
		"permissions":   options.Permissions,
		"config_schema": options.Schema,
	}
	for key, value := range options.ExtraJSON {
		manifest[key] = value
	}
	return manifest
}

func manifestBytes(t *testing.T, options testManifestOptions) []byte {
	t.Helper()
	if options.RawManifest != nil {
		return options.RawManifest
	}
	data, err := json.MarshalIndent(testManifest(t, options), "", "  ")
	if err != nil {
		t.Fatalf("marshal manifest: %v", err)
	}
	return data
}

// writePluginDirectory writes an unpacked package directory containing the
// helper binary (unless NoRuntimeFile) and plugin.json.
func writePluginDirectory(t *testing.T, options testManifestOptions) string {
	t.Helper()
	directory := filepath.Join(t.TempDir(), options.ID)
	if err := os.MkdirAll(directory, 0o755); err != nil {
		t.Fatalf("mkdir package: %v", err)
	}
	if !options.NoRuntimeFile {
		binary := requireHelper(t)
		data, err := os.ReadFile(binary)
		if err != nil {
			t.Fatalf("read helper: %v", err)
		}
		name := "helper"
		if runtime.GOOS == "windows" {
			name += ".exe"
		}
		if err := os.WriteFile(filepath.Join(directory, name), data, 0o755); err != nil {
			t.Fatalf("write helper: %v", err)
		}
	}
	if err := os.WriteFile(filepath.Join(directory, ManifestName), manifestBytes(t, options), 0o644); err != nil {
		t.Fatalf("write manifest: %v", err)
	}
	return directory
}

// writePluginZip builds a zip from a package directory plus optional extra
// files (relative slash paths) and optionally transforms entries.
func zipDirectory(t *testing.T, directory string, extra map[string][]byte, mutate func(*zip.Writer)) string {
	t.Helper()
	target := filepath.Join(t.TempDir(), "plugin.zip")
	file, err := os.Create(target)
	if err != nil {
		t.Fatalf("create zip: %v", err)
	}
	writer := zip.NewWriter(file)
	err = filepath.WalkDir(directory, func(current string, entry os.DirEntry, walkErr error) error {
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
		t.Fatalf("zip directory: %v", err)
	}
	for name, data := range extra {
		part, err := writer.Create(name)
		if err != nil {
			t.Fatalf("zip extra %s: %v", name, err)
		}
		if _, err := part.Write(data); err != nil {
			t.Fatalf("zip extra %s: %v", name, err)
		}
	}
	if mutate != nil {
		mutate(writer)
	}
	if err := writer.Close(); err != nil {
		t.Fatalf("close zip: %v", err)
	}
	if err := file.Close(); err != nil {
		t.Fatalf("close zip file: %v", err)
	}
	return target
}

func writePluginZip(t *testing.T, options testManifestOptions) string {
	t.Helper()
	directory := writePluginDirectory(t, options)
	return zipDirectory(t, directory, nil, nil)
}

func newTestManager(t *testing.T) *Manager {
	t.Helper()
	return newTestManagerWithOptions(t, Options{})
}

func newTestManagerWithOptions(t *testing.T, options Options) *Manager {
	t.Helper()
	if strings.TrimSpace(options.Root) == "" {
		options.Root = filepath.Join(t.TempDir(), "plugins")
	}
	manager, err := NewManager(options)
	if err != nil {
		t.Fatalf("NewManager: %v", err)
	}
	t.Cleanup(manager.Close)
	return manager
}

func hookRules(t *testing.T, manager *Manager, id string) (string, error) {
	t.Helper()
	result, err := manager.InvokeHook(t.Context(), id, HookRoutingRules, map[string]any{
		"config":  map[string]any{},
		"context": map[string]any{},
	})
	if err != nil {
		return "", err
	}
	var output struct {
		Rules []struct {
			MatchType string `json:"match_type"`
			Value     string `json:"value"`
		} `json:"rules"`
	}
	decoder := json.NewDecoder(bytes.NewReader(result))
	decoder.DisallowUnknownFields()
	if err := decoder.Decode(&output); err != nil {
		return "", err
	}
	if len(output.Rules) == 0 {
		return "", nil
	}
	return output.Rules[0].Value, nil
}

func normalizeNewlines(value string) string {
	return strings.ReplaceAll(value, "\r\n", "\n")
}
