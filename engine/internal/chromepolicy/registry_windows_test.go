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
