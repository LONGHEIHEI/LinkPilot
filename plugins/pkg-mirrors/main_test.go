package main

import "testing"

func TestBuildFilesDefaults(t *testing.T) {
	output, err := buildFiles(defaultConfig())
	if err != nil {
		t.Fatalf("buildFiles: %v", err)
	}
	if len(output.Files) != 3 {
		t.Fatalf("expected 3 files, got %+v", output.Files)
	}
	byTarget := map[string]string{}
	for _, file := range output.Files {
		byTarget[file.Target] = file.Content
	}
	if got := byTarget["pip_conf"]; got != "[global]\nindex-url = https://pypi.tuna.tsinghua.edu.cn/simple\n" {
		t.Fatalf("unexpected pip_conf: %q", got)
	}
	if got := byTarget["uv_toml"]; got != "[[index]]\nurl = \"https://pypi.tuna.tsinghua.edu.cn/simple\"\ndefault = true\n" {
		t.Fatalf("unexpected uv_toml: %q", got)
	}
	wantCargo := "[source.crates-io]\nreplace-with = \"linkpilot-mirror\"\n\n[source.linkpilot-mirror]\nregistry = \"sparse+https://rsproxy.cn/index/\"\n"
	if got := byTarget["cargo_config"]; got != wantCargo {
		t.Fatalf("unexpected cargo_config: %q", got)
	}
}

func TestBuildFilesRespectsFlagsAndOfficialRust(t *testing.T) {
	cfg := defaultConfig()
	cfg.ManagePip = false
	cfg.ManageUV = false
	cfg.RustMirror = "official"
	output, err := buildFiles(cfg)
	if err != nil {
		t.Fatalf("buildFiles: %v", err)
	}
	if len(output.Files) != 1 || output.Files[0].Target != "cargo_config" {
		t.Fatalf("unexpected files: %+v", output.Files)
	}
	if output.Files[0].Content != "# LinkPilot: 使用官方 crates.io 源，无需配置镜像。\n" {
		t.Fatalf("unexpected official cargo content: %q", output.Files[0].Content)
	}

	cfg = defaultConfig()
	cfg.ManagePip = false
	cfg.ManageUV = false
	cfg.ManageCargo = false
	output, err = buildFiles(cfg)
	if err != nil {
		t.Fatalf("buildFiles none: %v", err)
	}
	if len(output.Files) != 0 {
		t.Fatalf("expected no files, got %+v", output.Files)
	}
}

func TestBuildFilesCustomMirrors(t *testing.T) {
	cfg := defaultConfig()
	cfg.PythonMirror = "custom"
	cfg.PythonCustomIndex = "https://pypi.example.com/simple"
	cfg.RustMirror = "custom"
	cfg.RustCustomRegistry = "sparse+https://crates.example.com/index/"
	output, err := buildFiles(cfg)
	if err != nil {
		t.Fatalf("buildFiles: %v", err)
	}
	byTarget := map[string]string{}
	for _, file := range output.Files {
		byTarget[file.Target] = file.Content
	}
	if byTarget["pip_conf"] != "[global]\nindex-url = https://pypi.example.com/simple\n" {
		t.Fatalf("unexpected pip_conf: %q", byTarget["pip_conf"])
	}
	if byTarget["cargo_config"] != "[source.crates-io]\nreplace-with = \"linkpilot-mirror\"\n\n[source.linkpilot-mirror]\nregistry = \"sparse+https://crates.example.com/index/\"\n" {
		t.Fatalf("unexpected cargo_config: %q", byTarget["cargo_config"])
	}

	// A plain https URL is normalized to a sparse registry.
	cfg.RustCustomRegistry = "https://crates.example.com/index/"
	output, err = buildFiles(cfg)
	if err != nil {
		t.Fatalf("buildFiles plain rust url: %v", err)
	}
	for _, file := range output.Files {
		if file.Target == "cargo_config" && file.Content != "[source.crates-io]\nreplace-with = \"linkpilot-mirror\"\n\n[source.linkpilot-mirror]\nregistry = \"sparse+https://crates.example.com/index/\"\n" {
			t.Fatalf("unexpected normalized cargo_config: %q", file.Content)
		}
	}
}

func TestBuildFilesRejectsInvalidConfig(t *testing.T) {
	cases := []config{
		func() config { c := defaultConfig(); c.PythonMirror = "custom"; return c }(),
		func() config {
			c := defaultConfig()
			c.PythonMirror = "custom"
			c.PythonCustomIndex = "file:///tmp/x"
			return c
		}(),
		func() config {
			c := defaultConfig()
			c.PythonMirror = "custom"
			c.PythonCustomIndex = "https://x.example/simple?token=abc"
			return c
		}(),
		func() config {
			c := defaultConfig()
			c.PythonMirror = "custom"
			c.PythonCustomIndex = "https://x.example/\"bad"
			return c
		}(),
		func() config { c := defaultConfig(); c.PythonMirror = "bogus"; return c }(),
		func() config { c := defaultConfig(); c.RustMirror = "custom"; return c }(),
		func() config {
			c := defaultConfig()
			c.RustMirror = "custom"
			c.RustCustomRegistry = "sparse+ftp://x.example"
			return c
		}(),
		func() config { c := defaultConfig(); c.RustMirror = "bogus"; return c }(),
	}
	for index, cfg := range cases {
		if _, err := buildFiles(cfg); err == nil {
			t.Fatalf("case %d: expected error", index)
		}
	}
}

func TestBuildRulesDefaultsAndFilters(t *testing.T) {
	output, err := buildRules(defaultConfig())
	if err != nil {
		t.Fatalf("buildRules: %v", err)
	}
	if len(output.Rules) != 0 {
		t.Fatalf("routing must default to disabled, got %+v", output.Rules)
	}

	enabled := defaultConfig()
	enabled.IncludeRouting = true
	enabled.IncludePythonRouting = true
	enabled.IncludeRustRouting = true
	output, err = buildRules(enabled)
	if err != nil {
		t.Fatalf("buildRules enabled: %v", err)
	}
	seen := map[string]bool{}
	for _, item := range output.Rules {
		if item.MatchType != "domain" {
			t.Fatalf("unexpected match type %q", item.MatchType)
		}
		seen[item.Value] = true
	}
	for _, expected := range []string{
		"pypi.tuna.tsinghua.edu.cn", "mirrors.tuna.tsinghua.edu.cn", "rsproxy.cn",
	} {
		if !seen[expected] {
			t.Fatalf("missing expected domain %q", expected)
		}
	}

	cfg := defaultConfig()
	cfg.PythonMirror = "official"
	cfg.RustMirror = "official"
	cfg.IncludeRouting = true
	cfg.IncludePythonRouting = true
	cfg.IncludeRustRouting = false
	cfg.ExtraDomains = []string{"Extra.Example.COM.", "extra.example.com"}
	output, err = buildRules(cfg)
	if err != nil {
		t.Fatalf("buildRules official: %v", err)
	}
	seen = map[string]bool{}
	for _, item := range output.Rules {
		seen[item.Value] = true
	}
	if !seen["pypi.org"] || !seen["files.pythonhosted.org"] || !seen["extra.example.com"] {
		t.Fatalf("missing official or extra domains: %+v", output.Rules)
	}
	if seen["crates.io"] || seen["rsproxy.cn"] {
		t.Fatalf("rust routing should be filtered out: %+v", output.Rules)
	}

	cfg.IncludeRouting = false
	output, err = buildRules(cfg)
	if err != nil {
		t.Fatalf("buildRules disabled: %v", err)
	}
	if len(output.Rules) != 0 {
		t.Fatalf("expected no rules, got %+v", output.Rules)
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
