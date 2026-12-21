//go:build !windows

package headless

import (
	"errors"
	"strings"
)

func openLocalDirectory(path string) error {
	path = strings.TrimSpace(path)
	if path == "" || strings.ContainsRune(path, 0) {
		return errors.New("目录路径无效")
	}
	return errors.New("当前平台不支持由 headless 后台直接打开目录")
}

func openExternalURL(rawURL string) error {
	if strings.TrimSpace(rawURL) == "" {
		return errors.New("链接无效")
	}
	return errors.New("当前平台不支持由 headless 后台直接打开链接")
}

func isAbsolutePath(path string) bool {
	return strings.HasPrefix(path, "/")
}
