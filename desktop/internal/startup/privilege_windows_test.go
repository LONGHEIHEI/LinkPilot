//go:build windows

package startup

import (
	"slices"
	"testing"
)

func TestAutostartTaskCleanupCoversOnlyCanonicalTask(t *testing.T) {
	if !slices.Contains(autostartTaskNames, `\LinkPilotAutoStart`) {
		t.Fatalf("autostart task list %q is missing LinkPilot task", autostartTaskNames)
	}
	if slices.Contains(autostartTaskNames, `\HypoMuxAutoStart`) {
		t.Fatalf("autostart task list %q must not include HypoMux", autostartTaskNames)
	}
	if len(autostartTaskNames) != 1 {
		t.Fatalf("unexpected autostart task count: %q", autostartTaskNames)
	}
}
