package chromepolicy

import (
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/x509"
	"crypto/x509/pkix"
	"encoding/base64"
	"encoding/json"
	"errors"
	"math/big"
	"strings"
	"testing"
	"time"
)

const testCallerSID = "S-1-5-21-1000-2000-3000-4000"
const testOtherSID = "S-1-5-21-1000-2000-3000-5000"

type fakeRegistry struct {
	values      map[string]map[string]RegistryValue
	hives       map[string]bool
	listCalls   [][2]string
	setCalls    [][4]string
	deleteCalls [][3]string
	listErr     error
	setErr      error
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

func (f *fakeRegistry) SetString(scope, sid, name, value string) error {
	f.setCalls = append(f.setCalls, [4]string{scope, sid, name, value})
	if f.setErr != nil {
		return f.setErr
	}
	f.put(scope, sid, name, value, true)
	return nil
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

func testCADER(t *testing.T) []byte {
	t.Helper()
	key, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	template := &x509.Certificate{
		SerialNumber:          big.NewInt(1),
		Subject:               pkix.Name{CommonName: "LinkPilot Test CA"},
		NotBefore:             time.Now().Add(-time.Hour),
		NotAfter:              time.Now().Add(time.Hour),
		IsCA:                  true,
		BasicConstraintsValid: true,
		KeyUsage:              x509.KeyUsageCertSign,
	}
	der, err := x509.CreateCertificate(rand.Reader, template, template, &key.PublicKey, key)
	if err != nil {
		t.Fatal(err)
	}
	return der
}

func validCAValue(t *testing.T, der []byte) string {
	t.Helper()
	encoded, err := json.Marshal([]map[string]any{{
		"certificate": base64.StdEncoding.EncodeToString(der),
		"constraints": map[string]any{
			"permitted_cidrs":     []string{"127.0.0.1/32"},
			"permitted_dns_names": []string{"localhost"},
		},
	}})
	if err != nil {
		t.Fatal(err)
	}
	return string(encoded)
}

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

	other, err := manager.Execute(testCallerSID, Params{
		Operation: OperationList, Scope: ScopeUser, TargetSID: testOtherSID,
	})
	if err != nil {
		t.Fatal(err)
	}
	if len(other.Values) != 0 {
		t.Fatalf("other hive values = %#v", other.Values)
	}
	if len(registry.listCalls) != 2 || registry.listCalls[1] != [2]string{ScopeUser, testOtherSID} {
		t.Fatalf("other list calls = %#v", registry.listCalls)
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

	_, err := manager.Execute(testCallerSID, Params{
		Operation: OperationSet, Scope: ScopeUser, TargetSID: testOtherSID, Name: ValueNameMode, Value: "secure",
	})
	if code := errorCode(t, err); code != CodeSecurityPolicyRejected {
		t.Fatalf("cross-user set code = %s", code)
	}
	for _, params := range []Params{
		{Operation: OperationSet, Scope: ScopeMachine, Name: ValueNameMode, Value: "secure"},
		{Operation: OperationDelete, Scope: ScopeMachine, Name: ValueNameMode},
	} {
		_, err := manager.Execute(testCallerSID, params)
		if code := errorCode(t, err); code != CodeSecurityPolicyRejected {
			t.Fatalf("machine %s code = %s", params.Operation, code)
		}
	}
	_, err = manager.Execute(testCallerSID, Params{
		Operation: OperationList, Scope: ScopeMachine, TargetSID: testOtherSID,
	})
	if code := errorCode(t, err); code != CodeSecurityPolicyRejected {
		t.Fatalf("machine target_sid code = %s", code)
	}
	for _, bad := range []Params{
		{Operation: "write", Scope: ScopeUser},
		{Operation: OperationList, Scope: "registry"},
		{Operation: OperationList, Scope: ScopeUser, TargetSID: "S-1-5-21-x-2-3-4"},
		{Operation: OperationUserHiveExists, Scope: ScopeUser, TargetSID: "S-1-5-21-1"},
		{Operation: OperationUserHiveExists, Scope: ScopeUser, TargetSID: testCallerSID, Name: ValueNameMode},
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
	if len(registry.setCalls) != 0 || len(registry.deleteCalls) != 0 {
		t.Fatalf("unauthorized operations reached registry: sets=%#v deletes=%#v", registry.setCalls, registry.deleteCalls)
	}

	// A valid other-user target is allowed for read/delete/cleanup only when
	// that user's hive is loaded.
	registry.hives[testOtherSID] = false
	_, err = manager.Execute(testCallerSID, Params{
		Operation: OperationList, Scope: ScopeUser, TargetSID: testOtherSID,
	})
	if code := errorCode(t, err); code != CodeChromePolicyFailed {
		t.Fatalf("missing other hive list code = %s", code)
	}
	registry.hives[testOtherSID] = true
	if _, err := manager.Execute(testCallerSID, Params{
		Operation: OperationDelete, Scope: ScopeUser, TargetSID: testOtherSID, Name: "DnsOverHttpsTemplates",
	}); err != nil {
		t.Fatal(err)
	}
	if len(registry.deleteCalls) != 1 || registry.deleteCalls[0] != [3]string{ScopeUser, testOtherSID, "DnsOverHttpsTemplates"} {
		t.Fatalf("delete calls = %#v", registry.deleteCalls)
	}
}

func TestManagerRejectsUnrelatedNamesAndInvalidValues(t *testing.T) {
	registry := newFakeRegistry()
	registry.hives[testCallerSID] = true
	manager := NewManager(registry)
	caDER := testCADER(t)
	validCA := validCAValue(t, caDER)

	for _, bad := range []Params{
		{Operation: OperationSet, Scope: ScopeUser, Name: "HomepageLocation", Value: "https://example.test"},
		{Operation: OperationSet, Scope: ScopeUser, Name: `DnsOverHttpsMode\evil`, Value: "secure"},
		{Operation: OperationSet, Scope: ScopeUser, Name: ValueNameMode, Value: "automatic"},
		{Operation: OperationSet, Scope: ScopeUser, Name: ValueNameTemplates, Value: "http://127.0.0.1:20853/dns-query"},
		{Operation: OperationSet, Scope: ScopeUser, Name: ValueNameTemplates, Value: "https://127.0.0.1:0/dns-query"},
		{Operation: OperationSet, Scope: ScopeUser, Name: ValueNameTemplates, Value: "https://127.0.0.1:65535/dns-query"},
		{Operation: OperationSet, Scope: ScopeUser, Name: ValueNameTemplates, Value: "https://127.0.0.1:020853/dns-query"},
		{Operation: OperationSet, Scope: ScopeUser, Name: ValueNameTemplates, Value: "https://127.0.0.1:20853/dns-query?x=1"},
		{Operation: OperationSet, Scope: ScopeUser, Name: ValueNameTemplates, Value: "https://localhost:20853/dns-query"},
		{Operation: OperationSet, Scope: ScopeUser, Name: ValueNameCACertificate, Value: "not-json"},
		{Operation: OperationSet, Scope: ScopeUser, Name: ValueNameCACertificate, Value: strings.Replace(validCA, `"certificate"`, `"extra":1,"certificate"`, 1)},
		{Operation: OperationSet, Scope: ScopeUser, Name: ValueNameCACertificate, Value: validCA + `{}`},
		{Operation: OperationSet, Scope: ScopeUser, Name: ValueNameCACertificate, Value: strings.Replace(validCA, `"127.0.0.1/32"`, `"0.0.0.0/0"`, 1)},
		{Operation: OperationSet, Scope: ScopeUser, Name: ValueNameCACertificate, Value: strings.Replace(validCA, `"localhost"`, `"example.com"`, 1)},
		{Operation: OperationSet, Scope: ScopeUser, Name: ValueNameCACertificate, Value: strings.Replace(validCA, base64.StdEncoding.EncodeToString(caDER), "not-base64!", 1)},
		{Operation: OperationDelete, Scope: ScopeUser, Name: "HomepageLocation"},
		{Operation: OperationDelete, Scope: ScopeUser, Name: `DnsOverHttpsMode\evil`},
		{Operation: OperationDelete, Scope: ScopeUser, Name: "DnsOverHttpsMode value"},
		{Operation: OperationDelete, Scope: ScopeUser, Name: ValueNameMode, Value: "unexpected"},
	} {
		_, err := manager.Execute(testCallerSID, bad)
		if code := errorCode(t, err); code != CodeInvalidParams {
			t.Fatalf("bad params %+v code = %s", bad, code)
		}
	}
	if len(registry.setCalls) != 0 || len(registry.deleteCalls) != 0 {
		t.Fatalf("invalid operations reached registry: sets=%#v deletes=%#v", registry.setCalls, registry.deleteCalls)
	}

	// Valid managed writes preserve the caller-provided value name casing.
	for _, tc := range []struct{ name, value string }{
		{"dnsoverhttpsmode", "secure"},
		{ValueNameTemplates, "https://127.0.0.1:65534/dns-query"},
		{ValueNameCACertificate, validCA},
	} {
		if _, err := manager.Execute(testCallerSID, Params{
			Operation: OperationSet, Scope: ScopeUser, Name: tc.name, Value: tc.value,
		}); err != nil {
			t.Fatalf("valid set %s: %v", tc.name, err)
		}
	}
	if len(registry.setCalls) != 3 {
		t.Fatalf("set calls = %#v", registry.setCalls)
	}
	if registry.setCalls[0] != [4]string{ScopeUser, testCallerSID, "dnsoverhttpsmode", "secure"} {
		t.Fatalf("set call = %#v", registry.setCalls[0])
	}

	// Missing caller hive fails before any write.
	registry.hives[testCallerSID] = false
	_, err := manager.Execute(testCallerSID, Params{
		Operation: OperationSet, Scope: ScopeUser, Name: ValueNameMode, Value: "secure",
	})
	if code := errorCode(t, err); code != CodeChromePolicyFailed {
		t.Fatalf("missing caller hive code = %s", code)
	}
	if len(registry.setCalls) != 3 {
		t.Fatalf("missing hive still wrote: %#v", registry.setCalls)
	}
}

func TestManagerUserHiveExistsAndRegistryErrorWrapping(t *testing.T) {
	registry := newFakeRegistry()
	registry.hives[testOtherSID] = true
	manager := NewManager(registry)
	result, err := manager.Execute(testCallerSID, Params{
		Operation: OperationUserHiveExists, Scope: ScopeUser, TargetSID: testOtherSID,
	})
	if err != nil || !result.Exists {
		t.Fatalf("user_hive_exists = %+v, err=%v", result, err)
	}
	result, err = manager.Execute(testCallerSID, Params{
		Operation: OperationUserHiveExists, Scope: ScopeUser, TargetSID: testCallerSID,
	})
	if err != nil || result.Exists {
		t.Fatalf("missing hive exists = %+v, err=%v", result, err)
	}

	registry.hives[testCallerSID] = true
	registry.listErr = errors.New("access denied")
	_, err = manager.Execute(testCallerSID, Params{Operation: OperationList, Scope: ScopeUser})
	if code := errorCode(t, err); code != CodeChromePolicyFailed {
		t.Fatalf("list registry failure code = %s", code)
	}
	registry.setErr = errors.New("access denied")
	_, err = manager.Execute(testCallerSID, Params{
		Operation: OperationSet, Scope: ScopeUser, Name: ValueNameMode, Value: "secure",
	})
	if code := errorCode(t, err); code != CodeChromePolicyFailed {
		t.Fatalf("set registry failure code = %s", code)
	}
	registry.deleteErr = errors.New("access denied")
	_, err = manager.Execute(testCallerSID, Params{
		Operation: OperationDelete, Scope: ScopeUser, Name: ValueNameMode,
	})
	if code := errorCode(t, err); code != CodeChromePolicyFailed {
		t.Fatalf("delete registry failure code = %s", code)
	}
}
