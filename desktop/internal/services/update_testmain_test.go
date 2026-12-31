package services

import (
	"context"
	"os"
	"path/filepath"
	"testing"
)

// TestMain points every test at an isolated data directory so no unit test can
// read or write the real ~/.linkpilot state. Individual tests that exercise
// updater persistence should still call isolateUpdater or set s.dataDir.
func TestMain(m *testing.M) {
	dir, err := os.MkdirTemp("", "linkpilot-services-test-")
	if err != nil {
		panic(err)
	}
	_ = os.Setenv("LINKPILOT_DATA_DIR", dir)
	code := m.Run()
	_ = os.RemoveAll(dir)
	os.Exit(code)
}

// isolateUpdater gives an updater a fresh temp data directory and a successful
// health-check stub so existing download tests do not issue extra probes.
func isolateUpdater(t *testing.T, s *UpdaterService) {
	t.Helper()
	s.dataDir = t.TempDir()
	s.healthCheck = func(context.Context, []string) []UpdateHealthEndpoint {
		return []UpdateHealthEndpoint{{Label: "test", OK: true}}
	}
}

func okHealthEndpoints() []UpdateHealthEndpoint {
	return []UpdateHealthEndpoint{{Label: "test", Kind: "installer", OK: true, Status: 200}}
}

func mirrorFileNameForTest(tag, installerName string) string {
	return filepath.Join("updates", "partials", tag, installerName)
}
