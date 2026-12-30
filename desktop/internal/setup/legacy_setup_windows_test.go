//go:build windows

package setup

import (
	"encoding/json"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"testing"

	"golang.org/x/sys/windows"
)

func currentUserSID(t *testing.T) string {
	t.Helper()
	user, err := windows.GetCurrentProcessToken().GetTokenUser()
	if err != nil {
		t.Fatal(err)
	}
	return user.User.Sid.String()
}

const legacyTestWriterSID = "S-1-1-0"

func testLegacyPolicy(t *testing.T) directoryPolicy {
	t.Helper()
	user := currentUserSID(t)
	return directoryPolicy{
		sddl:            "O:" + user + "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;" + user + ")",
		allowed:         map[string]bool{"S-1-5-18": true, "S-1-5-32-544": true, user: true},
		legacyWriterSID: legacyTestWriterSID,
	}
}

func legacyTestSDDL(t *testing.T, policy directoryPolicy) string {
	t.Helper()
	owner := strings.TrimPrefix(strings.SplitN(policy.sddl, "D:", 2)[0], "O:")
	return "O:" + owner + "D:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;" + policy.legacyWriterSID + ")"
}

func writeCompletedLegacyFixture(t *testing.T, dir, phase string) {
	t.Helper()
	journal := &Journal{
		Version: 1,
		Phase:   phase,
		Items: []Entry{{
			Target:  `C:\Program Files\LinkPilot\linkpilot-ui.exe`,
			Existed: true,
			Backup:  "old-0",
			Staged:  "new-0",
		}},
		System: json.RawMessage(`{"Registry":[{"Key":"HKLM\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\LinkPilot","File":"registry-0.reg","Exists":true}]}`),
	}
	tx := Transaction{Root: dir}
	if err := tx.save(journal); err != nil {
		t.Fatal(err)
	}
	for name, content := range map[string]string{
		"old-0":                "old payload",
		"new-0":                "new payload",
		"registry-0.reg":       "registry backup",
		"setup.log":            "previous setup log\n",
		"installer-errors.log": "previous installer log\n",
	} {
		mustWrite(t, filepath.Join(dir, name), content)
	}
}

func prepareLegacyDir(t *testing.T, policy directoryPolicy, fixture func(dir string)) string {
	t.Helper()
	dir := filepath.Join(t.TempDir(), "SetupTransaction")
	if err := os.Mkdir(dir, 0700); err != nil {
		t.Fatal(err)
	}
	fixture(dir)
	if err := applySecurity(dir, legacyTestSDDL(t, policy)); err != nil {
		t.Fatal(err)
	}
	return dir
}

func TestLegacyTransactionArtifactsValidation(t *testing.T) {
	t.Run("committed", func(t *testing.T) {
		dir := t.TempDir()
		writeCompletedLegacyFixture(t, dir, "committed")
		artifacts, err := legacyTransactionArtifacts(dir)
		if err != nil {
			t.Fatal(err)
		}
		want := []string{"journal.json", "new-0", "old-0", "registry-0.reg"}
		if strings.Join(artifacts, ",") != strings.Join(want, ",") {
			t.Fatalf("artifacts = %v, want %v", artifacts, want)
		}
		if _, err := os.Stat(filepath.Join(dir, "setup.log")); err != nil {
			t.Fatalf("setup.log should be preserved: %v", err)
		}
	})
	t.Run("rolled-back", func(t *testing.T) {
		dir := t.TempDir()
		writeCompletedLegacyFixture(t, dir, "rolled-back")
		if _, err := legacyTransactionArtifacts(dir); err != nil {
			t.Fatal(err)
		}
	})
	t.Run("unfinished rejected", func(t *testing.T) {
		for _, phase := range []string{"prepared", "applying", "rolling-back"} {
			dir := t.TempDir()
			writeCompletedLegacyFixture(t, dir, phase)
			if _, err := legacyTransactionArtifacts(dir); err == nil || !strings.Contains(err.Error(), "unfinished") {
				t.Fatalf("phase %s accepted: %v", phase, err)
			}
		}
	})
	t.Run("invalid journal rejected", func(t *testing.T) {
		dir := t.TempDir()
		mustWrite(t, filepath.Join(dir, "journal.json"), `{"Version":1,"Phase":"committed"}`)
		if _, err := legacyTransactionArtifacts(dir); err == nil {
			t.Fatal("invalid journal accepted")
		}
	})
	t.Run("unexpected content rejected", func(t *testing.T) {
		dir := t.TempDir()
		writeCompletedLegacyFixture(t, dir, "committed")
		mustWrite(t, filepath.Join(dir, "payload.exe"), "unexpected")
		if _, err := legacyTransactionArtifacts(dir); err == nil || !strings.Contains(err.Error(), "unexpected") {
			t.Fatalf("unexpected file accepted: %v", err)
		}
	})
	t.Run("pending rename rejected", func(t *testing.T) {
		dir := t.TempDir()
		writeCompletedLegacyFixture(t, dir, "committed")
		mustWrite(t, filepath.Join(dir, "journal.json.new"), "partial")
		if _, err := legacyTransactionArtifacts(dir); err == nil {
			t.Fatal("journal.json.new accepted")
		}
	})
	t.Run("orphan registry backup accepted", func(t *testing.T) {
		dir := t.TempDir()
		writeCompletedLegacyFixture(t, dir, "committed")
		mustWrite(t, filepath.Join(dir, "registry-6.reg"), "extra")
		artifacts, err := legacyTransactionArtifacts(dir)
		if err != nil {
			t.Fatal(err)
		}
		want := []string{"journal.json", "new-0", "old-0", "registry-0.reg", "registry-6.reg"}
		if strings.Join(artifacts, ",") != strings.Join(want, ",") {
			t.Fatalf("artifacts = %v, want %v", artifacts, want)
		}
	})
	t.Run("orphan item artifacts accepted", func(t *testing.T) {
		dir := t.TempDir()
		writeCompletedLegacyFixture(t, dir, "committed")
		mustWrite(t, filepath.Join(dir, "old-5"), "old orphan")
		mustWrite(t, filepath.Join(dir, "new-5"), "new orphan")
		artifacts, err := legacyTransactionArtifacts(dir)
		if err != nil {
			t.Fatal(err)
		}
		want := []string{"journal.json", "new-0", "new-5", "old-0", "old-5", "registry-0.reg"}
		if strings.Join(artifacts, ",") != strings.Join(want, ",") {
			t.Fatalf("artifacts = %v, want %v", artifacts, want)
		}
	})
	t.Run("invalid artifact names rejected", func(t *testing.T) {
		for _, name := range []string{
			"registry-abc.reg",
			"registry-.reg",
			"registry-0.txt",
			"old-",
			"old-01",
			"new-abc",
		} {
			dir := t.TempDir()
			writeCompletedLegacyFixture(t, dir, "committed")
			mustWrite(t, filepath.Join(dir, name), "unexpected")
			if _, err := legacyTransactionArtifacts(dir); err == nil || !strings.Contains(err.Error(), "unexpected") {
				t.Fatalf("invalid artifact %q accepted: %v", name, err)
			}
		}
	})
	t.Run("subdirectory rejected", func(t *testing.T) {
		dir := t.TempDir()
		writeCompletedLegacyFixture(t, dir, "committed")
		if err := os.Mkdir(filepath.Join(dir, "old-0-dir"), 0700); err != nil {
			t.Fatal(err)
		}
		if _, err := legacyTransactionArtifacts(dir); err == nil {
			t.Fatal("subdirectory accepted")
		}
	})
	t.Run("logs only", func(t *testing.T) {
		dir := t.TempDir()
		mustWrite(t, filepath.Join(dir, "setup.log"), "log")
		mustWrite(t, filepath.Join(dir, "installer-errors.log"), "log")
		artifacts, err := legacyTransactionArtifacts(dir)
		if err != nil || len(artifacts) != 0 {
			t.Fatalf("logs-only legacy directory: artifacts=%v err=%v", artifacts, err)
		}
	})
	t.Run("logs only with orphan artifacts accepted", func(t *testing.T) {
		dir := t.TempDir()
		mustWrite(t, filepath.Join(dir, "setup.log"), "log")
		mustWrite(t, filepath.Join(dir, "installer-errors.log"), "log")
		mustWrite(t, filepath.Join(dir, "registry-6.reg"), "registry backup")
		mustWrite(t, filepath.Join(dir, "old-4"), "old orphan")
		artifacts, err := legacyTransactionArtifacts(dir)
		if err != nil {
			t.Fatal(err)
		}
		want := []string{"old-4", "registry-6.reg"}
		if strings.Join(artifacts, ",") != strings.Join(want, ",") {
			t.Fatalf("artifacts = %v, want %v", artifacts, want)
		}
	})
	t.Run("logs only with unexpected file rejected", func(t *testing.T) {
		dir := t.TempDir()
		mustWrite(t, filepath.Join(dir, "setup.log"), "log")
		mustWrite(t, filepath.Join(dir, "notes.txt"), "unexpected")
		if _, err := legacyTransactionArtifacts(dir); err == nil {
			t.Fatal("unexpected content accepted")
		}
	})
}

func TestLegacyTransactionACLShape(t *testing.T) {
	user := currentUserSID(t)
	policy := directoryPolicy{
		allowed:         map[string]bool{"S-1-5-18": true, "S-1-5-32-544": true},
		legacyWriterSID: user,
	}
	valid := "O:BAD:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;" + user + ")"
	parse := func(t *testing.T, sddl string) *windows.SECURITY_DESCRIPTOR {
		t.Helper()
		sd, err := windows.SecurityDescriptorFromString(sddl)
		if err != nil {
			t.Fatal(err)
		}
		return sd
	}
	if err := validateLegacyTransactionSecurity(parse(t, valid), "SetupTransaction", policy); err != nil {
		t.Fatalf("legacy ACL rejected: %v", err)
	}
	for name, sddl := range map[string]string{
		"extra group writer": "O:BAD:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;" + user + ")(A;OICI;FA;;;S-1-1-0)",
		"duplicate writer":   "O:BAD:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;" + user + ")(A;OICI;FA;;;" + user + ")",
		"wrong rights":       "O:BAD:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x301bf;;;" + user + ")",
		"unprotected DACL":   "O:BAD:AI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;" + user + ")",
		"untrusted owner":    "O:" + user + "D:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;" + user + ")",
		"deny ACE":           "O:BAD:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;" + user + ")(D;OICI;FA;;;S-1-1-0)",
	} {
		t.Run(name, func(t *testing.T) {
			if err := validateLegacyTransactionSecurity(parse(t, sddl), "SetupTransaction", policy); err == nil {
				t.Fatal("ACL accepted")
			}
		})
	}
}

func TestUserScopeTransactionDirectoryDoesNotMigrateLegacyMachineACL(t *testing.T) {
	legacyPolicy := testLegacyPolicy(t)
	dir := prepareLegacyDir(t, legacyPolicy, func(dir string) {
		writeCompletedLegacyFixture(t, dir, "committed")
	})
	if err := secureTransactionDirectory(dir, false); err == nil || !strings.Contains(err.Error(), "setup directory is writable by") {
		t.Fatalf("user scope accepted legacy machine-style ACL: %v", err)
	}
	if err := validateLegacyTransactionACL(dir, legacyPolicy); err != nil {
		t.Fatalf("user-scope refusal changed legacy ACL: %v", err)
	}
	if _, err := os.Stat(filepath.Join(dir, "journal.json")); err != nil {
		t.Fatalf("user-scope refusal removed journal: %v", err)
	}
}

func TestUserScopeTransactionDirectoryAcceptsProtectedDirectory(t *testing.T) {
	user := currentUserSID(t)
	dir := filepath.Join(t.TempDir(), "SetupTransaction")
	if err := os.Mkdir(dir, 0700); err != nil {
		t.Fatal(err)
	}
	writeCompletedLegacyFixture(t, dir, "committed")
	sddl := "O:" + user + "D:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;" + user + ")"
	if err := applySecurity(dir, sddl); err != nil {
		t.Fatal(err)
	}
	if err := secureTransactionDirectory(dir, false); err != nil {
		t.Fatalf("protected user-scope transaction directory rejected: %v", err)
	}
}

func TestLegacyTransactionMigrationSanitizesCompletedJournal(t *testing.T) {
	policy := testLegacyPolicy(t)
	dir := prepareLegacyDir(t, policy, func(dir string) {
		writeCompletedLegacyFixture(t, dir, "committed")
	})
	if err := checkProtectedDirectory(dir, policy.allowed); err == nil {
		t.Fatal("fixture is unexpectedly protected before migration")
	}
	if err := ensureDirectory(dir, policy, true); err != nil {
		t.Fatalf("legacy directory migration failed: %v", err)
	}
	if err := checkProtectedDirectory(dir, policy.allowed); err != nil {
		t.Fatalf("migrated directory is not protected: %v", err)
	}
	for _, name := range []string{"journal.json", "old-0", "new-0", "registry-0.reg"} {
		if _, err := os.Stat(filepath.Join(dir, name)); !os.IsNotExist(err) {
			t.Fatalf("%s survived migration: %v", name, err)
		}
	}
	for _, name := range []string{"setup.log", "installer-errors.log"} {
		if _, err := os.Stat(filepath.Join(dir, name)); err != nil {
			t.Fatalf("log %s removed: %v", name, err)
		}
	}
	// A marker left by a failed cleanup must block automatic reuse.
	if err := os.WriteFile(filepath.Join(dir, migrationBlockedMarker), []byte("blocked"), 0600); err != nil {
		t.Fatal(err)
	}
	if err := ensureDirectory(dir, policy, true); err == nil || !strings.Contains(err.Error(), "manual recovery") {
		t.Fatalf("migration marker not enforced: %v", err)
	}
}

func TestLegacyTransactionMigrationAcceptsFieldOrphanRegistryBackups(t *testing.T) {
	policy := testLegacyPolicy(t)
	dir := prepareLegacyDir(t, policy, func(dir string) {
		journal := &Journal{
			Version: 1,
			Phase:   "committed",
			Items: []Entry{{
				Target:  `C:\Program Files\LinkPilot\linkpilot-ui.exe`,
				Existed: true,
				Backup:  "old-0",
				Staged:  "new-0",
			}},
			System: json.RawMessage(`{"Registry":[{"File":"registry-0.reg","Exists":true},{"File":"registry-1.reg","Exists":false},{"File":"registry-2.reg","Exists":true}]}`),
		}
		if err := (&Transaction{Root: dir}).save(journal); err != nil {
			t.Fatal(err)
		}
		for name, content := range map[string]string{
			"old-0":                "old payload",
			"new-0":                "new payload",
			"registry-0.reg":       "uninstall registry backup",
			"registry-2.reg":       "core policy registry backup",
			"registry-6.reg":       "older-generation registry backup",
			"setup.log":            "previous setup log\n",
			"installer-errors.log": "previous installer log\n",
		} {
			mustWrite(t, filepath.Join(dir, name), content)
		}
	})
	if err := ensureDirectory(dir, policy, true); err != nil {
		t.Fatalf("legacy directory with orphan registry backup failed migration: %v", err)
	}
	if err := checkProtectedDirectory(dir, policy.allowed); err != nil {
		t.Fatalf("migrated directory is not protected: %v", err)
	}
	for _, name := range []string{"journal.json", "old-0", "new-0", "registry-0.reg", "registry-2.reg", "registry-6.reg"} {
		if _, err := os.Stat(filepath.Join(dir, name)); !os.IsNotExist(err) {
			t.Fatalf("%s survived migration: %v", name, err)
		}
	}
	for _, name := range []string{"setup.log", "installer-errors.log"} {
		if _, err := os.Stat(filepath.Join(dir, name)); err != nil {
			t.Fatalf("log %s removed: %v", name, err)
		}
	}
}

func TestLegacyTransactionMigrationRejectsSuspiciousContent(t *testing.T) {
	policy := testLegacyPolicy(t)
	cases := []struct {
		name     string
		fixture  func(string)
		leftover string
	}{
		{"unfinished", func(dir string) { writeCompletedLegacyFixture(t, dir, "applying") }, "journal.json"},
		{"invalid journal", func(dir string) { mustWrite(t, filepath.Join(dir, "journal.json"), "not json") }, "journal.json"},
		{"unexpected file", func(dir string) {
			writeCompletedLegacyFixture(t, dir, "committed")
			mustWrite(t, filepath.Join(dir, "notes.txt"), "unexpected")
		}, "notes.txt"},
		{"invalid registry name", func(dir string) {
			writeCompletedLegacyFixture(t, dir, "committed")
			mustWrite(t, filepath.Join(dir, "registry-abc.reg"), "unexpected")
		}, "registry-abc.reg"},
		{"empty registry index", func(dir string) {
			writeCompletedLegacyFixture(t, dir, "committed")
			mustWrite(t, filepath.Join(dir, "registry-.reg"), "unexpected")
		}, "registry-.reg"},
		{"invalid item name", func(dir string) {
			writeCompletedLegacyFixture(t, dir, "committed")
			mustWrite(t, filepath.Join(dir, "old-01"), "unexpected")
		}, "old-01"},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			dir := prepareLegacyDir(t, policy, tc.fixture)
			if err := ensureDirectory(dir, policy, true); err == nil || !strings.Contains(err.Error(), "manual recovery") {
				t.Fatalf("suspicious legacy directory accepted: %v", err)
			}
			// Refusal must not tighten the ACL; otherwise the next run would
			// trust the untrusted journal as if it had always been protected.
			if err := validateLegacyTransactionACL(dir, policy); err != nil {
				t.Fatalf("refusal changed legacy ACL: %v", err)
			}
			if _, err := os.Stat(filepath.Join(dir, "journal.json")); err != nil {
				t.Fatalf("refusal removed journal needed for manual recovery: %v", err)
			}
			if _, err := os.Stat(filepath.Join(dir, tc.leftover)); err != nil {
				t.Fatalf("refusal removed suspicious content %s: %v", tc.leftover, err)
			}
		})
	}
}

func TestWindowsMachineLegacyTransactionDirectoryMigrates(t *testing.T) {
	if !windows.GetCurrentProcessToken().IsElevated() {
		t.Skip("machine-scope legacy ACL reproduction requires elevation")
	}
	user := currentUserSID(t)
	dir := filepath.Join(t.TempDir(), "SetupTransaction")
	if err := os.Mkdir(dir, 0700); err != nil {
		t.Fatal(err)
	}
	writeCompletedLegacyFixture(t, dir, "committed")
	legacySDDL := "O:BAD:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;" + user + ")"
	if err := applySecurity(dir, legacySDDL); err != nil {
		t.Skipf("cannot reproduce machine legacy ACL: %v", err)
	}
	if err := secureDirectory(dir, true, false); err == nil || !strings.Contains(err.Error(), user) {
		t.Skipf("machine legacy ACL fixture does not exercise strict rejection: %v", err)
	}
	if err := secureTransactionDirectory(dir, true); err != nil {
		t.Fatalf("machine legacy migration failed: %v", err)
	}
	if err := secureDirectory(dir, true, false); err != nil {
		t.Fatalf("migrated machine directory failed strict check: %v", err)
	}
	for _, name := range []string{"journal.json", "old-0", "new-0", "registry-0.reg"} {
		if _, err := os.Stat(filepath.Join(dir, name)); !os.IsNotExist(err) {
			t.Fatalf("%s survived machine migration: %v", name, err)
		}
	}
	if _, err := os.Stat(filepath.Join(dir, "setup.log")); err != nil {
		t.Fatalf("setup.log removed by machine migration: %v", err)
	}
}

func TestLegacyTransactionMigrationAcceptsRolledBackAndLogsOnly(t *testing.T) {
	policy := testLegacyPolicy(t)
	for name, fixture := range map[string]func(string){
		"rolled-back": func(dir string) { writeCompletedLegacyFixture(t, dir, "rolled-back") },
		"logs-only": func(dir string) {
			mustWrite(t, filepath.Join(dir, "setup.log"), "log")
			mustWrite(t, filepath.Join(dir, "installer-errors.log"), "log")
		},
	} {
		t.Run(name, func(t *testing.T) {
			dir := prepareLegacyDir(t, policy, fixture)
			if err := ensureDirectory(dir, policy, true); err != nil {
				t.Fatalf("migration failed: %v", err)
			}
			if err := checkProtectedDirectory(dir, policy.allowed); err != nil {
				t.Fatalf("directory not protected: %v", err)
			}
		})
	}
}

func TestLegacyTransactionMigrationSortsArtifactsDeterministically(t *testing.T) {
	dir := t.TempDir()
	writeCompletedLegacyFixture(t, dir, "committed")
	mustWrite(t, filepath.Join(dir, "registry-1.reg"), "extra")
	mustWrite(t, filepath.Join(dir, "registry-6.reg"), "orphan extra")
	// Add registry-1 to the journal system list so it is an expected artifact;
	// registry-6.reg is an orphaned setup-owned backup that must also sort in.
	j, err := readJournal(filepath.Join(dir, "journal.json"))
	if err != nil {
		t.Fatal(err)
	}
	j.System = json.RawMessage(`{"Registry":[{"File":"registry-0.reg"},{"File":"registry-1.reg"}]}`)
	if err := (&Transaction{Root: dir}).save(j); err != nil {
		t.Fatal(err)
	}
	artifacts, err := legacyTransactionArtifacts(dir)
	if err != nil {
		t.Fatal(err)
	}
	want := []string{"journal.json", "new-0", "old-0", "registry-0.reg", "registry-1.reg", "registry-6.reg"}
	if strings.Join(artifacts, ",") != strings.Join(want, ",") {
		t.Fatalf("artifacts = %v, want %v", artifacts, want)
	}
	rest := append([]string(nil), artifacts[1:]...)
	if !sort.StringsAreSorted(rest) {
		t.Fatalf("artifact order is not deterministic: %v", artifacts)
	}
	if artifacts[0] != "journal.json" {
		t.Fatalf("journal must be removed first: %v", artifacts)
	}
}
