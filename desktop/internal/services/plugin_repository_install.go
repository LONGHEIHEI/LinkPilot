package services

import (
	"context"
	"fmt"
	"os"
	"runtime"
	"strings"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/plugins"
)

// PluginRepositoryInstallResult reports one repository-driven install or
// upgrade. Plugin holds the resulting manager view; config/rules are never
// applied automatically.
type PluginRepositoryInstallResult struct {
	Plugin          plugins.PluginInfo `json:"plugin"`
	RepositoryID    string             `json:"repository_id"`
	RepositoryName  string             `json:"repository_name,omitempty"`
	Version         string             `json:"version"`
	SHA256          string             `json:"sha256"`
	KeyID           string             `json:"key_id,omitempty"`
	Upgraded        bool               `json:"upgraded"`
	PreviousVersion string             `json:"previous_version,omitempty"`
}

type resolvedRepositoryInstall struct {
	source         plugins.RepositorySource
	repositoryName string
	plugin         plugins.RepositoryPlugin
	version        plugins.RepositoryVersion
	pkg            plugins.RepositoryPackage
}

func repositoryHostCompatible(hostAPI string) bool {
	constraint, err := plugins.ParseConstraint(hostAPI)
	if err != nil {
		return false
	}
	host, err := plugins.ParseVersion(plugins.HostAPIVersion)
	if err != nil {
		return false
	}
	return constraint.Allows(host)
}

func repositoryVersionUsable(version plugins.RepositoryVersion) bool {
	if version.Yanked || !repositoryHostCompatible(version.HostAPI) {
		return false
	}
	_, available := selectedCatalogPackage(version.Packages, runtime.GOOS, runtime.GOARCH)
	return available
}

func resolveRepositoryInstallLocked(store *plugins.RepositoryStore, pluginID, version string) (resolvedRepositoryInstall, error) {
	version = strings.TrimSpace(version)
	foundPlugin := false
	shadowedBy := ""
	for _, source := range store.Sources() {
		cached, err := store.LoadCache(source.ID)
		if err != nil || cached == nil {
			continue
		}
		finalURL := cached.FinalURL
		if finalURL == "" {
			finalURL = source.URL
		}
		index, err := plugins.ParseRepositoryIndex(cached.Data, finalURL)
		if err != nil {
			continue
		}
		var target *plugins.RepositoryPlugin
		for indexPosition := range index.Plugins {
			if index.Plugins[indexPosition].ID == pluginID {
				target = &index.Plugins[indexPosition]
				break
			}
		}
		if target == nil {
			continue
		}
		if foundPlugin {
			continue
		}
		foundPlugin = true
		shadowedBy = source.ID
		repositoryName := index.Metadata.Name
		if repositoryName == "" {
			repositoryName = source.Name
		}
		if repositoryName == "" {
			repositoryName = source.ID
		}
		if version != "" {
			for indexPosition := range target.Versions {
				candidate := target.Versions[indexPosition]
				if candidate.Version != version {
					continue
				}
				if candidate.Yanked {
					return resolvedRepositoryInstall{}, fmt.Errorf("插件 %s 的版本 %s 已撤回，拒绝安装", pluginID, version)
				}
				if !repositoryHostCompatible(candidate.HostAPI) {
					return resolvedRepositoryInstall{}, fmt.Errorf("插件 %s 的版本 %s 需要宿主 API %s，当前宿主版本为 %s", pluginID, version, candidate.HostAPI, plugins.HostAPIVersion)
				}
				pkg, ok := selectedCatalogPackage(candidate.Packages, runtime.GOOS, runtime.GOARCH)
				if !ok {
					return resolvedRepositoryInstall{}, fmt.Errorf("插件 %s 的版本 %s 没有适用于当前平台 %s/%s 的安装包", pluginID, version, runtime.GOOS, runtime.GOARCH)
				}
				return resolvedRepositoryInstall{
					source:         source,
					repositoryName: repositoryName,
					plugin:         *target,
					version:        candidate,
					pkg:            pkg,
				}, nil
			}
			return resolvedRepositoryInstall{}, fmt.Errorf("仓库 %s 中不存在插件 %s 的版本 %s", repositoryName, pluginID, version)
		}
		hasNonYanked := false
		hasCompatible := false
		for indexPosition := range target.Versions {
			candidate := target.Versions[indexPosition]
			if candidate.Yanked {
				continue
			}
			hasNonYanked = true
			if !repositoryHostCompatible(candidate.HostAPI) {
				continue
			}
			hasCompatible = true
			pkg, ok := selectedCatalogPackage(candidate.Packages, runtime.GOOS, runtime.GOARCH)
			if !ok {
				continue
			}
			return resolvedRepositoryInstall{
				source:         source,
				repositoryName: repositoryName,
				plugin:         *target,
				version:        candidate,
				pkg:            pkg,
			}, nil
		}
		switch {
		case !hasNonYanked:
			return resolvedRepositoryInstall{}, fmt.Errorf("插件 %s 在仓库 %s 中没有未撤回的版本", pluginID, repositoryName)
		case !hasCompatible:
			return resolvedRepositoryInstall{}, fmt.Errorf("插件 %s 在仓库 %s 中没有兼容当前宿主 API 的版本", pluginID, repositoryName)
		default:
			return resolvedRepositoryInstall{}, fmt.Errorf("插件 %s 在仓库 %s 中没有适用于当前平台 %s/%s 的安装包", pluginID, repositoryName, runtime.GOOS, runtime.GOARCH)
		}
	}
	if shadowedBy != "" {
		return resolvedRepositoryInstall{}, fmt.Errorf("仓库目录中未找到可用插件条目：%s", pluginID)
	}
	return resolvedRepositoryInstall{}, fmt.Errorf("仓库目录中未找到插件 %s；请先刷新仓库", pluginID)
}

// InstallFromRepository resolves a plugin version from the cached catalog,
// downloads and verifies the platform archive, then installs it through the
// manager. An empty version selects the newest non-yanked version compatible
// with the current host API and platform. Installs never apply config or rules
// automatically.
func (s *PluginService) InstallFromRepository(ctx context.Context, pluginID, version string) (PluginRepositoryInstallResult, error) {
	manager, err := s.requireManager()
	if err != nil {
		return PluginRepositoryInstallResult{}, err
	}
	store, err := s.requireRepositories()
	if err != nil {
		return PluginRepositoryInstallResult{}, err
	}
	pluginID = strings.TrimSpace(pluginID)
	s.repositoryMu.Lock()
	defer s.repositoryMu.Unlock()
	resolved, err := resolveRepositoryInstallLocked(store, pluginID, version)
	if err != nil {
		return PluginRepositoryInstallResult{}, err
	}
	installedList, err := manager.List()
	if err != nil {
		return PluginRepositoryInstallResult{}, err
	}
	var existing *plugins.PluginInfo
	for index := range installedList {
		if installedList[index].Manifest.ID == pluginID {
			copy := installedList[index]
			existing = &copy
			break
		}
	}
	targetVersion, err := plugins.ParseVersion(resolved.version.Version)
	if err != nil {
		return PluginRepositoryInstallResult{}, err
	}
	upgraded := false
	previousVersion := ""
	if existing != nil {
		previousVersion = existing.Manifest.Version
		currentVersion, parseErr := plugins.ParseVersion(existing.Manifest.Version)
		if parseErr != nil {
			return PluginRepositoryInstallResult{}, fmt.Errorf("已安装版本记录无效：%w", parseErr)
		}
		switch targetVersion.Compare(currentVersion) {
		case 0:
		case -1:
			return PluginRepositoryInstallResult{}, fmt.Errorf("不支持降级：已安装 %s，仓库目标版本为 %s", currentVersion.String(), targetVersion.String())
		default:
			upgraded = true
		}
	}
	tempPath, err := store.DownloadPackage(ctx, resolved.pkg)
	if err != nil {
		return PluginRepositoryInstallResult{}, err
	}
	defer func() { _ = os.Remove(tempPath) }()
	if err := manager.VerifyDetachedSignature(resolved.pkg.Signature, resolved.pkg.SHA256); err != nil {
		return PluginRepositoryInstallResult{}, err
	}
	info, err := manager.InstallWithOptions(tempPath, plugins.InstallOptions{
		ExpectedID:        resolved.plugin.ID,
		ExpectedVersion:   resolved.version.Version,
		ExpectedHostAPI:   resolved.version.HostAPI,
		PackageSHA256:     resolved.pkg.SHA256,
		DetachedSignature: resolved.pkg.Signature,
	})
	if err != nil {
		return PluginRepositoryInstallResult{}, err
	}
	keyID := info.KeyID
	if keyID == "" && resolved.pkg.Signature != nil {
		keyID = resolved.pkg.Signature.KeyID
	}
	return PluginRepositoryInstallResult{
		Plugin:          info,
		RepositoryID:    resolved.source.ID,
		RepositoryName:  resolved.repositoryName,
		Version:         resolved.version.Version,
		SHA256:          resolved.pkg.SHA256,
		KeyID:           keyID,
		Upgraded:        upgraded,
		PreviousVersion: previousVersion,
	}, nil
}

// UpgradeFromRepository upgrades one installed plugin to the target chosen by
// CheckUpdates. Missing updates, host-incompatible targets, yanked versions
// and downgrades are reported as errors.
func (s *PluginService) UpgradeFromRepository(ctx context.Context, pluginID string) (PluginRepositoryInstallResult, error) {
	pluginID = strings.TrimSpace(pluginID)
	updates, err := s.CheckUpdates(ctx)
	if err != nil {
		return PluginRepositoryInstallResult{}, err
	}
	for _, update := range updates {
		if update.PluginID != pluginID {
			continue
		}
		if !update.Upgradeable || update.UpgradeVersion == "" {
			return PluginRepositoryInstallResult{}, fmt.Errorf("无法升级插件 %s：%s", pluginID, updateReasonMessage(update.Reason))
		}
		return s.InstallFromRepository(ctx, pluginID, update.UpgradeVersion)
	}
	return PluginRepositoryInstallResult{}, fmt.Errorf("插件未安装：%s", pluginID)
}
