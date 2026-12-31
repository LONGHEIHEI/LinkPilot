package services

import (
	"bytes"
	"context"
	"crypto/ed25519"
	"crypto/sha256"
	_ "embed"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"sync"
	"time"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/releaseversion"
)

const (
	CurrentVersion                 = "0.1.22"
	githubRepositoryURL            = "https://github.com/LONGHEIHEI/LinkPilot"
	releaseDownloadURL             = githubRepositoryURL + "/releases/download/"
	githubLatestManifestURL        = "https://raw.githubusercontent.com/LONGHEIHEI/LinkPilot/linkpilot-update-channel/latest.json"
	cnbRepositoryURL               = "https://cnb.cool/LONGHEIHEI/LinkPilot"
	cnbDownloadURL                 = cnbRepositoryURL + "/-/releases/download/"
	cnbLatestManifestURL           = cnbRepositoryURL + "/-/git/raw/linkpilot-update-channel/latest.json"
	githubPreviewManifestURL       = "https://raw.githubusercontent.com/LONGHEIHEI/LinkPilot/linkpilot-update-channel-preview/latest.json"
	cnbPreviewManifestURL          = cnbRepositoryURL + "/-/git/raw/linkpilot-update-channel-preview/latest.json"
	githubCPUILatestManifestURL    = "https://raw.githubusercontent.com/LONGHEIHEI/LinkPilot/linkpilot-cpui-update-channel/latest.json"
	cnbCPUILatestManifestURL       = cnbRepositoryURL + "/-/git/raw/linkpilot-cpui-update-channel/latest.json"
	githubCPUIPreviewManifestURL   = "https://raw.githubusercontent.com/LONGHEIHEI/LinkPilot/linkpilot-cpui-update-channel-preview/latest.json"
	cnbCPUIPreviewManifestURL      = cnbRepositoryURL + "/-/git/raw/linkpilot-cpui-update-channel-preview/latest.json"
	updateManifestName             = "latest.json"
	maxUpdateManifestSize          = 2 << 20
	maxManifestSignatureSize       = 1024
	maxInstallerMirrorCount        = 4
	updateMetadataTimeout          = 10 * time.Second
	installerDownloadTimeout       = 15 * time.Minute
	installerIdleTimeout           = 30 * time.Second
	cpuiInstallerNamePrefix        = "LinkPilot-Setup-"
	cpuiInstallerNameHint          = "LinkPilot-Setup-<version>.exe"
	wailsInstallerNamePrefix       = "LinkPilot_Setup_"
	wailsInstallerNameDisplay      = "LinkPilot_Setup_<version>.exe"
	defaultInstallerPatternLiteral = `(?i)^LinkPilot_Setup_[A-Za-z0-9][A-Za-z0-9._+\-]*\.exe$`
	cpuiInstallerPatternLiteral    = `(?i)^LinkPilot-Setup-[A-Za-z0-9][A-Za-z0-9._+\-]*\.exe$`

	// cnbUpdateChannelEnabled enables the CNB update channel and installer
	// mirror. Clients check CNB signed manifests first and fall back to
	// GitHub; manifests may list CNB and GitHub mirrors, with CNB preferred
	// for downloads while still requiring byte-identical verified payloads.
	cnbUpdateChannelEnabled = true
)

var (
	installerNamePattern     = regexp.MustCompile(defaultInstallerPatternLiteral)
	cpuiInstallerNamePattern = regexp.MustCompile(cpuiInstallerPatternLiteral)
	sha256Pattern            = regexp.MustCompile(`(?i)^[a-f0-9]{64}$`)

	//go:embed update_manifest_ed25519_public_key.txt
	updateManifestPublicKey string
)

type ReleaseInfo struct {
	TagName         string   `json:"tag_name"`
	Name            string   `json:"name"`
	Notes           string   `json:"notes"`
	PageURL         string   `json:"page_url"`
	InstallerURLs   []string `json:"installer_urls"`
	InstallerName   string   `json:"installer_name"`
	InstallerSize   int64    `json:"installer_size"`
	InstallerDigest string   `json:"installer_digest"`
}

type updateManifest struct {
	SchemaVersion int    `json:"schema_version"`
	Version       string `json:"version"`
	Name          string `json:"name"`
	Notes         string `json:"notes"`
	Installer     struct {
		Name   string   `json:"name"`
		Size   int64    `json:"size"`
		SHA256 string   `json:"sha256"`
		URLs   []string `json:"urls"`
	} `json:"installer"`
}

type UpdateCheckResult struct {
	CurrentVersion string      `json:"current_version"`
	Available      bool        `json:"available"`
	Release        ReleaseInfo `json:"release"`
}

type UpdaterService struct {
	settings            *SettingsService
	client              *http.Client
	manifestPublicKey   ed25519.PublicKey
	edition             Edition
	launchInstaller     func(string, int) error
	verifyInstaller     func(string) error
	downloadIdleTimeout time.Duration
	quit                func()
	// dataDir defaults to DataDirectory() lazily; tests inject a temp dir.
	dataDir         string
	now             func() time.Time
	healthTimeout   time.Duration
	healthCheck     func(context.Context, []string) []UpdateHealthEndpoint
	storeMu         sync.Mutex
	mu              sync.RWMutex
	progress        UpdateProgress
	operationActive bool
	// activePartialTag protects a partial currently being appended from being
	// pruned or listed by concurrent RPC calls.
	activePartialTag string
}

func NewUpdaterService(quit ...func()) *UpdaterService {
	return NewUpdaterServiceForEdition(EditionWails, quit...)
}

func NewUpdaterServiceForEdition(edition Edition, quit ...func()) *UpdaterService {
	edition = normalizeEdition(edition)
	service := &UpdaterService{
		client:            &http.Client{},
		manifestPublicKey: mustUpdateManifestPublicKey(),
		edition:           edition,
		launchInstaller: func(path string, processID int) error {
			return launchInstallerAfterExitForEdition(path, processID, edition)
		},
		verifyInstaller:     verifyDownloadedInstallerAuthenticity,
		downloadIdleTimeout: installerIdleTimeout,
		healthTimeout:       defaultUpdateHealthTimeout,
		progress:            UpdateProgress{State: "idle"},
	}
	if len(quit) > 0 {
		service.quit = quit[0]
	}
	return service
}

func NewUpdaterServiceWithSettings(settings *SettingsService, quit func()) *UpdaterService {
	return NewUpdaterServiceWithSettingsForEdition(settings, EditionWails, quit)
}

func NewUpdaterServiceWithSettingsForEdition(settings *SettingsService, edition Edition, quit func()) *UpdaterService {
	service := NewUpdaterServiceForEdition(edition, quit)
	service.settings = settings
	return service
}

type UpdateProgress struct {
	State       string `json:"state"`
	Downloaded  int64  `json:"downloaded"`
	Total       int64  `json:"total"`
	Message     string `json:"message,omitempty"`
	Stage       string `json:"stage,omitempty"`
	Resumed     bool   `json:"resumed,omitempty"`
	FromPartial bool   `json:"from_partial,omitempty"`
	Retryable   bool   `json:"retryable,omitempty"`
}

func (s *UpdaterService) Progress() UpdateProgress {
	s.mu.RLock()
	defer s.mu.RUnlock()
	return s.progress
}

func (s *UpdaterService) setProgress(progress UpdateProgress) {
	s.mu.Lock()
	s.progress = progress
	s.mu.Unlock()
}

func (s *UpdaterService) setActivePartialTag(tag string) {
	s.mu.Lock()
	s.activePartialTag = tag
	s.mu.Unlock()
}

func (s *UpdaterService) activePartial() string {
	s.mu.RLock()
	defer s.mu.RUnlock()
	return s.activePartialTag
}

func (s *UpdaterService) Check() (UpdateCheckResult, error) {
	channel := "stable"
	if s.settings != nil {
		s.settings.mu.RLock()
		channel = s.settings.settings.UpdateChannel
		s.settings.mu.RUnlock()
	}
	return s.checkVersion(CurrentVersion, channel)
}

// Preview is an explicit persisted opt-in, independent of the installed version.
// Both channels only offer newer versions, so switching never forces a downgrade.
func (s *UpdaterService) checkVersion(current, channel string) (UpdateCheckResult, error) {
	ctx, cancel := context.WithTimeout(context.Background(), updateMetadataTimeout)
	defer cancel()

	type metadataSource struct {
		name  string
		check func(context.Context) (ReleaseInfo, error)
	}
	stableURLs := manifestURLsForEdition(s.edition, "stable")
	urls := stableURLs
	if channel == "preview" {
		urls = manifestURLsForEdition(s.edition, "preview")
	}
	sources := make([]metadataSource, 0, len(urls))
	for _, manifestURL := range urls {
		sources = append(sources, metadataSource{name: manifestURL, check: func(ctx context.Context) (ReleaseInfo, error) {
			release, err := s.checkUpdateManifest(ctx, manifestURL)
			if err == nil && releaseversion.IsPrerelease(release.TagName) &&
				containsManifestURL(stableURLs, manifestURL) {
				return ReleaseInfo{}, errors.New("正式更新渠道包含预发布版本")
			}
			return release, err
		}})
	}
	type sourceResult struct {
		index   int
		release ReleaseInfo
		err     error
	}
	results := make(chan sourceResult, len(sources))
	for index, source := range sources {
		go func(index int, source metadataSource) {
			release, err := source.check(ctx)
			results <- sourceResult{index: index, release: release, err: err}
		}(index, source)
	}

	ordered := make([]sourceResult, len(sources))
	for range sources {
		result := <-results
		ordered[result.index] = result
	}
	candidates := make([]ReleaseInfo, 0, len(sources))
	errorsBySource := make([]string, 0, len(sources))
	for index, result := range ordered {
		if result.err != nil {
			errorsBySource = append(errorsBySource, sources[index].name+": "+result.err.Error())
			continue
		}
		candidates = append(candidates, result.release)
	}
	if len(candidates) == 0 {
		return UpdateCheckResult{}, errors.New(strings.Join(errorsBySource, "；"))
	}

	release, err := selectLatestReleaseForEdition(candidates, s.edition)
	if err != nil {
		return UpdateCheckResult{}, err
	}
	return UpdateCheckResult{
		CurrentVersion: current,
		Available:      isNewerVersion(release.TagName, current),
		Release:        release,
	}, nil
}

func (s *UpdaterService) checkUpdateManifest(ctx context.Context, manifestURL string) (ReleaseInfo, error) {
	if err := validateUpdateMetadataURLForEdition(manifestURL, s.edition); err != nil {
		return ReleaseInfo{}, errors.New("更新 manifest 地址无效")
	}
	request, err := http.NewRequestWithContext(ctx, http.MethodGet, manifestURL, nil)
	if err != nil {
		return ReleaseInfo{}, err
	}
	request.Header.Set("Accept", "application/json")
	request.Header.Set("User-Agent", "LinkPilot-Updater")
	response, err := s.client.Do(request)
	if err != nil {
		return ReleaseInfo{}, updateManifestRequestError("无法读取更新 manifest", err)
	}
	defer response.Body.Close()
	if response.StatusCode != http.StatusOK {
		return ReleaseInfo{}, fmt.Errorf("更新 manifest HTTP %d", response.StatusCode)
	}
	body, err := io.ReadAll(io.LimitReader(response.Body, maxUpdateManifestSize+1))
	if err != nil {
		return ReleaseInfo{}, fmt.Errorf("读取更新 manifest 失败：%w", err)
	}
	if len(body) > maxUpdateManifestSize {
		return ReleaseInfo{}, errors.New("更新 manifest 超过大小限制")
	}
	signatureURL := manifestURL + ".sig"
	if err := validateUpdateMetadataURLForEdition(signatureURL, s.edition); err != nil {
		return ReleaseInfo{}, errors.New("更新 manifest 签名地址无效")
	}
	signatureRequest, err := http.NewRequestWithContext(ctx, http.MethodGet, signatureURL, nil)
	if err != nil {
		return ReleaseInfo{}, err
	}
	signatureRequest.Header.Set("Accept", "application/octet-stream")
	signatureRequest.Header.Set("User-Agent", "LinkPilot-Updater")
	signatureResponse, err := s.client.Do(signatureRequest)
	if err != nil {
		return ReleaseInfo{}, updateManifestRequestError("无法读取更新 manifest 签名", err)
	}
	defer signatureResponse.Body.Close()
	if signatureResponse.StatusCode != http.StatusOK {
		return ReleaseInfo{}, fmt.Errorf("更新 manifest 签名 HTTP %d", signatureResponse.StatusCode)
	}
	signature, err := io.ReadAll(io.LimitReader(signatureResponse.Body, maxManifestSignatureSize+1))
	if err != nil {
		return ReleaseInfo{}, fmt.Errorf("读取更新 manifest 签名失败：%w", err)
	}
	if len(signature) > maxManifestSignatureSize {
		return ReleaseInfo{}, errors.New("更新 manifest 签名超过大小限制")
	}
	if len(s.manifestPublicKey) != ed25519.PublicKeySize ||
		len(signature) != ed25519.SignatureSize ||
		!ed25519.Verify(s.manifestPublicKey, body, signature) {
		return ReleaseInfo{}, errors.New("更新 manifest 的 Ed25519 签名无效")
	}

	decoder := json.NewDecoder(bytes.NewReader(body))
	decoder.DisallowUnknownFields()
	var manifest updateManifest
	if err := decoder.Decode(&manifest); err != nil {
		return ReleaseInfo{}, errors.New("更新 manifest JSON 无效")
	}
	if err := ensureJSONEOF(decoder); err != nil {
		return ReleaseInfo{}, errors.New("更新 manifest 包含多余内容")
	}
	return releaseFromManifestForEdition(manifest, s.edition)
}

// updateManifestRequestError keeps the transport/TLS/proxy/timeout cause
// visible to the user instead of collapsing every network failure into a
// generic "manifest unreadable" message. The *url.Error wrapper repeats the
// request URL that checkVersion already prefixes per source, so unwrap it and
// preserve the inner error chain for diagnostics.
func updateManifestRequestError(action string, err error) error {
	cause := err
	var urlErr *url.Error
	if errors.As(err, &urlErr) && urlErr.Err != nil {
		cause = urlErr.Err
	}
	if errors.Is(cause, context.DeadlineExceeded) {
		return fmt.Errorf("%s：请求超时（%w）", action, cause)
	}
	if errors.Is(cause, context.Canceled) {
		return fmt.Errorf("%s：请求已取消（%w）", action, cause)
	}
	return fmt.Errorf("%s：%w", action, cause)
}

func mustUpdateManifestPublicKey() ed25519.PublicKey {
	key, err := base64.StdEncoding.DecodeString(strings.TrimSpace(updateManifestPublicKey))
	if err != nil || len(key) != ed25519.PublicKeySize {
		panic("invalid embedded update manifest public key")
	}
	return ed25519.PublicKey(key)
}

func ensureJSONEOF(decoder *json.Decoder) error {
	var extra any
	if err := decoder.Decode(&extra); !errors.Is(err, io.EOF) {
		if err == nil {
			return errors.New("multiple JSON values")
		}
		return err
	}
	return nil
}

func releaseFromManifest(manifest updateManifest) (ReleaseInfo, error) {
	return releaseFromManifestForEdition(manifest, EditionWails)
}

func releaseFromManifestForEdition(manifest updateManifest, edition Edition) (ReleaseInfo, error) {
	edition = normalizeEdition(edition)
	if manifest.SchemaVersion != 1 {
		return ReleaseInfo{}, errors.New("manifest schema 版本不受支持")
	}
	tagName := normalizeTagName(manifest.Version)
	if versionKey(tagName) == nil {
		return ReleaseInfo{}, errors.New("manifest 版本号无效")
	}
	version := strings.TrimPrefix(tagName, "v")
	expectedName := expectedInstallerNameForEdition(edition, version)
	if manifest.Installer.Name != expectedName ||
		!installerNamePatternForEdition(edition).MatchString(manifest.Installer.Name) {
		if edition == EditionCPUI {
			return ReleaseInfo{}, fmt.Errorf("manifest 安装包名称与版本不一致（LinkPilot 需要 %s）", expectedName)
		}
		return ReleaseInfo{}, errors.New("manifest 安装包名称与版本不一致")
	}
	if manifest.Installer.Size <= 0 {
		return ReleaseInfo{}, errors.New("manifest 安装包大小无效")
	}
	digest, err := normalizeSHA256(manifest.Installer.SHA256)
	if err != nil {
		return ReleaseInfo{}, errors.New("manifest 缺少有效的 64 位 SHA-256")
	}
	if len(manifest.Installer.URLs) == 0 || len(manifest.Installer.URLs) > maxInstallerMirrorCount {
		return ReleaseInfo{}, errors.New("manifest 下载镜像数量无效")
	}
	urls := make([]string, 0, len(manifest.Installer.URLs))
	seen := make(map[string]struct{}, len(manifest.Installer.URLs))
	for _, mirrorURL := range manifest.Installer.URLs {
		if !cnbUpdateChannelEnabled && strings.HasPrefix(mirrorURL, cnbDownloadURL) {
			continue
		}
		if err := validateInstallerMirrorURLForEdition(mirrorURL, tagName, manifest.Installer.Name, edition); err != nil {
			return ReleaseInfo{}, fmt.Errorf("manifest 包含无效镜像：%w", err)
		}
		if _, exists := seen[mirrorURL]; exists {
			continue
		}
		seen[mirrorURL] = struct{}{}
		urls = append(urls, mirrorURL)
	}
	if len(urls) == 0 {
		return ReleaseInfo{}, errors.New("manifest 缺少可用的 GitHub 官方下载镜像")
	}
	urls = preferCNBMirror(urls)
	pageURL := githubRepositoryURL + "/releases/tag/" + tagName
	return ReleaseInfo{
		TagName: tagName, Name: strings.TrimSpace(manifest.Name), Notes: strings.TrimSpace(manifest.Notes),
		PageURL: pageURL, InstallerURLs: urls, InstallerName: manifest.Installer.Name,
		InstallerSize:   manifest.Installer.Size,
		InstallerDigest: "sha256:" + digest,
	}, nil
}

func selectLatestRelease(candidates []ReleaseInfo) (ReleaseInfo, error) {
	return selectLatestReleaseForEdition(candidates, EditionWails)
}

func selectLatestReleaseForEdition(candidates []ReleaseInfo, edition Edition) (ReleaseInfo, error) {
	edition = normalizeEdition(edition)
	if len(candidates) == 0 {
		return ReleaseInfo{}, errors.New("没有可用的更新元数据")
	}
	latest := candidates[0]
	for _, candidate := range candidates[1:] {
		if isNewerVersion(candidate.TagName, latest.TagName) {
			latest = candidate
		}
	}
	merged := latest
	for _, candidate := range candidates {
		if !sameVersion(candidate.TagName, latest.TagName) {
			continue
		}
		if !sameReleaseMetadata(candidate, latest) {
			return ReleaseInfo{}, errors.New("官方更新源对同一版本返回了不一致的元数据")
		}
	}
	if err := validateReleaseInfoForEdition(merged, edition); err != nil {
		return ReleaseInfo{}, err
	}
	return merged, nil
}

func sameReleaseMetadata(left ReleaseInfo, right ReleaseInfo) bool {
	if left.TagName != right.TagName || left.Name != right.Name || left.Notes != right.Notes ||
		left.PageURL != right.PageURL || left.InstallerName != right.InstallerName ||
		left.InstallerSize != right.InstallerSize || left.InstallerDigest != right.InstallerDigest ||
		len(left.InstallerURLs) != len(right.InstallerURLs) {
		return false
	}
	for index := range left.InstallerURLs {
		if left.InstallerURLs[index] != right.InstallerURLs[index] {
			return false
		}
	}
	return true
}

func (s *UpdaterService) Download(release ReleaseInfo) (string, error) {
	result, err := s.DownloadWithOptions(context.Background(), release, DownloadOptions{})
	return result.Path, err
}

// DownloadWithOptions downloads a validated installer with pre-update health
// checking, HTTP Range resume and persisted update state. Callers that have
// already completed their own explicit health check override can pass
// SkipHealthCheck; InstallAndQuit never performs a network check so an
// already-downloaded local installer remains usable offline.
func (s *UpdaterService) DownloadWithOptions(ctx context.Context, release ReleaseInfo, options DownloadOptions) (UpdateDownloadResult, error) {
	if ctx == nil {
		ctx = context.Background()
	}
	result := UpdateDownloadResult{}
	if !s.beginOperation() {
		return result, errors.New("更新操作正在进行，请勿重复操作")
	}
	defer s.endOperation()
	started := s.updateNow()
	s.setProgress(UpdateProgress{State: "starting", Total: release.InstallerSize, Stage: "starting"})
	if err := validateReleaseInfoForEdition(release, s.edition); err != nil {
		return result, s.finishDownloadFailure(release, started, "validate", "failed", err, false, false, false, "metadata_invalid")
	}
	expectedDigest, _ := normalizeSHA256(release.InstallerDigest)
	tag := normalizeTagName(release.TagName)
	dataDir := s.updateDataDir()
	// Starting a new download attempt explicitly clears any previous recovery
	// notice; a new failure will record a fresh one.
	s.storeMu.Lock()
	_ = clearRecoveryStateAt(dataDir)
	s.storeMu.Unlock()
	if !options.SkipHealthCheck {
		s.setProgress(UpdateProgress{
			State: "network_check", Total: release.InstallerSize,
			Stage: "network_check", Message: "正在检查更新源连接",
		})
		health, healthErr := s.CheckHealth(ctx, &release)
		if healthErr != nil {
			if ctx.Err() != nil {
				return result, s.finishDownloadFailure(release, started, "network_check", "canceled",
					fmt.Errorf("下载已取消：%w", ctx.Err()), true, false, false, "download_canceled")
			}
			return result, s.finishDownloadFailure(release, started, "network_check", "failed",
				fmt.Errorf("更新前网络检查失败：%v", healthErr), false, false, false, "network_check_failed")
		}
		if !health.OK {
			message := fmt.Sprintf("更新源网络检查未通过：%s。请检查网络后重试，或跳过检查继续下载；已下载到本地的安装包可直接安装", health.Message)
			return result, s.finishDownloadFailure(release, started, "network_check", "failed",
				errors.New(message), true, false, false, "retry_network")
		}
		if ctx.Err() != nil {
			return result, s.finishDownloadFailure(release, started, "network_check", "canceled",
				fmt.Errorf("下载已取消：%w", ctx.Err()), true, false, false, "download_canceled")
		}
	}
	s.setActivePartialTag(tag)
	defer s.setActivePartialTag("")
	if options.Restart {
		if err := s.removePartial(tag); err != nil {
			return result, s.finishDownloadFailure(release, started, "download", "failed", err, true, false, false, "retry_download")
		}
	}
	s.prunePartials(tag)
	state := s.loadPartialState(release, tag, expectedDigest)
	if state == nil {
		state = &partialResumeState{offset: 0, hasher: sha256.New()}
	}
	fromPartial := state.offset > 0
	partialPath := mustPartialPath(dataDir, tag)
	if state.offset == release.InstallerSize && partialPath != "" {
		s.setProgress(UpdateProgress{
			State: "verifying", Downloaded: release.InstallerSize, Total: release.InstallerSize,
			Stage: "verifying", FromPartial: fromPartial,
		})
		if verifyErr := s.verifyInstaller(partialPath); verifyErr != nil {
			_ = s.removePartial(tag)
			return result, s.finishDownloadFailure(release, started, "verify", "failed",
				fmt.Errorf("Authenticode 验证失败：%w", verifyErr), false, false, fromPartial, "download_rejected")
		}
		target, copyErr := s.copyPartialToTempInstaller(partialPath, release.InstallerName)
		if copyErr != nil {
			return result, s.finishDownloadFailure(release, started, "commit", "failed",
				fmt.Errorf("提交安装包失败：%w", copyErr), true, false, fromPartial, "resume_available")
		}
		_ = s.removePartial(tag)
		result = UpdateDownloadResult{
			Path: target, Resumed: fromPartial, FromPartial: fromPartial,
			Size: release.InstallerSize, SHA256: expectedDigest,
		}
		s.setProgress(UpdateProgress{
			State: "ready", Downloaded: release.InstallerSize, Total: release.InstallerSize,
			Stage: "ready", Resumed: fromPartial, FromPartial: fromPartial,
		})
		return result, nil
	}
	attemptFailures := make([]string, 0, len(release.InstallerURLs))
	for _, mirrorURL := range release.InstallerURLs {
		label := updateMirrorLabel(mirrorURL)
		s.setProgress(UpdateProgress{
			State: "downloading", Downloaded: state.offset, Total: release.InstallerSize,
			Message: label, Stage: "downloading", Resumed: state.offset > 0,
			FromPartial: fromPartial, Retryable: true,
		})
		attemptCtx, cancel := context.WithTimeout(ctx, installerDownloadTimeout)
		nextState, usedRange, integrityFailure, attemptErr := s.downloadInstallerMirror(
			attemptCtx, mirrorURL, release, tag, expectedDigest, state, fromPartial,
		)
		cancel()
		if nextState != nil {
			state = nextState
		}
		if attemptErr != nil {
			if integrityFailure {
				wrapped := fmt.Errorf(
					"检测到官方更新镜像内容或签名不一致，已拒绝安装：%s: %s",
					label, attemptErr.Error(),
				)
				return result, s.finishDownloadFailure(release, started, "verify", "failed",
					wrapped, false, false, fromPartial, "download_rejected")
			}
			if ctx.Err() != nil {
				return result, s.finishDownloadFailure(release, started, "download", "canceled",
					fmt.Errorf("下载已取消：%w", ctx.Err()), true, state.offset > 0, fromPartial, "download_canceled")
			}
			attemptFailures = append(attemptFailures, label+": "+attemptErr.Error())
			continue
		}
		partialPath = mustPartialPath(dataDir, tag)
		if partialPath == "" {
			return result, s.finishDownloadFailure(release, started, "commit", "failed",
				errors.New("已下载的安装包临时文件不存在"), true, usedRange, fromPartial, "resume_available")
		}
		target, copyErr := s.copyPartialToTempInstaller(partialPath, release.InstallerName)
		if copyErr != nil {
			return result, s.finishDownloadFailure(release, started, "commit", "failed",
				fmt.Errorf("提交安装包失败：%w", copyErr), true, usedRange, fromPartial, "resume_available")
		}
		_ = s.removePartial(tag)
		result = UpdateDownloadResult{
			Path: target, Resumed: usedRange, FromPartial: fromPartial,
			Size: release.InstallerSize, SHA256: expectedDigest,
		}
		s.setProgress(UpdateProgress{
			State: "ready", Downloaded: release.InstallerSize, Total: release.InstallerSize,
			Stage: "ready", Resumed: usedRange, FromPartial: fromPartial,
		})
		return result, nil
	}
	message := "所有官方更新镜像均下载失败"
	if len(attemptFailures) > 0 {
		message += "：" + strings.Join(attemptFailures, "；")
	}
	retained := state != nil && state.offset > 0 && state.offset < release.InstallerSize
	action := "retry_download"
	if retained {
		action = "resume_available"
		message += "；已保留断点，可重试继续下载"
	}
	return result, s.finishDownloadFailure(release, started, "download", "failed",
		errors.New(message), true, false, fromPartial, action)
}

func (s *UpdaterService) finishDownloadFailure(
	release ReleaseInfo,
	started time.Time,
	stage string,
	outcome string,
	failure error,
	retryable bool,
	resumed bool,
	fromPartial bool,
	action string,
) error {
	dataDir := s.updateDataDir()
	now := s.updateNow()
	tag := normalizeTagName(release.TagName)
	if tag == "" {
		tag = strings.TrimSpace(release.TagName)
	}
	if tag == "" {
		tag = "vunknown"
	}
	message := ""
	if failure != nil {
		message = failure.Error()
	}
	summary := sanitizeUpdateErrorSummary(dataDir, message)
	digest, _ := normalizeSHA256(release.InstallerDigest)
	s.storeMu.Lock()
	attempt := failedUpdateAttemptsAt(dataDir, tag) + 1
	allowedRetry := retryable && attempt < updateMaxAttempts
	blocked := attempt >= updateMaxAttempts
	historyID := newUpdateID("update", now)
	entry := UpdateHistoryEntry{
		ID:              historyID,
		Operation:       "download",
		FromVersion:     CurrentVersion,
		ToVersion:       tag,
		StartedAt:       started,
		FinishedAt:      now,
		Stage:           stage,
		Outcome:         outcome,
		ErrorSummary:    summary,
		DurationMS:      maxInt64(0, now.Sub(started).Milliseconds()),
		InstallerName:   release.InstallerName,
		InstallerSize:   release.InstallerSize,
		InstallerSHA256: digest,
		Resumed:         resumed,
		Retryable:       allowedRetry,
		RecoveryAction:  action,
		Attempt:         attempt,
	}
	_ = appendUpdateHistoryAt(dataDir, entry)
	if outcome == "failed" {
		recoveryMessage := summary
		switch action {
		case "resume_available":
			recoveryMessage += "；已保留断点，可重试继续下载"
		case "download_rejected":
			recoveryMessage += "；已清理未通过校验的下载数据"
		case "retry_network":
			recoveryMessage += "；请检查网络后重试，或跳过检查继续下载"
		case "download_retry":
			recoveryMessage += "；可重试下载"
		case "retry_download":
			recoveryMessage += "；可重试下载"
		case "metadata_invalid":
			recoveryMessage += "；请重新检查更新"
		}
		if blocked {
			recoveryMessage += "；该版本已多次失败，已暂停自动重试，请手动处理"
		}
		state := UpdateRecoveryState{
			SchemaVersion: updateSchemaVersion,
			ID:            historyID,
			RecordedAt:    now,
			FromVersion:   CurrentVersion,
			ToVersion:     tag,
			Stage:         stage,
			Outcome:       "failed",
			Action:        action,
			Message:       sanitizeUpdateErrorSummary(dataDir, recoveryMessage),
			Retryable:     allowedRetry,
			Blocked:       blocked,
			Attempt:       attempt,
		}
		_ = writeRecoveryStateAt(dataDir, state)
	}
	s.storeMu.Unlock()
	progressState := "failed"
	if stage == "network_check" {
		progressState = "network_check_failed"
	}
	s.setProgress(UpdateProgress{
		State:       progressState,
		Total:       release.InstallerSize,
		Message:     message,
		Stage:       stage,
		Resumed:     resumed,
		FromPartial: fromPartial,
		Retryable:   allowedRetry,
	})
	return failure
}

// InstallAndQuit launches the verified update helper and then leaves the
// application through its normal lifecycle path. The lifecycle callback is
// responsible for stopping the engine and restoring system networking before
// the process exits. Keeping both actions behind one backend call prevents the
// web layer from bypassing cleanup with a raw application quit.
func (s *UpdaterService) InstallAndQuit(installerPath string) error {
	if !s.beginOperation() {
		return errors.New("更新操作正在进行，请勿重复操作")
	}
	if s.quit == nil {
		s.endOperation()
		return errors.New("应用退出清理尚未初始化")
	}
	s.setProgress(UpdateProgress{State: "installing", Stage: "install"})
	dataDir := s.updateDataDir()
	now := s.updateNow()
	toVersion := versionFromInstallerFileName(filepath.Base(installerPath))
	attempt := 0
	s.storeMu.Lock()
	attempt = failedUpdateAttemptsAt(dataDir, toVersion) + 1
	s.storeMu.Unlock()
	backup, backupErr := s.createBackup(CurrentVersion, toVersion)
	if backupErr != nil {
		return s.failInstallBeforeLaunch(fmt.Errorf("创建更新前配置备份失败：%w", backupErr), "install", false)
	}
	backupID := ""
	if backup != nil {
		backupID = backup.ID
	}
	s.storeMu.Lock()
	_ = clearRecoveryStateAt(dataDir)
	s.storeMu.Unlock()
	absolutePath, absErr := filepath.Abs(installerPath)
	if absErr != nil {
		absolutePath = installerPath
	}
	size, digest := installerFileMetadata(absolutePath)
	pending := UpdatePendingJournal{
		SchemaVersion:   updateSchemaVersion,
		ID:              newUpdateID("pending", now),
		HistoryID:       newUpdateID("update", now),
		CreatedAt:       now,
		FromVersion:     CurrentVersion,
		ToVersion:       toVersion,
		InstallerPath:   absolutePath,
		InstallerName:   filepath.Base(installerPath),
		InstallerSize:   size,
		InstallerSHA256: digest,
		BackupID:        backupID,
		Attempt:         attempt,
	}
	s.storeMu.Lock()
	pendingErr := writePendingAt(dataDir, pending)
	var historyErr error
	if pendingErr == nil {
		historyErr = appendUpdateHistoryAt(dataDir, UpdateHistoryEntry{
			ID:              pending.HistoryID,
			Operation:       "install",
			FromVersion:     pending.FromVersion,
			ToVersion:       pending.ToVersion,
			StartedAt:       now,
			Stage:           "install",
			Outcome:         "installing",
			InstallerName:   pending.InstallerName,
			InstallerSize:   pending.InstallerSize,
			InstallerSHA256: pending.InstallerSHA256,
			BackupID:        pending.BackupID,
			Retryable:       attempt < updateMaxAttempts,
			Attempt:         attempt,
		})
		if historyErr != nil {
			_ = clearPendingAt(dataDir)
		}
	}
	s.storeMu.Unlock()
	if pendingErr != nil {
		return s.failInstallBeforeLaunch(fmt.Errorf("记录更新待处理状态失败：%w", pendingErr), "install", false)
	}
	if historyErr != nil {
		return s.failInstallBeforeLaunch(fmt.Errorf("记录更新历史失败：%w", historyErr), "install", false)
	}
	s.setProgress(UpdateProgress{State: "installing", Stage: "install"})
	if err := s.launchInstaller(installerPath, os.Getpid()); err != nil {
		s.storeMu.Lock()
		state := resolveFailedUpdateAt(dataDir, &pending, "launch", err, s.updateNow(), true)
		s.storeMu.Unlock()
		s.reloadSettingsAfterRestore(state)
		s.setProgress(UpdateProgress{
			State:     "failed",
			Total:     pending.InstallerSize,
			Message:   state.Message,
			Stage:     "launch",
			Retryable: state.Retryable,
		})
		s.endOperation()
		return errors.New(state.Message)
	}
	s.setProgress(UpdateProgress{State: "installing", Stage: "install"})
	s.quit()
	return nil
}

func (s *UpdaterService) failInstallBeforeLaunch(err error, stage string, retryable bool) error {
	s.setProgress(UpdateProgress{
		State:     "failed",
		Message:   err.Error(),
		Stage:     stage,
		Retryable: retryable,
	})
	s.endOperation()
	return err
}

func (s *UpdaterService) reloadSettingsAfterRestore(state UpdateRecoveryState) {
	if s.settings == nil || state.Action != "restored_backup" || state.Outcome != "rolled_back" {
		return
	}
	_ = s.settings.ReloadFromDisk()
}

func versionFromInstallerFileName(name string) string {
	lower := strings.ToLower(name)
	if !strings.HasSuffix(lower, ".exe") {
		return "unknown"
	}
	stem := name[:len(name)-len(".exe")]
	for _, prefix := range []string{cpuiInstallerNamePrefix, wailsInstallerNamePrefix} {
		if len(stem) <= len(prefix) || !strings.EqualFold(stem[:len(prefix)], prefix) {
			continue
		}
		version := stem[len(prefix):]
		tag := normalizeTagName(version)
		if version != "" && versionKey(tag) != nil {
			return tag
		}
	}
	return "unknown"
}

func installerFileMetadata(path string) (int64, string) {
	info, err := os.Stat(path)
	if err != nil || !info.Mode().IsRegular() || info.Size() < 0 {
		return 0, ""
	}
	size := info.Size()
	file, err := os.Open(path)
	if err != nil {
		return size, ""
	}
	defer file.Close()
	hasher := sha256.New()
	if _, err := io.Copy(hasher, file); err != nil {
		return size, ""
	}
	return size, hex.EncodeToString(hasher.Sum(nil))
}

func (s *UpdaterService) beginOperation() bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.operationActive {
		return false
	}
	s.operationActive = true
	return true
}
func (s *UpdaterService) endOperation() { s.mu.Lock(); s.operationActive = false; s.mu.Unlock() }

type updateProgressWriter struct {
	writer  io.Writer
	written int64
	onWrite func(int64)
}

func (w *updateProgressWriter) Write(data []byte) (int, error) {
	count, err := w.writer.Write(data)
	w.written += int64(count)
	if w.onWrite != nil {
		w.onWrite(w.written)
	}
	return count, err
}

func manifestURLsForEdition(edition Edition, channel string) []string {
	edition = normalizeEdition(edition)
	stable := []string{githubLatestManifestURL}
	preview := []string{githubPreviewManifestURL}
	if edition == EditionCPUI {
		stable = []string{githubCPUILatestManifestURL}
		preview = []string{githubCPUIPreviewManifestURL}
	}
	if cnbUpdateChannelEnabled {
		if edition == EditionCPUI {
			stable = append([]string{cnbCPUILatestManifestURL}, stable...)
			preview = append([]string{cnbCPUIPreviewManifestURL}, preview...)
		} else {
			stable = append([]string{cnbLatestManifestURL}, stable...)
			preview = append([]string{cnbPreviewManifestURL}, preview...)
		}
	}
	if channel != "preview" {
		return stable
	}
	return append(append([]string{}, stable...), preview...)
}

func containsManifestURL(urls []string, candidate string) bool {
	for _, value := range urls {
		if value == candidate {
			return true
		}
	}
	return false
}

func validateUpdateMetadataURL(value string) error {
	return validateUpdateMetadataURLForEdition(value, EditionWails)
}

func validateUpdateMetadataURLForEdition(value string, edition Edition) error {
	for _, allowed := range manifestURLsForEdition(edition, "preview") {
		if value == allowed || value == allowed+".sig" {
			return nil
		}
	}
	return errors.New("必须使用 LinkPilot 官方 signed update channel 地址")
}

func validateInstallerMirrorURL(value string, tagName string, installerName string) error {
	return validateInstallerMirrorURLForEdition(value, tagName, installerName, EditionWails)
}

func validateInstallerMirrorURLForEdition(value string, tagName string, installerName string, edition Edition) error {
	edition = normalizeEdition(edition)
	parsed, err := url.Parse(value)
	if err != nil || parsed.Scheme != "https" || parsed.User != nil || parsed.Opaque != "" ||
		parsed.RawQuery != "" || parsed.Fragment != "" || parsed.RawPath != "" ||
		parsed.ForceQuery || parsed.Path == "" {
		return errors.New("安装包必须使用官方 HTTPS Release 地址")
	}
	canonicalTag := normalizeTagName(tagName)
	if versionKey(canonicalTag) == nil || installerName == "" {
		return errors.New("安装包版本或名称无效")
	}
	if !installerNamePatternForEdition(edition).MatchString(installerName) {
		if edition == EditionCPUI {
			return fmt.Errorf("安装包名称必须符合 %s", cpuiInstallerNameHint)
		}
		return errors.New("安装包名称无效")
	}
	githubURL := releaseDownloadURL + canonicalTag + "/" + installerName
	cnbURL := cnbDownloadURL + canonicalTag + "/" + installerName
	if value == githubURL || (cnbUpdateChannelEnabled && value == cnbURL) {
		return nil
	}
	return errors.New("安装包地址必须与官方版本和文件名完全匹配")
}

func validateReleaseInfo(release ReleaseInfo) error {
	return validateReleaseInfoForEdition(release, EditionWails)
}

func validateReleaseInfoForEdition(release ReleaseInfo, edition Edition) error {
	edition = normalizeEdition(edition)
	tagName := normalizeTagName(release.TagName)
	if versionKey(tagName) == nil || release.TagName != tagName {
		return errors.New("更新版本号无效")
	}
	version := strings.TrimPrefix(tagName, "v")
	expectedName := expectedInstallerNameForEdition(edition, version)
	if release.InstallerName != expectedName ||
		!installerNamePatternForEdition(edition).MatchString(release.InstallerName) {
		if edition == EditionCPUI {
			return fmt.Errorf("安装包名称与更新版本不一致（LinkPilot 需要 %s）", expectedName)
		}
		return errors.New("安装包名称与更新版本不一致")
	}
	if release.InstallerSize <= 0 {
		return errors.New("安装包大小无效")
	}
	if _, err := normalizeSHA256(release.InstallerDigest); err != nil {
		return errors.New("更新信息缺少有效的安装包 SHA-256")
	}
	if len(release.InstallerURLs) == 0 || len(release.InstallerURLs) > maxInstallerMirrorCount {
		return errors.New("安装包镜像数量无效")
	}
	seen := make(map[string]struct{}, len(release.InstallerURLs))
	for _, mirrorURL := range release.InstallerURLs {
		if err := validateInstallerMirrorURLForEdition(mirrorURL, tagName, release.InstallerName, edition); err != nil {
			return fmt.Errorf("安装包镜像无效：%w", err)
		}
		if _, exists := seen[mirrorURL]; exists {
			return errors.New("安装包镜像重复")
		}
		seen[mirrorURL] = struct{}{}
	}
	if release.PageURL != "" {
		expectedPageURL := githubRepositoryURL + "/releases/tag/" + tagName
		if release.PageURL != expectedPageURL {
			return errors.New("发布页地址与更新版本不一致")
		}
	}
	return nil
}

func normalizeSHA256(value string) (string, error) {
	value = strings.TrimSpace(value)
	if len(value) >= len("sha256:") && strings.EqualFold(value[:len("sha256:")], "sha256:") {
		value = value[len("sha256:"):]
	}
	if !sha256Pattern.MatchString(value) {
		return "", errors.New("invalid SHA-256")
	}
	return strings.ToLower(value), nil
}

func normalizeTagName(value string) string {
	value = strings.TrimSpace(value)
	if value == "" {
		return ""
	}
	if value[0] == 'v' || value[0] == 'V' {
		return "v" + value[1:]
	}
	return "v" + value
}

func sameVersion(left string, right string) bool {
	leftKey, rightKey := versionKey(left), versionKey(right)
	if leftKey == nil || rightKey == nil {
		return false
	}
	for index := range leftKey {
		if leftKey[index] != rightKey[index] {
			return false
		}
	}
	return true
}

func installerNamePatternForEdition(edition Edition) *regexp.Regexp {
	if normalizeEdition(edition) == EditionCPUI {
		return cpuiInstallerNamePattern
	}
	return installerNamePattern
}

func expectedInstallerNameForEdition(edition Edition, version string) string {
	version = strings.TrimPrefix(normalizeTagName(version), "v")
	if normalizeEdition(edition) == EditionCPUI {
		return cpuiInstallerNamePrefix + version + ".exe"
	}
	return wailsInstallerNamePrefix + version + ".exe"
}

func officialInstallerMirrorsForEdition(tagName string, installerName string, edition Edition) []string {
	edition = normalizeEdition(edition)
	tagName = normalizeTagName(tagName)
	prefix := wailsInstallerNamePrefix
	if edition == EditionCPUI {
		prefix = cpuiInstallerNamePrefix
	}
	if !strings.HasPrefix(installerName, prefix) {
		return nil
	}
	mirrors := []string{}
	if cnbUpdateChannelEnabled {
		mirrors = append(mirrors, cnbDownloadURL+tagName+"/"+installerName)
	}
	return append(mirrors, releaseDownloadURL+tagName+"/"+installerName)
}

func officialInstallerMirrors(tagName string, installerName string) []string {
	return officialInstallerMirrorsForEdition(tagName, installerName, EditionWails)
}

func preferCNBMirror(values []string) []string {
	if !cnbUpdateChannelEnabled {
		return values
	}
	result := make([]string, 0, len(values))
	for _, value := range values {
		if strings.HasPrefix(value, cnbDownloadURL) {
			result = append(result, value)
		}
	}
	for _, value := range values {
		if !strings.HasPrefix(value, cnbDownloadURL) {
			result = append(result, value)
		}
	}
	return result
}

func updateMirrorLabel(value string) string {
	parsed, err := url.Parse(value)
	if err != nil || parsed.Host == "" {
		return "未知镜像"
	}
	return parsed.Host
}

func versionKey(value string) []int {
	return releaseversion.Key(value)
}

func isNewerVersion(candidate string, current string) bool {
	left, right := versionKey(candidate), versionKey(current)
	if left == nil || right == nil {
		return false
	}
	for index := range left {
		if left[index] != right[index] {
			return left[index] > right[index]
		}
	}
	return false
}
