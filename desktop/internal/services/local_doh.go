package services

import (
	"context"
	"crypto/tls"
	"crypto/x509"
	"errors"
	"fmt"
	"net"
	"net/url"
	"strconv"
	"strings"
	"sync"
	"time"
)

// LocalDoHStatus is the additive status block for the loopback DoH endpoint
// and its Chrome policy. It is included in DNSStatusSnapshot only when the
// feature is enabled or has state to report.
type LocalDoHStatus struct {
	Enabled       bool   `json:"enabled"`
	Running       bool   `json:"running"`
	Port          int    `json:"port"`
	URL           string `json:"url,omitempty"`
	PolicyApplied bool   `json:"policy_applied"`
	Error         string `json:"error,omitempty"`
}

type localDoHRuntimeState struct {
	running               bool
	port                  int
	url                   string
	policyApplied         bool
	activeCAFingerprint   string
	activeLeafFingerprint string
	lastError             string
}

type localDoHConfigureFunc func(ctx context.Context, payload map[string]any) (string, error)

// localDoHService owns the certificate manager, Chrome policy manager and
// health state for one desktop installation. It is shared across engine
// start/stop so the policy can be applied only after a healthy start and
// cleaned up on every exit path.
type localDoHService struct {
	mu          sync.Mutex
	certs       *localDoHCertManager
	policy      *chromePolicyManager
	healthCheck func(ctx context.Context, endpoint string, caDER []byte) error
	state       localDoHRuntimeState
}

func newLocalDoHService(baseDir string, registry chromePolicyRegistry) *localDoHService {
	if strings.TrimSpace(baseDir) == "" {
		baseDir = settingsDirectory()
	}
	return &localDoHService{
		certs:       newLocalDoHCertManager(baseDir),
		policy:      newChromePolicyManager(baseDir, registry),
		healthCheck: verifyLocalDoHHealth,
	}
}

func localDoHURL(port int) string {
	return fmt.Sprintf("https://127.0.0.1:%d/dns-query", port)
}

// recoverStalePolicy removes policy values and any leftover runtime
// certificate/key directory after an unclean exit. Persistent certificate
// files are intentionally kept so an enabled feature can reuse its chain after
// restart; callers remove them when the persisted feature setting is disabled.
func (s *localDoHService) recoverStalePolicy() error {
	if s == nil {
		return nil
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	policyErr := s.policy.Cleanup()
	runtimeErr := s.certs.CleanupRuntime()
	if err := errors.Join(policyErr, runtimeErr); err != nil {
		s.state.lastError = err.Error()
		return err
	}
	s.state = localDoHRuntimeState{}
	return nil
}

// removePersistentCertificates deletes the persistent CA/leaf directory after
// stale-policy recovery when the feature is disabled.
func (s *localDoHService) removePersistentCertificates() error {
	if s == nil {
		return nil
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.certs.RemoveAll()
}

// recoverStartup performs stale policy/runtime cleanup and removes persistent
// certificate files when the persisted feature setting is disabled. When the
// feature is still enabled, the chain is retained for restart reuse.
func (s *localDoHService) recoverStartup(featureEnabled bool) error {
	if err := s.recoverStalePolicy(); err != nil {
		return err
	}
	if featureEnabled {
		return nil
	}
	return s.removePersistentCertificates()
}

// prepareStart generates/reuses the install certificates, materializes the
// short-lived runtime key for the engine, and returns the local_doh start
// payload. The caller must either activate the returned material or call
// cleanup.
func (s *localDoHService) prepareStart(port int) (map[string]any, localDoHMaterial, error) {
	if s == nil {
		return nil, localDoHMaterial{}, errors.New("本地 DoH 服务未初始化")
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	material, err := s.certs.Ensure()
	if err != nil {
		_ = s.certs.CleanupRuntime()
		s.state.running = false
		s.state.policyApplied = false
		s.state.lastError = err.Error()
		return nil, localDoHMaterial{}, fmt.Errorf("准备本地 DoH 证书失败：%w", err)
	}
	payload := map[string]any{
		"listen_host": "127.0.0.1",
		"port":        port,
		"path":        "/dns-query",
		"cert_file":   material.CertFile,
		"key_file":    material.KeyFile,
	}
	s.state.running = false
	s.state.policyApplied = false
	s.state.port = port
	s.state.url = ""
	s.state.lastError = ""
	return payload, material, nil
}

// activate verifies the engine's reported endpoint with a real TLS handshake
// against the generated root CA and then writes the Chrome policy. On any
// failure the runtime key material is removed and the error is left in status.
func (s *localDoHService) activate(ctx context.Context, port int, endpoint string, material localDoHMaterial) error {
	if s == nil {
		return errors.New("本地 DoH 服务未初始化")
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	defer func() { _ = s.certs.CleanupRuntime() }()
	fail := func(err error) error {
		// A failed activation must not leave Chrome policy or generated
		// certificate files behind. If policy cleanup fails, keep certificate
		// files and ownership state so a later retry can clean both.
		if cleanupErr := s.policy.Cleanup(); cleanupErr != nil {
			err = fmt.Errorf("%w；清理 Chrome 策略失败：%v", err, cleanupErr)
		} else if removeErr := s.certs.RemoveAll(); removeErr != nil {
			err = fmt.Errorf("%w；清理本地 DoH 证书失败：%v", err, removeErr)
		}
		s.state.running = false
		s.state.policyApplied = false
		s.state.url = ""
		s.state.activeCAFingerprint = ""
		s.state.activeLeafFingerprint = ""
		s.state.lastError = err.Error()
		return err
	}
	expected := localDoHURL(port)
	if endpoint != expected {
		return fail(fmt.Errorf("聚合核心未提供预期的本地 DoH 端点（实际 %q，预期 %q）", endpoint, expected))
	}
	healthCtx, cancel := context.WithTimeout(ctx, 5*time.Second)
	defer cancel()
	check := s.healthCheck
	if check == nil {
		check = verifyLocalDoHHealth
	}
	if err := check(healthCtx, endpoint, material.CADER); err != nil {
		return fail(fmt.Errorf("本地 DoH 健康检查失败：%w", err))
	}
	if err := s.policy.Apply(material.CADER, port); err != nil {
		return fail(fmt.Errorf("应用 Chrome DNS 策略失败：%w", err))
	}
	s.state.running = true
	s.state.port = port
	s.state.url = endpoint
	s.state.policyApplied = true
	s.state.activeCAFingerprint = material.CAFingerprint
	s.state.activeLeafFingerprint = material.LeafFingerprint
	s.state.lastError = ""
	return nil
}

func localDoHHotPayload(port int, material localDoHMaterial) map[string]any {
	return map[string]any{
		"enabled":     true,
		"listen_host": "127.0.0.1",
		"port":        port,
		"path":        "/dns-query",
		"cert_file":   material.CertFile,
		"key_file":    material.KeyFile,
	}
}

// hotDisable removes LinkPilot-owned Chrome policy values while the loopback
// listener is still running, then closes the listener and finally deletes the
// persistent certificate chain. A policy-cleanup failure keeps the listener,
// certificate files and ownership state intact for retry; a listener-close
// failure restores policy from the persisted root CA so the running listener
// stays consistent with Chrome.
func (s *localDoHService) hotDisable(ctx context.Context, configure localDoHConfigureFunc) error {
	if s == nil {
		return nil
	}
	if configure == nil {
		return errors.New("本地 DoH 热更新通道未初始化")
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	previous := s.state
	running := previous.running
	if err := s.policy.Cleanup(); err != nil {
		wrapped := fmt.Errorf("清理 Chrome 策略失败：%w", err)
		s.state.lastError = wrapped.Error()
		return wrapped
	}
	s.state.policyApplied = false
	if running {
		if _, err := configure(ctx, map[string]any{"enabled": false}); err != nil {
			wrapped := fmt.Errorf("关闭本地 DoH 监听失败：%w", err)
			if restoreErr := s.restorePolicyLocked(previous.port); restoreErr != nil {
				wrapped = fmt.Errorf("%w；恢复 Chrome 策略失败：%v", wrapped, restoreErr)
				s.state.running = true
				s.state.policyApplied = false
			} else {
				s.state.running = true
				s.state.port = previous.port
				s.state.url = previous.url
				s.state.policyApplied = true
				s.state.activeCAFingerprint = previous.activeCAFingerprint
				s.state.activeLeafFingerprint = previous.activeLeafFingerprint
			}
			s.state.lastError = wrapped.Error()
			return wrapped
		}
		s.state.running = false
		s.state.url = ""
		s.state.activeCAFingerprint = ""
		s.state.activeLeafFingerprint = ""
	}
	// Policy and listener are already safely cleaned. A certificate-directory
	// removal failure must not roll the persisted setting back to enabled with
	// no running listener; record it in status instead.
	if err := s.certs.RemoveAll(); err != nil {
		s.state.running = false
		s.state.policyApplied = false
		s.state.url = ""
		s.state.lastError = fmt.Sprintf("清理本地 DoH 证书失败：%v", err)
		return nil
	}
	s.state = localDoHRuntimeState{}
	return nil
}

// restorePolicyLocked re-applies Chrome policy from the persisted certificate
// chain while a listener is still serving that chain.
func (s *localDoHService) restorePolicyLocked(port int) error {
	material, err := s.certs.MaterializePersisted()
	if err != nil {
		_ = s.certs.CleanupRuntime()
		return err
	}
	defer func() { _ = s.certs.CleanupRuntime() }()
	return s.policy.Apply(material.CADER, port)
}

// hotChangePort rebinds the running loopback listener to a new port and
// updates Chrome policy/state to the actual engine-reported endpoint. On a
// bind failure the engine keeps the previous listener and the previous port
// remains reported; on later failure the previous listener and policy are
// restored before returning an error.
func (s *localDoHService) hotChangePort(ctx context.Context, port int, configure localDoHConfigureFunc) error {
	if s == nil {
		return nil
	}
	if configure == nil {
		return errors.New("本地 DoH 热更新通道未初始化")
	}
	s.mu.Lock()
	if !s.state.running {
		cleanupErr := s.cleanupLocked()
		s.mu.Unlock()
		return cleanupErr
	}
	previous := s.state
	material, err := s.certs.Ensure()
	if err != nil {
		wrapped := fmt.Errorf("准备本地 DoH 证书失败：%w", err)
		s.state.lastError = wrapped.Error()
		s.mu.Unlock()
		_ = s.certs.CleanupRuntime()
		return wrapped
	}
	endpoint, err := configure(ctx, localDoHHotPayload(port, material))
	if err != nil {
		_ = s.certs.CleanupRuntime()
		wrapped := fmt.Errorf("切换本地 DoH 端口失败：%w", err)
		s.state.lastError = wrapped.Error()
		s.mu.Unlock()
		return wrapped
	}
	fail := func(cause error) error {
		_, restoreErr := configure(ctx, localDoHHotPayload(previous.port, material))
		if restoreErr == nil {
			restoreErr = s.policy.Apply(material.CADER, previous.port)
		}
		_ = s.certs.CleanupRuntime()
		if restoreErr != nil {
			s.state.running = false
			s.state.url = ""
			s.state.policyApplied = false
			cause = fmt.Errorf("%w；恢复原本地 DoH 监听失败：%v", cause, restoreErr)
		} else {
			s.state.running = true
			s.state.port = previous.port
			s.state.url = localDoHURL(previous.port)
			s.state.policyApplied = true
			s.state.activeCAFingerprint = material.CAFingerprint
			s.state.activeLeafFingerprint = material.LeafFingerprint
		}
		s.state.lastError = cause.Error()
		s.mu.Unlock()
		return cause
	}
	expected := localDoHURL(port)
	if endpoint != expected {
		return fail(fmt.Errorf("聚合核心未提供预期的本地 DoH 端点（实际 %q，预期 %q）", endpoint, expected))
	}
	healthCtx, cancel := context.WithTimeout(ctx, 5*time.Second)
	defer cancel()
	check := s.healthCheck
	if check == nil {
		check = verifyLocalDoHHealth
	}
	if err := check(healthCtx, endpoint, material.CADER); err != nil {
		return fail(fmt.Errorf("本地 DoH 健康检查失败：%w", err))
	}
	if err := s.policy.Apply(material.CADER, port); err != nil {
		return fail(fmt.Errorf("应用 Chrome DNS 策略失败：%w", err))
	}
	s.state.running = true
	s.state.port = port
	s.state.url = endpoint
	s.state.policyApplied = true
	s.state.activeCAFingerprint = material.CAFingerprint
	s.state.activeLeafFingerprint = material.LeafFingerprint
	s.state.lastError = ""
	_ = s.certs.CleanupRuntime()
	s.mu.Unlock()
	return nil
}

// renew rotates the persistent leaf/root certificate when it is near expiry
// (or when a previous rotation was not fully applied), reloads the running
// engine listener in place, validates the new chain, and re-applies policy only
// when the root CA changed. It returns true when a renewal was applied.
func (s *localDoHService) renew(ctx context.Context, now time.Time, configure localDoHConfigureFunc) (bool, error) {
	if s == nil {
		return false, nil
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	if !s.state.running || configure == nil {
		return false, nil
	}
	needsRotation, persistedCA, persistedLeaf := s.certs.rotationStatus(now)
	if !needsRotation &&
		persistedCA == s.state.activeCAFingerprint &&
		persistedLeaf == s.state.activeLeafFingerprint {
		return false, nil
	}
	// Preserve the active persistent chain when available so a failed renewal
	// can restore the exact certificate matching still-applied Chrome policy.
	// Missing/corrupt files yield an invalid snapshot; renewal still repairs
	// them, but any post-configure failure falls back to stopping the listener
	// and cleaning owned policy instead of trying to restore an unusable chain.
	snapshot := s.certs.snapshotPersistent()
	material, err := s.certs.Ensure()
	if err != nil {
		wrapped := fmt.Errorf("轮换本地 DoH 证书失败：%w", err)
		if snapshot.valid {
			if restoreErr := s.certs.restorePersistent(snapshot); restoreErr != nil {
				wrapped = fmt.Errorf("%w；恢复原证书失败：%v", wrapped, restoreErr)
			}
		}
		_ = s.certs.CleanupRuntime()
		s.state.lastError = wrapped.Error()
		return false, wrapped
	}
	defer func() { _ = s.certs.CleanupRuntime() }()
	port := s.state.port
	endpoint, err := configure(ctx, localDoHHotPayload(port, material))
	if err != nil {
		// The engine keeps the previous listener/certificate on configure
		// failure; restore persistent files when possible so they still match
		// the active certificate.
		wrapped := fmt.Errorf("向聚合核心加载轮换后的本地 DoH 证书失败：%w", err)
		if snapshot.valid {
			if restoreErr := s.certs.restorePersistent(snapshot); restoreErr != nil {
				wrapped = fmt.Errorf("%w；恢复原证书失败：%v", wrapped, restoreErr)
			}
		}
		s.state.lastError = wrapped.Error()
		return false, wrapped
	}
	rollback := func(cause error) (bool, error) {
		// The engine now serves the rotated certificate. Restore the previous
		// chain and reload it on the same port so the listener matches the
		// still-active Chrome policy when a valid snapshot exists.
		var rollbackErr error
		if snapshot.valid {
			restoreErr := s.certs.restorePersistent(snapshot)
			if restoreErr == nil {
				previous, materialErr := s.certs.MaterializePersisted()
				if materialErr != nil {
					restoreErr = materialErr
				} else if _, configureErr := configure(ctx, localDoHHotPayload(port, previous)); configureErr != nil {
					restoreErr = fmt.Errorf("重新加载原证书失败：%w", configureErr)
				}
			}
			if restoreErr == nil {
				wrapped := fmt.Errorf("%w；已回滚到轮换前的本地 DoH 证书", cause)
				s.state.lastError = wrapped.Error()
				return false, wrapped
			}
			rollbackErr = restoreErr
		} else {
			rollbackErr = errors.New("持久化证书缺失或不完整，没有可回滚的旧证书链")
		}
		// Last resort: stop the listener and remove only LinkPilot-owned
		// policy values so Chrome is never pointed at a mismatched cert.
		if _, disableErr := configure(ctx, map[string]any{"enabled": false}); disableErr != nil {
			rollbackErr = fmt.Errorf("%w；关闭本地 DoH 监听失败：%v", rollbackErr, disableErr)
		} else {
			s.state.running = false
			s.state.url = ""
			s.state.policyApplied = false
			s.state.activeCAFingerprint = ""
			s.state.activeLeafFingerprint = ""
		}
		if cleanupErr := s.policy.Cleanup(); cleanupErr != nil {
			rollbackErr = fmt.Errorf("%w；清理 Chrome 策略失败：%v", rollbackErr, cleanupErr)
		} else if removeErr := s.certs.RemoveAll(); removeErr != nil {
			rollbackErr = fmt.Errorf("%w；清理本地 DoH 证书失败：%v", rollbackErr, removeErr)
		}
		combined := fmt.Errorf("%w；恢复原证书与策略一致性失败，已尝试关闭监听并清理策略：%v", cause, rollbackErr)
		s.state.lastError = combined.Error()
		return false, combined
	}
	expected := localDoHURL(port)
	if endpoint != expected {
		return rollback(fmt.Errorf("聚合核心未提供预期的本地 DoH 端点（实际 %q，预期 %q）", endpoint, expected))
	}
	healthCtx, cancel := context.WithTimeout(ctx, 5*time.Second)
	defer cancel()
	check := s.healthCheck
	if check == nil {
		check = verifyLocalDoHHealth
	}
	if err := check(healthCtx, endpoint, material.CADER); err != nil {
		return rollback(fmt.Errorf("轮换后本地 DoH 健康检查失败：%w", err))
	}
	if material.CAFingerprint != s.state.activeCAFingerprint || !s.state.policyApplied {
		if err := s.policy.Apply(material.CADER, port); err != nil {
			return rollback(fmt.Errorf("轮换根 CA 后应用 Chrome DNS 策略失败：%w", err))
		}
	}
	s.state.url = endpoint
	s.state.policyApplied = true
	s.state.activeCAFingerprint = material.CAFingerprint
	s.state.activeLeafFingerprint = material.LeafFingerprint
	s.state.lastError = ""
	return true, nil
}

// cleanup removes only LinkPilot-owned Chrome policy values and runtime key
// material. It is idempotent and safe to call on stop, disable, shutdown and
// startup recovery.
func (s *localDoHService) cleanup() error {
	if s == nil {
		return nil
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.cleanupLocked()
}

func (s *localDoHService) cleanupLocked() error {
	policyErr := s.policy.Cleanup()
	runtimeErr := s.certs.CleanupRuntime()
	if policyErr == nil && runtimeErr == nil {
		s.state = localDoHRuntimeState{}
		return nil
	}
	s.state.running = false
	s.state.url = ""
	s.state.policyApplied = false
	s.state.activeCAFingerprint = ""
	s.state.activeLeafFingerprint = ""
	err := errors.Join(policyErr, runtimeErr)
	if err != nil {
		s.state.lastError = err.Error()
	}
	return err
}

// cleanupPolicyForStop removes owned Chrome policy values before the engine
// and local DoH listener are stopped. On failure it leaves the listener and
// state untouched so Chrome keeps pointing at a live endpoint and Stop can be
// retried after the privileged helper is available.
func (s *localDoHService) cleanupPolicyForStop() error {
	if s == nil {
		return nil
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	if err := s.policy.Cleanup(); err != nil {
		wrapped := fmt.Errorf("清理 Chrome 策略失败：%w", err)
		s.state.lastError = wrapped.Error()
		return wrapped
	}
	s.state.policyApplied = false
	s.state.lastError = ""
	return nil
}

// retainRunningAfterRollback records that the engine/listener was intentionally
// left running because owned Chrome policy could not be cleaned before stopping
// it. Chrome therefore still points at a live endpoint and the next Stop or
// disable retries policy cleanup.
func (s *localDoHService) retainRunningAfterRollback(port int) {
	if s == nil {
		return
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	s.state.running = true
	s.state.port = port
	s.state.url = localDoHURL(port)
	if s.state.lastError == "" {
		s.state.lastError = "回滚时未能清理 Chrome 策略，已保持本地 DoH 监听运行以便重试"
	}
}

// abortPrepared cleans up after a failed engine start. It removes generated
// certificates when policy cleanup succeeds; a policy failure retains both
// ownership state and certificate files for a later retry.
func (s *localDoHService) abortPrepared() error {
	if s == nil {
		return nil
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	policyErr := s.policy.Cleanup()
	runtimeErr := s.certs.CleanupRuntime()
	var removeErr error
	if policyErr == nil {
		removeErr = s.certs.RemoveAll()
	}
	if policyErr == nil && runtimeErr == nil && removeErr == nil {
		s.state = localDoHRuntimeState{}
		return nil
	}
	s.state.running = false
	s.state.url = ""
	s.state.policyApplied = false
	s.state.activeCAFingerprint = ""
	s.state.activeLeafFingerprint = ""
	err := errors.Join(policyErr, runtimeErr, removeErr)
	if err != nil {
		s.state.lastError = err.Error()
	}
	return err
}

func (s *localDoHService) isRunning() bool {
	if s == nil {
		return false
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.state.running
}

func (s *localDoHService) status(settings AppSettings) *LocalDoHStatus {
	if s == nil {
		return nil
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	enabled := settings.LocalDoHEnabled
	port := settings.LocalDoHPort
	if port == 0 {
		port = LocalDoHDefaultPort
	}
	running := enabled && s.state.running
	policyApplied := enabled && s.state.policyApplied
	if !enabled && !s.state.running && !s.state.policyApplied && s.state.lastError == "" {
		return nil
	}
	status := &LocalDoHStatus{
		Enabled:       enabled,
		Running:       running,
		Port:          port,
		PolicyApplied: policyApplied,
		Error:         s.state.lastError,
	}
	if running {
		status.Port = s.state.port
		status.URL = s.state.url
	}
	return status
}

// verifyLocalDoHHealth performs a real TLS handshake against the loopback
// endpoint, verifying the leaf certificate with the per-install root CA.
func verifyLocalDoHHealth(ctx context.Context, endpoint string, caDER []byte) error {
	parsed, err := url.Parse(endpoint)
	if err != nil {
		return fmt.Errorf("解析本地 DoH 地址失败：%w", err)
	}
	if parsed.Scheme != "https" || parsed.Hostname() != "127.0.0.1" || parsed.Path != "/dns-query" {
		return fmt.Errorf("本地 DoH 地址不是 loopback HTTPS 端点：%s", endpoint)
	}
	port, err := strconv.Atoi(parsed.Port())
	if err != nil || port < 1 || port > 65535 {
		return fmt.Errorf("本地 DoH 端口无效：%s", endpoint)
	}
	caCert, err := x509.ParseCertificate(caDER)
	if err != nil {
		return fmt.Errorf("解析本地 DoH 根 CA 失败：%w", err)
	}
	roots := x509.NewCertPool()
	roots.AddCert(caCert)
	dialer := &tls.Dialer{
		NetDialer: &net.Dialer{Timeout: 2 * time.Second},
		Config: &tls.Config{
			RootCAs:    roots,
			ServerName: "127.0.0.1",
			MinVersion: tls.VersionTLS12,
		},
	}
	conn, err := dialer.DialContext(ctx, "tcp4", parsed.Host)
	if err != nil {
		return err
	}
	return conn.Close()
}

func settingsFieldsAffectLocalDoH(fields []string) bool {
	for _, field := range fields {
		if field == "local_doh_enabled" || field == "local_doh_port" {
			return true
		}
	}
	return false
}

func requestedLocalDoHFields(fields []string) []string {
	result := make([]string, 0, 2)
	seen := map[string]bool{}
	for _, field := range fields {
		if (field == "local_doh_enabled" || field == "local_doh_port") && !seen[field] {
			seen[field] = true
			result = append(result, field)
		}
	}
	return result
}

func (s *EngineService) configureLocalDoHListener(ctx context.Context, payload map[string]any) (string, error) {
	if s.localDoHConfigure != nil {
		return s.localDoHConfigure(ctx, payload)
	}
	if s.client == nil {
		return "", errors.New("聚合核心客户端未初始化")
	}
	var result struct {
		Endpoint string `json:"endpoint"`
	}
	if err := s.client.Request(ctx, "local_doh.configure", payload, &result); err != nil {
		return "", err
	}
	return result.Endpoint, nil
}

// reconcileLocalDoHSettings reacts to a persisted local_doh_* update. When the
// local DoH listener is active, disabling closes it immediately and a port
// change rebinds it without an engine restart, updating policy and status to
// the actual listener. Changes made while inactive are applied on next start.
func (s *EngineService) reconcileLocalDoHSettings(before, updated AppSettings, fields []string) error {
	if s == nil || s.localDoH == nil || !settingsFieldsAffectLocalDoH(fields) {
		return nil
	}
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	configure := s.configureLocalDoHListener
	if !updated.LocalDoHEnabled {
		return s.localDoH.hotDisable(ctx, configure)
	}
	if before.LocalDoHEnabled && before.LocalDoHPort == updated.LocalDoHPort {
		return nil
	}
	if s.localDoH.isRunning() {
		return s.localDoH.hotChangePort(ctx, updated.LocalDoHPort, configure)
	}
	if err := s.localDoH.cleanup(); err != nil {
		return fmt.Errorf("更新本地 DoH 设置时清理旧状态失败：%w", err)
	}
	return nil
}

const localDoHRenewalPollInterval = 30 * time.Minute

func (s *EngineService) watchLocalDoHRenewal(stop <-chan struct{}) {
	defer close(s.localDoHRenewalDone)
	ticker := time.NewTicker(localDoHRenewalPollInterval)
	defer ticker.Stop()
	s.runLocalDoHRenewalMonitor(stop, ticker.C)
}

func (s *EngineService) runLocalDoHRenewalMonitor(stop <-chan struct{}, ticks <-chan time.Time) {
	for {
		select {
		case <-stop:
			return
		case now := <-ticks:
			s.mu.Lock()
			closing := s.closing
			s.mu.Unlock()
			if closing {
				return
			}
			ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
			_, _ = s.renewLocalDoHIfNeeded(ctx, now)
			cancel()
		}
	}
}

// renewLocalDoHIfNeeded checks the persisted certificate chain at now and
// reloads the running engine plus Chrome policy when leaf or root rotation is
// due. The lifecycle gate serializes it with start/stop/settings changes.
func (s *EngineService) renewLocalDoHIfNeeded(ctx context.Context, now time.Time) (bool, error) {
	if s == nil || s.localDoH == nil {
		return false, nil
	}
	if ctx == nil {
		ctx = context.Background()
	}
	if s.lifecycleGate != nil {
		if err := s.acquireLifecycle(ctx); err != nil {
			return false, err
		}
		defer s.releaseLifecycle()
	}
	s.mu.Lock()
	closing := s.closing
	s.mu.Unlock()
	if closing {
		return false, nil
	}
	rotated, err := s.localDoH.renew(ctx, now, s.configureLocalDoHListener)
	if err != nil {
		if s.logs != nil {
			s.logs.RecordEvent("local_doh", "renewal_failed", map[string]any{"message": err.Error()})
		}
		return false, err
	}
	if rotated && s.logs != nil {
		s.logs.RecordEvent("local_doh", "renewed", map[string]any{"at": now.UTC().Format(time.RFC3339)})
	}
	return rotated, nil
}

func (s *EngineService) localDoHStatus() *LocalDoHStatus {
	if s == nil || s.localDoH == nil {
		return nil
	}
	var settings AppSettings
	if s.settings != nil {
		settings = s.settings.Get()
	}
	return s.localDoH.status(settings)
}
