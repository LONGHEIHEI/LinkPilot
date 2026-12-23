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
    assert_eq!(production.matches("page_header_with(").count(), 4);
    assert!(production.contains("page_header_with(ui, lang, page, |ui| {"));
    // Useful MCP lifecycle details live in the existing tooltip.
    assert!(production.contains("Disabling clears the token, port and pending approvals"));
    assert!(
        production.contains("enabling again rotates the token and invalidates old connections.")
    );
}

#[test]
fn tools_pages_hide_virtual_adapters_without_filtering_health_preflight() {
    let src = crate::test_sources::pages_tools_source();
    let diagnostics = src
        .split("fn page_diagnostics(")
        .nth(1)
        .expect("page_diagnostics exists")
        .split("fn page_health(")
        .next()
        .expect("diagnostics body");
    assert!(diagnostics.contains("let visible = visible_adapters(&adapters, hide_virtual);"));
    assert!(diagnostics.contains("for adapter in &visible {"));
    let mtu = src
        .split("fn page_mtu(")
        .nth(1)
        .expect("page_mtu exists")
        .split("fn page_mcp(")
        .next()
        .expect("mtu body");
    assert!(mtu.contains("self.hide_virtual_adapters_enabled()"));
    assert!(mtu.contains("visible_adapters("));
    let health = src
        .split("fn page_health(")
        .nth(1)
        .expect("page_health exists")
        .split("fn page_mtu(")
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
