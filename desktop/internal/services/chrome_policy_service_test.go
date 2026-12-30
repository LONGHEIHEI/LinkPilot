package services

import (
	"encoding/json"
	"errors"
	"strings"
	"testing"
)

func TestChromePolicyServiceTargetMappingAndRejections(t *testing.T) {
	for _, tc := range []struct {
		name      string
		root      string
		path      string
		wantScope string
		wantSID   string
		wantErr   bool
	}{
		{"current user", chromePolicyRootHKCU, chromePolicyRegistryPath, "user", "", false},
		{"explicit user hive", chromePolicyRootHKU, "S-1-5-21-1-2-3-4\\" + chromePolicyRegistryPath, "user", "S-1-5-21-1-2-3-4", false},
		{"machine", chromePolicyRootHKLM, chromePolicyRegistryPath, "machine", "", false},
		{"machine wow6432", chromePolicyRootHKLM, chromePolicyRegistryPathWOW6432, "machine_wow6432", "", false},
		{"reject arbitrary hkcu path", chromePolicyRootHKCU, `Software\Policies\Google\Chrome\SubKey`, "", "", true},
		{"reject arbitrary hklm path", chromePolicyRootHKLM, `Software\Other`, "", "", true},
		{"reject missing sid hku", chromePolicyRootHKU, chromePolicyRegistryPath, "", "", true},
		{"reject nested hku sid", chromePolicyRootHKU, `foo\bar\` + chromePolicyRegistryPath, "", "", true},
		{"reject unknown root", "HKEY_USERS", "S-1-5-21-1-2-3-4\\" + chromePolicyRegistryPath, "", "", true},
	} {
		t.Run(tc.name, func(t *testing.T) {
			scope, sid, err := chromePolicyServiceTarget(tc.root, tc.path)
			if tc.wantErr {
				if err == nil {
					t.Fatalf("target accepted: scope=%q sid=%q", scope, sid)
				}
				return
			}
			if err != nil {
				t.Fatal(err)
			}
			if scope != tc.wantScope || sid != tc.wantSID {
				t.Fatalf("target = (%q, %q), want (%q, %q)", scope, sid, tc.wantScope, tc.wantSID)
			}
		})
	}
}

func TestChromePolicyServiceRegistryMapsOperationsAndRejectsMachineWrites(t *testing.T) {
	var calls []map[string]any
	registry := &chromePolicyServiceRegistry{
		invoke: func(params map[string]any, target any) error {
			calls = append(calls, params)
			switch params["operation"] {
			case "list":
				if target != nil {
					data, _ := json.Marshal(map[string]any{"values": []map[string]any{{
						"name": "DnsOverHttpsMode", "data": "secure", "is_string": true,
					}}})
					return json.Unmarshal(data, target)
				}
			case "user_hive_exists":
				if target != nil {
					return json.Unmarshal([]byte(`{"exists":true}`), target)
				}
			}
			return nil
		},
	}
	values, err := registry.ListValues(chromePolicyRootHKU, "S-1-5-21-1-2-3-4\\"+chromePolicyRegistryPath)
	if err != nil {
		t.Fatal(err)
	}
	if len(values) != 1 || values[0].Name != "DnsOverHttpsMode" || values[0].Data != "secure" || !values[0].IsString {
		t.Fatalf("list values = %#v", values)
	}
	if calls[0]["operation"] != "list" || calls[0]["scope"] != "user" || calls[0]["target_sid"] != "S-1-5-21-1-2-3-4" {
		t.Fatalf("list params = %#v", calls[0])
	}

	if err := registry.SetString(chromePolicyRootHKCU, chromePolicyRegistryPath, chromePolicyTemplatesValue, localDoHURL(20853)); err != nil {
		t.Fatal(err)
	}
	if call := calls[len(calls)-1]; call["operation"] != "set" || call["scope"] != "user" || call["name"] != chromePolicyTemplatesValue {
		t.Fatalf("set params = %#v", call)
	}
	if _, hasSID := calls[len(calls)-1]["target_sid"]; hasSID {
		t.Fatalf("HKCU set unexpectedly included target_sid: %#v", calls[len(calls)-1])
	}

	if err := registry.DeleteValue(chromePolicyRootHKU, "S-1-5-21-1-2-3-4\\"+chromePolicyRegistryPath, chromePolicyModeValue); err != nil {
		t.Fatal(err)
	}
	if call := calls[len(calls)-1]; call["operation"] != "delete" || call["target_sid"] != "S-1-5-21-1-2-3-4" {
		t.Fatalf("delete params = %#v", call)
	}

	for _, root := range []string{chromePolicyRootHKLM} {
		if err := registry.SetString(root, chromePolicyRegistryPath, chromePolicyModeValue, "secure"); err == nil {
			t.Fatal("machine write was accepted")
		}
		if err := registry.DeleteValue(root, chromePolicyRegistryPathWOW6432, chromePolicyModeValue); err == nil {
			t.Fatal("machine delete was accepted")
		}
	}
	if !registry.UserHiveExists("S-1-5-21-1-2-3-4") {
		t.Fatal("user_hive_exists true result not propagated")
	}
	if registry.UserHiveExists(`..\bad`) {
		t.Fatal("invalid SID hive check returned true")
	}

	failing := &chromePolicyServiceRegistry{invoke: func(map[string]any, any) error {
		return errors.New("service unavailable")
	}}
	if _, err := failing.ListValues(chromePolicyRootHKCU, chromePolicyRegistryPath); err == nil || !strings.Contains(err.Error(), "service unavailable") {
		t.Fatalf("list error = %v", err)
	}
	if failing.UserHiveExists("S-1-5-21-1-2-3-4") {
		t.Fatal("failed user_hive_exists returned true")
	}
}
