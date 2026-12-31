package plugins

import (
	"bytes"
	"crypto/ed25519"
	"crypto/sha256"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"os"
	"path/filepath"
	"regexp"
	"sort"
	"strings"
	"time"
)

const (
	// SignatureFileName is the optional detached package signature file.
	SignatureFileName  = "signature.json"
	trustedKeysName    = "trusted_keys.json"
	signatureVersion   = 1
	signatureAlgorithm = "ed25519"
	maxSignatureBytes  = 8 << 10
)

var keyIDPattern = regexp.MustCompile(`^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$`)

// SignatureDocument is the on-disk signature.json shape.
type SignatureDocument struct {
	Version   int    `json:"version"`
	Algorithm string `json:"algorithm"`
	KeyID     string `json:"key_id"`
	Signature string `json:"signature"`
}

// TrustedKeyInfo is a trusted signing key as exposed by the manager.
type TrustedKeyInfo struct {
	KeyID     string    `json:"key_id"`
	PublicKey string    `json:"public_key"`
	Comment   string    `json:"comment,omitempty"`
	AddedAt   time.Time `json:"added_at,omitempty"`
}

type trustedKeyEntry struct {
	PublicKey string    `json:"public_key"`
	Comment   string    `json:"comment,omitempty"`
	AddedAt   time.Time `json:"added_at,omitempty"`
}

type trustedKeysFile struct {
	Version int                        `json:"version"`
	Keys    map[string]trustedKeyEntry `json:"keys"`
}

// SignatureMessage returns the exact bytes signed for a package digest.
func SignatureMessage(digest string) []byte {
	return []byte("linkpilot-plugin-v1\n" + digest)
}

// ComputePackageDigest hashes the sorted relative paths and SHA-256 of every
// package file except signature.json. Paths use forward slashes.
func ComputePackageDigest(files map[string][]byte) string {
	paths := make([]string, 0, len(files))
	for path := range files {
		if path == SignatureFileName {
			continue
		}
		paths = append(paths, path)
	}
	sort.Strings(paths)
	hasher := sha256.New()
	for _, path := range paths {
		fileHash := sha256.Sum256(files[path])
		fmt.Fprintf(hasher, "%s\n%s\n", path, hex.EncodeToString(fileHash[:]))
	}
	return hex.EncodeToString(hasher.Sum(nil))
}

// DigestDirectory recomputes a package digest from an installed directory.
func DigestDirectory(directory string) (string, error) {
	files := map[string][]byte{}
	err := filepath.WalkDir(directory, func(path string, entry fs.DirEntry, walkErr error) error {
		if walkErr != nil {
			return walkErr
		}
		if entry.IsDir() {
			return nil
		}
		if entry.Type()&os.ModeSymlink != 0 || !entry.Type().IsRegular() {
			return fmt.Errorf("插件目录包含不支持的条目：%s", entry.Name())
		}
		relative, err := filepath.Rel(directory, path)
		if err != nil {
			return err
		}
		normalized := filepath.ToSlash(relative)
		if normalized == SignatureFileName {
			return nil
		}
		info, err := entry.Info()
		if err != nil {
			return err
		}
		if info.Size() > maxPackageFileBytes {
			return fmt.Errorf("插件文件 %s 超过大小限制", normalized)
		}
		data, err := os.ReadFile(path)
		if err != nil {
			return err
		}
		files[normalized] = data
		return nil
	})
	if err != nil {
		return "", err
	}
	return ComputePackageDigest(files), nil
}

// VerifyPackageSignature verifies an optional signature.json using the given
// trusted keys. present is false when the package is unsigned.
func VerifyPackageSignature(files map[string][]byte, digest string, keys map[string]ed25519.PublicKey) (keyID string, present bool, err error) {
	raw, exists := files[SignatureFileName]
	if !exists {
		return "", false, nil
	}
	if len(raw) > maxSignatureBytes {
		return "", true, errors.New("signature.json 过大")
	}
	decoder := json.NewDecoder(bytes.NewReader(raw))
	decoder.DisallowUnknownFields()
	var document SignatureDocument
	if err := decoder.Decode(&document); err != nil {
		return "", true, fmt.Errorf("signature.json 格式无效：%w", err)
	}
	var extra any
	if err := decoder.Decode(&extra); !errors.Is(err, io.EOF) {
		return "", true, errors.New("signature.json 只能包含一个 JSON 对象")
	}
	if document.Version != signatureVersion {
		return "", true, fmt.Errorf("不支持的签名版本：%d", document.Version)
	}
	if document.Algorithm != signatureAlgorithm {
		return "", true, fmt.Errorf("不支持的签名算法：%q", document.Algorithm)
	}
	if !keyIDPattern.MatchString(document.KeyID) {
		return "", true, errors.New("签名 key_id 无效")
	}
	signature, err := base64.StdEncoding.DecodeString(document.Signature)
	if err != nil || len(signature) != ed25519.SignatureSize {
		return "", true, errors.New("签名内容不是有效的 Ed25519 签名")
	}
	publicKey, trusted := keys[document.KeyID]
	if !trusted {
		return document.KeyID, true, fmt.Errorf("签名密钥 %q 未被信任", document.KeyID)
	}
	if !ed25519.Verify(publicKey, SignatureMessage(digest), signature) {
		return document.KeyID, true, errors.New("插件包签名校验失败")
	}
	return document.KeyID, true, nil
}

// ParsePublicKey decodes a raw 32-byte Ed25519 public key in standard base64.
func ParsePublicKey(encoded string) (ed25519.PublicKey, error) {
	raw, err := base64.StdEncoding.DecodeString(strings.TrimSpace(encoded))
	if err != nil {
		return nil, errors.New("公钥必须是标准 Base64 编码")
	}
	if len(raw) != ed25519.PublicKeySize {
		return nil, fmt.Errorf("Ed25519 公钥必须是 %d 字节", ed25519.PublicKeySize)
	}
	return ed25519.PublicKey(raw), nil
}
