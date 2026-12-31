package services

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"hash"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"time"
)

type UpdatePartialSummary struct {
	TagName       string    `json:"tag_name"`
	InstallerName string    `json:"installer_name"`
	Bytes         int64     `json:"bytes"`
	Total         int64     `json:"total"`
	UpdatedAt     time.Time `json:"updated_at"`
}

type UpdatePartialSnapshot struct {
	Entries    []UpdatePartialSummary `json:"entries"`
	MaxEntries int                    `json:"max_entries"`
}

type UpdateDownloadResult struct {
	Path        string `json:"path"`
	Resumed     bool   `json:"resumed,omitempty"`
	FromPartial bool   `json:"from_partial,omitempty"`
	Size        int64  `json:"size"`
	SHA256      string `json:"sha256,omitempty"`
}

type DownloadOptions struct {
	SkipHealthCheck bool `json:"skip_health_check,omitempty"`
	Restart         bool `json:"restart,omitempty"`
}

type updatePartialMeta struct {
	SchemaVersion   int       `json:"schema_version"`
	TagName         string    `json:"tag_name"`
	InstallerName   string    `json:"installer_name"`
	InstallerSize   int64     `json:"installer_size"`
	InstallerDigest string    `json:"installer_digest"`
	Bytes           int64     `json:"bytes"`
	PrefixSHA256    string    `json:"prefix_sha256"`
	UpdatedAt       time.Time `json:"updated_at"`
}

type partialResumeState struct {
	offset int64
	hasher hash.Hash
}

func partialDirRel(tag string) string {
	return updateStateDirName + "/" + updatePartialDirName + "/" + tag
}

func partialDataRel(tag string) string {
	return partialDirRel(tag) + "/" + updatePartialFileName
}

func partialMetaRel(tag string) string {
	return partialDirRel(tag) + "/" + updatePartialMetaName
}

func validPartialTag(tag string) bool {
	return tag != "" && updateSafeComponentPattern.MatchString(tag)
}

func partialMetaMatches(meta updatePartialMeta, release ReleaseInfo, tag, expectedDigest string) bool {
	if meta.SchemaVersion != updateSchemaVersion || meta.TagName != tag ||
		meta.InstallerName != release.InstallerName ||
		meta.InstallerSize != release.InstallerSize ||
		meta.InstallerDigest != expectedDigest ||
		meta.Bytes <= 0 || meta.Bytes > release.InstallerSize {
		return false
	}
	if _, err := normalizeSHA256(meta.PrefixSHA256); err != nil {
		return false
	}
	return true
}

func (s *UpdaterService) removePartial(tag string) error {
	if !validPartialTag(tag) {
		return nil
	}
	s.storeMu.Lock()
	defer s.storeMu.Unlock()
	return removeUpdateTree(s.updateDataDir(), partialDirRel(tag))
}

func (s *UpdaterService) savePartialMeta(release ReleaseInfo, tag, expectedDigest string, bytes int64, prefix string, now time.Time) error {
	meta := updatePartialMeta{
		SchemaVersion:   updateSchemaVersion,
		TagName:         tag,
		InstallerName:   release.InstallerName,
		InstallerSize:   release.InstallerSize,
		InstallerDigest: expectedDigest,
		Bytes:           bytes,
		PrefixSHA256:    prefix,
		UpdatedAt:       now.UTC(),
	}
	s.storeMu.Lock()
	defer s.storeMu.Unlock()
	return writeUpdateJSON(s.updateDataDir(), partialMetaRel(tag), meta)
}

// loadPartialState validates a persisted partial (metadata, size and prefix
// hash) before it may be resumed. Any invalid state is discarded.
func (s *UpdaterService) loadPartialState(release ReleaseInfo, tag, expectedDigest string) *partialResumeState {
	empty := &partialResumeState{offset: 0, hasher: sha256.New()}
	if !validPartialTag(tag) {
		return empty
	}
	s.storeMu.Lock()
	defer s.storeMu.Unlock()
	dataDir := s.updateDataDir()
	discard := func() *partialResumeState {
		_ = removeUpdateTree(dataDir, partialDirRel(tag))
		return empty
	}
	raw, err := readUpdateFile(dataDir, partialMetaRel(tag), 64<<10)
	if err != nil {
		if !errors.Is(err, os.ErrNotExist) {
			return discard()
		}
		// An orphaned package.part without metadata cannot be trusted.
		if _, dataErr := secureUpdatePath(dataDir, partialDataRel(tag), false); dataErr == nil {
			return discard()
		}
		return empty
	}
	var meta updatePartialMeta
	decoder := json.NewDecoder(strings.NewReader(string(raw)))
	decoder.DisallowUnknownFields()
	if err := decoder.Decode(&meta); err != nil {
		return discard()
	}
	if err := ensureJSONEOF(decoder); err != nil {
		return discard()
	}
	if !partialMetaMatches(meta, release, tag, expectedDigest) {
		return discard()
	}
	path, err := secureUpdatePath(dataDir, partialDataRel(tag), false)
	if err != nil {
		return discard()
	}
	info, err := os.Lstat(path)
	if err != nil || !info.Mode().IsRegular() || info.Size() != meta.Bytes {
		return discard()
	}
	if link, linkErr := pathHasReparsePoint(path); linkErr != nil || link {
		return discard()
	}
	file, err := os.Open(path)
	if err != nil {
		return discard()
	}
	defer file.Close()
	hasher := sha256.New()
	written, err := io.Copy(hasher, io.LimitReader(file, meta.Bytes+1))
	if err != nil || written != meta.Bytes {
		return discard()
	}
	prefix := hex.EncodeToString(hasher.Sum(nil))
	if prefix != meta.PrefixSHA256 {
		return discard()
	}
	if meta.Bytes == release.InstallerSize {
		if prefix != expectedDigest {
			return discard()
		}
		return &partialResumeState{offset: meta.Bytes, hasher: hasher}
	}
	return &partialResumeState{offset: meta.Bytes, hasher: hasher}
}

func parseUpdateContentRange(value string, expectedTotal int64) (int64, int64, bool) {
	trimmed := strings.TrimSpace(value)
	if len(trimmed) < len("bytes ") || !strings.EqualFold(trimmed[:len("bytes ")], "bytes ") {
		return 0, 0, false
	}
	rest := strings.TrimSpace(trimmed[len("bytes "):])
	slash := strings.Index(rest, "/")
	if slash <= 0 {
		return 0, 0, false
	}
	rangePart := rest[:slash]
	totalPart := strings.TrimSpace(rest[slash+1:])
	total, err := strconv.ParseInt(totalPart, 10, 64)
	if err != nil || total != expectedTotal {
		return 0, 0, false
	}
	parts := strings.Split(rangePart, "-")
	if len(parts) != 2 {
		return 0, 0, false
	}
	start, err := strconv.ParseInt(strings.TrimSpace(parts[0]), 10, 64)
	if err != nil || start < 0 || start >= expectedTotal {
		return 0, 0, false
	}
	end, err := strconv.ParseInt(strings.TrimSpace(parts[1]), 10, 64)
	if err != nil || end < start || end >= expectedTotal {
		return 0, 0, false
	}
	return start, end, true
}

func openPartialDataFile(dataDir, tag string, offset int64) (*os.File, string, error) {
	path, err := secureUpdatePath(dataDir, partialDataRel(tag), true)
	if err != nil {
		return nil, "", err
	}
	flags := os.O_CREATE | os.O_WRONLY
	if offset == 0 {
		flags |= os.O_TRUNC
	}
	file, err := os.OpenFile(path, flags, 0o600)
	if err != nil {
		return nil, "", err
	}
	if offset > 0 {
		info, statErr := file.Stat()
		if statErr != nil || info.Size() != offset {
			_ = file.Close()
			return nil, "", errors.New("断点续传文件大小不匹配")
		}
		if _, seekErr := file.Seek(offset, io.SeekStart); seekErr != nil {
			_ = file.Close()
			return nil, "", seekErr
		}
	}
	return file, path, nil
}

// downloadInstallerMirror downloads one mirror into the persisted partial,
// resuming with HTTP Range when valid. It restarts from zero once when the
// server ignores Range (200), returns 416, or sends an invalid Content-Range.
func (s *UpdaterService) downloadInstallerMirror(
	ctx context.Context,
	mirrorURL string,
	release ReleaseInfo,
	tag string,
	expectedDigest string,
	state *partialResumeState,
	fromPartial bool,
) (next *partialResumeState, resumed bool, integrityFailure bool, err error) {
	dataDir := s.updateDataDir()
	restarted := false
	for {
		if state == nil {
			state = &partialResumeState{offset: 0, hasher: sha256.New()}
		}
		attemptCtx, cancel := context.WithCancelCause(ctx)
		idleTimeout := s.downloadIdleTimeout
		if idleTimeout <= 0 {
			idleTimeout = installerIdleTimeout
		}
		idleError := errors.New("下载源长时间无响应，已停止本次下载")
		idle := time.AfterFunc(idleTimeout, func() { cancel(idleError) })
		request, reqErr := http.NewRequestWithContext(attemptCtx, http.MethodGet, mirrorURL, nil)
		if reqErr != nil {
			idle.Stop()
			cancel(nil)
			return state, false, false, reqErr
		}
		request.Header.Set("User-Agent", "LinkPilot-Updater")
		request.Header.Set("Accept-Encoding", "identity")
		if state.offset > 0 {
			request.Header.Set("Range", fmt.Sprintf("bytes=%d-", state.offset))
		}
		response, doErr := s.client.Do(request)
		if doErr != nil {
			cause := context.Cause(attemptCtx)
			idle.Stop()
			cancel(nil)
			if cause == nil {
				cause = doErr
			}
			return state, false, false, fmt.Errorf("连接或下载失败：%w", cause)
		}
		status := response.StatusCode
		if status == http.StatusRequestedRangeNotSatisfiable {
			_ = response.Body.Close()
			idle.Stop()
			cancel(nil)
			if state.offset == 0 || restarted {
				return state, false, false, errors.New("HTTP 416")
			}
			if removeErr := s.removePartial(tag); removeErr != nil {
				return state, false, false, removeErr
			}
			state = &partialResumeState{offset: 0, hasher: sha256.New()}
			restarted = true
			continue
		}
		if status == http.StatusPartialContent {
			start, end, ok := parseUpdateContentRange(response.Header.Get("Content-Range"), release.InstallerSize)
			expectedLength := release.InstallerSize - state.offset
			if ok && start == state.offset && end == release.InstallerSize-1 &&
				(response.ContentLength < 0 || response.ContentLength == expectedLength) {
				// Valid partial content; fall through to write from state.offset.
			} else {
				_ = response.Body.Close()
				idle.Stop()
				cancel(nil)
				if restarted {
					return state, false, false, errors.New("断点续传响应无效")
				}
				if removeErr := s.removePartial(tag); removeErr != nil {
					return state, false, false, removeErr
				}
				state = &partialResumeState{offset: 0, hasher: sha256.New()}
				restarted = true
				continue
			}
		} else if status == http.StatusOK {
			if response.ContentLength > 0 && response.ContentLength != release.InstallerSize {
				_ = response.Body.Close()
				idle.Stop()
				cancel(nil)
				return state, false, false, fmt.Errorf(
					"Content-Length 不一致（预期 %d，实际 %d）",
					release.InstallerSize, response.ContentLength,
				)
			}
			if state.offset > 0 {
				// The server ignored Range. Restart cleanly from zero with the
				// already-open 200 body instead of issuing another request.
				if removeErr := s.removePartial(tag); removeErr != nil {
					_ = response.Body.Close()
					idle.Stop()
					cancel(nil)
					return state, false, false, removeErr
				}
				state = &partialResumeState{offset: 0, hasher: sha256.New()}
			}
		} else {
			_ = response.Body.Close()
			idle.Stop()
			cancel(nil)
			return state, false, false, fmt.Errorf("HTTP %d", status)
		}

		startOffset := state.offset
		file, _, openErr := openPartialDataFile(dataDir, tag, startOffset)
		if openErr != nil {
			_ = response.Body.Close()
			idle.Stop()
			cancel(nil)
			if startOffset > 0 && !restarted {
				if removeErr := s.removePartial(tag); removeErr == nil {
					state = &partialResumeState{offset: 0, hasher: sha256.New()}
					restarted = true
					continue
				}
			}
			return state, false, false, fmt.Errorf("创建安装包文件失败：%w", openErr)
		}
		idle.Reset(idleTimeout)
		hasher := state.hasher
		remaining := release.InstallerSize - startOffset
		writer := &updateProgressWriter{
			writer: io.MultiWriter(file, hasher),
			onWrite: func(written int64) {
				idle.Reset(idleTimeout)
				totalWritten := startOffset + written
				s.setProgress(UpdateProgress{
					State:       "downloading",
					Downloaded:  totalWritten,
					Total:       release.InstallerSize,
					Message:     updateMirrorLabel(mirrorURL),
					Stage:       "downloading",
					Resumed:     startOffset > 0,
					FromPartial: fromPartial,
					Retryable:   true,
				})
			},
		}
		written, copyErr := io.Copy(writer, io.LimitReader(response.Body, remaining+1))
		idle.Stop()
		_ = response.Body.Close()
		finalOffset := startOffset + written
		if copyErr != nil {
			cause := context.Cause(attemptCtx)
			_ = file.Sync()
			closeErr := file.Close()
			cancel(nil)
			saved := false
			if closeErr == nil && finalOffset > 0 && finalOffset <= release.InstallerSize {
				if info, statErr := os.Stat(mustPartialPath(dataDir, tag)); statErr == nil && info.Size() == finalOffset {
					state.offset = finalOffset
					state.hasher = hasher
					if metaErr := s.savePartialMeta(release, tag, expectedDigest, finalOffset, hex.EncodeToString(hasher.Sum(nil)), s.updateNow()); metaErr == nil {
						saved = true
					}
				}
			}
			if !saved {
				_ = s.removePartial(tag)
				state = &partialResumeState{offset: 0, hasher: sha256.New()}
			}
			if cause == nil {
				cause = copyErr
			}
			if ctx.Err() != nil {
				cause = ctx.Err()
			}
			return state, false, false, fmt.Errorf("下载中断：%w", cause)
		}
		closeErr := file.Close()
		cancel(nil)
		if closeErr != nil {
			_ = s.removePartial(tag)
			return &partialResumeState{offset: 0, hasher: sha256.New()}, false, false, fmt.Errorf("保存安装包失败：%w", closeErr)
		}
		if written > remaining {
			_ = s.removePartial(tag)
			return &partialResumeState{offset: 0, hasher: sha256.New()}, false, false, fmt.Errorf(
				"大小校验失败（预期 %d，实际超过预期）", release.InstallerSize,
			)
		}
		if finalOffset != release.InstallerSize {
			state.offset = finalOffset
			state.hasher = hasher
			if finalOffset > 0 {
				_ = s.savePartialMeta(release, tag, expectedDigest, finalOffset, hex.EncodeToString(hasher.Sum(nil)), s.updateNow())
			}
			return state, false, false, fmt.Errorf(
				"下载不完整（预期 %d，实际 %d）", release.InstallerSize, finalOffset,
			)
		}
		actualDigest := hex.EncodeToString(hasher.Sum(nil))
		if actualDigest != expectedDigest {
			_ = s.removePartial(tag)
			return &partialResumeState{offset: 0, hasher: sha256.New()}, false, true, errors.New("SHA-256 校验失败")
		}
		state.offset = release.InstallerSize
		state.hasher = hasher
		_ = s.savePartialMeta(release, tag, expectedDigest, release.InstallerSize, actualDigest, s.updateNow())
		usedRange := status == http.StatusPartialContent && startOffset > 0
		s.setProgress(UpdateProgress{
			State:       "verifying",
			Downloaded:  release.InstallerSize,
			Total:       release.InstallerSize,
			Stage:       "verifying",
			Resumed:     usedRange,
			FromPartial: fromPartial,
		})
		partialPath := mustPartialPath(dataDir, tag)
		if verifyErr := s.verifyInstaller(partialPath); verifyErr != nil {
			_ = s.removePartial(tag)
			return &partialResumeState{offset: 0, hasher: sha256.New()}, false, true,
				fmt.Errorf("Authenticode 验证失败：%w", verifyErr)
		}
		return state, usedRange, false, nil
	}
}

func mustPartialPath(dataDir, tag string) string {
	path, err := secureUpdatePath(dataDir, partialDataRel(tag), false)
	if err != nil {
		return ""
	}
	return path
}

func (s *UpdaterService) copyPartialToTempInstaller(partialPath, installerName string) (string, error) {
	info, err := os.Lstat(partialPath)
	if err != nil || !info.Mode().IsRegular() {
		return "", errors.New("已下载的安装包临时文件不存在")
	}
	directory, err := os.MkdirTemp("", "LinkPilotUpdate-")
	if err != nil {
		return "", fmt.Errorf("创建更新临时目录失败：%w", err)
	}
	target := filepath.Join(directory, installerName)
	committed := false
	defer func() {
		if !committed {
			_ = os.RemoveAll(directory)
		}
	}()
	source, err := os.Open(partialPath)
	if err != nil {
		return "", fmt.Errorf("读取安装包临时文件失败：%w", err)
	}
	defer source.Close()
	destination, err := os.OpenFile(target, os.O_CREATE|os.O_EXCL|os.O_WRONLY, 0o700)
	if err != nil {
		return "", fmt.Errorf("创建安装包文件失败：%w", err)
	}
	closed := false
	defer func() {
		if !closed {
			_ = destination.Close()
		}
	}()
	if _, err := io.Copy(destination, source); err != nil {
		return "", fmt.Errorf("复制安装包失败：%w", err)
	}
	if err := destination.Sync(); err != nil {
		return "", fmt.Errorf("保存安装包失败：%w", err)
	}
	if err := destination.Close(); err != nil {
		closed = true
		return "", fmt.Errorf("保存安装包失败：%w", err)
	}
	closed = true
	if err := source.Close(); err != nil {
		return "", fmt.Errorf("关闭安装包临时文件失败：%w", err)
	}
	committed = true
	return target, nil
}

// Partials lists persisted resumable downloads after pruning stale, corrupt
// and excess entries.
func (s *UpdaterService) Partials() (UpdatePartialSnapshot, error) {
	s.storeMu.Lock()
	defer s.storeMu.Unlock()
	dataDir := s.updateDataDir()
	active := s.activePartial()
	entries, err := s.prunePartialsLocked(dataDir, active)
	if err != nil {
		return UpdatePartialSnapshot{Entries: []UpdatePartialSummary{}, MaxEntries: updatePartialLimit}, err
	}
	return UpdatePartialSnapshot{Entries: entries, MaxEntries: updatePartialLimit}, nil
}

func (s *UpdaterService) prunePartialsLocked(dataDir, activeTag string) ([]UpdatePartialSummary, error) {
	root, err := ensureUpdateDataDir(dataDir)
	if err != nil {
		return nil, err
	}
	partialsRoot := filepath.Join(root, updateStateDirName, updatePartialDirName)
	if link, linkErr := pathHasReparsePoint(partialsRoot); linkErr != nil {
		return nil, linkErr
	} else if link {
		return nil, errors.New("更新断点目录不能是链接或联接")
	}
	dirEntries, err := os.ReadDir(partialsRoot)
	if errors.Is(err, os.ErrNotExist) {
		return []UpdatePartialSummary{}, nil
	}
	if err != nil {
		return nil, fmt.Errorf("读取更新断点目录失败：%w", err)
	}
	now := s.updateNow()
	entries := make([]UpdatePartialSummary, 0, len(dirEntries))
	for _, entry := range dirEntries {
		tag := entry.Name()
		if !entry.IsDir() || !validPartialTag(tag) || tag == activeTag {
			continue
		}
		metaData, readErr := readUpdateFile(dataDir, partialMetaRel(tag), 64<<10)
		if readErr != nil {
			_ = removeUpdateTree(dataDir, partialDirRel(tag))
			continue
		}
		var meta updatePartialMeta
		decoder := json.NewDecoder(strings.NewReader(string(metaData)))
		decoder.DisallowUnknownFields()
		if err := decoder.Decode(&meta); err != nil || ensureJSONEOF(decoder) != nil {
			_ = removeUpdateTree(dataDir, partialDirRel(tag))
			continue
		}
		if meta.SchemaVersion != updateSchemaVersion || meta.TagName != tag ||
			!validPartialTag(meta.TagName) || meta.InstallerSize <= 0 ||
			meta.Bytes <= 0 || meta.Bytes > meta.InstallerSize ||
			meta.InstallerName == "" {
			_ = removeUpdateTree(dataDir, partialDirRel(tag))
			continue
		}
		if _, digestErr := normalizeSHA256(meta.PrefixSHA256); digestErr != nil {
			_ = removeUpdateTree(dataDir, partialDirRel(tag))
			continue
		}
		if _, digestErr := normalizeSHA256(meta.InstallerDigest); digestErr != nil {
			_ = removeUpdateTree(dataDir, partialDirRel(tag))
			continue
		}
		dataPath, pathErr := secureUpdatePath(dataDir, partialDataRel(tag), false)
		if pathErr != nil {
			continue
		}
		info, statErr := os.Lstat(dataPath)
		if statErr != nil || !info.Mode().IsRegular() || info.Size() != meta.Bytes {
			_ = removeUpdateTree(dataDir, partialDirRel(tag))
			continue
		}
		if now.Sub(meta.UpdatedAt) > updatePartialMaxAge {
			_ = removeUpdateTree(dataDir, partialDirRel(tag))
			continue
		}
		entries = append(entries, UpdatePartialSummary{
			TagName:       meta.TagName,
			InstallerName: meta.InstallerName,
			Bytes:         meta.Bytes,
			Total:         meta.InstallerSize,
			UpdatedAt:     meta.UpdatedAt,
		})
	}
	sort.SliceStable(entries, func(i, j int) bool {
		return entries[i].UpdatedAt.After(entries[j].UpdatedAt)
	})
	kept := entries[:0]
	count := 0
	for _, entry := range entries {
		if count >= updatePartialLimit {
			_ = removeUpdateTree(dataDir, partialDirRel(entry.TagName))
			continue
		}
		count++
		kept = append(kept, entry)
	}
	return kept, nil
}

func (s *UpdaterService) prunePartials(excludeTag string) {
	s.storeMu.Lock()
	defer s.storeMu.Unlock()
	entries, err := s.prunePartialsLocked(s.updateDataDir(), excludeTag)
	if err != nil {
		return
	}
	// When the active tag is kept outside the limit, enforce the limit for the
	// remaining entries too.
	if excludeTag != "" {
		kept := 0
		for _, entry := range entries {
			if entry.TagName == excludeTag {
				continue
			}
			if kept >= updatePartialLimit {
				_ = removeUpdateTree(s.updateDataDir(), partialDirRel(entry.TagName))
				continue
			}
			kept++
		}
	}
}
