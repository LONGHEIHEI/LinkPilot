// Command linkpilot-backend is the Phase 0+ headless LinkPilot backend.
//
// It runs the existing desktop/internal/services graph without Wails or a
// WebView and speaks the JSON-RPC/JSONL protocol documented in
// docs/cpui-phase0.md over stdin/stdout. Logs go to stderr only; stdout is
// reserved for protocol frames.
//
// It also handles the native helper subcommands shared with the Wails desktop
// entrypoint so the CPUI installer/uninstaller and updater keep working:
// --run-update (copied temporary updater helper) and --recover-network.
package main

import (
	"context"
	"errors"
	"fmt"
	"io"
	"log"
	"os"
	"os/signal"
	"syscall"
	"time"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/engineclient"
	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/headless"
	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/services"
)

func main() {
	if code, handled := runNativeHelper(os.Args[1:]); handled {
		os.Exit(code)
	}
	os.Exit(run(os.Stdin, os.Stdout, os.Stderr))
}

// runNativeHelper preserves the installer/updater helper entrypoints without
// starting the JSONL server or initializing any UI. It must stay headless.
func runNativeHelper(args []string) (int, bool) {
	if len(args) == 0 {
		return 0, false
	}
	switch args[0] {
	case "--run-update":
		return services.RunUpdateHelper(args[1:]), true
	case "--recover-network":
		if err := services.RecoverSystemProxy(); err != nil {
			fmt.Fprintf(os.Stderr, "recover LinkPilot system proxy: %v\n", err)
			return 1, true
		}
		return 0, true
	case "--cleanup-local-doh":
		if err := services.CleanupLocalDoHInstallation(); err != nil {
			fmt.Fprintf(os.Stderr, "cleanup LinkPilot local DoH: %v\n", err)
			return 1, true
		}
		return 0, true
	case "--core-service-self-test":
		ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
		defer cancel()
		if err := runCoreServiceSelfTest(ctx); err != nil {
			fmt.Fprintf(os.Stderr, "Core Service self-test failed: %v\n", err)
			return 1, true
		}
		return 0, true
	default:
		return 0, false
	}
}

// runCoreServiceSelfTest mirrors the Wails desktop self-test: it requires the
// installed LinkPilotCore service (never the UAC fallback) and round-trips the
// core status and engine health RPCs.
func runCoreServiceSelfTest(ctx context.Context) error {
	client := engineclient.New()
	defer client.Kill()
	hello, err := client.EnsureElevated(ctx)
	if err != nil {
		return err
	}
	if !hello.Elevated {
		return fmt.Errorf("Core Service 未报告管理员身份")
	}
	if hello.Launcher != "service" || hello.Fallback {
		return fmt.Errorf("连接未使用已安装 Core Service（launcher=%s fallback=%t）", hello.Launcher, hello.Fallback)
	}
	for _, method := range []string{"engine.status", "health.check", "engine.status"} {
		var response map[string]any
		if err := client.Request(ctx, method, nil, &response); err != nil {
			return fmt.Errorf("%s：%w", method, err)
		}
	}
	return nil
}

func run(stdin io.Reader, stdout, stderr io.Writer) int {
	logger := log.New(stderr, "[linkpilot-backend] ", log.LstdFlags|log.Lmicroseconds)
	logf := func(format string, args ...any) {
		logger.Printf(format, args...)
	}

	edition, err := services.EditionFromEnvironment()
	if err != nil {
		logf("invalid edition: %v", err)
		return 2
	}
	logf("edition=%s", edition)

	svc := headless.NewServicesWithEdition(edition)
	defer svc.Shutdown()

	if err := svc.Settings.StartupError(); err != nil {
		// Unlike the Wails shell, the headless backend stays alive so the UI
		// can display the precise startup error from settings.snapshot.
		logf("settings startup error (%s): %v", svc.Settings.StartupErrorPath(), err)
	}

	server := headless.NewServer(svc, logf)
	svc.SetQuit(server.RequestShutdown)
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
