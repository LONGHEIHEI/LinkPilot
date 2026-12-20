// Command hypomux-backend is the Phase 0 headless HypoMux backend.
//
// It runs the existing desktop/internal/services graph without Wails or a
// WebView and speaks the JSON-RPC/JSONL protocol documented in
// docs/cpui-phase0.md over stdin/stdout. Logs go to stderr only; stdout is
// reserved for protocol frames.
package main

import (
	"context"
	"errors"
	"io"
	"log"
	"os"
	"os/signal"
	"syscall"

	"github.com/Hypostasis-Cat/HypoMux/desktop/internal/headless"
)

func main() {
	os.Exit(run(os.Stdin, os.Stdout, os.Stderr))
}

func run(stdin io.Reader, stdout, stderr io.Writer) int {
	logger := log.New(stderr, "[hypomux-backend] ", log.LstdFlags|log.Lmicroseconds)
	logf := func(format string, args ...any) {
		logger.Printf(format, args...)
	}

	services := headless.NewServices()
	defer services.Shutdown()

	if err := services.Settings.StartupError(); err != nil {
		// Unlike the Wails shell, the headless backend stays alive so the UI
		// can display the precise startup error from settings.snapshot.
		logf("settings startup error (%s): %v", services.Settings.StartupErrorPath(), err)
	}

	server := headless.NewServer(services, logf)
	services.SetQuit(server.RequestShutdown)
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()

	logf("ready protocol=%d version=%s", headless.ProtocolVersion, headless.BackendVersion)
	if err := server.Serve(ctx, stdin, stdout); err != nil && !errors.Is(err, context.Canceled) {
		logf("serve error: %v", err)
		return 1
	}
	logf("shutdown complete")
	return 0
}
