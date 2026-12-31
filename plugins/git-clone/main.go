// Command git-clone is a LinkPilot routing.rules plugin that suggests domains
// used by git clone and repository archive downloads for common Git hosting
// platforms. It is read-only and never mutates routing or git configuration.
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

var gitHostGroups = []struct {
	configKey string
	domains   []string
}{
	{"include_github", []string{"github.com", "codeload.github.com", "raw.githubusercontent.com"}},
	{"include_gitlab", []string{"gitlab.com"}},
	{"include_gitee", []string{"gitee.com"}},
	{"include_bitbucket", []string{"bitbucket.org"}},
	{"include_other_hosts", []string{"codeberg.org", "gitea.com", "git.sr.ht", "sourceforge.net"}},
}

type config struct {
	IncludeGitHub     bool     `json:"include_github"`
	IncludeGitLab     bool     `json:"include_gitlab"`
	IncludeGitee      bool     `json:"include_gitee"`
	IncludeBitbucket  bool     `json:"include_bitbucket"`
	IncludeOtherHosts bool     `json:"include_other_hosts"`
	ExtraDomains      []string `json:"extra_domains"`
}

func defaultConfig() config {
	return config{
		IncludeGitHub:     true,
		IncludeGitLab:     true,
		IncludeGitee:      true,
		IncludeBitbucket:  true,
		IncludeOtherHosts: true,
		ExtraDomains:      []string{},
	}
}

type rule struct {
	MatchType string `json:"match_type"`
	Value     string `json:"value"`
}

type rulesOutput struct {
	Rules []rule `json:"rules"`
}

type gitClonePlugin struct{}

func (gitClonePlugin) Initialize(_ context.Context, _ *pluginsdk.HostClient, params pluginsdk.InitializeParams) error {
	if params.Plugin.ID == "" {
		return errors.New("缺少插件 ID")
	}
	return nil
}

func (gitClonePlugin) Shutdown(context.Context) error { return nil }

func (gitClonePlugin) Handle(_ context.Context, hook string, params pluginsdk.HookParams) (any, error) {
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
		"include_github":      cfg.IncludeGitHub,
		"include_gitlab":      cfg.IncludeGitLab,
		"include_gitee":       cfg.IncludeGitee,
		"include_bitbucket":   cfg.IncludeBitbucket,
		"include_other_hosts": cfg.IncludeOtherHosts,
	}
	seen := map[string]struct{}{}
	domains := make([]string, 0, 24)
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
	for _, group := range gitHostGroups {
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
	pluginsdk.MustServe(gitClonePlugin{})
}
