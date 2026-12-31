package main

import (
	"encoding/base64"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
	"testing"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/services"
)

const cliReferencePluginID = "linkpilot.docker-registry-rules"

func buildCLIReferencePlugin(t *testing.T) string {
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
	directory := filepath.Join(t.TempDir(), cliReferencePluginID)
	if err := os.MkdirAll(directory, 0o755); err != nil {
		t.Fatalf("mkdir plugin package: %v", err)
	}
	commandName := "docker-registry-rules"
	if runtime.GOOS == "windows" {
		commandName += ".exe"
	}
	command := exec.Command(goBinary, "build", "-o", filepath.Join(directory, commandName), ".")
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

func TestCLIEndToEndWithReferencePlugin(t *testing.T) {
	t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
	dataDir := t.TempDir()
	packageDir := buildCLIReferencePlugin(t)

	invoke := func(args ...string) error {
		full := append([]string{"--data-dir", dataDir}, args...)
		return run(full)
	}
	if err := invoke("list"); err != nil {
		t.Fatalf("list empty: %v", err)
	}
	if err := invoke("install", packageDir); err != nil {
		t.Fatalf("install: %v", err)
	}
	if err := invoke("inspect", cliReferencePluginID); err != nil {
		t.Fatalf("inspect: %v", err)
	}
	if err := invoke("enable", cliReferencePluginID); err != nil {
		t.Fatalf("enable: %v", err)
	}
	if err := invoke("preview-rules", cliReferencePluginID, "--outbound", "direct"); err != nil {
		t.Fatalf("preview-rules: %v", err)
	}
	if err := invoke("preview-rules", cliReferencePluginID); err == nil {
		t.Fatal("expected preview-rules without --outbound to fail")
	}
	if err := invoke("apply-rules", cliReferencePluginID, "--outbound=aggregation"); err != nil {
		t.Fatalf("apply-rules: %v", err)
	}
	settings := services.NewSettingsService()
	if rules := settings.Get().RoutingRules; len(rules) != 14 {
		t.Fatalf("apply-rules did not persist 14 rules: %d", len(rules))
	}
	for _, rule := range settings.Get().RoutingRules {
		if rule.Outbound != "aggregation" {
			t.Fatalf("unexpected saved rule: %+v", rule)
		}
	}

	configFile := filepath.Join(t.TempDir(), "config.json")
	if err := os.WriteFile(configFile, []byte(`{"include_ghcr":false}`), 0o644); err != nil {
		t.Fatalf("write config: %v", err)
	}
	if err := invoke("disable", cliReferencePluginID); err != nil {
		t.Fatalf("disable: %v", err)
	}
	if err := invoke("configure", cliReferencePluginID, configFile); err != nil {
		t.Fatalf("configure: %v", err)
	}
	if err := invoke("enable", cliReferencePluginID); err != nil {
		t.Fatalf("re-enable: %v", err)
	}
	if err := invoke("logs", cliReferencePluginID, "--tail=4096"); err != nil {
		t.Fatalf("logs: %v", err)
	}
	if err := invoke("logs", cliReferencePluginID, "--tail", "0"); err == nil {
		t.Fatal("expected invalid --tail to fail")
	}

	// Invalid configure inputs must be rejected before reaching the service.
	badConfigs := map[string]string{
		"null":   `null`,
		"array":  `[]`,
		"double": `{} {}`,
	}
	for name, content := range badConfigs {
		path := filepath.Join(t.TempDir(), name+".json")
		if err := os.WriteFile(path, []byte(content), 0o644); err != nil {
			t.Fatalf("write %s config: %v", name, err)
		}
		if err := invoke("configure", cliReferencePluginID, path); err == nil {
			t.Fatalf("expected invalid config %s to fail", name)
		}
	}

	publicKey := base64.StdEncoding.EncodeToString(make([]byte, 32))
	if err := invoke("trust-key", "cli-test-key", "--public-key", publicKey, "--comment", "cli test"); err != nil {
		t.Fatalf("trust-key: %v", err)
	}
	if err := invoke("trust-list"); err != nil {
		t.Fatalf("trust-list: %v", err)
	}
	if err := invoke("untrust-key", "cli-test-key"); err != nil {
		t.Fatalf("untrust-key: %v", err)
	}
	if err := invoke("uninstall", cliReferencePluginID); err != nil {
		t.Fatalf("uninstall: %v", err)
	}
	if _, err := os.Stat(filepath.Join(dataDir, "plugins", "state.json")); err != nil {
		t.Fatalf("plugin state missing: %v", err)
	}
	if err := invoke("enable", cliReferencePluginID); err == nil || !strings.Contains(err.Error(), "未安装") {
		t.Fatalf("expected uninstalled error, got %v", err)
	}
	if err := invoke("unknown-command"); err == nil {
		t.Fatal("expected unknown command to fail")
	}
}
