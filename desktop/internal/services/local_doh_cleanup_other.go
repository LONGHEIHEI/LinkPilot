//go:build !windows

package services

import "errors"

func detectInteractiveShellUserSID() (string, bool) {
	return "", false
}

func windowsUserProfileDirectory(sid string) (string, error) {
	return "", errors.New("解析原用户配置目录仅支持 Windows")
}

func prepareLocalDoHCertDirectoryForCleanup(dir, ownerSID string) error {
	return nil
}
