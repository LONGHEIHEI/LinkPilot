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

func TestBuildRulesEnabledCoversCommonGitHosts(t *testing.T) {
	cfg := defaultConfig()
	cfg.IncludeRouting = true
	output, err := buildRules(cfg)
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
		t.Fatalf("expected 10 enabled domains, got %d", len(output.Rules))
	}
	for _, expected := range []string{"github.com", "codeload.github.com", "raw.githubusercontent.com", "gitlab.com", "gitee.com", "bitbucket.org", "codeberg.org", "gitea.com", "git.sr.ht", "sourceforge.net"} {
		if !seen[expected] {
			t.Fatalf("missing enabled domain %q", expected)
		}
	}
}

func TestBuildRulesFiltersGroupsAndExtraDomains(t *testing.T) {
	cfg := defaultConfig()
	cfg.IncludeRouting = true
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
	cfg.IncludeRouting = true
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
	cfg.IncludeRouting = true
	cfg.ExtraDomains = []string{"https://bad.example/path"}
	if _, err := buildRules(cfg); err == nil {
		t.Fatal("expected invalid extra domain to fail")
	}
}

func TestBuildFilesEmptyWithoutPrefix(t *testing.T) {
	files, err := buildFiles(defaultConfig())
	if err != nil {
		t.Fatalf("buildFiles: %v", err)
	}
	if len(files.Files) != 0 {
		t.Fatalf("expected no files without prefix, got %+v", files.Files)
	}
}

func TestBuildFilesManagedDisabled(t *testing.T) {
	cfg := defaultConfig()
	cfg.AccelerationPrefix = "https://proxy.example/"
	cfg.ManageGitConfig = false
	files, err := buildFiles(cfg)
	if err != nil {
		t.Fatalf("buildFiles: %v", err)
	}
	if len(files.Files) != 0 {
		t.Fatalf("expected no files when git config management disabled, got %+v", files.Files)
	}
}

func TestBuildFilesDefaultGitHubPrefixNormalization(t *testing.T) {
	cfg := defaultConfig()
	cfg.AccelerationPrefix = " https://proxy.example "
	files, err := buildFiles(cfg)
	if err != nil {
		t.Fatalf("buildFiles: %v", err)
	}
	if len(files.Files) != 1 {
		t.Fatalf("expected 1 file, got %+v", files.Files)
	}
	if files.Files[0].Target != "git_config" {
		t.Fatalf("unexpected target %q", files.Files[0].Target)
	}
	want := "[url \"https://proxy.example/\"]\n\tinsteadOf = https://github.com/\n"
	if files.Files[0].Content != want {
		t.Fatalf("unexpected block content:\nwant %q\ngot  %q", want, files.Files[0].Content)
	}
}

func TestBuildFilesMultipleHostsGroupedAndSorted(t *testing.T) {
	cfg := defaultConfig()
	cfg.AccelerationPrefix = "https://global.example/mirror"
	cfg.AccelerateGitHub = true
	cfg.AccelerateGitLab = true
	cfg.AccelerateGitee = false
	cfg.AccelerateBitbucket = true
	cfg.HostPrefixes = []string{
		"github.com=https://gh.example/",
		"GitLab.com = https://gl.example/ /ignore",
	}
	// The second host prefix is intentionally invalid and must be rejected.
	if _, err := buildFiles(cfg); err == nil {
		t.Fatal("expected invalid whitespace prefix to fail")
	}

	cfg.HostPrefixes = []string{
		"github.com=https://gh.example/",
		"GitLab.com = https://gl.example/",
	}
	files, err := buildFiles(cfg)
	if err != nil {
		t.Fatalf("buildFiles: %v", err)
	}
	if len(files.Files) != 1 {
		t.Fatalf("expected 1 file, got %+v", files.Files)
	}
	want := strings.Join([]string{
		`[url "https://gh.example/"]`,
		"\tinsteadOf = https://github.com/",
		``,
		`[url "https://gl.example/"]`,
		"\tinsteadOf = https://gitlab.com/",
		``,
		`[url "https://global.example/mirror/"]`,
		"\tinsteadOf = https://bitbucket.org/",
		"",
	}, "\n")
	if files.Files[0].Content != want {
		t.Fatalf("unexpected grouped block:\nwant %q\ngot  %q", want, files.Files[0].Content)
	}
}

func TestBuildFilesHostPrefixImpliesHostWithoutGlobal(t *testing.T) {
	cfg := defaultConfig()
	cfg.AccelerateGitHub = false
	cfg.HostPrefixes = []string{"git.example.com=https://gitproxy.example/"}
	files, err := buildFiles(cfg)
	if err != nil {
		t.Fatalf("buildFiles: %v", err)
	}
	if len(files.Files) != 1 {
		t.Fatalf("expected 1 file, got %+v", files.Files)
	}
	want := "[url \"https://gitproxy.example/\"]\n\tinsteadOf = https://git.example.com/\n"
	if files.Files[0].Content != want {
		t.Fatalf("unexpected content:\nwant %q\ngot  %q", want, files.Files[0].Content)
	}
}

func TestBuildFilesCustomAndOtherHosts(t *testing.T) {
	cfg := defaultConfig()
	cfg.AccelerationPrefix = "https://proxy.example/"
	cfg.AccelerateGitHub = false
	cfg.AccelerateOtherHosts = true
	cfg.CustomHosts = []string{"Custom.Example.COM.", "custom.example.com"}
	files, err := buildFiles(cfg)
	if err != nil {
		t.Fatalf("buildFiles: %v", err)
	}
	if len(files.Files) != 1 {
		t.Fatalf("expected 1 file, got %+v", files.Files)
	}
	content := files.Files[0].Content
	if strings.Count(content, "insteadOf =") != 5 {
		t.Fatalf("expected 5 insteadOf entries, got %q", content)
	}
	if strings.Count(content, "insteadOf = https://custom.example.com/") != 1 {
		t.Fatalf("expected deduplicated custom host, got %q", content)
	}
	for _, host := range []string{"codeberg.org", "gitea.com", "git.sr.ht", "sourceforge.net", "custom.example.com"} {
		if !strings.Contains(content, "insteadOf = https://"+host+"/") {
			t.Fatalf("missing host %q in %q", host, content)
		}
	}
}

func TestBuildFilesHostPrefixWithNoHostsSelectedStillHonored(t *testing.T) {
	cfg := defaultConfig()
	cfg.AccelerateGitHub = false
	cfg.HostPrefixes = []string{"unknown.example=https://prefix.example/"}
	files, err := buildFiles(cfg)
	if err != nil {
		t.Fatalf("buildFiles: %v", err)
	}
	if len(files.Files) != 1 || !strings.Contains(files.Files[0].Content, "insteadOf = https://unknown.example/") {
		t.Fatalf("expected host override to imply host, got %+v", files.Files)
	}
}

func TestBuildFilesRejectsInvalidInputs(t *testing.T) {
	cases := []struct {
		name string
		edit func(*config)
	}{
		{"missing scheme", func(c *config) { c.AccelerationPrefix = "proxy.example/" }},
		{"ftp scheme", func(c *config) { c.AccelerationPrefix = "ftp://proxy.example/" }},
		{"javascript scheme", func(c *config) { c.AccelerationPrefix = "javascript:alert(1)//" }},
		{"userinfo", func(c *config) { c.AccelerationPrefix = "https://user:pass@proxy.example/" }},
		{"query", func(c *config) { c.AccelerationPrefix = "https://proxy.example/?x=1" }},
		{"fragment", func(c *config) { c.AccelerationPrefix = "https://proxy.example/#frag" }},
		{"whitespace", func(c *config) { c.AccelerationPrefix = "https://proxy.example/a b/" }},
		{"quote", func(c *config) { c.AccelerationPrefix = "https://proxy.example/\"x/" }},
		{"single quote", func(c *config) { c.AccelerationPrefix = "https://proxy.example/'x/" }},
		{"control char", func(c *config) { c.AccelerationPrefix = "https://proxy.example/\x00" }},
		{"backslash", func(c *config) { c.AccelerationPrefix = "https://proxy.example/\\x" }},
		{"dot segment", func(c *config) { c.AccelerationPrefix = "https://proxy.example/a/../b/" }},
		{"single dot segment", func(c *config) { c.AccelerationPrefix = "https://proxy.example/./b/" }},
		{"missing host", func(c *config) { c.AccelerationPrefix = "https:///path" }},
		{"too long", func(c *config) { c.AccelerationPrefix = "https://proxy.example/" + strings.Repeat("a", 600) }},
		{"host prefix missing equals", func(c *config) { c.HostPrefixes = []string{"github.com"} }},
		{"host prefix invalid host", func(c *config) { c.HostPrefixes = []string{"https://github.com/=https://p.example/"} }},
		{"host prefix empty prefix", func(c *config) { c.HostPrefixes = []string{"github.com="} }},
		{"host prefix duplicate host", func(c *config) {
			c.HostPrefixes = []string{"github.com=https://a.example/", "GitHub.com=https://b.example/"}
		}},
		{"host prefix too many", func(c *config) {
			c.HostPrefixes = make([]string, 17)
			for i := range c.HostPrefixes {
				c.HostPrefixes[i] = "host" + itoa(i) + ".example=https://p.example/"
			}
		}},
		{"invalid custom host", func(c *config) { c.CustomHosts = []string{"https://bad.example/path"} }},
		{"too many custom hosts", func(c *config) {
			c.CustomHosts = make([]string, 33)
			for i := range c.CustomHosts {
				c.CustomHosts[i] = "host" + itoa(i) + ".example"
			}
		}},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			cfg := defaultConfig()
			tc.edit(&cfg)
			if _, err := buildFiles(cfg); err == nil {
				t.Fatal("expected invalid configuration to fail")
			}
		})
	}
}

func itoa(v int) string {
	if v == 0 {
		return "0"
	}
	digits := []byte{}
	for v > 0 {
		digits = append([]byte{byte('0' + v%10)}, digits...)
		v /= 10
	}
	return string(digits)
}
