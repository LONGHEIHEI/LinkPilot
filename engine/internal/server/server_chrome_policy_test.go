package server

import (
	"bytes"
	"context"
	"strings"
	"testing"

	"github.com/LONGHEIHEI/LinkPilot/engine/internal/chromepolicy"
)

const serverTestCallerSID = "S-1-5-21-1111-2222-3333-4444"
const serverTestOtherSID = "S-1-5-21-1111-2222-3333-5555"
const serverTestEntraSID = "S-1-12-1-1943430365-1297026061-2586602142-2713996331"

type serverFakePolicyRegistry struct {
	values      map[string]chromepolicy.RegistryValue
	hives       map[string]bool
	setCalls    [][3]string
	deleteCalls [][2]string
}

func (f *serverFakePolicyRegistry) ListValues(scope, sid string) ([]chromepolicy.RegistryValue, error) {
	result := make([]chromepolicy.RegistryValue, 0, len(f.values))
	for _, value := range f.values {
		result = append(result, value)
	}
	return result, nil
}

func (f *serverFakePolicyRegistry) SetString(scope, sid, name, value string) error {
	f.setCalls = append(f.setCalls, [3]string{scope, sid, name})
	if f.values == nil {
		f.values = map[string]chromepolicy.RegistryValue{}
	}
	f.values[strings.ToLower(name)] = chromepolicy.RegistryValue{Name: name, Data: value, IsString: true}
	return nil
}

func (f *serverFakePolicyRegistry) DeleteValue(scope, sid, name string) error {
	f.deleteCalls = append(f.deleteCalls, [2]string{sid, name})
	delete(f.values, strings.ToLower(name))
	return nil
}

func (f *serverFakePolicyRegistry) UserHiveExists(sid string) bool { return f.hives[sid] }

func runChromePolicyServerRequests(t *testing.T, elevated bool, callerSID string, registry chromepolicy.Registry, lines []string) []map[string]any {
	t.Helper()
	var output bytes.Buffer
	engineServer := New(strings.NewReader(strings.Join(lines, "\n")), &output, Metadata{CallerUserSID: callerSID})
	engineServer.identity.Elevated = elevated
	if registry != nil {
		engineServer.chromePolicy = chromepolicy.NewManager(registry)
	}
	if err := engineServer.Run(context.Background()); err != nil {
		t.Fatalf("Run() failed: %v", err)
	}
	messages := decodeMessages(t, output.String())
	results := make([]map[string]any, 0, len(messages))
	for _, message := range messages {
		results = append(results, message)
	}
	return results
}

func chromePolicyResponseError(t *testing.T, message map[string]any) (string, string) {
	t.Helper()
	errObject, ok := message["error"].(map[string]any)
	if !ok {
		t.Fatalf("response has no error: %#v", message)
	}
	code, _ := errObject["code"].(string)
	text, _ := errObject["message"].(string)
	return code, text
}

func TestChromePolicyManageRequiresElevatedServiceCaller(t *testing.T) {
	registry := &serverFakePolicyRegistry{hives: map[string]bool{serverTestCallerSID: true}}
	request := `{"protocol":1,"id":"policy-1","method":"chrome_policy.manage","params":{"operation":"list","scope":"user"}}`

	notElevated := runChromePolicyServerRequests(t, false, serverTestCallerSID, registry, []string{request})
	if code, _ := chromePolicyResponseError(t, notElevated[0]); code != "elevation_required" {
		t.Fatalf("non-elevated code = %q", code)
	}
	noCaller := runChromePolicyServerRequests(t, true, "", registry, []string{request})
	if code, _ := chromePolicyResponseError(t, noCaller[0]); code != "security_policy_rejected" {
		t.Fatalf("stdio/missing caller code = %q", code)
	}
	if len(registry.setCalls) != 0 || len(registry.deleteCalls) != 0 {
		t.Fatalf("rejected requests reached registry: %#v %#v", registry.setCalls, registry.deleteCalls)
	}
}

func TestChromePolicyManageValidatesParamsAndExecutesRestrictedOperations(t *testing.T) {
	registry := &serverFakePolicyRegistry{
		values: map[string]chromepolicy.RegistryValue{
			"dnsoverhttpsmode": {Name: "DnsOverHttpsMode", Data: "secure", IsString: true},
		},
		hives: map[string]bool{serverTestCallerSID: true, serverTestOtherSID: true},
	}
	lines := []string{
		`{"protocol":1,"id":"bad-unknown","method":"chrome_policy.manage","params":{"operation":"list","scope":"user","extra":true}}`,
		`{"protocol":1,"id":"bad-op","method":"chrome_policy.manage","params":{"operation":"write","scope":"user"}}`,
		`{"protocol":1,"id":"bad-name","method":"chrome_policy.manage","params":{"operation":"set","scope":"user","name":"HomepageLocation","value":"https://example.test"}}`,
		`{"protocol":1,"id":"bad-other-set","method":"chrome_policy.manage","params":{"operation":"set","scope":"user","target_sid":"` + serverTestOtherSID + `","name":"DnsOverHttpsMode","value":"secure"}}`,
		`{"protocol":1,"id":"bad-other-list","method":"chrome_policy.manage","params":{"operation":"list","scope":"user","target_sid":"` + serverTestOtherSID + `"}}`,
		`{"protocol":1,"id":"bad-other-delete","method":"chrome_policy.manage","params":{"operation":"delete","scope":"user","target_sid":"` + serverTestOtherSID + `","name":"DnsOverHttpsMode"}}`,
		`{"protocol":1,"id":"bad-other-hive","method":"chrome_policy.manage","params":{"operation":"user_hive_exists","scope":"user","target_sid":"` + serverTestOtherSID + `"}}`,
		`{"protocol":1,"id":"set-ok","method":"chrome_policy.manage","params":{"operation":"set","scope":"user","target_sid":"` + serverTestCallerSID + `","name":"DnsOverHttpsTemplates","value":"https://127.0.0.1:20853/dns-query"}}`,
		`{"protocol":1,"id":"list-ok","method":"chrome_policy.manage","params":{"operation":"list","scope":"user","target_sid":"` + serverTestCallerSID + `"}}`,
		`{"protocol":1,"id":"delete-ok","method":"chrome_policy.manage","params":{"operation":"delete","scope":"user","target_sid":"` + serverTestCallerSID + `","name":"DnsOverHttpsMode"}}`,
		`{"protocol":1,"id":"hive-ok","method":"chrome_policy.manage","params":{"operation":"user_hive_exists","scope":"user","target_sid":"` + serverTestCallerSID + `"}}`,
		`{"protocol":1,"id":"machine-delete","method":"chrome_policy.manage","params":{"operation":"delete","scope":"machine","name":"DnsOverHttpsMode"}}`,
	}
	messages := runChromePolicyServerRequests(t, true, serverTestCallerSID, registry, lines)

	expectations := []struct {
		index int
		id    string
		code  string
	}{
		{0, "bad-unknown", "invalid_params"},
		{1, "bad-op", "invalid_params"},
		{2, "bad-name", "invalid_params"},
		{3, "bad-other-set", "security_policy_rejected"},
		{4, "bad-other-list", "security_policy_rejected"},
		{5, "bad-other-delete", "security_policy_rejected"},
		{6, "bad-other-hive", "security_policy_rejected"},
		{11, "machine-delete", "security_policy_rejected"},
	}
	for _, want := range expectations {
		if messages[want.index]["id"] != want.id {
			t.Fatalf("message %d id = %v", want.index, messages[want.index]["id"])
		}
		if code, _ := chromePolicyResponseError(t, messages[want.index]); code != want.code {
			t.Fatalf("%s code = %q, want %q", want.id, code, want.code)
		}
	}
	for i, id := range []string{"set-ok", "list-ok", "delete-ok", "hive-ok"} {
		message := messages[7+i]
		if message["id"] != id {
			t.Fatalf("message %d id = %v, want %s", 7+i, message["id"], id)
		}
		if message["error"] != nil {
			t.Fatalf("%s failed: %#v", id, message)
		}
	}
	listResult := resultObject(t, messages[8])
	values, ok := listResult["values"].([]any)
	if !ok || len(values) != 2 {
		t.Fatalf("list result values = %#v", listResult["values"])
	}
	hiveResult := resultObject(t, messages[10])
	if hiveResult["exists"] != true {
		t.Fatalf("hive exists result = %#v", hiveResult)
	}
	if len(registry.setCalls) != 1 || registry.setCalls[0] != [3]string{"user", serverTestCallerSID, "DnsOverHttpsTemplates"} {
		t.Fatalf("set calls = %#v", registry.setCalls)
	}
	if len(registry.deleteCalls) != 1 || registry.deleteCalls[0] != [2]string{serverTestCallerSID, "DnsOverHttpsMode"} {
		t.Fatalf("delete calls = %#v", registry.deleteCalls)
	}
}

func TestChromePolicyManageAcceptsEntraCallerAndRejectsOtherTargets(t *testing.T) {
	registry := &serverFakePolicyRegistry{
		values: map[string]chromepolicy.RegistryValue{
			"dnsoverhttpsmode": {Name: "DnsOverHttpsMode", Data: "secure", IsString: true},
		},
		hives: map[string]bool{serverTestEntraSID: true, serverTestCallerSID: true},
	}
	lines := []string{
		`{"protocol":1,"id":"own-list","method":"chrome_policy.manage","params":{"operation":"list","scope":"user","target_sid":"` + serverTestEntraSID + `"}}`,
		`{"protocol":1,"id":"other-list","method":"chrome_policy.manage","params":{"operation":"list","scope":"user","target_sid":"` + serverTestCallerSID + `"}}`,
		`{"protocol":1,"id":"other-delete","method":"chrome_policy.manage","params":{"operation":"delete","scope":"user","target_sid":"` + serverTestCallerSID + `","name":"DnsOverHttpsMode"}}`,
		`{"protocol":1,"id":"own-hive","method":"chrome_policy.manage","params":{"operation":"user_hive_exists","scope":"user","target_sid":"` + serverTestEntraSID + `"}}`,
	}
	messages := runChromePolicyServerRequests(t, true, serverTestEntraSID, registry, lines)
	if messages[0]["error"] != nil {
		t.Fatalf("Entra own list failed: %#v", messages[0])
	}
	for _, index := range []int{1, 2} {
		if code, _ := chromePolicyResponseError(t, messages[index]); code != "security_policy_rejected" {
			t.Fatalf("message %d code = %q", index, code)
		}
	}
	if messages[3]["error"] != nil || resultObject(t, messages[3])["exists"] != true {
		t.Fatalf("Entra own hive check = %#v", messages[3])
	}
	if len(registry.deleteCalls) != 0 {
		t.Fatalf("rejected Entra operations reached registry: %#v", registry.deleteCalls)
	}
}
