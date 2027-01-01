package services

import (
	"context"
	"fmt"
	"runtime"
	"sort"
	"strings"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/plugins"
)

// PluginRepositoryInfo is the read-only view of one configured repository.
// The built-in official repository is always first and flagged Official.
type PluginRepositoryInfo struct {
	ID          string `json:"id"`
	URL         string `json:"url"`
	Name        string `json:"name"`
	Official    bool   `json:"official"`
	AddedAt     string `json:"added_at,omitempty"`
	Cached      bool   `json:"cached"`
	FetchedAt   string `json:"fetched_at,omitempty"`
	UpdatedAt   string `json:"updated_at,omitempty"`
	PluginCount int    `json:"plugin_count"`
}

// PluginRepositoryRefreshResult reports repository refresh warnings while
// keeping the last good cached catalog available offline.
type PluginRepositoryRefreshResult struct {
	Repositories []PluginRepositoryInfo `json:"repositories"`
	Warnings     []string               `json:"warnings"`
}

// PluginCatalogPackage is one platform package descriptor from a repository
// catalog entry.
type PluginCatalogPackage struct {
	OS        string `json:"os"`
	Arch      string `json:"arch"`
	URL       string `json:"url"`
	SHA256    string `json:"sha256"`
	SizeBytes int64  `json:"size_bytes"`
	Signed    bool   `json:"signed"`
	KeyID     string `json:"key_id,omitempty"`
}

// PluginCatalogVersion is one published version in a repository catalog with
// host compatibility and current-platform availability flags.
type PluginCatalogVersion struct {
	Version     string                 `json:"version"`
	HostAPI     string                 `json:"host_api"`
	PublishedAt string                 `json:"published_at,omitempty"`
	Changelog   string                 `json:"changelog,omitempty"`
	Yanked      bool                   `json:"yanked"`
	Compatible  bool                   `json:"compatible"`
	Available   bool                   `json:"available"`
	Signed      bool                   `json:"signed"`
	KeyID       string                 `json:"key_id,omitempty"`
	Packages    []PluginCatalogPackage `json:"packages"`
}

// PluginCatalogPlugin is one deduplicated plugin in the merged catalog. The
// official repository wins on duplicate plugin IDs, then repositories in the
// order they were added.
type PluginCatalogPlugin struct {
	ID               string                 `json:"id"`
	Name             string                 `json:"name"`
	Description      string                 `json:"description"`
	Homepage         string                 `json:"homepage,omitempty"`
	RepositoryID     string                 `json:"repository_id"`
	RepositoryName   string                 `json:"repository_name"`
	Installed        bool                   `json:"installed"`
	InstalledVersion string                 `json:"installed_version,omitempty"`
	LatestVersion    string                 `json:"latest_version,omitempty"`
	UpgradeAvailable bool                   `json:"upgrade_available"`
	UpgradeReason    string                 `json:"upgrade_reason,omitempty"`
	Versions         []PluginCatalogVersion `json:"versions"`
}

// PluginCatalog is the merged, ordered catalog view.
type PluginCatalog struct {
	Repositories []PluginRepositoryInfo `json:"repositories"`
	Plugins      []PluginCatalogPlugin  `json:"plugins"`
	Warnings     []string               `json:"warnings"`
}

func repositorySourceLabel(source plugins.RepositorySource) string {
	if source.Official {
		return "官方仓库"
	}
	if name := strings.TrimSpace(source.Name); name != "" {
		return name
	}
	return source.ID
}

func findRepositorySource(store *plugins.RepositoryStore, id string) (plugins.RepositorySource, bool) {
	if id == plugins.OfficialRepositoryID {
		return store.OfficialSource(), true
	}
	config, ok := store.Find(id)
	if !ok {
		return plugins.RepositorySource{}, false
	}
	return plugins.RepositorySource{ID: config.ID, URL: config.URL, Name: config.Name}, true
}

func repositoryInfo(store *plugins.RepositoryStore, source plugins.RepositorySource) PluginRepositoryInfo {
	info := PluginRepositoryInfo{
		ID:       source.ID,
		URL:      source.URL,
		Name:     source.Name,
		Official: source.Official,
	}
	if source.Official {
		info.Name = "LinkPilot 官方插件仓库"
	}
	if config, ok := store.Find(source.ID); ok && !source.Official {
		info.AddedAt = config.AddedAt
	}
	cached, err := store.LoadCache(source.ID)
	if err != nil || cached == nil {
		return info
	}
	finalURL := cached.FinalURL
	if finalURL == "" {
		finalURL = source.URL
	}
	index, err := plugins.ParseRepositoryIndex(cached.Data, finalURL)
	if err != nil {
		return info
	}
	info.Cached = true
	info.FetchedAt = cached.Meta.FetchedAt
	info.UpdatedAt = index.Metadata.UpdatedAt
	info.PluginCount = len(index.Plugins)
	if info.Name == "" {
		info.Name = index.Metadata.Name
	}
	return info
}

func repositoryInfos(store *plugins.RepositoryStore) []PluginRepositoryInfo {
	sources := store.Sources()
	result := make([]PluginRepositoryInfo, 0, len(sources))
	for _, source := range sources {
		result = append(result, repositoryInfo(store, source))
	}
	return result
}

// ListRepositories returns the official repository followed by user-added
// repositories in addition order.
func (s *PluginService) ListRepositories() ([]PluginRepositoryInfo, error) {
	if _, err := s.requireManager(); err != nil {
		return nil, err
	}
	store, err := s.requireRepositories()
	if err != nil {
		return nil, err
	}
	s.repositoryMu.Lock()
	defer s.repositoryMu.Unlock()
	return repositoryInfos(store), nil
}

// AddRepository validates and stores a third-party repository URL.
func (s *PluginService) AddRepository(rawURL, id, name string) ([]PluginRepositoryInfo, error) {
	if _, err := s.requireManager(); err != nil {
		return nil, err
	}
	store, err := s.requireRepositories()
	if err != nil {
		return nil, err
	}
	s.repositoryMu.Lock()
	defer s.repositoryMu.Unlock()
	if _, err := store.Add(rawURL, id, name); err != nil {
		return nil, err
	}
	return repositoryInfos(store), nil
}

// RemoveRepository removes a user-added repository by ID.
func (s *PluginService) RemoveRepository(id string) ([]PluginRepositoryInfo, error) {
	if _, err := s.requireManager(); err != nil {
		return nil, err
	}
	store, err := s.requireRepositories()
	if err != nil {
		return nil, err
	}
	s.repositoryMu.Lock()
	defer s.repositoryMu.Unlock()
	if _, err := store.Remove(strings.TrimSpace(id)); err != nil {
		return nil, err
	}
	return repositoryInfos(store), nil
}

func refreshRepositoriesLocked(ctx context.Context, store *plugins.RepositoryStore, id string) (PluginRepositoryRefreshResult, error) {
	id = strings.TrimSpace(id)
	sources := store.Sources()
	if id != "" {
		source, ok := findRepositorySource(store, id)
		if !ok {
			return PluginRepositoryRefreshResult{}, fmt.Errorf("仓库不存在：%s", id)
		}
		sources = []plugins.RepositorySource{source}
	}
	warnings := make([]string, 0)
	for _, source := range sources {
		if _, err := store.RefreshSource(ctx, source); err != nil {
			label := repositorySourceLabel(source)
			if cached, cacheErr := store.LoadCache(source.ID); cacheErr == nil && cached != nil {
				warnings = append(warnings, fmt.Sprintf("%s 刷新失败，已使用缓存：%v", label, err))
			} else {
				warnings = append(warnings, fmt.Sprintf("%s 刷新失败：%v", label, err))
			}
		}
	}
	return PluginRepositoryRefreshResult{
		Repositories: repositoryInfos(store),
		Warnings:     warnings,
	}, nil
}

// RefreshRepositories performs explicit conditional GET refreshes. id may be
// empty to refresh every configured repository. Network failures are reported
// as warnings and never discard the last good cached index.
func (s *PluginService) RefreshRepositories(ctx context.Context, id string) (PluginRepositoryRefreshResult, error) {
	if _, err := s.requireManager(); err != nil {
		return PluginRepositoryRefreshResult{}, err
	}
	store, err := s.requireRepositories()
	if err != nil {
		return PluginRepositoryRefreshResult{}, err
	}
	s.repositoryMu.Lock()
	defer s.repositoryMu.Unlock()
	return refreshRepositoriesLocked(ctx, store, id)
}

func selectedCatalogPackage(packages []plugins.RepositoryPackage, goos, goarch string) (plugins.RepositoryPackage, bool) {
	patterns := [][2]string{{goos, goarch}, {goos, "any"}, {"any", goarch}, {"any", "any"}}
	for _, pattern := range patterns {
		for _, pkg := range packages {
			if pkg.OS == pattern[0] && pkg.Arch == pattern[1] {
				return pkg, true
			}
		}
	}
	return plugins.RepositoryPackage{}, false
}

func catalogVersionDescriptor(version plugins.RepositoryVersion) PluginCatalogVersion {
	host, err := plugins.ParseVersion(plugins.HostAPIVersion)
	compatible := false
	if err == nil {
		if constraint, constraintErr := plugins.ParseConstraint(version.HostAPI); constraintErr == nil {
			compatible = constraint.Allows(host)
		}
	}
	descriptor := PluginCatalogVersion{
		Version:     version.Version,
		HostAPI:     version.HostAPI,
		PublishedAt: version.PublishedAt,
		Changelog:   version.Changelog,
		Yanked:      version.Yanked,
		Compatible:  compatible,
		Packages:    make([]PluginCatalogPackage, 0, len(version.Packages)),
	}
	for _, pkg := range version.Packages {
		item := PluginCatalogPackage{
			OS:        pkg.OS,
			Arch:      pkg.Arch,
			URL:       pkg.URL,
			SHA256:    pkg.SHA256,
			SizeBytes: pkg.SizeBytes,
		}
		if pkg.Signature != nil {
			item.Signed = true
			item.KeyID = pkg.Signature.KeyID
		}
		descriptor.Packages = append(descriptor.Packages, item)
	}
	if selected, ok := selectedCatalogPackage(version.Packages, runtime.GOOS, runtime.GOARCH); ok {
		descriptor.Available = true
		if selected.Signature != nil {
			descriptor.Signed = true
			descriptor.KeyID = selected.Signature.KeyID
		}
	}
	return descriptor
}

func catalogUpdateState(versions []plugins.RepositoryVersion, installed plugins.PluginInfo) (candidateIndex int, candidate bool, reason string) {
	current, err := plugins.ParseVersion(installed.Manifest.Version)
	if err != nil {
		return -1, false, "invalid_installed_version"
	}
	host, hostErr := plugins.ParseVersion(plugins.HostAPIVersion)
	if hostErr != nil {
		return -1, false, "host_api_incompatible"
	}
	hasNewer := false
	hasNonYankedNewer := false
	hasCompatibleNewer := false
	for index := range versions {
		version := &versions[index]
		parsed, parseErr := plugins.ParseVersion(version.Version)
		if parseErr != nil || parsed.Compare(current) <= 0 {
			continue
		}
		hasNewer = true
		if version.Yanked {
			continue
		}
		hasNonYankedNewer = true
		constraint, constraintErr := plugins.ParseConstraint(version.HostAPI)
		if constraintErr != nil || !constraint.Allows(host) {
			continue
		}
		hasCompatibleNewer = true
		if _, ok := selectedCatalogPackage(version.Packages, runtime.GOOS, runtime.GOARCH); !ok {
			continue
		}
		return index, true, ""
	}
	switch {
	case !hasNewer:
		return -1, false, "no_newer_version"
	case !hasNonYankedNewer:
		return -1, false, "yanked"
	case !hasCompatibleNewer:
		return -1, false, "host_api_incompatible"
	default:
		return -1, false, "platform_unavailable"
	}
}

func catalogPluginDescriptor(source plugins.RepositorySource, repositoryName string, plugin plugins.RepositoryPlugin, installed plugins.PluginInfo, isInstalled bool) PluginCatalogPlugin {
	entry := PluginCatalogPlugin{
		ID:             plugin.ID,
		Name:           plugin.Name,
		Description:    plugin.Description,
		Homepage:       plugin.Homepage,
		RepositoryID:   source.ID,
		RepositoryName: repositoryName,
		Installed:      isInstalled,
		Versions:       make([]PluginCatalogVersion, 0, len(plugin.Versions)),
	}
	if isInstalled {
		entry.InstalledVersion = installed.Manifest.Version
	}
	for index := range plugin.Versions {
		version := &plugin.Versions[index]
		descriptor := catalogVersionDescriptor(*version)
		entry.Versions = append(entry.Versions, descriptor)
		if entry.LatestVersion == "" && !version.Yanked {
			entry.LatestVersion = version.Version
		}
	}
	if isInstalled {
		_, upgradeAvailable, reason := catalogUpdateState(plugin.Versions, installed)
		entry.UpgradeAvailable = upgradeAvailable
		if !upgradeAvailable {
			entry.UpgradeReason = reason
		}
	}
	return entry
}

func buildCatalogLocked(store *plugins.RepositoryStore, manager *plugins.Manager) (PluginCatalog, error) {
	installedList, err := manager.List()
	if err != nil {
		return PluginCatalog{}, err
	}
	installedByID := make(map[string]plugins.PluginInfo, len(installedList))
	for _, info := range installedList {
		installedByID[info.Manifest.ID] = info
	}
	sources := store.Sources()
	repositories := make([]PluginRepositoryInfo, 0, len(sources))
	warnings := make([]string, 0)
	pluginsByID := make(map[string]PluginCatalogPlugin)
	seen := make(map[string]plugins.RepositorySource)
	for _, source := range sources {
		info := repositoryInfo(store, source)
		repositories = append(repositories, info)
		cached, cacheErr := store.LoadCache(source.ID)
		if cacheErr != nil {
			warnings = append(warnings, fmt.Sprintf("%s 缓存读取失败：%v", repositorySourceLabel(source), cacheErr))
			continue
		}
		if cached == nil {
			continue
		}
		finalURL := cached.FinalURL
		if finalURL == "" {
			finalURL = source.URL
		}
		index, parseErr := plugins.ParseRepositoryIndex(cached.Data, finalURL)
		if parseErr != nil {
			warnings = append(warnings, fmt.Sprintf("%s 缓存索引无效：%v", repositorySourceLabel(source), parseErr))
			continue
		}
		repositoryName := index.Metadata.Name
		if repositoryName == "" {
			repositoryName = source.Name
		}
		for _, plugin := range index.Plugins {
			if winner, duplicate := seen[plugin.ID]; duplicate {
				warnings = append(warnings, fmt.Sprintf("插件 %s 同时出现在 %s 和 %s 中，已使用 %s 的条目", plugin.ID, repositorySourceLabel(winner), repositorySourceLabel(source), repositorySourceLabel(winner)))
				continue
			}
			seen[plugin.ID] = source
			installed, isInstalled := installedByID[plugin.ID]
			pluginsByID[plugin.ID] = catalogPluginDescriptor(source, repositoryName, plugin, installed, isInstalled)
		}
	}
	plugins := make([]PluginCatalogPlugin, 0, len(pluginsByID))
	for _, plugin := range pluginsByID {
		plugins = append(plugins, plugin)
	}
	sort.Slice(plugins, func(i, j int) bool { return plugins[i].ID < plugins[j].ID })
	return PluginCatalog{Repositories: repositories, Plugins: plugins, Warnings: warnings}, nil
}

// Catalog returns the merged catalog from cached indexes. When refresh is
// true, configured repositories are refreshed first (explicitly, never
// automatically in the background).
func (s *PluginService) Catalog(ctx context.Context, refresh bool) (PluginCatalog, error) {
	manager, err := s.requireManager()
	if err != nil {
		return PluginCatalog{}, err
	}
	store, err := s.requireRepositories()
	if err != nil {
		return PluginCatalog{}, err
	}
	s.repositoryMu.Lock()
	defer s.repositoryMu.Unlock()
	var refreshWarnings []string
	if refresh {
		result, err := refreshRepositoriesLocked(ctx, store, "")
		if err != nil {
			return PluginCatalog{}, err
		}
		refreshWarnings = result.Warnings
	}
	catalog, err := buildCatalogLocked(store, manager)
	if err != nil {
		return PluginCatalog{}, err
	}
	if len(refreshWarnings) > 0 {
		catalog.Warnings = append(append([]string(nil), refreshWarnings...), catalog.Warnings...)
	}
	return catalog, nil
}

func updateReasonMessage(reason string) string {
	switch reason {
	case "no_catalog_entry":
		return "仓库目录中没有该插件"
	case "no_newer_version":
		return "已是最新版本"
	case "yanked":
		return "新版本已撤回"
	case "host_api_incompatible":
		return "新版本与当前宿主 API 不兼容"
	case "platform_unavailable":
		return "新版本没有适用于当前平台的安装包"
	case "invalid_installed_version":
		return "已安装版本记录无效"
	default:
		return "没有可用更新"
	}
}

// CheckUpdates compares every installed plugin against the cached catalog.
// It never downgrades and never suggests yanked, host-incompatible or
// platform-unavailable versions.
func (s *PluginService) CheckUpdates(ctx context.Context) ([]PluginUpdateInfo, error) {
	manager, err := s.requireManager()
	if err != nil {
		return nil, err
	}
	store, err := s.requireRepositories()
	if err != nil {
		return nil, err
	}
	s.repositoryMu.Lock()
	defer s.repositoryMu.Unlock()
	catalog, err := buildCatalogLocked(store, manager)
	if err != nil {
		return nil, err
	}
	installedList, err := manager.List()
	if err != nil {
		return nil, err
	}
	byID := make(map[string]PluginCatalogPlugin, len(catalog.Plugins))
	for _, plugin := range catalog.Plugins {
		byID[plugin.ID] = plugin
	}
	updates := make([]PluginUpdateInfo, 0, len(installedList))
	for _, installed := range installedList {
		item := PluginUpdateInfo{
			PluginID:         installed.Manifest.ID,
			Name:             installed.Manifest.Name,
			InstalledVersion: installed.Manifest.Version,
		}
		plugin, ok := byID[installed.Manifest.ID]
		if !ok {
			item.Upgradeable = false
			item.Reason = "no_catalog_entry"
			updates = append(updates, item)
			continue
		}
		item.RepositoryID = plugin.RepositoryID
		item.RepositoryName = plugin.RepositoryName
		item.LatestVersion = plugin.LatestVersion
		if plugin.UpgradeAvailable {
			item.Upgradeable = true
			item.UpgradeVersion = plugin.LatestUpgradeVersion()
		} else {
			item.Upgradeable = false
			item.Reason = plugin.UpgradeReason
			if item.Reason == "" {
				item.Reason = "no_newer_version"
			}
		}
		updates = append(updates, item)
	}
	return updates, nil
}

// LatestUpgradeVersion returns the version chosen by the cached update state.
func (p PluginCatalogPlugin) LatestUpgradeVersion() string {
	for _, version := range p.Versions {
		if version.Yanked || !version.Compatible || !version.Available {
			continue
		}
		if parsed, err := plugins.ParseVersion(version.Version); err == nil {
			if installed, installedErr := plugins.ParseVersion(p.InstalledVersion); installedErr == nil && parsed.Compare(installed) > 0 {
				return version.Version
			}
		}
	}
	return ""
}

// PluginUpdateInfo describes whether one installed plugin has a safe upgrade.
type PluginUpdateInfo struct {
	PluginID         string `json:"plugin_id"`
	Name             string `json:"name"`
	InstalledVersion string `json:"installed_version"`
	LatestVersion    string `json:"latest_version,omitempty"`
	UpgradeVersion   string `json:"upgrade_version,omitempty"`
	RepositoryID     string `json:"repository_id,omitempty"`
	RepositoryName   string `json:"repository_name,omitempty"`
	Upgradeable      bool   `json:"upgradeable"`
	Reason           string `json:"reason,omitempty"`
}
