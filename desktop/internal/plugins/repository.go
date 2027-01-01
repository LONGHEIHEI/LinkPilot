package plugins

import (
	"bytes"
	"crypto/ed25519"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"net/url"
	"regexp"
	"sort"
	"strings"
	"time"
	"unicode/utf8"
)

// Repository catalog format constants. The catalog is a static JSON document
// served over HTTPS (HTTP is accepted only for loopback test servers) and is
// validated strictly so malformed third-party repositories cannot smuggle
// unsafe identifiers, paths or package descriptors into the host.
const (
	RepositorySchemaVersion = 1
	RepositorySchema        = "linkpilot-plugin-repository-v1"

	// OfficialRepositoryID is reserved for the built-in official repository.
	OfficialRepositoryID = "official"
	// OfficialRepositoryURL is the index URL of the built-in official
	// repository. It follows the GitHub release asset published by CI.
	OfficialRepositoryURL = "https://github.com/LONGHEIHEI/LinkPilot/releases/latest/download/linkpilot-plugin-repository.json"

	MaxRepositoryIndexBytes  = 2 << 20
	MaxRepositoryPlugins     = 256
	MaxRepositoryVersions    = 64
	MaxRepositoryPackages    = 16
	MaxRepositoryTextBytes   = 4096
	MaxPluginPackageBytes    = 128 << 20
	maxRepositoryURLLength   = 2048
	maxRepositoryIDLength    = 64
	repositorySignatureLabel = "ed25519"
)

var (
	repositoryIDPattern  = regexp.MustCompile(`^[a-z0-9]([a-z0-9._-]{0,62}[a-z0-9])?$`)
	repositorySHA256Hex  = regexp.MustCompile(`^[0-9a-f]{64}$`)
	repositoryOSAllow    = map[string]struct{}{"windows": {}, "linux": {}, "darwin": {}, "any": {}}
	repositoryArchAllow  = map[string]struct{}{"amd64": {}, "arm64": {}, "386": {}, "arm": {}, "any": {}}
	errRepositoryDiscard = errors.New("repository document rejected")
)

// RepositoryMetadata identifies the repository described by an index.
type RepositoryMetadata struct {
	ID          string `json:"id"`
	Name        string `json:"name"`
	Description string `json:"description"`
	Homepage    string `json:"homepage,omitempty"`
	Maintainer  string `json:"maintainer"`
	UpdatedAt   string `json:"updated_at"`
}

// RepositoryPackageSignature is the optional detached Ed25519 signature over
// the package archive bytes. Signed bytes are
// "linkpilot-plugin-package-v1\n" + lowercase zip SHA-256 hex.
type RepositoryPackageSignature struct {
	KeyID     string `json:"key_id"`
	Algorithm string `json:"algorithm"`
	Signature string `json:"signature"`
}

// RepositoryPackage describes one downloadable platform package archive. URL
// is normalized to an absolute http(s) URL when the index is parsed.
type RepositoryPackage struct {
	OS        string                      `json:"os"`
	Arch      string                      `json:"arch"`
	URL       string                      `json:"url"`
	SHA256    string                      `json:"sha256"`
	SizeBytes int64                       `json:"size_bytes"`
	Signature *RepositoryPackageSignature `json:"signature,omitempty"`
}

// RepositoryVersion is one published version of a plugin.
type RepositoryVersion struct {
	Version     string              `json:"version"`
	HostAPI     string              `json:"host_api"`
	PublishedAt string              `json:"published_at,omitempty"`
	Changelog   string              `json:"changelog,omitempty"`
	Yanked      bool                `json:"yanked,omitempty"`
	Packages    []RepositoryPackage `json:"packages"`
	// parsedVersion is filled during validation (unexported so it is never
	// serialized into routing/catalog IPC payloads).
	parsedVersion Version `json:"-"`
}

// RepositoryPlugin is one plugin entry with all of its published versions.
type RepositoryPlugin struct {
	ID          string              `json:"id"`
	Name        string              `json:"name"`
	Description string              `json:"description"`
	Homepage    string              `json:"homepage,omitempty"`
	Versions    []RepositoryVersion `json:"versions"`
}

// RepositoryIndex is the validated static catalog document.
type RepositoryIndex struct {
	SchemaVersion int                `json:"schema_version"`
	Schema        string             `json:"schema"`
	Metadata      RepositoryMetadata `json:"metadata"`
	Plugins       []RepositoryPlugin `json:"plugins"`
}

// PackageFileSignatureMessage returns the exact bytes signed by the detached
// catalog package signature. The digest is the lowercase SHA-256 of the zip
// archive bytes, not the internal package content digest.
func PackageFileSignatureMessage(sha256Hex string) []byte {
	return []byte("linkpilot-plugin-package-v1\n" + strings.ToLower(strings.TrimSpace(sha256Hex)))
}

// DecodeRepositorySignature decodes an Ed25519 signature encoded as standard
// base64 or hex into raw signature bytes.
func DecodeRepositorySignature(encoded string) ([]byte, error) {
	value := strings.TrimSpace(encoded)
	if value == "" {
		return nil, errors.New("签名内容不能为空")
	}
	if len(value) == ed25519.SignatureSize*2 {
		if raw, err := hex.DecodeString(value); err == nil && len(raw) == ed25519.SignatureSize {
			return raw, nil
		}
	}
	if raw, err := base64.StdEncoding.DecodeString(value); err == nil && len(raw) == ed25519.SignatureSize {
		return raw, nil
	}
	if raw, err := base64.RawStdEncoding.DecodeString(value); err == nil && len(raw) == ed25519.SignatureSize {
		return raw, nil
	}
	return nil, errors.New("签名必须是 Base64 或十六进制编码的 64 字节 Ed25519 签名")
}

// ValidateRepositoryURL validates and normalizes a repository index URL.
// HTTPS is required except for loopback hosts (for local/test servers).
func ValidateRepositoryURL(raw string) (string, error) {
	value := strings.TrimSpace(raw)
	if value == "" || len(value) > maxRepositoryURLLength {
		return "", errors.New("仓库地址不能为空且不能超过 2048 字节")
	}
	if strings.ContainsAny(value, "\\ \t\r\n") {
		return "", errors.New("仓库地址包含不允许的空白或反斜杠")
	}
	if strings.Contains(value, "#") {
		return "", errors.New("仓库地址不能包含片段（#）")
	}
	parsed, err := url.Parse(value)
	if err != nil {
		return "", fmt.Errorf("仓库地址无效：%w", err)
	}
	if parsed.Opaque != "" || parsed.Host == "" {
		return "", errors.New("仓库地址必须是完整的 http(s) URL")
	}
	if parsed.User != nil {
		return "", errors.New("仓库地址不能包含内嵌凭据")
	}
	if parsed.Fragment != "" {
		return "", errors.New("仓库地址不能包含片段（#）")
	}
	for _, segment := range strings.Split(parsed.Path, "/") {
		if segment == ".." {
			return "", errors.New("仓库地址不能包含路径穿越")
		}
	}
	scheme := strings.ToLower(parsed.Scheme)
	if scheme != "https" && scheme != "http" {
		return "", errors.New("仓库地址只支持 https（本机回环地址可使用 http）")
	}
	hostname := strings.ToLower(parsed.Hostname())
	if hostname == "" {
		return "", errors.New("仓库地址缺少主机名")
	}
	if scheme == "http" && !isLoopbackHostname(hostname) {
		return "", errors.New("非本机仓库地址必须使用 https")
	}
	parsed.Scheme = scheme
	parsed.Host = strings.ToLower(parsed.Host)
	if parsed.Path == "" {
		parsed.Path = "/"
	}
	return parsed.String(), nil
}

func isLoopbackHostname(hostname string) bool {
	lower := strings.ToLower(strings.TrimSpace(hostname))
	if lower == "localhost" {
		return true
	}
	if ip := net.ParseIP(lower); ip != nil {
		return ip.IsLoopback()
	}
	return false
}

// ResolveRepositoryPackageURL resolves a package URL from the index against
// the index URL and applies the same https/loopback policy.
func ResolveRepositoryPackageURL(indexURL, raw string) (string, error) {
	value := strings.TrimSpace(raw)
	if value == "" || len(value) > maxRepositoryURLLength {
		return "", errors.New("包地址不能为空且不能超过 2048 字节")
	}
	reference, err := url.Parse(value)
	if err != nil {
		return "", fmt.Errorf("包地址无效：%w", err)
	}
	if reference.Opaque != "" {
		return "", errors.New("包地址格式无效")
	}
	if reference.User != nil {
		return "", errors.New("包地址不能包含内嵌凭据")
	}
	if reference.Fragment != "" {
		return "", errors.New("包地址不能包含片段（#）")
	}
	if reference.Scheme == "" && strings.HasPrefix(value, "//") {
		return "", errors.New("包地址不支持协议相对路径")
	}
	for _, segment := range strings.Split(reference.Path, "/") {
		if segment == ".." {
			return "", errors.New("包地址不能包含路径穿越")
		}
	}
	if reference.IsAbs() {
		return ValidateRepositoryURL(value)
	}
	base, err := url.Parse(indexURL)
	if err != nil {
		return "", fmt.Errorf("仓库索引地址无效：%w", err)
	}
	resolved := base.ResolveReference(reference)
	return ValidateRepositoryURL(resolved.String())
}

// ParseRepositoryIndex decodes, validates and normalizes a repository index
// document. indexURL is the final URL the index was fetched from; it is used
// to resolve relative package URLs.
func ParseRepositoryIndex(data []byte, indexURL string) (RepositoryIndex, error) {
	if len(bytes.TrimSpace(data)) == 0 {
		return RepositoryIndex{}, errors.New("仓库索引为空")
	}
	if len(data) > MaxRepositoryIndexBytes {
		return RepositoryIndex{}, fmt.Errorf("仓库索引不能超过 %d KiB", MaxRepositoryIndexBytes>>10)
	}
	if !utf8.Valid(data) {
		return RepositoryIndex{}, errors.New("仓库索引必须是有效的 UTF-8 文本")
	}
	normalizedIndexURL, err := ValidateRepositoryURL(indexURL)
	if err != nil {
		return RepositoryIndex{}, err
	}
	decoder := json.NewDecoder(bytes.NewReader(data))
	decoder.DisallowUnknownFields()
	var index RepositoryIndex
	if err := decoder.Decode(&index); err != nil {
		return RepositoryIndex{}, fmt.Errorf("仓库索引格式无效：%w", err)
	}
	var extra any
	if err := decoder.Decode(&extra); !errors.Is(err, io.EOF) {
		return RepositoryIndex{}, errors.New("仓库索引只能包含一个 JSON 对象")
	}
	if err := validateRepositoryIndex(&index, normalizedIndexURL); err != nil {
		return RepositoryIndex{}, err
	}
	return index, nil
}

func validateRepositoryIndex(index *RepositoryIndex, indexURL string) error {
	if index.SchemaVersion != RepositorySchemaVersion {
		return fmt.Errorf("不支持的仓库索引版本：%d", index.SchemaVersion)
	}
	if index.Schema != RepositorySchema {
		return fmt.Errorf("不支持的仓库索引格式：%q", index.Schema)
	}
	if err := validateRepositoryMetadata(&index.Metadata); err != nil {
		return err
	}
	if index.Plugins == nil {
		return errors.New("仓库索引缺少 plugins 数组")
	}
	if len(index.Plugins) > MaxRepositoryPlugins {
		return fmt.Errorf("仓库索引插件数量超过 %d 个上限", MaxRepositoryPlugins)
	}
	seenPlugins := map[string]struct{}{}
	for pluginIndex := range index.Plugins {
		plugin := &index.Plugins[pluginIndex]
		if len(plugin.ID) < 3 || len(plugin.ID) > 64 || !pluginIDPattern.MatchString(plugin.ID) || strings.Contains(plugin.ID, "..") {
			return fmt.Errorf("仓库索引包含无效插件 ID：%q", plugin.ID)
		}
		if _, duplicate := seenPlugins[plugin.ID]; duplicate {
			return fmt.Errorf("仓库索引包含重复插件 ID：%s", plugin.ID)
		}
		seenPlugins[plugin.ID] = struct{}{}
		if err := validateRepositoryText("插件名称", plugin.Name, true, 120); err != nil {
			return err
		}
		if err := validateRepositoryText("插件描述", plugin.Description, false, 1000); err != nil {
			return err
		}
		if err := validateRepositoryHomepage(plugin.Homepage); err != nil {
			return err
		}
		if len(plugin.Versions) == 0 || len(plugin.Versions) > MaxRepositoryVersions {
			return fmt.Errorf("插件 %s 的版本数量必须在 1-%d 之间", plugin.ID, MaxRepositoryVersions)
		}
		seenVersions := map[string]struct{}{}
		for versionIndex := range plugin.Versions {
			version := &plugin.Versions[versionIndex]
			if err := validateRepositoryVersion(version, indexURL); err != nil {
				return fmt.Errorf("插件 %s 的版本条目无效：%w", plugin.ID, err)
			}
			if _, duplicate := seenVersions[version.Version]; duplicate {
				return fmt.Errorf("插件 %s 包含重复版本：%s", plugin.ID, version.Version)
			}
			seenVersions[version.Version] = struct{}{}
		}
		sort.SliceStable(plugin.Versions, func(i, j int) bool {
			return plugin.Versions[i].parsedVersion.Compare(plugin.Versions[j].parsedVersion) > 0
		})
	}
	sort.SliceStable(index.Plugins, func(i, j int) bool {
		return index.Plugins[i].ID < index.Plugins[j].ID
	})
	return nil
}

func validateRepositoryMetadata(metadata *RepositoryMetadata) error {
	if len(metadata.ID) < 3 || len(metadata.ID) > maxRepositoryIDLength || !repositoryIDPattern.MatchString(metadata.ID) || strings.Contains(metadata.ID, "..") {
		return fmt.Errorf("仓库 ID 无效：%q", metadata.ID)
	}
	if err := validateRepositoryText("仓库名称", metadata.Name, true, 120); err != nil {
		return err
	}
	if err := validateRepositoryText("仓库描述", metadata.Description, false, 1000); err != nil {
		return err
	}
	if err := validateRepositoryText("仓库维护者", metadata.Maintainer, true, 120); err != nil {
		return err
	}
	if err := validateRepositoryHomepage(metadata.Homepage); err != nil {
		return err
	}
	if err := validateRepositoryTime("仓库更新时间", metadata.UpdatedAt); err != nil {
		return err
	}
	return nil
}

func validateRepositoryVersion(version *RepositoryVersion, indexURL string) error {
	if version.Version == "" || strings.TrimSpace(version.Version) != version.Version {
		return errors.New("版本号不能为空或包含首尾空白")
	}
	parsed, err := ParseVersion(version.Version)
	if err != nil {
		return err
	}
	version.parsedVersion = parsed
	constraint, err := ParseConstraint(version.HostAPI)
	if err != nil {
		return err
	}
	_ = constraint
	if version.PublishedAt != "" {
		if err := validateRepositoryTime("发布时间", version.PublishedAt); err != nil {
			return err
		}
	}
	if err := validateRepositoryText("更新日志", version.Changelog, false, MaxRepositoryTextBytes); err != nil {
		return err
	}
	if version.Packages == nil || len(version.Packages) == 0 || len(version.Packages) > MaxRepositoryPackages {
		return fmt.Errorf("平台包数量必须在 1-%d 之间", MaxRepositoryPackages)
	}
	seenPlatforms := map[string]struct{}{}
	for packageIndex := range version.Packages {
		pkg := &version.Packages[packageIndex]
		if _, ok := repositoryOSAllow[pkg.OS]; !ok {
			return fmt.Errorf("不支持的操作系统标识：%q", pkg.OS)
		}
		if _, ok := repositoryArchAllow[pkg.Arch]; !ok {
			return fmt.Errorf("不支持的架构标识：%q", pkg.Arch)
		}
		platform := pkg.OS + "/" + pkg.Arch
		if _, duplicate := seenPlatforms[platform]; duplicate {
			return fmt.Errorf("重复的平台包：%s", platform)
		}
		seenPlatforms[platform] = struct{}{}
		if len(pkg.SHA256) != 64 || !repositorySHA256Hex.MatchString(pkg.SHA256) {
			return fmt.Errorf("平台包 %s 的 sha256 必须是 64 位小写十六进制", platform)
		}
		if pkg.SizeBytes <= 0 || pkg.SizeBytes > MaxPluginPackageBytes {
			return fmt.Errorf("平台包 %s 的大小必须在 1-%d 字节之间", platform, MaxPluginPackageBytes)
		}
		resolved, err := ResolveRepositoryPackageURL(indexURL, pkg.URL)
		if err != nil {
			return fmt.Errorf("平台包 %s 的地址无效：%w", platform, err)
		}
		pkg.URL = resolved
		if pkg.Signature != nil {
			if err := validateRepositoryPackageSignature(pkg.Signature); err != nil {
				return fmt.Errorf("平台包 %s 的签名无效：%w", platform, err)
			}
		}
	}
	return nil
}

func validateRepositoryPackageSignature(signature *RepositoryPackageSignature) error {
	if !keyIDPattern.MatchString(signature.KeyID) {
		return errors.New("key_id 无效")
	}
	if signature.Algorithm != repositorySignatureLabel {
		return fmt.Errorf("不支持的签名算法：%q", signature.Algorithm)
	}
	if _, err := DecodeRepositorySignature(signature.Signature); err != nil {
		return err
	}
	return nil
}

func validateRepositoryText(label, value string, required bool, maxBytes int) error {
	if !utf8.ValidString(value) {
		return fmt.Errorf("%s 必须是有效的 UTF-8 文本", label)
	}
	trimmed := strings.TrimSpace(value)
	if required && trimmed == "" {
		return fmt.Errorf("%s 不能为空", label)
	}
	if len(value) > maxBytes {
		return fmt.Errorf("%s 不能超过 %d 字节", label, maxBytes)
	}
	if strings.ContainsAny(value, "\x00\r") {
		return fmt.Errorf("%s 不能包含控制字符", label)
	}
	return nil
}

func validateRepositoryHomepage(homepage string) error {
	if homepage == "" {
		return nil
	}
	if len(homepage) > 300 || !(strings.HasPrefix(homepage, "https://") || strings.HasPrefix(homepage, "http://")) {
		return errors.New("主页地址必须是 http(s) URL")
	}
	if strings.ContainsAny(homepage, "\x00\r\n \t") {
		return errors.New("主页地址包含非法字符")
	}
	return nil
}

func validateRepositoryTime(label, value string) error {
	if _, err := time.Parse(time.RFC3339, value); err != nil {
		return fmt.Errorf("%s 必须是 RFC3339 时间：%q", label, value)
	}
	return nil
}

// VerifyRepositoryPackageSignature verifies a detached catalog signature over
// the package zip SHA-256 using the supplied trusted keys. Unknown keys and
// unsupported algorithms fail.
func VerifyRepositoryPackageSignature(signature *RepositoryPackageSignature, sha256Hex string, keys map[string]ed25519.PublicKey) error {
	if signature == nil {
		return nil
	}
	if signature.Algorithm != repositorySignatureLabel {
		return fmt.Errorf("不支持的签名算法：%q", signature.Algorithm)
	}
	if !repositorySHA256Hex.MatchString(sha256Hex) {
		return errors.New("包摘要格式无效")
	}
	publicKey, trusted := keys[signature.KeyID]
	if !trusted {
		return fmt.Errorf("签名密钥 %q 未被信任", signature.KeyID)
	}
	raw, err := DecodeRepositorySignature(signature.Signature)
	if err != nil {
		return err
	}
	if !ed25519.Verify(publicKey, PackageFileSignatureMessage(sha256Hex), raw) {
		return errors.New("插件包签名校验失败")
	}
	return nil
}
