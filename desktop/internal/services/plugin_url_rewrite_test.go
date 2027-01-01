package services

import (
	"context"
	"encoding/json"
	"strings"
	"testing"
)

func TestValidatePluginURLRewriteInput(t *testing.T) {
	valid := []string{
		"https://github.com/owner/repo/releases/download/v1/app.zip",
		"http://example.com/file?token=abc",
		"  https://example.com/path  ",
		"https://example.com/a%20b/c",
	}
	for _, raw := range valid {
		got, err := ValidatePluginURLRewriteInput(raw)
		if err != nil {
			t.Fatalf("valid URL %q rejected: %v", raw, err)
		}
		if got != strings.TrimSpace(raw) {
			t.Fatalf("normalized URL mismatch for %q: %q", raw, got)
		}
	}
	invalid := map[string]string{
		"empty":          "",
		"spaces only":    "   ",
		"too long":       "https://example.com/" + strings.Repeat("a", pluginURLRewriteInputMaxLen),
		"relative":       "/owner/repo",
		"ftp":            "ftp://example.com/file",
		"javascript":     "javascript:alert(1)",
		"missing host":   "https:///path",
		"userinfo":       "https://user:pass@example.com/file",
		"fragment":       "https://example.com/file#frag",
		"empty fragment": "https://example.com/file#",
		"dot segment":    "https://example.com/a/./b",
		"dotdot segment": "https://example.com/a/../b",
		"inner space":    "https://example.com/a b",
		"control":        "https://example.com/\x01",
		"newline":        "https://example.com/\n",
		"quote":          "https://example.com/\"x",
		"angle":          "https://example.com/<x>",
		"backslash":      "https://example.com/\\x",
		"backtick":       "https://example.com/`x",
		"single quote":   "https://example.com/'x",
	}
	for name, raw := range invalid {
		t.Run(name, func(t *testing.T) {
			if _, err := ValidatePluginURLRewriteInput(raw); err == nil {
				t.Fatalf("invalid URL %q was accepted", raw)
			}
		})
	}
}

func rewriteJSON(t *testing.T, items ...map[string]any) json.RawMessage {
	t.Helper()
	encoded, err := json.Marshal(map[string]any{"rewrites": items})
	if err != nil {
		t.Fatalf("marshal rewrites: %v", err)
	}
	return encoded
}

func rewriteItem(id, category, label, description, acceleratedURL string) map[string]any {
	return map[string]any{
		"id":              id,
		"category":        category,
		"label":           label,
		"description":     description,
		"accelerated_url": acceleratedURL,
	}
}

func TestValidatePluginURLRewriteOutputValid(t *testing.T) {
	input := "https://github.com/owner/repo/archive/refs/heads/main.zip?download=1"
	t.Run("prefix concat", func(t *testing.T) {
		raw := rewriteJSON(t, rewriteItem(
			"github-archive", "archives", "GitHub 归档加速", "通过加速前缀下载。",
			"https://proxy.example/mirror/https://github.com/owner/repo/archive/refs/heads/main.zip?download=1",
		))
		rewrites, err := ValidatePluginURLRewriteOutput(raw, input)
		if err != nil {
			t.Fatalf("valid prefix concat rejected: %v", err)
		}
		if len(rewrites) != 1 || rewrites[0].ID != "github-archive" || rewrites[0].Category != "archives" {
			t.Fatalf("unexpected rewrites: %+v", rewrites)
		}
		if rewrites[0].PluginID != "" || rewrites[0].PluginName != "" {
			t.Fatalf("host must fill plugin identity: %+v", rewrites[0])
		}
	})
	t.Run("host swap same path and query", func(t *testing.T) {
		raw := rewriteJSON(t, rewriteItem(
			"mirror", "archives", "Mirror", "",
			"https://mirror.example/owner/repo/archive/refs/heads/main.zip?download=1",
		))
		rewrites, err := ValidatePluginURLRewriteOutput(raw, input)
		if err != nil || len(rewrites) != 1 {
			t.Fatalf("valid host swap rejected: rewrites=%+v err=%v", rewrites, err)
		}
	})
	t.Run("empty rewrites", func(t *testing.T) {
		rewrites, err := ValidatePluginURLRewriteOutput(json.RawMessage(`{"rewrites":[]}`), input)
		if err != nil || len(rewrites) != 0 {
			t.Fatalf("empty rewrites rejected: rewrites=%+v err=%v", rewrites, err)
		}
	})
	t.Run("multiple unique rewrites", func(t *testing.T) {
		raw := rewriteJSON(t,
			rewriteItem("a", "cat", "A", "", "https://a.example/"+input),
			rewriteItem("b", "cat", "B", "", "https://b.example/"+input),
		)
		rewrites, err := ValidatePluginURLRewriteOutput(raw, input)
		if err != nil || len(rewrites) != 2 {
			t.Fatalf("multiple rewrites rejected: rewrites=%+v err=%v", rewrites, err)
		}
	})
}

func TestValidatePluginURLRewriteOutputRejectsInvalid(t *testing.T) {
	input := "https://github.com/owner/repo/archive/refs/heads/main.zip"
	prefix := "https://proxy.example/"
	validItem := func() map[string]any {
		return rewriteItem("github", "archives", "Label", "Desc", prefix+input)
	}
	with := func(mutate func(map[string]any)) json.RawMessage {
		item := validItem()
		mutate(item)
		return rewriteJSON(t, item)
	}
	cases := map[string]json.RawMessage{
		"empty raw":         json.RawMessage(``),
		"missing rewrites":  json.RawMessage(`{}`),
		"null rewrites":     json.RawMessage(`{"rewrites":null}`),
		"wrong field name":  json.RawMessage(`{"items":[]}`),
		"rules shape":       json.RawMessage(`{"rules":[{"match_type":"domain","value":"github.com"}]}`),
		"unknown top field": json.RawMessage(`{"rewrites":[],"extra":true}`),
		"trailing content":  json.RawMessage(`{"rewrites":[]}{}`),
		"unknown item field": func() json.RawMessage {
			raw := rewriteJSON(t, validItem())
			return json.RawMessage(strings.Replace(string(raw), `"accelerated_url"`, `"url":"x","accelerated_url"`, 1))
		}(),
		"empty id":            with(func(m map[string]any) { m["id"] = "" }),
		"uppercase id":        with(func(m map[string]any) { m["id"] = "GitHub" }),
		"bad id chars":        with(func(m map[string]any) { m["id"] = "a/b" }),
		"long id":             with(func(m map[string]any) { m["id"] = strings.Repeat("a", 65) }),
		"bad category":        with(func(m map[string]any) { m["category"] = "Archives" }),
		"empty category":      with(func(m map[string]any) { m["category"] = "" }),
		"empty label":         with(func(m map[string]any) { m["label"] = "   " }),
		"long label":          with(func(m map[string]any) { m["label"] = strings.Repeat("a", pluginURLRewriteLabelMax+1) }),
		"label control":       with(func(m map[string]any) { m["label"] = "bad\x01label" }),
		"long description":    with(func(m map[string]any) { m["description"] = strings.Repeat("a", pluginURLRewriteDescMax+1) }),
		"amplify description": with(func(m map[string]any) { m["description"] = "bad\ndesc" }),
		"empty accelerated":   with(func(m map[string]any) { m["accelerated_url"] = "" }),
		"same url":            with(func(m map[string]any) { m["accelerated_url"] = input }),
		"same url case": with(func(m map[string]any) {
			m["accelerated_url"] = "https://GITHUB.com/owner/repo/archive/refs/heads/main.zip"
		}),
		"ftp accelerated":        with(func(m map[string]any) { m["accelerated_url"] = "ftp://proxy.example/" + input }),
		"javascript accelerated": with(func(m map[string]any) { m["accelerated_url"] = "javascript:alert(1)" }),
		"accelerated userinfo":   with(func(m map[string]any) { m["accelerated_url"] = "https://user:pass@proxy.example/" + input }),
		"prefix query":           with(func(m map[string]any) { m["accelerated_url"] = "https://proxy.example/?q=1/" + input }),
		"prefix fragment":        with(func(m map[string]any) { m["accelerated_url"] = "https://proxy.example/#f/" + input }),
		"prefix traversal":       with(func(m map[string]any) { m["accelerated_url"] = "https://proxy.example/a/../" + input }),
		"prefix dot":             with(func(m map[string]any) { m["accelerated_url"] = "https://proxy.example/./" + input }),
		"prefix missing slash":   with(func(m map[string]any) { m["accelerated_url"] = "https://proxy.example" + input }),
		"prefix too long": with(func(m map[string]any) {
			m["accelerated_url"] = "https://proxy.example/" + strings.Repeat("a", pluginURLRewritePrefixMax) + "/" + input
		}),
		"accelerated too long": with(func(m map[string]any) {
			m["accelerated_url"] = prefix + input + "?pad=" + strings.Repeat("a", pluginURLRewriteMaxLen)
		}),
		"accelerated control": with(func(m map[string]any) { m["accelerated_url"] = prefix + input + "\x7f" }),
		"accelerated quote":   with(func(m map[string]any) { m["accelerated_url"] = prefix + input + "\"" }),
		"host swap wrong path": with(func(m map[string]any) {
			m["accelerated_url"] = "https://mirror.example/owner/repo/archive/refs/heads/other.zip"
		}),
		"host swap extra path": with(func(m map[string]any) {
			m["accelerated_url"] = "https://mirror.example/x/owner/repo/archive/refs/heads/main.zip"
		}),
		"host swap query added": with(func(m map[string]any) {
			m["accelerated_url"] = "https://mirror.example/owner/repo/archive/refs/heads/main.zip?x=1"
		}),
		"host swap fragment": with(func(m map[string]any) {
			m["accelerated_url"] = "https://mirror.example/owner/repo/archive/refs/heads/main.zip#x"
		}),
		"host swap traversal": with(func(m map[string]any) {
			m["accelerated_url"] = "https://mirror.example/../owner/repo/archive/refs/heads/main.zip"
		}),
		"host swap userinfo": with(func(m map[string]any) {
			m["accelerated_url"] = "https://u:p@mirror.example/owner/repo/archive/refs/heads/main.zip"
		}),
		"host swap ftp": with(func(m map[string]any) {
			m["accelerated_url"] = "ftp://mirror.example/owner/repo/archive/refs/heads/main.zip"
		}),
		"duplicate id": rewriteJSON(t,
			rewriteItem("dup", "archives", "A", "", "https://a.example/"+input),
			rewriteItem("dup", "archives", "B", "", "https://b.example/"+input),
		),
		"duplicate url": rewriteJSON(t,
			rewriteItem("a", "archives", "A", "", "https://a.example/"+input),
			rewriteItem("b", "archives", "B", "", "https://a.example/"+input),
		),
	}
	// Duplicate host-swap URL too.
	cases["duplicate swapped url"] = rewriteJSON(t,
		rewriteItem("a", "archives", "A", "", "https://mirror.example/owner/repo/archive/refs/heads/main.zip"),
		rewriteItem("b", "archives", "B", "", "https://mirror.example/owner/repo/archive/refs/heads/main.zip"),
	)
	// Too many rewrites (>16) even when each URL is valid and unique.
	tooMany := make([]map[string]any, 0, pluginURLRewriteMaxPerHook+1)
	for i := 0; i <= pluginURLRewriteMaxPerHook; i++ {
		tooMany = append(tooMany, rewriteItem(
			"p"+strings.Repeat("a", 1+i),
			"archives",
			"Label",
			"",
			"https://mirror"+string(rune('a'+i))+".example/owner/repo/archive/refs/heads/main.zip",
		))
	}
	cases["too many rewrites"] = rewriteJSON(t, tooMany...)

	for name, raw := range cases {
		t.Run(name, func(t *testing.T) {
			if _, err := ValidatePluginURLRewriteOutput(raw, input); err == nil {
				t.Fatalf("invalid rewrite output %s was accepted: %s", name, raw)
			}
		})
	}
}

func TestPluginServicePreviewURLRewriteWithGitHubDownloadPlugin(t *testing.T) {
	service, _ := newPluginConfigTestService(t)
	packageDir := buildPluginPackage(t, "github-download", "github-download")
	const id = "linkpilot.github-download"
	if _, err := service.Install(packageDir); err != nil {
		t.Fatalf("Install: %v", err)
	}
	if _, err := service.Enable(id); err != nil {
		t.Fatalf("Enable: %v", err)
	}

	// Default config has no prefix, so no rewrite is offered.
	preview, err := service.PreviewURLRewrite(context.Background(), "https://github.com/o/r/archive/refs/heads/main.zip")
	if err != nil {
		t.Fatalf("PreviewURLRewrite default: %v", err)
	}
	if preview.Rewrites == nil || len(preview.Rewrites) != 0 {
		t.Fatalf("expected empty non-nil rewrites, got %+v", preview.Rewrites)
	}
	// Routing rules default to off.
	rules, err := service.PreviewRoutingRules(context.Background(), id, "direct")
	if err != nil {
		t.Fatalf("PreviewRoutingRules default: %v", err)
	}
	if len(rules.Rules) != 0 {
		t.Fatalf("expected no default routing rules, got %+v", rules.Rules)
	}

	if _, err := service.Configure(id, map[string]any{
		"acceleration_prefix": "https://proxy.example/gh",
	}); err != nil {
		t.Fatalf("Configure: %v", err)
	}
	original := "https://github.com/owner/repo/releases/download/v1.2.3/app.zip"
	preview, err = service.PreviewURLRewrite(context.Background(), original)
	if err != nil {
		t.Fatalf("PreviewURLRewrite: %v", err)
	}
	if preview.URL != original || len(preview.Rewrites) != 1 {
		t.Fatalf("unexpected preview: %+v", preview)
	}
	rewrite := preview.Rewrites[0]
	if rewrite.PluginID != id || rewrite.PluginName != "GitHub Download Accelerator" {
		t.Fatalf("unexpected plugin identity: %+v", rewrite)
	}
	if rewrite.ID != "github-release-asset" || rewrite.Category != "release-assets" {
		t.Fatalf("unexpected rewrite classification: %+v", rewrite)
	}
	if rewrite.AcceleratedURL != "https://proxy.example/gh/"+original {
		t.Fatalf("unexpected accelerated url: %q", rewrite.AcceleratedURL)
	}
	if rewrite.Label == "" || rewrite.Description == "" {
		t.Fatalf("missing label/description: %+v", rewrite)
	}
	// Unsupported URLs produce an empty result without error.
	preview, err = service.PreviewURLRewrite(context.Background(), "https://example.com/app.zip")
	if err != nil || len(preview.Rewrites) != 0 {
		t.Fatalf("unsupported URL: preview=%+v err=%v", preview, err)
	}
	// Disabled category yields no rewrite.
	if _, err := service.Configure(id, map[string]any{
		"acceleration_prefix":       "https://proxy.example/",
		"accelerate_release_assets": false,
	}); err != nil {
		t.Fatalf("Configure disable category: %v", err)
	}
	preview, err = service.PreviewURLRewrite(context.Background(), original)
	if err != nil || len(preview.Rewrites) != 0 {
		t.Fatalf("disabled category should not rewrite: preview=%+v err=%v", preview, err)
	}
	// Invalid input URLs are rejected before any plugin runs.
	for _, raw := range []string{"", "not a url", "ftp://example.com/x", "https://user:pass@example.com/x", "https://example.com/a#frag"} {
		if _, err := service.PreviewURLRewrite(context.Background(), raw); err == nil {
			t.Fatalf("expected invalid input %q to fail", raw)
		}
	}
	// Disabled plugins are skipped.
	if _, err := service.Enable(id); err != nil {
		t.Fatalf("Enable again: %v", err)
	}
	if _, err := service.Configure(id, map[string]any{
		"acceleration_prefix":       "https://proxy.example/",
		"accelerate_release_assets": true,
	}); err != nil {
		t.Fatalf("Configure restore category: %v", err)
	}
	if _, err := service.Disable(id); err != nil {
		t.Fatalf("Disable: %v", err)
	}
	preview, err = service.PreviewURLRewrite(context.Background(), original)
	if err != nil || len(preview.Rewrites) != 0 {
		t.Fatalf("disabled plugin should be skipped: preview=%+v err=%v", preview, err)
	}
}
