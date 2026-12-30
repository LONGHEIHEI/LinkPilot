//go:build windows

package main

import (
	"os"
	"strings"
	"testing"
)

func TestServiceClientUserSIDReadsCurrentProcessToken(t *testing.T) {
	sid, err := serviceClientUserSID(uint32(os.Getpid()))
	if err != nil {
		t.Fatal(err)
	}
	if !strings.HasPrefix(sid, "S-1-") {
		t.Fatalf("client SID = %q, want SID string", sid)
	}
	if _, err := serviceClientUserSID(0); err == nil {
		t.Fatal("invalid client PID was accepted")
	}
}
