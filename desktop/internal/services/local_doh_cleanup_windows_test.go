//go:build windows

package services

import (
	"os"
	"path/filepath"
	"strings"
	"testing"

	"golang.org/x/sys/windows"
)

func TestPrepareLocalDoHCertDirectoryForCleanupOnTempDirectory(t *testing.T) {
	currentSID, err := currentProcessUserSID()
	if err != nil {
		t.Fatal(err)
	}
	const originalOwnerSID = "S-1-5-21-100-200-300-1001" // Valid SID for SDDL only; not a well-known alias.

	baseDir := t.TempDir()
	certDir := filepath.Join(baseDir, "local_doh")
	runtimeDir := filepath.Join(certDir, localDoHRuntimeDirName)
	if err := os.MkdirAll(runtimeDir, 0o700); err != nil {
		t.Fatal(err)
	}
	leafFile := filepath.Join(certDir, localDoHLeafCertFile)
	leafKeyFile := filepath.Join(runtimeDir, localDoHLeafKeyFile)
	for _, path := range []string{leafFile, leafKeyFile} {
		if err := os.WriteFile(path, []byte("test-only"), 0o600); err != nil {
			t.Fatal(err)
		}
	}

	if err := prepareLocalDoHCertDirectoryForCleanup(certDir, originalOwnerSID); err != nil {
		t.Fatalf("prepare temp local_doh directory ACL: %v", err)
	}
	currentSDDLToken := canonicalSDDLSIDToken(t, currentSID)
	originalOwnerSDDLToken := canonicalSDDLSIDToken(t, originalOwnerSID)
	verify := func(path string, isDir bool) {
		t.Helper()
		sd, err := windows.GetNamedSecurityInfo(
			path,
			windows.SE_FILE_OBJECT,
			windows.OWNER_SECURITY_INFORMATION|windows.DACL_SECURITY_INFORMATION,
		)
		if err != nil {
			t.Fatalf("read security info for %s: %v", path, err)
		}
		owner, _, err := sd.Owner()
		if err != nil || owner == nil {
			t.Fatalf("read owner for %s: owner=%v err=%v", path, owner, err)
		}
		if !strings.EqualFold(owner.String(), currentSID) {
			t.Fatalf("owner for %s = %q, want elevated current SID %q", path, owner.String(), currentSID)
		}
		sddl := strings.ToUpper(sd.String())
		if !strings.Contains(sddl, "D:P") {
			t.Fatalf("DACL for %s is not protected: %s", path, sddl)
		}
		acePrefix := "(A;;FA;;;"
		if isDir {
			acePrefix = "(A;OICI;FA;;;"
		}
		for _, want := range []string{
			acePrefix + "SY)",
			acePrefix + currentSDDLToken + ")",
			acePrefix + originalOwnerSDDLToken + ")",
		} {
			if !strings.Contains(sddl, want) {
				t.Fatalf("ACL for %s missing %s: %s", path, want, sddl)
			}
		}
	}
	verify(certDir, true)
	verify(leafFile, false)
	verify(runtimeDir, true)
	verify(leafKeyFile, false)

	if err := os.RemoveAll(certDir); err != nil {
		t.Fatalf("remove prepared temp cert directory: %v", err)
	}
	if _, err := os.Stat(certDir); !os.IsNotExist(err) {
		t.Fatalf("prepared cert directory remained: %v", err)
	}
}

// canonicalSDDLSIDToken returns the SDDL spelling Windows writes for a SID.
// Well-known principals are stored as two-letter aliases (the built-in
// Administrator RID 500 becomes "LA"), so raw SID string matching fails for
// those accounts even though the ACE grants the same SID.
func canonicalSDDLSIDToken(t *testing.T, sid string) string {
	t.Helper()
	descriptor, err := windows.SecurityDescriptorFromString("D:P(A;;FA;;;" + sid + ")")
	if err != nil {
		t.Fatalf("build SDDL token probe for %s: %v", sid, err)
	}
	sddl := descriptor.String()
	const acePrefix = "(A;;FA;;;"
	start := strings.Index(sddl, acePrefix)
	if start < 0 {
		t.Fatalf("SDDL token probe for %s missing ACE: %s", sid, sddl)
	}
	start += len(acePrefix)
	end := strings.Index(sddl[start:], ")")
	if end < 0 {
		t.Fatalf("SDDL token probe for %s is malformed: %s", sid, sddl)
	}
	return strings.ToUpper(sddl[start : start+end])
}

func TestPrepareLocalDoHCertDirectoryForCleanupRejectsNonLocalDoHPath(t *testing.T) {
	baseDir := t.TempDir()
	for _, path := range []string{
		filepath.Join(baseDir, "not_local_doh"),
		filepath.Join(baseDir, "local_doh", localDoHRuntimeDirName),
		"local_doh",
	} {
		if err := prepareLocalDoHCertDirectoryForCleanup(path, ""); err == nil {
			t.Fatalf("prepare accepted non-local_doh cert path %q", path)
		}
	}
}
