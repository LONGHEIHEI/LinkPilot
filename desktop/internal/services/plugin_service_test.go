package services

import (
	"context"
	"encoding/json"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
	"testing"
)

const referencePluginID = "linkpilot.docker-registry-rules"

// buildReferencePlugin builds plugins/docker-registry-rules into a package
// directory that can be installed by PluginService. It uses only the local Go
// toolchain and the repository sources; no network access is required.
func buildReferencePlugin(t *testing.T) string {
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
	directory := filepath.Join(t.TempDir(), referencePluginID)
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
	combined, err := command.CombinedOutput()
	if err != nil {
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

func newPluginTestService(t *testing.T) *PluginService {
	t.Helper()
	t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
	settings := NewSettingsService()
	adapters := NewAdapterService(settings)
	routing := NewRoutingRuleService(settings, adapters, nil)
	service, err := NewPluginServiceWithOptions(settings, routing, PluginServiceOptions{
		Root: filepath.Join(t.TempDir(), "plugins"),
	})
	if err != nil {
		t.Fatalf("NewPluginServiceWithOptions: %v", err)
	}
	t.Cleanup(service.Close)
	return service
}

func TestPluginServiceReferencePluginPreviewAndApply(t *testing.T) {
	service := newPluginTestService(t)
	packageDir := buildReferencePlugin(t)

	info, err := service.Install(packageDir)
	if err != nil {
		t.Fatalf("Install: %v", err)
	}
	if info.Manifest.ID != referencePluginID || info.Enabled || info.Status != "disabled" {
		t.Fatalf("unexpected installed plugin: %+v", info)
	}
	// Without enabling, hooks must be refused.
	if _, err := service.PreviewRoutingRules(context.Background(), referencePluginID, "direct"); err == nil || !strings.Contains(err.Error(), "未启用") {
		t.Fatalf("expected disabled plugin error, got %v", err)
	}
	if _, err := service.Enable(referencePluginID); err != nil {
		t.Fatalf("Enable: %v", err)
	}

	preview, err := service.PreviewRoutingRules(context.Background(), referencePluginID, "direct")
	if err != nil {
		t.Fatalf("PreviewRoutingRules: %v", err)
	}
	if preview.PluginID != referencePluginID || preview.Outbound != "direct" || len(preview.Rules) != 14 {
		t.Fatalf("unexpected preview: %+v", preview)
	}
	seen := map[string]bool{}
	for _, rule := range preview.Rules {
		if rule.MatchType != MatchDomain || rule.Outbound != "direct" {
			t.Fatalf("unexpected rule shape: %+v", rule)
		}
		if seen[rule.Value] {
			t.Fatalf("duplicate preview rule: %q", rule.Value)
		}
		seen[rule.Value] = true
	}
	for _, domain := range []string{"docker.io", "registry-1.docker.io", "ghcr.io", "quay.io", "registry.k8s.io", "public.ecr.aws"} {
		if !seen[domain] {
			t.Fatalf("preview missing default domain %q", domain)
		}
	}
	if _, err := service.PreviewRoutingRules(context.Background(), referencePluginID, "not-an-outbound"); err == nil || !strings.Contains(err.Error(), "未知出口通道") {
		t.Fatalf("expected invalid outbound error, got %v", err)
	}
	// Preview must not modify saved routing rules.
	before, err := service.routing.Snapshot()
	if err != nil {
		t.Fatalf("Snapshot before apply: %v", err)
	}
	if len(before.Rules) != 0 {
		t.Fatalf("preview persisted rules: %+v", before.Rules)
	}

	applied, err := service.ApplyRoutingRules(context.Background(), referencePluginID, "direct")
	if err != nil {
		t.Fatalf("ApplyRoutingRules: %v", err)
	}
	if applied.Added != 14 || applied.Duplicate != 0 || applied.Conflict != 0 {
		t.Fatalf("unexpected apply counts: %+v", applied)
	}
	if len(applied.Snapshot.Rules) != 14 {
		t.Fatalf("expected 14 saved rules, got %+v", applied.Snapshot.Rules)
	}
	for _, rule := range applied.Rules {
		if rule.Outbound != "direct" {
			t.Fatalf("applied rule has wrong outbound: %+v", rule)
		}
	}
	again, err := service.ApplyRoutingRules(context.Background(), referencePluginID, "direct")
	if err != nil {
		t.Fatalf("second ApplyRoutingRules: %v", err)
	}
	if again.Added != 0 || again.Duplicate != 14 || again.Conflict != 0 || len(again.Snapshot.Rules) != 14 {
		t.Fatalf("expected idempotent second apply, got %+v", again)
	}

	// Configuration changes are schema-validated and restart the plugin so the
	// next preview reflects the new config.
	if _, err := service.Configure(referencePluginID, map[string]any{"unknown": true}); err == nil {
		t.Fatal("expected unknown config key to be rejected")
	}
	configured, err := service.Configure(referencePluginID, map[string]any{"include_ghcr": false, "extra_domains": []string{"Registry.Example.COM."}})
	if err != nil {
		t.Fatalf("Configure: %v", err)
	}
	if configured.Config["include_docker_hub"] != true || configured.Config["include_ghcr"] != false {
		t.Fatalf("schema defaults/config not applied: %+v", configured.Config)
	}
	filtered, err := service.PreviewRoutingRules(context.Background(), referencePluginID, "direct")
	if err != nil {
		t.Fatalf("PreviewRoutingRules after configure: %v", err)
	}
	filteredValues := map[string]bool{}
	for _, rule := range filtered.Rules {
		filteredValues[rule.Value] = true
	}
	if filteredValues["ghcr.io"] || filteredValues["pkg-containers.githubusercontent.com"] {
		t.Fatalf("ghcr rules should be excluded: %+v", filtered.Rules)
	}
	if !filteredValues["registry.example.com"] || !filteredValues["docker.io"] || len(filtered.Rules) != 13 {
		t.Fatalf("unexpected filtered rules: %+v", filtered.Rules)
	}
	if _, err := service.Disable(referencePluginID); err != nil {
		t.Fatalf("Disable: %v", err)
	}
	if _, err := service.PreviewRoutingRules(context.Background(), referencePluginID, "direct"); err == nil || !strings.Contains(err.Error(), "未启用") {
		t.Fatalf("expected disabled error after Disable, got %v", err)
	}
}

func TestPluginServiceApplyRulesPreservesExistingAndConflicts(t *testing.T) {
	service := newPluginTestService(t)
	if _, err := service.Install(buildReferencePlugin(t)); err != nil {
		t.Fatalf("Install: %v", err)
	}
	if _, err := service.Enable(referencePluginID); err != nil {
		t.Fatalf("Enable: %v", err)
	}
	existing := []RoutingRule{
		{MatchType: MatchDomain, Value: "docker.io", Outbound: "aggregation"},
		{MatchType: MatchDomain, Value: "ghcr.io", Outbound: "direct"},
		{MatchType: MatchProcess, Value: "game.exe", Outbound: "direct"},
	}
	if _, err := service.routing.Save(existing); err != nil {
		t.Fatalf("seed routing rules: %v", err)
	}
	result, err := service.ApplyRoutingRules(context.Background(), referencePluginID, "direct")
	if err != nil {
		t.Fatalf("ApplyRoutingRules: %v", err)
	}
	// 14 plugin domains minus docker.io (conflict) and ghcr.io (duplicate).
	if result.Added != 12 || result.Duplicate != 1 || result.Conflict != 1 {
		t.Fatalf("unexpected merge counts: %+v", result)
	}
	if len(result.Snapshot.Rules) != 15 {
		t.Fatalf("expected 15 rules (3 existing + 12 added), got %d: %+v", len(result.Snapshot.Rules), result.Snapshot.Rules)
	}
	byValue := map[string][]RoutingRule{}
	for _, rule := range result.Snapshot.Rules {
		byValue[rule.Value] = append(byValue[rule.Value], rule)
	}
	if rules := byValue["docker.io"]; len(rules) != 1 || rules[0].Outbound != "aggregation" {
		t.Fatalf("conflict must keep existing rule: %+v", rules)
	}
	if rules := byValue["ghcr.io"]; len(rules) != 1 || rules[0].Outbound != "direct" {
		t.Fatalf("duplicate must not be duplicated: %+v", rules)
	}
	if rules := byValue["game.exe"]; len(rules) != 1 || rules[0].MatchType != MatchProcess {
		t.Fatalf("unrelated existing rule lost: %+v", rules)
	}
	// The canonical save path assigns explicit match order.
	if len(result.Snapshot.MatchOrder) != 3 {
		t.Fatalf("match order not persisted: %+v", result.Snapshot.MatchOrder)
	}
	for _, rule := range result.Rules {
		if rule.Value == "docker.io" || rule.Value == "ghcr.io" {
			t.Fatalf("conflicting/duplicate rule reported as added: %+v", rule)
		}
	}
}

func TestValidatePluginRoutingOutput(t *testing.T) {
	t.Run("canonicalizes and deduplicates", func(t *testing.T) {
		raw := json.RawMessage(`{"rules":[
			{"match_type":"domain","value":"Example.COM."},
			{"match_type":"domain_suffix","value":"*.example.com"},
			{"match_type":"ip_cidr","value":"192.168.1.99/24"},
			{"match_type":"ip","value":"2001:DB8::1"}
		]}`)
		rules, err := ValidatePluginRoutingOutput(raw, "direct")
		if err != nil {
			t.Fatalf("ValidatePluginRoutingOutput: %v", err)
		}
		if len(rules) != 3 {
			t.Fatalf("expected 3 deduplicated rules, got %+v", rules)
		}
		values := map[string]RoutingRule{}
		for _, rule := range rules {
			if rule.Outbound != "direct" {
				t.Fatalf("unexpected outbound: %+v", rule)
			}
			values[rule.Value] = rule
		}
		if values["example.com"].MatchType != MatchDomain || values["192.168.1.0/24"].MatchType != MatchIP || values["2001:db8::1/128"].MatchType != MatchIP {
			t.Fatalf("rules were not canonicalized: %+v", rules)
		}
	})
	t.Run("empty rules array is valid", func(t *testing.T) {
		rules, err := ValidatePluginRoutingOutput(json.RawMessage(`{"rules":[]}`), "aggregation")
		if err != nil || len(rules) != 0 {
			t.Fatalf("expected empty valid output, rules=%+v err=%v", rules, err)
		}
	})
	invalid := map[string]string{
		"empty":            `   `,
		"unknown field":    `{"rules":[],"extra":true}`,
		"unknown rule key": `{"rules":[{"match_type":"domain","value":"example.com","outbound":"direct"}]}`,
		"missing rules":    `{}`,
		"null rules":       `{"rules":null}`,
		"wrong shape":      `[]`,
		"trailing json":    `{"rules":[]}{"rules":[]}`,
		"process rule":     `{"rules":[{"match_type":"process_name","value":"game.exe"}]}`,
		"unknown type":     `{"rules":[{"match_type":"regex","value":"example.com"}]}`,
		"url domain":       `{"rules":[{"match_type":"domain","value":"https://example.com/path"}]}`,
		"bad ip":           `{"rules":[{"match_type":"ip","value":"999.1.1.1"}]}`,
		"empty value":      `{"rules":[{"match_type":"domain","value":""}]}`,
		"null value":       `{"rules":[{"match_type":"domain","value":null}]}`,
	}
	for name, raw := range invalid {
		t.Run(name, func(t *testing.T) {
			if _, err := ValidatePluginRoutingOutput(json.RawMessage(raw), "direct"); err == nil {
				t.Fatalf("expected output to be rejected: %s", raw)
			}
		})
	}
	t.Run("rule count limit", func(t *testing.T) {
		var builder strings.Builder
		builder.WriteString(`{"rules":[`)
		for index := 0; index < maxPluginHookRules+1; index++ {
			if index > 0 {
				builder.WriteString(",")
			}
			fmt.Fprintf(&builder, `{"match_type":"domain","value":"host%d.example.com"}`, index)
		}
		builder.WriteString(`]}`)
		if _, err := ValidatePluginRoutingOutput(json.RawMessage(builder.String()), "direct"); err == nil || !strings.Contains(err.Error(), "数量") {
			t.Fatalf("expected rule count limit error, got %v", err)
		}
	})
	t.Run("output size limit", func(t *testing.T) {
		raw := `{"rules":[{"match_type":"domain","value":"example.com"}]}`
		raw += strings.Repeat(" ", maxPluginHookOutput)
		if _, err := ValidatePluginRoutingOutput(json.RawMessage(raw), "direct"); err == nil || !strings.Contains(err.Error(), "上限") {
			t.Fatalf("expected output size error, got %v", err)
		}
	})
}
