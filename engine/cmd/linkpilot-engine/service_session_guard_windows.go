//go:build windows

package main

import (
	"errors"
	"fmt"
	"os"
	"runtime/debug"

	"golang.org/x/sys/windows"
)

// runServiceSession keeps a per-client panic inside that session so the
// service remains available for the next authenticated UI connection.
func runServiceSession(run func() error) (err error) {
	defer func() {
		if recovered := recover(); recovered != nil {
			fmt.Fprintf(os.Stderr, "Core Service session panic: %v\n%s\n", recovered, debug.Stack())
			err = fmt.Errorf("Core Service session panic: %v", recovered)
		}
	}()
	return run()
}

func isRetryableServiceAcceptError(err error) bool {
	return errors.Is(err, errServiceClientRejected) || errors.Is(err, errServiceClientDisconnected)
}

// isTransientServicePipeConnectError reports client-side disconnects during
// the named-pipe connect race. Windows can report ERROR_NO_DATA when a client
// connects and closes before ConnectNamedPipe runs; a probe or teardown must
// not terminate the service host.
func isTransientServicePipeConnectError(err error) bool {
	return errors.Is(err, windows.ERROR_NO_DATA) ||
		errors.Is(err, windows.ERROR_PIPE_NOT_CONNECTED) ||
		errors.Is(err, windows.ERROR_BROKEN_PIPE)
}
