package services

import (
	"crypto/rand"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"sync"
	"time"
	"unicode"
)

const (
	updateSchemaVersion = 1

	// Bounded update bookkeeping. History and backups stay small so update
	// state never grows without limit in the user data directory.
	updateHistoryLimit     = 50
	updateBackupLimit      = 5
	updatePartialLimit     = 4
	updatePartialMaxAge    = 7 * 24 * time.Hour
	updateMaxAttempts      = 3
	updateErrorSummaryMax  = 320
	maxUpdateStateFileSize = 4 << 20
	maxUpdateBackupFile    = 4 << 20
	maxUpdateBackupTotal   = 16 << 20
)

var updateIDFallbackMu sync.Mutex

var (
	updateSecretAssignmentPattern = regexp.MustCompile(`(?i)\b(token|access_token|refresh_token|id_token|api[_-]?key|secret|password|passwd|authorization|proxy-authorization)\b\s*[:=]\s*[^\s,;]+`)
	updateSecretQueryPattern      = regexp.MustCompile(`(?i)([?&](?:token|access_token|key|signature|sig|secret|password)=)[^&\s]+`)
	updateBearerPattern           = regexp.MustCompile(`(?i)\bBearer\s+[A-Za-z0-9._~+/=-]+`)
)

func redactUpdateSecrets(message string) string {
	message = updateSecretQueryPattern.ReplaceAllString(message, "${1}<redacted>")
	message = updateBearerPattern.ReplaceAllString(message, "Bearer <redacted>")
	message = updateSecretAssignmentPattern.ReplaceAllString(message, "${1}=<redacted>")
	return message
}

func (s *UpdaterService) updateDataDir() string {
	if s != nil && strings.TrimSpace(s.dataDir) != "" {
		return s.dataDir
	}
	return DataDirectory()
}

// updateNow returns UTC time from the injected clock so tests stay
// deterministic.
func (s *UpdaterService) updateNow() time.Time {
	if s != nil && s.now != nil {
		return s.now().UTC()
	}
	return time.Now().UTC()
}

func newUpdateID(prefix string, now time.Time) string {
	random := make([]byte, 4)
	if _, err := rand.Read(random); err != nil {
		updateIDFallbackMu.Lock()
		fallback := fmt.Sprintf("%d", time.Now().UnixNano())
		updateIDFallbackMu.Unlock()
		return prefix + "-" + now.UTC().Format("20060102T150405.000000000Z") + "-" + fallback
	}
	return prefix + "-" + now.UTC().Format("20060102T150405.000000000Z") + "-" + hex.EncodeToString(random)
}

// sanitizeUpdateErrorSummary removes data-directory, home and temp prefixes and
// collapses control characters before an error is persisted or shown in the
// update history. Tokens and user paths must not survive in history entries.
func sanitizeUpdateErrorSummary(dataDir, message string) string {
	trimmed := strings.TrimSpace(message)
	if trimmed == "" {
		return ""
	}
	replacements := make([]struct{ root, label string }, 0, 4)
	addRoot := func(root, label string) {
		if root = strings.TrimSpace(root); len(root) > 2 {
			replacements = append(replacements, struct{ root, label string }{root, label})
		}
	}
	addRoot(dataDir, "<data>")
	addRoot(DataDirectory(), "<data>")
	if home, err := os.UserHomeDir(); err == nil {
		addRoot(home, "<home>")
	}
	addRoot(os.TempDir(), "<temp>")
	// Longest roots first so a temp directory below the home directory is not
	// partially replaced by the shorter home prefix.
	for i := 1; i < len(replacements); i++ {
		for j := i; j > 0 && len(replacements[j].root) > len(replacements[j-1].root); j-- {
			replacements[j], replacements[j-1] = replacements[j-1], replacements[j]
		}
	}
	for _, replacement := range replacements {
		trimmed = strings.ReplaceAll(trimmed, replacement.root, replacement.label)
		if escaped := strings.ReplaceAll(replacement.root, `\`, `\\`); escaped != replacement.root {
			trimmed = strings.ReplaceAll(trimmed, escaped, replacement.label)
		}
	}
	trimmed = strings.Map(func(r rune) rune {
		switch {
		case r == '\n' || r == '\r' || r == '\t':
			return ' '
		case unicode.IsControl(r):
			return -1
		default:
			return r
		}
	}, trimmed)
	trimmed = redactUpdateSecrets(trimmed)
	trimmed = strings.Join(strings.Fields(trimmed), " ")
	runes := []rune(trimmed)
	if len(runes) > updateErrorSummaryMax {
		trimmed = string(runes[:updateErrorSummaryMax]) + "…"
	}
	return trimmed
}

// writeUpdateFileAtomic writes rel below dataDir after verifying every path
// component. The temporary sibling is created exclusively so a pre-existing
// reparse point or symlink cannot redirect the write.
func writeUpdateFileAtomic(dataDir, rel string, data []byte, permission os.FileMode) error {
	path, err := secureUpdatePath(dataDir, rel, true)
	if err != nil {
		return err
	}
	temp := path + ".tmp"
	if info, statErr := os.Lstat(temp); statErr == nil {
		if link, linkErr := pathHasReparsePoint(temp); linkErr != nil {
			return linkErr
		} else if link || !info.Mode().IsRegular() {
			return errors.New("更新临时文件路径不安全")
		}
		if err := os.Remove(temp); err != nil {
			return fmt.Errorf("清理更新临时文件失败：%w", err)
		}
	} else if !errors.Is(statErr, os.ErrNotExist) {
		return statErr
	}
	file, err := os.OpenFile(temp, os.O_CREATE|os.O_EXCL|os.O_WRONLY, permission)
	if err != nil {
		return fmt.Errorf("创建更新状态文件失败：%w", err)
	}
	committed := false
	closed := false
	defer func() {
		if !closed {
			_ = file.Close()
		}
		if !committed {
			_ = os.Remove(temp)
		}
	}()
	if _, err := file.Write(data); err != nil {
		return fmt.Errorf("写入更新状态文件失败：%w", err)
	}
	if err := file.Sync(); err != nil {
		return fmt.Errorf("同步更新状态文件失败：%w", err)
	}
	if err := file.Close(); err != nil {
		return fmt.Errorf("关闭更新状态文件失败：%w", err)
	}
	closed = true
	if err := os.Rename(temp, path); err != nil {
		return fmt.Errorf("提交更新状态文件失败：%w", err)
	}
	committed = true
	return nil
}

func writeUpdateJSON(dataDir, rel string, value any) error {
	data, err := json.MarshalIndent(value, "", "  ")
	if err != nil {
		return fmt.Errorf("编码更新状态失败：%w", err)
	}
	return writeUpdateFileAtomic(dataDir, rel, data, 0o600)
}

func readUpdateFile(dataDir, rel string, maxBytes int64) ([]byte, error) {
	path, err := secureUpdatePath(dataDir, rel, false)
	if err != nil {
		return nil, err
	}
	info, err := os.Lstat(path)
	if err != nil {
		return nil, err
	}
	if link, linkErr := pathHasReparsePoint(path); linkErr != nil {
		return nil, linkErr
	} else if link {
		return nil, errors.New("更新状态文件不能是链接或联接")
	}
	if !info.Mode().IsRegular() {
		return nil, errors.New("更新状态文件不是常规文件")
	}
	if maxBytes > 0 && info.Size() > maxBytes {
		return nil, errors.New("更新状态文件超过大小限制")
	}
	file, err := os.Open(path)
	if err != nil {
		return nil, err
	}
	defer file.Close()
	if maxBytes <= 0 {
		maxBytes = maxUpdateStateFileSize
	}
	data, err := io.ReadAll(io.LimitReader(file, maxBytes+1))
	if err != nil {
		return nil, err
	}
	if int64(len(data)) > maxBytes {
		return nil, errors.New("更新状态文件超过大小限制")
	}
	return data, nil
}

func removeUpdateFile(dataDir, rel string) error {
	path, err := secureUpdatePath(dataDir, rel, false)
	if errors.Is(err, os.ErrNotExist) {
		return nil
	}
	if err != nil {
		return err
	}
	if err := os.Remove(path); err != nil && !errors.Is(err, os.ErrNotExist) {
		return err
	}
	return nil
}

// quarantineUpdateFile moves a corrupt state file aside inside updates/ so the
// next write starts clean while preserving diagnostics for manual inspection.
func quarantineUpdateFile(dataDir, rel string) {
	path, err := secureUpdatePath(dataDir, rel, false)
	if err != nil {
		return
	}
	if _, err := os.Lstat(path); err != nil {
		return
	}
	parts, err := validateUpdateRelPath(rel)
	if err != nil || len(parts) == 0 {
		return
	}
	name := parts[len(parts)-1]
	dir := filepath.Dir(rel)
	quarantinedName := fmt.Sprintf("%s.corrupt-%d", name, time.Now().UTC().UnixNano())
	quarantinedRel := quarantinedName
	if dir != "." && dir != "" {
		quarantinedRel = filepath.ToSlash(filepath.Join(dir, quarantinedName))
	}
	target, err := secureUpdatePath(dataDir, quarantinedRel, false)
	if err != nil {
		_ = os.Remove(path)
		return
	}
	if err := os.Rename(path, target); err != nil {
		_ = os.Remove(path)
	}
}

func decodeUpdateJSON(data []byte, out any) error {
	decoder := json.NewDecoder(strings.NewReader(string(data)))
	decoder.DisallowUnknownFields()
	if err := decoder.Decode(out); err != nil {
		return err
	}
	if err := ensureJSONEOF(decoder); err != nil {
		return err
	}
	return nil
}
