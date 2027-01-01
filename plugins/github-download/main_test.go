package main

import (
	"strings"
	"testing"
)

func TestBuildRulesDefaultsToDisabled(t *testing.T) {
	output, err := buildRules(defaultConfig())
	if err != nil {
		t.Fatalf("buildRules: %v", err)
	}
	if len(output.Rules) != 0 {
		t.Fatalf("routing must default to disabled, got %+v", output.Rules)
	}
}

func TestBuildRulesEnabledCoversWebDownloadCloneAndAPI(t *testing.T) {
	cfg := defaultConfig()
	cfg.IncludeRouting = true
	output, err := buildRules(cfg)
	if err != nil {
		t.Fatalf("buildRules: %v", err)
	}
	if len(output.Rules) == 0 {
		t.Fatal("expected enabled rules")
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
			t.Fatalf("missing enabled domain %q", expected)
		}
	}
}

func TestBuildRulesFiltersGroupsAndExtraDomains(t *testing.T) {
	cfg := defaultConfig()
	cfg.IncludeRouting = true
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
	cfg.IncludeRouting = true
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
	cfg.IncludeRouting = true
	cfg.ExtraDomains = []string{"https://bad.example/path"}
	if _, err := buildRules(cfg); err == nil {
		t.Fatal("expected invalid extra domain to fail")
	}
}

func TestBuildRewritesEmptyPrefixOrNoMatch(t *testing.T) {
	output, err := buildRewrites(defaultConfig(), "https://github.com/owner/repo/releases/download/v1/app.zip")
	if err != nil {
		t.Fatalf("buildRewrites: %v", err)
	}
	if len(output.Rewrites) != 0 {
		t.Fatalf("expected no rewrites without prefix, got %+v", output.Rewrites)
	}

	cfg := defaultConfig()
	cfg.AccelerationPrefix = "https://proxy.example/"
	output, err = buildRewrites(cfg, "https://example.com/file.zip")
	if err != nil {
		t.Fatalf("buildRewrites unsupported host: %v", err)
	}
	if len(output.Rewrites) != 0 {
		t.Fatalf("expected no rewrites for unsupported host, got %+v", output.Rewrites)
	}
	output, err = buildRewrites(cfg, "https://github.com/owner/repo")
	if err != nil {
		t.Fatalf("buildRewrites repo page: %v", err)
	}
	if len(output.Rewrites) != 0 {
		t.Fatalf("expected no rewrites for plain repo page, got %+v", output.Rewrites)
	}
}

func TestBuildRewritesClassification(t *testing.T) {
	cfg := defaultConfig()
	cfg.AccelerationPrefix = "https://proxy.example"
	cases := []struct {
		name     string
		url      string
		id       string
		category string
	}{
		{"release asset github", "https://github.com/owner/repo/releases/download/v1.0/app.zip", "github-release-asset", "release-assets"},
		{"release asset static host", "https://release-assets.githubusercontent.com/github-production-release-asset/1/app.zip", "github-release-asset", "release-assets"},
		{"archive zip", "https://github.com/owner/repo/archive/refs/heads/main.zip", "github-archive", "archives"},
		{"archive tar", "https://github.com/owner/repo/archive/refs/tags/v1.0.tar.gz", "github-archive", "archives"},
		{"raw github", "https://github.com/owner/repo/raw/main/README.md", "github-raw", "raw"},
		{"raw host", "https://raw.githubusercontent.com/owner/repo/main/README.md", "github-raw", "raw"},
		{"gist raw host", "https://gist.githubusercontent.com/user/id/raw/abc/file.txt", "github-gist-raw", "gist-raw"},
		{"gist raw page", "https://gist.github.com/user/id/raw/abc/file.txt", "github-gist-raw", "gist-raw"},
		{"codeload zip", "https://codeload.github.com/owner/repo/zip/refs/heads/main", "github-codeload", "codeload"},
		{"codeload tar", "https://codeload.github.com/owner/repo/tar.gz/refs/tags/v1", "github-codeload", "codeload"},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			output, err := buildRewrites(cfg, tc.url)
			if err != nil {
				t.Fatalf("buildRewrites: %v", err)
			}
			if len(output.Rewrites) != 1 {
				t.Fatalf("expected 1 rewrite, got %+v", output.Rewrites)
			}
			got := output.Rewrites[0]
			if got.ID != tc.id || got.Category != tc.category {
				t.Fatalf("unexpected classification: %+v", got)
			}
			wantURL := "https://proxy.example/" + tc.url
			if got.AcceleratedURL != wantURL {
				t.Fatalf("unexpected rewritten url: want %q got %q", wantURL, got.AcceleratedURL)
			}
			if got.Label == "" || got.Description == "" {
				t.Fatalf("expected label and description, got %+v", got)
			}
		})
	}
}

func TestBuildRewritesCategoryToggles(t *testing.T) {
	cases := []struct {
		name string
		edit func(*config)
		url  string
	}{
		{"release disabled", func(c *config) { c.AccelerateReleaseAssets = false }, "https://github.com/o/r/releases/download/v1/a.zip"},
		{"archives disabled", func(c *config) { c.AccelerateArchives = false }, "https://github.com/o/r/archive/refs/heads/main.zip"},
		{"raw disabled", func(c *config) { c.AccelerateRaw = false }, "https://raw.githubusercontent.com/o/r/main/README.md"},
		{"gist disabled", func(c *config) { c.AccelerateGistRaw = false }, "https://gist.githubusercontent.com/u/i/raw/a/f.txt"},
		{"codeload disabled", func(c *config) { c.AccelerateCodeload = false }, "https://codeload.github.com/o/r/zip/refs/heads/main"},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			cfg := defaultConfig()
			cfg.AccelerationPrefix = "https://proxy.example/"
			tc.edit(&cfg)
			output, err := buildRewrites(cfg, tc.url)
			if err != nil {
				t.Fatalf("buildRewrites: %v", err)
			}
			if len(output.Rewrites) != 0 {
				t.Fatalf("expected disabled category skipped, got %+v", output.Rewrites)
			}
		})
	}
}

func TestBuildRewritesRejectsUnsafeOrAmbiguousURLs(t *testing.T) {
	cfg := defaultConfig()
	cfg.AccelerationPrefix = "https://proxy.example/"
	urls := []string{
		"http://github.com/o/r/archive/main.zip",
		"HTTPS://github.com/o/r/archive/main.zip",
		"https://GitHub.com/o/r/archive/main.zip",
		"https://github.com:443/o/r/archive/main.zip",
		"https://user:pass@github.com/o/r/archive/main.zip",
		"https://github.com/o/r/archive/main.zip#frag",
		"https://github.com/o/r/../archive/main.zip",
		"https://github.com/o//r/archive/main.zip",
		"https://github.com/./r/archive/main.zip",
		"https://github.com/o/r/archive/",
		"javascript:alert(1)",
		"",
	}
	if _, err := buildRewrites(cfg, ""); err == nil {
		t.Fatal("expected empty url to fail")
	}
	// Non-empty unsafe URLs must return zero rewrites (without error) so other
	// plugins may still classify them.
	for _, raw := range urls {
		if raw == "" {
			continue
		}
		t.Run(raw, func(t *testing.T) {
			output, err := buildRewrites(cfg, raw)
			if err != nil {
				t.Fatalf("buildRewrites(%q) unexpected error: %v", raw, err)
			}
			if len(output.Rewrites) != 0 {
				t.Fatalf("buildRewrites(%q) expected no rewrites, got %+v", raw, output.Rewrites)
			}
		})
	}
}

func TestBuildRewritesRejectsInvalidPrefix(t *testing.T) {
	cases := []string{
		"proxy.example/",
		"ftp://proxy.example/",
		"https://user:pass@proxy.example/",
		"https://proxy.example/?token=1",
		"https://proxy.example/#frag",
		"https://proxy.example/a b/",
		"https://proxy.example/\"x/",
		"https://proxy.example/../x/",
		"https://proxy.example/a/./b/",
		"https:///path",
		"https://proxy.example/" + strings.Repeat("a", 600),
	}
	url := "https://github.com/o/r/archive/refs/heads/main.zip"
	for _, prefix := range cases {
		t.Run(prefix, func(t *testing.T) {
			cfg := defaultConfig()
			cfg.AccelerationPrefix = prefix
			if _, err := buildRewrites(cfg, url); err == nil {
				t.Fatal("expected invalid prefix to fail")
			}
		})
	}
}

func TestBuildRewritesEmptyURL(t *testing.T) {
	cfg := defaultConfig()
	cfg.AccelerationPrefix = "https://proxy.example/"
	if _, err := buildRewrites(cfg, "   "); err == nil {
		t.Fatal("expected empty url to fail")
	}
}
