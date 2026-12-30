//go:build windows

package services

import (
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"unsafe"

	"golang.org/x/sys/windows"
	"golang.org/x/sys/windows/registry"
)

var (
	localDoHUser32                   = windows.NewLazySystemDLL("user32.dll")
	localDoHGetShellWindow           = localDoHUser32.NewProc("GetShellWindow")
	localDoHGetWindowThreadProcessID = localDoHUser32.NewProc("GetWindowThreadProcessId")
)

// detectInteractiveShellUserSID returns the SID of the user that owns the
// interactive desktop shell (Explorer) in the current session. A UAC-elevated
// uninstaller running under a different administrator account uses this to
// find the invoking user's data directory and registry hive.
func detectInteractiveShellUserSID() (string, bool) {
	hwnd, _, _ := localDoHGetShellWindow.Call()
	if hwnd == 0 {
		return "", false
	}
	var shellPID uint32
	_, _, _ = localDoHGetWindowThreadProcessID.Call(hwnd, uintptr(unsafe.Pointer(&shellPID)))
	if shellPID == 0 {
		return "", false
	}
	var currentSession uint32
	if err := windows.ProcessIdToSessionId(uint32(os.Getpid()), &currentSession); err != nil {
		return "", false
	}
	var shellSession uint32
	if err := windows.ProcessIdToSessionId(shellPID, &shellSession); err != nil || currentSession != shellSession {
		return "", false
	}
	process, err := windows.OpenProcess(windows.PROCESS_QUERY_LIMITED_INFORMATION, false, shellPID)
	if err != nil {
		return "", false
	}
	defer windows.CloseHandle(process)
	var token windows.Token
	if err := windows.OpenProcessToken(process, windows.TOKEN_QUERY, &token); err != nil {
		return "", false
	}
	defer token.Close()
	user, err := token.GetTokenUser()
	if err != nil || user == nil || user.User.Sid == nil {
		return "", false
	}
	sid := strings.TrimSpace(user.User.Sid.String())
	if sid == "" {
		return "", false
	}
	return sid, true
}

// prepareLocalDoHCertDirectoryForCleanup lets an elevated uninstaller helper
// delete another user's LinkPilot local_doh directory whose protected DACL
// otherwise grants access only to that user. It is deliberately limited to the
// local_doh directory and its descendants, takes ownership as the elevated
// process, and grants full control only to the elevated user, SYSTEM and the
// original owner.
func prepareLocalDoHCertDirectoryForCleanup(dir, ownerSID string) error {
	if err := validateLocalDoHCertDirectoryPath(filepath.Dir(filepath.Clean(dir)), dir); err != nil {
		return err
	}
	ownerSID = strings.TrimSpace(ownerSID)
	if ownerSID != "" {
		if _, err := windows.StringToSid(ownerSID); err != nil {
			return fmt.Errorf("无效的原用户 SID：%w", err)
		}
	}
	currentUser, err := windows.GetCurrentProcessToken().GetTokenUser()
	if err != nil || currentUser == nil || currentUser.User.Sid == nil {
		return errors.New("无法读取当前进程用户 SID")
	}
	currentSID := currentUser.User.Sid
	if currentSID.String() == "" {
		return errors.New("当前进程用户 SID 为空")
	}
	enableLocalDoHTakeOwnershipPrivileges()
	if err := ensureLocalDoHPathNotReparsePoint(dir); err != nil {
		return err
	}
	if err := grantLocalDoHPathAccess(dir, true, currentSID, ownerSID); err != nil {
		return err
	}
	return filepath.WalkDir(dir, func(path string, entry os.DirEntry, walkErr error) error {
		if walkErr != nil {
			return walkErr
		}
		if path == dir {
			return nil
		}
		if err := ensureLocalDoHPathNotReparsePoint(path); err != nil {
			return err
		}
		return grantLocalDoHPathAccess(path, entry.IsDir(), currentSID, ownerSID)
	})
}

func enableLocalDoHTakeOwnershipPrivileges() {
	var token windows.Token
	if err := windows.OpenProcessToken(
		windows.CurrentProcess(),
		windows.TOKEN_ADJUST_PRIVILEGES|windows.TOKEN_QUERY,
		&token,
	); err != nil {
		return
	}
	defer token.Close()
	for _, name := range []string{"SeTakeOwnershipPrivilege", "SeRestorePrivilege"} {
		privilege, err := windows.UTF16PtrFromString(name)
		if err != nil {
			continue
		}
		var luid windows.LUID
		if err := windows.LookupPrivilegeValue(nil, privilege, &luid); err != nil {
			continue
		}
		var state windows.Tokenprivileges
		state.PrivilegeCount = 1
		state.Privileges[0].Luid = luid
		state.Privileges[0].Attributes = windows.SE_PRIVILEGE_ENABLED
		_ = windows.AdjustTokenPrivileges(token, false, &state, 0, nil, nil)
	}
}

func ensureLocalDoHPathNotReparsePoint(path string) error {
	ptr, err := windows.UTF16PtrFromString(path)
	if err != nil {
		return err
	}
	attrs, err := windows.GetFileAttributes(ptr)
	if err != nil {
		return err
	}
	if attrs&windows.FILE_ATTRIBUTE_REPARSE_POINT != 0 {
		return errors.New("拒绝清理或修改重解析点")
	}
	return nil
}

func grantLocalDoHPathAccess(path string, isDir bool, currentSID *windows.SID, ownerSID string) error {
	currentSIDString := currentSID.String()
	if currentSIDString == "" {
		return errors.New("当前进程用户 SID 为空")
	}
	// Directories need inheritable ACEs: replacing a protected DACL without
	// them removes inherited access from existing children before WalkDir can
	// grant their explicit ACEs, and descendants created later must inherit
	// access until deletion too.
	acePrefix := "(A;;FA;;;"
	if isDir {
		acePrefix = "(A;OICI;FA;;;"
	}
	daclSDDL := "D:P" + acePrefix + "SY)" + acePrefix + currentSIDString + ")"
	if ownerSID != "" {
		daclSDDL += acePrefix + ownerSID + ")"
	}
	descriptor, err := windows.SecurityDescriptorFromString(daclSDDL)
	if err != nil {
		return fmt.Errorf("构造本地 DoH 证书目录 ACL 失败：%w", err)
	}
	dacl, _, err := descriptor.DACL()
	if err != nil {
		return fmt.Errorf("解析本地 DoH 证书目录 ACL 失败：%w", err)
	}
	if err := windows.SetNamedSecurityInfo(
		path,
		windows.SE_FILE_OBJECT,
		windows.OWNER_SECURITY_INFORMATION,
		currentSID,
		nil,
		nil,
		nil,
	); err != nil {
		return fmt.Errorf("接管本地 DoH 证书目录所有权失败：%w", err)
	}
	if err := windows.SetNamedSecurityInfo(
		path,
		windows.SE_FILE_OBJECT,
		windows.DACL_SECURITY_INFORMATION|windows.PROTECTED_DACL_SECURITY_INFORMATION,
		nil,
		nil,
		dacl,
		nil,
	); err != nil {
		return fmt.Errorf("授予本地 DoH 证书目录访问权限失败：%w", err)
	}
	return nil
}

func windowsUserProfileDirectory(sid string) (string, error) {
	sid = strings.TrimSpace(sid)
	if sid == "" || strings.ContainsAny(sid, `/\`) {
		return "", fmt.Errorf("无效的用户 SID：%q", sid)
	}
	keyPath := `SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList\` + sid
	key, err := registry.OpenKey(registry.LOCAL_MACHINE, keyPath, registry.QUERY_VALUE|registry.WOW64_64KEY)
	if err != nil {
		return "", err
	}
	defer key.Close()
	profile, _, err := key.GetStringValue("ProfileImagePath")
	if err != nil {
		return "", err
	}
	profile = strings.TrimSpace(os.ExpandEnv(profile))
	if profile == "" {
		return "", errors.New("用户配置目录为空")
	}
	return profile, nil
}
