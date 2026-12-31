//! Unit tests for formatting, validation, DNS and environment helpers.

use super::*;
use crate::design::DNS_RECORDS_PAGE_SIZE;
use linkpilot_ipc::{
    AdapterView, AppSettings, BlockedDomainEntry, DNSCacheEntry, DNSRecord, DNSRecordsSnapshot,
    DNSTestResolveResult, DnsDomainRule, EventNotification, LogEntryEvent, Outbound,
    RoutingConflict, RoutingRule, RoutingSimulationStep, RoutingTestMatchResult,
    RoutingTestRuleSetIssue, TrafficClosedConnection, TrafficRatePoint, TrafficTotals,
};
use serde_json::json;

#[test]
fn adapter_visibility_hides_only_virtual_adapters_when_enabled() {
    let virtual_names = [
        ("hyperv", "vEthernet (Default Switch)", false),
        ("vmware", "VMware Network Adapter VMnet8", false),
        ("virtualbox", "VirtualBox Host-Only Network", false),
        ("wsl", "vEthernet (WSL)", true),
        ("tap", "TAP-Windows Adapter V9", false),
        ("tun", "TUN Adapter", false),
        ("wintun", "Wintun Userspace Tunnel", false),
        ("vpn", "Cisco AnyConnect VPN", false),
        ("loopback", "Loopback Pseudo-Interface 1", false),
        (
            "bluetooth",
            "Bluetooth Device (Personal Area Network)",
            false,
        ),
    ];
    let physical_names = [
        ("ethernet", "Realtek PCIe GbE Family Controller"),
        ("wifi", "Intel(R) Wi-Fi 6 AX201 160MHz"),
        ("usb", "Remote NDIS based Internet Sharing Device"),
        ("virtio", "Red Hat VirtIO Ethernet Adapter"),
    ];
    let mut adapters: Vec<AdapterView> = virtual_names
        .iter()
        .map(|(id, name, selected)| AdapterView {
            id: (*id).into(),
            name: (*name).into(),
            selected: *selected,
            is_virtual: true,
            ..Default::default()
        })
        .collect();
    adapters.extend(physical_names.iter().map(|(id, name)| AdapterView {
        id: (*id).into(),
        name: (*name).into(),
        selected: *id == "ethernet",
        is_virtual: false,
        ..Default::default()
    }));

    assert!(!adapter_visible(&adapters[0], true));
    assert!(adapter_visible(&adapters[0], false));

    let hidden = visible_adapters(&adapters, true);
    assert_eq!(
        hidden
            .iter()
            .map(|adapter| adapter.id.as_str())
            .collect::<Vec<_>>(),
        vec!["ethernet", "wifi", "usb", "virtio"]
    );
    assert_eq!(
        visible_adapter_indices(&adapters, true),
        vec![10, 11, 12, 13]
    );
    assert_eq!(hidden_adapter_count(&adapters, true), 10);
    assert_eq!(hidden_selected_adapter_count(&adapters, true), 1);

    let shown = visible_adapters(&adapters, false);
    assert_eq!(shown.len(), adapters.len());
    assert_eq!(
        visible_adapter_indices(&adapters, false).len(),
        adapters.len()
    );
    assert_eq!(hidden_adapter_count(&adapters, false), 0);
    assert_eq!(hidden_selected_adapter_count(&adapters, false), 0);
    for id in ["ethernet", "wifi", "usb", "virtio"] {
        assert!(
            shown.iter().any(|adapter| adapter.id == id),
            "physical adapter {id} must stay visible"
        );
    }
}

#[test]
fn env_parsers_cover_aliases() {
    assert_eq!(parse_lang_env("EN"), (Lang::En, true));
    assert_eq!(parse_lang_env("zh-CN"), (Lang::Zh, true));
    assert_eq!(parse_lang_env(""), (Lang::Zh, false));
    assert!(parse_dark_env("1"));
    assert!(parse_dark_env("TRUE"));
    assert!(!parse_dark_env("0"));
    assert!(!parse_dark_env("light"));
}

#[test]
fn page_keys_round_trip() {
    assert_eq!(Page::ALL.len(), 10);
    assert_eq!(
        Page::SIDEBAR,
        [
            Page::Overview,
            Page::Connections,
            Page::Traffic,
            Page::Blocked,
            Page::Routing,
            Page::Dns,
            Page::Diagnostics,
            Page::Plugins,
            Page::Settings,
        ],
        "sidebar should keep its nine visible pages in display order"
    );
    assert!(!Page::SIDEBAR.contains(&Page::RuleSets));
    assert!(Page::ALL.contains(&Page::RuleSets));
    for page in Page::ALL {
        assert_eq!(Page::parse(page.key()), Some(page));
        assert!(!page.label(Lang::Zh).is_empty());
        assert!(!page.label(Lang::En).is_empty());
    }
    for alias in ["rulesets", "rules", "rule-sets", "rule_sets", " Rule-Sets "] {
        assert_eq!(
            Page::parse(alias),
            Some(Page::RuleSets),
            "hidden RuleSets page should keep deep-link alias {alias}"
        );
    }
    for alias in [
        "appearance",
        "about",
        "updates",
        "update",
        "mcp",
        "ai",
        "assistant",
    ] {
        assert_eq!(Page::parse(alias), Some(Page::Settings));
    }
    for alias in ["health", "tun", "wfp", "mtu"] {
        assert_eq!(Page::parse(alias), Some(Page::Diagnostics));
    }
    for alias in ["plugins", "plugin", "extensions", " Plugins "] {
        assert_eq!(Page::parse(alias), Some(Page::Plugins));
    }
    assert_eq!(
        Page::ALL.iter().filter(|p| **p == Page::Settings).count(),
        1
    );
    assert_eq!(
        Page::ALL
            .iter()
            .filter(|p| **p == Page::Diagnostics)
            .count(),
        1
    );
    assert_eq!(Page::parse(" Home "), Some(Page::Overview));
    assert_eq!(Page::Settings.label(Lang::Zh), "系统设置");
    assert_eq!(Page::Settings.label(Lang::En), "System Settings");
    assert_eq!(Page::Settings.nav_label(Lang::Zh), "系统设置");
    assert_eq!(Page::Diagnostics.label(Lang::Zh), "系统诊断");
    assert_eq!(Page::Diagnostics.label(Lang::En), "System Diagnostics");
    assert_eq!(Page::Overview.nav_label(Lang::Zh), "应用概览");
    assert_eq!(Page::Overview.label(Lang::En), "App Overview");
    assert_eq!(Page::Connections.label(Lang::Zh), "活动连接");
    assert_eq!(Page::Connections.label(Lang::En), "Active Connections");
    assert_eq!(Page::Routing.label(Lang::Zh), "路由管理");
    assert_eq!(Page::Routing.label(Lang::En), "Route Management");
    assert_eq!(Page::RuleSets.label(Lang::Zh), "规则订阅");
    assert_eq!(Page::RuleSets.label(Lang::En), "Rule Subscriptions");
    assert_eq!(Page::Plugins.label(Lang::Zh), "插件管理");
    assert_eq!(Page::Plugins.label(Lang::En), "Plugin Management");
    assert_eq!(Page::Plugins.icon(), IconName::Modules);
    for page in Page::ALL {
        assert_eq!(
            page.label(Lang::Zh).chars().count(),
            4,
            "sidebar label for {:?} should be four Chinese characters",
            page.key()
        );
        assert_eq!(page.nav_label(Lang::Zh), page.label(Lang::Zh));
        assert_eq!(page.nav_label(Lang::En), page.label(Lang::En));
    }
    let mut zh_labels: Vec<&str> = Page::ALL.iter().map(|page| page.label(Lang::Zh)).collect();
    zh_labels.sort_unstable();
    zh_labels.dedup();
    assert_eq!(zh_labels.len(), Page::ALL.len());
    assert_eq!(Page::parse("unknown"), None);
}

#[test]
fn dns_page_key_label_and_icon() {
    assert_eq!(Page::Dns.key(), "dns");
    assert_eq!(Page::parse("dns"), Some(Page::Dns));
    assert_eq!(Page::parse(" DNS "), Some(Page::Dns));
    assert_eq!(Page::Dns.label(Lang::Zh), "域名解析");
    assert_eq!(Page::Dns.label(Lang::En), "DNS Resolver");
    assert_eq!(Page::Dns.nav_label(Lang::Zh), "域名解析");
    assert_eq!(Page::Dns.nav_label(Lang::En), "DNS Resolver");
    assert_eq!(Page::Dns.icon(), IconName::Link);
    assert!(Page::ALL.contains(&Page::Dns));
}

#[test]
fn mcp_argument_summary_and_timestamp_helpers() {
    assert_eq!(
        summarize_mcp_arguments("  ", MCP_ARGUMENTS_SUMMARY_MAX),
        "{}"
    );
    assert_eq!(
        summarize_mcp_arguments("{\n  \"a\": 1\n}", MCP_ARGUMENTS_SUMMARY_MAX),
        "{ \"a\": 1 }"
    );
    let long = "x".repeat(MCP_ARGUMENTS_SUMMARY_MAX + 30);
    let summary = summarize_mcp_arguments(&long, MCP_ARGUMENTS_SUMMARY_MAX);
    assert_eq!(summary.chars().count(), MCP_ARGUMENTS_SUMMARY_MAX);
    assert!(summary.ends_with('…'));
    let exact = "y".repeat(MCP_ARGUMENTS_SUMMARY_MAX);
    assert_eq!(
        summarize_mcp_arguments(&exact, MCP_ARGUMENTS_SUMMARY_MAX),
        exact
    );
    assert_eq!(format_mcp_timestamp(""), "—");
    assert_eq!(format_mcp_timestamp("0001-01-01T00:00:00Z"), "—");
    assert_eq!(
        format_mcp_timestamp("2026-12-20T10:11:12.123456Z"),
        "2026-12-20 10:11:12"
    );
}

#[test]
fn base64_decoder_handles_padding_and_whitespace() {
    assert_eq!(base64_decode("SGVsbG8=").unwrap(), b"Hello");
    assert_eq!(base64_decode("SGVs\nbG8=").unwrap(), b"Hello");
    assert_eq!(base64_decode("TWE=").unwrap(), b"Ma");
    assert_eq!(base64_decode("TWFu").unwrap(), b"Man");
    assert!(base64_decode("abc").is_err());
    assert!(base64_decode("!!!!").is_err());
}

#[test]
fn png_data_url_detection() {
    // 1x1 RGBA PNG generated by System.Drawing.
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAAXNSR0IArs4c6QAAAARnQU1BAACxjwv8YQUAAAAJcEhZcwAADsMAAA7DAcdvqGQAAAALSURBVBhXY2AAAgAABQABqtXIUQAAAABJRU5ErkJggg==";
    let url = format!("data:image/png;base64,{png}");
    assert!(decode_png_data_url(&url).is_ok());
    let jpeg = "data:image/jpeg;base64,/9j/4AAQ";
    assert!(decode_png_data_url(jpeg).is_err());
}

#[test]
fn formatting_helpers() {
    assert_eq!(format_bytes(0), "0 B");
    assert_eq!(format_bytes(-5), "0 B");
    assert_eq!(format_bytes(1023), "1023 B");
    assert_eq!(format_bytes(1024), "1.0 KB");
    assert_eq!(format_bytes(1536), "1.5 KB");
    assert_eq!(format_bytes(1024 * 1024), "1.0 MB");
    assert_eq!(format_bytes(3 * 1024 * 1024 * 1024), "3.0 GB");
    assert_eq!(format_connection_bytes(1024), format_bytes(1024));
    assert_eq!(format_connection_bytes(-1), "0 B");
    assert_eq!(format_bps(2048.0), "2.0 KiB/s");
    assert_eq!(format_timestamp(0), "—");
    assert_eq!(format_timestamp(1_700_000_000), "2023-11-14 22:13:20Z");
    let entry = BlockedDomainEntry {
        remaining_seconds: 125,
        ..Default::default()
    };
    assert_eq!(format_remaining(&entry, Lang::En), "2m 05s");
}

#[test]
fn dns_record_formatting_helpers() {
    let record = DNSRecord {
        id: 1,
        timestamp: "2026-12-22T01:02:03Z".into(),
        domain: "example.com".into(),
        record_type: "A".into(),
        address: "203.0.113.7".into(),
        addresses: vec!["203.0.113.7".into(), "2001:db8::7".into()],
        policy: "auto".into(),
        adapter: "loopback".into(),
        transport: "doh".into(),
        provider: "AliDNS DoH".into(),
        server: "dns.alidns.com@223.5.5.5:443".into(),
        doh_path: "/dns-query".into(),
        cached: true,
        duration_ms: 12.5,
        success: true,
        ..Default::default()
    };
    let clock_ms = parse_rfc3339_seconds("2026-12-22T01:02:03Z").unwrap() * 1000;
    let clock = format_local_clock_24(Some(clock_ms));
    assert_eq!(clock, format_local_time_ms(Some(clock_ms), Lang::Zh));
    assert_eq!(clock.len(), 8);
    assert!(clock
        .bytes()
        .all(|byte| byte.is_ascii_digit() || byte == b':'));
    assert_eq!(format_local_clock_24(None), "—");
    let expected_time = format_local_time_ms(
        Some(parse_rfc3339_seconds("2026-12-22T01:02:03Z").unwrap() * 1000),
        Lang::En,
    );
    assert_eq!(
        format_dns_record_time(&record.timestamp, Lang::En),
        expected_time
    );
    assert_eq!(format_dns_record_time("", Lang::En), "—");
    let expected = format_local_time_ms(
        Some(parse_rfc3339_seconds("2026-12-22T01:02:03Z").unwrap() * 1000),
        Lang::En,
    );
    assert_eq!(
        format_local_timestamp("2026-12-22T01:02:03Z", Lang::En),
        expected
    );
    assert_eq!(
        format_local_clock_time("2026-12-22T01:02:03Z", Lang::En),
        expected
    );
    assert_eq!(format_local_timestamp("   ", Lang::En), "—");
    assert_eq!(
        format_local_timestamp("0001-01-01T00:00:00Z", Lang::Zh),
        "—"
    );
    assert_eq!(format_local_timestamp(" custom ", Lang::Zh), "custom");
    let offset = format_local_time_ms(
        Some(parse_rfc3339_seconds("2026-12-22T09:02:03.500+08:00").unwrap() * 1000),
        Lang::Zh,
    );
    assert_eq!(
        format_local_timestamp("2026-12-22T09:02:03.500+08:00", Lang::Zh),
        offset
    );
    assert_eq!(format_dns_latency(12.5), "13 ms");
    assert_eq!(format_dns_latency(0.4), "0.4 ms");
    assert_eq!(format_dns_latency(f64::NAN), "—");
    assert_eq!(format_dns_transport("doh"), "DoH");
    assert_eq!(format_dns_transport("dot"), "DoT");
    assert_eq!(format_dns_transport("udp"), "UDP");
    assert_eq!(format_dns_transport(""), "—");
    assert_eq!(dns_record_ips(&record), "203.0.113.7, 2001:db8::7");
    assert_eq!(dns_record_source_primary(&record), "AliDNS DoH");
    assert_eq!(
        dns_record_source_secondary(&record),
        "DoH · dns.alidns.com@223.5.5.5:443"
    );
    assert_eq!(dns_record_status_label(Lang::En, &record), "Cache hit");
    let details = format_dns_record_details(Lang::En, &record);
    for marker in [
        "Domain: example.com (A)",
        "Resolved: 203.0.113.7, 2001:db8::7",
        "DNS source: AliDNS DoH",
        "Protocol: DoH",
        "Address family: Auto",
        "Path: /dns-query",
        "Latency: 13 ms",
        "Status: Cache hit",
    ] {
        assert!(
            details.contains(marker),
            "details missing {marker}: {details}"
        );
    }

    let mut legacy = record.clone();
    legacy.cached = false;
    legacy.success = false;
    legacy.transport = "udp".into();
    legacy.provider = "223.5.5.5".into();
    legacy.server = "223.5.5.5:53".into();
    legacy.error = "timeout".into();
    legacy.addresses.clear();
    legacy.address.clear();
    assert_eq!(format_dns_transport(&legacy.transport), "UDP");
    assert_eq!(dns_record_ips(&legacy), "—");
    assert_eq!(dns_record_source_primary(&legacy), "223.5.5.5");
    assert_eq!(dns_record_source_secondary(&legacy), "UDP · 223.5.5.5:53");
    assert_eq!(dns_record_status_label(Lang::En, &legacy), "Failed");
    let details = format_dns_record_details(Lang::En, &legacy);
    assert!(details.contains("Error: timeout"));
    assert!(details.contains("Status: Failed"));
    assert!(details.contains("Address family: Auto"));

    let blocked = DNSRecord {
        domain: "blocked.example".into(),
        record_type: "AAAA".into(),
        matched_rule: "blocked.example".into(),
        address_family: "ipv4".into(),
        blocked: true,
        success: true,
        transport: "rule".into(),
        provider: "Domain rule".into(),
        ..Default::default()
    };
    assert_eq!(dns_record_status_label(Lang::En, &blocked), "Blocked");
    let details = format_dns_record_details(Lang::En, &blocked);
    for marker in [
        "Matched rule: blocked.example",
        "Address family: IPv4 only",
        "Blocked: Yes",
        "Protocol: Rule",
    ] {
        assert!(
            details.contains(marker),
            "blocked details missing {marker}: {details}"
        );
    }
    assert_eq!(dns_address_family_label(Lang::En, "auto"), "Auto");
    assert_eq!(dns_address_family_label(Lang::Zh, "ipv4"), "仅 IPv4");
    assert_eq!(
        dns_address_family_label(Lang::En, "prefer_ipv6"),
        "Prefer IPv6"
    );
    assert_eq!(format_dns_transport("rule"), "Rule");
    assert!(
        dns_address_family_help(Lang::En).contains("external apps may still use the other family")
    );
}

#[test]
fn dns_rewrite_metadata_and_nodata_formatting() {
    assert_eq!(dns_rewrite_mode_label(Lang::En, "exact"), "Exact");
    assert_eq!(
        dns_rewrite_mode_label(Lang::En, "wildcard"),
        "Wildcard subdomains"
    );
    assert_eq!(dns_rewrite_mode_label(Lang::Zh, "wildcard"), "通配子域");
    assert_eq!(
        dns_rewrite_rule_summary(Lang::En, "*.example.com", "wildcard"),
        "*.example.com · Wildcard subdomains"
    );
    assert_eq!(
        dns_rewrite_rule_summary(Lang::En, "example.com", ""),
        "example.com"
    );
    assert_eq!(dns_rewrite_rule_summary(Lang::En, "", "exact"), "—");
    assert_eq!(
        dns_rewrite_targets_summary(&["203.0.113.7".into(), "2001:db8::7".into()]),
        "203.0.113.7, 2001:db8::7"
    );
    assert_eq!(dns_rewrite_targets_summary(&[]), "—");

    let record = DNSRecord {
        timestamp: "2026-12-22T01:02:03Z".into(),
        domain: "api.example.com".into(),
        record_type: "AAAA".into(),
        transport: "hosts".into(),
        provider: "Hosts".into(),
        server: "hosts".into(),
        success: true,
        rewrite_rule: "*.example.com".into(),
        rewrite_mode: "wildcard".into(),
        rewrite_targets: vec!["203.0.113.7".into()],
        ..Default::default()
    };
    assert!(dns_record_is_nodata(&record));
    assert_eq!(
        dns_record_status_label(Lang::En, &record),
        "No data (NODATA)"
    );
    assert_eq!(dns_record_source_primary(&record), "Hosts");
    assert_eq!(dns_record_source_secondary(&record), "Hosts · hosts");
    let details = format_dns_record_details(Lang::En, &record);
    for marker in [
        "DNS source: Hosts",
        "Protocol: Hosts",
        "Rewrite rule: *.example.com · Wildcard subdomains",
        "Rewrite targets: 203.0.113.7",
        "Status: No data (NODATA)",
    ] {
        assert!(
            details.contains(marker),
            "rewrite details missing {marker}: {details}"
        );
    }

    let result = DNSTestResolveResult {
        success: true,
        domain: "api.example.com".into(),
        record_type: "AAAA".into(),
        transport: "hosts".into(),
        provider: "Hosts".into(),
        server: "hosts".into(),
        rewrite_rule: "api.example.com".into(),
        rewrite_mode: "exact".into(),
        rewrite_targets: vec!["203.0.113.7".into()],
        ..Default::default()
    };
    assert!(dns_test_is_nodata(&result));
    let answered = DNSTestResolveResult {
        address: "192.0.2.10".into(),
        addresses: vec!["192.0.2.10".into()],
        ..result.clone()
    };
    assert!(!dns_test_is_nodata(&answered));
    assert_eq!(dns_test_resolved_ips(&answered), "192.0.2.10");
    let failed = DNSTestResolveResult {
        success: false,
        ..result
    };
    assert!(!dns_test_is_nodata(&failed));
}

#[test]
fn dns_takeover_summary_and_test_result_helpers() {
    assert!(!dns_takeover_active("proxy", "auto"));
    assert!(!dns_takeover_active("tun", "system"));
    assert!(!dns_takeover_active("tun", " SYSTEM "));
    assert!(dns_takeover_active("tun", "auto"));
    assert!(dns_takeover_active("TUN", "doh"));
    assert_eq!(
        dns_takeover_state(false, "tun", "auto"),
        DnsTakeoverState::EngineStopped
    );
    assert_eq!(
        dns_takeover_state(true, "proxy", "auto"),
        DnsTakeoverState::ProxyMode
    );
    assert_eq!(
        dns_takeover_state(true, "tun", "system"),
        DnsTakeoverState::TunSystemDns
    );
    assert_eq!(
        dns_takeover_state(true, "tun", "auto"),
        DnsTakeoverState::TunTakeover
    );

    let mut settings = AppSettings {
        dns_policy: "doh".into(),
        dns_mode: "redir-host".into(),
        dns_server: " 223.5.5.5 ".into(),
        dns_servers: Some(vec!["1.1.1.1".into(), " 8.8.8.8 ".into(), "".into()]),
        doh_servers: Some(vec!["https://dns.google/dns-query".into()]),
        dot_servers: None,
        dns_egress_mode: "adapter".into(),
        dns_adapter_id: Some("nic_eth".into()),
        dns_domain_rules: vec![DnsDomainRule {
            domain: "example.com".into(),
            server: "1.1.1.1".into(),
            address_family: "auto".into(),
        }],
        ..Default::default()
    };
    let adapters = vec![AdapterView {
        id: "nic_eth".into(),
        name: "Ethernet".into(),
        ..Default::default()
    }];
    let summary = dns_saved_summary(&settings, true, "tun", &adapters);
    assert_eq!(summary.state, DnsTakeoverState::TunTakeover);
    assert_eq!(summary.policy, "doh");
    assert_eq!(summary.dns_mode, "redir-host");
    assert_eq!(summary.default_server, "223.5.5.5");
    assert_eq!(summary.servers, "1.1.1.1, 8.8.8.8");
    assert_eq!(summary.doh_servers, "https://dns.google/dns-query");
    assert_eq!(summary.dot_servers, "");
    assert_eq!(summary.egress_mode, "adapter");
    assert_eq!(summary.egress_adapter, "Ethernet");
    assert_eq!(summary.domain_rule_count, 1);

    settings.dns_egress_mode = "system".into();
    settings.dns_adapter_id = None;
    let stopped = dns_saved_summary(&settings, false, "tun", &adapters);
    assert_eq!(stopped.state, DnsTakeoverState::EngineStopped);
    assert_eq!(stopped.egress_adapter, "");
    assert_eq!(stopped.egress_mode, "system");

    settings.dns_egress_mode = "adapter".into();
    settings.dns_adapter_id = Some("missing_nic".into());
    let missing = dns_saved_summary(&settings, true, "tun", &adapters);
    assert_eq!(missing.egress_adapter, "missing_nic");

    assert_eq!(dns_policy_label(Lang::En, "doh"), "DoH only");
    assert_eq!(dns_policy_label(Lang::En, "system"), "System DNS");
    assert_eq!(dns_mode_label("fakeip"), "FakeIP");
    assert_eq!(dns_mode_label("redir-host"), "Redir-Host");
    assert_eq!(
        dns_egress_mode_label(Lang::En, "adapter"),
        "Specific adapter"
    );
    assert_eq!(dns_effective_policy_label(Lang::En, ""), "—");
    assert_eq!(dns_effective_policy_label(Lang::En, "auto"), "Auto");
    assert_eq!(
        dns_effective_policy_label(Lang::En, "domain-rule"),
        "domain-rule"
    );
    let (headline, tag) = dns_takeover_labels(Lang::En, DnsTakeoverState::TunTakeover);
    assert!(headline.contains("transparent"));
    assert_eq!(tag, "DNS takeover");
    let (_, inactive) = dns_takeover_labels(Lang::En, DnsTakeoverState::ProxyMode);
    assert_eq!(inactive, "Inactive");

    let result = DNSTestResolveResult {
        addresses: vec!["203.0.113.7".into()],
        address: "203.0.113.7".into(),
        transport: "doh".into(),
        server: "dns.alidns.com@223.5.5.5:443".into(),
        doh_path: "/dns-query".into(),
        matched_rule: "example.com".into(),
        address_family: "prefer_ipv4".into(),
        ..Default::default()
    };
    assert_eq!(result.matched_rule, "example.com");
    assert_eq!(
        dns_address_family_label(Lang::Zh, &result.address_family),
        "优先 IPv4"
    );
    assert_eq!(dns_test_resolved_ips(&result), "203.0.113.7");
    assert_eq!(
        dns_test_source_secondary(&result),
        "DoH · dns.alidns.com@223.5.5.5:443 · /dns-query"
    );
    let legacy = DNSTestResolveResult {
        address: "2001:db8::7".into(),
        transport: "udp".into(),
        server: "223.5.5.5:53".into(),
        ..Default::default()
    };
    assert_eq!(dns_test_resolved_ips(&legacy), "2001:db8::7");
    assert_eq!(dns_test_source_secondary(&legacy), "UDP · 223.5.5.5:53");
    let empty = DNSTestResolveResult::default();
    assert_eq!(dns_test_resolved_ips(&empty), "—");
    assert_eq!(dns_test_source_secondary(&empty), "—");
}

#[test]
fn routing_test_fields_parse_and_validate() {
    let parsed = parse_routing_test_fields(
        Lang::En,
        "  Example.COM. ",
        "203.0.113.7",
        " chrome.exe ",
        " 443 ",
    )
    .expect("valid fields");
    assert_eq!(
        parsed,
        (
            "Example.COM.".into(),
            "203.0.113.7".into(),
            "chrome.exe".into(),
            Some(443)
        )
    );
    assert_eq!(
        parse_routing_test_fields(Lang::Zh, "", "", "chrome.exe", "")
            .unwrap()
            .3,
        None
    );
    for (domain, ip, process, port) in [
        ("", "", "", ""),
        ("bad domain", "", "", ""),
        ("https://example.com", "", "", ""),
        ("", "203.0.113.0/24", "", ""),
        ("", "", "C:\\chrome.exe", ""),
        ("example.com", "", "", "0"),
        ("example.com", "", "", "70000"),
        ("example.com", "", "", "-1"),
        ("example.com", "", "", "+80"),
    ] {
        assert!(
            parse_routing_test_fields(Lang::En, domain, ip, process, port).is_err(),
            "expected validation failure for {domain:?}/{ip:?}/{process:?}/{port:?}"
        );
    }
    assert!(parse_routing_test_fields(Lang::Zh, "", "", "", "")
        .unwrap_err()
        .contains("至少"));
}

#[test]
fn routing_test_result_labels_are_localized_from_structured_fields() {
    let outbounds = vec![Outbound {
        id: "proxy".into(),
        label: "Proxy Group".into(),
    }];
    let rule = RoutingRule {
        match_type: "domain".into(),
        value: "example.com".into(),
        outbound: "direct".into(),
        ..Default::default()
    };
    let manual = RoutingTestMatchResult {
        matched: true,
        matched_by: "rule".into(),
        outbound: "direct".into(),
        default_outbound: "aggregation".into(),
        match_order: vec!["process".into(), "domain".into(), "ip".into()],
        rule_index: 2,
        rule: Some(rule),
        reason_code: "manual_rule".into(),
        port_ignored: true,
        ..Default::default()
    };
    assert_eq!(
        routing_test_source_label(Lang::En, &manual),
        "Manual rule #2"
    );
    assert_eq!(routing_test_source_label(Lang::Zh, &manual), "手动规则 #2");
    assert_eq!(
        routing_test_reason_label(Lang::En, &manual, &outbounds),
        "Manual rule #2 matched domain \"example.com\""
    );
    assert!(routing_test_reason_label(Lang::Zh, &manual, &outbounds).contains("命中域名"));
    assert_eq!(
        routing_test_order_display(Lang::En, &manual.match_order),
        "Process → Domain → IP"
    );
    assert_eq!(
        routing_match_order_display(Lang::En, "process,domain,ip"),
        "Process → Domain → IP"
    );
    assert_eq!(
        routing_match_order_display(Lang::Zh, "domain,ip"),
        "域名 → IP"
    );

    let rule_set = RoutingTestMatchResult {
        matched: true,
        matched_by: "rule_set".into(),
        outbound: "proxy".into(),
        rule_set_id: "set-1".into(),
        rule_set_name: "Ads".into(),
        rule_set_entry_kind: "domain_suffix".into(),
        rule_set_entry_value: "ads.example".into(),
        reason_code: "rule_set".into(),
        ..Default::default()
    };
    assert_eq!(
        routing_test_source_label(Lang::En, &rule_set),
        "Rule set \"Ads\""
    );
    assert_eq!(
        routing_test_reason_label(Lang::En, &rule_set, &outbounds),
        "Rule set \"Ads\" matched domain suffix \"ads.example\""
    );
    assert_eq!(
        routing_test_entry_kind_label(Lang::Zh, "domain_regex"),
        "域名正则"
    );

    let fallback = RoutingTestMatchResult {
        matched: false,
        matched_by: "default".into(),
        outbound: "proxy".into(),
        default_outbound: "aggregation".into(),
        reason_code: "default".into(),
        unavailable_rule_sets: vec![RoutingTestRuleSetIssue {
            id: "set-2".into(),
            name: "Missing".into(),
            reason: "not_downloaded".into(),
        }],
        ..Default::default()
    };
    assert_eq!(
        routing_test_source_label(Lang::En, &fallback),
        "Default outbound"
    );
    assert_eq!(
        routing_test_reason_label(Lang::En, &fallback, &outbounds),
        "No rule or rule set matched; using default outbound \"Proxy Group\""
    );
    assert_eq!(
        routing_test_issue_reason_label(Lang::En, "not_downloaded"),
        "Not downloaded"
    );
    assert_eq!(
        routing_test_issue_reason_label(Lang::Zh, "invalid_payload"),
        "内容格式无效"
    );
}

#[test]
fn backend_missing_hint_names_env_and_searched_paths() {
    let searched = vec!["C:\\app\\linkpilot-backend.exe".to_string()];
    let zh = backend_not_found_hint(Lang::Zh, &searched);
    assert!(zh.contains("LINKPILOT_BACKEND"));
    assert!(zh.contains("C:\\app\\linkpilot-backend.exe"));
    let en = backend_not_found_hint(Lang::En, &[]);
    assert!(en.contains("LINKPILOT_BACKEND"));
    assert!(en.contains("no search paths"));
}

#[test]
fn dns_history_filters_cover_domain_type_and_outcome() {
    let records = vec![
        DNSRecord {
            id: 1,
            domain: "example.com".into(),
            record_type: "A".into(),
            success: true,
            ..Default::default()
        },
        DNSRecord {
            id: 2,
            domain: "example.com".into(),
            record_type: "AAAA".into(),
            success: true,
            cached: true,
            ..Default::default()
        },
        DNSRecord {
            id: 3,
            domain: "api.test".into(),
            record_type: "a".into(),
            success: false,
            error: "timeout".into(),
            ..Default::default()
        },
        DNSRecord {
            id: 4,
            domain: "Mail.Example.com".into(),
            record_type: "TXT".into(),
            success: true,
            ..Default::default()
        },
    ];
    let ids = |items: Vec<DNSRecord>| items.into_iter().map(|r| r.id).collect::<Vec<_>>();
    assert_eq!(
        ids(filter_dns_records(
            &records,
            "",
            DnsRecordTypeFilter::All,
            DnsOutcomeFilter::All
        )),
        vec![1, 2, 3, 4]
    );
    assert_eq!(
        ids(filter_dns_records(
            &records,
            " EXAMPLE ",
            DnsRecordTypeFilter::All,
            DnsOutcomeFilter::All
        )),
        vec![1, 2, 4]
    );
    assert_eq!(
        ids(filter_dns_records(
            &records,
            "",
            DnsRecordTypeFilter::A,
            DnsOutcomeFilter::All
        )),
        vec![1, 3]
    );
    assert_eq!(
        ids(filter_dns_records(
            &records,
            "",
            DnsRecordTypeFilter::Aaaa,
            DnsOutcomeFilter::All
        )),
        vec![2]
    );
    assert_eq!(
        ids(filter_dns_records(
            &records,
            "",
            DnsRecordTypeFilter::Other,
            DnsOutcomeFilter::All
        )),
        vec![4]
    );
    assert_eq!(
        ids(filter_dns_records(
            &records,
            "",
            DnsRecordTypeFilter::All,
            DnsOutcomeFilter::Success
        )),
        vec![1, 2, 4]
    );
    assert_eq!(
        ids(filter_dns_records(
            &records,
            "",
            DnsRecordTypeFilter::All,
            DnsOutcomeFilter::Cached
        )),
        vec![2]
    );
    assert_eq!(
        ids(filter_dns_records(
            &records,
            "api",
            DnsRecordTypeFilter::A,
            DnsOutcomeFilter::Failed
        )),
        vec![3]
    );
    assert!(filter_dns_records(
        &records,
        "missing",
        DnsRecordTypeFilter::All,
        DnsOutcomeFilter::All
    )
    .is_empty());
    assert!(!dns_record_type_filter_label(Lang::Zh, DnsRecordTypeFilter::Other).is_empty());
    assert!(!dns_outcome_filter_label(Lang::En, DnsOutcomeFilter::Cached).is_empty());
    assert_eq!(
        dns_record_type_filter_param(DnsRecordTypeFilter::All),
        "all"
    );
    assert_eq!(
        dns_record_type_filter_param(DnsRecordTypeFilter::Aaaa),
        "aaaa"
    );
    assert_eq!(
        dns_record_type_filter_param(DnsRecordTypeFilter::Other),
        "other"
    );
    assert_eq!(dns_outcome_filter_param(DnsOutcomeFilter::All), "all");
    assert_eq!(
        dns_outcome_filter_param(DnsOutcomeFilter::Success),
        "success"
    );
    assert_eq!(dns_outcome_filter_param(DnsOutcomeFilter::Cached), "cached");
    assert_eq!(dns_outcome_filter_param(DnsOutcomeFilter::Failed), "failed");
}

#[test]
fn dns_history_page_info_prefers_server_metadata_and_falls_back_legacy() {
    let record = |id: u64, domain: &str| DNSRecord {
        id,
        domain: domain.into(),
        record_type: "A".into(),
        success: true,
        ..Default::default()
    };
    let legacy = DNSRecordsSnapshot {
        records: (1..=25).map(|id| record(id, "example.com")).collect(),
        total: 25,
        filtered_total: 25,
        ..Default::default()
    };
    assert!(!dns_snapshot_has_page_metadata(&legacy));
    let second = dns_records_page_info(
        &legacy,
        1,
        DNS_RECORDS_PAGE_SIZE,
        "example",
        DnsRecordTypeFilter::A,
        DnsOutcomeFilter::Success,
    );
    assert_eq!(second.total, 25);
    assert_eq!(second.filtered_total, 25);
    assert_eq!(second.page, 1);
    assert_eq!(second.pages, 2);
    assert_eq!((second.start, second.end), (20, 25));
    assert!(!second.server_paged);

    let clamped = dns_records_page_info(
        &legacy,
        9,
        DNS_RECORDS_PAGE_SIZE,
        "missing",
        DnsRecordTypeFilter::All,
        DnsOutcomeFilter::All,
    );
    assert_eq!(
        (clamped.page, clamped.pages, clamped.filtered_total),
        (0, 0, 0)
    );
    assert_eq!((clamped.start, clamped.end), (0, 0));

    let paged = DNSRecordsSnapshot {
        records: vec![record(31, "api.example.com")],
        total: 57,
        filtered_total: 23,
        offset: 20,
        limit: 20,
        ..Default::default()
    };
    assert!(dns_snapshot_has_page_metadata(&paged));
    let info = dns_records_page_info(
        &paged,
        1,
        DNS_RECORDS_PAGE_SIZE,
        "example",
        DnsRecordTypeFilter::A,
        DnsOutcomeFilter::All,
    );
    assert_eq!(info.total, 57);
    assert_eq!(info.filtered_total, 23);
    assert_eq!(info.page, 1);
    assert_eq!(info.pages, 2);
    assert_eq!((info.start, info.end), (20, 21));
    assert!(info.server_paged);

    let beyond = dns_records_page_info(
        &paged,
        4,
        DNS_RECORDS_PAGE_SIZE,
        "",
        DnsRecordTypeFilter::All,
        DnsOutcomeFilter::All,
    );
    assert_eq!(beyond.page, 1);
    let empty_filtered = DNSRecordsSnapshot {
        total: 57,
        filtered_total: 0,
        limit: 20,
        ..Default::default()
    };
    let empty = dns_records_page_info(
        &empty_filtered,
        2,
        DNS_RECORDS_PAGE_SIZE,
        "missing",
        DnsRecordTypeFilter::All,
        DnsOutcomeFilter::All,
    );
    assert_eq!(
        (empty.total, empty.filtered_total, empty.page, empty.pages),
        (57, 0, 0, 0)
    );
}

#[test]
fn dns_cache_entry_formatting_helpers() {
    let entry = DNSCacheEntry {
        id: "entry".into(),
        domain: "example.com".into(),
        record_type: "A".into(),
        address: "203.0.113.7".into(),
        addresses: vec!["203.0.113.7".into(), "2001:db8::7".into()],
        policy: "auto".into(),
        transport: "doh".into(),
        provider: "".into(),
        server: "dns.alidns.com@223.5.5.5:443".into(),
        expires_at: "2026-12-22T01:02:03Z".into(),
        ttl_seconds: 45,
        ..Default::default()
    };
    assert_eq!(dns_cache_entry_ips(&entry), "203.0.113.7, 2001:db8::7");
    assert_eq!(
        dns_cache_entry_source_primary(&entry),
        "dns.alidns.com@223.5.5.5:443"
    );
    assert_eq!(
        dns_cache_entry_source_secondary(&entry),
        "DoH · dns.alidns.com@223.5.5.5:443"
    );
    assert_eq!(format_dns_cache_ttl(45, Lang::En), "45s");
    assert_eq!(format_dns_cache_ttl(45, Lang::Zh), "45 秒");
    assert_eq!(format_dns_cache_ttl(0, Lang::En), "—");
    assert_ne!(format_dns_cache_expiry(&entry.expires_at, Lang::En), "—");
    assert_eq!(format_dns_cache_expiry("", Lang::En), "—");

    let mut fallback = entry.clone();
    fallback.provider = "AliDNS DoH".into();
    fallback.addresses.clear();
    assert_eq!(dns_cache_entry_ips(&fallback), "203.0.113.7");
    assert_eq!(dns_cache_entry_source_primary(&fallback), "AliDNS DoH");
    fallback.transport.clear();
    fallback.server.clear();
    assert_eq!(dns_cache_entry_source_primary(&fallback), "AliDNS DoH");
    assert_eq!(dns_cache_entry_source_secondary(&fallback), "—");
}

#[test]
fn traffic_page_key_label_icon_and_aliases() {
    assert_eq!(Page::Traffic.key(), "traffic");
    assert_eq!(Page::Traffic.label(Lang::Zh), "流量统计");
    assert_eq!(Page::Traffic.label(Lang::En), "Traffic Stats");
    assert_eq!(Page::Traffic.nav_label(Lang::Zh), "流量统计");
    assert_eq!(Page::Traffic.nav_label(Lang::En), "Traffic Stats");
    assert_eq!(Page::Traffic.icon(), IconName::History);
    for alias in [
        "traffic",
        " Traffic ",
        "stats",
        "traffic-stats",
        "traffic_stats",
        "statistics",
    ] {
        assert_eq!(Page::parse(alias), Some(Page::Traffic));
    }
    let connections = Page::ALL
        .iter()
        .position(|page| *page == Page::Connections)
        .expect("Connections present");
    let traffic = Page::ALL
        .iter()
        .position(|page| *page == Page::Traffic)
        .expect("Traffic present");
    assert_eq!(traffic, connections + 1);
}

#[test]
fn traffic_export_paths_are_timestamped_and_follow_format() {
    assert_eq!(
        traffic_export_filename("json", 1_700_000_000),
        "traffic-stats-20231114-221320.json"
    );
    assert_eq!(
        traffic_export_filename("CSV", 1_700_000_000),
        "traffic-stats-20231114-221320.csv"
    );
    assert_eq!(
        traffic_export_filename("json", 0),
        "traffic-stats-00000000-000000.json"
    );
    assert_eq!(
        traffic_export_default_path("C:\\cfg", "json", 1_700_000_000),
        "C:\\cfg\\exports\\traffic-stats-20231114-221320.json"
    );
    assert_eq!(
        traffic_export_default_path("/home/user/.linkpilot", "csv", 1_700_000_000),
        "/home/user/.linkpilot/exports/traffic-stats-20231114-221320.csv"
    );
    assert_eq!(
        traffic_export_default_path("", "csv", 1_700_000_000),
        "traffic-stats-20231114-221320.csv"
    );
    assert_eq!(
        traffic_export_path_with_format("C:\\out\\traffic.json", "csv"),
        "C:\\out\\traffic.csv"
    );
    assert_eq!(
        traffic_export_path_with_format("C:\\out\\traffic", "json"),
        "C:\\out\\traffic.json"
    );
    assert_eq!(traffic_export_path_with_format("", "csv"), "");
}

#[test]
fn traffic_closed_filter_values_and_query_filter() {
    let rows = vec![
        TrafficClosedConnection {
            id: 1,
            process: "chrome.exe".into(),
            domain: "example.com".into(),
            target: "example.com:443".into(),
            outbound: "proxy-a".into(),
            adapter: "Wi-Fi".into(),
            rule_attribution: Some(linkpilot_ipc::TrafficRuleAttribution {
                rule_set_name: "Ads".into(),
                ..Default::default()
            }),
            ..Default::default()
        },
        TrafficClosedConnection {
            id: 2,
            process: "curl.exe".into(),
            target: "10.0.0.1:80".into(),
            outbound: "direct".into(),
            adapter: "Ethernet".into(),
            ..Default::default()
        },
        TrafficClosedConnection {
            id: 3,
            process: "svc.exe".into(),
            domain: "cdn.test".into(),
            outbound: "proxy-b".into(),
            adapter: String::new(),
            ..Default::default()
        },
    ];
    let values = traffic_closed_filter_values(&rows);
    assert_eq!(values.processes, vec!["chrome.exe", "curl.exe", "svc.exe"]);
    assert_eq!(values.domains, vec!["cdn.test", "example.com"]);
    assert_eq!(values.outbounds, vec!["direct", "proxy-a", "proxy-b"]);
    assert_eq!(values.adapters, vec!["Ethernet", "Wi-Fi"]);

    assert_eq!(
        filter_traffic_closed_rows(&rows, "", "", "", "", "").len(),
        3
    );
    let by_query = filter_traffic_closed_rows(&rows, "ADS", "", "", "", "");
    assert_eq!(
        by_query.iter().map(|row| row.id).collect::<Vec<_>>(),
        vec![1]
    );
    let missing_domain = filter_traffic_closed_rows(&rows, "10.0.0.1", "", "", "", "");
    assert_eq!(
        missing_domain.iter().map(|row| row.id).collect::<Vec<_>>(),
        vec![2]
    );
    let combined =
        filter_traffic_closed_rows(&rows, "", "chrome.exe", "example.com", "proxy-a", "Wi-Fi");
    assert_eq!(
        combined.iter().map(|row| row.id).collect::<Vec<_>>(),
        vec![1]
    );
    assert!(filter_traffic_closed_rows(&rows, "nomatch", "", "", "", "").is_empty());
}

#[test]
fn traffic_closed_sorting_and_totals() {
    let rows = vec![
        TrafficClosedConnection {
            id: 1,
            process: "zeta.exe".into(),
            domain: "b.test".into(),
            outbound: "direct".into(),
            adapter: "Ethernet".into(),
            ended_at: "2026-12-22T01:00:00Z".into(),
            duration_ms: 200,
            bytes_up: 10,
            bytes_down: 90,
            ..Default::default()
        },
        TrafficClosedConnection {
            id: 2,
            process: "Alpha.exe".into(),
            domain: "a.test".into(),
            outbound: "proxy".into(),
            adapter: "Wi-Fi".into(),
            ended_at: "2026-12-22T01:05:00Z".into(),
            duration_ms: 100,
            bytes_up: i64::MAX,
            bytes_down: 10,
            ..Default::default()
        },
        TrafficClosedConnection {
            id: 3,
            process: "beta.exe".into(),
            domain: "c.test".into(),
            outbound: "proxy".into(),
            adapter: "Wi-Fi".into(),
            ended_at: "2026-12-22T01:03:00Z".into(),
            duration_ms: 100,
            bytes_up: 50,
            bytes_down: 50,
            ..Default::default()
        },
    ];
    assert_eq!(traffic_closed_total_bytes(&rows[0]), 100);
    assert_eq!(traffic_closed_total_bytes(&rows[1]), i64::MAX);
    let totals = TrafficTotals {
        download_bytes: 100,
        upload_bytes: 50,
        total_bytes: 400,
    };
    assert_eq!(traffic_totals_total_bytes(&totals), 400);
    let fallback = TrafficTotals {
        download_bytes: 100,
        upload_bytes: 50,
        total_bytes: 20,
    };
    assert_eq!(traffic_totals_total_bytes(&fallback), 150);

    let mut sorted = rows.clone();
    sort_traffic_closed_rows(&mut sorted, TrafficDetailSortKey::EndedAt, false);
    assert_eq!(
        sorted.iter().map(|row| row.id).collect::<Vec<_>>(),
        vec![2, 3, 1]
    );
    sort_traffic_closed_rows(&mut sorted, TrafficDetailSortKey::EndedAt, true);
    assert_eq!(
        sorted.iter().map(|row| row.id).collect::<Vec<_>>(),
        vec![1, 3, 2]
    );
    sort_traffic_closed_rows(&mut sorted, TrafficDetailSortKey::Process, true);
    assert_eq!(
        sorted.iter().map(|row| row.id).collect::<Vec<_>>(),
        vec![2, 3, 1]
    );
    sort_traffic_closed_rows(&mut sorted, TrafficDetailSortKey::Traffic, false);
    assert_eq!(
        sorted.iter().map(|row| row.id).collect::<Vec<_>>(),
        vec![2, 3, 1]
    );
    // Equal keys fall back to the row id so refreshes keep a stable order.
    sort_traffic_closed_rows(&mut sorted, TrafficDetailSortKey::Duration, true);
    assert_eq!(
        sorted.iter().map(|row| row.id).collect::<Vec<_>>(),
        vec![2, 3, 1]
    );
}

#[test]
fn traffic_trend_summary_range_limited_empty_and_chart() {
    assert_eq!(TrafficTrendRange::default(), TrafficTrendRange::FiveMinutes);
    assert_eq!(TrafficTrendRange::FiveMinutes.seconds(), 300);
    assert_eq!(TrafficTrendRange::Hour.seconds(), 3600);
    assert_eq!(TrafficTrendRange::Day.seconds(), 86_400);
    assert_eq!(TrafficTrendRange::Week.seconds(), 604_800);
    assert_eq!(TrafficTrendRange::FiveMinutes.label(Lang::En), "5m");
    assert_eq!(
        TrafficDetailSortKey::default(),
        TrafficDetailSortKey::EndedAt
    );
    assert_eq!(TrafficDetailSortKey::Traffic.label(Lang::Zh), "流量");

    assert_eq!(traffic_history_peak(&[]), None);
    let history = vec![
        TrafficRatePoint {
            at: "2026-12-22T00:50:00Z".into(),
            download_bps: 300.0,
            upload_bps: 5.0,
        },
        TrafficRatePoint {
            at: "2026-12-22T01:00:00Z".into(),
            download_bps: 100.0,
            upload_bps: 50.0,
        },
        TrafficRatePoint {
            at: "2026-12-22T01:01:00Z".into(),
            download_bps: 200.0,
            upload_bps: 25.0,
        },
        TrafficRatePoint {
            at: "2026-12-22T01:02:00Z".into(),
            download_bps: f64::NAN,
            upload_bps: -4.0,
        },
    ];
    let peak = traffic_history_peak(&history).expect("peak");
    assert_eq!(peak, (300.0, 50.0));

    let empty = traffic_trend_summary(&[], TrafficTrendRange::Hour);
    assert!(empty.points.is_empty());
    assert_eq!(empty.requested_seconds, 3600);
    assert!(!empty.limited);
    assert!(traffic_trend_chart(&empty).download.is_empty());

    let five = traffic_trend_summary(&history, TrafficTrendRange::FiveMinutes);
    assert_eq!(five.points.len(), 3);
    assert_eq!(five.span_seconds, 120);
    assert!(five.limited);
    assert_eq!(five.download_peak_bps, 200.0);
    assert_eq!(five.upload_peak_bps, 50.0);
    assert_eq!(five.download_average_bps, 100.0);
    assert_eq!(five.upload_average_bps, 25.0);
    assert_eq!(five.latest_at, "2026-12-22T01:02:00Z");

    let hour = traffic_trend_summary(&history, TrafficTrendRange::Hour);
    assert_eq!(hour.points.len(), 4);
    assert_eq!(hour.span_seconds, 720);
    assert!(hour.limited);
    assert_eq!(hour.download_peak_bps, 300.0);

    let full_five_min = traffic_trend_summary(
        &[
            TrafficRatePoint {
                at: "2026-12-22T00:57:00Z".into(),
                download_bps: 100.0,
                upload_bps: 50.0,
            },
            TrafficRatePoint {
                at: "2026-12-22T01:02:00Z".into(),
                download_bps: 200.0,
                upload_bps: 100.0,
            },
        ],
        TrafficTrendRange::FiveMinutes,
    );
    assert_eq!(full_five_min.span_seconds, 300);
    assert!(!full_five_min.limited);

    let chart = traffic_trend_chart(&full_five_min);
    assert_eq!(chart.max_bps, 200.0);
    assert_eq!(chart.download.len(), 2);
    assert_eq!(chart.download[0], (0.0, 0.5));
    assert_eq!(chart.download[1], (1.0, 1.0));
    assert_eq!(chart.upload[0], (0.0, 0.25));
    assert_eq!(chart.upload[1], (1.0, 0.5));

    let single = traffic_trend_summary(
        &[TrafficRatePoint {
            at: "2026-12-22T01:02:00Z".into(),
            download_bps: 0.0,
            upload_bps: 0.0,
        }],
        TrafficTrendRange::Week,
    );
    let single_chart = traffic_trend_chart(&single);
    assert_eq!(single_chart.max_bps, 0.0);
    assert_eq!(single_chart.download, vec![(0.5, 0.0)]);
    assert!(single.limited);
}

#[test]
fn dns_export_paths_are_timestamped_and_keep_format_extension() {
    assert_eq!(
        dns_export_filename("json", 1_700_000_000),
        "dns-records-20231114-221320.json"
    );
    assert_eq!(
        dns_export_filename("CSV", 1_700_000_000),
        "dns-records-20231114-221320.csv"
    );
    assert_eq!(
        dns_export_filename("json", 0),
        "dns-records-00000000-000000.json"
    );
    assert_eq!(
        dns_export_default_path("C:\\cfg", "json", 1_700_000_000),
        "C:\\cfg\\exports\\dns-records-20231114-221320.json"
    );
    assert_eq!(
        dns_export_default_path("/home/u/.linkpilot", "csv", 1_700_000_000),
        "/home/u/.linkpilot/exports/dns-records-20231114-221320.csv"
    );
    assert_eq!(
        dns_export_default_path("", "csv", 1_700_000_000),
        "dns-records-20231114-221320.csv"
    );
    assert_eq!(
        dns_export_config_dir("C:\\Users\\x\\.linkpilot\\settings.json"),
        "C:\\Users\\x\\.linkpilot"
    );
    assert_eq!(dns_export_config_dir(""), "");
    assert_eq!(
        dns_export_path_with_format("C:\\out\\records.json", "csv"),
        "C:\\out\\records.csv"
    );
    assert_eq!(
        dns_export_path_with_format("C:\\out\\records", "json"),
        "C:\\out\\records.json"
    );
    assert_eq!(dns_export_path_with_format("", "csv"), "");
}

#[test]
fn tray_icon_is_rgba_with_transparent_corners() {
    let icon = tray_icon().expect("icon");
    assert_eq!(icon.size(), (64, 64));
    let rgba = icon.rgba();
    assert_eq!(rgba[3], 0);
    let center = (32 * 64 + 32) * 4;
    assert_eq!(rgba[center + 3], 255);
}

#[test]
fn tray_icon_and_windows_icon_assets_match() {
    fn le_u16(bytes: &[u8], offset: usize) -> u16 {
        u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
    }
    fn le_u32(bytes: &[u8], offset: usize) -> u32 {
        u32::from_le_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ])
    }

    let repo = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let ico = std::fs::read(repo.join("desktop/build/windows/icon.ico")).expect("icon.ico");
    assert_eq!(le_u16(&ico, 0), 0);
    assert_eq!(le_u16(&ico, 2), 1);
    let count = usize::from(le_u16(&ico, 4));
    assert!(count >= 9, "icon.ico should hold the multi-size icon set");

    let mut rgba_64 = None;
    let mut png_256 = None;
    for index in 0..count {
        let entry = 6 + index * 16;
        let width = if ico[entry] == 0 {
            256
        } else {
            usize::from(ico[entry])
        };
        let height = if ico[entry + 1] == 0 {
            256
        } else {
            usize::from(ico[entry + 1])
        };
        let bit_count = le_u16(&ico, entry + 6);
        let size = le_u32(&ico, entry + 8) as usize;
        let offset = le_u32(&ico, entry + 12) as usize;
        let image = &ico[offset..offset + size];
        if width == 64 && height == 64 && bit_count == 32 && le_u32(image, 0) == 40 {
            let header_size = le_u32(image, 0) as usize;
            let header_width = i32::from_le_bytes(image[4..8].try_into().unwrap());
            let header_height = i32::from_le_bytes(image[8..12].try_into().unwrap()) / 2;
            assert_eq!((header_width, header_height), (64, 64));
            let pixels = &image[header_size..header_size + 64 * 64 * 4];
            let mut rgba = vec![0_u8; 64 * 64 * 4];
            for y in 0..64 {
                let source_row = (63 - y) * 64 * 4;
                for x in 0..64 {
                    let source = source_row + x * 4;
                    let target = (y * 64 + x) * 4;
                    rgba[target] = pixels[source + 2];
                    rgba[target + 1] = pixels[source + 1];
                    rgba[target + 2] = pixels[source];
                    rgba[target + 3] = pixels[source + 3];
                }
            }
            rgba_64 = Some(rgba);
        }
        if width == 256
            && height == 256
            && image.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A])
        {
            png_256 = Some(image.to_vec());
        }
    }

    let tray = tray_icon().expect("tray icon");
    assert_eq!(tray.size(), (64, 64));
    let rgba_64 = rgba_64.expect("64px DIB entry in icon.ico");
    assert_eq!(tray.rgba(), rgba_64.as_slice());

    let appicon = std::fs::read(repo.join("desktop/build/appicon.png")).expect("appicon.png");
    assert_eq!(
        png_256.as_deref().expect("256px PNG entry in icon.ico"),
        appicon.as_slice()
    );

    let copy = std::fs::read(repo.join("support/icon.ico")).expect("support/icon.ico");
    assert_eq!(
        copy, ico,
        "support/icon.ico must match the master Windows icon.ico"
    );
}

#[test]
fn page_bounds_clamps_pages_and_reports_ranges() {
    let empty = page_bounds(0, 3, 20);
    assert_eq!(empty.total, 0);
    assert_eq!(empty.pages, 0);
    assert_eq!(empty.page, 0);
    assert_eq!((empty.start, empty.end), (0, 0));

    let first = page_bounds(45, 0, 20);
    assert_eq!((first.pages, first.page), (3, 0));
    assert_eq!((first.start, first.end), (0, 20));

    let last = page_bounds(45, 2, 20);
    assert_eq!((last.pages, last.page), (3, 2));
    assert_eq!((last.start, last.end), (40, 45));

    let clamped = page_bounds(45, 99, 20);
    assert_eq!(clamped.page, 2, "out-of-range pages clamp to the last page");
    assert_eq!((clamped.start, clamped.end), (40, 45));

    let exact = page_bounds(20, 1, 20);
    assert_eq!(exact.page, 0);
    assert_eq!((exact.start, exact.end), (0, 20));

    let zero_size = page_bounds(3, 1, 0);
    assert_eq!(zero_size.pages, 3, "page size is clamped to at least one");
    assert_eq!((zero_size.start, zero_size.end), (1, 2));
}

#[test]
fn log_entry_event_entry_maps_structured_fields() {
    let entry = log_entry_event_entry(
        42,
        "2026-12-23T10:03:04+08:00",
        &LogEntryEvent {
            time: "2026-12-23T10:03:04+08:00".into(),
            level: "warn".into(),
            source: "system_proxy".into(),
            event: "startup_recovery_notice".into(),
            message: "检测到残留代理设置，已恢复为系统直连".into(),
        },
    );
    assert_eq!(entry.seq, 42);
    assert_eq!(entry.topic, "logs.entry");
    assert_eq!(entry.emitted_at, "2026-12-23T10:03:04+08:00");
    assert_eq!(entry.source, "system_proxy");
    assert_eq!(entry.kind, "startup_recovery_notice");
    assert_eq!(entry.level, EventLevel::Warning);
    assert_eq!(entry.message, "检测到残留代理设置，已恢复为系统直连");
    assert!(entry.detail.is_empty());
    assert_eq!(event_source_label(Lang::Zh, "system_proxy"), "系统代理");
    assert_eq!(event_source_label(Lang::En, "system_proxy"), "System proxy");
    assert_eq!(event_source_label(Lang::Zh, "logs"), "日志");
    assert_eq!(event_source_label(Lang::En, "support_log"), "Support log");

    let fallback = log_entry_event_entry(
        43,
        "2026-12-23T10:03:05+08:00",
        &LogEntryEvent {
            level: "error".into(),
            ..Default::default()
        },
    );
    assert_eq!(fallback.source, "log");
    assert_eq!(fallback.kind, "log");
    assert_eq!(fallback.message, "log");
    assert_eq!(fallback.emitted_at, "2026-12-23T10:03:05+08:00");
    assert_eq!(fallback.level, EventLevel::Error);
}

#[test]
fn notification_event_entry_extracts_message_and_level() {
    let failed = notification_event_entry(&EventNotification {
        seq: 7,
        topic: "diagnostics.result".into(),
        emitted_at: "2026-12-23T10:03:04+08:00".into(),
        data: json!({
            "state": "error",
            "completed": 1,
            "total": 2,
            "error": "probe timeout"
        }),
    });
    assert_eq!(failed.source, "diagnostics");
    assert_eq!(failed.kind, "result");
    assert_eq!(failed.level, EventLevel::Error);
    assert!(failed.message.contains("1/2"));
    assert!(failed.message.contains("probe timeout"));
    assert!(failed.detail.contains("probe timeout"));

    let tooltip = event_entry_tooltip(Lang::Zh, &failed);
    assert!(tooltip.contains("事件: diagnostics.result"));
    assert!(tooltip.contains("来源: 诊断 · result · 错误"));
    assert!(tooltip.contains("详情:"));
    let aria = event_entry_aria_label(Lang::En, &failed);
    assert!(aria.starts_with("Event #7 · Error · Diagnostics · "));

    let engine = notification_event_entry(&EventNotification {
        seq: 8,
        topic: "engine.status".into(),
        emitted_at: "2026-12-23T10:03:05+08:00".into(),
        data: json!({"phase": "running", "mode": "tun"}),
    });
    assert_eq!(engine.level, EventLevel::Success);
    assert_eq!(engine.message, "running · tun");
}

#[test]
fn routing_tools_simulation_field_parser_normalizes_and_localizes_errors() {
    let parsed = parse_routing_tools_sim_fields(
        Lang::En,
        "  https://EXAMPLE.com:8443/path?x=1 ",
        " 203.0.113.9 ",
        r" C:\Tools\chrome.exe ",
        " 8443 ",
    )
    .expect("valid URL, IP, process path and matching port");
    assert_eq!(
        parsed,
        (
            "https://EXAMPLE.com:8443/path?x=1".to_string(),
            "203.0.113.9".to_string(),
            r"C:\Tools\chrome.exe".to_string(),
            Some(8443),
        )
    );
    assert_eq!(
        parse_routing_tools_sim_fields(Lang::Zh, " example.com ", "", "", "  ").unwrap(),
        (
            "example.com".to_string(),
            String::new(),
            String::new(),
            None
        )
    );
    assert_eq!(
        parse_routing_tools_sim_fields(Lang::En, "", "", "chrome.exe", "443").unwrap(),
        (
            String::new(),
            String::new(),
            "chrome.exe".to_string(),
            Some(443)
        )
    );

    let empty = parse_routing_tools_sim_fields(Lang::En, " ", " ", " ", "").unwrap_err();
    assert_eq!(empty, "Enter a domain or URL, IP, or process name");
    let empty_zh = parse_routing_tools_sim_fields(Lang::Zh, "", "", "", "").unwrap_err();
    assert_eq!(empty_zh, "请至少填写域名/URL、IP 或进程名之一");

    for port in ["0", "65536", "12a", "-1", "443.0"] {
        let error =
            parse_routing_tools_sim_fields(Lang::En, "example.com", "", "", port).unwrap_err();
        assert_eq!(error, "Port must be an integer from 1 to 65535");
    }
    assert_eq!(
        parse_routing_tools_sim_fields(Lang::Zh, "example.com", "", "", "0").unwrap_err(),
        "端口必须是 1–65535 的整数"
    );

    let cases = [
        (
            "https://example.com/a b",
            "",
            "",
            "",
            "URL cannot contain whitespace or control characters",
        ),
        (
            "ftp://example.com/",
            "",
            "",
            "",
            "Only HTTP and HTTPS URLs are supported",
        ),
        (
            "https://user@example.com/",
            "",
            "",
            "",
            "URL cannot contain credentials",
        ),
        ("https://", "", "", "", "URL is missing a host"),
        (
            "https://example.com:8443/",
            "",
            "",
            "9443",
            "URL port does not match the port field",
        ),
        (
            "https://203.0.113.7/",
            "203.0.113.8",
            "",
            "",
            "URL host IP does not match the IP field",
        ),
        ("", "999.1.1.1", "", "", "Enter a valid single IP address"),
        (
            "example.com/path",
            "",
            "",
            "",
            "Invalid domain; do not include a scheme, port, path or wildcard",
        ),
        (
            "",
            "",
            r"C:\Tools\",
            "",
            "Process path must point to an executable file",
        ),
        (
            "",
            "",
            r"C:\Tools\bad:name.exe",
            "",
            "Process name cannot contain a path, colon or control characters",
        ),
    ];
    for (domain, ip, process, port, expected) in cases {
        let error =
            parse_routing_tools_sim_fields(Lang::En, domain, ip, process, port).unwrap_err();
        assert_eq!(
            error, expected,
            "input: {domain:?} {ip:?} {process:?} {port:?}"
        );
    }
}

#[test]
fn routing_tools_labels_cover_sources_conflicts_steps_and_diffs() {
    assert_eq!(routing_config_source_label(Lang::Zh, "saved"), "已保存配置");
    assert_eq!(
        routing_config_source_label(Lang::En, "draft"),
        "Draft configuration"
    );
    assert_eq!(routing_config_source_label(Lang::En, "custom"), "custom");

    assert_eq!(routing_conflict_severity_label(Lang::En, "error"), "Error");
    assert_eq!(routing_conflict_severity_label(Lang::Zh, "warning"), "警告");
    assert_eq!(
        routing_conflict_kind_label(Lang::En, "duplicate"),
        "Duplicate"
    );
    assert_eq!(
        routing_conflict_kind_label(Lang::En, "rule_set_overlap"),
        "Rule set overlap"
    );
    assert_eq!(
        routing_conflict_code_label(Lang::En, "duplicate_different_outbound"),
        "Duplicate rule with a different outbound"
    );
    assert_eq!(
        routing_conflict_resolution_label(Lang::En, "reorder_or_narrow"),
        "Reorder or narrow the match"
    );
    assert_eq!(
        routing_conflict_resolution_label(Lang::Zh, "merge_or_remove"),
        "合并或删除"
    );

    let outbounds = vec![Outbound {
        id: "nic_wifi".into(),
        label: "Wi-Fi".into(),
    }];
    let rule = RoutingRule {
        match_type: "domain".into(),
        value: " example.com ".into(),
        outbound: "nic_wifi".into(),
        ..Default::default()
    };
    assert_eq!(
        routing_rule_brief(Lang::En, &rule),
        r#"domain "example.com""#
    );
    assert_eq!(
        routing_rule_summary_label(Lang::En, &rule, &outbounds),
        r#"domain "example.com" → Wi-Fi"#
    );
    let disabled = RoutingRule {
        disabled: true,
        outbound: "nic_ethernet".into(),
        ..rule.clone()
    };
    assert_eq!(
        routing_rule_summary_label(Lang::En, &disabled, &outbounds),
        r#"domain "example.com" → ethernet (disabled)"#
    );

    let conflict = RoutingConflict {
        rule_set_name: "Ads".into(),
        rule_set_priority: 2,
        entry_kind: "domain_suffix".into(),
        entry_value: "ads.example".into(),
        rule_index: 1,
        rule: Some(rule.clone()),
        ..Default::default()
    };
    assert_eq!(
        routing_conflict_subject_label(Lang::En, &conflict),
        r#"Rule set "Ads" (#2) domain suffix "ads.example" ↔ Manual rule #1 · domain "example.com""#
    );
    let fallback_set = RoutingConflict {
        rule_set_id: "set-1".into(),
        other_rule_index: 3,
        ..Default::default()
    };
    assert_eq!(
        routing_conflict_subject_label(Lang::En, &fallback_set),
        r#"Rule set "set-1" ↔ Manual rule #3"#
    );

    assert_eq!(routing_rule_set_status_label(Lang::En, "active"), "Active");
    assert_eq!(
        routing_rule_set_status_label(Lang::En, "not_downloaded"),
        "Not downloaded"
    );

    assert_eq!(
        routing_simulation_step_kind_label(Lang::Zh, "rule_set"),
        "规则集"
    );
    assert_eq!(
        routing_simulation_outcome_label(Lang::En, "carved_out_by_manual_rule"),
        "Excepted by manual rule"
    );

    let blocked_step = RoutingSimulationStep {
        sequence: 1,
        kind: "rule_set".into(),
        outcome: "blocked_by_higher_rule_set".into(),
        outbound: "direct".into(),
        rule_set_id: "s1".into(),
        rule_set_name: "Ads".into(),
        rule_set_priority: 3,
        entry_kind: "domain".into(),
        entry_value: "ads.example".into(),
        blocked_by_rule_set_name: "Priority".into(),
        blocked_by_rule_set_index: 2,
        ..Default::default()
    };
    assert_eq!(
        routing_simulation_step_target_label(Lang::En, &blocked_step),
        r#"Rule set "Ads" (#3) · exact domain "ads.example""#
    );
    assert_eq!(
        routing_simulation_step_detail_label(Lang::En, &blocked_step, &outbounds),
        "Blocked by higher-priority rule set (Priority #2) · → Direct"
    );
    let matched_step = RoutingSimulationStep {
        sequence: 2,
        kind: "rule".into(),
        outcome: "matched".into(),
        outbound: "nic_wifi".into(),
        rule_index: 2,
        rule: Some(rule.clone()),
        ..Default::default()
    };
    assert_eq!(
        routing_simulation_step_target_label(Lang::En, &matched_step),
        r#"Manual rule #2 · domain "example.com""#
    );
    assert_eq!(
        routing_simulation_step_detail_label(Lang::En, &matched_step, &outbounds),
        "Matched → Wi-Fi"
    );
    let earlier_step = RoutingSimulationStep {
        kind: "rule".into(),
        outcome: "blocked_by_earlier_rule".into(),
        outbound: "nic_ethernet".into(),
        rule_index: 1,
        blocked_by_rule_index: 1,
        ..Default::default()
    };
    assert_eq!(
        routing_simulation_step_detail_label(Lang::En, &earlier_step, &outbounds),
        "Blocked by earlier rule #1 · → ethernet"
    );
    let default_step = RoutingSimulationStep {
        kind: "default".into(),
        outcome: "default".into(),
        outbound: "aggregation".into(),
        ..Default::default()
    };
    assert_eq!(
        routing_simulation_step_target_label(Lang::En, &default_step),
        "Default outbound"
    );
    assert_eq!(
        routing_simulation_step_detail_label(Lang::En, &default_step, &outbounds),
        "Default fallback → Multi-NIC Aggregation"
    );
    let no_match = RoutingSimulationStep {
        outcome: "no_match".into(),
        ..Default::default()
    };
    assert_eq!(
        routing_simulation_step_detail_label(Lang::En, &no_match, &outbounds),
        "No match"
    );

    assert_eq!(routing_diff_status_label(Lang::En, "modified"), "Modified");
    assert_eq!(routing_diff_change_label(Lang::Zh, "disabled"), "启用状态");
    assert_eq!(routing_diff_change_label(Lang::En, "outbound"), "Outbound");
    assert_eq!(routing_diff_position_label(2, 3), "#2 → #3");
    assert_eq!(routing_diff_position_label(2, 0), "#2 → —");
    assert_eq!(routing_diff_position_label(0, 3), "— → #3");
    assert_eq!(routing_diff_position_label(0, 0), "—");
}
