package main

import "testing"

func TestBuildRulesDefaultsCoverCommonGitHosts(t *testing.T) {
	output, err := buildRules(defaultConfig())
	if err != nil {
		t.Fatalf("buildRules: %v", err)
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
	if len(output.Rules) != 10 {
		t.Fatalf("expected 10 default domains, got %d", len(output.Rules))
	}
	for _, expected := range []string{"github.com", "codeload.github.com", "gitlab.com", "gitee.com", "bitbucket.org", "codeberg.org", "gitea.com", "git.sr.ht", "sourceforge.net"} {
		if !seen[expected] {
			t.Fatalf("missing default domain %q", expected)
		}
	}
}

func TestBuildRulesFiltersGroupsAndExtraDomains(t *testing.T) {
	cfg := defaultConfig()
	cfg.IncludeGitHub = false
	cfg.IncludeGitLab = false
	cfg.IncludeGitee = false
	cfg.IncludeBitbucket = false
	cfg.IncludeOtherHosts = false
	cfg.ExtraDomains = []string{" Git.Internal.Example. ", "git.internal.example", ""}
	output, err := buildRules(cfg)
	if err != nil {
		t.Fatalf("buildRules: %v", err)
	}
	if len(output.Rules) != 1 || output.Rules[0].Value != "git.internal.example" {
		t.Fatalf("unexpected extra domains output: %+v", output.Rules)
	}

	cfg = defaultConfig()
	cfg.IncludeGitHub = false
	cfg.IncludeGitee = false
	cfg.IncludeBitbucket = false
	cfg.IncludeOtherHosts = false
	output, err = buildRules(cfg)
	if err != nil {
		t.Fatalf("buildRules gitlab-only: %v", err)
	}
	if len(output.Rules) != 1 || output.Rules[0].Value != "gitlab.com" {
		t.Fatalf("unexpected gitlab-only output: %+v", output.Rules)
	}
}

func TestBuildRulesRejectsInvalidExtraDomain(t *testing.T) {
	cfg := defaultConfig()
	cfg.ExtraDomains = []string{"https://bad.example/path"}
	if _, err := buildRules(cfg); err == nil {
		t.Fatal("expected invalid extra domain to fail")
	}
}
