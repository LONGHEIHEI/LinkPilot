//go:build windows

package chromepolicy

import (
	"strings"

	"golang.org/x/sys/windows"
)

// validCanonicalSID validates a user SID through Windows' own SID conversion
// API and requires the canonical string form returned by Windows. This keeps
// local/domain account SIDs (S-1-5-21-...) and Microsoft Entra ID SIDs
// (S-1-12-1-...) valid while rejecting malformed, non-canonical, path-like or
// non-user SIDs.
func validCanonicalSID(sid string) bool {
	if sid == "" || len(sid) > 184 || strings.TrimSpace(sid) != sid || strings.ContainsAny(sid, "\\/\x00") {
		return false
	}
	parsed, err := windows.StringToSid(sid)
	if err != nil || parsed == nil || !parsed.IsValid() {
		return false
	}
	if parsed.String() != sid {
		return false
	}
	switch parsed.IdentifierAuthority() {
	case windows.SECURITY_NT_AUTHORITY:
		// Local/domain account SID: S-1-5-21-<domain>-<domain>-<domain>-<rid>.
		return parsed.SubAuthorityCount() == 5 && parsed.SubAuthority(0) == 21
	case windows.SidIdentifierAuthority{Value: [6]byte{0, 0, 0, 0, 0, 12}}:
		// Microsoft Entra ID user/group SID: S-1-12-<tenant-type>-<4 uint32s>.
		// Accept sovereign-cloud tenant-type values under the same authority.
		return parsed.SubAuthorityCount() == 5
	default:
		return false
	}
}
