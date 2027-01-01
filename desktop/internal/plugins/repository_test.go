package plugins

import (
	"crypto/ed25519"
	"crypto/rand"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"strings"
	"testing"
)

func validRepositoryIndex() map[string]any {
	sha := strings.Repeat("a", 64)
	return map[string]any{
		"schema_version": 1,
		"schema":         RepositorySchema,
		"metadata": map[string]any{
			"id":          "third.party",
			"name":        "Third Party",
			"description": "test repository",
			"maintainer":  "tests",
			"updated_at":  "2026-01-02T03:04:05Z",
		},
		"plugins": []any{
			map[string]any{
				"id":          "test.alpha",
				"name":        "Alpha",
				"description": "alpha plugin",
				"versions": []any{
					map[string]any{
						"version":  "1.0.0",
						"host_api": ">=1.0.0 <2.0.0",
						"packages": []any{
							map[string]any{
								"os":         "windows",
								"arch":       "amd64",
								"url":        "packages/alpha-1.0.0.zip",
								"sha256":     sha,
								"size_bytes": 123,
							},
						},
					},
					map[string]any{
						"version":  "1.10.0",
						"host_api": ">=1.0.0 <2.0.0",
						"packages": []any{
							map[string]any{
								"os":         "any",
								"arch":       "any",
								"url":        "https://packages.example/alpha.zip",
								"sha256":     sha,
								"size_bytes": 456,
								"signature": map[string]any{
									"key_id":    "test-key",
									"algorithm": "ed25519",
									"signature": base64.StdEncoding.EncodeToString(make([]byte, 64)),
								},
							},
						},
					},
					map[string]any{
						"version":  "1.2.0",
						"host_api": ">=1.0.0 <2.0.0",
						"packages": []any{
							map[string]any{
								"os":         "linux",
								"arch":       "amd64",
								"url":        "alpha.zip",
								"sha256":     sha,
								"size_bytes": 10,
							},
						},
					},
				},
			},
			map[string]any{
				"id":          "test.beta",
				"name":        "Beta",
				"description": "beta plugin",
				"versions": []any{
					map[string]any{
						"version":  "0.1.0",
						"host_api": ">=1.0.0 <2.0.0",
						"packages": []any{
							map[string]any{
								"os":         "any",
								"arch":       "any",
								"url":        "https://packages.example/beta.zip",
								"sha256":     sha,
								"size_bytes": 10,
							},
						},
					},
				},
			},
		},
	}
}

func marshalIndex(t *testing.T, value any) []byte {
	t.Helper()
	data, err := json.Marshal(value)
	if err != nil {
		t.Fatalf("marshal index: %v", err)
	}
	return data
}

func TestRepositoryIndexParseSortsAndResolves(t *testing.T) {
	const indexURL = "https://repo.example/plugins/index.json"
	index, err := ParseRepositoryIndex(marshalIndex(t, validRepositoryIndex()), indexURL)
	if err != nil {
		t.Fatalf("ParseRepositoryIndex: %v", err)
	}
	if len(index.Plugins) != 2 || index.Plugins[0].ID != "test.alpha" || index.Plugins[1].ID != "test.beta" {
		t.Fatalf("plugins not sorted by id: %+v", index.Plugins)
	}
	versions := index.Plugins[0].Versions
	if len(versions) != 3 || versions[0].Version != "1.10.0" || versions[1].Version != "1.2.0" || versions[2].Version != "1.0.0" {
		t.Fatalf("versions not sorted semver desc: %+v", versions)
	}
	if versions[0].Packages[0].URL != "https://packages.example/alpha.zip" {
		t.Fatalf("absolute package url changed: %s", versions[0].Packages[0].URL)
	}
	if versions[1].Packages[0].URL != "https://repo.example/plugins/alpha.zip" {
		t.Fatalf("relative package url not resolved: %s", versions[1].Packages[0].URL)
	}
	if versions[2].Packages[0].URL != "https://repo.example/plugins/packages/alpha-1.0.0.zip" {
		t.Fatalf("nested relative package url not resolved: %s", versions[2].Packages[0].URL)
	}
}

func TestRepositoryIndexValidationRejectsBadDocuments(t *testing.T) {
	sha := strings.Repeat("a", 64)
	cases := map[string]func(map[string]any){
		"wrong schema version": func(doc map[string]any) { doc["schema_version"] = 2 },
		"wrong schema":         func(doc map[string]any) { doc["schema"] = "other" },
		"unknown field":        func(doc map[string]any) { doc["extra"] = true },
		"missing plugins":      func(doc map[string]any) { delete(doc, "plugins") },
		"reserved id":          func(doc map[string]any) { doc["metadata"].(map[string]any)["id"] = "Official" },
		"unsafe plugin id": func(doc map[string]any) {
			doc["plugins"].([]any)[0].(map[string]any)["id"] = "../escape"
		},
		"duplicate plugin": func(doc map[string]any) {
			plugins := doc["plugins"].([]any)
			clone := plugins[0].(map[string]any)
			plugins[1].(map[string]any)["id"] = clone["id"]
		},
		"duplicate version": func(doc map[string]any) {
			plugin := doc["plugins"].([]any)[0].(map[string]any)
			versions := plugin["versions"].([]any)
			versions[1].(map[string]any)["version"] = versions[2].(map[string]any)["version"]
		},
		"server http non-loopback": func(doc map[string]any) {
			pkg := doc["plugins"].([]any)[0].(map[string]any)["versions"].([]any)[0].(map[string]any)["packages"].([]any)[0].(map[string]any)
			pkg["url"] = "http://example.com/a.zip"
		},
		"package credentials": func(doc map[string]any) {
			pkg := doc["plugins"].([]any)[0].(map[string]any)["versions"].([]any)[0].(map[string]any)["packages"].([]any)[0].(map[string]any)
			pkg["url"] = "https://user:pw@example.com/a.zip"
		},
		"package fragment": func(doc map[string]any) {
			pkg := doc["plugins"].([]any)[0].(map[string]any)["versions"].([]any)[0].(map[string]any)["packages"].([]any)[0].(map[string]any)
			pkg["url"] = "https://example.com/a.zip#x"
		},
		"package traversal": func(doc map[string]any) {
			pkg := doc["plugins"].([]any)[0].(map[string]any)["versions"].([]any)[0].(map[string]any)["packages"].([]any)[0].(map[string]any)
			pkg["url"] = "../a.zip"
		},
		"bad sha": func(doc map[string]any) {
			pkg := doc["plugins"].([]any)[0].(map[string]any)["versions"].([]any)[0].(map[string]any)["packages"].([]any)[0].(map[string]any)
			pkg["sha256"] = strings.Repeat("A", 64)
		},
		"zero size": func(doc map[string]any) {
			pkg := doc["plugins"].([]any)[0].(map[string]any)["versions"].([]any)[0].(map[string]any)["packages"].([]any)[0].(map[string]any)
			pkg["size_bytes"] = 0
		},
		"bad os": func(doc map[string]any) {
			pkg := doc["plugins"].([]any)[0].(map[string]any)["versions"].([]any)[0].(map[string]any)["packages"].([]any)[0].(map[string]any)
			pkg["os"] = "plan9"
		},
		"duplicate platform": func(doc map[string]any) {
			pkg := doc["plugins"].([]any)[0].(map[string]any)["versions"].([]any)[0].(map[string]any)["packages"].([]any)[0].(map[string]any)
			cloned := map[string]any{}
			for key, value := range pkg {
				cloned[key] = value
			}
			version := doc["plugins"].([]any)[0].(map[string]any)["versions"].([]any)[0].(map[string]any)
			version["packages"] = append(version["packages"].([]any), cloned)
		},
		"bad signature algorithm": func(doc map[string]any) {
			pkg := doc["plugins"].([]any)[0].(map[string]any)["versions"].([]any)[1].(map[string]any)["packages"].([]any)[0].(map[string]any)
			pkg["signature"].(map[string]any)["algorithm"] = "rsa"
		},
		"short signature": func(doc map[string]any) {
			pkg := doc["plugins"].([]any)[0].(map[string]any)["versions"].([]any)[1].(map[string]any)["packages"].([]any)[0].(map[string]any)
			pkg["signature"].(map[string]any)["signature"] = base64.StdEncoding.EncodeToString([]byte("short"))
		},
	}
	_ = sha
	for name, mutate := range cases {
		t.Run(name, func(t *testing.T) {
			doc := validRepositoryIndex()
			mutate(doc)
			if _, err := ParseRepositoryIndex(marshalIndex(t, doc), "https://repo.example/index.json"); err == nil {
				t.Fatalf("expected validation error")
			}
		})
	}
	trailing := append(marshalIndex(t, validRepositoryIndex()), []byte(`{"x":1}`)...)
	if _, err := ParseRepositoryIndex(trailing, "https://repo.example/index.json"); err == nil {
		t.Fatal("expected trailing JSON rejection")
	}
	if _, err := ParseRepositoryIndex([]byte("not json"), "https://repo.example/index.json"); err == nil {
		t.Fatal("expected invalid JSON rejection")
	}
}

func TestValidateRepositoryURLPolicy(t *testing.T) {
	valid := map[string]string{
		"https://repo.example/index.json":             "https://repo.example/index.json",
		"HTTPS://Repo.Example":                        "https://repo.example/",
		"http://127.0.0.1:8080/index.json":            "http://127.0.0.1:8080/index.json",
		"http://localhost:9000/repo":                  "http://localhost:9000/repo",
		"http://[::1]:8080/index.json":                "http://[::1]:8080/index.json",
		"https://repo.example/a/b?token=abc":          "https://repo.example/a/b?token=abc",
		"  https://repo.example/index.json  ":         "https://repo.example/index.json",
		"http://127.0.0.1/path":                       "http://127.0.0.1/path",
		"https://192.168.1.1/repository/index.json":   "https://192.168.1.1/repository/index.json",
		"https://repo.example:8443/nested/index.json": "https://repo.example:8443/nested/index.json",
	}
	for input, want := range valid {
		got, err := ValidateRepositoryURL(input)
		if err != nil {
			t.Fatalf("ValidateRepositoryURL(%q): %v", input, err)
		}
		if got != want {
			t.Fatalf("ValidateRepositoryURL(%q) = %q, want %q", input, got, want)
		}
	}
	invalid := []string{
		"",
		"ftp://repo.example/index.json",
		"file:///etc/passwd",
		"http://repo.example/index.json",
		"http://192.168.1.2/index.json",
		"https://user:pw@repo.example/index.json",
		"https://repo.example/index.json#fragment",
		"https://repo.example/a b",
		"https://repo.example\\evil",
		"//repo.example/index.json",
		"https://",
		"https:///path",
	}
	for _, input := range invalid {
		if _, err := ValidateRepositoryURL(input); err == nil {
			t.Fatalf("expected ValidateRepositoryURL(%q) to fail", input)
		}
	}
}

func TestResolveRepositoryPackageURLPolicy(t *testing.T) {
	const indexURL = "https://repo.example/releases/index.json"
	cases := map[string]string{
		"pkg.zip":                   "https://repo.example/releases/pkg.zip",
		"sub/pkg.zip":               "https://repo.example/releases/sub/pkg.zip",
		"/root/pkg.zip":             "https://repo.example/root/pkg.zip",
		"https://cdn.example/p.zip": "https://cdn.example/p.zip",
	}
	for input, want := range cases {
		got, err := ResolveRepositoryPackageURL(indexURL, input)
		if err != nil || got != want {
			t.Fatalf("ResolveRepositoryPackageURL(%q) = %q, %v; want %q", input, got, err, want)
		}
	}
	for _, input := range []string{"//cdn.example/p.zip", "https://user@cdn.example/p.zip", "https://cdn.example/p.zip#x", "https://cdn.example/../p.zip"} {
		if _, err := ResolveRepositoryPackageURL(indexURL, input); err == nil {
			t.Fatalf("expected ResolveRepositoryPackageURL(%q) to fail", input)
		}
	}
	// Relative URLs may not escape above the index directory.
	if _, err := ResolveRepositoryPackageURL(indexURL, "a/../../secret.zip"); err == nil {
		t.Fatal("expected path traversal rejection")
	}
}

func TestRepositoryPackageSignatureVerification(t *testing.T) {
	public, private, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		t.Fatalf("generate key: %v", err)
	}
	sha := strings.Repeat("b", 64)
	message := PackageFileSignatureMessage(sha)
	signatureBytes := ed25519.Sign(private, message)
	keys := map[string]ed25519.PublicKey{"release-key": public}
	signature := &RepositoryPackageSignature{
		KeyID:     "release-key",
		Algorithm: "ed25519",
		Signature: base64.StdEncoding.EncodeToString(signatureBytes),
	}
	if err := VerifyRepositoryPackageSignature(signature, sha, keys); err != nil {
		t.Fatalf("VerifyRepositoryPackageSignature: %v", err)
	}
	hexSignature := *signature
	hexSignature.Signature = hex.EncodeToString(signatureBytes)
	if err := VerifyRepositoryPackageSignature(&hexSignature, sha, keys); err != nil {
		t.Fatalf("hex signature rejected: %v", err)
	}
	if err := VerifyRepositoryPackageSignature(signature, strings.Repeat("c", 64), keys); err == nil {
		t.Fatal("expected digest mismatch to fail")
	}
	unknown := *signature
	unknown.KeyID = "other-key"
	if err := VerifyRepositoryPackageSignature(&unknown, sha, keys); err == nil {
		t.Fatal("expected unknown signer rejection")
	}
	if err := VerifyRepositoryPackageSignature(nil, sha, keys); err != nil {
		t.Fatalf("nil signature should be a no-op: %v", err)
	}
}
