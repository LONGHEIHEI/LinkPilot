// Package plugins implements LinkPilot's out-of-process plugin platform:
// strict package/manifest validation, lifecycle management, signature and
// permission enforcement, schema-validated configuration and the JSONL runtime
// supervisor. Network semantics stay in the host; plugins only return data
// through declared hooks.
package plugins

import (
	"context"
	"crypto/ed25519"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"reflect"
	"sort"
	"strings"
	"sync"
	"time"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/envcompat"
)

// OfficialSigningKeyID is the key id used for official LinkPilot plugin
// packages. It matches plugin-repo-build's default signing key id.
const OfficialSigningKeyID = "linkpilot-release"

// Options configures a plugin Manager.
type Options struct {
	// Root is the plugin data directory (typically <data-dir>/plugins).
	Root string
	// RequireSignature rejects unsigned packages when true. When false it may
	// still be enabled via LINKPILOT_PLUGIN_REQUIRE_SIGNATURE.
	RequireSignature bool
	// OfficialSigningKeyID and OfficialSigningPublicKey add a built-in trust
	// anchor for official signed packages. The key is used for verification
	// but is not persisted in trusted_keys.json, not returned by
	// ListTrustedKeys, and cannot be replaced or removed through the user trust
	// store. Both fields must be set together.
	OfficialSigningKeyID     string
	OfficialSigningPublicKey ed25519.PublicKey
	// IdleTimeout stops an idle enabled plugin process after this duration and
	// restarts it lazily on the next hook call. nil uses the environment or
	// DefaultIdleTimeout; zero disables idle auto-stop.
	IdleTimeout *time.Duration
	// MemoryLimitMB overrides the per-plugin process tree committed-memory
	// limit (16-4096 MiB, Windows only). Zero uses the environment or
	// DefaultMemoryLimitMB.
	MemoryLimitMB int
	// MaxRestartsPerWindow overrides the crash-restart budget within
	// RestartWindow (1-100). Zero uses the environment or
	// DefaultMaxRestartsPerWindow.
	MaxRestartsPerWindow int
	// RestartWindow overrides the rolling crash-restart window. Zero uses the
	// environment or DefaultRestartWindow.
	RestartWindow time.Duration
}

// Manager owns plugin packages, state, trust keys and running processes.
type Manager struct {
	mu               sync.Mutex
	root             string
	requireSignature bool
	policy           runtimePolicy
	state            stateFile
	trusted          map[string]trustedKeyEntry
	officialKeyID    string
	officialKey      ed25519.PublicKey
	runtimes         map[string]*pluginRuntime
}

// NewManager initializes the plugin root directory and reconciles on-disk
// packages with state.json.
func NewManager(options Options) (*Manager, error) {
	root := strings.TrimSpace(options.Root)
	if root == "" {
		return nil, errors.New("插件目录不能为空")
	}
	absolute, err := filepath.Abs(root)
	if err != nil {
		return nil, fmt.Errorf("插件目录无效：%w", err)
	}
	policy, err := resolveRuntimePolicy(options)
	if err != nil {
		return nil, err
	}
	if err := os.MkdirAll(absolute, 0o755); err != nil {
		return nil, fmt.Errorf("创建插件目录失败：%w", err)
	}
	requireSignature := options.RequireSignature
	if !requireSignature {
		requireSignature = envFlag("PLUGIN_REQUIRE_SIGNATURE")
	}
	officialKeyID := strings.TrimSpace(options.OfficialSigningKeyID)
	if officialKeyID != "" || len(options.OfficialSigningPublicKey) > 0 {
		if !keyIDPattern.MatchString(officialKeyID) {
			return nil, fmt.Errorf("内置官方签名密钥 key_id 无效：%q", officialKeyID)
		}
		if len(options.OfficialSigningPublicKey) != ed25519.PublicKeySize {
			return nil, fmt.Errorf("内置官方签名公钥必须为 %d 字节", ed25519.PublicKeySize)
		}
	}
	var officialKey ed25519.PublicKey
	if officialKeyID != "" {
		officialKey = append(ed25519.PublicKey(nil), options.OfficialSigningPublicKey...)
	}
	manager := &Manager{
		root:             absolute,
		requireSignature: requireSignature,
		policy:           policy,
		state:            stateFile{Version: stateVersion, Plugins: map[string]*stateEntry{}},
		trusted:          map[string]trustedKeyEntry{},
		officialKeyID:    officialKeyID,
		officialKey:      officialKey,
		runtimes:         map[string]*pluginRuntime{},
	}
	if err := manager.loadTrustedKeysLocked(); err != nil {
		return nil, err
	}
	if err := manager.loadStateLocked(); err != nil {
		return nil, err
	}
	if err := manager.reconcileLocked(); err != nil {
		return nil, err
	}
	return manager, nil
}

func envFlag(suffix string) bool {
	switch strings.ToLower(strings.TrimSpace(envcompat.Getenv(suffix))) {
	case "1", "true", "yes", "on":
		return true
	default:
		return false
	}
}

// Root returns the plugin data directory.
func (m *Manager) Root() string {
	return m.root
}

// RequireSignature reports whether unsigned packages are currently rejected.
func (m *Manager) RequireSignature() bool {
	return m.requireSignature
}

// Close stops every running plugin process. It is safe to call more than once.
func (m *Manager) Close() {
	if m == nil {
		return
	}
	m.mu.Lock()
	runtimes := make([]*pluginRuntime, 0, len(m.runtimes))
	for _, runtime := range m.runtimes {
		runtimes = append(runtimes, runtime)
	}
	m.runtimes = map[string]*pluginRuntime{}
	m.mu.Unlock()
	for _, runtime := range runtimes {
		runtime.retire()
		runtime.shutdown()
	}
}

func (m *Manager) installedManifestLocked(id string, entry *stateEntry) (Manifest, string, error) {
	if entry == nil || entry.InstalledVersion == "" {
		return Manifest{}, "", fmt.Errorf("插件未安装：%s", id)
	}
	directory := m.installedPath(id, entry.InstalledVersion)
	manifest, ok := readInstalledManifest(directory, id, entry.InstalledVersion)
	if !ok {
		return Manifest{}, "", fmt.Errorf("插件安装文件缺失或已损坏：%s", id)
	}
	return manifest, directory, nil
}

func (m *Manager) infoLocked(id string) (PluginInfo, error) {
	entry := m.state.Plugins[id]
	if entry == nil {
		return PluginInfo{}, fmt.Errorf("插件未安装：%s", id)
	}
	manifest, _, err := m.installedManifestLocked(id, entry)
	if err != nil {
		return PluginInfo{}, err
	}
	info := PluginInfo{
		Manifest:    manifest.Clone(),
		Enabled:     entry.Enabled,
		Config:      copyConfig(entry.Config),
		Digest:      entry.Digest,
		InstalledAt: entry.InstalledAt,
		KeyID:       entry.KeyID,
		Signed:      entry.KeyID != "",
		Status:      "disabled",
	}
	if entry.Enabled {
		info.Status = "enabled"
		if runtime := m.runtimes[id]; runtime != nil {
			snapshot := runtime.snapshot()
			info.LastError = snapshot.lastError
			info.Restarts = snapshot.restarts
			if snapshot.running {
				info.Status = "running"
				info.PID = snapshot.pid
			} else if snapshot.lastError != "" {
				info.Status = "crashed"
			} else if snapshot.idleSince != "" {
				info.Status = "idle"
				info.IdleSince = snapshot.idleSince
			} else {
				info.Status = "stopped"
			}
		}
	}
	return info, nil
}

// List returns all installed plugins sorted by ID.
func (m *Manager) List() ([]PluginInfo, error) {
	m.mu.Lock()
	defer m.mu.Unlock()
	ids := make([]string, 0, len(m.state.Plugins))
	for id := range m.state.Plugins {
		ids = append(ids, id)
	}
	sort.Strings(ids)
	result := make([]PluginInfo, 0, len(ids))
	for _, id := range ids {
		info, err := m.infoLocked(id)
		if err != nil {
			continue
		}
		result = append(result, info)
	}
	return result, nil
}

// Get returns one installed plugin.
func (m *Manager) Get(id string) (PluginInfo, error) {
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.infoLocked(id)
}

// InstallOptions carries repository-install expectations. Zero values keep
// plain local package install behavior.
type InstallOptions struct {
	// ExpectedID and ExpectedVersion must match the unpacked manifest exactly.
	ExpectedID      string
	ExpectedVersion string
	// ExpectedHostAPI is the catalog host_api constraint. It must be
	// equivalent to the manifest constraint and allow the current host.
	ExpectedHostAPI string
	// PackageSHA256 and DetachedSignature verify the downloaded zip against
	// the catalog's optional detached Ed25519 signature over the zip digest.
	PackageSHA256     string
	DetachedSignature *RepositoryPackageSignature
}

// Install installs a plugin package from a zip file or unpacked directory.
// Reinstalling the same version and digest is an idempotent no-op; installing
// a different digest for the same version or a downgrade is rejected.
func (m *Manager) Install(source string) (PluginInfo, error) {
	return m.InstallWithOptions(source, InstallOptions{})
}

// InstallWithOptions installs a plugin package and optionally enforces
// repository catalog expectations and a detached package signature. Upgrading
// an enabled plugin restarts the new version and rolls back to the previous
// version and running state if startup or state persistence fails.
func (m *Manager) InstallWithOptions(source string, options InstallOptions) (PluginInfo, error) {
	pkg, err := loadPackage(source)
	if err != nil {
		return PluginInfo{}, err
	}
	if !pkg.manifest.Compatible() {
		return PluginInfo{}, fmt.Errorf("插件需要宿主 API %s，当前宿主版本为 %s", pkg.manifest.HostAPI, HostAPIVersion)
	}
	if options.ExpectedID != "" && pkg.manifest.ID != options.ExpectedID {
		return PluginInfo{}, fmt.Errorf("插件包 ID %q 与仓库条目 %q 不一致", pkg.manifest.ID, options.ExpectedID)
	}
	if options.ExpectedVersion != "" && pkg.manifest.Version != options.ExpectedVersion {
		return PluginInfo{}, fmt.Errorf("插件包版本 %q 与仓库条目 %q 不一致", pkg.manifest.Version, options.ExpectedVersion)
	}
	if options.ExpectedHostAPI != "" {
		expected, parseErr := ParseConstraint(options.ExpectedHostAPI)
		if parseErr != nil {
			return PluginInfo{}, fmt.Errorf("仓库条目的 host_api 无效：%w", parseErr)
		}
		hostVersion, hostErr := ParseVersion(HostAPIVersion)
		if hostErr != nil || !expected.Allows(hostVersion) {
			return PluginInfo{}, fmt.Errorf("仓库条目要求宿主 API %s，当前宿主版本为 %s", options.ExpectedHostAPI, HostAPIVersion)
		}
		manifestConstraint, constraintErr := ParseConstraint(pkg.manifest.HostAPI)
		if constraintErr != nil || !constraintsEquivalent(expected, manifestConstraint) {
			return PluginInfo{}, fmt.Errorf("插件包 host_api %q 与仓库条目 %q 不一致", pkg.manifest.HostAPI, options.ExpectedHostAPI)
		}
	}
	if options.DetachedSignature != nil && options.PackageSHA256 == "" {
		return PluginInfo{}, errors.New("缺少用于校验仓库签名的插件包摘要")
	}

	m.mu.Lock()
	defer m.mu.Unlock()
	trustedKeys := m.trustedPublicKeysLocked()
	keyID, signed, err := VerifyPackageSignature(pkg.files, pkg.digest, trustedKeys)
	if err != nil {
		return PluginInfo{}, err
	}
	if options.DetachedSignature != nil {
		if err := VerifyRepositoryPackageSignature(options.DetachedSignature, options.PackageSHA256, trustedKeys); err != nil {
			return PluginInfo{}, err
		}
		if !signed {
			keyID = options.DetachedSignature.KeyID
			signed = true
		}
	}
	if !signed && m.requireSignature {
		return PluginInfo{}, errors.New("当前要求插件包必须携带受信任的 Ed25519 签名")
	}

	id := pkg.manifest.ID
	version := pkg.manifest.ParsedVersion()
	existing := m.state.Plugins[id]
	if existing != nil {
		current, parseErr := ParseVersion(existing.InstalledVersion)
		if parseErr != nil {
			return PluginInfo{}, fmt.Errorf("已安装版本记录无效：%w", parseErr)
		}
		switch compare := version.Compare(current); {
		case compare == 0:
			if existing.Digest == pkg.digest {
				return m.infoLocked(id)
			}
			return PluginInfo{}, fmt.Errorf("版本 %s 已安装且内容不同；请提升版本号后再安装", version.String())
		case compare < 0:
			return PluginInfo{}, fmt.Errorf("不支持降级：已安装 %s，无法安装 %s", current.String(), version.String())
		}
	}

	var config map[string]any
	if existing != nil {
		config = copyConfig(existing.Config)
	}
	config, err = ApplyConfigDefaults(pkg.manifest.EffectiveConfigSchema(), config)
	if err != nil {
		if existing != nil {
			return PluginInfo{}, fmt.Errorf("现有配置与新版本不兼容：%w", err)
		}
		return PluginInfo{}, fmt.Errorf("默认配置无效：%w", err)
	}

	var oldManifest Manifest
	var oldDirectory string
	if existing != nil {
		oldManifest, oldDirectory, err = m.installedManifestLocked(id, existing)
		if err != nil {
			return PluginInfo{}, err
		}
	}

	if err := ensureDir(m.stagingPath()); err != nil {
		return PluginInfo{}, err
	}
	stagingDirectory := filepath.Join(m.stagingPath(), fmt.Sprintf("%s-%s-%s", id, version.String(), randomSuffix()))
	if err := writePackageTree(stagingDirectory, pkg.files); err != nil {
		removeAllQuiet(stagingDirectory)
		return PluginInfo{}, err
	}
	committed := false
	defer func() {
		if !committed {
			removeAllQuiet(stagingDirectory)
		}
	}()

	pluginDirectory := filepath.Join(m.root, installedDir, id)
	finalDirectory := m.installedPath(id, version.String())
	if directoryExists(finalDirectory) {
		removeAllQuiet(finalDirectory)
	}
	if err := ensureDir(pluginDirectory); err != nil {
		return PluginInfo{}, err
	}
	if err := os.Rename(stagingDirectory, finalDirectory); err != nil {
		return PluginInfo{}, fmt.Errorf("安装插件文件失败：%w", err)
	}
	committed = true

	oldRuntime := m.runtimes[id]
	if oldRuntime != nil {
		// The old process keeps the old package mapped in memory; stop it
		// before starting the replacement so its package directory can be
		// removed cleanly after a successful commit.
		oldRuntime.retire()
		oldRuntime.shutdown()
		delete(m.runtimes, id)
	}
	upgradeEnabled := existing != nil && existing.Enabled
	next := &stateEntry{
		Enabled:          upgradeEnabled,
		InstalledVersion: version.String(),
		Digest:           pkg.digest,
		InstalledAt:      time.Now().UTC().Format(time.RFC3339),
		KeyID:            keyID,
		Config:           config,
	}
	rollback := func(candidate *pluginRuntime) {
		if candidate != nil {
			candidate.retire()
			candidate.shutdown()
			delete(m.runtimes, id)
		}
		removeAllQuiet(finalDirectory)
		if existing != nil && existing.Enabled {
			m.restoreRuntimeAfterFailedUpgradeLocked(id, oldManifest, existing, oldDirectory)
		}
	}
	var candidate *pluginRuntime
	if upgradeEnabled {
		candidateEntry := *next
		candidate, err = m.startEntryRuntimeLocked(id, pkg.manifest, candidateEntry, finalDirectory)
		if err != nil {
			rollback(nil)
			return PluginInfo{}, fmt.Errorf("新版本启动失败，已回滚到 %s：%w", existing.InstalledVersion, err)
		}
	}
	if err := m.commitEntryLocked(id, next); err != nil {
		rollback(candidate)
		return PluginInfo{}, err
	}
	if candidate != nil {
		m.runtimes[id] = candidate
	}
	cleanupOldVersions(pluginDirectory, version.String())
	m.appendLog(id, fmt.Sprintf("installed version=%s digest=%s signed=%t", version.String(), pkg.digest, signed))
	return m.infoLocked(id)
}

func (m *Manager) startEntryRuntimeLocked(id string, manifest Manifest, entry stateEntry, directory string) (*pluginRuntime, error) {
	runtime := newPluginRuntime(m, manifest, entry, directory)
	runtime.mu.Lock()
	_, err := runtime.startLocked()
	runtime.mu.Unlock()
	if err != nil {
		runtime.retire()
		runtime.shutdown()
		return nil, err
	}
	return runtime, nil
}

func (m *Manager) restoreRuntimeAfterFailedUpgradeLocked(id string, manifest Manifest, entry *stateEntry, directory string) {
	if entry == nil || !entry.Enabled {
		delete(m.runtimes, id)
		return
	}
	runtime, err := m.startEntryRuntimeLocked(id, manifest, *entry, directory)
	if err != nil {
		delete(m.runtimes, id)
		m.appendLog(id, "rollback runtime restart failed: "+err.Error())
		return
	}
	m.runtimes[id] = runtime
}

func constraintsEquivalent(left, right Constraint) bool {
	if len(left.clauses) != len(right.clauses) {
		return false
	}
	used := make([]bool, len(right.clauses))
	for _, leftClause := range left.clauses {
		matched := false
		for index, rightClause := range right.clauses {
			if used[index] {
				continue
			}
			if leftClause.op == rightClause.op && leftClause.version.Compare(rightClause.version) == 0 {
				used[index] = true
				matched = true
				break
			}
		}
		if !matched {
			return false
		}
	}
	return true
}

// VerifyDetachedSignature verifies a catalog detached package signature
// against the manager's trusted keys before any package archive is opened.
func (m *Manager) VerifyDetachedSignature(signature *RepositoryPackageSignature, packageSHA256 string) error {
	if signature == nil {
		return nil
	}
	if strings.TrimSpace(packageSHA256) == "" {
		return errors.New("缺少用于校验仓库签名的插件包摘要")
	}
	m.mu.Lock()
	defer m.mu.Unlock()
	return VerifyRepositoryPackageSignature(signature, packageSHA256, m.trustedPublicKeysLocked())
}

func (m *Manager) commitEntryLocked(id string, next *stateEntry) error {
	previous := m.state.Plugins[id]
	m.state.Plugins[id] = next
	if err := m.saveStateLocked(); err != nil {
		if previous != nil {
			m.state.Plugins[id] = previous
		} else {
			delete(m.state.Plugins, id)
		}
		return err
	}
	return nil
}

// Enable validates the stored config, starts and initializes the plugin, then
// persists enabled=true. Calling Enable on an enabled plugin is a no-op.
func (m *Manager) Enable(id string) (PluginInfo, error) {
	m.mu.Lock()
	defer m.mu.Unlock()
	entry := m.state.Plugins[id]
	if entry == nil {
		return PluginInfo{}, fmt.Errorf("插件未安装：%s", id)
	}
	if entry.Enabled {
		return m.infoLocked(id)
	}
	manifest, directory, err := m.installedManifestLocked(id, entry)
	if err != nil {
		return PluginInfo{}, err
	}
	if !manifest.Compatible() {
		return PluginInfo{}, fmt.Errorf("插件需要宿主 API %s，当前宿主版本为 %s", manifest.HostAPI, HostAPIVersion)
	}
	config, err := ApplyConfigDefaults(manifest.EffectiveConfigSchema(), entry.Config)
	if err != nil {
		return PluginInfo{}, fmt.Errorf("插件配置无效：%w", err)
	}
	candidateEntry := *entry
	candidateEntry.Config = config
	runtime := newPluginRuntime(m, manifest, candidateEntry, directory)
	runtime.mu.Lock()
	_, startErr := runtime.startLocked()
	runtime.mu.Unlock()
	if startErr != nil {
		return PluginInfo{}, startErr
	}
	entry.Enabled = true
	entry.Config = config
	if err := m.saveStateLocked(); err != nil {
		entry.Enabled = false
		runtime.shutdown()
		return PluginInfo{}, err
	}
	m.runtimes[id] = runtime
	return m.infoLocked(id)
}

// Disable gracefully stops a plugin and persists enabled=false. It is
// idempotent for missing or already disabled runtimes.
func (m *Manager) Disable(id string) (PluginInfo, error) {
	m.mu.Lock()
	defer m.mu.Unlock()
	entry := m.state.Plugins[id]
	if entry == nil {
		return PluginInfo{}, fmt.Errorf("插件未安装：%s", id)
	}
	if runtime := m.runtimes[id]; runtime != nil {
		runtime.retire()
		runtime.shutdown()
		delete(m.runtimes, id)
	}
	if !entry.Enabled {
		return m.infoLocked(id)
	}
	entry.Enabled = false
	if err := m.saveStateLocked(); err != nil {
		entry.Enabled = true
		return PluginInfo{}, err
	}
	return m.infoLocked(id)
}

// Configure validates and stores plugin configuration. When the plugin is
// enabled, the process is restarted with the new config; if initialization
// fails the previous configuration and runtime state are restored.
func (m *Manager) Configure(id string, config map[string]any) (PluginInfo, error) {
	m.mu.Lock()
	defer m.mu.Unlock()
	entry := m.state.Plugins[id]
	if entry == nil {
		return PluginInfo{}, fmt.Errorf("插件未安装：%s", id)
	}
	manifest, directory, err := m.installedManifestLocked(id, entry)
	if err != nil {
		return PluginInfo{}, err
	}
	normalized, err := ApplyConfigDefaults(manifest.EffectiveConfigSchema(), config)
	if err != nil {
		return PluginInfo{}, fmt.Errorf("插件配置无效：%w", err)
	}
	if reflect.DeepEqual(normalized, copyConfig(entry.Config)) {
		return m.infoLocked(id)
	}
	oldRuntime := m.runtimes[id]
	// Stop and retire the old process before switching so the replacement
	// starts cleanly and an in-flight hook cannot restart the old config.
	if oldRuntime != nil {
		oldRuntime.retire()
		oldRuntime.shutdown()
		delete(m.runtimes, id)
	}
	var candidate *pluginRuntime
	if entry.Enabled {
		candidateEntry := *entry
		candidateEntry.Config = normalized
		candidate = newPluginRuntime(m, manifest, candidateEntry, directory)
		candidate.mu.Lock()
		_, startErr := candidate.startLocked()
		candidate.mu.Unlock()
		if startErr != nil {
			return PluginInfo{}, fmt.Errorf("新配置启动插件失败：%w", startErr)
		}
	}
	previousConfig := entry.Config
	entry.Config = normalized
	if err := m.saveStateLocked(); err != nil {
		entry.Config = previousConfig
		if candidate != nil {
			candidate.retire()
			candidate.shutdown()
			delete(m.runtimes, id)
		}
		return PluginInfo{}, err
	}
	if candidate != nil {
		m.runtimes[id] = candidate
	}
	m.appendLog(id, "configuration updated")
	return m.infoLocked(id)
}

// Uninstall stops the plugin and removes its package, storage and logs. It is
// idempotent for plugins that are not installed.
func (m *Manager) Uninstall(id string) error {
	m.mu.Lock()
	defer m.mu.Unlock()
	entry := m.state.Plugins[id]
	if entry == nil {
		return nil
	}
	if runtime := m.runtimes[id]; runtime != nil {
		runtime.retire()
		runtime.shutdown()
		delete(m.runtimes, id)
	}
	delete(m.state.Plugins, id)
	if err := m.saveStateLocked(); err != nil {
		m.state.Plugins[id] = entry
		return err
	}
	removeAllQuiet(filepath.Join(m.root, installedDir, id))
	removeAllQuiet(m.storagePath(id))
	removeAllQuiet(m.logPath(id))
	removeAllQuiet(m.logPath(id) + ".1")
	return nil
}

// InvokeHook calls a declared hook on an enabled plugin. The hook timeout and
// message size limits come from the manifest and protocol constants.
func (m *Manager) InvokeHook(ctx context.Context, id, hook string, params any) (json.RawMessage, error) {
	m.mu.Lock()
	entry := m.state.Plugins[id]
	if entry == nil {
		m.mu.Unlock()
		return nil, fmt.Errorf("插件未安装：%s", id)
	}
	if !entry.Enabled {
		m.mu.Unlock()
		return nil, fmt.Errorf("插件未启用：%s", id)
	}
	manifest, directory, err := m.installedManifestLocked(id, entry)
	if err != nil {
		m.mu.Unlock()
		return nil, err
	}
	capability, supported := manifest.HookCapability(hook)
	if !supported {
		m.mu.Unlock()
		return nil, fmt.Errorf("插件 %s 未声明钩子 %s", id, hook)
	}
	runtime := m.runtimes[id]
	if runtime == nil {
		entryCopy := *entry
		entryCopy.Config = copyConfig(entry.Config)
		runtime = newPluginRuntime(m, manifest.Clone(), entryCopy, directory)
		m.runtimes[id] = runtime
	}
	m.mu.Unlock()
	timeout := time.Duration(capability.TimeoutMS) * time.Millisecond
	return runtime.invoke(ctx, capability.Method, params, timeout)
}

// TrustKey adds or replaces a trusted Ed25519 public key for package signature
// verification.
func (m *Manager) TrustKey(keyID string, publicKey ed25519.PublicKey, comment string) error {
	if !keyIDPattern.MatchString(keyID) {
		return errors.New("key_id 只能包含字母、数字、点、短横线和下划线，长度 1-64")
	}
	if len(publicKey) != ed25519.PublicKeySize {
		return fmt.Errorf("Ed25519 公钥必须是 %d 字节", ed25519.PublicKeySize)
	}
	if keyID == m.officialKeyID {
		return fmt.Errorf("签名密钥 %q 由应用内置，不能手动覆盖", keyID)
	}
	if err := validateText("密钥备注", comment, false, 200); err != nil {
		return err
	}
	m.mu.Lock()
	defer m.mu.Unlock()
	previous, existed := m.trusted[keyID]
	m.trusted[keyID] = trustedKeyEntry{
		PublicKey: encodePublicKey(publicKey),
		Comment:   strings.TrimSpace(comment),
		AddedAt:   time.Now().UTC(),
	}
	if err := m.saveTrustedKeysLocked(); err != nil {
		if existed {
			m.trusted[keyID] = previous
		} else {
			delete(m.trusted, keyID)
		}
		return err
	}
	return nil
}

// UntrustKey removes a trusted key. Removing an unknown key is a no-op.
func (m *Manager) UntrustKey(keyID string) error {
	if keyID == m.officialKeyID {
		return fmt.Errorf("内置官方签名密钥 %q 不能移除", keyID)
	}
	m.mu.Lock()
	defer m.mu.Unlock()
	previous, exists := m.trusted[keyID]
	if !exists {
		return nil
	}
	delete(m.trusted, keyID)
	if err := m.saveTrustedKeysLocked(); err != nil {
		m.trusted[keyID] = previous
		return err
	}
	return nil
}

// ListTrustedKeys returns the configured trust anchors sorted by key_id.
func (m *Manager) ListTrustedKeys() []TrustedKeyInfo {
	m.mu.Lock()
	defer m.mu.Unlock()
	ids := make([]string, 0, len(m.trusted))
	for keyID := range m.trusted {
		ids = append(ids, keyID)
	}
	sort.Strings(ids)
	result := make([]TrustedKeyInfo, 0, len(ids))
	for _, keyID := range ids {
		entry := m.trusted[keyID]
		result = append(result, TrustedKeyInfo{
			KeyID:     keyID,
			PublicKey: entry.PublicKey,
			Comment:   entry.Comment,
			AddedAt:   entry.AddedAt,
		})
	}
	return result
}

func encodePublicKey(key ed25519.PublicKey) string {
	return base64.StdEncoding.EncodeToString(key)
}
