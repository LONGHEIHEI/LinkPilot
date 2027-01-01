package main

import (
	"strings"
	"testing"
)

func TestBuildFilesDefaultNPMRC(t *testing.T) {
	output, err := buildFiles(defaultConfig())
	if err != nil {
		t.Fatalf("buildFiles: %v", err)
	}
	if len(output.Files) != 1 {
		t.Fatalf("expected 1 file, got %+v", output.Files)
	}
	if output.Files[0].Target != "npmrc" {
		t.Fatalf("unexpected target %q", output.Files[0].Target)
	}
	if output.Files[0].Content != "registry=https://registry.npmmirror.com/\n" {
		t.Fatalf("unexpected content %q", output.Files[0].Content)
	}
}

func TestBuildFilesScopedAndCustomRegistry(t *testing.T) {
	cfg := defaultConfig()
	cfg.Registry = "custom"
	cfg.CustomRegistry = "https://registry.example.com"
	cfg.ScopedRegistries = []string{"@Corp=https://npm.corp.example/registry", "@b= https://b.example.com/"}
	output, err := buildFiles(cfg)
	if err != nil {
		t.Fatalf("buildFiles: %v", err)
	}
	want := "registry=https://registry.example.com/\n@b:registry=https://b.example.com/\n@corp:registry=https://npm.corp.example/registry/\n"
	if output.Files[0].Content != want {
		t.Fatalf("unexpected content:\n%q\nwant:\n%q", output.Files[0].Content, want)
	}
}

func TestBuildFilesRespectsManageFlag(t *testing.T) {
	cfg := defaultConfig()
	cfg.ManageNpmRC = false
	output, err := buildFiles(cfg)
	if err != nil {
		t.Fatalf("buildFiles: %v", err)
	}
	if len(output.Files) != 0 {
		t.Fatalf("expected no files, got %+v", output.Files)
	}
}

func TestBuildFilesRejectsInvalidConfig(t *testing.T) {
	cases := []config{
		func() config { c := defaultConfig(); c.Registry = "custom"; return c }(),
		func() config { c := defaultConfig(); c.Registry = "custom"; c.CustomRegistry = "ftp://x"; return c }(),
		func() config {
			c := defaultConfig()
			c.Registry = "custom"
			c.CustomRegistry = "https://x.example/?token=abc"
			return c
		}(),
		func() config {
			c := defaultConfig()
			c.Registry = "custom"
			c.CustomRegistry = "https://user:secret@x.example"
			return c
		}(),
		func() config { c := defaultConfig(); c.Registry = "unknown"; return c }(),
		func() config { c := defaultConfig(); c.ScopedRegistries = []string{"@scope"}; return c }(),
		func() config { c := defaultConfig(); c.ScopedRegistries = []string{"bad=https://x.example"}; return c }(),
		func() config {
			c := defaultConfig()
			c.ScopedRegistries = []string{"@a=https://x.example"}
			c.ScopedRegistries = append(c.ScopedRegistries, "@A=https://y.example")
			return c
		}(),
	}
	for index, cfg := range cases {
		if _, err := buildFiles(cfg); err == nil {
			t.Fatalf("case %d: expected error", index)
		}
	}
}

func TestBuildRulesDefaultsAndCustom(t *testing.T) {
	output, err := buildRules(defaultConfig())
	if err != nil {
		t.Fatalf("buildRules: %v", err)
	}
	if len(output.Rules) != 0 {
		t.Fatalf("routing must default to disabled, got %+v", output.Rules)
	}

	cfg := defaultConfig()
	cfg.IncludeRouting = true
	output, err = buildRules(cfg)
	if err != nil {
		t.Fatalf("buildRules enabled: %v", err)
	}
	if len(output.Rules) != 1 || output.Rules[0].Value != "registry.npmmirror.com" || output.Rules[0].MatchType != "domain" {
		t.Fatalf("unexpected enabled rules: %+v", output.Rules)
	}

	cfg.Registry = "npmjs"
	cfg.ScopedRegistries = []string{"@corp=https://npm.corp.example/registry"}
	cfg.ExtraDomains = []string{"registry.example.com", "registry.example.com"}
	output, err = buildRules(cfg)
	if err != nil {
		t.Fatalf("buildRules: %v", err)
	}
	values := make([]string, 0, len(output.Rules))
	for _, item := range output.Rules {
		values = append(values, item.Value)
	}
	want := "npm.corp.example,registry.example.com,registry.npmjs.org"
	if strings.Join(values, ",") != want {
		t.Fatalf("unexpected rules %v, want %s", values, want)
	}

	cfg.IncludeRouting = false
	output, err = buildRules(cfg)
	if err != nil {
		t.Fatalf("buildRules disabled: %v", err)
	}
	if len(output.Rules) != 0 {
		t.Fatalf("expected no routing rules, got %+v", output.Rules)
	}
}

func TestBuildRulesRejectsInvalidExtraDomain(t *testing.T) {
	cfg := defaultConfig()
	cfg.IncludeRouting = true
	cfg.ExtraDomains = []string{"https://bad.example/path"}
	if _, err := buildRules(cfg); err == nil {
		t.Fatal("expected invalid extra domain error")
	}
}
