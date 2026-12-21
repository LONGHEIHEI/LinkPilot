package services

import (
	"errors"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func writeMigrationFixture(t *testing.T, path string, data []byte) {
	t.Helper()
	if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, data, 0o600); err != nil {
		t.Fatal(err)
	}
}

func TestLegacyDataMigrationFreshInstallDoesNothing(t *testing.T) {
	base := t.TempDir()
	legacy := filepath.Join(base, "old")
	current := filepath.Join(base, "new")
	report := migrateLegacyDataRoots([]legacyDataMigrationRoot{{Name: "user", Legacy: legacy, Current: current, ReportFile: true}})
	if len(report.Roots) != 1 || report.Roots[0].Status != "legacy-absent" || report.HasErrors() {
		t.Fatalf("unexpected fresh-install report: %+v", report)
	}
	if _, err := os.Lstat(current); !os.IsNotExist(err) {
		t.Fatalf("fresh install created destination: %v", err)
	}
}

func TestLegacyDataMigrationCopiesConfigAppearanceLogsAndCorruptFiles(t *testing.T) {
	base := t.TempDir()
	legacy := filepath.Join(base, "old")
	current := filepath.Join(base, "new")
	writeMigrationFixture(t, filepath.Join(legacy, "settings.json"), []byte(`{"language":"en"}`))
	writeMigrationFixture(t, filepath.Join(legacy, "config.json"), []byte(`{"run_mode":"tun"}`))
	writeMigrationFixture(t, filepath.Join(legacy, "appearance", "background.png"), []byte("wallpaper-bytes"))
	writeMigrationFixture(t, filepath.Join(legacy, "logs", "app.log"), []byte("line1\nline2\n"))
	writeMigrationFixture(t, filepath.Join(legacy, "corrupt.json"), []byte{0xff, 0x00, '{'})
	readOnly := filepath.Join(legacy, "blocked_domains.json")
	writeMigrationFixture(t, readOnly, []byte(`{"WLAN":{"example.com":123}}`))
	if err := os.Chmod(readOnly, 0o444); err != nil {
		t.Fatal(err)
	}
	report := migrateLegacyDataRoots([]legacyDataMigrationRoot{{Name: "user", Legacy: legacy, Current: current, ReportFile: true}})
	root := report.Roots[0]
	if root.Status != "migrated" || root.Errors != nil || root.Copied != 6 || !root.LegacyRaw {
		t.Fatalf("unexpected migration report: %+v", report)
	}
	for relative, want := range map[string]string{
		"settings.json":              `{"language":"en"}`,
		"config.json":                `{"run_mode":"tun"}`,
		"appearance/background.png":  "wallpaper-bytes",
		"logs/app.log":               "line1\nline2\n",
		"corrupt.json":               string([]byte{0xff, 0x00, '{'}),
		"blocked_domains.json":       `{"WLAN":{"example.com":123}}`,
		"legacy-data-migration.json": "",
	} {
		stamp := filepath.Join(current, filepath.FromSlash(relative))
		data, err := os.ReadFile(stamp)
		if err != nil {
			t.Fatalf("migrated file %s missing: %v", relative, err)
		}
		if want != "" && string(data) != want {
			t.Fatalf("migrated file %s = %q, want %q", relative, string(data), want)
		}
	}
	// The legacy directory is preserved byte-for-byte as the rollback source.
	old, err := os.ReadFile(filepath.Join(legacy, "settings.json"))
	if err != nil || string(old) != `{"language":"en"}` {
		t.Fatalf("legacy data changed or removed: %q %v", old, err)
	}
	if root.Report != filepath.Join(current, "legacy-data-migration.json") {
		t.Fatalf("report path = %q", root.Report)
	}
}

func TestLegacyDataMigrationCoexistenceAndIdempotency(t *testing.T) {
	base := t.TempDir()
	legacy := filepath.Join(base, "old")
	current := filepath.Join(base, "new")
	writeMigrationFixture(t, filepath.Join(legacy, "settings.json"), []byte("legacy"))
	writeMigrationFixture(t, filepath.Join(current, "settings.json"), []byte("current"))
	roots := []legacyDataMigrationRoot{{Name: "user", Legacy: legacy, Current: current, ReportFile: true}}
	first := migrateLegacyDataRoots(roots)
	if first.Roots[0].Status != "current-exists" || first.Roots[0].Copied != 0 {
		t.Fatalf("coexistence was not skipped: %+v", first)
	}
	data, _ := os.ReadFile(filepath.Join(current, "settings.json"))
	if string(data) != "current" {
		t.Fatalf("existing LinkPilot data was overwritten: %q", data)
	}
	// A migrated destination is also a no-op on subsequent startups.
	if err := os.RemoveAll(current); err != nil {
		t.Fatal(err)
	}
	if second := migrateLegacyDataRoots(roots); second.Roots[0].Status != "migrated" || second.Roots[0].Copied != 1 {
		t.Fatalf("initial migration failed: %+v", second)
	}
	writeMigrationFixture(t, filepath.Join(current, "user-created.json"), []byte("keep"))
	third := migrateLegacyDataRoots(roots)
	if third.Roots[0].Status != "current-exists" || third.Roots[0].Copied != 0 {
		t.Fatalf("second startup was not idempotent: %+v", third)
	}
	created, err := os.ReadFile(filepath.Join(current, "user-created.json"))
	if err != nil || string(created) != "keep" {
		t.Fatalf("new data changed on idempotent migration: %q %v", created, err)
	}
}

func TestLegacyDataMigrationExcludesInstallerJournal(t *testing.T) {
	base := t.TempDir()
	legacy := filepath.Join(base, "old")
	current := filepath.Join(base, "new")
	writeMigrationFixture(t, filepath.Join(legacy, "settings.json"), []byte("ok"))
	writeMigrationFixture(t, filepath.Join(legacy, "SetupTransaction", "journal.json"), []byte("installer"))
	report := migrateLegacyDataRoots([]legacyDataMigrationRoot{{
		Name: "local", Legacy: legacy, Current: current, ExcludeTop: []string{"SetupTransaction"},
	}})
	if report.Roots[0].Status != "migrated" || report.Roots[0].Skipped != 1 {
		t.Fatalf("exclusion report: %+v", report)
	}
	if _, err := os.Stat(filepath.Join(current, "SetupTransaction")); !os.IsNotExist(err) {
		t.Fatal("installer journal was copied")
	}
}

func TestLegacyDataMigrationFailureIsNonFatalAndDiagnosable(t *testing.T) {
	base := t.TempDir()
	legacy := filepath.Join(base, "old")
	current := filepath.Join(base, "new")
	writeMigrationFixture(t, filepath.Join(legacy, "good.json"), []byte("good"))
	writeMigrationFixture(t, filepath.Join(legacy, "bad.json"), []byte("bad"))
	report := migrateLegacyDataRootsWith([]legacyDataMigrationRoot{{
		Name: "user", Legacy: legacy, Current: current, ReportFile: true,
	}}, func(source, destination string) error {
		if filepath.Base(source) == "bad.json" {
			return errors.New("simulated read-only corruption")
		}
		return copyMigratedFile(source, destination)
	})
	root := report.Roots[0]
	if root.Status != "migrated-with-errors" || !report.HasErrors() || root.Copied != 1 || root.Skipped != 1 {
		t.Fatalf("partial failure report: %+v", report)
	}
	if len(root.Errors) == 0 || !strings.Contains(root.Errors[0], "bad.json") || !strings.Contains(root.Errors[0], "simulated") {
		t.Fatalf("failure not recorded diagnosably: %+v", root.Errors)
	}
	reportData, err := os.ReadFile(filepath.Join(current, "legacy-data-migration.json"))
	if err != nil || !strings.Contains(string(reportData), "simulated read-only corruption") {
		t.Fatalf("migration report does not contain error: %v %s", err, reportData)
	}
	good, _ := os.ReadFile(filepath.Join(current, "good.json"))
	if string(good) != "good" {
		t.Fatalf("healthy file not migrated: %q", good)
	}
	if old, err := os.ReadFile(filepath.Join(legacy, "bad.json")); err != nil || string(old) != "bad" {
		t.Fatalf("legacy data changed on failure: %q %v", old, err)
	}

	totalBase := t.TempDir()
	totalLegacy := filepath.Join(totalBase, "old")
	totalCurrent := filepath.Join(totalBase, "new")
	writeMigrationFixture(t, filepath.Join(totalLegacy, "only.json"), []byte("x"))
	total := migrateLegacyDataRootsWith([]legacyDataMigrationRoot{{
		Name: "user", Legacy: totalLegacy, Current: totalCurrent,
	}}, func(string, string) error { return errors.New("disk full") })
	if total.Roots[0].Status != "failed" || !total.HasErrors() {
		t.Fatalf("total failure report: %+v", total)
	}
	if _, err := os.Lstat(totalCurrent); !os.IsNotExist(err) {
		t.Fatalf("failed migration left destination behind: %v", err)
	}
	if data, err := os.ReadFile(filepath.Join(totalLegacy, "only.json")); err != nil || string(data) != "x" {
		t.Fatalf("legacy data damaged on total failure: %q %v", data, err)
	}
}

func TestLegacyDataMigrationSkipsWhenCustomDataDirIsConfigured(t *testing.T) {
	t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
	logged := 0
	report := PrepareLegacyUserData(func(string, ...any) { logged++ })
	if len(report.Roots) != 0 || logged != 0 {
		t.Fatalf("migration ran with explicit data dir: %+v", report)
	}
}
