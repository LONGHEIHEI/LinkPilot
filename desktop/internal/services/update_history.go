package services

import (
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"sort"
	"strings"
	"time"
)

const updateHistoryRelPath = updateStateDirName + "/" + updateHistoryFileName

type UpdateHistoryEntry struct {
	ID              string    `json:"id"`
	Operation       string    `json:"operation,omitempty"`
	FromVersion     string    `json:"from_version"`
	ToVersion       string    `json:"to_version"`
	StartedAt       time.Time `json:"started_at"`
	FinishedAt      time.Time `json:"finished_at,omitempty"`
	Stage           string    `json:"stage"`
	Outcome         string    `json:"outcome"`
	ErrorSummary    string    `json:"error_summary,omitempty"`
	DurationMS      int64     `json:"duration_ms"`
	InstallerName   string    `json:"installer_name,omitempty"`
	InstallerSize   int64     `json:"installer_size,omitempty"`
	InstallerSHA256 string    `json:"installer_sha256,omitempty"`
	BackupID        string    `json:"backup_id,omitempty"`
	Resumed         bool      `json:"resumed,omitempty"`
	Retryable       bool      `json:"retryable,omitempty"`
	RecoveryAction  string    `json:"recovery_action,omitempty"`
	Attempt         int       `json:"attempt,omitempty"`
}

type UpdateHistorySnapshot struct {
	Entries    []UpdateHistoryEntry `json:"entries"`
	MaxEntries int                  `json:"max_entries"`
}

type updateHistoryDocument struct {
	SchemaVersion int                  `json:"schema_version"`
	Entries       []UpdateHistoryEntry `json:"entries"`
}

func normalizeUpdateOutcome(outcome string) (string, bool) {
	switch outcome {
	case "succeeded", "failed", "installing", "rolled_back", "canceled":
		return outcome, true
	default:
		return "", false
	}
}

func normalizeUpdateHistoryEntry(entry UpdateHistoryEntry) (UpdateHistoryEntry, bool) {
	if strings.TrimSpace(entry.ID) == "" || len(entry.ID) > 128 {
		return UpdateHistoryEntry{}, false
	}
	outcome, ok := normalizeUpdateOutcome(entry.Outcome)
	if !ok {
		return UpdateHistoryEntry{}, false
	}
	entry.Outcome = outcome
	entry.ID = strings.TrimSpace(entry.ID)
	entry.FromVersion = strings.TrimSpace(entry.FromVersion)
	entry.ToVersion = strings.TrimSpace(entry.ToVersion)
	if entry.ToVersion == "" {
		return UpdateHistoryEntry{}, false
	}
	if entry.StartedAt.IsZero() {
		return UpdateHistoryEntry{}, false
	}
	entry.StartedAt = entry.StartedAt.UTC()
	if !entry.FinishedAt.IsZero() {
		entry.FinishedAt = entry.FinishedAt.UTC()
	}
	if entry.DurationMS < 0 {
		entry.DurationMS = 0
	}
	if entry.Attempt < 0 {
		entry.Attempt = 0
	}
	entry.Stage = sanitizeUpdateErrorSummary("", entry.Stage)
	if len([]rune(entry.Stage)) > 64 {
		entry.Stage = string([]rune(entry.Stage)[:64])
	}
	entry.ErrorSummary = sanitizeUpdateErrorSummary("", entry.ErrorSummary)
	entry.RecoveryAction = sanitizeUpdateErrorSummary("", entry.RecoveryAction)
	if len([]rune(entry.RecoveryAction)) > 64 {
		entry.RecoveryAction = string([]rune(entry.RecoveryAction)[:64])
	}
	entry.InstallerName = sanitizeUpdateErrorSummary("", entry.InstallerName)
	if len([]rune(entry.InstallerName)) > 128 {
		entry.InstallerName = string([]rune(entry.InstallerName)[:128])
	}
	if entry.InstallerSHA256 != "" {
		if digest, err := normalizeSHA256(entry.InstallerSHA256); err == nil {
			entry.InstallerSHA256 = digest
		} else {
			entry.InstallerSHA256 = ""
		}
	}
	if entry.BackupID != "" {
		if err := validateUpdateBackupID(entry.BackupID); err != nil {
			entry.BackupID = ""
		}
	}
	return entry, true
}

func sortUpdateHistory(entries []UpdateHistoryEntry) []UpdateHistoryEntry {
	sort.SliceStable(entries, func(i, j int) bool {
		left, right := entries[i], entries[j]
		if !left.StartedAt.Equal(right.StartedAt) {
			return left.StartedAt.After(right.StartedAt)
		}
		if !left.FinishedAt.Equal(right.FinishedAt) {
			return left.FinishedAt.After(right.FinishedAt)
		}
		return left.ID > right.ID
	})
	if len(entries) > updateHistoryLimit {
		entries = entries[:updateHistoryLimit]
	}
	return entries
}

func readUpdateHistoryAt(dataDir string) ([]UpdateHistoryEntry, error) {
	data, err := readUpdateFile(dataDir, updateHistoryRelPath, maxUpdateStateFileSize)
	if errors.Is(err, os.ErrNotExist) {
		return []UpdateHistoryEntry{}, nil
	}
	if err != nil {
		return nil, fmt.Errorf("读取更新历史失败：%w", err)
	}
	var document updateHistoryDocument
	decoder := json.NewDecoder(strings.NewReader(string(data)))
	decoder.DisallowUnknownFields()
	if err := decoder.Decode(&document); err != nil {
		return nil, errors.New("更新历史记录格式无效")
	}
	if err := ensureJSONEOF(decoder); err != nil {
		return nil, errors.New("更新历史记录包含多余内容")
	}
	if document.SchemaVersion != updateSchemaVersion {
		return nil, errors.New("更新历史记录版本不受支持")
	}
	entries := make([]UpdateHistoryEntry, 0, len(document.Entries))
	seen := make(map[string]struct{}, len(document.Entries))
	for _, raw := range document.Entries {
		entry, ok := normalizeUpdateHistoryEntry(raw)
		if !ok {
			continue
		}
		if _, duplicate := seen[entry.ID]; duplicate {
			continue
		}
		seen[entry.ID] = struct{}{}
		entries = append(entries, entry)
	}
	entries = sortUpdateHistory(entries)
	return entries, nil
}

func writeUpdateHistoryAt(dataDir string, entries []UpdateHistoryEntry) error {
	normalized := make([]UpdateHistoryEntry, 0, len(entries))
	for _, entry := range entries {
		if entry, ok := normalizeUpdateHistoryEntry(entry); ok {
			normalized = append(normalized, entry)
		}
	}
	normalized = sortUpdateHistory(normalized)
	document := updateHistoryDocument{SchemaVersion: updateSchemaVersion, Entries: normalized}
	payload, err := json.MarshalIndent(document, "", "  ")
	if err != nil {
		return fmt.Errorf("编码更新历史失败：%w", err)
	}
	if len(payload) > maxUpdateStateFileSize {
		return errors.New("更新历史记录超过大小限制")
	}
	return writeUpdateFileAtomic(dataDir, updateHistoryRelPath, payload, 0o600)
}

// loadUpdateHistoryForWrite quarantines a corrupt history file before a new
// write so one bad file cannot permanently block update bookkeeping.
func loadUpdateHistoryForWrite(dataDir string) []UpdateHistoryEntry {
	entries, err := readUpdateHistoryAt(dataDir)
	if err != nil {
		quarantineUpdateFile(dataDir, updateHistoryRelPath)
		return []UpdateHistoryEntry{}
	}
	return entries
}

func appendUpdateHistoryAt(dataDir string, entry UpdateHistoryEntry) error {
	entry, ok := normalizeUpdateHistoryEntry(entry)
	if !ok {
		return errors.New("更新历史条目无效")
	}
	entries := loadUpdateHistoryForWrite(dataDir)
	filtered := entries[:0]
	for _, existing := range entries {
		if existing.ID != entry.ID {
			filtered = append(filtered, existing)
		}
	}
	entries = append(filtered, entry)
	return writeUpdateHistoryAt(dataDir, entries)
}

func upsertUpdateHistoryAt(dataDir string, entry UpdateHistoryEntry) error {
	entry, ok := normalizeUpdateHistoryEntry(entry)
	if !ok {
		return errors.New("更新历史条目无效")
	}
	entries := loadUpdateHistoryForWrite(dataDir)
	replaced := false
	for index := range entries {
		if entries[index].ID == entry.ID {
			entries[index] = entry
			replaced = true
			break
		}
	}
	if !replaced {
		entries = append(entries, entry)
	}
	return writeUpdateHistoryAt(dataDir, entries)
}

func updateHistoryEntryAt(dataDir, id string, patch func(*UpdateHistoryEntry)) (bool, error) {
	entries := loadUpdateHistoryForWrite(dataDir)
	for index := range entries {
		if entries[index].ID != id {
			continue
		}
		patch(&entries[index])
		if entry, ok := normalizeUpdateHistoryEntry(entries[index]); ok {
			entries[index] = entry
		}
		if err := writeUpdateHistoryAt(dataDir, entries); err != nil {
			return false, err
		}
		return true, nil
	}
	return false, nil
}

func sameUpdateVersion(left, right string) bool {
	left, right = strings.TrimSpace(left), strings.TrimSpace(right)
	if left == "" || right == "" {
		return false
	}
	if sameVersion(left, right) {
		return true
	}
	return strings.EqualFold(normalizeTagName(left), normalizeTagName(right))
}

func failedUpdateAttemptsAt(dataDir, toVersion string) int {
	entries, err := readUpdateHistoryAt(dataDir)
	if err != nil {
		entries = loadUpdateHistoryForWrite(dataDir)
	}
	attempts := 0
	for _, entry := range entries {
		if !sameUpdateVersion(entry.ToVersion, toVersion) {
			continue
		}
		if entry.Outcome == "failed" || entry.Outcome == "rolled_back" {
			attempts++
		}
	}
	return attempts
}

func (s *UpdaterService) History() (UpdateHistorySnapshot, error) {
	empty := UpdateHistorySnapshot{Entries: []UpdateHistoryEntry{}, MaxEntries: updateHistoryLimit}
	s.storeMu.Lock()
	defer s.storeMu.Unlock()
	dataDir := s.updateDataDir()
	entries, err := readUpdateHistoryAt(dataDir)
	if err != nil {
		// A corrupt history file is quarantined and reported as empty instead
		// of permanently breaking the history view.
		quarantineUpdateFile(dataDir, updateHistoryRelPath)
		return empty, nil
	}
	return UpdateHistorySnapshot{Entries: entries, MaxEntries: updateHistoryLimit}, nil
}

func (s *UpdaterService) ClearHistory() (UpdateHistorySnapshot, error) {
	s.storeMu.Lock()
	defer s.storeMu.Unlock()
	if err := removeUpdateFile(s.updateDataDir(), updateHistoryRelPath); err != nil {
		return UpdateHistorySnapshot{Entries: []UpdateHistoryEntry{}, MaxEntries: updateHistoryLimit},
			fmt.Errorf("清空更新历史失败：%w", err)
	}
	return UpdateHistorySnapshot{Entries: []UpdateHistoryEntry{}, MaxEntries: updateHistoryLimit}, nil
}

func (s *UpdaterService) appendHistoryEntry(entry UpdateHistoryEntry) error {
	s.storeMu.Lock()
	defer s.storeMu.Unlock()
	return appendUpdateHistoryAt(s.updateDataDir(), entry)
}

func (s *UpdaterService) upsertHistoryEntry(entry UpdateHistoryEntry) error {
	s.storeMu.Lock()
	defer s.storeMu.Unlock()
	return upsertUpdateHistoryAt(s.updateDataDir(), entry)
}

func (s *UpdaterService) updateHistoryEntry(id string, patch func(*UpdateHistoryEntry)) (bool, error) {
	s.storeMu.Lock()
	defer s.storeMu.Unlock()
	return updateHistoryEntryAt(s.updateDataDir(), id, patch)
}
