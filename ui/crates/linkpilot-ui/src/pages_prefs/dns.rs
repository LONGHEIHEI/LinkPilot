//! Resolver page state, actions and renderer.

// ---------------------------------------------------------------------------
// DNS page
// ---------------------------------------------------------------------------

use cpui::{IconName, Tone, Ui};
use linkpilot_ipc::{DNSRecord, DnsDomainRule};

use crate::design::*;
use crate::pages::{alert_error, field_label, loading_row};
use crate::util::*;
use crate::{LoadKind, OpTag, UiApp};
use linkpilot_ipc::DNSTestResolveResult;

use super::validation::{
    dns_adapter_options, domain_rule_error_label, normalize_dns_domain_pattern,
    normalize_dns_domain_rules, parse_dns_domain_rule_server, select_options, ALLOWED_DNS_MODES,
    ALLOWED_DNS_POLICIES, ALLOWED_EGRESS_MODES, DNS_EGRESS_OPTIONS, DNS_MODE_OPTIONS,
    DNS_POLICY_OPTIONS,
};

enum DnsAction {
    Save,
    Reload,
    Discard,
    ClearDnsCache,
    DnsTestResolve,
    RefreshRecords,
    ClearRecords,
}

fn dns_summary_cell(ui: &mut Ui<'_>, label: &str, value: &str, detail: &str) {
    ui.column().gap(2).w_fill().children(|ui| {
        ui.text(label.to_string()).text_sm().muted();
        ui.text(value.to_string())
            .font_medium()
            .truncate()
            .tooltip(detail.to_string());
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
    ui.row()
        .w_fill()
        .items_center()
        .gap(8)
        .flex_wrap()
        .children(|ui| {
            ui.text(domain.to_string()).font_semibold().truncate();
            if !record_type.is_empty() {
                tag(ui, record_type, Tone::Neutral);
            }
            if result.success {
                tag(ui, tr(lang, "解析成功", "Resolved"), Tone::Success);
                tag(
                    ui,
                    if result.cached {
                        tr(lang, "缓存命中", "Cache hit")
                    } else {
                        tr(lang, "实时解析", "Fresh lookup")
                    },
                    Tone::Neutral,
                );
            } else {
                tag(ui, tr(lang, "解析失败", "Resolution failed"), Tone::Danger);
            }
            tag(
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
                .tabular_nums(true);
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
    let ips = dns_test_resolved_ips(result);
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
    ui.grid_cols(2).w_fill().gap(8).children(|ui| {
        dns_summary_cell(ui, tr(lang, "解析结果", "Resolved IPs"), &ips, &ips);
        dns_summary_cell(
            ui,
            tr(lang, "DNS 来源", "DNS source"),
            &source_value,
            &source_value,
        );
        dns_summary_cell(ui, tr(lang, "解析策略", "Policy"), &policy, &policy);
        dns_summary_cell(
            ui,
            tr(lang, "出口网卡", "Egress adapter"),
            &adapter,
            &adapter,
        );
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
    let ip_secondary = if !record.success && !error.is_empty() {
        error.clone()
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
        .rounded(8.0)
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
    pub(crate) fn page_dns(&mut self, ui: &mut Ui<'_>) {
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
                    .button(tr(lang, "保存设置", "Save settings"))
                    .primary()
                    .icon(IconName::Save)
                    .clicked()
                {
                    header_actions.push(DnsAction::Save);
                }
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
                loading_row(ui, lang);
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
        let mut dns_servers_text = self.dns_servers_text.clone();
        let mut doh_servers_text = self.doh_servers_text.clone();
        let mut dot_servers_text = self.dot_servers_text.clone();
        let mut dns_adapter_id_text = self.dns_adapter_id_text.clone();
        let mut dns_adapter_selection = dns_adapter_id_text.trim().to_string();
        let adapters = self.adapters.clone();
        let mut domain_rule_domain = self.dns_domain_rule_domain.clone();
        let mut domain_rule_server = self.dns_domain_rule_server.clone();
        let mut domain_rule_err = self.dns_domain_rule_err.clone();
        let mut remove_domain_rule: Option<usize> = None;
        let mut actions: Vec<DnsAction> = header_actions;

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
        let mut domain_rules = draft.dns_domain_rules.clone();
        let records_snapshot = self.dns_records_ui.snapshot.clone();
        let records_has_snapshot = self.dns_records_ui.has_snapshot;
        let records_loading = self.dns_records_ui.loading;
        let records_refreshing = self.dns_records_ui.refreshing;
        let records_clearing = self.dns_records_ui.clearing;
        let records_load_error = self.dns_records_ui.load_error.clone();
        let records_clear_error = self.dns_records_ui.clear_error.clone();
        let policy_options = select_options(&DNS_POLICY_OPTIONS, lang);
        let mode_options = select_options(&DNS_MODE_OPTIONS, lang);
        let egress_options = select_options(&DNS_EGRESS_OPTIONS, lang);
        let adapter_options = dns_adapter_options(&adapters, &dns_adapter_selection, lang);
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
        let mut test_domain = self.dns_test_ui.domain.clone();
        let test_loading = self.dns_test_ui.loading;
        let test_result = self.dns_test_ui.result.clone();
        let test_error = self.dns_test_ui.error.clone();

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
                    ui.text(summary_headline).font_semibold();
                    tag(ui, summary_tag, state_tone);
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
                .w_fill();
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
                dns_summary_cell(
                    ui,
                    tr(lang, "解析策略", "Resolution policy"),
                    &policy_text,
                    &policy_text,
                );
                dns_summary_cell(ui, tr(lang, "DNS 模式", "DNS mode"), &mode_text, &mode_text);
                dns_summary_cell(
                    ui,
                    tr(lang, "默认上游", "Default upstream"),
                    &default_label,
                    &default_detail,
                );
                dns_summary_cell(ui, tr(lang, "DoH 上游", "DoH upstream"), &doh, &doh);
                dns_summary_cell(ui, tr(lang, "DoT 上游", "DoT upstream"), &dot, &dot);
                dns_summary_cell(
                    ui,
                    tr(lang, "域名规则", "Domain rules"),
                    &rule_count_text,
                    &rule_count_text,
                );
                dns_summary_cell(
                    ui,
                    tr(lang, "DNS 出口模式", "DNS egress mode"),
                    &egress_text,
                    &egress_text,
                );
                dns_summary_cell(
                    ui,
                    tr(lang, "DNS 出口网卡", "DNS egress adapter"),
                    &adapter_text,
                    &adapter_text,
                );
            });
        });

        section_header(ui, tr(lang, "测试 DNS 解析", "Test DNS resolution"));
        group_surface(ui, |ui| {
            ui.row()
                .w_fill()
                .items_end()
                .gap(8)
                .flex_wrap()
                .children(|ui| {
                    ui.column().w_fill().min_w(220.0).gap(4).children(|ui| {
                        field_label(ui, tr(lang, "域名", "Domain"));
                        ui.text_input(&mut test_domain)
                            .placeholder("example.com")
                            .mono()
                            .clearable()
                            .aria_label(tr(lang, "要测试解析的域名", "Domain to resolve"))
                            .w_fill();
                    });
                    let clicked = if test_loading {
                        ui.button(tr(lang, "测试解析", "Test resolution"))
                            .primary()
                            .icon(IconName::Search)
                            .loading(true)
                            .clicked()
                    } else {
                        ui.button(tr(lang, "测试解析", "Test resolution"))
                            .primary()
                            .icon(IconName::Search)
                            .clicked()
                    };
                    if clicked {
                        actions.push(DnsAction::DnsTestResolve);
                    }
                });
            if let Some(result) = test_result.as_ref() {
                dns_test_result_view(ui, lang, result);
            }
            if !test_error.is_empty() {
                alert_error(
                    ui,
                    lang,
                    "测试 DNS 解析失败",
                    "DNS resolution test failed",
                    &test_error,
                );
            }
            if test_result.is_none() && test_error.is_empty() && !test_loading {
                ui.text(tr(
                    lang,
                    "使用与代理流量相同的策略、上游、域名规则和出口网卡解析。",
                    "Resolves with the same policy, upstreams, domain rules and egress adapter as proxy traffic.",
                ))
                .text_sm()
                .muted();
            }
        });

        group_surface(ui, |ui| {
            ui.grid_cols(2).w_fill().gap(10).children(|ui| {
                ui.column().gap(4).children(|ui| {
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
                ui.column().gap(4).children(|ui| {
                    field_label(ui, tr(lang, "解析策略", "Resolution policy"));
                    if ui
                        .select(&mut dns_policy, &policy_options)
                        .w_fill()
                        .changed()
                    {}
                });
                ui.column().gap(4).children(|ui| {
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
                ui.column().gap(4).children(|ui| {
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
                ui.column().gap(4).children(|ui| {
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
                ui.column().gap(4).children(|ui| {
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
                ui.column().gap(4).children(|ui| {
                    field_label(ui, tr(lang, "DNS 出口模式", "DNS egress mode"));
                    if ui
                        .select(&mut dns_egress_mode, &egress_options)
                        .w_fill()
                        .changed()
                    {}
                });
                ui.column().gap(4).children(|ui| {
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

        section_header(ui, tr(lang, "域名指定 DNS", "Domain-specific DNS"));
        group_surface(ui, |ui| {
            ui.row()
                .w_fill()
                .items_center()
                .gap(8)
                .flex_wrap()
                .children(|ui| {
                    ui.text(tr(lang, "规则列表", "Rule list")).font_semibold();
                    info_tip(
                        ui,
                        tr(lang, "匹配顺序", "Match order"),
                        tr(
                            lang,
                            "示例：example.com 匹配自身及子域名；*.example.com 或 .cn 仅匹配子域名；单标签按后缀处理。更具体的域名优先，同长度按添加顺序；未命中域名使用上方 DNS 策略。上游支持 IP、tcp://、tls://、https://；其中 https:// DoH 也支持域名（如 https://dns.google/dns-query）。修改后需重启 TUN 生效；解析策略为关闭或系统 DNS 时仅影响内部解析。",
                            "Example: example.com matches itself and subdomains; *.example.com or .cn matches subdomains only; a single label is treated as a suffix. More specific domains match first, ties keep input order; unmatched domains use the DNS policy above. Upstreams accept IP literals via IP, tcp://, tls:// or https://; https:// DoH also accepts domain hostnames (for example https://dns.google/dns-query). Restart TUN after changes; with DNS policy Off or System these rules only affect internal resolution.",
                        ),
                    );
                });
            for (index, rule) in domain_rules.iter().enumerate() {
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    ui.text(rule.domain.clone())
                        .mono()
                        .text_sm()
                        .w_fill()
                        .truncate()
                        .tooltip(rule.domain.clone());
                    ui.text("→").text_sm().muted();
                    ui.text(rule.server.clone())
                        .mono()
                        .text_sm()
                        .w_fill()
                        .truncate()
                        .tooltip(rule.server.clone());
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
            ui.row()
                .w_fill()
                .items_center()
                .gap(8)
                .flex_wrap()
                .children(|ui| {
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
                        .placeholder("1.1.1.1 / tls://1.1.1.1 / https://dns.google/dns-query")
                        .mono()
                        .clearable()
                        .aria_label(tr(lang, "DNS 服务器", "DNS server"))
                        .w_fill()
                        .changed();
                    let add_clicked = ui
                        .button(tr(lang, "添加", "Add"))
                        .icon(IconName::Plus)
                        .clicked();
                    if add_clicked {
                        match (
                            normalize_dns_domain_pattern(&domain_rule_domain),
                            parse_dns_domain_rule_server(&domain_rule_server),
                        ) {
                            (Err(key), _) | (_, Err(key)) => {
                                domain_rule_err =
                                    Some(domain_rule_error_label(lang, key).to_string());
                            }
                            (Ok((_, _, canonical)), Ok(server)) => {
                                let mut next = domain_rules.clone();
                                next.push(DnsDomainRule {
                                    domain: canonical,
                                    server,
                                });
                                match normalize_dns_domain_rules(&next) {
                                    Ok(normalized) => {
                                        domain_rules = normalized;
                                        domain_rule_domain.clear();
                                        domain_rule_server.clear();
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
                    } else if domain_changed || server_changed {
                        domain_rule_err = None;
                    }
                });
            if let Some(error) = domain_rule_err.clone() {
                let danger = ui.theme().danger;
                ui.text(error).text_sm().text_color(danger);
            }
        });

        section_header(ui, tr(lang, "解析记录", "DNS resolution history"));
        group_surface(ui, |ui| {
            let record_count = records_snapshot.records.len();
            let count_label = match lang {
                Lang::Zh => format!("{record_count} 条记录"),
                Lang::En => format!(
                    "{record_count} {}",
                    if record_count == 1 {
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
                    ui.text(tr(lang, "最近解析", "Recent lookups")).font_semibold();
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
                        ui.text(count_label).text_sm().muted();
                        if records_snapshot.phase != "running" {
                            tag(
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
                    let clear_disabled = records_clearing || record_count == 0;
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
            if !records_has_snapshot && records_loading {
                ui.row().w_fill().items_center().gap(8).p(8).children(|ui| {
                    ui.spinner();
                    ui.text(tr(lang, "正在读取解析记录…", "Loading resolution history…"))
                        .text_sm()
                        .muted();
                });
            } else if record_count == 0 {
                if records_load_error.is_empty() {
                    let stopped = records_has_snapshot && records_snapshot.phase != "running";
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
                            ui.text(tr(lang, "时间", "Time")).text_sm().muted();
                        });
                        ui.column().w_fill().children(|ui| {
                            ui.text(tr(lang, "域名", "Domain")).text_sm().muted();
                        });
                        ui.column().w_fill().children(|ui| {
                            ui.text(tr(lang, "解析结果", "Resolved IPs"))
                                .text_sm()
                                .muted();
                        });
                        ui.column().w(240.0).children(|ui| {
                            ui.text(tr(lang, "DNS 来源", "DNS source"))
                                .text_sm()
                                .muted();
                        });
                        ui.column().w(110.0).children(|ui| {
                            ui.text(tr(lang, "耗时/状态", "Latency / status"))
                                .text_sm()
                                .muted();
                        });
                    });
                for record in &records_snapshot.records {
                    dns_record_row(ui, lang, record);
                }
            }
        });

        draft.dns_mode = dns_mode;
        draft.dns_policy = dns_policy;
        draft.dns_egress_mode = dns_egress_mode;
        draft.dns_server = dns_server;
        draft.dns_domain_rules = domain_rules;

        if ui
            .alert_dialog(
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
        {
            actions.push(DnsAction::Discard);
        }

        self.settings_draft = Some(draft);
        self.dns_servers_text = dns_servers_text;
        self.doh_servers_text = doh_servers_text;
        self.dot_servers_text = dot_servers_text;
        self.dns_adapter_id_text = dns_adapter_id_text;
        self.dns_domain_rule_domain = domain_rule_domain;
        self.dns_domain_rule_server = domain_rule_server;
        self.dns_domain_rule_err = domain_rule_err;
        self.dns_test_ui.domain = test_domain;

        for action in actions {
            match action {
                DnsAction::Save => self.begin_settings_save(),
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
                DnsAction::ClearDnsCache => {
                    if self.connected() {
                        self.dns_cache_busy = true;
                        self.start_op(OpTag::DnsClearCache);
                    }
                }
                DnsAction::DnsTestResolve => self.start_dns_test_resolve(),
                DnsAction::RefreshRecords => self.load_dns_records(true),
                DnsAction::ClearRecords => self.clear_dns_records(),
            }
        }
    }
}
