package main

import (
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
	"syscall"
	"testing"
)

func TestInstallerDirectoryInitializationWiring(t *testing.T) {
	for _, scriptPath := range []string{"build/windows/nsis/project.nsi", "build/cpui/installer.nsi"} {
		t.Run(scriptPath, func(t *testing.T) {
			data, err := os.ReadFile(scriptPath)
			if err != nil {
				t.Fatal(err)
			}
			s := strings.ReplaceAll(string(data), "\r\n", "\n")
			if strings.Contains(s, "InstallDirRegKey ") || strings.Contains(s, "MUI_PAGE_CUSTOMFUNCTION_PRE") {
				t.Fatal("directory must be resolved once in .onInit, without the implicit 32-bit registry lookup")
			}
			start := strings.Index(s, "Function .onInit\n")
			if start < 0 {
				t.Fatal("missing .onInit")
			}
			end := strings.Index(s[start:], "FunctionEnd")
			if end < 0 {
				t.Fatal("unterminated .onInit")
			}
			init := s[start : start+end+len("FunctionEnd")]
			view := strings.Index(init, "SetRegView 64")
			resolve := strings.Index(init, "Call LinkPilotInitializeInstallDir")
			if view < 0 || resolve <= view {
				t.Fatal("canonical directory lookup must use the 64-bit view before resolving the destination")
			}
			for _, hive := range []string{"HKCU", "HKLM"} {
				read := strings.Index(init, `ReadRegStr $LinkPilotPreviousInstallDir `+hive+` "${UNINST_KEY}" "InstallLocation"`)
				if read <= view || resolve <= read {
					t.Fatalf("%s directory lookup must use the 64-bit view before resolving the destination", hive)
				}
			}
			nestedCanonical := strings.Index(init, `ReadRegStr $LinkPilotPreviousInstallDir SHELL_CONTEXT "${LINKPILOT_NESTED_UNINST_KEY}" "InstallLocation"`)
			if nestedCanonical <= view || resolve <= nestedCanonical {
				t.Fatal("canonical nested uninstall key must feed LinkPilotPreviousInstallDir before resolving the destination")
			}
			legacyKeys := []string{"${LINKPILOT_LEGACY_UNINST_KEY}", "${LINKPILOT_LEGACY_NESTED_UNINST_KEY}", "${LINKPILOT_LEGACY_INNO_KEY}"}
			lastLegacyRead := -1
			for _, key := range legacyKeys {
				forbidden := `ReadRegStr $LinkPilotPreviousInstallDir SHELL_CONTEXT "` + key + `"`
				if strings.Contains(init, forbidden) {
					t.Fatalf("legacy key %s must not feed the default-directory variable", key)
				}
				read := `ReadRegStr $LinkPilotLegacyPreviousInstallDir SHELL_CONTEXT "` + key + `" "InstallLocation"`
				at := strings.Index(init, read)
				if at < 0 || resolve <= at {
					t.Fatalf("legacy key %s must still be read into LinkPilotLegacyPreviousInstallDir for cleanup", key)
				}
				if at > lastLegacyRead {
					lastLegacyRead = at
				}
			}
			cleanupBase := strings.Index(init, `StrCpy $LinkPilotPreviousCleanupDir "$LinkPilotPreviousInstallDir"`)
			cleanupLegacy := strings.Index(init, `StrCpy $LinkPilotPreviousCleanupDir "$LinkPilotLegacyPreviousInstallDir"`)
			if cleanupBase <= lastLegacyRead || cleanupLegacy <= cleanupBase || resolve <= cleanupLegacy {
				t.Fatal("cleanup directory must prefer canonical LinkPilot, fall back to legacy, and resolve before prefilling $INSTDIR")
			}
		})
	}
}

// Compile the production directory resolver into a harmless NSIS executable.
// No application files, services or production registry keys are touched.
func TestInstallerDirectoryResolutionNSIS(t *testing.T) {
	if runtime.GOOS != "windows" {
		t.Skip("requires Windows to execute NSIS")
	}
	compiler := os.Getenv("MAKENSIS")
	if compiler == "" {
		var err error
		compiler, err = exec.LookPath("makensis")
		if err != nil {
			t.Skip("set MAKENSIS to run NSIS integration tests")
		}
	}
	include, err := filepath.Abs("build/windows/nsis/install-directory.nsh")
	if err != nil {
		t.Fatal(err)
	}
	for _, scope := range []string{"machine", "user"} {
		defaultDir := `$PROGRAMFILES64\LinkPilot`
		if scope == "user" {
			defaultDir = `$LOCALAPPDATA\Programs\LinkPilot`
		}
		for _, tc := range []struct {
			name, previous, legacy, override, expected, expectedCleanup string
		}{
			{"fresh", "", "", "", defaultDir, ""},
			{"upgrade", `D:\我的应用\LinkPilot`, "", "", `D:\我的应用\LinkPilot`, `D:\我的应用\LinkPilot`},
			{"trailing-separator", `D:\Apps\LinkPilot\`, "", "", `D:\Apps\LinkPilot`, `D:\Apps\LinkPilot\`},
			{"canonical-plus-legacy", `D:\Apps\LinkPilot`, `D:\Apps\HypoMux`, "", `D:\Apps\LinkPilot`, `D:\Apps\LinkPilot`},
			{"legacy-hypomux-ignored", "", `D:\Apps\HypoMux`, "", defaultDir, `D:\Apps\HypoMux`},
			{"legacy-nested-ignored", "", `D:\Apps\HypoMux\HypoMux`, "", defaultDir, `D:\Apps\HypoMux\HypoMux`},
			{"legacy-inno-ignored", "", `D:\Apps\LegacyInno`, "", defaultDir, `D:\Apps\LegacyInno`},
			{"explicit-custom", `D:\Old\LinkPilot`, "", `C:\New Apps\LinkPilot`, `C:\New Apps\LinkPilot`, `D:\Old\LinkPilot`},
			{"legacy-explicit-custom", "", `D:\Apps\HypoMux`, `C:\New Apps\LinkPilot`, `C:\New Apps\LinkPilot`, `D:\Apps\HypoMux`},
			{"explicit-default", `D:\Old\LinkPilot`, "", `C:\Program Files\LinkPilot`, `C:\Program Files\LinkPilot`, `D:\Old\LinkPilot`},
		} {
			t.Run(scope+"/"+tc.name, func(t *testing.T) {
				dir := t.TempDir()
				probe := filepath.Join(dir, "probe.nsi")
				exe := filepath.Join(dir, "probe.exe")
				source := fmt.Sprintf(`Unicode true
!include "LogicLib.nsh"
!define WAILS_INSTALL_SCOPE "%s"
!define INFO_PRODUCTNAME "LinkPilot"
Name "LinkPilot directory regression"
OutFile "%s"
RequestExecutionLevel user
SilentInstall silent
InstallDir ""
Var LinkPilotPreviousInstallDir
Var LinkPilotLegacyPreviousInstallDir
Var LinkPilotPreviousCleanupDir
!include "%s"
Function .onInit
    StrCpy $LinkPilotPreviousInstallDir "%s"
    StrCpy $LinkPilotLegacyPreviousInstallDir "%s"
    StrCpy $LinkPilotPreviousCleanupDir "$LinkPilotPreviousInstallDir"
    ${If} $LinkPilotPreviousCleanupDir == ""
        StrCpy $LinkPilotPreviousCleanupDir "$LinkPilotLegacyPreviousInstallDir"
    ${EndIf}
    Call LinkPilotInitializeInstallDir
FunctionEnd
Section
    StrCmp $INSTDIR "%s" checkCleanup
    SetErrorLevel 1
    Quit
    checkCleanup:
    StrCmp $LinkPilotPreviousCleanupDir "%s" passed
    SetErrorLevel 2
    Quit
    passed:
    SetErrorLevel 0
SectionEnd
`, scope, exe, include, tc.previous, tc.legacy, tc.expected, tc.expectedCleanup)
				if err := os.WriteFile(probe, []byte(source), 0600); err != nil {
					t.Fatal(err)
				}
				if out, err := exec.Command(compiler, "/V2", probe).CombinedOutput(); err != nil {
					t.Fatalf("compile: %v\n%s", err, out)
				}
				// NSIS requires /D= to be last and unquoted, including spaces.
				cmd := exec.Command(exe, "/S")
				if tc.override != "" {
					cmd.SysProcAttr = &syscall.SysProcAttr{CmdLine: `"` + exe + `" /S /D=` + tc.override}
				}
				if out, err := cmd.CombinedOutput(); err != nil {
					t.Fatalf("directory resolution: %v\n%s", err, out)
				}
			})
		}
	}
}
