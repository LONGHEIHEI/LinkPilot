package plugins

import (
	"crypto/ed25519"
	"crypto/rand"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io/fs"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"time"
)

const (
	stateFileName   = "state.json"
	stateVersion    = 1
	installedDir    = "installed"
	logsDirName     = "logs"
	storageDirName  = "storage"
	stagingDirName  = ".staging"
	maxLogBytes     = 512 << 10
	maxStorageBytes = 256 << 10
	maxStorageValue = 64 << 10
)

type stateEntry struct {
	Enabled          bool           `json:"enabled"`
	InstalledVersion string         `json:"installed_version,omitempty"`
	Digest           string         `json:"digest,omitempty"`
	InstalledAt      string         `json:"installed_at,omitempty"`
	KeyID            string         `json:"key_id,omitempty"`
	Config           map[string]any `json:"config,omitempty"`
}

type stateFile struct {
	Version int                    `json:"version"`
	Plugins map[string]*stateEntry `json:"plugins"`
}

// PluginInfo is the manager's read-only view of one installed plugin.
type PluginInfo struct {
	Manifest    Manifest       `json:"manifest"`
	Enabled     bool           `json:"enabled"`
	Config      map[string]any `json:"config,omitempty"`
	Digest      string         `json:"digest,omitempty"`
	InstalledAt string         `json:"installed_at,omitempty"`
	KeyID       string         `json:"key_id,omitempty"`
	Status      string         `json:"status"`
	LastError   string         `json:"last_error,omitempty"`
	PID         int            `json:"pid,omitempty"`
	IdleSince   string         `json:"idle_since,omitempty"`
	Restarts    int            `json:"restarts,omitempty"`
	Signed      bool           `json:"signed"`
}

func (m *Manager) statePath() string {
	return filepath.Join(m.root, stateFileName)
}

func (m *Manager) installedPath(id, version string) string {
	return filepath.Join(m.root, installedDir, id, version)
}

func (m *Manager) logPath(id string) string {
	return filepath.Join(m.root, logsDirName, id+".log")
}

func (m *Manager) storagePath(id string) string {
	return filepath.Join(m.root, storageDirName, id+".json")
}

func (m *Manager) trustedKeysPath() string {
	return filepath.Join(m.root, trustedKeysName)
}

func (m *Manager) stagingPath() string {
	return filepath.Join(m.root, stagingDirName)
}

func (m *Manager) loadStateLocked() error {
	state := stateFile{Version: stateVersion, Plugins: map[string]*stateEntry{}}
	data, err := os.ReadFile(m.statePath())
	if errors.Is(err, os.ErrNotExist) {
		m.state = state
		return nil
	}
	if err != nil {
		return fmt.Errorf("读取插件状态失败：%w", err)
	}
	decoder := json.NewDecoder(strings.NewReader(string(data)))
	decoder.DisallowUnknownFields()
	if err := decoder.Decode(&state); err != nil {
		return fmt.Errorf("解析插件状态失败：%w", err)
	}
	if state.Version != stateVersion {
		return fmt.Errorf("不支持的插件状态版本：%d", state.Version)
	}
	if state.Plugins == nil {
		state.Plugins = map[string]*stateEntry{}
	}
	for id, entry := range state.Plugins {
		if !pluginIDPattern.MatchString(id) || entry == nil {
			delete(state.Plugins, id)
			continue
		}
		if entry.Config == nil {
			entry.Config = map[string]any{}
		}
	}
	m.state = state
	return nil
}

func (m *Manager) saveStateLocked() error {
	m.state.Version = stateVersion
	if m.state.Plugins == nil {
		m.state.Plugins = map[string]*stateEntry{}
	}
	data, err := json.MarshalIndent(m.state, "", "  ")
	if err != nil {
		return fmt.Errorf("序列化插件状态失败：%w", err)
	}
	if err := writeFileAtomic(m.statePath(), append(data, '\n')); err != nil {
		return fmt.Errorf("保存插件状态失败：%w", err)
	}
	return nil
}

func (m *Manager) loadTrustedKeysLocked() error {
	m.trusted = map[string]trustedKeyEntry{}
	data, err := os.ReadFile(m.trustedKeysPath())
	if errors.Is(err, os.ErrNotExist) {
		return nil
	}
	if err != nil {
		return fmt.Errorf("读取插件信任密钥失败：%w", err)
	}
	var file trustedKeysFile
	decoder := json.NewDecoder(strings.NewReader(string(data)))
	decoder.DisallowUnknownFields()
	if err := decoder.Decode(&file); err != nil {
		return fmt.Errorf("解析插件信任密钥失败：%w", err)
	}
	if file.Version != 1 {
		return fmt.Errorf("不支持的信任密钥文件版本：%d", file.Version)
	}
	for keyID, entry := range file.Keys {
		if !keyIDPattern.MatchString(keyID) {
			return fmt.Errorf("信任密钥文件包含无效 key_id：%q", keyID)
		}
		if _, err := ParsePublicKey(entry.PublicKey); err != nil {
			return fmt.Errorf("信任密钥 %s 无效：%w", keyID, err)
		}
		if keyID == m.officialKeyID {
			// Built-in official keys are authoritative; ignore any stale
			// user-stored entry with the same id.
			continue
		}
		m.trusted[keyID] = entry
	}
	return nil
}

func (m *Manager) saveTrustedKeysLocked() error {
	file := trustedKeysFile{Version: 1, Keys: m.trusted}
	data, err := json.MarshalIndent(file, "", "  ")
	if err != nil {
		return fmt.Errorf("序列化信任密钥失败：%w", err)
	}
	if err := writeFileAtomic(m.trustedKeysPath(), append(data, '\n')); err != nil {
		return fmt.Errorf("保存信任密钥失败：%w", err)
	}
	return nil
}

func (m *Manager) trustedPublicKeysLocked() map[string]ed25519.PublicKey {
	result := make(map[string]ed25519.PublicKey, len(m.trusted)+1)
	for keyID, entry := range m.trusted {
		if keyID == m.officialKeyID {
			continue
		}
		key, err := ParsePublicKey(entry.PublicKey)
		if err == nil {
			result[keyID] = key
		}
	}
	if m.officialKeyID != "" && len(m.officialKey) == ed25519.PublicKeySize {
		result[m.officialKeyID] = m.officialKey
	}
	return result
}

// reconcileLocked scans installed/<id>/<version> directories so packages copied
// in manually are discovered, and drops state entries whose files disappeared.
func (m *Manager) reconcileLocked() error {
	changed := false
	installedRoot := filepath.Join(m.root, installedDir)
	entries, err := os.ReadDir(installedRoot)
	if err != nil && !errors.Is(err, os.ErrNotExist) {
		return fmt.Errorf("扫描插件目录失败：%w", err)
	}
	type foundPackage struct {
		version string
		dir     string
	}
	found := map[string][]foundPackage{}
	for _, idEntry := range entries {
		if !idEntry.IsDir() || !pluginIDPattern.MatchString(idEntry.Name()) {
			continue
		}
		versionEntries, err := os.ReadDir(filepath.Join(installedRoot, idEntry.Name()))
		if err != nil {
			continue
		}
		for _, versionEntry := range versionEntries {
			if !versionEntry.IsDir() {
				continue
			}
			version, err := ParseVersion(versionEntry.Name())
			if err != nil {
				continue
			}
			directory := filepath.Join(installedRoot, idEntry.Name(), versionEntry.Name())
			found[idEntry.Name()] = append(found[idEntry.Name()], foundPackage{version: versionEntry.Name(), dir: directory})
			_ = version
		}
	}
	// Remove state entries whose package files are missing or corrupted.
	for id, entry := range m.state.Plugins {
		if entry.InstalledVersion == "" {
			delete(m.state.Plugins, id)
			changed = true
			continue
		}
		directory := m.installedPath(id, entry.InstalledVersion)
		if _, ok := readInstalledManifest(directory, id, entry.InstalledVersion); !ok {
			delete(m.state.Plugins, id)
			changed = true
		}
	}
	// Discover packages not represented in state, choosing the newest version.
	for id, packages := range found {
		if _, exists := m.state.Plugins[id]; exists {
			continue
		}
		sort.Slice(packages, func(i, j int) bool {
			left, _ := ParseVersion(packages[i].version)
			right, _ := ParseVersion(packages[j].version)
			return left.Compare(right) > 0
		})
		for _, candidate := range packages {
			manifest, ok := readInstalledManifest(candidate.dir, id, candidate.version)
			if !ok {
				continue
			}
			digest, err := DigestDirectory(candidate.dir)
			if err != nil {
				continue
			}
			config, err := ApplyConfigDefaults(manifest.EffectiveConfigSchema(), nil)
			if err != nil {
				continue
			}
			installedAt := time.Now().UTC().Format(time.RFC3339)
			if info, statErr := os.Stat(candidate.dir); statErr == nil {
				installedAt = info.ModTime().UTC().Format(time.RFC3339)
			}
			m.state.Plugins[id] = &stateEntry{
				Enabled:          false,
				InstalledVersion: candidate.version,
				Digest:           digest,
				InstalledAt:      installedAt,
				Config:           config,
			}
			changed = true
			break
		}
	}
	if changed {
		return m.saveStateLocked()
	}
	return nil
}

func readInstalledManifest(directory, id, version string) (Manifest, bool) {
	data, err := os.ReadFile(filepath.Join(directory, ManifestName))
	if err != nil {
		return Manifest{}, false
	}
	manifest, err := ParseManifest(data)
	if err != nil || manifest.ID != id || manifest.Version != version {
		return Manifest{}, false
	}
	return manifest, true
}

func writeFileAtomic(path string, data []byte) error {
	directory := filepath.Dir(path)
	if err := os.MkdirAll(directory, 0o755); err != nil {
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

func randomSuffix() string {
	var buffer [8]byte
	if _, err := rand.Read(buffer[:]); err != nil {
		return fmt.Sprintf("%d", time.Now().UnixNano())
	}
	return hex.EncodeToString(buffer[:])
}

func copyConfig(config map[string]any) map[string]any {
	if config == nil {
		return map[string]any{}
	}
	return cloneValue(config)
}

func (m *Manager) appendLog(id, line string) {
	line = strings.TrimRight(strings.ReplaceAll(strings.ReplaceAll(line, "\r", " "), "\n", " "), " ")
	if len(line) > 8192 {
		line = line[:8192]
	}
	directory := filepath.Join(m.root, logsDirName)
	if err := os.MkdirAll(directory, 0o755); err != nil {
		return
	}
	path := m.logPath(id)
	if info, err := os.Stat(path); err == nil && info.Size() > maxLogBytes {
		rotated := path + ".1"
		_ = os.Remove(rotated)
		_ = os.Rename(path, rotated)
	}
	file, err := os.OpenFile(path, os.O_CREATE|os.O_APPEND|os.O_WRONLY, 0o644)
	if err != nil {
		return
	}
	defer file.Close()
	_, _ = fmt.Fprintf(file, "%s %s\n", time.Now().UTC().Format(time.RFC3339Nano), line)
}

// LogPath returns the plugin-specific log file path.
func (m *Manager) LogPath(id string) string {
	return m.logPath(id)
}

// ReadLogs returns at most maxBytes from the end of the plugin log.
func (m *Manager) ReadLogs(id string, maxBytes int) ([]byte, error) {
	m.mu.Lock()
	_, exists := m.state.Plugins[id]
	m.mu.Unlock()
	if !exists {
		return nil, fmt.Errorf("插件未安装：%s", id)
	}
	data, err := os.ReadFile(m.logPath(id))
	if errors.Is(err, os.ErrNotExist) {
		return []byte{}, nil
	}
	if err != nil {
		return nil, fmt.Errorf("读取插件日志失败：%w", err)
	}
	if maxBytes > 0 && len(data) > maxBytes {
		data = data[len(data)-maxBytes:]
	}
	return data, nil
}

func removeAllQuiet(path string) {
	_ = os.RemoveAll(path)
}

func ensureDir(path string) error {
	if err := os.MkdirAll(path, 0o755); err != nil {
		return fmt.Errorf("创建插件目录失败：%w", err)
	}
	return nil
}

func writePackageTree(directory string, files map[string][]byte) error {
	if err := ensureDir(directory); err != nil {
		return err
	}
	paths := make([]string, 0, len(files))
	for path := range files {
		paths = append(paths, path)
	}
	sort.Strings(paths)
	for _, relative := range paths {
		target := filepath.Join(directory, filepath.FromSlash(relative))
		if err := ensureDir(filepath.Dir(target)); err != nil {
			return err
		}
		if err := os.WriteFile(target, files[relative], 0o755); err != nil {
			return fmt.Errorf("写入插件文件 %s 失败：%w", relative, err)
		}
	}
	return nil
}

func cleanupOldVersions(pluginDir, keepVersion string) {
	entries, err := os.ReadDir(pluginDir)
	if err != nil {
		return
	}
	for _, entry := range entries {
		if !entry.IsDir() || entry.Name() == keepVersion {
			continue
		}
		if _, err := ParseVersion(entry.Name()); err == nil {
			_ = os.RemoveAll(filepath.Join(pluginDir, entry.Name()))
		}
	}
}

func directoryExists(path string) bool {
	info, err := os.Stat(path)
	return err == nil && info.IsDir()
}

func filesExist(path string) bool {
	_, err := os.Stat(path)
	return err == nil
}

func isPermissionDenied(err error) bool {
	return errors.Is(err, fs.ErrPermission)
}
