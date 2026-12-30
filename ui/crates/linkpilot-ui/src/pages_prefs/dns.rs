//! Resolver page state, actions and renderer.

// ---------------------------------------------------------------------------
// DNS page
// ---------------------------------------------------------------------------

use cpui::{IconName, Tone, Ui};
use linkpilot_ipc::{
    AppSettings, DNSEndpoint, DNSRecord, DNSResolverStatus, DnsDomainRule, DnsRewriteRule,
    LocalDoHStatus,
};

use crate::design::*;
use crate::pages::{alert_error, field_label, loading_row};
use crate::util::*;
use crate::{DnsTab, EngineBusy, LoadKind, OpTag, UiApp};
use linkpilot_ipc::DNSTestResolveResult;

use super::validation::{
    dns_adapter_options, dns_rewrite_error_label, dns_rewrites_from_legacy_hosts,
    domain_rule_error_label, normalize_dns_domain_address_family, normalize_dns_domain_pattern,
    normalize_dns_domain_rules, normalize_dns_hosts, normalize_dns_rewrite_pattern,
    normalize_dns_rewrite_targets, normalize_dns_rewrites, parse_dns_domain_rule_upstream,
    parse_dns_rewrite_targets_input, project_dns_hosts_from_rewrites, select_options,
    DnsRewriteError, ALLOWED_DNS_MODES, ALLOWED_DNS_POLICIES, ALLOWED_EGRESS_MODES,
    DNS_ADDRESS_FAMILY_OPTIONS, DNS_EGRESS_OPTIONS, DNS_MODE_OPTIONS, DNS_POLICY_OPTIONS,
    MAX_DNS_REWRITES,
};

fn build_dns_domain_rule(
    domain: &str,
    server: &str,
    address_family: &str,
) -> Result<DnsDomainRule, &'static str> {
    let (_, _, canonical) = normalize_dns_domain_pattern(domain)?;
    let family = normalize_dns_domain_address_family(address_family)?;
    let server = parse_dns_domain_rule_upstream(server, &family)?;
    Ok(DnsDomainRule {
        domain: canonical,
        server,
        address_family: family,
    })
}

const DNS_TABS: [DnsTab; 4] = [
    DnsTab::General,
    DnsTab::DomainRules,
    DnsTab::Rewrites,
    DnsTab::History,
];

pub(super) fn dns_tab_label(lang: Lang, tab: DnsTab) -> &'static str {
    match tab {
        DnsTab::General => tr(lang, "概览", "General"),
        DnsTab::DomainRules => tr(lang, "域名规则", "Domain rules"),
        DnsTab::Rewrites => tr(lang, "DNS 重写", "Rewrites"),
        DnsTab::History => tr(lang, "解析记录", "History"),
    }
}

/// Picks the DNS tab that owns a whole-draft save error so saving from any
/// tab reveals the invalid group instead of failing silently.
pub(super) fn dns_tab_for_save_error(error: &str, draft: Option<&AppSettings>) -> DnsTab {
    let lower = error.to_ascii_lowercase();
    if lower.contains("dns domain rule") || lower.contains("domain-specific dns rules") {
        return DnsTab::DomainRules;
    }
    if lower.contains("rewrite")
        || lower.contains("hosts")
        || lower.contains("target ip")
        || lower.contains("target address")
        || lower.contains("wildcard")
    {
        return DnsTab::Rewrites;
    }
    if let Some(draft) = draft {
        if normalize_dns_domain_rules(&draft.dns_domain_rules).is_err() {
            return DnsTab::DomainRules;
        }
        if normalize_dns_rewrites(&draft.dns_rewrites).is_err()
            || normalize_dns_hosts(&draft.dns_hosts).is_err()
        {
            return DnsTab::Rewrites;
        }
    }
    DnsTab::General
}

enum DnsAction {
    Save,
    Reload,
    Discard,
    RestartTun,
    ClearDnsCache,
    OpenDnsCache,
    OpenDnsExport,
    OpenDnsTest,
    RefreshRecords,
    ClearRecords,
    RefreshObservability,
    OpenDnsHistory,
}

/// User-facing hint for a pending DNS restart reason reported by the backend.
pub(super) fn dns_restart_reason_message(lang: Lang, reason: &str) -> &'static str {
    match reason.trim() {
        "dns_mode_changed" => tr(
            lang,
            "DNS 模式已保存，但当前 TUN 仍在使用旧模式；请重启 TUN 使新模式生效。",
            "DNS mode saved, but TUN is still using the previous mode; restart TUN to apply it.",
        ),
        "dns_policy_changed" => tr(
            lang,
            "DNS 解析策略已保存，但当前 TUN 仍在使用旧策略；请重启 TUN 使新策略生效。",
            "DNS resolution policy saved, but TUN is still using the previous policy; restart TUN to apply it.",
        ),
        "dns_egress_changed" => tr(
            lang,
            "DNS 出口设置已保存，但当前 TUN 仍在使用旧出口；请重启 TUN 使新出口设置生效。",
            "DNS egress settings saved, but TUN is still using the previous egress; restart TUN to apply them.",
        ),
        "dns_domain_rules_changed" => tr(
            lang,
            "FakeIP 模式下 DNS 域名规则需重启 TUN 才能生效；请重启 TUN 使新规则生效。",
            "In FakeIP mode, DNS domain rules require a TUN restart; restart TUN to apply them.",
        ),
        "dns_rewrites_changed" => tr(
            lang,
            "FakeIP 模式下 DNS 重写规则需重启 TUN 才能生效；请重启 TUN 使新规则生效。",
            "In FakeIP mode, DNS rewrite rules require a TUN restart; restart TUN to apply them.",
        ),
        "enable_fakeip" => tr(
            lang,
            "域名分流所需的 DNS 配置已保存；请重启 TUN 以启用。",
            "The DNS configuration required for domain routing was saved; restart TUN to enable it.",
        ),
        _ => tr(
            lang,
            "DNS 设置已保存，请重启 TUN 使新配置生效。",
            "DNS settings saved; restart TUN to apply them.",
        ),
    }
}

/// Tooltip copy for the browser Secure DNS guidance entry on the DNS page.
/// Keeps the page surface restrained while explaining why some sites need the
/// browser's own DoH and what that bypasses.
pub(super) fn browser_secure_dns_help(lang: Lang) -> &'static str {
    tr(
        lang,
        "Chrome 设置 → 隐私和安全 → 安全 → 使用安全 DNS → 自定义，填写可用的 HTTPS DoH 模板（例如 https://edge.1molchuan.top/<your-doh-path>），或启用下方“本地 DoH”后填写显示的 https://127.0.0.1:<端口>/dns-query 并手动导入信任本地 CA 证书（<data-dir>/local_doh/root_ca.der）。仅浏览器自身开启安全 DNS 时有效；关闭时 Chrome 走 Windows 系统解析，拿不到 HTTPS RR/ECH，LinkPilot 无法通过本地代理、DNS、TUN 或系统 DoH 修复。浏览器直连 DoH 会绕过 LinkPilot 域名规则、重写、Hosts、解析记录、缓存与出口绑定；启用本地 DoH 可保留这些规则，LinkPilot 不会自动修改 Chrome 策略或系统证书存储。",
        "Chrome Settings → Privacy and security → Security → Use secure DNS → Custom, then enter a working HTTPS DoH template (for example https://edge.1molchuan.top/<your-doh-path>), or enable “Local DoH” below and enter the displayed https://127.0.0.1:<port>/dns-query after manually trusting the local CA certificate (<data-dir>/local_doh/root_ca.der). Only works when the browser's own Secure DNS is on; with it off Chrome uses the Windows system resolver and gets no HTTPS RR/ECH, which LinkPilot cannot fix through local proxy, DNS, TUN or system DoH. Direct browser DoH bypasses LinkPilot domain rules, rewrites, Hosts, query records, cache and egress binding; enabling Local DoH keeps those rules, and LinkPilot never configures Chrome policies or the Windows certificate store automatically.",
    )
}

pub(super) fn local_doh_consent_description(lang: Lang, port: &str) -> String {
    match lang {
        Lang::Zh => format!(
            "启动后 LinkPilot 仅在本机回环地址提供 HTTPS DoH 服务：https://127.0.0.1:{port}/dns-query，并在用户数据目录生成本机专用根 CA 与短期叶证书（<data-dir>/local_doh/root_ca.der，到期前自动轮换并热重载）。LinkPilot 不会自动配置 Chrome 策略，也不会写入 Windows 证书存储或修改系统 DNS/路由；请手动在 Chrome 的“设置 → 隐私和安全 → 安全 → 使用安全 DNS → 自定义”中填写上述 URL，并手动导入信任 root_ca.der。仅会尽力清理旧版本 LinkPilot（v0.1.18/v0.1.19）遗留且记录为 LinkPilot 拥有的 Chrome 策略值，不会创建、修改或删除其他 Chrome 策略。关闭功能或卸载时会移除生成的证书。"
        ),
        Lang::En => format!(
            "Starting enables a loopback-only HTTPS DoH service at https://127.0.0.1:{port}/dns-query and generates a per-install root CA and short-lived leaf certificate in the user data directory (<data-dir>/local_doh/root_ca.der, rotated and hot-reloaded before expiry). LinkPilot does not configure Chrome policies or write to the Windows certificate store or change system DNS/routes; manually enter the URL above in Chrome under Settings → Privacy and security → Security → Use secure DNS → Custom and manually trust root_ca.der. It only best-effort removes legacy LinkPilot-owned Chrome policy values left by v0.1.18/v0.1.19 and never creates, changes or deletes other Chrome policies. Disabling the feature or uninstalling removes the generated certificate files."
        ),
    }
}

pub(super) fn local_doh_manual_setup_help(lang: Lang, port: u16) -> String {
    match lang {
        Lang::Zh => format!(
            "手动配置 Chrome：设置 → 隐私和安全 → 安全 → 使用安全 DNS → 自定义，填写 https://127.0.0.1:{port}/dns-query，并手动导入信任本地 CA 证书 <data-dir>/local_doh/root_ca.der。LinkPilot 不会自动修改 Chrome 策略或系统证书存储。"
        ),
        Lang::En => format!(
            "Manual Chrome setup: Settings → Privacy and security → Security → Use secure DNS → Custom, enter https://127.0.0.1:{port}/dns-query, and manually trust the local CA certificate <data-dir>/local_doh/root_ca.der. LinkPilot never changes Chrome policies or the Windows certificate store automatically."
        ),
    }
}

/// Formats the local DoH state and URL/detail for the DNS General tab.
pub(super) fn local_doh_status_view(
    lang: Lang,
    status: Option<&LocalDoHStatus>,
    draft_enabled: bool,
    draft_port: u16,
) -> (String, String, Tone) {
    let Some(status) = status else {
        return if draft_enabled {
            (
                tr(
                    lang,
                    "已启用，保存并启动引擎后生效",
                    "Enabled; applies after saving and starting the engine",
                )
                .to_string(),
                format!("127.0.0.1:{draft_port}"),
                Tone::Neutral,
            )
        } else {
            (
                tr(lang, "未启用", "Not enabled").to_string(),
                String::new(),
                Tone::Neutral,
            )
        };
    };
    let url = if status.url.trim().is_empty() {
        format!("https://127.0.0.1:{}/dns-query", status.port)
    } else {
        status.url.trim().to_string()
    };
    if status.running {
        (
            tr(lang, "本地 DoH 运行中", "Local DoH running").to_string(),
            url,
            Tone::Accent,
        )
    } else if status.enabled {
        (
            tr(
                lang,
                "已启用，等待引擎启动",
                "Enabled; waiting for engine start",
            )
            .to_string(),
            url,
            Tone::Neutral,
        )
    } else {
        (
            tr(lang, "未启用", "Not enabled").to_string(),
            String::new(),
            Tone::Neutral,
        )
    }
}

pub(super) fn dns_cache_hit_rate_label(status: Option<&DNSResolverStatus>) -> String {
    match status {
        Some(status) if status.queries > 0 => {
            let rate = status.cache_hits as f64 / status.queries as f64 * 100.0;
            format!("{rate:.1}%")
        }
        _ => "—".to_string(),
    }
}

pub(super) fn dns_endpoint_display(endpoint: &DNSEndpoint, default_port: i32) -> String {
    let host = endpoint.host.trim();
    let ip = endpoint.ip.trim();
    if host.is_empty() && ip.is_empty() {
        return "—".to_string();
    }
    let mut value = if host.is_empty() {
        ip.to_string()
    } else if ip.is_empty() {
        host.to_string()
    } else {
        format!("{host}@{ip}")
    };
    if endpoint.port > 0 && endpoint.port != default_port {
        value.push_str(&format!(":{}", endpoint.port));
    }
    let path = endpoint.path.trim();
    if !path.is_empty() {
        if !path.starts_with('/') {
            value.push('/');
        }
        value.push_str(path);
    }
    value
}

fn dns_observability_count_phrase(
    lang: Lang,
    count: usize,
    zh_unit: &str,
    en_singular: &str,
    en_plural: &str,
) -> String {
    match lang {
        Lang::Zh => format!("{count} {zh_unit}"),
        Lang::En => format!(
            "{count} {}",
            if count == 1 { en_singular } else { en_plural }
        ),
    }
}

fn dns_observability_not_configured(lang: Lang) -> (String, String) {
    let empty = tr(lang, "未配置", "Not configured").to_string();
    (empty.clone(), empty)
}

pub(super) fn dns_endpoints_summary(
    lang: Lang,
    endpoints: &[DNSEndpoint],
    default_port: i32,
) -> (String, String) {
    let items: Vec<String> = endpoints
        .iter()
        .map(|endpoint| dns_endpoint_display(endpoint, default_port))
        .filter(|item| item != "—")
        .collect();
    if items.is_empty() {
        return dns_observability_not_configured(lang);
    }
    let count =
        dns_observability_count_phrase(lang, items.len(), "个端点", "endpoint", "endpoints");
    let value = format!("{} · {}", count, items[0]);
    let detail = format!("{count}\n{}", items.join("\n"));
    (value, detail)
}

pub(super) fn dns_legacy_servers_summary(lang: Lang, servers: &[String]) -> (String, String) {
    let items: Vec<&str> = servers
        .iter()
        .map(|server| server.trim())
        .filter(|server| !server.is_empty())
        .collect();
    if items.is_empty() {
        return dns_observability_not_configured(lang);
    }
    let count = dns_observability_count_phrase(lang, items.len(), "个服务器", "server", "servers");
    let value = format!("{} · {}", count, items[0]);
    let detail = format!("{count}\n{}", items.join("\n"));
    (value, detail)
}

pub(super) fn dns_observability_policy_summary(
    lang: Lang,
    status: Option<&DNSResolverStatus>,
) -> String {
    let Some(status) = status else {
        return "—".to_string();
    };
    let policy = dns_effective_policy_label(lang, &status.policy);
    let strict = if status.strict {
        tr(lang, "严格", "Strict")
    } else {
        tr(lang, "非严格", "Non-strict")
    };
    format!("{policy} · {strict}")
}

pub(super) fn dns_observability_state_label(
    lang: Lang,
    has_snapshot: bool,
    loading: bool,
    has_error: bool,
    phase: &str,
) -> (String, Tone) {
    if !has_snapshot {
        if loading {
            return (tr(lang, "正在读取…", "Loading…").to_string(), Tone::Neutral);
        }
        if has_error {
            return (
                tr(lang, "读取失败", "Read failed").to_string(),
                Tone::Danger,
            );
        }
        return (tr(lang, "暂无数据", "No data").to_string(), Tone::Neutral);
    }
    if has_error {
        return (
            tr(
                lang,
                "读取失败，显示上次数据",
                "Read failed; showing last data",
            )
            .to_string(),
            Tone::Danger,
        );
    }
    match phase.trim().to_ascii_lowercase().as_str() {
        "running" => (tr(lang, "运行中", "Running").to_string(), Tone::Success),
        "stopped" => (tr(lang, "已停止", "Stopped").to_string(), Tone::Neutral),
        "starting" => (tr(lang, "正在启动", "Starting").to_string(), Tone::Warning),
        "stopping" => (tr(lang, "正在停止", "Stopping").to_string(), Tone::Warning),
        "" => (tr(lang, "未知状态", "Unknown").to_string(), Tone::Neutral),
        other => (
            format!("{} · {other}", tr(lang, "正在切换", "Transitioning")),
            Tone::Warning,
        ),
    }
}

fn dns_observability_phase_notice(
    lang: Lang,
    phase: &str,
    has_status: bool,
) -> Option<(Tone, &'static str, String)> {
    let trimmed = phase.trim();
    if trimmed.eq_ignore_ascii_case("running") {
        if has_status {
            return None;
        }
        return Some((
            Tone::Warning,
            tr(lang, "暂无观测数据", "No observability data"),
            tr(
                lang,
                "引擎正在运行，但尚未返回 DNS 观测统计。",
                "The engine is running but returned no resolver statistics yet.",
            )
            .to_string(),
        ));
    }
    if trimmed.is_empty() {
        return Some((
            Tone::Warning,
            tr(lang, "状态未知", "Unknown state"),
            tr(
                lang,
                "未返回引擎阶段，DNS 观测统计不可用。",
                "Engine phase was not reported; resolver statistics are unavailable.",
            )
            .to_string(),
        ));
    }
    if trimmed.eq_ignore_ascii_case("stopped") {
        return Some((
            Tone::Neutral,
            tr(lang, "引擎已停止", "Engine stopped"),
            tr(
                lang,
                "启动引擎后显示 DNS 观测统计；当前不可用项以 — 表示。",
                "Start the engine to view DNS observability statistics; unavailable values show —.",
            )
            .to_string(),
        ));
    }
    let phase_label = match trimmed.to_ascii_lowercase().as_str() {
        "starting" => tr(lang, "正在启动", "starting"),
        "stopping" => tr(lang, "正在停止", "stopping"),
        _ => trimmed,
    };
    Some((
        Tone::Warning,
        tr(lang, "引擎正在切换状态", "Engine is transitioning"),
        format!("{}: {phase_label}", tr(lang, "当前阶段", "Current phase")),
    ))
}

/// Text shown for one protocol stat column: `None` means no resolver snapshot
/// is available (stopped/loading) so the column renders one muted dash instead
/// of two unlabeled success/failure dashes. Also returns the tooltip detail.
pub(super) fn dns_protocol_stat_text(
    lang: Lang,
    protocol: &str,
    stats: Option<(u64, u64)>,
) -> (Option<(String, String)>, String) {
    match stats {
        Some((successes, failures)) => {
            let success = format!("{} {}", tr(lang, "成功", "Success"), successes);
            let failure = format!("{} {}", tr(lang, "失败", "Failed"), failures);
            let detail = format!("{protocol} · {success} · {failure}");
            (Some((success, failure)), detail)
        }
        None => (None, format!("{protocol} · —")),
    }
}

fn dns_protocol_stat(ui: &mut Ui<'_>, lang: Lang, protocol: &str, stats: Option<(u64, u64)>) {
    let t = ui.theme();
    let (texts, detail) = dns_protocol_stat_text(lang, protocol, stats);
    let failure_tone = match stats {
        Some((successes, failures)) if failures > 0 => {
            if successes > 0 {
                Tone::Warning
            } else {
                Tone::Danger
            }
        }
        _ => Tone::Neutral,
    };
    let failure_color = if matches!(failure_tone, Tone::Neutral) {
        t.muted_foreground
    } else {
        tone_color(&t, failure_tone)
    };
    ui.column()
        .w_fill()
        .items_start()
        .px(OVERVIEW_METRIC_PADDING_X)
        .py(OVERVIEW_METRIC_PADDING_Y)
        .gap(4)
        .children(|ui| {
            ui.text(protocol.to_string())
                .text_size(OVERVIEW_METRIC_LABEL_SIZE)
                .font_medium()
                .text_color(t.muted_foreground)
                .line_height(OVERVIEW_METRIC_LABEL_LINE_HEIGHT)
                .truncate()
                .tooltip(detail.clone())
                .selectable();
            ui.row().w_fill().items_baseline().gap(8).children(|ui| {
                if let Some((success_text, failure_text)) = texts {
                    ui.text(success_text)
                        .text_sm()
                        .font_semibold()
                        .tabular_nums(true)
                        .text_color(t.foreground)
                        .truncate()
                        .tooltip(detail.clone())
                        .selectable();
                    ui.text(failure_text)
                        .text_sm()
                        .font_semibold()
                        .tabular_nums(true)
                        .text_color(failure_color)
                        .truncate()
                        .tooltip(detail)
                        .selectable();
                } else {
                    ui.text("—")
                        .text_sm()
                        .font_semibold()
                        .text_color(t.muted_foreground)
                        .truncate()
                        .tooltip(detail)
                        .selectable();
                }
            });
        });
}

fn dns_test_result_view(ui: &mut Ui<'_>, lang: Lang, result: &DNSTestResolveResult) {
    if !result.engine_running {
        notice(
            ui,
            Tone::Warning,
            Some(tr(lang, "引擎未运行", "Engine is not running")),
            tr(
                lang,
                "启动引擎后再测试 DNS 解析；当前不会向引擎发送查询。",
                "Start the engine before testing DNS resolution; no query was sent.",
            ),
        );
        return;
    }
    let domain = if result.domain.trim().is_empty() {
        "—"
    } else {
        result.domain.trim()
    };
    let record_type = result.record_type.trim();
    let resolved_ips = dns_test_resolved_ips(result);
    let nodata = dns_test_is_nodata(result);
    ui.row()
        .w_fill()
        .items_center()
        .gap(8)
        .flex_wrap()
        .children(|ui| {
            ui.text(domain.to_string())
                .font_semibold()
                .truncate()
                .selectable();
            if !record_type.is_empty() {
                tag_selectable(ui, record_type, Tone::Neutral);
            }
            if !result.rewrite_rule.trim().is_empty() {
                tag_selectable(ui, tr(lang, "DNS 重写", "DNS rewrite"), Tone::Accent);
            }
            if result.blocked {
                tag_selectable(ui, tr(lang, "已拦截", "Blocked"), Tone::Warning);
            } else if result.success {
                if nodata {
                    tag_selectable(
                        ui,
                        tr(lang, "无数据 (NODATA)", "No data (NODATA)"),
                        Tone::Neutral,
                    );
                } else {
                    tag_selectable(ui, tr(lang, "解析成功", "Resolved"), Tone::Success);
                    tag_selectable(
                        ui,
                        if result.cached {
                            tr(lang, "缓存命中", "Cache hit")
                        } else {
                            tr(lang, "实时解析", "Fresh lookup")
                        },
                        Tone::Neutral,
                    );
                }
            } else {
                tag_selectable(ui, tr(lang, "解析失败", "Resolution failed"), Tone::Danger);
            }
            tag_selectable(
                ui,
                if result.recorded {
                    tr(lang, "已写入解析记录", "Added to history")
                } else {
                    tr(lang, "未写入解析记录", "Not recorded")
                },
                if result.recorded {
                    Tone::Accent
                } else {
                    Tone::Neutral
                },
            );
            ui.spacer();
            ui.text(format_dns_latency(result.duration_ms))
                .text_sm()
                .muted()
                .tabular_nums(true)
                .selectable();
        });
    if !result.success {
        let message = if result.error.trim().is_empty() {
            tr(
                lang,
                "DNS 解析失败，请检查域名或 DNS 配置。",
                "DNS resolution failed; check the domain or DNS settings.",
            )
            .to_string()
        } else {
            result.error.trim().to_string()
        };
        notice(ui, Tone::Danger, None, &message);
        return;
    }
    let ips = if nodata {
        tr(lang, "无数据 (NODATA)", "No data (NODATA)").to_string()
    } else {
        resolved_ips
    };
    let source_primary = if !result.provider.trim().is_empty() {
        result.provider.trim()
    } else if !result.server.trim().is_empty() {
        result.server.trim()
    } else {
        "—"
    };
    let source_secondary = dns_test_source_secondary(result);
    let source_value = if source_secondary == "—" {
        source_primary.to_string()
    } else {
        format!("{source_primary} · {source_secondary}")
    };
    let policy = dns_effective_policy_label(lang, &result.policy);
    let adapter = if result.adapter.trim().is_empty() {
        "—".to_string()
    } else {
        result.adapter.trim().to_string()
    };
    let matched_rule = if result.matched_rule.trim().is_empty() {
        "—".to_string()
    } else {
        result.matched_rule.trim().to_string()
    };
    let rewrite_rule = if result.rewrite_rule.trim().is_empty() {
        String::new()
    } else {
        dns_rewrite_rule_summary(lang, &result.rewrite_rule, &result.rewrite_mode)
    };
    let rewrite_targets = dns_rewrite_targets_summary(&result.rewrite_targets);
    let address_family = dns_address_family_label(lang, &result.address_family);
    ui.grid_cols(2).w_fill().gap(8).children(|ui| {
        summary_cell(ui, tr(lang, "解析结果", "Resolved IPs"), &ips, &ips);
        summary_cell(
            ui,
            tr(lang, "DNS 来源", "DNS source"),
            &source_value,
            &source_value,
        );
        summary_cell(ui, tr(lang, "解析策略", "Policy"), &policy, &policy);
        summary_cell(
            ui,
            tr(lang, "出口网卡", "Egress adapter"),
            &adapter,
            &adapter,
        );
        summary_cell(
            ui,
            tr(lang, "匹配规则", "Matched rule"),
            &matched_rule,
            &matched_rule,
        );
        summary_cell(
            ui,
            tr(lang, "地址族", "Address family"),
            &address_family,
            &address_family,
        );
        if !rewrite_rule.is_empty() {
            summary_cell(
                ui,
                tr(lang, "重写规则", "Rewrite rule"),
                &rewrite_rule,
                &rewrite_rule,
            );
            summary_cell(
                ui,
                tr(lang, "重写目标", "Rewrite targets"),
                &rewrite_targets,
                &rewrite_targets,
            );
        }
    });
}

fn dns_record_row(ui: &mut Ui<'_>, lang: Lang, record: &DNSRecord) {
    let t = ui.theme();
    let time = format_dns_record_time(&record.timestamp, lang);
    let record_type = if record.record_type.trim().is_empty() {
        "—".to_string()
    } else {
        record.record_type.trim().to_string()
    };
    let domain = if record.domain.trim().is_empty() {
        tr(lang, "未知域名", "Unknown domain").to_string()
    } else {
        record.domain.trim().to_string()
    };
    let mut secondary_parts: Vec<String> = Vec::new();
    if !record.matched_rule.trim().is_empty() {
        secondary_parts.push(format!(
            "{} {}",
            tr(lang, "规则", "Rule"),
            record.matched_rule.trim()
        ));
    }
    if !record.rewrite_rule.trim().is_empty() {
        secondary_parts.push(format!(
            "{} {}",
            tr(lang, "重写", "Rewrite"),
            dns_rewrite_rule_summary(lang, &record.rewrite_rule, &record.rewrite_mode)
        ));
    }
    let family = record.address_family.trim().to_ascii_lowercase();
    if !family.is_empty() && family != "auto" {
        secondary_parts.push(dns_address_family_label(lang, &family));
    }
    if !record.policy.trim().is_empty() {
        secondary_parts.push(record.policy.trim().to_string());
    }
    if !record.adapter.trim().is_empty() {
        secondary_parts.push(record.adapter.trim().to_string());
    }
    let secondary = if secondary_parts.is_empty() {
        "—".to_string()
    } else {
        secondary_parts.join(" · ")
    };
    let ips = dns_record_ips(record);
    let source_primary = dns_record_source_primary(record);
    let source_secondary = dns_record_source_secondary(record);
    let latency = format_dns_latency(record.duration_ms);
    let status = dns_record_status_label(lang, record);
    let details = format_dns_record_details(lang, record);
    let error = record.error.trim().to_string();
    let ip_secondary = if record.blocked {
        tr(lang, "已按策略拦截", "Blocked by policy").to_string()
    } else if !record.success && !error.is_empty() {
        error.clone()
    } else if dns_record_is_nodata(record) {
        tr(lang, "无数据 (NODATA)", "No data (NODATA)").to_string()
    } else if record.cached {
        tr(lang, "复用缓存", "Served from cache").to_string()
    } else {
        tr(lang, "实时解析", "Fresh lookup").to_string()
    };
    let (_, response) = ui
        .row()
        .w_fill()
        .items_center()
        .gap(10)
        .px(8)
        .py(7)
        .rounded(ROW_RADIUS)
        .hover(move |style| style.bg(t.muted.alpha(0.55)))
        .children_with_response(|ui| {
            ui.column().w(86.0).gap(1).children(|ui| {
                ui.text(time).text_sm().font_medium().tabular_nums(true);
                ui.text(record_type).text_sm().muted();
            });
            ui.column().w_fill().gap(1).children(|ui| {
                ui.text(domain).font_semibold().truncate();
                ui.text(secondary).text_sm().muted().truncate();
            });
            ui.column().w_fill().gap(1).children(|ui| {
                if record.success {
                    ui.text(ips).text_sm().font_medium().truncate();
                } else {
                    ui.text(ips).text_sm().muted().truncate();
                }
                if !record.success && !error.is_empty() {
                    ui.text(ip_secondary.clone())
                        .text_sm()
                        .text_color(t.danger)
                        .truncate();
                } else {
                    ui.text(ip_secondary.clone()).text_sm().muted().truncate();
                }
            });
            ui.column().w(240.0).gap(1).children(|ui| {
                ui.text(source_primary).font_medium().truncate();
                ui.text(source_secondary).text_sm().muted().truncate();
            });
            ui.column().w(110.0).gap(1).children(|ui| {
                ui.text(latency).font_medium().tabular_nums(true);
                let color = if record.success {
                    t.muted_foreground
                } else {
                    t.danger
                };
                ui.text(status).text_sm().text_color(color);
            });
        });
    ui.tooltip(&response, details);
}

impl UiApp {
    fn dns_test_dialog(&mut self, ui: &mut Ui<'_>) {
        const KEY: &str = "dns-test";
        if !self.dns_test_ui.open {
            ui.close_dialog(KEY);
            return;
        }
        let lang = self.lang;
        let loading = self.dns_test_ui.loading;
        let result = self.dns_test_ui.result.clone();
        let error = self.dns_test_ui.error.clone();
        let mut domain = self.dns_test_ui.domain.clone();
        let mut run = false;
        let mut close = false;
        ui.open_dialog(KEY);
        ui.with_theme(dialog_theme(&ui.theme()), |ui| {
            ui.dialog(KEY)
            .title(tr(lang, "测试 DNS 解析", "Test DNS resolution"))
            .children(|ui| {
                ui.text(tr(
                    lang,
                    "使用与代理流量相同的策略、上游、域名规则和出口网卡解析。",
                    "Resolves with the same policy, upstreams, domain rules and egress adapter as proxy traffic.",
                ))
                .text_sm()
                .muted()
                .w_fill()
                .selectable();
                field_label(ui, tr(lang, "域名", "Domain"));
                let submitted = ui
                    .text_input(&mut domain)
                    .placeholder("example.com")
                    .mono()
                    .clearable()
                    .aria_label(tr(lang, "要测试解析的域名", "Domain to resolve"))
                    .w_fill()
                    .autofocus()
                    .submitted();
                if loading {
                    ui.row().items_center().gap(8).children(|ui| {
                        loading_spinner(ui, self.animations_enabled());
                        ui.text(tr(lang, "正在解析…", "Resolving…"))
                            .text_sm()
                            .muted()
                            .selectable();
                    });
                } else if let Some(result) = result.as_ref() {
                    dns_test_result_view(ui, lang, result);
                }
                if !error.is_empty() {
                    alert_error(
                        ui,
                        lang,
                        "测试 DNS 解析失败",
                        "DNS resolution test failed",
                        &error,
                    );
                }
                ui.row().w_fill().justify_end().gap(8).pt(6).children(|ui| {
                    if ui.button(tr(lang, "关闭", "Close")).outline().clicked() {
                        close = true;
                    }
                    let clicked = ui
                        .button(tr(lang, "测试解析", "Test resolution"))
                        .primary()
                        .icon(IconName::Search)
                        .loading(loading)
                        .disabled(loading)
                        .clicked();
                    if clicked || submitted {
                        run = true;
                    }
                });
            });
        });
        self.dns_test_ui.domain = domain;
        if ui.dialog_dismissed(KEY) {
            self.dns_test_ui.open = false;
            return;
        }
        if close {
            self.dns_test_ui.open = false;
        } else if run {
            self.start_dns_test_resolve();
        }
    }

    fn dns_cache_dialog(&mut self, ui: &mut Ui<'_>) {
        const KEY: &str = "dns-cache";
        if !self.dns_cache_ui.open {
            return;
        }
        let lang = self.lang;
        let (_, window_height) = ui.window_size();
        let list_max_height = dns_cache_list_max_height(window_height);
        let snapshot = self.dns_cache_ui.snapshot.clone();
        let has_snapshot = self.dns_cache_ui.has_snapshot;
        let loading = self.dns_cache_ui.loading;
        let refreshing = self.dns_cache_ui.refreshing;
        let error = self.dns_cache_ui.error.clone();
        let mut query = self.dns_cache_ui.query.clone();
        let deleting_id = self.dns_cache_ui.deleting_id.clone();
        let delete_error = self.dns_cache_ui.delete_error.clone();
        let mut refresh = false;
        let mut delete_id: Option<String> = None;
        let mut close = false;
        let phase = snapshot.phase.trim().to_string();
        let engine_stopped = !phase.is_empty() && phase != "running";
        let total = snapshot.total.max(snapshot.entries.len() as i32);
        let count_label = match lang {
            Lang::Zh => "共 ".to_string() + &total.to_string() + " 条缓存条目",
            Lang::En => {
                total.to_string()
                    + if total == 1 {
                        " cache entry"
                    } else {
                        " cache entries"
                    }
            }
        };
        let needle = query.trim().to_ascii_lowercase();
        let filtered: Vec<_> = snapshot
            .entries
            .iter()
            .filter(|entry| {
                needle.is_empty() || entry.domain.trim().to_ascii_lowercase().contains(&needle)
            })
            .collect();
        let ((), dismissed) = wide_dialog(
            ui,
            KEY,
            tr(lang, "DNS 缓存", "DNS cache"),
            tr(lang, "关闭", "Close"),
            |ui| {
                ui.row()
                    .w_fill()
                    .items_center()
                    .gap(8)
                    .flex_wrap()
                    .children(|ui| {
                        ui.text(count_label.clone()).text_sm().muted().selectable();
                        if has_snapshot && engine_stopped {
                            tag_selectable(
                                ui,
                                tr(lang, "引擎未运行", "Engine stopped"),
                                Tone::Neutral,
                            );
                        }
                        ui.spacer();
                        let refresh_clicked = if loading || refreshing {
                            ui.button(tr(lang, "刷新", "Refresh"))
                                .ghost()
                                .icon(IconName::Refresh)
                                .loading(loading || refreshing)
                                .disabled(true)
                                .clicked()
                        } else {
                            ui.button(tr(lang, "刷新", "Refresh"))
                                .ghost()
                                .icon(IconName::Refresh)
                                .clicked()
                        };
                        if refresh_clicked {
                            refresh = true;
                        }
                    });
                ui.text_input(&mut query)
                    .placeholder(tr(lang, "按域名搜索缓存", "Search cached domains"))
                    .aria_label(tr(lang, "搜索 DNS 缓存域名", "Search DNS cache by domain"))
                    .icon(IconName::Search)
                    .clearable()
                    .w_fill();
                if !error.is_empty() {
                    if has_snapshot {
                        notice(
                            ui,
                            Tone::Warning,
                            Some(tr(
                                lang,
                                "无法刷新 DNS 缓存；下方保留最近一次成功结果。",
                                "Unable to refresh the DNS cache; showing the last successful sample.",
                            )),
                            &error,
                        );
                    } else {
                        alert_error(
                            ui,
                            lang,
                            "DNS 缓存读取失败",
                            "Failed to load the DNS cache",
                            &error,
                        );
                    }
                }
                if let Some(message) = delete_error.clone() {
                    let danger = ui.theme().danger;
                    ui.text(message).text_sm().text_color(danger).selectable();
                }
                if !has_snapshot && loading {
                    ui.row().w_fill().items_center().gap(8).p(8).children(|ui| {
                        loading_spinner(ui, self.animations_enabled());
                        ui.text(tr(lang, "正在读取 DNS 缓存…", "Loading DNS cache…"))
                            .text_sm()
                            .muted()
                            .selectable();
                    });
                } else if has_snapshot && snapshot.entries.is_empty() {
                    if engine_stopped {
                        empty_state(
                            ui,
                            IconName::Globe,
                            tr(lang, "引擎未运行", "Engine is not running"),
                            tr(
                                lang,
                                "启动引擎并解析域名后，引擎缓存的记录会显示在这里。",
                                "Start the engine and resolve domains; cached resolver entries appear here.",
                            ),
                        );
                    } else {
                        empty_state(
                            ui,
                            IconName::Globe,
                            tr(lang, "缓存为空", "Cache is empty"),
                            tr(
                                lang,
                                "解析域名后会在这里显示可单独删除的引擎缓存条目。",
                                "Resolve domains to see engine cache entries you can remove individually.",
                            ),
                        );
                    }
                } else if has_snapshot && !snapshot.entries.is_empty() && filtered.is_empty() {
                    empty_state(
                        ui,
                        IconName::Search,
                        tr(lang, "没有匹配的缓存条目", "No matching cache entries"),
                        tr(
                            lang,
                            "尝试其他域名关键词，或清空搜索。",
                            "Try another domain keyword or clear the search.",
                        ),
                    );
                } else if !filtered.is_empty() {
                    ui.scroll().w_fill().max_h(list_max_height).children(|ui| {
                        ui.column().w_fill().gap(2).children(|ui| {
                            let t = ui.theme();
                            for entry in &filtered {
                                let id = entry.id.clone();
                                let domain = if entry.domain.trim().is_empty() {
                                    "—".to_string()
                                } else {
                                    entry.domain.trim().to_string()
                                };
                                let record_type = if entry.record_type.trim().is_empty() {
                                    "—".to_string()
                                } else {
                                    entry.record_type.trim().to_ascii_uppercase()
                                };
                                let policy = if entry.policy.trim().is_empty() {
                                    "—".to_string()
                                } else {
                                    dns_policy_label(lang, entry.policy.trim())
                                };
                                let adapter = entry.adapter.trim();
                                let secondary = if adapter.is_empty() {
                                    record_type + " · " + &policy
                                } else {
                                    record_type + " · " + &policy + " · " + adapter
                                };
                                let ips = dns_cache_entry_ips(entry);
                                let source_primary = dns_cache_entry_source_primary(entry);
                                let source_secondary = dns_cache_entry_source_secondary(entry);
                                let ttl = format_dns_cache_ttl(entry.ttl_seconds, lang);
                                let expiry = format_dns_cache_expiry(&entry.expires_at, lang);
                                let busy = !deleting_id.is_empty();
                                let is_deleting = deleting_id == id;
                                ui.row()
                                    .w_fill()
                                    .items_center()
                                    .gap(10)
                                    .px(8)
                                    .py(6)
                                    .rounded(ROW_RADIUS)
                                    .hover(move |style| style.bg(t.muted.alpha(0.55)))
                                    .children(|ui| {
                                        ui.column().w_fill().gap(1).children(|ui| {
                                            ui.text(domain.clone())
                                                .mono()
                                                .text_sm()
                                                .font_semibold()
                                                .truncate()
                                                .tooltip(domain.clone());
                                            ui.text(secondary.clone())
                                                .text_sm()
                                                .muted()
                                                .truncate()
                                                .tooltip(secondary.clone());
                                        });
                                        ui.column().w_fill().gap(1).children(|ui| {
                                            ui.text(ips.clone())
                                                .mono()
                                                .text_sm()
                                                .font_medium()
                                                .truncate()
                                                .tooltip(ips.clone());
                                            ui.text(source_secondary.clone())
                                                .text_sm()
                                                .muted()
                                                .truncate()
                                                .tooltip(source_secondary.clone());
                                        });
                                        ui.column().w(DNS_CACHE_SOURCE_WIDTH).gap(1).children(
                                            |ui| {
                                                ui.text(source_primary.clone())
                                                    .text_sm()
                                                    .font_medium()
                                                    .truncate()
                                                    .tooltip(source_primary.clone());
                                                ui.text(expiry.clone())
                                                    .text_sm()
                                                    .muted()
                                                    .tabular_nums(true)
                                                    .truncate()
                                                    .tooltip(expiry.clone());
                                            },
                                        );
                                        ui.column().w(DNS_CACHE_TTL_WIDTH).gap(1).children(|ui| {
                                            ui.text(ttl.clone())
                                                .text_sm()
                                                .font_medium()
                                                .tabular_nums(true);
                                        });
                                        let remove_label =
                                            tr(lang, "删除缓存条目", "Remove cache entry");
                                        let clicked = if is_deleting {
                                            ui.button(remove_label)
                                                .ghost()
                                                .icon(IconName::Trash)
                                                .icon_only()
                                                .loading(true)
                                                .tooltip(remove_label)
                                                .clicked()
                                        } else if busy {
                                            ui.with_theme(
                                                disabled_button_theme(&ui.theme()),
                                                |ui| {
                                                    ui.button(remove_label)
                                                        .ghost()
                                                        .icon(IconName::Trash)
                                                        .icon_only()
                                                        .disabled(true)
                                                        .tooltip(remove_label)
                                                        .clicked()
                                                },
                                            )
                                        } else {
                                            ui.button(remove_label)
                                                .ghost()
                                                .icon(IconName::Trash)
                                                .icon_only()
                                                .tooltip(remove_label)
                                                .clicked()
                                        };
                                        if clicked && !busy {
                                            delete_id = Some(id.clone());
                                        }
                                    });
                            }
                        });
                    });
                }
                ui.row().w_fill().justify_end().gap(8).pt(6).children(|ui| {
                    if ui.button(tr(lang, "关闭", "Close")).outline().clicked() {
                        close = true;
                    }
                });
            },
        );
        self.dns_cache_ui.query = query;
        if dismissed || close {
            self.close_dns_cache();
            return;
        }
        if refresh {
            self.load_dns_cache(true);
        } else if let Some(id) = delete_id {
            self.delete_dns_cache_entry(&id);
        }
    }

    fn dns_export_dialog(&mut self, ui: &mut Ui<'_>) {
        const KEY: &str = "dns-export";
        if !self.dns_export_ui.open {
            return;
        }
        let lang = self.lang;
        let pending = self.dns_export_ui.pending;
        let mut format = self.dns_export_ui.format.clone();
        let mut scope = self.dns_export_ui.scope.clone();
        let mut path = self.dns_export_ui.path.clone();
        let error = self.dns_export_ui.error.clone();
        let page_info = dns_records_page_info(
            &self.dns_records_ui.snapshot,
            self.dns_records_ui.page,
            DNS_RECORDS_PAGE_SIZE,
            &self.dns_history_query,
            self.dns_history_type,
            self.dns_history_outcome,
        );
        let total = page_info.total;
        let filtered_count = if scope == "filtered" {
            page_info.filtered_total
        } else {
            total
        };
        let mut close = false;
        let mut submit = false;
        let format_label = tr(lang, "导出格式", "Export format");
        let scope_label = tr(lang, "导出范围", "Export scope");
        let filtered_label =
            tr(lang, "当前筛选", "Filtered").to_string() + " (" + &filtered_count.to_string() + ")";
        let all_label =
            tr(lang, "全部记录", "All records").to_string() + " (" + &total.to_string() + ")";
        let ((), dismissed) = wide_dialog(
            ui,
            KEY,
            tr(lang, "导出解析记录", "Export DNS history"),
            tr(lang, "关闭", "Close"),
            |ui| {
                ui.grid_cols(2).w_fill().gap(8).children(|ui| {
                    ui.column().gap(6).children(|ui| {
                        field_label(ui, format_label);
                        ui.segmented(&mut format)
                            .aria_label(format_label)
                            .children(|group| {
                                group.item("json".to_string(), "JSON");
                                group.item("csv".to_string(), "CSV");
                            });
                    });
                    ui.column().gap(6).children(|ui| {
                        field_label(ui, scope_label);
                        ui.segmented(&mut scope)
                            .w_fill()
                            .aria_label(scope_label)
                            .children(|group| {
                                group.item("filtered".to_string(), filtered_label.clone());
                                group.item("all".to_string(), all_label.clone());
                            });
                    });
                });
                ui.column().gap(4).w_fill().children(|ui| {
                    field_label(ui, tr(lang, "导出路径", "Export path"));
                    ui.text_input(&mut path)
                        .placeholder("dns-records.json")
                        .mono()
                        .clearable()
                        .aria_label(tr(lang, "导出文件路径", "Export file path"))
                        .w_fill();
                });
                ui.text(tr(
                    lang,
                    "单次最多导出 300 条记录；路径缺少扩展名时会按所选格式补全。",
                    "Exports up to 300 records at once; a missing extension follows the chosen format.",
                ))
                .text_sm()
                .muted()
                .selectable();
                if let Some(message) = error.clone() {
                    alert_error(
                        ui,
                        lang,
                        "导出解析记录失败",
                        "Failed to export DNS history",
                        &message,
                    );
                }
                ui.row().w_fill().justify_end().gap(8).pt(6).children(|ui| {
                    if ui
                        .button(tr(lang, "取消", "Cancel"))
                        .outline()
                        .disabled(pending)
                        .clicked()
                    {
                        close = true;
                    }
                    if ui
                        .button(tr(lang, "导出", "Export"))
                        .primary()
                        .icon(IconName::Download)
                        .loading(pending)
                        .disabled(pending || path.trim().is_empty())
                        .clicked()
                    {
                        submit = true;
                    }
                });
            },
        );
        if format != "json" && format != "csv" {
            format = "json".into();
        }
        if format != self.dns_export_ui.format {
            let updated = dns_export_path_with_format(&path, &format);
            if !updated.is_empty() {
                path = updated;
            }
        }
        self.dns_export_ui.format = format;
        self.dns_export_ui.scope = scope;
        self.dns_export_ui.path = path;
        if dismissed || close {
            self.close_dns_export();
            return;
        }
        if submit {
            self.start_dns_export();
        }
    }

    pub(crate) fn dns_save(&mut self) {
        if let Some(error) = self.dns_domain_rule_err.clone() {
            self.dns_ui.active_tab = DnsTab::DomainRules;
            self.toast_error(error);
            return;
        }
        if let Some(error) = self.dns_rewrite_err.clone() {
            self.dns_ui.active_tab = DnsTab::Rewrites;
            self.toast_error(error);
            return;
        }
        if let Err(error) = self.sync_settings_texts_to_draft() {
            self.dns_ui.active_tab = dns_tab_for_save_error(&error, self.settings_draft.as_ref());
            self.toast_error(error);
            return;
        }
        self.begin_settings_save();
    }

    pub(crate) fn page_dns(&mut self, ui: &mut Ui<'_>) {
        self.dns_test_dialog(ui);
        self.dns_cache_dialog(ui);
        self.dns_export_dialog(ui);
        let lang = self.lang;
        let page = self.page;
        let header_dirty = self
            .settings
            .as_ref()
            .map(|snapshot| self.settings_texts_dirty(snapshot))
            .unwrap_or(false);
        let cache_busy = self.dns_cache_busy;
        let mut header_actions: Vec<DnsAction> = Vec::new();
        page_header_with(ui, lang, page, |ui| {
            button_group(ui, |ui| {
                if ui
                    .button(tr(lang, "重新加载", "Reload"))
                    .ghost()
                    .icon(IconName::Refresh)
                    .clicked()
                {
                    header_actions.push(DnsAction::Reload);
                }
                let discard_clicked = if header_dirty {
                    ui.button(tr(lang, "放弃更改", "Discard changes"))
                        .ghost()
                        .icon(IconName::RotateCcw)
                        .clicked()
                } else {
                    ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                        ui.button(tr(lang, "放弃更改", "Discard changes"))
                            .ghost()
                            .icon(IconName::RotateCcw)
                            .disabled(true)
                            .clicked()
                    })
                };
                if discard_clicked {
                    ui.open_dialog("confirm-settings-discard");
                }
                if ui
                    .button(tr(lang, "保存设置", "Save settings"))
                    .primary()
                    .icon(IconName::Save)
                    .clicked()
                {
                    header_actions.push(DnsAction::Save);
                }
            });
        });
        let mut active_tab = self.dns_ui.active_tab;
        let dns_tabs: Vec<(DnsTab, String)> = DNS_TABS
            .iter()
            .map(|tab| (*tab, dns_tab_label(lang, *tab).to_string()))
            .collect();
        ui.row()
            .w_fill()
            .items_center()
            .justify_between()
            .gap(12)
            .flex_wrap()
            .children(|ui| {
                if ui.tabs(&mut active_tab, &dns_tabs).line().changed() {
                    let previous = self.dns_ui.active_tab;
                    self.dns_ui.active_tab = active_tab;
                    if active_tab == DnsTab::General && previous != DnsTab::General {
                        self.dns_status_on_page_enter();
                    }
                }
                button_group(ui, |ui| {
                    if ui
                        .button(tr(lang, "测试 DNS 解析", "Test DNS"))
                        .ghost()
                        .icon(IconName::Globe)
                        .clicked()
                    {
                        header_actions.push(DnsAction::OpenDnsTest);
                    }
                    if ui
                        .button(tr(lang, "查看缓存", "View cache"))
                        .ghost()
                        .icon(IconName::Search)
                        .clicked()
                    {
                        header_actions.push(DnsAction::OpenDnsCache);
                    }
                    let clear_cache_clicked = if cache_busy {
                        ui.button(tr(lang, "清除 DNS 缓存", "Clear DNS cache"))
                            .ghost()
                            .icon(IconName::Refresh)
                            .loading(true)
                            .clicked()
                    } else {
                        ui.button(tr(lang, "清除 DNS 缓存", "Clear DNS cache"))
                            .ghost()
                            .icon(IconName::Refresh)
                            .clicked()
                    };
                    if clear_cache_clicked {
                        header_actions.push(DnsAction::ClearDnsCache);
                    }
                });
            });
        let Some(snapshot) = self.settings.clone() else {
            if let Some(error) = self.settings_err.clone() {
                alert_error(
                    ui,
                    lang,
                    "DNS 设置读取失败",
                    "DNS settings failed to load",
                    &error,
                );
            } else {
                loading_row(ui, lang, self.animations_enabled());
            }
            if ui
                .button(tr(lang, "重新读取", "Retry"))
                .icon(IconName::Refresh)
                .clicked()
            {
                self.start_load(LoadKind::Settings);
            }
            return;
        };
        if let Some(error) = self.settings_err.clone() {
            alert_error(
                ui,
                lang,
                "DNS 设置读取失败",
                "DNS settings failed to load",
                &error,
            );
        }

        let mut draft = self
            .settings_draft
            .clone()
            .unwrap_or_else(|| snapshot.settings.clone());
        let mut actions: Vec<DnsAction> = header_actions;

        let restart_reason = self.dns_tun_restart_reason().map(str::to_string);
        if let Some(reason) = restart_reason {
            let engine_busy = self.engine_busy;
            let engine_connected = self.connected();
            notice(
                ui,
                Tone::Warning,
                None,
                dns_restart_reason_message(lang, &reason),
            );
            let mut restart_clicked = false;
            ui.row().w_fill().justify_end().gap(8).children(|ui| {
                if ui
                    .button(tr(lang, "重启 TUN", "Restart TUN"))
                    .outline()
                    .icon(IconName::RotateCcw)
                    .loading(engine_busy == Some(EngineBusy::Restart))
                    .disabled(engine_busy.is_some() || !engine_connected)
                    .tooltip(tr(
                        lang,
                        "重启引擎以应用新的 DNS 配置",
                        "Restart the engine to apply the new DNS settings",
                    ))
                    .aria_label(tr(lang, "重启 TUN", "Restart TUN"))
                    .clicked()
                {
                    restart_clicked = true;
                }
            });
            if restart_clicked {
                actions.push(DnsAction::RestartTun);
            }
        }

        match self.dns_ui.active_tab {
            DnsTab::General => {
                let mut dns_servers_text = self.dns_servers_text.clone();
                let mut doh_servers_text = self.doh_servers_text.clone();
                let mut dot_servers_text = self.dot_servers_text.clone();
                let mut dns_adapter_id_text = self.dns_adapter_id_text.clone();
                let mut dns_adapter_selection = dns_adapter_id_text.trim().to_string();
                let adapters = self.adapters.clone();
                let hide_virtual = self.hide_virtual_adapters_enabled();
                let visible_adapters = visible_adapters(&adapters, hide_virtual);
                let mut dns_policy = draft.dns_policy.clone();
                if !ALLOWED_DNS_POLICIES.contains(&dns_policy.as_str()) {
                    dns_policy = "auto".into();
                }
                let mut dns_mode = draft.dns_mode.clone();
                if dns_mode.is_empty() || !ALLOWED_DNS_MODES.contains(&dns_mode.as_str()) {
                    dns_mode = "fakeip".into();
                }
                let mut dns_egress_mode = draft.dns_egress_mode.clone();
                if !ALLOWED_EGRESS_MODES.contains(&dns_egress_mode.as_str()) {
                    dns_egress_mode = "auto".into();
                }
                let mut dns_server = draft.dns_server.clone();
                let mut local_doh_enabled = draft.local_doh_enabled;
                let mut local_doh_port_text = self.local_doh_port_text.clone();
                let local_doh_status = self.dns_status_ui.snapshot.local_doh.clone();
                let policy_options = select_options(&DNS_POLICY_OPTIONS, lang);
                let mode_options = select_options(&DNS_MODE_OPTIONS, lang);
                let egress_options = select_options(&DNS_EGRESS_OPTIONS, lang);
                let adapter_options =
                    dns_adapter_options(&visible_adapters, &dns_adapter_selection, lang);
                let engine_running = self
                    .engine
                    .as_ref()
                    .map(|engine| engine.phase.trim() == "running")
                    .unwrap_or(false);
                let engine_mode = self
                    .engine
                    .as_ref()
                    .filter(|_| engine_running)
                    .map(|engine| engine.mode.trim().to_string())
                    .filter(|mode| !mode.is_empty())
                    .unwrap_or_else(|| snapshot.settings.mode.trim().to_string());
                let summary = dns_saved_summary(
                    &snapshot.settings,
                    engine_running,
                    &engine_mode,
                    &self.adapters,
                );
                let (summary_headline, summary_tag) = dns_takeover_labels(lang, summary.state);

                section_header(ui, tr(lang, "DNS 接管概览", "DNS takeover overview"));
                group_surface(ui, |ui| {
                    let state_tone = match summary.state {
                        DnsTakeoverState::TunTakeover => Tone::Accent,
                        _ => Tone::Neutral,
                    };
                    ui.row()
                        .w_fill()
                        .items_center()
                        .gap(8)
                        .flex_wrap()
                        .children(|ui| {
                            ui.text(summary_headline).font_semibold().selectable();
                            tag_selectable(ui, summary_tag, state_tone);
                        });
                    let t = ui.theme();
                    ui.row().w_fill().items_start().gap(6).children(|ui| {
                ui.icon(IconName::Info)
                    .size(14)
                    .text_color(t.muted_foreground);
                ui.text(tr(
                    lang,
                    "TUN 模式下引擎会透明劫持 DNS 查询，不会修改网卡 DNS 设置。",
                    "In TUN mode the engine transparently hijacks DNS queries and never modifies NIC DNS settings.",
                ))
                .text_sm()
                .text_color(t.muted_foreground)
                .w_fill()
                .selectable();
            });
                    ui.row()
                        .w_fill()
                        .items_center()
                        .gap(6)
                        .flex_wrap()
                        .children(|ui| {
                            ui.text(tr(
                                lang,
                                "浏览器无法访问部分站点？",
                                "Some sites fail to open in your browser?",
                            ))
                            .text_sm()
                            .font_semibold()
                            .selectable();
                            info_tip(
                                ui,
                                tr(lang, "浏览器安全 DNS 帮助", "Browser Secure DNS help"),
                                browser_secure_dns_help(lang),
                            );
                        });
                    let default_label = if summary.default_server.is_empty() {
                        "—".to_string()
                    } else {
                        summary.default_server.clone()
                    };
                    let default_detail = if summary.servers.is_empty() {
                        default_label.clone()
                    } else {
                        format!(
                            "{}\n{}: {}",
                            default_label,
                            tr(lang, "服务器列表", "Server list"),
                            summary.servers
                        )
                    };
                    let doh = if summary.doh_servers.is_empty() {
                        "—".to_string()
                    } else {
                        summary.doh_servers.clone()
                    };
                    let dot = if summary.dot_servers.is_empty() {
                        "—".to_string()
                    } else {
                        summary.dot_servers.clone()
                    };
                    let policy_text = dns_policy_label(lang, &summary.policy);
                    let mode_text = dns_mode_label(&summary.dns_mode);
                    let egress_text = dns_egress_mode_label(lang, &summary.egress_mode);
                    let adapter_text = if summary.egress_adapter.is_empty() {
                        if summary.egress_mode == "adapter" {
                            tr(lang, "未指定", "Not specified").to_string()
                        } else {
                            "—".to_string()
                        }
                    } else {
                        summary.egress_adapter.clone()
                    };
                    let rule_count_text = match lang {
                        Lang::Zh => format!("{} 条", summary.domain_rule_count),
                        Lang::En => format!(
                            "{} {}",
                            summary.domain_rule_count,
                            if summary.domain_rule_count == 1 {
                                "rule"
                            } else {
                                "rules"
                            }
                        ),
                    };
                    ui.grid_cols(2).w_fill().gap(8).children(|ui| {
                        summary_cell(
                            ui,
                            tr(lang, "解析策略", "Resolution policy"),
                            &policy_text,
                            &policy_text,
                        );
                        summary_cell(ui, tr(lang, "DNS 模式", "DNS mode"), &mode_text, &mode_text);
                        summary_cell(
                            ui,
                            tr(lang, "默认上游", "Default upstream"),
                            &default_label,
                            &default_detail,
                        );
                        summary_cell(ui, tr(lang, "DoH 上游", "DoH upstream"), &doh, &doh);
                        summary_cell(ui, tr(lang, "DoT 上游", "DoT upstream"), &dot, &dot);
                        summary_cell(
                            ui,
                            tr(lang, "域名规则", "Domain rules"),
                            &rule_count_text,
                            &rule_count_text,
                        );
                        summary_cell(
                            ui,
                            tr(lang, "DNS 出口模式", "DNS egress mode"),
                            &egress_text,
                            &egress_text,
                        );
                        summary_cell(
                            ui,
                            tr(lang, "DNS 出口网卡", "DNS egress adapter"),
                            &adapter_text,
                            &adapter_text,
                        );
                    });
                });

                section_header(ui, tr(lang, "DNS 观测", "DNS observability"));
                let status_ui = self.dns_status_ui.clone();
                let status_connected = self.connected();
                let status_animations = self.animations_enabled();
                let recent_failures: Vec<(String, String, String)> = self
                    .dns_records_ui
                    .snapshot
                    .records
                    .iter()
                    .filter(|record| !record.success)
                    .take(3)
                    .map(|record| {
                        let time = format_dns_record_time(&record.timestamp, lang);
                        let domain = if record.domain.trim().is_empty() {
                            "—".to_string()
                        } else {
                            record.domain.trim().to_string()
                        };
                        let error = if record.error.trim().is_empty() {
                            tr(lang, "解析失败", "Resolution failed").to_string()
                        } else {
                            record.error.trim().to_string()
                        };
                        (time, domain, error)
                    })
                    .collect();
                let records_loading =
                    self.dns_records_ui.loading && !self.dns_records_ui.has_snapshot;
                group_surface(ui, |ui| {
                    let has_snapshot = status_ui.has_snapshot;
                    let snapshot = &status_ui.snapshot;
                    let phase = snapshot.phase.trim();
                    let resolver = snapshot.status.as_ref();
                    let has_error = !status_ui.error.is_empty();
                    let (state_label, state_tone) = dns_observability_state_label(
                        lang,
                        has_snapshot,
                        status_ui.loading,
                        has_error,
                        phase,
                    );
                    let refresh_label = tr(lang, "刷新", "Refresh");
                    let refresh_busy = status_ui.loading || status_ui.refreshing;
                    ui.row()
                        .w_fill()
                        .items_center()
                        .gap(8)
                        .flex_wrap()
                        .children(|ui| {
                            status_text(ui, state_tone, &state_label);
                            if has_snapshot && !snapshot.sampled_at.trim().is_empty() {
                                ui.text(format!(
                                    "{} {}",
                                    tr(lang, "采样时间", "Sampled"),
                                    format_dns_record_time(&snapshot.sampled_at, lang)
                                ))
                                .text_sm()
                                .muted()
                                .tabular_nums(true)
                                .selectable();
                            }
                            ui.spacer();
                            let refresh_clicked = ui
                                .button(refresh_label)
                                .ghost()
                                .icon(IconName::Refresh)
                                .icon_only()
                                .tooltip(refresh_label)
                                .aria_label(refresh_label)
                                .loading(refresh_busy)
                                .disabled(refresh_busy)
                                .clicked();
                            if refresh_clicked {
                                actions.push(DnsAction::RefreshObservability);
                            }
                        });
                    if has_error {
                        let retry_label = tr(lang, "重试", "Retry");
                        if alert_error_action(
                            ui,
                            lang,
                            "DNS 观测读取失败",
                            "DNS observability failed to load",
                            &status_ui.error,
                            retry_label,
                            refresh_busy,
                        ) {
                            actions.push(DnsAction::RefreshObservability);
                        }
                    }
                    if !status_connected && !has_snapshot {
                        notice(
                            ui,
                            Tone::Warning,
                            None,
                            tr(
                                lang,
                                "后端未连接，无法读取 DNS 观测。",
                                "Backend is not connected; DNS observability is unavailable.",
                            ),
                        );
                        return;
                    }
                    if status_ui.loading && !has_snapshot {
                        loading_row(ui, lang, status_animations);
                        return;
                    }
                    if !has_snapshot {
                        empty_state(
                            ui,
                            IconName::Info,
                            tr(lang, "暂无 DNS 观测数据", "No DNS observability data"),
                            tr(
                                lang,
                                "连接后端并启动引擎后显示解析统计。",
                                "Start the engine to collect resolver statistics.",
                            ),
                        );
                        return;
                    }
                    if let Some((tone, title, message)) =
                        dns_observability_phase_notice(lang, phase, resolver.is_some())
                    {
                        notice(ui, tone, Some(title), &message);
                    }
                    let dash = || "—".to_string();
                    let total_queries = resolver
                        .map(|status| status.queries.to_string())
                        .unwrap_or_else(dash);
                    let hit_rate = dns_cache_hit_rate_label(resolver);
                    let cache_entries = resolver
                        .map(|status| status.cache_entries.to_string())
                        .unwrap_or_else(dash);
                    let inflight = resolver
                        .map(|status| status.inflight.to_string())
                        .unwrap_or_else(dash);
                    let fallbacks = resolver
                        .map(|status| status.automatic_fallbacks.to_string())
                        .unwrap_or_else(dash);
                    let metric_columns = dns_observability_metric_columns(ui.available_width());
                    ui.grid_cols(metric_columns).w_fill().gap(8).children(|ui| {
                        stat_tile(ui, tr(lang, "总查询数", "Total queries"), total_queries);
                        stat_tile(ui, tr(lang, "缓存命中率", "Cache hit rate"), hit_rate);
                        stat_tile(ui, tr(lang, "缓存条目数", "Cache entries"), cache_entries);
                        stat_tile(ui, tr(lang, "进行中查询", "In-flight"), inflight);
                        stat_tile(
                            ui,
                            tr(lang, "自动回退次数", "Automatic fallbacks"),
                            fallbacks,
                        );
                    });
                    ui.grid_cols(3).w_fill().gap(8).children(|ui| {
                        dns_protocol_stat(
                            ui,
                            lang,
                            "DoH",
                            resolver.map(|status| (status.doh_successes, status.doh_failures)),
                        );
                        dns_protocol_stat(
                            ui,
                            lang,
                            "DoT",
                            resolver.map(|status| (status.dot_successes, status.dot_failures)),
                        );
                        dns_protocol_stat(
                            ui,
                            lang,
                            "Legacy (UDP/TCP)",
                            resolver
                                .map(|status| (status.legacy_successes, status.legacy_failures)),
                        );
                    });
                    let policy_text = dns_observability_policy_summary(lang, resolver);
                    let (doh_value, doh_detail) = resolver
                        .map(|status| dns_endpoints_summary(lang, &status.doh_endpoints, 443))
                        .unwrap_or_else(|| (dash(), dash()));
                    let (dot_value, dot_detail) = resolver
                        .map(|status| dns_endpoints_summary(lang, &status.dot_endpoints, 853))
                        .unwrap_or_else(|| (dash(), dash()));
                    let (legacy_value, legacy_detail) = resolver
                        .map(|status| dns_legacy_servers_summary(lang, &status.legacy_servers))
                        .unwrap_or_else(|| (dash(), dash()));
                    ui.grid_cols(2).w_fill().gap(8).children(|ui| {
                        summary_cell(
                            ui,
                            tr(lang, "当前策略与严格模式", "Policy & strict mode"),
                            &policy_text,
                            &policy_text,
                        );
                        summary_cell(
                            ui,
                            tr(lang, "DoH 上游端点", "DoH endpoints"),
                            &doh_value,
                            &doh_detail,
                        );
                        summary_cell(
                            ui,
                            tr(lang, "DoT 上游端点", "DoT endpoints"),
                            &dot_value,
                            &dot_detail,
                        );
                        summary_cell(
                            ui,
                            tr(lang, "Legacy 上游", "Legacy upstreams"),
                            &legacy_value,
                            &legacy_detail,
                        );
                    });
                    ui.row().w_fill().items_center().gap(8).children(|ui| {
                        ui.text(tr(lang, "最近失败", "Recent failures"))
                            .font_semibold()
                            .selectable();
                        ui.spacer();
                        if ui
                            .button(tr(lang, "查看解析记录", "View history"))
                            .ghost()
                            .clicked()
                        {
                            actions.push(DnsAction::OpenDnsHistory);
                        }
                    });
                    if records_loading {
                        loading_row(ui, lang, status_animations);
                    } else if recent_failures.is_empty() {
                        ui.text(tr(lang, "暂无失败记录", "No recent failures"))
                            .text_sm()
                            .muted()
                            .selectable();
                    } else {
                        for (time, domain, error) in recent_failures.iter() {
                            let row_tip = format!("{time} · {domain} · {error}");
                            let danger = ui.theme().danger;
                            ui.row().w_fill().items_center().gap(8).children(|ui| {
                                ui.text(time.clone())
                                    .text_sm()
                                    .muted()
                                    .tabular_nums(true)
                                    .truncate()
                                    .tooltip(row_tip.clone())
                                    .selectable();
                                ui.text(domain.clone())
                                    .text_sm()
                                    .mono()
                                    .w_fill()
                                    .truncate()
                                    .tooltip(domain.clone())
                                    .selectable();
                                ui.text(error.clone())
                                    .text_sm()
                                    .text_color(danger)
                                    .w(DNS_OBSERVABILITY_ERROR_WIDTH)
                                    .truncate()
                                    .tooltip(error.clone())
                                    .selectable();
                            });
                        }
                    }
                });

                group_surface(ui, |ui| {
                    ui.with_theme(form_control_theme(&ui.theme()), |ui| {
                    ui.grid_cols(2).w_fill().gap(10).children(|ui| {
                ui.column().gap(6).children(|ui| {
                    field_label(ui, tr(lang, "代理 DNS 模式", "Proxy DNS mode"));
                    if ui
                        .select(&mut dns_mode, &mode_options)
                        .tooltip(tr(
                            lang,
                            "切换后需重启 TUN 生效。FakeIP 返回虚拟 IP 并由映射还原域名；Redir-Host 返回真实 IP，靠嗅探匹配域名，无法嗅探域名的连接仅按 IP 匹配。",
                            "Restart TUN after switching. FakeIP returns virtual IPs mapped back to domains; Redir-Host returns real IPs and matches domains by sniffing, so connections that cannot be sniffed match by IP only.",
                        ))
                        .w_fill()
                        .changed()
                    {}
                });
                ui.column().gap(6).children(|ui| {
                    field_label(ui, tr(lang, "解析策略", "Resolution policy"));
                    if ui
                        .select(&mut dns_policy, &policy_options)
                        .w_fill()
                        .changed()
                    {}
                });
                ui.column().gap(6).children(|ui| {
                    field_label(
                        ui,
                        tr(
                            lang,
                            "默认 DNS（列表为空时生效）",
                            "Default DNS (when list is empty)",
                        ),
                    );
                    ui.text_input(&mut dns_server)
                        .placeholder("1.1.1.1")
                        .mono()
                        .clearable()
                        .w_fill();
                });
                ui.column().gap(6).children(|ui| {
                    field_label(
                        ui,
                        tr(
                            lang,
                            "DNS 服务器列表（逗号分隔）",
                            "DNS server list (comma separated)",
                        ),
                    );
                    ui.text_input(&mut dns_servers_text)
                        .placeholder("1.1.1.1, 8.8.8.8")
                        .mono()
                        .clearable()
                        .w_fill();
                });
                ui.column().gap(6).children(|ui| {
                    field_label(
                        ui,
                        tr(
                            lang,
                            "DoH 服务器列表（HTTPS，逗号分隔）",
                            "DoH servers (HTTPS, comma separated)",
                        ),
                    );
                    ui.text_input(&mut doh_servers_text)
                        .placeholder("https://dns.google/dns-query")
                        .mono()
                        .clearable()
                        .tooltip(tr(
                            lang,
                            "自定义 DoH 策略至少需要一个 HTTPS 地址。",
                            "Custom DoH needs at least one HTTPS URL.",
                        ))
                        .w_fill();
                });
                ui.column().gap(6).children(|ui| {
                    field_label(
                        ui,
                        tr(
                            lang,
                            "DoT 服务器列表（tls://，逗号分隔）",
                            "DoT servers (tls://, comma separated)",
                        ),
                    );
                    ui.text_input(&mut dot_servers_text)
                        .placeholder("tls://dns.google")
                        .mono()
                        .clearable()
                        .tooltip(tr(
                            lang,
                            "DoT 策略至少需要一个 tls:// 地址。",
                            "DoT needs at least one tls:// server.",
                        ))
                        .w_fill();
                });
                ui.column().gap(6).children(|ui| {
                    field_label(ui, tr(lang, "DNS 出口模式", "DNS egress mode"));
                    if ui
                        .select(&mut dns_egress_mode, &egress_options)
                        .w_fill()
                        .changed()
                    {}
                });
                ui.column().gap(6).children(|ui| {
                    field_label(ui, tr(lang, "DNS 出口网卡", "DNS egress adapter"));
                    if ui
                        .select(&mut dns_adapter_selection, &adapter_options)
                        .tooltip(tr(
                            lang,
                            "指定网卡出口时选择网卡；不指定时使用默认出口。",
                            "Select an adapter for adapter egress; leave unset to use the default egress.",
                        ))
                        .w_fill()
                        .changed()
                    {
                        dns_adapter_id_text = dns_adapter_selection.clone();
                    }
                });
            });
                    });
                });

                section_header(ui, tr(lang, "本地 DoH", "Local DoH"));
                let mut open_consent = false;
                group_surface(ui, |ui| {
                    ui.with_theme(form_control_theme(&ui.theme()), |ui| {
                        ui.row()
                            .w_fill()
                            .items_center()
                            .gap(10)
                            .flex_wrap()
                            .children(|ui| {
                                let mut toggle = local_doh_enabled;
                                if ui
                                    .switch(
                                        &mut toggle,
                                        tr(lang, "启动本地 DoH", "Start local DoH"),
                                    )
                                    .tooltip(tr(
                                        lang,
                                        "仅在本机 127.0.0.1 上提供 HTTPS DoH 服务；需要在 Chrome 中手动配置安全 DNS 并信任本地 CA 证书。不会自动写入 Chrome 策略或系统证书存储。",
                                        "Serves HTTPS DoH on 127.0.0.1 only; configure Chrome Secure DNS and trust the local CA certificate manually. Never writes Chrome policies or the Windows certificate store automatically.",
                                    ))
                                    .changed()
                                {
                                    if toggle && !local_doh_enabled {
                                        open_consent = true;
                                    } else {
                                        local_doh_enabled = toggle;
                                    }
                                }
                            });
                        let port_hint = local_doh_port_text
                            .trim()
                            .parse::<u16>()
                            .ok()
                            .filter(|port| (1..=65534).contains(port))
                            .unwrap_or(20853);
                        ui.row()
                            .w_fill()
                            .items_end()
                            .gap(10)
                            .flex_wrap()
                            .children(|ui| {
                                ui.column().gap(6).children(|ui| {
                                    field_label(
                                        ui,
                                        tr(
                                            lang,
                                            "本地 DoH 端口 (1-65534)",
                                            "Local DoH port (1-65534)",
                                        ),
                                    );
                                    ui.text_input(&mut local_doh_port_text)
                                        .placeholder("20853")
                                        .mono()
                                        .clearable()
                                        .tooltip(tr(
                                            lang,
                                            "仅监听 127.0.0.1，不能与 SOCKS5 或 HTTP 端口相同。引擎运行中修改端口会热切换本地 DoH 监听；关闭开关会关闭监听并移除生成的证书。",
                                            "Listens on 127.0.0.1 only and must differ from SOCKS5 and HTTP ports. Changing the port while the engine runs hot-switches the local DoH listener; turning it off closes the listener and removes generated certificates.",
                                        ))
                                        .w(180.0);
                                });
                                ui.column().w_fill().gap(4).children(|ui| {
                                    let (state_label, detail, tone) = local_doh_status_view(
                                        lang,
                                        local_doh_status.as_ref(),
                                        local_doh_enabled,
                                        port_hint,
                                    );
                                    ui.row()
                                        .w_fill()
                                        .items_center()
                                        .gap(8)
                                        .flex_wrap()
                                        .children(|ui| {
                                            status_text(ui, tone, &state_label);
                                        });
                                    if !detail.is_empty() {
                                        ui.text(detail)
                                            .text_sm()
                                            .muted()
                                            .mono()
                                            .selectable();
                                    }
                                    if let Some(ca_path) = local_doh_status
                                        .as_ref()
                                        .map(|status| status.ca_cert_path.trim())
                                        .filter(|path| !path.is_empty())
                                    {
                                        ui.text(format!(
                                            "{}: {}",
                                            tr(lang, "本地 CA 证书", "Local CA certificate"),
                                            ca_path
                                        ))
                                        .text_sm()
                                        .muted()
                                        .mono()
                                        .selectable();
                                    }
                                });
                            });
                        ui.text(local_doh_manual_setup_help(lang, port_hint))
                            .text_sm()
                            .muted()
                            .selectable();
                    });
                    if let Some(status) = local_doh_status.as_ref() {
                        if !status.error.trim().is_empty() {
                            alert_error(
                                ui,
                                lang,
                                "本地 DoH 运行失败",
                                "Local DoH failed",
                                status.error.trim(),
                            );
                        }
                    }
                });

                if open_consent {
                    self.dns_ui.local_doh_consent_open = true;
                    ui.open_dialog("local-doh-consent");
                }
                if self.dns_ui.local_doh_consent_open {
                    let port = local_doh_port_text.trim();
                    let port = if port.is_empty() { "20853" } else { port };
                    let confirmed = ui.with_theme(dialog_theme(&ui.theme()), |ui| {
                        ui.alert_dialog(
                            "local-doh-consent",
                            tr(lang, "启动本地 DoH？", "Start local DoH?"),
                        )
                        .description(local_doh_consent_description(lang, port))
                        .confirm(tr(lang, "启动", "Start"))
                        .cancel(tr(lang, "取消", "Cancel"))
                        .confirmed()
                    });
                    if confirmed {
                        local_doh_enabled = true;
                        self.dns_ui.local_doh_consent_open = false;
                    } else if ui.dialog_dismissed("local-doh-consent") {
                        self.dns_ui.local_doh_consent_open = false;
                    }
                }

                draft.dns_mode = dns_mode;
                draft.dns_policy = dns_policy;
                draft.dns_egress_mode = dns_egress_mode;
                draft.dns_server = dns_server;
                draft.local_doh_enabled = local_doh_enabled;
                self.dns_servers_text = dns_servers_text;
                self.doh_servers_text = doh_servers_text;
                self.dot_servers_text = dot_servers_text;
                self.dns_adapter_id_text = dns_adapter_id_text;
                self.local_doh_port_text = local_doh_port_text;
            }
            DnsTab::DomainRules => {
                let mut domain_rules = draft.dns_domain_rules.clone();
                let mut domain_rule_domain = self.dns_domain_rule_domain.clone();
                let mut domain_rule_server = self.dns_domain_rule_server.clone();
                let mut domain_rule_family =
                    normalize_dns_domain_address_family(&self.dns_domain_rule_address_family)
                        .unwrap_or_else(|_| "auto".into());
                let mut domain_rule_err = self.dns_domain_rule_err.clone();
                let mut remove_domain_rule: Option<usize> = None;
                let address_family_options = select_options(&DNS_ADDRESS_FAMILY_OPTIONS, lang);

                section_header(ui, tr(lang, "域名指定 DNS", "Domain-specific DNS"));
                group_surface(ui, |ui| {
                    ui.row()
                .w_fill()
                .items_center()
                .gap(8)
                .flex_wrap()
                .children(|ui| {
                    ui.text(tr(lang, "规则列表", "Rule list"))
                        .font_semibold()
                        .selectable();
                    info_tip(
                        ui,
                        tr(lang, "匹配顺序", "Match order"),
                        tr(
                            lang,
                            "示例：example.com 匹配自身及子域名；*.example.com 或 .cn 仅匹配子域名；单标签按后缀处理。更具体的域名优先，同长度按添加顺序；未命中域名使用上方 DNS 策略。可为规则选择地址族策略；非自动地址族可留空上游以使用全局 DNS 上游。上游支持 IP、tcp://、tls://、https://；其中 https:// DoH 也支持域名（如 https://dns.google/dns-query）。修改在 Redir-Host 模式保存后热更新即时生效；FakeIP 模式需重启 TUN 生效；解析策略为关闭或系统 DNS 时仅影响内部解析。",
                            "Example: example.com matches itself and subdomains; *.example.com or .cn matches subdomains only; a single label is treated as a suffix. More specific domains match first, ties keep input order; unmatched domains use the DNS policy above. Each rule can pick an address-family policy; non-Auto families may leave the upstream blank to use global DNS upstreams. Upstreams accept IP literals via IP, tcp://, tls:// or https://; https:// DoH also accepts domain hostnames (for example https://dns.google/dns-query). Changes apply live after saving in Redir-Host mode; in FakeIP mode restart TUN to apply them; with DNS policy Off or System these rules only affect internal resolution.",
                        ),
                    );
                });
                    for index in 0..domain_rules.len() {
                        let domain = domain_rules[index].domain.clone();
                        let server = domain_rules[index].server.clone();
                        let rule_family = normalize_dns_domain_address_family(
                            &domain_rules[index].address_family,
                        )
                        .unwrap_or_else(|_| "auto".into());
                        let mut family_value = rule_family;
                        ui.row().w_fill().items_center().gap(8).children(|ui| {
                            ui.text(domain.clone())
                                .mono()
                                .text_sm()
                                .w_fill()
                                .truncate()
                                .tooltip(domain.clone())
                                .selectable();
                            ui.text("→").text_sm().muted().selectable();
                            if server.is_empty() {
                                ui.text(tr(lang, "默认上游", "Default upstream"))
                                    .text_sm()
                                    .muted()
                                    .w_fill()
                                    .truncate()
                                    .tooltip(tr(
                                        lang,
                                        "上游留空：按全局 DNS 上游解析。",
                                        "Blank upstream: resolve through global DNS upstreams.",
                                    ))
                                    .selectable();
                            } else {
                                ui.text(server.clone())
                                    .mono()
                                    .text_sm()
                                    .w_fill()
                                    .truncate()
                                    .tooltip(server.clone())
                                    .selectable();
                            }
                            if ui
                                .select(&mut family_value, &address_family_options)
                                .aria_label(tr(lang, "地址族策略", "Address-family policy"))
                                .tooltip(dns_address_family_help(lang))
                                .w(132.0)
                                .changed()
                            {
                                match parse_dns_domain_rule_upstream(&server, &family_value) {
                                    Ok(server) => {
                                        if let Some(rule) = domain_rules.get_mut(index) {
                                            rule.address_family = family_value;
                                            rule.server = server;
                                        }
                                        domain_rule_err = None;
                                    }
                                    Err(key) => {
                                        domain_rule_err =
                                            Some(domain_rule_error_label(lang, key).to_string());
                                    }
                                }
                            }
                            if ui
                                .button(tr(lang, "删除", "Remove"))
                                .ghost()
                                .icon(IconName::Trash)
                                .icon_only()
                                .tooltip(tr(lang, "删除规则", "Remove rule"))
                                .clicked()
                            {
                                remove_domain_rule = Some(index);
                            }
                        });
                    }
                    if let Some(index) = remove_domain_rule.take() {
                        if index < domain_rules.len() {
                            domain_rules.remove(index);
                            domain_rule_err = None;
                        }
                    }
                    form_row(ui, |ui| {
                        let domain_changed = ui
                            .text_input(&mut domain_rule_domain)
                            .placeholder("example.com")
                            .mono()
                            .clearable()
                            .aria_label(tr(lang, "域名或后缀", "Domain or suffix"))
                            .w(220.0)
                            .changed();
                        let server_changed = ui
                            .text_input(&mut domain_rule_server)
                            .placeholder(tr(
                                lang,
                                "1.1.1.1 / tls://1.1.1.1（非自动地址族可留空）",
                                "1.1.1.1 / tls://1.1.1.1 (optional for non-Auto)",
                            ))
                            .mono()
                            .clearable()
                            .aria_label(tr(lang, "DNS 服务器", "DNS server"))
                            .w_fill()
                            .changed();
                        let family_changed = ui
                            .select(&mut domain_rule_family, &address_family_options)
                            .aria_label(tr(lang, "地址族策略", "Address-family policy"))
                            .tooltip(dns_address_family_help(lang))
                            .w(132.0)
                            .changed();
                        let add_clicked = ui
                            .button(tr(lang, "添加", "Add"))
                            .icon(IconName::Plus)
                            .clicked();
                        if add_clicked {
                            match build_dns_domain_rule(
                                &domain_rule_domain,
                                &domain_rule_server,
                                &domain_rule_family,
                            ) {
                                Err(key) => {
                                    domain_rule_err =
                                        Some(domain_rule_error_label(lang, key).to_string());
                                }
                                Ok(rule) => {
                                    let mut next = domain_rules.clone();
                                    next.push(rule);
                                    match normalize_dns_domain_rules(&next) {
                                        Ok(normalized) => {
                                            domain_rules = normalized;
                                            domain_rule_domain.clear();
                                            domain_rule_server.clear();
                                            domain_rule_family = "auto".into();
                                            domain_rule_err = None;
                                        }
                                        Err(_) => {
                                            domain_rule_err = Some(
                                                tr(
                                                    lang,
                                                    "最多 64 条规则",
                                                    "At most 64 rules are allowed",
                                                )
                                                .to_string(),
                                            );
                                        }
                                    }
                                }
                            }
                        } else if domain_changed || server_changed || family_changed {
                            domain_rule_err = None;
                        }
                    });
                    if let Some(error) = domain_rule_err.clone() {
                        let danger = ui.theme().danger;
                        ui.text(error).text_sm().text_color(danger).selectable();
                    }
                });
                draft.dns_domain_rules = domain_rules;
                self.dns_domain_rule_domain = domain_rule_domain;
                self.dns_domain_rule_server = domain_rule_server;
                self.dns_domain_rule_address_family = domain_rule_family;
                self.dns_domain_rule_err = domain_rule_err;
            }
            DnsTab::Rewrites => {
                let mut rewrite_pattern = self.dns_rewrite_pattern.clone();
                let mut rewrite_targets_input = self.dns_rewrite_targets.clone();
                let mut rewrite_err = self.dns_rewrite_err.clone();
                let mut rules: Vec<DnsRewriteRule> =
                    if draft.dns_rewrites.is_empty() && !draft.dns_hosts.is_empty() {
                        dns_rewrites_from_legacy_hosts(&draft.dns_hosts)
                    } else {
                        match normalize_dns_rewrites(&draft.dns_rewrites) {
                            Ok(normalized) => normalized,
                            Err(_) => draft.dns_rewrites.clone(),
                        }
                    };
                let mut rule_target_inputs = self.dns_rewrite_rule_target_inputs.clone();
                rule_target_inputs.resize(rules.len(), String::new());
                let dns_policy = draft.dns_policy.trim().to_ascii_lowercase();
                let dns_mode = draft.dns_mode.trim().to_ascii_lowercase();
                enum RewriteEdit {
                    Toggle(usize, bool),
                    RemoveRule(usize),
                    RemoveTarget(usize, usize),
                    AddTargets(usize, Vec<String>),
                }
                let mut rewrite_edits: Vec<RewriteEdit> = Vec::new();

                section_header(
                    ui,
                    tr(
                        lang,
                        "DNS 重写 / 自动 Hosts",
                        "DNS rewrites / automatic Hosts",
                    ),
                );
                group_surface(ui, |ui| {
                    ui.row()
                .w_fill()
                .items_center()
                .gap(8)
                .flex_wrap()
                .children(|ui| {
                    ui.text(tr(lang, "重写规则", "Rewrite rules"))
                        .font_semibold()
                        .selectable();
                    info_tip(
                        ui,
                        tr(lang, "DNS 重写规则说明", "DNS rewrite rule help"),
                        tr(
                            lang,
                            "规则按域名模式匹配：精确规则优先于通配规则；通配规则中后缀更长的优先；长度相同时按添加顺序取第一条。仅返回最具体的一条启用规则的全部目标：A 查询返回 IPv4 目标，AAAA 查询返回 IPv6 目标，缺少对应地址族时返回空结果（NODATA）而不会回落到缓存或上游。严格地址族策略会阻断另一地址族并过滤目标；命中会写入解析记录（来源 Hosts），不写入 DNS 缓存。系统 DNS 策略不经过引擎解析，不会应用重写规则。修改在 Redir-Host 模式保存后热更新即时生效；FakeIP 模式需重启 TUN 生效。",
                            "Patterns match from most specific to least: exact rules win over wildcards, longer wildcard suffixes win over shorter ones, and equal-length wildcards keep add order; only the single most-specific enabled rule's full target list is used. A lookups return IPv4 targets and AAAA returns IPv6 targets; a missing family returns no data (NODATA) without falling back to cache or upstreams. Strict address-family policies block the other family and filter targets; hits are recorded in history with the Hosts source and are never cached. The System DNS policy bypasses engine resolution and does not apply rewrites. Changes apply live after saving in Redir-Host mode; in FakeIP mode restart TUN to apply them.",
                        ),
                    );
                    if !rules.is_empty() {
                        let enabled_count = rules.iter().filter(|rule| rule.enabled).count();
                        let count_label = match lang {
                            Lang::Zh => {
                                format!(
                                    "{} 条规则（{} 条启用）",
                                    rules.len(),
                                    enabled_count
                                )
                            }
                            Lang::En => {
                                format!(
                                    "{} {} ({} enabled)",
                                    rules.len(),
                                    if rules.len() == 1 { "rule" } else { "rules" },
                                    enabled_count
                                )
                            }
                        };
                        ui.text(count_label).text_sm().muted().selectable();
                    }
                });
                    if dns_policy == "system" {
                        notice(
                    ui,
                    Tone::Warning,
                    None,
                    tr(
                        lang,
                        "当前 DNS 策略为系统 DNS：查询不经过引擎解析，重写规则不会生效。",
                        "The System DNS policy bypasses engine resolution, so rewrite rules do not apply.",
                    ),
                );
                    }
                    if rules.is_empty() {
                        ui.text(tr(
                    lang,
                    "尚未配置重写规则；旧版 Hosts 映射会自动显示为精确规则。",
                    "No rewrite rules yet; legacy Hosts mappings are shown automatically as exact rules.",
                ))
                .text_sm()
                .muted()
                .selectable();
                    }
                    for (index, rule) in rules.iter().enumerate() {
                        let pattern = rule.pattern.clone();
                        let wildcard =
                            matches!(normalize_dns_rewrite_pattern(&pattern), Ok((_, true, _)));
                        let mode = if wildcard { "wildcard" } else { "exact" };
                        let mode_label = dns_rewrite_mode_label(lang, mode);
                        let mut enabled = rule.enabled;
                        let toggle_tip = if enabled {
                            tr(lang, "点击停用该规则", "Click to disable this rule")
                        } else {
                            tr(lang, "点击启用该规则", "Click to enable this rule")
                        };
                        ui.column().w_fill().gap(6).py(4).children(|ui| {
                    ui.row()
                        .w_fill()
                        .items_center()
                        .gap(8)
                        .flex_wrap()
                        .children(|ui| {
                            if ui
                                .switch(&mut enabled, "")
                                .aria_label(format!(
                                    "{} {}",
                                    tr(lang, "启用重写规则", "Enable rewrite rule"),
                                    pattern
                                ))
                                .tooltip(toggle_tip)
                                .changed()
                            {
                                rewrite_edits.push(RewriteEdit::Toggle(index, enabled));
                            }
                            ui.text(pattern.clone())
                                .mono()
                                .text_sm()
                                .font_medium()
                                .truncate()
                                .tooltip(pattern.clone())
                                .selectable();
                            tag_selectable(
                                ui,
                                &mode_label,
                                if wildcard {
                                    Tone::Accent
                                } else {
                                    Tone::Neutral
                                },
                            );
                            ui.spacer();
                            if ui
                                .button(tr(lang, "删除", "Remove"))
                                .ghost()
                                .icon(IconName::Trash)
                                .icon_only()
                                .tooltip(tr(lang, "删除重写规则", "Remove rewrite rule"))
                                .aria_label(format!(
                                    "{} {}",
                                    tr(lang, "删除重写规则", "Remove rewrite rule"),
                                    pattern
                                ))
                                .clicked()
                            {
                                rewrite_edits.push(RewriteEdit::RemoveRule(index));
                            }
                        });
                    ui.row()
                        .w_fill()
                        .items_center()
                        .gap(6)
                        .flex_wrap()
                        .children(|ui| {
                            for (target_index, target) in rule.targets.iter().enumerate() {
                                let chip_bg = ui.theme().muted;
                                ui.row()
                                    .items_center()
                                    .gap(2)
                                    .pl(8)
                                    .pr(2)
                                    .py(2)
                                    .rounded_full()
                                    .bg(chip_bg)
                                    .children(|ui| {
                                        ui.text(target.clone())
                                            .mono()
                                            .text_sm()
                                            .selectable();
                                        if ui
                                            .button("")
                                            .ghost()
                                            .icon(IconName::Close)
                                            .icon_only()
                                            .tooltip(format!(
                                                "{} {}",
                                                tr(lang, "移除目标", "Remove target"),
                                                target
                                            ))
                                            .aria_label(format!(
                                                "{} {} ({})",
                                                tr(lang, "移除目标", "Remove target"),
                                                target,
                                                pattern
                                            ))
                                            .clicked()
                                        {
                                            rewrite_edits.push(RewriteEdit::RemoveTarget(
                                                index,
                                                target_index,
                                            ));
                                        }
                                    });
                            }
                            let mut target_input = rule_target_inputs[index].clone();
                            let changed = ui
                                .text_input(&mut target_input)
                                .placeholder(tr(lang, "添加 IPv4 / IPv6", "Add IPv4 / IPv6"))
                                .mono()
                                .clearable()
                                .aria_label(format!(
                                    "{} {}",
                                    tr(lang, "添加目标 IP", "Add target IP"),
                                    pattern
                                ))
                                .tooltip(tr(
                                    lang,
                                    "输入一个或多个 IPv4/IPv6 地址，以逗号或空格分隔；每条规则至少保留一个目标。",
                                    "Enter one or more IPv4/IPv6 addresses separated by commas or spaces; each rule keeps at least one target.",
                                ))
                                .w(200.0)
                                .changed();
                            if changed {
                                rule_target_inputs[index] = target_input;
                            }
                            if ui
                                .button(tr(lang, "添加", "Add"))
                                .ghost()
                                .icon(IconName::Plus)
                                .clicked()
                            {
                                match parse_dns_rewrite_targets_input(&rule_target_inputs[index]) {
                                    Err(error) => {
                                        rewrite_err = Some(format!(
                                            "{}: {}",
                                            pattern,
                                            dns_rewrite_error_label(lang, &error)
                                        ));
                                    }
                                    Ok(parsed) => {
                                        let duplicate = parsed
                                            .iter()
                                            .find(|target| rule.targets.contains(target))
                                            .cloned();
                                        if let Some(target) = duplicate {
                                            let error = DnsRewriteError::DuplicateTarget(target);
                                            rewrite_err = Some(format!(
                                                "{}: {}",
                                                pattern,
                                                dns_rewrite_error_label(lang, &error)
                                            ));
                                        } else {
                                            let mut merged = rule.targets.clone();
                                            merged.extend(parsed);
                                            match normalize_dns_rewrite_targets(&merged) {
                                                Ok(normalized) => {
                                                    rewrite_edits.push(RewriteEdit::AddTargets(
                                                        index, normalized,
                                                    ));
                                                    rule_target_inputs[index].clear();
                                                    rewrite_err = None;
                                                }
                                                Err(error) => {
                                                    rewrite_err = Some(format!(
                                                        "{}: {}",
                                                        pattern,
                                                        dns_rewrite_error_label(lang, &error)
                                                    ));
                                                }
                                            }
                                        }
                                    }
                                }
                            } else if changed {
                                rewrite_err = None;
                            }
                        });
                });
                        if index + 1 < rules.len() {
                            ui.separator();
                        }
                    }
                    for edit in rewrite_edits.drain(..) {
                        match edit {
                            RewriteEdit::Toggle(index, enabled) => {
                                if let Some(rule) = rules.get_mut(index) {
                                    rule.enabled = enabled;
                                    rewrite_err = None;
                                }
                            }
                            RewriteEdit::RemoveRule(index) => {
                                if index < rules.len() {
                                    rules.remove(index);
                                    if index < rule_target_inputs.len() {
                                        rule_target_inputs.remove(index);
                                    }
                                    rewrite_err = None;
                                }
                            }
                            RewriteEdit::RemoveTarget(index, target_index) => {
                                if let Some(rule) = rules.get_mut(index) {
                                    if rule.targets.len() <= 1 {
                                        rewrite_err = Some(format!(
                                            "{}: {}",
                                            rule.pattern,
                                            dns_rewrite_error_label(
                                                lang,
                                                &DnsRewriteError::EmptyTargets
                                            )
                                        ));
                                    } else if target_index < rule.targets.len() {
                                        rule.targets.remove(target_index);
                                        rewrite_err = None;
                                    }
                                }
                            }
                            RewriteEdit::AddTargets(index, targets) => {
                                if let Some(rule) = rules.get_mut(index) {
                                    rule.targets = targets;
                                    rewrite_err = None;
                                }
                            }
                        }
                    }
                    if let Ok(normalized) = normalize_dns_rewrites(&rules) {
                        rules = normalized;
                    }
                    rule_target_inputs.resize(rules.len(), String::new());
                    ui.separator();
                    form_row(ui, |ui| {
                        let pattern_changed = ui
                        .text_input(&mut rewrite_pattern)
                        .placeholder("example.com / *.example.com")
                        .mono()
                        .clearable()
                        .aria_label(tr(lang, "重写域名模式", "Rewrite domain pattern"))
                        .tooltip(tr(
                            lang,
                            "精确域名仅匹配自身；*.example.com 匹配任意层级子域名但不含根域名；.example.com 会规范为 *.example.com。",
                            "Exact domains match only themselves; *.example.com matches subdomains at any depth but not the apex; .example.com is normalized to *.example.com.",
                        ))
                        .w(260.0)
                        .changed();
                        let targets_changed = ui
                        .text_input(&mut rewrite_targets_input)
                        .placeholder("203.0.113.10, 2001:db8::10")
                        .mono()
                        .clearable()
                        .aria_label(tr(lang, "重写目标 IP", "Rewrite target IPs"))
                        .tooltip(tr(
                            lang,
                            "支持多个 IPv4/IPv6 地址，以逗号或空格分隔；A 查询返回 IPv4 目标，AAAA 查询返回 IPv6 目标。",
                            "Supports multiple IPv4/IPv6 addresses separated by commas or spaces; A lookups return IPv4 targets and AAAA lookups return IPv6 targets.",
                        ))
                        .w_fill()
                        .changed();
                        if ui
                            .button(tr(lang, "添加", "Add"))
                            .icon(IconName::Plus)
                            .clicked()
                        {
                            match normalize_dns_rewrite_pattern(&rewrite_pattern) {
                                Err(error) => {
                                    rewrite_err = Some(dns_rewrite_error_label(lang, &error));
                                }
                                Ok((_, _, canonical)) => {
                                    if rules.len() >= MAX_DNS_REWRITES {
                                        rewrite_err = Some(dns_rewrite_error_label(
                                            lang,
                                            &DnsRewriteError::Limit,
                                        ));
                                    } else if rules.iter().any(|rule| {
                                        matches!(
                                            normalize_dns_rewrite_pattern(&rule.pattern),
                                            Ok((_, _, existing)) if existing == canonical
                                        )
                                    }) {
                                        rewrite_err = Some(dns_rewrite_error_label(
                                            lang,
                                            &DnsRewriteError::Duplicate(canonical),
                                        ));
                                    } else {
                                        match parse_dns_rewrite_targets_input(
                                            &rewrite_targets_input,
                                        ) {
                                            Err(error) => {
                                                rewrite_err =
                                                    Some(dns_rewrite_error_label(lang, &error));
                                            }
                                            Ok(targets) => {
                                                let mut next = rules.clone();
                                                next.push(DnsRewriteRule {
                                                    pattern: canonical,
                                                    targets,
                                                    enabled: true,
                                                });
                                                match normalize_dns_rewrites(&next) {
                                                    Ok(normalized) => {
                                                        rules = normalized;
                                                        rule_target_inputs.push(String::new());
                                                        rewrite_pattern.clear();
                                                        rewrite_targets_input.clear();
                                                        rewrite_err = None;
                                                    }
                                                    Err(error) => {
                                                        rewrite_err = Some(
                                                            dns_rewrite_error_label(lang, &error),
                                                        );
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        } else if pattern_changed || targets_changed {
                            rewrite_err = None;
                        }
                    });
                    if let Some(error) = rewrite_err.clone() {
                        let danger = ui.theme().danger;
                        ui.text(error).text_sm().text_color(danger).selectable();
                    }
                    if dns_mode == "fakeip" {
                        status_text(
                            ui,
                            Tone::Warning,
                            tr(
                                lang,
                                "FakeIP 模式下需重启 TUN 生效",
                                "Restart TUN to apply in FakeIP mode",
                            ),
                        );
                    } else {
                        status_text(
                            ui,
                            Tone::Success,
                            tr(lang, "保存后热更新即时生效", "Applies live after saving"),
                        );
                    }
                });
                draft.dns_rewrites = rules;
                draft.dns_hosts = project_dns_hosts_from_rewrites(&draft.dns_rewrites);
                self.dns_rewrite_pattern = rewrite_pattern;
                self.dns_rewrite_targets = rewrite_targets_input;
                self.dns_rewrite_err = rewrite_err;
                self.dns_rewrite_rule_target_inputs = rule_target_inputs;
            }
            DnsTab::History => {
                let mut history_query = self.dns_history_query.clone();
                let mut history_type = self.dns_history_type;
                let mut history_outcome = self.dns_history_outcome;
                let history_page = self.dns_records_ui.page;
                let records_snapshot = self.dns_records_ui.snapshot.clone();
                let records_has_snapshot = self.dns_records_ui.has_snapshot;
                let records_loading = self.dns_records_ui.loading;
                let records_refreshing = self.dns_records_ui.refreshing;
                let records_clearing = self.dns_records_ui.clearing;
                let records_load_error = self.dns_records_ui.load_error.clone();
                let records_clear_error = self.dns_records_ui.clear_error.clone();
                let mut page_request: Option<usize> = None;

                section_header(ui, tr(lang, "解析记录", "DNS resolution history"));
                group_surface(ui, |ui| {
                    let page_info = dns_records_page_info(
                        &records_snapshot,
                        history_page,
                        DNS_RECORDS_PAGE_SIZE,
                        &history_query,
                        history_type,
                        history_outcome,
                    );
                    let total_count = page_info.total;
                    let filtered_count = page_info.filtered_total;
                    let filtered_records =
                        if records_snapshot.records.is_empty() || filtered_count == 0 {
                            Vec::new()
                        } else {
                            let matched = filter_dns_records(
                                &records_snapshot.records,
                                &history_query,
                                history_type,
                                history_outcome,
                            );
                            if page_info.server_paged {
                                matched
                            } else {
                                matched
                                    .into_iter()
                                    .skip(page_info.start)
                                    .take(DNS_RECORDS_PAGE_SIZE)
                                    .collect()
                            }
                        };
                    let record_count = filtered_records.len();
                    let count_label = match lang {
                        Lang::Zh => format!("{total_count} 条记录"),
                        Lang::En => format!(
                            "{total_count} {}",
                            if total_count == 1 {
                                "record"
                            } else {
                                "records"
                            }
                        ),
                    };
                    ui.row()
                .w_fill()
                .items_center()
                .gap(8)
                .flex_wrap()
                .children(|ui| {
                    ui.text(tr(lang, "最近解析", "Recent lookups"))
                        .font_semibold()
                        .selectable();
                    info_tip(
                        ui,
                        tr(lang, "解析记录说明", "Resolution history details"),
                        tr(
                            lang,
                            "仅保留最近 300 条解析记录；缓存命中保留原始 DNS 来源。悬停任意记录可查看完整域名、服务器、路径、策略、网卡与错误详情。",
                            "Keeps the latest 300 lookups; cache hits keep the original DNS source. Hover any row for the full domain, server, path, policy, adapter and error details.",
                        ),
                    );
                    if records_has_snapshot {
                        ui.text(count_label).text_sm().muted().selectable();
                        if records_snapshot.phase != "running" {
                            tag_selectable(
                                ui,
                                tr(lang, "引擎未运行", "Engine stopped"),
                                Tone::Neutral,
                            );
                        }
                    }
                    ui.spacer();
                    let refresh_clicked = if records_refreshing || records_clearing {
                        ui.button(tr(lang, "刷新", "Refresh"))
                            .ghost()
                            .icon(IconName::Refresh)
                            .loading(records_refreshing)
                            .disabled(true)
                            .clicked()
                    } else {
                        ui.button(tr(lang, "刷新", "Refresh"))
                            .ghost()
                            .icon(IconName::Refresh)
                            .clicked()
                    };
                    if refresh_clicked {
                        actions.push(DnsAction::RefreshRecords);
                    }
                    let clear_disabled = records_clearing || total_count == 0;
                    let clear_clicked = if clear_disabled {
                        ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                            ui.button(tr(lang, "清空记录", "Clear records"))
                                .ghost()
                                .icon(IconName::Trash)
                                .loading(records_clearing)
                                .disabled(true)
                                .clicked()
                        })
                    } else {
                        ui.button(tr(lang, "清空记录", "Clear records"))
                            .ghost()
                            .icon(IconName::Trash)
                            .loading(records_clearing)
                            .clicked()
                    };
                    if clear_clicked {
                        actions.push(DnsAction::ClearRecords);
                    }
                    let export_disabled = total_count == 0;
                    let export_clicked = if export_disabled {
                        ui.with_theme(disabled_button_theme(&ui.theme()), |ui| {
                            ui.button(tr(lang, "导出记录", "Export records"))
                                .ghost()
                                .icon(IconName::Download)
                                .disabled(true)
                                .clicked()
                        })
                    } else {
                        ui.button(tr(lang, "导出记录", "Export records"))
                            .ghost()
                            .icon(IconName::Download)
                            .clicked()
                    };
                    if export_clicked && !export_disabled {
                        actions.push(DnsAction::OpenDnsExport);
                    }
                });
                    if let Some(error) = records_clear_error.clone() {
                        alert_error(
                            ui,
                            lang,
                            "清空解析记录失败",
                            "Failed to clear DNS records",
                            &error,
                        );
                    }
                    if !records_load_error.is_empty() {
                        if records_has_snapshot {
                            notice(
                        ui,
                        Tone::Warning,
                        Some(tr(
                            lang,
                            "无法刷新解析记录；下方保留最近一次成功结果。",
                            "Unable to refresh resolution history; showing the last successful sample.",
                        )),
                        &records_load_error,
                    );
                        } else {
                            alert_error(
                                ui,
                                lang,
                                "解析记录读取失败",
                                "DNS resolution history failed to load",
                                &records_load_error,
                            );
                        }
                    }
                    if total_count > 0 {
                        ui.row()
                            .w_fill()
                            .items_center()
                            .gap(8)
                            .flex_wrap()
                            .children(|ui| {
                                ui.text_input(&mut history_query)
                                    .placeholder(tr(lang, "按域名筛选", "Filter by domain"))
                                    .aria_label(tr(
                                        lang,
                                        "按域名筛选解析记录",
                                        "Filter history by domain",
                                    ))
                                    .icon(IconName::Search)
                                    .clearable()
                                    .w(220.0);
                                ui.segmented(&mut history_type)
                                    .aria_label(tr(lang, "记录类型", "Record type"))
                                    .children(|group| {
                                        for filter in DNS_RECORD_TYPE_FILTERS {
                                            group.item(
                                                filter,
                                                dns_record_type_filter_label(lang, filter),
                                            );
                                        }
                                    });
                                ui.segmented(&mut history_outcome)
                                    .aria_label(tr(lang, "解析结果", "Outcome"))
                                    .children(|group| {
                                        for filter in DNS_OUTCOME_FILTERS {
                                            group.item(
                                                filter,
                                                dns_outcome_filter_label(lang, filter),
                                            );
                                        }
                                    });
                            });
                    }
                    if !records_has_snapshot && records_loading {
                        ui.row().w_fill().items_center().gap(8).p(8).children(|ui| {
                            loading_spinner(ui, self.animations_enabled());
                            ui.text(tr(lang, "正在读取解析记录…", "Loading resolution history…"))
                                .text_sm()
                                .muted()
                                .selectable();
                        });
                    } else if total_count == 0 {
                        if records_load_error.is_empty() {
                            let stopped =
                                records_has_snapshot && records_snapshot.phase != "running";
                            let title = if stopped {
                                tr(lang, "引擎未运行", "Engine is not running")
                            } else {
                                tr(lang, "暂无解析记录", "No resolution history yet")
                            };
                            let description = if stopped {
                                tr(
                            lang,
                            "启动引擎并通过代理访问域名后，这里会显示每次解析实际使用的 DNS 协议与服务器。",
                            "Start the engine and visit domains through the proxy; each lookup will show the DNS protocol and server actually used.",
                        )
                            } else {
                                tr(
                            lang,
                            "通过代理访问域名后，这里会显示解析结果、DNS 来源与耗时。",
                            "Visit domains through the proxy to see resolved IPs, DNS sources and latency here.",
                        )
                            };
                            empty_state(ui, IconName::Globe, title, description);
                        }
                    } else if filtered_count == 0 {
                        empty_state(
                            ui,
                            IconName::Search,
                            tr(lang, "没有匹配的解析记录", "No matching history"),
                            tr(
                                lang,
                                "调整域名关键词、记录类型或结果筛选条件。",
                                "Adjust the domain keyword, record type or outcome filter.",
                            ),
                        );
                    } else if record_count == 0 {
                        ui.row().w_fill().items_center().gap(8).p(8).children(|ui| {
                            loading_spinner(ui, self.animations_enabled());
                            ui.text(tr(lang, "正在读取解析记录…", "Loading resolution history…"))
                                .text_sm()
                                .muted()
                                .selectable();
                        });
                    } else {
                        ui.row()
                            .w_fill()
                            .items_center()
                            .gap(10)
                            .px(8)
                            .pt(4)
                            .pb(2)
                            .children(|ui| {
                                ui.column().w(86.0).children(|ui| {
                                    ui.text(tr(lang, "时间", "Time"))
                                        .text_sm()
                                        .muted()
                                        .selectable();
                                });
                                ui.column().w_fill().children(|ui| {
                                    ui.text(tr(lang, "域名", "Domain"))
                                        .text_sm()
                                        .muted()
                                        .selectable();
                                });
                                ui.column().w_fill().children(|ui| {
                                    ui.text(tr(lang, "解析结果", "Resolved IPs"))
                                        .text_sm()
                                        .muted()
                                        .selectable();
                                });
                                ui.column().w(240.0).children(|ui| {
                                    ui.text(tr(lang, "DNS 来源", "DNS source"))
                                        .text_sm()
                                        .muted()
                                        .selectable();
                                });
                                ui.column().w(110.0).children(|ui| {
                                    ui.text(tr(lang, "耗时/状态", "Latency / status"))
                                        .text_sm()
                                        .muted()
                                        .selectable();
                                });
                            });
                        for record in &filtered_records {
                            dns_record_row(ui, lang, record);
                        }
                        if total_count > 0 && filtered_count > 0 {
                            let mut page_bound = history_page;
                            pager_row(
                                ui,
                                lang,
                                &mut page_bound,
                                page_info.pages,
                                Some((
                                    page_info.start + 1,
                                    page_info.end,
                                    page_info.filtered_total,
                                )),
                            );
                            if page_bound != history_page {
                                page_request = Some(page_bound);
                            }
                        }
                    }
                });
                let filters_changed = history_query != self.dns_history_query
                    || history_type != self.dns_history_type
                    || history_outcome != self.dns_history_outcome;
                self.dns_history_query = history_query;
                self.dns_history_type = history_type;
                self.dns_history_outcome = history_outcome;
                if filters_changed {
                    self.dns_records_filters_changed();
                } else if let Some(page) = page_request {
                    self.dns_records_set_page(page);
                }
            }
        }

        if ui.with_theme(dialog_theme(&ui.theme()), |ui| {
            ui.alert_dialog(
                "confirm-settings-discard",
                tr(
                    lang,
                    "放弃未保存的 DNS 设置更改？",
                    "Discard unsaved DNS settings changes?",
                ),
            )
            .description(tr(
                lang,
                "所有未保存的 DNS 设置改动都会恢复为已保存的值。",
                "All unsaved DNS preference changes return to the saved values.",
            ))
            .confirm(tr(lang, "放弃更改", "Discard"))
            .cancel(tr(lang, "取消", "Cancel"))
            .danger()
            .confirmed()
        }) {
            actions.push(DnsAction::Discard);
        }

        self.settings_draft = Some(draft);

        for action in actions {
            match action {
                DnsAction::Save => self.dns_save(),
                DnsAction::Reload => {
                    self.settings_draft = Some(snapshot.settings.clone());
                    self.sync_texts_from_draft();
                    self.start_load(LoadKind::Settings);
                }
                DnsAction::Discard => {
                    self.settings_draft = Some(snapshot.settings.clone());
                    self.sync_texts_from_draft();
                    self.info_toast("已放弃未保存的更改", "Unsaved changes discarded");
                }
                DnsAction::RestartTun => {
                    if self.connected() {
                        self.start_op(OpTag::EngineRestart);
                    }
                }
                DnsAction::ClearDnsCache => {
                    if self.connected() {
                        self.dns_cache_busy = true;
                        self.start_op(OpTag::DnsClearCache);
                    }
                }
                DnsAction::OpenDnsCache => self.open_dns_cache(),
                DnsAction::OpenDnsExport => self.open_dns_export(),
                DnsAction::OpenDnsTest => self.dns_test_ui.open = true,
                DnsAction::RefreshRecords => self.load_dns_records(true),
                DnsAction::ClearRecords => self.clear_dns_records(),
                DnsAction::RefreshObservability => self.load_dns_status(true),
                DnsAction::OpenDnsHistory => {
                    self.dns_ui.active_tab = DnsTab::History;
                }
            }
        }
    }
}
