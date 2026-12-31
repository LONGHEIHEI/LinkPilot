package services

import (
	"context"
	"errors"
	"fmt"
	"net/http"
	"net/url"
	"strings"
	"sync"
	"time"
)

const defaultUpdateHealthTimeout = 5 * time.Second

type UpdateHealthEndpoint struct {
	Label     string `json:"label"`
	Kind      string `json:"kind,omitempty"`
	OK        bool   `json:"ok"`
	Status    int    `json:"status,omitempty"`
	LatencyMS int64  `json:"latency_ms"`
	Error     string `json:"error,omitempty"`
}

type UpdateHealthCheckResult struct {
	OK         bool                   `json:"ok"`
	CheckedAt  time.Time              `json:"checked_at"`
	ReleaseTag string                 `json:"release_tag,omitempty"`
	Endpoints  []UpdateHealthEndpoint `json:"endpoints"`
	Message    string                 `json:"message"`
}

// CheckHealth probes the update release endpoints before downloading. A nil
// release resolves the current channel metadata first and then probes that
// release's installer mirrors. Health failures are returned as a structured
// result (ok=false) so callers can offer retry or an explicit override; only
// invalid release input or cancellation is returned as an error.
func (s *UpdaterService) CheckHealth(ctx context.Context, release *ReleaseInfo) (UpdateHealthCheckResult, error) {
	if ctx == nil {
		ctx = context.Background()
	}
	result := UpdateHealthCheckResult{
		CheckedAt: s.updateNow(),
		Endpoints: []UpdateHealthEndpoint{},
	}
	var selected ReleaseInfo
	if release != nil {
		selected = *release
		if len(selected.InstallerURLs) > 0 {
			selected.InstallerURLs = append([]string(nil), selected.InstallerURLs...)
		}
		if err := validateReleaseInfoForEdition(selected, s.edition); err != nil {
			return result, err
		}
	} else {
		checked, err := s.Check()
		if err != nil {
			if ctx.Err() != nil {
				return result, ctx.Err()
			}
			result.Message = "无法读取更新源信息：" + sanitizeUpdateErrorSummary("", err.Error())
			return result, nil
		}
		selected = checked.Release
		result.ReleaseTag = selected.TagName
	}
	result.ReleaseTag = selected.TagName
	// Only official validated mirror URLs are probed. Check() already validated
	// its release; explicit releases were validated above.
	timeout := s.healthTimeout
	if timeout <= 0 {
		timeout = defaultUpdateHealthTimeout
	}
	checkCtx, cancel := context.WithTimeout(ctx, timeout)
	defer cancel()
	var endpoints []UpdateHealthEndpoint
	if s.healthCheck != nil {
		endpoints = s.healthCheck(checkCtx, append([]string(nil), selected.InstallerURLs...))
	} else {
		endpoints = s.probeUpdateEndpoints(checkCtx, selected.InstallerURLs)
	}
	if endpoints == nil {
		endpoints = []UpdateHealthEndpoint{}
	}
	result.Endpoints = endpoints
	for _, endpoint := range endpoints {
		if endpoint.OK {
			result.OK = true
			break
		}
	}
	if result.OK {
		result.Message = "更新源连接正常"
	} else {
		result.Message = "无法连接任何更新源，请检查网络或代理设置后重试"
	}
	if ctx.Err() != nil {
		return result, ctx.Err()
	}
	return result, nil
}

func (s *UpdaterService) probeUpdateEndpoints(ctx context.Context, targets []string) []UpdateHealthEndpoint {
	results := make([]UpdateHealthEndpoint, len(targets))
	var wait sync.WaitGroup
	for index, target := range targets {
		wait.Add(1)
		go func(index int, target string) {
			defer wait.Done()
			results[index] = s.probeUpdateEndpoint(ctx, target)
		}(index, target)
	}
	wait.Wait()
	return results
}

func (s *UpdaterService) probeUpdateEndpoint(ctx context.Context, target string) UpdateHealthEndpoint {
	endpoint := UpdateHealthEndpoint{Label: updateMirrorLabel(target), Kind: "installer"}
	start := time.Now()
	status, err := s.probeUpdateEndpointRequest(ctx, target, http.MethodHead)
	if err != nil && status == 0 {
		endpoint.LatencyMS = time.Since(start).Milliseconds()
		endpoint.Error = formatUpdateHealthError(err)
		return endpoint
	}
	if status == http.StatusForbidden || status == http.StatusMethodNotAllowed ||
		status == http.StatusNotImplemented || status == http.StatusBadRequest {
		status, err = s.probeUpdateEndpointRequest(ctx, target, http.MethodGet)
	}
	endpoint.LatencyMS = time.Since(start).Milliseconds()
	endpoint.Status = status
	if err != nil {
		endpoint.Error = formatUpdateHealthError(err)
		return endpoint
	}
	if status == http.StatusOK || status == http.StatusPartialContent ||
		(status >= 300 && status < 400) {
		endpoint.OK = true
		return endpoint
	}
	endpoint.Error = fmt.Sprintf("HTTP %d", status)
	return endpoint
}

func (s *UpdaterService) probeUpdateEndpointRequest(ctx context.Context, target, method string) (int, error) {
	request, err := http.NewRequestWithContext(ctx, method, target, nil)
	if err != nil {
		return 0, err
	}
	request.Header.Set("User-Agent", "LinkPilot-Updater")
	request.Header.Set("Accept", "application/octet-stream")
	request.Header.Set("Accept-Encoding", "identity")
	if method == http.MethodGet {
		request.Header.Set("Range", "bytes=0-0")
	}
	response, err := s.client.Do(request)
	if err != nil {
		return 0, err
	}
	defer response.Body.Close()
	// We only need status/headers; close the body without downloading the
	// installer on servers that ignore HEAD or Range.
	if method == http.MethodGet && response.StatusCode == http.StatusPartialContent {
		_, _ = response.Body.Read(make([]byte, 1))
	}
	return response.StatusCode, nil
}

func formatUpdateHealthError(err error) string {
	if err == nil {
		return ""
	}
	cause := err
	var urlErr *url.Error
	if errors.As(err, &urlErr) && urlErr.Err != nil {
		cause = urlErr.Err
	}
	if errors.Is(cause, context.DeadlineExceeded) {
		return "请求超时"
	}
	if errors.Is(cause, context.Canceled) {
		return "请求已取消"
	}
	message := cause.Error()
	// Transport errors can include the full URL in some wrappers; keep only the
	// sanitized summary and never expose query strings or credentials.
	if index := strings.Index(message, "https://"); index >= 0 {
		message = message[:index]
	}
	message = sanitizeUpdateErrorSummary("", message)
	if message == "" {
		return "网络请求失败"
	}
	return message
}
