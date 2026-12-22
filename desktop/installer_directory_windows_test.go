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
			cleanup := strings.Index(init, `StrCpy $LinkPilotPreviousCleanupDir "$LinkPilotPreviousInstallDir"`)
			if cleanup <= view || resolve <= cleanup {
				t.Fatal("cleanup directory must come from the canonical LinkPilot directory before resolving $INSTDIR")
			}
			for _, forbidden := range []string{
				"LinkPilotLegacyPreviousInstallDir",
				"LINKPILOT_LEGACY_",
				"HypoMux",
				"hypomux",
				".hypomux",
				"7637d353-b9c0-4145-bc81-7a474e534d07",
			} {
				if strings.Contains(s, forbidden) {
					t.Fatalf("installer must keep only the LinkPilot namespace; found %q", forbidden)
				}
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
			name, previous, override, expected, expectedCleanup string
		}{
			{"fresh", "", "", defaultDir, ""},
			{"upgrade", `D:\我的应用\LinkPilot`, "", `D:\我的应用\LinkPilot`, `D:\我的应用\LinkPilot`},
			{"trailing-separator", `D:\Apps\LinkPilot\`, "", `D:\Apps\LinkPilot`, `D:\Apps\LinkPilot\`},
			{"explicit-custom", `D:\Old\LinkPilot`, `C:\New Apps\LinkPilot`, `C:\New Apps\LinkPilot`, `D:\Old\LinkPilot`},
			{"explicit-default", `D:\Old\LinkPilot`, `C:\Program Files\LinkPilot`, `C:\Program Files\LinkPilot`, `D:\Old\LinkPilot`},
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
Var LinkPilotPreviousCleanupDir
!include "%s"
Function .onInit
    StrCpy $LinkPilotPreviousInstallDir "%s"
    StrCpy $LinkPilotPreviousCleanupDir "$LinkPilotPreviousInstallDir"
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
`, scope, exe, include, tc.previous, tc.expected, tc.expectedCleanup)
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
