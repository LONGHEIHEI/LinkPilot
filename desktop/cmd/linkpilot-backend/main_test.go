package main

import (
	"io"
	"strings"
	"testing"
)

func TestRunNativeHelperRejectsUnknownAndMalformedUpdateArgs(t *testing.T) {
	if code, handled := runNativeHelper(nil); handled || code != 0 {
		t.Fatalf("empty args handled=%t code=%d", handled, code)
	}
	if code, handled := runNativeHelper([]string{"--unknown-helper"}); handled || code != 0 {
		t.Fatalf("unknown helper handled=%t code=%d", handled, code)
	}
	// Malformed helper arguments must fail before touching any file or network.
	if code, handled := runNativeHelper([]string{"--run-update"}); !handled || code != 2 {
		t.Fatalf("missing update args handled=%t code=%d", handled, code)
	}
}

func TestRunNativeHelperCleanupLocalDoHIsNoOpWithoutState(t *testing.T) {
	t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
	if code, handled := runNativeHelper([]string{"--cleanup-local-doh"}); !handled || code != 0 {
		t.Fatalf("cleanup-local-doh handled=%t code=%d", handled, code)
	}
}

func TestRunRejectsInvalidEditionBeforeStartingServices(t *testing.T) {
	t.Setenv("LINKPILOT_EDITION", "inno")
	if code := run(strings.NewReader(""), io.Discard, io.Discard); code != 2 {
		t.Fatalf("invalid edition exit code = %d", code)
	}
}
