//go:build windows

package services

import (
	"errors"
	"fmt"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"syscall"
	"testing"
	"unsafe"

	"golang.org/x/sys/windows"
)

// signedUntrustedExecutableFixture returns a real embedded-Authenticode-signed
// executable from another publisher. System catalog-signed binaries do not have
// an embedded signature and cannot exercise the signed-but-untrusted path.
func signedUntrustedExecutableFixture(t *testing.T) string {
	t.Helper()
	candidates := []string{
		`C:\Program Files\Git\cmd\git.exe`,
		`C:\Program Files\Git\bin\git.exe`,
		`C:\Program Files\Google\Chrome\Application\chrome.exe`,
	}
	if path, err := exec.LookPath("git"); err == nil {
		candidates = append([]string{path}, candidates...)
	}
	for _, candidate := range candidates {
		info, err := os.Stat(candidate)
		if err != nil || !info.Mode().IsRegular() {
			continue
		}
		if err := verifyDownloadedInstallerAuthenticity(candidate); err == nil {
			continue
		}
		return candidate
	}
	t.Skip("no embedded-signed third-party executable fixture available")
	return ""
}

func TestValidateDownloadedInstallerPathRequiresOwnedTempDirectory(t *testing.T) {
	owned, err := os.MkdirTemp("", "LinkPilotUpdate-")
	if err != nil {
		t.Fatal(err)
	}
	defer os.RemoveAll(owned)
	installer := filepath.Join(owned, "LinkPilot_Setup_2.3.1.exe")
	if err := os.WriteFile(installer, []byte("test"), 0o600); err != nil {
		t.Fatal(err)
	}
	if _, err := validateDownloadedInstallerPath(installer); err != nil {
		t.Fatalf("owned installer rejected: %v", err)
	}

	foreign, err := os.MkdirTemp("", "ForeignUpdate-")
	if err != nil {
		t.Fatal(err)
	}
	defer os.RemoveAll(foreign)
	foreignInstaller := filepath.Join(foreign, "LinkPilot_Setup_2.3.1.exe")
	if err := os.WriteFile(foreignInstaller, []byte("test"), 0o600); err != nil {
		t.Fatal(err)
	}
	if _, err := validateDownloadedInstallerPath(foreignInstaller); err == nil {
		t.Fatal("foreign temporary installer was accepted")
	}
}

func TestValidateDownloadedInstallerPathRejectsUnexpectedName(t *testing.T) {
	owned, err := os.MkdirTemp("", "LinkPilotUpdate-")
	if err != nil {
		t.Fatal(err)
	}
	defer os.RemoveAll(owned)
	installer := filepath.Join(owned, "payload.exe")
	if err := os.WriteFile(installer, []byte("test"), 0o600); err != nil {
		t.Fatal(err)
	}
	if _, err := validateDownloadedInstallerPath(installer); err == nil {
		t.Fatal("unexpected installer name was accepted")
	}
}

func TestValidateDownloadedInstallerPathEditionFamilies(t *testing.T) {
	owned, err := os.MkdirTemp("", "LinkPilotUpdate-")
	if err != nil {
		t.Fatal(err)
	}
	defer os.RemoveAll(owned)
	cpuiInstaller := filepath.Join(owned, "LinkPilot-Setup-2.5.8.exe")
	if err := os.WriteFile(cpuiInstaller, []byte("test"), 0o600); err != nil {
		t.Fatal(err)
	}
	if _, err := validateDownloadedInstallerPathForEdition(cpuiInstaller, EditionCPUI); err != nil {
		t.Fatalf("CPUI installer rejected: %v", err)
	}
	if _, err := validateDownloadedInstallerPathForEdition(cpuiInstaller, EditionWails); err == nil {
		t.Fatal("Wails accepted CPUI installer path")
	}
	wailsInstaller := filepath.Join(owned, "LinkPilot_Setup_2.5.8.exe")
	if err := os.WriteFile(wailsInstaller, []byte("test"), 0o600); err != nil {
		t.Fatal(err)
	}
	if _, err := validateDownloadedInstallerPathForEdition(wailsInstaller, EditionCPUI); err == nil {
		t.Fatal("CPUI accepted Wails installer path")
	} else if !strings.Contains(err.Error(), "LinkPilot-Setup-<version>.exe") {
		t.Fatalf("CPUI misnamed path error lacks expected name hint: %v", err)
	}
	legacyInstaller := filepath.Join(owned, "LinkPilot-CPUI-Setup-2.5.8.exe")
	if err := os.WriteFile(legacyInstaller, []byte("test"), 0o600); err != nil {
		t.Fatal(err)
	}
	if _, err := validateDownloadedInstallerPathForEdition(legacyInstaller, EditionCPUI); err == nil {
		t.Fatal("CPUI accepted legacy installer path")
	}
	if _, err := validateDownloadedInstallerPathForEdition(wailsInstaller, EditionWails); err != nil {
		t.Fatalf("Wails installer rejected: %v", err)
	}
}

func TestEnvironmentWithEditionForcesSingleCanonicalValue(t *testing.T) {
	environ := []string{
		"PATH=C:\\Windows",
		"LINKPILOT_EDITION=cpui",
		"linkpilot_edition=wails",
		"OTHER=value",
	}
	result := environmentWithEdition(environ, EditionWails)
	count := 0
	for _, entry := range result {
		if strings.HasPrefix(strings.ToUpper(entry), EditionEnv+"=") {
			count++
			if entry != EditionEnv+"=wails" {
				t.Fatalf("forced edition entry = %q", entry)
			}
		}
	}
	if count != 1 {
		t.Fatalf("edition entries = %d in %#v", count, result)
	}
	cpuiEnv := environmentWithEdition(environ, EditionCPUI)
	if cpuiEnv[len(cpuiEnv)-1] != EditionEnv+"=cpui" {
		t.Fatalf("CPUI environment = %#v", cpuiEnv)
	}
}

func TestRunUpdateHelperRejectsInvalidEditionAndWrongAssetBeforeWork(t *testing.T) {
	owned, err := os.MkdirTemp("", "LinkPilotUpdate-")
	if err != nil {
		t.Fatal(err)
	}
	defer os.RemoveAll(owned)
	installer := filepath.Join(owned, "LinkPilot_Setup_2.5.8.exe")
	if err := os.WriteFile(installer, []byte("not signed"), 0o600); err != nil {
		t.Fatal(err)
	}
	args := []string{installer, "1", "00000000000000000000000000000000"}
	t.Setenv(EditionEnv, "invalid")
	if code := RunUpdateHelper(args); code != 2 {
		t.Fatalf("invalid edition exit code = %d", code)
	}
	// CPUI edition must reject a Wails installer before opening the parent or
	// writing any helper state.
	t.Setenv(EditionEnv, "cpui")
	if code := RunUpdateHelper(args); code != 2 {
		t.Fatalf("CPUI helper accepted Wails installer: exit code = %d", code)
	}
	if helpers, _ := filepath.Glob(filepath.Join(owned, "linkpilot-update-helper-*.exe")); len(helpers) != 0 {
		t.Fatalf("helper artifacts created: %#v", helpers)
	}
}

func TestVerifyDownloadedInstallerAuthenticityAcceptsUnsignedFile(t *testing.T) {
	installer := filepath.Join(t.TempDir(), "LinkPilot_Setup_2.5.8.exe")
	if err := os.WriteFile(installer, []byte("not a signed executable"), 0o600); err != nil {
		t.Fatal(err)
	}
	if err := verifyDownloadedInstallerAuthenticity(installer); err != nil {
		t.Fatalf("unsigned installer was rejected: %v", err)
	}
	if installerHasEmbeddedSignature(installer) {
		t.Fatal("unsigned fixture unexpectedly declares an embedded signature")
	}
}

func TestVerifyDownloadedInstallerAuthenticityAcceptsOfficialUnsignedInstaller(t *testing.T) {
	installer := os.Getenv("LINKPILOT_UNSIGNED_INSTALLER_TEST")
	if installer == "" {
		t.Skip("set LINKPILOT_UNSIGNED_INSTALLER_TEST to an official unsigned installer")
	}
	if err := verifyDownloadedInstallerAuthenticity(installer); err != nil {
		t.Fatalf("official unsigned installer rejected: %v", err)
	}
}

func TestVerifyDownloadedInstallerAuthenticityRejectsSignedUntrustedAndTamperedFiles(t *testing.T) {
	signedSource := signedUntrustedExecutableFixture(t)
	// A real signed binary from another publisher must still fail the
	// Authenticode publisher check; accepting unsigned files must not bypass it.
	if err := verifyDownloadedInstallerAuthenticity(signedSource); err == nil {
		t.Fatal("signed installer from an untrusted publisher was accepted")
	} else if !strings.Contains(err.Error(), "发布者不受信任") {
		t.Fatalf("signed publisher rejection error = %v", err)
	}
	if !installerHasEmbeddedSignature(signedSource) {
		t.Fatal("signed fixture does not declare an embedded signature")
	}

	data, err := os.ReadFile(signedSource)
	if err != nil {
		t.Fatal(err)
	}
	if len(data) < 1024 {
		t.Fatalf("unexpected signed fixture size %d", len(data))
	}
	// Tampering with a signed binary must fail WinVerifyTrust rather than be
	// mistaken for an unsigned official installer.
	tampered := filepath.Join(t.TempDir(), "LinkPilot_Setup_2.5.8.exe")
	data[len(data)/2] ^= 0xff
	if err := os.WriteFile(tampered, data, 0o600); err != nil {
		t.Fatal(err)
	}
	if err := verifyDownloadedInstallerAuthenticity(tampered); err == nil {
		t.Fatal("tampered signed installer was accepted")
	}
}

func TestIsUnsignedInstallerErrorOnlyAcceptsNoSignature(t *testing.T) {
	unsigned := []error{
		syscall.Errno(windows.TRUST_E_NOSIGNATURE),
		fmt.Errorf("wrapped: %w", syscall.Errno(windows.TRUST_E_NOSIGNATURE)),
	}
	for _, err := range unsigned {
		if !isUnsignedInstallerError(err) {
			t.Errorf("no-signature result %v was not recognised", err)
		}
	}
	rejected := []error{
		nil,
		errors.New("plain failure"),
		syscall.Errno(windows.TRUST_E_BAD_DIGEST),
		syscall.Errno(windows.CERT_E_UNTRUSTEDROOT),
		syscall.Errno(windows.CERT_E_REVOKED),
		syscall.Errno(trustERevoked),
		syscall.Errno(windows.TRUST_E_MALFORMED_SIGNATURE),
		syscall.Errno(windows.TRUST_E_SUBJECT_FORM_UNKNOWN),
		syscall.Errno(windows.TRUST_E_PROVIDER_UNKNOWN),
	}
	for _, err := range rejected {
		if isUnsignedInstallerError(err) {
			t.Errorf("trust failure %v was treated as unsigned", err)
		}
	}
}

func TestVerifyDownloadedInstallerAuthenticityAcceptsOfficialSignedInstaller(t *testing.T) {
	installer := os.Getenv("LINKPILOT_SIGNED_INSTALLER_TEST")
	if installer == "" {
		t.Skip("set LINKPILOT_SIGNED_INSTALLER_TEST to an official signed installer")
	}
	if err := verifyDownloadedInstallerAuthenticity(installer); err != nil {
		t.Fatalf("official signed installer rejected: %v", err)
	}
}

func TestIsRevokedCertificateErrorOnlyAcceptsDefinitiveRevocation(t *testing.T) {
	revoked := []error{
		syscall.Errno(trustERevoked),
		syscall.Errno(windows.CRYPT_E_REVOKED),
		fmt.Errorf("wrapped: %w", syscall.Errno(trustERevoked)),
	}
	for _, err := range revoked {
		if !isRevokedCertificateError(err) {
			t.Errorf("revocation result %v was not recognised", err)
		}
	}
	// Inconclusive results must not count: treating an unreachable CRL server as
	// revocation would block updates for every offline or firewalled machine.
	inconclusive := []error{
		syscall.Errno(windows.CRYPT_E_REVOCATION_OFFLINE),
		syscall.Errno(windows.CRYPT_E_NO_REVOCATION_CHECK),
		syscall.Errno(windows.CRYPT_E_NO_REVOCATION_DLL),
		syscall.Errno(windows.TRUST_E_NOSIGNATURE),
		errors.New("plain failure"),
	}
	for _, err := range inconclusive {
		if isRevokedCertificateError(err) {
			t.Errorf("inconclusive result %v was treated as revocation", err)
		}
	}
}

func TestCheckInstallerRevocationFailsOpenWithoutRevocationEvidence(t *testing.T) {
	installer := filepath.Join(t.TempDir(), "LinkPilot_Setup_2.5.8.exe")
	if err := os.WriteFile(installer, []byte("not a signed executable"), 0o600); err != nil {
		t.Fatal(err)
	}
	if err := checkInstallerRevocation(installer); err != nil {
		t.Fatalf("revocation pass blocked an installer without revocation evidence: %v", err)
	}
}

func TestLaunchInstallerRejectsUntrustedSignedFileBeforeCreatingHelper(t *testing.T) {
	signedSource := signedUntrustedExecutableFixture(t)
	data, err := os.ReadFile(signedSource)
	if err != nil {
		t.Fatal(err)
	}
	directory, err := os.MkdirTemp("", "LinkPilotUpdate-")
	if err != nil {
		t.Fatal(err)
	}
	defer os.RemoveAll(directory)
	installer := filepath.Join(directory, "LinkPilot_Setup_2.5.8.exe")
	if err := os.WriteFile(installer, data, 0o600); err != nil {
		t.Fatal(err)
	}
	if err := launchInstallerAfterExit(installer, os.Getpid()); err == nil {
		t.Fatal("signed installer from an untrusted publisher reached the launcher")
	}
	if helpers, err := filepath.Glob(filepath.Join(directory, "linkpilot-update-helper-*.exe")); err != nil || len(helpers) != 0 {
		t.Fatal("launcher helper was created before Authenticode validation")
	}
}

func TestUpdaterAcceptsUnsignedInstallerFromBothOfficialMirrors(t *testing.T) {
	payload := []byte("unsigned official installer fixture")
	manifest := cpuiManifest("2.5.8", payload)
	release := cpuiReleaseFromManifest(t, manifest)
	if len(release.InstallerURLs) != 2 {
		t.Fatalf("official mirror count = %d, want 2: %#v", len(release.InstallerURLs), release.InstallerURLs)
	}
	for _, mirrorIndex := range []int{0, 1} {
		target := release.InstallerURLs[mirrorIndex]
		t.Run(target, func(t *testing.T) {
			requested := make([]string, 0, 2)
			service := NewUpdaterServiceForEdition(EditionCPUI)
			isolateUpdater(t, service)
			service.verifyInstaller = verifyDownloadedInstallerAuthenticity
			service.client = clientFor(func(request *http.Request) *http.Response {
				requested = append(requested, request.URL.String())
				if request.URL.String() == target {
					return bytesResponse(request, http.StatusOK, payload)
				}
				return stringResponse(request, http.StatusNotFound, "")
			})
			installerPath, err := service.Download(release)
			if err != nil {
				t.Fatalf("unsigned installer from %s rejected: %v", target, err)
			}
			defer os.RemoveAll(filepath.Dir(installerPath))
			contents, err := os.ReadFile(installerPath)
			if err != nil || string(contents) != string(payload) {
				t.Fatalf("downloaded contents = %q err=%v", contents, err)
			}
			requestedTarget := false
			for _, url := range requested {
				if url == target {
					requestedTarget = true
				}
			}
			if !requestedTarget {
				t.Fatalf("target mirror %s was not requested; requests=%#v", target, requested)
			}
		})
	}
}

func TestUpdaterRejectsTamperedInstallerFromBothOfficialMirrors(t *testing.T) {
	payload := []byte("expected-cpui-installer")
	tampered := []byte("tampered-cpui-installer")
	if len(payload) != len(tampered) {
		t.Fatal("fixture payloads must keep the same size")
	}
	release := cpuiReleaseFromManifest(t, cpuiManifest("2.5.8", payload))
	for _, mirrorIndex := range []int{0, 1} {
		target := release.InstallerURLs[mirrorIndex]
		t.Run(target, func(t *testing.T) {
			verifyCalls := 0
			service := NewUpdaterServiceForEdition(EditionCPUI)
			isolateUpdater(t, service)
			service.verifyInstaller = func(string) error {
				verifyCalls++
				return nil
			}
			service.client = clientFor(func(request *http.Request) *http.Response {
				if request.URL.String() == target {
					return bytesResponse(request, http.StatusOK, tampered)
				}
				return stringResponse(request, http.StatusNotFound, "")
			})
			installerPath, err := service.Download(release)
			if err == nil || installerPath != "" {
				t.Fatalf("tampered installer accepted: path=%q err=%v", installerPath, err)
			}
			if !strings.Contains(err.Error(), "检测到官方更新镜像内容或签名不一致，已拒绝安装") {
				t.Fatalf("tampered installer rejection error = %v", err)
			}
			if verifyCalls != 0 {
				t.Fatalf("Authenticode check ran %d times for tampered content", verifyCalls)
			}
			if progress := service.Progress(); progress.State != "failed" {
				t.Fatalf("progress after tamper rejection = %+v", progress)
			}
		})
	}
}

func TestUpdaterNativeResultRetainsFailedInstaller(t *testing.T) {
	for _, name := range []string{"success", "cancel", "exit67", "timeout"} {
		t.Run(name, func(t *testing.T) {
			installer := filepath.Join(t.TempDir(), "安装 % &.exe")
			if e := os.WriteFile(installer, []byte("fixture"), 0600); e != nil {
				t.Fatal(e)
			}
			launched := false
			err := finishUpdate(func() error {
				if name == "timeout" {
					return errors.New("timeout")
				}
				return nil
			}, func() (uint32, error) {
				launched = true
				if name == "cancel" {
					return 0, windows.ERROR_CANCELLED
				}
				if name == "exit67" {
					return 67, nil
				}
				return 0, nil
			}, func() error { return os.Remove(installer) }, func(string) {})
			if name == "success" {
				if err != nil {
					t.Fatal(err)
				}
				if _, e := os.Stat(installer); !os.IsNotExist(e) {
					t.Fatal("successful installer not cleaned")
				}
			} else {
				if err == nil {
					t.Fatal("failure ignored")
				}
				if _, e := os.Stat(installer); e != nil {
					t.Fatal("failed installer lost", e)
				}
			}
			if name == "timeout" && launched {
				t.Fatal("launched before shutdown")
			}
		})
	}
}
func TestUpdaterNativeUnicodeAndLiteralShellCharacters(t *testing.T) {
	dir, e := os.MkdirTemp("", "LinkPilotUpdate-中文 空格 % & ! ")
	if e != nil {
		t.Fatal(e)
	}
	defer os.RemoveAll(dir)
	installer := filepath.Join(dir, "LinkPilot_Setup_2.7.1.exe")
	if e = os.WriteFile(installer, []byte("fixture"), 0600); e != nil {
		t.Fatal(e)
	}
	if _, e = validateDownloadedInstallerPath(installer); e != nil {
		t.Fatal(e)
	}
	ready := filepath.Join(dir, "ready")
	if e = writeUpdateReady(ready, "ready"); e != nil {
		t.Fatal(e)
	}
	b, e := os.ReadFile(ready)
	if e != nil || string(b) != "ready" {
		t.Fatal("bad handshake", e, string(b))
	}
}
func TestUpdateInstallerLaunchInfoRequestsSilentElevatedRun(t *testing.T) {
	installer := filepath.Join(t.TempDir(), `LinkPilot 更新 & 测试.exe`)
	info, err := updateInstallerLaunchInfo(installer)
	if err != nil {
		t.Fatal(err)
	}
	if info.Size != uint32(unsafe.Sizeof(info)) {
		t.Fatalf("ShellExecuteInfo size = %d", info.Size)
	}
	if info.Mask != 0x40|0x100 {
		t.Fatalf("ShellExecuteInfo mask = %#x", info.Mask)
	}
	if got := windows.UTF16PtrToString(info.Verb); got != "runas" {
		t.Fatalf("verb = %q, want runas", got)
	}
	if got := windows.UTF16PtrToString(info.File); got != installer {
		t.Fatalf("file = %q, want %q", got, installer)
	}
	if got := windows.UTF16PtrToString(info.Parameters); got != "/S" {
		t.Fatalf("parameters = %q, want /S", got)
	}
	if got := windows.UTF16PtrToString(info.Directory); got != filepath.Dir(installer) {
		t.Fatalf("directory = %q, want %q", got, filepath.Dir(installer))
	}
	if info.Show != 1 {
		t.Fatalf("show = %d, want SW_SHOWNORMAL", info.Show)
	}
}

func TestUpdatedApplicationNameMatchesInstalledExecutable(t *testing.T) {
	for _, tc := range []struct {
		edition Edition
		want    string
	}{
		{edition: EditionWails, want: "linkpilot.exe"},
		{edition: "", want: "linkpilot.exe"},
		{edition: EditionCPUI, want: "linkpilot-ui.exe"},
		{edition: Edition(" CPUI "), want: "linkpilot-ui.exe"},
	} {
		if got := updatedApplicationName(tc.edition); got != tc.want {
			t.Errorf("updatedApplicationName(%q) = %q, want %q", tc.edition, got, tc.want)
		}
	}
}

func TestInstalledExecutableFromLocationsFindsEditionPayload(t *testing.T) {
	base := t.TempDir()
	wailsLocation := filepath.Join(base, "旧 安装")
	cpuiLocation := filepath.Join(base, "New Apps")
	for _, location := range []string{wailsLocation, cpuiLocation} {
		if err := os.MkdirAll(location, 0o700); err != nil {
			t.Fatal(err)
		}
	}
	wailsExecutable := filepath.Join(wailsLocation, "linkpilot.exe")
	cpuiExecutable := filepath.Join(cpuiLocation, "linkpilot-ui.exe")
	for _, path := range []string{wailsExecutable, cpuiExecutable} {
		if err := os.WriteFile(path, []byte("fixture"), 0o600); err != nil {
			t.Fatal(err)
		}
	}

	missing := filepath.Join(base, "missing")
	got, err := installedExecutableFromLocations(EditionWails, []string{"", "relative\\LinkPilot", `\\server\share\LinkPilot`, missing, wailsLocation})
	if err != nil || got != wailsExecutable {
		t.Fatalf("Wails executable = %q, err=%v", got, err)
	}
	got, err = installedExecutableFromLocations(EditionCPUI, []string{wailsLocation, cpuiLocation})
	if err != nil || got != cpuiExecutable {
		t.Fatalf("CPUI executable = %q, err=%v", got, err)
	}
	// A directory with the executable's name is not a launchable payload.
	directoryPayload := filepath.Join(base, "directory-payload")
	if err := os.MkdirAll(filepath.Join(directoryPayload, "linkpilot.exe"), 0o700); err != nil {
		t.Fatal(err)
	}
	if got, err := installedExecutableFromLocations(EditionWails, []string{directoryPayload}); err == nil || got != "" {
		t.Fatalf("directory payload accepted: %q, err=%v", got, err)
	}
	// CPUI must not fall back to the Wails executable when only Wails is present.
	if got, err := installedExecutableFromLocations(EditionCPUI, []string{wailsLocation}); err == nil || got != "" {
		t.Fatalf("CPUI fell back to Wails executable: %q, err=%v", got, err)
	}
}

func TestVerifyCurrentProcessNotElevatedMatchesToken(t *testing.T) {
	err := verifyCurrentProcessNotElevated()
	if windows.GetCurrentProcessToken().IsElevated() {
		if err == nil {
			t.Fatal("elevated helper was allowed to relaunch the standard application")
		}
	} else if err != nil {
		t.Fatalf("standard helper was rejected: %v", err)
	}
}

func TestUpdaterSerializesInstallAndDownload(t *testing.T) {
	s := NewUpdaterService(func() {})
	s.dataDir = t.TempDir()
	entered := make(chan struct{})
	release := make(chan struct{})
	done := make(chan error, 1)
	s.launchInstaller = func(string, int) error { close(entered); <-release; return nil }
	go func() { done <- s.InstallAndQuit("fixture") }()
	<-entered
	if e := s.InstallAndQuit("fixture"); e == nil {
		t.Error("duplicate installer accepted")
	}
	if _, e := s.Download(ReleaseInfo{}); e == nil {
		t.Error("download during install accepted")
	}
	close(release)
	if e := <-done; e != nil {
		t.Fatal(e)
	}
	if e := s.InstallAndQuit("fixture"); e == nil {
		t.Fatal("repeat accepted after exit was scheduled")
	}
}
