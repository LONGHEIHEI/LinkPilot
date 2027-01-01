package plugins

import (
	"bytes"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"regexp"
	"strings"
	"unicode/utf8"
)

const (
	// ProtocolVersion identifies the plugin JSONL protocol spoken between the
	// host and out-of-process plugins.
	ProtocolVersion = "linkpilot-plugin-v1"
	// HostAPIVersion is the host contract this build implements.
	HostAPIVersion = "1.2.0"
	// ManifestName is the required manifest file at the package root.
	ManifestName = "plugin.json"
	// SchemaVersion is the only manifest schema version understood in v1.
	SchemaVersion = 1

	maxManifestBytes     = 64 << 10
	defaultHookTimeoutMS = 5000
	minHookTimeoutMS     = 100
	maxHookTimeoutMS     = 30000

	HookRoutingRules = "routing.rules"
	HookConfigFiles  = "config.files"
	HookURLRewrites  = "url.rewrites"

	PermissionStorage     = "storage"
	PermissionConfigFiles = "config_files"
)

var (
	pluginIDPattern  = regexp.MustCompile(`^[a-z0-9]([a-z0-9._-]{1,62}[a-z0-9])?$`)
	configKeyPattern = regexp.MustCompile(`^[a-z][a-z0-9_]{0,63}$`)
	runtimeArgMax    = 16
	runtimeArgLen    = 256
	hookMethodByHook = map[string]string{
		HookRoutingRules: "hooks/routing.rules",
		HookConfigFiles:  "hooks/config.files",
		HookURLRewrites:  "hooks/url.rewrites",
	}
	knownPermissions = map[string]struct{}{
		PermissionStorage:     {},
		PermissionConfigFiles: {},
	}
	pluginCapKinds = map[string]struct{}{"hook": {}}
)

// RuntimeSpec declares the out-of-process executable shipped inside a package.
type RuntimeSpec struct {
	Type    string   `json:"type"`
	Command string   `json:"command"`
	Args    []string `json:"args,omitempty"`
}

// Capability declares one hook the plugin exposes.
type Capability struct {
	Name      string `json:"name"`
	Kind      string `json:"kind,omitempty"`
	Method    string `json:"method"`
	TimeoutMS int    `json:"timeout_ms,omitempty"`
}

// Manifest is the validated plugin.json document. Decoding is strict: unknown
// fields anywhere in the document are rejected.
type Manifest struct {
	SchemaVersion int           `json:"schema_version"`
	ID            string        `json:"id"`
	Name          string        `json:"name"`
	Version       string        `json:"version"`
	Description   string        `json:"description"`
	Author        string        `json:"author"`
	License       string        `json:"license,omitempty"`
	Homepage      string        `json:"homepage,omitempty"`
	HostAPI       string        `json:"host_api"`
	Runtime       RuntimeSpec   `json:"runtime"`
	Capabilities  []Capability  `json:"capabilities"`
	Permissions   []string      `json:"permissions"`
	ConfigSchema  *ConfigSchema `json:"config_schema,omitempty"`
	// Normalized values filled by ParseManifest.
	parsedVersion Version    `json:"-"`
	hostRange     Constraint `json:"-"`
}

// EffectiveConfigSchema returns the root object schema; plugins without a
// declared schema only accept an empty configuration object.
func (m Manifest) EffectiveConfigSchema() *ConfigSchema {
	if m.ConfigSchema != nil {
		return m.ConfigSchema
	}
	return &ConfigSchema{Type: "object"}
}

// HookCapability looks up a declared hook capability by name.
func (m Manifest) HookCapability(name string) (Capability, bool) {
	for _, capability := range m.Capabilities {
		if capability.Name == name && capability.Kind == "hook" {
			return capability, true
		}
	}
	return Capability{}, false
}

// ParsedVersion returns the version parsed during manifest validation.
func (m Manifest) ParsedVersion() Version {
	return m.parsedVersion
}

// Compatible reports whether this build's host API satisfies the manifest.
func (m Manifest) Compatible() bool {
	host, err := ParseVersion(HostAPIVersion)
	if err != nil {
		return false
	}
	return m.hostRange.Allows(host)
}

// Clone returns a deep copy using JSON round-tripping; callers can mutate the
// result without racing other manager users.
func (m Manifest) Clone() Manifest {
	data, _ := json.Marshal(m)
	var copy Manifest
	if err := json.Unmarshal(data, &copy); err != nil {
		return m
	}
	copy.parsedVersion, _ = ParseVersion(copy.Version)
	copy.hostRange, _ = ParseConstraint(copy.HostAPI)
	for index := range copy.Capabilities {
		if copy.Capabilities[index].Kind == "" {
			copy.Capabilities[index].Kind = "hook"
		}
		if copy.Capabilities[index].TimeoutMS == 0 {
			copy.Capabilities[index].TimeoutMS = defaultHookTimeoutMS
		}
	}
	return copy
}

// ParseManifest decodes and strictly validates a plugin manifest.
func ParseManifest(data []byte) (Manifest, error) {
	if len(data) == 0 {
		return Manifest{}, errors.New("plugin.json 不能为空")
	}
	if len(data) > maxManifestBytes {
		return Manifest{}, fmt.Errorf("plugin.json 不能超过 %d 字节", maxManifestBytes)
	}
	if !utf8.Valid(data) {
		return Manifest{}, errors.New("plugin.json 必须是有效的 UTF-8 文本")
	}
	decoder := json.NewDecoder(bytes.NewReader(data))
	decoder.DisallowUnknownFields()
	var manifest Manifest
	if err := decoder.Decode(&manifest); err != nil {
		return Manifest{}, fmt.Errorf("plugin.json 格式无效：%w", err)
	}
	if err := ensureSingleJSONValue(decoder); err != nil {
		return Manifest{}, err
	}
	if err := validateManifest(&manifest); err != nil {
		return Manifest{}, err
	}
	return manifest, nil
}

func ensureSingleJSONValue(decoder *json.Decoder) error {
	var extra any
	err := decoder.Decode(&extra)
	if errors.Is(err, io.EOF) {
		return nil
	}
	if err != nil {
		return fmt.Errorf("plugin.json 尾部存在无效内容：%w", err)
	}
	return errors.New("plugin.json 只能包含一个 JSON 对象")
}

func validateManifest(manifest *Manifest) error {
	if manifest.SchemaVersion != SchemaVersion {
		return fmt.Errorf("不支持的插件清单版本：%d（当前仅支持 %d）", manifest.SchemaVersion, SchemaVersion)
	}
	if len(manifest.ID) < 3 || len(manifest.ID) > 64 || !pluginIDPattern.MatchString(manifest.ID) || strings.Contains(manifest.ID, "..") {
		return fmt.Errorf("插件 ID 无效：%q（仅允许小写字母、数字、点、短横线和下划线，长度 3-64）", manifest.ID)
	}
	if err := validateText("插件名称", manifest.Name, true, 80); err != nil {
		return err
	}
	if err := validateText("插件描述", manifest.Description, true, 500); err != nil {
		return err
	}
	if err := validateText("插件作者", manifest.Author, true, 120); err != nil {
		return err
	}
	if err := validateText("插件许可证", manifest.License, false, 80); err != nil {
		return err
	}
	if manifest.Homepage != "" {
		if len(manifest.Homepage) > 300 || !(strings.HasPrefix(manifest.Homepage, "https://") || strings.HasPrefix(manifest.Homepage, "http://")) {
			return errors.New("插件主页必须是 http(s) 地址")
		}
	}
	version, err := ParseVersion(manifest.Version)
	if err != nil {
		return fmt.Errorf("插件版本无效：%w", err)
	}
	manifest.parsedVersion = version
	constraint, err := ParseConstraint(manifest.HostAPI)
	if err != nil {
		return err
	}
	manifest.hostRange = constraint
	if manifest.Runtime.Type != "executable" {
		return fmt.Errorf("不支持的运行时类型：%q（v1 仅支持 executable）", manifest.Runtime.Type)
	}
	if err := validateRuntimeCommand(manifest.Runtime.Command); err != nil {
		return err
	}
	if len(manifest.Runtime.Args) > runtimeArgMax {
		return fmt.Errorf("运行时参数不能超过 %d 个", runtimeArgMax)
	}
	for index, arg := range manifest.Runtime.Args {
		if len(arg) > runtimeArgLen || strings.ContainsRune(arg, '\x00') || !utf8.ValidString(arg) {
			return fmt.Errorf("运行时第 %d 个参数无效", index+1)
		}
	}
	if len(manifest.Capabilities) == 0 {
		return errors.New("插件至少需要声明一个能力")
	}
	if len(manifest.Capabilities) > 16 {
		return errors.New("插件能力数量不能超过 16 个")
	}
	seenCapabilities := map[string]struct{}{}
	for index := range manifest.Capabilities {
		capability := &manifest.Capabilities[index]
		if capability.Kind == "" {
			capability.Kind = "hook"
		}
		if _, ok := pluginCapKinds[capability.Kind]; !ok {
			return fmt.Errorf("不支持的能力类型：%q", capability.Kind)
		}
		expectedMethod, known := hookMethodByHook[capability.Name]
		if !known {
			return fmt.Errorf("不支持的钩子：%q", capability.Name)
		}
		if _, duplicate := seenCapabilities[capability.Name]; duplicate {
			return fmt.Errorf("重复声明能力：%q", capability.Name)
		}
		seenCapabilities[capability.Name] = struct{}{}
		if capability.Method != expectedMethod {
			return fmt.Errorf("钩子 %s 的方法名必须是 %s", capability.Name, expectedMethod)
		}
		if capability.TimeoutMS == 0 {
			capability.TimeoutMS = defaultHookTimeoutMS
		}
		if capability.TimeoutMS < minHookTimeoutMS || capability.TimeoutMS > maxHookTimeoutMS {
			return fmt.Errorf("钩子 %s 的超时必须在 %d-%d 毫秒之间", capability.Name, minHookTimeoutMS, maxHookTimeoutMS)
		}
	}
	if manifest.Permissions == nil {
		manifest.Permissions = []string{}
	}
	if len(manifest.Permissions) > 8 {
		return errors.New("插件权限数量不能超过 8 个")
	}
	seenPermissions := map[string]struct{}{}
	for _, permission := range manifest.Permissions {
		if permission == "" {
			return errors.New("插件权限名不能为空")
		}
		if _, known := knownPermissions[permission]; !known {
			return fmt.Errorf("不支持的插件权限：%q", permission)
		}
		if _, duplicate := seenPermissions[permission]; duplicate {
			return fmt.Errorf("重复声明权限：%q", permission)
		}
		seenPermissions[permission] = struct{}{}
	}
	if _, configHook := seenCapabilities[HookConfigFiles]; configHook {
		if _, allowed := seenPermissions[PermissionConfigFiles]; !allowed {
			return errors.New("声明 config.files 钩子必须同时声明 config_files 权限")
		}
	}
	if manifest.ConfigSchema != nil {
		if manifest.ConfigSchema.Type != "object" {
			return errors.New("config_schema 顶层类型必须是 object")
		}
		if err := validateSchema(manifest.ConfigSchema); err != nil {
			return fmt.Errorf("config_schema 无效：%w", err)
		}
	}
	return nil
}

func validateText(label, value string, required bool, maxBytes int) error {
	if !utf8.ValidString(value) {
		return fmt.Errorf("%s 必须是有效的 UTF-8 文本", label)
	}
	trimmed := strings.TrimSpace(value)
	if required && trimmed == "" {
		return fmt.Errorf("%s 不能为空", label)
	}
	if len(value) > maxBytes {
		return fmt.Errorf("%s 不能超过 %d 字节", label, maxBytes)
	}
	if strings.ContainsAny(value, "\x00\r\n") {
		return fmt.Errorf("%s 不能包含控制字符", label)
	}
	return nil
}

func validateRuntimeCommand(command string) error {
	if command == "" || len(command) > 200 || !utf8.ValidString(command) {
		return errors.New("运行时命令不能为空")
	}
	if strings.ContainsRune(command, '\x00') || strings.ContainsAny(command, "\\:") || strings.HasPrefix(command, "/") {
		return errors.New("运行时命令必须是插件包内的相对路径，不能是绝对路径或包含反斜杠")
	}
	cleaned := strings.TrimSuffix(command, "/")
	parts := strings.Split(cleaned, "/")
	if cleaned == "" || len(parts) > 4 {
		return errors.New("运行时命令路径层级过深")
	}
	for _, part := range parts {
		if part == "" || part == "." || part == ".." {
			return errors.New("运行时命令不能包含路径穿越或空路径段")
		}
	}
	if strings.EqualFold(cleaned, ManifestName) || strings.EqualFold(cleaned, SignatureFileName) {
		return errors.New("运行时命令不能指向清单或签名文件")
	}
	return nil
}
