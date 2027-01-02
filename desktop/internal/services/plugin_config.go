package services

import (
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"regexp"
	"runtime"
	"sort"
	"strings"
	"time"
	"unicode/utf8"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/plugins"
)

const (
	pluginConfigTargetNpmRC       = "npmrc"
	pluginConfigTargetPipConf     = "pip_conf"
	pluginConfigTargetUVToml      = "uv_toml"
	pluginConfigTargetCargoConfig = "cargo_config"
	pluginConfigTargetGitConfig   = "git_config"

	pluginConfigOutputMaxBytes = 128 << 10
	pluginConfigFileMaxBytes   = 64 << 10
	pluginConfigFilesMax       = 16
	pluginConfigStateVersion   = 1
	pluginConfigDirName        = "config"
)

var (
	pluginConfigTargetPattern = regexp.MustCompile(`^[a-z][a-z0-9_]{1,31}$`)
	pluginConfigTargetNames   = map[string]struct{}{
		pluginConfigTargetNpmRC:       {},
		pluginConfigTargetPipConf:     {},
		pluginConfigTargetUVToml:      {},
		pluginConfigTargetCargoConfig: {},
		pluginConfigTargetGitConfig:   {},
	}
)

// PluginConfigFile is one validated config-file proposal from a plugin's
// config.files hook. The host maps Target to a fixed allowlisted user config
// path; plugins never provide paths.
type PluginConfigFile struct {
	Target  string `json:"target"`
	Content string `json:"content"`
}

// PluginConfigPreviewFile describes one proposed config file without exposing
// the current user file content (which may contain credentials).
type PluginConfigPreviewFile struct {
	Target             string   `json:"target"`
	DisplayPath        string   `json:"display_path"`
	Content            string   `json:"content"`
	Exists             bool     `json:"exists"`
	Applied            bool     `json:"applied"`
	Status             string   `json:"status"`
	DiffersFromCurrent bool     `json:"differs_from_current"`
	BackupAvailable    bool     `json:"backup_available"`
	Conflicts          []string `json:"conflicts,omitempty"`
	Warnings           []string `json:"warnings,omitempty"`
}

// PluginConfigPreview is the read-only result of previewing config.files.
type PluginConfigPreview struct {
	PluginID string                    `json:"plugin_id"`
	Files    []PluginConfigPreviewFile `json:"files"`
}

// PluginConfigApplyFile reports what happened to one target during apply.
type PluginConfigApplyFile struct {
	Target        string `json:"target"`
	DisplayPath   string `json:"display_path"`
	Changed       bool   `json:"changed"`
	BackupCreated bool   `json:"backup_created"`
}

// PluginConfigApplyResult reports an explicit config.files apply.
type PluginConfigApplyResult struct {
	PluginID string                  `json:"plugin_id"`
	Files    []PluginConfigApplyFile `json:"files"`
}

// PluginConfigRestoreFile reports what happened to one target during restore.
type PluginConfigRestoreFile struct {
	Target           string `json:"target"`
	DisplayPath      string `json:"display_path"`
	Restored         bool   `json:"restored"`
	RestoredOriginal bool   `json:"restored_original"`
	RemovedFile      bool   `json:"removed_file"`
}

// PluginConfigRestoreResult reports an explicit config.files restore.
type PluginConfigRestoreResult struct {
	PluginID string                    `json:"plugin_id"`
	Files    []PluginConfigRestoreFile `json:"files"`
}

type pluginConfigFilesOutput struct {
	Files *[]pluginConfigFileWire `json:"files"`
}

type pluginConfigFileWire struct {
	Target  string `json:"target"`
	Content string `json:"content"`
}

type pluginConfigState struct {
	Version int                            `json:"version"`
	Targets map[string]pluginConfigManaged `json:"targets"`
}

type pluginConfigManaged struct {
	AppliedDigest     string `json:"applied_digest"`
	OriginalExisted   bool   `json:"original_existed"`
	AppliedAt         string `json:"applied_at"`
	InsertedSeparator bool   `json:"inserted_separator,omitempty"`
	// ManagedBlock distinguishes records whose target is owned as a managed
	// block from legacy whole-file records written before managed blocks.
	ManagedBlock bool   `json:"managed_block,omitempty"`
	BlockDigest  string `json:"block_digest,omitempty"`
}

// ValidatePluginConfigFilesOutput strictly decodes and validates a
// config.files hook result. Target names are checked against the host
// allowlist; content must be non-empty UTF-8 text within size limits.
func ValidatePluginConfigFilesOutput(raw json.RawMessage) ([]PluginConfigFile, error) {
	if len(bytes.TrimSpace(raw)) == 0 {
		return nil, errors.New("插件返回了空结果")
	}
	if len(raw) > pluginConfigOutputMaxBytes {
		return nil, fmt.Errorf("插件配置输出超过 %d KiB 上限", pluginConfigOutputMaxBytes>>10)
	}
	decoder := json.NewDecoder(bytes.NewReader(raw))
	decoder.DisallowUnknownFields()
	var output pluginConfigFilesOutput
	if err := decoder.Decode(&output); err != nil {
		return nil, fmt.Errorf("插件返回的配置格式无效：%w", err)
	}
	var extra any
	if err := decoder.Decode(&extra); !errors.Is(err, io.EOF) {
		return nil, errors.New("插件返回的配置格式无效：包含多余内容")
	}
	if output.Files == nil {
		return nil, errors.New("插件返回的配置格式无效：缺少 files 数组")
	}
	if len(*output.Files) > pluginConfigFilesMax {
		return nil, fmt.Errorf("插件返回的配置文件数量超过 %d 个上限", pluginConfigFilesMax)
	}
	files := make([]PluginConfigFile, 0, len(*output.Files))
	seen := map[string]struct{}{}
	for index, item := range *output.Files {
		if len(item.Target) == 0 || len(item.Target) > 32 || !pluginConfigTargetPattern.MatchString(item.Target) {
			return nil, fmt.Errorf("插件返回的第 %d 个配置目标名称无效：%q", index+1, item.Target)
		}
		if _, allowed := pluginConfigTargetNames[item.Target]; !allowed {
			return nil, fmt.Errorf("插件返回的第 %d 个配置目标不受支持：%q", index+1, item.Target)
		}
		if _, duplicate := seen[item.Target]; duplicate {
			return nil, fmt.Errorf("插件返回了重复的配置目标：%s", item.Target)
		}
		seen[item.Target] = struct{}{}
		if len(item.Content) == 0 {
			return nil, fmt.Errorf("配置目标 %s 的内容不能为空", item.Target)
		}
		if len(item.Content) > pluginConfigFileMaxBytes {
			return nil, fmt.Errorf("配置目标 %s 的内容超过 %d KiB 上限", item.Target, pluginConfigFileMaxBytes>>10)
		}
		if !utf8.ValidString(item.Content) {
			return nil, fmt.Errorf("配置目标 %s 的内容必须是有效的 UTF-8 文本", item.Target)
		}
		for _, r := range item.Content {
			if r == '\n' || r == '\r' || r == '\t' {
				continue
			}
			if r < 0x20 || r == 0x7f {
				return nil, fmt.Errorf("配置目标 %s 的内容包含不允许的控制字符", item.Target)
			}
		}
		if err := validateManagedBlockBody(item.Content); err != nil {
			return nil, fmt.Errorf("配置目标 %s 无效：%w", item.Target, err)
		}
		if err := validateManagedConfigBody(item.Target, item.Content); err != nil {
			return nil, fmt.Errorf("配置目标 %s 无效：%w", item.Target, err)
		}
		files = append(files, PluginConfigFile{Target: item.Target, Content: item.Content})
	}
	sort.Slice(files, func(i, j int) bool { return files[i].Target < files[j].Target })
	return files, nil
}

func (s *PluginService) invokeConfigFilesHook(ctx context.Context, id string) ([]PluginConfigFile, error) {
	manager, err := s.requireManager()
	if err != nil {
		return nil, err
	}
	info, err := manager.Get(id)
	if err != nil {
		return nil, err
	}
	result, err := manager.InvokeHook(ctx, id, plugins.HookConfigFiles, map[string]any{
		"config":  info.Config,
		"context": map[string]any{},
	})
	if err != nil {
		return nil, err
	}
	return ValidatePluginConfigFilesOutput(result)
}

func pluginConfigDisplayPath(target string) string {
	switch target {
	case pluginConfigTargetNpmRC:
		return "~/.npmrc"
	case pluginConfigTargetCargoConfig:
		return "~/.cargo/config.toml"
	case pluginConfigTargetGitConfig:
		return "~/.gitconfig"
	case pluginConfigTargetPipConf:
		switch runtime.GOOS {
		case "windows":
			return "%APPDATA%/pip/pip.ini"
		case "darwin":
			return "~/Library/Application Support/pip/pip.conf"
		default:
			return "~/.config/pip/pip.conf"
		}
	case pluginConfigTargetUVToml:
		switch runtime.GOOS {
		case "windows":
			return "%APPDATA%/uv/uv.toml"
		case "darwin":
			return "~/Library/Application Support/uv/uv.toml"
		default:
			return "~/.config/uv/uv.toml"
		}
	default:
		return target
	}
}

// resolvePluginConfigTargetPath maps an allowlisted target ID to its user
// config path. configRoot overrides the user home/config directories for tests
// and isolated CLI runs; it never comes from plugin output.
func resolvePluginConfigTargetPath(target, configRoot string) (string, string, error) {
	if _, allowed := pluginConfigTargetNames[target]; !allowed {
		return "", "", fmt.Errorf("不支持的配置目标：%s", target)
	}
	display := pluginConfigDisplayPath(target)
	root := strings.TrimSpace(configRoot)
	if root != "" {
		switch target {
		case pluginConfigTargetNpmRC:
			return filepath.Join(root, ".npmrc"), display, nil
		case pluginConfigTargetCargoConfig:
			return filepath.Join(root, ".cargo", "config.toml"), display, nil
		case pluginConfigTargetGitConfig:
			return filepath.Join(root, ".gitconfig"), display, nil
		case pluginConfigTargetPipConf:
			name := "pip.conf"
			if runtime.GOOS == "windows" {
				name = "pip.ini"
			}
			return filepath.Join(root, "pip", name), display, nil
		case pluginConfigTargetUVToml:
			return filepath.Join(root, "uv", "uv.toml"), display, nil
		}
	}
	home, err := os.UserHomeDir()
	if err != nil {
		return "", "", fmt.Errorf("无法定位用户目录：%w", err)
	}
	switch target {
	case pluginConfigTargetNpmRC:
		return filepath.Join(home, ".npmrc"), display, nil
	case pluginConfigTargetCargoConfig:
		return filepath.Join(home, ".cargo", "config.toml"), display, nil
	case pluginConfigTargetGitConfig:
		return filepath.Join(home, ".gitconfig"), display, nil
	}
	configDir, err := os.UserConfigDir()
	if err != nil {
		return "", "", fmt.Errorf("无法定位用户配置目录：%w", err)
	}
	switch target {
	case pluginConfigTargetPipConf:
		name := "pip.conf"
		if runtime.GOOS == "windows" {
			name = "pip.ini"
		}
		return filepath.Join(configDir, "pip", name), display, nil
	case pluginConfigTargetUVToml:
		return filepath.Join(configDir, "uv", "uv.toml"), display, nil
	}
	return "", "", fmt.Errorf("不支持的配置目标：%s", target)
}

func (s *PluginService) configStatePath(id string) string {
	return filepath.Join(s.manager.Root(), pluginConfigDirName, "managed", id+".json")
}

func (s *PluginService) configBackupPath(id, target string) string {
	return filepath.Join(s.manager.Root(), pluginConfigDirName, "backups", id, target+".bak")
}

func (s *PluginService) loadConfigState(id string) (pluginConfigState, error) {
	state := pluginConfigState{Version: pluginConfigStateVersion, Targets: map[string]pluginConfigManaged{}}
	data, err := os.ReadFile(s.configStatePath(id))
	if errors.Is(err, os.ErrNotExist) {
		return state, nil
	}
	if err != nil {
		return state, fmt.Errorf("读取已应用配置记录失败：%w", err)
	}
	decoder := json.NewDecoder(bytes.NewReader(data))
	decoder.DisallowUnknownFields()
	if err := decoder.Decode(&state); err != nil {
		return pluginConfigState{}, fmt.Errorf("解析已应用配置记录失败：%w", err)
	}
	var extra any
	if err := decoder.Decode(&extra); !errors.Is(err, io.EOF) {
		return pluginConfigState{}, errors.New("解析已应用配置记录失败：包含多余内容")
	}
	if state.Version != pluginConfigStateVersion {
		return pluginConfigState{}, fmt.Errorf("不支持的已应用配置记录版本：%d", state.Version)
	}
	if state.Targets == nil {
		state.Targets = map[string]pluginConfigManaged{}
	}
	for target := range state.Targets {
		if _, allowed := pluginConfigTargetNames[target]; !allowed {
			return pluginConfigState{}, fmt.Errorf("已应用配置记录包含未知目标：%s", target)
		}
	}
	return state, nil
}

func (s *PluginService) saveConfigState(id string, state pluginConfigState) error {
	state.Version = pluginConfigStateVersion
	if state.Targets == nil {
		state.Targets = map[string]pluginConfigManaged{}
	}
	data, err := json.MarshalIndent(state, "", "  ")
	if err != nil {
		return fmt.Errorf("序列化已应用配置记录失败：%w", err)
	}
	if err := writePluginConfigAtomic(s.configStatePath(id), append(data, '\n'), 0o600); err != nil {
		return fmt.Errorf("保存已应用配置记录失败：%w", err)
	}
	return nil
}

func writePluginConfigAtomic(path string, data []byte, perm os.FileMode) error {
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

func pluginConfigDigest(data []byte) string {
	sum := sha256.Sum256(data)
	return hex.EncodeToString(sum[:])
}

func validatePluginConfigTargetFile(path, display string) error {
	info, err := os.Lstat(path)
	if errors.Is(err, os.ErrNotExist) {
		return nil
	}
	if err != nil {
		return fmt.Errorf("检查配置文件 %s 失败：%w", display, err)
	}
	if info.Mode()&os.ModeSymlink != 0 {
		return fmt.Errorf("配置文件 %s 是符号链接，出于安全考虑拒绝读写", display)
	}
	if info.IsDir() || !info.Mode().IsRegular() {
		return fmt.Errorf("配置文件 %s 不是普通文件", display)
	}
	return nil
}

func readPluginConfigCurrent(path, display string) ([]byte, bool, error) {
	if err := validatePluginConfigTargetFile(path, display); err != nil {
		return nil, false, err
	}
	info, err := os.Stat(path)
	if errors.Is(err, os.ErrNotExist) {
		return nil, false, nil
	}
	if err != nil {
		return nil, false, fmt.Errorf("读取配置文件 %s 失败：%w", display, err)
	}
	if info.Size() > pluginConfigFileMaxBytes {
		return nil, false, fmt.Errorf("现有配置文件 %s 超过 %d KiB 上限，拒绝自动覆盖", display, pluginConfigFileMaxBytes>>10)
	}
	data, err := os.ReadFile(path)
	if errors.Is(err, os.ErrNotExist) {
		return nil, false, nil
	}
	if err != nil {
		return nil, false, fmt.Errorf("读取配置文件 %s 失败：%w", display, err)
	}
	return data, true, nil
}

func (s *PluginService) readConfigOriginalBackup(id, target, display string) ([]byte, error) {
	backup, err := os.ReadFile(s.configBackupPath(id, target))
	if err != nil {
		return nil, fmt.Errorf("读取配置文件 %s 的原始备份失败：%w", display, err)
	}
	if len(backup) > pluginConfigFileMaxBytes {
		return nil, fmt.Errorf("配置文件 %s 的原始备份超过大小上限", display)
	}
	return backup, nil
}

// resolveConfigMergeBase chooses the baseline for a managed-block merge.
// Legacy whole-file records written by older hosts are migrated only when the
// current file is still exactly the old applied content; then the user's
// original baseline is rebuilt from the backup (or absence) before merging the
// new managed block. Otherwise the current file is kept as the base so user
// edits are never silently discarded.
func (s *PluginService) resolveConfigMergeBase(id, target string, record pluginConfigManaged, applied bool, current []byte, exists bool, display string) ([]byte, bool, error) {
	if !applied || record.ManagedBlock || target == pluginConfigTargetGitConfig {
		return current, exists, nil
	}
	if exists && pluginConfigDigest(current) == record.AppliedDigest {
		if !record.OriginalExisted {
			return nil, false, nil
		}
		original, err := s.readConfigOriginalBackup(id, target, display)
		if err != nil {
			return nil, false, err
		}
		return original, true, nil
	}
	return current, exists, nil
}

func isWhitespaceOnly(data []byte) bool {
	for _, value := range data {
		switch value {
		case ' ', '\t', '\r', '\n':
		default:
			return false
		}
	}
	return true
}

// PreviewConfig runs a plugin's config.files hook and reports the proposed
// files and their status without writing anything or exposing current file
// contents.
func (s *PluginService) PreviewConfig(ctx context.Context, id string) (PluginConfigPreview, error) {
	if _, err := s.requireManager(); err != nil {
		return PluginConfigPreview{}, err
	}
	s.configMu.Lock()
	defer s.configMu.Unlock()
	files, err := s.invokeConfigFilesHook(ctx, id)
	if err != nil {
		return PluginConfigPreview{}, err
	}
	state, err := s.loadConfigState(id)
	if err != nil {
		return PluginConfigPreview{}, err
	}
	preview := PluginConfigPreview{PluginID: id, Files: make([]PluginConfigPreviewFile, 0, len(files))}
	for _, file := range files {
		path, display, err := resolvePluginConfigTargetPath(file.Target, s.configRoot)
		if err != nil {
			return PluginConfigPreview{}, err
		}
		current, exists, err := readPluginConfigCurrent(path, display)
		if err != nil {
			return PluginConfigPreview{}, err
		}
		record, applied := state.Targets[file.Target]
		wrappedContent := file.Content
		desired := []byte(file.Content)
		var conflicts, warnings []string
		var merge managedConfigMerge
		if file.Target == pluginConfigTargetGitConfig {
			wrappedContent = wrapGitConfigManagedBlock(id, file.Content)
			desired, _, _, err = mergeGitConfigManagedBlock(current, exists, id, file.Content)
			if err != nil {
				return PluginConfigPreview{}, fmt.Errorf("配置文件 %s 中的 LinkPilot 托管块无效：%w", display, err)
			}
		} else {
			base, baseExists, baseErr := s.resolveConfigMergeBase(id, file.Target, record, applied, current, exists, display)
			if baseErr != nil {
				return PluginConfigPreview{}, baseErr
			}
			merge, err = mergeManagedConfigTarget(file.Target, display, base, baseExists, id, file.Content)
			if err != nil {
				return PluginConfigPreview{}, fmt.Errorf("配置文件 %s 的配置合并无效：%w", display, err)
			}
			wrappedContent = string(merge.Block)
			desired = merge.Desired
			conflicts = merge.Conflicts
			warnings = merge.Warnings
		}
		status := "pending"
		if applied {
			if file.Target == pluginConfigTargetGitConfig || !record.ManagedBlock {
				if exists && pluginConfigDigest(current) == record.AppliedDigest {
					status = "applied"
				} else {
					status = "drifted"
				}
			} else if exists && merge.CurrentBlockFound && record.BlockDigest != "" && merge.CurrentBlockDigest == record.BlockDigest {
				status = "applied"
			} else {
				status = "drifted"
			}
		}
		backupAvailable := false
		if applied && record.OriginalExisted {
			if info, statErr := os.Stat(s.configBackupPath(id, file.Target)); statErr == nil && info.Mode().IsRegular() {
				backupAvailable = true
			}
		}
		preview.Files = append(preview.Files, PluginConfigPreviewFile{
			Target:             file.Target,
			DisplayPath:        display,
			Content:            wrappedContent,
			Exists:             exists,
			Applied:            applied,
			Status:             status,
			DiffersFromCurrent: !exists || !bytes.Equal(current, desired),
			BackupAvailable:    backupAvailable,
			Conflicts:          conflicts,
			Warnings:           warnings,
		})
	}
	return preview, nil
}

type configApplyPlan struct {
	file              PluginConfigFile
	path              string
	display           string
	current           []byte
	exists            bool
	previousRecord    pluginConfigManaged
	hadPrevious       bool
	changed           bool
	backupCreated     bool
	originalExists    bool
	desiredDigest     string
	desired           []byte
	blockFound        bool
	insertedSeparator bool
	backupData        []byte
	appliedWritten    bool
	managedBlock      bool
	blockDigest       string
}

// ApplyConfig explicitly applies a plugin's config.files proposals to the
// allowlisted user config targets. Existing files are backed up once and can
// be restored with RestoreConfig. A target modified since the last apply (or
// since the original backup) is a conflict unless force is true.
func (s *PluginService) ApplyConfig(ctx context.Context, id string, force bool) (PluginConfigApplyResult, error) {
	if _, err := s.requireManager(); err != nil {
		return PluginConfigApplyResult{}, err
	}
	s.configMu.Lock()
	defer s.configMu.Unlock()
	files, err := s.invokeConfigFilesHook(ctx, id)
	if err != nil {
		return PluginConfigApplyResult{}, err
	}
	state, err := s.loadConfigState(id)
	if err != nil {
		return PluginConfigApplyResult{}, err
	}
	plans := make([]configApplyPlan, 0, len(files))
	for _, file := range files {
		path, display, err := resolvePluginConfigTargetPath(file.Target, s.configRoot)
		if err != nil {
			return PluginConfigApplyResult{}, err
		}
		current, exists, err := readPluginConfigCurrent(path, display)
		if err != nil {
			return PluginConfigApplyResult{}, err
		}
		previous, hadPrevious := state.Targets[file.Target]
		desired := []byte(file.Content)
		blockFound := false
		insertedSeparator := false
		managedBlock := false
		blockDigest := ""
		if file.Target == pluginConfigTargetGitConfig {
			desired, blockFound, insertedSeparator, err = mergeGitConfigManagedBlock(current, exists, id, file.Content)
			if err != nil {
				return PluginConfigApplyResult{}, fmt.Errorf("配置文件 %s 中的 LinkPilot 托管块无效：%w", display, err)
			}
			if hadPrevious && exists && pluginConfigDigest(current) != previous.AppliedDigest && !force {
				knownOriginal := false
				if previous.OriginalExisted {
					if backup, backupErr := os.ReadFile(s.configBackupPath(id, file.Target)); backupErr == nil {
						knownOriginal = pluginConfigDigest(current) == pluginConfigDigest(backup)
					}
				}
				if !knownOriginal {
					return PluginConfigApplyResult{}, fmt.Errorf("配置文件 %s 在插件上次应用后已被修改；如需覆盖请显式使用强制应用", display)
				}
			}
		} else {
			if hadPrevious && !previous.ManagedBlock && exists && pluginConfigDigest(current) != previous.AppliedDigest && !force {
				knownOriginal := false
				if previous.OriginalExisted {
					if backup, backupErr := os.ReadFile(s.configBackupPath(id, file.Target)); backupErr == nil {
						knownOriginal = pluginConfigDigest(current) == pluginConfigDigest(backup)
					}
				}
				if !knownOriginal {
					return PluginConfigApplyResult{}, fmt.Errorf("配置文件 %s 在插件上次应用后已被修改；如需覆盖请显式使用强制应用", display)
				}
			}
			base, baseExists, baseErr := s.resolveConfigMergeBase(id, file.Target, previous, hadPrevious, current, exists, display)
			if baseErr != nil {
				return PluginConfigApplyResult{}, baseErr
			}
			merge, mergeErr := mergeManagedConfigTarget(file.Target, display, base, baseExists, id, file.Content)
			if mergeErr != nil {
				return PluginConfigApplyResult{}, fmt.Errorf("配置文件 %s 的配置合并无效：%w", display, mergeErr)
			}
			if hadPrevious && previous.ManagedBlock && !force {
				intact := exists && merge.CurrentBlockFound && previous.BlockDigest != "" && merge.CurrentBlockDigest == previous.BlockDigest
				if !intact {
					return PluginConfigApplyResult{}, fmt.Errorf("配置文件 %s 中的 LinkPilot 托管块缺失或已被修改；如需覆盖请显式使用强制应用", display)
				}
			}
			if len(merge.Conflicts) > 0 {
				return PluginConfigApplyResult{}, fmt.Errorf("配置文件 %s 存在格式冲突，无法应用：%s", display, strings.Join(merge.Conflicts, "；"))
			}
			desired = merge.Desired
			blockFound = merge.BlockFound
			insertedSeparator = merge.InsertedSeparator
			managedBlock = true
			blockDigest = merge.BlockDigest
		}
		plan := configApplyPlan{
			file:              file,
			path:              path,
			display:           display,
			current:           current,
			exists:            exists,
			previousRecord:    previous,
			hadPrevious:       hadPrevious,
			changed:           !exists || !bytes.Equal(current, desired),
			desiredDigest:     pluginConfigDigest(desired),
			desired:           desired,
			blockFound:        blockFound,
			insertedSeparator: insertedSeparator,
			managedBlock:      managedBlock,
			blockDigest:       blockDigest,
		}
		if !hadPrevious {
			plan.originalExists = exists
			if exists {
				plan.backupData = append([]byte(nil), current...)
			}
		}
		plans = append(plans, plan)
	}

	// Create first-time backups before touching any target so a backup failure
	// aborts without changing user config.
	createdBackups := make([]string, 0, len(plans))
	for index := range plans {
		plan := &plans[index]
		if plan.hadPrevious || !plan.originalExists {
			continue
		}
		backupPath := s.configBackupPath(id, plan.file.Target)
		if err := writePluginConfigAtomic(backupPath, plan.backupData, 0o600); err != nil {
			for _, created := range createdBackups {
				_ = os.Remove(created)
			}
			return PluginConfigApplyResult{}, fmt.Errorf("备份配置文件 %s 失败：%w", plan.display, err)
		}
		plan.backupCreated = true
		createdBackups = append(createdBackups, backupPath)
	}

	rollback := func(appliedCount int, stateBefore pluginConfigState, createdBackups []string) {
		for index := appliedCount - 1; index >= 0; index-- {
			plan := plans[index]
			if !plan.appliedWritten {
				continue
			}
			if plan.exists {
				_ = writePluginConfigAtomic(plan.path, plan.current, 0o600)
			} else {
				_ = os.Remove(plan.path)
			}
		}
		for _, backupPath := range createdBackups {
			_ = os.Remove(backupPath)
		}
		_ = s.saveConfigState(id, stateBefore)
	}

	stateBefore := pluginConfigState{
		Version: state.Version,
		Targets: make(map[string]pluginConfigManaged, len(state.Targets)),
	}
	for target, record := range state.Targets {
		stateBefore.Targets[target] = record
	}
	result := PluginConfigApplyResult{PluginID: id, Files: make([]PluginConfigApplyFile, 0, len(plans))}
	appliedCount := 0
	for index := range plans {
		plan := &plans[index]
		if plan.changed {
			if err := writePluginConfigAtomic(plan.path, plan.desired, 0o600); err != nil {
				rollback(appliedCount, stateBefore, createdBackups)
				return PluginConfigApplyResult{}, fmt.Errorf("写入配置文件 %s 失败：%w", plan.display, err)
			}
			plan.appliedWritten = true
		}
		appliedCount = index + 1
		originalExisted := plan.originalExists
		if plan.hadPrevious {
			originalExisted = plan.previousRecord.OriginalExisted
		}
		record := pluginConfigManaged{
			AppliedDigest:   plan.desiredDigest,
			OriginalExisted: originalExisted,
			AppliedAt:       time.Now().UTC().Format(time.RFC3339),
		}
		if plan.managedBlock {
			insertedSeparator := plan.insertedSeparator
			if plan.blockFound && plan.hadPrevious && plan.previousRecord.ManagedBlock {
				insertedSeparator = plan.previousRecord.InsertedSeparator
			}
			record.InsertedSeparator = insertedSeparator
			record.ManagedBlock = true
			record.BlockDigest = plan.blockDigest
		} else if plan.file.Target == pluginConfigTargetGitConfig {
			if plan.blockFound && plan.hadPrevious {
				record.InsertedSeparator = plan.previousRecord.InsertedSeparator
			} else {
				record.InsertedSeparator = plan.insertedSeparator
			}
		}
		state.Targets[plan.file.Target] = record
		result.Files = append(result.Files, PluginConfigApplyFile{
			Target:        plan.file.Target,
			DisplayPath:   plan.display,
			Changed:       plan.changed,
			BackupCreated: plan.backupCreated,
		})
	}
	if err := s.saveConfigState(id, state); err != nil {
		rollback(appliedCount, stateBefore, createdBackups)
		return PluginConfigApplyResult{}, err
	}
	return result, nil
}

type configRestorePlan struct {
	target           string
	display          string
	path             string
	record           pluginConfigManaged
	current          []byte
	exists           bool
	original         []byte
	restoredOriginal bool
	removedFile      bool
	applied          bool
	gitConfig        bool
	write            bool
	writeData        []byte
	deleteFile       bool
	managedBlock     bool
	managedNonGit    bool
	blockIntact      bool
	// conflict explains why a preview target cannot be restored without force.
	conflict string
}

func clonePluginConfigState(state pluginConfigState) pluginConfigState {
	clone := pluginConfigState{
		Version: state.Version,
		Targets: make(map[string]pluginConfigManaged, len(state.Targets)),
	}
	for name, record := range state.Targets {
		clone.Targets[name] = record
	}
	return clone
}

// resolveConfigRestorePlan builds the restore plan for one target without
// writing anything. It is shared by RestoreConfig, uninstall preview and the
// per-target uninstall restore path so all three keep identical drift, backup
// and gitconfig managed-block semantics.
func (s *PluginService) resolveConfigRestorePlan(id, name string, state pluginConfigState, force bool) (configRestorePlan, bool, error) {
	path, display, err := resolvePluginConfigTargetPath(name, s.configRoot)
	if err != nil {
		return configRestorePlan{}, false, err
	}
	record, managed := state.Targets[name]
	if !managed {
		return configRestorePlan{target: name, display: display, path: path}, false, nil
	}
	current, exists, err := readPluginConfigCurrent(path, display)
	if err != nil {
		return configRestorePlan{}, true, err
	}
	var original []byte
	if record.OriginalExisted {
		backup, err := os.ReadFile(s.configBackupPath(id, name))
		if err != nil {
			return configRestorePlan{}, true, fmt.Errorf("读取配置文件 %s 的原始备份失败：%w", display, err)
		}
		if len(backup) > pluginConfigFileMaxBytes {
			return configRestorePlan{}, true, fmt.Errorf("配置文件 %s 的原始备份超过大小上限", display)
		}
		original = backup
	}
	plan := configRestorePlan{
		target:           name,
		display:          display,
		path:             path,
		record:           record,
		current:          current,
		exists:           exists,
		original:         original,
		restoredOriginal: record.OriginalExisted,
		removedFile:      !record.OriginalExisted && exists,
	}
	if name == pluginConfigTargetGitConfig {
		if exists && pluginConfigDigest(current) != record.AppliedDigest && !force {
			alreadyOriginal := record.OriginalExisted && pluginConfigDigest(current) == pluginConfigDigest(original)
			if !alreadyOriginal {
				plan.conflict = fmt.Sprintf("配置文件 %s 在插件应用后已被修改；如需覆盖请显式使用强制恢复", display)
				return plan, true, nil
			}
		}
		plan.gitConfig = true
		plan.restoredOriginal = false
		plan.removedFile = false
		if exists {
			resultData, found, err := removeGitConfigManagedBlock(current, id, record.InsertedSeparator)
			if err != nil {
				return configRestorePlan{}, true, fmt.Errorf("配置文件 %s 中的 LinkPilot 托管块无效：%w", display, err)
			}
			plan.managedBlock = found
			if found {
				if record.OriginalExisted {
					plan.write = true
					plan.writeData = resultData
					plan.restoredOriginal = true
				} else if len(resultData) == 0 {
					plan.deleteFile = true
					plan.removedFile = true
				} else {
					plan.write = true
					plan.writeData = resultData
				}
			} else if record.OriginalExisted {
				plan.write = true
				plan.writeData = original
				plan.restoredOriginal = true
			} else {
				plan.deleteFile = true
				plan.removedFile = true
			}
		} else if record.OriginalExisted {
			plan.write = true
			plan.writeData = original
			plan.restoredOriginal = true
		}
		return plan, true, nil
	}
	if record.ManagedBlock {
		plan.managedNonGit = true
		plan.managedBlock = true
		plan.restoredOriginal = false
		plan.removedFile = false
		blocks, parseErr := parseManagedBlocks(current, display)
		if parseErr != nil {
			return configRestorePlan{}, true, fmt.Errorf("配置文件 %s 中的 LinkPilot 托管块无效：%w", display, parseErr)
		}
		block, found := findManagedBlockIn(blocks, id)
		if found {
			plan.blockIntact = record.BlockDigest != "" && pluginConfigDigest(current[block.start:block.end]) == record.BlockDigest
			if !plan.blockIntact && !force {
				plan.conflict = fmt.Sprintf("配置文件 %s 中的 LinkPilot 托管块已被修改；如需强制移除请显式使用强制恢复", display)
				return plan, true, nil
			}
			resultData := removeManagedBlockAt(current, block, record.InsertedSeparator)
			if !record.OriginalExisted && isWhitespaceOnly(resultData) {
				plan.deleteFile = true
				plan.removedFile = true
			} else {
				plan.write = true
				plan.writeData = resultData
				plan.restoredOriginal = record.OriginalExisted && bytes.Equal(resultData, original)
			}
			return plan, true, nil
		}
		if !force {
			plan.conflict = fmt.Sprintf("配置文件 %s 中的 LinkPilot 托管块缺失；如需强制恢复请显式使用强制恢复", display)
			return plan, true, nil
		}
		if record.OriginalExisted {
			plan.write = true
			plan.writeData = original
			plan.restoredOriginal = true
		} else if exists && isWhitespaceOnly(current) {
			plan.deleteFile = true
			plan.removedFile = true
		}
		return plan, true, nil
	}
	if exists && pluginConfigDigest(current) != record.AppliedDigest && !force {
		alreadyOriginal := record.OriginalExisted && pluginConfigDigest(current) == pluginConfigDigest(original)
		if !alreadyOriginal {
			plan.conflict = fmt.Sprintf("配置文件 %s 在插件应用后已被修改；如需覆盖请显式使用强制恢复", display)
			return plan, true, nil
		}
	}
	return plan, true, nil
}

func applyConfigRestorePlan(plan *configRestorePlan) error {
	if plan.conflict != "" {
		return errors.New(plan.conflict)
	}
	if plan.gitConfig || plan.managedNonGit {
		if plan.deleteFile {
			if err := os.Remove(plan.path); err != nil && !errors.Is(err, os.ErrNotExist) {
				return fmt.Errorf("移除插件生成的配置文件 %s 失败：%w", plan.display, err)
			}
		} else if plan.write {
			if err := writePluginConfigAtomic(plan.path, plan.writeData, 0o600); err != nil {
				return fmt.Errorf("恢复配置文件 %s 失败：%w", plan.display, err)
			}
		}
		return nil
	}
	if plan.restoredOriginal {
		if err := writePluginConfigAtomic(plan.path, plan.original, 0o600); err != nil {
			return fmt.Errorf("恢复配置文件 %s 失败：%w", plan.display, err)
		}
		return nil
	}
	if plan.exists {
		if err := os.Remove(plan.path); err != nil && !errors.Is(err, os.ErrNotExist) {
			return fmt.Errorf("移除插件生成的配置文件 %s 失败：%w", plan.display, err)
		}
	}
	return nil
}

// RestoreConfig restores the original user config files backed up by
// ApplyConfig. target may be empty to restore every managed target. It is
// idempotent for targets with no record. Files drifted since the last apply
// require force.
func (s *PluginService) RestoreConfig(ctx context.Context, id, target string, force bool) (PluginConfigRestoreResult, error) {
	if _, err := s.requireManager(); err != nil {
		return PluginConfigRestoreResult{}, err
	}
	target = strings.TrimSpace(target)
	if target != "" {
		if _, allowed := pluginConfigTargetNames[target]; !allowed {
			return PluginConfigRestoreResult{}, fmt.Errorf("不支持的配置目标：%s", target)
		}
	}
	s.configMu.Lock()
	defer s.configMu.Unlock()
	state, err := s.loadConfigState(id)
	if err != nil {
		return PluginConfigRestoreResult{}, err
	}
	targets := []string{}
	if target != "" {
		targets = append(targets, target)
	} else {
		for name := range state.Targets {
			targets = append(targets, name)
		}
		sort.Strings(targets)
	}
	result := PluginConfigRestoreResult{PluginID: id, Files: make([]PluginConfigRestoreFile, 0, len(targets))}
	plans := make([]configRestorePlan, 0, len(targets))
	for _, name := range targets {
		plan, managed, err := s.resolveConfigRestorePlan(id, name, state, force)
		if err != nil {
			return PluginConfigRestoreResult{}, err
		}
		if !managed {
			result.Files = append(result.Files, PluginConfigRestoreFile{
				Target:      name,
				DisplayPath: plan.display,
				Restored:    false,
			})
			continue
		}
		if plan.conflict != "" {
			return PluginConfigRestoreResult{}, errors.New(plan.conflict)
		}
		plans = append(plans, plan)
	}

	stateBefore := clonePluginConfigState(state)
	appliedPlans := make([]configRestorePlan, 0, len(plans))
	backupsToRemove := make([]string, 0, len(plans))
	for index := range plans {
		plan := &plans[index]
		if err := applyConfigRestorePlan(plan); err != nil {
			s.rollbackConfigRestore(id, appliedPlans, stateBefore)
			return PluginConfigRestoreResult{}, err
		}
		delete(state.Targets, plan.target)
		backupsToRemove = append(backupsToRemove, s.configBackupPath(id, plan.target))
		plan.applied = true
		appliedPlans = append(appliedPlans, *plan)
		result.Files = append(result.Files, PluginConfigRestoreFile{
			Target:           plan.target,
			DisplayPath:      plan.display,
			Restored:         true,
			RestoredOriginal: plan.restoredOriginal,
			RemovedFile:      plan.removedFile,
		})
	}
	if len(appliedPlans) > 0 {
		if err := s.saveConfigState(id, state); err != nil {
			s.rollbackConfigRestore(id, appliedPlans, stateBefore)
			return PluginConfigRestoreResult{}, err
		}
		for _, backupPath := range backupsToRemove {
			_ = os.Remove(backupPath)
		}
	}
	return result, nil
}

// restoreConfigTargetLocked restores one managed target while the caller holds
// configMu. It leaves records and backups untouched when planning or writing
// fails so uninstall can report the failure and retry later.
func (s *PluginService) restoreConfigTargetLocked(id, name string, force bool) (PluginConfigRestoreFile, error) {
	state, err := s.loadConfigState(id)
	if err != nil {
		return PluginConfigRestoreFile{}, err
	}
	plan, managed, err := s.resolveConfigRestorePlan(id, name, state, force)
	if err != nil {
		return PluginConfigRestoreFile{Target: name}, err
	}
	if !managed {
		return PluginConfigRestoreFile{Target: name, DisplayPath: plan.display, Restored: false}, nil
	}
	if err := applyConfigRestorePlan(&plan); err != nil {
		return PluginConfigRestoreFile{Target: name, DisplayPath: plan.display}, err
	}
	stateBefore := clonePluginConfigState(state)
	delete(state.Targets, name)
	if err := s.saveConfigState(id, state); err != nil {
		s.rollbackConfigRestore(id, []configRestorePlan{plan}, stateBefore)
		return PluginConfigRestoreFile{Target: name, DisplayPath: plan.display}, err
	}
	_ = os.Remove(s.configBackupPath(id, name))
	return PluginConfigRestoreFile{
		Target:           plan.target,
		DisplayPath:      plan.display,
		Restored:         true,
		RestoredOriginal: plan.restoredOriginal,
		RemovedFile:      plan.removedFile,
	}, nil
}

func (s *PluginService) rollbackConfigRestore(id string, applied []configRestorePlan, stateBefore pluginConfigState) {
	for index := len(applied) - 1; index >= 0; index-- {
		plan := applied[index]
		if plan.exists {
			_ = writePluginConfigAtomic(plan.path, plan.current, 0o600)
		} else {
			_ = os.Remove(plan.path)
		}
	}
	_ = s.saveConfigState(id, stateBefore)
}
