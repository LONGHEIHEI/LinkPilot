package main

import "testing"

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
