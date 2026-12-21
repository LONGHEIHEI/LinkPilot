//go:build !windows

package services

import "errors"

func RunUpdateHelper([]string) int { return 2 }

func launchInstallerAfterExit(installerPath string, processID int) error {
	return launchInstallerAfterExitForEdition(installerPath, processID, EditionWails)
}

func launchInstallerAfterExitForEdition(string, int, Edition) error {
	return errors.New("当前平台不支持 Windows 安装包更新")
}
