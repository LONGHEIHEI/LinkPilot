package services

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"time"
)

const networkRepairActionTimeout = 30 * time.Second

// ErrNetworkRepairInvalidParams marks repair request validation failures so the
// headless layer can return invalid_params.
var ErrNetworkRepairInvalidParams = errors.New("invalid network repair params")

type NetworkRepairParams struct {
	Actions []string `json:"actions,omitempty"`
	Confirm bool     `json:"confirm,omitempty"`
	DryRun  bool     `json:"dry_run,omitempty"`
}

type NetworkRepairActionResult struct {
	ID         string `json:"id"`
	Title      string `json:"title"`
	TitleEN    string `json:"title_en"`
	Status     string `json:"status"`
	Message    string `json:"message"`
	MessageEN  string `json:"message_en"`
	Error      string `json:"error,omitempty"`
	DurationMS int64  `json:"duration_ms"`
}

type NetworkRepairResult struct {
	OK             bool                        `json:"ok"`
	DryRun         bool                        `json:"dry_run"`
	Confirmed      bool                        `json:"confirmed"`
	PlannedActions []string                    `json:"planned_actions"`
	Results        []NetworkRepairActionResult `json:"results"`
	Diagnosis      NetworkDiagnosis            `json:"diagnosis"`
	AuditLogged    bool                        `json:"audit_logged"`
	Error          string                      `json:"error,omitempty"`
	ErrorEN        string                      `json:"error_en,omitempty"`
}

type networkRepairAuditResult struct {
	ID     string `json:"id"`
	Status string `json:"status"`
	Error  string `json:"error,omitempty"`
}

type networkRepairAuditEntry struct {
	Timestamp        string                     `json:"timestamp"`
	DryRun           bool                       `json:"dry_run"`
	Confirmed        bool                       `json:"confirmed"`
	RequestedActions []string                   `json:"requested_actions"`
	PlannedActions   []string                   `json:"planned_actions"`
	Results          []networkRepairAuditResult `json:"results"`
	OK               bool                       `json:"ok"`
	DiagnosisOverall string                     `json:"diagnosis_overall"`
}

// ValidateNetworkRepairParams validates the allowlisted action ids and requires
// explicit confirmation for non-dry-run execution. Empty actions default to the
// full allowlist in canonical execution order.
func ValidateNetworkRepairParams(actions []string, confirm bool, dryRun bool) ([]string, error) {
	allowed := make(map[string]bool, len(networkRepairAllowlist))
	for _, action := range networkRepairAllowlist {
		allowed[action] = true
	}
	requested := actions
	if len(requested) == 0 {
		requested = append([]string(nil), networkRepairAllowlist...)
	}
	seen := make(map[string]bool, len(requested))
	for _, raw := range requested {
		action := strings.TrimSpace(raw)
		if action == "" {
			return nil, fmt.Errorf("%w: 修复动作不能为空", ErrNetworkRepairInvalidParams)
		}
		if !allowed[action] {
			return nil, fmt.Errorf("%w: 不支持的修复动作：%s", ErrNetworkRepairInvalidParams, action)
		}
		if seen[action] {
			return nil, fmt.Errorf("%w: 重复的修复动作：%s", ErrNetworkRepairInvalidParams, action)
		}
		seen[action] = true
	}
	if !dryRun && !confirm {
		return nil, fmt.Errorf("%w: 执行修复需要明确确认", ErrNetworkRepairInvalidParams)
	}
	ordered := make([]string, 0, len(seen))
	for _, action := range networkRepairAllowlist {
		if seen[action] {
			ordered = append(ordered, action)
		}
	}
	return ordered, nil
}

// Repair runs a freshly planned, allowlisted repair. Unsafe or unnecessary
// requested actions are skipped, action failures do not block later safe
// actions, and a fresh diagnosis is always returned.
func (s *NetworkCheckService) Repair(
	ctx context.Context,
	params NetworkRepairParams,
) (NetworkRepairResult, error) {
	requested, err := ValidateNetworkRepairParams(params.Actions, params.Confirm, params.DryRun)
	if err != nil {
		return NetworkRepairResult{}, err
	}
	if s == nil {
		return NetworkRepairResult{}, errors.New("网络自检服务未初始化")
	}
	if err := ctx.Err(); err != nil {
		return NetworkRepairResult{}, err
	}
	diagnosis, err := s.Diagnose(ctx, NetworkScopeAll)
	if err != nil {
		return NetworkRepairResult{}, err
	}
	if err := ctx.Err(); err != nil {
		return NetworkRepairResult{}, err
	}

	available := make(map[string]bool, len(diagnosis.AvailableRepairs))
	for _, action := range diagnosis.AvailableRepairs {
		available[action] = true
	}
	planned := make([]string, 0, len(requested))
	for _, action := range requested {
		if available[action] {
			planned = append(planned, action)
		}
	}
	result := NetworkRepairResult{
		OK:             true,
		DryRun:         params.DryRun,
		Confirmed:      params.Confirm,
		PlannedActions: planned,
		Results:        make([]NetworkRepairActionResult, 0, len(requested)),
		AuditLogged:    false,
	}
	failureMessages := make([]string, 0)
	failedIDs := make([]string, 0)
	for _, action := range requested {
		title, titleEN := networkActionTitle(action)
		actionResult := NetworkRepairActionResult{
			ID:      action,
			Title:   title,
			TitleEN: titleEN,
		}
		started := s.now()
		if !available[action] {
			actionResult.Status = "skipped"
			actionResult.Message = "当前状态无需执行该修复，或安全条件不满足"
			actionResult.MessageEN = "No repair is needed or the safety conditions are not met"
			result.Results = append(result.Results, actionResult)
			continue
		}
		if params.DryRun {
			actionResult.Status = "planned"
			actionResult.Message = "演练模式：已列入修复计划，未修改系统"
			actionResult.MessageEN = "Dry run: action planned, no system changes made"
			result.Results = append(result.Results, actionResult)
			continue
		}
		actionErr := s.executeNetworkRepairAction(ctx, action)
		actionResult.DurationMS = s.now().Sub(started).Milliseconds()
		if actionErr != nil {
			redacted := s.redact(actionErr.Error())
			actionResult.Status = "failed"
			actionResult.Message = "修复动作失败"
			actionResult.MessageEN = "Repair action failed"
			actionResult.Error = redacted
			failureMessages = append(failureMessages, fmt.Sprintf("%s：%s", action, redacted))
			failedIDs = append(failedIDs, action)
		} else {
			actionResult.Status = "completed"
			actionResult.Message = "修复动作已完成"
			actionResult.MessageEN = "Repair action completed"
		}
		result.Results = append(result.Results, actionResult)
	}

	if !params.DryRun {
		refreshed, refreshErr := s.Diagnose(ctx, NetworkScopeAll)
		if refreshErr != nil {
			safeErr := s.redact(refreshErr.Error())
			failureMessages = append(failureMessages, "重新诊断失败："+safeErr)
			failedIDs = append(failedIDs, "diagnosis")
			result.Error = "修复后无法重新诊断：" + safeErr
			result.ErrorEN = "Diagnosis after repair failed: " + safeErr
		} else {
			diagnosis = refreshed
		}
	}
	result.Diagnosis = diagnosis
	if len(failureMessages) > 0 {
		result.OK = false
		if result.Error == "" {
			result.Error = "修复操作未全部成功：" + strings.Join(failureMessages, "；")
		}
		if result.ErrorEN == "" {
			result.ErrorEN = "One or more repair actions failed: " + strings.Join(failedIDs, ", ")
		}
	}

	entry := networkRepairAuditEntry{
		Timestamp:        s.now().UTC().Format(time.RFC3339),
		DryRun:           params.DryRun,
		Confirmed:        params.Confirm,
		RequestedActions: append([]string{}, requested...),
		PlannedActions:   append([]string{}, planned...),
		Results:          make([]networkRepairAuditResult, 0, len(result.Results)),
		OK:               result.OK,
		DiagnosisOverall: diagnosis.Overall,
	}
	for _, actionResult := range result.Results {
		entry.Results = append(entry.Results, networkRepairAuditResult{
			ID:     actionResult.ID,
			Status: actionResult.Status,
			Error:  s.redact(actionResult.Error),
		})
	}
	if auditErr := s.appendRepairAudit(entry); auditErr != nil {
		safeErr := s.redact(auditErr.Error())
		result.OK = false
		result.AuditLogged = false
		if result.Error == "" {
			result.Error = "写入修复审计日志失败：" + safeErr
			result.ErrorEN = "Failed to write repair audit log: " + safeErr
		} else {
			result.Error += "；写入修复审计日志失败：" + safeErr
			result.ErrorEN += "; failed to write repair audit log"
		}
	} else {
		result.AuditLogged = true
	}
	return result, nil
}

func (s *NetworkCheckService) executeNetworkRepairAction(ctx context.Context, action string) error {
	actionCtx, cancel := context.WithTimeout(ctx, networkRepairActionTimeout)
	defer cancel()
	if err := actionCtx.Err(); err != nil {
		return fmt.Errorf("修复操作已取消：%w", err)
	}
	switch action {
	case NetworkActionTunCleanup:
		if s.deps.RecoverTun == nil {
			return errors.New("TUN 清理不可用")
		}
		inspection, err := s.deps.RecoverTun(actionCtx)
		if err != nil {
			return err
		}
		if inspection.Supported && inspection.Owned {
			return errors.New("清理后仍检测到 LinkPilot 所有的 TUN 状态")
		}
		return nil
	case NetworkActionProxyRestore:
		if s.deps.RestoreProxy == nil {
			return errors.New("系统代理恢复不可用")
		}
		return s.deps.RestoreProxy(actionCtx)
	default:
		return fmt.Errorf("不支持的修复动作：%s", action)
	}
}

func (s *NetworkCheckService) appendRepairAudit(entry networkRepairAuditEntry) error {
	path := strings.TrimSpace(s.deps.AuditPath)
	if path == "" {
		return errors.New("修复审计日志路径未配置")
	}
	for index := range entry.RequestedActions {
		entry.RequestedActions[index] = s.redact(entry.RequestedActions[index])
	}
	for index := range entry.PlannedActions {
		entry.PlannedActions[index] = s.redact(entry.PlannedActions[index])
	}
	for index := range entry.Results {
		entry.Results[index].Error = s.redact(entry.Results[index].Error)
	}
	if err := ctxMkdirAll(filepath.Dir(path)); err != nil {
		return err
	}
	data, err := json.Marshal(entry)
	if err != nil {
		return err
	}
	data = append(data, '\n')
	file, err := os.OpenFile(path, os.O_CREATE|os.O_WRONLY|os.O_APPEND, 0o600)
	if err != nil {
		return err
	}
	if _, err := file.Write(data); err != nil {
		_ = file.Close()
		return err
	}
	if err := file.Sync(); err != nil {
		_ = file.Close()
		return err
	}
	return file.Close()
}

func ctxMkdirAll(path string) error {
	if path == "" || path == "." {
		return nil
	}
	return os.MkdirAll(path, 0o755)
}
