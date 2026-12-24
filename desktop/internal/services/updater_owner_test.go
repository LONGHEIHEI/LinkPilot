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

	expectedCNBRepository := "https://cnb.cool/" + owner + "/LinkPilot"
	if cnbRepositoryURL != expectedCNBRepository {
		t.Fatalf("CNB repository URL = %q, want %q", cnbRepositoryURL, expectedCNBRepository)
	}
	cnbRawPrefix := cnbRepositoryURL + "/-/git/raw/"
	casesByEdition := []struct {
		edition         Edition
		expectedStable  []string
		expectedPreview []string
	}{
		{
			edition:        EditionWails,
			expectedStable: []string{cnbRawPrefix + "linkpilot-update-channel/latest.json", rawPrefix + "linkpilot-update-channel/latest.json"},
			expectedPreview: []string{
				cnbRawPrefix + "linkpilot-update-channel/latest.json", rawPrefix + "linkpilot-update-channel/latest.json",
				cnbRawPrefix + "linkpilot-update-channel-preview/latest.json", rawPrefix + "linkpilot-update-channel-preview/latest.json",
			},
		},
		{
			edition:        EditionCPUI,
			expectedStable: []string{cnbRawPrefix + "linkpilot-cpui-update-channel/latest.json", rawPrefix + "linkpilot-cpui-update-channel/latest.json"},
			expectedPreview: []string{
				cnbRawPrefix + "linkpilot-cpui-update-channel/latest.json", rawPrefix + "linkpilot-cpui-update-channel/latest.json",
				cnbRawPrefix + "linkpilot-cpui-update-channel-preview/latest.json", rawPrefix + "linkpilot-cpui-update-channel-preview/latest.json",
			},
		},
	}
	for _, tc := range casesByEdition {
		for channel, want := range map[string][]string{"stable": tc.expectedStable, "preview": tc.expectedPreview} {
			urls := manifestURLsForEdition(tc.edition, channel)
			if strings.Join(urls, "\n") != strings.Join(want, "\n") {
				t.Fatalf("%s/%s manifest URLs = %#v, want %#v", tc.edition, channel, urls, want)
			}
			for _, manifestURL := range urls {
				if strings.HasPrefix(manifestURL, cnbRepositoryURL) {
					if !strings.HasPrefix(manifestURL, cnbRawPrefix) {
						t.Fatalf("%s/%s CNB manifest URL is noncanonical: %s", tc.edition, channel, manifestURL)
					}
				} else if !strings.HasPrefix(manifestURL, rawPrefix) {
					t.Fatalf("%s/%s manifest URL lost canonical owner casing: %s", tc.edition, channel, manifestURL)
				}
				if err := validateUpdateMetadataURLForEdition(manifestURL, tc.edition); err != nil {
					t.Fatalf("%s/%s manifest URL rejected: %v", tc.edition, channel, err)
				}
			}
		}
	}

	lowercaseOwner := owner[:len(owner)-1] + "l"
	for _, candidate := range []string{
		"https://raw.githubusercontent.com/" + lowercaseOwner + "/LinkPilot/linkpilot-cpui-update-channel/latest.json",
		"https://raw.githubusercontent.com/" + lowercaseOwner + "/LinkPilot/linkpilot-cpui-update-channel/latest.json.sig",
		"https://cnb.cool/" + lowercaseOwner + "/LinkPilot/-/git/raw/linkpilot-cpui-update-channel/latest.json",
		"https://cnb.cool/" + lowercaseOwner + "/LinkPilot/-/git/raw/linkpilot-cpui-update-channel/latest.json.sig",
	} {
		if validateUpdateMetadataURLForEdition(candidate, EditionCPUI) == nil {
			t.Fatalf("lowercase-l owner typo URL was accepted: %s", candidate)
		}
	}
}
