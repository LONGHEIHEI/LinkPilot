package services

import (
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"strings"
	"time"
)

const (
	updatePendingRelPath  = updateStateDirName + "/" + updatePendingFileName
	updateRecoveryRelPath = updateStateDirName + "/" + updateRecoveryName
)

type UpdatePendingJournal struct {
	SchemaVersion   int       `json:"schema_version"`
	ID              string    `json:"id"`
	HistoryID       string    `json:"history_id"`
	CreatedAt       time.Time `json:"created_at"`
	FromVersion     string    `json:"from_version"`
	ToVersion       string    `json:"to_version"`
	InstallerPath   string    `json:"installer_path"`
	InstallerName   string    `json:"installer_name"`
	InstallerSize   int64     `json:"installer_size,omitempty"`
	InstallerSHA256 string    `json:"installer_sha256,omitempty"`
	BackupID        string    `json:"backup_id,omitempty"`
	Attempt         int       `json:"attempt,omitempty"`
}

type UpdateRecoveryState struct {
	SchemaVersion int       `json:"schema_version"`
	ID            string    `json:"id"`
	RecordedAt    time.Time `json:"recorded_at"`
	FromVersion   string    `json:"from_version"`
	ToVersion     string    `json:"to_version"`
	Stage         string    `json:"stage"`
	Outcome       string    `json:"outcome"`
	Action        string    `json:"action"`
	BackupID      string    `json:"backup_id,omitempty"`
	Message       string    `json:"message"`
	Retryable     bool      `json:"retryable"`
	Blocked       bool      `json:"blocked,omitempty"`
	Attempt       int       `json:"attempt,omitempty"`
}

type UpdateRecoverySnapshot struct {
	Present bool                `json:"present"`
	State   UpdateRecoveryState `json:"state"`
}

func normalizePendingJournal(journal UpdatePendingJournal) (UpdatePendingJournal, error) {
	if journal.SchemaVersion != updateSchemaVersion {
		return journal, errors.New("更新待处理记录版本不受支持")
	}
	journal.ID = strings.TrimSpace(journal.ID)
	journal.HistoryID = strings.TrimSpace(journal.HistoryID)
	journal.FromVersion = strings.TrimSpace(journal.FromVersion)
	journal.ToVersion = strings.TrimSpace(journal.ToVersion)
	journal.InstallerPath = strings.TrimSpace(journal.InstallerPath)
	journal.InstallerName = strings.TrimSpace(journal.InstallerName)
	if journal.ID == "" || journal.HistoryID == "" || journal.CreatedAt.IsZero() ||
		journal.FromVersion == "" || journal.ToVersion == "" ||
		journal.InstallerPath == "" || journal.InstallerName == "" {
		return journal, errors.New("更新待处理记录内容无效")
	}
	if journal.BackupID != "" {
		if err := validateUpdateBackupID(journal.BackupID); err != nil {
			return journal, err
		}
	}
	if journal.InstallerSHA256 != "" {
		digest, err := normalizeSHA256(journal.InstallerSHA256)
		if err != nil {
			return journal, errors.New("更新待处理记录缺少有效的 SHA-256")
		}
		journal.InstallerSHA256 = digest
	}
	if journal.Attempt < 0 {
		journal.Attempt = 0
	}
	journal.CreatedAt = journal.CreatedAt.UTC()
	return journal, nil
}

func readPendingAt(dataDir string) (*UpdatePendingJournal, error) {
	data, err := readUpdateFile(dataDir, updatePendingRelPath, maxUpdateStateFileSize)
	if errors.Is(err, os.ErrNotExist) {
		return nil, nil
	}
	if err != nil {
		return nil, fmt.Errorf("读取更新待处理记录失败：%w", err)
	}
	var journal UpdatePendingJournal
	decoder := json.NewDecoder(strings.NewReader(string(data)))
	decoder.DisallowUnknownFields()
	if err := decoder.Decode(&journal); err != nil {
		quarantineUpdateFile(dataDir, updatePendingRelPath)
		return nil, errors.New("更新待处理记录格式无效")
	}
	if err := ensureJSONEOF(decoder); err != nil {
		quarantineUpdateFile(dataDir, updatePendingRelPath)
		return nil, errors.New("更新待处理记录包含多余内容")
	}
	journal, err = normalizePendingJournal(journal)
	if err != nil {
		quarantineUpdateFile(dataDir, updatePendingRelPath)
		return nil, err
	}
	return &journal, nil
}

func writePendingAt(dataDir string, journal UpdatePendingJournal) error {
	normalized, err := normalizePendingJournal(journal)
	if err != nil {
		return err
	}
	return writeUpdateJSON(dataDir, updatePendingRelPath, normalized)
}

func clearPendingAt(dataDir string) error {
	return removeUpdateFile(dataDir, updatePendingRelPath)
}

func normalizeRecoveryState(state UpdateRecoveryState) (UpdateRecoveryState, error) {
	if state.SchemaVersion != updateSchemaVersion {
		return state, errors.New("更新恢复记录版本不受支持")
	}
	outcome, ok := normalizeUpdateOutcome(state.Outcome)
	if !ok || outcome == "installing" || outcome == "canceled" {
		return state, errors.New("更新恢复记录结果无效")
	}
	state.Outcome = outcome
	state.ID = strings.TrimSpace(state.ID)
	state.FromVersion = strings.TrimSpace(state.FromVersion)
	state.ToVersion = strings.TrimSpace(state.ToVersion)
	state.Stage = sanitizeUpdateErrorSummary("", state.Stage)
	if len([]rune(state.Stage)) > 64 {
		state.Stage = string([]rune(state.Stage)[:64])
	}
	state.Action = sanitizeUpdateErrorSummary("", state.Action)
	if len([]rune(state.Action)) > 64 {
		state.Action = string([]rune(state.Action)[:64])
	}
	state.Message = sanitizeUpdateErrorSummary("", state.Message)
	if state.ID == "" || state.RecordedAt.IsZero() || state.ToVersion == "" || state.Action == "" {
		return state, errors.New("更新恢复记录内容无效")
	}
	if state.BackupID != "" {
		if err := validateUpdateBackupID(state.BackupID); err != nil {
			state.BackupID = ""
		}
	}
	state.RecordedAt = state.RecordedAt.UTC()
	if state.Attempt < 0 {
		state.Attempt = 0
	}
	return state, nil
}

func writeRecoveryStateAt(dataDir string, state UpdateRecoveryState) error {
	normalized, err := normalizeRecoveryState(state)
	if err != nil {
		return err
	}
	return writeUpdateJSON(dataDir, updateRecoveryRelPath, normalized)
}

func readRecoveryStateAt(dataDir string) (UpdateRecoveryState, bool) {
	data, err := readUpdateFile(dataDir, updateRecoveryRelPath, maxUpdateStateFileSize)
	if errors.Is(err, os.ErrNotExist) {
		return UpdateRecoveryState{}, false
	}
	if err != nil {
		quarantineUpdateFile(dataDir, updateRecoveryRelPath)
		return UpdateRecoveryState{}, false
	}
	var state UpdateRecoveryState
	decoder := json.NewDecoder(strings.NewReader(string(data)))
	decoder.DisallowUnknownFields()
	if err := decoder.Decode(&state); err != nil || ensureJSONEOF(decoder) != nil {
		quarantineUpdateFile(dataDir, updateRecoveryRelPath)
		return UpdateRecoveryState{}, false
	}
	normalized, err := normalizeRecoveryState(state)
	if err != nil {
		quarantineUpdateFile(dataDir, updateRecoveryRelPath)
		return UpdateRecoveryState{}, false
	}
	return normalized, true
}

func clearRecoveryStateAt(dataDir string) error {
	return removeUpdateFile(dataDir, updateRecoveryRelPath)
}

func (s *UpdaterService) RecoveryStatus() (UpdateRecoverySnapshot, error) {
	s.storeMu.Lock()
	defer s.storeMu.Unlock()
	state, present := readRecoveryStateAt(s.updateDataDir())
	if !present {
		return UpdateRecoverySnapshot{Present: false}, nil
	}
	return UpdateRecoverySnapshot{Present: true, State: state}, nil
}

func recoveryRetryMetadata(attempt int) (retryable, blocked bool) {
	if attempt <= 0 {
		attempt = 1
	}
	return attempt < updateMaxAttempts, attempt >= updateMaxAttempts
}

// resolveFailedUpdateAt records an interrupted or failed install, restores the
// pre-update config backup when safe and available, updates history, writes
// the recovery notice and clears the pending journal.
func resolveFailedUpdateAt(
	dataDir string,
	pending *UpdatePendingJournal,
	stage string,
	cause error,
	now time.Time,
	restoreBackup bool,
) UpdateRecoveryState {
	causeSummary := sanitizeUpdateErrorSummary(dataDir, errorSummary(cause))
	attempt := pending.Attempt
	if attempt <= 0 {
		attempt = failedUpdateAttemptsAt(dataDir, pending.ToVersion) + 1
	}
	retryable, blocked := recoveryRetryMetadata(attempt)
	outcome := "failed"
	action := "no_backup"
	restored := false
	message := causeSummary
	if message == "" {
		message = "更新未完成"
	}
	if restoreBackup && pending.BackupID != "" {
		restoreResult, restoreErr := restoreUpdateBackupAt(dataDir, pending.BackupID)
		if restoreErr != nil {
			action = "restore_failed"
			message = "更新未完成，且恢复更新前配置失败，请检查配置备份：" + sanitizeUpdateErrorSummary(dataDir, restoreErr.Error())
		} else if len(restoreResult.RestoredFiles) > 0 {
			restored = true
			outcome = "rolled_back"
			action = "restored_backup"
			message = "更新未完成，已自动恢复更新前的配置"
			if causeSummary != "" {
				message += "：" + causeSummary
			}
		} else {
			action = "no_backup"
		}
	}
	if blocked {
		message += "；该版本已多次更新失败，已暂停自动重试，请手动下载安装包完成更新"
	}
	state := UpdateRecoveryState{
		SchemaVersion: updateSchemaVersion,
		ID:            pending.HistoryID,
		RecordedAt:    now.UTC(),
		FromVersion:   pending.FromVersion,
		ToVersion:     pending.ToVersion,
		Stage:         stage,
		Outcome:       outcome,
		Action:        action,
		BackupID:      pending.BackupID,
		Message:       sanitizeUpdateErrorSummary(dataDir, message),
		Retryable:     retryable,
		Blocked:       blocked,
		Attempt:       attempt,
	}
	finishedAt := now.UTC()
	updated, _ := updateHistoryEntryAt(dataDir, pending.HistoryID, func(entry *UpdateHistoryEntry) {
		entry.Outcome = outcome
		entry.Stage = stage
		entry.FinishedAt = finishedAt
		entry.ErrorSummary = causeSummary
		entry.RecoveryAction = action
		entry.Retryable = retryable
		if entry.DurationMS == 0 && !entry.StartedAt.IsZero() {
			if duration := finishedAt.Sub(entry.StartedAt); duration > 0 {
				entry.DurationMS = duration.Milliseconds()
			}
		}
		if entry.Attempt == 0 {
			entry.Attempt = attempt
		}
	})
	if !updated {
		_ = appendUpdateHistoryAt(dataDir, UpdateHistoryEntry{
			ID:              pending.HistoryID,
			Operation:       "install",
			FromVersion:     pending.FromVersion,
			ToVersion:       pending.ToVersion,
			StartedAt:       pending.CreatedAt,
			FinishedAt:      finishedAt,
			Stage:           stage,
			Outcome:         outcome,
			ErrorSummary:    causeSummary,
			DurationMS:      maxInt64(0, finishedAt.Sub(pending.CreatedAt).Milliseconds()),
			InstallerName:   pending.InstallerName,
			InstallerSize:   pending.InstallerSize,
			InstallerSHA256: pending.InstallerSHA256,
			BackupID:        pending.BackupID,
			Retryable:       retryable,
			RecoveryAction:  action,
			Attempt:         attempt,
		})
	}
	_ = writeRecoveryStateAt(dataDir, state)
	_ = clearPendingAt(dataDir)
	_ = restored
	return state
}

func resolveRelaunchFailureAt(
	dataDir string,
	pending *UpdatePendingJournal,
	cause error,
	now time.Time,
) UpdateRecoveryState {
	causeSummary := sanitizeUpdateErrorSummary(dataDir, errorSummary(cause))
	attempt := pending.Attempt
	if attempt <= 0 {
		attempt = 1
	}
	message := "更新已安装，但自动重启失败，请手动启动 LinkPilot"
	if causeSummary != "" {
		message += "：" + causeSummary
	}
	state := UpdateRecoveryState{
		SchemaVersion: updateSchemaVersion,
		ID:            pending.HistoryID,
		RecordedAt:    now.UTC(),
		FromVersion:   pending.FromVersion,
		ToVersion:     pending.ToVersion,
		Stage:         "relaunch",
		Outcome:       "failed",
		Action:        "manual_relaunch",
		BackupID:      pending.BackupID,
		Message:       sanitizeUpdateErrorSummary(dataDir, message),
		Retryable:     false,
		Attempt:       attempt,
	}
	finishedAt := now.UTC()
	updated, _ := updateHistoryEntryAt(dataDir, pending.HistoryID, func(entry *UpdateHistoryEntry) {
		entry.Outcome = "failed"
		entry.Stage = "relaunch"
		entry.FinishedAt = finishedAt
		entry.ErrorSummary = sanitizeUpdateErrorSummary(dataDir, message)
		entry.RecoveryAction = "manual_relaunch"
		entry.Retryable = false
		if entry.DurationMS == 0 && !entry.StartedAt.IsZero() {
			if duration := finishedAt.Sub(entry.StartedAt); duration > 0 {
				entry.DurationMS = duration.Milliseconds()
			}
		}
		if entry.Attempt == 0 {
			entry.Attempt = attempt
		}
	})
	if !updated {
		_ = appendUpdateHistoryAt(dataDir, UpdateHistoryEntry{
			ID:              pending.HistoryID,
			Operation:       "install",
			FromVersion:     pending.FromVersion,
			ToVersion:       pending.ToVersion,
			StartedAt:       pending.CreatedAt,
			FinishedAt:      finishedAt,
			Stage:           "relaunch",
			Outcome:         "failed",
			ErrorSummary:    sanitizeUpdateErrorSummary(dataDir, message),
			DurationMS:      maxInt64(0, finishedAt.Sub(pending.CreatedAt).Milliseconds()),
			InstallerName:   pending.InstallerName,
			InstallerSize:   pending.InstallerSize,
			InstallerSHA256: pending.InstallerSHA256,
			BackupID:        pending.BackupID,
			Retryable:       false,
			RecoveryAction:  "manual_relaunch",
			Attempt:         attempt,
		})
	}
	_ = writeRecoveryStateAt(dataDir, state)
	_ = clearPendingAt(dataDir)
	return state
}

func completeUpdateSuccessAt(dataDir string, pending *UpdatePendingJournal, now time.Time) {
	if pending == nil {
		return
	}
	finishedAt := now.UTC()
	updated, _ := updateHistoryEntryAt(dataDir, pending.HistoryID, func(entry *UpdateHistoryEntry) {
		entry.Outcome = "succeeded"
		entry.Stage = "complete"
		entry.FinishedAt = finishedAt
		entry.ErrorSummary = ""
		entry.RecoveryAction = "relaunched"
		entry.Retryable = false
		if entry.DurationMS == 0 && !entry.StartedAt.IsZero() {
			if duration := finishedAt.Sub(entry.StartedAt); duration > 0 {
				entry.DurationMS = duration.Milliseconds()
			}
		}
		if entry.Attempt == 0 {
			entry.Attempt = pending.Attempt
		}
	})
	if !updated {
		_ = appendUpdateHistoryAt(dataDir, UpdateHistoryEntry{
			ID:              pending.HistoryID,
			Operation:       "install",
			FromVersion:     pending.FromVersion,
			ToVersion:       pending.ToVersion,
			StartedAt:       pending.CreatedAt,
			FinishedAt:      finishedAt,
			Stage:           "complete",
			Outcome:         "succeeded",
			DurationMS:      maxInt64(0, finishedAt.Sub(pending.CreatedAt).Milliseconds()),
			InstallerName:   pending.InstallerName,
			InstallerSize:   pending.InstallerSize,
			InstallerSHA256: pending.InstallerSHA256,
			BackupID:        pending.BackupID,
			RecoveryAction:  "relaunched",
			Attempt:         pending.Attempt,
		})
	}
	_ = clearPendingAt(dataDir)
	_ = clearRecoveryStateAt(dataDir)
}

func errorSummary(err error) string {
	if err == nil {
		return ""
	}
	return err.Error()
}

func maxInt64(left, right int64) int64 {
	if left > right {
		return left
	}
	return right
}

// RecoverPendingUpdate is called at application startup. A pending journal
// means the previous update process was interrupted; it records the failure,
// restores the pre-update config backup when available and clears the journal
// so restarting cannot loop through the same update.
func (s *UpdaterService) RecoverPendingUpdate() (UpdateRecoverySnapshot, error) {
	dataDir := s.updateDataDir()
	pending, err := readPendingAt(dataDir)
	if err != nil {
		return UpdateRecoverySnapshot{Present: false}, err
	}
	if pending == nil {
		return s.RecoveryStatus()
	}
	s.storeMu.Lock()
	state := resolveFailedUpdateAt(
		dataDir,
		pending,
		"install_interrupted",
		errors.New("更新过程被中断，应用已重新启动"),
		s.updateNow(),
		true,
	)
	s.storeMu.Unlock()
	if s.settings != nil && state.Outcome == "rolled_back" && state.Action == "restored_backup" {
		if reloadErr := s.settings.ReloadFromDisk(); reloadErr != nil {
			// The configuration files were restored; the user can restart the
			// application if reloading the live snapshot failed.
			_ = reloadErr
		}
	}
	return UpdateRecoverySnapshot{Present: true, State: state}, nil
}
