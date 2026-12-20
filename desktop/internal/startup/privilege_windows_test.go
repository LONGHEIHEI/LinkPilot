//go:build windows

package startup

import (
	"slices"
	"testing"
)

func TestLegacyAutostartTaskCleanupCoversLegacyAndCanonicalTasks(t *testing.T) {
	for _, want := range []string{`\LinkPilotAutoStart`, `\HypoMuxAutoStart`} {
		if !slices.Contains(legacyAutostartTaskNames, want) {
			t.Fatalf("legacy autostart task list %q is missing %q", legacyAutostartTaskNames, want)
		}
	}
	if len(legacyAutostartTaskNames) != 2 {
		t.Fatalf("unexpected legacy autostart task count: %q", legacyAutostartTaskNames)
	}
}
