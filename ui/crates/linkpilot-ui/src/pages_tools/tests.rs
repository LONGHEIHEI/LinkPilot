//! Unit tests for the tools pages and source guards.

use super::*;
use crate::util::Lang;

#[test]
fn mtu_target_validation_trims_and_rejects_bad_input() {
    assert_eq!(validate_mtu_target("  1.1.1.1 ").unwrap(), "1.1.1.1");
    assert_eq!(validate_mtu_target("example.com").unwrap(), "example.com");
    assert!(validate_mtu_target("").is_err());
    assert!(validate_mtu_target("   ").is_err());
    assert!(validate_mtu_target("https://1.1.1.1").is_err());
    assert!(validate_mtu_target("1.1.1.1/path").is_err());
    assert!(validate_mtu_target("1.1.1.1 extra").is_err());
    assert!(validate_mtu_target("a\nb").is_err());
    assert!(validate_mtu_target(&"a".repeat(254)).is_err());
    assert!(validate_mtu_target(&"a".repeat(253)).is_ok());
}

#[test]
fn tools_pages_keep_main_titles_without_descriptive_copy() {
    let src = crate::test_sources::pages_tools_source();
    let production = src.split("#[cfg(test)]").next().expect("production code");
    for removed in [
            "运行网络探测、查看结果与支持日志",
            "Run network probes, inspect results and support logs",
            "检查 TUN 预检、WFP 状态并执行修复",
            "Inspect TUN preflight, WFP readiness and repairs",
            "探测路径 MTU，应用到网卡或恢复原始值",
            "Probe path MTU, apply it or restore the original value",
            "本机 MCP 服务与写入审批",
            "Local MCP server and write approvals",
            "令牌在停用后清除；重新启用会生成新令牌，旧连接随之失效。",
            "The token is cleared on disable; enabling again rotates it and invalidates old connections.",
            "启用后令牌与连接配置显示在本页；停用会清除令牌、端口与待审批操作。",
            "The token and connection configuration appear here when enabled; disabling clears them along with pending approvals.",
            "尚未加载网卡列表。",
            "Adapter list not loaded.",
        ] {
            assert!(
                !production.contains(removed),
                "pages_tools.rs still renders {removed}"
            );
        }
    assert_eq!(production.matches("page_header_with(").count(), 1);
    assert!(production.contains("page_header_with(ui, lang, page, |ui| match active_tab {"));
    // Useful MCP lifecycle details live in the existing tooltip.
    assert!(production.contains("Disabling clears the token, port and pending approvals"));
    assert!(
        production.contains("enabling again rotates the token and invalidates old connections.")
    );
    let mcp = production
        .split("pub(crate) fn page_mcp(")
        .nth(1)
        .expect("page_mcp exists")
        .split("const DIAGNOSTICS_TABS")
        .next()
        .expect("mcp body");
    assert!(
        !mcp.contains("page_header_with("),
        "MCP tab must reuse the Settings page header"
    );
    for marker in [
        "OpTag::McpEnable",
        "OpTag::McpDisable",
        "OpTag::McpPending",
        "OpTag::McpDecide",
    ] {
        assert!(mcp.contains(marker), "MCP tab lost {marker}");
    }
}

#[test]
fn tools_pages_merge_diagnostics_health_and_mtu_into_tabs() {
    let src = crate::test_sources::pages_tools_source();
    let merged_start = src
        .find("const DIAGNOSTICS_TABS")
        .expect("merged Diagnostics tabs exist");
    let merged_end = src
        .find("/// Local pre-validation")
        .expect("merged Diagnostics section ends");
    let merged = &src[merged_start..merged_end];
    for marker in [
        "const DIAGNOSTICS_TABS: [DiagnosticsTab; 3]",
        "DiagnosticsTab::Diagnostics",
        "DiagnosticsTab::Health",
        "DiagnosticsTab::Mtu",
        "ui.tabs(&mut active_tab, &diagnostics_tabs).line().changed()",
        "self.diagnostics_ui.active_tab = active_tab;",
        "self.load_diagnostics_tab(active_tab);",
        "match self.diagnostics_ui.active_tab {",
        "DiagnosticsTab::Diagnostics => self.diagnostics_view(ui),",
        "DiagnosticsTab::Health => self.health_view(ui),",
        "DiagnosticsTab::Mtu => self.mtu_view(ui),",
    ] {
        assert!(
            merged.contains(marker),
            "merged Diagnostics page missing {marker}"
        );
    }
    assert_eq!(merged.matches("ui.tabs(").count(), 1);
    for marker in [
        "重新预检",
        "Re-run preflight",
        "OpTag::TunPreflight",
        "刷新网卡",
        "Refresh adapters",
    ] {
        assert!(merged.contains(marker), "merged header missing {marker}");
    }
}

#[test]
fn tools_pages_hide_virtual_adapters_without_filtering_health_preflight() {
    let src = crate::test_sources::pages_tools_source();
    let diagnostics = src
        .split("fn diagnostics_view(")
        .nth(1)
        .expect("diagnostics_view exists")
        .split("fn health_view(")
        .next()
        .expect("diagnostics body");
    assert!(diagnostics.contains("let visible = visible_adapters(&adapters, hide_virtual);"));
    assert!(diagnostics.contains("for adapter in &visible {"));
    let mtu = src
        .split("fn mtu_view(")
        .nth(1)
        .expect("mtu_view exists")
        .split("fn page_mcp(")
        .next()
        .expect("mtu body");
    assert!(mtu.contains("self.hide_virtual_adapters_enabled()"));
    assert!(mtu.contains("visible_adapters("));
    let health = src
        .split("fn health_view(")
        .nth(1)
        .expect("health_view exists")
        .split("fn mtu_view(")
        .next()
        .expect("health body");
    assert!(!health.contains("hide_virtual_adapters_enabled"));
    assert!(!health.contains("visible_adapters("));
}

#[test]
fn mcp_port_validation() {
    assert_eq!(validate_mcp_port("1024").unwrap(), 1024);
    assert_eq!(validate_mcp_port(" 17653 ").unwrap(), 17653);
    assert_eq!(validate_mcp_port("65535").unwrap(), 65535);
    assert!(validate_mcp_port("1023").is_err());
    assert!(validate_mcp_port("65536").is_err());
    assert!(validate_mcp_port("0").is_err());
    assert!(validate_mcp_port("-1").is_err());
    assert!(validate_mcp_port("abc").is_err());
    assert!(validate_mcp_port("").is_err());
}

#[test]
fn diagnostics_empty_adapter_refresh_sits_in_action_row_as_ghost() {
    let src = crate::test_sources::pages_tools_source();
    let diagnostics = src
        .split("fn diagnostics_view(")
        .nth(1)
        .expect("diagnostics_view exists")
        .split("fn health_view(")
        .next()
        .expect("diagnostics body");
    assert!(!diagnostics.contains("if adapters.is_empty() {"));
    assert!(diagnostics.contains("if !adapters.is_empty() {"));
    assert_eq!(
        diagnostics
            .matches("tr(lang, \"刷新网卡\", \"Refresh adapters\")")
            .count(),
        1,
        "refresh adapters renders once in the shared action row"
    );
    let refresh = diagnostics
        .split("if !have_adapters {")
        .nth(1)
        .expect("empty-adapter action branch")
        .split("});")
        .next()
        .expect("action row closure");
    let flat = refresh.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(flat.contains(
        "ui.spacer(); if ui .button(tr(lang, \"刷新网卡\", \"Refresh adapters\")) .ghost() .icon(IconName::Refresh) .clicked() { self.start_load(LoadKind::Adapters); }"
    ));
}

#[test]
fn diagnostics_recent_events_are_paginated_and_cleared_with_page_reset() {
    let src = crate::test_sources::pages_tools_source();
    let diagnostics = src
        .split("fn diagnostics_view(")
        .nth(1)
        .expect("diagnostics_view exists")
        .split("fn health_view(")
        .next()
        .expect("diagnostics body");
    for marker in [
        "page_bounds(",
        "RECENT_EVENTS_PAGE_SIZE",
        ".skip(bounds.start)",
        ".take(RECENT_EVENTS_PAGE_SIZE)",
        "pager_row(",
        "self.diagnostics_ui.events_page = 0;",
        "self.diagnostics_ui.events_page = page;",
        "event_source_label(lang, &entry.source)",
        "event_entry_tooltip(lang, entry)",
        "event_entry_aria_label(lang, entry)",
        "event_display_time(&entry.emitted_at, lang)",
    ] {
        assert!(
            diagnostics.contains(marker),
            "recent events renderer missing {marker}"
        );
    }
    assert!(
        diagnostics.contains("Some((bounds.start + 1, bounds.end, bounds.total))"),
        "recent events footer must feed localized range bounds to pager_row"
    );
    assert!(
        !diagnostics.contains("ui.pagination(&mut page_bound, bounds.pages)"),
        "recent events pagination must route through shared pager_row"
    );
    assert!(
        !diagnostics.contains("self.events.iter() {"),
        "recent events must not render every retained row at once"
    );
    assert!(
        !diagnostics.contains("self.events.iter().skip(bounds.start)"),
        "recent events slicing must be bounded by the page size"
    );
    let page_size = crate::design::RECENT_EVENTS_PAGE_SIZE;
    assert!(page_size > 0 && page_size <= 25);
}

#[test]
fn network_check_labels_tones_and_localized_pairs() {
    use cpui::Tone;
    assert!(matches!(
        network_check::network_status_tone("ok"),
        Tone::Success
    ));
    assert!(matches!(
        network_check::network_status_tone("completed"),
        Tone::Success
    ));
    assert!(matches!(
        network_check::network_status_tone("warn"),
        Tone::Warning
    ));
    assert!(matches!(
        network_check::network_status_tone("planned"),
        Tone::Warning
    ));
    assert!(matches!(
        network_check::network_status_tone("error"),
        Tone::Danger
    ));
    assert!(matches!(
        network_check::network_status_tone("failed"),
        Tone::Danger
    ));
    assert!(matches!(
        network_check::network_status_tone("skipped"),
        Tone::Neutral
    ));

    for (status, zh, en) in [
        ("ok", "正常", "OK"),
        ("warn", "警告", "Warning"),
        ("error", "错误", "Error"),
        ("skipped", "已跳过", "Skipped"),
        ("planned", "计划执行", "Planned"),
        ("completed", "已完成", "Completed"),
        ("failed", "失败", "Failed"),
        ("", "未知", "Unknown"),
    ] {
        assert_eq!(network_check::network_status_label(Lang::Zh, status), zh);
        assert_eq!(network_check::network_status_label(Lang::En, status), en);
    }
    assert_eq!(
        network_check::network_status_label(Lang::En, "custom"),
        "custom"
    );
    assert_eq!(
        network_check::network_category_label(Lang::Zh, "runtime"),
        "运行时"
    );
    assert_eq!(
        network_check::network_category_label(Lang::En, "proxy"),
        "System proxy"
    );
    assert_eq!(
        network_check::network_category_label(Lang::En, "tun"),
        "TUN"
    );
    assert_eq!(
        network_check::network_category_label(Lang::En, "dns"),
        "DNS"
    );
    assert_eq!(
        network_check::network_category_label(Lang::Zh, "connectivity"),
        "连通性"
    );
    assert_eq!(
        network_check::network_repair_action_label(Lang::Zh, "tun.cleanup_stale"),
        "清理残留 LinkPilot TUN 状态"
    );
    assert_eq!(
        network_check::network_repair_action_label(Lang::En, "system_proxy.restore"),
        "Restore stale LinkPilot system proxy"
    );
    assert_eq!(
        network_check::network_repair_action_label(Lang::Zh, "unknown"),
        "未知修复动作"
    );
    assert_eq!(
        network_check::localized_pair(Lang::Zh, "", "fallback"),
        "fallback"
    );
    assert_eq!(network_check::localized_pair(Lang::En, "中文", ""), "中文");
    assert_eq!(
        network_check::localized_pair(Lang::En, "中文", "English"),
        "English"
    );
}

fn compact_source(source: &str) -> String {
    source.chars().filter(|ch| !ch.is_whitespace()).collect()
}

#[test]
fn network_check_panel_renders_grouped_checks_and_gates_repair() {
    let src = compact_source(&crate::test_sources::pages_tools_source());
    let diagnostics = src
        .split("fn diagnostics_view(")
        .nth(1)
        .expect("diagnostics_view exists")
        .split("fn health_view(")
        .next()
        .expect("diagnostics body");
    assert!(diagnostics.contains("self.network_check_panel(ui);"));
    let panel = src
        .split("fn network_check_panel(")
        .nth(1)
        .expect("network_check_panel exists")
        .split("fn network_repair_dialog(")
        .next()
        .expect("panel body");
    for marker in [
        "tr(lang, \"网络自检\", \"Network self-check\")",
        "tr(lang, \"运行自检\", \"Run self-check\")",
        "tr(lang, \"检查时间\", \"Checked\")",
        "format_local_timestamp(&diagnosis.generated_at, lang)",
        "diagnosis.generated_at.clone()",
        "loading_row(ui, lang, animate)",
        "alert_error_action(",
        "render_diagnosis_checks(ui, lang, diagnosis);",
        "if diagnosis.repairable && !diagnosis.available_repairs.is_empty() {",
        "tr(lang, \"修复残留状态\", \"Repair stale state\")",
        "repair_confirm_open = true;",
        "self.run_network_check();",
        "render_repair_result(ui, lang, result);",
        "alert_error(ui, lang, \"网络修复失败\", \"Network repair failed\", error);",
        "self.network_repair_dialog(ui);",
    ] {
        assert!(
            panel.contains(&compact_source(marker)),
            "network check panel missing {marker}"
        );
    }
    assert!(
        !panel.contains("check.info") && !panel.contains("proxy_server"),
        "network check panel must not render raw info or proxy endpoints"
    );
}

#[test]
fn network_check_checks_group_details_and_language_fallbacks() {
    let src = compact_source(&crate::test_sources::pages_tools_source());
    let checks = src
        .split("fn render_diagnosis_checks(")
        .nth(1)
        .expect("render_diagnosis_checks exists")
        .split("fn render_repair_result(")
        .next()
        .expect("checks body");
    for marker in [
        "tr(lang, \"没有可显示的自检项\", \"No self-check items to show\",)",
        "network_category_label(lang, category)",
        "network_status_tone(&check.status)",
        "network_status_label(lang, &check.status)",
        "status_text_tip(ui, tone, &status_label, &check.status)",
        "check_title(lang, check)",
        "tag_selectable(ui, tr(lang, \"可修复\", \"Repairable\"), Tone::Warning);",
        "format!(\"{} ms\", check.duration_ms)",
        "check_summary(lang, check)",
        "ui.collapsible(tr(lang, \"检查详情\", \"Check details\"))",
        "check_details(lang, check)",
    ] {
        assert!(
            checks.contains(&compact_source(marker)),
            "checks renderer missing {marker}"
        );
    }
    let repair = src
        .split("fn render_repair_result(")
        .nth(1)
        .expect("render_repair_result exists");
    for marker in [
        "tr(lang, \"修复演练结果\", \"Repair dry-run result\")",
        "tr(lang, \"修复未全部完成\", \"Repair incomplete\")",
        "tr(lang, \"已记录审计日志\", \"Audit logged\")",
        "localized_pair(lang, &result.error, &result.error_en)",
        "network_status_label(lang, &action_result.status)",
        "localized_pair(lang, &action_result.title, &action_result.title_en,)",
        "localized_pair(lang, &action_result.message, &action_result.message_en)",
        "action_result.error.clone()",
    ] {
        assert!(
            repair.contains(&compact_source(marker)),
            "repair result missing {marker}"
        );
    }
    assert!(
        repair.contains(".mono()") && repair.contains(".text_color(t.danger)"),
        "repair errors must stay compact and danger-toned"
    );
}

#[test]
fn network_repair_dialog_lists_plan_and_safety_scope_before_confirm() {
    let src = compact_source(&crate::test_sources::pages_tools_source());
    assert!(
        src.contains(&compact_source(
            "const REPAIR_DIALOG_KEY: &str = \"confirm-network-repair\";"
        )),
        "repair dialog key must be stable"
    );
    let dialog = src
        .split("fn network_repair_dialog(")
        .nth(1)
        .expect("network_repair_dialog exists")
        .split("fn render_diagnosis_checks(")
        .next()
        .expect("dialog body");
    for marker in [
        "state.repair_confirm_open && !state.repairing && !actions.is_empty()",
        "ui.open_dialog(REPAIR_DIALOG_KEY);",
        "ui.with_theme(dialog_theme(&ui.theme()), |ui| {",
        "ui.dialog(REPAIR_DIALOG_KEY)",
        "tr(lang, \"计划修复动作\", \"Planned actions\")",
        "network_repair_action_label(lang, action)",
        "tr(lang, \"安全范围\", \"Safety scope\")",
        "Runs only while the network engine is stopped and the matching state is inactive.",
        "Touches only LinkPilot-owned TUN adapters, routes and system proxy endpoints; other software and system DNS settings stay unchanged.",
        "Local DoH and Chrome policy are check-only; outcomes are written to the local audit log.",
        "tr(lang, \"确认修复\", \"Repair\")",
        "danger_button_theme(&ui.theme())",
        "button_group(ui, |ui| {",
        "ui.dialog_dismissed(REPAIR_DIALOG_KEY)",
        "if self.connected() {",
        "self.diagnostics_ui.network_check.repairing = true;",
        "self.start_op(OpTag::NetworkRepair { actions });",
        "self.diagnostics_ui.network_check.repair_error = Some(",
    ] {
        assert!(
            dialog.contains(&compact_source(marker)),
            "repair dialog missing {marker}"
        );
    }
    assert!(
        dialog.find(&compact_source("tr(lang, \"安全范围\", \"Safety scope\")"))
            < dialog.find(&compact_source(
                "self.start_op(OpTag::NetworkRepair { actions });"
            )),
        "confirmation must present safety scope before dispatching repair"
    );
}
