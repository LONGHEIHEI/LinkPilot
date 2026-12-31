package plugins

import (
	"archive/zip"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"os"
	"path"
	"path/filepath"
	"strings"
	"unicode"
)

const (
	maxPackageFiles      = 256
	maxPackageTotalBytes = 32 << 20
	maxPackageFileBytes  = 16 << 20
)

type loadedPackage struct {
	files       map[string][]byte
	manifest    Manifest
	manifestRaw []byte
	digest      string
	runtimePath string
}

var windowsReservedNames = map[string]struct{}{
	"CON": {}, "PRN": {}, "AUX": {}, "NUL": {},
	"COM1": {}, "COM2": {}, "COM3": {}, "COM4": {}, "COM5": {}, "COM6": {}, "COM7": {}, "COM8": {}, "COM9": {},
	"LPT1": {}, "LPT2": {}, "LPT3": {}, "LPT4": {}, "LPT5": {}, "LPT6": {}, "LPT7": {}, "LPT8": {}, "LPT9": {},
}

// loadPackage reads a zip file or unpacked directory into a bounded in-memory
// file map and validates manifest, paths, limits and runtime executable.
func loadPackage(source string) (loadedPackage, error) {
	source = strings.TrimSpace(source)
	if source == "" {
		return loadedPackage{}, errors.New("插件包路径不能为空")
	}
	info, err := os.Stat(source)
	if err != nil {
		return loadedPackage{}, fmt.Errorf("读取插件包失败：%w", err)
	}
	var files map[string][]byte
	if info.IsDir() {
		files, err = readPackageDirectory(source)
	} else {
		files, err = readPackageZip(source)
	}
	if err != nil {
		return loadedPackage{}, err
	}
	if len(files) == 0 {
		return loadedPackage{}, errors.New("插件包为空")
	}
	manifestRaw, exists := files[ManifestName]
	if !exists {
		return loadedPackage{}, errors.New("插件包根目录缺少 plugin.json")
	}
	manifest, err := ParseManifest(manifestRaw)
	if err != nil {
		return loadedPackage{}, err
	}
	runtimePath, err := resolvePackageRuntime(files, manifest.Runtime.Command)
	if err != nil {
		return loadedPackage{}, err
	}
	return loadedPackage{
		files:       files,
		manifest:    manifest,
		manifestRaw: append([]byte(nil), manifestRaw...),
		digest:      ComputePackageDigest(files),
		runtimePath: runtimePath,
	}, nil
}

func resolvePackageRuntime(files map[string][]byte, command string) (string, error) {
	if _, ok := files[command]; ok {
		return command, nil
	}
	if !strings.HasSuffix(strings.ToLower(command), ".exe") {
		if _, ok := files[command+".exe"]; ok {
			return command + ".exe", nil
		}
	}
	return "", fmt.Errorf("运行时命令 %q 不存在于插件包中", command)
}

func readPackageZip(source string) (map[string][]byte, error) {
	reader, err := zip.OpenReader(source)
	if err != nil {
		return nil, fmt.Errorf("打开插件压缩包失败：%w", err)
	}
	defer reader.Close()
	if len(reader.File) > maxPackageFiles {
		return nil, fmt.Errorf("插件包文件数量超过 %d", maxPackageFiles)
	}
	files := map[string][]byte{}
	seen := map[string]struct{}{}
	var total int64
	for _, entry := range reader.File {
		if entry.Flags&0x1 != 0 {
			return nil, errors.New("不支持加密的插件压缩包")
		}
		if entry.FileInfo().IsDir() {
			if _, err := validatePackagePath(strings.TrimSuffix(entry.Name, "/")); err != nil {
				return nil, err
			}
			continue
		}
		if entry.Mode()&os.ModeSymlink != 0 || !entry.Mode().IsRegular() {
			return nil, fmt.Errorf("插件包包含不支持的条目类型：%s", entry.Name)
		}
		normalized, err := validatePackagePath(entry.Name)
		if err != nil {
			return nil, err
		}
		lower := strings.ToLower(normalized)
		if _, duplicate := seen[lower]; duplicate {
			return nil, fmt.Errorf("插件包包含重复文件：%s", normalized)
		}
		seen[lower] = struct{}{}
		if entry.UncompressedSize64 > maxPackageFileBytes {
			return nil, fmt.Errorf("插件文件 %s 超过大小限制", normalized)
		}
		stream, err := entry.Open()
		if err != nil {
			return nil, fmt.Errorf("读取插件文件 %s 失败：%w", normalized, err)
		}
		data, readErr := readLimited(stream, maxPackageFileBytes)
		closeErr := stream.Close()
		if readErr != nil {
			return nil, fmt.Errorf("读取插件文件 %s 失败：%w", normalized, readErr)
		}
		if closeErr != nil {
			return nil, fmt.Errorf("读取插件文件 %s 失败：%w", normalized, closeErr)
		}
		total += int64(len(data))
		if total > maxPackageTotalBytes {
			return nil, fmt.Errorf("插件包解压后总大小超过 %d MiB", maxPackageTotalBytes>>20)
		}
		files[normalized] = data
	}
	return files, nil
}

func readPackageDirectory(source string) (map[string][]byte, error) {
	files := map[string][]byte{}
	seen := map[string]struct{}{}
	var total int64
	count := 0
	err := filepath.WalkDir(source, func(current string, entry fs.DirEntry, walkErr error) error {
		if walkErr != nil {
			return walkErr
		}
		if current == source {
			return nil
		}
		if entry.IsDir() {
			relative, err := filepath.Rel(source, current)
			if err != nil {
				return err
			}
			_, err = validatePackagePath(filepath.ToSlash(relative))
			return err
		}
		if entry.Type()&os.ModeSymlink != 0 || !entry.Type().IsRegular() {
			return fmt.Errorf("插件目录包含不支持的条目类型：%s", entry.Name())
		}
		count++
		if count > maxPackageFiles {
			return fmt.Errorf("插件包文件数量超过 %d", maxPackageFiles)
		}
		relative, err := filepath.Rel(source, current)
		if err != nil {
			return err
		}
		normalized, err := validatePackagePath(filepath.ToSlash(relative))
		if err != nil {
			return err
		}
		lower := strings.ToLower(normalized)
		if _, duplicate := seen[lower]; duplicate {
			return fmt.Errorf("插件包包含重复文件：%s", normalized)
		}
		seen[lower] = struct{}{}
		info, err := entry.Info()
		if err != nil {
			return err
		}
		if info.Size() > maxPackageFileBytes {
			return fmt.Errorf("插件文件 %s 超过大小限制", normalized)
		}
		file, err := os.Open(current)
		if err != nil {
			return err
		}
		data, readErr := readLimited(file, maxPackageFileBytes)
		closeErr := file.Close()
		if readErr != nil {
			return fmt.Errorf("读取插件文件 %s 失败：%w", normalized, readErr)
		}
		if closeErr != nil {
			return fmt.Errorf("读取插件文件 %s 失败：%w", normalized, closeErr)
		}
		total += int64(len(data))
		if total > maxPackageTotalBytes {
			return fmt.Errorf("插件包总大小超过 %d MiB", maxPackageTotalBytes>>20)
		}
		files[normalized] = data
		return nil
	})
	if err != nil {
		return nil, err
	}
	return files, nil
}

func readLimited(reader io.Reader, limit int64) ([]byte, error) {
	limited := io.LimitReader(reader, limit+1)
	data, err := io.ReadAll(limited)
	if err != nil {
		return nil, err
	}
	if int64(len(data)) > limit {
		return nil, fmt.Errorf("文件超过 %d 字节限制", limit)
	}
	return data, nil
}

// validatePackagePath normalizes a relative slash path and rejects traversal,
// absolute paths, Windows-hostile names and control characters.
func validatePackagePath(raw string) (string, error) {
	if raw == "" || len(raw) > 240 {
		return "", errors.New("插件包包含空路径或过长路径")
	}
	if !strings.Contains(raw, "/") && raw == strings.TrimSpace(raw) && strings.Contains(raw, "\\") {
		return "", fmt.Errorf("插件包路径不能包含反斜杠：%s", raw)
	}
	if strings.ContainsRune(raw, '\x00') || strings.ContainsAny(raw, "\\:") {
		return "", fmt.Errorf("插件包路径无效：%s", raw)
	}
	if strings.HasPrefix(raw, "/") {
		return "", fmt.Errorf("插件包路径不能是绝对路径：%s", raw)
	}
	cleaned := path.Clean(raw)
	if cleaned != raw || cleaned == "." || cleaned == ".." || strings.HasPrefix(cleaned, "../") {
		return "", fmt.Errorf("插件包路径包含穿越或未规范化片段：%s", raw)
	}
	segments := strings.Split(cleaned, "/")
	for _, segment := range segments {
		if segment == "" || segment == "." || segment == ".." {
			return "", fmt.Errorf("插件包路径无效：%s", raw)
		}
		if len(segment) > 100 || strings.HasSuffix(segment, ".") || strings.HasSuffix(segment, " ") {
			return "", fmt.Errorf("插件包文件名无效：%s", raw)
		}
		for _, ch := range segment {
			if ch < 0x20 || ch == 0x7f || strings.ContainsRune(`<>"|?*`, ch) || unicode.IsControl(ch) {
				return "", fmt.Errorf("插件包文件名包含非法字符：%s", raw)
			}
		}
		base := strings.ToUpper(strings.TrimSuffix(segment, path.Ext(segment)))
		if _, reserved := windowsReservedNames[base]; reserved {
			return "", fmt.Errorf("插件包文件名使用了系统保留名称：%s", raw)
		}
	}
	if strings.EqualFold(cleaned, ManifestName) && cleaned != ManifestName {
		return "", errors.New("plugin.json 必须使用小写文件名")
	}
	if strings.EqualFold(cleaned, SignatureFileName) && cleaned != SignatureFileName {
		return "", errors.New("signature.json 必须使用小写文件名")
	}
	return cleaned, nil
}

// encodeManifest is used by tests and helpers that normalize manifests.
func encodeManifest(manifest Manifest) ([]byte, error) {
	return json.MarshalIndent(manifest, "", "  ")
}
