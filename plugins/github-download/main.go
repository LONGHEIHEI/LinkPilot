// Command github-download is a LinkPilot routing.rules plugin for GitHub web,
// API, download/release, raw content and git clone domains. It is read-only:
// it returns domain rule suggestions and never changes LinkPilot routing state.
package main

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"sort"
	"strings"

	pluginsdk "github.com/LONGHEIHEI/LinkPilot/plugins/sdk/go"
)

const hookRoutingRules = "routing.rules"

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
	IncludeWeb      bool     `json:"include_web"`
	IncludeAPI      bool     `json:"include_api"`
	IncludeDownload bool     `json:"include_download"`
	IncludeClone    bool     `json:"include_clone"`
	ExtraDomains    []string `json:"extra_domains"`
}

func defaultConfig() config {
	return config{
		IncludeWeb:      true,
		IncludeAPI:      true,
		IncludeDownload: true,
		IncludeClone:    true,
		ExtraDomains:    []string{},
	}
}

type rule struct {
	MatchType string `json:"match_type"`
	Value     string `json:"value"`
}

type rulesOutput struct {
	Rules []rule `json:"rules"`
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
	if hook != hookRoutingRules {
		return nil, fmt.Errorf("不支持的钩子：%s", hook)
	}
	cfg := defaultConfig()
	encoded, err := json.Marshal(params.Config)
	if err != nil {
		return nil, fmt.Errorf("读取插件配置失败：%w", err)
	}
	if err := json.Unmarshal(encoded, &cfg); err != nil {
		return nil, fmt.Errorf("解析插件配置失败：%w", err)
	}
	return buildRules(cfg)
}

func buildRules(cfg config) (rulesOutput, error) {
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
