//go:build !windows

package chromepolicy

import (
	"strconv"
	"strings"
)

// validCanonicalSID mirrors sid_windows.go for non-Windows builds/tests where
// the Windows SID APIs are unavailable. It accepts the same canonical user SID
// families: local/domain accounts (S-1-5-21-...) and Microsoft Entra ID
// (S-1-12-...).
func validCanonicalSID(sid string) bool {
	if sid == "" || len(sid) > 184 || strings.TrimSpace(sid) != sid || strings.ContainsAny(sid, "\\/\x00") {
		return false
	}
	parts := strings.Split(sid, "-")
	if len(parts) < 4 || parts[0] != "S" || parts[1] != "1" {
		return false
	}
	authority, ok := canonicalSIDPart(parts[2], 48)
	if !ok {
		return false
	}
	subAuthorities := parts[3:]
	if len(subAuthorities) == 0 || len(subAuthorities) > 15 {
		return false
	}
	for _, part := range subAuthorities {
		if _, ok := canonicalSIDPart(part, 32); !ok {
			return false
		}
	}
	switch authority {
	case 5:
		return len(subAuthorities) == 5 && subAuthorities[0] == "21"
	case 12:
		return len(subAuthorities) == 5
	default:
		return false
	}
}

func canonicalSIDPart(part string, bits int) (uint64, bool) {
	if part == "" || (len(part) > 1 && part[0] == '0') {
		return 0, false
	}
	for _, r := range part {
		if r < '0' || r > '9' {
			return 0, false
		}
	}
	value, err := strconv.ParseUint(part, 10, bits)
	if err != nil {
		return 0, false
	}
	return value, true
}
