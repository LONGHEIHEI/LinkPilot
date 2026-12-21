// Package envcompat centralizes LinkPilot engine environment variable lookup.
//
// Canonical LINKPILOT_* names always win. Pre-rename HYPOMUX_* names are
// consulted only when the canonical variable is unset, keeping legacy tuning
// scripts functioning without allowing stale values to override new ones.
package envcompat

import "os"

const (
	// Prefix is the canonical LinkPilot environment prefix.
	Prefix = "LINKPILOT_"
	// LegacyPrefix is the pre-rename prefix, supported for read fallback only.
	LegacyPrefix = "HYPOMUX_"
)

// Lookup resolves suffix with the canonical name taking priority over legacy.
func Lookup(suffix string) (string, bool) {
	if value, ok := os.LookupEnv(Prefix + suffix); ok {
		return value, true
	}
	if value, ok := os.LookupEnv(LegacyPrefix + suffix); ok {
		return value, true
	}
	return "", false
}

// Getenv returns the resolved value or an empty string when unset.
func Getenv(suffix string) string {
	value, _ := Lookup(suffix)
	return value
}
