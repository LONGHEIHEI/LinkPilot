//go:build windows

package headless

import (
	"errors"
	"os"
	"os/exec"
	"strings"
)

// openLocalDirectory opens an existing absolute directory in Explorer.
// Validation is repeated here because the host is also used by services that
// pass derived log directories.
func openLocalDirectory(path string) error {
	path = strings.TrimSpace(path)
	if path == "" || strings.ContainsRune(path, 0) || !isAbsolutePath(path) {
		return errors.New("目录路径无效")
	}
	info, err := os.Stat(path)
	if err != nil {
		return errors.New("目录不存在或无法访问")
	}
	if !info.IsDir() {
		return errors.New("路径不是目录")
	}
	command := exec.Command("explorer.exe", path)
	if err := command.Start(); err != nil {
		return err
	}
	go func() { _ = command.Wait() }()
	return nil
}

// openExternalURL asks the Windows shell to open an already validated URL.
func openExternalURL(rawURL string) error {
	command := exec.Command("rundll32.exe", "url.dll,FileProtocolHandler", rawURL)
	if err := command.Start(); err != nil {
		return err
	}
	go func() { _ = command.Wait() }()
	return nil
}

func isAbsolutePath(path string) bool {
	return len(path) >= 3 && path[1] == ':' && (path[2] == '\\' || path[2] == '/')
}
