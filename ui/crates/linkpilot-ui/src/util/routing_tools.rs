//! Routing tools input parsing and localized analysis/simulation/diff labels.

use linkpilot_ipc::{
    validate_routing_simulate_input, Outbound, RoutingConflict, RoutingRule, RoutingSimulationStep,
};

use super::{
    routing_outbound_display, routing_test_entry_kind_label, routing_test_issue_reason_label,
    routing_test_match_type_label, tr, Lang,
};

/// Parses and validates one routing simulation connection input. The domain
/// field also accepts an HTTP(S) URL; the optional port must be 1-65535.
pub fn parse_routing_tools_sim_fields(
    lang: Lang,
    domain: &str,
    ip: &str,
    process_name: &str,
    port_text: &str,
) -> Result<(String, String, String, Option<u16>), String> {
    let domain = domain.trim().to_string();
    let ip = ip.trim().to_string();
    let process_name = process_name.trim().to_string();
    let port_trimmed = port_text.trim();
    let port = if port_trimmed.is_empty() {
        None
    } else {
        let valid_digits = port_trimmed.chars().all(|c| c.is_ascii_digit());
        let parsed = port_trimmed.parse::<u16>().ok().filter(|port| *port > 0);
        match (valid_digits, parsed) {
            (true, Some(port)) => Some(port),
            _ => {
                return Err(tr(
                    lang,
                    "端口必须是 1–65535 的整数",
                    "Port must be an integer from 1 to 65535",
                )
                .to_string());
            }
        }
    };
    validate_routing_simulate_input(&domain, &ip, &process_name, port)
        .map_err(|message| simulation_validation_error_label(lang, &message))?;
    Ok((domain, ip, process_name, port))
}

fn simulation_validation_error_label(lang: Lang, message: &str) -> String {
    match message {
        "at least one of domain, ip or process_name is required" => tr(
            lang,
            "请至少填写域名/URL、IP 或进程名之一",
            "Enter a domain or URL, IP, or process name",
        )
        .to_string(),
        "port must be between 1 and 65535" => tr(
            lang,
            "端口必须是 1–65535 的整数",
            "Port must be an integer from 1 to 65535",
        )
        .to_string(),
        "url is longer than 2048 bytes" | "URL 长度不能超过 2048 个字符" => tr(
            lang,
            "URL 长度不能超过 2048 个字符",
            "URL cannot be longer than 2048 characters",
        )
        .to_string(),
        "url must not contain whitespace or control characters" => tr(
            lang,
            "URL 不能包含空白或控制字符",
            "URL cannot contain whitespace or control characters",
        )
        .to_string(),
        "url is invalid" | "请输入有效的 HTTP 或 HTTPS URL" => tr(
            lang,
            "请输入有效的 HTTP 或 HTTPS URL",
            "Enter a valid HTTP or HTTPS URL",
        )
        .to_string(),
        "only http or https urls are supported" | "仅支持 HTTP 或 HTTPS URL" => tr(
            lang,
            "仅支持 HTTP 或 HTTPS URL",
            "Only HTTP and HTTPS URLs are supported",
        )
        .to_string(),
        "url must not contain credentials" | "URL 不能包含凭据" => {
            tr(lang, "URL 不能包含凭据", "URL cannot contain credentials").to_string()
        }
        "url host is invalid" => tr(lang, "URL 主机名无效", "URL host is invalid").to_string(),
        "url is missing a host" | "URL 缺少主机名" => {
            tr(lang, "URL 缺少主机名", "URL is missing a host").to_string()
        }
        "url port must be between 1 and 65535" | "端口必须是 1–65535 的整数" => tr(
            lang,
            "URL 端口必须是 1–65535 的整数",
            "URL port must be an integer from 1 to 65535",
        )
        .to_string(),
        "url port does not match the port field" | "URL 端口与端口字段不一致" => tr(
            lang,
            "URL 端口与端口字段不一致",
            "URL port does not match the port field",
        )
        .to_string(),
        "url host IP does not match the ip field" | "URL 主机 IP 与 IP 字段不一致" => tr(
            lang,
            "URL 主机 IP 与 IP 字段不一致",
            "URL host IP does not match the IP field",
        )
        .to_string(),
        "ip must be a single valid IP address" | "请输入有效的单个 IP 地址" => tr(
            lang,
            "请输入有效的单个 IP 地址",
            "Enter a valid single IP address",
        )
        .to_string(),
        "domain value is invalid" => tr(
            lang,
            "域名格式无效，请不要包含协议、端口、路径或通配符",
            "Invalid domain; do not include a scheme, port, path or wildcard",
        )
        .to_string(),
        "domain label is invalid" => {
            tr(lang, "域名标签格式无效", "Domain label is invalid").to_string()
        }
        "process name or path contains control characters or is too long"
        | "进程名或路径包含控制字符或过长" => tr(
            lang,
            "进程名或路径包含控制字符或过长",
            "Process name or path contains control characters or is too long",
        )
        .to_string(),
        "process path must point to an executable file" | "进程路径必须指向具体的可执行文件" => {
            tr(
                lang,
                "进程路径必须指向具体的可执行文件",
                "Process path must point to an executable file",
            )
            .to_string()
        }
        "process path is missing a process name" | "进程路径缺少进程名" => tr(
            lang,
            "进程路径缺少进程名",
            "Process path is missing a process name",
        )
        .to_string(),
        "process_name must be a bare process name" => tr(
            lang,
            "进程名不能包含路径、冒号或控制字符",
            "Process name cannot contain a path, colon or control characters",
        )
        .to_string(),
        other => other.to_string(),
    }
}

/// Localized label for the configuration source used by analysis, simulation
/// and diff results.
pub fn routing_config_source_label(lang: Lang, source: &str) -> String {
    match source {
        "saved" => tr(lang, "已保存配置", "Saved configuration").to_string(),
        "draft" => tr(lang, "草稿配置", "Draft configuration").to_string(),
        other => other.to_string(),
    }
}

/// Localized label for one conflict severity.
pub fn routing_conflict_severity_label(lang: Lang, severity: &str) -> String {
    match severity {
        "error" => tr(lang, "错误", "Error").to_string(),
        "warning" => tr(lang, "警告", "Warning").to_string(),
        "info" => tr(lang, "提示", "Info").to_string(),
        other => other.to_string(),
    }
}

/// Localized label for one conflict kind.
pub fn routing_conflict_kind_label(lang: Lang, kind: &str) -> String {
    match kind {
        "duplicate" => tr(lang, "重复规则", "Duplicate").to_string(),
        "shadowed" => tr(lang, "被遮蔽", "Shadowed").to_string(),
        "overlap" => tr(lang, "规则重叠", "Overlap").to_string(),
        "rule_set_overlap" => tr(lang, "规则集重叠", "Rule set overlap").to_string(),
        other => other.to_string(),
    }
}

/// Localized explanation for one conflict code.
pub fn routing_conflict_code_label(lang: Lang, code: &str) -> String {
    match code {
        "duplicate_same_outbound" => tr(
            lang,
            "重复规则且出口相同",
            "Duplicate rule with the same outbound",
        )
        .to_string(),
        "duplicate_different_outbound" => tr(
            lang,
            "重复规则但出口不同",
            "Duplicate rule with a different outbound",
        )
        .to_string(),
        "overlap_different_outbound" => tr(
            lang,
            "重叠规则但出口不同",
            "Overlapping rules with different outbounds",
        )
        .to_string(),
        "shadowed_by_earlier" => {
            tr(lang, "被更早的规则遮蔽", "Shadowed by an earlier rule").to_string()
        }
        "redundant_same_outbound" => {
            tr(lang, "与更早的规则等价", "Redundant with an earlier rule").to_string()
        }
        "rule_set_shadowed" => tr(
            lang,
            "规则集被更高优先级的规则遮蔽",
            "Rule set shadowed by higher-priority rules",
        )
        .to_string(),
        other => other.to_string(),
    }
}

/// Localized suggested resolution for one conflict.
pub fn routing_conflict_resolution_label(lang: Lang, resolution: &str) -> String {
    match resolution {
        "remove_duplicate" => tr(lang, "删除重复规则", "Remove the duplicate rule").to_string(),
        "remove_or_match_outbound" => tr(
            lang,
            "删除重复项或统一出口",
            "Remove one duplicate or align the outbound",
        )
        .to_string(),
        "reorder_or_narrow" => tr(
            lang,
            "调整顺序或缩小匹配范围",
            "Reorder or narrow the match",
        )
        .to_string(),
        "remove_or_reorder" => tr(lang, "删除或调整顺序", "Remove or reorder").to_string(),
        "merge_or_remove" => tr(lang, "合并或删除", "Merge or remove").to_string(),
        "reorder_or_remove" => tr(lang, "调整顺序或删除", "Reorder or remove").to_string(),
        other => other.to_string(),
    }
}

fn routing_rule_set_display(name: &str, id: &str) -> String {
    let name = name.trim();
    if !name.is_empty() {
        name.to_string()
    } else {
        id.trim().to_string()
    }
}

fn rule_set_part(
    lang: Lang,
    name: &str,
    id: &str,
    priority: i32,
    entry_kind: &str,
    entry_value: &str,
) -> String {
    let display = routing_rule_set_display(name, id);
    let mut text = match lang {
        Lang::Zh => format!("规则集「{display}」"),
        Lang::En => format!("Rule set \"{display}\""),
    };
    if priority > 0 {
        text.push_str(&format!(" (#{priority})"));
    }
    if !entry_kind.trim().is_empty() || !entry_value.trim().is_empty() {
        let kind = routing_test_entry_kind_label(lang, entry_kind.trim());
        let value = entry_value.trim();
        match lang {
            Lang::Zh => text.push_str(&format!(" {kind} “{value}”")),
            Lang::En => text.push_str(&format!(" {kind} \"{value}\"")),
        }
    }
    text
}

fn rule_part(lang: Lang, index: i32, rule: Option<&RoutingRule>) -> Option<String> {
    let has_rule = rule.is_some();
    if index <= 0 && !has_rule {
        return None;
    }
    let label = match lang {
        Lang::Zh => "手动规则",
        Lang::En => "Manual rule",
    };
    let mut text = if index > 0 {
        format!("{label} #{index}")
    } else {
        label.to_string()
    };
    if let Some(rule) = rule {
        text.push_str(" · ");
        text.push_str(&routing_rule_brief(lang, rule));
    }
    Some(text)
}

/// Compact localized description of one manual rule's match.
pub fn routing_rule_brief(lang: Lang, rule: &RoutingRule) -> String {
    let kind = routing_test_match_type_label(lang, &rule.match_type);
    let value = rule.value.trim();
    match lang {
        Lang::Zh => format!("{kind} “{value}”"),
        Lang::En => format!("{kind} \"{value}\""),
    }
}

/// Compact localized description of a rule and its outbound, used in diff rows
/// and conflict lists.
pub fn routing_rule_summary_label(
    lang: Lang,
    rule: &RoutingRule,
    outbounds: &[Outbound],
) -> String {
    let brief = routing_rule_brief(lang, rule);
    let outbound = routing_outbound_display(lang, &rule.outbound, outbounds);
    let mut text = format!("{brief} → {outbound}");
    if rule.disabled {
        text.push_str(match lang {
            Lang::Zh => "（已禁用）",
            Lang::En => " (disabled)",
        });
    }
    text
}

/// Localized description of the rules or rule sets involved in one conflict.
pub fn routing_conflict_subject_label(lang: Lang, conflict: &RoutingConflict) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !conflict.rule_set_id.trim().is_empty()
        || !conflict.rule_set_name.trim().is_empty()
        || !conflict.entry_kind.trim().is_empty()
        || !conflict.entry_value.trim().is_empty()
    {
        parts.push(rule_set_part(
            lang,
            &conflict.rule_set_name,
            &conflict.rule_set_id,
            conflict.rule_set_priority,
            &conflict.entry_kind,
            &conflict.entry_value,
        ));
    }
    if !conflict.other_rule_set_id.trim().is_empty()
        || !conflict.other_rule_set_name.trim().is_empty()
        || !conflict.other_entry_kind.trim().is_empty()
        || !conflict.other_entry_value.trim().is_empty()
    {
        parts.push(rule_set_part(
            lang,
            &conflict.other_rule_set_name,
            &conflict.other_rule_set_id,
            conflict.other_rule_set_priority,
            &conflict.other_entry_kind,
            &conflict.other_entry_value,
        ));
    }
    if let Some(part) = rule_part(lang, conflict.rule_index, conflict.rule.as_ref()) {
        parts.push(part);
    }
    if let Some(part) = rule_part(
        lang,
        conflict.other_rule_index,
        conflict.other_rule.as_ref(),
    ) {
        parts.push(part);
    }
    parts.join(" ↔ ")
}

/// Localized status label for a rule set in the analysis result.
pub fn routing_rule_set_status_label(lang: Lang, status: &str) -> String {
    match status {
        "active" => tr(lang, "生效中", "Active").to_string(),
        other => routing_test_issue_reason_label(lang, other),
    }
}

/// Localized label for a routing simulation step kind.
#[cfg(test)]
pub fn routing_simulation_step_kind_label(lang: Lang, kind: &str) -> String {
    match kind {
        "rule_set" => tr(lang, "规则集", "Rule set").to_string(),
        "rule" => tr(lang, "手动规则", "Manual rule").to_string(),
        "default" => tr(lang, "默认出站", "Default outbound").to_string(),
        other => other.to_string(),
    }
}

/// Localized label for a routing simulation step outcome.
pub fn routing_simulation_outcome_label(lang: Lang, outcome: &str) -> String {
    match outcome {
        "no_match" => tr(lang, "未命中", "No match").to_string(),
        "blocked_by_higher_rule_set" => tr(
            lang,
            "被更高优先级规则集抢先",
            "Blocked by higher-priority rule set",
        )
        .to_string(),
        "carved_out_by_manual_rule" => {
            tr(lang, "被手动规则排除", "Excepted by manual rule").to_string()
        }
        "matched" => tr(lang, "命中", "Matched").to_string(),
        "blocked_by_earlier_rule" => {
            tr(lang, "被更早规则抢先", "Blocked by earlier rule").to_string()
        }
        "default" => tr(lang, "使用默认出站", "Default fallback").to_string(),
        other => other.to_string(),
    }
}

/// Localized description of what one simulation step evaluated.
pub fn routing_simulation_step_target_label(lang: Lang, step: &RoutingSimulationStep) -> String {
    match step.kind.as_str() {
        "rule_set" => {
            let display = routing_rule_set_display(&step.rule_set_name, &step.rule_set_id);
            let mut text = match lang {
                Lang::Zh => format!("规则集「{display}」"),
                Lang::En => format!("Rule set \"{display}\""),
            };
            if step.rule_set_priority > 0 {
                text.push_str(&format!(" (#{})", step.rule_set_priority));
            }
            if !step.entry_kind.trim().is_empty() || !step.entry_value.trim().is_empty() {
                let kind = crate::util::routing_test_entry_kind_label(lang, step.entry_kind.trim());
                let value = step.entry_value.trim();
                match lang {
                    Lang::Zh => text.push_str(&format!(" · {kind} “{value}”")),
                    Lang::En => text.push_str(&format!(" · {kind} \"{value}\"")),
                }
            }
            text
        }
        "rule" => {
            let label = match lang {
                Lang::Zh => "手动规则",
                Lang::En => "Manual rule",
            };
            let mut text = if step.rule_index > 0 {
                format!("{label} #{}", step.rule_index)
            } else {
                label.to_string()
            };
            if let Some(rule) = step.rule.as_ref() {
                text.push_str(" · ");
                text.push_str(&routing_rule_brief(lang, rule));
            }
            text
        }
        "default" => tr(lang, "默认出站", "Default outbound").to_string(),
        other => other.to_string(),
    }
}

/// Localized outcome detail for one simulation step, including the resulting
/// outbound or the earlier step that blocked it.
pub fn routing_simulation_step_detail_label(
    lang: Lang,
    step: &RoutingSimulationStep,
    outbounds: &[Outbound],
) -> String {
    let outcome = routing_simulation_outcome_label(lang, &step.outcome);
    let outbound = if step.outbound.trim().is_empty() {
        String::new()
    } else {
        routing_outbound_display(lang, &step.outbound, outbounds)
    };
    match step.outcome.as_str() {
        "matched" | "default" => {
            if outbound.is_empty() {
                outcome
            } else {
                format!("{outcome} → {outbound}")
            }
        }
        "blocked_by_higher_rule_set" => {
            let display = routing_rule_set_display(
                &step.blocked_by_rule_set_name,
                &step.blocked_by_rule_set_id,
            );
            let index = step.blocked_by_rule_set_index.max(0);
            let mut text = match lang {
                Lang::Zh => format!("{outcome}（{display}"),
                Lang::En => format!("{outcome} ({display}"),
            };
            if index > 0 {
                text.push_str(&format!(" #{index}"));
            }
            text.push_str(match lang {
                Lang::Zh => "）",
                Lang::En => ")",
            });
            if !outbound.is_empty() {
                text.push_str(&format!(" · → {outbound}"));
            }
            text
        }
        "blocked_by_earlier_rule" | "carved_out_by_manual_rule" => {
            let index = step.blocked_by_rule_index.max(0);
            let mut text = outcome;
            if index > 0 {
                text.push_str(&format!(" #{index}"));
            }
            if !outbound.is_empty() {
                text.push_str(&format!(" · → {outbound}"));
            }
            text
        }
        _ => {
            if outbound.is_empty() {
                outcome
            } else {
                format!("{outcome} · → {outbound}")
            }
        }
    }
}

/// Localized label for one diff rule status.
pub fn routing_diff_status_label(lang: Lang, status: &str) -> String {
    match status {
        "added" => tr(lang, "新增", "Added").to_string(),
        "modified" => tr(lang, "已修改", "Modified").to_string(),
        "removed" => tr(lang, "已删除", "Removed").to_string(),
        other => other.to_string(),
    }
}

/// Localized label for one changed field in a diff entry.
pub fn routing_diff_change_label(lang: Lang, key: &str) -> String {
    match key {
        "match_type" => tr(lang, "匹配类型", "Match type").to_string(),
        "value" => tr(lang, "匹配值", "Value").to_string(),
        "outbound" => tr(lang, "出口", "Outbound").to_string(),
        "disabled" => tr(lang, "启用状态", "Enabled state").to_string(),
        other => other.to_string(),
    }
}

/// Formats a 1-based diff position range such as `#2 → #3`.
pub fn routing_diff_position_label(before_index: i32, after_index: i32) -> String {
    match (before_index > 0, after_index > 0) {
        (true, true) => format!("#{before_index} → #{after_index}"),
        (true, false) => format!("#{before_index} → —"),
        (false, true) => format!("— → #{after_index}"),
        (false, false) => "—".to_string(),
    }
}
