//go:build windows

package chromepolicy

import (
	"strings"
	"testing"

	"golang.org/x/sys/windows/registry"
)

func TestRegistryLocationTargetsHKUUserHiveAndMachineReadOnlyPaths(t *testing.T) {
	root, path, err := registryLocation(ScopeUser, testCallerSID)
	if err != nil {
		t.Fatal(err)
	}
	if root != registry.USERS {
		t.Fatalf("user scope root = %v, want HKU/USERS (never HKCU)", root)
	}
	if path != testCallerSID+`\Software\Policies\Google\Chrome` {
		t.Fatalf("user scope path = %q", path)
	}
	if _, _, err := registryLocation(ScopeUser, `..\evil`); err == nil {
		t.Fatal("invalid user SID was accepted")
	}
	entraRoot, entraPath, err := registryLocation(ScopeUser, testEntraSID)
	if err != nil || entraRoot != registry.USERS || entraPath != testEntraSID+`\Software\Policies\Google\Chrome` {
		t.Fatalf("Entra user location = root=%v path=%q err=%v", entraRoot, entraPath, err)
	}
	for _, sid := range []string{
		"",
		"S-1-5-18",
		"S-1-5-21-01-2-3-4",
		"S-1-5-21-1-2-3-4-5",
		`S-1-5-21-1-2-3-4\..\x`,
		"S-1-12-1-1-2-3",
		"S-1-12-1-1-2-3-4-5",
		"S-1-12-1-01-2-3-4",
		"S-1-12-1-1-2-3-4294967296",
		"s-1-12-1-1-2-3-4",
	} {
		if validCanonicalSID(sid) {
			t.Fatalf("invalid SID %q was accepted", sid)
		}
	}
	if !validCanonicalSID(testCallerSID) || !validCanonicalSID(testEntraSID) {
		t.Fatal("valid local or Entra user SID was rejected")
	}

	root, path, err = registryLocation(ScopeMachine, "")
	if err != nil || root != registry.LOCAL_MACHINE || path != `Software\Policies\Google\Chrome` {
		t.Fatalf("machine location = root=%v path=%q err=%v", root, path, err)
	}
	root, path, err = registryLocation(ScopeMachineWOW6432, "")
	if err != nil || root != registry.LOCAL_MACHINE || path != `Software\WOW6432Node\Policies\Google\Chrome` {
		t.Fatalf("machine wow6432 location = root=%v path=%q err=%v", root, path, err)
	}
	if !strings.Contains(path, "WOW6432Node") {
		t.Fatalf("unexpected machine wow path %q", path)
	}
}
