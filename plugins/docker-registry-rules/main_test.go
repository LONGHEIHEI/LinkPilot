package main

import (
	"testing"
)

func TestBuildRulesDefaultsIncludeAllGroups(t *testing.T) {
	output, err := buildRules(defaultConfig())
	if err != nil {
		t.Fatalf("buildRules: %v", err)
	}
	if len(output.Rules) != 14 {
		t.Fatalf("expected 14 default domains, got %d", len(output.Rules))
	}
	seen := map[string]bool{}
	for index, item := range output.Rules {
		if item.MatchType != "domain" {
			t.Fatalf("rule %d has match type %q", index, item.MatchType)
		}
		seen[item.Value] = true
		if index > 0 && output.Rules[index-1].Value >= item.Value {
			t.Fatalf("rules are not sorted: %q then %q", output.Rules[index-1].Value, item.Value)
		}
	}
	for _, expected := range []string{"docker.io", "registry-1.docker.io", "ghcr.io", "quay.io", "registry.k8s.io", "public.ecr.aws"} {
		if !seen[expected] {
			t.Fatalf("missing default domain %q", expected)
		}
	}
}

func TestBuildRulesFiltersGroupsAndExtraDomains(t *testing.T) {
	cfg := defaultConfig()
	cfg.IncludeDockerHub = false
	cfg.IncludeGHCR = false
	cfg.IncludeQuay = false
	cfg.IncludeK8s = false
	cfg.IncludePublicECR = false
	cfg.ExtraDomains = []string{" Registry.Example.COM. ", "registry.example.com", ""}
	output, err := buildRules(cfg)
	if err != nil {
		t.Fatalf("buildRules: %v", err)
	}
	if len(output.Rules) != 1 || output.Rules[0].Value != "registry.example.com" {
		t.Fatalf("unexpected extra domains output: %+v", output.Rules)
	}
}

func TestBuildRulesRejectsInvalidExtraDomain(t *testing.T) {
	cfg := defaultConfig()
	cfg.ExtraDomains = []string{"https://bad.example/path"}
	if _, err := buildRules(cfg); err == nil {
		t.Fatal("expected invalid extra domain to fail")
	}
}
