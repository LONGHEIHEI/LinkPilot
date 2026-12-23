//! Unit tests for the tools pages and source guards.

use super::*;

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
