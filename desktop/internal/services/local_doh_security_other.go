//go:build !windows

package services

import "os"

func protectLocalDoHSecret(data []byte, encrypt bool) ([]byte, error) {
	return append([]byte(nil), data...), nil
}

func secureLocalDoHPath(path string, allowSystem bool) error {
	info, err := os.Stat(path)
	if err != nil {
		return err
	}
	if info.IsDir() {
		return os.Chmod(path, 0o700)
	}
	return os.Chmod(path, 0o600)
}
