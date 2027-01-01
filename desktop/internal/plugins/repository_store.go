package plugins

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"time"
	"unicode/utf8"
)

const (
	repositoriesDirName         = "repositories"
	repositoryConfigFileName    = "config.json"
	repositoryCacheDirName      = "cache"
	repositoryDownloadsDirName  = "downloads"
	repositoryConfigVersion     = 1
	maxRepositoryRedirects      = 5
	maxRepositoryNameBytes      = 120
	repositoryCatalogTimeout    = 30 * time.Second
	repositoryPackageTimeout    = 5 * time.Minute
	repositoryDownloadChunkSize = 32 << 10
)

// RepositoryConfig is one user-added third-party repository stored under the
// plugin data root. Order in the config file is the user's addition order.
type RepositoryConfig struct {
	ID      string `json:"id"`
	URL     string `json:"url"`
	Name    string `json:"name,omitempty"`
	AddedAt string `json:"added_at"`
}

type repositoryConfigFile struct {
	Version      int                `json:"version"`
	Repositories []RepositoryConfig `json:"repositories"`
}

// RepositoryCacheMeta records conditional-GET metadata for the last good
// cached index. FinalURL is the post-redirect URL used to resolve relative
// package URLs from the cached document.
type RepositoryCacheMeta struct {
	ETag         string `json:"etag,omitempty"`
	LastModified string `json:"last_modified,omitempty"`
	FetchedAt    string `json:"fetched_at"`
	FinalURL     string `json:"final_url,omitempty"`
}

// RepositoryIndexSnapshot is the last successfully fetched index document for
// a repository together with its cache metadata.
type RepositoryIndexSnapshot struct {
	Data     []byte
	Meta     RepositoryCacheMeta
	FinalURL string
}

// RepositorySource identifies one repository that can be refreshed: either the
// built-in official repository or a stored third-party repository.
type RepositorySource struct {
	ID       string
	URL      string
	Name     string
	Official bool
}

// RepositoryFetchResult is the outcome of an explicit refresh. NotModified is
// true when the server answered 304 and the cached bytes were reused.
type RepositoryFetchResult struct {
	ID          string
	Data        []byte
	Meta        RepositoryCacheMeta
	FinalURL    string
	NotModified bool
}

// RepositoryStore owns repository configuration, cached indexes and isolated
// package downloads under the plugin data root.
type RepositoryStore struct {
	root         string
	officialURL  string
	mu           sync.Mutex
	repositories []RepositoryConfig

	catalogClient *http.Client
	packageClient *http.Client
}

// NewRepositoryStore creates a store using the built-in official repository
// URL.
func NewRepositoryStore(root string) (*RepositoryStore, error) {
	return NewRepositoryStoreWithOfficialURL(root, OfficialRepositoryURL)
}

// NewRepositoryStoreWithOfficialURL creates a store with an explicit official
// repository URL. Tests and isolated mirrors use it to keep the official
// repository on a loopback test server.
func NewRepositoryStoreWithOfficialURL(root, officialURL string) (*RepositoryStore, error) {
	root = strings.TrimSpace(root)
	if root == "" {
		return nil, errors.New("插件仓库根目录不能为空")
	}
	absolute, err := filepath.Abs(root)
	if err != nil {
		return nil, fmt.Errorf("插件仓库根目录无效：%w", err)
	}
	normalizedOfficial, err := ValidateRepositoryURL(officialURL)
	if err != nil {
		return nil, fmt.Errorf("官方仓库地址无效：%w", err)
	}
	store := &RepositoryStore{
		root:          absolute,
		officialURL:   normalizedOfficial,
		catalogClient: newRepositoryHTTPClient(repositoryCatalogTimeout),
		packageClient: newRepositoryHTTPClient(repositoryPackageTimeout),
	}
	if err := store.loadConfigLocked(); err != nil {
		return nil, err
	}
	return store, nil
}

func newRepositoryHTTPClient(timeout time.Duration) *http.Client {
	transport := &http.Transport{
		Proxy:                 http.ProxyFromEnvironment,
		DialContext:           (&net.Dialer{Timeout: 10 * time.Second, KeepAlive: 30 * time.Second}).DialContext,
		ForceAttemptHTTP2:     true,
		MaxIdleConns:          8,
		IdleConnTimeout:       30 * time.Second,
		TLSHandshakeTimeout:   10 * time.Second,
		ExpectContinueTimeout: time.Second,
		ResponseHeaderTimeout: 20 * time.Second,
	}
	return &http.Client{
		Timeout:       timeout,
		Transport:     transport,
		CheckRedirect: checkRepositoryRedirect,
	}
}

func checkRepositoryRedirect(request *http.Request, via []*http.Request) error {
	if len(via) > maxRepositoryRedirects {
		return fmt.Errorf("重定向次数超过 %d 次上限", maxRepositoryRedirects)
	}
	if _, err := ValidateRepositoryURL(request.URL.String()); err != nil {
		return fmt.Errorf("重定向目标地址不受允许：%w", err)
	}
	if len(via) > 0 {
		previous := via[len(via)-1].URL
		if strings.EqualFold(previous.Scheme, "https") &&
			strings.EqualFold(request.URL.Scheme, "http") &&
			!isLoopbackHostname(request.URL.Hostname()) {
			return errors.New("不允许从 https 降级重定向到非本机 http")
		}
	}
	return nil
}

func (s *RepositoryStore) repositoriesRoot() string {
	return filepath.Join(s.root, repositoriesDirName)
}

func (s *RepositoryStore) configPath() string {
	return filepath.Join(s.repositoriesRoot(), repositoryConfigFileName)
}

func (s *RepositoryStore) cacheDir(id string) string {
	return filepath.Join(s.repositoriesRoot(), repositoryCacheDirName, id)
}

func (s *RepositoryStore) cacheIndexPath(id string) string {
	return filepath.Join(s.cacheDir(id), "index.json")
}

func (s *RepositoryStore) cacheMetaPath(id string) string {
	return filepath.Join(s.cacheDir(id), "meta.json")
}

func (s *RepositoryStore) downloadsDir() string {
	return filepath.Join(s.repositoriesRoot(), repositoryDownloadsDirName)
}

func (s *RepositoryStore) loadConfigLocked() error {
	s.repositories = []RepositoryConfig{}
	data, err := os.ReadFile(s.configPath())
	if errors.Is(err, os.ErrNotExist) {
		return nil
	}
	if err != nil {
		return fmt.Errorf("读取插件仓库配置失败：%w", err)
	}
	decoder := json.NewDecoder(strings.NewReader(string(data)))
	decoder.DisallowUnknownFields()
	var file repositoryConfigFile
	if err := decoder.Decode(&file); err != nil {
		return fmt.Errorf("解析插件仓库配置失败：%w", err)
	}
	var extra any
	if err := decoder.Decode(&extra); !errors.Is(err, io.EOF) {
		return errors.New("解析插件仓库配置失败：包含多余内容")
	}
	if file.Version != repositoryConfigVersion {
		return fmt.Errorf("不支持的插件仓库配置版本：%d", file.Version)
	}
	seenIDs := map[string]struct{}{}
	seenURLs := map[string]struct{}{}
	for _, entry := range file.Repositories {
		if err := validateRepositoryConfigID(entry.ID); err != nil {
			return err
		}
		if entry.ID == OfficialRepositoryID {
			return errors.New("插件仓库配置不能包含保留的官方仓库 ID")
		}
		normalized, err := ValidateRepositoryURL(entry.URL)
		if err != nil {
			return fmt.Errorf("插件仓库 %s 的地址无效：%w", entry.ID, err)
		}
		if entry.Name != "" {
			if err := validateRepositoryName(entry.Name); err != nil {
				return err
			}
		}
		if _, duplicate := seenIDs[entry.ID]; duplicate {
			return fmt.Errorf("插件仓库配置包含重复 ID：%s", entry.ID)
		}
		if _, duplicate := seenURLs[normalized]; duplicate {
			return fmt.Errorf("插件仓库配置包含重复地址：%s", normalized)
		}
		seenIDs[entry.ID] = struct{}{}
		seenURLs[normalized] = struct{}{}
		entry.URL = normalized
		s.repositories = append(s.repositories, entry)
	}
	return nil
}

func (s *RepositoryStore) saveConfigLocked() error {
	file := repositoryConfigFile{Version: repositoryConfigVersion, Repositories: s.repositories}
	if file.Repositories == nil {
		file.Repositories = []RepositoryConfig{}
	}
	data, err := json.MarshalIndent(file, "", "  ")
	if err != nil {
		return fmt.Errorf("序列化插件仓库配置失败：%w", err)
	}
	if err := writeRepositoryFileAtomic(s.configPath(), append(data, '\n'), 0o600); err != nil {
		return fmt.Errorf("保存插件仓库配置失败：%w", err)
	}
	return nil
}

func writeRepositoryFileAtomic(path string, data []byte, perm os.FileMode) error {
	directory := filepath.Dir(path)
	if err := os.MkdirAll(directory, 0o700); err != nil {
		return err
	}
	temp, err := os.CreateTemp(directory, "."+filepath.Base(path)+".tmp-*")
	if err != nil {
		return err
	}
	tempName := temp.Name()
	committed := false
	defer func() {
		if !committed {
			_ = os.Remove(tempName)
		}
	}()
	if _, err := temp.Write(data); err != nil {
		_ = temp.Close()
		return err
	}
	if err := temp.Chmod(perm); err != nil {
		_ = temp.Close()
		return err
	}
	if err := temp.Sync(); err != nil {
		_ = temp.Close()
		return err
	}
	if err := temp.Close(); err != nil {
		return err
	}
	if err := os.Rename(tempName, path); err != nil {
		return err
	}
	committed = true
	return nil
}

func validateRepositoryConfigID(id string) error {
	if len(id) < 1 || len(id) > maxRepositoryIDLength || !repositoryIDPattern.MatchString(id) || strings.Contains(id, "..") {
		return fmt.Errorf("仓库 ID 无效：%q", id)
	}
	return nil
}

func validateRepositoryName(name string) error {
	if !utf8.ValidString(name) {
		return errors.New("仓库名称必须是有效的 UTF-8 文本")
	}
	if len(name) > maxRepositoryNameBytes {
		return fmt.Errorf("仓库名称不能超过 %d 字节", maxRepositoryNameBytes)
	}
	if strings.ContainsAny(name, "\x00\r\n") {
		return errors.New("仓库名称不能包含控制字符")
	}
	return nil
}

// OfficialSource returns the built-in official repository source.
func (s *RepositoryStore) OfficialSource() RepositorySource {
	return RepositorySource{ID: OfficialRepositoryID, URL: s.officialURL, Name: "LinkPilot 官方插件仓库", Official: true}
}

// Configs returns stored third-party repositories in addition order.
func (s *RepositoryStore) Configs() []RepositoryConfig {
	s.mu.Lock()
	defer s.mu.Unlock()
	result := make([]RepositoryConfig, len(s.repositories))
	copy(result, s.repositories)
	return result
}

// Sources returns the official source first followed by user-added
// repositories in addition order.
func (s *RepositoryStore) Sources() []RepositorySource {
	configs := s.Configs()
	sources := make([]RepositorySource, 0, len(configs)+1)
	sources = append(sources, s.OfficialSource())
	for _, config := range configs {
		sources = append(sources, RepositorySource{ID: config.ID, URL: config.URL, Name: config.Name})
	}
	return sources
}

// Find returns a stored third-party repository by ID.
func (s *RepositoryStore) Find(id string) (RepositoryConfig, bool) {
	s.mu.Lock()
	defer s.mu.Unlock()
	for _, entry := range s.repositories {
		if entry.ID == id {
			return entry, true
		}
	}
	return RepositoryConfig{}, false
}

// Add validates and persists a third-party repository. When id is empty a
// deterministic ID derived from the normalized URL is generated.
func (s *RepositoryStore) Add(rawURL, id, name string) ([]RepositoryConfig, error) {
	normalizedURL, err := ValidateRepositoryURL(rawURL)
	if err != nil {
		return nil, err
	}
	id = strings.TrimSpace(id)
	if id != "" {
		if err := validateRepositoryConfigID(id); err != nil {
			return nil, err
		}
		if id == OfficialRepositoryID {
			return nil, errors.New("official 是内置官方仓库的保留 ID")
		}
	}
	name = strings.TrimSpace(name)
	if name != "" {
		if err := validateRepositoryName(name); err != nil {
			return nil, err
		}
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	for _, entry := range s.repositories {
		if entry.URL == normalizedURL {
			return nil, fmt.Errorf("仓库地址已存在：%s", normalizedURL)
		}
	}
	if id == "" {
		id = deriveRepositoryID(normalizedURL)
	}
	for _, entry := range s.repositories {
		if entry.ID == id {
			return nil, fmt.Errorf("仓库 ID 已存在：%s", id)
		}
	}
	next := append(append([]RepositoryConfig(nil), s.repositories...), RepositoryConfig{
		ID:      id,
		URL:     normalizedURL,
		Name:    name,
		AddedAt: time.Now().UTC().Format(time.RFC3339),
	})
	previous := s.repositories
	s.repositories = next
	if err := s.saveConfigLocked(); err != nil {
		s.repositories = previous
		return nil, err
	}
	result := make([]RepositoryConfig, len(s.repositories))
	copy(result, s.repositories)
	return result, nil
}

func deriveRepositoryID(normalizedURL string) string {
	sum := sha256.Sum256([]byte(normalizedURL))
	return "repo-" + hex.EncodeToString(sum[:4])
}

// Remove deletes a third-party repository and its cached index. The built-in
// official repository cannot be removed.
func (s *RepositoryStore) Remove(id string) ([]RepositoryConfig, error) {
	id = strings.TrimSpace(id)
	if id == OfficialRepositoryID {
		return nil, errors.New("内置官方仓库不能移除")
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	index := -1
	for i, entry := range s.repositories {
		if entry.ID == id {
			index = i
			break
		}
	}
	if index < 0 {
		return nil, fmt.Errorf("仓库不存在：%s", id)
	}
	next := make([]RepositoryConfig, 0, len(s.repositories)-1)
	next = append(next, s.repositories[:index]...)
	next = append(next, s.repositories[index+1:]...)
	previous := s.repositories
	s.repositories = next
	if err := s.saveConfigLocked(); err != nil {
		s.repositories = previous
		return nil, err
	}
	_ = os.RemoveAll(s.cacheDir(id))
	result := make([]RepositoryConfig, len(s.repositories))
	copy(result, s.repositories)
	return result, nil
}

// LoadCache returns the last good cached index for id, if any.
func (s *RepositoryStore) LoadCache(id string) (*RepositoryIndexSnapshot, error) {
	if err := validateRepositoryConfigID(id); err != nil {
		return nil, err
	}
	data, err := os.ReadFile(s.cacheIndexPath(id))
	if errors.Is(err, os.ErrNotExist) {
		return nil, nil
	}
	if err != nil {
		return nil, fmt.Errorf("读取插件仓库缓存失败：%w", err)
	}
	if len(data) > MaxRepositoryIndexBytes {
		return nil, errors.New("插件仓库缓存索引超过大小限制")
	}
	var meta RepositoryCacheMeta
	if raw, metaErr := os.ReadFile(s.cacheMetaPath(id)); metaErr == nil {
		decoder := json.NewDecoder(strings.NewReader(string(raw)))
		decoder.DisallowUnknownFields()
		if decoder.Decode(&meta) != nil {
			meta = RepositoryCacheMeta{}
		}
	}
	return &RepositoryIndexSnapshot{Data: data, Meta: meta, FinalURL: meta.FinalURL}, nil
}

func (s *RepositoryStore) saveCache(id string, data []byte, meta RepositoryCacheMeta) error {
	if err := validateRepositoryConfigID(id); err != nil {
		return err
	}
	if err := os.MkdirAll(s.cacheDir(id), 0o700); err != nil {
		return fmt.Errorf("创建插件仓库缓存目录失败：%w", err)
	}
	if err := writeRepositoryFileAtomic(s.cacheIndexPath(id), data, 0o600); err != nil {
		return fmt.Errorf("写入插件仓库缓存失败：%w", err)
	}
	encoded, err := json.MarshalIndent(meta, "", "  ")
	if err != nil {
		return fmt.Errorf("序列化插件仓库缓存元数据失败：%w", err)
	}
	if err := writeRepositoryFileAtomic(s.cacheMetaPath(id), append(encoded, '\n'), 0o600); err != nil {
		return fmt.Errorf("写入插件仓库缓存元数据失败：%w", err)
	}
	return nil
}

// RefreshSource performs one explicit conditional GET for a repository. On
// 304 it returns the cached bytes; on a valid 200 response it validates the
// index, replaces the cache and returns the new document. Failures leave the
// previous cached index untouched.
func (s *RepositoryStore) RefreshSource(ctx context.Context, source RepositorySource) (RepositoryFetchResult, error) {
	if err := validateRepositoryConfigID(source.ID); err != nil {
		return RepositoryFetchResult{}, err
	}
	normalizedURL, err := ValidateRepositoryURL(source.URL)
	if err != nil {
		return RepositoryFetchResult{}, err
	}
	cached, err := s.LoadCache(source.ID)
	if err != nil {
		return RepositoryFetchResult{}, err
	}
	request, err := http.NewRequestWithContext(ctx, http.MethodGet, normalizedURL, nil)
	if err != nil {
		return RepositoryFetchResult{}, fmt.Errorf("创建仓库请求失败：%w", err)
	}
	request.Header.Set("Accept", "application/json")
	request.Header.Set("User-Agent", "LinkPilot-PluginRepository/1")
	if cached != nil {
		if cached.Meta.ETag != "" {
			request.Header.Set("If-None-Match", cached.Meta.ETag)
		}
		if cached.Meta.LastModified != "" {
			request.Header.Set("If-Modified-Since", cached.Meta.LastModified)
		}
	}
	response, err := s.catalogClient.Do(request)
	if err != nil {
		return RepositoryFetchResult{}, fmt.Errorf("获取插件仓库索引失败：%w", err)
	}
	defer response.Body.Close()
	switch response.StatusCode {
	case http.StatusNotModified:
		if cached == nil {
			return RepositoryFetchResult{}, errors.New("插件仓库返回 304 但没有可用缓存")
		}
		finalURL := cached.FinalURL
		if finalURL == "" {
			finalURL = normalizedURL
		}
		meta := cached.Meta
		if meta.FinalURL == "" {
			meta.FinalURL = finalURL
		}
		return RepositoryFetchResult{
			ID:          source.ID,
			Data:        cached.Data,
			Meta:        meta,
			FinalURL:    finalURL,
			NotModified: true,
		}, nil
	case http.StatusOK:
	default:
		_, _ = io.Copy(io.Discard, io.LimitReader(response.Body, 4<<10))
		return RepositoryFetchResult{}, fmt.Errorf("获取插件仓库索引失败：HTTP %d", response.StatusCode)
	}
	if response.ContentLength > MaxRepositoryIndexBytes {
		return RepositoryFetchResult{}, fmt.Errorf("插件仓库索引超过 %d KiB 上限", MaxRepositoryIndexBytes>>10)
	}
	data, err := io.ReadAll(io.LimitReader(response.Body, MaxRepositoryIndexBytes+1))
	if err != nil {
		return RepositoryFetchResult{}, fmt.Errorf("读取插件仓库索引失败：%w", err)
	}
	if len(data) > MaxRepositoryIndexBytes {
		return RepositoryFetchResult{}, fmt.Errorf("插件仓库索引超过 %d KiB 上限", MaxRepositoryIndexBytes>>10)
	}
	finalURL := normalizedURL
	if response.Request != nil && response.Request.URL != nil {
		finalURL = response.Request.URL.String()
	}
	validatedURL, err := ValidateRepositoryURL(finalURL)
	if err != nil {
		return RepositoryFetchResult{}, fmt.Errorf("插件仓库最终地址无效：%w", err)
	}
	if _, err := ParseRepositoryIndex(data, validatedURL); err != nil {
		return RepositoryFetchResult{}, err
	}
	meta := RepositoryCacheMeta{
		ETag:         strings.TrimSpace(response.Header.Get("ETag")),
		LastModified: strings.TrimSpace(response.Header.Get("Last-Modified")),
		FetchedAt:    time.Now().UTC().Format(time.RFC3339),
		FinalURL:     validatedURL,
	}
	if err := s.saveCache(source.ID, data, meta); err != nil {
		return RepositoryFetchResult{}, err
	}
	return RepositoryFetchResult{
		ID:       source.ID,
		Data:     data,
		Meta:     meta,
		FinalURL: validatedURL,
	}, nil
}

// DownloadPackage downloads one catalog package into an isolated temporary
// file after enforcing the URL policy, size limit and exact SHA-256 digest.
// The caller must remove the returned path when done. On any failure the temp
// file is removed and no partial file is left behind.
func (s *RepositoryStore) DownloadPackage(ctx context.Context, pkg RepositoryPackage) (string, error) {
	targetURL, err := ValidateRepositoryURL(pkg.URL)
	if err != nil {
		return "", err
	}
	if pkg.SizeBytes <= 0 || pkg.SizeBytes > MaxPluginPackageBytes {
		return "", fmt.Errorf("插件包大小超出允许范围：%d", pkg.SizeBytes)
	}
	if len(pkg.SHA256) != 64 || !repositorySHA256Hex.MatchString(pkg.SHA256) {
		return "", errors.New("插件包 SHA-256 摘要格式无效")
	}
	if err := os.MkdirAll(s.downloadsDir(), 0o700); err != nil {
		return "", fmt.Errorf("创建插件下载临时目录失败：%w", err)
	}
	temp, err := os.CreateTemp(s.downloadsDir(), "package-*.zip")
	if err != nil {
		return "", fmt.Errorf("创建插件下载临时文件失败：%w", err)
	}
	tempPath := temp.Name()
	cleanup := func() {
		_ = temp.Close()
		_ = os.Remove(tempPath)
	}
	request, err := http.NewRequestWithContext(ctx, http.MethodGet, targetURL, nil)
	if err != nil {
		cleanup()
		return "", fmt.Errorf("创建插件包请求失败：%w", err)
	}
	request.Header.Set("Accept", "application/zip, application/octet-stream")
	request.Header.Set("User-Agent", "LinkPilot-PluginRepository/1")
	response, err := s.packageClient.Do(request)
	if err != nil {
		cleanup()
		return "", fmt.Errorf("下载插件包失败：%w", err)
	}
	defer response.Body.Close()
	if response.StatusCode != http.StatusOK {
		_, _ = io.Copy(io.Discard, io.LimitReader(response.Body, 4<<10))
		cleanup()
		return "", fmt.Errorf("下载插件包失败：HTTP %d", response.StatusCode)
	}
	hasher := sha256.New()
	buffer := make([]byte, repositoryDownloadChunkSize)
	limited := io.LimitReader(response.Body, pkg.SizeBytes+1)
	var written int64
	for {
		read, readErr := limited.Read(buffer)
		if read > 0 {
			written += int64(read)
			if written > pkg.SizeBytes {
				cleanup()
				return "", errors.New("插件包大小与仓库索引不一致")
			}
			if _, err := hasher.Write(buffer[:read]); err != nil {
				cleanup()
				return "", fmt.Errorf("计算插件包摘要失败：%w", err)
			}
			if _, err := temp.Write(buffer[:read]); err != nil {
				cleanup()
				return "", fmt.Errorf("写入插件包临时文件失败：%w", err)
			}
		}
		if errors.Is(readErr, io.EOF) {
			break
		}
		if readErr != nil {
			cleanup()
			return "", fmt.Errorf("下载插件包失败：%w", readErr)
		}
	}
	if written != pkg.SizeBytes {
		cleanup()
		return "", fmt.Errorf("插件包大小与仓库索引不一致：期望 %d，实际 %d", pkg.SizeBytes, written)
	}
	actual := hex.EncodeToString(hasher.Sum(nil))
	if actual != pkg.SHA256 {
		cleanup()
		return "", errors.New("插件包 SHA-256 校验失败")
	}
	if err := temp.Sync(); err != nil {
		cleanup()
		return "", fmt.Errorf("写入插件包临时文件失败：%w", err)
	}
	if err := temp.Close(); err != nil {
		_ = os.Remove(tempPath)
		return "", fmt.Errorf("关闭插件包临时文件失败：%w", err)
	}
	return tempPath, nil
}
