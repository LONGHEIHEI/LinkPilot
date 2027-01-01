// Command git-clone is a LinkPilot plugin for accelerating Git HTTPS traffic.
// Its primary behavior proposes a host-managed ~/.gitconfig block containing
// url "<prefix>".insteadOf entries for clone/fetch and, by default,
// url "https://<host>/".pushInsteadOf entries that keep pushes direct to the
// original host. Optional routing domain suggestions remain available and are
// disabled by default. The plugin is side-effect free: the host owns preview,
// backup, apply and restore.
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
	maxHostPrefixes  = 16
	maxCustomHosts   = 32
	maxPrefixLen     = 512

	protectPushDisabledWarning = "# Warning: protect_push is disabled; pushes and HTTPS auth traffic also go through the acceleration prefix."
)

var (
	gitHostPattern = regexp.MustCompile(`^[a-z0-9]([a-z0-9.-]*[a-z0-9])?$`)
	gitHostGroups  = []struct {
		configKey string
		hosts     []string
	}{
		{"accelerate_github", []string{"github.com"}},
		{"accelerate_gitlab", []string{"gitlab.com"}},
		{"accelerate_gitee", []string{"gitee.com"}},
		{"accelerate_bitbucket", []string{"bitbucket.org"}},
		{"accelerate_other_hosts", []string{"codeberg.org", "gitea.com", "git.sr.ht", "sourceforge.net"}},
	}
	gitRoutingDomainGroups = []struct {
		configKey string
		domains   []string
	}{
		{"include_github", []string{"github.com", "codeload.github.com", "raw.githubusercontent.com"}},
		{"include_gitlab", []string{"gitlab.com"}},
		{"include_gitee", []string{"gitee.com"}},
		{"include_bitbucket", []string{"bitbucket.org"}},
		{"include_other_hosts", []string{"codeberg.org", "gitea.com", "git.sr.ht", "sourceforge.net"}},
	}
)

type config struct {
	AccelerationPrefix   string   `json:"acceleration_prefix"`
	HostPrefixes         []string `json:"host_prefixes"`
	AccelerateGitHub     bool     `json:"accelerate_github"`
	AccelerateGitLab     bool     `json:"accelerate_gitlab"`
	AccelerateGitee      bool     `json:"accelerate_gitee"`
	AccelerateBitbucket  bool     `json:"accelerate_bitbucket"`
	AccelerateOtherHosts bool     `json:"accelerate_other_hosts"`
	CustomHosts          []string `json:"custom_hosts"`
	ManageGitConfig      bool     `json:"manage_git_config"`
	ProtectPush          bool     `json:"protect_push"`
	IncludeRouting       bool     `json:"include_routing"`
	IncludeGitHub        bool     `json:"include_github"`
	IncludeGitLab        bool     `json:"include_gitlab"`
	IncludeGitee         bool     `json:"include_gitee"`
	IncludeBitbucket     bool     `json:"include_bitbucket"`
	IncludeOtherHosts    bool     `json:"include_other_hosts"`
	ExtraDomains         []string `json:"extra_domains"`
}

func defaultConfig() config {
	return config{
		AccelerationPrefix:   "",
		HostPrefixes:         []string{},
		AccelerateGitHub:     true,
		AccelerateGitLab:     false,
		AccelerateGitee:      false,
		AccelerateBitbucket:  false,
		AccelerateOtherHosts: false,
		CustomHosts:          []string{},
		ManageGitConfig:      true,
		ProtectPush:          true,
		IncludeRouting:       false,
		IncludeGitHub:        true,
		IncludeGitLab:        true,
		IncludeGitee:         true,
		IncludeBitbucket:     true,
		IncludeOtherHosts:    true,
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

type gitClonePlugin struct{}

func (gitClonePlugin) Initialize(_ context.Context, _ *pluginsdk.HostClient, params pluginsdk.InitializeParams) error {
	if params.Plugin.ID == "" {
		return errors.New("缺少插件 ID")
	}
	return nil
}

func (gitClonePlugin) Shutdown(context.Context) error { return nil }

func (gitClonePlugin) Handle(_ context.Context, hook string, params pluginsdk.HookParams) (any, error) {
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

func normalizeHost(raw string) (string, error) {
	host := strings.ToLower(strings.TrimSpace(raw))
	host = strings.TrimSuffix(host, ".")
	if host == "" {
		return "", errors.New("Git 主机不能为空")
	}
	if len(host) > 253 || !gitHostPattern.MatchString(host) || strings.Contains(host, "..") {
		return "", fmt.Errorf("Git 主机格式无效：%s", raw)
	}
	return host, nil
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

func parseHostPrefixes(entries []string) (map[string]string, error) {
	result := map[string]string{}
	if len(entries) > maxHostPrefixes {
		return nil, fmt.Errorf("按主机覆盖的加速前缀不能超过 %d 项", maxHostPrefixes)
	}
	for _, entry := range entries {
		trimmed := strings.TrimSpace(entry)
		if trimmed == "" {
			continue
		}
		hostPart, prefixPart, found := strings.Cut(trimmed, "=")
		if !found {
			return nil, fmt.Errorf("主机前缀格式应为 host=prefix：%s", entry)
		}
		host, err := normalizeHost(hostPart)
		if err != nil {
			return nil, err
		}
		prefix, err := normalizeAccelerationPrefix(prefixPart)
		if err != nil {
			return nil, fmt.Errorf("主机 %s 的加速前缀无效：%w", host, err)
		}
		if prefix == "" {
			return nil, fmt.Errorf("主机 %s 的加速前缀不能为空", host)
		}
		if _, duplicate := result[host]; duplicate {
			return nil, fmt.Errorf("主机 %s 的加速前缀重复配置", host)
		}
		result[host] = prefix
	}
	return result, nil
}

type gitConfigSection struct {
	base  string
	lines []string
}

// buildFiles builds the plugin-owned gitconfig block body: selected hosts are
// grouped by acceleration prefix for fetch/clone (insteadOf), and by default
// each accelerated host gets a pushInsteadOf self-rewrite so pushes go directly
// to the original host instead of the acceleration prefix. The host wraps the
// body with its managed block markers and preserves all other user gitconfig
// content.
func buildFiles(cfg config) (filesOutput, error) {
	files := filesOutput{Files: []configFile{}}
	if !cfg.ManageGitConfig {
		return files, nil
	}
	globalPrefix, err := normalizeAccelerationPrefix(cfg.AccelerationPrefix)
	if err != nil {
		return filesOutput{}, err
	}
	hostPrefixes, err := parseHostPrefixes(cfg.HostPrefixes)
	if err != nil {
		return filesOutput{}, err
	}
	if len(cfg.CustomHosts) > maxCustomHosts {
		return filesOutput{}, fmt.Errorf("额外加速的 Git 主机不能超过 %d 个", maxCustomHosts)
	}
	hosts := map[string]struct{}{}
	addHost := func(raw string) error {
		host, err := normalizeHost(raw)
		if err != nil {
			return err
		}
		hosts[host] = struct{}{}
		return nil
	}
	selected := map[string]bool{
		"accelerate_github":      cfg.AccelerateGitHub,
		"accelerate_gitlab":      cfg.AccelerateGitLab,
		"accelerate_gitee":       cfg.AccelerateGitee,
		"accelerate_bitbucket":   cfg.AccelerateBitbucket,
		"accelerate_other_hosts": cfg.AccelerateOtherHosts,
	}
	for _, group := range gitHostGroups {
		if !selected[group.configKey] {
			continue
		}
		for _, host := range group.hosts {
			hosts[host] = struct{}{}
		}
	}
	for _, raw := range cfg.CustomHosts {
		if strings.TrimSpace(raw) == "" {
			continue
		}
		if err := addHost(raw); err != nil {
			return filesOutput{}, err
		}
	}
	for host := range hostPrefixes {
		hosts[host] = struct{}{}
	}

	grouped := map[string][]string{}
	acceleratedHosts := make([]string, 0, len(hosts))
	for host := range hosts {
		prefix := globalPrefix
		if override, ok := hostPrefixes[host]; ok {
			prefix = override
		}
		if prefix == "" {
			continue
		}
		grouped[prefix] = append(grouped[prefix], host)
		acceleratedHosts = append(acceleratedHosts, host)
	}
	if len(grouped) == 0 {
		return files, nil
	}
	prefixes := make([]string, 0, len(grouped))
	for prefix := range grouped {
		prefixes = append(prefixes, prefix)
	}
	sort.Strings(prefixes)
	sort.Strings(acceleratedHosts)

	sections := make([]gitConfigSection, 0, len(prefixes)+len(acceleratedHosts))
	sectionIndex := map[string]int{}
	ensureSection := func(base string) int {
		if index, exists := sectionIndex[base]; exists {
			return index
		}
		index := len(sections)
		sections = append(sections, gitConfigSection{base: base})
		sectionIndex[base] = index
		return index
	}
	for _, prefix := range prefixes {
		hostList := grouped[prefix]
		sort.Strings(hostList)
		index := ensureSection(prefix)
		for _, host := range hostList {
			sections[index].lines = append(sections[index].lines, "\tinsteadOf = https://"+host+"/")
		}
	}
	if cfg.ProtectPush {
		for _, host := range acceleratedHosts {
			base := "https://" + host + "/"
			index := ensureSection(base)
			sections[index].lines = append(sections[index].lines, "\tpushInsteadOf = "+base)
		}
	}

	var builder strings.Builder
	if !cfg.ProtectPush {
		builder.WriteString(protectPushDisabledWarning)
		builder.WriteString("\n\n")
	}
	for index, section := range sections {
		if index > 0 {
			builder.WriteString("\n")
		}
		builder.WriteString("[url \"")
		builder.WriteString(section.base)
		builder.WriteString("\"]\n")
		for _, line := range section.lines {
			builder.WriteString(line)
			builder.WriteString("\n")
		}
	}
	files.Files = append(files.Files, configFile{Target: "git_config", Content: builder.String()})
	return files, nil
}

func buildRules(cfg config) (rulesOutput, error) {
	if !cfg.IncludeRouting {
		return rulesOutput{Rules: []rule{}}, nil
	}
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
	for _, group := range gitRoutingDomainGroups {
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
