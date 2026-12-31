package services

import (
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"time"
)

// updateBackupAllowlist is the complete set of LinkPilot configuration files
// that may be snapshotted before an update. Secrets (AI keys, tokens) and
// unrelated user files are intentionally excluded.
var updateBackupAllowlist = []string{
	"settings.json",
	"appearance.json",
	"blocked_domains.json",
	"hotspot.dat",
	"local_doh_chrome_policy.json",
	"mtu-originals.json",
}

var updateBackupAllowlistSet = func() map[string]struct{} {
	result := make(map[string]struct{}, len(updateBackupAllowlist))
	for _, name := range updateBackupAllowlist {
		result[name] = struct{}{}
	}
	return result
}()

type UpdateBackupFileEntry struct {
	Name       string    `json:"name"`
	Size       int64     `json:"size"`
	SHA256     string    `json:"sha256"`
	ModifiedAt time.Time `json:"modified_at,omitempty"`
}

type updateBackupManifest struct {
	SchemaVersion int                     `json:"schema_version"`
	ID            string                  `json:"id"`
	CreatedAt     time.Time               `json:"created_at"`
	FromVersion   string                  `json:"from_version,omitempty"`
	ToVersion     string                  `json:"to_version,omitempty"`
	Files         []UpdateBackupFileEntry `json:"files"`
}

type UpdateBackupSummary struct {
	ID          string    `json:"id"`
	CreatedAt   time.Time `json:"created_at"`
	FromVersion string    `json:"from_version,omitempty"`
	ToVersion   string    `json:"to_version,omitempty"`
	FileCount   int       `json:"file_count"`
	TotalSize   int64     `json:"total_size"`
	Files       []string  `json:"files"`
}

type UpdateBackupSnapshot struct {
	Entries    []UpdateBackupSummary `json:"entries"`
	MaxEntries int                   `json:"max_entries"`
}

type UpdateRestoreResult struct {
	BackupID         string   `json:"backup_id"`
	RestoredFiles    []string `json:"restored_files"`
	RestoredSettings bool     `json:"restored_settings"`
}

func backupDirRel(id string) string {
	return updateStateDirName + "/" + updateBackupDirName + "/" + id
}

func backupManifestRel(id string) string {
	return backupDirRel(id) + "/manifest.json"
}

func backupFileRel(id, name string) string {
	return backupDirRel(id) + "/files/" + name
}

func backupSourceIsUsable(name string, data []byte) bool {
	if len(data) == 0 || len(data) > maxUpdateBackupFile {
		return false
	}
	if strings.HasSuffix(name, ".json") && !json.Valid(data) {
		return false
	}
	return true
}

func readBackupSource(dataDir, name string) ([]byte, time.Time, error) {
	if _, allowed := updateBackupAllowlistSet[name]; !allowed {
		return nil, time.Time{}, errors.New("配置文件不在备份白名单内")
	}
	root, err := ensureUpdateDataDir(dataDir)
	if err != nil {
		return nil, time.Time{}, err
	}
	source := filepath.Join(root, name)
	info, err := os.Lstat(source)
	if err != nil {
		return nil, time.Time{}, err
	}
	if link, linkErr := pathHasReparsePoint(source); linkErr != nil {
		return nil, time.Time{}, linkErr
	} else if link {
		return nil, time.Time{}, errors.New("配置文件路径包含链接或联接")
	}
	if !info.Mode().IsRegular() {
		return nil, time.Time{}, errors.New("配置文件不是常规文件")
	}
	if info.Size() <= 0 || info.Size() > maxUpdateBackupFile {
		return nil, time.Time{}, errors.New("配置文件大小超出备份限制")
	}
	file, err := os.Open(source)
	if err != nil {
		return nil, time.Time{}, err
	}
	defer file.Close()
	data, err := readAllLimited(file, maxUpdateBackupFile)
	if err != nil {
		return nil, time.Time{}, err
	}
	if !backupSourceIsUsable(name, data) {
		return nil, time.Time{}, errors.New("配置文件内容无效")
	}
	return data, info.ModTime().UTC(), nil
}

// createUpdateBackupAt snapshots allowlisted config files. Missing, corrupt or
// unsafe files are skipped; only a write failure in the backup directory is an
// error. When no usable config file exists, no backup is created.
func createUpdateBackupAt(dataDir, fromVersion, toVersion string, now time.Time) (*UpdateBackupSummary, error) {
	type capturedFile struct {
		name       string
		data       []byte
		modifiedAt time.Time
	}
	var captured []capturedFile
	var total int64
	for _, name := range updateBackupAllowlist {
		data, modifiedAt, err := readBackupSource(dataDir, name)
		if err != nil {
			continue
		}
		if total+int64(len(data)) > maxUpdateBackupTotal {
			continue
		}
		total += int64(len(data))
		captured = append(captured, capturedFile{name: name, data: data, modifiedAt: modifiedAt})
	}
	if len(captured) == 0 {
		return nil, nil
	}
	id := newUpdateID("backup", now)
	if err := validateUpdateBackupID(id); err != nil {
		return nil, err
	}
	manifest := updateBackupManifest{
		SchemaVersion: updateSchemaVersion,
		ID:            id,
		CreatedAt:     now.UTC(),
		FromVersion:   fromVersion,
		ToVersion:     toVersion,
		Files:         make([]UpdateBackupFileEntry, 0, len(captured)),
	}
	summary := &UpdateBackupSummary{
		ID:          id,
		CreatedAt:   now.UTC(),
		FromVersion: fromVersion,
		ToVersion:   toVersion,
		FileCount:   len(captured),
		TotalSize:   total,
		Files:       make([]string, 0, len(captured)),
	}
	cleanup := func() {
		_ = removeUpdateTree(dataDir, backupDirRel(id))
	}
	for _, file := range captured {
		digest := sha256.Sum256(file.data)
		hash := hex.EncodeToString(digest[:])
		if err := writeUpdateFileAtomic(dataDir, backupFileRel(id, file.name), file.data, 0o600); err != nil {
			cleanup()
			return nil, fmt.Errorf("写入配置备份失败：%w", err)
		}
		manifest.Files = append(manifest.Files, UpdateBackupFileEntry{
			Name:       file.name,
			Size:       int64(len(file.data)),
			SHA256:     hash,
			ModifiedAt: file.modifiedAt,
		})
		summary.Files = append(summary.Files, file.name)
	}
	payload, err := json.MarshalIndent(manifest, "", "  ")
	if err != nil {
		cleanup()
		return nil, err
	}
	if err := writeUpdateFileAtomic(dataDir, backupManifestRel(id), payload, 0o600); err != nil {
		cleanup()
		return nil, fmt.Errorf("写入配置备份清单失败：%w", err)
	}
	if err := pruneUpdateBackupsAt(dataDir, updateBackupLimit); err != nil {
		// The new backup already exists; pruning failure should not discard it.
		return summary, nil
	}
	return summary, nil
}

func loadUpdateBackupManifest(dataDir, id string) (updateBackupManifest, error) {
	var manifest updateBackupManifest
	if err := validateUpdateBackupID(id); err != nil {
		return manifest, err
	}
	data, err := readUpdateFile(dataDir, backupManifestRel(id), maxUpdateStateFileSize)
	if errors.Is(err, os.ErrNotExist) {
		return manifest, errors.New("配置备份不存在")
	}
	if err != nil {
		return manifest, fmt.Errorf("读取配置备份清单失败：%w", err)
	}
	decoder := json.NewDecoder(strings.NewReader(string(data)))
	decoder.DisallowUnknownFields()
	if err := decoder.Decode(&manifest); err != nil {
		return manifest, errors.New("配置备份清单格式无效")
	}
	if err := ensureJSONEOF(decoder); err != nil {
		return manifest, errors.New("配置备份清单包含多余内容")
	}
	if manifest.SchemaVersion != updateSchemaVersion || manifest.ID != id || manifest.CreatedAt.IsZero() {
		return manifest, errors.New("配置备份清单内容无效")
	}
	if len(manifest.Files) == 0 || len(manifest.Files) > len(updateBackupAllowlist) {
		return manifest, errors.New("配置备份文件列表无效")
	}
	seen := make(map[string]struct{}, len(manifest.Files))
	var total int64
	for index := range manifest.Files {
		file := &manifest.Files[index]
		if _, allowed := updateBackupAllowlistSet[file.Name]; !allowed {
			return manifest, errors.New("配置备份包含白名单之外的文件")
		}
		if _, duplicate := seen[file.Name]; duplicate {
			return manifest, errors.New("配置备份文件列表重复")
		}
		seen[file.Name] = struct{}{}
		if file.Size <= 0 || file.Size > maxUpdateBackupFile {
			return manifest, errors.New("配置备份文件大小无效")
		}
		digest, err := normalizeSHA256(file.SHA256)
		if err != nil {
			return manifest, errors.New("配置备份缺少有效的 SHA-256")
		}
		file.SHA256 = digest
		total += file.Size
		if total > maxUpdateBackupTotal {
			return manifest, errors.New("配置备份超过大小限制")
		}
	}
	manifest.CreatedAt = manifest.CreatedAt.UTC()
	return manifest, nil
}

func backupSummaryFromManifest(manifest updateBackupManifest) UpdateBackupSummary {
	files := make([]string, 0, len(manifest.Files))
	var total int64
	for _, file := range manifest.Files {
		files = append(files, file.Name)
		total += file.Size
	}
	return UpdateBackupSummary{
		ID:          manifest.ID,
		CreatedAt:   manifest.CreatedAt,
		FromVersion: manifest.FromVersion,
		ToVersion:   manifest.ToVersion,
		FileCount:   len(manifest.Files),
		TotalSize:   total,
		Files:       files,
	}
}

func listUpdateBackupsAt(dataDir string) ([]UpdateBackupSummary, error) {
	root, err := ensureUpdateDataDir(dataDir)
	if err != nil {
		return nil, err
	}
	backupsRoot := filepath.Join(root, updateStateDirName, updateBackupDirName)
	if link, linkErr := pathHasReparsePoint(backupsRoot); linkErr != nil {
		return nil, linkErr
	} else if link {
		return nil, errors.New("配置备份目录不能是链接或联接")
	}
	entries, err := os.ReadDir(backupsRoot)
	if errors.Is(err, os.ErrNotExist) {
		return []UpdateBackupSummary{}, nil
	}
	if err != nil {
		return nil, fmt.Errorf("读取配置备份目录失败：%w", err)
	}
	summaries := make([]UpdateBackupSummary, 0, len(entries))
	for _, entry := range entries {
		id := entry.Name()
		if err := validateUpdateBackupID(id); err != nil || !entry.IsDir() {
			continue
		}
		manifest, err := loadUpdateBackupManifest(dataDir, id)
		if err != nil {
			// Incomplete or corrupt backups stay on disk for inspection but are
			// not offered for restore.
			continue
		}
		summaries = append(summaries, backupSummaryFromManifest(manifest))
	}
	sort.SliceStable(summaries, func(i, j int) bool {
		if !summaries[i].CreatedAt.Equal(summaries[j].CreatedAt) {
			return summaries[i].CreatedAt.After(summaries[j].CreatedAt)
		}
		return summaries[i].ID > summaries[j].ID
	})
	return summaries, nil
}

func pruneUpdateBackupsAt(dataDir string, keep int) error {
	if keep < 1 {
		keep = 1
	}
	summaries, err := listUpdateBackupsAt(dataDir)
	if err != nil {
		return err
	}
	for index := keep; index < len(summaries); index++ {
		if err := removeUpdateTree(dataDir, backupDirRel(summaries[index].ID)); err != nil {
			return err
		}
	}
	return nil
}

func (s *UpdaterService) Backups() (UpdateBackupSnapshot, error) {
	s.storeMu.Lock()
	defer s.storeMu.Unlock()
	entries, err := listUpdateBackupsAt(s.updateDataDir())
	if err != nil {
		return UpdateBackupSnapshot{Entries: []UpdateBackupSummary{}, MaxEntries: updateBackupLimit}, err
	}
	return UpdateBackupSnapshot{Entries: entries, MaxEntries: updateBackupLimit}, nil
}

func (s *UpdaterService) DeleteBackup(id string) error {
	if err := validateUpdateBackupID(strings.TrimSpace(id)); err != nil {
		return err
	}
	s.storeMu.Lock()
	defer s.storeMu.Unlock()
	if err := removeUpdateTree(s.updateDataDir(), backupDirRel(id)); err != nil {
		return fmt.Errorf("删除配置备份失败：%w", err)
	}
	return nil
}

func restoreUpdateBackupAt(dataDir, id string) (UpdateRestoreResult, error) {
	result := UpdateRestoreResult{BackupID: id, RestoredFiles: []string{}}
	if err := validateUpdateBackupID(id); err != nil {
		return result, err
	}
	manifest, err := loadUpdateBackupManifest(dataDir, id)
	if err != nil {
		return result, err
	}
	type restoreFile struct {
		name string
		data []byte
	}
	files := make([]restoreFile, 0, len(manifest.Files))
	// Phase 1: validate every backed-up file before mutating anything.
	for _, entry := range manifest.Files {
		data, err := readUpdateFile(dataDir, backupFileRel(id, entry.Name), maxUpdateBackupFile)
		if err != nil {
			return result, fmt.Errorf("读取配置备份文件 %s 失败：%w", entry.Name, err)
		}
		if int64(len(data)) != entry.Size {
			return result, fmt.Errorf("配置备份文件 %s 大小不匹配", entry.Name)
		}
		digest := sha256.Sum256(data)
		if hex.EncodeToString(digest[:]) != entry.SHA256 {
			return result, fmt.Errorf("配置备份文件 %s 校验失败", entry.Name)
		}
		if !backupSourceIsUsable(entry.Name, data) {
			return result, fmt.Errorf("配置备份文件 %s 内容无效", entry.Name)
		}
		files = append(files, restoreFile{name: entry.Name, data: data})
	}
	root, err := ensureUpdateDataDir(dataDir)
	if err != nil {
		return result, err
	}
	type rollbackFile struct {
		name   string
		exists bool
		data   []byte
	}
	rollback := make([]rollbackFile, 0, len(files))
	// Capture current target contents and reject unsafe targets before writes.
	for _, file := range files {
		target := filepath.Join(root, file.name)
		info, statErr := os.Lstat(target)
		if errors.Is(statErr, os.ErrNotExist) {
			rollback = append(rollback, rollbackFile{name: file.name})
			continue
		}
		if statErr != nil {
			return result, fmt.Errorf("检查当前配置 %s 失败：%w", file.name, statErr)
		}
		if link, linkErr := pathHasReparsePoint(target); linkErr != nil {
			return result, linkErr
		} else if link || !info.Mode().IsRegular() {
			return result, fmt.Errorf("当前配置 %s 不是普通文件", file.name)
		}
		if info.Size() > maxUpdateBackupFile {
			return result, fmt.Errorf("当前配置 %s 超过大小限制", file.name)
		}
		current, err := os.ReadFile(target)
		if err != nil {
			return result, fmt.Errorf("读取当前配置 %s 失败：%w", file.name, err)
		}
		rollback = append(rollback, rollbackFile{name: file.name, exists: true, data: current})
	}
	// Phase 2: atomic per-file writes with rollback on failure.
	written := make([]int, 0, len(files))
	rollbackAll := func() {
		for index := len(written) - 1; index >= 0; index-- {
			item := rollback[written[index]]
			if item.exists {
				_ = writeUpdateFileAtomic(dataDir, item.name, item.data, 0o600)
			} else {
				_ = removeUpdateFile(dataDir, item.name)
			}
		}
	}
	for index, file := range files {
		if err := writeUpdateFileAtomic(dataDir, file.name, file.data, 0o600); err != nil {
			rollbackAll()
			return result, fmt.Errorf("恢复配置 %s 失败：%w", file.name, err)
		}
		written = append(written, index)
		result.RestoredFiles = append(result.RestoredFiles, file.name)
		if file.name == "settings.json" {
			result.RestoredSettings = true
		}
	}
	return result, nil
}

func (s *UpdaterService) RestoreBackup(id string) (UpdateRestoreResult, error) {
	id = strings.TrimSpace(id)
	if err := validateUpdateBackupID(id); err != nil {
		return UpdateRestoreResult{BackupID: id, RestoredFiles: []string{}}, err
	}
	s.storeMu.Lock()
	result, err := restoreUpdateBackupAt(s.updateDataDir(), id)
	s.storeMu.Unlock()
	if err != nil {
		return result, err
	}
	if result.RestoredSettings && s.settings != nil {
		if reloadErr := s.settings.ReloadFromDisk(); reloadErr != nil {
			return result, fmt.Errorf("配置已恢复，但重新加载设置失败：%w", reloadErr)
		}
	}
	return result, nil
}

func (s *UpdaterService) createBackup(fromVersion, toVersion string) (*UpdateBackupSummary, error) {
	s.storeMu.Lock()
	defer s.storeMu.Unlock()
	return createUpdateBackupAt(s.updateDataDir(), fromVersion, toVersion, s.updateNow())
}

func readAllLimited(file *os.File, limit int64) ([]byte, error) {
	if limit < 0 {
		return nil, errors.New("invalid limit")
	}
	data, err := io.ReadAll(io.LimitReader(file, limit+1))
	if err != nil {
		return nil, err
	}
	if int64(len(data)) > limit {
		return nil, errors.New("文件超过大小限制")
	}
	return data, nil
}
