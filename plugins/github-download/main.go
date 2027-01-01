// Command github-download is a LinkPilot plugin for accelerating GitHub
// download links. Its primary behavior implements the url.rewrites hook by
// prepending a trusted user-configured acceleration prefix to supported GitHub
// Release, archive, Raw, Gist Raw and Codeload URLs. Optional domain routing
// suggestions remain available and are disabled by default. The plugin is
// read-only: it never opens a browser or changes LinkPilot state.
package main

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net/url"
	"sort"
	"strings"

	pluginsdk "github.com/LONGHEIHEI/LinkPilot/plugins/sdk/go"
)

const (
	hookRoutingRules = "routing.rules"
	hookURLRewrites  = "url.rewrites"
	maxPrefixLen     = 512
)

var githubDomainGroups = []struct {
	configKey string
	domains   []string
}{
	{"include_web", []string{
		"github.com",
		"github.githubassets.com",
		"avatars.githubusercontent.com",
		"camo.githubusercontent.com",
		"user-images.githubusercontent.com",
		"private-user-images.githubusercontent.com",
		"gist.github.com",
		"github.io",
		"github.blog",
		"github.dev",
	}},
	{"include_api", []string{
		"api.github.com",
		"uploads.github.com",
	}},
	{"include_download", []string{
		"codeload.github.com",
		"objects.githubusercontent.com",
		"release-assets.githubusercontent.com",
		"raw.githubusercontent.com",
		"media.githubusercontent.com",
		"github-releases.githubusercontent.com",
		"lfs.github.com",
		"objects-origin.githubusercontent.com",
	}},
	{"include_clone", []string{
		"github.com",
		"codeload.github.com",
	}},
}

type config struct {
	AccelerationPrefix      string   `json:"acceleration_prefix"`
	AccelerateReleaseAssets bool     `json:"accelerate_release_assets"`
	AccelerateArchives      bool     `json:"accelerate_archives"`
	AccelerateRaw           bool     `json:"accelerate_raw"`
	AccelerateGistRaw       bool     `json:"accelerate_gist_raw"`
	AccelerateCodeload      bool     `json:"accelerate_codeload"`
	IncludeRouting          bool     `json:"include_routing"`
	IncludeWeb              bool     `json:"include_web"`
	IncludeAPI              bool     `json:"include_api"`
	IncludeDownload         bool     `json:"include_download"`
	IncludeClone            bool     `json:"include_clone"`
	ExtraDomains            []string `json:"extra_domains"`
}

func defaultConfig() config {
	return config{
		AccelerationPrefix:      "",
		AccelerateReleaseAssets: true,
		AccelerateArchives:      true,
		AccelerateRaw:           true,
		AccelerateGistRaw:       true,
		AccelerateCodeload:      true,
		IncludeRouting:          false,
		IncludeWeb:              true,
		IncludeAPI:              true,
		IncludeDownload:         true,
		IncludeClone:            true,
		ExtraDomains:            []string{},
	}
}

type rule struct {
	MatchType string `json:"match_type"`
	Value     string `json:"value"`
}

type rulesOutput struct {
	Rules []rule `json:"rules"`
}

type rewrite struct {
	ID             string `json:"id"`
	Category       string `json:"category"`
	Label          string `json:"label"`
	Description    string `json:"description"`
	AcceleratedURL string `json:"accelerated_url"`
}

type rewritesOutput struct {
	Rewrites []rewrite `json:"rewrites"`
}

type githubPlugin struct{}

func (githubPlugin) Initialize(_ context.Context, _ *pluginsdk.HostClient, params pluginsdk.InitializeParams) error {
	if params.Plugin.ID == "" {
		return errors.New("缺少插件 ID")
	}
	return nil
}

func (githubPlugin) Shutdown(context.Context) error { return nil }

func (githubPlugin) Handle(_ context.Context, hook string, params pluginsdk.HookParams) (any, error) {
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
	case hookURLRewrites:
		var hookContext struct {
			URL string `json:"url"`
		}
		if len(params.Context) > 0 {
			if err := json.Unmarshal(params.Context, &hookContext); err != nil {
				return nil, fmt.Errorf("解析钩子上下文失败：%w", err)
			}
		}
		return buildRewrites(cfg, hookContext.URL)
	default:
		return nil, fmt.Errorf("不支持的钩子：%s", hook)
	}
}

func normalizeAccelerationPrefix(raw string) (string, error) {
	prefix := strings.TrimSpace(raw)
	if prefix == "" {
		return "", nil
	}
	if len(prefix) > maxPrefixLen {
		return "", fmt.Errorf("加速前缀不能超过 %d 字节", maxPrefixLen)
	}
	for _, r := range prefix {
		if r <= 0x20 || r == 0x7f || r == '"' || r == '\'' || r == '<' || r == '>' || r == '\\' || r == '`' {
			return "", errors.New("加速前缀包含不允许的空白、控制字符或引号")
		}
	}
	parsed, err := url.Parse(prefix)
	if err != nil {
		return "", errors.New("加速前缀格式无效")
	}
	if !strings.EqualFold(parsed.Scheme, "http") && !strings.EqualFold(parsed.Scheme, "https") {
		return "", errors.New("加速前缀仅支持 http 或 https 协议")
	}
	if parsed.Host == "" || parsed.Hostname() == "" {
		return "", errors.New("加速前缀缺少主机名")
	}
	if parsed.User != nil {
		return "", errors.New("加速前缀不能包含用户名或密码")
	}
	if parsed.RawQuery != "" || parsed.ForceQuery || parsed.Fragment != "" || parsed.RawFragment != "" {
		return "", errors.New("加速前缀不能包含查询参数或片段")
	}
	for _, segment := range strings.Split(parsed.Path, "/") {
		if segment == "." || segment == ".." {
			return "", errors.New("加速前缀路径不能包含 . 或 .. 片段")
		}
	}
	if !strings.HasSuffix(prefix, "/") {
		prefix += "/"
	}
	return prefix, nil
}

type rewriteMatch struct {
	id          string
	category    string
	label       string
	description string
	enabled     bool
}

func classifyGitHubURL(rawURL string) (rewriteMatch, bool) {
	if !strings.HasPrefix(rawURL, "https://") {
		return rewriteMatch{}, false
	}
	parsed, err := url.Parse(rawURL)
	if err != nil || parsed.Scheme != "https" {
		return rewriteMatch{}, false
	}
	if parsed.User != nil || parsed.Fragment != "" || parsed.RawFragment != "" || parsed.Opaque != "" {
		return rewriteMatch{}, false
	}
	if parsed.Host != strings.ToLower(parsed.Host) || parsed.Port() != "" {
		return rewriteMatch{}, false
	}
	path := parsed.Path
	if !strings.HasPrefix(path, "/") {
		return rewriteMatch{}, false
	}
	for _, segment := range strings.Split(path, "/") {
		if segment == "." || segment == ".." || segment == "" && strings.Contains(path, "//") {
			return rewriteMatch{}, false
		}
	}
	segments := strings.Split(strings.TrimPrefix(path, "/"), "/")
	switch parsed.Host {
	case "github.com":
		if len(segments) >= 6 && segments[2] == "releases" && segments[3] == "download" && segments[4] != "" && segments[5] != "" {
			return rewriteMatch{
				id:          "github-release-asset",
				category:    "release-assets",
				label:       "GitHub Release 附件加速",
				description: "通过加速前缀下载 GitHub Release 附件。",
				enabled:     true,
			}, true
		}
		if len(segments) >= 4 && segments[2] == "archive" && strings.Join(segments[3:], "/") != "" {
			return rewriteMatch{
				id:          "github-archive",
				category:    "archives",
				label:       "GitHub 归档下载加速",
				description: "通过加速前缀下载 GitHub 仓库归档（zip / tar.gz）。",
				enabled:     true,
			}, true
		}
		if len(segments) >= 5 && segments[2] == "raw" && strings.Join(segments[3:], "/") != "" {
			return rewriteMatch{
				id:          "github-raw",
				category:    "raw",
				label:       "GitHub Raw 文件加速",
				description: "通过加速前缀获取 GitHub 仓库 Raw 文件。",
				enabled:     true,
			}, true
		}
	case "release-assets.githubusercontent.com":
		if len(segments) >= 1 && segments[0] != "" {
			return rewriteMatch{
				id:          "github-release-asset",
				category:    "release-assets",
				label:       "GitHub Release 附件加速",
				description: "通过加速前缀下载 GitHub Release 附件。",
				enabled:     true,
			}, true
		}
	case "raw.githubusercontent.com":
		if len(segments) >= 4 && strings.Join(segments[3:], "/") != "" {
			return rewriteMatch{
				id:          "github-raw",
				category:    "raw",
				label:       "GitHub Raw 文件加速",
				description: "通过加速前缀获取 GitHub 仓库 Raw 文件。",
				enabled:     true,
			}, true
		}
	case "gist.githubusercontent.com":
		if len(segments) >= 4 && segments[2] == "raw" && strings.Join(segments[3:], "/") != "" {
			return rewriteMatch{
				id:          "github-gist-raw",
				category:    "gist-raw",
				label:       "GitHub Gist Raw 加速",
				description: "通过加速前缀获取 GitHub Gist Raw 文件。",
				enabled:     true,
			}, true
		}
	case "gist.github.com":
		if len(segments) >= 4 && segments[2] == "raw" && strings.Join(segments[3:], "/") != "" {
			return rewriteMatch{
				id:          "github-gist-raw",
				category:    "gist-raw",
				label:       "GitHub Gist Raw 加速",
				description: "通过加速前缀获取 GitHub Gist Raw 文件。",
				enabled:     true,
			}, true
		}
	case "codeload.github.com":
		if len(segments) >= 4 && (segments[2] == "zip" || segments[2] == "tar.gz") && strings.Join(segments[3:], "/") != "" {
			return rewriteMatch{
				id:          "github-codeload",
				category:    "codeload",
				label:       "GitHub Codeload 归档加速",
				description: "通过加速前缀下载 Codeload 归档。",
				enabled:     true,
			}, true
		}
	}
	return rewriteMatch{}, false
}

func rewriteEnabled(cfg config, id string) bool {
	switch id {
	case "github-release-asset":
		return cfg.AccelerateReleaseAssets
	case "github-archive":
		return cfg.AccelerateArchives
	case "github-raw":
		return cfg.AccelerateRaw
	case "github-gist-raw":
		return cfg.AccelerateGistRaw
	case "github-codeload":
		return cfg.AccelerateCodeload
	default:
		return false
	}
}

// buildRewrites classifies one already-validated URL and returns at most one
// prefix rewrite when the category is enabled. Unsupported URLs return an
// empty rewrite list rather than an error so the generic URL tool can query
// every enabled plugin.
func buildRewrites(cfg config, rawURL string) (rewritesOutput, error) {
	empty := rewritesOutput{Rewrites: []rewrite{}}
	prefix, err := normalizeAccelerationPrefix(cfg.AccelerationPrefix)
	if err != nil {
		return rewritesOutput{}, err
	}
	if prefix == "" {
		return empty, nil
	}
	trimmed := strings.TrimSpace(rawURL)
	if trimmed == "" {
		return rewritesOutput{}, errors.New("缺少需要转换的链接")
	}
	match, ok := classifyGitHubURL(trimmed)
	if !ok || !rewriteEnabled(cfg, match.id) {
		return empty, nil
	}
	return rewritesOutput{Rewrites: []rewrite{{
		ID:             match.id,
		Category:       match.category,
		Label:          match.label,
		Description:    match.description,
		AcceleratedURL: prefix + trimmed,
	}}}, nil
}

func buildRules(cfg config) (rulesOutput, error) {
	if !cfg.IncludeRouting {
		return rulesOutput{Rules: []rule{}}, nil
	}
	enabled := map[string]bool{
		"include_web":      cfg.IncludeWeb,
		"include_api":      cfg.IncludeAPI,
		"include_download": cfg.IncludeDownload,
		"include_clone":    cfg.IncludeClone,
	}
	seen := map[string]struct{}{}
	domains := make([]string, 0, 32)
	add := func(domain string) error {
		domain = strings.ToLower(strings.TrimSpace(domain))
		domain = strings.TrimSuffix(domain, ".")
		if domain == "" {
			return nil
		}
		if strings.ContainsAny(domain, " /\\:\x00?#@") {
			return fmt.Errorf("附加域名格式无效：%s", domain)
		}
		if _, duplicate := seen[domain]; duplicate {
			return nil
		}
		if len(domains) >= 128 {
			return errors.New("规则数量超过 128 条上限")
		}
		seen[domain] = struct{}{}
		domains = append(domains, domain)
		return nil
	}
	for _, group := range githubDomainGroups {
		if !enabled[group.configKey] {
			continue
		}
		for _, domain := range group.domains {
			if err := add(domain); err != nil {
				return rulesOutput{}, err
			}
		}
	}
	for _, domain := range cfg.ExtraDomains {
		if err := add(domain); err != nil {
			return rulesOutput{}, err
		}
	}
	sort.Strings(domains)
	rules := make([]rule, 0, len(domains))
	for _, domain := range domains {
		rules = append(rules, rule{MatchType: "domain", Value: domain})
	}
	return rulesOutput{Rules: rules}, nil
}

func main() {
	pluginsdk.MustServe(githubPlugin{})
}
