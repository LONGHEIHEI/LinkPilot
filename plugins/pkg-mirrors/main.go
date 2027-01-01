// Command pkg-mirrors is a LinkPilot plugin for Python (pip / uv) and Rust
// (cargo) mirror configuration. It proposes config files through config.files
// and optional mirror routing domains through routing.rules. It never writes
// user files or mutates routing state; the host owns preview, backup, apply
// and restore.
package main

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net/url"
	"regexp"
	"sort"
	"strings"

	pluginsdk "github.com/LONGHEIHEI/LinkPilot/plugins/sdk/go"
)

const (
	hookRoutingRules = "routing.rules"
	hookConfigFiles  = "config.files"
)

var hostPattern = regexp.MustCompile(`^[a-z0-9]([a-z0-9.-]*[a-z0-9])?$`)

var pythonMirrors = map[string]struct {
	index   string
	domains []string
}{
	"tuna": {
		index:   "https://pypi.tuna.tsinghua.edu.cn/simple",
		domains: []string{"pypi.tuna.tsinghua.edu.cn", "mirrors.tuna.tsinghua.edu.cn"},
	},
	"aliyun": {
		index:   "https://mirrors.aliyun.com/pypi/simple/",
		domains: []string{"mirrors.aliyun.com"},
	},
	"ustc": {
		index:   "https://pypi.mirrors.ustc.edu.cn/simple/",
		domains: []string{"pypi.mirrors.ustc.edu.cn", "mirrors.ustc.edu.cn"},
	},
	"official": {
		index:   "https://pypi.org/simple",
		domains: []string{"pypi.org", "files.pythonhosted.org", "pypi.python.org"},
	},
}

var rustMirrors = map[string]struct {
	registry string
	domains  []string
}{
	"rsproxy": {
		registry: "sparse+https://rsproxy.cn/index/",
		domains:  []string{"rsproxy.cn"},
	},
	"ustc": {
		registry: "sparse+https://mirrors.ustc.edu.cn/crates.io-index/",
		domains:  []string{"mirrors.ustc.edu.cn"},
	},
	"tuna": {
		registry: "sparse+https://mirrors.tuna.tsinghua.edu.cn/crates.io-index/",
		domains:  []string{"mirrors.tuna.tsinghua.edu.cn"},
	},
	"official": {
		registry: "",
		domains:  []string{"crates.io", "index.crates.io", "static.crates.io"},
	},
}

type config struct {
	PythonMirror         string   `json:"python_mirror"`
	PythonCustomIndex    string   `json:"python_custom_index"`
	ManagePip            bool     `json:"manage_pip"`
	ManageUV             bool     `json:"manage_uv"`
	ManageCargo          bool     `json:"manage_cargo"`
	RustMirror           string   `json:"rust_mirror"`
	RustCustomRegistry   string   `json:"rust_custom_registry"`
	IncludeRouting       bool     `json:"include_routing"`
	IncludePythonRouting bool     `json:"include_python_routing"`
	IncludeRustRouting   bool     `json:"include_rust_routing"`
	ExtraDomains         []string `json:"extra_domains"`
}

func defaultConfig() config {
	return config{
		PythonMirror:         "tuna",
		ManagePip:            true,
		ManageUV:             true,
		ManageCargo:          true,
		RustMirror:           "rsproxy",
		IncludeRouting:       false,
		IncludePythonRouting: false,
		IncludeRustRouting:   false,
		ExtraDomains:         []string{},
	}
}

type rule struct {
	MatchType string `json:"match_type"`
	Value     string `json:"value"`
}

type rulesOutput struct {
	Rules []rule `json:"rules"`
}

type configFile struct {
	Target  string `json:"target"`
	Content string `json:"content"`
}

type filesOutput struct {
	Files []configFile `json:"files"`
}

type pkgMirrorsPlugin struct{}

func (pkgMirrorsPlugin) Initialize(_ context.Context, _ *pluginsdk.HostClient, params pluginsdk.InitializeParams) error {
	if params.Plugin.ID == "" {
		return errors.New("缺少插件 ID")
	}
	return nil
}

func (pkgMirrorsPlugin) Shutdown(context.Context) error { return nil }

func (pkgMirrorsPlugin) Handle(_ context.Context, hook string, params pluginsdk.HookParams) (any, error) {
	cfg := defaultConfig()
	encoded, err := json.Marshal(params.Config)
	if err != nil {
		return nil, fmt.Errorf("读取插件配置失败：%w", err)
	}
	if err := json.Unmarshal(encoded, &cfg); err != nil {
		return nil, fmt.Errorf("解析插件配置失败：%w", err)
	}
	switch hook {
	case hookRoutingRules:
		return buildRules(cfg)
	case hookConfigFiles:
		return buildFiles(cfg)
	default:
		return nil, fmt.Errorf("不支持的钩子：%s", hook)
	}
}

// normalizeHTTPURL validates an http/https endpoint and rejects whitespace,
// quotes, credentials and missing hosts so it is safe inside generated TOML
// and ini files.
func normalizeHTTPURL(raw, label string) (string, *url.URL, error) {
	trimmed := strings.TrimSpace(raw)
	if trimmed == "" {
		return "", nil, fmt.Errorf("%s不能为空", label)
	}
	if strings.ContainsAny(trimmed, " \t\r\n\"'\\") {
		return "", nil, fmt.Errorf("%s包含不允许的空白或引号", label)
	}
	parsed, err := url.Parse(trimmed)
	if err != nil {
		return "", nil, fmt.Errorf("%s无效：%w", label, err)
	}
	if parsed.Scheme != "http" && parsed.Scheme != "https" {
		return "", nil, fmt.Errorf("%s只支持 http/https", label)
	}
	if parsed.Hostname() == "" || parsed.User != nil {
		return "", nil, fmt.Errorf("%s缺少主机名或包含凭据", label)
	}
	if parsed.RawQuery != "" {
		return "", nil, fmt.Errorf("%s不能包含查询参数", label)
	}
	if parsed.Fragment != "" {
		return "", nil, fmt.Errorf("%s不能包含片段", label)
	}
	host := strings.ToLower(parsed.Hostname())
	if !hostPattern.MatchString(host) {
		return "", nil, fmt.Errorf("%s主机名无效：%q", label, host)
	}
	return parsed.String(), parsed, nil
}

func resolvePython(cfg config) (string, []string, error) {
	if cfg.PythonMirror != "custom" {
		mirror, ok := pythonMirrors[cfg.PythonMirror]
		if !ok {
			return "", nil, fmt.Errorf("未知的 Python 镜像选项：%q", cfg.PythonMirror)
		}
		return mirror.index, mirror.domains, nil
	}
	index, parsed, err := normalizeHTTPURL(cfg.PythonCustomIndex, "自定义 Python 索引地址")
	if err != nil {
		return "", nil, err
	}
	return index, []string{strings.ToLower(parsed.Hostname())}, nil
}

func resolveRust(cfg config) (string, []string, error) {
	if cfg.RustMirror != "custom" {
		mirror, ok := rustMirrors[cfg.RustMirror]
		if !ok {
			return "", nil, fmt.Errorf("未知的 Rust 镜像选项：%q", cfg.RustMirror)
		}
		return mirror.registry, mirror.domains, nil
	}
	raw := strings.TrimSpace(cfg.RustCustomRegistry)
	if raw == "" {
		return "", nil, errors.New("自定义 Cargo 索引地址不能为空")
	}
	httpURL := strings.TrimPrefix(raw, "sparse+")
	normalized, parsed, err := normalizeHTTPURL(httpURL, "自定义 Cargo 索引地址")
	if err != nil {
		return "", nil, err
	}
	registry := "sparse+" + normalized
	return registry, []string{strings.ToLower(parsed.Hostname())}, nil
}

func buildFiles(cfg config) (filesOutput, error) {
	pythonIndex, _, err := resolvePython(cfg)
	if err != nil {
		return filesOutput{}, err
	}
	rustRegistry, _, err := resolveRust(cfg)
	if err != nil {
		return filesOutput{}, err
	}
	files := make([]configFile, 0, 3)
	if cfg.ManagePip {
		content := "[global]\nindex-url = " + pythonIndex + "\n"
		files = append(files, configFile{Target: "pip_conf", Content: content})
	}
	if cfg.ManageUV {
		content := "[[index]]\nurl = \"" + pythonIndex + "\"\ndefault = true\n"
		files = append(files, configFile{Target: "uv_toml", Content: content})
	}
	if cfg.ManageCargo {
		var content string
		if cfg.RustMirror == "official" {
			content = "# LinkPilot: 使用官方 crates.io 源，无需配置镜像。\n"
		} else {
			content = "[source.crates-io]\nreplace-with = \"linkpilot-mirror\"\n\n[source.linkpilot-mirror]\nregistry = \"" + rustRegistry + "\"\n"
		}
		files = append(files, configFile{Target: "cargo_config", Content: content})
	}
	sort.Slice(files, func(i, j int) bool { return files[i].Target < files[j].Target })
	return filesOutput{Files: files}, nil
}

func buildRules(cfg config) (rulesOutput, error) {
	_, pythonDomains, err := resolvePython(cfg)
	if err != nil {
		return rulesOutput{}, err
	}
	_, rustDomains, err := resolveRust(cfg)
	if err != nil {
		return rulesOutput{}, err
	}
	domains := make([]string, 0, 16)
	if cfg.IncludeRouting {
		if cfg.IncludePythonRouting {
			domains = append(domains, pythonDomains...)
		}
		if cfg.IncludeRustRouting {
			domains = append(domains, rustDomains...)
		}
		for _, raw := range cfg.ExtraDomains {
			domain := strings.ToLower(strings.TrimSuffix(strings.TrimSpace(raw), "."))
			if domain == "" {
				continue
			}
			if strings.ContainsAny(domain, " /\\:\x00?#@") {
				return rulesOutput{}, fmt.Errorf("附加域名格式无效：%s", domain)
			}
			domains = append(domains, domain)
		}
	}
	sort.Strings(domains)
	seen := map[string]struct{}{}
	rules := make([]rule, 0, len(domains))
	for _, domain := range domains {
		if _, duplicate := seen[domain]; duplicate {
			continue
		}
		seen[domain] = struct{}{}
		if len(rules) >= 128 {
			return rulesOutput{}, errors.New("规则数量超过 128 条上限")
		}
		rules = append(rules, rule{MatchType: "domain", Value: domain})
	}
	return rulesOutput{Rules: rules}, nil
}

func main() {
	pluginsdk.MustServe(pkgMirrorsPlugin{})
}
