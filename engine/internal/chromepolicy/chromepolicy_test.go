package chromepolicy

import (
	"errors"
	"strings"
	"testing"
)

const testCallerSID = "S-1-5-21-1000-2000-3000-4000"
const testOtherSID = "S-1-5-21-1000-2000-3000-5000"
const testEntraSID = "S-1-12-1-1943430365-1297026061-2586602142-2713996331"
const testOtherEntraSID = "S-1-12-1-1943430365-1297026061-2586602142-2713996332"

type fakeRegistry struct {
	values      map[string]map[string]RegistryValue
	hives       map[string]bool
	listCalls   [][2]string
	deleteCalls [][3]string
	listErr     error
	deleteErr   error
}

func newFakeRegistry() *fakeRegistry {
	return &fakeRegistry{
		values: map[string]map[string]RegistryValue{},
		hives:  map[string]bool{},
	}
}

func fakeKey(scope, sid string) string { return scope + "|" + sid }

func (f *fakeRegistry) put(scope, sid, name, data string, isString bool) {
	key := fakeKey(scope, sid)
	if f.values[key] == nil {
		f.values[key] = map[string]RegistryValue{}
	}
	f.values[key][strings.ToLower(name)] = RegistryValue{Name: name, Data: data, IsString: isString}
}

func (f *fakeRegistry) ListValues(scope, sid string) ([]RegistryValue, error) {
	f.listCalls = append(f.listCalls, [2]string{scope, sid})
	if f.listErr != nil {
		return nil, f.listErr
	}
	values := make([]RegistryValue, 0, len(f.values[fakeKey(scope, sid)]))
	for _, value := range f.values[fakeKey(scope, sid)] {
		values = append(values, value)
	}
	return values, nil
}

func (f *fakeRegistry) DeleteValue(scope, sid, name string) error {
	f.deleteCalls = append(f.deleteCalls, [3]string{scope, sid, name})
	if f.deleteErr != nil {
		return f.deleteErr
	}
	delete(f.values[fakeKey(scope, sid)], strings.ToLower(name))
	return nil
}

func (f *fakeRegistry) UserHiveExists(sid string) bool { return f.hives[sid] }

func errorCode(t *testing.T, err error) string {
	t.Helper()
	if err == nil {
		t.Fatal("expected error")
	}
	var policyErr *Error
	if !errors.As(err, &policyErr) {
		t.Fatalf("error %T is not *chromepolicy.Error: %v", err, err)
	}
	return policyErr.Code
}

func TestManagerListTargetsUserHiveAndFiltersRelatedValues(t *testing.T) {
	registry := newFakeRegistry()
	registry.hives[testCallerSID] = true
	registry.hives[testOtherSID] = true
	registry.put(ScopeUser, testCallerSID, "DnsOverHttpsMode", "secure", true)
	registry.put(ScopeUser, testCallerSID, "dnsoverhttpstemplates", "https://127.0.0.1:20853/dns-query", true)
	registry.put(ScopeUser, testCallerSID, "CACertificates", "other", true)
	registry.put(ScopeUser, testCallerSID, "HomepageLocation", "https://example.test", true)
	registry.put(ScopeUser, testCallerSID, "DnsOverHttpsNonString", "", false)
	manager := NewManager(registry)

	result, err := manager.Execute(testCallerSID, Params{Operation: OperationList, Scope: ScopeUser})
	if err != nil {
		t.Fatal(err)
	}
	if len(registry.listCalls) != 1 || registry.listCalls[0] != [2]string{ScopeUser, testCallerSID} {
		t.Fatalf("list calls = %#v", registry.listCalls)
	}
	if len(result.Values) != 4 {
		t.Fatalf("filtered values = %#v, want 4 related values", result.Values)
	}
	var names []string
	for _, value := range result.Values {
		names = append(names, value.Name)
		if value.Name == "HomepageLocation" {
			t.Fatal("unrelated value leaked into list result")
		}
		if value.Name == "DnsOverHttpsNonString" && value.IsString {
			t.Fatal("non-string value was coerced")
		}
		if value.Name == "DnsOverHttpsNonString" && value.Data != "" {
			t.Fatal("non-string value carried data")
		}
	}
	wantNames := []string{"CACertificates", "DnsOverHttpsMode", "DnsOverHttpsNonString", "dnsoverhttpstemplates"}
	for i := range wantNames {
		if names[i] != wantNames[i] {
			t.Fatalf("sorted names = %#v, want %#v", names, wantNames)
		}
	}

	_, err = manager.Execute(testCallerSID, Params{
		Operation: OperationList, Scope: ScopeUser, TargetSID: testOtherSID,
	})
	if code := errorCode(t, err); code != CodeSecurityPolicyRejected {
		t.Fatalf("cross-user list code = %s", code)
	}
	if len(registry.listCalls) != 1 {
		t.Fatalf("cross-user list reached registry: %#v", registry.listCalls)
	}
	if _, err := manager.Execute(testCallerSID, Params{
		Operation: OperationList, Scope: ScopeUser, TargetSID: testCallerSID,
	}); err != nil {
		t.Fatalf("own explicit SID list failed: %v", err)
	}
	if len(registry.listCalls) != 2 || registry.listCalls[1] != [2]string{ScopeUser, testCallerSID} {
		t.Fatalf("own list calls = %#v", registry.listCalls)
	}

	machine, err := manager.Execute(testCallerSID, Params{Operation: OperationList, Scope: ScopeMachine})
	if err != nil {
		t.Fatal(err)
	}
	if len(machine.Values) != 0 {
		t.Fatalf("machine values = %#v", machine.Values)
	}
	if last := registry.listCalls[len(registry.listCalls)-1]; last != [2]string{ScopeMachine, ""} {
		t.Fatalf("machine list target = %#v", last)
	}
	if _, err := manager.Execute(testCallerSID, Params{Operation: OperationList, Scope: ScopeMachineWOW6432}); err != nil {
		t.Fatal(err)
	}
	if last := registry.listCalls[len(registry.listCalls)-1]; last != [2]string{ScopeMachineWOW6432, ""} {
		t.Fatalf("machine wow6432 list target = %#v", last)
	}
}

func TestManagerAuthorizationAndSIDValidation(t *testing.T) {
	registry := newFakeRegistry()
	registry.hives[testCallerSID] = true
	registry.hives[testOtherSID] = true
	manager := NewManager(registry)

	invalidCallers := []string{"", "S-1-5-18", "S-1-5-21-1-2-3", "S-1-5-21-01-2-3-4", "S-1-5-21-1-2-3-4-5", `S-1-5-21-1-2-3-4\..\x`}
	for _, sid := range invalidCallers {
		_, err := manager.Execute(sid, Params{Operation: OperationList, Scope: ScopeUser})
		if code := errorCode(t, err); code != CodeSecurityPolicyRejected {
			t.Fatalf("caller %q code = %s", sid, code)
		}
	}

	for _, params := range []Params{
		{Operation: OperationList, Scope: ScopeUser, TargetSID: testOtherSID},
		{Operation: OperationDelete, Scope: ScopeUser, TargetSID: testOtherSID, Name: "DnsOverHttpsTemplates"},
		{Operation: OperationUserHiveExists, Scope: ScopeUser, TargetSID: testOtherSID},
	} {
		_, err := manager.Execute(testCallerSID, params)
		if code := errorCode(t, err); code != CodeSecurityPolicyRejected {
			t.Fatalf("cross-user %s code = %s", params.Operation, code)
		}
	}
	_, err := manager.Execute(testCallerSID, Params{
		Operation: OperationDelete, Scope: ScopeMachine, Name: "DnsOverHttpsMode",
	})
	if code := errorCode(t, err); code != CodeSecurityPolicyRejected {
		t.Fatalf("machine delete code = %s", code)
	}
	_, err = manager.Execute(testCallerSID, Params{
		Operation: OperationList, Scope: ScopeMachine, TargetSID: testOtherSID,
	})
	if code := errorCode(t, err); code != CodeSecurityPolicyRejected {
		t.Fatalf("machine target_sid code = %s", code)
	}
	// The write operation has been removed entirely: every set request fails
	// before any registry access, regardless of scope or target SID.
	for _, params := range []Params{
		{Operation: "set", Scope: ScopeUser, Name: "DnsOverHttpsMode", Value: "secure"},
		{Operation: "set", Scope: ScopeUser, TargetSID: testCallerSID, Name: "DnsOverHttpsMode", Value: "secure"},
		{Operation: "set", Scope: ScopeUser, TargetSID: testOtherSID, Name: "DnsOverHttpsMode", Value: "secure"},
		{Operation: "set", Scope: ScopeMachine, Name: "DnsOverHttpsMode", Value: "secure"},
	} {
		_, err := manager.Execute(testCallerSID, params)
		if code := errorCode(t, err); code != CodeInvalidParams {
			t.Fatalf("set params %+v code = %s", params, code)
		}
	}
	for _, bad := range []Params{
		{Operation: "write", Scope: ScopeUser},
		{Operation: OperationList, Scope: "registry"},
		{Operation: OperationList, Scope: ScopeUser, TargetSID: "S-1-5-21-x-2-3-4"},
		{Operation: OperationUserHiveExists, Scope: ScopeUser, TargetSID: "S-1-5-21-1"},
		{Operation: OperationUserHiveExists, Scope: ScopeUser, TargetSID: testCallerSID, Name: "DnsOverHttpsMode"},
		{Operation: OperationList, Scope: ScopeUser, TargetSID: testEntraSID + `\..\x`},
		{Operation: OperationList, Scope: ScopeUser, TargetSID: "S-1-12-1-1-2-3"},
	} {
		_, err := manager.Execute(testCallerSID, bad)
		if code := errorCode(t, err); code != CodeInvalidParams {
			t.Fatalf("bad params %+v code = %s", bad, code)
		}
	}
	_, err = manager.Execute(testCallerSID, Params{
		Operation: OperationUserHiveExists, Scope: ScopeMachine, TargetSID: testCallerSID,
	})
	if code := errorCode(t, err); code != CodeSecurityPolicyRejected {
		t.Fatalf("machine user_hive_exists code = %s", code)
	}
	if len(registry.deleteCalls) != 0 {
		t.Fatalf("unauthorized operations reached registry: deletes=%#v", registry.deleteCalls)
	}

	// The authenticated caller can explicitly target its own SID for cleanup
	// and hive checks.
	if _, err := manager.Execute(testCallerSID, Params{
		Operation: OperationDelete, Scope: ScopeUser, TargetSID: testCallerSID, Name: "DnsOverHttpsTemplates",
	}); err != nil {
		t.Fatal(err)
	}
	if len(registry.deleteCalls) != 1 || registry.deleteCalls[0] != [3]string{ScopeUser, testCallerSID, "DnsOverHttpsTemplates"} {
		t.Fatalf("delete calls = %#v", registry.deleteCalls)
	}
	if result, err := manager.Execute(testCallerSID, Params{
		Operation: OperationUserHiveExists, Scope: ScopeUser, TargetSID: testCallerSID,
	}); err != nil || !result.Exists {
		t.Fatalf("own user_hive_exists = %+v, err=%v", result, err)
	}
}

func TestManagerAcceptsEntraUserSIDsAndRejectsCrossUserTargets(t *testing.T) {
	registry := newFakeRegistry()
	registry.hives[testEntraSID] = true
	registry.hives[testOtherEntraSID] = true
	registry.put(ScopeUser, testEntraSID, "DnsOverHttpsMode", "secure", true)
	manager := NewManager(registry)

	if result, err := manager.Execute(testEntraSID, Params{
		Operation: OperationList, Scope: ScopeUser, TargetSID: testEntraSID,
	}); err != nil || len(result.Values) != 1 || result.Values[0].Data != "secure" {
		t.Fatalf("Entra list = %+v, err=%v", result, err)
	}
	if _, err := manager.Execute(testEntraSID, Params{
		Operation: "set", Scope: ScopeUser, TargetSID: testEntraSID, Name: "DnsOverHttpsTemplates", Value: "https://127.0.0.1:20853/dns-query",
	}); errorCode(t, err) != CodeInvalidParams {
		t.Fatalf("Entra set was not rejected as invalid")
	}
	if _, err := manager.Execute(testEntraSID, Params{
		Operation: OperationDelete, Scope: ScopeUser, Name: "DnsOverHttpsMode",
	}); err != nil {
		t.Fatalf("Entra delete failed: %v", err)
	}
	if len(registry.deleteCalls) != 1 || registry.deleteCalls[0] != [3]string{ScopeUser, testEntraSID, "DnsOverHttpsMode"} {
		t.Fatalf("Entra delete calls = %#v", registry.deleteCalls)
	}
	if result, err := manager.Execute(testEntraSID, Params{
		Operation: OperationUserHiveExists, Scope: ScopeUser, TargetSID: testEntraSID,
	}); err != nil || !result.Exists {
		t.Fatalf("Entra own user_hive_exists = %+v, err=%v", result, err)
	}
	for _, params := range []Params{
		{Operation: OperationList, Scope: ScopeUser, TargetSID: testOtherEntraSID},
		{Operation: OperationDelete, Scope: ScopeUser, TargetSID: testOtherEntraSID, Name: "DnsOverHttpsMode"},
		{Operation: OperationUserHiveExists, Scope: ScopeUser, TargetSID: testOtherEntraSID},
		{Operation: OperationList, Scope: ScopeUser, TargetSID: testCallerSID},
	} {
		_, err := manager.Execute(testEntraSID, params)
		if code := errorCode(t, err); code != CodeSecurityPolicyRejected {
			t.Fatalf("Entra cross-user %s code = %s", params.Operation, code)
		}
	}
	if len(registry.listCalls) != 1 || len(registry.deleteCalls) != 1 {
		t.Fatalf("rejected Entra operations reached registry: list=%#v delete=%#v", registry.listCalls, registry.deleteCalls)
	}
}

func TestManagerRejectsUnrelatedNamesAndInvalidValues(t *testing.T) {
	registry := newFakeRegistry()
	registry.hives[testCallerSID] = true
	manager := NewManager(registry)

	for _, bad := range []Params{
		{Operation: OperationDelete, Scope: ScopeUser, Name: "HomepageLocation"},
		{Operation: OperationDelete, Scope: ScopeUser, Name: `DnsOverHttpsMode\evil`},
		{Operation: OperationDelete, Scope: ScopeUser, Name: "DnsOverHttpsMode value"},
		{Operation: OperationDelete, Scope: ScopeUser, Name: "DnsOverHttpsMode", Value: "unexpected"},
		{Operation: OperationDelete, Scope: ScopeUser, Name: ""},
	} {
		_, err := manager.Execute(testCallerSID, bad)
		if code := errorCode(t, err); code != CodeInvalidParams {
			t.Fatalf("bad params %+v code = %s", bad, code)
		}
	}
	if len(registry.deleteCalls) != 0 {
		t.Fatalf("invalid operations reached registry: deletes=%#v", registry.deleteCalls)
	}

	// Missing caller hive fails before any delete.
	registry.put(ScopeUser, testCallerSID, "DnsOverHttpsMode", "secure", true)
	registry.hives[testCallerSID] = false
	_, err := manager.Execute(testCallerSID, Params{
		Operation: OperationDelete, Scope: ScopeUser, Name: "DnsOverHttpsMode",
	})
	if code := errorCode(t, err); code != CodeChromePolicyFailed {
		t.Fatalf("missing caller hive code = %s", code)
	}
	if len(registry.deleteCalls) != 0 {
		t.Fatalf("missing hive still deleted: %#v", registry.deleteCalls)
	}
}

func TestManagerUserHiveExistsAndRegistryErrorWrapping(t *testing.T) {
	registry := newFakeRegistry()
	registry.hives[testOtherSID] = true
	manager := NewManager(registry)
	_, err := manager.Execute(testCallerSID, Params{
		Operation: OperationUserHiveExists, Scope: ScopeUser, TargetSID: testOtherSID,
	})
	if code := errorCode(t, err); code != CodeSecurityPolicyRejected {
		t.Fatalf("cross-user user_hive_exists code = %s", code)
	}
	result, err := manager.Execute(testCallerSID, Params{
		Operation: OperationUserHiveExists, Scope: ScopeUser, TargetSID: testCallerSID,
	})
	if err != nil || result.Exists {
		t.Fatalf("missing hive exists = %+v, err=%v", result, err)
	}
	registry.hives[testCallerSID] = true
	result, err = manager.Execute(testCallerSID, Params{
		Operation: OperationUserHiveExists, Scope: ScopeUser, TargetSID: testCallerSID,
	})
	if err != nil || !result.Exists {
		t.Fatalf("own hive exists = %+v, err=%v", result, err)
	}
	registry.listErr = errors.New("access denied")
	_, err = manager.Execute(testCallerSID, Params{Operation: OperationList, Scope: ScopeUser})
	if code := errorCode(t, err); code != CodeChromePolicyFailed {
		t.Fatalf("list registry failure code = %s", code)
	}
	registry.listErr = nil
	registry.deleteErr = errors.New("access denied")
	_, err = manager.Execute(testCallerSID, Params{
		Operation: OperationDelete, Scope: ScopeUser, Name: "DnsOverHttpsMode",
	})
	if code := errorCode(t, err); code != CodeChromePolicyFailed {
		t.Fatalf("delete registry failure code = %s", code)
	}
}
