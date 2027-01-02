// Command linkpilot-plugins is the official command-line surface for managing
// LinkPilot plugins: list, inspect, install, enable, disable, configure,
// uninstall, inspect logs, manage trusted signing keys and preview/apply the
// reference routing.rules hook through the canonical routing service.
package main

import (
	"context"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"os"
	"strconv"
	"strings"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/platform"
	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/plugins"
	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/services"
)

const logTailDefault = 64 << 10

type cliDesktopHost struct{}

func (cliDesktopHost) Minimise()       {}
func (cliDesktopHost) ToggleMaximise() {}
func (cliDesktopHost) HideToTray()     {}
func (cliDesktopHost) Show()           {}
func (cliDesktopHost) Quit()           {}

func (cliDesktopHost) SetWindowMaterial(string) platform.NativeAppearanceResult {
	return platform.NativeAppearanceResult{Fallback: true, Reason: "CLI 无窗口"}
}

func (cliDesktopHost) SetWindowTheme(string) platform.NativeAppearanceResult {
	return platform.NativeAppearanceResult{Fallback: true, Reason: "CLI 无窗口"}
}

func (cliDesktopHost) SetWindowAccent(string) platform.NativeAppearanceResult {
	return platform.NativeAppearanceResult{Fallback: true, Reason: "CLI 无窗口"}
}

func (cliDesktopHost) OpenJSONFile(string) (string, error) {
	return "", errors.New("CLI 不支持文件对话框")
}

func (cliDesktopHost) SaveJSONFile(string, string) (string, error) {
	return "", errors.New("CLI 不支持文件对话框")
}

func (cliDesktopHost) SaveTextFile(string, string) (string, error) {
	return "", errors.New("CLI 不支持文件对话框")
}

func (cliDesktopHost) OpenDirectory(string) error {
	return errors.New("CLI 不支持打开目录")
}

type globalOptions struct {
	dataDir          string
	requireSignature bool
	jsonOutput       bool
	configRoot       string
}

func main() {
	if err := run(os.Args[1:]); err != nil {
		fmt.Fprintln(os.Stderr, "错误："+err.Error())
		os.Exit(1)
	}
}

func usage() {
	fmt.Fprintln(os.Stderr, `用法：linkpilot-plugins [--data-dir DIR] [--require-signature] [--json] [--config-root DIR] <命令> [参数]

命令：
  list                                            列出已安装插件
  inspect <id>                                    查看插件详情
  install <zip|目录>                              安装或升级插件
  enable <id>                                     启用插件
  disable <id>                                    停用插件
  configure <id> <config.json|->                  校验并保存插件配置（- 表示标准输入）
  uninstall <id> [--restore-config]               卸载插件并删除其私有数据；可选先恢复已应用的配置
  preview-uninstall <id>                          预览卸载时可恢复的配置目标（只读）
  repo-add <url> [--id id] [--name 名称]           添加第三方插件仓库
  repo-remove <id>                                移除第三方插件仓库
  repo-list                                       列出插件仓库（官方仓库始终第一）
  repo-refresh [id]                               刷新仓库索引（conditional GET，失败保留缓存）
  catalog [--refresh]                             查看合并后的插件目录（--refresh 先显式刷新）
  repo-install <id> [--version 版本]               从仓库下载、校验并安装/升级插件
  repo-upgrade <id>                               将已安装插件升级到仓库中可用的新版本
  updates                                         检查已安装插件的可用更新
  preview-rules <id> --outbound <outbound>        预演 routing.rules 钩子结果（不写入）
  apply-rules <id> --outbound <outbound>          将钩子规则合并到用户分流规则
  preview-config <id>                             预演 config.files 配置建议（不写入用户配置）
  apply-config <id> [--force]                     显式写入 config.files 配置建议（写入前自动备份）
  restore-config <id> [--target 目标] [--force]   恢复 config.files 写入前的用户配置
  rewrite-url <url>                               预览已启用插件生成的加速链接（只读，不修改浏览器）
  logs <id> [--tail 字节数]                       查看插件日志尾部
  trust-key <key-id> --public-key <base64> [--comment 文本]
  trust-list                                      列出受信任的签名密钥
  untrust-key <key-id>                            移除受信任密钥

  --config-root DIR                               仅用于测试/隔离：覆盖用户主目录与配置目录
                                                   （npmrc：<DIR>/.npmrc；git：<DIR>/.gitconfig；
                                                   cargo：<DIR>/.cargo/config.toml；pip/uv：<DIR>/pip|uv/...）`)
}

func run(args []string) error {
	global := globalOptions{}
	globalFlags := flag.NewFlagSet("linkpilot-plugins", flag.ContinueOnError)
	globalFlags.SetOutput(io.Discard)
	globalFlags.StringVar(&global.dataDir, "data-dir", "", "LinkPilot 数据目录")
	globalFlags.BoolVar(&global.requireSignature, "require-signature", false, "拒绝未签名的插件包")
	globalFlags.BoolVar(&global.jsonOutput, "json", false, "输出 JSON")
	globalFlags.StringVar(&global.configRoot, "config-root", "", "覆盖用户配置目录（仅测试/隔离）")
	if err := globalFlags.Parse(args); err != nil {
		usage()
		return err
	}
	remaining := globalFlags.Args()
	if len(remaining) == 0 || remaining[0] == "-h" || remaining[0] == "--help" || remaining[0] == "help" {
		usage()
		return nil
	}
	if global.dataDir != "" {
		if err := os.Setenv("LINKPILOT_DATA_DIR", global.dataDir); err != nil {
			return fmt.Errorf("设置数据目录失败：%w", err)
		}
	}
	settings := services.NewSettingsService()
	adapters := services.NewAdapterService(settings)
	routing := services.NewRoutingRuleService(settings, adapters, cliDesktopHost{})
	pluginService, err := services.NewPluginServiceWithOptions(settings, routing, services.PluginServiceOptions{
		RequireSignature: global.requireSignature,
		ConfigRoot:       global.configRoot,
	})
	if err != nil {
		return err
	}
	defer pluginService.Close()

	command := remaining[0]
	commandArgs := remaining[1:]
	switch command {
	case "list":
		return commandList(pluginService, global)
	case "inspect":
		return commandInspect(pluginService, global, commandArgs)
	case "install":
		return commandInstall(pluginService, global, commandArgs)
	case "enable":
		return commandEnable(pluginService, global, commandArgs)
	case "disable":
		return commandDisable(pluginService, global, commandArgs)
	case "configure":
		return commandConfigure(pluginService, global, commandArgs)
	case "uninstall":
		return commandUninstall(pluginService, global, commandArgs)
	case "preview-uninstall":
		return commandPreviewUninstall(pluginService, global, commandArgs)
	case "repo-add":
		return commandRepoAdd(pluginService, global, commandArgs)
	case "repo-remove":
		return commandRepoRemove(pluginService, global, commandArgs)
	case "repo-list":
		return commandRepoList(pluginService, global)
	case "repo-refresh":
		return commandRepoRefresh(pluginService, global, commandArgs)
	case "catalog":
		return commandCatalog(pluginService, global, commandArgs)
	case "repo-install":
		return commandRepoInstall(pluginService, global, commandArgs)
	case "repo-upgrade":
		return commandRepoUpgrade(pluginService, global, commandArgs)
	case "updates":
		return commandUpdates(pluginService, global)
	case "preview-rules":
		return commandPreviewRules(pluginService, global, commandArgs)
	case "apply-rules":
		return commandApplyRules(pluginService, global, commandArgs)
	case "preview-config":
		return commandPreviewConfig(pluginService, global, commandArgs)
	case "apply-config":
		return commandApplyConfig(pluginService, global, commandArgs)
	case "restore-config":
		return commandRestoreConfig(pluginService, global, commandArgs)
	case "rewrite-url":
		return commandRewriteURL(pluginService, global, commandArgs)
	case "logs":
		return commandLogs(pluginService, global, commandArgs)
	case "trust-key":
		return commandTrustKey(pluginService, global, commandArgs)
	case "trust-list":
		return commandTrustList(pluginService, global)
	case "untrust-key":
		return commandUntrustKey(pluginService, global, commandArgs)
	default:
		usage()
		return fmt.Errorf("未知命令：%s", command)
	}
}

func requireOneArg(args []string, name string) (string, error) {
	if len(args) != 1 || strings.TrimSpace(args[0]) == "" {
		return "", fmt.Errorf("%s 需要且只需要一个参数", name)
	}
	return args[0], nil
}

func printJSON(value any) error {
	data, err := json.MarshalIndent(value, "", "  ")
	if err != nil {
		return err
	}
	fmt.Println(string(data))
	return nil
}

func commandList(service *services.PluginService, global globalOptions) error {
	items, err := service.List()
	if err != nil {
		return err
	}
	if global.jsonOutput {
		return printJSON(items)
	}
	if len(items) == 0 {
		fmt.Println("尚未安装任何插件。")
		return nil
	}
	for _, item := range items {
		signed := "未签名"
		if item.Signed {
			signed = "已签名(" + item.KeyID + ")"
		}
		fmt.Printf("%s\t%s\t%s\t%s\t%s\n", item.Manifest.ID, item.Manifest.Version, item.Status, signed, item.Manifest.Name)
		if item.LastError != "" {
			fmt.Printf("  最近错误：%s\n", item.LastError)
		}
	}
	return nil
}

func commandInspect(service *services.PluginService, global globalOptions, args []string) error {
	id, err := requireOneArg(args, "inspect")
	if err != nil {
		return err
	}
	info, err := service.Get(id)
	if err != nil {
		return err
	}
	if global.jsonOutput {
		return printJSON(info)
	}
	fmt.Printf("ID：%s\n名称：%s\n版本：%s\n状态：%s\n启用：%t\n签名：%t\n摘要：%s\n安装时间：%s\n",
		info.Manifest.ID, info.Manifest.Name, info.Manifest.Version, info.Status, info.Enabled, info.Signed, info.Digest, info.InstalledAt)
	if info.KeyID != "" {
		fmt.Printf("签名密钥：%s\n", info.KeyID)
	}
	if info.PID != 0 {
		fmt.Printf("进程 PID：%d\n", info.PID)
	}
	if info.LastError != "" {
		fmt.Printf("最近错误：%s\n", info.LastError)
	}
	fmt.Println("配置：")
	return printJSON(info.Config)
}

func commandInstall(service *services.PluginService, global globalOptions, args []string) error {
	source, err := requireOneArg(args, "install")
	if err != nil {
		return err
	}
	info, err := service.Install(source)
	if err != nil {
		return err
	}
	if global.jsonOutput {
		return printJSON(info)
	}
	fmt.Printf("已安装插件 %s %s（状态：%s）\n", info.Manifest.ID, info.Manifest.Version, info.Status)
	return nil
}

func commandEnable(service *services.PluginService, global globalOptions, args []string) error {
	id, err := requireOneArg(args, "enable")
	if err != nil {
		return err
	}
	info, err := service.Enable(id)
	if err != nil {
		return err
	}
	if global.jsonOutput {
		return printJSON(info)
	}
	fmt.Printf("插件 %s 已启用（状态：%s）\n", info.Manifest.ID, info.Status)
	return nil
}

func commandDisable(service *services.PluginService, global globalOptions, args []string) error {
	id, err := requireOneArg(args, "disable")
	if err != nil {
		return err
	}
	info, err := service.Disable(id)
	if err != nil {
		return err
	}
	if global.jsonOutput {
		return printJSON(info)
	}
	fmt.Printf("插件 %s 已停用\n", info.Manifest.ID)
	return nil
}

func commandConfigure(service *services.PluginService, global globalOptions, args []string) error {
	if len(args) != 2 {
		return errors.New("configure 需要两个参数：<id> <config.json|->")
	}
	var reader io.Reader
	if args[1] == "-" {
		reader = os.Stdin
	} else {
		file, err := os.Open(args[1])
		if err != nil {
			return fmt.Errorf("读取配置文件失败：%w", err)
		}
		defer file.Close()
		reader = file
	}
	data, err := io.ReadAll(io.LimitReader(reader, (1<<20)+1))
	if err != nil {
		return fmt.Errorf("读取配置失败：%w", err)
	}
	if len(data) > 1<<20 {
		return errors.New("配置文件超过 1 MiB 上限")
	}
	decoder := json.NewDecoder(strings.NewReader(string(data)))
	decoder.UseNumber()
	var config map[string]any
	if err := decoder.Decode(&config); err != nil {
		return fmt.Errorf("配置必须是 JSON 对象：%w", err)
	}
	if config == nil {
		return errors.New("配置必须是 JSON 对象")
	}
	var extra any
	if err := decoder.Decode(&extra); !errors.Is(err, io.EOF) {
		return errors.New("配置只能包含一个 JSON 对象")
	}
	info, err := service.Configure(args[0], config)
	if err != nil {
		return err
	}
	if global.jsonOutput {
		return printJSON(info)
	}
	fmt.Printf("插件 %s 配置已保存\n", info.Manifest.ID)
	return nil
}

func commandUninstall(service *services.PluginService, global globalOptions, args []string) error {
	restoreConfig, rest, err := extractBoolFlag(args, "restore-config")
	if err != nil {
		return err
	}
	id, err := requireOneArg(rest, "uninstall")
	if err != nil {
		return err
	}
	result, err := service.UninstallWithOptions(id, services.PluginUninstallOptions{RestoreConfig: restoreConfig})
	if err != nil {
		return err
	}
	if global.jsonOutput {
		return printJSON(map[string]any{
			"id":               id,
			"uninstalled":      result.Uninstalled,
			"restored_targets": result.RestoredTargets,
			"failed_targets":   result.FailedTargets,
		})
	}
	if !result.Uninstalled {
		if len(result.FailedTargets) > 0 {
			fmt.Printf("插件 %s 未能卸载：配置恢复失败，已保留插件、记录与备份以便重试。\n", id)
			for _, failure := range result.FailedTargets {
				fmt.Printf("  [%s] %s：%s\n", failure.Target, failure.DisplayPath, failure.Reason)
			}
			return nil
		}
		fmt.Printf("插件 %s 未卸载。\n", id)
		return nil
	}
	if len(result.RestoredTargets) > 0 {
		fmt.Printf("插件 %s 已卸载，并恢复 %d 个配置目标：\n", id, len(result.RestoredTargets))
		for _, file := range result.RestoredTargets {
			action := restoreConfigAction(file)
			fmt.Printf("  [%s] %s：%s\n", file.Target, file.DisplayPath, action)
		}
		return nil
	}
	fmt.Printf("插件 %s 已卸载\n", id)
	return nil
}

func commandPreviewUninstall(service *services.PluginService, global globalOptions, args []string) error {
	id, err := requireOneArg(args, "preview-uninstall")
	if err != nil {
		return err
	}
	preview, err := service.PreviewUninstall(id)
	if err != nil {
		return err
	}
	if global.jsonOutput {
		return printJSON(preview)
	}
	if len(preview.Targets) == 0 {
		fmt.Printf("插件 %s 没有可恢复的已应用配置。\n", id)
		return nil
	}
	fmt.Printf("插件 %s 的卸载配置恢复预览（只读）：\n", id)
	for _, target := range preview.Targets {
		fmt.Printf("  [%s] %s\t状态：%s\t可恢复：%t\t可用备份：%t\t托管块：%t",
			target.Target, target.DisplayPath, target.Status, target.Restorable, target.BackupAvailable, target.ManagedBlock)
		if target.Reason != "" {
			fmt.Printf("\t%s", target.Reason)
		}
		fmt.Println()
	}
	return nil
}

func commandRepoList(service *services.PluginService, global globalOptions) error {
	repositories, err := service.ListRepositories()
	if err != nil {
		return err
	}
	if global.jsonOutput {
		return printJSON(repositories)
	}
	for _, repository := range repositories {
		official := ""
		if repository.Official {
			official = " [官方]"
		}
		cached := "未缓存"
		if repository.Cached {
			cached = fmt.Sprintf("已缓存 %d 个插件（抓取时间：%s）", repository.PluginCount, repository.FetchedAt)
		}
		fmt.Printf("%s\t%s%s\t%s\n", repository.ID, repository.Name, official, cached)
		fmt.Printf("  %s\n", repository.URL)
	}
	return nil
}

func commandRepoAdd(service *services.PluginService, global globalOptions, args []string) error {
	id, rest, _, err := extractOption(args, "id")
	if err != nil {
		return err
	}
	name, rest, _, err := extractOption(rest, "name")
	if err != nil {
		return err
	}
	rawURL, err := requireOneArg(rest, "repo-add")
	if err != nil {
		return err
	}
	repositories, err := service.AddRepository(rawURL, id, name)
	if err != nil {
		return err
	}
	if global.jsonOutput {
		return printJSON(repositories)
	}
	fmt.Println("已添加插件仓库：")
	for _, repository := range repositories {
		official := ""
		if repository.Official {
			official = " [官方]"
		}
		fmt.Printf("  %s\t%s%s\t%s\n", repository.ID, repository.Name, official, repository.URL)
	}
	return nil
}

func commandRepoRemove(service *services.PluginService, global globalOptions, args []string) error {
	id, err := requireOneArg(args, "repo-remove")
	if err != nil {
		return err
	}
	repositories, err := service.RemoveRepository(id)
	if err != nil {
		return err
	}
	if global.jsonOutput {
		return printJSON(repositories)
	}
	fmt.Printf("已移除插件仓库 %s\n", id)
	return nil
}

func commandRepoRefresh(service *services.PluginService, global globalOptions, args []string) error {
	id := ""
	if len(args) > 1 {
		return errors.New("repo-refresh 最多接受一个参数：<id>")
	}
	if len(args) == 1 {
		id = args[0]
	}
	result, err := service.RefreshRepositories(context.Background(), id)
	if err != nil {
		return err
	}
	if global.jsonOutput {
		return printJSON(result)
	}
	for _, repository := range result.Repositories {
		official := ""
		if repository.Official {
			official = " [官方]"
		}
		status := "未缓存"
		if repository.Cached {
			status = fmt.Sprintf("已缓存 %d 个插件（抓取时间：%s）", repository.PluginCount, repository.FetchedAt)
		}
		fmt.Printf("%s\t%s%s\t%s\n", repository.ID, repository.Name, official, status)
	}
	for _, warning := range result.Warnings {
		fmt.Printf("警告：%s\n", warning)
	}
	return nil
}

func commandCatalog(service *services.PluginService, global globalOptions, args []string) error {
	refresh, rest, err := extractBoolFlag(args, "refresh")
	if err != nil {
		return err
	}
	if len(rest) > 0 {
		return errors.New("catalog 不接受位置参数")
	}
	catalog, err := service.Catalog(context.Background(), refresh)
	if err != nil {
		return err
	}
	if global.jsonOutput {
		return printJSON(catalog)
	}
	if len(catalog.Plugins) == 0 {
		fmt.Println("插件目录为空；可先运行 repo-refresh 刷新仓库。")
	} else {
		for _, plugin := range catalog.Plugins {
			installed := ""
			if plugin.Installed {
				installed = " [已安装 " + plugin.InstalledVersion + "]"
			}
			fmt.Printf("%s\t%s\t最新：%s\t来源：%s%s\n", plugin.ID, plugin.Name, plugin.LatestVersion, plugin.RepositoryName, installed)
			if plugin.UpgradeAvailable {
				fmt.Printf("  可升级到 %s\n", plugin.LatestUpgradeVersion())
			} else if plugin.UpgradeReason != "" {
				fmt.Printf("  暂不可升级：%s\n", plugin.UpgradeReason)
			}
		}
	}
	for _, warning := range catalog.Warnings {
		fmt.Printf("警告：%s\n", warning)
	}
	return nil
}

func commandRepoInstall(service *services.PluginService, global globalOptions, args []string) error {
	version, rest, _, err := extractOption(args, "version")
	if err != nil {
		return err
	}
	id, err := requireOneArg(rest, "repo-install")
	if err != nil {
		return err
	}
	result, err := service.InstallFromRepository(context.Background(), id, version)
	if err != nil {
		return err
	}
	if global.jsonOutput {
		return printJSON(result)
	}
	if result.Upgraded {
		fmt.Printf("已从仓库 %s 升级插件 %s：%s -> %s（状态：%s）\n",
			result.RepositoryName, result.Plugin.Manifest.ID, result.PreviousVersion, result.Version, result.Plugin.Status)
	} else {
		fmt.Printf("已从仓库 %s 安装插件 %s %s（状态：%s）\n",
			result.RepositoryName, result.Plugin.Manifest.ID, result.Version, result.Plugin.Status)
	}
	return nil
}

func commandRepoUpgrade(service *services.PluginService, global globalOptions, args []string) error {
	id, err := requireOneArg(args, "repo-upgrade")
	if err != nil {
		return err
	}
	result, err := service.UpgradeFromRepository(context.Background(), id)
	if err != nil {
		return err
	}
	if global.jsonOutput {
		return printJSON(result)
	}
	fmt.Printf("已从仓库 %s 升级插件 %s：%s -> %s（状态：%s）\n",
		result.RepositoryName, result.Plugin.Manifest.ID, result.PreviousVersion, result.Version, result.Plugin.Status)
	return nil
}

func commandUpdates(service *services.PluginService, global globalOptions) error {
	updates, err := service.CheckUpdates(context.Background())
	if err != nil {
		return err
	}
	if global.jsonOutput {
		return printJSON(updates)
	}
	if len(updates) == 0 {
		fmt.Println("尚未安装任何插件。")
		return nil
	}
	for _, update := range updates {
		if update.Upgradeable {
			fmt.Printf("%s\t%s\t%s -> %s（来源：%s）\n", update.PluginID, update.Name, update.InstalledVersion, update.UpgradeVersion, update.RepositoryName)
		} else {
			reason := update.Reason
			if reason == "" {
				reason = "no_newer_version"
			}
			fmt.Printf("%s\t%s\t%s\t不可升级：%s\n", update.PluginID, update.Name, update.InstalledVersion, reason)
		}
	}
	return nil
}

// extractOption pulls one value-taking option out of args regardless of whether
// it appears before or after positional arguments, so documented forms such as
// "preview-rules <id> --outbound direct" work with Go's flag package semantics.
func extractOption(args []string, name string) (value string, rest []string, found bool, err error) {
	long := "--" + name
	short := "-" + name
	for index := 0; index < len(args); index++ {
		arg := args[index]
		if arg == "--" {
			rest = append(rest, args[index+1:]...)
			break
		}
		if arg == long || arg == short {
			if index+1 >= len(args) {
				return "", nil, false, fmt.Errorf("--%s 缺少参数值", name)
			}
			if found {
				return "", nil, false, fmt.Errorf("--%s 只能指定一次", name)
			}
			value = args[index+1]
			found = true
			index++
			continue
		}
		if strings.HasPrefix(arg, long+"=") || strings.HasPrefix(arg, short+"=") {
			if found {
				return "", nil, false, fmt.Errorf("--%s 只能指定一次", name)
			}
			_, value, _ = strings.Cut(arg, "=")
			found = true
			continue
		}
		rest = append(rest, arg)
	}
	return value, rest, found, nil
}

func parseOutboundFlag(name string, args []string) (string, string, error) {
	outbound, rest, found, err := extractOption(args, "outbound")
	if err != nil {
		return "", "", err
	}
	id, err := requireOneArg(rest, name)
	if err != nil {
		return "", "", err
	}
	if !found || strings.TrimSpace(outbound) == "" {
		return "", "", errors.New("必须通过 --outbound 指定目标出口")
	}
	return id, outbound, nil
}

func commandPreviewRules(service *services.PluginService, global globalOptions, args []string) error {
	id, outbound, err := parseOutboundFlag("preview-rules", args)
	if err != nil {
		return err
	}
	preview, err := service.PreviewRoutingRules(context.Background(), id, outbound)
	if err != nil {
		return err
	}
	if global.jsonOutput {
		return printJSON(preview)
	}
	fmt.Printf("插件 %s 为出口 %s 生成 %d 条规则：\n", preview.PluginID, preview.Outbound, len(preview.Rules))
	for _, rule := range preview.Rules {
		fmt.Printf("  %s %s -> %s\n", rule.MatchType, rule.Value, rule.Outbound)
	}
	return nil
}

func commandApplyRules(service *services.PluginService, global globalOptions, args []string) error {
	id, outbound, err := parseOutboundFlag("apply-rules", args)
	if err != nil {
		return err
	}
	result, err := service.ApplyRoutingRules(context.Background(), id, outbound)
	if err != nil {
		return err
	}
	if global.jsonOutput {
		return printJSON(result)
	}
	fmt.Printf("已合并插件 %s 的规则到出口 %s：新增 %d，重复 %d，冲突跳过 %d\n",
		result.PluginID, result.Outbound, result.Added, result.Duplicate, result.Conflict)
	for _, rule := range result.Rules {
		fmt.Printf("  + %s %s -> %s\n", rule.MatchType, rule.Value, rule.Outbound)
	}
	return nil
}

func extractBoolFlag(args []string, name string) (bool, []string, error) {
	long := "--" + name
	short := "-" + name
	found := false
	rest := make([]string, 0, len(args))
	for _, arg := range args {
		if arg == "--" {
			rest = append(rest, arg)
			break
		}
		if arg == long || arg == short {
			if found {
				return false, nil, fmt.Errorf("--%s 只能指定一次", name)
			}
			found = true
			continue
		}
		if strings.HasPrefix(arg, long+"=") || strings.HasPrefix(arg, short+"=") {
			if found {
				return false, nil, fmt.Errorf("--%s 只能指定一次", name)
			}
			_, value, _ := strings.Cut(arg, "=")
			parsed, err := strconv.ParseBool(value)
			if err != nil {
				return false, nil, fmt.Errorf("--%s 必须是布尔值", name)
			}
			found = parsed
			continue
		}
		rest = append(rest, arg)
	}
	return found, rest, nil
}

func commandPreviewConfig(service *services.PluginService, global globalOptions, args []string) error {
	id, err := requireOneArg(args, "preview-config")
	if err != nil {
		return err
	}
	preview, err := service.PreviewConfig(context.Background(), id)
	if err != nil {
		return err
	}
	if global.jsonOutput {
		return printJSON(preview)
	}
	if len(preview.Files) == 0 {
		fmt.Printf("插件 %s 没有提供配置建议。\n", preview.PluginID)
		return nil
	}
	fmt.Printf("插件 %s 的配置建议（预览只读，尚未写入）：\n", preview.PluginID)
	for _, file := range preview.Files {
		fmt.Printf("\n[%s] %s\n状态：%s\t现有文件：%t\t将变更：%t\t可恢复备份：%t\n",
			file.Target, file.DisplayPath, file.Status, file.Exists, file.DiffersFromCurrent, file.BackupAvailable)
		for _, conflict := range file.Conflicts {
			fmt.Printf("冲突：%s\n", conflict)
		}
		for _, warning := range file.Warnings {
			fmt.Printf("提示：%s\n", warning)
		}
		fmt.Print(file.Content)
		if !strings.HasSuffix(file.Content, "\n") {
			fmt.Println()
		}
	}
	return nil
}

func commandApplyConfig(service *services.PluginService, global globalOptions, args []string) error {
	force, rest, err := extractBoolFlag(args, "force")
	if err != nil {
		return err
	}
	id, err := requireOneArg(rest, "apply-config")
	if err != nil {
		return err
	}
	result, err := service.ApplyConfig(context.Background(), id, force)
	if err != nil {
		return err
	}
	if global.jsonOutput {
		return printJSON(result)
	}
	if len(result.Files) == 0 {
		fmt.Printf("插件 %s 没有可写入的配置建议。\n", result.PluginID)
		return nil
	}
	fmt.Printf("已显式应用插件 %s 的配置：\n", result.PluginID)
	for _, file := range result.Files {
		backup := ""
		if file.BackupCreated {
			backup = "，已备份原文件"
		}
		changed := "内容未变化"
		if file.Changed {
			changed = "已写入"
		}
		fmt.Printf("  [%s] %s：%s%s\n", file.Target, file.DisplayPath, changed, backup)
	}
	return nil
}

func commandRestoreConfig(service *services.PluginService, global globalOptions, args []string) error {
	force, rest, err := extractBoolFlag(args, "force")
	if err != nil {
		return err
	}
	target, rest, _, err := extractOption(rest, "target")
	if err != nil {
		return err
	}
	id, err := requireOneArg(rest, "restore-config")
	if err != nil {
		return err
	}
	result, err := service.RestoreConfig(context.Background(), id, target, force)
	if err != nil {
		return err
	}
	if global.jsonOutput {
		return printJSON(result)
	}
	if len(result.Files) == 0 {
		fmt.Printf("插件 %s 没有已应用的配置需要恢复。\n", result.PluginID)
		return nil
	}
	fmt.Printf("已处理插件 %s 的配置恢复：\n", result.PluginID)
	for _, file := range result.Files {
		if !file.Restored {
			fmt.Printf("  [%s] %s：未应用过该目标，无需恢复\n", file.Target, file.DisplayPath)
			continue
		}
		action := restoreConfigAction(file)
		fmt.Printf("  [%s] %s：%s\n", file.Target, file.DisplayPath, action)
	}
	return nil
}

func restoreConfigAction(file services.PluginConfigRestoreFile) string {
	if file.RestoredOriginal {
		return "已恢复原始配置"
	}
	if file.RemovedFile {
		return "已移除插件生成的配置文件"
	}
	return "已移除 LinkPilot 托管块并保留其余配置"
}

func commandRewriteURL(service *services.PluginService, global globalOptions, args []string) error {
	if len(args) == 2 && args[1] == "--json" {
		global.jsonOutput = true
		args = args[:1]
	}
	rawURL, err := requireOneArg(args, "rewrite-url")
	if err != nil {
		return err
	}
	preview, err := service.PreviewURLRewrite(context.Background(), rawURL)
	if err != nil {
		return err
	}
	if global.jsonOutput {
		return printJSON(preview)
	}
	if len(preview.Rewrites) == 0 {
		fmt.Printf("没有已启用插件能为该链接生成加速链接：%s\n", preview.URL)
		return nil
	}
	fmt.Printf("原始链接：%s\n", preview.URL)
	for _, rewrite := range preview.Rewrites {
		fmt.Printf("  [%s] %s：%s\n", rewrite.PluginName, rewrite.Label, rewrite.AcceleratedURL)
		if rewrite.Description != "" {
			fmt.Printf("    %s\n", rewrite.Description)
		}
	}
	return nil
}

func commandLogs(service *services.PluginService, global globalOptions, args []string) error {
	tailValue, rest, found, err := extractOption(args, "tail")
	if err != nil {
		return err
	}
	tail := logTailDefault
	if found {
		parsed, err := strconv.Atoi(strings.TrimSpace(tailValue))
		if err != nil {
			return errors.New("--tail 必须是整数")
		}
		tail = parsed
	}
	id, err := requireOneArg(rest, "logs")
	if err != nil {
		return err
	}
	if tail <= 0 || tail > 4<<20 {
		return errors.New("--tail 必须在 1 到 4194304 之间")
	}
	data, err := service.Logs(id, tail)
	if err != nil {
		return err
	}
	if global.jsonOutput {
		return printJSON(map[string]any{"id": id, "log": string(data)})
	}
	if len(data) == 0 {
		fmt.Println("暂无日志。")
		return nil
	}
	fmt.Print(string(data))
	return nil
}

func commandTrustKey(service *services.PluginService, global globalOptions, args []string) error {
	if len(args) < 1 {
		return errors.New("trust-key 需要 <key-id>")
	}
	keyID := args[0]
	flags := flag.NewFlagSet("trust-key", flag.ContinueOnError)
	flags.SetOutput(io.Discard)
	publicKey := flags.String("public-key", "", "Ed25519 公钥（Base64）")
	comment := flags.String("comment", "", "备注")
	if err := flags.Parse(args[1:]); err != nil {
		return err
	}
	if *publicKey == "" {
		return errors.New("必须通过 --public-key 提供 Base64 公钥")
	}
	key, err := plugins.ParsePublicKey(*publicKey)
	if err != nil {
		return err
	}
	if err := service.TrustKey(keyID, key, *comment); err != nil {
		return err
	}
	if global.jsonOutput {
		keys, err := service.TrustedKeys()
		if err != nil {
			return err
		}
		return printJSON(keys)
	}
	fmt.Printf("已信任签名密钥 %s\n", keyID)
	return nil
}

func commandTrustList(service *services.PluginService, global globalOptions) error {
	keys, err := service.TrustedKeys()
	if err != nil {
		return err
	}
	if global.jsonOutput {
		return printJSON(keys)
	}
	if len(keys) == 0 {
		fmt.Println("尚未配置受信任密钥。")
		return nil
	}
	for _, key := range keys {
		fmt.Printf("%s\t%s\t%s\n", key.KeyID, key.PublicKey, key.Comment)
	}
	return nil
}

func commandUntrustKey(service *services.PluginService, global globalOptions, args []string) error {
	keyID, err := requireOneArg(args, "untrust-key")
	if err != nil {
		return err
	}
	if err := service.UntrustKey(keyID); err != nil {
		return err
	}
	if global.jsonOutput {
		return printJSON(map[string]any{"key_id": keyID, "untrusted": true})
	}
	fmt.Printf("已移除受信任密钥 %s\n", keyID)
	return nil
}
