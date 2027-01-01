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

func workflowStepBlock(t *testing.T, workflow, stepName, nextStepName string) string {
	t.Helper()
	startMarker := "- name: " + stepName + "\n"
	start := strings.Index(workflow, startMarker)
	if start < 0 {
		t.Fatalf("cpui-release.yml is missing step %q", stepName)
	}
	rest := workflow[start+len(startMarker):]
	endMarker := "- name: " + nextStepName + "\n"
	end := strings.Index(rest, endMarker)
	if end < 0 {
		t.Fatalf("cpui-release.yml step %q is missing next step %q", stepName, nextStepName)
	}
	return rest[:end]
}

func TestCPUINSISInstallerSafetyAndLayout(t *testing.T) {
	script := readRepoFile(t, "desktop/build/cpui/installer.nsi")
	requireContainsAll(t, "installer.nsi", script,
		"Unicode true",
		`!define PRODUCT_EXECUTABLE "linkpilot-ui.exe"`,
		`!define LINKPILOT_CPUI_SETUP_EXE "linkpilot-setup.exe"`,
		`taskkill.exe" /F /IM "linkpilot-setup.exe"`,
		`taskkill.exe" /F /IM "linkpilot-cpui-setup.exe"`,
		`taskkill.exe" /IM "linkpilot-setup.exe" /T /F`,
		`taskkill.exe" /IM "linkpilot-cpui-setup.exe" /T /F`,
		`!include "${__FILEDIR__}\..\windows\nsis\version.nsh"`,
		`!include "${__FILEDIR__}\..\windows\nsis\install-directory.nsh"`,
		`!include "${__FILEDIR__}\..\windows\nsis\wails_tools.nsh"`,
		`compute-payload-hashes.ps1" -StageDir "${LINKPILOT_CPUI_STAGE_DIR}"`,
		`--layout cpui`,
		`--payload-sha256 "${LINKPILOT_PAYLOAD_SHA256}"`,
		`stop-core-for-upgrade.ps1`,
		`compare-install-directories.ps1`,
		`File /oname=linkpilot-ui.exe "${LINKPILOT_CPUI_STAGE_DIR}\linkpilot-ui.exe"`,
		`File /oname=linkpilot-backend.exe "${LINKPILOT_CPUI_STAGE_DIR}\linkpilot-backend.exe"`,
		`File /oname=linkpilot-engine.exe "${LINKPILOT_CPUI_STAGE_DIR}\bin\linkpilot-engine.exe"`,
		`File /oname=sing-box.exe "${LINKPILOT_CPUI_STAGE_DIR}\bin\sing-box.exe"`,
		`File /oname=wintun.dll "${LINKPILOT_CPUI_STAGE_DIR}\bin\wintun.dll"`,
		`File /oname=${LINKPILOT_CPUI_SETUP_EXE} "${LINKPILOT_CPUI_STAGE_DIR}\${LINKPILOT_CPUI_SETUP_EXE}"`,
		`#!finalize 'signtool`,
		`#!uninstfinalize 'signtool`,
		`LinkPilotWriteRegistration`,
		`StopCoreServiceForUpgrade`,
		`RollbackSetupTransaction`,
		`RecoverInterruptedSetup`,
		`StrCpy $LinkPilotSetupOperation "install-service"`,
		`install-service --desktop "$INSTDIR\linkpilot-ui.exe"`,
		`"$INSTDIR\linkpilot-backend.exe" --core-service-self-test`,
		`StrCpy $LinkPilotSetupOperation "health-check"`,
		`CoreServiceInstalling`,
		`CoreServiceInstallFailed`,
		`Function un.CleanupLocalDoH`,
		`--cleanup-local-doh`,
		`SetErrorLevel 80`,
		`MessageBox MB_OK|MB_ICONEXCLAMATION`,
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

	// Every taskkill invocation must target an exact LinkPilot-owned image or
	// the exact LinkPilot Core service; never arbitrary processes.
	allowedTaskkill := []*regexp.Regexp{
		regexp.MustCompile(`taskkill\.exe"\s+/F\s+/IM\s+"(linkpilot-ui|linkpilot-backend|linkpilot|linkpilot-setup|linkpilot-cpui-setup)\.exe"`),
		regexp.MustCompile(`taskkill\.exe"\s+/IM\s+"(linkpilot-ui|linkpilot-backend|linkpilot|linkpilot-setup|linkpilot-cpui-setup)\.exe"\s+/T\s+/F`),
		regexp.MustCompile(`taskkill\.exe"\s+/F\s+/FI\s+"SERVICES eq (\$\{LINKPILOT_CORE_SERVICE\}|\$3)"`),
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
	// $3 is only ever assigned the exact LinkPilot-owned service name before
	// StopCoreServiceForUpgradeOne passes it to sc.exe/taskkill.
	serviceNameAssignments := 0
	for _, line := range strings.Split(script, "\n") {
		trimmed := strings.TrimSpace(line)
		if !strings.HasPrefix(trimmed, "StrCpy $3") {
			continue
		}
		serviceNameAssignments++
		if trimmed != `StrCpy $3 "${LINKPILOT_CORE_SERVICE}"` {
			t.Fatalf("installer.nsi assigns $3 to an unexpected value: %s", trimmed)
		}
	}
	if serviceNameAssignments != 1 {
		t.Fatalf("installer.nsi service-name assignments = %d, want 1", serviceNameAssignments)
	}

	// netsh is only allowed for removing the LinkPilot-owned NAT detection rule.
	for _, line := range strings.Split(script, "\n") {
		if !strings.Contains(line, "netsh.exe") {
			continue
		}
		canonicalRule := strings.Contains(line, `advfirewall firewall delete rule name="LinkPilot NAT Type Detection"`) &&
			strings.Contains(line, `program="$INSTDIR\`)
		if !canonicalRule {
			t.Fatalf("installer.nsi has an unapproved netsh invocation: %s", strings.TrimSpace(line))
		}
	}

	// schtasks is only allowed for deleting the LinkPilot-owned autostart task.
	for _, line := range strings.Split(script, "\n") {
		if !strings.Contains(line, "schtasks.exe") {
			continue
		}
		if !strings.Contains(line, `/Delete /TN "\LinkPilotAutoStart" /F`) {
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
		`StrCpy $LinkPilotSetupOperation "begin"`,
		"Call RunSetupTransaction",
		`StrCpy $LinkPilotSetupActive "1"`,
		"Call CloseRunningLinkPilot",
		"Call StopCoreServiceForUpgrade",
		"Call RecoverPreviousInstallation",
		"Call RecoverCPUIInstallations",
		"Call StopCoreProcessesForUpgrade",
		`StrCpy $LinkPilotSetupOperation "apply"`,
		"Call RunSetupTransaction",
		`StrCpy $LinkPilotSetupOperation "install-service"`,
		`install-service --desktop "$INSTDIR\linkpilot-ui.exe"`,
		`StrCpy $LinkPilotSetupOperation "health-check"`,
		`"$INSTDIR\linkpilot-backend.exe" --core-service-self-test`,
		`StrCpy $LinkPilotSetupOperation "commit"`,
		"Call RemoveLegacyInstallations",
		"Call RemovePreviousInstallation",
		`Delete "$INSTDIR\linkpilot.exe"`,
		"Call RestoreAutostart",
		`System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'`,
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

	requireContainsAll(t, "installer.nsi", script,
		`!define LINKPILOT_CORE_SERVICE "LinkPilotCore"`,
		`!define LINKPILOT_CORE_POLICY_KEY "Software\LinkPilot\CoreServicePolicy"`,
		`advfirewall firewall delete rule name="LinkPilot NAT Type Detection"`,
		`/Delete /TN "\LinkPilotAutoStart" /F`,
		`Delete "$INSTDIR\linkpilot.exe"`,
		`System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'`,
	)
	requireContainsAll(t, "uninstall section", uninstallSection,
		`taskkill.exe" /IM "linkpilot-ui.exe" /T /F`,
		`taskkill.exe" /IM "linkpilot-backend.exe" /T /F`,
		`taskkill.exe" /IM "linkpilot.exe" /T /F`,
		`taskkill.exe" /IM "linkpilot-setup.exe" /T /F`,
		`taskkill.exe" /IM "linkpilot-cpui-setup.exe" /T /F`,
		`"$INSTDIR\linkpilot-backend.exe" --recover-network`,
		`"$INSTDIR\bin\linkpilot-engine.exe" recover`,
		`Delete "$INSTDIR\linkpilot-ui.exe"`,
		`Delete "$INSTDIR\linkpilot-backend.exe"`,
		`Delete "$INSTDIR\linkpilot.exe"`,
		`DeleteRegKey HKLM "${LINKPILOT_CORE_POLICY_KEY}"`,
		`RMDir "$INSTDIR"`,
	)
	requireContainsNone(t, "installer.nsi", script,
		"HypoMux",
		"hypomux",
		".hypomux",
		"LINKPILOT_LEGACY_",
		"legacy-v22-recover.ps1",
		"7637d353-b9c0-4145-bc81-7a474e534d07",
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
		"LINKPILOT_CPUI_SIGN_COMMAND",
		"LINKPILOT_CPUI_SIGN_INSTALLER_COMMAND",
		"LINKPILOT_CPUI_SIGN_CERTIFICATE",
		"LINKPILOT_CPUI_SIGN_THUMBPRINT",
		"LINKPILOT_CPUI_TIMESTAMP_SERVER",
		"function Get-LinkPilotEnv",
		`$legacyName = "HYPOMUX_" + $Name.Substring("LINKPILOT_".Length)`,
		`Get-LinkPilotEnv "LINKPILOT_CPUI_SIGN_COMMAND"`,
		`Get-LinkPilotEnv "LINKPILOT_CPUI_SIGN_INSTALLER_COMMAND"`,
		`Get-LinkPilotEnv "LINKPILOT_CPUI_SIGN_CERTIFICATE"`,
		`Get-LinkPilotEnv "LINKPILOT_CPUI_SIGN_THUMBPRINT"`,
		`Get-LinkPilotEnv "LINKPILOT_CPUI_TIMESTAMP_SERVER"`,
		`$env:LINKPILOT_CPUI_SIGN_CERTIFICATE = $resolvedCertificate`,
		`$env:LINKPILOT_CPUI_SIGN_THUMBPRINT = $resolvedThumbprint`,
		`$env:LINKPILOT_CPUI_TIMESTAMP_SERVER = $resolvedTimestamp`,
		"desktop/VERSION",
		"INFO_PRODUCTVERSION",
		"version mismatch",
		"LinkPilot-Setup-$Version.exe",
		"cargo",
		"build",
		"--release",
		"--locked",
		"--package",
		"linkpilot-ui",
		"./cmd/linkpilot-backend",
		"./cmd/linkpilot-setup",
		"./cmd/linkpilot-engine",
		"/DLINKPILOT_CPUI_ARCH=$Arch",
		"/DLINKPILOT_CPUI_STAGE_DIR=$stageDir",
		"/DLINKPILOT_INSTALLER_OUTFILE=$installerPath",
		"makensis",
		"linkpilot-package-manifest.json",
		"SHA256SUMS.txt",
		"signing hook",
		"verify-exe-icon.ps1",
		`$windowsIconPath = Join-Path (Join-Path (Join-Path $repoRoot "desktop") "build") "windows\icon.ico"`,
		"if (-not $resolvedMakensis)",
		"Pass -AllowMissingMakensis or -StagingOnly",
	)
	// The canonical LINKPILOT_* process env must always be consulted before the
	// legacy HYPOMUX_* fallback, and the script only writes canonical names.
	canonicalLookup := strings.Index(script, `$value = [Environment]::GetEnvironmentVariable($Name, "Process")`)
	legacyLookup := strings.Index(script, `$legacyName = "HYPOMUX_" + $Name.Substring("LINKPILOT_".Length)`)
	if canonicalLookup < 0 || legacyLookup < 0 || canonicalLookup > legacyLookup {
		t.Fatal("package.ps1 must look up LINKPILOT_* before falling back to HYPOMUX_*")
	}
	requireContainsNone(t, "package.ps1", script,
		"env:HYPOMUX_",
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

	iconVerifier := readRepoFile(t, "desktop/build/cpui/verify-exe-icon.ps1")
	requireContainsAll(t, "verify-exe-icon.ps1", iconVerifier,
		"RT_GROUP_ICON",
		"RT_ICON",
		"ReadIcons",
		"does not match",
	)
}

func TestCPUIWorkflowStaticContract(t *testing.T) {
	workflow := readRepoFile(t, ".github/workflows/cpui.yml")
	requireContainsAll(t, "cpui.yml", workflow,
		"name: Build LinkPilot Desktop",
		"on:",
		"jobs:",
		"runs-on: windows-2025",
		"actions/checkout@v5",
		"actions/setup-go@v7",
		"go -C desktop vet",
		"go -C desktop test ./internal/headless ./internal/services/... ./internal/setup/... ./internal/cpuipackaging",
		"./cmd/linkpilot-backend",
		"./cmd/linkpilot-setup",
		"cargo fmt --all -- --check",
		"cargo clippy --workspace --all-targets --locked -- -D warnings",
		"cargo test --workspace --locked",
		"cargo build --workspace --release --locked",
		"./desktop/build/cpui/package.ps1",
		"-WhatIf",
		"-AllowMissingMakensis",
		"actions/upload-artifact@v7",
		"linkpilot-package-manifest.json",
		"SHA256SUMS.txt",
		"LinkPilot-Setup-*.exe",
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

func TestCPUICITieringWorkflowStaticContract(t *testing.T) {
	workflow := readRepoFile(t, ".github/workflows/cpui.yml")
	requireContainsAll(t, "cpui.yml CI tiering", workflow,
		"schedule:",
		"workflow_dispatch:",
		"types: [opened, synchronize, reopened, labeled]",
		"classify-ci-changes.ps1",
		"full-ci",
		"needs.plan.outputs.tier == 'quick'",
		"needs.plan.outputs.tier == 'full'",
		"needs.plan.outputs.docs_only == 'true'",
		"needs.plan.outputs.engine == 'true'",
		"needs.plan.outputs.desktop == 'true'",
		"needs.plan.outputs.ui == 'true'",
		"needs.plan.outputs.frontend == 'true'",
		"needs.plan.outputs.packaging == 'true'",
		"go -C desktop run ./cmd/release-version -check",
		"cargo clippy -p $crate --all-targets --locked -- -D warnings",
		"cargo test -p $crate --locked",
	)
	script := readRepoFile(t, ".github/scripts/classify-ci-changes.ps1")
	requireContainsAll(t, "classify-ci-changes.ps1", script,
		"[string]$ChangedFilesFile",
		"[string]$EventName",
		"label-full-ci",
		"release-sensitive",
		"docs-only",
		"diff-unavailable",
	)
	build := readRepoFile(t, ".github/workflows/build.yml")
	requireContainsAll(t, "build.yml schedule", build,
		"schedule:",
		"cron: '30 3 * * 1'",
	)
	requireContainsNone(t, "build.yml push/PR triggers", build,
		"on:\n  push:",
		"  pull_request:",
	)
}

func TestCPUIReleaseWorkflowStaticContract(t *testing.T) {
	workflow := readRepoFile(t, ".github/workflows/cpui-release.yml")
	packageScript := "desktop/build/cpui/" + "pack" + "age.ps1"
	requireContainsAll(t, "cpui-release.yml", workflow,
		"name: Release LinkPilot Desktop",
		"push:",
		"tags:",
		"- 'v*'",
		"concurrency:",
		"group: cpui-release-${{ github.ref }}",
		"runs-on: windows-2025",
		"runs-on: ubuntu-latest",
		"permissions:",
		"actions: read",
		"contents: read",
		"contents: write",
		"actions/checkout@v5",
		"ref: ${{ github.ref }}",
		"RELEASE_TAG: ${{ github.ref_name }}",
		"^v[0-9]",
		"actions/setup-go@v7",
		"dtolnay/rust-toolchain@stable",
		"actions/upload-artifact@v7",
		"actions/download-artifact@v8",
		"NSIS_VERSION: '3.11'",
		"C7D27F780DDB6CFFB4730138CD1591E841F4B7EDB155856901CDF5F214394FA1",
		"https://github.com/tauri-apps/binary-releases/releases/download/nsis-$env:NSIS_VERSION/nsis-$env:NSIS_VERSION.zip",
		`nsis-$env:NSIS_VERSION.zip`,
		"makensis.exe",
		"/VERSION",
		packageScript,
		`-OutputRoot "$env:RUNNER_TEMP\cpui-release"`,
		"-Makensis $env:MAKENSIS",
		"LINKPILOT_CPUI_SIGN_COMMAND",
		"LINKPILOT_CPUI_SIGN_INSTALLER_COMMAND",
		"LINKPILOT_CPUI_SIGN_CERTIFICATE",
		"LINKPILOT_CPUI_SIGN_THUMBPRINT",
		"LINKPILOT_CPUI_TIMESTAMP_SERVER",
		`LINKPILOT_CPUI_SIGN_COMMAND: ${{ secrets.LINKPILOT_CPUI_SIGN_COMMAND || secrets.HYPOMUX_CPUI_SIGN_COMMAND }}`,
		`LINKPILOT_CPUI_SIGN_INSTALLER_COMMAND: ${{ secrets.LINKPILOT_CPUI_SIGN_INSTALLER_COMMAND || secrets.HYPOMUX_CPUI_SIGN_INSTALLER_COMMAND }}`,
		`LINKPILOT_CPUI_SIGN_CERTIFICATE: ${{ secrets.LINKPILOT_CPUI_SIGN_CERTIFICATE || secrets.HYPOMUX_CPUI_SIGN_CERTIFICATE }}`,
		`LINKPILOT_CPUI_SIGN_THUMBPRINT: ${{ secrets.LINKPILOT_CPUI_SIGN_THUMBPRINT || secrets.HYPOMUX_CPUI_SIGN_THUMBPRINT }}`,
		`LINKPILOT_CPUI_TIMESTAMP_SERVER: ${{ secrets.LINKPILOT_CPUI_TIMESTAMP_SERVER || secrets.HYPOMUX_CPUI_TIMESTAMP_SERVER }}`,
		"go -C desktop run ./cmd/release-version",
		"go -C desktop run ./cmd/release-version -tag $env:RELEASE_TAG -write",
		`go -C desktop run ./cmd/release-version -tag "${RELEASE_TAG}" -github-output "${GITHUB_OUTPUT}"`,
		"go -C desktop run ./cmd/update-manifest-sign",
		"-package-base-url",
		"UPDATE_MANIFEST_ED25519_PRIVATE_KEY",
		`UPDATE_MANIFEST_ED25519_PRIVATE_KEY: ${{ secrets.LINKPILOT_UPDATE_MANIFEST_ED25519_PRIVATE_KEY || secrets.HYPOMUX_UPDATE_MANIFEST_ED25519_PRIVATE_KEY || secrets.UPDATE_MANIFEST_ED25519_PRIVATE_KEY }}`,
		`LINKPILOT_UPDATE_MANIFEST_ED25519_PRIVATE_KEY: ${{ secrets.LINKPILOT_UPDATE_MANIFEST_ED25519_PRIVATE_KEY || secrets.HYPOMUX_UPDATE_MANIFEST_ED25519_PRIVATE_KEY || secrets.UPDATE_MANIFEST_ED25519_PRIVATE_KEY }}`,
		"secrets.CNB_TOKEN",
		"secrets.GITHUB_TOKEN",
		"CNB_UPDATE_CHANNEL_ENABLED: 'true'",
		"CNB_ENABLED: ${{ env.CNB_UPDATE_CHANNEL_ENABLED }}",
		"CNB update channel publishing is disabled by CNB_UPDATE_CHANNEL_ENABLED; skipping CNB Release and update-channel publishing.",
		"Detect optional publishing capabilities",
		"id: capabilities",
		"cnb=true",
		"cnb=false",
		"manifest_signing=true",
		"manifest_signing=false",
		"steps.capabilities.outputs.cnb == 'true'",
		"steps.capabilities.outputs.manifest_signing == 'true'",
		"[ $github_url ]",
		"CNB update channel verification skipped because CNB publishing is not enabled.",
		"Optional CNB/update-channel publishing is disabled; GitHub Release publishing will still run with GITHUB_TOKEN.",
		"Prepare LinkPilot release notes",
		"## LinkPilot %s",
		"No versioned release notes found for ${RELEASE_TAG}; using generated fallback notes.",
		"linkpilot-cpui-update-channel",
		"linkpilot-cpui-update-channel-preview",
		"LinkPilot-Setup-${VERSION}.exe",
		"LinkPilot-Setup-*.exe",
		"schema_version: 1",
		"latest.json.sig",
		"linkpilot-package-manifest.json",
		"SHA256SUMS.txt",
		"artifacts/SHA256SUMS.txt",
		".sha256",
		"Check existing GitHub Release",
		"Create GitHub Release with LinkPilot assets",
		"Upload LinkPilot assets to existing GitHub Release",
		"Verify GitHub Release assets are byte-identical",
		"Verify GitHub and CNB Release bodies match release notes",
		"Verify CNB Release assets are byte-identical",
		"python3 .github/scripts/check_release_notes_encoding.py \"${release_notes_path}\"",
		"--rawfile body \"${release_notes_path}\"",
		"--data-binary @artifacts/cnb/create-release.json",
		"--data-binary @artifacts/cnb/patch-release.json",
		"Content-Type: application/json; charset=utf-8",
		"--request PATCH",
		"Verify both raw LinkPilot update channels and Ed25519 signature",
		"GH_TOKEN: ${{ secrets.GITHUB_TOKEN }}",
		`gh release download "${RELEASE_TAG}" --repo "${GITHUB_REPOSITORY}"`,
		`--pattern "${name}" --dir artifacts/verify-github --clobber`,
		`local url="https://raw.githubusercontent.com/${GITHUB_REPOSITORY}/${CPUI_CHANNEL}/${path}"`,
		"if: steps.github_release.outputs.exists == 'false'",
		"if: steps.github_release.outputs.exists == 'true'",
		"softprops/action-gh-release@v3",
		"actions/upload-artifact@v7",
		"if-no-files-found: error",
	)
	requireContainsNone(t, "cpui-release.yml", workflow,
		"\t",
		"steps.capabilities.outputs.cnb == 'true' && steps.capabilities.outputs.manifest_signing == 'true'",
		"workflow_dispatch",
		"inputs.",
		"github.event_name",
		"branches:",
		"pull_request:",
		"-write -notes",
		"-notes -github-output",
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
		"LinkPilot_Setup_",
		"Create-Release",
		"FCDCE3229717A2A148E7CDA0AB5BDB667F39D8FB33EDE1DA8DABC336BD5AD110",
		"sourceforge.net/projects/nsis",
	)
	for _, step := range []struct {
		name     string
		nextStep string
	}{
		{"Ensure CNB Release and upload LinkPilot assets", "Check existing GitHub Release"},
		{"Verify CNB Release assets are byte-identical", "Publish LinkPilot update channel to GitHub and CNB"},
	} {
		block := workflowStepBlock(t, workflow, step.name, step.nextStep)
		requireContainsAll(t, "cpui-release.yml step "+step.name, block,
			`release_assets=("${INSTALLER_NAME}" "${INSTALLER_NAME}.sha256" "linkpilot-package-manifest.json" "SHA256SUMS.txt")`,
			`done < artifacts/plugin-assets.list`,
			`for name in "${release_assets[@]}"; do`,
		)
	}
}

func readRepoRustSource(t *testing.T, rel string) string {
	t.Helper()
	path := filepath.Join(repoRoot(t), filepath.FromSlash(rel))
	info, err := os.Stat(path)
	if err != nil {
		t.Fatalf("stat %s: %v", rel, err)
	}
	if !info.IsDir() {
		return readRepoFile(t, rel)
	}
	entries, err := os.ReadDir(path)
	if err != nil {
		t.Fatalf("read directory %s: %v", rel, err)
	}
	var combined strings.Builder
	for _, entry := range entries {
		if entry.IsDir() || !strings.HasSuffix(entry.Name(), ".rs") {
			continue
		}
		combined.WriteString(readRepoFile(t, rel+"/"+entry.Name()))
		combined.WriteString("\n")
	}
	return combined.String()
}

func TestCPUIUpdateChannelEditionStaticContract(t *testing.T) {
	client := readRepoRustSource(t, "ui/crates/linkpilot-ipc/src/client")
	requireContainsAll(t, "client/*.rs", client,
		`.env("LINKPILOT_EDITION", "cpui")`,
	)
	pages := readRepoRustSource(t, "ui/crates/linkpilot-ui/src/pages_prefs")
	requireContainsAll(t, "pages_prefs/*.rs", pages,
		"LinkPilot 独立更新通道",
		"LinkPilot update channel",
		"点击“检查更新”从 linkpilot-cpui-update-channel 读取最新版本，并只下载 LinkPilot-Setup-<版本>.exe 与 SHA-256 校验值，不会下载 Wails 安装包。",
		"LinkPilot-Setup-<版本>.exe",
		"Wails installers are never downloaded",
		"下载 LinkPilot 安装包",
		"Download LinkPilot installer",
		"LinkPilot 安装包",
		"运行 LinkPilot 安装程序",
		"Run LinkPilot installer",
		"运行 LinkPilot 安装程序并退出 LinkPilot？",
		"Run LinkPilot installer and quit LinkPilot?",
		"不会安装 Wails 版本",
		"no Wails installer is used",
	)
	main := readRepoRustSource(t, "ui/crates/linkpilot-ui/src/main.rs") + "\n" +
		readRepoRustSource(t, "ui/crates/linkpilot-ui/src/app")
	requireContainsAll(t, "main.rs + app/*.rs", main,
		"LinkPilot 安装包已下载",
		"LinkPilot installer downloaded",
		"正在启动 LinkPilot 安装程序",
		"Launching LinkPilot installer",
	)
}

func TestWailsWorkflowPreservedForCPUIRelease(t *testing.T) {
	wails := readRepoFile(t, ".github/workflows/build.yml")
	requireContainsAll(t, "build.yml", wails,
		"wails3 task windows:package",
		"LinkPilot_Setup_${version}.exe",
		"signpath/github-action-submit-signing-request@v2",
		"UPDATE_MANIFEST_ED25519_PRIVATE_KEY",
		`UPDATE_MANIFEST_ED25519_PRIVATE_KEY: ${{ secrets.LINKPILOT_UPDATE_MANIFEST_ED25519_PRIVATE_KEY || secrets.HYPOMUX_UPDATE_MANIFEST_ED25519_PRIVATE_KEY || secrets.UPDATE_MANIFEST_ED25519_PRIVATE_KEY }}`,
		"steps.version.outputs.channel",
		"Verify production installer trust policy",
	)
}
