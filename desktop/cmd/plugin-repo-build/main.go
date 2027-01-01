// Command plugin-repo-build builds official LinkPilot plugin packages and the
// static repository index consumed by the desktop plugin repository client.
//
// The tool discovers every plugin.json under -plugins-dir, compiles each plugin
// for the requested GOOS/GOARCH targets (Go modules with `go build`, Cargo
// crates with `cargo build`), writes deterministic zip archives containing
// plugin.json, the runtime binary and optional `package/` overlay files, and
// emits a schema-validated repository index with relative package URLs.
//
// When an Ed25519 private key is supplied through the shared update-manifest
// key environment variable, each zip also embeds a signature.json covering the
// package content digest and the index carries a detached signature over the
// zip SHA-256 so clients can verify both layers with the existing trust store.
package main

import (
	"archive/zip"
	"context"
	"crypto/ed25519"
	"crypto/sha256"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"io/fs"
	"os"
	"os/exec"
	"path"
	"path/filepath"
	"runtime"
	"sort"
	"strings"
	"time"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/envcompat"
	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/plugins"
)

const (
	repositoryIndexFileName = "linkpilot-plugin-repository.json"

	// Reuses the update manifest signing key secret so release automation and
	// the plugin repository share one guarded Ed25519 signing configuration.
	signingPrivateKeyEnvSuffix = "UPDATE_MANIFEST_ED25519_PRIVATE_KEY"

	maxPackageFiles      = 256
	maxPackageTotalBytes = 32 << 20
	maxPackageFileBytes  = 16 << 20
	maxRepositoryIndex   = 2 << 20

	zipModTimeISO = "2020-01-01T00:00:00Z"
)

var (
	repositoryOSAllow   = map[string]struct{}{"windows": {}, "linux": {}, "darwin": {}, "any": {}}
	repositoryArchAllow = map[string]struct{}{"amd64": {}, "arm64": {}, "386": {}, "arm": {}, "any": {}}
)

// buildTarget is one GOOS/GOARCH (or equivalent Rust target) package platform.
type buildTarget struct {
	OS   string
	Arch string
}

func (t buildTarget) String() string {
	return t.OS + "/" + t.Arch
}

// executableName returns the package-relative runtime path for the target.
// Windows builds always carry an .exe suffix; the host resolves command.exe as
// a fallback when the manifest runtime.command omits the extension.
func (t buildTarget) executableName(command string) string {
	if t.OS == "windows" && !strings.HasSuffix(strings.ToLower(command), ".exe") {
		return command + ".exe"
	}
	return command
}

// pluginBuilder compiles one plugin for one target and writes the executable at
// destination/<target.executableName(manifest.Runtime.Command)>.
type pluginBuilder func(pluginDir string, manifest plugins.Manifest, target buildTarget, destination string) error

type repositoryBuildOptions struct {
	PluginsDir      string
	OutputDir       string
	Targets         []buildTarget
	RepoID          string
	RepoName        string
	RepoDescription string
	RepoHomepage    string
	RepoMaintainer  string
	UpdatedAt       string
	PublishedAt     string
	Changelog       string
	KeyID           string
	PrivateKey      ed25519.PrivateKey
	BuildPlugin     pluginBuilder
	Now             func() time.Time
	// PackageBaseURL optionally prefixes package file names with an absolute
	// URL directory. Release-hosted indexes need absolute package URLs because
	// clients resolve relative URLs against the post-redirect index URL.
	PackageBaseURL string
}

type repositoryBuildResult struct {
	IndexPath string
	Index     plugins.RepositoryIndex
	Signed    bool
}

type pluginVersionBuild struct {
	manifest plugins.Manifest
	version  *plugins.RepositoryVersion
}

type pluginBuild struct {
	manifest plugins.Manifest
	versions map[string]*pluginVersionBuild
}

func main() {
	var (
		pluginsDir     = flag.String("plugins-dir", "plugins", "directory containing plugin source directories with plugin.json")
		outputDir      = flag.String("output", "", "output directory for package zips and linkpilot-plugin-repository.json")
		targetsRaw     = flag.String("targets", runtime.GOOS+"/"+runtime.GOARCH, "comma-separated os/arch package targets")
		repoID         = flag.String("repo-id", plugins.OfficialRepositoryID, "repository metadata id")
		repoName       = flag.String("repo-name", "LinkPilot Official Plugins", "repository metadata name")
		repoDesc       = flag.String("repo-description", "Official LinkPilot plugin packages.", "repository metadata description")
		repoHome       = flag.String("repo-homepage", "https://github.com/LONGHEIHEI/LinkPilot", "repository metadata homepage")
		repoMaint      = flag.String("repo-maintainer", "LinkPilot", "repository metadata maintainer")
		updatedAt      = flag.String("updated-at", "", "repository updated_at in RFC3339 (defaults to now UTC)")
		published      = flag.String("published-at", "", "version published_at in RFC3339 (defaults to updated_at)")
		changelog      = flag.String("changelog", "", "optional changelog text attached to built versions")
		keyID          = flag.String("key-id", "linkpilot-release", "Ed25519 signing key id used when the signing key is configured")
		packageBaseURL = flag.String("package-base-url", "", "optional absolute URL directory used to emit absolute package URLs in the index")
	)
	flag.Parse()
	if strings.TrimSpace(*outputDir) == "" {
		fmt.Fprintln(os.Stderr, "plugin-repo-build: -output is required")
		os.Exit(2)
	}
	if flag.NArg() != 0 {
		fmt.Fprintf(os.Stderr, "plugin-repo-build: unexpected arguments: %s\n", strings.Join(flag.Args(), " "))
		os.Exit(2)
	}
	targets, err := parseTargets(*targetsRaw)
	if err != nil {
		fmt.Fprintln(os.Stderr, "plugin-repo-build:", err)
		os.Exit(1)
	}
	privateKey, err := signingPrivateKeyFromEnv()
	if err != nil {
		fmt.Fprintln(os.Stderr, "plugin-repo-build:", err)
		os.Exit(1)
	}
	result, err := buildPluginRepository(repositoryBuildOptions{
		PluginsDir:      *pluginsDir,
		OutputDir:       *outputDir,
		Targets:         targets,
		RepoID:          *repoID,
		RepoName:        *repoName,
		RepoDescription: *repoDesc,
		RepoHomepage:    *repoHome,
		RepoMaintainer:  *repoMaint,
		UpdatedAt:       *updatedAt,
		PublishedAt:     *published,
		Changelog:       *changelog,
		KeyID:           *keyID,
		PrivateKey:      privateKey,
		BuildPlugin:     buildPluginExecutable,
		Now:             time.Now,
		PackageBaseURL:  *packageBaseURL,
	})
	if err != nil {
		fmt.Fprintln(os.Stderr, "plugin-repo-build:", err)
		os.Exit(1)
	}
	if result.Signed {
		fmt.Printf("Built signed plugin repository with %d plugin(s) at %s (key_id=%s)\n", len(result.Index.Plugins), result.IndexPath, *keyID)
	} else {
		fmt.Printf("Built unsigned plugin repository with %d plugin(s) at %s\n", len(result.Index.Plugins), result.IndexPath)
	}
}

func signingPrivateKeyFromEnv() (ed25519.PrivateKey, error) {
	encoded := strings.TrimSpace(envcompat.Getenv(signingPrivateKeyEnvSuffix))
	if encoded == "" {
		return nil, nil
	}
	return decodeSigningPrivateKey(encoded)
}

func decodeSigningPrivateKey(encoded string) (ed25519.PrivateKey, error) {
	raw, err := base64.StdEncoding.DecodeString(strings.TrimSpace(encoded))
	if err != nil || len(raw) != ed25519.PrivateKeySize {
		return nil, errors.New("签名私钥必须是标准 Base64 编码的 64 字节 Ed25519 私钥")
	}
	return ed25519.PrivateKey(append([]byte(nil), raw...)), nil
}

func parseTargets(raw string) ([]buildTarget, error) {
	seen := map[string]struct{}{}
	var targets []buildTarget
	for _, part := range strings.Split(raw, ",") {
		value := strings.TrimSpace(part)
		if value == "" {
			continue
		}
		pieces := strings.Split(value, "/")
		if len(pieces) != 2 {
			return nil, fmt.Errorf("目标平台格式无效：%q（应为 os/arch）", value)
		}
		goos, goarch := strings.ToLower(pieces[0]), strings.ToLower(pieces[1])
		if _, ok := repositoryOSAllow[goos]; !ok {
			return nil, fmt.Errorf("不支持的目标操作系统：%q", goos)
		}
		if _, ok := repositoryArchAllow[goarch]; !ok {
			return nil, fmt.Errorf("不支持的目标架构：%q", goarch)
		}
		if goos == "any" || goarch == "any" {
			return nil, fmt.Errorf("构建目标不能使用 any：%q", value)
		}
		target := buildTarget{OS: goos, Arch: goarch}
		key := target.String()
		if _, duplicate := seen[key]; duplicate {
			return nil, fmt.Errorf("重复的目标平台：%s", key)
		}
		seen[key] = struct{}{}
		targets = append(targets, target)
	}
	if len(targets) == 0 {
		return nil, errors.New("至少需要一个目标平台")
	}
	sort.Slice(targets, func(i, j int) bool {
		if targets[i].OS != targets[j].OS {
			return targets[i].OS < targets[j].OS
		}
		return targets[i].Arch < targets[j].Arch
	})
	return targets, nil
}

func buildPluginRepository(options repositoryBuildOptions) (repositoryBuildResult, error) {
	if strings.TrimSpace(options.PluginsDir) == "" {
		return repositoryBuildResult{}, errors.New("插件目录不能为空")
	}
	if strings.TrimSpace(options.OutputDir) == "" {
		return repositoryBuildResult{}, errors.New("输出目录不能为空")
	}
	if len(options.Targets) == 0 {
		return repositoryBuildResult{}, errors.New("至少需要一个目标平台")
	}
	if options.BuildPlugin == nil {
		return repositoryBuildResult{}, errors.New("缺少插件构建器")
	}
	if options.Now == nil {
		options.Now = time.Now
	}
	packageBaseURL := strings.TrimSpace(options.PackageBaseURL)
	if packageBaseURL != "" {
		if strings.ContainsAny(packageBaseURL, "?#") {
			return repositoryBuildResult{}, errors.New("package-base-url 不能包含查询或片段")
		}
		if !strings.HasSuffix(packageBaseURL, "/") {
			packageBaseURL += "/"
		}
		normalized, err := plugins.ValidateRepositoryURL(packageBaseURL)
		if err != nil {
			return repositoryBuildResult{}, fmt.Errorf("package-base-url 无效：%w", err)
		}
		packageBaseURL = strings.TrimRight(normalized, "/") + "/"
	}
	updatedAt := strings.TrimSpace(options.UpdatedAt)
	if updatedAt == "" {
		updatedAt = options.Now().UTC().Format(time.RFC3339)
	}
	publishedAt := strings.TrimSpace(options.PublishedAt)
	if publishedAt == "" {
		publishedAt = updatedAt
	}
	keyID := strings.TrimSpace(options.KeyID)
	signing := len(options.PrivateKey) > 0
	if signing {
		if len(options.PrivateKey) != ed25519.PrivateKeySize {
			return repositoryBuildResult{}, errors.New("Ed25519 私钥长度无效")
		}
		if keyID == "" {
			return repositoryBuildResult{}, errors.New("签名时必须提供 key-id")
		}
	}

	pluginDirs, err := discoverPluginDirs(options.PluginsDir)
	if err != nil {
		return repositoryBuildResult{}, err
	}
	if len(pluginDirs) == 0 {
		return repositoryBuildResult{}, fmt.Errorf("在 %s 下未找到任何 plugin.json", options.PluginsDir)
	}

	outputDir, err := filepath.Abs(options.OutputDir)
	if err != nil {
		return repositoryBuildResult{}, fmt.Errorf("解析输出目录失败：%w", err)
	}
	if err := os.MkdirAll(outputDir, 0o755); err != nil {
		return repositoryBuildResult{}, fmt.Errorf("创建输出目录失败：%w", err)
	}
	stageDir, err := os.MkdirTemp(outputDir, ".plugin-repo-stage-*")
	if err != nil {
		return repositoryBuildResult{}, fmt.Errorf("创建暂存目录失败：%w", err)
	}
	defer os.RemoveAll(stageDir)

	builds := map[string]*pluginBuild{}
	packageNames := map[string]string{}
	targets := append([]buildTarget(nil), options.Targets...)
	sort.Slice(targets, func(i, j int) bool {
		return targets[i].String() < targets[j].String()
	})
	for _, pluginDir := range pluginDirs {
		manifestRaw, err := os.ReadFile(filepath.Join(pluginDir, plugins.ManifestName))
		if err != nil {
			return repositoryBuildResult{}, fmt.Errorf("读取 %s 失败：%w", pluginDir, err)
		}
		manifest, err := plugins.ParseManifest(manifestRaw)
		if err != nil {
			return repositoryBuildResult{}, fmt.Errorf("插件清单 %s 无效：%w", pluginDir, err)
		}
		build, ok := builds[manifest.ID]
		if !ok {
			build = &pluginBuild{
				manifest: manifest,
				versions: map[string]*pluginVersionBuild{},
			}
			builds[manifest.ID] = build
		} else if build.manifest.Name != manifest.Name || build.manifest.Description != manifest.Description || build.manifest.Homepage != manifest.Homepage {
			return repositoryBuildResult{}, fmt.Errorf("插件 %s 的多个构建目录元数据不一致", manifest.ID)
		}
		versionBuild, ok := build.versions[manifest.Version]
		if !ok {
			versionBuild = &pluginVersionBuild{
				manifest: manifest,
				version: &plugins.RepositoryVersion{
					Version:     manifest.Version,
					HostAPI:     manifest.HostAPI,
					PublishedAt: publishedAt,
					Changelog:   options.Changelog,
					Packages:    []plugins.RepositoryPackage{},
				},
			}
			build.versions[manifest.Version] = versionBuild
		} else if versionBuild.manifest.HostAPI != manifest.HostAPI {
			return repositoryBuildResult{}, fmt.Errorf("插件 %s %s 的 host_api 在多个构建目录中不一致", manifest.ID, manifest.Version)
		}

		for _, target := range targets {
			files, err := buildPackageFiles(pluginDir, manifestRaw, manifest, target, options.BuildPlugin, stageDir)
			if err != nil {
				return repositoryBuildResult{}, err
			}
			if signing {
				digest := plugins.ComputePackageDigest(files)
				signature := ed25519.Sign(options.PrivateKey, plugins.SignatureMessage(digest))
				document := plugins.SignatureDocument{
					Version:   1,
					Algorithm: "ed25519",
					KeyID:     keyID,
					Signature: base64.StdEncoding.EncodeToString(signature),
				}
				raw, err := json.MarshalIndent(document, "", "  ")
				if err != nil {
					return repositoryBuildResult{}, fmt.Errorf("编码 signature.json 失败：%w", err)
				}
				raw = append(raw, '\n')
				if len(raw) > 8<<10 {
					return repositoryBuildResult{}, errors.New("signature.json 超过大小限制")
				}
				files[plugins.SignatureFileName] = raw
			}
			packageName := fmt.Sprintf("linkpilot-plugin-%s-%s-%s-%s.zip", manifest.ID, manifest.Version, target.OS, target.Arch)
			if previous, duplicate := packageNames[packageName]; duplicate {
				return repositoryBuildResult{}, fmt.Errorf("平台包文件名冲突：%s（%s 与 %s）", packageName, previous, pluginDir)
			}
			packageNames[packageName] = pluginDir
			zipPath := filepath.Join(stageDir, packageName)
			if err := writePackageZip(zipPath, files); err != nil {
				return repositoryBuildResult{}, fmt.Errorf("写入插件包 %s 失败：%w", packageName, err)
			}
			size, checksum, err := hashFile(zipPath)
			if err != nil {
				return repositoryBuildResult{}, err
			}
			if size <= 0 || size > plugins.MaxPluginPackageBytes {
				return repositoryBuildResult{}, fmt.Errorf("插件包 %s 大小超出限制", packageName)
			}
			var packageSignature *plugins.RepositoryPackageSignature
			if signing {
				detached := ed25519.Sign(options.PrivateKey, plugins.PackageFileSignatureMessage(checksum))
				packageSignature = &plugins.RepositoryPackageSignature{
					KeyID:     keyID,
					Algorithm: "ed25519",
					Signature: base64.StdEncoding.EncodeToString(detached),
				}
			}
			packageURL := packageName
			if packageBaseURL != "" {
				packageURL = packageBaseURL + packageName
			}
			versionBuild.version.Packages = append(versionBuild.version.Packages, plugins.RepositoryPackage{
				OS:        target.OS,
				Arch:      target.Arch,
				URL:       packageURL,
				SHA256:    checksum,
				SizeBytes: size,
				Signature: packageSignature,
			})
		}
	}

	index := plugins.RepositoryIndex{
		SchemaVersion: plugins.RepositorySchemaVersion,
		Schema:        plugins.RepositorySchema,
		Metadata: plugins.RepositoryMetadata{
			ID:          options.RepoID,
			Name:        options.RepoName,
			Description: options.RepoDescription,
			Homepage:    options.RepoHomepage,
			Maintainer:  options.RepoMaintainer,
			UpdatedAt:   updatedAt,
		},
		Plugins: make([]plugins.RepositoryPlugin, 0, len(builds)),
	}
	pluginIDs := make([]string, 0, len(builds))
	for id := range builds {
		pluginIDs = append(pluginIDs, id)
	}
	sort.Strings(pluginIDs)
	for _, id := range pluginIDs {
		build := builds[id]
		versions := make([]plugins.RepositoryVersion, 0, len(build.versions))
		for _, versionBuild := range build.versions {
			sort.Slice(versionBuild.version.Packages, func(i, j int) bool {
				left := versionBuild.version.Packages[i]
				right := versionBuild.version.Packages[j]
				if left.OS != right.OS {
					return left.OS < right.OS
				}
				return left.Arch < right.Arch
			})
			versions = append(versions, *versionBuild.version)
		}
		sort.Slice(versions, func(i, j int) bool {
			left, leftErr := plugins.ParseVersion(versions[i].Version)
			right, rightErr := plugins.ParseVersion(versions[j].Version)
			if leftErr != nil || rightErr != nil {
				return versions[i].Version > versions[j].Version
			}
			return left.Compare(right) > 0
		})
		index.Plugins = append(index.Plugins, plugins.RepositoryPlugin{
			ID:          build.manifest.ID,
			Name:        build.manifest.Name,
			Description: build.manifest.Description,
			Homepage:    build.manifest.Homepage,
			Versions:    versions,
		})
	}

	indexRaw, err := json.MarshalIndent(index, "", "  ")
	if err != nil {
		return repositoryBuildResult{}, fmt.Errorf("编码仓库索引失败：%w", err)
	}
	indexRaw = append(indexRaw, '\n')
	if len(indexRaw) > maxRepositoryIndex {
		return repositoryBuildResult{}, errors.New("仓库索引超过大小限制")
	}
	if _, err := plugins.ParseRepositoryIndex(indexRaw, "https://example.invalid/"+repositoryIndexFileName); err != nil {
		return repositoryBuildResult{}, fmt.Errorf("生成的仓库索引无效：%w", err)
	}
	indexStagePath := filepath.Join(stageDir, repositoryIndexFileName)
	if err := os.WriteFile(indexStagePath, indexRaw, 0o644); err != nil {
		return repositoryBuildResult{}, fmt.Errorf("写入仓库索引失败：%w", err)
	}

	entries, err := os.ReadDir(stageDir)
	if err != nil {
		return repositoryBuildResult{}, fmt.Errorf("读取暂存目录失败：%w", err)
	}
	var files []string
	for _, entry := range entries {
		if entry.IsDir() {
			continue
		}
		files = append(files, entry.Name())
	}
	sort.Strings(files)
	// Publish packages first and the index last so readers never observe an
	// index referencing a package that has not been replaced yet.
	for _, name := range files {
		if name == repositoryIndexFileName {
			continue
		}
		if err := publishStagedFile(filepath.Join(stageDir, name), filepath.Join(outputDir, name)); err != nil {
			return repositoryBuildResult{}, err
		}
	}
	if err := publishStagedFile(indexStagePath, filepath.Join(outputDir, repositoryIndexFileName)); err != nil {
		return repositoryBuildResult{}, err
	}
	return repositoryBuildResult{
		IndexPath: filepath.Join(outputDir, repositoryIndexFileName),
		Index:     index,
		Signed:    signing,
	}, nil
}

func discoverPluginDirs(root string) ([]string, error) {
	rootAbs, err := filepath.Abs(root)
	if err != nil {
		return nil, fmt.Errorf("解析插件目录失败：%w", err)
	}
	info, err := os.Stat(rootAbs)
	if err != nil {
		return nil, fmt.Errorf("读取插件目录失败：%w", err)
	}
	if !info.IsDir() {
		return nil, fmt.Errorf("插件目录不是目录：%s", root)
	}
	skipDirs := map[string]struct{}{
		".git": {}, "target": {}, "vendor": {}, "node_modules": {}, "bin": {}, "obj": {},
	}
	var dirs []string
	err = filepath.WalkDir(rootAbs, func(current string, entry fs.DirEntry, walkErr error) error {
		if walkErr != nil {
			return walkErr
		}
		if !entry.IsDir() {
			return nil
		}
		if current != rootAbs {
			if _, skip := skipDirs[entry.Name()]; skip {
				return filepath.SkipDir
			}
		}
		manifestPath := filepath.Join(current, plugins.ManifestName)
		if stat, statErr := os.Stat(manifestPath); statErr == nil && !stat.IsDir() {
			dirs = append(dirs, current)
			return filepath.SkipDir
		} else if statErr != nil && !os.IsNotExist(statErr) {
			return statErr
		}
		return nil
	})
	if err != nil {
		return nil, fmt.Errorf("扫描插件目录失败：%w", err)
	}
	sort.Strings(dirs)
	return dirs, nil
}

func buildPackageFiles(pluginDir string, manifestRaw []byte, manifest plugins.Manifest, target buildTarget, builder pluginBuilder, stageDir string) (map[string][]byte, error) {
	workDir, err := os.MkdirTemp(stageDir, "work-*")
	if err != nil {
		return nil, fmt.Errorf("创建构建目录失败：%w", err)
	}
	defer os.RemoveAll(workDir)
	if err := builder(pluginDir, manifest, target, workDir); err != nil {
		return nil, fmt.Errorf("构建插件 %s（%s）失败：%w", manifest.ID, target, err)
	}
	binaryName := target.executableName(manifest.Runtime.Command)
	binaryPath := filepath.Join(workDir, filepath.FromSlash(binaryName))
	binaryRaw, err := os.ReadFile(binaryPath)
	if err != nil {
		return nil, fmt.Errorf("插件 %s（%s）缺少构建出的可执行文件 %s：%w", manifest.ID, target, binaryName, err)
	}
	files := map[string][]byte{
		plugins.ManifestName: append([]byte(nil), manifestRaw...),
		binaryName:           binaryRaw,
	}
	overlay := filepath.Join(pluginDir, "package")
	if stat, statErr := os.Stat(overlay); statErr == nil {
		if !stat.IsDir() {
			return nil, fmt.Errorf("插件 %s 的 package 覆盖路径不是目录", manifest.ID)
		}
		err := filepath.WalkDir(overlay, func(current string, entry fs.DirEntry, walkErr error) error {
			if walkErr != nil {
				return walkErr
			}
			if current == overlay || entry.IsDir() {
				return nil
			}
			if entry.Type()&os.ModeSymlink != 0 || !entry.Type().IsRegular() {
				return fmt.Errorf("插件 %s 的 package 目录包含不支持的文件类型：%s", manifest.ID, entry.Name())
			}
			relative, err := filepath.Rel(overlay, current)
			if err != nil {
				return err
			}
			name := filepath.ToSlash(relative)
			if name == plugins.ManifestName || name == plugins.SignatureFileName {
				return fmt.Errorf("插件 %s 的 package 目录不能覆盖 %s", manifest.ID, name)
			}
			if _, duplicate := files[name]; duplicate {
				return fmt.Errorf("插件 %s 的 package 文件与包内其他文件重名：%s", manifest.ID, name)
			}
			if info, infoErr := entry.Info(); infoErr == nil && info.Size() > maxPackageFileBytes {
				return fmt.Errorf("插件 %s 的 package 文件超过大小限制：%s", manifest.ID, name)
			}
			data, err := os.ReadFile(current)
			if err != nil {
				return err
			}
			files[name] = data
			return nil
		})
		if err != nil {
			return nil, fmt.Errorf("读取插件 %s 的 package 目录失败：%w", manifest.ID, err)
		}
	} else if !os.IsNotExist(statErr) {
		return nil, fmt.Errorf("读取插件 %s 的 package 目录失败：%w", manifest.ID, statErr)
	}
	if err := validatePackageFiles(files); err != nil {
		return nil, fmt.Errorf("插件 %s（%s）包内容无效：%w", manifest.ID, target, err)
	}
	return files, nil
}

func validatePackageFiles(files map[string][]byte) error {
	if len(files) > maxPackageFiles {
		return fmt.Errorf("插件包文件数量超过 %d", maxPackageFiles)
	}
	var total int64
	for name, data := range files {
		if len(data) > maxPackageFileBytes {
			return fmt.Errorf("插件文件 %s 超过大小限制", name)
		}
		total += int64(len(data))
		if total > maxPackageTotalBytes {
			return fmt.Errorf("插件包总大小超过 %d MiB", maxPackageTotalBytes>>20)
		}
	}
	return nil
}

func writePackageZip(destination string, files map[string][]byte) error {
	names := make([]string, 0, len(files))
	for name := range files {
		names = append(names, name)
	}
	sort.Strings(names)
	modTime, err := time.Parse(time.RFC3339, zipModTimeISO)
	if err != nil {
		return err
	}
	output, err := os.Create(destination)
	if err != nil {
		return err
	}
	success := false
	defer func() {
		if !success {
			_ = output.Close()
			_ = os.Remove(destination)
		}
	}()
	writer := zip.NewWriter(output)
	for _, name := range names {
		header := &zip.FileHeader{
			Name:     name,
			Method:   zip.Deflate,
			Modified: modTime,
		}
		mode := os.FileMode(0o644)
		if name != plugins.ManifestName && name != plugins.SignatureFileName && path.Ext(name) == "" {
			mode = 0o755
		}
		header.SetMode(mode)
		entry, err := writer.CreateHeader(header)
		if err != nil {
			_ = writer.Close()
			return err
		}
		if _, err := entry.Write(files[name]); err != nil {
			_ = writer.Close()
			return err
		}
	}
	if err := writer.Close(); err != nil {
		return err
	}
	if err := output.Close(); err != nil {
		return err
	}
	success = true
	return nil
}

func hashFile(path string) (int64, string, error) {
	file, err := os.Open(path)
	if err != nil {
		return 0, "", fmt.Errorf("打开文件失败：%w", err)
	}
	defer file.Close()
	hasher := sha256.New()
	size, err := io.Copy(hasher, file)
	if err != nil {
		return 0, "", fmt.Errorf("读取文件失败：%w", err)
	}
	return size, hex.EncodeToString(hasher.Sum(nil)), nil
}

func publishStagedFile(stagePath, destination string) error {
	data, err := os.ReadFile(stagePath)
	if err != nil {
		return fmt.Errorf("读取暂存文件失败：%w", err)
	}
	if err := writeFileAtomic(destination, data, 0o644); err != nil {
		return fmt.Errorf("写入输出文件 %s 失败：%w", filepath.Base(destination), err)
	}
	return nil
}

func writeFileAtomic(destination string, data []byte, mode os.FileMode) error {
	directory := filepath.Dir(destination)
	temp, err := os.CreateTemp(directory, ".plugin-repo-tmp-*")
	if err != nil {
		return err
	}
	tempPath := temp.Name()
	cleanup := true
	defer func() {
		if cleanup {
			_ = os.Remove(tempPath)
		}
	}()
	if _, err := temp.Write(data); err != nil {
		_ = temp.Close()
		return err
	}
	if err := temp.Chmod(mode); err != nil && runtime.GOOS != "windows" {
		_ = temp.Close()
		return err
	}
	if err := temp.Close(); err != nil {
		return err
	}
	if err := os.Rename(tempPath, destination); err != nil {
		// Windows os.Rename does not always replace an existing destination.
		if removeErr := os.Remove(destination); removeErr == nil || os.IsNotExist(removeErr) {
			if retryErr := os.Rename(tempPath, destination); retryErr == nil {
				cleanup = false
				return nil
			}
		}
		return err
	}
	cleanup = false
	return nil
}

func buildPluginExecutable(pluginDir string, manifest plugins.Manifest, target buildTarget, destination string) error {
	binaryName := target.executableName(manifest.Runtime.Command)
	outputPath := filepath.Join(destination, filepath.FromSlash(binaryName))
	if err := os.MkdirAll(filepath.Dir(outputPath), 0o755); err != nil {
		return err
	}
	if _, err := os.Stat(filepath.Join(pluginDir, "go.mod")); err == nil {
		return runGoBuild(pluginDir, manifest, target, outputPath)
	}
	if _, err := os.Stat(filepath.Join(pluginDir, "Cargo.toml")); err == nil {
		return runCargoBuild(pluginDir, manifest, target, outputPath)
	}
	return fmt.Errorf("插件 %s 既没有 go.mod 也没有 Cargo.toml，无法构建", manifest.ID)
}

func runGoBuild(pluginDir string, manifest plugins.Manifest, target buildTarget, outputPath string) error {
	command := exec.CommandContext(context.Background(), "go",
		"build",
		"-trimpath",
		"-buildvcs=false",
		"-ldflags=-s -w -buildid=",
		"-o", outputPath,
		".",
	)
	command.Dir = pluginDir
	command.Env = append(os.Environ(),
		"GOOS="+target.OS,
		"GOARCH="+target.Arch,
		"CGO_ENABLED=0",
	)
	output, err := command.CombinedOutput()
	if err != nil {
		return fmt.Errorf("go build 失败：%w：%s", err, strings.TrimSpace(string(output)))
	}
	if _, err := os.Stat(outputPath); err != nil {
		return fmt.Errorf("go build 未生成 %s：%w", manifest.Runtime.Command, err)
	}
	return nil
}

func runCargoBuild(pluginDir string, manifest plugins.Manifest, target buildTarget, outputPath string) error {
	hostTarget := buildTarget{OS: runtime.GOOS, Arch: runtime.GOARCH}
	args := []string{"build", "--release", "--offline"}
	var binaryDirectory string
	if target == hostTarget {
		binaryDirectory = filepath.Join(pluginDir, "target", "release")
	} else {
		triple, ok := rustTargetTriple(target)
		if !ok {
			return fmt.Errorf("不支持的 Rust 交叉编译目标：%s", target)
		}
		args = append(args, "--target", triple)
		binaryDirectory = filepath.Join(pluginDir, "target", triple, "release")
	}
	command := exec.CommandContext(context.Background(), "cargo", args...)
	command.Dir = pluginDir
	output, err := command.CombinedOutput()
	if err != nil {
		return fmt.Errorf("cargo build 失败：%w：%s", err, strings.TrimSpace(string(output)))
	}
	binaryName := target.executableName(path.Base(strings.ReplaceAll(manifest.Runtime.Command, "\\", "/")))
	sourcePath := filepath.Join(binaryDirectory, filepath.FromSlash(binaryName))
	source, err := os.Open(sourcePath)
	if err != nil {
		return fmt.Errorf("读取 cargo 产物 %s 失败：%w", binaryName, err)
	}
	defer source.Close()
	stat, err := source.Stat()
	if err != nil {
		return err
	}
	if stat.Size() <= 0 || stat.Size() > maxPackageFileBytes {
		return fmt.Errorf("cargo 产物大小超出限制：%s", binaryName)
	}
	destination, err := os.OpenFile(outputPath, os.O_WRONLY|os.O_CREATE|os.O_TRUNC, 0o755)
	if err != nil {
		return err
	}
	if _, err := io.Copy(destination, source); err != nil {
		_ = destination.Close()
		return err
	}
	if err := destination.Close(); err != nil {
		return err
	}
	return nil
}

func rustTargetTriple(target buildTarget) (string, bool) {
	key := target.OS + "/" + target.Arch
	triples := map[string]string{
		"windows/amd64": "x86_64-pc-windows-msvc",
		"windows/arm64": "aarch64-pc-windows-msvc",
		"windows/386":   "i686-pc-windows-msvc",
		"linux/amd64":   "x86_64-unknown-linux-gnu",
		"linux/arm64":   "aarch64-unknown-linux-gnu",
		"linux/386":     "i686-unknown-linux-gnu",
		"linux/arm":     "armv7-unknown-linux-gnueabihf",
		"darwin/amd64":  "x86_64-apple-darwin",
		"darwin/arm64":  "aarch64-apple-darwin",
	}
	triple, ok := triples[key]
	return triple, ok
}
