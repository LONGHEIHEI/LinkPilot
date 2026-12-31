package plugins

import (
	"bytes"
	"encoding/json"
	"strings"
	"testing"
)

func newStrictDecoder(data []byte) *json.Decoder {
	decoder := json.NewDecoder(bytes.NewReader(data))
	decoder.DisallowUnknownFields()
	return decoder
}

func testSchema(t *testing.T, raw string) *ConfigSchema {
	t.Helper()
	var schema ConfigSchema
	decoder := newStrictDecoder([]byte(raw))
	if err := decoder.Decode(&schema); err != nil {
		t.Fatalf("decode schema: %v", err)
	}
	if err := validateSchema(&schema); err != nil {
		t.Fatalf("validate schema: %v", err)
	}
	return &schema
}

func TestApplyConfigDefaultsAndTypes(t *testing.T) {
	schema := testSchema(t, `{
		"type": "object",
		"properties": {
			"enabled": {"type": "boolean", "default": true},
			"mode": {"type": "string", "enum": ["fast", "safe"], "default": "safe"},
			"retries": {"type": "integer", "minimum": 0, "maximum": 5, "default": 2},
			"ratio": {"type": "number", "minimum": 0.5, "maximum": 1.5, "default": 1.0},
			"domains": {"type": "array", "items": {"type": "string", "minLength": 1}, "maxItems": 2, "default": []},
			"nested": {
				"type": "object",
				"properties": {"label": {"type": "string", "default": "x"}}
			}
		},
		"required": ["enabled"]
	}`)
	config, err := ApplyConfigDefaults(schema, map[string]any{"nested": map[string]any{}})
	if err != nil {
		t.Fatalf("ApplyConfigDefaults: %v", err)
	}
	if config["enabled"] != true || config["mode"] != "safe" || config["retries"] != float64(2) || config["ratio"] != float64(1.0) {
		t.Fatalf("defaults not applied: %#v", config)
	}
	domains, ok := config["domains"].([]any)
	if !ok || len(domains) != 0 {
		t.Fatalf("array default not applied: %#v", config["domains"])
	}
	nested, ok := config["nested"].(map[string]any)
	if !ok || nested["label"] != "x" {
		t.Fatalf("nested default not applied: %#v", config["nested"])
	}

	// Returned configs must be independent copies.
	nested["label"] = "mutated"
	again, err := ApplyConfigDefaults(schema, map[string]any{"nested": map[string]any{}})
	if err != nil {
		t.Fatalf("ApplyConfigDefaults again: %v", err)
	}
	if again["nested"].(map[string]any)["label"] != "x" {
		t.Fatal("defaults leaked mutable state between calls")
	}

	valid, err := ApplyConfigDefaults(schema, map[string]any{
		"enabled": false,
		"mode":    "fast",
		"retries": 5,
		"ratio":   1.5,
		"domains": []any{"example.com", "two.example.com"},
		"nested":  map[string]any{"label": "custom"},
	})
	if err != nil {
		t.Fatalf("valid config rejected: %v", err)
	}
	if valid["retries"] != float64(5) || valid["domains"].([]any)[0] != "example.com" {
		t.Fatalf("unexpected normalized config: %#v", valid)
	}
}

func TestApplyConfigDefaultsRejectsInvalidInput(t *testing.T) {
	schema := testSchema(t, `{
		"type": "object",
		"properties": {
			"enabled": {"type": "boolean", "default": true},
			"mode": {"type": "string", "enum": ["fast", "safe"]},
			"count": {"type": "integer", "minimum": 1, "maximum": 3},
			"ratio": {"type": "number", "minimum": 0.5, "maximum": 1.5},
			"name": {"type": "string", "minLength": 2, "maxLength": 4},
			"list": {"type": "array", "items": {"type": "string", "minLength": 1}, "minItems": 1, "maxItems": 2},
			"nested": {
				"type": "object",
				"properties": {"flag": {"type": "boolean"}},
				"required": ["flag"]
			}
		},
		"required": ["mode"]
	}`)
	cases := map[string]map[string]any{
		"missing required":        {},
		"unknown key":             {"mode": "fast", "other": 1},
		"wrong bool":              {"mode": "fast", "enabled": "yes"},
		"wrong enum":              {"mode": "turbo"},
		"fractional integer":      {"mode": "fast", "count": 1.5},
		"integer too small":       {"mode": "fast", "count": 0},
		"integer too large":       {"mode": "fast", "count": 4},
		"number out of range":     {"mode": "fast", "ratio": 3.0},
		"string too short":        {"mode": "fast", "name": "a"},
		"string too long":         {"mode": "fast", "name": "abcde"},
		"array min items":         {"mode": "fast", "list": []any{}},
		"array max items":         {"mode": "fast", "list": []any{"a", "b", "c"}},
		"array bad item":          {"mode": "fast", "list": []any{""}},
		"array wrong type":        {"mode": "fast", "list": "a"},
		"nested missing":          {"mode": "fast", "nested": map[string]any{}},
		"nested unknown":          {"mode": "fast", "nested": map[string]any{"flag": true, "x": 1}},
		"nested wrong type":       {"mode": "fast", "nested": "x"},
		"nullable object invalid": {"mode": "fast", "nested": nil},
	}
	for name, input := range cases {
		t.Run(name, func(t *testing.T) {
			if _, err := ApplyConfigDefaults(schema, input); err == nil {
				t.Fatal("expected config to be rejected")
			}
		})
	}
	if _, err := ApplyConfigDefaults(&ConfigSchema{Type: "object", AdditionalProperties: boolPointer(true)}, map[string]any{"anything": float64(1)}); err != nil {
		t.Fatalf("additionalProperties=true should accept extra keys: %v", err)
	}
}

func TestValidateSchemaRejectsBadStructure(t *testing.T) {
	invalid := []string{
		`{"type":"unknown"}`,
		`{"type":"array"}`,
		`{"type":"string","minLength":5,"maxLength":2}`,
		`{"type":"number","minimum":3,"maximum":1}`,
		`{"type":"object","required":["a"]}`,
		`{"type":"object","properties":{"a":{"type":"string"}},"required":["a","a"]}`,
		`{"type":"object","properties":{"a":{"type":"string"}},"required":["b"]}`,
		`{"type":"object","properties":{"a":{"type":"boolean","enum":[true,true]}}}`,
		`{"type":"object","properties":{"a":{"type":"string","default":1}}}`,
		`{"type":"object","properties":{"bad-name":{"type":"string"}}}`,
	}
	for _, raw := range invalid {
		t.Run(raw, func(t *testing.T) {
			var schema ConfigSchema
			if err := newStrictDecoder([]byte(raw)).Decode(&schema); err != nil {
				return
			}
			if err := validateSchema(&schema); err == nil {
				t.Fatalf("expected schema to be rejected: %s", raw)
			}
		})
	}
}

func TestSchemaNestingAndNodeBounds(t *testing.T) {
	nested := map[string]any{"type": "string"}
	for index := 0; index < maxSchemaDepth+4; index++ {
		nested = map[string]any{"type": "object", "properties": map[string]any{"child": nested}}
	}
	data, err := json.Marshal(nested)
	if err != nil {
		t.Fatalf("marshal: %v", err)
	}
	var schema ConfigSchema
	if err := newStrictDecoder(data).Decode(&schema); err != nil {
		t.Fatalf("decode: %v", err)
	}
	if err := validateSchema(&schema); err == nil || !strings.Contains(err.Error(), "嵌套层级") {
		t.Fatalf("expected depth error, got %v", err)
	}
}

func boolPointer(value bool) *bool {
	return &value
}
