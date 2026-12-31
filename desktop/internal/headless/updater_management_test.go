package headless

import (
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/services"
)

func decodeUpdaterResult(t *testing.T, msg rpcMessage, out any) {
	t.Helper()
	decodeResult(t, msg, out)
}

func writeJSONFile(t *testing.T, path string, value any) {
	t.Helper()
	if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
		t.Fatal(err)
	}
	data, err := json.MarshalIndent(value, "", "  ")
	if err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, data, 0o600); err != nil {
		t.Fatal(err)
	}
}

func writeHeadlessBackup(t *testing.T, dataDir, id string, files map[string][]byte) {
	t.Helper()
	now := time.Now().UTC()
	entries := make([]map[string]any, 0, len(files))
	for name, content := range files {
		backupFile := filepath.Join(dataDir, "updates", "backups", id, "files", name)
		if err := os.MkdirAll(filepath.Dir(backupFile), 0o700); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(backupFile, content, 0o600); err != nil {
			t.Fatal(err)
		}
		sum := sha256.Sum256(content)
		entries = append(entries, map[string]any{
			"name":   name,
			"size":   len(content),
			"sha256": hex.EncodeToString(sum[:]),
		})
	}
	manifest := map[string]any{
		"schema_version": 1,
		"id":             id,
		"created_at":     now,
		"from_version":   "0.1.22",
		"to_version":     "v2.5.8",
		"files":          entries,
	}
	writeJSONFile(t, filepath.Join(dataDir, "updates", "backups", id, "manifest.json"), manifest)
}

func TestUpdaterManagementHandlersInitialAndValidation(t *testing.T) {
	srv, _ := newTestServices(t)
	session := startSession(t, NewServer(srv, nil))
	session.handshake()

	var history services.UpdateHistorySnapshot
	decodeUpdaterResult(t, session.call(2, "updater.history", nil, 0), &history)
	if len(history.Entries) != 0 || history.MaxEntries != 50 {
		t.Fatalf("initial history = %+v", history)
	}
	decodeUpdaterResult(t, session.call(3, "updater.clearHistory", nil, 0), &history)
	if len(history.Entries) != 0 {
		t.Fatalf("clear history = %+v", history)
	}
	var backups services.UpdateBackupSnapshot
	decodeUpdaterResult(t, session.call(4, "updater.backups", nil, 0), &backups)
	if len(backups.Entries) != 0 || backups.MaxEntries != 5 {
		t.Fatalf("initial backups = %+v", backups)
	}
	var partials services.UpdatePartialSnapshot
	decodeUpdaterResult(t, session.call(5, "updater.partials", nil, 0), &partials)
	if len(partials.Entries) != 0 || partials.MaxEntries != 4 {
		t.Fatalf("initial partials = %+v", partials)
	}
	var recovery services.UpdateRecoverySnapshot
	decodeUpdaterResult(t, session.call(6, "updater.recoveryStatus", nil, 0), &recovery)
	if recovery.Present {
		t.Fatalf("initial recovery = %+v", recovery)
	}

	invalidHealth := session.call(7, "updater.healthCheck", map[string]any{
		"release": map[string]any{"tag_name": "invalid"},
	}, 0)
	expectRPCError(t, invalidHealth, CodeServiceError, "service_error")

	expectRPCError(t, session.call(8, "updater.restoreBackup", map[string]any{}, 0), CodeInvalidParams, "invalid_params")
	expectRPCError(t, session.call(9, "updater.deleteBackup", map[string]any{"id": ""}, 0), CodeInvalidParams, "invalid_params")
	expectRPCError(t, session.call(10, "updater.restoreBackup", map[string]any{"id": "missing-backup"}, 0), CodeServiceError, "service_error")
	expectRPCError(t, session.call(11, "updater.deleteBackup", map[string]any{"id": "../escape"}, 0), CodeServiceError, "service_error")
}

func TestUpdaterManagementBackupRestoreAndHistoryHandlers(t *testing.T) {
	srv, dir := newTestServices(t)
	session := startSession(t, NewServer(srv, nil))
	session.handshake()

	settingsData, err := os.ReadFile(filepath.Join(dir, "settings.json"))
	if err != nil {
		t.Fatal(err)
	}
	var backupSettings services.AppSettings
	if err := json.Unmarshal(settingsData, &backupSettings); err != nil {
		t.Fatal(err)
	}
	backupSettings.Language = "zh"
	backupBytes, err := json.MarshalIndent(backupSettings, "", "  ")
	if err != nil {
		t.Fatal(err)
	}
	const backupID = "backup-headless1"
	writeHeadlessBackup(t, dir, backupID, map[string][]byte{"settings.json": backupBytes})

	var list services.UpdateBackupSnapshot
	decodeUpdaterResult(t, session.call(2, "updater.backups", nil, 0), &list)
	if len(list.Entries) != 1 || list.Entries[0].ID != backupID || list.Entries[0].FileCount != 1 || list.Entries[0].Files[0] != "settings.json" {
		t.Fatalf("backups list = %+v", list)
	}

	restoreMsg, events := session.callWithEvents(3, "updater.restoreBackup", map[string]any{"id": backupID}, 0)
	var restored services.UpdateRestoreResult
	decodeUpdaterResult(t, restoreMsg, &restored)
	if restored.BackupID != backupID || !restored.RestoredSettings || len(restored.RestoredFiles) != 1 || restored.RestoredFiles[0] != "settings.json" {
		t.Fatalf("restore result = %+v", restored)
	}
	if got := srv.Settings.Get().Language; got != "zh" {
		t.Fatalf("settings language after restore = %q", got)
	}
	sawSettingsEvent := false
	for _, event := range events {
		if topic, _ := eventTopic(t, event); topic == "settings.changed" {
			sawSettingsEvent = true
		}
	}
	if !sawSettingsEvent {
		if _, ok := waitForOptionalEvent(session, "settings.changed", 500*time.Millisecond); !ok {
			t.Fatalf("restore did not emit settings.changed")
		}
	}

	// History handler sanitizes secrets and clearHistory removes the file.
	writeJSONFile(t, filepath.Join(dir, "updates", "history.json"), map[string]any{
		"schema_version": 1,
		"entries": []map[string]any{{
			"id":            "update-test1",
			"operation":     "download",
			"from_version":  "0.1.22",
			"to_version":    "v2.5.8",
			"started_at":    time.Now().UTC(),
			"stage":         "download",
			"outcome":       "failed",
			"error_summary": "failed Authorization: Bearer secret-token-123 token=secret-token-123",
			"duration_ms":   42,
			"retryable":     true,
			"attempt":       1,
		}},
	})
	var history services.UpdateHistorySnapshot
	decodeUpdaterResult(t, session.call(4, "updater.history", nil, 0), &history)
	if len(history.Entries) != 1 || history.Entries[0].ID != "update-test1" || history.Entries[0].Outcome != "failed" {
		t.Fatalf("history = %+v", history)
	}
	if strings.Contains(history.Entries[0].ErrorSummary, "secret-token-123") ||
		!strings.Contains(history.Entries[0].ErrorSummary, "<redacted>") {
		t.Fatalf("history did not redact secrets: %q", history.Entries[0].ErrorSummary)
	}
	decodeUpdaterResult(t, session.call(5, "updater.clearHistory", nil, 0), &history)
	if len(history.Entries) != 0 {
		t.Fatalf("clearHistory = %+v", history)
	}
	if _, err := os.Stat(filepath.Join(dir, "updates", "history.json")); !os.IsNotExist(err) {
		t.Fatalf("history file after clear: %v", err)
	}

	// Partials and recovery status snapshots.
	writeJSONFile(t, filepath.Join(dir, "updates", "partials", "v2.5.8", "meta.json"), map[string]any{
		"schema_version":   1,
		"tag_name":         "v2.5.8",
		"installer_name":   "LinkPilot-Setup-2.5.8.exe",
		"installer_size":   10,
		"installer_digest": strings.Repeat("a", 64),
		"bytes":            4,
		"prefix_sha256":    strings.Repeat("b", 64),
		"updated_at":       time.Now().UTC(),
	})
	if err := os.WriteFile(filepath.Join(dir, "updates", "partials", "v2.5.8", "package.part"), []byte("part"), 0o600); err != nil {
		t.Fatal(err)
	}
	var partials services.UpdatePartialSnapshot
	decodeUpdaterResult(t, session.call(6, "updater.partials", nil, 0), &partials)
	if len(partials.Entries) != 1 || partials.Entries[0].TagName != "v2.5.8" ||
		partials.Entries[0].Bytes != 4 || partials.Entries[0].Total != 10 {
		t.Fatalf("partials = %+v", partials)
	}

	now := time.Now().UTC()
	writeJSONFile(t, filepath.Join(dir, "updates", "recovery.json"), map[string]any{
		"schema_version": 1,
		"id":             "update-recovery1",
		"recorded_at":    now,
		"from_version":   "0.1.22",
		"to_version":     "v2.5.8",
		"stage":          "install",
		"outcome":        "rolled_back",
		"action":         "restored_backup",
		"backup_id":      backupID,
		"message":        "restored",
		"retryable":      true,
		"attempt":        1,
	})
	var recovery services.UpdateRecoverySnapshot
	decodeUpdaterResult(t, session.call(7, "updater.recoveryStatus", nil, 0), &recovery)
	if !recovery.Present || recovery.State.Action != "restored_backup" || recovery.State.BackupID != backupID {
		t.Fatalf("recovery status = %+v", recovery)
	}

	var deleted map[string]any
	decodeUpdaterResult(t, session.call(8, "updater.deleteBackup", map[string]any{"id": backupID}, 0), &deleted)
	if deleted["ok"] != true {
		t.Fatalf("deleteBackup result = %+v", deleted)
	}
	decodeUpdaterResult(t, session.call(9, "updater.backups", nil, 0), &list)
	if len(list.Entries) != 0 {
		t.Fatalf("backup not deleted: %+v", list)
	}
}

func waitForOptionalEvent(session *testSession, topic string, timeout time.Duration) (json.RawMessage, bool) {
	deadline := time.Now().Add(timeout)
	for {
		remaining := time.Until(deadline)
		if remaining <= 0 {
			return nil, false
		}
		select {
		case msg := <-session.replies:
			if msg.Method != "event" {
				continue
			}
			var params struct {
				Topic string          `json:"topic"`
				Data  json.RawMessage `json:"data"`
			}
			if err := json.Unmarshal(msg.Params, &params); err == nil && params.Topic == topic {
				return params.Data, true
			}
		case <-time.After(remaining):
			return nil, false
		}
	}
}
