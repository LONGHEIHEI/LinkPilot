// Package chromepolicy owns the narrow, validated Chrome policy registry
// operations exposed to the privileged LinkPilot Core Service. It never
// accepts arbitrary registry roots, paths, SIDs or value names: callers can
// only manage LinkPilot's own Chrome DoH policy values below the Chrome policy
// key of an authenticated or explicitly validated user hive, plus a read-only
// related-value lookup for conflict checks.
package chromepolicy

import (
	"bytes"
	"crypto/x509"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"sort"
	"strconv"
	"strings"
)

const (
	OperationList           = "list"
	OperationSet            = "set"
	OperationDelete         = "delete"
	OperationUserHiveExists = "user_hive_exists"

	ScopeUser           = "user"
	ScopeMachine        = "machine"
	ScopeMachineWOW6432 = "machine_wow6432"

	CodeInvalidParams          = "invalid_params"
	CodeSecurityPolicyRejected = "security_policy_rejected"
	CodeChromePolicyFailed     = "chrome_policy_failed"

	ValueNameMode          = "DnsOverHttpsMode"
	ValueNameTemplates     = "DnsOverHttpsTemplates"
	ValueNameCACertificate = "CACertificatesWithConstraints"

	maxRelatedValueNameLength = 128
	maxPolicyValueLength      = 64 * 1024
)

// Params is the strict request payload for chrome_policy.manage.
type Params struct {
	Operation string `json:"operation"`
	Scope     string `json:"scope,omitempty"`
	Name      string `json:"name,omitempty"`
	Value     string `json:"value,omitempty"`
	TargetSID string `json:"target_sid,omitempty"`
}

// RegistryValue is one value below the Chrome policy key. IsString is false
// for non-REG_SZ values so callers never coerce or own them.
type RegistryValue struct {
	Name     string `json:"name"`
	Data     string `json:"data"`
	IsString bool   `json:"is_string"`
}

// Result is the response payload for chrome_policy.manage.
type Result struct {
	Values []RegistryValue `json:"values,omitempty"`
	Exists bool            `json:"exists,omitempty"`
}

// Error is a typed, user-readable policy operation failure.
type Error struct {
	Code    string
	Message string
	Err     error
}

func (e *Error) Error() string {
	if e == nil {
		return ""
	}
	if e.Err != nil && e.Message != "" {
		return e.Message + "：" + e.Err.Error()
	}
	if e.Message != "" {
		return e.Message
	}
	if e.Err != nil {
		return e.Err.Error()
	}
	return e.Code
}

func (e *Error) Unwrap() error { return e.Err }

func newError(code, message string) *Error {
	return &Error{Code: code, Message: message}
}

func wrapError(code, message string, err error) *Error {
	return &Error{Code: code, Message: message, Err: err}
}

// Registry abstracts the privileged Windows registry access so validation and
// authorization can be tested without touching a real user hive.
type Registry interface {
	ListValues(scope, sid string) ([]RegistryValue, error)
	SetString(scope, sid, name, value string) error
	DeleteValue(scope, sid, name string) error
	UserHiveExists(sid string) bool
}

// Manager validates and executes restricted Chrome policy operations.
type Manager struct {
	registry Registry
}

func NewManager(registry Registry) *Manager {
	if registry == nil {
		registry = DefaultRegistry()
	}
	return &Manager{registry: registry}
}

// Execute authorizes and executes one operation. callerSID must come from the
// authenticated service pipe client token, never from request parameters.
func (m *Manager) Execute(callerSID string, params Params) (Result, error) {
	if m == nil || m.registry == nil {
		return Result{}, newError(CodeChromePolicyFailed, "Chrome 策略服务未初始化")
	}
	caller := strings.TrimSpace(callerSID)
	if !validCanonicalSID(caller) {
		return Result{}, newError(CodeSecurityPolicyRejected, "无法确认已认证的调用用户 SID")
	}
	operation := strings.TrimSpace(params.Operation)
	scope, scopeErr := normalizeScope(params.Scope, operation)
	if scopeErr != nil {
		return Result{}, scopeErr
	}
	switch operation {
	case OperationUserHiveExists:
		return m.userHiveExists(caller, scope, params)
	case OperationList:
		return m.list(caller, scope, params)
	case OperationSet:
		return m.set(caller, scope, params)
	case OperationDelete:
		return m.delete(caller, scope, params)
	default:
		return Result{}, newError(CodeInvalidParams, "不支持的 Chrome 策略操作")
	}
}

func normalizeScope(scope, operation string) (string, error) {
	normalized := strings.ToLower(strings.TrimSpace(scope))
	if normalized == "" {
		if operation == OperationUserHiveExists {
			return ScopeUser, nil
		}
		return "", newError(CodeInvalidParams, "缺少 Chrome 策略作用域")
	}
	switch normalized {
	case ScopeUser, ScopeMachine, ScopeMachineWOW6432:
		return normalized, nil
	default:
		return "", newError(CodeInvalidParams, "不支持的 Chrome 策略作用域")
	}
}

func (m *Manager) userHiveExists(caller, scope string, params Params) (Result, error) {
	if scope != ScopeUser {
		return Result{}, newError(CodeSecurityPolicyRejected, "用户配置单元检查仅支持用户作用域")
	}
	if strings.TrimSpace(params.Name) != "" || strings.TrimSpace(params.Value) != "" {
		return Result{}, newError(CodeInvalidParams, "user_hive_exists 不接受策略名称或值")
	}
	target := strings.TrimSpace(params.TargetSID)
	if !validCanonicalSID(target) {
		return Result{}, newError(CodeInvalidParams, "目标用户 SID 无效")
	}
	return Result{Exists: m.registry.UserHiveExists(target)}, nil
}

func (m *Manager) list(caller, scope string, params Params) (Result, error) {
	if strings.TrimSpace(params.Name) != "" || strings.TrimSpace(params.Value) != "" {
		return Result{}, newError(CodeInvalidParams, "list 不接受策略名称或值")
	}
	if scope != ScopeUser {
		if target := strings.TrimSpace(params.TargetSID); target != "" {
			return Result{}, newError(CodeSecurityPolicyRejected, "计算机级 Chrome 策略不接受目标用户 SID")
		}
		values, err := m.registry.ListValues(scope, "")
		if err != nil {
			return Result{}, wrapError(CodeChromePolicyFailed, "读取计算机级 Chrome 策略失败", err)
		}
		return Result{Values: filterRelatedValues(values)}, nil
	}
	target, err := m.authorizeUserTarget(caller, params.TargetSID)
	if err != nil {
		return Result{}, err
	}
	if err := m.ensureUserHive(target); err != nil {
		return Result{}, err
	}
	values, listErr := m.registry.ListValues(ScopeUser, target)
	if listErr != nil {
		return Result{}, wrapError(CodeChromePolicyFailed, "读取 Chrome 策略失败", listErr)
	}
	return Result{Values: filterRelatedValues(values)}, nil
}

func (m *Manager) set(caller, scope string, params Params) (Result, error) {
	if scope != ScopeUser {
		return Result{}, newError(CodeSecurityPolicyRejected, "拒绝写入计算机级 Chrome 策略")
	}
	target := strings.TrimSpace(params.TargetSID)
	if target != "" {
		if !validCanonicalSID(target) {
			return Result{}, newError(CodeInvalidParams, "目标用户 SID 无效")
		}
		if !strings.EqualFold(target, caller) {
			return Result{}, newError(CodeSecurityPolicyRejected, "拒绝修改其他用户的 Chrome 策略")
		}
	}
	name := strings.TrimSpace(params.Name)
	canonical, ok := managedValueName(name)
	if !ok {
		return Result{}, newError(CodeInvalidParams, "不支持的 Chrome 策略值名称")
	}
	if len(params.Value) > maxPolicyValueLength {
		return Result{}, newError(CodeInvalidParams, "Chrome 策略值过长")
	}
	if err := validateManagedValue(canonical, params.Value); err != nil {
		return Result{}, err
	}
	if err := m.ensureUserHive(caller); err != nil {
		return Result{}, err
	}
	if err := m.registry.SetString(ScopeUser, caller, name, params.Value); err != nil {
		return Result{}, wrapError(CodeChromePolicyFailed, "写入 Chrome 策略失败", err)
	}
	return Result{}, nil
}

func (m *Manager) delete(caller, scope string, params Params) (Result, error) {
	if strings.TrimSpace(params.Value) != "" {
		return Result{}, newError(CodeInvalidParams, "delete 不接受策略值")
	}
	if scope != ScopeUser {
		return Result{}, newError(CodeSecurityPolicyRejected, "拒绝删除计算机级 Chrome 策略")
	}
	target, err := m.authorizeUserTarget(caller, params.TargetSID)
	if err != nil {
		return Result{}, err
	}
	name := strings.TrimSpace(params.Name)
	if !validRelatedValueName(name) {
		return Result{}, newError(CodeInvalidParams, "不支持的 Chrome 策略值名称")
	}
	if err := m.ensureUserHive(target); err != nil {
		return Result{}, err
	}
	if err := m.registry.DeleteValue(ScopeUser, target, name); err != nil {
		return Result{}, wrapError(CodeChromePolicyFailed, "删除 Chrome 策略失败", err)
	}
	return Result{}, nil
}

func (m *Manager) authorizeUserTarget(caller, targetSID string) (string, error) {
	target := strings.TrimSpace(targetSID)
	if target == "" {
		return caller, nil
	}
	if !validCanonicalSID(target) {
		return "", newError(CodeInvalidParams, "目标用户 SID 无效")
	}
	return target, nil
}

func (m *Manager) ensureUserHive(sid string) error {
	if !m.registry.UserHiveExists(sid) {
		return newError(CodeChromePolicyFailed, fmt.Sprintf("无法访问用户 %s 的注册表配置单元", sid))
	}
	return nil
}

func filterRelatedValues(values []RegistryValue) []RegistryValue {
	filtered := make([]RegistryValue, 0, len(values))
	for _, value := range values {
		if hasRelatedValuePrefix(value.Name) {
			filtered = append(filtered, value)
		}
	}
	sort.SliceStable(filtered, func(i, j int) bool {
		left, right := strings.ToLower(filtered[i].Name), strings.ToLower(filtered[j].Name)
		if left == right {
			return filtered[i].Name < filtered[j].Name
		}
		return left < right
	})
	return filtered
}

func managedValueName(name string) (string, bool) {
	switch {
	case strings.EqualFold(name, ValueNameMode):
		return ValueNameMode, true
	case strings.EqualFold(name, ValueNameTemplates):
		return ValueNameTemplates, true
	case strings.EqualFold(name, ValueNameCACertificate):
		return ValueNameCACertificate, true
	default:
		return "", false
	}
}

func hasRelatedValuePrefix(name string) bool {
	lower := strings.ToLower(name)
	return strings.HasPrefix(lower, "dnsoverhttps") || strings.HasPrefix(lower, "cacertificates")
}

func validRelatedValueName(name string) bool {
	if name == "" || len(name) > maxRelatedValueNameLength || !hasRelatedValuePrefix(name) {
		return false
	}
	for _, r := range name {
		switch {
		case r >= 'a' && r <= 'z', r >= 'A' && r <= 'Z', r >= '0' && r <= '9', r == '_', r == '-', r == '.':
		default:
			return false
		}
	}
	return true
}

func validateManagedValue(canonical, value string) error {
	switch canonical {
	case ValueNameMode:
		if value != "secure" {
			return newError(CodeInvalidParams, "Chrome DnsOverHttpsMode 仅允许 secure")
		}
		return nil
	case ValueNameTemplates:
		if err := validateTemplatesValue(value); err != nil {
			return newError(CodeInvalidParams, err.Error())
		}
		return nil
	case ValueNameCACertificate:
		if err := validateCACertificatesValue(value); err != nil {
			return newError(CodeInvalidParams, err.Error())
		}
		return nil
	default:
		return newError(CodeInvalidParams, "不支持的 Chrome 策略值名称")
	}
}

func validateTemplatesValue(value string) error {
	const prefix = "https://127.0.0.1:"
	const suffix = "/dns-query"
	if !strings.HasPrefix(value, prefix) || !strings.HasSuffix(value, suffix) {
		return errors.New("Chrome DnsOverHttpsTemplates 仅允许 https://127.0.0.1:<port>/dns-query")
	}
	portText := strings.TrimSuffix(strings.TrimPrefix(value, prefix), suffix)
	if portText == "" || len(portText) > 5 {
		return errors.New("Chrome DnsOverHttpsTemplates 端口无效")
	}
	if len(portText) > 1 && portText[0] == '0' {
		return errors.New("Chrome DnsOverHttpsTemplates 端口不能有前导零")
	}
	for _, r := range portText {
		if r < '0' || r > '9' {
			return errors.New("Chrome DnsOverHttpsTemplates 端口无效")
		}
	}
	port, err := strconv.Atoi(portText)
	if err != nil || port < 1 || port > 65534 {
		return errors.New("Chrome DnsOverHttpsTemplates 端口无效")
	}
	return nil
}

type caConstraints struct {
	PermittedCIDRs    []string `json:"permitted_cidrs"`
	PermittedDNSNames []string `json:"permitted_dns_names"`
}

type caEntry struct {
	Certificate string        `json:"certificate"`
	Constraints caConstraints `json:"constraints"`
}

func validateCACertificatesValue(value string) error {
	decoder := json.NewDecoder(bytes.NewReader([]byte(value)))
	decoder.DisallowUnknownFields()
	var entries []caEntry
	if err := decoder.Decode(&entries); err != nil {
		return fmt.Errorf("Chrome CACertificatesWithConstraints 不是有效 JSON：%w", err)
	}
	if err := decoder.Decode(&struct{}{}); err != io.EOF {
		return errors.New("Chrome CACertificatesWithConstraints 包含多余内容")
	}
	if len(entries) != 1 {
		return errors.New("Chrome CACertificatesWithConstraints 仅允许一个证书条目")
	}
	entry := entries[0]
	if entry.Certificate == "" {
		return errors.New("Chrome CACertificatesWithConstraints 缺少证书")
	}
	if len(entry.Constraints.PermittedCIDRs) != 1 || entry.Constraints.PermittedCIDRs[0] != "127.0.0.1/32" {
		return errors.New("Chrome CACertificatesWithConstraints 仅允许 permitted_cidrs 127.0.0.1/32")
	}
	if len(entry.Constraints.PermittedDNSNames) != 1 || !strings.EqualFold(entry.Constraints.PermittedDNSNames[0], "localhost") {
		return errors.New("Chrome CACertificatesWithConstraints 仅允许 permitted_dns_names localhost")
	}
	der, err := base64.StdEncoding.DecodeString(entry.Certificate)
	if err != nil {
		return errors.New("Chrome CACertificatesWithConstraints 证书不是有效 base64")
	}
	cert, err := x509.ParseCertificate(der)
	if err != nil {
		return errors.New("Chrome CACertificatesWithConstraints 证书不是有效 X.509")
	}
	if !cert.IsCA || !cert.BasicConstraintsValid || cert.KeyUsage&x509.KeyUsageCertSign == 0 {
		return errors.New("Chrome CACertificatesWithConstraints 证书不是有效 CA 证书")
	}
	return nil
}

func validCanonicalSID(sid string) bool {
	if sid == "" || len(sid) > 184 {
		return false
	}
	parts := strings.Split(sid, "-")
	if len(parts) != 8 || parts[0] != "S" || parts[1] != "1" || parts[2] != "5" || parts[3] != "21" {
		return false
	}
	for _, part := range parts[4:] {
		if part == "" || len(part) > 10 {
			return false
		}
		if len(part) > 1 && part[0] == '0' {
			return false
		}
		for _, r := range part {
			if r < '0' || r > '9' {
				return false
			}
		}
		if _, err := strconv.ParseUint(part, 10, 32); err != nil {
			return false
		}
	}
	return true
}
