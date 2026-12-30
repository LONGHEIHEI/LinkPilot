// Package chromepolicy owns the narrow, validated Chrome policy registry
// cleanup operations exposed to the privileged LinkPilot Core Service. It never
// accepts arbitrary registry roots, paths, SIDs or value names: callers can
// only read/delete legacy LinkPilot-owned Chrome DoH policy values below the
// Chrome policy key of the authenticated caller's user hive, plus check whether
// that user hive is loaded. No write operation is exposed.
package chromepolicy

import (
	"fmt"
	"sort"
	"strings"
)

const (
	OperationList           = "list"
	OperationDelete         = "delete"
	OperationUserHiveExists = "user_hive_exists"

	ScopeUser           = "user"
	ScopeMachine        = "machine"
	ScopeMachineWOW6432 = "machine_wow6432"

	CodeInvalidParams          = "invalid_params"
	CodeSecurityPolicyRejected = "security_policy_rejected"
	CodeChromePolicyFailed     = "chrome_policy_failed"

	maxRelatedValueNameLength = 128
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
// authorization can be tested without touching a real user hive. It exposes no
// write operation: cleanup only deletes values recorded as LinkPilot-owned.
type Registry interface {
	ListValues(scope, sid string) ([]RegistryValue, error)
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
	target, err := m.authorizeUserTarget(caller, params.TargetSID)
	if err != nil {
		return Result{}, err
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
	if !strings.EqualFold(target, caller) {
		return "", newError(CodeSecurityPolicyRejected, "拒绝访问其他用户的 Chrome 策略")
	}
	return caller, nil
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
