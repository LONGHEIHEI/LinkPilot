package main

import (
	"context"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
	"syscall"
	"testing"
	"time"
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
			mode := strings.Index(init, "Call LinkPilotApplyInstallMode")
			lang := strings.Index(init, "!insertmacro MUI_LANGDLL_DISPLAY")
			if mode <= cleanup || resolve <= mode {
				t.Fatal("upgrade silent-mode decision must follow the canonical directory lookup and precede $INSTDIR resolution")
			}
			if lang < 0 || mode >= lang {
				t.Fatal("registered upgrades must switch to silent mode before the language dialog")
			}
			if !strings.Contains(init, "StrCpy $LinkPilotExplicitInstallDir \"0\"") ||
				!strings.Contains(init, "${If} $INSTDIR != \"\"") ||
				!strings.Contains(init, "StrCpy $LinkPilotExplicitInstallDir \"1\"") {
				t.Fatal(".onInit must detect an explicit /D= destination before resolving the default")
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

// Run the production .onInit mode helper without touching production
// registry keys or installing files. Registered upgrades without /D= switch to
// silent mode; fresh installs and explicit /D= selections stay interactive.
func TestInstallerUpgradeSilentModeNSIS(t *testing.T) {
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
	for _, tc := range []struct {
		name, previous, override, expected string
		silentFlag                         bool
	}{
		{name: "registered-upgrade", previous: `D:\我的应用\LinkPilot`, expected: "silent"},
		{name: "fresh-install", previous: "", expected: "visible"},
		{name: "explicit-custom", previous: `D:\我的应用\LinkPilot`, override: `C:\New Apps\LinkPilot`, expected: "visible"},
		{name: "updater-silent-fresh", previous: "", silentFlag: true, expected: "silent"},
		{name: "updater-silent-explicit", previous: `D:\我的应用\LinkPilot`, override: `C:\New Apps\LinkPilot`, silentFlag: true, expected: "silent"},
	} {
		t.Run(tc.name, func(t *testing.T) {
			dir := t.TempDir()
			probe := filepath.Join(dir, "probe.nsi")
			exe := filepath.Join(dir, "probe.exe")
			source := fmt.Sprintf(`Unicode true
!include "LogicLib.nsh"
!define WAILS_INSTALL_SCOPE "machine"
!define INFO_PRODUCTNAME "LinkPilot"
Name "LinkPilot upgrade mode regression"
OutFile "%s"
RequestExecutionLevel user
SilentInstall normal
InstallDir ""
Var LinkPilotPreviousInstallDir
Var LinkPilotPreviousCleanupDir
Var LinkPilotExplicitInstallDir
!include "%s"
Function .onInit
    StrCpy $LinkPilotPreviousInstallDir "%s"
    StrCpy $LinkPilotPreviousCleanupDir "$LinkPilotPreviousInstallDir"
    StrCpy $LinkPilotExplicitInstallDir "0"
    ${If} $INSTDIR != ""
        StrCpy $LinkPilotExplicitInstallDir "1"
    ${EndIf}
    Call LinkPilotApplyInstallMode
    ClearErrors
    FileOpen $9 "$EXEDIR\mode.txt" w
    IfErrors modeWriteFailed
    IfSilent writeSilent 0
    FileWrite $9 "visible"
    Goto closeMode
writeSilent:
    FileWrite $9 "silent"
closeMode:
    FileClose $9
modeWriteFailed:
    SetErrorLevel 0
    Abort
FunctionEnd
Section
SectionEnd
`, exe, include, tc.previous)
			if err := os.WriteFile(probe, []byte(source), 0600); err != nil {
				t.Fatal(err)
			}
			if out, err := exec.Command(compiler, "/V2", probe).CombinedOutput(); err != nil {
				t.Fatalf("compile: %v\n%s", err, out)
			}
			marker := filepath.Join(dir, "mode.txt")
			ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
			defer cancel()
			cmd := exec.CommandContext(ctx, exe)
			args := make([]string, 0, 2)
			if tc.silentFlag {
				args = append(args, "/S")
			}
			if tc.override != "" {
				args = append(args, "/D="+tc.override)
			}
			if len(args) > 0 {
				cmd.SysProcAttr = &syscall.SysProcAttr{CmdLine: `"` + exe + `" ` + strings.Join(args, " ")}
			}
			out, runErr := cmd.CombinedOutput()
			if ctx.Err() != nil {
				t.Fatalf("installer did not finish: %v\n%s", ctx.Err(), out)
			}
			if runErr != nil {
				if _, err := os.Stat(marker); err != nil {
					t.Fatalf("run: %v\n%s", runErr, out)
				}
			}
			mode, err := os.ReadFile(marker)
			if err != nil {
				t.Fatal(err)
			}
			if string(mode) != tc.expected {
				t.Fatalf("mode = %q, want %q", mode, tc.expected)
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
Var LinkPilotExplicitInstallDir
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
