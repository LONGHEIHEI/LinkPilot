package plugins

import (
	"encoding/json"
	"strings"
	"testing"
)

func TestVersionParseCompareAndConstraints(t *testing.T) {
	versions := []string{"0.1.0", "1.0.0", "1.0.0-alpha", "1.0.0-alpha.1", "1.0.0-beta", "1.2.3+build.5"}
	for _, raw := range versions {
		parsed, err := ParseVersion(raw)
		if err != nil {
			t.Fatalf("ParseVersion(%q): %v", raw, err)
		}
		if parsed.String() != raw {
			t.Fatalf("round trip %q -> %q", raw, parsed.String())
		}
	}
	for _, invalid := range []string{"", "1", "1.0", "v1.0.0", "1.0.0.0", "01.0.0", "1.0.0-", "1.0.0-01", "1.0.0+", "a.b.c"} {
		if _, err := ParseVersion(invalid); err == nil {
			t.Fatalf("expected ParseVersion(%q) to fail", invalid)
		}
	}
	ordered := []string{"1.0.0-alpha", "1.0.0-alpha.1", "1.0.0-alpha.beta", "1.0.0-beta", "1.0.0-beta.2", "1.0.0-beta.11", "1.0.0-rc.1", "1.0.0", "1.0.1", "1.1.0", "2.0.0"}
	for index := 0; index < len(ordered)-1; index++ {
		left, _ := ParseVersion(ordered[index])
		right, _ := ParseVersion(ordered[index+1])
		if left.Compare(right) >= 0 {
			t.Fatalf("expected %s < %s", ordered[index], ordered[index+1])
		}
	}
	buildA, _ := ParseVersion("1.0.0+one")
	buildB, _ := ParseVersion("1.0.0+two")
	if buildA.Compare(buildB) != 0 {
		t.Fatal("build metadata must not affect precedence")
	}

	constraint, err := ParseConstraint(">=1.0.0 <2.0.0")
	if err != nil {
		t.Fatalf("ParseConstraint: %v", err)
	}
	host := Version{Major: 1, Minor: 0, Patch: 0}
	if !constraint.Allows(host) {
		t.Fatal("host 1.0.0 should satisfy constraint")
	}
	two, _ := ParseVersion("2.0.0")
	if constraint.Allows(two) {
		t.Fatal("2.0.0 must not satisfy >=1.0.0 <2.0.0")
	}
	comma, err := ParseConstraint(">= 1.0.0, < 1.5.0")
	if err != nil {
		t.Fatalf("ParseConstraint comma: %v", err)
	}
	if !comma.Allows(Version{Major: 1, Minor: 4, Patch: 9}) {
		t.Fatal("1.4.9 should satisfy >= 1.0.0, < 1.5.0")
	}
	for _, invalid := range []string{"", ">=", "~1.0.0", "^1.0.0", ">=1.0", "1.0.0 || 2.0.0"} {
		if _, err := ParseConstraint(invalid); err == nil {
			t.Fatalf("expected ParseConstraint(%q) to fail", invalid)
		}
	}
}

func parseManifestMap(t *testing.T, build func(map[string]any)) (Manifest, error) {
	t.Helper()
	manifest := testManifest(t, testManifestOptions{})
	// Remove optional kind so defaults are exercised separately.
	manifest["capabilities"].([]map[string]any)[0]["kind"] = "hook"
	build(manifest)
	data, err := json.Marshal(manifest)
	if err != nil {
		t.Fatalf("marshal manifest: %v", err)
	}
	return ParseManifest(data)
}

func TestParseManifestValidAndDefaults(t *testing.T) {
	manifest := testManifest(t, testManifestOptions{})
	capability := manifest["capabilities"].([]map[string]any)[0]
	delete(capability, "kind")
	delete(capability, "timeout_ms")
	manifest["permissions"] = nil
	data, err := json.Marshal(manifest)
	if err != nil {
		t.Fatalf("marshal: %v", err)
	}
	parsed, err := ParseManifest(data)
	if err != nil {
		t.Fatalf("ParseManifest: %v", err)
	}
	if parsed.Capabilities[0].Kind != "hook" || parsed.Capabilities[0].TimeoutMS != defaultHookTimeoutMS {
		t.Fatalf("defaults not applied: %+v", parsed.Capabilities[0])
	}
	if parsed.Permissions == nil || len(parsed.Permissions) != 0 {
		t.Fatalf("permissions should normalize to empty slice: %#v", parsed.Permissions)
	}
	if !parsed.Compatible() {
		t.Fatal("manifest should be compatible with current host")
	}
	clone := parsed.Clone()
	clone.Capabilities[0].TimeoutMS = 1234
	if parsed.Capabilities[0].TimeoutMS != defaultHookTimeoutMS {
		t.Fatal("Clone must deep-copy capabilities")
	}
}

func TestParseManifestStrictUnknownFields(t *testing.T) {
	cases := map[string]func(map[string]any){
		"top-level unknown": func(m map[string]any) { m["extra_field"] = true },
		"runtime unknown": func(m map[string]any) {
			m["runtime"].(map[string]any)["shell"] = true
		},
		"capability unknown": func(m map[string]any) {
			m["capabilities"].([]map[string]any)[0]["input"] = "x"
		},
		"permission unknown as object": func(m map[string]any) { m["permissions"] = []any{map[string]any{"name": "storage"}} },
		"schema unknown keyword": func(m map[string]any) {
			m["config_schema"] = map[string]any{
				"type": "object",
				"properties": map[string]any{
					"flag": map[string]any{"type": "boolean", "pattern": "^x$"},
				},
			}
		},
	}
	for name, mutate := range cases {
		t.Run(name, func(t *testing.T) {
			if _, err := parseManifestMap(t, mutate); err == nil {
				t.Fatal("expected manifest to be rejected")
			}
		})
	}
}

func TestParseManifestValidationRules(t *testing.T) {
	cases := map[string]func(map[string]any){
		"schema version":   func(m map[string]any) { m["schema_version"] = 2 },
		"bad id uppercase": func(m map[string]any) { m["id"] = "Test.Plugin" },
		"id traversal":     func(m map[string]any) { m["id"] = "../bad" },
		"bad id too short": func(m map[string]any) { m["id"] = "ab" },
		"bad version":      func(m map[string]any) { m["version"] = "1.0" },
		"bad host api":     func(m map[string]any) { m["host_api"] = "unknown" },
		"empty name":       func(m map[string]any) { m["name"] = "  " },
		"bad runtime type": func(m map[string]any) {
			m["runtime"].(map[string]any)["type"] = "wasm"
		},
		"absolute command": func(m map[string]any) {
			m["runtime"].(map[string]any)["command"] = "/helper"
		},
		"traversal command": func(m map[string]any) {
			m["runtime"].(map[string]any)["command"] = "../helper"
		},
		"backslash command": func(m map[string]any) {
			m["runtime"].(map[string]any)["command"] = "dir\\helper"
		},
		"drive command": func(m map[string]any) {
			m["runtime"].(map[string]any)["command"] = "C:helper"
		},
		"manifest as command": func(m map[string]any) {
			m["runtime"].(map[string]any)["command"] = "plugin.json"
		},
		"no capabilities": func(m map[string]any) { m["capabilities"] = []any{} },
		"unknown hook": func(m map[string]any) {
			capability := m["capabilities"].([]map[string]any)[0]
			capability["name"] = "network.firewall"
			capability["method"] = "hooks/network.firewall"
		},
		"method mismatch": func(m map[string]any) {
			m["capabilities"].([]map[string]any)[0]["method"] = "hooks/other"
		},
		"config.files without permission": func(m map[string]any) {
			m["capabilities"] = []map[string]any{{
				"name": "config.files", "kind": "hook", "method": "hooks/config.files", "timeout_ms": 5000,
			}}
		},
		"config.files wrong method": func(m map[string]any) {
			m["permissions"] = []string{"config_files"}
			m["capabilities"] = []map[string]any{{
				"name": "config.files", "kind": "hook", "method": "hooks/routing.rules", "timeout_ms": 5000,
			}}
		},
		"unknown capability kind": func(m map[string]any) {
			m["capabilities"].([]map[string]any)[0]["kind"] = "event"
		},
		"duplicate capability": func(m map[string]any) {
			first := m["capabilities"].([]map[string]any)[0]
			m["capabilities"] = []map[string]any{first, first}
		},
		"timeout too small": func(m map[string]any) {
			m["capabilities"].([]map[string]any)[0]["timeout_ms"] = 10
		},
		"timeout too large": func(m map[string]any) {
			m["capabilities"].([]map[string]any)[0]["timeout_ms"] = 60000
		},
		"unknown permission":   func(m map[string]any) { m["permissions"] = []string{"network"} },
		"duplicate permission": func(m map[string]any) { m["permissions"] = []string{"storage", "storage"} },
		"empty permission":     func(m map[string]any) { m["permissions"] = []string{""} },
		"schema root array": func(m map[string]any) {
			m["config_schema"] = map[string]any{"type": "array", "items": map[string]any{"type": "string"}}
		},
		"schema property camelCase": func(m map[string]any) {
			m["config_schema"] = map[string]any{
				"type": "object",
				"properties": map[string]any{
					"badName": map[string]any{"type": "string"},
				},
			}
		},
		"schema required undeclared": func(m map[string]any) {
			m["config_schema"] = map[string]any{
				"type":       "object",
				"properties": map[string]any{"flag": map[string]any{"type": "boolean"}},
				"required":   []string{"missing"},
			}
		},
		"schema invalid default": func(m map[string]any) {
			m["config_schema"] = map[string]any{
				"type": "object",
				"properties": map[string]any{
					"count": map[string]any{"type": "integer", "default": "three"},
				},
			}
		},
		"schema wrong constraint type": func(m map[string]any) {
			m["config_schema"] = map[string]any{
				"type": "object",
				"properties": map[string]any{
					"name": map[string]any{"type": "string", "minimum": 1},
				},
			}
		},
	}
	for name, mutate := range cases {
		t.Run(name, func(t *testing.T) {
			if _, err := parseManifestMap(t, mutate); err == nil {
				t.Fatal("expected manifest to be rejected")
			} else if strings.TrimSpace(err.Error()) == "" {
				t.Fatal("expected a readable error")
			}
		})
	}
}

func TestParseManifestAcceptsConfigFilesHookWithPermission(t *testing.T) {
	manifest := testManifest(t, testManifestOptions{
		Permissions: []string{"config_files"},
		ExtraJSON: map[string]any{
			"capabilities": []map[string]any{
				{"name": "routing.rules", "kind": "hook", "method": "hooks/routing.rules", "timeout_ms": 5000},
				{"name": "config.files", "kind": "hook", "method": "hooks/config.files", "timeout_ms": 5000},
			},
		},
	})
	data, err := json.Marshal(manifest)
	if err != nil {
		t.Fatalf("marshal: %v", err)
	}
	parsed, err := ParseManifest(data)
	if err != nil {
		t.Fatalf("ParseManifest: %v", err)
	}
	if _, ok := parsed.HookCapability(HookConfigFiles); !ok {
		t.Fatal("config.files capability missing")
	}
	if !parsed.Compatible() {
		t.Fatal("host API 1.2.0 must satisfy >=1.0.0 <2.0.0")
	}
}

func TestParseManifestAcceptsURLRewritesHook(t *testing.T) {
	manifest := testManifest(t, testManifestOptions{
		ExtraJSON: map[string]any{
			"capabilities": []map[string]any{
				{"name": "url.rewrites", "kind": "hook", "method": "hooks/url.rewrites", "timeout_ms": 5000},
			},
		},
	})
	data, err := json.Marshal(manifest)
	if err != nil {
		t.Fatalf("marshal: %v", err)
	}
	parsed, err := ParseManifest(data)
	if err != nil {
		t.Fatalf("ParseManifest: %v", err)
	}
	if _, ok := parsed.HookCapability(HookURLRewrites); !ok {
		t.Fatal("url.rewrites capability missing")
	}
	if !parsed.Compatible() {
		t.Fatal("host API 1.2.0 must satisfy >=1.0.0 <2.0.0")
	}
}

func TestParseManifestRejectsURLRewritesWithWrongMethod(t *testing.T) {
	manifest := testManifest(t, testManifestOptions{
		ExtraJSON: map[string]any{
			"capabilities": []map[string]any{
				{"name": "url.rewrites", "kind": "hook", "method": "hooks/routing.rules", "timeout_ms": 5000},
			},
		},
	})
	data, _ := json.Marshal(manifest)
	if _, err := ParseManifest(data); err == nil {
		t.Fatal("expected mismatched url.rewrites hook method to be rejected")
	}
}

func TestManifestCompatibilityRejectsOlderHostAPIForURLRewrites(t *testing.T) {
	manifest := testManifest(t, testManifestOptions{
		ExtraJSON: map[string]any{
			"host_api": ">=1.2.0 <2.0.0",
			"capabilities": []map[string]any{
				{"name": "url.rewrites", "kind": "hook", "method": "hooks/url.rewrites", "timeout_ms": 5000},
			},
		},
	})
	data, _ := json.Marshal(manifest)
	parsed, err := ParseManifest(data)
	if err != nil {
		t.Fatalf("ParseManifest: %v", err)
	}
	if !parsed.Compatible() {
		t.Fatal("host API 1.2.0 must satisfy >=1.2.0 <2.0.0")
	}
}

func TestParseManifestRejectsTrailingAndOversized(t *testing.T) {
	manifest := testManifest(t, testManifestOptions{})
	data, _ := json.Marshal(manifest)
	if _, err := ParseManifest(append(append([]byte{}, data...), []byte(`{"extra":1}`)...)); err == nil {
		t.Fatal("expected trailing JSON value to be rejected")
	}
	oversized := append(append([]byte{}, data...), []byte(strings.Repeat(" ", maxManifestBytes))...)
	if _, err := ParseManifest(oversized); err == nil {
		t.Fatal("expected oversized manifest to be rejected")
	}
	if _, err := ParseManifest([]byte{0xff, 0xfe}); err == nil {
		t.Fatal("expected invalid UTF-8 manifest to be rejected")
	}
}
