package main

import "testing"

func TestBuildRulesDefaultsCoverWebDownloadCloneAndAPI(t *testing.T) {
	output, err := buildRules(defaultConfig())
	if err != nil {
		t.Fatalf("buildRules: %v", err)
	}
	if len(output.Rules) == 0 {
		t.Fatal("expected default rules")
	}
	seen := map[string]bool{}
	for index, item := range output.Rules {
		if item.MatchType != "domain" {
			t.Fatalf("rule %d has match type %q", index, item.MatchType)
		}
		if seen[item.Value] {
			t.Fatalf("duplicate rule %q", item.Value)
		}
		seen[item.Value] = true
		if index > 0 && output.Rules[index-1].Value >= item.Value {
			t.Fatalf("rules are not sorted: %q then %q", output.Rules[index-1].Value, item.Value)
		}
	}
	for _, expected := range []string{
		"github.com",
		"github.githubassets.com",
		"avatars.githubusercontent.com",
		"private-user-images.githubusercontent.com",
		"gist.github.com",
		"github.io",
		"api.github.com",
		"codeload.github.com",
		"objects.githubusercontent.com",
		"release-assets.githubusercontent.com",
		"raw.githubusercontent.com",
	} {
		if !seen[expected] {
			t.Fatalf("missing default domain %q", expected)
		}
	}
}

func TestBuildRulesFiltersGroupsAndExtraDomains(t *testing.T) {
	cfg := defaultConfig()
	cfg.IncludeWeb = false
	cfg.IncludeAPI = false
	cfg.IncludeDownload = false
	cfg.IncludeClone = false
	cfg.ExtraDomains = []string{" Objects.Example.COM. ", "objects.example.com", ""}
	output, err := buildRules(cfg)
	if err != nil {
		t.Fatalf("buildRules: %v", err)
	}
	if len(output.Rules) != 1 || output.Rules[0].Value != "objects.example.com" {
		t.Fatalf("unexpected extra domains output: %+v", output.Rules)
	}

	cfg = defaultConfig()
	cfg.IncludeWeb = false
	cfg.IncludeAPI = false
	cfg.IncludeDownload = false
	output, err = buildRules(cfg)
	if err != nil {
		t.Fatalf("buildRules clone-only: %v", err)
	}
	if len(output.Rules) != 2 {
		t.Fatalf("expected clone-only 2 domains, got %+v", output.Rules)
	}
}

func TestBuildRulesRejectsInvalidExtraDomain(t *testing.T) {
	cfg := defaultConfig()
	cfg.ExtraDomains = []string{"https://bad.example/path"}
	if _, err := buildRules(cfg); err == nil {
		t.Fatal("expected invalid extra domain to fail")
	}
}
