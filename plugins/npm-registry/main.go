// Command npm-registry is a LinkPilot plugin for npm / pnpm registry
// configuration. It proposes an .npmrc config file through the config.files
// hook and optional registry domain routing rules through routing.rules.
// It is side-effect free: the host owns preview, backup, apply and restore.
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

var (
	registryScopePattern = regexp.MustCompile(`^@[a-z0-9][a-z0-9._-]*$`)
	registryHostPattern  = regexp.MustCompile(`^[a-z0-9]([a-z0-9.-]*[a-z0-9])?$`)
)

var builtinRegistries = map[string]string{
	"npmmirror": "https://registry.npmmirror.com/",
	"npmjs":     "https://registry.npmjs.org/",
}

type config struct {
	Registry         string   `json:"registry"`
	CustomRegistry   string   `json:"custom_registry"`
	ScopedRegistries []string `json:"scoped_registries"`
	ManageNpmRC      bool     `json:"manage_npmrc"`
	IncludeRouting   bool     `json:"include_routing"`
	ExtraDomains     []string `json:"extra_domains"`
}

func defaultConfig() config {
	return config{
		Registry:         "npmmirror",
		ScopedRegistries: []string{},
		ManageNpmRC:      true,
		IncludeRouting:   false,
		ExtraDomains:     []string{},
	}
}

type scopedRegistry struct {
	Scope string
	URL   string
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

type npmRegistryPlugin struct{}

func (npmRegistryPlugin) Initialize(_ context.Context, _ *pluginsdk.HostClient, params pluginsdk.InitializeParams) error {
	if params.Plugin.ID == "" {
		return errors.New("缺少插件 ID")
	}
	return nil
}

func (npmRegistryPlugin) Shutdown(context.Context) error { return nil }

func (npmRegistryPlugin) Handle(_ context.Context, hook string, params pluginsdk.HookParams) (any, error) {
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

// normalizeRegistryURL validates a registry endpoint and returns it with a
// trailing slash. Credentials in the URL are rejected so tokens never end up
// in generated config files or routing rules.
func normalizeRegistryURL(raw string) (string, *url.URL, error) {
	trimmed := strings.TrimSpace(raw)
	if trimmed == "" {
		return "", nil, errors.New("registry 地址不能为空")
	}
	if strings.ContainsAny(trimmed, " \t\r\n\"'\\") {
		return "", nil, errors.New("registry 地址包含不允许的空白或引号")
	}
	parsed, err := url.Parse(trimmed)
	if err != nil {
		return "", nil, fmt.Errorf("registry 地址无效：%w", err)
	}
	if parsed.Scheme != "http" && parsed.Scheme != "https" {
		return "", nil, errors.New("registry 地址只支持 http/https")
	}
	if parsed.Hostname() == "" || parsed.User != nil {
		return "", nil, errors.New("registry 地址缺少主机名或包含凭据")
	}
	if parsed.RawQuery != "" {
		return "", nil, errors.New("registry 地址不能包含查询参数")
	}
	if parsed.Fragment != "" {
		return "", nil, errors.New("registry 地址不能包含片段")
	}
	normalized := strings.TrimRight(parsed.String(), "/") + "/"
	return normalized, parsed, nil
}

func resolveConfig(cfg config) (string, []scopedRegistry, error) {
	var (
		defaultURL string
		err        error
	)
	switch cfg.Registry {
	case "npmmirror", "npmjs":
		defaultURL = builtinRegistries[cfg.Registry]
	case "custom":
		defaultURL, _, err = normalizeRegistryURL(cfg.CustomRegistry)
		if err != nil {
			return "", nil, fmt.Errorf("自定义 registry 无效：%w", err)
		}
	default:
		return "", nil, fmt.Errorf("未知的 registry 选项：%q", cfg.Registry)
	}
	scoped := make([]scopedRegistry, 0, len(cfg.ScopedRegistries))
	seenScopes := map[string]struct{}{}
	for _, entry := range cfg.ScopedRegistries {
		line := strings.TrimSpace(entry)
		if line == "" {
			continue
		}
		scopePart, urlPart, ok := strings.Cut(line, "=")
		if !ok {
			return "", nil, fmt.Errorf("scope registry 条目必须为 @scope=URL 格式：%q", line)
		}
		scope := strings.ToLower(strings.TrimSpace(scopePart))
		if !registryScopePattern.MatchString(scope) {
			return "", nil, fmt.Errorf("scope 名称无效：%q", scopePart)
		}
		if _, duplicate := seenScopes[scope]; duplicate {
			return "", nil, fmt.Errorf("scope 重复：%s", scope)
		}
		seenScopes[scope] = struct{}{}
		normalized, _, err := normalizeRegistryURL(urlPart)
		if err != nil {
			return "", nil, fmt.Errorf("scope %s 的 registry 无效：%w", scope, err)
		}
		if len(scoped) >= 32 {
			return "", nil, errors.New("scope registry 数量超过 32 项上限")
		}
		scoped = append(scoped, scopedRegistry{Scope: scope, URL: normalized})
	}
	sort.Slice(scoped, func(i, j int) bool { return scoped[i].Scope < scoped[j].Scope })
	return defaultURL, scoped, nil
}

func hostFromRegistryURL(raw string) (string, error) {
	parsed, err := url.Parse(raw)
	if err != nil {
		return "", fmt.Errorf("registry 地址无效：%w", err)
	}
	host := strings.ToLower(parsed.Hostname())
	if host == "" || !registryHostPattern.MatchString(host) {
		return "", fmt.Errorf("registry 主机名无效：%q", host)
	}
	return host, nil
}

func buildFiles(cfg config) (filesOutput, error) {
	defaultURL, scoped, err := resolveConfig(cfg)
	if err != nil {
		return filesOutput{}, err
	}
	if !cfg.ManageNpmRC {
		return filesOutput{Files: []configFile{}}, nil
	}
	lines := []string{"registry=" + defaultURL}
	for _, entry := range scoped {
		lines = append(lines, entry.Scope+":registry="+entry.URL)
	}
	content := strings.Join(lines, "\n") + "\n"
	return filesOutput{Files: []configFile{{Target: "npmrc", Content: content}}}, nil
}

func buildRules(cfg config) (rulesOutput, error) {
	defaultURL, scoped, err := resolveConfig(cfg)
	if err != nil {
		return rulesOutput{}, err
	}
	domains := make([]string, 0, 8)
	if cfg.IncludeRouting {
		addDomain := func(raw string) error {
			domain := strings.ToLower(strings.TrimSuffix(strings.TrimSpace(raw), "."))
			if domain == "" {
				return nil
			}
			if strings.ContainsAny(domain, " /\\:\x00?#@") {
				return fmt.Errorf("附加域名格式无效：%s", domain)
			}
			domains = append(domains, domain)
			return nil
		}
		host, err := hostFromRegistryURL(defaultURL)
		if err != nil {
			return rulesOutput{}, err
		}
		if err := addDomain(host); err != nil {
			return rulesOutput{}, err
		}
		for _, entry := range scoped {
			host, err := hostFromRegistryURL(entry.URL)
			if err != nil {
				return rulesOutput{}, err
			}
			if err := addDomain(host); err != nil {
				return rulesOutput{}, err
			}
		}
		for _, extra := range cfg.ExtraDomains {
			if err := addDomain(extra); err != nil {
				return rulesOutput{}, err
			}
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
	pluginsdk.MustServe(npmRegistryPlugin{})
}
