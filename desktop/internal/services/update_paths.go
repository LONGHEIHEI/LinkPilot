package services

import (
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"regexp"
	"strings"
)

const (
	updateStateDirName    = "updates"
	updatePartialDirName  = "partials"
	updateBackupDirName   = "backups"
	updateHistoryFileName = "history.json"
	updatePendingFileName = "pending.json"
	updateRecoveryName    = "recovery.json"
	updatePartialFileName = "package.part"
	updatePartialMetaName = "meta.json"
)

var (
	updateSafeComponentPattern = regexp.MustCompile(`^[A-Za-z0-9][A-Za-z0-9._-]{0,95}$`)
	updateBackupIDPattern      = regexp.MustCompile(`^backup-[A-Za-z0-9][A-Za-z0-9._-]{0,88}$`)
)

func validateUpdateSafeComponent(value string) error {
	if !updateSafeComponentPattern.MatchString(value) {
		return errors.New("更新状态下名称无效")
	}
	return nil
}

func validateUpdateBackupID(id string) error {
	if !updateBackupIDPattern.MatchString(id) {
		return errors.New("配置备份标识无效")
	}
	return nil
}

// validateUpdateRelPath rejects absolute paths, traversal, NUL/ADS separators
// and empty components before any filesystem join happens.
func validateUpdateRelPath(rel string) ([]string, error) {
	if strings.TrimSpace(rel) == "" || strings.ContainsRune(rel, 0) {
		return nil, errors.New("更新状态路径无效")
	}
	if filepath.IsAbs(rel) || strings.HasPrefix(rel, "/") || strings.HasPrefix(rel, `\`) {
		return nil, errors.New("更新状态路径必须位于应用数据目录内")
	}
	normalized := strings.ReplaceAll(rel, `\`, "/")
	parts := strings.Split(normalized, "/")
	clean := make([]string, 0, len(parts))
	for _, part := range parts {
		if part == "" || part == "." || part == ".." {
			return nil, errors.New("更新状态路径不能包含上级目录")
		}
		if strings.ContainsAny(part, `:<>|"?*`) {
			return nil, errors.New("更新状态路径包含非法字符")
		}
		if err := validateUpdateSafeComponent(part); err != nil {
			return nil, err
		}
		clean = append(clean, part)
	}
	if len(clean) == 0 {
		return nil, errors.New("更新状态路径无效")
	}
	return clean, nil
}

func pathWithinRoot(root, target string) bool {
	absoluteRoot, err := filepath.Abs(root)
	if err != nil {
		return false
	}
	absoluteTarget, err := filepath.Abs(target)
	if err != nil {
		return false
	}
	relative, err := filepath.Rel(absoluteRoot, absoluteTarget)
	if err != nil || filepath.IsAbs(relative) {
		return false
	}
	return relative != ".." && !strings.HasPrefix(relative, ".."+string(os.PathSeparator))
}

func ensureUpdateDataDir(dataDir string) (string, error) {
	if strings.TrimSpace(dataDir) == "" {
		return "", errors.New("应用数据目录无效")
	}
	absolute, err := filepath.Abs(dataDir)
	if err != nil {
		return "", err
	}
	if info, statErr := os.Lstat(absolute); statErr == nil {
		if !info.IsDir() {
			return "", errors.New("应用数据目录不是文件夹")
		}
		if link, linkErr := pathHasReparsePoint(absolute); linkErr != nil {
			return "", linkErr
		} else if link {
			return "", errors.New("应用数据目录不能是链接或联接目录")
		}
		return absolute, nil
	} else if !errors.Is(statErr, os.ErrNotExist) {
		return "", statErr
	}
	if err := os.MkdirAll(absolute, 0o700); err != nil {
		return "", err
	}
	if link, linkErr := pathHasReparsePoint(absolute); linkErr != nil {
		return "", linkErr
	} else if link {
		return "", errors.New("应用数据目录不能是链接或联接目录")
	}
	return absolute, nil
}

// secureUpdatePath resolves rel below dataDir, verifying every existing path
// component stays inside the data directory and is not a symlink/reparse point.
// When createDirs is true, missing components are created with 0700.
func secureUpdatePath(dataDir, rel string, createDirs bool) (string, error) {
	parts, err := validateUpdateRelPath(rel)
	if err != nil {
		return "", err
	}
	root, err := ensureUpdateDataDir(dataDir)
	if err != nil {
		return "", err
	}
	current := root
	for index, part := range parts {
		current = filepath.Join(current, part)
		if !pathWithinRoot(root, current) {
			return "", errors.New("更新状态路径越界")
		}
		last := index == len(parts)-1
		info, statErr := os.Lstat(current)
		if statErr == nil {
			link, linkErr := pathHasReparsePoint(current)
			if linkErr != nil {
				return "", linkErr
			}
			if link {
				return "", errors.New("更新状态路径不能包含链接或联接目录")
			}
			if !last && !info.IsDir() {
				return "", errors.New("更新状态路径组件不是文件夹")
			}
			continue
		}
		if !errors.Is(statErr, os.ErrNotExist) {
			return "", statErr
		}
		if last {
			// Callers create the final file themselves; only parent
			// directories may be created here.
			if !createDirs {
				return current, os.ErrNotExist
			}
			return current, nil
		}
		if !createDirs {
			return current, os.ErrNotExist
		}
		permission := os.FileMode(0o700)
		if err := os.Mkdir(current, permission); err != nil {
			if errors.Is(err, os.ErrExist) {
				info, statErr = os.Lstat(current)
				if statErr != nil || !info.IsDir() {
					return "", fmt.Errorf("更新状态路径创建失败：%w", err)
				}
				continue
			}
			return "", err
		}
		if link, linkErr := pathHasReparsePoint(current); linkErr != nil {
			return "", linkErr
		} else if link {
			return "", errors.New("更新状态路径不能包含链接或联接目录")
		}
	}
	return current, nil
}

func removeUpdateTree(dataDir, rel string) error {
	path, err := secureUpdatePath(dataDir, rel, false)
	if errors.Is(err, os.ErrNotExist) {
		return nil
	}
	if err != nil {
		return err
	}
	return os.RemoveAll(path)
}
