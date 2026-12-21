package services

import (
	"bytes"
	"crypto/sha256"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"image"
	_ "image/jpeg"
	_ "image/png"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"time"
)

const (
	maxBackgroundBytes       = 20 << 20
	maxAppearancePayload     = 28 << 20
	AppearanceBackgroundPath = "/linkpilot/appearance/background"
)

type appearanceDocument struct {
	Version          int            `json:"version"`
	Settings         map[string]any `json:"settings"`
	BackgroundFile   string         `json:"background_file,omitempty"`
	BackgroundSHA256 string         `json:"background_sha256,omitempty"`
}

type AppearanceService struct {
	mu             sync.Mutex
	path           string
	writeFile      func(string, []byte, os.FileMode) error
	revision       uint64
	backgroundPath string
	cachedKey      string
	cachedPayload  string
	cachedValid    bool
}

func (s *AppearanceService) write(path string, content []byte) error {
	if s.writeFile != nil {
		return s.writeFile(path, content, 0o600)
	}
	return atomicWriteFile(path, content, 0o600)
}

func NewAppearanceService() *AppearanceService {
	return &AppearanceService{path: filepath.Join(settingsDirectory(), "appearance.json")}
}

func (s *AppearanceService) Load() (string, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.loadLocked()
}

// StateKey cheaply identifies the current appearance inputs. Pollers compare
// it before calling Load, which otherwise re-reads and hashes appearance.json
// and the persisted wallpaper on every tick.
func (s *AppearanceService) StateKey() string {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.stateKeyLocked()
}

func fileStateKey(path string) string {
	info, err := os.Stat(path)
	if err != nil {
		return "absent"
	}
	return fmt.Sprintf("%d|%d", info.Size(), info.ModTime().UnixNano())
}

func (s *AppearanceService) stateKeyLocked() string {
	key := fmt.Sprintf("%d|%s", s.revision, fileStateKey(s.path))
	if s.backgroundPath != "" {
		key += "|" + fileStateKey(s.backgroundPath)
	}
	return key
}

func (s *AppearanceService) Save(payload string) (string, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if len(payload) == 0 || len(payload) > maxAppearancePayload {
		return "", fmt.Errorf("外观设置为空或超过 %d MiB", maxAppearancePayload>>20)
	}
	var settings map[string]any
	if err := json.Unmarshal([]byte(payload), &settings); err != nil {
		return "", fmt.Errorf("外观设置格式无效：%w", err)
	}
	if len(settings) == 0 {
		return "", fmt.Errorf("外观设置必须是非空 JSON 对象")
	}
	current, _ := s.readDocumentLocked()
	document := appearanceDocument{Version: 1, Settings: settings}
	committed := false
	newBackground := ""
	defer func() {
		if !committed && newBackground != "" {
			_ = os.Remove(newBackground)
		}
	}()
	backgroundSource, _ := settings["backgroundSource"].(string)
	backgroundURL, _ := settings["localBackgroundUrl"].(string)
	// Derived read-only fields exposed by Load must never be persisted.
	delete(settings, "localBackgroundUrl")
	delete(settings, "localBackgroundPath")

	if backgroundSource == "local" {
		if strings.HasPrefix(backgroundURL, "data:") {
			content, extension, mimeType, err := decodeBackgroundDataURL(backgroundURL)
			if err != nil {
				return "", err
			}
			digest := sha256.Sum256(content)
			document.BackgroundSHA256 = hex.EncodeToString(digest[:])
			// Never replace a resource referenced by the current JSON before the
			// new document commits. A crash can leave an orphan, not a broken old image.
			document.BackgroundFile = "background-" + document.BackgroundSHA256 + extension
			backgroundPath := filepath.Join(settingsDirectory(), "appearance", document.BackgroundFile)
			if current.BackgroundSHA256 != document.BackgroundSHA256 || current.BackgroundFile != document.BackgroundFile {
				_, statErr := os.Stat(backgroundPath)
				if err := s.write(backgroundPath, content); err != nil {
					return "", fmt.Errorf("保存背景图片失败，请检查配置目录权限：%w", err)
				}
				if os.IsNotExist(statErr) {
					newBackground = backgroundPath
				}
			}
			settings["localBackgroundMime"] = mimeType
		} else if current.BackgroundFile != "" {
			document.BackgroundFile = current.BackgroundFile
			document.BackgroundSHA256 = current.BackgroundSHA256
		} else {
			return "", fmt.Errorf("本地背景设置缺少图片数据")
		}
	}
	data, err := json.MarshalIndent(document, "", "  ")
	if err != nil {
		return "", fmt.Errorf("序列化外观设置失败：%w", err)
	}
	if err := s.write(s.path, data); err != nil {
		return "", fmt.Errorf("保存外观设置失败：%w", err)
	}
	committed = true
	if current.BackgroundFile != "" && current.BackgroundFile != document.BackgroundFile {
		_ = os.Remove(filepath.Join(settingsDirectory(), "appearance", filepath.Base(current.BackgroundFile)))
	}
	s.revision++
	s.cachedValid = false
	return s.loadLocked()
}

// ImportBackground reads a validated local image at path and stores it as the
// appearance wallpaper. It is the explicit-path counterpart to the WebView's
// Data URL Save flow for hosts that own the native file picker.
func (s *AppearanceService) ImportBackground(path string, payload string) (string, error) {
	path = strings.TrimSpace(path)
	if path == "" || strings.ContainsRune(path, 0) {
		return "", fmt.Errorf("背景图片路径无效")
	}
	info, err := os.Stat(path)
	if err != nil {
		return "", fmt.Errorf("读取背景图片失败：%w", err)
	}
	if !info.Mode().IsRegular() {
		return "", fmt.Errorf("背景图片必须是普通文件")
	}
	if info.Size() <= 0 || info.Size() > maxBackgroundBytes {
		return "", fmt.Errorf("背景图片为空或超过 %d MiB", maxBackgroundBytes>>20)
	}
	content, err := os.ReadFile(path)
	if err != nil {
		return "", fmt.Errorf("读取背景图片失败：%w", err)
	}
	if len(content) == 0 || len(content) > maxBackgroundBytes {
		return "", fmt.Errorf("背景图片为空或超过 %d MiB", maxBackgroundBytes>>20)
	}
	mimeType, _, valid := detectBackgroundType(content)
	if !valid {
		return "", fmt.Errorf("背景图片格式不支持")
	}
	if mimeType == "image/png" || mimeType == "image/jpeg" {
		config, _, err := image.DecodeConfig(bytes.NewReader(content))
		if err != nil || config.Width < 1 || config.Height < 1 || config.Width > 16384 || config.Height > 16384 {
			return "", fmt.Errorf("背景图片内容损坏或尺寸超过 16384×16384")
		}
	}
	var settings map[string]any
	if strings.TrimSpace(payload) != "" {
		if err := json.Unmarshal([]byte(payload), &settings); err != nil {
			return "", fmt.Errorf("外观设置格式无效：%w", err)
		}
	}
	if settings == nil {
		settings = map[string]any{}
	}
	delete(settings, "localBackgroundPath")
	settings["backgroundSource"] = "local"
	settings["localBackgroundUrl"] = "data:" + mimeType + ";base64," + base64.StdEncoding.EncodeToString(content)
	data, err := json.Marshal(settings)
	if err != nil {
		return "", fmt.Errorf("序列化外观设置失败：%w", err)
	}
	return s.Save(string(data))
}

func (s *AppearanceService) loadLocked() (string, error) {
	stateKey := s.stateKeyLocked()
	if s.cachedValid && s.cachedKey == stateKey {
		return s.cachedPayload, nil
	}
	payload, backgroundPath, err := s.loadUncachedLocked()
	if err != nil {
		s.cachedValid = false
		return "", err
	}
	s.backgroundPath = backgroundPath
	s.cachedKey = s.stateKeyLocked()
	s.cachedPayload = payload
	s.cachedValid = true
	return payload, nil
}

func (s *AppearanceService) loadUncachedLocked() (string, string, error) {
	document, err := s.readDocumentLocked()
	if os.IsNotExist(err) {
		return "", "", nil
	}
	if err != nil {
		return "", "", err
	}
	settings := cloneAnyMap(document.Settings)
	backgroundPath := ""
	if document.BackgroundFile != "" {
		path := filepath.Join(settingsDirectory(), "appearance", filepath.Base(document.BackgroundFile))
		if absolute, absErr := filepath.Abs(path); absErr == nil {
			path = absolute
		}
		backgroundPath = path
		content, readErr := os.ReadFile(path)
		if os.IsNotExist(readErr) {
			settings["backgroundSource"] = "system"
			delete(settings, "localBackgroundUrl")
			delete(settings, "localBackgroundPath")
			payload, marshalErr := json.Marshal(settings)
			if marshalErr != nil {
				return "", "", fmt.Errorf("读取外观设置失败：%w", marshalErr)
			}
			return string(payload), backgroundPath, nil
		}
		if readErr != nil {
			return "", "", fmt.Errorf("读取背景图片失败：%w", readErr)
		}
		mimeType, _, valid := detectBackgroundType(content)
		if !valid {
			return "", "", fmt.Errorf("保存的背景图片格式无效")
		}
		settings["localBackgroundMime"] = mimeType
		settings["localBackgroundUrl"] = AppearanceBackgroundPath + "?v=" + document.BackgroundSHA256
		// Native shells (the Rust CPUI client) read the persisted image directly
		// instead of pushing a multi-megabyte data URL through JSONL. This field
		// is derived at load time and stripped by Save/ImportBackground.
		settings["localBackgroundPath"] = path
	}
	payload, err := json.Marshal(settings)
	if err != nil {
		return "", "", fmt.Errorf("读取外观设置失败：%w", err)
	}
	return string(payload), backgroundPath, nil
}

// NewAppearanceBackgroundHandler keeps the persisted image out of Wails
// binding responses without exposing an http.ResponseWriter method as a Wails
// service binding.
func NewAppearanceBackgroundHandler(service *AppearanceService) http.Handler {
	return http.HandlerFunc(service.serveBackground)
}

// Returning a multi-megabyte Data URL from Load or Save can exceed WebView2's
// response buffering and make the frontend treat a valid appearance document
// as a failed load. The WebView fetches the image from this same-origin route
// instead.
func (s *AppearanceService) serveBackground(response http.ResponseWriter, request *http.Request) {
	s.mu.Lock()
	defer s.mu.Unlock()

	document, err := s.readDocumentLocked()
	if err != nil || document.BackgroundFile == "" {
		http.NotFound(response, request)
		return
	}
	if version := request.URL.Query().Get("v"); version != "" && version != document.BackgroundSHA256 {
		http.NotFound(response, request)
		return
	}

	path := filepath.Join(settingsDirectory(), "appearance", filepath.Base(document.BackgroundFile))
	content, err := os.ReadFile(path)
	if err != nil {
		http.NotFound(response, request)
		return
	}
	mimeType, _, valid := detectBackgroundType(content)
	if !valid {
		http.Error(response, "invalid background image", http.StatusUnsupportedMediaType)
		return
	}
	response.Header().Set("Content-Type", mimeType)
	response.Header().Set("Cache-Control", "private, max-age=31536000, immutable")
	http.ServeContent(response, request, filepath.Base(path), time.Time{}, bytes.NewReader(content))
}

func (s *AppearanceService) readDocumentLocked() (appearanceDocument, error) {
	data, err := os.ReadFile(s.path)
	if err != nil {
		return appearanceDocument{}, err
	}
	var document appearanceDocument
	if err := json.Unmarshal(data, &document); err != nil {
		return appearanceDocument{}, fmt.Errorf("外观设置文件损坏：%w", err)
	}
	if document.Version != 1 || document.Settings == nil {
		return appearanceDocument{}, fmt.Errorf("不支持的外观设置版本")
	}
	return document, nil
}

func decodeBackgroundDataURL(value string) ([]byte, string, string, error) {
	header, encoded, ok := strings.Cut(value, ",")
	headerLower := strings.ToLower(strings.TrimSpace(header))
	if !ok || !strings.HasPrefix(headerLower, "data:") || !strings.HasSuffix(headerLower, ";base64") {
		return nil, "", "", fmt.Errorf("背景图片必须使用 base64 Data URL")
	}
	content, err := base64.StdEncoding.DecodeString(encoded)
	if err != nil {
		return nil, "", "", fmt.Errorf("背景图片编码无效：%w", err)
	}
	if len(content) == 0 || len(content) > maxBackgroundBytes {
		return nil, "", "", fmt.Errorf("背景图片为空或超过 %d MiB", maxBackgroundBytes>>20)
	}
	mimeType, extension, valid := detectBackgroundType(content)
	if !valid {
		return nil, "", "", fmt.Errorf("背景图片格式不支持")
	}
	// File.type is derived from the filename/OS association and may be empty or
	// wrong after a user renames an image. Trust validated magic bytes instead
	// of rejecting an otherwise valid background because of its declared MIME.
	if mimeType == "image/png" || mimeType == "image/jpeg" {
		config, _, err := image.DecodeConfig(bytes.NewReader(content))
		if err != nil || config.Width < 1 || config.Height < 1 || config.Width > 16384 || config.Height > 16384 {
			return nil, "", "", fmt.Errorf("背景图片内容损坏或尺寸超过 16384×16384")
		}
	}
	return content, extension, mimeType, nil
}

func detectBackgroundType(content []byte) (string, string, bool) {
	switch {
	case len(content) >= 8 && bytes.Equal(content[:8], []byte("\x89PNG\r\n\x1a\n")):
		return "image/png", ".png", true
	case len(content) >= 3 && content[0] == 0xff && content[1] == 0xd8 && content[2] == 0xff:
		return "image/jpeg", ".jpg", true
	case len(content) >= 26 && content[0] == 'B' && content[1] == 'M':
		return "image/bmp", ".bmp", true
	case len(content) >= 30 && bytes.Equal(content[:4], []byte("RIFF")) && bytes.Equal(content[8:12], []byte("WEBP")):
		return "image/webp", ".webp", true
	default:
		return "", "", false
	}
}

func cloneAnyMap(value map[string]any) map[string]any {
	result := make(map[string]any, len(value))
	for key, item := range value {
		result[key] = item
	}
	return result
}
