package cpuipackaging

import (
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"testing"
)

func repoRoot(t *testing.T) string {
	t.Helper()
	root, err := filepath.Abs(filepath.Join("..", "..", ".."))
	if err != nil {
		t.Fatal(err)
	}
	return root
}

func readRepoFile(t *testing.T, rel string) string {
	t.Helper()
	path := filepath.Join(repoRoot(t), filepath.FromSlash(rel))
	b, err := os.ReadFile(path)
	if err != nil {
		t.Fatalf("read %s: %v", rel, err)
	}
	text := strings.TrimPrefix(string(b), "\ufeff")
	return strings.ReplaceAll(text, "\r\n", "\n")
}

func requireContainsAll(t *testing.T, name, text string, needles ...string) {
	t.Helper()
	for _, needle := range needles {
		if !strings.Contains(text, needle) {
			t.Fatalf("%s is missing required text %q (len=%d head=%q)", name, needle, len(text), text[:min(len(text), 120)])
		}
	}
}

func requireContainsNone(t *testing.T, name, text string, needles ...string) {
	t.Helper()
	for _, needle := range needles {
		if strings.Contains(text, needle) {
			t.Fatalf("%s contains forbidden text %q", name, needle)
		}
	}
}

func TestCPUINSISInstallerSafetyAndLayout(t *testing.T) {
	script := readRepoFile(t, "desktop/build/cpui/installer.nsi")
	requireContainsAll(t, "installer.nsi", script,
		"Unicode true",
		`!define PRODUCT_EXECUTABLE "hypomux-ui.exe"`,
		`!define HYPOMUX_CPUI_SETUP_EXE "hypomux-cpui-setup.exe"`,
		`!include "${__FILEDIR__}\..\windows\nsis\version.nsh"`,
		`!include "${__FILEDIR__}\..\windows\nsis\install-directory.nsh"`,
		`!include "${__FILEDIR__}\..\windows\nsis\wails_tools.nsh"`,
		`compute-payload-hashes.ps1" -StageDir "${HYPOMUX_CPUI_STAGE_DIR}"`,
		`--layout cpui`,
		`--payload-sha256 "${HYPOMUX_PAYLOAD_SHA256}"`,
		`stop-core-for-upgrade.ps1`,
		`compare-install-directories.ps1`,
		`legacy-v22-recover.ps1`,
		`File /oname=hypomux-ui.exe "${HYPOMUX_CPUI_STAGE_DIR}\hypomux-ui.exe"`,
		`File /oname=hypomux-backend.exe "${HYPOMUX_CPUI_STAGE_DIR}\hypomux-backend.exe"`,
		`File /oname=hypomux-engine.exe "${HYPOMUX_CPUI_STAGE_DIR}\bin\hypomux-engine.exe"`,
		`File /oname=sing-box.exe "${HYPOMUX_CPUI_STAGE_DIR}\bin\sing-box.exe"`,
		`File /oname=wintun.dll "${HYPOMUX_CPUI_STAGE_DIR}\bin\wintun.dll"`,
		`File /oname=${HYPOMUX_CPUI_SETUP_EXE} "${HYPOMUX_CPUI_STAGE_DIR}\${HYPOMUX_CPUI_SETUP_EXE}"`,
		`#!finalize 'signtool`,
		`#!uninstfinalize 'signtool`,
		`HypoMuxWriteRegistration`,
		`StopCoreServiceForUpgrade`,
		`RollbackSetupTransaction`,
		`RecoverInterruptedSetup`,
		`StrCpy $HypoMuxSetupOperation "install-service"`,
		`install-service --desktop "$INSTDIR\hypomux-ui.exe"`,
		`"$INSTDIR\hypomux-backend.exe" --core-service-self-test`,
		`StrCpy $HypoMuxSetupOperation "health-check"`,
		`CoreServiceInstalling`,
		`CoreServiceInstallFailed`,
	)
	// No WebView2 and no old --setup-transaction invocation (the CPUI helper is
	// dedicated). Core Service registration is required for machine installs.
	requireContainsNone(t, "installer.nsi", script,
		"MicrosoftEdgeWebview2Setup",
		"wails.webview2runtime",
		"EnsureWebViewRuntime",
		"--webview-check",
		"--setup-transaction",
		"wails.files",
		"RMDir /r",
		"rmdir /s",
		"Remove-Item",
		"explorer.exe",
		"TermService",
		"3389",
		"Restart-Computer",
		"logoff",
		"shutdown.exe",
		"winhttp",
		"netsh interface",
		"route delete",
	)

	// The elevated helper must always receive the CPUI layout.
	if got := strings.Count(script, "--layout cpui"); got < 4 {
		t.Fatalf("installer.nsi passes --layout cpui only %d times", got)
	}

	// Every taskkill invocation must target an exact HypoMux-owned image or the
	// exact HypoMuxCore service; never arbitrary processes.
	allowedTaskkill := []*regexp.Regexp{
		regexp.MustCompile(`taskkill\.exe"\s+/F\s+/IM\s+"(hypomux-ui|hypomux-backend|hypomux)\.exe"`),
		regexp.MustCompile(`taskkill\.exe"\s+/IM\s+"(hypomux-ui|hypomux-backend|hypomux)\.exe"\s+/T\s+/F`),
		regexp.MustCompile(`taskkill\.exe"\s+/F\s+/FI\s+"SERVICES eq \$\{HYPOMUX_CORE_SERVICE\}"`),
	}
	for _, line := range strings.Split(script, "\n") {
		if !strings.Contains(line, "taskkill.exe") {
			continue
		}
		allowed := false
		for _, re := range allowedTaskkill {
			if re.MatchString(line) {
				allowed = true
				break
			}
		}
		if !allowed {
			t.Fatalf("installer.nsi has an unapproved taskkill invocation: %s", strings.TrimSpace(line))
		}
	}

	// netsh is only allowed for removing the app-owned NAT detection rule.
	for _, line := range strings.Split(script, "\n") {
		if !strings.Contains(line, "netsh.exe") {
			continue
		}
		if !strings.Contains(line, `advfirewall firewall delete rule name="HypoMux NAT Type Detection"`) ||
			!strings.Contains(line, `program="$INSTDIR\`) {
			t.Fatalf("installer.nsi has an unapproved netsh invocation: %s", strings.TrimSpace(line))
		}
	}

	// schtasks is only allowed for deleting the legacy app-owned autostart task.
	for _, line := range strings.Split(script, "\n") {
		if !strings.Contains(line, "schtasks.exe") {
			continue
		}
		if !strings.Contains(line, `/Delete /TN "\HypoMuxAutoStart" /F`) {
			t.Fatalf("installer.nsi has an unapproved schtasks invocation: %s", strings.TrimSpace(line))
		}
	}

	sectionStart := strings.Index(script, "\nSection\n")
	uninstallStart := strings.Index(script, "\nSection \"uninstall\"")
	if sectionStart < 0 || uninstallStart < 0 || uninstallStart <= sectionStart {
		t.Fatal("installer.nsi is missing install/uninstall sections")
	}
	installSection := script[sectionStart:uninstallStart]
	uninstallSection := script[uninstallStart:]

	order := []string{
		"Call StageSetupPayload",
		"Call DetermineInstallPathChange",
		`StrCpy $HypoMuxSetupOperation "begin"`,
		"Call RunSetupTransaction",
		`StrCpy $HypoMuxSetupActive "1"`,
		"Call CloseRunningHypoMux",
		"Call StopCoreServiceForUpgrade",
		"Call RecoverPreviousInstallation",
		"Call RecoverLegacyV22Network",
		"Call RecoverCPUIInstallations",
		"Call StopCoreProcessesForUpgrade",
		`StrCpy $HypoMuxSetupOperation "apply"`,
		"Call RunSetupTransaction",
		`StrCpy $HypoMuxSetupOperation "install-service"`,
		`install-service --desktop "$INSTDIR\hypomux-ui.exe"`,
		`StrCpy $HypoMuxSetupOperation "health-check"`,
		`"$INSTDIR\hypomux-backend.exe" --core-service-self-test`,
		`StrCpy $HypoMuxSetupOperation "commit"`,
		"Call RemoveLegacyInstallations",
		"Call RemovePreviousInstallation",
		`Delete "$INSTDIR\hypomux.exe"`,
		"Call RestoreAutostart",
		"SetErrorLevel 0",
	}
	last := -1
	for _, needle := range order {
		offset := last + 1
		idx := strings.Index(installSection[offset:], needle)
		if idx < 0 {
			t.Fatalf("install section missing or out of order %q", needle)
		}
		last = offset + idx
	}
	// The install section must drive begin, apply and commit through the
	// transaction helper (recover is invoked from RecoverInterruptedSetup).
	if got := strings.Count(installSection, "Call RunSetupTransaction"); got < 3 {
		t.Fatalf("install section calls RunSetupTransaction only %d times", got)
	}

	requireContainsAll(t, "uninstall section", uninstallSection,
		`taskkill.exe" /IM "hypomux-ui.exe" /T /F`,
		`taskkill.exe" /IM "hypomux-backend.exe" /T /F`,
		`"$INSTDIR\hypomux-backend.exe" --recover-network`,
		`"$INSTDIR\bin\hypomux-engine.exe" recover`,
		`Delete "$INSTDIR\hypomux-ui.exe"`,
		`Delete "$INSTDIR\hypomux-backend.exe"`,
		`Delete "$INSTDIR\hypomux.exe"`,
		`RMDir "$INSTDIR"`,
	)
	requireContainsNone(t, "uninstall section", uninstallSection, `RMDir /r`, `Remove-Item`)
}

func TestCPUIPackageScriptStaticContract(t *testing.T) {
	script := readRepoFile(t, "desktop/build/cpui/package.ps1")
	requireContainsAll(t, "package.ps1", script,
		"[switch]$WhatIf",
		"[switch]$StagingOnly",
		"[switch]$SkipInstaller",
		"[switch]$AllowMissingMakensis",
		"[string]$Makensis",
		"[string]$SignCommand",
		"[string]$SignInstallerCommand",
		"HYPOMUX_CPUI_SIGN_COMMAND",
		"HYPOMUX_CPUI_SIGN_INSTALLER_COMMAND",
		"HYPOMUX_CPUI_SIGN_CERTIFICATE",
		"HYPOMUX_CPUI_SIGN_THUMBPRINT",
		"HYPOMUX_CPUI_TIMESTAMP_SERVER",
		"desktop/VERSION",
		"INFO_PRODUCTVERSION",
		"version mismatch",
		"HypoMux-CPUI-Setup-$Version.exe",
		"cargo",
		"build",
		"--release",
		"--locked",
		"--package",
		"hypomux-ui",
		"./cmd/hypomux-backend",
		"./cmd/hypomux-cpui-setup",
		"./cmd/hypomux-engine",
		"/DHYPOMUX_CPUI_ARCH=$Arch",
		"/DHYPOMUX_CPUI_STAGE_DIR=$stageDir",
		"/DHYPOMUX_INSTALLER_OUTFILE=$installerPath",
		"makensis",
		"cpui-package-manifest.json",
		"SHA256SUMS.txt",
		"signing hook",
		"if (-not $resolvedMakensis)",
		"Pass -AllowMissingMakensis or -StagingOnly",
	)
	requireContainsNone(t, "package.ps1", script,
		"choco",
		"winget",
		"msiexec",
		"Invoke-WebRequest",
		"Start-BitsTransfer",
		"curl ",
		"Install-Package",
		"sc.exe",
		"netsh",
		"reg add",
		"shutdown.exe",
		"Restart-Computer",
		"taskkill",
	)
	// The only recursive removal in the packaging script is the staging dir.
	recurseLines := 0
	for _, line := range strings.Split(script, "\n") {
		if !strings.Contains(line, "Remove-Item") || !strings.Contains(line, "-Recurse") {
			continue
		}
		recurseLines++
		if !strings.Contains(line, "Remove-Item -LiteralPath $stageDir -Recurse -Force") {
			t.Fatalf("package.ps1 has an unapproved recursive removal: %s", strings.TrimSpace(line))
		}
	}
	if recurseLines > 1 {
		t.Fatalf("package.ps1 has %d recursive removals", recurseLines)
	}
}

func TestCPUIWorkflowStaticContract(t *testing.T) {
	workflow := readRepoFile(t, ".github/workflows/cpui.yml")
	requireContainsAll(t, "cpui.yml", workflow,
		"name: Build CPUI Desktop",
		"on:",
		"jobs:",
		"runs-on: windows-2025",
		"actions/checkout@v5",
		"actions/setup-go@v7",
		"go -C desktop vet",
		"go -C desktop test ./internal/headless ./internal/services/... ./internal/setup/... ./internal/cpuipackaging",
		"./cmd/hypomux-backend",
		"./cmd/hypomux-cpui-setup",
		"cargo fmt --all -- --check",
		"cargo clippy --workspace --all-targets --locked -- -D warnings",
		"cargo test --workspace --locked",
		"cargo build --workspace --release --locked",
		"./desktop/build/cpui/package.ps1",
		"-WhatIf",
		"-AllowMissingMakensis",
		"actions/upload-artifact@v7",
		"cpui-package-manifest.json",
		"SHA256SUMS.txt",
		"HypoMux-CPUI-Setup-*.exe",
		"contents: read",
	)
	requireContainsNone(t, "cpui.yml", workflow,
		"\t",
		"choco",
		"winget",
		"msiexec",
		"SignPath",
		"signpath",
		"secrets.",
		"create-release",
		"gh release",
		"git push",
		"contents: write",
		"Invoke-WebRequest",
		"curl ",
		"shutdown",
		"3389",
	)

	// Minimal static YAML shape checks: top-level keys are unindented, the
	// job block starts under jobs with an explicit Windows runner, and all
	// indentation uses spaces (tabs were rejected above).
	lines := strings.Split(workflow, "\n")
	topKeys := map[string]bool{}
	inJobs := false
	jobsStart := -1
	topLevel := 0
	for i, line := range lines {
		trimmed := strings.TrimSpace(line)
		if trimmed == "" || strings.HasPrefix(trimmed, "#") {
			continue
		}
		if !strings.HasPrefix(line, " ") && !strings.HasPrefix(line, "-") {
			key := strings.SplitN(trimmed, ":", 2)[0]
			if key == "" {
				t.Fatalf("cpui.yml line %d has an invalid top-level entry", i+1)
			}
			topLevel++
			topKeys[key] = true
			inJobs = key == "jobs"
			if inJobs {
				jobsStart = i
			}
			continue
		}
		if line[0] != ' ' {
			t.Fatalf("cpui.yml line %d is an unexpected list item", i+1)
		}
	}
	for _, key := range []string{"name", "on", "permissions", "jobs"} {
		if !topKeys[key] {
			t.Fatalf("cpui.yml is missing top-level key %q", key)
		}
	}
	if topLevel == 0 || jobsStart < 0 {
		t.Fatal("cpui.yml has no jobs block")
	}
	// Every line after the jobs key at 4 spaces declaring a job must be
	// followed by a name/runs-on pair at the same indent before the next job.
	jobFound := false
	for i := jobsStart + 1; i < len(lines); i++ {
		line := lines[i]
		if trimmed := strings.TrimSpace(line); trimmed == "" || strings.HasPrefix(trimmed, "#") {
			continue
		}
		if !strings.HasPrefix(line, "  ") {
			t.Fatalf("cpui.yml line %d is too shallow inside jobs", i+1)
		}
		if strings.HasPrefix(line, "  ") && !strings.HasPrefix(line, "   ") && strings.HasSuffix(strings.TrimSpace(line), ":") {
			jobFound = true
			foundRunner := false
			for j := i + 1; j < len(lines); j++ {
				next := lines[j]
				if strings.HasPrefix(next, "  ") && !strings.HasPrefix(next, "   ") {
					break
				}
				if strings.HasPrefix(next, "    runs-on: windows-") {
					foundRunner = true
					break
				}
			}
			if !foundRunner {
				t.Fatalf("cpui.yml job at line %d has no Windows runs-on", i+1)
			}
		}
	}
	if !jobFound {
		t.Fatal("cpui.yml jobs block defines no jobs")
	}
}

func TestCPUIReleaseWorkflowStaticContract(t *testing.T) {
	workflow := readRepoFile(t, ".github/workflows/cpui-release.yml")
	packageScript := "desktop/build/cpui/" + "pack" + "age.ps1"
	requireContainsAll(t, "cpui-release.yml", workflow,
		"name: Release CPUI Desktop",
		"push:",
		"tags:",
		"- 'v*'",
		"workflow_dispatch:",
		"runs-on: windows-2025",
		"runs-on: ubuntu-latest",
		"permissions:",
		"actions: read",
		"contents: read",
		"contents: write",
		"actions/checkout@v5",
		"actions/setup-go@v7",
		"dtolnay/rust-toolchain@stable",
		"actions/upload-artifact@v7",
		"actions/download-artifact@v8",
		"NSIS_VERSION: '3.10'",
		"FCDCE3229717A2A148E7CDA0AB5BDB667F39D8FB33EDE1DA8DABC336BD5AD110",
		`nsis-$env:NSIS_VERSION.zip`,
		"makensis.exe",
		"/VERSION",
		packageScript,
		`-OutputRoot "$env:RUNNER_TEMP\cpui-release"`,
		"-Makensis $env:MAKENSIS",
		"HYPOMUX_CPUI_SIGN_COMMAND",
		"HYPOMUX_CPUI_SIGN_INSTALLER_COMMAND",
		"HYPOMUX_CPUI_SIGN_CERTIFICATE",
		"HYPOMUX_CPUI_SIGN_THUMBPRINT",
		"HYPOMUX_CPUI_TIMESTAMP_SERVER",
		"go -C desktop run ./cmd/release-version",
		"go -C desktop run ./cmd/update-manifest-sign",
		"UPDATE_MANIFEST_ED25519_PRIVATE_KEY",
		"secrets.CNB_TOKEN",
		"secrets.GITHUB_TOKEN",
		"cpui-update-channel",
		"cpui-update-channel-preview",
		"HypoMux-CPUI-Setup-${VERSION}.exe",
		"HypoMux-CPUI-Setup-*.exe",
		"schema_version: 1",
		"latest.json.sig",
		"cpui-package-manifest.json",
		"SHA256SUMS.txt",
		".sha256",
		"softprops/action-gh-release@v3",
		"actions/upload-artifact@v7",
		"if-no-files-found: error",
	)
	requireContainsNone(t, "cpui-release.yml", workflow,
		"\t",
		"choco",
		"winget",
		"msiexec",
		"SignPath",
		"signpath",
		"BEGIN CERTIFICATE",
		".pfx",
		"certutil",
		"importpfx",
		"3389",
		"shutdown",
		"Restart-Computer",
		"taskkill",
		"netsh",
		"reg add",
		"explorer.exe",
		"HypoMux_Setup_",
		"Create-Release",
	)
}

func TestCPUIUpdateChannelEditionStaticContract(t *testing.T) {
	client := readRepoFile(t, "ui/crates/hypomux-ipc/src/client.rs")
	requireContainsAll(t, "client.rs", client,
		`.env("HYPOMUX_EDITION", "cpui")`,
	)
	pages := readRepoFile(t, "ui/crates/hypomux-ui/src/pages_prefs.rs")
	requireContainsAll(t, "pages_prefs.rs", pages,
		"CPUI 独立更新通道",
		"CPUI update channel",
		"仅检查 cpui-update-channel",
		"HypoMux-CPUI-Setup-<版本>.exe",
		"Wails installers are never downloaded",
		"下载 CPUI 安装包",
		"Download CPUI installer",
		"CPUI 安装包",
		"运行 CPUI 安装程序",
		"Run CPUI installer",
		"运行 CPUI 安装程序并退出 HypoMux？",
		"Run CPUI installer and quit HypoMux?",
		"不会安装 Wails 版本",
		"no Wails installer is used",
	)
	main := readRepoFile(t, "ui/crates/hypomux-ui/src/main.rs")
	requireContainsAll(t, "main.rs", main,
		"CPUI 安装包已下载",
		"CPUI installer downloaded",
		"正在启动 CPUI 安装程序",
		"Launching CPUI installer",
	)
}

func TestWailsWorkflowPreservedForCPUIRelease(t *testing.T) {
	wails := readRepoFile(t, ".github/workflows/build.yml")
	requireContainsAll(t, "build.yml", wails,
		"wails3 task windows:package",
		"HypoMux_Setup_${version}.exe",
		"signpath/github-action-submit-signing-request@v2",
		"UPDATE_MANIFEST_ED25519_PRIVATE_KEY",
		"steps.version.outputs.channel",
		"Verify production installer trust policy",
	)
}
