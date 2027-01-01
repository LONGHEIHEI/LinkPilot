package services

import (
	"os"
	"sort"
)

// PluginUninstallTarget describes one managed config target that an uninstall
// can restore. Contents of user config files are never exposed.
type PluginUninstallTarget struct {
	Target          string `json:"target"`
	DisplayPath     string `json:"display_path"`
	Applied         bool   `json:"applied"`
	Status          string `json:"status"`
	BackupAvailable bool   `json:"backup_available"`
	Restorable      bool   `json:"restorable"`
	ManagedBlock    bool   `json:"managed_block"`
	Reason          string `json:"reason,omitempty"`
}

// PluginUninstallPreview lists managed config restore targets before
// uninstalling a plugin.
type PluginUninstallPreview struct {
	PluginID   string                  `json:"plugin_id"`
	Targets    []PluginUninstallTarget `json:"targets"`
	Restorable bool                    `json:"restorable"`
}

// PluginUninstallFailure reports one config target that could not be restored
// during uninstall. Its managed record and backup are kept for retry.
type PluginUninstallFailure struct {
	Target      string `json:"target"`
	DisplayPath string `json:"display_path,omitempty"`
	Reason      string `json:"reason"`
}

// PluginUninstallOptions controls optional uninstall behavior.
type PluginUninstallOptions struct {
	RestoreConfig bool
}

// PluginUninstallResult reports whether the plugin was uninstalled and which
// managed config targets were restored or failed. When any restore fails the
// plugin stays installed so the user can retry.
type PluginUninstallResult struct {
	PluginID        string                    `json:"plugin_id"`
	Uninstalled     bool                      `json:"uninstalled"`
	RestoredTargets []PluginConfigRestoreFile `json:"restored_targets"`
	FailedTargets   []PluginUninstallFailure  `json:"failed_targets"`
}

// PreviewUninstall inspects managed config records, backups and gitconfig
// managed blocks without writing anything.
func (s *PluginService) PreviewUninstall(id string) (PluginUninstallPreview, error) {
	if _, err := s.requireManager(); err != nil {
		return PluginUninstallPreview{}, err
	}
	s.configMu.Lock()
	defer s.configMu.Unlock()
	state, err := s.loadConfigState(id)
	if err != nil {
		return PluginUninstallPreview{}, err
	}
	targets := make([]string, 0, len(state.Targets))
	for target := range state.Targets {
		targets = append(targets, target)
	}
	sort.Strings(targets)
	preview := PluginUninstallPreview{
		PluginID: id,
		Targets:  make([]PluginUninstallTarget, 0, len(targets)),
	}
	for _, target := range targets {
		record := state.Targets[target]
		item := PluginUninstallTarget{Target: target, Applied: true}
		if _, display, resolveErr := resolvePluginConfigTargetPath(target, s.configRoot); resolveErr != nil {
			item.Status = "invalid"
			item.Reason = resolveErr.Error()
		} else {
			item.DisplayPath = display
			item.BackupAvailable = s.configBackupAvailable(id, target, record)
			plan, managed, planErr := s.resolveConfigRestorePlan(id, target, state, false)
			if plan.display != "" {
				item.DisplayPath = plan.display
			}
			switch {
			case planErr != nil:
				item.Status = "invalid"
				item.Reason = planErr.Error()
			case !managed:
				item.Status = "missing"
				item.Reason = "未找到已应用配置记录"
			case plan.conflict != "":
				item.Status = "drifted"
				item.Reason = plan.conflict
			case plan.managedNonGit:
				if plan.blockIntact {
					item.Status = "applied"
					item.Restorable = true
				} else {
					item.Status = "drifted"
				}
			case !plan.exists:
				item.Status = "missing"
				item.Restorable = true
			case pluginConfigDigest(plan.current) == record.AppliedDigest:
				item.Status = "applied"
				item.Restorable = true
			default:
				item.Status = "drifted"
				item.Restorable = true
			}
			if item.Status != "invalid" {
				item.ManagedBlock = plan.managedBlock
			}
		}
		if item.Restorable {
			preview.Restorable = true
		}
		preview.Targets = append(preview.Targets, item)
	}
	return preview, nil
}

func (s *PluginService) configBackupAvailable(id, target string, record pluginConfigManaged) bool {
	if !record.OriginalExisted {
		return false
	}
	info, err := os.Stat(s.configBackupPath(id, target))
	return err == nil && info.Mode().IsRegular()
}

// UninstallWithOptions removes an installed plugin and its private data. When
// RestoreConfig is true, every managed config target is restored with the
// same rules as RestoreConfig first. If any target fails, remaining records
// and backups are kept and the plugin is not uninstalled.
func (s *PluginService) UninstallWithOptions(id string, options PluginUninstallOptions) (PluginUninstallResult, error) {
	manager, err := s.requireManager()
	if err != nil {
		return PluginUninstallResult{}, err
	}
	result := PluginUninstallResult{
		PluginID:        id,
		RestoredTargets: []PluginConfigRestoreFile{},
		FailedTargets:   []PluginUninstallFailure{},
	}
	if !options.RestoreConfig {
		if err := manager.Uninstall(id); err != nil {
			return PluginUninstallResult{}, err
		}
		result.Uninstalled = true
		return result, nil
	}
	s.configMu.Lock()
	defer s.configMu.Unlock()
	state, err := s.loadConfigState(id)
	if err != nil {
		return PluginUninstallResult{}, err
	}
	targets := make([]string, 0, len(state.Targets))
	for target := range state.Targets {
		targets = append(targets, target)
	}
	sort.Strings(targets)
	for _, target := range targets {
		file, restoreErr := s.restoreConfigTargetLocked(id, target, false)
		if restoreErr != nil {
			result.FailedTargets = append(result.FailedTargets, PluginUninstallFailure{
				Target:      target,
				DisplayPath: file.DisplayPath,
				Reason:      restoreErr.Error(),
			})
			continue
		}
		if file.Restored {
			result.RestoredTargets = append(result.RestoredTargets, file)
		}
	}
	if len(result.FailedTargets) > 0 {
		result.Uninstalled = false
		return result, nil
	}
	if err := manager.Uninstall(id); err != nil {
		return PluginUninstallResult{}, err
	}
	result.Uninstalled = true
	return result, nil
}
