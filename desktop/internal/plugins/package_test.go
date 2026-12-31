package plugins

import (
	"archive/zip"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func rawZip(t *testing.T, files map[string][]byte, symlink string) string {
	t.Helper()
	target := filepath.Join(t.TempDir(), "raw.zip")
	file, err := os.Create(target)
	if err != nil {
		t.Fatalf("create zip: %v", err)
	}
	writer := zip.NewWriter(file)
	for name, data := range files {
		part, err := writer.Create(name)
		if err != nil {
			t.Fatalf("create %s: %v", name, err)
		}
		if _, err := part.Write(data); err != nil {
			t.Fatalf("write %s: %v", name, err)
		}
	}
	if symlink != "" {
		header := &zip.FileHeader{Name: symlink, Method: zip.Store}
		header.SetMode(os.ModeSymlink | 0o777)
		part, err := writer.CreateHeader(header)
		if err != nil {
			t.Fatalf("create symlink: %v", err)
		}
		if _, err := part.Write([]byte("target")); err != nil {
			t.Fatalf("write symlink: %v", err)
		}
	}
	if err := writer.Close(); err != nil {
		t.Fatalf("close zip: %v", err)
	}
	if err := file.Close(); err != nil {
		t.Fatalf("close file: %v", err)
	}
	return target
}

func TestLoadPackageRejectsUnsafePathsAndLimits(t *testing.T) {
	validOptions := testManifestOptions{ID: "test.unsafe"}
	validManifest := manifestBytes(t, validOptions)
	cases := []struct {
		name    string
		build   func(t *testing.T) string
		message string
	}{
		{
			name: "traversal",
			build: func(t *testing.T) string {
				return zipDirectory(t, writePluginDirectory(t, validOptions), map[string][]byte{"../evil.txt": []byte("x")}, nil)
			},
			message: "穿越",
		},
		{
			name: "absolute",
			build: func(t *testing.T) string {
				return zipDirectory(t, writePluginDirectory(t, validOptions), map[string][]byte{"/evil.txt": []byte("x")}, nil)
			},
			message: "绝对路径",
		},
		{
			name: "backslash",
			build: func(t *testing.T) string {
				return zipDirectory(t, writePluginDirectory(t, validOptions), map[string][]byte{"dir\\evil.txt": []byte("x")}, nil)
			},
			message: "反斜杠",
		},
		{
			name: "duplicate case-insensitive",
			build: func(t *testing.T) string {
				name := "helper"
				if os.PathSeparator == '\\' {
					name += ".exe"
				}
				return zipDirectory(t, writePluginDirectory(t, validOptions), map[string][]byte{"HELPER" + strings.ToUpper(name[len("helper"):]): []byte("duplicate")}, nil)
			},
			message: "重复",
		},
		{
			name: "symlink",
			build: func(t *testing.T) string {
				directory := writePluginDirectory(t, validOptions)
				data, _ := os.ReadFile(filepath.Join(directory, ManifestName))
				return rawZip(t, map[string][]byte{ManifestName: data}, "link")
			},
			message: "不支持的条目",
		},
		{
			name: "too many files",
			build: func(t *testing.T) string {
				extra := map[string][]byte{}
				for index := 0; index < maxPackageFiles+1; index++ {
					extra[fmt.Sprintf("extra/%04d.txt", index)] = []byte("x")
				}
				return zipDirectory(t, writePluginDirectory(t, validOptions), extra, nil)
			},
			message: "数量",
		},
		{
			name: "oversized manifest",
			build: func(t *testing.T) string {
				manifest := append(append([]byte{}, validManifest...), []byte(strings.Repeat(" ", maxManifestBytes))...)
				return rawZip(t, map[string][]byte{ManifestName: manifest}, "")
			},
			message: "不能超过",
		},
		{
			name: "missing manifest",
			build: func(t *testing.T) string {
				return rawZip(t, map[string][]byte{"readme.txt": []byte("hello")}, "")
			},
			message: "plugin.json",
		},
		{
			name: "missing runtime command",
			build: func(t *testing.T) string {
				return writePluginZip(t, testManifestOptions{ID: "test.noruntime", NoRuntimeFile: true})
			},
			message: "不存在于插件包",
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			source := tc.build(t)
			if _, err := loadPackage(source); err == nil {
				t.Fatal("expected package to be rejected")
			} else if !strings.Contains(err.Error(), tc.message) {
				t.Fatalf("expected error containing %q, got %q", tc.message, err.Error())
			}
		})
	}
}

func TestInstallRejectsUnsafePackageWithoutState(t *testing.T) {
	manager := newTestManager(t)
	source := zipDirectory(t, writePluginDirectory(t, testManifestOptions{ID: "test.evil"}), map[string][]byte{"../escape.txt": []byte("bad")}, nil)
	if _, err := manager.Install(source); err == nil {
		t.Fatal("expected install to reject traversal package")
	}
	items, err := manager.List()
	if err != nil || len(items) != 0 {
		t.Fatalf("expected no installed plugins, got %v (%v)", items, err)
	}
	if _, err := os.Stat(filepath.Join(manager.Root(), installedDir, "test.evil")); !os.IsNotExist(err) {
		t.Fatalf("unsafe package left files behind: %v", err)
	}
}

func TestPackageDirectoryAndZipInstallIdentical(t *testing.T) {
	manager := newTestManager(t)
	directory := writePluginDirectory(t, testManifestOptions{ID: "test.directory"})
	dirInfo, err := manager.Install(directory)
	if err != nil {
		t.Fatalf("install directory: %v", err)
	}
	zipInfo, err := manager.Install(writePluginZip(t, testManifestOptions{ID: "test.zip"}))
	if err != nil {
		t.Fatalf("install zip: %v", err)
	}
	if len(dirInfo.Digest) != 64 || len(zipInfo.Digest) != 64 {
		t.Fatalf("unexpected digest lengths: %q %q", dirInfo.Digest, zipInfo.Digest)
	}
	if dirInfo.Status != "disabled" || zipInfo.Status != "disabled" {
		t.Fatalf("newly installed plugins must start disabled: %s %s", dirInfo.Status, zipInfo.Status)
	}
	if _, err := os.Stat(manager.LogPath("test.directory")); err != nil && !os.IsNotExist(err) {
		t.Fatalf("unexpected log stat error: %v", err)
	}
}
