package services

import (
	"crypto/sha256"
	"encoding/hex"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"testing"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/releaseversion"
)

// newerReleaseVersion derives a newer stable version from CurrentVersion so
// the "newer release available" fixture tracks release bumps automatically.
func newerReleaseVersion(t *testing.T, current string) string {
	t.Helper()
	version, err := releaseversion.Parse(strings.TrimPrefix(normalizeTagName(current), "v"))
	if err != nil {
		t.Fatalf("parse CurrentVersion %q: %v", current, err)
	}
	version.Patch++
	version.Stage = ""
	version.Sequence = 0
	return version.String()
}

func cpuiManifest(version string, payload []byte) updateManifest {
	digest := sha256.Sum256(payload)
	tagName := normalizeTagName(version)
	version = strings.TrimPrefix(tagName, "v")
	installerName := expectedInstallerNameForEdition(EditionCPUI, version)
	manifest := updateManifest{
		SchemaVersion: 1,
		Version:       version,
		Name:          "LinkPilot " + version,
		Notes:         "CPUI release notes",
	}
	manifest.Installer.Name = installerName
	manifest.Installer.Size = int64(len(payload))
	manifest.Installer.SHA256 = hex.EncodeToString(digest[:])
	manifest.Installer.URLs = officialInstallerMirrorsForEdition(tagName, installerName, EditionCPUI)
	return manifest
}

func cpuiReleaseFromManifest(t *testing.T, manifest updateManifest) ReleaseInfo {
	t.Helper()
	release, err := releaseFromManifestForEdition(manifest, EditionCPUI)
	if err != nil {
		t.Fatal(err)
	}
	return release
}

func TestEditionParsingAndEnvironment(t *testing.T) {
	for input, want := range map[string]Edition{
		"":        EditionWails,
		"wails":   EditionWails,
		" WAILS ": EditionWails,
		"cpui":    EditionCPUI,
		" CPUI ":  EditionCPUI,
	} {
		got, err := ParseEdition(input)
		if err != nil || got != want {
			t.Fatalf("ParseEdition(%q) = %q, %v; want %q", input, got, err, want)
		}
	}
	if _, err := ParseEdition("inno"); err == nil || !strings.Contains(err.Error(), EditionEnv) {
		t.Fatalf("invalid edition accepted or error lacks env name: %v", err)
	}
	t.Setenv(EditionEnv, "")
	if got, err := EditionFromEnvironment(); err != nil || got != EditionWails {
		t.Fatalf("unset environment = %q, %v", got, err)
	}
	t.Setenv(EditionEnv, "cpui")
	if got, err := EditionFromEnvironment(); err != nil || got != EditionCPUI {
		t.Fatalf("cpui environment = %q, %v", got, err)
	}
	t.Setenv(EditionEnv, "unknown")
	if _, err := EditionFromEnvironment(); err == nil {
		t.Fatal("invalid LINKPILOT_EDITION was accepted")
	}
}

func TestCPUIUpdaterChecksOnlyCPUIChannelAndSelectsCPUIAsset(t *testing.T) {
	manifest, signature := signedManifestJSON(t, cpuiManifest("2.5.8", []byte("cpui-payload")))
	var mu sync.Mutex
	requested := make([]string, 0)
	service := NewUpdaterServiceForEdition(EditionCPUI)
	if service.edition != EditionCPUI {
		t.Fatalf("service edition = %q", service.edition)
	}
	service.manifestPublicKey = testManifestPublicKey()
	service.client = clientFor(func(request *http.Request) *http.Response {
		url := request.URL.String()
		mu.Lock()
		requested = append(requested, url)
		mu.Unlock()
		switch url {
		case githubCPUILatestManifestURL:
			return stringResponse(request, http.StatusOK, manifest)
		case githubCPUILatestManifestURL + ".sig":
			return bytesResponse(request, http.StatusOK, signature)
		case cnbCPUILatestManifestURL:
			return stringResponse(request, http.StatusOK, manifest)
		case cnbCPUILatestManifestURL + ".sig":
			return bytesResponse(request, http.StatusOK, signature)
		default:
			return stringResponse(request, http.StatusNotFound, "")
		}
	})

	result, err := service.Check()
	if err != nil {
		t.Fatal(err)
	}
	if result.Release.TagName != "v2.5.8" ||
		result.Release.InstallerName != "LinkPilot-Setup-2.5.8.exe" {
		t.Fatalf("CPUI check result = %#v", result.Release)
	}
	expectedMirrors := []string{
		cnbDownloadURL + "v2.5.8/LinkPilot-Setup-2.5.8.exe",
		releaseDownloadURL + "v2.5.8/LinkPilot-Setup-2.5.8.exe",
	}
	if len(result.Release.InstallerURLs) != len(expectedMirrors) {
		t.Fatalf("CPUI mirror selection = %#v", result.Release.InstallerURLs)
	}
	for index, expectedMirror := range expectedMirrors {
		if result.Release.InstallerURLs[index] != expectedMirror {
			t.Fatalf("CPUI mirror selection = %#v", result.Release.InstallerURLs)
		}
	}
	requestedCNB, requestedGitHub := false, false
	for _, url := range requested {
		if !strings.Contains(url, "linkpilot-cpui-update-channel") && strings.Contains(url, "linkpilot-update-channel") {
			t.Fatalf("CPUI updater requested Wails channel: %s", url)
		}
		switch {
		case strings.HasPrefix(url, cnbCPUILatestManifestURL):
			requestedCNB = true
		case strings.HasPrefix(url, githubCPUILatestManifestURL):
			requestedGitHub = true
		default:
			t.Fatalf("CPUI updater requested unexpected source: %s", url)
		}
	}
	if !requestedCNB || !requestedGitHub {
		t.Fatalf("CPUI metadata sources requested = %#v", requested)
	}
}

func TestCPUIUpdaterDiscoversCurrentAndNewerGitHubReleases(t *testing.T) {
	newerVersion := newerReleaseVersion(t, CurrentVersion)
	for _, tc := range []struct {
		name      string
		version   string
		available bool
	}{
		{name: "current release discovered from GitHub", version: CurrentVersion, available: false},
		{name: "newer release available from GitHub", version: newerVersion, available: true},
	} {
		t.Run(tc.name, func(t *testing.T) {
			manifest, signature := signedManifestJSON(t, cpuiManifest(tc.version, []byte("payload-"+tc.version)))
			service := NewUpdaterServiceForEdition(EditionCPUI)
			service.manifestPublicKey = testManifestPublicKey()
			var mu sync.Mutex
			requested := make([]string, 0)
			service.client = clientFor(func(request *http.Request) *http.Response {
				url := request.URL.String()
				mu.Lock()
				requested = append(requested, url)
				mu.Unlock()
				switch url {
				case githubCPUILatestManifestURL:
					return stringResponse(request, http.StatusOK, manifest)
				case githubCPUILatestManifestURL + ".sig":
					return bytesResponse(request, http.StatusOK, signature)
				default:
					return stringResponse(request, http.StatusNotFound, "")
				}
			})

			result, err := service.Check()
			if err != nil {
				t.Fatal(err)
			}
			if result.CurrentVersion != CurrentVersion ||
				result.Release.TagName != "v"+tc.version ||
				result.Release.InstallerName != "LinkPilot-Setup-"+tc.version+".exe" ||
				result.Available != tc.available {
				t.Fatalf("CPUI GitHub update result = %#v", result)
			}
			expectedURLs := []string{
				cnbDownloadURL + "v" + tc.version + "/LinkPilot-Setup-" + tc.version + ".exe",
				releaseDownloadURL + "v" + tc.version + "/LinkPilot-Setup-" + tc.version + ".exe",
			}
			if len(result.Release.InstallerURLs) != len(expectedURLs) {
				t.Fatalf("CPUI installer mirrors = %#v", result.Release.InstallerURLs)
			}
			for index, expectedURL := range expectedURLs {
				if result.Release.InstallerURLs[index] != expectedURL {
					t.Fatalf("CPUI installer mirrors = %#v", result.Release.InstallerURLs)
				}
			}
			if len(requested) == 0 {
				t.Fatal("CPUI channel was not queried")
			}
			requestedCNB, requestedGitHub := false, false
			for _, url := range requested {
				switch {
				case strings.HasPrefix(url, cnbCPUILatestManifestURL):
					requestedCNB = true
				case strings.HasPrefix(url, githubCPUILatestManifestURL):
					requestedGitHub = true
				default:
					t.Fatalf("CPUI update check requested unexpected source: %s", url)
				}
			}
			if !requestedCNB || !requestedGitHub {
				t.Fatalf("CPUI metadata sources requested = %#v", requested)
			}
		})
	}
}

func TestCPUIUpdaterPreviewChannelIsEditionScoped(t *testing.T) {
	manifest, signature := signedManifestJSON(t, cpuiManifest("2.7.0-beta.1", []byte("cpui-preview")))
	var mu sync.Mutex
	requested := make([]string, 0)
	service := NewUpdaterServiceForEdition(EditionCPUI)
	service.manifestPublicKey = testManifestPublicKey()
	service.client = clientFor(func(request *http.Request) *http.Response {
		url := request.URL.String()
		mu.Lock()
		requested = append(requested, url)
		mu.Unlock()
		switch url {
		case githubCPUIPreviewManifestURL:
			return stringResponse(request, http.StatusOK, manifest)
		case githubCPUIPreviewManifestURL + ".sig":
			return bytesResponse(request, http.StatusOK, signature)
		default:
			return stringResponse(request, http.StatusNotFound, "")
		}
	})

	result, err := service.checkVersion("2.6.0", "preview")
	if err != nil {
		t.Fatal(err)
	}
	if !result.Available || result.Release.TagName != "v2.7.0-beta.1" ||
		result.Release.InstallerName != "LinkPilot-Setup-2.7.0-beta.1.exe" {
		t.Fatalf("CPUI preview result = %#v", result)
	}
	foundPreview := false
	for _, url := range requested {
		if !strings.Contains(url, "linkpilot-cpui-update-channel") && strings.Contains(url, "linkpilot-update-channel") {
			t.Fatalf("CPUI preview requested Wails channel: %s", url)
		}
		switch {
		case strings.HasPrefix(url, cnbCPUILatestManifestURL),
			strings.HasPrefix(url, githubCPUILatestManifestURL):
		case strings.HasPrefix(url, cnbCPUIPreviewManifestURL),
			strings.HasPrefix(url, githubCPUIPreviewManifestURL):
			foundPreview = true
		default:
			t.Fatalf("CPUI preview requested unexpected source: %s", url)
		}
	}
	if !foundPreview {
		t.Fatalf("CPUI preview channel was not queried: %#v", requested)
	}
}

func TestCPUIUpdaterRejectsStablePrereleaseAndWailsAssets(t *testing.T) {
	// A prerelease in the CPUI stable channel is rejected just like Wails.
	prerelease, prereleaseSig := signedManifestJSON(t, cpuiManifest("2.7.0-beta.1", []byte("cpui")))
	stable := NewUpdaterServiceForEdition(EditionCPUI)
	stable.manifestPublicKey = testManifestPublicKey()
	stable.client = clientFor(func(request *http.Request) *http.Response {
		switch request.URL.String() {
		case githubCPUILatestManifestURL:
			return stringResponse(request, http.StatusOK, prerelease)
		case githubCPUILatestManifestURL + ".sig":
			return bytesResponse(request, http.StatusOK, prereleaseSig)
		default:
			return stringResponse(request, http.StatusNotFound, "")
		}
	})
	if _, err := stable.Check(); err == nil || !strings.Contains(err.Error(), "预发布") {
		t.Fatalf("CPUI stable channel accepted prerelease: %v", err)
	}

	// A Wails asset signed and served on the CPUI channel is rejected with a
	// CPUI-specific expected asset name.
	wailsManifest, wailsSig := signedManifestJSON(t, testManifest("2.5.8", []byte("wails")))
	cpuiService := NewUpdaterServiceForEdition(EditionCPUI)
	cpuiService.manifestPublicKey = testManifestPublicKey()
	cpuiService.client = clientFor(func(request *http.Request) *http.Response {
		switch request.URL.String() {
		case githubCPUILatestManifestURL:
			return stringResponse(request, http.StatusOK, wailsManifest)
		case githubCPUILatestManifestURL + ".sig":
			return bytesResponse(request, http.StatusOK, wailsSig)
		default:
			return stringResponse(request, http.StatusNotFound, "")
		}
	})
	_, err := cpuiService.Check()
	if err == nil || !strings.Contains(err.Error(), "LinkPilot-Setup-2.5.8.exe") {
		t.Fatalf("CPUI channel accepted Wails manifest or lost CPUI name hint: %v", err)
	}

	// The reverse direction: Wails keeps its historical channel and asset, and
	// never accepts the CPUI channel or asset.
	wailsService := NewUpdaterService()
	wailsService.manifestPublicKey = testManifestPublicKey()
	serviceFor := func(manifestBody string, signature []byte) *UpdaterService {
		wailsService.client = clientFor(func(request *http.Request) *http.Response {
			switch request.URL.String() {
			case githubLatestManifestURL:
				return stringResponse(request, http.StatusOK, manifestBody)
			case githubLatestManifestURL + ".sig":
				return bytesResponse(request, http.StatusOK, signature)
			default:
				return stringResponse(request, http.StatusNotFound, "")
			}
		})
		return wailsService
	}
	result, err := serviceFor(wailsManifest, wailsSig).Check()
	if err != nil || result.Release.InstallerName != "LinkPilot_Setup_2.5.8.exe" {
		t.Fatalf("Wails channel normal manifest regression: %#v %v", result, err)
	}
	cpuiPayload := []byte("cpui")
	cpuiJSON, cpuiSig := signedManifestJSON(t, cpuiManifest("2.5.8", cpuiPayload))
	if _, err := serviceFor(cpuiJSON, cpuiSig).Check(); err == nil {
		t.Fatal("Wails channel accepted CPUI manifest")
	}
}

func TestEditionMetadataAndMirrorValidationAreDisjoint(t *testing.T) {
	for _, url := range []string{
		githubCPUILatestManifestURL,
		githubCPUILatestManifestURL + ".sig",
		githubCPUIPreviewManifestURL,
		githubCPUIPreviewManifestURL + ".sig",
		cnbCPUILatestManifestURL,
		cnbCPUILatestManifestURL + ".sig",
		cnbCPUIPreviewManifestURL,
		cnbCPUIPreviewManifestURL + ".sig",
	} {
		if err := validateUpdateMetadataURLForEdition(url, EditionCPUI); err != nil {
			t.Fatalf("CPUI metadata URL rejected: %s: %v", url, err)
		}
		if err := validateUpdateMetadataURL(url); err == nil {
			t.Fatalf("Wails accepted CPUI metadata URL: %s", url)
		}
	}
	for _, url := range []string{
		cnbLatestManifestURL,
		cnbPreviewManifestURL,
		githubLatestManifestURL,
		githubPreviewManifestURL,
		"https://raw.githubusercontent.com/LONGHEIHEI/LinkPilot/update-channel/latest.json",
		"https://cnb.cool/LONGHEIHEI/LinkPilot/-/git/raw/update-channel/latest.json",
		"https://raw.githubusercontent.com/LONGHEIHEI/LinkPilot/cpui-update-channel/latest.json",
		"https://cnb.cool/LONGHEIHEI/LinkPilot/-/git/raw/cpui-update-channel/latest.json",
		"https://raw.githubusercontent.com/Hypostasis-Cat/HypoMux/cpui-update-channel/latest.json",
		"https://cnb.cool/Hypostasis-Cat/HypoMux/-/git/raw/cpui-update-channel/latest.json",
	} {
		if err := validateUpdateMetadataURLForEdition(url, EditionCPUI); err == nil {
			t.Fatalf("CPUI accepted Wails or pre-rename metadata URL: %s", url)
		}
	}
	for _, url := range []string{
		releaseDownloadURL + "v2.5.8/LinkPilot-Setup-2.5.8.exe",
		cnbDownloadURL + "v2.5.8/LinkPilot-Setup-2.5.8.exe",
	} {
		if err := validateInstallerMirrorURLForEdition(url, "v2.5.8", "LinkPilot-Setup-2.5.8.exe", EditionCPUI); err != nil {
			t.Fatalf("CPUI mirror rejected: %s: %v", url, err)
		}
		if err := validateInstallerMirrorURLForEdition(url, "v2.5.8", "LinkPilot-Setup-2.5.8.exe", EditionWails); err == nil {
			t.Fatalf("Wails accepted CPUI mirror: %s", url)
		}
	}
	wailsURL := releaseDownloadURL + "v2.5.8/LinkPilot_Setup_2.5.8.exe"
	if err := validateInstallerMirrorURLForEdition(wailsURL, "v2.5.8", "LinkPilot_Setup_2.5.8.exe", EditionCPUI); err == nil {
		t.Fatal("CPUI accepted Wails mirror")
	}
	cnbWailsURL := cnbDownloadURL + "v2.5.8/LinkPilot_Setup_2.5.8.exe"
	if err := validateInstallerMirrorURLForEdition(cnbWailsURL, "v2.5.8", "LinkPilot_Setup_2.5.8.exe", EditionCPUI); err == nil {
		t.Fatal("CPUI accepted CNB Wails mirror")
	}
	for _, legacy := range []string{
		"LinkPilot-CPUI-Setup-2.5.8.exe",
		"HypoMux-CPUI-Setup-2.5.8.exe",
		"cpui-2.5.8.exe",
	} {
		for _, url := range []string{
			cnbDownloadURL + "v2.5.8/" + legacy,
			releaseDownloadURL + "v2.5.8/" + legacy,
		} {
			if err := validateInstallerMirrorURLForEdition(url, "v2.5.8", legacy, EditionCPUI); err == nil {
				t.Fatalf("CPUI accepted pre-rename CPUI asset: %s", url)
			}
		}
	}
	if err := validateInstallerMirrorURLForEdition(
		"https://cnb.cool/Hypostasis-Cat/HypoMux/-/releases/download/v2.5.8/LinkPilot-Setup-2.5.8.exe",
		"v2.5.8", "LinkPilot-Setup-2.5.8.exe", EditionCPUI,
	); err == nil {
		t.Fatal("CPUI accepted pre-rename repository mirror")
	}
	if err := validateUpdateMetadataURLForEdition(cnbCPUILatestManifestURL, EditionWails); err == nil {
		t.Fatal("Wails accepted CPUI metadata URL")
	}
}

func TestCPUIManifestRequiresExactCPUIAssetName(t *testing.T) {
	valid := cpuiManifest("2.5.8", []byte("cpui"))
	if _, err := releaseFromManifestForEdition(valid, EditionCPUI); err != nil {
		t.Fatalf("valid CPUI manifest rejected: %v", err)
	}
	if _, err := releaseFromManifestForEdition(valid, EditionWails); err == nil {
		t.Fatal("Wails accepted CPUI manifest")
	}
	wails := testManifest("2.5.8", []byte("cpui"))
	_, err := releaseFromManifestForEdition(wails, EditionCPUI)
	if err == nil || !strings.Contains(err.Error(), "LinkPilot-Setup-2.5.8.exe") {
		t.Fatalf("CPUI manifest missing asset name error: %v", err)
	}
	cases := map[string]func(*updateManifest){
		"missing installer name": func(value *updateManifest) { value.Installer.Name = "" },
		"wrong version name":     func(value *updateManifest) { value.Installer.Name = "LinkPilot-Setup-2.5.9.exe" },
		"wails name":             func(value *updateManifest) { value.Installer.Name = "LinkPilot_Setup_2.5.8.exe" },
		"legacy cpui name":       func(value *updateManifest) { value.Installer.Name = "HypoMux-CPUI-Setup-2.5.8.exe" },
		"old cpui name":          func(value *updateManifest) { value.Installer.Name = "LinkPilot-CPUI-Setup-2.5.8.exe" },
		"wails urls": func(value *updateManifest) {
			value.Installer.URLs = []string{releaseDownloadURL + "v2.5.8/LinkPilot_Setup_2.5.8.exe"}
		},
		"prerelease malformed": func(value *updateManifest) {
			value.Version = "2.5.8-beta"
			value.Installer.Name = "LinkPilot-Setup-2.5.8-beta.exe"
		},
	}
	for name, mutate := range cases {
		t.Run(name, func(t *testing.T) {
			candidate := valid
			candidate.Installer.URLs = append([]string(nil), valid.Installer.URLs...)
			mutate(&candidate)
			if _, err := releaseFromManifestForEdition(candidate, EditionCPUI); err == nil {
				t.Fatal("invalid CPUI manifest was accepted")
			}
		})
	}
	wailsRelease := ReleaseInfo{
		TagName:         "v2.5.8",
		InstallerName:   "LinkPilot_Setup_2.5.8.exe",
		InstallerSize:   1,
		InstallerDigest: "sha256:" + strings.Repeat("a", 64),
		InstallerURLs:   []string{releaseDownloadURL + "v2.5.8/LinkPilot_Setup_2.5.8.exe"},
	}
	if err := validateReleaseInfoForEdition(wailsRelease, EditionCPUI); err == nil {
		t.Fatal("CPUI accepted Wails release info")
	}
	cpuiRelease := cpuiReleaseFromManifest(t, valid)
	if err := validateReleaseInfoForEdition(cpuiRelease, EditionWails); err == nil {
		t.Fatal("Wails accepted CPUI release info")
	}
}

func TestCPUIUpdaterDownloadUsesOnlyCPUIInstallerAndVerifiesDigest(t *testing.T) {
	payload := []byte("cpui-signed-installer-placeholder")
	release := cpuiReleaseFromManifest(t, cpuiManifest("2.5.8", payload))
	if !strings.HasSuffix(release.InstallerURLs[0], "/LinkPilot-Setup-2.5.8.exe") {
		t.Fatalf("CPUI release mirrors = %#v", release.InstallerURLs)
	}
	var mu sync.Mutex
	requested := make([]string, 0)
	service := NewUpdaterServiceForEdition(EditionCPUI)
	isolateUpdater(t, service)
	service.verifyInstaller = func(string) error { return nil }
	service.client = clientFor(func(request *http.Request) *http.Response {
		mu.Lock()
		requested = append(requested, request.URL.String())
		mu.Unlock()
		if request.URL.String() == release.InstallerURLs[0] {
			return bytesResponse(request, http.StatusOK, payload)
		}
		return stringResponse(request, http.StatusBadGateway, "")
	})
	installerPath, err := service.Download(release)
	if err != nil {
		t.Fatal(err)
	}
	defer os.RemoveAll(filepath.Dir(installerPath))
	if filepath.Base(installerPath) != "LinkPilot-Setup-2.5.8.exe" {
		t.Fatalf("downloaded asset = %s", installerPath)
	}
	if progress := service.Progress(); progress.State != "ready" {
		t.Fatalf("progress = %+v", progress)
	}
	contents, err := os.ReadFile(installerPath)
	if err != nil || string(contents) != string(payload) {
		t.Fatalf("downloaded contents = %q err=%v", contents, err)
	}
	if len(requested) != 1 || requested[0] != release.InstallerURLs[0] {
		t.Fatalf("CPUI download requests = %#v", requested)
	}
}

func TestCPUIUpdaterDigestAndDownloadFailuresAreFailClosed(t *testing.T) {
	payload := []byte("cpui-expected-payload")
	release := cpuiReleaseFromManifest(t, cpuiManifest("2.5.8", payload))

	t.Run("sha256 mismatch", func(t *testing.T) {
		service := NewUpdaterServiceForEdition(EditionCPUI)
		isolateUpdater(t, service)
		verifyCalls := 0
		service.verifyInstaller = func(string) error { verifyCalls++; return nil }
		service.client = clientFor(func(request *http.Request) *http.Response {
			return bytesResponse(request, http.StatusOK, []byte("tampered-cpui-payload"))
		})
		path, err := service.Download(release)
		if err == nil || path != "" {
			t.Fatalf("digest mismatch accepted: path=%q err=%v", path, err)
		}
		if verifyCalls != 0 {
			t.Fatalf("signature verification ran %d times for tampered payload", verifyCalls)
		}
		if progress := service.Progress(); progress.State != "failed" {
			t.Fatalf("progress after digest failure = %+v", progress)
		}
	})

	t.Run("all mirrors unavailable", func(t *testing.T) {
		service := NewUpdaterServiceForEdition(EditionCPUI)
		isolateUpdater(t, service)
		service.verifyInstaller = func(string) error { return nil }
		attempts := 0
		service.client = clientFor(func(request *http.Request) *http.Response {
			attempts++
			return stringResponse(request, http.StatusServiceUnavailable, "")
		})
		path, err := service.Download(release)
		if err == nil || path != "" {
			t.Fatalf("all-mirror failure returned path=%q err=%v", path, err)
		}
		if attempts != len(release.InstallerURLs) {
			t.Fatalf("mirror attempts = %d, want %d", attempts, len(release.InstallerURLs))
		}
	})

	t.Run("wails release rejected before network", func(t *testing.T) {
		wailsRelease := testRelease("2.5.8", payload)
		service := NewUpdaterServiceForEdition(EditionCPUI)
		isolateUpdater(t, service)
		requests := 0
		service.client = clientFor(func(request *http.Request) *http.Response {
			requests++
			return stringResponse(request, http.StatusOK, "")
		})
		path, err := service.Download(wailsRelease)
		if err == nil || path != "" {
			t.Fatalf("CPUI downloaded Wails release: path=%q err=%v", path, err)
		}
		if err == nil || !strings.Contains(err.Error(), "LinkPilot-Setup-2.5.8.exe") {
			t.Fatalf("CPUI rejection lost expected asset name: %v", err)
		}
		if requests != 0 {
			t.Fatalf("made %d network requests before edition validation", requests)
		}
	})
}
