package services

import (
	"context"
	"crypto/ed25519"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"testing"
	"time"
)

func TestInstallAndQuitUsesLifecycleCallbackAfterLauncherStarts(t *testing.T) {
	quitCalled := false
	service := NewUpdaterService(func() { quitCalled = true })
	service.dataDir = t.TempDir()
	launchCalled := false
	service.launchInstaller = func(path string, processID int) error {
		launchCalled = true
		if path != "installer.exe" || processID <= 0 {
			t.Fatalf("unexpected launcher arguments: path=%q pid=%d", path, processID)
		}
		return nil
	}

	if err := service.InstallAndQuit("installer.exe"); err != nil {
		t.Fatal(err)
	}
	if !launchCalled || !quitCalled {
		t.Fatalf("launch=%t quit=%t", launchCalled, quitCalled)
	}
	if progress := service.Progress(); progress.State != "installing" {
		t.Fatalf("progress = %#v", progress)
	}
}

func TestInstallAndQuitDoesNotQuitWhenLauncherFails(t *testing.T) {
	quitCalled := false
	service := NewUpdaterService(func() { quitCalled = true })
	service.dataDir = t.TempDir()
	service.launchInstaller = func(string, int) error { return errors.New("launcher failed") }

	if err := service.InstallAndQuit("installer.exe"); err == nil {
		t.Fatal("launcher failure was ignored")
	}
	if quitCalled {
		t.Fatal("application quit after launcher failure")
	}
	if progress := service.Progress(); progress.State != "failed" {
		t.Fatalf("progress = %#v", progress)
	}
}

func TestInstallAndQuitRequiresLifecycleCallback(t *testing.T) {
	service := NewUpdaterService()
	service.dataDir = t.TempDir()
	service.launchInstaller = func(string, int) error {
		t.Fatal("launcher should not run without lifecycle callback")
		return nil
	}

	if err := service.InstallAndQuit("installer.exe"); err == nil {
		t.Fatal("missing lifecycle callback was accepted")
	}
}

func TestUpdaterVersionComparison(t *testing.T) {
	cases := []struct {
		candidate string
		current   string
		newer     bool
	}{
		{"v2.1.1", "2.1.0", true},
		{"2.2.0", "2.1.9", true},
		{"v2.1.0", "2.1.0", false},
		{"v2.0.9", "2.1.0", false},
		{"latest", "2.1.0", false},
	}
	for _, item := range cases {
		if actual := isNewerVersion(item.candidate, item.current); actual != item.newer {
			t.Fatalf("isNewerVersion(%q, %q) = %v", item.candidate, item.current, actual)
		}
	}
}

func TestUpdaterAcceptsOnlyExactOfficialInstallerURLs(t *testing.T) {
	const tagName = "v2.5.8"
	const installerName = "LinkPilot_Setup_2.5.8.exe"
	for _, value := range []string{
		"http://github.com/LONGHEIHEI/LinkPilot/releases/download/v2.5.8/" + installerName,
		"https://user@github.com/LONGHEIHEI/LinkPilot/releases/download/v2.5.8/" + installerName,
		"https://github.com.example.invalid/LONGHEIHEI/LinkPilot/releases/download/v2.5.8/" + installerName,
		"https://github.com:443/LONGHEIHEI/LinkPilot/releases/download/v2.5.8/" + installerName,
		"https://github.com/LONGHEIHEI/LinkPilot/releases/download/v2.5.8/" + installerName + "?download=1",
		"https://github.com/LONGHEIHEI/LinkPilot/releases/download/v2.5.8/" + installerName + "#fragment",
		"https://github.com/LONGHEIHEI/LinkPilot/releases/download/v2.5.8/%48ypoMux_Setup_2.5.8.exe",
		"https://github.com/LONGHEIHEI/LinkPilot/releases/download/v2.5.8/HypoMux_Setup_2.5.8.exe",
		"https://github.com/Hypostasis-Cat/HypoMux/releases/download/v2.5.8/" + installerName,
		"https://cnb.cool/Hypostasis-Cat/HypoMux/-/releases/download/v2.5.8/" + installerName,
		"https://github.com/LONGHEIHEI/LinkPilot/releases/download/v2.5.8/../v2.5.8/" + installerName,
		"https://github.com/LONGHEIHEI/LinkPilot/releases/download/v2.5.9/" + installerName,
		"https://github.com/another/repository/releases/download/v2.5.8/" + installerName,
		"https://cnb.cool/another/repository/-/releases/download/v2.5.8/" + installerName,
		githubLatestManifestURL,
		githubLatestManifestURL + ".sig",
		cnbLatestManifestURL,
		cnbLatestManifestURL + ".sig",
	} {
		if validateInstallerMirrorURL(value, tagName, installerName) == nil {
			t.Fatalf("unsafe installer URL was accepted: %s", value)
		}
	}
	for _, value := range officialInstallerMirrors(tagName, installerName) {
		if err := validateInstallerMirrorURL(value, tagName, installerName); err != nil {
			t.Fatalf("official installer URL rejected: %s: %v", value, err)
		}
	}
}

func TestUpdaterAcceptsOnlyExactSignedUpdateChannelURLs(t *testing.T) {
	for _, value := range []string{
		githubLatestManifestURL,
		githubLatestManifestURL + ".sig",
		cnbLatestManifestURL,
		cnbLatestManifestURL + ".sig",
	} {
		if err := validateUpdateMetadataURL(value); err != nil {
			t.Fatalf("official metadata URL rejected: %s: %v", value, err)
		}
	}
	for _, value := range []string{
		cnbCPUILatestManifestURL,
		cnbCPUILatestManifestURL + ".sig",
		"http://raw.githubusercontent.com/LONGHEIHEI/LinkPilot/linkpilot-update-channel/latest.json",
		"https://user@raw.githubusercontent.com/LONGHEIHEI/LinkPilot/linkpilot-update-channel/latest.json",
		"https://raw.githubusercontent.com.example.invalid/LONGHEIHEI/LinkPilot/linkpilot-update-channel/latest.json",
		"https://raw.githubusercontent.com:443/LONGHEIHEI/LinkPilot/linkpilot-update-channel/latest.json",
		githubLatestManifestURL + "?cache=off",
		githubLatestManifestURL + "#fragment",
		"https://raw.githubusercontent.com/LONGHEIHEI/LinkPilot/main/latest.json",
		"https://raw.githubusercontent.com/LONGHEIHEI/LinkPilot/update-channel/latest.json",
		"https://raw.githubusercontent.com/LONGHEIHEI/LinkPilot/update-channel-preview/latest.json",
		"https://cnb.cool/LONGHEIHEI/LinkPilot/-/git/raw/main/latest.json",
		"https://cnb.cool/LONGHEIHEI/LinkPilot/-/git/raw/update-channel/latest.json",
		"https://raw.githubusercontent.com/Hypostasis-Cat/HypoMux/linkpilot-update-channel/latest.json",
		"https://cnb.cool/Hypostasis-Cat/HypoMux/-/git/raw/linkpilot-update-channel/latest.json",
		"https://cnb.cool/another/repository/-/git/raw/linkpilot-update-channel/latest.json",
		releaseDownloadURL + "v2.5.8/LinkPilot_Setup_2.5.8.exe",
	} {
		if validateUpdateMetadataURL(value) == nil {
			t.Fatalf("unsafe metadata URL was accepted: %s", value)
		}
	}
}

func TestUpdaterCNBChannelIsEnabledByDefault(t *testing.T) {
	if !cnbUpdateChannelEnabled {
		t.Fatal("CNB update channel must be enabled by default")
	}
	for _, edition := range []Edition{EditionWails, EditionCPUI} {
		for _, channel := range []string{"stable", "preview"} {
			urls := manifestURLsForEdition(edition, channel)
			cnbCount, githubCount := 0, 0
			for _, manifestURL := range urls {
				if strings.HasPrefix(manifestURL, cnbRepositoryURL) {
					cnbCount++
				} else if strings.HasPrefix(manifestURL, "https://raw.githubusercontent.com/") {
					githubCount++
				} else {
					t.Fatalf("%s/%s manifest URL is unexpected: %s", edition, channel, manifestURL)
				}
			}
			wantCNB, wantGitHub := 2, 2
			if channel == "stable" {
				wantCNB, wantGitHub = 1, 1
			}
			if cnbCount != wantCNB || githubCount != wantGitHub {
				t.Fatalf("%s/%s manifest URLs = %#v", edition, channel, urls)
			}
			if !strings.HasPrefix(urls[0], cnbRepositoryURL) {
				t.Fatalf("%s/%s CNB manifest is not preferred: %#v", edition, channel, urls)
			}
		}
	}
	if mirrors := officialInstallerMirrors("v2.5.8", "LinkPilot_Setup_2.5.8.exe"); len(mirrors) != 2 ||
		mirrors[0] != cnbDownloadURL+"v2.5.8/LinkPilot_Setup_2.5.8.exe" ||
		mirrors[1] != releaseDownloadURL+"v2.5.8/LinkPilot_Setup_2.5.8.exe" {
		t.Fatalf("Wails installer mirrors = %#v", mirrors)
	}
	if mirrors := officialInstallerMirrorsForEdition("v2.5.8", "LinkPilot-Setup-2.5.8.exe", EditionCPUI); len(mirrors) != 2 ||
		mirrors[0] != cnbDownloadURL+"v2.5.8/LinkPilot-Setup-2.5.8.exe" ||
		mirrors[1] != releaseDownloadURL+"v2.5.8/LinkPilot-Setup-2.5.8.exe" {
		t.Fatalf("CPUI installer mirrors = %#v", mirrors)
	}
}

func TestManifestRequiresSchemaDigestAndExactInstallerMetadata(t *testing.T) {
	valid := testManifest("2.5.8", []byte("payload"))
	if _, err := releaseFromManifest(valid); err != nil {
		t.Fatalf("valid manifest rejected: %v", err)
	}

	cases := map[string]func(*updateManifest){
		"missing schema": func(value *updateManifest) { value.SchemaVersion = 0 },
		"missing digest": func(value *updateManifest) { value.Installer.SHA256 = "" },
		"short digest":   func(value *updateManifest) { value.Installer.SHA256 = strings.Repeat("a", 63) },
		"wrong name":     func(value *updateManifest) { value.Installer.Name = "LinkPilot_Setup_2.5.9.exe" },
		"legacy name":    func(value *updateManifest) { value.Installer.Name = "HypoMux_Setup_2.5.8.exe" },
		"zero size":      func(value *updateManifest) { value.Installer.Size = 0 },
		"no mirrors":     func(value *updateManifest) { value.Installer.URLs = nil },
		"unknown mirror": func(value *updateManifest) {
			value.Installer.URLs = []string{"https://downloads.example.invalid/v2.5.8/LinkPilot_Setup_2.5.8.exe"}
		},
	}
	cnbOnly := valid
	cnbOnly.Installer.URLs = []string{cnbDownloadURL + "v2.5.8/LinkPilot_Setup_2.5.8.exe"}
	if release, err := releaseFromManifest(cnbOnly); err != nil {
		t.Fatalf("CNB-only manifest rejected: %v", err)
	} else if len(release.InstallerURLs) != 1 || release.InstallerURLs[0] != cnbOnly.Installer.URLs[0] {
		t.Fatalf("CNB-only manifest mirrors = %#v", release.InstallerURLs)
	}
	for name, mutate := range cases {
		t.Run(name, func(t *testing.T) {
			candidate := valid
			candidate.Installer.URLs = append([]string(nil), valid.Installer.URLs...)
			mutate(&candidate)
			if _, err := releaseFromManifest(candidate); err == nil {
				t.Fatal("invalid manifest was accepted")
			}
		})
	}
}

func TestManifestPrefersCNBMirrorWhenCNBEnabled(t *testing.T) {
	manifest := testManifest("2.5.8", []byte("payload"))
	githubURL := releaseDownloadURL + "v2.5.8/LinkPilot_Setup_2.5.8.exe"
	cnbURL := cnbDownloadURL + "v2.5.8/LinkPilot_Setup_2.5.8.exe"
	manifest.Installer.URLs = []string{githubURL, cnbURL}
	release, err := releaseFromManifest(manifest)
	if err != nil {
		t.Fatalf("mixed manifest rejected: %v", err)
	}
	if len(release.InstallerURLs) != 2 || release.InstallerURLs[0] != cnbURL || release.InstallerURLs[1] != githubURL {
		t.Fatalf("CNB mirror was not preferred: %#v", release.InstallerURLs)
	}
	if before := manifest.Installer.URLs; len(before) != 2 || before[0] != githubURL || before[1] != cnbURL {
		t.Fatalf("manifest URLs were mutated: %#v", before)
	}
}

func TestUpdaterChoosesNewestMetadataSource(t *testing.T) {
	stableVersion := strings.SplitN(CurrentVersion, "-", 2)[0]
	major, err := strconv.Atoi(strings.Split(CurrentVersion, ".")[0])
	if err != nil {
		t.Fatal(err)
	}
	olderVersion := "0.0.1"
	if major > 0 {
		olderVersion = fmt.Sprintf("%d.0.0", major-1)
	}
	for _, candidate := range []struct {
		version   string
		available bool
	}{
		{fmt.Sprintf("%d.0.0", major+1), true},
		{stableVersion, isNewerVersion(stableVersion, CurrentVersion)},
		{olderVersion, false},
	} {
		t.Run(candidate.version, func(t *testing.T) {
			githubManifest, githubSignature := signedManifestJSON(t, testManifest(candidate.version, []byte("new")))
			cnbManifest, cnbSignature := signedManifestJSON(t, testManifest("0.0.0", []byte("old")))
			service := NewUpdaterService()
			service.manifestPublicKey = testManifestPublicKey()
			var mu sync.Mutex
			requested := make([]string, 0)
			service.client = clientFor(func(request *http.Request) *http.Response {
				mu.Lock()
				requested = append(requested, request.URL.String())
				mu.Unlock()
				switch request.URL.String() {
				case githubLatestManifestURL:
					return stringResponse(request, http.StatusOK, githubManifest)
				case githubLatestManifestURL + ".sig":
					return bytesResponse(request, http.StatusOK, githubSignature)
				case cnbLatestManifestURL:
					return stringResponse(request, http.StatusOK, cnbManifest)
				case cnbLatestManifestURL + ".sig":
					return bytesResponse(request, http.StatusOK, cnbSignature)
				default:
					return stringResponse(request, http.StatusServiceUnavailable, "")
				}
			})

			result, err := service.Check()
			if err != nil {
				t.Fatal(err)
			}
			if result.Available != candidate.available || result.Release.TagName != "v"+candidate.version {
				t.Fatalf("newest update result = %#v", result)
			}
			requestedCNB, requestedGitHub := false, false
			for _, requestedURL := range requested {
				if strings.HasPrefix(requestedURL, cnbLatestManifestURL) {
					requestedCNB = true
				}
				if strings.HasPrefix(requestedURL, githubLatestManifestURL) {
					requestedGitHub = true
				}
			}
			if !requestedCNB || !requestedGitHub {
				t.Fatalf("metadata sources requested = %#v", requested)
			}
		})
	}
}

func TestUpdaterRejectsConflictingMetadataForSameVersion(t *testing.T) {
	left := releaseFromTestManifest(t, testManifest("2.5.8", []byte("left")))
	right := releaseFromTestManifest(t, testManifest("2.5.8", []byte("right")))
	if _, err := selectLatestRelease([]ReleaseInfo{left, right}); err == nil {
		t.Fatal("conflicting metadata for one version was accepted")
	}
}

func TestUpdaterRejectsNonInstallerMetadataConflictForSameVersion(t *testing.T) {
	left := releaseFromTestManifest(t, testManifest("2.5.8", []byte("payload")))
	right := left
	right.Notes = "different signed release notes"
	if _, err := selectLatestRelease([]ReleaseInfo{left, right}); err == nil {
		t.Fatal("conflicting non-installer metadata for one version was accepted")
	}
}

func TestUpdaterUsesCNBManifestWhenGitHubMetadataIsUnavailable(t *testing.T) {
	manifest, signature := signedManifestJSON(t, testManifest("2.5.8", []byte("payload")))
	service := NewUpdaterService()
	service.manifestPublicKey = testManifestPublicKey()
	var mu sync.Mutex
	requested := make([]string, 0)
	service.client = clientFor(func(request *http.Request) *http.Response {
		mu.Lock()
		requested = append(requested, request.URL.String())
		mu.Unlock()
		switch request.URL.String() {
		case cnbLatestManifestURL:
			return stringResponse(request, http.StatusOK, manifest)
		case cnbLatestManifestURL + ".sig":
			return bytesResponse(request, http.StatusOK, signature)
		}
		return stringResponse(request, http.StatusServiceUnavailable, "")
	})

	result, err := service.Check()
	if err != nil {
		t.Fatal(err)
	}
	if result.Release.TagName != "v2.5.8" {
		t.Fatalf("CNB fallback result = %#v", result.Release)
	}
	requestedCNB := false
	for _, requestedURL := range requested {
		if strings.HasPrefix(requestedURL, cnbLatestManifestURL) {
			requestedCNB = true
		} else if !strings.HasPrefix(requestedURL, githubLatestManifestURL) {
			t.Fatalf("unexpected update source requested: %s", requestedURL)
		}
	}
	if !requestedCNB {
		t.Fatalf("CNB channel was not requested: %#v", requested)
	}
}

func TestUpdaterUsesGitHubManifestWhenCNBMetadataIsUnavailable(t *testing.T) {
	manifest, signature := signedManifestJSON(t, testManifest("2.5.8", []byte("payload")))
	service := NewUpdaterService()
	service.manifestPublicKey = testManifestPublicKey()
	var mu sync.Mutex
	requested := make([]string, 0)
	service.client = clientFor(func(request *http.Request) *http.Response {
		mu.Lock()
		requested = append(requested, request.URL.String())
		mu.Unlock()
		switch request.URL.String() {
		case githubLatestManifestURL:
			return stringResponse(request, http.StatusOK, manifest)
		case githubLatestManifestURL + ".sig":
			return bytesResponse(request, http.StatusOK, signature)
		default:
			return stringResponse(request, http.StatusServiceUnavailable, "")
		}
	})

	result, err := service.Check()
	if err != nil {
		t.Fatal(err)
	}
	if result.Release.TagName != "v2.5.8" {
		t.Fatalf("GitHub fallback result = %#v", result.Release)
	}
	requestedCNB, requestedGitHub := false, false
	for _, requestedURL := range requested {
		if strings.HasPrefix(requestedURL, cnbLatestManifestURL) {
			requestedCNB = true
		}
		if strings.HasPrefix(requestedURL, githubLatestManifestURL) {
			requestedGitHub = true
		}
	}
	if !requestedCNB || !requestedGitHub {
		t.Fatalf("metadata sources requested = %#v", requested)
	}
}

func TestUpdaterFailsClosedWhenGitHubChannelsConflictForSameVersion(t *testing.T) {
	stableManifest, stableSignature := signedManifestJSON(t, testManifest("2.5.8", []byte("stable")))
	previewManifest, previewSignature := signedManifestJSON(t, testManifest("2.5.8", []byte("preview")))
	service := NewUpdaterService()
	service.manifestPublicKey = testManifestPublicKey()
	service.client = clientFor(func(request *http.Request) *http.Response {
		switch request.URL.String() {
		case githubLatestManifestURL:
			return stringResponse(request, http.StatusOK, stableManifest)
		case githubLatestManifestURL + ".sig":
			return bytesResponse(request, http.StatusOK, stableSignature)
		case githubPreviewManifestURL:
			return stringResponse(request, http.StatusOK, previewManifest)
		case githubPreviewManifestURL + ".sig":
			return bytesResponse(request, http.StatusOK, previewSignature)
		default:
			return stringResponse(request, http.StatusNotFound, "")
		}
	})

	if result, err := service.checkVersion("2.5.7", "preview"); err == nil {
		t.Fatalf("conflicting signed GitHub channels were accepted: %#v", result)
	}
}

func TestUpdaterFailsOnConflictingCNBChannelMetadata(t *testing.T) {
	githubManifest, githubSignature := signedManifestJSON(t, testManifest("2.5.8", []byte("github")))
	cnbManifest, cnbSignature := signedManifestJSON(t, testManifest("2.5.8", []byte("cnb")))
	service := NewUpdaterService()
	service.manifestPublicKey = testManifestPublicKey()
	var mu sync.Mutex
	requested := make([]string, 0)
	service.client = clientFor(func(request *http.Request) *http.Response {
		mu.Lock()
		requested = append(requested, request.URL.String())
		mu.Unlock()
		switch request.URL.String() {
		case githubLatestManifestURL:
			return stringResponse(request, http.StatusOK, githubManifest)
		case githubLatestManifestURL + ".sig":
			return bytesResponse(request, http.StatusOK, githubSignature)
		case cnbLatestManifestURL:
			return stringResponse(request, http.StatusOK, cnbManifest)
		case cnbLatestManifestURL + ".sig":
			return bytesResponse(request, http.StatusOK, cnbSignature)
		default:
			return stringResponse(request, http.StatusNotFound, "")
		}
	})

	if result, err := service.Check(); err == nil {
		t.Fatalf("conflicting CNB and GitHub metadata was accepted: %#v", result)
	}
	requestedCNB, requestedGitHub := false, false
	for _, requestedURL := range requested {
		if strings.HasPrefix(requestedURL, cnbLatestManifestURL) {
			requestedCNB = true
		}
		if strings.HasPrefix(requestedURL, githubLatestManifestURL) {
			requestedGitHub = true
		}
	}
	if !requestedCNB || !requestedGitHub {
		t.Fatalf("metadata sources requested = %#v", requested)
	}
}

func TestUpdaterIgnoresTamperedCNBChannelAndFallsBackToGitHub(t *testing.T) {
	manifest, signature := signedManifestJSON(t, testManifest("2.5.8", []byte("payload")))
	service := NewUpdaterService()
	service.manifestPublicKey = testManifestPublicKey()
	var mu sync.Mutex
	requested := make([]string, 0)
	service.client = clientFor(func(request *http.Request) *http.Response {
		mu.Lock()
		requested = append(requested, request.URL.String())
		mu.Unlock()
		switch request.URL.String() {
		case cnbLatestManifestURL:
			return stringResponse(request, http.StatusOK, manifest+" ")
		case cnbLatestManifestURL + ".sig":
			return bytesResponse(request, http.StatusOK, signature)
		case githubLatestManifestURL:
			return stringResponse(request, http.StatusOK, manifest)
		case githubLatestManifestURL + ".sig":
			return bytesResponse(request, http.StatusOK, signature)
		default:
			return stringResponse(request, http.StatusNotFound, "")
		}
	})

	result, err := service.Check()
	if err != nil {
		t.Fatal(err)
	}
	if result.Release.TagName != "v2.5.8" {
		t.Fatalf("trusted fallback result = %#v", result.Release)
	}
	requestedCNB := false
	for _, requestedURL := range requested {
		if strings.HasPrefix(requestedURL, cnbLatestManifestURL) {
			requestedCNB = true
		}
	}
	if !requestedCNB {
		t.Fatalf("tampered CNB channel was not checked: %#v", requested)
	}
}

func TestUpdaterSucceedsWhenCNBIsValidAndGitHubChannelIsTampered(t *testing.T) {
	manifest, signature := signedManifestJSON(t, testManifest("2.5.8", []byte("payload")))
	validCNBManifest, validCNBSignature := signedManifestJSON(t, testManifest("2.5.8", []byte("payload")))
	service := NewUpdaterService()
	service.manifestPublicKey = testManifestPublicKey()
	var mu sync.Mutex
	requested := make([]string, 0)
	service.client = clientFor(func(request *http.Request) *http.Response {
		mu.Lock()
		requested = append(requested, request.URL.String())
		mu.Unlock()
		switch request.URL.String() {
		case githubLatestManifestURL:
			return stringResponse(request, http.StatusOK, manifest+" ")
		case githubLatestManifestURL + ".sig":
			return bytesResponse(request, http.StatusOK, signature)
		case cnbLatestManifestURL:
			return stringResponse(request, http.StatusOK, validCNBManifest)
		case cnbLatestManifestURL + ".sig":
			return bytesResponse(request, http.StatusOK, validCNBSignature)
		default:
			return stringResponse(request, http.StatusNotFound, "")
		}
	})

	result, err := service.Check()
	if err != nil {
		t.Fatalf("valid CNB manifest did not cover tampered GitHub channel: %v", err)
	}
	if result.Release.TagName != "v2.5.8" ||
		result.Release.InstallerDigest != releaseFromTestManifest(t, testManifest("2.5.8", []byte("payload"))).InstallerDigest {
		t.Fatalf("CNB update result = %#v", result.Release)
	}
	requestedCNB := false
	for _, requestedURL := range requested {
		if strings.HasPrefix(requestedURL, cnbLatestManifestURL) {
			requestedCNB = true
		}
	}
	if !requestedCNB {
		t.Fatalf("valid CNB channel was not checked: %#v", requested)
	}
}

func TestUpdaterFailsWhenAllChannelSignaturesAreInvalid(t *testing.T) {
	manifest, _ := signedManifestJSON(t, testManifest("2.5.8", []byte("payload")))
	invalidSignature := make([]byte, ed25519.SignatureSize)
	service := NewUpdaterService()
	service.manifestPublicKey = testManifestPublicKey()
	var mu sync.Mutex
	requested := make([]string, 0)
	service.client = clientFor(func(request *http.Request) *http.Response {
		mu.Lock()
		requested = append(requested, request.URL.String())
		mu.Unlock()
		switch request.URL.String() {
		case cnbLatestManifestURL, githubLatestManifestURL:
			return stringResponse(request, http.StatusOK, manifest)
		case cnbLatestManifestURL + ".sig", githubLatestManifestURL + ".sig":
			return bytesResponse(request, http.StatusOK, invalidSignature)
		default:
			return stringResponse(request, http.StatusNotFound, "")
		}
	})

	if result, err := service.Check(); err == nil {
		t.Fatalf("invalid signed channels were accepted: %#v", result)
	}
	requestedCNB, requestedGitHub := false, false
	for _, requestedURL := range requested {
		if strings.HasPrefix(requestedURL, cnbLatestManifestURL) {
			requestedCNB = true
		}
		if strings.HasPrefix(requestedURL, githubLatestManifestURL) {
			requestedGitHub = true
		}
	}
	if !requestedCNB || !requestedGitHub {
		t.Fatalf("metadata sources requested = %#v", requested)
	}
}

func TestUpdaterCheckErrorIncludesBothSourcesAndUnderlyingCause(t *testing.T) {
	cause := errors.New("dial tcp: lookup raw.githubusercontent.com: no such host")
	service := NewUpdaterServiceForEdition(EditionCPUI)
	service.client = &http.Client{Transport: roundTripFunc(func(*http.Request) (*http.Response, error) {
		return nil, cause
	})}

	_, err := service.Check()
	if err == nil {
		t.Fatal("network failure was reported as success")
	}
	message := err.Error()
	for _, want := range []string{
		cnbCPUILatestManifestURL,
		githubCPUILatestManifestURL,
		"无法读取更新 manifest",
		cause.Error(),
	} {
		if !strings.Contains(message, want) {
			t.Fatalf("update check error missing %q: %s", want, message)
		}
	}
	if strings.Count(message, cause.Error()) != 2 {
		t.Fatalf("every failed source must keep its own cause: %s", message)
	}
}

func TestUpdaterManifestSignatureRequestErrorKeepsCause(t *testing.T) {
	manifest, _ := signedManifestJSON(t, testManifest("2.5.8", []byte("payload")))
	cause := errors.New("tls: failed to verify certificate: x509: certificate signed by unknown authority")
	service := NewUpdaterServiceForEdition(EditionCPUI)
	service.client = &http.Client{Transport: roundTripFunc(func(request *http.Request) (*http.Response, error) {
		if request.URL.String() == cnbCPUILatestManifestURL {
			return stringResponse(request, http.StatusOK, manifest), nil
		}
		return nil, cause
	})}

	_, err := service.checkUpdateManifest(context.Background(), cnbCPUILatestManifestURL)
	if err == nil {
		t.Fatal("signature network failure was ignored")
	}
	if !strings.Contains(err.Error(), "无法读取更新 manifest 签名") || !strings.Contains(err.Error(), cause.Error()) {
		t.Fatalf("signature failure lost its cause: %v", err)
	}
}

func TestUpdaterManifestRequestTimeoutIsReportedAsTimeout(t *testing.T) {
	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Millisecond)
	defer cancel()
	service := NewUpdaterServiceForEdition(EditionCPUI)
	service.client = &http.Client{Transport: roundTripFunc(func(request *http.Request) (*http.Response, error) {
		<-request.Context().Done()
		return nil, request.Context().Err()
	})}

	_, err := service.checkUpdateManifest(ctx, cnbCPUILatestManifestURL)
	if err == nil {
		t.Fatal("timed out manifest request was accepted")
	}
	if !strings.Contains(err.Error(), "请求超时") || !errors.Is(err, context.DeadlineExceeded) {
		t.Fatalf("timeout cause was not preserved: %v", err)
	}
}

func TestUpdaterRejectsMissingTamperedOrWrongManifestSignature(t *testing.T) {
	manifest, signature := signedManifestJSON(t, testManifest("2.5.8", []byte("payload")))
	_, wrongSignature := signedManifestJSON(t, testManifest("2.5.9", []byte("other")))
	tests := []struct {
		name            string
		manifest        string
		signature       []byte
		signatureStatus int
	}{
		{name: "missing", manifest: manifest, signatureStatus: http.StatusNotFound},
		{name: "tampered manifest", manifest: manifest + " ", signature: signature, signatureStatus: http.StatusOK},
		{name: "wrong signature", manifest: manifest, signature: wrongSignature, signatureStatus: http.StatusOK},
	}
	for _, testCase := range tests {
		t.Run(testCase.name, func(t *testing.T) {
			service := NewUpdaterService()
			service.manifestPublicKey = testManifestPublicKey()
			var mu sync.Mutex
			requested := make([]string, 0)
			service.client = clientFor(func(request *http.Request) *http.Response {
				mu.Lock()
				requested = append(requested, request.URL.String())
				mu.Unlock()
				switch request.URL.String() {
				case githubLatestManifestURL:
					return stringResponse(request, http.StatusOK, testCase.manifest)
				case githubLatestManifestURL + ".sig":
					return bytesResponse(request, testCase.signatureStatus, testCase.signature)
				default:
					return stringResponse(request, http.StatusNotFound, "")
				}
			})
			if _, err := service.checkUpdateManifest(context.Background(), githubLatestManifestURL); err == nil {
				t.Fatal("untrusted manifest was accepted")
			}
			for _, requestedURL := range requested {
				if strings.HasPrefix(requestedURL, cnbRepositoryURL) {
					t.Fatalf("direct manifest check requested CNB source: %s", requestedURL)
				}
			}
		})
	}
}

func TestUpdaterDownloadUsesCNBThenGitHubMirrors(t *testing.T) {
	payload := []byte("signed-installer-placeholder")
	release := testRelease("2.5.8", payload)
	expectedURLs := []string{
		cnbDownloadURL + "v2.5.8/LinkPilot_Setup_2.5.8.exe",
		releaseDownloadURL + "v2.5.8/LinkPilot_Setup_2.5.8.exe",
	}
	if len(release.InstallerURLs) != len(expectedURLs) {
		t.Fatalf("installer mirrors = %#v", release.InstallerURLs)
	}
	for index, expectedURL := range expectedURLs {
		if release.InstallerURLs[index] != expectedURL {
			t.Fatalf("installer mirrors = %#v", release.InstallerURLs)
		}
	}
	var mu sync.Mutex
	attempted := make([]string, 0, 2)
	service := NewUpdaterService()
	isolateUpdater(t, service)
	service.verifyInstaller = func(string) error { return nil }
	service.client = clientFor(func(request *http.Request) *http.Response {
		mu.Lock()
		attempted = append(attempted, request.URL.String())
		mu.Unlock()
		return stringResponse(request, http.StatusServiceUnavailable, "")
	})

	if installerPath, err := service.Download(release); err == nil || installerPath != "" {
		t.Fatalf("all-mirror failure returned path=%q err=%v", installerPath, err)
	}
	if len(attempted) != len(expectedURLs) {
		t.Fatalf("mirror attempts = %#v", attempted)
	}
	for index, expectedURL := range expectedURLs {
		if attempted[index] != expectedURL {
			t.Fatalf("mirror attempts = %#v", attempted)
		}
	}
}

func TestUpdaterDownloadFailsWhenAllMirrorsFail(t *testing.T) {
	release := testRelease("2.5.8", []byte("payload"))
	service := NewUpdaterService()
	isolateUpdater(t, service)
	service.verifyInstaller = func(string) error { return nil }
	service.client = clientFor(func(request *http.Request) *http.Response {
		return stringResponse(request, http.StatusBadGateway, "")
	})

	if installerPath, err := service.Download(release); err == nil || installerPath != "" {
		t.Fatalf("all-mirror failure returned path=%q err=%v", installerPath, err)
	}
}

func TestUpdaterStalledMirrorTimesOut(t *testing.T) {
	for _, stage := range []string{"headers", "body"} {
		t.Run(stage, func(t *testing.T) {
			payload := []byte("complete signed installer")
			release := testRelease("2.5.8", payload)
			s := NewUpdaterService()
			isolateUpdater(t, s)
			s.downloadIdleTimeout = 50 * time.Millisecond
			attempts := 0
			s.verifyInstaller = func(string) error { return nil }
			s.client = &http.Client{Transport: roundTripFunc(func(req *http.Request) (*http.Response, error) {
				attempts++
				if stage == "headers" {
					<-req.Context().Done()
					return nil, req.Context().Err()
				}
				response := bytesResponse(req, http.StatusOK, payload)
				reader, writer := io.Pipe()
				response.Body = reader
				go func() {
					_, _ = writer.Write(payload[:4])
					<-req.Context().Done()
					_ = writer.CloseWithError(req.Context().Err())
				}()
				return response, nil
			})}
			path, err := s.Download(release)
			if err == nil || path != "" {
				t.Fatalf("stalled download returned path=%q error=%v", path, err)
			}
			if attempts != len(release.InstallerURLs) {
				t.Fatalf("stalled download attempted %d mirrors, want %d", attempts, len(release.InstallerURLs))
			}
			if progress := s.Progress(); progress.State != "failed" {
				t.Fatalf("progress after stall = %+v", progress)
			}
		})
	}
}

func TestUpdaterIdleTimeoutAllowsProgressAndSignatureVerification(t *testing.T) {
	payload := []byte("0123456789")
	s := NewUpdaterService()
	isolateUpdater(t, s)
	s.downloadIdleTimeout = 200 * time.Millisecond
	s.client = clientFor(func(req *http.Request) *http.Response {
		response := bytesResponse(req, http.StatusOK, payload)
		reader, writer := io.Pipe()
		response.Body = reader
		go func() {
			defer writer.Close()
			for _, b := range payload {
				select {
				case <-req.Context().Done():
					_ = writer.CloseWithError(req.Context().Err())
					return
				case <-time.After(40 * time.Millisecond):
					if _, err := writer.Write([]byte{b}); err != nil {
						return
					}
				}
			}
		}()
		return response
	})
	s.verifyInstaller = func(string) error {
		if p := s.Progress(); p.State != "verifying" || p.Downloaded != int64(len(payload)) {
			t.Errorf("signature verification progress = %+v", p)
		}
		time.Sleep(2 * s.downloadIdleTimeout)
		return nil
	}
	path, err := s.Download(testRelease("2.5.8", payload))
	if err != nil {
		t.Fatal(err)
	}
	defer os.RemoveAll(filepath.Dir(path))
	if p := s.Progress(); p.State != "ready" {
		t.Fatalf("download was not ready: %+v", p)
	}
}

func TestUpdaterDigestMismatchIsFailClosed(t *testing.T) {
	goodPayload := []byte("expected-payload")
	release := testRelease("2.5.8", goodPayload)
	verifyCalls := 0
	attempt := 0
	service := NewUpdaterService()
	isolateUpdater(t, service)
	service.verifyInstaller = func(string) error { verifyCalls++; return nil }
	service.client = clientFor(func(request *http.Request) *http.Response {
		attempt++
		return bytesResponse(request, http.StatusOK, []byte("tampered-payload"))
	})

	if installerPath, err := service.Download(release); err == nil || installerPath != "" {
		t.Fatalf("digest inconsistency returned path=%q err=%v", installerPath, err)
	}
	if attempt != 1 || verifyCalls != 0 {
		t.Fatalf("attempts=%d verifyCalls=%d", attempt, verifyCalls)
	}
}

func TestUpdaterRejectsMissingDigestBeforeNetwork(t *testing.T) {
	release := testRelease("2.5.8", []byte("payload"))
	release.InstallerDigest = ""
	requests := 0
	service := NewUpdaterService()
	isolateUpdater(t, service)
	service.client = clientFor(func(request *http.Request) *http.Response {
		requests++
		return stringResponse(request, http.StatusOK, "")
	})

	if _, err := service.Download(release); err == nil {
		t.Fatal("missing digest was accepted")
	}
	if requests != 0 {
		t.Fatalf("made %d network requests before validating digest", requests)
	}
}

func TestUpdaterRejectsSizeMismatchBeforeSignatureCheck(t *testing.T) {
	payload := []byte("payload")
	release := testRelease("2.5.8", payload)
	verifyCalls := 0
	service := NewUpdaterService()
	isolateUpdater(t, service)
	service.verifyInstaller = func(string) error { verifyCalls++; return nil }
	service.client = clientFor(func(request *http.Request) *http.Response {
		return bytesResponse(request, http.StatusOK, append(payload, '!'))
	})

	if _, err := service.Download(release); err == nil {
		t.Fatal("size mismatch was accepted")
	}
	if verifyCalls != 0 {
		t.Fatalf("signature check ran %d times on wrong-sized data", verifyCalls)
	}
}

func TestUpdaterRejectsUntrustedAuthenticodePublisher(t *testing.T) {
	payload := []byte("payload")
	release := testRelease("2.5.8", payload)
	service := NewUpdaterService()
	isolateUpdater(t, service)
	service.verifyInstaller = func(string) error { return errors.New("unexpected publisher") }
	service.client = clientFor(func(request *http.Request) *http.Response {
		return bytesResponse(request, http.StatusOK, payload)
	})

	if installerPath, err := service.Download(release); err == nil || installerPath != "" {
		t.Fatalf("untrusted signature returned path=%q err=%v", installerPath, err)
	}
}

func testManifest(version string, payload []byte) updateManifest {
	digest := sha256.Sum256(payload)
	tagName := normalizeTagName(version)
	version = strings.TrimPrefix(tagName, "v")
	installerName := "LinkPilot_Setup_" + version + ".exe"
	manifest := updateManifest{
		SchemaVersion: 1,
		Version:       version,
		Name:          "LinkPilot " + version,
		Notes:         "Release notes",
	}
	manifest.Installer.Name = installerName
	manifest.Installer.Size = int64(len(payload))
	manifest.Installer.SHA256 = hex.EncodeToString(digest[:])
	manifest.Installer.URLs = officialInstallerMirrors(tagName, installerName)
	return manifest
}

func testRelease(version string, payload []byte) ReleaseInfo {
	return releaseFromTestManifest(nil, testManifest(version, payload))
}

func releaseFromTestManifest(t *testing.T, manifest updateManifest) ReleaseInfo {
	release, err := releaseFromManifest(manifest)
	if err != nil {
		if t != nil {
			t.Fatal(err)
		}
		panic(err)
	}
	return release
}

func signedManifestJSON(t *testing.T, manifest updateManifest) (string, []byte) {
	payload, err := json.Marshal(manifest)
	if err != nil {
		t.Fatal(err)
	}
	return string(payload), ed25519.Sign(testManifestPrivateKey(), payload)
}

func testManifestPrivateKey() ed25519.PrivateKey {
	seed := sha256.Sum256([]byte("LinkPilot updater manifest test key"))
	return ed25519.NewKeyFromSeed(seed[:])
}

func testManifestPublicKey() ed25519.PublicKey {
	return testManifestPrivateKey().Public().(ed25519.PublicKey)
}

func clientFor(handler func(*http.Request) *http.Response) *http.Client {
	return &http.Client{Transport: roundTripFunc(func(request *http.Request) (*http.Response, error) {
		return handler(request), nil
	})}
}

func stringResponse(request *http.Request, status int, body string) *http.Response {
	return bytesResponse(request, status, []byte(body))
}

func bytesResponse(request *http.Request, status int, body []byte) *http.Response {
	response := &http.Response{
		Request:       request,
		Header:        make(http.Header),
		StatusCode:    status,
		Body:          io.NopCloser(strings.NewReader(string(body))),
		ContentLength: int64(len(body)),
	}
	if status != http.StatusOK {
		response.ContentLength = 0
	}
	return response
}

type roundTripFunc func(*http.Request) (*http.Response, error)

func (function roundTripFunc) RoundTrip(request *http.Request) (*http.Response, error) {
	return function(request)
}
