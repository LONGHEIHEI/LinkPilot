package services

import (
	"encoding/json"
	"fmt"
	"io"
	"io/fs"
	"os"
	"path/filepath"
	"strings"
	"time"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/envcompat"
)

// legacyDataMigrationRoot describes one pre-rename data location and its
// LinkPilot destination. Migration only runs when the destination does not
// exist yet; existing LinkPilot data is never merged into or overwritten.
type legacyDataMigrationRoot struct {
	Name       string
	Legacy     string
	Current    string
	ExcludeTop []string
	ReportFile bool
}

// LegacyDataMigrationRootReport records what happened for one data root.
type LegacyDataMigrationRootReport struct {
	Name      string   `json:"name"`
	Legacy    string   `json:"legacy"`
	Current   string   `json:"current"`
	Status    string   `json:"status"`
	Copied    int      `json:"copied"`
	Skipped   int      `json:"skipped"`
	Errors    []string `json:"errors,omitempty"`
	Report    string   `json:"report,omitempty"`
	LegacyRaw bool     `json:"legacy_retained"`
}

// LegacyDataMigrationReport summarizes a startup migration pass.
type LegacyDataMigrationReport struct {
	Timestamp string                          `json:"timestamp"`
	Roots     []LegacyDataMigrationRootReport `json:"roots"`
	Errors    []string                        `json:"errors,omitempty"`
}

// HasErrors reports whether any root recorded a migration issue.
func (r LegacyDataMigrationReport) HasErrors() bool {
	if len(r.Errors) > 0 {
		return true
	}
	for _, root := range r.Roots {
		if len(root.Errors) > 0 {
			return true
		}
	}
	return false
}

type legacyDataCopier func(source, destination string) error

func copyMigratedFile(source, destination string) error {
	input, err := os.Open(source)
	if err != nil {
		return err
	}
	defer input.Close()
	info, err := input.Stat()
	if err != nil {
		return err
	}
	if !info.Mode().IsRegular() {
		return fmt.Errorf("not a regular file")
	}
	if err := os.MkdirAll(filepath.Dir(destination), 0o700); err != nil {
		return err
	}
	output, err := os.OpenFile(destination, os.O_WRONLY|os.O_CREATE|os.O_EXCL, 0o600)
	if err != nil {
		return err
	}
	if _, err := io.Copy(output, input); err != nil {
		_ = output.Close()
		_ = os.Remove(destination)
		return err
	}
	if err := output.Close(); err != nil {
		_ = os.Remove(destination)
		return err
	}
	return nil
}

func legacyDataRoots() []legacyDataMigrationRoot {
	var roots []legacyDataMigrationRoot
	if home, err := os.UserHomeDir(); err == nil && strings.TrimSpace(home) != "" {
		roots = append(roots, legacyDataMigrationRoot{
			Name:       "user-data",
			Legacy:     filepath.Join(home, ".hypomux"),
			Current:    filepath.Join(home, ".linkpilot"),
			ReportFile: true,
		})
	}
	if appData := strings.TrimSpace(os.Getenv("APPDATA")); appData != "" {
		roots = append(roots,
			legacyDataMigrationRoot{
				Name:    "roaming-data",
				Legacy:  filepath.Join(appData, "HypoMux"),
				Current: filepath.Join(appData, "LinkPilot"),
			},
			legacyDataMigrationRoot{
				Name:    "webview-data",
				Legacy:  filepath.Join(appData, "hypomux.exe"),
				Current: filepath.Join(appData, "linkpilot.exe"),
			},
		)
	}
	if localAppData := strings.TrimSpace(os.Getenv("LOCALAPPDATA")); localAppData != "" {
		roots = append(roots, legacyDataMigrationRoot{
			Name:       "local-data",
			Legacy:     filepath.Join(localAppData, "HypoMux"),
			Current:    filepath.Join(localAppData, "LinkPilot"),
			ExcludeTop: []string{"SetupTransaction"},
		})
	}
	return roots
}

func legacyDataExcluded(relative string, excluded []string) bool {
	first := relative
	if index := strings.IndexAny(relative, `\/`); index >= 0 {
		first = relative[:index]
	}
	for _, name := range excluded {
		if strings.EqualFold(first, name) {
			return true
		}
	}
	return false
}

func migrateLegacyDataRoots(roots []legacyDataMigrationRoot) LegacyDataMigrationReport {
	return migrateLegacyDataRootsWith(roots, copyMigratedFile)
}

func migrateLegacyDataRootsWith(roots []legacyDataMigrationRoot, copyFile legacyDataCopier) LegacyDataMigrationReport {
	report := LegacyDataMigrationReport{Timestamp: time.Now().UTC().Format(time.RFC3339)}
	if copyFile == nil {
		copyFile = copyMigratedFile
	}
	for _, root := range roots {
		rootReport := LegacyDataMigrationRootReport{
			Name:    root.Name,
			Legacy:  root.Legacy,
			Current: root.Current,
		}
		if _, err := os.Lstat(root.Current); err == nil {
			rootReport.Status = "current-exists"
			rootReport.LegacyRaw = true
			report.Roots = append(report.Roots, rootReport)
			continue
		} else if !os.IsNotExist(err) {
			rootReport.Status = "failed"
			rootReport.Errors = append(rootReport.Errors, fmt.Sprintf("inspect destination: %v", err))
			rootReport.LegacyRaw = true
			report.Roots = append(report.Roots, rootReport)
			continue
		}
		legacyInfo, err := os.Stat(root.Legacy)
		if os.IsNotExist(err) {
			rootReport.Status = "legacy-absent"
			rootReport.LegacyRaw = true
			report.Roots = append(report.Roots, rootReport)
			continue
		}
		if err != nil {
			rootReport.Status = "failed"
			rootReport.Errors = append(rootReport.Errors, fmt.Sprintf("inspect legacy data: %v", err))
			rootReport.LegacyRaw = true
			report.Roots = append(report.Roots, rootReport)
			continue
		}
		if !legacyInfo.IsDir() {
			rootReport.Status = "failed"
			rootReport.Errors = append(rootReport.Errors, "legacy data path is not a directory")
			rootReport.LegacyRaw = true
			report.Roots = append(report.Roots, rootReport)
			continue
		}
		parent := filepath.Dir(root.Current)
		if err := os.MkdirAll(parent, 0o700); err != nil {
			rootReport.Status = "failed"
			rootReport.Errors = append(rootReport.Errors, fmt.Sprintf("prepare destination parent: %v", err))
			rootReport.LegacyRaw = true
			report.Roots = append(report.Roots, rootReport)
			continue
		}
		staging, err := os.MkdirTemp(parent, filepath.Base(root.Current)+".migration-")
		if err != nil {
			rootReport.Status = "failed"
			rootReport.Errors = append(rootReport.Errors, fmt.Sprintf("create migration staging: %v", err))
			rootReport.LegacyRaw = true
			report.Roots = append(report.Roots, rootReport)
			continue
		}
		walkErr := filepath.WalkDir(root.Legacy, func(path string, dirEntry fs.DirEntry, walkErr error) error {
			if walkErr != nil {
				rootReport.Errors = append(rootReport.Errors, fmt.Sprintf("read legacy entry %s: %v", filepath.Base(path), walkErr))
				if path == root.Legacy {
					return walkErr
				}
				if dirEntry != nil && dirEntry.IsDir() {
					return filepath.SkipDir
				}
				return nil
			}
			if path == root.Legacy {
				return nil
			}
			relative, relErr := filepath.Rel(root.Legacy, path)
			if relErr != nil || relative == ".." || strings.HasPrefix(relative, ".."+string(filepath.Separator)) {
				rootReport.Errors = append(rootReport.Errors, fmt.Sprintf("skip unsafe legacy path %q", relative))
				if dirEntry.IsDir() {
					return filepath.SkipDir
				}
				return nil
			}
			if legacyDataExcluded(relative, root.ExcludeTop) {
				rootReport.Skipped++
				if dirEntry.IsDir() {
					return filepath.SkipDir
				}
				return nil
			}
			if dirEntry.Type()&os.ModeSymlink != 0 {
				rootReport.Skipped++
				rootReport.Errors = append(rootReport.Errors, fmt.Sprintf("skip symbolic link %q", filepath.ToSlash(relative)))
				if dirEntry.IsDir() {
					return filepath.SkipDir
				}
				return nil
			}
			if dirEntry.Type()&os.ModeType != 0 && !dirEntry.IsDir() && !dirEntry.Type().IsRegular() {
				rootReport.Skipped++
				rootReport.Errors = append(rootReport.Errors, fmt.Sprintf("skip special file %q", filepath.ToSlash(relative)))
				return nil
			}
			destination := filepath.Join(staging, relative)
			if dirEntry.IsDir() {
				if err := os.MkdirAll(destination, 0o700); err != nil {
					rootReport.Errors = append(rootReport.Errors, fmt.Sprintf("create directory %q: %v", filepath.ToSlash(relative), err))
				}
				return nil
			}
			if err := copyFile(path, destination); err != nil {
				rootReport.Skipped++
				rootReport.Errors = append(rootReport.Errors, fmt.Sprintf("copy %q: %v", filepath.ToSlash(relative), err))
				return nil
			}
			rootReport.Copied++
			return nil
		})
		if walkErr != nil {
			rootReport.Errors = append(rootReport.Errors, fmt.Sprintf("walk legacy data: %v", walkErr))
		}
		if rootReport.Copied == 0 && len(rootReport.Errors) > 0 {
			_ = os.RemoveAll(staging)
			rootReport.Status = "failed"
			rootReport.LegacyRaw = true
			report.Roots = append(report.Roots, rootReport)
			continue
		}
		rootReport.Status = "migrated"
		if len(rootReport.Errors) > 0 {
			rootReport.Status = "migrated-with-errors"
		}
		if root.ReportFile {
			reportPath := filepath.Join(staging, "legacy-data-migration.json")
			payload, _ := json.MarshalIndent(rootReport, "", "  ")
			if err := os.WriteFile(reportPath, payload, 0o600); err == nil {
				rootReport.Report = filepath.Join(root.Current, "legacy-data-migration.json")
			}
		}
		if err := os.Rename(staging, root.Current); err != nil {
			if _, statErr := os.Lstat(root.Current); statErr == nil {
				_ = os.RemoveAll(staging)
				rootReport.Status = "current-exists"
				rootReport.Copied = 0
				rootReport.LegacyRaw = true
				report.Roots = append(report.Roots, rootReport)
				continue
			}
			_ = os.RemoveAll(staging)
			rootReport.Errors = append(rootReport.Errors, fmt.Sprintf("publish migrated data: %v", err))
			rootReport.Status = "failed"
			rootReport.Report = ""
			rootReport.Copied = 0
			rootReport.LegacyRaw = true
			report.Roots = append(report.Roots, rootReport)
			continue
		}
		rootReport.LegacyRaw = true
		report.Roots = append(report.Roots, rootReport)
	}
	return report
}

// PrepareLegacyUserData copies pre-rename HypoMux user data into missing
// LinkPilot locations once at startup. Failures are reported through logf and
// recorded in the returned report; they never block startup and never delete or
// modify the legacy data, which remains available as a backup/rollback source.
func PrepareLegacyUserData(logf func(string, ...any)) LegacyDataMigrationReport {
	if value, ok := envcompat.Lookup("DATA_DIR"); ok && strings.TrimSpace(value) != "" {
		return LegacyDataMigrationReport{Timestamp: time.Now().UTC().Format(time.RFC3339)}
	}
	report := migrateLegacyDataRoots(legacyDataRoots())
	if logf != nil {
		for _, root := range report.Roots {
			switch root.Status {
			case "migrated", "migrated-with-errors":
				logf("legacy data migration %s: %s (%d copied, %d skipped, %d errors); legacy data retained at %s",
					root.Name, root.Status, root.Copied, root.Skipped, len(root.Errors), root.Legacy)
			case "failed":
				logf("legacy data migration %s failed: %s", root.Name, strings.Join(root.Errors, "; "))
			}
			for _, message := range root.Errors {
				logf("legacy data migration %s warning: %s", root.Name, message)
			}
		}
	}
	return report
}
