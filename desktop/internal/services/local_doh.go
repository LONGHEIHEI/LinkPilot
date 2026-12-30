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
	running       bool
	port          int
	url           string
	policyApplied bool
	lastError     string
}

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

// recoverStalePolicy removes policy values left behind by an unclean exit.
// The engine must be started again before a new policy is written.
func (s *localDoHService) recoverStalePolicy() error {
	if s == nil {
		return nil
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	if err := s.policy.Cleanup(); err != nil {
		s.state.lastError = err.Error()
		return err
	}
	s.state = localDoHRuntimeState{}
	return nil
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
		s.state.running = false
		s.state.policyApplied = false
		s.state.url = ""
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
	s.state.lastError = ""
	return nil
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
	policyErr := s.policy.Cleanup()
	runtimeErr := s.certs.CleanupRuntime()
	if policyErr == nil && runtimeErr == nil {
		s.state = localDoHRuntimeState{}
		return nil
	}
	s.state.running = false
	s.state.url = ""
	s.state.policyApplied = false
	err := errors.Join(policyErr, runtimeErr)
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

// reconcileLocalDoHSettings reacts to a persisted local_doh_* update. Disabling
// or changing the endpoint while the engine is running removes the old policy
// immediately; the new endpoint is applied on the next engine start.
func (s *EngineService) reconcileLocalDoHSettings(before, updated AppSettings, fields []string) error {
	if s == nil || s.localDoH == nil || !settingsFieldsAffectLocalDoH(fields) {
		return nil
	}
	if !updated.LocalDoHEnabled {
		if err := s.localDoH.cleanup(); err != nil {
			return fmt.Errorf("关闭本地 DoH 时清理失败：%w", err)
		}
		return nil
	}
	if before.LocalDoHEnabled && before.LocalDoHPort == updated.LocalDoHPort {
		return nil
	}
	if err := s.localDoH.cleanup(); err != nil {
		return fmt.Errorf("更新本地 DoH 设置时清理旧状态失败：%w", err)
	}
	return nil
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
