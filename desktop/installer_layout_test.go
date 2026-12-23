package main

import (
	"encoding/json"
	"os"
	"strings"
	"testing"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/releaseversion"
)

func TestInstallerTransactionOrderAndLegacySafety(t *testing.T) {
	data, err := os.ReadFile("build/windows/nsis/project.nsi")
	if err != nil {
		t.Fatal(err)
	}
	script := strings.ReplaceAll(string(data), "\r\n", "\n")
	start := strings.Index(script, "\nSection\n")
	end := strings.Index(script, `Section "uninstall"`)
	if start < 0 || end < start {
		t.Fatal("missing installer section")
	}
	section := script[start:end]
	previous := -1
	for _, step := range []string{`Call EnsureWebViewRuntime`, `StrCpy $LinkPilotSetupOperation "begin"`, `Call CloseRunningLinkPilot`, `Call StopCoreServiceForUpgrade`, `Call RecoverPreviousWailsInstallation`, `Call RecoverWailsInstallations`, `Call StopCoreProcessesForUpgrade`, `StrCpy $LinkPilotSetupOperation "apply"`, `install-service --desktop`, `--core-service-self-test`, `!insertmacro LinkPilotWriteRegistration`, `StrCpy $LinkPilotSetupOperation "commit"`, `Call RemoveLegacyInstallations`, `Call RemovePreviousWailsInstallation`, `Call RemoveLegacyAutostartTask`, `Call RestoreAutostart`} {
		at := strings.Index(section, step)
		if at <= previous {
			t.Fatalf("unsafe/missing step %q at %d after %d", step, at, previous)
		}
		previous = at
	}
	for _, required := range []string{`!define UNINST_KEY_NAME "LinkPilot"`, `InstallDir ""`, `Function .onInstFailed`, `!define MUI_CUSTOMFUNCTION_ABORT RollbackSetupTransaction`, `--setup-transaction rollback`, `--setup-transaction recover`, `IfErrors registrationFailed`} {
		if !strings.Contains(script, required) {
			t.Fatalf("missing %q", required)
		}
	}
	for _, unsafe := range []string{`Call PrepareProtectedCoreDirectory`, `ExecWait '$0 /S'`, `ExecWait '$0 /VERYSILENT`, `RMDir /r "$PROGRAMFILES64\LinkPilot\LinkPilot"`, `!insertmacro wails.webview2runtime`} {
		if strings.Contains(script[:end], unsafe) {
			t.Fatalf("unsafe pre-commit operation remains %q", unsafe)
		}
	}
}

func TestInstallerMigratesRegisteredWailsInstallWhenDirectoryChanges(t *testing.T) {
	data, err := os.ReadFile("build/windows/nsis/project.nsi")
	if err != nil {
		t.Fatal(err)
	}
	script := strings.ReplaceAll(string(data), "\r\n", "\n")
	captureAt := strings.Index(script, `ReadRegStr $LinkPilotPreviousInstallDir HKLM "${UNINST_KEY}" "InstallLocation"`)
	compareAt := strings.Index(script, `Call DetermineInstallPathChange`)
	recoverAt := strings.Index(script, `Call RecoverPreviousWailsInstallation`)
	copyAt := strings.Index(script, `StrCpy $LinkPilotSetupOperation "apply"`)
	commitAt := strings.Index(script, `!insertmacro LinkPilotWriteRegistration`)
	removeAt := strings.Index(script, `Call RemovePreviousWailsInstallation`)
	restoreAt := strings.Index(script, `Call RestoreAutostart`)
	if captureAt < 0 || compareAt <= captureAt || recoverAt <= compareAt || copyAt <= recoverAt || commitAt <= copyAt || removeAt <= commitAt || restoreAt <= removeAt {
		t.Fatalf(
			"changed-directory migration order is unsafe: capture=%d compare=%d recover=%d copy=%d commit=%d remove=%d restore-autostart=%d",
			captureAt,
			compareAt,
			recoverAt,
			copyAt,
			commitAt,
			removeAt,
			restoreAt,
		)
	}
	comparison, err := os.ReadFile("build/windows/nsis/compare-install-directories.ps1")
	if err != nil {
		t.Fatal(err)
	}
	for _, required := range []string{
		`GetFileInformationByHandle`,
		`VolumeSerialNumber`,
		`FileIndexHigh`,
		`FileIndexLow`,
		`FileFlagBackupSemantics`,
	} {
		if !strings.Contains(string(comparison), required) {
			t.Fatalf("directory identity comparison is missing %q", required)
		}
	}
	for _, unsafe := range []string{
		`RMDir /r "$LinkPilotPreviousInstallDir"`,
		`RMDir /r "$2"`,
	} {
		if strings.Contains(script, unsafe) {
			t.Fatalf("changed-directory migration recursively removes the previous path via %q", unsafe)
		}
	}
}

func TestMachineInstallerSeparatesProtectedServiceFromCustomDesktopPath(t *testing.T) {
	data, err := os.ReadFile("build/windows/nsis/project.nsi")
	if err != nil {
		t.Fatal(err)
	}
	script := strings.ReplaceAll(string(data), "\r\n", "\n")
	applyAt := strings.Index(script, `StrCpy $LinkPilotSetupOperation "apply"`)
	installAt := strings.Index(script, `"${LINKPILOT_PROTECTED_CORE_BIN}\linkpilot-engine.exe" install-service --desktop`)
	if applyAt < 0 || installAt <= applyAt {
		t.Fatal("protected payload must be transactionally applied before service registration")
	}
	if strings.Contains(script, `"$INSTDIR\bin\linkpilot-engine.exe" install-service`) {
		t.Fatal("machine service still runs from the user-selected application directory")
	}
	if strings.Contains(script, `RMDir /r $INSTDIR`) || strings.Contains(script, `RMDir /r "$INSTDIR"`) {
		t.Fatal("uninstaller still recursively removes the user-selected application directory")
	}

	protection, err := os.ReadFile("internal/setup/platform_windows.go")
	if err != nil {
		t.Fatal(err)
	}
	for _, required := range []string{`secureDirectory`, `FILE_ATTRIBUTE_REPARSE_POINT`, `SetNamedSecurityInfo`, `PROTECTED_DACL_SECURITY_INFORMATION`, `NumberOfLinks`, `O:BAD:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;GRGX;;;BU)`} {
		if !strings.Contains(string(protection), required) {
			t.Fatalf("missing native ACL guard %q", required)
		}
	}
}

func TestInstallerClearsInheritedPowerShellModulePath(t *testing.T) {
	data, err := os.ReadFile("build/windows/nsis/project.nsi")
	if err != nil {
		t.Fatal(err)
	}
	script := strings.ReplaceAll(string(data), "\r\n", "\n")
	if !strings.Contains(script, `System::Call 'kernel32::SetEnvironmentVariable(t "PSModulePath", p 0)'`) {
		t.Fatal("installer does not clear the inherited PowerShell module path")
	}
	if count := strings.Count(script, `!insertmacro LinkPilotClearInheritedPSModulePath`); count != 2 {
		t.Fatalf("installer and uninstaller must both clear the inherited PowerShell module path, got %d calls", count)
	}
}

func TestInstallerWindowsVersionCheckIsForwardCompatible(t *testing.T) {
	data, err := os.ReadFile("build/windows/nsis/project.nsi")
	if err != nil {
		t.Fatal(err)
	}
	script := strings.ReplaceAll(string(data), "\r\n", "\n")
	for _, required := range []string{
		`ManifestSupportedOS Win10`,
		`Function LinkPilotCheckPlatform`,
		`Call LinkPilotCheckPlatform`,
		`CurrentMajorVersionNumber`,
		`CurrentBuildNumber`,
		`IntCmp $0 10240 linkpilotPlatformArchitecture linkpilotPlatformUnsupportedWindows linkpilotPlatformArchitecture`,
		`${IsNativeAMD64}`,
		`${IsNativeARM64}`,
		`SetErrorLevel 64`,
		`SetErrorLevel 65`,
	} {
		if !strings.Contains(script, required) {
			t.Fatalf("forward-compatible Windows platform check is missing %q", required)
		}
	}
	if strings.Contains(script, `!insertmacro wails.checkArchitecture`) {
		t.Fatal("installer still delegates version rejection to the generated Wails macro")
	}
}

func TestInstallerCoreShutdownBarrierIsPathScopedAndBounded(t *testing.T) {
	data, err := os.ReadFile("build/windows/nsis/stop-core-for-upgrade.ps1")
	if err != nil {
		t.Fatal(err)
	}
	script := strings.ReplaceAll(string(data), "\r\n", "\n")
	for _, required := range []string{
		`[System.IO.Path]::GetFullPath($_.Path).Equals(`,
		`[System.StringComparison]::OrdinalIgnoreCase`,
		`Stop-Process -Id $process.Id -Force -ErrorAction Stop`,
		`[System.IO.FileAccess]::Write`,
		`[System.IO.FileShare]::Read -bor [System.IO.FileShare]::Delete`,
		`exit 10`,
		`exit 11`,
		`[DateTime]::UtcNow -lt $deadline`,
	} {
		if !strings.Contains(script, required) {
			t.Fatalf("Core shutdown barrier is missing safety guard %q", required)
		}
	}
	if strings.Contains(script, `[System.IO.FileShare]::None`) {
		t.Fatal("Core shutdown barrier still rejects harmless shared readers")
	}

	installerData, err := os.ReadFile("build/windows/nsis/project.nsi")
	if err != nil {
		t.Fatal(err)
	}
	installer := string(installerData)
	for _, required := range []string{
		`MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$(CoreProcessStopFailed)$\r$\n$\r$\n$(CoreCheckDetails)" IDRETRY stopCoreProcessesRetry`,
		`System::Call 'kernel32::CreateMutex(`,
		`SetErrorLevel 66`,
	} {
		if !strings.Contains(installer, required) {
			t.Fatalf("installer lock recovery is missing %q", required)
		}
	}
	if count := strings.Count(installer, `!insertmacro LinkPilotEnsureSingleInstaller`); count != 2 {
		t.Fatalf("installer and uninstaller must share the single-instance mutex, got %d calls", count)
	}
}

func TestInstallersStayWithinLinkPilotNamespace(t *testing.T) {
	if _, err := os.Stat("build/windows/nsis/legacy-v22-recover.ps1"); !os.IsNotExist(err) {
		t.Fatalf("pre-rename HypoMux recovery script must not be shipped by LinkPilot: %v", err)
	}
	for _, path := range []string{"build/windows/nsis/project.nsi", "build/cpui/installer.nsi"} {
		data, err := os.ReadFile(path)
		if err != nil {
			t.Fatal(err)
		}
		script := strings.ReplaceAll(string(data), "\r\n", "\n")
		for _, forbidden := range []string{
			"HypoMux",
			"hypomux",
			"HYPOMUX",
			".hypomux",
			"LINKPILOT_LEGACY_",
			"LegacyPreviousInstallDir",
			"legacy-v22-recover.ps1",
			"7637d353-b9c0-4145-bc81-7a474e534d07",
			"HypoMuxCore",
			"HypoMuxAutoStart",
			"HypoMux NAT Type Detection",
		} {
			if strings.Contains(script, forbidden) {
				t.Fatalf("%s must not reference the separate HypoMux program: found %q", path, forbidden)
			}
		}
		for _, required := range []string{
			`!define UNINST_KEY_NAME "LinkPilot"`,
			`!define LINKPILOT_CORE_SERVICE "LinkPilotCore"`,
			`!define LINKPILOT_CORE_POLICY_KEY "Software\LinkPilot\CoreServicePolicy"`,
			`!define LINKPILOT_NESTED_UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\LinkPilotLinkPilot"`,
			`\LinkPilotAutoStart`,
			`name="LinkPilot NAT Type Detection"`,
		} {
			if !strings.Contains(script, required) {
				t.Fatalf("%s is missing canonical LinkPilot-owned identifier %q", path, required)
			}
		}
	}
	stopScript, err := os.ReadFile("build/windows/nsis/stop-core-for-upgrade.ps1")
	if err != nil {
		t.Fatal(err)
	}
	if strings.Contains(strings.ToLower(string(stopScript)), "hypomux") {
		t.Fatal("Core upgrade shutdown helper must only stop LinkPilot-owned processes")
	}
}

func TestReleasePublishesLegacyUpdaterCompatibleInstallerName(t *testing.T) {
	data, err := os.ReadFile("../.github/workflows/build.yml")
	if err != nil {
		t.Fatal(err)
	}
	workflow := string(data)
	if !strings.Contains(workflow, `version="${GITHUB_REF_NAME#v}"`) ||
		!strings.Contains(workflow, `LinkPilot_Setup_${version}.exe`) {
		t.Fatal("release workflow does not publish the installer name recognized by v2.2.0")
	}
	for _, required := range []string{
		`INSTALLER_PATH: desktop/bin/linkpilot-amd64-installer.exe`,
		`cp artifacts/linkpilot-amd64-installer.exe "artifacts/LinkPilot_Setup_${version}.exe"`,
	} {
		if !strings.Contains(workflow, required) {
			t.Fatalf("release workflow installer casing is inconsistent: missing %q", required)
		}
	}
	taskData, err := os.ReadFile("build/windows/Taskfile.yml")
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(taskData), `--input "{{.BIN_DIR}}/{{.APP_NAME}}-{{.ARCH}}-installer.exe"`) {
		t.Fatal("local installer signing task does not target the packaged NSIS artifact")
	}
}

func TestReleasePublishesOneSignedInstallerThenUpdatesSignedChannel(t *testing.T) {
	data, err := os.ReadFile("../.github/workflows/build.yml")
	if err != nil {
		t.Fatal(err)
	}
	workflow := string(data)
	for _, required := range []string{
		`installer_sha256="$(sha256sum "${installer_path}" | awk '{print $1}')"`,
		`schema_version: 1`,
		`urls: [$cnb_url, $github_url]`,
		`artifacts/latest.json`,
		`artifacts/latest.json.sig`,
		`UPDATE_MANIFEST_ED25519_PRIVATE_KEY`,
		`go -C desktop run ./cmd/update-manifest-sign`,
		`docker.cnb.cool/looc/git-cnb@sha256:c254172bb9d6025733a0e2991b4a99af8c46aeedcadcb468788ef5a0dc00275c`,
		`secrets.CNB_TOKEN`,
		`--request POST`,
		`--data-binary @artifacts/cnb/create-release.json`,
		`--request PATCH`,
		`--data-binary @artifacts/cnb/patch-release.json`,
		`Content-Type: application/json; charset=utf-8`,
		`release asset-upload -t "${tag}" -f "${installer}"`,
		`LINKPILOT_SIGNED_INSTALLER_TEST`,
		`git push origin "${channel_commit}:${channel_ref}"`,
		`git push cnb "${channel_commit}:${channel_ref}"`,
		`https://raw.githubusercontent.com/LONGHEIHEI/LinkPilot/${{ steps.version.outputs.channel }}/latest.json`,
		`https://cnb.cool/LONGHEIHEI/LinkPilot/-/git/raw/${{ steps.version.outputs.channel }}/latest.json`,
		`UPDATE_MANIFEST_ED25519_PRIVATE_KEY: ${{ secrets.LINKPILOT_UPDATE_MANIFEST_ED25519_PRIVATE_KEY || secrets.HYPOMUX_UPDATE_MANIFEST_ED25519_PRIVATE_KEY || secrets.UPDATE_MANIFEST_ED25519_PRIVATE_KEY }}`,
		`-verify-only`,
	} {
		if !strings.Contains(workflow, required) {
			t.Fatalf("dual-source release workflow is missing %q", required)
		}
	}
	if strings.Count(workflow, `cp artifacts/linkpilot-amd64-installer.exe`) != 1 {
		t.Fatal("release workflow must stage exactly one signed installer for both mirrors")
	}
	if strings.Contains(workflow, `docker.cnb.cool/looc/git-cnb:1.2.0`) {
		t.Fatal("release workflow uses a nonexistent mutable git-cnb image tag")
	}
	if strings.Contains(workflow, `files: artifacts/latest.json`) ||
		strings.Contains(workflow, `release asset-upload -t "${tag}" -f artifacts/latest.json`) {
		t.Fatal("release workflow exposes update metadata as Release assets")
	}
	if strings.Contains(workflow, `for attempt in $(seq 1 20)`) ||
		strings.Contains(workflow, `retrying in 15 seconds`) {
		t.Fatal("release workflow still waits for asynchronous CNB tag mirroring")
	}
	verifyAssets := strings.Index(workflow, `- name: Verify both Release installers are byte-identical`)
	publishChannel := strings.Index(workflow, `- name: Publish signed update channel to GitHub and CNB`)
	if verifyAssets < 0 || publishChannel < 0 || publishChannel < verifyAssets {
		t.Fatal("linkpilot-update-channel must be published only after both Release installers are verified")
	}
}

func TestReleaseNotesAreTheSingleSourceForReleaseBodiesAndManifest(t *testing.T) {
	notesPath := "../.github/release-notes/v0.1.7.md"
	notes, err := os.ReadFile(notesPath)
	if err != nil {
		t.Fatal(err)
	}
	if len(strings.TrimSpace(string(notes))) == 0 {
		t.Fatal("versioned release notes must not be empty")
	}

	data, err := os.ReadFile("../.github/workflows/build.yml")
	if err != nil {
		t.Fatal(err)
	}
	workflow := string(data)
	for _, required := range []string{
		`release_notes_path=".github/release-notes/${GITHUB_REF_NAME}.md"`,
		`if [[ ! -f "${release_notes_path}" ]]`,
		`if [[ ! -s "${release_notes_path}" ]]`,
		`--rawfile notes "${release_notes_path}"`,
		`notes: $notes`,
		`jq -j '.notes' artifacts/latest.json > artifacts/manifest-notes.md`,
		`cmp --silent "${release_notes_path}" artifacts/manifest-notes.md`,
		`name: LinkPilot ${{ github.ref_name }}`,
		`body_path: ${{ steps.release_notes.outputs.path }}`,
		`release_notes_path="${{ steps.release_notes.outputs.path }}"`,
		`python3 .github/scripts/check_release_notes_encoding.py "${release_notes_path}"`,
		`--rawfile body "${release_notes_path}"`,
		`body: $body`,
		`jq -j '.body' artifacts/cnb/create-release.json > artifacts/cnb/request-body.md`,
		`cmp --silent "${release_notes_path}" artifacts/cnb/request-body.md`,
		`jq -j '.body' <<<"${release_json}" > artifacts/cnb/cnb-release-notes.md`,
		`cmp --silent "${release_notes_path}" artifacts/cnb/cnb-release-notes.md`,
		`--data-binary @artifacts/cnb/create-release.json`,
		`--data-binary @artifacts/cnb/patch-release.json`,
		`Content-Type: application/json; charset=utf-8`,
		`Verify GitHub and CNB Release bodies match release notes`,
	} {
		if !strings.Contains(workflow, required) {
			t.Fatalf("release notes are not wired to every release consumer: missing %q", required)
		}
	}
	if strings.Contains(workflow, `notes: ""`) {
		t.Fatal("update manifest still publishes empty release notes")
	}
}

func TestCreateReleaseTagSynchronizesCNBIdempotently(t *testing.T) {
	data, err := os.ReadFile("../.github/workflows/create-release-tag.yml")
	if err != nil {
		t.Fatal(err)
	}
	workflow := string(data)
	for _, required := range []string{
		`CNB_TOKEN: ${{ secrets.CNB_TOKEN }}`,
		`CNB_TOKEN is not configured; skipping CNB tag synchronization and publishing only the GitHub tag.`,
		`username=cnb`,
		`git credential approve`,
		`git remote add cnb https://cnb.cool/LONGHEIHEI/LinkPilot`,
		`github_commit="$(resolve_remote_tag_commit origin)"`,
		`cnb_commit="$(resolve_remote_tag_commit cnb)"`,
		`git push cnb "refs/tags/${RELEASE_TAG}:refs/tags/${RELEASE_TAG}"`,
		`if [[ -z "${github_commit}" ]]`,
		`elif [[ "${github_commit}" != "${expected_commit}" ]]`,
		`elif [[ "${cnb_commit}" != "${expected_commit}" ]]`,
		`"${github_commit}" != "${cnb_commit}"`,
	} {
		if !strings.Contains(workflow, required) {
			t.Fatalf("release tag workflow is missing %q", required)
		}
	}
	for _, forbidden := range []string{
		`https://cnb:${CNB_TOKEN}@`,
		`${CNB_TOKEN}@cnb.cool`,
		`already exists and will not be moved`,
	} {
		if strings.Contains(workflow, forbidden) {
			t.Fatalf("release tag workflow is not safely rerunnable: found %q", forbidden)
		}
	}
}

func TestReleaseTrustSmokeWorkflowIsReadOnly(t *testing.T) {
	data, err := os.ReadFile("../.github/workflows/release-smoke.yml")
	if err != nil {
		t.Fatal(err)
	}
	workflow := string(data)
	for _, required := range []string{
		`UPDATE_MANIFEST_ED25519_PRIVATE_KEY`,
		`-verify-public-key "${public_key}"`,
		`git ls-remote "${repository}"`,
		`github_commit`,
		`cnb_commit`,
		`release get -t "${RELEASE_TAG}"`,
		`secrets.CNB_TOKEN`,
		`docker.cnb.cool/looc/git-cnb@sha256:c254172bb9d6025733a0e2991b4a99af8c46aeedcadcb468788ef5a0dc00275c`,
		`refs/heads/${{ steps.version.outputs.channel }}`,
		`https://raw.githubusercontent.com/LONGHEIHEI/LinkPilot/${{ steps.version.outputs.channel }}/latest.json`,
		`https://cnb.cool/LONGHEIHEI/LinkPilot/-/git/raw/${{ steps.version.outputs.channel }}/latest.json`,
		`UPDATE_MANIFEST_ED25519_PRIVATE_KEY: ${{ secrets.LINKPILOT_UPDATE_MANIFEST_ED25519_PRIVATE_KEY || secrets.HYPOMUX_UPDATE_MANIFEST_ED25519_PRIVATE_KEY || secrets.UPDATE_MANIFEST_ED25519_PRIVATE_KEY }}`,
		`-verify-only`,
	} {
		if !strings.Contains(workflow, required) {
			t.Fatalf("release trust smoke workflow is missing %q", required)
		}
	}
	for _, forbidden := range []string{
		`asset-upload`,
		`release create`,
		`actions/upload-artifact`,
		`action-gh-release`,
		`git push`,
		`git commit-tree`,
	} {
		if strings.Contains(workflow, forbidden) {
			t.Fatalf("release trust smoke workflow must be read-only: found %q", forbidden)
		}
	}
}

func TestVersionMetadataIsConsistent(t *testing.T) {
	data, err := os.ReadFile("VERSION")
	if err != nil {
		t.Fatal(err)
	}
	v, err := releaseversion.Parse(strings.TrimSpace(string(data)))
	if err != nil {
		t.Fatal(err)
	}
	if err := releaseversion.SyncMetadata(".", v, true); err != nil {
		t.Fatal(err)
	}
}

func TestPreviewPublishingIsIsolatedFromStable(t *testing.T) {
	data, err := os.ReadFile("../.github/workflows/build.yml")
	if err != nil {
		t.Fatal(err)
	}
	workflow := string(data)
	if strings.Count(workflow, `prerelease: ${{ steps.version.outputs.prerelease == 'true' }}`) != 2 {
		t.Fatal("both GitHub release paths must explicitly classify prereleases")
	}
	for _, required := range []string{
		`--argjson prerelease '${{ steps.version.outputs.prerelease }}'`,
		`prerelease: $prerelease`,
		`--arg make_latest "${{ steps.version.outputs.make_latest }}"`,
		`make_latest: ${{ steps.version.outputs.make_latest }}`,
		`channel_ref="refs/heads/${{ steps.version.outputs.channel }}"`,
		`-tag $env:GITHUB_REF_NAME -write -notes`,
		`group: linkpilot-release-publish`,
	} {
		if !strings.Contains(workflow, required) {
			t.Fatalf("missing release isolation guard: %s", required)
		}
	}
	prepare := strings.Index(workflow, "- name: Prepare and validate release version")
	build := strings.Index(workflow, "- name: Build and package Wails desktop")
	if prepare < 0 || prepare > build {
		t.Fatal("release version must be applied before building/signing")
	}
}

func TestApplicationIdentityAndSingleInstanceAreStable(t *testing.T) {
	mainData, err := os.ReadFile("main.go")
	if err != nil {
		t.Fatal(err)
	}
	configData, err := os.ReadFile("build/config.yml")
	if err != nil {
		t.Fatal(err)
	}
	manifestData, err := os.ReadFile("build/windows/wails.exe.manifest")
	if err != nil {
		t.Fatal(err)
	}
	const applicationID = "io.linkpilot.desktop"
	if !strings.Contains(string(mainData), `SingleInstance: &application.SingleInstanceOptions{`) ||
		!strings.Contains(string(mainData), `UniqueID: "`+applicationID+`"`) {
		t.Fatal("desktop entry point is missing the stable single-instance identity")
	}
	if !strings.Contains(string(configData), `productIdentifier: "`+applicationID+`"`) {
		t.Fatal("build configuration does not use the stable product identifier")
	}
	if !strings.Contains(string(manifestData), `name="`+applicationID+`"`) {
		t.Fatal("Windows manifest does not use the stable application identity")
	}
}

func TestWailsWindowUsesTranslucentBackgroundPath(t *testing.T) {
	mainData, err := os.ReadFile("main.go")
	if err != nil {
		t.Fatal(err)
	}
	mainSource := string(mainData)
	if !strings.Contains(mainSource, `BackgroundType:   application.BackgroundTypeTranslucent`) {
		t.Fatal("window does not support the translucent composition path used by optional Mica")
	}
	if strings.Contains(mainSource, `BackgroundType:   application.BackgroundTypeTransparent`) {
		t.Fatal("Mica window still uses the transparent path that skips backdrop initialisation")
	}
	if !strings.Contains(mainSource, `BackdropType:                      application.None`) {
		t.Fatal("fresh installs still request a native backdrop before appearance settings load")
	}
}

func TestWindowsTaskManagerUsesProductName(t *testing.T) {
	infoData, err := os.ReadFile("build/windows/info.json")
	if err != nil {
		t.Fatal(err)
	}
	mainData, err := os.ReadFile("main.go")
	if err != nil {
		t.Fatal(err)
	}
	for path, source := range map[string]string{
		"build/windows/info.json": string(infoData),
		"main.go":                 string(mainData),
	} {
		if !strings.Contains(source, `Description": "LinkPilot"`) &&
			!strings.Contains(source, `Description: "LinkPilot"`) {
			t.Fatalf("%s does not expose LinkPilot as the Windows application description", path)
		}
		if strings.Contains(source, "Multi-link network aggregation desktop client") {
			t.Fatalf("%s still exposes the tagline as the Task Manager application name", path)
		}
	}
	versionData, err := os.ReadFile("VERSION")
	if err != nil {
		t.Fatal(err)
	}
	version, err := releaseversion.Parse(strings.TrimSpace(string(versionData)))
	if err != nil {
		t.Fatal(err)
	}
	var info struct {
		Info map[string]map[string]string `json:"info"`
	}
	if err := json.Unmarshal(infoData, &info); err != nil {
		t.Fatal(err)
	}
	for _, language := range []string{"0000", "0409"} {
		table, ok := info.Info[language]
		if !ok {
			t.Fatalf("Windows version strings are missing language fallback %s", language)
		}
		for _, field := range []string{"FileVersion", "ProductVersion"} {
			if table[field] != version.String() {
				t.Fatalf("Windows %s %s = %q, want %q", language, field, table[field], version.String())
			}
		}
	}
}
