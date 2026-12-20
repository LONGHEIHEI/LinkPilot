package envcompat

import (
	"os"
	"testing"
)

func TestLookupCanonicalPriorityAndLegacyFallback(t *testing.T) {
	t.Setenv("LINKPILOT_TCP_TUNING", "new")
	t.Setenv("HYPOMUX_TCP_TUNING", "legacy")
	if got := Getenv("TCP_TUNING"); got != "new" {
		t.Fatalf("canonical value did not win: %q", got)
	}
	if err := os.Unsetenv("LINKPILOT_TCP_TUNING"); err != nil {
		t.Fatal(err)
	}
	if got := Getenv("TCP_TUNING"); got != "legacy" {
		t.Fatalf("legacy fallback not used: %q", got)
	}
	t.Setenv("LINKPILOT_TCP_TUNING", "")
	if got := Getenv("TCP_TUNING"); got != "" {
		t.Fatalf("explicit empty canonical value did not take priority: %q", got)
	}
}
