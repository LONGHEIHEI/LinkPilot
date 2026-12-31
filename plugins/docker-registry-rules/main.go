// Command docker-registry-rules is LinkPilot's reference plugin. It exposes
// the routing.rules hook and returns domain rules for popular container image
// registries so users can route registry traffic through a chosen outbound.
//
// The plugin is deliberately read-only: it never mutates LinkPilot routing
// state itself. The host validates every returned rule with its canonical
// routing parser and only applies rules when the user explicitly asks.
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

var registryDomains = []struct {
	configKey string
	domains   []string
}{
	{"include_docker_hub", []string{"docker.io", "registry-1.docker.io", "index.docker.io", "auth.docker.io", "production.cloudflare.docker.com"}},
	{"include_ghcr", []string{"ghcr.io", "pkg-containers.githubusercontent.com"}},
	{"include_quay", []string{"quay.io", "cdn.quay.io"}},
	{"include_k8s", []string{"registry.k8s.io", "k8s.gcr.io", "gcr.io"}},
	{"include_public_ecr", []string{"public.ecr.aws", "ecr.aws"}},
}

// config mirrors plugin.json config_schema. Missing booleans keep the schema
// defaults (true) when HostClient sends a partial map.
type config struct {
	IncludeDockerHub bool     `json:"include_docker_hub"`
	IncludeGHCR      bool     `json:"include_ghcr"`
	IncludeQuay      bool     `json:"include_quay"`
	IncludeK8s       bool     `json:"include_k8s"`
	IncludePublicECR bool     `json:"include_public_ecr"`
	ExtraDomains     []string `json:"extra_domains"`
}

func defaultConfig() config {
	return config{
		IncludeDockerHub: true,
		IncludeGHCR:      true,
		IncludeQuay:      true,
		IncludeK8s:       true,
		IncludePublicECR: true,
		ExtraDomains:     []string{},
	}
}

type rule struct {
	MatchType string `json:"match_type"`
	Value     string `json:"value"`
}

type rulesOutput struct {
	Rules []rule `json:"rules"`
}

type dockerRegistryRulesPlugin struct{}

func (dockerRegistryRulesPlugin) Initialize(_ context.Context, _ *pluginsdk.HostClient, params pluginsdk.InitializeParams) error {
	if params.Plugin.ID == "" {
		return errors.New("缺少插件 ID")
	}
	return nil
}

func (dockerRegistryRulesPlugin) Shutdown(context.Context) error {
	return nil
}

func (dockerRegistryRulesPlugin) Handle(_ context.Context, hook string, params pluginsdk.HookParams) (any, error) {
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
		"include_docker_hub": cfg.IncludeDockerHub,
		"include_ghcr":       cfg.IncludeGHCR,
		"include_quay":       cfg.IncludeQuay,
		"include_k8s":        cfg.IncludeK8s,
		"include_public_ecr": cfg.IncludePublicECR,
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
	for _, group := range registryDomains {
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
	pluginsdk.MustServe(dockerRegistryRulesPlugin{})
}
