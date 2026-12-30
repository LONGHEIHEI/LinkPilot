//go:build windows

package services

import (
	"errors"
	"fmt"
	"os"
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
