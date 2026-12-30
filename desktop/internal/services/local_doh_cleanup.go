package services

import (
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"strings"
)

// LocalDoHCleanupOptions lets installer/uninstaller helpers explicitly select
// the invoking user's LinkPilot data directory and owning SID. Both fields are
// optional: when omitted on Windows, an elevated helper detects the
// interactive desktop (Explorer) user and targets that user's profile and hive
// rather than the elevated account's profile.
type LocalDoHCleanupOptions struct {
	DataDir  string
	OwnerSID string
}

type localDoHCleanupDeps struct {
	registry           chromePolicyRegistry
	currentUserSID     func() (string, error)
	interactiveUserSID func() (string, bool)
	userProfileDir     func(sid string) (string, error)
	settingsDir        func() string
}

func defaultLocalDoHCleanupDeps() localDoHCleanupDeps {
	return localDoHCleanupDeps{
		registry:           defaultChromePolicyRegistry(),
		currentUserSID:     currentProcessUserSID,
		interactiveUserSID: detectInteractiveShellUserSID,
		userProfileDir:     windowsUserProfileDirectory,
		settingsDir:        settingsDirectory,
	}
}

func resolveLocalDoHCleanupTarget(opts LocalDoHCleanupOptions, deps localDoHCleanupDeps) (string, string, error) {
	dataDir := strings.TrimSpace(opts.DataDir)
	ownerSID := strings.TrimSpace(opts.OwnerSID)
	if ownerSID != "" && strings.ContainsAny(ownerSID, `/\`) {
		return "", "", fmt.Errorf("无效的所有者 SID：%q", ownerSID)
	}
	if dataDir == "" && ownerSID != "" {
		profile, err := deps.userProfileDir(ownerSID)
		if err != nil {
			return "", "", fmt.Errorf("解析原用户 %s 的配置目录失败：%w", ownerSID, err)
		}
		profile = strings.TrimSpace(profile)
		if profile == "" {
			return "", "", fmt.Errorf("原用户 %s 的配置目录为空", ownerSID)
		}
		dataDir = filepath.Join(profile, ".linkpilot")
	}
	if dataDir == "" {
		// A machine-scope uninstaller runs elevated. When UAC elevated a
		// different administrator account, its profile/hive is not the
		// invoking user's. Detect the interactive shell user and target that
		// user's profile and HKCU hive explicitly.
		currentSID, sidErr := deps.currentUserSID()
		interactiveSID, ok := deps.interactiveUserSID()
		interactiveSID = strings.TrimSpace(interactiveSID)
		if ok && interactiveSID != "" &&
			(sidErr != nil || !strings.EqualFold(interactiveSID, strings.TrimSpace(currentSID))) {
			profile, err := deps.userProfileDir(interactiveSID)
			if err != nil {
				return "", "", fmt.Errorf("检测到交互桌面用户 %s，但解析其配置目录失败：%w", interactiveSID, err)
			}
			profile = strings.TrimSpace(profile)
			if profile == "" {
				return "", "", fmt.Errorf("交互桌面用户 %s 的配置目录为空", interactiveSID)
			}
			dataDir = filepath.Join(profile, ".linkpilot")
			ownerSID = interactiveSID
		}
	}
	if dataDir == "" {
		dataDir = deps.settingsDir()
	}
	dataDir = strings.TrimSpace(dataDir)
	if dataDir == "" {
		return "", "", errors.New("无法确定 LinkPilot 用户数据目录，未清理 Chrome 策略或证书")
	}
	expanded, err := filepath.Abs(os.ExpandEnv(dataDir))
	if err != nil {
		return "", "", fmt.Errorf("解析 LinkPilot 用户数据目录失败：%w", err)
	}
	return expanded, ownerSID, nil
}

func cleanupOwnerLabel(sid string) string {
	if strings.TrimSpace(sid) == "" {
		return "当前用户"
	}
	return strings.TrimSpace(sid)
}

// CleanupLocalDoHInstallation removes only LinkPilot-owned Chrome policy
// values first, verifies the cleanup, and only then removes the generated
// local DoH certificate files. If policy cleanup fails the certificate and
// ownership state are retained so the next start under the original user (or a
// later retry with the hive loaded) can finish the cleanup.
func CleanupLocalDoHInstallation(opts LocalDoHCleanupOptions) error {
	return cleanupLocalDoHInstallation(opts, defaultLocalDoHCleanupDeps())
}

func cleanupLocalDoHInstallation(opts LocalDoHCleanupOptions, deps localDoHCleanupDeps) error {
	targetDir, targetOwnerSID, err := resolveLocalDoHCleanupTarget(opts, deps)
	if err != nil {
		return err
	}
	if deps.registry == nil {
		deps.registry = defaultChromePolicyRegistry()
	}
	policy := newChromePolicyManager(targetDir, deps.registry)
	if deps.currentUserSID != nil {
		policy.currentUserSID = deps.currentUserSID
	}
	if targetOwnerSID != "" {
		policy.cleanupOwnerSID = targetOwnerSID
		currentSID, sidErr := deps.currentUserSID()
		currentSID = strings.TrimSpace(currentSID)
		policy.cleanupForceHKU = sidErr != nil || currentSID == "" || !strings.EqualFold(targetOwnerSID, currentSID)
	}
	ownerLabel := cleanupOwnerLabel(targetOwnerSID)
	if err := policy.Cleanup(); err != nil {
		return fmt.Errorf(
			"清理原用户 %s 的 Chrome 本地 DoH 策略失败；生成的证书与所有权状态已保留，下次以该用户启动 LinkPilot 时会自动重试，或可在该用户下移除 DnsOverHttps*/CACertificates*：%w",
			ownerLabel, err,
		)
	}
	if ownership, exists, loadErr := policy.loadOwnership(); loadErr != nil {
		return fmt.Errorf("验证原用户 %s 的 Chrome 本地 DoH 策略清理结果失败；已保留证书：%w", ownerLabel, loadErr)
	} else if exists {
		return fmt.Errorf(
			"验证原用户 %s 的 Chrome 本地 DoH 策略清理结果失败：仍保留 %d 项所有权记录；已保留证书",
			ownerLabel, len(ownership.Values),
		)
	}
	if _, statErr := os.Stat(policy.statePath); statErr == nil {
		return fmt.Errorf("验证原用户 %s 的 Chrome 本地 DoH 策略清理结果失败：所有权状态文件仍存在；已保留证书", ownerLabel)
	} else if !errors.Is(statErr, os.ErrNotExist) {
		return fmt.Errorf("验证原用户 %s 的 Chrome 本地 DoH 策略清理结果失败；已保留证书：%w", ownerLabel, statErr)
	}
	certs := newLocalDoHCertManager(targetDir)
	if err := certs.RemoveAll(); err != nil {
		return fmt.Errorf("Chrome 本地 DoH 策略已清理，但移除生成证书失败：%w", err)
	}
	if _, statErr := os.Stat(certs.dir); statErr == nil {
		return errors.New("验证本地 DoH 证书清理结果失败：证书目录仍存在")
	} else if !errors.Is(statErr, os.ErrNotExist) {
		return fmt.Errorf("验证本地 DoH 证书清理结果失败：%w", statErr)
	}
	return nil
}

func parseLocalDoHCleanupArgs(args []string) (LocalDoHCleanupOptions, error) {
	var opts LocalDoHCleanupOptions
	readValue := func(flag string, index *int, inline string) (string, error) {
		if inline != "" {
			value := strings.TrimSpace(inline)
			if value == "" {
				return "", fmt.Errorf("%s 缺少值", flag)
			}
			return value, nil
		}
		if *index+1 >= len(args) {
			return "", fmt.Errorf("%s 缺少值", flag)
		}
		*index++
		value := strings.TrimSpace(args[*index])
		if value == "" {
			return "", fmt.Errorf("%s 缺少值", flag)
		}
		return value, nil
	}
	for i := 0; i < len(args); i++ {
		arg := args[i]
		switch {
		case arg == "--data-dir":
			value, err := readValue(arg, &i, "")
			if err != nil {
				return opts, err
			}
			opts.DataDir = value
		case strings.HasPrefix(arg, "--data-dir="):
			value, err := readValue("--data-dir", &i, strings.TrimPrefix(arg, "--data-dir="))
			if err != nil {
				return opts, err
			}
			opts.DataDir = value
		case arg == "--owner-sid":
			value, err := readValue(arg, &i, "")
			if err != nil {
				return opts, err
			}
			opts.OwnerSID = value
		case strings.HasPrefix(arg, "--owner-sid="):
			value, err := readValue("--owner-sid", &i, strings.TrimPrefix(arg, "--owner-sid="))
			if err != nil {
				return opts, err
			}
			opts.OwnerSID = value
		default:
			return opts, fmt.Errorf("未知的本地 DoH 清理参数：%s", arg)
		}
	}
	if opts.OwnerSID != "" && strings.ContainsAny(opts.OwnerSID, `/\`) {
		return opts, fmt.Errorf("无效的所有者 SID：%q", opts.OwnerSID)
	}
	return opts, nil
}

// RunLocalDoHCleanupHelper parses cleanup arguments, runs the uninstall
// cleanup, writes actionable failures to stderr and returns the process exit
// code (0 success, 2 invalid arguments, 1 cleanup failure).
func RunLocalDoHCleanupHelper(args []string, stderr io.Writer) int {
	opts, err := parseLocalDoHCleanupArgs(args)
	if err != nil {
		if stderr != nil {
			fmt.Fprintf(stderr, "cleanup LinkPilot local DoH: %v\n", err)
		}
		return 2
	}
	return runLocalDoHCleanupHelper(opts, stderr, CleanupLocalDoHInstallation)
}

func runLocalDoHCleanupHelper(opts LocalDoHCleanupOptions, stderr io.Writer, cleanup func(LocalDoHCleanupOptions) error) int {
	if stderr == nil {
		stderr = io.Discard
	}
	if err := cleanup(opts); err != nil {
		fmt.Fprintf(stderr, "cleanup LinkPilot local DoH failed: %v\n", err)
		return 1
	}
	return 0
}
