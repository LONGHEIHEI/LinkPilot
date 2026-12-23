package services

import (
	"strings"
	"testing"
)

// The GitHub owner name ends with a capital "I". Lowercase "l" is a different
// owner and serves HTTP 404, so every hard-coded manifest, release and installer
// URL must keep the canonical casing.
func TestUpdaterManifestURLsUseCanonicalRepositoryOwnerCase(t *testing.T) {
	repository := strings.TrimPrefix(githubRepositoryURL, "https://github.com/")
	parts := strings.Split(repository, "/")
	if len(parts) != 2 || parts[1] != "LinkPilot" {
		t.Fatalf("unexpected canonical repository URL: %s", githubRepositoryURL)
	}
	owner := parts[0]
	if owner == "" || owner[len(owner)-1] != 'I' {
		t.Fatalf("repository owner must keep its canonical uppercase I suffix: %q", owner)
	}

	rawPrefix := "https://raw.githubusercontent.com/" + owner + "/LinkPilot/"
	cases := []struct {
		name string
		got  string
		want string
	}{
		{"wails stable", githubLatestManifestURL, rawPrefix + "linkpilot-update-channel/latest.json"},
		{"wails preview", githubPreviewManifestURL, rawPrefix + "linkpilot-update-channel-preview/latest.json"},
		{"cpui stable", githubCPUILatestManifestURL, rawPrefix + "linkpilot-cpui-update-channel/latest.json"},
		{"cpui preview", githubCPUIPreviewManifestURL, rawPrefix + "linkpilot-cpui-update-channel-preview/latest.json"},
		{"release download", releaseDownloadURL, "https://github.com/" + owner + "/LinkPilot/releases/download/"},
	}
	for _, tc := range cases {
		if tc.got != tc.want {
			t.Fatalf("%s URL = %q, want %q", tc.name, tc.got, tc.want)
		}
	}

	for _, edition := range []Edition{EditionWails, EditionCPUI} {
		for _, channel := range []string{"stable", "preview"} {
			urls := manifestURLsForEdition(edition, channel)
			wantCount := 1
			if channel == "preview" {
				wantCount = 2
			}
			if len(urls) != wantCount {
				t.Fatalf("%s/%s manifest URLs = %#v", edition, channel, urls)
			}
			for _, manifestURL := range urls {
				if !strings.HasPrefix(manifestURL, rawPrefix) {
					t.Fatalf("%s/%s manifest URL lost canonical owner casing: %s", edition, channel, manifestURL)
				}
				if err := validateUpdateMetadataURLForEdition(manifestURL, edition); err != nil {
					t.Fatalf("%s/%s manifest URL rejected: %v", edition, channel, err)
				}
			}
		}
	}

	lowercaseLTypo := "https://raw.githubusercontent.com/" + owner[:len(owner)-1] + "l" +
		"/LinkPilot/linkpilot-cpui-update-channel/latest.json"
	for _, candidate := range []string{lowercaseLTypo, lowercaseLTypo + ".sig"} {
		if validateUpdateMetadataURLForEdition(candidate, EditionCPUI) == nil {
			t.Fatalf("lowercase-l owner typo URL was accepted: %s", candidate)
		}
	}
}
