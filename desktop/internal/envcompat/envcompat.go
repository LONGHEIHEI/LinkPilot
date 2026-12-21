// Package envcompat centralizes LinkPilot's environment variable lookup.
//
// New code reads and writes only canonical LINKPILOT_* names. For installed
// users who still launch through legacy scripts or integrations, lookups fall
// back to the pre-rename HYPOMUX_* name. The canonical name always wins, even
// when explicitly set to an empty value, so a misconfigured new variable can
// never silently re-enable a stale legacy setting.
package envcompat

import "os"

const (
	// Prefix is the canonical LinkPilot environment prefix.
	Prefix = "LINKPILOT_"
	// LegacyPrefix is the pre-rename prefix, supported for read fallback only.
	LegacyPrefix = "HYPOMUX_"
)

// Name returns the canonical environment variable name for suffix.
func Name(suffix string) string {
	return Prefix + suffix
}

// LegacyName returns the legacy environment variable name for suffix.
func LegacyName(suffix string) string {
	return LegacyPrefix + suffix
}

// Lookup resolves suffix with the canonical name taking priority over the
// legacy name. The legacy variable is consulted only when the canonical one is
// not set at all.
func Lookup(suffix string) (string, bool) {
	if value, ok := os.LookupEnv(Name(suffix)); ok {
		return value, true
	}
	if value, ok := os.LookupEnv(LegacyName(suffix)); ok {
		return value, true
	}
	return "", false
}

// Getenv returns the resolved value or an empty string when neither variable
// is set.
func Getenv(suffix string) string {
	value, _ := Lookup(suffix)
	return value
}
