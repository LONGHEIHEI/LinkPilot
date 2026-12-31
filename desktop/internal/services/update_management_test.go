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
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func writeTestConfig(t *testing.T, dir, name, content string) {
	t.Helper()
	path := filepath.Join(dir, name)
	if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte(content), 0o600); err != nil {
		t.Fatal(err)
	}
}

func seedPartialState(t *testing.T, service *UpdaterService, release ReleaseInfo, prefix []byte) (string, string) {
	t.Helper()
	tag := normalizeTagName(release.TagName)
	digest, err := normalizeSHA256(release.InstallerDigest)
	if err != nil {
		t.Fatal(err)
	}
	sum := sha256.Sum256(prefix)
	dataDir := service.updateDataDir()
	if err := writeUpdateFileAtomic(dataDir, partialDataRel(tag), prefix, 0o600); err != nil {
		t.Fatal(err)
	}
	meta := updatePartialMeta{
		SchemaVersion:   updateSchemaVersion,
		TagName:         tag,
		InstallerName:   release.InstallerName,
		InstallerSize:   release.InstallerSize,
		InstallerDigest: digest,
		Bytes:           int64(len(prefix)),
		PrefixSHA256:    hex.EncodeToString(sum[:]),
		UpdatedAt:       time.Now().UTC(),
	}
	if err := writeUpdateJSON(dataDir, partialMetaRel(tag), meta); err != nil {
		t.Fatal(err)
	}
	return tag, digest
}

func partialContentResponse(request *http.Request, payload []byte, start int) *http.Response {
	remaining := payload[start:]
	response := &http.Response{
		Request:       request,
		Header:        make(http.Header),
		StatusCode:    http.StatusPartialContent,
		Body:          io.NopCloser(bytes.NewReader(remaining)),
		ContentLength: int64(len(remaining)),
	}
	response.Header.Set("Content-Range", fmt.Sprintf("bytes %d-%d/%d", start, len(payload)-1, len(payload)))
	return response
}

type failingBody struct {
	data []byte
	read int
	err  error
}

func (body *failingBody) Read(buffer []byte) (int, error) {
	if body.read < len(body.data) {
		count := copy(buffer, body.data[body.read:])
		body.read += count
		return count, nil
	}
	return 0, body.err
}

func (body *failingBody) Close() error { return nil }

func newIsolatedUpdater(t *testing.T) *UpdaterService {
	t.Helper()
	service := NewUpdaterService()
	service.dataDir = t.TempDir()
	service.healthCheck = func(context.Context, []string) []UpdateHealthEndpoint {
		return okHealthEndpoints()
	}
	service.verifyInstaller = func(string) error { return nil }
	return service
}

func TestUpdateHealthCheckProbesMirrorsAndFallsBackToGet(t *testing.T) {
	payload := []byte("installer-payload")
	release := testRelease("2.5.8", payload)
	service := newIsolatedUpdater(t)
	var methods []string
	service.healthCheck = nil
	var mu chan struct{}
	mu = make(chan struct{}, 1)
	mu <- struct{}{}
	service.client = clientFor(func(request *http.Request) *http.Response {
		<-mu
		methods = append(methods, request.Method)
		mu <- struct{}{}
		if request.Method == http.MethodHead {
			response := stringResponse(request, http.StatusMethodNotAllowed, "")
			response.Header.Set("Allow", "GET")
			return response
		}
		response := bytesResponse(request, http.StatusPartialContent, []byte("x"))
		response.ContentLength = 1
		response.Header.Set("Content-Range", fmt.Sprintf("bytes 0-0/%d", len(payload)))
		if request.Header.Get("Range") != "bytes=0-0" {
			t.Errorf("health GET missing range probe: %v", request.Header)
		}
		return response
	})
	result, err := service.CheckHealth(context.Background(), &release)
	if err != nil {
		t.Fatal(err)
	}
	if !result.OK || result.ReleaseTag != "v2.5.8" || len(result.Endpoints) != len(release.InstallerURLs) {
		t.Fatalf("health result = %+v", result)
	}
	headCount, getCount := 0, 0
	for _, method := range methods {
		switch method {
		case http.MethodHead:
			headCount++
		case http.MethodGet:
			getCount++
		}
	}
	if headCount != len(release.InstallerURLs) || getCount != len(release.InstallerURLs) {
		t.Fatalf("health probe methods = %#v", methods)
	}
	for _, endpoint := range result.Endpoints {
		if !endpoint.OK || endpoint.Status != http.StatusPartialContent || endpoint.LatencyMS < 0 {
			t.Fatalf("endpoint = %+v", endpoint)
		}
		if strings.Contains(endpoint.Label, "://") || endpoint.Label == "" {
			t.Fatalf("endpoint label leaked URL: %q", endpoint.Label)
		}
	}
}

func TestUpdateHealthCheckHandlesFailureTimeoutAndExplicitOverride(t *testing.T) {
	payload := []byte("installer-payload")
	release := testRelease("2.5.8", payload)

	t.Run("unreachable blocks default download but override proceeds", func(t *testing.T) {
		service := newIsolatedUpdater(t)
		service.healthCheck = nil
		headRequests, getRequests := 0, 0
		service.client = clientFor(func(request *http.Request) *http.Response {
			if request.Method == http.MethodHead {
				headRequests++
				return stringResponse(request, http.StatusServiceUnavailable, "")
			}
			getRequests++
			return bytesResponse(request, http.StatusOK, payload)
		})
		if path, err := service.DownloadWithOptions(context.Background(), release, DownloadOptions{}); err == nil || path.Path != "" {
			t.Fatalf("health failure allowed download: path=%q err=%v", path.Path, err)
		}
		if headRequests != len(release.InstallerURLs) || getRequests != 0 {
			t.Fatalf("unexpected requests before override: head=%d get=%d", headRequests, getRequests)
		}
		if progress := service.Progress(); progress.State != "network_check_failed" || !progress.Retryable {
			t.Fatalf("progress = %+v", progress)
		}
		snapshot, err := service.RecoveryStatus()
		if err != nil || !snapshot.Present || snapshot.State.Stage != "network_check" ||
			snapshot.State.Action != "retry_network" || !snapshot.State.Retryable {
			t.Fatalf("recovery after health failure = %+v err=%v", snapshot, err)
		}
		result, err := service.DownloadWithOptions(context.Background(), release, DownloadOptions{SkipHealthCheck: true})
		if err != nil {
			t.Fatal(err)
		}
		defer os.RemoveAll(filepath.Dir(result.Path))
		if result.Size != int64(len(payload)) || result.SHA256 == "" || headRequests != len(release.InstallerURLs) || getRequests != 1 {
			t.Fatalf("override result=%+v head=%d get=%d", result, headRequests, getRequests)
		}
	})

	t.Run("timeout is bounded and reported", func(t *testing.T) {
		service := newIsolatedUpdater(t)
		service.healthCheck = nil
		service.healthTimeout = 40 * time.Millisecond
		service.client = &http.Client{Transport: roundTripFunc(func(request *http.Request) (*http.Response, error) {
			<-request.Context().Done()
			return nil, request.Context().Err()
		})}
		started := time.Now()
		result, err := service.CheckHealth(context.Background(), &release)
		if err != nil {
			t.Fatal(err)
		}
		if elapsed := time.Since(started); elapsed > 2*time.Second {
			t.Fatalf("health timeout was not bounded: %s", elapsed)
		}
		if result.OK || len(result.Endpoints) != len(release.InstallerURLs) {
			t.Fatalf("timeout health result = %+v", result)
		}
		if result.Endpoints[0].Error == "" || result.Message == "" {
			t.Fatalf("timeout result missing diagnostic: %+v", result)
		}
	})

	t.Run("invalid release is rejected", func(t *testing.T) {
		service := newIsolatedUpdater(t)
		invalid := ReleaseInfo{TagName: "not-a-version"}
		if _, err := service.CheckHealth(context.Background(), &invalid); err == nil {
			t.Fatal("invalid release was accepted")
		}
	})
}

func TestUpdateResumeWithValidRangeRequest(t *testing.T) {
	payload := []byte("complete-installer-payload-for-resume")
	release := testRelease("2.5.8", payload)
	prefix := payload[:11]
	service := newIsolatedUpdater(t)
	tag, digest := seedPartialState(t, service, release, prefix)
	var ranges []string
	service.client = clientFor(func(request *http.Request) *http.Response {
		ranges = append(ranges, request.Header.Get("Range"))
		return partialContentResponse(request, payload, len(prefix))
	})
	result, err := service.DownloadWithOptions(context.Background(), release, DownloadOptions{SkipHealthCheck: true})
	if err != nil {
		t.Fatal(err)
	}
	defer os.RemoveAll(filepath.Dir(result.Path))
	if !result.Resumed || !result.FromPartial || result.Size != int64(len(payload)) || result.SHA256 != digest {
		t.Fatalf("resume result = %+v", result)
	}
	if len(ranges) != 1 || ranges[0] != fmt.Sprintf("bytes=%d-", len(prefix)) {
		t.Fatalf("range headers = %#v", ranges)
	}
	contents, err := os.ReadFile(result.Path)
	if err != nil || !bytes.Equal(contents, payload) {
		t.Fatalf("downloaded contents = %q err=%v", contents, err)
	}
	if !strings.Contains(filepath.Base(filepath.Dir(result.Path)), "LinkPilotUpdate-") {
		t.Fatalf("installer not under update temp dir: %s", result.Path)
	}
	if _, err := os.Stat(filepath.Join(service.updateDataDir(), partialDirRel(tag))); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("partial was not cleaned after commit: %v", err)
	}
}

func TestUpdateResumeRestartsOn200Invalid206And416(t *testing.T) {
	payload := []byte("complete-installer-payload-for-restart")
	release := testRelease("2.5.8", payload)
	prefix := payload[:9]

	t.Run("200 ignores range", func(t *testing.T) {
		service := newIsolatedUpdater(t)
		seedPartialState(t, service, release, prefix)
		requests := 0
		service.client = clientFor(func(request *http.Request) *http.Response {
			requests++
			if request.Header.Get("Range") == "" {
				t.Fatalf("expected initial resume Range header")
			}
			return bytesResponse(request, http.StatusOK, payload)
		})
		result, err := service.DownloadWithOptions(context.Background(), release, DownloadOptions{SkipHealthCheck: true})
		if err != nil {
			t.Fatal(err)
		}
		defer os.RemoveAll(filepath.Dir(result.Path))
		if result.Resumed || !result.FromPartial || requests != 1 {
			t.Fatalf("result=%+v requests=%d", result, requests)
		}
		contents, _ := os.ReadFile(result.Path)
		if !bytes.Equal(contents, payload) {
			t.Fatalf("restarted content = %q", contents)
		}
	})

	t.Run("invalid 206 resets then succeeds", func(t *testing.T) {
		service := newIsolatedUpdater(t)
		seedPartialState(t, service, release, prefix)
		requests := 0
		service.client = clientFor(func(request *http.Request) *http.Response {
			requests++
			if requests == 1 {
				response := partialContentResponse(request, payload, len(prefix))
				response.Header.Set("Content-Range", fmt.Sprintf("bytes 0-%d/%d", len(payload)-1, len(payload)))
				return response
			}
			return bytesResponse(request, http.StatusOK, payload)
		})
		result, err := service.DownloadWithOptions(context.Background(), release, DownloadOptions{SkipHealthCheck: true})
		if err != nil {
			t.Fatal(err)
		}
		defer os.RemoveAll(filepath.Dir(result.Path))
		if result.Resumed || requests != 2 {
			t.Fatalf("result=%+v requests=%d", result, requests)
		}
	})

	t.Run("416 resets then succeeds", func(t *testing.T) {
		service := newIsolatedUpdater(t)
		seedPartialState(t, service, release, prefix)
		requests := 0
		service.client = clientFor(func(request *http.Request) *http.Response {
			requests++
			if requests == 1 {
				return stringResponse(request, http.StatusRequestedRangeNotSatisfiable, "")
			}
			return bytesResponse(request, http.StatusOK, payload)
		})
		result, err := service.DownloadWithOptions(context.Background(), release, DownloadOptions{SkipHealthCheck: true})
		if err != nil {
			t.Fatal(err)
		}
		defer os.RemoveAll(filepath.Dir(result.Path))
		if result.Resumed || requests != 2 {
			t.Fatalf("result=%+v requests=%d", result, requests)
		}
	})

	t.Run("invalid partial prefix is discarded", func(t *testing.T) {
		service := newIsolatedUpdater(t)
		tag, _ := seedPartialState(t, service, release, prefix)
		metaPath := filepath.Join(service.updateDataDir(), partialMetaRel(tag))
		data, err := os.ReadFile(metaPath)
		if err != nil {
			t.Fatal(err)
		}
		var meta updatePartialMeta
		if err := json.Unmarshal(data, &meta); err != nil {
			t.Fatal(err)
		}
		meta.PrefixSHA256 = strings.Repeat("0", 64)
		if err := writeUpdateJSON(service.updateDataDir(), partialMetaRel(tag), meta); err != nil {
			t.Fatal(err)
		}
		requests := 0
		service.client = clientFor(func(request *http.Request) *http.Response {
			requests++
			if request.Header.Get("Range") != "" {
				t.Fatalf("corrupt partial must restart without Range: %v", request.Header)
			}
			return bytesResponse(request, http.StatusOK, payload)
		})
		result, err := service.DownloadWithOptions(context.Background(), release, DownloadOptions{SkipHealthCheck: true})
		if err != nil {
			t.Fatal(err)
		}
		defer os.RemoveAll(filepath.Dir(result.Path))
		if result.FromPartial || requests != 1 {
			t.Fatalf("result=%+v requests=%d", result, requests)
		}
	})
}

func TestUpdateResumeIntegrityFailureIsFailClosed(t *testing.T) {
	payload := []byte("expected-installer-payload")
	tampered := append([]byte(nil), payload...)
	tampered[len(tampered)-1] = 'X'
	release := testRelease("2.5.8", payload)
	prefix := payload[:8]
	service := newIsolatedUpdater(t)
	tag, _ := seedPartialState(t, service, release, prefix)
	requests := 0
	service.client = clientFor(func(request *http.Request) *http.Response {
		requests++
		return partialContentResponse(request, tampered, len(prefix))
	})
	result, err := service.DownloadWithOptions(context.Background(), release, DownloadOptions{SkipHealthCheck: true})
	if err == nil || result.Path != "" {
		t.Fatalf("tampered resume accepted: %+v", result)
	}
	if requests != 1 {
		t.Fatalf("integrity failure should stop after one mirror, got %d", requests)
	}
	if _, statErr := os.Stat(filepath.Join(service.updateDataDir(), partialDirRel(tag))); !errors.Is(statErr, os.ErrNotExist) {
		t.Fatalf("invalid partial was not deleted: %v", statErr)
	}
	snapshot, snapshotErr := service.RecoveryStatus()
	if snapshotErr != nil || !snapshot.Present || snapshot.State.Action != "download_rejected" || snapshot.State.Retryable {
		t.Fatalf("recovery = %+v err=%v", snapshot, snapshotErr)
	}
}

func TestUpdateResumeRetainsPartialAfterInterruption(t *testing.T) {
	payload := []byte("interrupted-installer-payload")
	release := testRelease("2.5.8", payload)
	prefix := payload[:10]
	service := newIsolatedUpdater(t)
	tag, _ := seedPartialState(t, service, release, []byte("stale"))
	// Clear the seeded partial and start from zero so the test exercises the
	// write-interruption persistence path.
	if err := service.removePartial(tag); err != nil {
		t.Fatal(err)
	}
	mirrorCalls := 0
	service.client = &http.Client{Transport: roundTripFunc(func(request *http.Request) (*http.Response, error) {
		mirrorCalls++
		if mirrorCalls == 1 {
			response := bytesResponse(request, http.StatusOK, payload)
			response.Body = &failingBody{data: prefix, err: errors.New("connection reset by peer")}
			response.ContentLength = int64(len(payload))
			return response, nil
		}
		return nil, errors.New("dial tcp: no route to host")
	})}
	if _, err := service.DownloadWithOptions(context.Background(), release, DownloadOptions{SkipHealthCheck: true}); err == nil {
		t.Fatal("interrupted download succeeded")
	}
	partialPath := filepath.Join(service.updateDataDir(), partialDataRel(tag))
	contents, err := os.ReadFile(partialPath)
	if err != nil || !bytes.Equal(contents, prefix) {
		t.Fatalf("partial retained = %q err=%v", contents, err)
	}
	snapshot, err := service.RecoveryStatus()
	if err != nil || !snapshot.Present || snapshot.State.Action != "resume_available" {
		t.Fatalf("recovery after interruption = %+v err=%v", snapshot, err)
	}
	if progress := service.Progress(); progress.State != "failed" || !progress.Retryable {
		t.Fatalf("progress = %+v", progress)
	}

	service2 := newIsolatedUpdater(t)
	service2.dataDir = service.dataDir
	service2.client = clientFor(func(request *http.Request) *http.Response {
		if request.Header.Get("Range") != fmt.Sprintf("bytes=%d-", len(prefix)) {
			t.Fatalf("resume Range = %q", request.Header.Get("Range"))
		}
		return partialContentResponse(request, payload, len(prefix))
	})
	result, err := service2.DownloadWithOptions(context.Background(), release, DownloadOptions{SkipHealthCheck: true})
	if err != nil {
		t.Fatal(err)
	}
	defer os.RemoveAll(filepath.Dir(result.Path))
	if !result.Resumed || !result.FromPartial {
		t.Fatalf("resume after interruption = %+v", result)
	}
	contents, _ = os.ReadFile(result.Path)
	if !bytes.Equal(contents, payload) {
		t.Fatalf("resumed installer = %q", contents)
	}

	// Canceled downloads record history without a recovery notice and keep the
	// partial for a later retry.
	service3 := newIsolatedUpdater(t)
	ctx, cancel := context.WithCancel(context.Background())
	service3.client = &http.Client{Transport: roundTripFunc(func(request *http.Request) (*http.Response, error) {
		response := bytesResponse(request, http.StatusOK, payload)
		response.Body = &cancelBody{ctx: request.Context(), cancel: cancel, data: prefix[:4]}
		response.ContentLength = int64(len(payload))
		return response, nil
	})}
	if _, err := service3.DownloadWithOptions(ctx, release, DownloadOptions{SkipHealthCheck: true}); err == nil {
		t.Fatal("canceled download succeeded")
	}
	history, err := service3.History()
	if err != nil {
		t.Fatal(err)
	}
	if len(history.Entries) != 1 || history.Entries[0].Outcome != "canceled" {
		t.Fatalf("canceled history = %+v", history.Entries)
	}
	recovery, err := service3.RecoveryStatus()
	if err != nil || recovery.Present {
		t.Fatalf("canceled download wrote recovery notice: %+v err=%v", recovery, err)
	}
	partials, err := service3.Partials()
	if err != nil || len(partials.Entries) != 1 || partials.Entries[0].Bytes != 4 {
		t.Fatalf("canceled partials = %+v err=%v", partials, err)
	}
}

type cancelBody struct {
	ctx    context.Context
	cancel context.CancelFunc
	data   []byte
	read   bool
}

func (body *cancelBody) Read(buffer []byte) (int, error) {
	if !body.read {
		body.read = true
		n := copy(buffer, body.data)
		body.cancel()
		return n, nil
	}
	<-body.ctx.Done()
	return 0, body.ctx.Err()
}

func (body *cancelBody) Close() error { return nil }

func TestUpdateHistoryBoundedSortedSanitizedAndRecoverable(t *testing.T) {
	service := newIsolatedUpdater(t)
	base := time.Date(2027, 1, 2, 3, 4, 5, 0, time.UTC)
	service.now = func() time.Time { return base }
	for index := 0; index < updateHistoryLimit+5; index++ {
		entry := UpdateHistoryEntry{
			ID:              fmt.Sprintf("update-%02d", index),
			Operation:       "download",
			FromVersion:     "0.1.22",
			ToVersion:       "v2.5.8",
			StartedAt:       base.Add(time.Duration(index) * time.Minute),
			Stage:           "download",
			Outcome:         "failed",
			ErrorSummary:    fmt.Sprintf("失败 #%d", index),
			Attempt:         index%3 + 1,
			InstallerName:   "LinkPilot-Setup-2.5.8.exe",
			InstallerSize:   123,
			InstallerSHA256: strings.Repeat("a", 64),
		}
		if err := service.appendHistoryEntry(entry); err != nil {
			t.Fatal(err)
		}
	}
	snapshot, err := service.History()
	if err != nil {
		t.Fatal(err)
	}
	if snapshot.MaxEntries != updateHistoryLimit || len(snapshot.Entries) != updateHistoryLimit {
		t.Fatalf("history snapshot = %d/%d", len(snapshot.Entries), snapshot.MaxEntries)
	}
	if snapshot.Entries[0].ID != fmt.Sprintf("update-%02d", updateHistoryLimit+4) ||
		snapshot.Entries[len(snapshot.Entries)-1].ID != "update-05" {
		t.Fatalf("history order = first %s last %s", snapshot.Entries[0].ID, snapshot.Entries[len(snapshot.Entries)-1].ID)
	}

	cleared, err := service.ClearHistory()
	if err != nil || len(cleared.Entries) != 0 {
		t.Fatalf("clear history = %+v err=%v", cleared, err)
	}
	historyPath := filepath.Join(service.updateDataDir(), updateHistoryRelPath)
	if _, err := os.Stat(historyPath); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("history file still exists after clear: %v", err)
	}

	if err := os.WriteFile(historyPath, []byte("{corrupt"), 0o600); err != nil {
		t.Fatal(err)
	}
	corrupt, err := service.History()
	if err != nil || len(corrupt.Entries) != 0 {
		t.Fatalf("corrupt history = %+v err=%v", corrupt, err)
	}
	if _, err := os.Stat(historyPath); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("corrupt history was not quarantined: %v", err)
	}

	dataDir := t.TempDir()
	message := sanitizeUpdateErrorSummary(dataDir,
		"failed at "+dataDir+`\nerror Bearer secret-token-123 token=abc123?access_token=xyz`)
	for _, hidden := range []string{dataDir, "secret-token-123", "abc123", "xyz"} {
		if strings.Contains(message, hidden) {
			t.Fatalf("summary leaked %q: %q", hidden, message)
		}
	}
	if strings.ContainsAny(message, "\r\n\t") || !strings.Contains(message, "<redacted>") {
		t.Fatalf("summary not sanitized: %q", message)
	}
}

func TestUpdateBackupsAreAllowlistedRestorableAndPruned(t *testing.T) {
	dataDir := t.TempDir()
	settingsOriginal := `{"language":"en","mode":"proxy"}`
	appearanceOriginal := `{"version":1,"settings":{"preset":"fluent-solid"}}`
	writeTestConfig(t, dataDir, "settings.json", settingsOriginal)
	writeTestConfig(t, dataDir, "appearance.json", appearanceOriginal)
	writeTestConfig(t, dataDir, "blocked_domains.json", "{corrupt")
	writeTestConfig(t, dataDir, "unrelated.txt", "do not copy")
	writeTestConfig(t, dataDir, "ai/openai.json", `{"api_key":"secret-do-not-copy"}`)
	base := time.Date(2027, 1, 2, 3, 4, 5, 0, time.UTC)

	first, err := createUpdateBackupAt(dataDir, "0.1.22", "v2.5.8", base)
	if err != nil || first == nil {
		t.Fatalf("create backup = %+v err=%v", first, err)
	}
	if first.FileCount != 2 || len(first.Files) != 2 {
		t.Fatalf("backup files = %+v", first)
	}
	for _, file := range first.Files {
		if file != "settings.json" && file != "appearance.json" {
			t.Fatalf("backup included disallowed file %q", file)
		}
	}
	entries, err := os.ReadDir(filepath.Join(dataDir, backupDirRel(first.ID), "files"))
	if err != nil {
		t.Fatal(err)
	}
	if len(entries) != 2 {
		t.Fatalf("backup dir entries = %d", len(entries))
	}

	writeTestConfig(t, dataDir, "settings.json", `{"language":"zh","mode":"tun"}`)
	if err := os.Remove(filepath.Join(dataDir, "appearance.json")); err != nil {
		t.Fatal(err)
	}
	service := newIsolatedUpdater(t)
	service.dataDir = dataDir
	if list, err := service.Backups(); err != nil || len(list.Entries) != 1 || list.MaxEntries != updateBackupLimit {
		t.Fatalf("backups = %+v err=%v", list, err)
	}
	result, err := service.RestoreBackup(first.ID)
	if err != nil || !result.RestoredSettings || len(result.RestoredFiles) != 2 {
		t.Fatalf("restore = %+v err=%v", result, err)
	}
	restoredSettings, _ := os.ReadFile(filepath.Join(dataDir, "settings.json"))
	restoredAppearance, _ := os.ReadFile(filepath.Join(dataDir, "appearance.json"))
	if string(restoredSettings) != settingsOriginal || string(restoredAppearance) != appearanceOriginal {
		t.Fatalf("restored settings=%q appearance=%q", restoredSettings, restoredAppearance)
	}

	// Restore is all-or-nothing when a backup file fails verification.
	writeTestConfig(t, dataDir, "settings.json", `{"language":"ja","mode":"proxy"}`)
	writeTestConfig(t, dataDir, "appearance.json", `{"version":1,"settings":{"preset":"changed"}}`)
	backupFile := filepath.Join(dataDir, backupDirRel(first.ID), "files", "settings.json")
	if err := os.WriteFile(backupFile, []byte(`{"language":"en","mode":"tun"}`), 0o600); err != nil {
		t.Fatal(err)
	}
	if _, err := service.RestoreBackup(first.ID); err == nil {
		t.Fatal("tampered backup restored successfully")
	}
	currentSettings, _ := os.ReadFile(filepath.Join(dataDir, "settings.json"))
	currentAppearance, _ := os.ReadFile(filepath.Join(dataDir, "appearance.json"))
	if string(currentSettings) != `{"language":"ja","mode":"proxy"}` ||
		!strings.Contains(string(currentAppearance), "changed") {
		t.Fatalf("failed restore mutated config: settings=%q appearance=%q", currentSettings, currentAppearance)
	}

	for _, id := range []string{"../settings", "", "backup-bad/../x", "not-a-backup"} {
		if err := service.DeleteBackup(id); err == nil {
			t.Fatalf("unsafe backup id %q accepted", id)
		}
	}
	if err := service.DeleteBackup(first.ID); err != nil {
		t.Fatal(err)
	}
	if list, _ := service.Backups(); len(list.Entries) != 0 {
		t.Fatalf("backup not deleted: %+v", list.Entries)
	}

	// Retention keeps only the newest backups.
	latestID := ""
	for index := 0; index < updateBackupLimit+2; index++ {
		created, err := createUpdateBackupAt(dataDir, "0.1.22", fmt.Sprintf("v2.5.%d", 8+index), base.Add(time.Duration(index+1)*time.Hour))
		if err != nil || created == nil {
			t.Fatalf("prune backup %d = %+v err=%v", index, created, err)
		}
		latestID = created.ID
	}
	list, err := service.Backups()
	if err != nil || len(list.Entries) != updateBackupLimit {
		t.Fatalf("pruned backups = %+v err=%v", list, err)
	}
	if list.Entries[0].ID != latestID {
		t.Fatalf("newest backup not first: %+v", list.Entries)
	}

	// Corrupt manifests are ignored rather than breaking the list.
	corruptDir := filepath.Join(dataDir, backupDirRel("backup-corrupt1"))
	if err := os.MkdirAll(corruptDir, 0o700); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(corruptDir, "manifest.json"), []byte("{bad"), 0o600); err != nil {
		t.Fatal(err)
	}
	if _, err := service.RestoreBackup("backup-corrupt1"); err == nil {
		t.Fatal("corrupt backup restored")
	}
	if list, err := service.Backups(); err != nil || len(list.Entries) != updateBackupLimit {
		t.Fatalf("corrupt manifest affected backup list: %+v err=%v", list, err)
	}

	if _, err := restoreUpdateBackupAt(dataDir, "../../escape"); err == nil {
		t.Fatal("path traversal backup id accepted")
	}
	for _, rel := range []string{"../escape", "/absolute", `C:\escape`, "a/../../b", "a//b", "a\x00b"} {
		if _, err := validateUpdateRelPath(rel); err == nil {
			t.Fatalf("unsafe relative path %q accepted", rel)
		}
	}
}

func TestUpdateRecoveryRestoresBackupAndAvoidsLooping(t *testing.T) {
	dataDir := t.TempDir()
	settingsOriginal := `{"language":"en","mode":"proxy"}`
	appearanceOriginal := `{"version":1,"settings":{"preset":"fluent-solid"}}`
	writeTestConfig(t, dataDir, "settings.json", settingsOriginal)
	writeTestConfig(t, dataDir, "appearance.json", appearanceOriginal)
	now := time.Date(2027, 1, 2, 3, 4, 5, 0, time.UTC)
	backup, err := createUpdateBackupAt(dataDir, "0.1.22", "v2.5.8", now)
	if err != nil || backup == nil {
		t.Fatalf("backup = %+v err=%v", backup, err)
	}
	writeTestConfig(t, dataDir, "settings.json", `{"language":"zh","mode":"tun"}`)
	writeTestConfig(t, dataDir, "appearance.json", `{"version":1,"settings":{"preset":"tampered"}}`)

	pending := UpdatePendingJournal{
		SchemaVersion:   updateSchemaVersion,
		ID:              "pending-1",
		HistoryID:       "update-1",
		CreatedAt:       now,
		FromVersion:     "0.1.22",
		ToVersion:       "v2.5.8",
		InstallerPath:   filepath.Join(dataDir, "LinkPilot-Setup-2.5.8.exe"),
		InstallerName:   "LinkPilot-Setup-2.5.8.exe",
		InstallerSize:   123,
		InstallerSHA256: strings.Repeat("a", 64),
		BackupID:        backup.ID,
		Attempt:         1,
	}
	if err := writePendingAt(dataDir, pending); err != nil {
		t.Fatal(err)
	}
	if err := appendUpdateHistoryAt(dataDir, UpdateHistoryEntry{
		ID:            pending.HistoryID,
		Operation:     "install",
		FromVersion:   pending.FromVersion,
		ToVersion:     pending.ToVersion,
		StartedAt:     now,
		Stage:         "install",
		Outcome:       "installing",
		InstallerName: pending.InstallerName,
		InstallerSize: pending.InstallerSize,
		BackupID:      pending.BackupID,
		Retryable:     true,
		Attempt:       1,
	}); err != nil {
		t.Fatal(err)
	}

	service := newIsolatedUpdater(t)
	service.dataDir = dataDir
	service.now = func() time.Time { return now.Add(time.Minute) }
	snapshot, err := service.RecoverPendingUpdate()
	if err != nil || !snapshot.Present {
		t.Fatalf("recover pending = %+v err=%v", snapshot, err)
	}
	state := snapshot.State
	if state.Outcome != "rolled_back" || state.Action != "restored_backup" || !state.Retryable || state.Blocked || state.Attempt != 1 {
		t.Fatalf("recovery state = %+v", state)
	}
	restoredSettings, _ := os.ReadFile(filepath.Join(dataDir, "settings.json"))
	restoredAppearance, _ := os.ReadFile(filepath.Join(dataDir, "appearance.json"))
	if string(restoredSettings) != settingsOriginal || string(restoredAppearance) != appearanceOriginal {
		t.Fatalf("recovery did not restore config: settings=%q appearance=%q", restoredSettings, restoredAppearance)
	}
	if _, err := os.Stat(filepath.Join(dataDir, updatePendingRelPath)); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("pending journal survived recovery: %v", err)
	}
	history, err := service.History()
	if err != nil || len(history.Entries) != 1 {
		t.Fatalf("history = %+v err=%v", history, err)
	}
	entry := history.Entries[0]
	if entry.Outcome != "rolled_back" || entry.Stage != "install_interrupted" || entry.RecoveryAction != "restored_backup" || !entry.Retryable {
		t.Fatalf("history entry after recovery = %+v", entry)
	}
	// A second startup must not record another failure or restore again.
	again, err := service.RecoverPendingUpdate()
	if err != nil || !again.Present || again.State.ID != state.ID {
		t.Fatalf("second recovery = %+v err=%v", again, err)
	}
	historyAfter, _ := service.History()
	if len(historyAfter.Entries) != 1 {
		t.Fatalf("second startup duplicated history: %+v", historyAfter.Entries)
	}
}

func TestUpdateDownloadFailuresRetryMetadataBlocksAfterLimit(t *testing.T) {
	release := testRelease("2.5.8", []byte("payload"))
	service := newIsolatedUpdater(t)
	service.client = clientFor(func(request *http.Request) *http.Response {
		return stringResponse(request, http.StatusServiceUnavailable, "")
	})
	for attempt := 1; attempt <= updateMaxAttempts; attempt++ {
		if _, err := service.DownloadWithOptions(context.Background(), release, DownloadOptions{}); err == nil {
			t.Fatalf("attempt %d succeeded unexpectedly", attempt)
		}
		state, err := service.RecoveryStatus()
		if err != nil || !state.Present || state.State.Attempt != attempt {
			t.Fatalf("attempt %d recovery = %+v err=%v", attempt, state, err)
		}
		if wantBlocked := attempt >= updateMaxAttempts; state.State.Blocked != wantBlocked ||
			state.State.Retryable != !wantBlocked {
			t.Fatalf("attempt %d retry metadata = %+v", attempt, state.State)
		}
	}
	history, err := service.History()
	if err != nil {
		t.Fatal(err)
	}
	if len(history.Entries) != updateMaxAttempts {
		t.Fatalf("history entries = %d", len(history.Entries))
	}
	for _, entry := range history.Entries {
		if entry.Outcome != "failed" || entry.Stage != "download" || entry.RecoveryAction == "" {
			t.Fatalf("history entry = %+v", entry)
		}
	}
}

func TestInstallAndQuitLaunchFailureRestoresConfigAndRecordsState(t *testing.T) {
	dataDir := t.TempDir()
	original := `{"language":"en","mode":"proxy"}`
	writeTestConfig(t, dataDir, "settings.json", original)
	installerPath := filepath.Join(dataDir, "LinkPilot-Setup-2.5.8.exe")
	installerBytes := []byte("installer-binary")
	if err := os.WriteFile(installerPath, installerBytes, 0o600); err != nil {
		t.Fatal(err)
	}
	quitCalled := false
	service := newIsolatedUpdater(t)
	service.dataDir = dataDir
	service.quit = func() { quitCalled = true }
	service.launchInstaller = func(path string, pid int) error {
		writeTestConfig(t, dataDir, "settings.json", `{"language":"zh","mode":"tun"}`)
		return errors.New("launch failed")
	}
	if err := service.InstallAndQuit(installerPath); err == nil {
		t.Fatal("launch failure was ignored")
	}
	if quitCalled {
		t.Fatal("app quit after launch failure")
	}
	restored, _ := os.ReadFile(filepath.Join(dataDir, "settings.json"))
	if string(restored) != original {
		t.Fatalf("config after launch failure = %q", restored)
	}
	state, err := service.RecoveryStatus()
	if err != nil || !state.Present || state.State.Stage != "launch" ||
		state.State.Outcome != "rolled_back" || state.State.Action != "restored_backup" || !state.State.Retryable {
		t.Fatalf("recovery = %+v err=%v", state, err)
	}
	if _, err := os.Stat(filepath.Join(dataDir, updatePendingRelPath)); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("pending journal left after launch failure: %v", err)
	}
	history, err := service.History()
	if err != nil || len(history.Entries) != 1 {
		t.Fatalf("history = %+v err=%v", history, err)
	}
	entry := history.Entries[0]
	sum := sha256.Sum256(installerBytes)
	if entry.ToVersion != "v2.5.8" || entry.Outcome != "rolled_back" ||
		entry.InstallerName != "LinkPilot-Setup-2.5.8.exe" ||
		entry.InstallerSize != int64(len(installerBytes)) ||
		entry.InstallerSHA256 != hex.EncodeToString(sum[:]) ||
		entry.BackupID == "" || entry.RecoveryAction != "restored_backup" || !entry.Retryable {
		t.Fatalf("history entry = %+v", entry)
	}
	if progress := service.Progress(); progress.State != "failed" || progress.Stage != "launch" {
		t.Fatalf("progress = %+v", progress)
	}
}

func TestUpdateRelaunchFailureAndSuccessMetadata(t *testing.T) {
	now := time.Date(2027, 1, 2, 3, 4, 5, 0, time.UTC)
	dataDir := t.TempDir()
	writeTestConfig(t, dataDir, "settings.json", `{"language":"en"}`)
	service := newIsolatedUpdater(t)
	service.dataDir = dataDir

	makePending := func(suffix string) UpdatePendingJournal {
		pending := UpdatePendingJournal{
			SchemaVersion: updateSchemaVersion,
			ID:            "pending-" + suffix,
			HistoryID:     "update-" + suffix,
			CreatedAt:     now,
			FromVersion:   "0.1.22",
			ToVersion:     "v2.5.8",
			InstallerPath: filepath.Join(dataDir, "LinkPilot-Setup-2.5.8.exe"),
			InstallerName: "LinkPilot-Setup-2.5.8.exe",
			Attempt:       1,
		}
		if err := appendUpdateHistoryAt(dataDir, UpdateHistoryEntry{
			ID:          pending.HistoryID,
			Operation:   "install",
			FromVersion: pending.FromVersion,
			ToVersion:   pending.ToVersion,
			StartedAt:   now,
			Stage:       "install",
			Outcome:     "installing",
			Attempt:     pending.Attempt,
		}); err != nil {
			t.Fatal(err)
		}
		if err := writePendingAt(dataDir, pending); err != nil {
			t.Fatal(err)
		}
		return pending
	}

	failedPending := makePending("relaunch")
	state := resolveRelaunchFailureAt(dataDir, &failedPending, errors.New("spawn failed"), now.Add(time.Minute))
	if state.Outcome != "failed" || state.Action != "manual_relaunch" || state.Stage != "relaunch" || state.Retryable {
		t.Fatalf("relaunch failure state = %+v", state)
	}
	if _, err := os.Stat(filepath.Join(dataDir, updatePendingRelPath)); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("pending journal left after relaunch failure: %v", err)
	}
	history, _ := service.History()
	entry := history.Entries[0]
	if entry.ID != failedPending.HistoryID || entry.Outcome != "failed" || entry.Stage != "relaunch" ||
		entry.RecoveryAction != "manual_relaunch" || entry.DurationMS <= 0 {
		t.Fatalf("relaunch failure history = %+v", entry)
	}

	successPending := makePending("success")
	completeUpdateSuccessAt(dataDir, &successPending, now.Add(2*time.Minute))
	history, _ = service.History()
	var successEntry UpdateHistoryEntry
	for _, item := range history.Entries {
		if item.ID == successPending.HistoryID {
			successEntry = item
		}
	}
	if successEntry.Outcome != "succeeded" || successEntry.Stage != "complete" || successEntry.RecoveryAction != "relaunched" || successEntry.Retryable {
		t.Fatalf("success history = %+v", successEntry)
	}
	if _, err := os.Stat(filepath.Join(dataDir, updatePendingRelPath)); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("pending journal left after success: %v", err)
	}
	if snapshot, _ := service.RecoveryStatus(); snapshot.Present {
		t.Fatalf("recovery notice left after success: %+v", snapshot)
	}
}

func TestVersionFromInstallerFileName(t *testing.T) {
	cases := map[string]string{
		"LinkPilot-Setup-2.5.8.exe":        "v2.5.8",
		"LinkPilot-Setup-2.5.8-rc.1.exe":   "v2.5.8-rc.1",
		"LinkPilot_Setup_2.5.8.exe":        "v2.5.8",
		"LinkPilot-Setup-invalid.exe":      "unknown",
		"LinkPilot_Setup_.exe":             "unknown",
		"other.exe":                        "unknown",
		"LinkPilot-Setup-2.5.8.exe.backup": "unknown",
		"linkpilot-setup-2.5.8.EXE":        "v2.5.8",
	}
	for name, want := range cases {
		if got := versionFromInstallerFileName(name); got != want {
			t.Errorf("versionFromInstallerFileName(%q) = %q, want %q", name, got, want)
		}
	}
}
