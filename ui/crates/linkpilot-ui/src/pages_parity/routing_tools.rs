//! Read-only routing analysis, diff and simulation panel.

use cpui::{IconName, TableColumn, Tone, Ui};
use linkpilot_ipc::{
    Outbound, RoutingAnalyzeResult, RoutingConflict, RoutingDiffResult, RoutingSimulateResult,
};

use super::routing_dialogs::routing_test_match_result_view;
use crate::design::*;
use crate::util::*;
use crate::UiApp;

fn conflict_severity_tone(severity: &str) -> Tone {
    match severity {
        "error" => Tone::Danger,
        "warning" => Tone::Warning,
        _ => Tone::Neutral,
    }
}

fn diff_status_tone(status: &str) -> Tone {
    match status {
        "added" => Tone::Success,
        "removed" => Tone::Danger,
        "modified" => Tone::Warning,
        _ => Tone::Neutral,
    }
}

fn simulation_outcome_tone(outcome: &str) -> Tone {
    match outcome {
        "matched" => Tone::Success,
        "blocked_by_higher_rule_set" | "carved_out_by_manual_rule" | "blocked_by_earlier_rule" => {
            Tone::Warning
        }
        "default" => Tone::Accent,
        _ => Tone::Neutral,
    }
}

fn rule_set_status_tone(status: &str) -> Tone {
    match status {
        "active" => Tone::Success,
        "disabled" => Tone::Neutral,
        _ => Tone::Warning,
    }
}

fn join_changes(lang: Lang, changes: &[String]) -> String {
    let labels: Vec<String> = changes
        .iter()
        .map(|key| routing_diff_change_label(lang, key))
        .collect();
    match lang {
        Lang::Zh => labels.join("、"),
        Lang::En => labels.join(", "),
    }
}

fn routing_conflicts_table(ui: &mut Ui<'_>, lang: Lang, conflicts: &[RoutingConflict]) {
    let columns = [
        TableColumn::new(tr(lang, "级别", "Severity")).w(84.0),
        TableColumn::new(tr(lang, "类型", "Type")).w(120.0),
        TableColumn::new(tr(lang, "涉及规则", "Rules")).w_fill(),
        TableColumn::new(tr(lang, "建议", "Resolution")).w(190.0),
    ];
    let height = (conflicts.len() as f32 * 38.0 + 40.0).clamp(100.0, 320.0);
    ui.table(&columns, conflicts.len())
        .row_height(38.0)
        .h(height)
        .show(|row, index| {
            let conflict = &conflicts[index];
            let severity = routing_conflict_severity_label(lang, &conflict.severity);
            row.cell(|ui| {
                status_text(ui, conflict_severity_tone(&conflict.severity), &severity);
            });
            let kind = routing_conflict_kind_label(lang, &conflict.kind);
            let code = routing_conflict_code_label(lang, &conflict.code);
            row.cell(|ui| {
                ui.text(kind).truncate().tooltip(code).selectable();
            });
            let subject = routing_conflict_subject_label(lang, conflict);
            row.cell(|ui| {
                ui.text(truncate_chars(&subject, 140))
                    .truncate()
                    .tooltip(subject)
                    .selectable();
            });
            let resolution = routing_conflict_resolution_label(lang, &conflict.resolution);
            row.cell(|ui| {
                ui.text(truncate_chars(&resolution, 120))
                    .truncate()
                    .tooltip(resolution)
                    .selectable();
            });
        });
}

fn routing_diff_changes_table(
    ui: &mut Ui<'_>,
    lang: Lang,
    diff: &RoutingDiffResult,
    outbounds: &[Outbound],
) {
    let columns = [
        TableColumn::new(tr(lang, "状态", "Status")).w(84.0),
        TableColumn::new(tr(lang, "规则", "Rule")).w_fill(),
        TableColumn::new(tr(lang, "变更", "Changes")).w(160.0),
        TableColumn::new(tr(lang, "位置", "Position")).w(96.0),
    ];
    let rows = &diff.rules;
    let height = (rows.len() as f32 * 42.0 + 40.0).clamp(100.0, 320.0);
    ui.table(&columns, rows.len())
        .row_height(42.0)
        .h(height)
        .show(|row, index| {
            let change = &rows[index];
            let status = routing_diff_status_label(lang, &change.status);
            row.cell(|ui| {
                tag_selectable(ui, &status, diff_status_tone(&change.status));
            });
            let rule_text = match (&change.before, &change.after) {
                (Some(before), Some(after)) => format!(
                    "{} → {}",
                    routing_rule_summary_label(lang, before, outbounds),
                    routing_rule_summary_label(lang, after, outbounds)
                ),
                (Some(before), None) => routing_rule_summary_label(lang, before, outbounds),
                (None, Some(after)) => routing_rule_summary_label(lang, after, outbounds),
                (None, None) => "—".to_string(),
            };
            row.cell(|ui| {
                ui.text(truncate_chars(&rule_text, 140))
                    .truncate()
                    .tooltip(rule_text)
                    .selectable();
            });
            let changes = if change.changes.is_empty() {
                "—".to_string()
            } else {
                join_changes(lang, &change.changes)
            };
            row.cell(|ui| {
                ui.text(changes).truncate().selectable();
            });
            let position = routing_diff_position_label(change.before_index, change.after_index);
            row.text(position).mono().selectable();
        });
}

impl UiApp {
    pub(super) fn routing_tools_panel(&mut self, ui: &mut Ui<'_>) {
        let lang = self.lang;
        let animate = self.animations_enabled();
        let outbounds = self.routing_ui.outbounds.clone();
        let mut open = self.routing_tools_ui.open;
        let analyze_loading = self.routing_tools_ui.analyze_loading;
        let analyze = self.routing_tools_ui.analyze.clone();
        let analyze_error = self.routing_tools_ui.analyze_error.clone();
        let diff_loading = self.routing_tools_ui.diff_loading;
        let diff = self.routing_tools_ui.diff.clone();
        let diff_error = self.routing_tools_ui.diff_error.clone();
        let sim_loading = self.routing_tools_ui.sim_loading;
        let sim = self.routing_tools_ui.sim.clone();
        let sim_error = self.routing_tools_ui.sim_error.clone();
        let mut sim_domain = self.routing_tools_ui.sim_domain.clone();
        let mut sim_ip = self.routing_tools_ui.sim_ip.clone();
        let mut sim_process = self.routing_tools_ui.sim_process.clone();
        let mut sim_port = self.routing_tools_ui.sim_port.clone();

        ui.collapsible(tr(
            lang,
            "配置分析与规则测试",
            "Configuration analysis & rule testing",
        ))
        .open(&mut open)
        .children(|ui| {
            ui.column().w_fill().gap(12).children(|ui| {
                group_surface(ui, |ui| {
                    ui.column().w_fill().gap(8).children(|ui| {
                        ui.row()
                            .w_fill()
                            .items_center()
                            .gap(8)
                            .flex_wrap()
                            .children(|ui| {
                                section_header(
                                    ui,
                                    tr(lang, "冲突与优先级", "Conflicts & priority"),
                                );
                                info_tip(
                                    ui,
                                    tr(lang, "分析说明", "Analysis notes"),
                                    tr(
                                        lang,
                                        "基于当前草稿规则和匹配顺序进行只读分析，不会保存或应用配置。",
                                        "Read-only analysis of the current draft rules and match order; nothing is saved or applied.",
                                    ),
                                );
                                if analyze_loading {
                                    loading_spinner(ui, animate);
                                }
                            });
                        if analyze_loading && analyze.is_none() {
                            loading_row(ui, lang, animate);
                        }
                        if !analyze_error.is_empty() {
                            notice_auto(
                                ui,
                                lang,
                                Tone::Warning,
                                Some(tr(
                                    lang,
                                    "无法分析当前配置",
                                    "Unable to analyze the current configuration",
                                )),
                                &analyze_error,
                            );
                        }
                        if let Some(analyze) = analyze.as_ref() {
                            routing_analysis_view(ui, lang, analyze, &outbounds);
                        } else if !analyze_loading && analyze_error.is_empty() {
                            empty_state(
                                ui,
                                IconName::Info,
                                tr(
                                    lang,
                                    "加载分流规则后自动分析",
                                    "Analysis runs after routing rules load",
                                ),
                                tr(
                                    lang,
                                    "配置加载或修改后会自动检查重复、遮蔽与重叠冲突。",
                                    "Duplicates, shadowing and overlap conflicts are checked automatically after the configuration loads or changes.",
                                ),
                            );
                        }
                    });
                });

                group_surface(ui, |ui| {
                    ui.column().w_fill().gap(8).children(|ui| {
                        ui.row()
                            .w_fill()
                            .items_center()
                            .gap(8)
                            .flex_wrap()
                            .children(|ui| {
                                section_header(
                                    ui,
                                    tr(lang, "与已保存配置的差异", "Diff against saved configuration"),
                                );
                                if diff_loading {
                                    loading_spinner(ui, animate);
                                }
                            });
                        if diff_loading && diff.is_none() {
                            loading_row(ui, lang, animate);
                        }
                        if !diff_error.is_empty() {
                            notice_auto(
                                ui,
                                lang,
                                Tone::Warning,
                                Some(tr(
                                    lang,
                                    "无法比较配置差异",
                                    "Unable to compare configuration changes",
                                )),
                                &diff_error,
                            );
                        }
                        if let Some(diff) = diff.as_ref() {
                            routing_diff_view(ui, lang, diff, &outbounds);
                        } else if !diff_loading && diff_error.is_empty() {
                            empty_state(
                                ui,
                                IconName::Info,
                                tr(lang, "暂无配置差异", "No configuration diff yet"),
                                tr(
                                    lang,
                                    "读取已保存配置后，这里会显示草稿与已保存配置之间的差异。",
                                    "After the saved configuration loads, changes between the draft and saved settings appear here.",
                                ),
                            );
                        }
                    });
                });

                group_surface(ui, |ui| {
                    ui.column().w_fill().gap(8).children(|ui| {
                        ui.row()
                            .w_fill()
                            .items_center()
                            .gap(8)
                            .flex_wrap()
                            .children(|ui| {
                                section_header(
                                    ui,
                                    tr(lang, "规则模拟", "Rule simulation"),
                                );
                                info_tip(
                                    ui,
                                    tr(lang, "模拟说明", "Simulation notes"),
                                    tr(
                                        lang,
                                        "使用当前草稿规则、匹配顺序和规则集进行只读模拟；域名栏也接受 HTTP/HTTPS URL。",
                                        "Read-only simulation against the current draft rules, match order and rule sets; the domain field also accepts an HTTP(S) URL.",
                                    ),
                                );
                                if sim_loading {
                                    loading_spinner(ui, animate);
                                }
                            });
                        ui.grid_cols(2).w_fill().gap(8).children(|ui| {
                            ui.column().gap(4).children(|ui| {
                                field_label(
                                    ui,
                                    tr(lang, "域名或 URL（可选）", "Domain or URL (optional)"),
                                );
                                ui.text_input(&mut sim_domain)
                                    .placeholder(tr(
                                        lang,
                                        "example.com 或 https://example.com/path",
                                        "example.com or https://example.com/path",
                                    ))
                                    .mono()
                                    .clearable()
                                    .aria_label(tr(
                                        lang,
                                        "模拟域名或 URL",
                                        "Simulation domain or URL",
                                    ))
                                    .w_fill();
                            });
                            ui.column().gap(4).children(|ui| {
                                field_label(ui, tr(lang, "IP（可选）", "IP (optional)"));
                                ui.text_input(&mut sim_ip)
                                    .placeholder("203.0.113.7")
                                    .mono()
                                    .clearable()
                                    .aria_label(tr(lang, "模拟 IP", "Simulation IP"))
                                    .w_fill();
                            });
                            ui.column().gap(4).children(|ui| {
                                field_label(
                                    ui,
                                    tr(lang, "进程名或路径（可选）", "Process name or path (optional)"),
                                );
                                ui.text_input(&mut sim_process)
                                    .placeholder("chrome.exe")
                                    .mono()
                                    .clearable()
                                    .aria_label(tr(
                                        lang,
                                        "模拟进程名或路径",
                                        "Simulation process name or path",
                                    ))
                                    .w_fill();
                            });
                            ui.column().gap(4).children(|ui| {
                                field_label(ui, tr(lang, "端口（可选）", "Port (optional)"));
                                ui.text_input(&mut sim_port)
                                    .placeholder("443")
                                    .mono()
                                    .clearable()
                                    .aria_label(tr(lang, "模拟端口", "Simulation port"))
                                    .w_fill();
                            });
                        });
                        let has_input = !sim_domain.trim().is_empty()
                            || !sim_ip.trim().is_empty()
                            || !sim_process.trim().is_empty();
                        if !has_input {
                            if sim_loading {
                                loading_row(ui, lang, animate);
                            }
                            empty_state(
                                ui,
                                IconName::Search,
                                tr(
                                    lang,
                                    "输入连接信息以模拟路由",
                                    "Enter a connection to simulate routing",
                                ),
                                tr(
                                    lang,
                                    "至少填写域名或 URL、IP、进程名之一，输入停顿后自动模拟。",
                                    "Enter a domain or URL, IP, or process name; simulation runs automatically after a short pause.",
                                ),
                            );
                        } else if sim_loading {
                            loading_row(ui, lang, animate);
                        } else if !sim_error.is_empty() {
                            notice_auto(
                                ui,
                                lang,
                                Tone::Warning,
                                Some(tr(lang, "模拟失败", "Simulation failed")),
                                &sim_error,
                            );
                        } else if let Some(sim) = sim.as_ref() {
                            routing_simulation_view(ui, lang, sim, &outbounds);
                        } else {
                            ui.text(tr(
                                lang,
                                "输入已更改，等待自动模拟…",
                                "Input changed; simulating after a short pause…",
                            ))
                            .text_sm()
                            .muted()
                            .selectable();
                        }
                    });
                });
            });
        });
        self.routing_tools_ui.open = open;
        let changed = sim_domain != self.routing_tools_ui.sim_domain
            || sim_ip != self.routing_tools_ui.sim_ip
            || sim_process != self.routing_tools_ui.sim_process
            || sim_port != self.routing_tools_ui.sim_port;
        if changed {
            self.routing_tools_ui.sim_domain = sim_domain;
            self.routing_tools_ui.sim_ip = sim_ip;
            self.routing_tools_ui.sim_process = sim_process;
            self.routing_tools_ui.sim_port = sim_port;
            self.routing_tools_sim_input_changed();
        }
    }
}

fn routing_analysis_view(
    ui: &mut Ui<'_>,
    lang: Lang,
    analyze: &RoutingAnalyzeResult,
    outbounds: &[Outbound],
) {
    let source = routing_config_source_label(lang, &analyze.config_source);
    let order = routing_test_order_display(lang, &analyze.match_order);
    let default_outbound = routing_outbound_display(lang, &analyze.default_outbound, outbounds);
    let evaluated = analyze.rules.iter().filter(|entry| entry.evaluated).count();
    let skipped = analyze.rules.len().saturating_sub(evaluated);
    let rule_count = match lang {
        Lang::Zh => format!(
            "{} 条（{} 参与，{} 未参与）",
            analyze.rules.len(),
            evaluated,
            skipped
        ),
        Lang::En => format!(
            "{} ({} evaluated, {} skipped)",
            analyze.rules.len(),
            evaluated,
            skipped
        ),
    };
    ui.row()
        .w_fill()
        .items_center()
        .gap(8)
        .flex_wrap()
        .children(|ui| {
            tag_selectable(ui, &source, Tone::Accent);
        });
    ui.grid_cols(2).w_fill().gap(8).children(|ui| {
        summary_cell(ui, tr(lang, "规则数量", "Rules"), &rule_count, &rule_count);
        summary_cell(
            ui,
            tr(lang, "规则集", "Rule sets"),
            &analyze.rule_sets.len().to_string(),
            &analyze.rule_sets.len().to_string(),
        );
        summary_cell(ui, tr(lang, "匹配顺序", "Match order"), &order, &order);
        summary_cell(
            ui,
            tr(lang, "默认出站", "Default outbound"),
            &default_outbound,
            &default_outbound,
        );
    });
    let counts = &analyze.conflict_counts;
    if counts.total > 0 {
        ui.row()
            .w_fill()
            .items_center()
            .gap(8)
            .flex_wrap()
            .children(|ui| {
                let total = match lang {
                    Lang::Zh => format!("共 {} 个冲突", counts.total),
                    Lang::En => format!("{} conflicts", counts.total),
                };
                tag_selectable(ui, &total, Tone::Neutral);
                if counts.error_count > 0 {
                    let label = match lang {
                        Lang::Zh => format!("{} 错误", counts.error_count),
                        Lang::En => format!("{} errors", counts.error_count),
                    };
                    tag_selectable(ui, &label, Tone::Danger);
                }
                if counts.warning_count > 0 {
                    let label = match lang {
                        Lang::Zh => format!("{} 警告", counts.warning_count),
                        Lang::En => format!("{} warnings", counts.warning_count),
                    };
                    tag_selectable(ui, &label, Tone::Warning);
                }
                if counts.info_count > 0 {
                    let label = match lang {
                        Lang::Zh => format!("{} 提示", counts.info_count),
                        Lang::En => format!("{} info", counts.info_count),
                    };
                    tag_selectable(ui, &label, Tone::Neutral);
                }
            });
    } else {
        status_text(
            ui,
            Tone::Success,
            tr(lang, "未发现冲突", "No conflicts found"),
        );
    }
    if !analyze.conflicts.is_empty() {
        routing_conflicts_table(ui, lang, &analyze.conflicts);
    }
    if analyze.conflicts_truncated {
        notice(
            ui,
            Tone::Warning,
            Some(tr(lang, "冲突列表已截断", "Conflict list truncated")),
            tr(
                lang,
                "仅显示前一部分冲突详情，上方计数仍为完整统计。",
                "Only the first conflict details are shown; the counts above remain complete.",
            ),
        );
    }
    if analyze.rules.is_empty() {
        empty_state(
            ui,
            IconName::Info,
            tr(lang, "尚无手动规则", "No manual rules yet"),
            tr(
                lang,
                "添加规则后会自动显示评估顺序、优先级和关联冲突。",
                "Evaluation order, priority and related conflicts appear after rules are added.",
            ),
        );
    } else {
        section_header(
            ui,
            tr(lang, "规则优先级与评估", "Rule priority & evaluation"),
        );
        let columns = [
            TableColumn::new("#").w(40.0),
            TableColumn::new(tr(lang, "状态", "State")).w(74.0),
            TableColumn::new(tr(lang, "类型", "Type")).w(68.0),
            TableColumn::new(tr(lang, "匹配值", "Value")).w_fill(),
            TableColumn::new(tr(lang, "出口", "Egress")).w(110.0),
            TableColumn::new(tr(lang, "优先级", "Priority")).w(64.0),
            TableColumn::new(tr(lang, "冲突", "Conflicts")).w(64.0),
        ];
        let height = (analyze.rules.len() as f32 * 38.0 + 40.0).clamp(100.0, 320.0);
        ui.table(&columns, analyze.rules.len())
            .row_height(38.0)
            .h(height)
            .show(|row, index| {
                let entry = &analyze.rules[index];
                row.text(entry.index.to_string()).mono().selectable();
                row.cell(|ui| {
                    if entry.evaluated {
                        status_text(ui, Tone::Success, tr(lang, "参与匹配", "Evaluated"));
                    } else {
                        status_text(ui, Tone::Neutral, tr(lang, "未参与", "Skipped"));
                    }
                });
                let kind = routing_test_match_type_label(lang, &entry.rule.match_type);
                row.text(kind).selectable();
                let value = entry.rule.value.trim().to_string();
                row.cell(|ui| {
                    ui.text(truncate_chars(&value, 64))
                        .mono()
                        .truncate()
                        .tooltip(value)
                        .selectable();
                });
                let outbound = routing_outbound_display(lang, &entry.rule.outbound, outbounds);
                row.cell(|ui| {
                    ui.text(truncate_chars(&outbound, 24))
                        .truncate()
                        .tooltip(outbound)
                        .selectable();
                });
                row.text(entry.priority.to_string()).mono().selectable();
                let conflicts = if entry.conflict_ids.is_empty() {
                    "—".to_string()
                } else {
                    entry.conflict_ids.len().to_string()
                };
                row.text(conflicts).mono().selectable();
            });
    }
    if !analyze.rule_sets.is_empty() {
        section_header(ui, tr(lang, "规则集状态", "Rule set status"));
        let columns = [
            TableColumn::new(tr(lang, "名称", "Name")).w_fill(),
            TableColumn::new(tr(lang, "状态", "Status")).w(130.0),
            TableColumn::new(tr(lang, "出口", "Egress")).w(110.0),
            TableColumn::new(tr(lang, "优先级", "Priority")).w(64.0),
            TableColumn::new(tr(lang, "顺序", "Order")).w(56.0),
        ];
        let height = (analyze.rule_sets.len() as f32 * 38.0 + 40.0).clamp(100.0, 300.0);
        ui.table(&columns, analyze.rule_sets.len())
            .row_height(38.0)
            .h(height)
            .show(|row, index| {
                let set = &analyze.rule_sets[index];
                let name = if set.name.trim().is_empty() {
                    set.id.trim().to_string()
                } else {
                    set.name.trim().to_string()
                };
                row.cell(|ui| {
                    ui.text(truncate_chars(&name, 80))
                        .truncate()
                        .tooltip(name)
                        .selectable();
                });
                let status = routing_rule_set_status_label(lang, &set.status);
                row.cell(|ui| {
                    if set.evaluated {
                        status_text(ui, rule_set_status_tone(&set.status), &status);
                    } else {
                        status_text(ui, Tone::Neutral, &status);
                    }
                });
                let outbound = routing_outbound_display(lang, &set.outbound, outbounds);
                row.cell(|ui| {
                    ui.text(truncate_chars(&outbound, 24))
                        .truncate()
                        .tooltip(outbound)
                        .selectable();
                });
                row.text(set.priority.to_string()).mono().selectable();
                let order = if set.evaluation_order > 0 {
                    set.evaluation_order.to_string()
                } else {
                    "—".to_string()
                };
                row.text(order).mono().selectable();
            });
    }
}

fn routing_diff_view(
    ui: &mut Ui<'_>,
    lang: Lang,
    diff: &RoutingDiffResult,
    outbounds: &[Outbound],
) {
    let before_source = routing_config_source_label(lang, &diff.before_source);
    let after_source = routing_config_source_label(lang, &diff.after_source);
    let count_line = format!("{} → {}", diff.before.rule_count, diff.after.rule_count);
    let default_before = routing_outbound_display(lang, &diff.before.default_outbound, outbounds);
    let default_after = routing_outbound_display(lang, &diff.after.default_outbound, outbounds);
    let default_line = format!("{default_before} → {default_after}");
    let order_before = routing_test_order_display(lang, &diff.before.match_order);
    let order_after = routing_test_order_display(lang, &diff.after.match_order);
    let order_line = format!("{order_before} → {order_after}");
    let change_line = match lang {
        Lang::Zh => format!(
            "新增 {} · 删除 {} · 修改 {} · 移动 {}",
            diff.added_count, diff.removed_count, diff.modified_count, diff.moved_count
        ),
        Lang::En => format!(
            "+{} added · −{} removed · ~{} modified · {} moved",
            diff.added_count, diff.removed_count, diff.modified_count, diff.moved_count
        ),
    };
    ui.row()
        .w_fill()
        .items_center()
        .gap(8)
        .flex_wrap()
        .children(|ui| {
            tag_selectable(
                ui,
                &format!("{before_source} → {after_source}"),
                Tone::Accent,
            );
            if diff.reordered {
                tag_selectable(
                    ui,
                    tr(lang, "规则顺序已调整", "Rule order changed"),
                    Tone::Warning,
                );
            }
        });
    ui.grid_cols(2).w_fill().gap(8).children(|ui| {
        summary_cell(
            ui,
            tr(lang, "规则变化", "Rule changes"),
            &change_line,
            &change_line,
        );
        summary_cell(
            ui,
            tr(lang, "规则数量", "Rule count"),
            &count_line,
            &count_line,
        );
        summary_cell(
            ui,
            tr(lang, "匹配顺序", "Match order"),
            &order_line,
            &order_line,
        );
        summary_cell(
            ui,
            tr(lang, "默认出站", "Default outbound"),
            &default_line,
            &default_line,
        );
    });
    if diff.match_order_changed {
        notice(
            ui,
            Tone::Warning,
            Some(tr(lang, "匹配顺序已更改", "Match order changed")),
            &order_line,
        );
    }
    if diff.default_outbound_changed {
        notice(
            ui,
            Tone::Warning,
            Some(tr(lang, "默认出站已更改", "Default outbound changed")),
            &default_line,
        );
    }
    let has_changes = diff.added_count > 0
        || diff.removed_count > 0
        || diff.modified_count > 0
        || diff.moved_count > 0
        || diff.reordered
        || diff.match_order_changed
        || diff.default_outbound_changed
        || diff.conflicts.new_count > 0
        || diff.conflicts.resolved_count > 0
        || diff.conflicts.before.total != diff.conflicts.after.total;
    if !has_changes {
        status_text(
            ui,
            Tone::Success,
            tr(
                lang,
                "草稿与已保存配置一致",
                "Draft matches the saved configuration",
            ),
        );
    }
    if !diff.rules.is_empty() {
        section_header(ui, tr(lang, "规则变更", "Rule changes"));
        routing_diff_changes_table(ui, lang, diff, outbounds);
    }
    if diff.rules_truncated {
        notice(
            ui,
            Tone::Warning,
            Some(tr(lang, "规则变更已截断", "Rule changes truncated")),
            tr(
                lang,
                "仅显示前一部分规则变更，计数仍为完整统计。",
                "Only the first rule changes are shown; the counts remain complete.",
            ),
        );
    }
    if !diff.moved.is_empty() {
        section_header(ui, tr(lang, "位置变化", "Moved rules"));
        let columns = [
            TableColumn::new(tr(lang, "规则", "Rule")).w_fill(),
            TableColumn::new(tr(lang, "位置", "Position")).w(110.0),
            TableColumn::new(tr(lang, "变更", "Changes")).w(150.0),
        ];
        let height = (diff.moved.len() as f32 * 42.0 + 40.0).clamp(100.0, 280.0);
        ui.table(&columns, diff.moved.len())
            .row_height(42.0)
            .h(height)
            .show(|row, index| {
                let moved = &diff.moved[index];
                let rule_text = moved
                    .after
                    .as_ref()
                    .or(moved.before.as_ref())
                    .map(|rule| routing_rule_summary_label(lang, rule, outbounds))
                    .unwrap_or_else(|| "—".to_string());
                row.cell(|ui| {
                    ui.text(truncate_chars(&rule_text, 140))
                        .truncate()
                        .tooltip(rule_text)
                        .selectable();
                });
                let position = routing_diff_position_label(moved.before_index, moved.after_index);
                row.text(position).mono().selectable();
                let changes = if moved.changes.is_empty() {
                    "—".to_string()
                } else {
                    join_changes(lang, &moved.changes)
                };
                row.cell(|ui| {
                    ui.text(changes).truncate().selectable();
                });
            });
    }
    if diff.moved_truncated {
        notice(
            ui,
            Tone::Warning,
            Some(tr(lang, "位置变化已截断", "Moved rules truncated")),
            tr(
                lang,
                "仅显示前一部分位置变化，计数仍为完整统计。",
                "Only the first moved rules are shown; the counts remain complete.",
            ),
        );
    }
    let delta = &diff.conflicts;
    if delta.new_count > 0 || delta.resolved_count > 0 {
        let summary = if lang == Lang::Zh {
            format!(
                "新增 {} 个冲突，已解决 {} 个冲突（{} → {}）",
                delta.new_count, delta.resolved_count, delta.before.total, delta.after.total
            )
        } else {
            format!(
                "{} new conflicts, {} resolved ({} → {})",
                delta.new_count, delta.resolved_count, delta.before.total, delta.after.total
            )
        };
        notice(
            ui,
            if delta.new_count > 0 {
                Tone::Warning
            } else {
                Tone::Success
            },
            Some(tr(lang, "冲突变化", "Conflict changes")),
            &summary,
        );
    }
    if !delta.new_conflicts.is_empty() {
        section_header(ui, tr(lang, "新增冲突", "New conflicts"));
        routing_conflicts_table(ui, lang, &delta.new_conflicts);
    }
    if !delta.resolved_conflicts.is_empty() {
        section_header(ui, tr(lang, "已解决冲突", "Resolved conflicts"));
        routing_conflicts_table(ui, lang, &delta.resolved_conflicts);
    }
    if delta.truncated {
        notice(
            ui,
            Tone::Warning,
            Some(tr(lang, "冲突详情已截断", "Conflict details truncated")),
            tr(
                lang,
                "仅显示前一部分冲突详情，计数仍为完整统计。",
                "Only the first conflict details are shown; the counts remain complete.",
            ),
        );
    }
}

fn routing_simulation_view(
    ui: &mut Ui<'_>,
    lang: Lang,
    sim: &RoutingSimulateResult,
    outbounds: &[Outbound],
) {
    let source = routing_config_source_label(lang, &sim.config_source);
    let normalized = &sim.normalized_input;
    let mut normalized_labels: Vec<String> = Vec::new();
    if !normalized.domain.trim().is_empty() {
        normalized_labels.push(match lang {
            Lang::Zh => format!("域名 {}", normalized.domain.trim()),
            Lang::En => format!("Domain {}", normalized.domain.trim()),
        });
    }
    if !normalized.ip.trim().is_empty() {
        normalized_labels.push(format!("IP {}", normalized.ip.trim()));
    }
    if !normalized.process_name.trim().is_empty() {
        normalized_labels.push(match lang {
            Lang::Zh => format!("进程 {}", normalized.process_name.trim()),
            Lang::En => format!("Process {}", normalized.process_name.trim()),
        });
    }
    if let Some(port) = normalized.port {
        normalized_labels.push(match lang {
            Lang::Zh => format!("端口 {port}"),
            Lang::En => format!("Port {port}"),
        });
    }
    ui.row()
        .w_fill()
        .items_center()
        .gap(8)
        .flex_wrap()
        .children(|ui| {
            tag_selectable(ui, &source, Tone::Accent);
            for label in &normalized_labels {
                ui.text(label.clone()).text_sm().muted().selectable();
            }
        });
    routing_test_match_result_view(ui, lang, &sim.result, outbounds);
    if !sim.steps.is_empty() {
        section_header(ui, tr(lang, "匹配跟踪", "Evaluation trace"));
        let columns = [
            TableColumn::new("#").w(40.0),
            TableColumn::new(tr(lang, "步骤", "Step")).w_fill(),
            TableColumn::new(tr(lang, "结果", "Outcome")).w(250.0),
        ];
        let height = (sim.steps.len() as f32 * 46.0 + 40.0).clamp(100.0, 300.0);
        ui.table(&columns, sim.steps.len())
            .row_height(46.0)
            .h(height)
            .show(|row, index| {
                let step = &sim.steps[index];
                row.text(step.sequence.to_string()).mono().selectable();
                let target = routing_simulation_step_target_label(lang, step);
                row.cell(|ui| {
                    ui.text(truncate_chars(&target, 140))
                        .truncate()
                        .tooltip(target)
                        .selectable();
                });
                let outcome = routing_simulation_outcome_label(lang, &step.outcome);
                let detail = routing_simulation_step_detail_label(lang, step, outbounds);
                row.cell(|ui| {
                    ui.column().gap(1).children(|ui| {
                        status_text(ui, simulation_outcome_tone(&step.outcome), &outcome);
                        ui.text(truncate_chars(&detail, 80))
                            .text_sm()
                            .muted()
                            .truncate()
                            .tooltip(detail)
                            .selectable();
                    });
                });
            });
    }
}
