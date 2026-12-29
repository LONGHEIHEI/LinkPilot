//go:build windows

package main

import (
	"context"
	"errors"
	"fmt"
	"os"
	"strings"
	"testing"
	"time"

	"golang.org/x/sys/windows"
)

// TestConnectServicePipeEarlyClientDisconnectIsRetryable reproduces the SCM
// 7023 crash path: a client that connects and closes before ConnectNamedPipe
// runs makes Windows return ERROR_NO_DATA. That is a transient client gone,
// not a fatal service error.
func TestConnectServicePipeEarlyClientDisconnectIsRetryable(t *testing.T) {
	pipeName := fmt.Sprintf(`\\.\pipe\LinkPilot-Core-EarlyClose-Test-%d-%d`, os.Getpid(), time.Now().UnixNano())
	handle, err := createServicePipeNamed(pipeName)
	if err != nil {
		t.Fatal(err)
	}
	defer windows.CloseHandle(handle)

	name, err := windows.UTF16PtrFromString(pipeName)
	if err != nil {
		t.Fatal(err)
	}
	client, err := windows.CreateFile(
		name,
		windows.GENERIC_READ|windows.GENERIC_WRITE,
		0,
		nil,
		windows.OPEN_EXISTING,
		windows.FILE_FLAG_OVERLAPPED,
		0,
	)
	if err != nil {
		if errors.Is(err, windows.ERROR_ACCESS_DENIED) {
			t.Skip("test token is not an interactive user allowed by the production pipe ACL")
		}
		t.Fatal(err)
	}
	// Close before the server calls ConnectNamedPipe.
	_ = windows.CloseHandle(client)

	ctx, cancel := context.WithTimeout(context.Background(), 200*time.Millisecond)
	defer cancel()
	err = connectServicePipe(ctx, handle)
	if err == nil {
		t.Fatal("expected early client disconnect error")
	}
	if errors.Is(err, context.DeadlineExceeded) {
		t.Fatalf("early client disconnect was reported as a timeout: %v", err)
	}
	if !errors.Is(err, errServiceClientDisconnected) {
		t.Fatalf("expected transient client disconnect, got %v", err)
	}
	if !isRetryableServiceAcceptError(err) {
		t.Fatalf("early client disconnect would terminate the service: %v", err)
	}
}

func TestServiceAcceptErrorClassification(t *testing.T) {
	cases := []struct {
		name string
		err  error
		want bool
	}{
		{name: "rejected client", err: fmt.Errorf("%w: untrusted", errServiceClientRejected), want: true},
		{name: "early disconnect", err: fmt.Errorf("%w: %v", errServiceClientDisconnected, windows.ERROR_NO_DATA), want: true},
		{name: "deadline", err: context.DeadlineExceeded, want: false},
		{name: "create pipe", err: errors.New("create Core Service pipe: access denied"), want: false},
	}
	for _, testCase := range cases {
		if got := isRetryableServiceAcceptError(testCase.err); got != testCase.want {
			t.Errorf("%s: retryable = %t, want %t", testCase.name, got, testCase.want)
		}
	}
}

func TestRunServiceSessionRecoversPanic(t *testing.T) {
	err := runServiceSession(func() error {
		panic("malformed request panic")
	})
	if err == nil || !strings.Contains(err.Error(), "malformed request panic") {
		t.Fatalf("expected recovered panic error, got %v", err)
	}
	if err := runServiceSession(func() error { return nil }); err != nil {
		t.Fatalf("normal session returned %v", err)
	}
}
