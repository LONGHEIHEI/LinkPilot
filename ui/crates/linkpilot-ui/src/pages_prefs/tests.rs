//! Unit tests for preference validation, pages and source guards.

use super::appearance_validation::*;
use super::*;
use crate::util::*;
use cpui::Tone;
use linkpilot_ipc::{
    AdapterView, AppSettings, DNSEndpoint, DNSResolverStatus, DnsDomainRule, DnsHost,
    DnsRewriteRule, LocalDoHStatus,
};
use serde_json::json;

fn valid_settings() -> AppSettings {
    AppSettings {
        default_outbound: "aggregation".into(),
        mode: "tun".into(),
        language: "zh".into(),
        update_channel: Some("stable".into()),
        socks_port: 10800,
        http_port: 10801,
        tun_stack: "system".into(),
        dns_server: "1.1.1.1".into(),
        dns_policy: "auto".into(),
        dns_egress_mode: "auto".into(),
        autostart: true,
        auto_start_engine: true,
        ..Default::default()
    }
}

#[test]
fn settings_validator_accepts_baseline_and_rejects_bad_basics() {
    assert!(validate_settings_draft(&valid_settings()).is_ok());

    let mut outbound_empty = valid_settings();
    outbound_empty.default_outbound.clear();
    assert!(validate_settings_draft(&outbound_empty).is_ok());

    let mut bad_outbound = valid_settings();
    bad_outbound.default_outbound = "not-an-outbound".into();
    assert!(validate_settings_draft(&bad_outbound).is_err());
    bad_outbound.default_outbound = "nic_usb".into();
    assert!(validate_settings_draft(&bad_outbound).is_ok());
    bad_outbound.default_outbound = format!("nic_{}", "a".repeat(260));
    assert!(validate_settings_draft(&bad_outbound).is_err());
    bad_outbound.default_outbound = "di\nrect".into();
    assert!(validate_settings_draft(&bad_outbound).is_err());

    let mut bad_ports = valid_settings();
    bad_ports.socks_port = 0;
    assert!(validate_settings_draft(&bad_ports).is_err());
    bad_ports = valid_settings();
    bad_ports.http_port = 65535;
    assert!(validate_settings_draft(&bad_ports).is_err());
    bad_ports = valid_settings();
    bad_ports.http_port = bad_ports.socks_port;
    assert!(validate_settings_draft(&bad_ports).is_err());

    let mut bad_stack = valid_settings();
    bad_stack.tun_stack = "".into();
    assert!(validate_settings_draft(&bad_stack).is_ok());
    bad_stack.tun_stack = "bogus".into();
    assert!(validate_settings_draft(&bad_stack).is_err());

    let mut bad_lang = valid_settings();
    bad_lang.language = "fr".into();
    assert!(validate_settings_draft(&bad_lang).is_err());

    let mut bad_channel = valid_settings();
    bad_channel.update_channel = Some("beta".into());
    assert!(validate_settings_draft(&bad_channel).is_err());
    bad_channel.update_channel = Some("".into());
    assert!(validate_settings_draft(&bad_channel).is_ok());
    bad_channel.update_channel = None;
    assert!(validate_settings_draft(&bad_channel).is_ok());

    let mut bad_engine = valid_settings();
    bad_engine.autostart = false;
    bad_engine.auto_start_engine = true;
    assert!(validate_settings_draft(&bad_engine).is_err());
    bad_engine.auto_start_engine = false;
    assert!(validate_settings_draft(&bad_engine).is_ok());
}

#[test]
fn settings_validator_checks_dns_lists() {
    let mut dns = valid_settings();
    dns.dns_server = "not-an-ip".into();
    assert!(validate_settings_draft(&dns).is_err());
    dns.dns_servers = Some(vec!["1.1.1.1".into(), "2001:4860:4860::8888".into()]);
    assert!(validate_settings_draft(&dns).is_ok());
    dns.dns_servers = Some(vec!["0.0.0.0".into()]);
    assert!(validate_settings_draft(&dns).is_err());
    dns.dns_servers = Some(vec!["224.0.0.1".into()]);
    assert!(validate_settings_draft(&dns).is_err());
    dns.dns_servers = Some(vec!["169.254.1.1".into()]);
    assert!(validate_settings_draft(&dns).is_err());
    dns.dns_servers = Some(vec!["fe80::1".into()]);
    assert!(validate_settings_draft(&dns).is_err());
    dns.dns_servers = Some(vec!["127.0.0.1".into(), "::1".into()]);
    assert!(validate_settings_draft(&dns).is_ok());
    dns.dns_servers = Some(Vec::new());
    assert!(validate_settings_draft(&dns).is_err());
    dns.dns_servers = Some(
        (0..17)
            .map(|index| format!("10.0.0.{}", index + 1))
            .collect(),
    );
    assert!(validate_settings_draft(&dns).is_err());

    let mut doh = valid_settings();
    doh.doh_servers = Some(vec![
        "https://dns.google/dns-query".into(),
        "https://1.1.1.1/dns-query".into(),
        "https://[2606:4700:4700::1111]/dns-query".into(),
    ]);
    assert!(validate_settings_draft(&doh).is_ok());
    for bad in [
        "http://dns.google/dns-query",
        "https://user@dns.google/dns-query",
        "https://dns.google/dns-query#frag",
        "https://dns.google:0/dns-query",
        "https://dns.google:70000/dns-query",
        "https://169.254.1.1/dns-query",
        "https://-bad.example/dns-query",
        "https://",
    ] {
        doh.doh_servers = Some(vec![bad.into()]);
        assert!(
            validate_settings_draft(&doh).is_err(),
            "expected reject: {bad}"
        );
    }

    let mut dot = valid_settings();
    dot.dot_servers = Some(vec!["tls://dns.google".into(), "tls://1.1.1.1:853".into()]);
    assert!(validate_settings_draft(&dot).is_ok());
    for bad in [
        "https://dns.google",
        "tls://user@dns.google",
        "tls://dns.google/",
        "tls://dns.google?x=1",
        "tls://dns.google#frag",
        "tls://dns.google:0",
        "tls://123.456",
        "tls://",
    ] {
        dot.dot_servers = Some(vec![bad.into()]);
        assert!(
            validate_settings_draft(&dot).is_err(),
            "expected reject: {bad}"
        );
    }

    let mut custom = valid_settings();
    custom.dns_policy = "custom".into();
    assert!(validate_settings_draft(&custom).is_err());
    custom.doh_servers = Some(vec!["https://dns.google/dns-query".into()]);
    assert!(validate_settings_draft(&custom).is_ok());

    let mut doh_policy = valid_settings();
    doh_policy.dns_policy = "doh".into();
    assert!(validate_settings_draft(&doh_policy).is_err());
    doh_policy.doh_servers = Some(vec!["https://dns.google/dns-query".into()]);
    assert!(validate_settings_draft(&doh_policy).is_ok());

    let mut dot_policy = valid_settings();
    dot_policy.dns_policy = "dot".into();
    assert!(validate_settings_draft(&dot_policy).is_err());
    dot_policy.dot_servers = Some(vec!["tls://dns.google".into()]);
    assert!(validate_settings_draft(&dot_policy).is_ok());

    let mut bad_policy = valid_settings();
    bad_policy.dns_policy = "unknown".into();
    assert!(validate_settings_draft(&bad_policy).is_err());
}

#[test]
fn settings_validator_checks_dns_egress() {
    let mut egress = valid_settings();
    egress.dns_egress_mode = "adapter".into();
    assert!(validate_settings_draft(&egress).is_err());
    egress.dns_adapter_id = Some("  nic_ethernet ".into());
    assert!(validate_settings_draft(&egress).is_ok());
    egress.dns_adapter_id = Some(format!("a{}", "b".repeat(256)));
    assert!(validate_settings_draft(&egress).is_err());
    egress.dns_adapter_id = Some("nic\0bad".into());
    assert!(validate_settings_draft(&egress).is_err());
    egress.dns_egress_mode = "system".into();
    assert!(validate_settings_draft(&egress).is_err());
    egress.dns_adapter_id = None;
    assert!(validate_settings_draft(&egress).is_ok());
    egress.dns_egress_mode = "bogus".into();
    assert!(validate_settings_draft(&egress).is_err());
}

#[test]
fn pages_filter_virtual_adapters_with_shared_visibility_helper() {
    let pages = crate::test_sources::pages_source();
    let overview = pages
        .split("fn page_overview(")
        .nth(1)
        .expect("page_overview exists")
        .split("fn page_blocked(")
        .next()
        .expect("overview body");
    assert!(overview.contains("hidden_adapter_count(&self.adapters, hide_virtual)"));
    assert!(overview.contains("hidden_selected_adapter_count(&self.adapters, hide_virtual)"));
    assert!(overview.contains("已隐藏 {hidden_count} 张虚拟网卡"));
    assert!(overview.contains("Turn off “Hide virtual adapters” in Settings"));
    assert!(overview.contains("visible_adapter_indices(&self.adapters, hide_virtual)"));
    let blocked = pages
        .split("fn page_blocked(")
        .nth(1)
        .expect("page_blocked exists")
        .split("fn page_connections(")
        .next()
        .expect("blocked body");
    assert!(
        blocked.contains("visible_adapters(&self.adapters, self.hide_virtual_adapters_enabled())")
    );
    let prefs = crate::test_sources::pages_prefs_source();
    let dns = prefs
        .split("// DNS page")
        .nth(1)
        .expect("DNS page exists")
        .split("pub(crate) fn page_appearance")
        .next()
        .expect("DNS body");
    assert!(dns.contains("visible_adapters(&adapters, hide_virtual)"));
    assert!(dns.contains("dns_adapter_options(&visible_adapters, &dns_adapter_selection, lang)"));
    assert!(dns.contains("&self.adapters,"));
}

#[test]
fn dns_mode_and_adapter_options_keep_saved_values() {
    assert_eq!(
        select_options(&DNS_MODE_OPTIONS, Lang::Zh),
        vec![
            ("fakeip".to_string(), "FakeIP".to_string()),
            ("redir-host".to_string(), "Redir-Host".to_string()),
        ]
    );
    assert_eq!(
        select_options(&DNS_MODE_OPTIONS, Lang::En)[1],
        ("redir-host".to_string(), "Redir-Host".to_string())
    );

    let adapters = vec![
        AdapterView {
            id: "Ethernet".into(),
            name: "Ethernet".into(),
            address: "10.0.0.143".into(),
            ..Default::default()
        },
        AdapterView {
            id: "WLAN".into(),
            description: "Wireless".into(),
            ..Default::default()
        },
        AdapterView {
            id: "Ethernet".into(),
            name: "Duplicate".into(),
            address: "10.0.0.2".into(),
            ..Default::default()
        },
    ];
    let zh = dns_adapter_options(&adapters, "Ethernet", Lang::Zh);
    assert_eq!(
        zh,
        vec![
            ("".to_string(), "不指定".to_string()),
            ("Ethernet".to_string(), "Ethernet (10.0.0.143)".to_string()),
            ("WLAN".to_string(), "WLAN (Wireless)".to_string()),
        ]
    );
    let en = dns_adapter_options(&adapters, "nic_legacy", Lang::En);
    assert_eq!(en[0], ("".to_string(), "Not specified".to_string()));
    assert_eq!(
        en.last().unwrap(),
        &(
            "nic_legacy".to_string(),
            "nic_legacy (not in adapter list)".to_string()
        )
    );
    assert_eq!(dns_adapter_options(&adapters, "  ", Lang::En).len(), 3);
}

#[test]
fn settings_validator_checks_dns_mode_and_domain_rules() {
    let mut settings = valid_settings();
    assert!(validate_settings_draft(&settings).is_ok());
    settings.dns_mode = "redir-host".into();
    assert!(validate_settings_draft(&settings).is_ok());
    settings.dns_mode = "bogus".into();
    assert!(validate_settings_draft(&settings).is_err());
    settings.dns_mode = "fakeip".into();

    let raw = vec![
        DnsDomainRule {
            domain: "example.com".into(),
            server: "1.1.1.1".into(),
            address_family: String::new(),
        },
        DnsDomainRule {
            domain: " cn ".into(),
            server: "223.5.5.5".into(),
            address_family: "auto".into(),
        },
        DnsDomainRule {
            domain: "sub.example.com".into(),
            server: "tls://1.1.1.1".into(),
            address_family: "ipv6".into(),
        },
        DnsDomainRule {
            domain: "EXAMPLE.com.".into(),
            server: "8.8.8.8".into(),
            address_family: "prefer_ipv4".into(),
        },
        DnsDomainRule {
            domain: "*.example.com".into(),
            server: "https://1.1.1.1".into(),
            address_family: "auto".into(),
        },
        DnsDomainRule {
            domain: "dot.example.com".into(),
            server: "tcp://[2606:4700:4700::1111]:5353".into(),
            address_family: "ipv4".into(),
        },
    ];
    let normalized = normalize_dns_domain_rules(&raw).expect("valid rules");
    let domains: Vec<&str> = normalized.iter().map(|r| r.domain.as_str()).collect();
    assert_eq!(
        domains,
        vec![
            "sub.example.com",
            "dot.example.com",
            "example.com",
            "*.example.com",
            "*.cn"
        ]
    );
    assert_eq!(normalized[2].server, "8.8.8.8");
    assert_eq!(normalized[2].address_family, "prefer_ipv4");
    assert_eq!(normalized[0].server, "tls://1.1.1.1");
    assert_eq!(normalized[0].address_family, "ipv6");
    assert_eq!(normalized[3].server, "https://1.1.1.1/dns-query");
    assert_eq!(normalized[3].address_family, "auto");
    assert_eq!(normalized[1].server, "tcp://[2606:4700:4700::1111]:5353");
    assert_eq!(normalized[1].address_family, "ipv4");

    let blank_policy = vec![
        DnsDomainRule {
            domain: "v4.example.com".into(),
            server: "   ".into(),
            address_family: " IPv4 ".into(),
        },
        DnsDomainRule {
            domain: "prefer.example.com".into(),
            server: String::new(),
            address_family: "prefer_ipv6".into(),
        },
    ];
    let blank_normalized =
        normalize_dns_domain_rules(&blank_policy).expect("blank upstream allowed for non-auto");
    assert_eq!(blank_normalized[0].address_family, "ipv4");
    assert!(blank_normalized[0].server.is_empty());
    assert_eq!(blank_normalized[1].address_family, "prefer_ipv6");
    assert!(blank_normalized[1].server.is_empty());
    assert!(normalize_dns_domain_rules(&[DnsDomainRule {
        domain: "blank-auto.example.com".into(),
        server: String::new(),
        address_family: "auto".into(),
    }])
    .is_err());
    assert!(normalize_dns_domain_rules(&[DnsDomainRule {
        domain: "bad-family.example.com".into(),
        server: "1.1.1.1".into(),
        address_family: "prefer_v4".into(),
    }])
    .is_err());
    assert_eq!(
        parse_dns_domain_rule_upstream("", "ipv4"),
        Ok(String::new())
    );
    assert_eq!(
        parse_dns_domain_rule_upstream("", "auto"),
        Err("server-required")
    );
    assert!(domain_rule_error_label(Lang::En, "server-required").contains("Auto"));
    assert!(domain_rule_error_label(Lang::Zh, "family-invalid").contains("地址族"));

    for (domain, server) in [
        ("", "1.1.1.1"),
        ("*example.com", "1.1.1.1"),
        ("a.*.example.com", "1.1.1.1"),
        ("2606:4700:4700::1111", "1.1.1.1"),
        ("bad/domain", "1.1.1.1"),
        ("example.com", "tls://dns.google"),
        ("example.com", "0.0.0.0"),
        ("example.com", "1.1.1.1:99999"),
        ("example.com", "https://1.1.1.1:bad/dns-query"),
        ("example.com", "https://123.456/dns-query"),
        ("example.com", "https://1.2.3.4.5/dns-query"),
        ("example.com", "https://-bad.example/dns-query"),
        ("example.com", "https://bad-.example/dns-query"),
        ("example.com", "https://bad_host.example/dns-query"),
        ("example.com", "https://dns..google/dns-query"),
        ("example.com", "https://dns.google../dns-query"),
        ("example.com", "https://[dns.google]/dns-query"),
        ("example.com", "https://dns.google/dns-query#frag"),
        ("example.com", "https://user@dns.google/dns-query"),
        ("example.com", "https://dns.google/dns-query with space"),
        ("example.com", "udp://dns.google"),
        ("example.com", "tcp://dns.google"),
        ("example.com", "tls://dns.google"),
        ("example.com", "tls://1.1.1.1/path"),
        ("example.com", "ftp://1.1.1.1"),
    ] {
        let rules = vec![DnsDomainRule {
            domain: domain.into(),
            server: server.into(),
            address_family: "auto".into(),
        }];
        assert!(
            normalize_dns_domain_rules(&rules).is_err(),
            "{domain} -> {server} should be rejected"
        );
    }
    for (input, expected) in [
        ("1.1.1.1", "1.1.1.1"),
        ("1.1.1.1:53", "1.1.1.1"),
        ("1.1.1.1:5353", "1.1.1.1:5353"),
        ("[2606:4700:4700::1111]", "2606:4700:4700::1111"),
        ("tcp://1.1.1.1:53", "tcp://1.1.1.1"),
        ("tls://1.1.1.1:853", "tls://1.1.1.1"),
        ("https://1.1.1.1:443/dns-query", "https://1.1.1.1/dns-query"),
        ("https://1.1.1.1/query?x=1", "https://1.1.1.1/query?x=1"),
        (
            "https://DNS.Google.:443/dns-query",
            "https://dns.google/dns-query",
        ),
        (
            "https://dns.google/dns-query",
            "https://dns.google/dns-query",
        ),
        ("https://dns.google", "https://dns.google/dns-query"),
        (
            "https://DoH.Example.com:8443/custom?x=1",
            "https://doh.example.com:8443/custom?x=1",
        ),
        ("udp://1.1.1.1", "1.1.1.1"),
    ] {
        assert_eq!(
            parse_dns_domain_rule_server(input).unwrap(),
            expected,
            "{input}"
        );
    }
    assert_eq!(
        parse_dns_domain_rule_server("tls://dns.google"),
        Err("server-host")
    );
    assert_eq!(
        parse_dns_domain_rule_server("https://123.456/dns-query"),
        Err("server-doh-host")
    );
    assert!(domain_rule_error_label(Lang::Zh, "server-doh-host").contains("DoH"));
    assert!(domain_rule_error_label(Lang::En, "server-host").contains("https:// DoH"));

    let mut too_many: Vec<DnsDomainRule> = (0..MAX_DNS_DOMAIN_RULES)
        .map(|i| DnsDomainRule {
            domain: "d".to_string() + &i.to_string() + ".example.com",
            server: "1.1.1.1".into(),
            address_family: "auto".into(),
        })
        .collect();
    assert!(normalize_dns_domain_rules(&too_many).is_ok());
    too_many.push(DnsDomainRule {
        domain: "extra.example.com".into(),
        server: "1.1.1.1".into(),
        address_family: "auto".into(),
    });
    assert!(normalize_dns_domain_rules(&too_many).is_err());
    settings.dns_domain_rules = normalized;
    assert!(validate_settings_draft(&settings).is_ok());
    settings.dns_domain_rules = vec![DnsDomainRule {
        domain: "bad/domain".into(),
        server: "1.1.1.1".into(),
        address_family: "auto".into(),
    }];
    assert!(validate_settings_draft(&settings).is_err());

    let mut wrong_mode = valid_settings();
    wrong_mode.dns_mode = "bogus".into();
    assert!(crate::settings_dirty_fields(&valid_settings(), &wrong_mode).contains(&"dns_mode"));
    let mut with_rules = valid_settings();
    with_rules.dns_domain_rules = vec![DnsDomainRule {
        domain: "example.com".into(),
        server: "1.1.1.1:53".into(),
        address_family: String::new(),
    }];
    let mut base_rules = valid_settings();
    base_rules.dns_domain_rules = vec![DnsDomainRule {
        domain: "example.com".into(),
        server: "1.1.1.1".into(),
        address_family: "auto".into(),
    }];
    assert!(crate::settings_dirty_fields(&base_rules, &with_rules).is_empty());
    with_rules.dns_domain_rules[0].server = "8.8.8.8".into();
    assert!(crate::settings_dirty_fields(&base_rules, &with_rules).contains(&"dns_domain_rules"));
    with_rules.dns_domain_rules[0].server = "1.1.1.1".into();
    with_rules.dns_domain_rules[0].address_family = "prefer_ipv6".into();
    assert!(crate::settings_dirty_fields(&base_rules, &with_rules).contains(&"dns_domain_rules"));
    with_rules.dns_domain_rules[0].server = "8.8.8.8".into();
    let mut merged = valid_settings();
    crate::copy_settings_field(&mut merged, &wrong_mode, "dns_mode");
    assert_eq!(merged.dns_mode, "bogus");
    let mut merged_rules = valid_settings();
    crate::copy_settings_field(&mut merged_rules, &with_rules, "dns_domain_rules");
    assert_eq!(merged_rules.dns_domain_rules[0].server, "8.8.8.8");
    assert_eq!(
        merged_rules.dns_domain_rules[0].address_family,
        "prefer_ipv6"
    );
}

#[test]
fn appearance_hex_color_and_presets() {
    assert_eq!(validate_hex_color("#0f6fd1").unwrap(), "#0F6FD1");
    assert!(validate_hex_color("0F6FD1").is_err());
    assert!(validate_hex_color("#12345").is_err());
    assert!(validate_hex_color("#GGGGGG").is_err());
    assert_eq!(
        appearance_preset_fields("windows-mica"),
        Some(("mica", "blur", "system"))
    );
    assert_eq!(
        appearance_preset_fields("fluent-solid"),
        Some(("solid", "blur", "system"))
    );
    assert_eq!(
        appearance_preset_fields("pure-performance"),
        Some(("solid", "solid", "solid"))
    );
    assert_eq!(appearance_preset_fields("unknown"), None);
}

#[test]
fn appearance_json_validation_preserves_unknown_keys() {
    let parsed =
        validate_appearance_json(r#"{"presetId":"fluent-solid","vendorUnknown":{"keep":true}}"#)
            .unwrap();
    assert_eq!(parsed["vendorUnknown"]["keep"], true);
    assert!(validate_appearance_json("").is_err());
    assert!(validate_appearance_json("{bad").is_err());
    assert!(validate_appearance_json("[]").is_err());
    assert!(validate_appearance_json("{}").is_err());
}

#[test]
fn appearance_base_validates_enums_custom_accent_and_local_background() {
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+Y/hDwAEAwH/2y6fVwAAAABJRU5ErkJggg==";
    let png_url = format!("data:image/png;base64,{png}");
    let base = json!({
        "presetId": "windows-mica",
        "material": "mica",
        "panelMaterial": "blur",
        "accentPreset": "custom",
        "customAccent": "#0F6FD1",
        "backgroundSource": "local",
        "localBackgroundUrl": png_url,
        "unknownVendor": {"keep": true}
    });
    assert!(validate_appearance_base(&base, false).is_ok());
    assert!(validate_background_data_url(&png_url).is_ok());
    assert!(validate_background_data_url("data:image/jpeg;base64,/9j/4AAQ").is_ok());
    assert!(validate_background_data_url("data:image/png;base64,AAAA").is_err());
    assert!(validate_background_data_url("not-a-data-url").is_err());

    let mut bad = base.clone();
    bad["customAccent"] = json!("0F6FD1");
    assert!(validate_appearance_base(&bad, false).is_err());
    bad = base.clone();
    bad["material"] = json!("glass");
    assert!(validate_appearance_base(&bad, false).is_err());
    bad = base.clone();
    bad["panelMaterial"] = json!("glass");
    assert!(validate_appearance_base(&bad, false).is_err());
    bad = base.clone();
    bad["accentPreset"] = json!("pink");
    assert!(validate_appearance_base(&bad, false).is_err());
    bad = base.clone();
    bad["backgroundSource"] = json!("video");
    assert!(validate_appearance_base(&bad, false).is_err());

    // Local background without a data URL is only valid when the backend
    // already has a stored background file.
    let mut stored = base.clone();
    stored["localBackgroundUrl"] = json!("/linkpilot/appearance/background?v=abc");
    assert!(validate_appearance_base(&stored, false).is_err());
    assert!(validate_appearance_base(&stored, true).is_ok());
    let mut no_url = base.clone();
    no_url.as_object_mut().unwrap().remove("localBackgroundUrl");
    assert!(validate_appearance_base(&no_url, false).is_err());
    assert!(validate_appearance_base(&no_url, true).is_ok());

    let mut custom_missing = base.clone();
    custom_missing
        .as_object_mut()
        .unwrap()
        .remove("customAccent");
    assert!(validate_appearance_base(&custom_missing, false).is_err());
    assert!(validate_appearance_base(&json!({}), false).is_err());
    assert!(validate_appearance_base(&json!({"presetId":"fluent-solid"}), false).is_ok());
}

#[test]
fn appearance_materials_numeric_ranges_and_panel_helpers() {
    for material in ["mica", "mica-alt", "acrylic", "transparent", "solid"] {
        let base = json!({
            "presetId": "windows-mica",
            "material": material,
            "panelMaterial": "blur",
            "accentPreset": "cyan",
            "backgroundSource": "system"
        });
        assert!(
            validate_appearance_base(&base, false).is_ok(),
            "material {material} should be accepted"
        );
    }
    let base = json!({
        "presetId": "windows-mica",
        "material": "acrylic",
        "panelMaterial": "blur",
        "accentPreset": "cyan",
        "backgroundSource": "system",
        "panelOpacity": 93.5,
        "panelBlur": 12,
        "surfaceOpacity": 40,
        "blurRadius": 8,
        "backgroundOverlay": 25,
        "backgroundBlur": 4,
        "backgroundBrightness": 110,
        "backgroundSaturation": 90,
        "backgroundContrast": 105,
        "radius": 10
    });
    assert!(validate_appearance_base(&base, false).is_ok());
    assert_eq!(appearance_panel_opacity(&base), 93.5);
    assert_eq!(appearance_panel_blur(&base), 12.0);
    let aliased = json!({"surfaceOpacity": 0.75, "blurRadius": 6});
    assert_eq!(appearance_panel_opacity(&aliased), 75.0);
    assert_eq!(appearance_panel_blur(&aliased), 6.0);
    assert_eq!(appearance_panel_opacity(&json!({})), 50.0);
    assert_eq!(appearance_panel_blur(&json!({})), 20.0);

    for (key, bad) in [
        ("panelOpacity", json!(101)),
        ("panelOpacity", json!("50")),
        ("surfaceOpacity", json!(-1)),
        ("panelBlur", json!(65)),
        ("blurRadius", json!(-0.5)),
        ("backgroundOverlay", json!(101)),
        ("backgroundBlur", json!(65)),
        ("backgroundBrightness", json!(49)),
        ("backgroundBrightness", json!(151)),
        ("backgroundSaturation", json!(201)),
        ("backgroundContrast", json!(40)),
        ("radius", json!(33)),
    ] {
        let mut invalid = json!({
            "presetId": "windows-mica",
            "material": "acrylic",
            "panelMaterial": "blur",
            "accentPreset": "cyan",
            "backgroundSource": "system"
        });
        invalid[key] = bad;
        assert!(
            validate_appearance_base(&invalid, false).is_err(),
            "{key} should reject out-of-range/non-number values"
        );
    }

    let mut edited = json!({"surfaceOpacity": 40, "blurRadius": 8, "keep": true});
    set_appearance_number(&mut edited, "panelOpacity", 77.0, Some("surfaceOpacity"));
    set_appearance_number(&mut edited, "panelBlur", 14.0, Some("blurRadius"));
    assert_eq!(edited["panelOpacity"], 77.0);
    assert_eq!(edited["panelBlur"], 14.0);
    assert!(edited.get("surfaceOpacity").is_none());
    assert!(edited.get("blurRadius").is_none());
    assert_eq!(edited["keep"], true);
}

#[test]
fn settings_dirty_and_preset_edit_helpers() {
    let mut base = json!({
        "presetId": "windows-mica",
        "backgroundSource": "local",
        "localBackgroundUrl": "data:image/png;base64,abc",
        "unknown": 1
    });
    let mut editor = String::new();
    let mut dirty = false;
    apply_form_edit(
        &mut base,
        "pure-performance",
        "solid",
        "solid",
        "linkpilot",
        "#0F6FD1",
        "solid",
        &mut editor,
        false,
        &mut dirty,
    );
    assert!(dirty);
    assert_eq!(base["presetId"], "pure-performance");
    assert_eq!(base["material"], "solid");
    assert_eq!(base["unknown"], 1);
    assert!(base.get("localBackgroundUrl").is_none());
    assert!(editor.contains("pure-performance"));

    let mut editor_dirty = "raw".to_string();
    let mut dirty2 = false;
    apply_form_edit(
        &mut base,
        "windows-mica",
        "mica",
        "blur",
        "system",
        "#0F6FD1",
        "system",
        &mut editor_dirty,
        true,
        &mut dirty2,
    );
    assert_eq!(editor_dirty, "raw");
    assert!(dirty2);
}

#[test]
fn dns_controls_live_on_dns_page_not_settings() {
    let src = crate::test_sources::pages_prefs_source();
    let settings_start = src.find("pub(crate) fn page_settings").unwrap();
    let dns_section = src.find("// DNS page").unwrap();
    let dns_start = src.find("pub(crate) fn dns_save").unwrap();
    let appearance_start = src.find("pub(crate) fn page_appearance").unwrap();
    let settings = &src[settings_start..dns_section];
    let dns = &src[dns_start..appearance_start];

    assert!(
        !settings.to_ascii_lowercase().contains("dns"),
        "Settings page still renders DNS controls"
    );
    for marker in [
        "SOCKS5 端口",
        "TUN 协议栈",
        "开机自动启动 LinkPilot",
        "拦截域名绕过规则",
    ] {
        assert!(settings.contains(marker), "Settings page lost {marker}");
    }
    assert!(settings.contains("begin_settings_save"));

    for marker in [
        "Proxy DNS mode",
        "Redir-Host",
        "Resolution policy",
        "DNS egress mode",
        "DNS egress adapter",
        ".select(&mut dns_adapter_selection, &adapter_options)",
        "Domain-specific DNS",
        "dns_domain_rules",
        "normalize_dns_domain_rules",
        "build_dns_domain_rule",
        "parse_dns_domain_rule_upstream",
        "normalize_dns_domain_address_family",
        "DNS_ADDRESS_FAMILY_OPTIONS",
        "dns_address_family_help",
        "address_family",
        "Clear DNS cache",
        "OpTag::DnsClearCache",
        "DNS resolution history",
        "Clear records",
        "dns_record_row",
        "DnsAction::ClearRecords",
        "DnsAction::RefreshRecords",
        "self.clear_dns_records()",
        "self.load_dns_records(true)",
        "begin_settings_save",
        "start_load(LoadKind::Settings)",
        "sync_texts_from_draft",
        "confirm-settings-discard",
    ] {
        assert!(dns.contains(marker), "DNS page is missing {marker}");
    }
    for marker in [
        "matched_rule",
        "blocked",
        "dns_test_result_view",
        "dns_record_row",
    ] {
        assert!(src.contains(marker), "DNS source is missing {marker}");
    }

    let header_start = dns
        .find("page_header_with(ui, lang, page, |ui| {")
        .expect("DNS page header");
    let header_end = dns
        .find("let mut active_tab = self.dns_ui.active_tab;")
        .expect("DNS page tabs state");
    let header = &dns[header_start..header_end];
    let clear_cache_button = ".button(tr(lang, \"清除 DNS 缓存\", \"Clear DNS cache\"))";
    assert!(
        header.contains("button_group(ui, |ui| {"),
        "DNS header actions should stay in one compact button group"
    );
    assert!(
        header.contains(".button(tr(lang, \"保存设置\", \"Save settings\"))")
            && header.contains(".button(tr(lang, \"重新加载\", \"Reload\"))")
            && !header.contains(clear_cache_button),
        "DNS header keeps Reload/Discard/Save; cache tools live in the tabs row"
    );
    let tail = &dns[header_end..];
    let tools_end = tail
        .find("let Some(snapshot) = self.settings.clone()")
        .expect("DNS page snapshot guard");
    let tools = &tail[..tools_end];
    assert!(
        tools.contains(clear_cache_button)
            && tools.contains(".button(tr(lang, \"测试 DNS 解析\", \"Test DNS\"))")
            && tools.contains(".button(tr(lang, \"查看缓存\", \"View cache\"))"),
        "DNS cache/test tools should sit beside the line tabs"
    );
    assert!(
        !dns.contains("缓存管理")
            && !dns.contains("Cache management")
            && !dns.contains("缓存清除说明")
            && !dns.contains("Cache clear details"),
        "DNS page should not render the empty cache management card"
    );
    assert!(
        !dns.contains("placeholder(\"nic_ethernet\")"),
        "DNS egress adapter should use the adapter selector, not free-text id input"
    );
    let grid_start = dns
        .find("ui.grid_cols(2).w_fill().gap(10)")
        .expect("DNS resolution fields should use a uniform grid");
    let grid_end = dns
        .find("section_header(ui, tr(lang, \"本地 DoH\", \"Local DoH\"));")
        .expect("local DoH section follows resolution fields");
    let grid = &dns[grid_start..grid_end];
    assert_eq!(
        grid.matches("ui.column().gap(6).children(|ui| {").count(),
        8,
        "all DNS resolution fields should share the uniform two-column grid"
    );
    assert!(
        !grid.contains(".w("),
        "DNS resolution grid cells should stay equal-width instead of fixed widths"
    );
}

#[test]
fn dns_hosts_validation_normalizes_deduplicates_and_validates() {
    assert_eq!(
        normalize_dns_host_domain(" EXAMPLE.com. "),
        Ok("example.com".into())
    );
    assert_eq!(
        normalize_dns_host_domain("a-1.example.com"),
        Ok("a-1.example.com".into())
    );
    for bad in [
        "",
        "*",
        "*.example.com",
        "1.2.3.4",
        "203.0.113.7",
        "bad/domain",
        "a..example.com",
        "-bad.example.com",
        "bad-.example.com",
        "bad_host.example.com",
        "示例.com",
    ] {
        assert!(
            normalize_dns_host_domain(bad).is_err(),
            "{bad} should be rejected as a Hosts domain"
        );
    }
    let long_domain = (0..60)
        .map(|i| "a".repeat(4) + &i.to_string())
        .collect::<Vec<_>>()
        .join(".");
    assert!(normalize_dns_host_domain(&long_domain).is_err());

    assert_eq!(
        normalize_dns_host_ip(" 2001:0db8::0001 "),
        Ok("2001:db8::1".into())
    );
    assert_eq!(
        normalize_dns_host_ip("203.0.113.7"),
        Ok("203.0.113.7".into())
    );
    for bad in [
        "",
        "not-an-ip",
        "0.0.0.0",
        "224.0.0.1",
        "fe80::1%eth0",
        "ff02::1",
    ] {
        assert!(
            normalize_dns_host_ip(bad).is_err(),
            "{bad} should be rejected as a Hosts IP"
        );
    }

    let raw = vec![
        DnsHost {
            domain: "Zeta.example.com.".into(),
            ip: " 2001:0db8::0001 ".into(),
        },
        DnsHost {
            domain: "EXAMPLE.com".into(),
            ip: "203.0.113.7".into(),
        },
        DnsHost {
            domain: "example.com".into(),
            ip: "203.0.113.7".into(),
        },
        DnsHost {
            domain: "example.com".into(),
            ip: "2001:db8::2".into(),
        },
    ];
    let normalized = normalize_dns_hosts(&raw).expect("valid hosts");
    let pairs: Vec<(&str, &str)> = normalized
        .iter()
        .map(|host| (host.domain.as_str(), host.ip.as_str()))
        .collect();
    assert_eq!(
        pairs,
        vec![
            ("example.com", "2001:db8::2"),
            ("example.com", "203.0.113.7"),
            ("zeta.example.com", "2001:db8::1"),
        ]
    );
    assert!(normalize_dns_hosts(&vec![raw[0].clone(); MAX_DNS_HOSTS + 1]).is_err());
    let wildcard_err = normalize_dns_hosts(&[DnsHost {
        domain: "*.example.com".into(),
        ip: "203.0.113.7".into(),
    }])
    .unwrap_err();
    assert!(wildcard_err.contains("wildcards"));
    let ip_err = normalize_dns_hosts(&[DnsHost {
        domain: "example.com".into(),
        ip: "224.0.0.1".into(),
    }])
    .unwrap_err();
    assert!(ip_err.contains("unicast"));

    let mut settings = valid_settings();
    settings.dns_hosts = normalized;
    assert!(validate_settings_draft(&settings).is_ok());
    settings.dns_hosts = vec![DnsHost {
        domain: "*.example.com".into(),
        ip: "203.0.113.7".into(),
    }];
    assert!(validate_settings_draft(&settings).is_err());
    settings.dns_hosts = vec![DnsHost {
        domain: "example.com".into(),
        ip: "0.0.0.0".into(),
    }];
    assert!(validate_settings_draft(&settings).is_err());

    let base = valid_settings();
    let mut canonical = valid_settings();
    canonical.dns_hosts = vec![
        DnsHost {
            domain: "b.example.com".into(),
            ip: "203.0.113.8".into(),
        },
        DnsHost {
            domain: "a.example.com".into(),
            ip: "203.0.113.7".into(),
        },
    ];
    let mut same_canonical = valid_settings();
    same_canonical.dns_hosts = vec![
        DnsHost {
            domain: "A.EXAMPLE.COM.".into(),
            ip: "203.0.113.7".into(),
        },
        DnsHost {
            domain: "b.example.com".into(),
            ip: "203.0.113.8".into(),
        },
    ];
    assert!(crate::settings_dirty_fields(&base, &canonical).contains(&"dns_hosts"));
    assert!(crate::settings_dirty_fields(&canonical, &same_canonical).is_empty());
    let mut changed = canonical.clone();
    changed.dns_hosts[0].ip = "203.0.113.9".into();
    assert!(crate::settings_dirty_fields(&canonical, &changed).contains(&"dns_hosts"));
    let mut merged = valid_settings();
    crate::copy_settings_field(&mut merged, &changed, "dns_hosts");
    assert_eq!(merged.dns_hosts[0].ip, "203.0.113.9");
}

#[test]
fn dns_rewrite_validation_projection_and_dirty_helpers() {
    assert_eq!(
        normalize_dns_rewrite_pattern(" EXAMPLE.com. "),
        Ok(("example.com".into(), false, "example.com".into()))
    );
    assert_eq!(
        normalize_dns_rewrite_pattern("*.Sub.Example.COM."),
        Ok(("sub.example.com".into(), true, "*.sub.example.com".into()))
    );
    assert_eq!(
        normalize_dns_rewrite_pattern(".example.com"),
        Ok(("example.com".into(), true, "*.example.com".into()))
    );
    for bad in [
        "",
        "*",
        "*.",
        "*example.com",
        "a.*.example.com",
        "203.0.113.7",
        "bad/domain",
        "a..example.com",
        "-bad.example.com",
        "bad-.example.com",
        "bad_host.example.com",
        "示例.com",
    ] {
        assert!(
            normalize_dns_rewrite_pattern(bad).is_err(),
            "{bad} should be rejected as a rewrite pattern"
        );
    }
    let long_domain = (0..60)
        .map(|i| "a".repeat(4) + &i.to_string())
        .collect::<Vec<_>>()
        .join(".");
    assert!(normalize_dns_rewrite_pattern(&long_domain).is_err());

    assert_eq!(
        normalize_dns_rewrite_targets(&[
            " 2001:0db8::0001 ".into(),
            "203.0.113.7".into(),
            "::ffff:203.0.113.7".into(),
        ]),
        Ok(vec!["2001:db8::1".into(), "203.0.113.7".into()])
    );
    assert_eq!(
        normalize_dns_rewrite_targets(&[]),
        Err(DnsRewriteError::EmptyTargets)
    );
    assert_eq!(
        normalize_dns_rewrite_targets(&[" ".into()]),
        Err(DnsRewriteError::EmptyTarget)
    );
    for bad in [
        "not-an-ip",
        "0.0.0.0",
        "224.0.0.1",
        "fe80::1%eth0",
        "ff02::1",
    ] {
        assert!(
            normalize_dns_rewrite_targets(&[bad.into()]).is_err(),
            "{bad} should be rejected as a rewrite target"
        );
    }
    assert_eq!(
        parse_dns_rewrite_targets_input(" 203.0.113.8, 203.0.113.7 2001:db8::1 "),
        Ok(vec![
            "2001:db8::1".into(),
            "203.0.113.7".into(),
            "203.0.113.8".into()
        ])
    );
    assert_eq!(
        parse_dns_rewrite_targets_input("203.0.113.7, 203.0.113.7"),
        Err(DnsRewriteError::DuplicateTarget("203.0.113.7".into()))
    );
    assert_eq!(
        parse_dns_rewrite_targets_input(" , "),
        Err(DnsRewriteError::EmptyTargets)
    );

    let base_rule = DnsRewriteRule {
        pattern: "example.com".into(),
        targets: vec!["203.0.113.7".into()],
        enabled: true,
    };
    let wildcard_rule = DnsRewriteRule {
        pattern: "*.wild.example".into(),
        targets: vec!["2001:db8::1".into(), "203.0.113.8".into()],
        enabled: true,
    };
    assert_eq!(
        normalize_dns_rewrites(&[base_rule.clone(), wildcard_rule.clone()]),
        Ok(vec![
            base_rule.clone(),
            DnsRewriteRule {
                pattern: "*.wild.example".into(),
                targets: vec!["2001:db8::1".into(), "203.0.113.8".into()],
                enabled: true,
            }
        ])
    );
    assert_eq!(
        normalize_dns_rewrites(&[
            wildcard_rule.clone(),
            DnsRewriteRule {
                pattern: ".wild.example".into(),
                targets: vec!["203.0.113.8".into()],
                enabled: true,
            }
        ]),
        Err(DnsRewriteError::Duplicate("*.wild.example".into()))
    );
    assert_eq!(
        normalize_dns_rewrites(&[DnsRewriteRule {
            pattern: "example.com".into(),
            targets: Vec::new(),
            enabled: true,
        }]),
        Err(DnsRewriteError::EmptyTargets)
    );
    assert_eq!(
        normalize_dns_rewrites(&[base_rule.clone(), base_rule.clone()]),
        Err(DnsRewriteError::Duplicate("example.com".into()))
    );
    assert_eq!(
        normalize_dns_rewrites(&vec![base_rule.clone(); MAX_DNS_REWRITES + 1]),
        Err(DnsRewriteError::Limit)
    );
    assert!(
        dns_rewrite_error_label(Lang::Zh, &DnsRewriteError::InvalidWildcard).contains("通配符")
    );
    assert!(dns_rewrite_error_label(
        Lang::En,
        &DnsRewriteError::DuplicateTarget("203.0.113.7".into())
    )
    .contains("203.0.113.7"));
    assert!(dns_rewrite_mode_label(Lang::Zh, "wildcard").contains("通配"));

    let disabled_exact = DnsRewriteRule {
        pattern: "disabled.example".into(),
        targets: vec!["203.0.113.9".into()],
        enabled: false,
    };
    let rules = vec![
        DnsRewriteRule {
            pattern: "example.com".into(),
            targets: vec!["2001:db8::7".into(), "203.0.113.7".into()],
            enabled: true,
        },
        wildcard_rule.clone(),
        disabled_exact.clone(),
    ];
    let projected = project_dns_hosts_from_rewrites(&rules);
    assert_eq!(
        projected,
        vec![
            DnsHost {
                domain: "example.com".into(),
                ip: "2001:db8::7".into(),
            },
            DnsHost {
                domain: "example.com".into(),
                ip: "203.0.113.7".into(),
            },
        ]
    );
    let migrated = dns_rewrites_from_legacy_hosts(&[
        DnsHost {
            domain: "Example.com.".into(),
            ip: "203.0.113.7".into(),
        },
        DnsHost {
            domain: "example.com".into(),
            ip: "2001:db8::7".into(),
        },
        DnsHost {
            domain: "b.example.com".into(),
            ip: "203.0.113.8".into(),
        },
    ]);
    assert_eq!(migrated.len(), 2);
    assert_eq!(migrated[0].pattern, "b.example.com");
    assert_eq!(migrated[1].pattern, "example.com");
    assert_eq!(
        migrated[1].targets,
        vec!["2001:db8::7".to_string(), "203.0.113.7".to_string()]
    );
    assert!(migrated.iter().all(|rule| rule.enabled));

    let mut settings = valid_settings();
    settings.dns_rewrites = rules.clone();
    settings.dns_hosts = projected.clone();
    assert!(validate_settings_draft(&settings).is_ok());
    settings.dns_rewrites = vec![base_rule.clone(), base_rule.clone()];
    assert!(validate_settings_draft(&settings).is_err());
    settings.dns_rewrites = vec![DnsRewriteRule {
        pattern: "example.com".into(),
        targets: Vec::new(),
        enabled: true,
    }];
    settings.dns_hosts = Vec::new();
    assert!(validate_settings_draft(&settings).is_err());

    let base = valid_settings();
    let mut canonical = valid_settings();
    canonical.dns_rewrites = rules.clone();
    canonical.dns_hosts = projected.clone();
    let mut same_canonical = valid_settings();
    same_canonical.dns_rewrites = vec![
        DnsRewriteRule {
            pattern: "EXAMPLE.COM.".into(),
            targets: vec!["203.0.113.7".into(), "2001:db8::7".into()],
            enabled: true,
        },
        DnsRewriteRule {
            pattern: "*.WILD.example.".into(),
            targets: vec!["2001:db8::1".into(), "203.0.113.8".into()],
            enabled: true,
        },
        disabled_exact.clone(),
    ];
    same_canonical.dns_hosts = projected.clone();
    assert!(crate::settings_dirty_fields(&base, &canonical).contains(&"dns_rewrites"));
    assert!(crate::settings_dirty_fields(&canonical, &same_canonical).is_empty());
    let mut changed = canonical.clone();
    changed.dns_rewrites[0].enabled = false;
    changed.dns_hosts = project_dns_hosts_from_rewrites(&changed.dns_rewrites);
    assert!(crate::settings_dirty_fields(&canonical, &changed).contains(&"dns_rewrites"));
    assert!(crate::settings_dirty_fields(&canonical, &changed).contains(&"dns_hosts"));
    let mut merged = valid_settings();
    crate::copy_settings_field(&mut merged, &changed, "dns_rewrites");
    assert_eq!(merged.dns_rewrites, changed.dns_rewrites);
}

#[test]
fn dns_page_exposes_hosts_cache_filters_and_export() {
    let src = crate::test_sources::pages_prefs_source();
    let dns_start = src.find("// DNS page").unwrap();
    let dns_end = src.find("pub(crate) fn page_appearance").unwrap();
    let dns = &src[dns_start..dns_end];
    for marker in [
        "DNS 重写 / 自动 Hosts",
        "DNS rewrites / automatic Hosts",
        "normalize_dns_rewrite_pattern",
        "normalize_dns_rewrite_targets",
        "normalize_dns_rewrites",
        "parse_dns_rewrite_targets_input",
        "project_dns_hosts_from_rewrites",
        "dns_rewrites_from_legacy_hosts",
        "MAX_DNS_REWRITES",
        "dns_rewrite_error_label",
        "dns_rewrite_mode_label",
        "dns_rewrite_rule_summary",
        "dns_rewrite_targets_summary",
        "draft.dns_rewrites = rules",
        "draft.dns_hosts = project_dns_hosts_from_rewrites(&draft.dns_rewrites)",
        "RewriteEdit::Toggle",
        "RewriteEdit::RemoveRule",
        "RewriteEdit::RemoveTarget",
        "RewriteEdit::AddTargets",
        "当前 DNS 策略为系统 DNS",
        "The System DNS policy bypasses engine resolution",
        "Redir-Host 模式保存后热更新即时生效",
        "apply live after saving in Redir-Host mode",
        "FakeIP 模式下需重启 TUN 生效",
        "Restart TUN to apply in FakeIP mode",
        "保存后热更新即时生效",
        "Applies live after saving",
        "查看缓存",
        "View cache",
        "DnsAction::OpenDnsCache",
        "fn dns_cache_dialog",
        "dns-cache",
        "load_dns_cache(true)",
        "delete_dns_cache_entry",
        "dns_cache_entry_ips",
        "dns_cache_entry_source_primary",
        "dns_cache_entry_source_secondary",
        "format_dns_cache_ttl",
        "format_dns_cache_expiry",
        "导出记录",
        "Export records",
        "DnsAction::OpenDnsExport",
        "fn dns_export_dialog",
        "dns-export",
        "dns_export_path_with_format",
        "start_dns_export",
        "filter_dns_records",
        "DNS_RECORD_TYPE_FILTERS",
        "DNS_OUTCOME_FILTERS",
        "dns_record_type_filter_label",
        "dns_outcome_filter_label",
        "没有匹配的解析记录",
        "No matching history",
        "没有匹配的缓存条目",
        "No matching cache entries",
    ] {
        assert!(dns.contains(marker), "DNS page is missing {marker}");
    }
}

#[test]
fn dns_page_shows_takeover_summary_and_test_resolution() {
    let src = crate::test_sources::pages_prefs_source();
    let dns_start = src.find("// DNS page").unwrap();
    let dns_end = src.find("pub(crate) fn page_appearance").unwrap();
    let dns = &src[dns_start..dns_end];
    for marker in [
        "DNS takeover overview",
        "dns_saved_summary(",
        "engine_running",
        "&self.adapters",
        "dns_takeover_labels(lang, summary.state)",
        "In TUN mode the engine transparently hijacks DNS queries and never modifies NIC DNS settings.",
        "summary_cell(",
        "Test DNS resolution",
        "example.com",
        "DnsAction::OpenDnsTest",
        "start_dns_test_resolve",
        "dns_test_result_view(",
        "dns_effective_policy_label",
        "dns_test_source_secondary",
        "浏览器无法访问部分站点？",
        "Some sites fail to open in your browser?",
        "browser_secure_dns_help(",
    ] {
        assert!(dns.contains(marker), "DNS page is missing {marker}");
    }
    let page_body = dns
        .split("pub(crate) fn page_dns(")
        .nth(1)
        .expect("page_dns exists");
    assert!(
        page_body.contains("self.dns_test_dialog(ui);"),
        "DNS page should render the test resolution dialog"
    );
    assert!(
        !page_body.contains("section_header(ui, tr(lang, \"测试 DNS 解析\""),
        "The inline test resolution section should be removed from the DNS page"
    );
    assert!(
        !page_body.contains("field_label(ui, tr(lang, \"域名\", \"Domain\"))"),
        "The DNS test domain input should live in the dialog, not inline"
    );
    let page_header = page_body
        .split("let Some(snapshot) = self.settings.clone()")
        .next()
        .expect("DNS page header");
    assert!(
        page_header.contains("button_group(ui, |ui| {")
            && page_header.contains(".button(tr(lang, \"测试 DNS 解析\", \"Test DNS\"))")
            && page_header.contains("DnsAction::OpenDnsTest"),
        "DNS test resolution should open from a compact header action"
    );
    let dialog = dns
        .split("fn dns_test_dialog(")
        .nth(1)
        .expect("dns_test_dialog exists")
        .split("fn dns_cache_dialog(")
        .next()
        .expect("DNS test dialog body");
    for marker in [
        "dns-test",
        "Test DNS resolution",
        "example.com",
        "mono()",
        "clearable()",
        "autofocus()",
        "submitted()",
        "loading_spinner",
        "dns_test_result_view(",
        "alert_error(",
        "Test resolution",
        "loading(loading)",
        "disabled(loading)",
        "Close",
        "start_dns_test_resolve",
        "dns_test_ui.open = false",
    ] {
        assert!(dialog.contains(marker), "DNS test dialog missing {marker}");
    }
    assert!(
        page_body.find("DNS takeover overview").unwrap()
            < page_body.find("ui.grid_cols(2).w_fill().gap(10)").unwrap(),
        "DNS takeover summary should render before the resolution settings grid"
    );
    let engine_page_enter = crate::test_sources::main_source();
    let dns_page = engine_page_enter
        .split("Page::Dns => {")
        .nth(1)
        .and_then(|rest| rest.split("Page::Diagnostics =>").next())
        .expect("Page::Dns load arm");
    assert!(dns_page.contains("self.start_load(LoadKind::Engine);"));
    assert!(dns_page.contains("self.rulesets_refresh_meta();"));
}

#[test]
fn dns_page_browser_secure_dns_help_is_bilingual_and_documents_boundaries() {
    let zh = super::dns::browser_secure_dns_help(Lang::Zh);
    let en = super::dns::browser_secure_dns_help(Lang::En);
    assert!(zh.contains("使用安全 DNS") && zh.contains("自定义"));
    assert!(zh.contains("HTTPS RR/ECH"));
    assert!(zh.contains("绕过 LinkPilot"));
    assert!(zh.contains("本地 DoH"));
    assert!(zh.contains("root_ca.der"));
    assert!(zh.contains("手动"));
    assert!(zh.contains("不会自动修改 Chrome 策略"));
    assert!(en.contains("Use secure DNS") && en.contains("Custom"));
    assert!(en.contains("HTTPS RR/ECH"));
    assert!(en.contains("bypasses LinkPilot"));
    assert!(en.contains("Local DoH"));
    assert!(en.contains("root_ca.der"));
    assert!(en.contains("manually"));
    assert!(en.contains("never configures Chrome policies"));
    for text in [zh, en] {
        assert!(text.contains("Chrome"));
        assert!(text.contains("edge.1molchuan.top"));
        assert!(
            !text.contains("http://"),
            "browser DoH guidance must require HTTPS templates"
        );
        assert!(
            !text.contains("Chrome 132"),
            "local DoH no longer requires Chrome 132 policy support"
        );
    }
}

#[test]
fn local_doh_settings_validate_port_and_default() {
    let base = valid_settings();
    assert_eq!(base.local_doh_port, 20853);
    assert!(!base.local_doh_enabled);
    assert!(validate_settings_draft(&base).is_ok());

    let mut bad = valid_settings();
    bad.local_doh_port = 0;
    assert!(validate_settings_draft(&bad).is_err());
    bad.local_doh_port = 65535;
    assert!(validate_settings_draft(&bad).is_err());
    bad.local_doh_port = bad.socks_port;
    assert!(validate_settings_draft(&bad).is_err());
    bad.local_doh_port = bad.http_port;
    assert!(validate_settings_draft(&bad).is_err());
    bad.local_doh_port = 20853;
    bad.local_doh_enabled = true;
    assert!(validate_settings_draft(&bad).is_ok());
}

#[test]
fn dns_page_local_doh_consent_status_and_manual_setup_ui() {
    let src = crate::test_sources::pages_prefs_source();
    let dns_start = src.find("// DNS page").unwrap();
    let dns_end = src.find("pub(crate) fn page_appearance").unwrap();
    let dns = &src[dns_start..dns_end];
    for marker in [
        "本地 DoH",
        "Local DoH",
        "启动本地 DoH",
        "Start local DoH",
        "本地 DoH 端口 (1-65534)",
        "Local DoH port (1-65534)",
        "local-doh-consent",
        "启动本地 DoH？",
        "Start local DoH?",
        "local_doh_consent_description(",
        "local_doh_manual_setup_help(",
        "local_doh_status_view(",
        "local_doh_status",
        "ca_cert_path",
        "status.error.trim()",
        "draft.local_doh_enabled = local_doh_enabled;",
        "本地 CA 证书",
        "Local CA certificate",
    ] {
        assert!(
            dns.contains(marker),
            "DNS page local DoH UI missing {marker}"
        );
    }
    for removed in [
        "Chrome 本地 DoH",
        "Chrome local DoH",
        "让 LinkPilot 接管 Chrome DNS",
        "Let LinkPilot handle Chrome DNS",
        "启用本地 DoH 接管 Chrome DNS",
        "Enable local DoH takeover for Chrome DNS",
        "先清理 Chrome 策略",
        "removes Chrome policy before",
        "Chrome 策略已应用",
        "Chrome policy applied",
        "policy_applied",
    ] {
        assert!(
            !dns.contains(removed),
            "DNS page local DoH UI still contains old takeover wording {removed}"
        );
    }
    let consent = super::dns::local_doh_consent_description(Lang::Zh, "20853");
    assert!(consent.contains("127.0.0.1:20853/dns-query"));
    assert!(consent.contains("root_ca.der"));
    assert!(consent.contains("手动"));
    assert!(consent.contains("不会自动配置 Chrome 策略"));
    assert!(consent.contains("不会写入 Windows 证书存储"));
    assert!(consent.contains("v0.1.18/v0.1.19"));
    assert!(consent.contains("轮换"));
    assert!(!consent.contains("Chrome 132"));
    assert!(!consent.contains("HKLM"));
    assert!(!consent.contains("CACertificatesWithConstraints"));
    let consent_en = super::dns::local_doh_consent_description(Lang::En, "20853");
    assert!(consent_en.contains("127.0.0.1:20853/dns-query"));
    assert!(consent_en.contains("root_ca.der"));
    assert!(consent_en.contains("manually"));
    assert!(consent_en.contains("does not configure Chrome policies"));
    assert!(consent_en.contains("write to the Windows certificate store"));
    assert!(consent_en.contains("v0.1.18/v0.1.19"));
    assert!(consent_en.contains("rotated"));
    assert!(!consent_en.contains("Chrome 132"));
    assert!(!consent_en.contains("HKLM"));

    let manual_zh = super::dns::local_doh_manual_setup_help(Lang::Zh, 20853);
    assert!(manual_zh.contains("https://127.0.0.1:20853/dns-query"));
    assert!(manual_zh.contains("<data-dir>/local_doh/root_ca.der"));
    assert!(manual_zh.contains("不会自动修改 Chrome 策略"));
    let manual_en = super::dns::local_doh_manual_setup_help(Lang::En, 20853);
    assert!(manual_en.contains("https://127.0.0.1:20853/dns-query"));
    assert!(manual_en.contains("<data-dir>/local_doh/root_ca.der"));
    assert!(manual_en.contains("never changes Chrome policies"));

    for marker in ["热切换", "hot-switches"] {
        assert!(
            dns.contains(marker),
            "DNS page local DoH UI missing {marker}"
        );
    }

    let running = LocalDoHStatus {
        enabled: true,
        running: true,
        port: 20853,
        url: "https://127.0.0.1:20853/dns-query".into(),
        ca_cert_path: "C:\\data\\local_doh\\root_ca.der".into(),
        error: String::new(),
    };
    let (label, detail, tone) =
        super::dns::local_doh_status_view(Lang::En, Some(&running), true, 20853);
    assert!(label.contains("running"));
    assert!(!label.contains("policy"));
    assert_eq!(detail, "https://127.0.0.1:20853/dns-query");
    assert_eq!(tone, Tone::Accent);

    let waiting = LocalDoHStatus {
        enabled: true,
        running: false,
        port: 20853,
        url: String::new(),
        ca_cert_path: String::new(),
        error: String::new(),
    };
    let (label, _, tone) = super::dns::local_doh_status_view(Lang::Zh, Some(&waiting), true, 20853);
    assert!(label.contains("等待引擎启动"));
    assert_eq!(tone, Tone::Neutral);
    let (label, detail, _) = super::dns::local_doh_status_view(Lang::En, None, true, 21000);
    assert!(label.contains("applies after saving"));
    assert!(detail.contains("21000"));
}

#[test]
fn dns_page_shows_pending_tun_restart_notice_and_action() {
    let src = crate::test_sources::pages_prefs_source();
    let dns_start = src.find("// DNS page").unwrap();
    let dns_end = src.find("pub(crate) fn page_appearance").unwrap();
    let dns = &src[dns_start..dns_end];
    for marker in [
        "DnsAction::RestartTun",
        "dns_restart_reason_message(",
        "dns_tun_restart_reason()",
        "重启 TUN",
        "Restart TUN",
        "重启引擎以应用新的 DNS 配置",
        "Restart the engine to apply the new DNS settings",
        "OpTag::EngineRestart",
    ] {
        assert!(dns.contains(marker), "DNS page is missing {marker}");
    }
    let page_start = dns.find("pub(crate) fn page_dns(").unwrap();
    let page = &dns[page_start..];
    let guard = page
        .find("let Some(snapshot) = self.settings.clone()")
        .expect("DNS snapshot guard");
    let restart_notice = page
        .find("self.dns_tun_restart_reason()")
        .expect("pending DNS restart notice");
    let tab_body = page
        .find("match self.dns_ui.active_tab {")
        .expect("DNS active tab body");
    assert!(
        guard < restart_notice && restart_notice < tab_body,
        "DNS restart notice should render across all tabs after the snapshot guard"
    );
    let notice_block = &page[restart_notice..tab_body];
    assert!(notice_block.contains("notice("));
    assert!(notice_block.contains("Tone::Warning"));
    assert!(notice_block.contains(".tooltip("));
    assert!(notice_block.contains(".aria_label("));
    assert!(notice_block.contains(".loading(engine_busy == Some(EngineBusy::Restart))"));
    assert!(notice_block.contains(".disabled(engine_busy.is_some() || !engine_connected)"));

    assert!(
        super::dns::dns_restart_reason_message(Lang::Zh, "dns_domain_rules_changed")
            .contains("DNS 域名规则")
    );
    assert!(
        super::dns::dns_restart_reason_message(Lang::En, "dns_domain_rules_changed")
            .contains("DNS domain rules")
    );
    assert!(
        super::dns::dns_restart_reason_message(Lang::Zh, "dns_domain_rules_changed")
            .contains("FakeIP")
    );
    assert!(
        super::dns::dns_restart_reason_message(Lang::Zh, "dns_mode_changed").contains("DNS 模式")
    );
    assert!(
        super::dns::dns_restart_reason_message(Lang::Zh, "dns_policy_changed").contains("解析策略")
    );
    assert!(
        super::dns::dns_restart_reason_message(Lang::En, "dns_policy_changed")
            .contains("resolution policy")
    );
    assert!(
        super::dns::dns_restart_reason_message(Lang::Zh, "dns_egress_changed").contains("出口")
    );
    assert!(
        super::dns::dns_restart_reason_message(Lang::En, "dns_egress_changed").contains("egress")
    );
    assert!(
        super::dns::dns_restart_reason_message(Lang::En, "dns_rewrites_changed")
            .contains("DNS rewrite rules")
    );
    assert!(super::dns::dns_restart_reason_message(Lang::Zh, "enable_fakeip").contains("域名分流"));
    assert!(super::dns::dns_restart_reason_message(Lang::En, "unknown").contains("restart TUN"));
}

#[test]
fn dns_page_uses_line_tabs_and_keeps_each_group_in_its_tab() {
    let src = crate::test_sources::pages_prefs_source();
    let tab_helpers_start = src.find("const DNS_TABS").unwrap();
    let tab_helpers_end = src.find("pub(super) fn dns_tab_for_save_error").unwrap();
    let tab_helpers = &src[tab_helpers_start..tab_helpers_end];
    for marker in [
        "DnsTab::General",
        "DnsTab::DomainRules",
        "DnsTab::Rewrites",
        "DnsTab::History",
        "tr(lang, \"概览\", \"General\")",
        "tr(lang, \"域名规则\", \"Domain rules\")",
        "tr(lang, \"DNS 重写\", \"Rewrites\")",
        "tr(lang, \"解析记录\", \"History\")",
    ] {
        assert!(
            tab_helpers.contains(marker),
            "DNS tab helpers missing {marker}"
        );
    }

    let dns_start = src.find("pub(crate) fn page_dns").unwrap();
    let dns_end = src.find("pub(crate) fn page_appearance").unwrap();
    let page = &src[dns_start..dns_end];

    let tabs = page
        .find("ui.tabs(&mut active_tab, &dns_tabs).line().changed()")
        .expect("DNS page should use the shared line tabs widget");
    let guard = page
        .find("let Some(snapshot) = self.settings.clone()")
        .expect("DNS snapshot guard");
    let header = &page[..guard];
    assert!(header.contains("button_group(ui, |ui| {"));
    for marker in [
        "Save settings",
        "Reload",
        "Test DNS",
        "View cache",
        "Clear DNS cache",
        "DnsAction::OpenDnsTest",
        "DnsAction::OpenDnsCache",
        "DnsAction::ClearDnsCache",
    ] {
        assert!(
            header.contains(marker),
            "DNS header actions should stay visible across tabs: {marker}"
        );
    }
    assert!(
        page.find("button_group(ui, |ui| {").unwrap() < tabs && tabs < guard,
        "DNS tabs should render below the page header and header actions"
    );
    assert_eq!(
        page.matches("ui.tabs(").count(),
        1,
        "DNS page should keep a single line tab bar"
    );
    assert!(
        page.contains("self.dns_ui.active_tab = active_tab;"),
        "DNS tab clicks should persist active_tab in UI state"
    );
    let match_start = page
        .find("match self.dns_ui.active_tab {")
        .expect("DNS page should render only the active tab");
    let body = &page[match_start..];
    let general_start = body.find("DnsTab::General => {").unwrap();
    let domain_start = body.find("DnsTab::DomainRules => {").unwrap();
    let rewrites_start = body.find("DnsTab::Rewrites => {").unwrap();
    let history_start = body.find("DnsTab::History => {").unwrap();
    assert!(general_start < domain_start && domain_start < rewrites_start);
    assert!(rewrites_start < history_start);

    let general = &body[general_start..domain_start];
    for marker in [
        "DNS takeover overview",
        "Proxy DNS mode",
        "Resolution policy",
        "DNS egress mode",
        "ui.grid_cols(2).w_fill().gap(10)",
        "draft.dns_server = dns_server;",
        "self.dns_servers_text = dns_servers_text;",
        "self.dns_adapter_id_text = dns_adapter_id_text;",
    ] {
        assert!(general.contains(marker), "General tab missing {marker}");
    }
    for hidden in [
        "Domain-specific DNS",
        "DNS rewrites / automatic Hosts",
        "DNS resolution history",
    ] {
        assert!(
            !general.contains(hidden),
            "General tab should not render {hidden}"
        );
    }

    let domain = &body[domain_start..rewrites_start];
    for marker in [
        "Domain-specific DNS",
        "normalize_dns_domain_rules",
        "build_dns_domain_rule",
        "draft.dns_domain_rules = domain_rules;",
        "self.dns_domain_rule_address_family = domain_rule_family;",
    ] {
        assert!(domain.contains(marker), "Domain rules tab missing {marker}");
    }
    for hidden in [
        "DNS takeover overview",
        "DNS rewrites / automatic Hosts",
        "DNS resolution history",
    ] {
        assert!(
            !domain.contains(hidden),
            "Domain rules tab should not render {hidden}"
        );
    }

    let rewrites = &body[rewrites_start..history_start];
    for marker in [
        "DNS rewrites / automatic Hosts",
        "RewriteEdit::Toggle",
        "draft.dns_rewrites = rules;",
        "draft.dns_hosts = project_dns_hosts_from_rewrites(&draft.dns_rewrites);",
        "self.dns_rewrite_rule_target_inputs = rule_target_inputs;",
    ] {
        assert!(rewrites.contains(marker), "Rewrites tab missing {marker}");
    }
    for hidden in [
        "DNS takeover overview",
        "Domain-specific DNS",
        "DNS resolution history",
    ] {
        assert!(
            !rewrites.contains(hidden),
            "Rewrites tab should not render {hidden}"
        );
    }
    assert!(rewrites.contains("DNS 重写 / 自动 Hosts"));

    let history = &body[history_start..];
    for marker in [
        "DNS resolution history",
        "filter_dns_records",
        "OpenDnsExport",
        "self.dns_history_query = history_query;",
        "self.dns_history_type = history_type;",
        "self.dns_history_outcome = history_outcome;",
    ] {
        assert!(history.contains(marker), "History tab missing {marker}");
    }
    for hidden in [
        "DNS takeover overview",
        "Domain-specific DNS",
        "DNS rewrites / automatic Hosts",
        "RewriteEdit::Toggle",
    ] {
        assert!(
            !history.contains(hidden),
            "History tab should not render {hidden}"
        );
    }
}

#[test]
fn dns_history_uses_server_pagination_and_preserves_filter_markers() {
    let src = crate::test_sources::pages_prefs_source();
    let dns_start = src.find("// DNS page").unwrap();
    let dns_end = src.find("pub(crate) fn page_appearance").unwrap();
    let dns = &src[dns_start..dns_end];
    for marker in [
        "dns_records_page_info",
        "DNS_RECORDS_PAGE_SIZE",
        "filter_dns_records",
        "pager_row(",
        "dns_records_filters_changed",
        "dns_records_set_page",
        "self.dns_history_query = history_query;",
        "self.dns_history_type = history_type;",
        "self.dns_history_outcome = history_outcome;",
    ] {
        assert!(
            dns.contains(marker),
            "DNS page is missing pagination marker {marker}"
        );
    }
    let pager_start = dns.find("pager_row(").expect("DNS pager_row call");
    let pager_call = &dns[pager_start..];
    let pager_call = pager_call
        .split(';')
        .next()
        .expect("DNS pager_row call terminates");
    let pager_flat = pager_call.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(pager_flat.contains("page_info.start + 1"));
    assert!(pager_flat.contains("page_info.end"));
    assert!(pager_flat.contains("page_info.filtered_total"));
    assert!(!dns.contains("ui.pagination(&mut page_bound, page_info.pages)"));
    assert!(
        !dns.contains("let matched_label"),
        "DNS history should not duplicate the range above the list"
    );
    assert!(
        !dns.contains("ui.text(matched_label)"),
        "DNS history range should be rendered only by pager_row"
    );
    assert!(dns.contains("按域名筛选"));
    assert!(dns.contains("Filter by domain"));
    let export = dns
        .split("fn dns_export_dialog(")
        .nth(1)
        .expect("dns_export_dialog exists")
        .split("pub(crate) fn page_dns(")
        .next()
        .expect("dns_export_dialog body");
    assert!(export.contains("page_info.total"));
    assert!(export.contains("page_info.filtered_total"));
    let history = dns
        .split("DnsTab::History => {")
        .nth(1)
        .expect("History tab exists");
    assert!(history.contains("page_info.server_paged"));
    assert!(history.contains("filtered_count == 0"));
}

#[test]
fn dns_tabs_default_and_save_errors_switch_to_owning_tab() {
    assert_eq!(crate::DnsTab::default(), crate::DnsTab::General);
    assert_eq!(crate::DnsUi::default().active_tab, crate::DnsTab::General);

    let mut app = crate::UiApp::new(None, None);
    assert_eq!(app.dns_ui.active_tab, crate::DnsTab::General);
    app.settings_draft = Some(valid_settings());
    app.socks_port_text = "10800".into();
    app.http_port_text = "10801".into();
    app.local_doh_port_text = "20853".into();

    app.dns_ui.active_tab = crate::DnsTab::History;
    app.dns_domain_rule_err = Some("example.com: invalid rule".into());
    app.dns_save();
    assert_eq!(app.dns_ui.active_tab, crate::DnsTab::DomainRules);
    assert!(app
        .toasts
        .last()
        .is_some_and(|(text, _)| text.contains("invalid rule")));

    app.toasts.clear();
    app.dns_domain_rule_err = None;
    app.dns_ui.active_tab = crate::DnsTab::General;
    app.dns_rewrite_err = Some("bad.example: invalid rewrite".into());
    app.dns_save();
    assert_eq!(app.dns_ui.active_tab, crate::DnsTab::Rewrites);
    assert!(app
        .toasts
        .last()
        .is_some_and(|(text, _)| text.contains("invalid rewrite")));

    app.toasts.clear();
    app.dns_rewrite_err = None;
    let mut draft = valid_settings();
    draft.dns_domain_rules = vec![DnsDomainRule {
        domain: "bad domain".into(),
        server: String::new(),
        address_family: "auto".into(),
    }];
    app.settings_draft = Some(draft);
    app.dns_ui.active_tab = crate::DnsTab::General;
    app.dns_save();
    assert_eq!(app.dns_ui.active_tab, crate::DnsTab::DomainRules);
    assert!(app
        .toasts
        .last()
        .is_some_and(|(text, _)| text.contains("DNS domain rule")));

    app.toasts.clear();
    let mut draft = valid_settings();
    draft.dns_rewrites = vec![DnsRewriteRule {
        pattern: "bad pattern".into(),
        targets: vec!["203.0.113.7".into()],
        enabled: true,
    }];
    app.settings_draft = Some(draft);
    app.dns_ui.active_tab = crate::DnsTab::DomainRules;
    app.dns_save();
    assert_eq!(app.dns_ui.active_tab, crate::DnsTab::Rewrites);
    assert!(app
        .toasts
        .last()
        .is_some_and(|(text, _)| text.contains("rewrite")));

    app.toasts.clear();
    let mut draft = valid_settings();
    draft.dns_server = "not-an-ip".into();
    app.settings_draft = Some(draft);
    app.dns_servers_text.clear();
    app.dns_ui.active_tab = crate::DnsTab::History;
    app.dns_save();
    assert_eq!(app.dns_ui.active_tab, crate::DnsTab::General);
    assert!(app
        .toasts
        .last()
        .is_some_and(|(text, _)| text.contains("DNS server")));
}

#[test]
fn dns_active_tab_survives_snapshot_refresh_and_resets_on_backend_reset() {
    let mut app = crate::UiApp::new(None, None);
    assert_eq!(app.dns_ui.active_tab, crate::DnsTab::General);
    app.dns_ui.active_tab = crate::DnsTab::History;
    app.apply_settings_snapshot(linkpilot_ipc::SettingsSnapshot {
        config_path: String::new(),
        settings: valid_settings(),
        hot_applied: false,
        restart_required: false,
        restart_reason: None,
        applied_fields: Vec::new(),
        startup_error: None,
        startup_error_path: None,
    });
    assert_eq!(app.dns_ui.active_tab, crate::DnsTab::History);
    app.dns_ui.active_tab = crate::DnsTab::Rewrites;
    app.apply_settings_snapshot(linkpilot_ipc::SettingsSnapshot {
        config_path: String::new(),
        settings: valid_settings(),
        hot_applied: false,
        restart_required: false,
        restart_reason: None,
        applied_fields: Vec::new(),
        startup_error: None,
        startup_error_path: None,
    });
    assert_eq!(app.dns_ui.active_tab, crate::DnsTab::Rewrites);
    app.sync_texts_from_draft();
    assert_eq!(app.dns_ui.active_tab, crate::DnsTab::Rewrites);
    app.reset_backend_state();
    assert_eq!(app.dns_ui.active_tab, crate::DnsTab::General);
}

#[test]
fn dns_cache_and_export_dialogs_use_wide_responsive_modal() {
    let src = crate::test_sources::pages_prefs_source();
    let dns_start = src.find("// DNS page").unwrap();
    let dns_end = src.find("pub(crate) fn page_appearance").unwrap();
    let dns = &src[dns_start..dns_end];
    let cache = dns
        .split("fn dns_cache_dialog(")
        .nth(1)
        .expect("dns_cache_dialog exists")
        .split("fn dns_export_dialog(")
        .next()
        .expect("dns_cache_dialog body");
    let export = dns
        .split("fn dns_export_dialog(")
        .nth(1)
        .expect("dns_export_dialog exists")
        .split("pub(crate) fn page_dns(")
        .next()
        .expect("dns_export_dialog body");
    for (name, body) in [("cache", cache), ("export", export)] {
        assert!(
            body.contains("wide_dialog("),
            "DNS {name} dialog should use the shared wide modal"
        );
        assert!(
            body.contains("tr(lang, \"关闭\", \"Close\")"),
            "DNS {name} dialog should expose the localized close label"
        );
        assert!(
            body.contains("dismissed || close"),
            "DNS {name} dialog should close on chrome dismissal or its Close action"
        );
        for removed in [".dialog(KEY)", "open_dialog(KEY)", "dialog_dismissed(KEY)"] {
            assert!(
                !body.contains(removed),
                "DNS {name} dialog should not use the fixed-width native dialog: {removed}"
            );
        }
    }
    for marker in [
        "dns_cache_list_max_height(window_height)",
        "max_h(list_max_height)",
        "DNS_CACHE_SOURCE_WIDTH",
        "DNS_CACHE_TTL_WIDTH",
        ".tooltip(domain.clone())",
        ".tooltip(secondary.clone())",
        ".tooltip(ips.clone())",
        ".tooltip(source_secondary.clone())",
        ".tooltip(source_primary.clone())",
        ".tooltip(expiry.clone())",
        "Search DNS cache by domain",
        "Remove cache entry",
        "delete_dns_cache_entry",
        "close_dns_cache",
    ] {
        assert!(cache.contains(marker), "DNS cache dialog missing {marker}");
    }
    assert!(!cache.contains(".max_h(300.0)"));
    assert!(!cache.contains(".w(150.0)"));
    assert!(!cache.contains(".w(58.0)"));
    assert!(export.contains("grid_cols(2)"));
}

#[test]
fn appearance_page_keeps_preview_wallpaper_and_theme_without_preview_details() {
    let src = crate::test_sources::pages_prefs_source();
    let appearance_start = src.find("pub(crate) fn page_appearance").unwrap();
    let appearance = &src[appearance_start..];
    for marker in [
        "appearance_preview_card(ui, lang, &draft_visual, preview_dark);",
        "导入壁纸",
        "Import wallpaper",
        "清除壁纸",
        "Clear wallpaper",
        "壁纸预览占位",
        "Wallpaper preview placeholder",
        "壁纸详情",
        "Wallpaper details",
        "材质与壁纸诊断详情",
        "Material & wallpaper diagnostics",
        "高级 JSON",
        "Advanced JSON",
    ] {
        assert!(
            appearance.contains(marker),
            "Appearance page lost preview/wallpaper/theme marker {marker}"
        );
    }
    assert!(!appearance.contains("预览详情"));
    assert!(!appearance.contains("Preview details"));
    assert!(
        !appearance.contains("PNG/BMP decode into a preview here"),
        "Preview-details-only copy should be removed"
    );
}

#[test]
fn settings_layout_groups_switches_without_migration_ui() {
    let src = crate::test_sources::pages_prefs_source();
    let settings_start = src.find("pub(crate) fn page_settings").unwrap();
    let dns_section = src.find("// DNS page").unwrap();
    let settings = &src[settings_start..dns_section];

    // Switches live in responsive multi-column grids instead of one-per-row
    // vertical stacks.
    assert_eq!(
        settings.matches(".switch(").count(),
        10,
        "Settings should keep all ten switches"
    );
    assert!(
        !settings.contains(".column().gap(6).w_fill()"),
        "Settings still stacks controls in a vertical one-per-row column"
    );
    assert_eq!(
        settings.matches("ui.grid_cols(3).w_fill().gap(10)").count(),
        2,
        "General and Network form grids should stay three columns wide"
    );
    assert_eq!(
        settings
            .matches("settings_switch_columns(ui.available_width())")
            .count(),
        3,
        "Startup, Tray and Network switches should use the responsive switch grid"
    );
    assert_eq!(
        settings.matches("ui.grid_cols(switch_columns)").count(),
        3,
        "Startup, Tray and Network switches should render through the grid"
    );
    assert_eq!(
        settings.matches("form_control_theme(&ui.theme())").count(),
        2,
        "General and Network form grids should share scoped form control sizing"
    );

    assert!(
        !settings.contains("migration"),
        "Settings page must not expose legacy migration state or actions"
    );
    assert!(
        !settings.contains("旧版配置迁移") && !settings.contains("旧版文件"),
        "Settings page must not render legacy migration UI"
    );
    assert!(
        !settings.contains("split_row(ui, |ui| {"),
        "Settings should not keep the removed migration action row"
    );
    assert!(
        !settings.contains(".column().gap(6).w_fill()"),
        "Settings should not keep any old vertical control stack"
    );

    // Header actions stay in one compact button group.
    assert!(settings.contains("button_group(ui, |ui|"));
}

#[test]
fn settings_form_uses_default_group_padding_and_compact_outbound_placeholder() {
    let src = crate::test_sources::pages_prefs_source();
    let settings_start = src.find("pub(crate) fn page_settings").unwrap();
    let dns_section = src.find("// DNS page").unwrap();
    let settings = &src[settings_start..dns_section];
    assert!(!settings.contains("style.py(12)"));
    assert!(settings.contains("|style| style.gap(4)"));
    assert!(settings.contains(".placeholder(\"aggregation\")"));
    assert!(!settings.contains(".placeholder(\"aggregation / direct / reject / nic_ethernet\")"));
    assert!(settings.contains("默认出口支持 aggregation、direct、reject 或 nic_* 网卡出口。"));
    assert!(settings
        .contains("Default outbound accepts aggregation, direct, reject or a nic_* adapter id."));
}

#[test]
fn settings_page_merges_appearance_and_about_into_line_tabs() {
    let src = crate::test_sources::pages_prefs_source();
    let settings_start = src.find("const SETTINGS_TABS").unwrap();
    let dns_section = src.find("// DNS page").unwrap();
    let settings = &src[settings_start..dns_section];
    for marker in [
        "const SETTINGS_TABS: [SettingsTab; 4]",
        "SettingsTab::General",
        "SettingsTab::Appearance",
        "SettingsTab::About",
        "SettingsTab::Mcp",
        "tr(lang, \"常规\", \"General\")",
        "tr(lang, \"外观\", \"Appearance\")",
        "tr(lang, \"关于与更新\", \"About & Updates\")",
        "tr(lang, \"MCP 服务\", \"MCP server\")",
        "ui.tabs(&mut active_tab, &settings_tabs).line().changed()",
        "self.settings_ui.active_tab = active_tab;",
        "self.load_settings_tab(active_tab);",
        "match self.settings_ui.active_tab {",
        "SettingsTab::General => self.settings_general_tab(ui, general_actions),",
        "SettingsTab::Appearance => self.page_appearance(ui, appearance_actions),",
        "SettingsTab::About => self.page_about(ui, about_actions),",
        "SettingsTab::Mcp => self.page_mcp(ui),",
    ] {
        assert!(
            settings.contains(marker),
            "merged Settings page missing {marker}"
        );
    }
    let header = settings
        .find("page_header_with(ui, lang, page, |ui| {")
        .expect("Settings page header");
    let tabs = settings
        .find("ui.tabs(&mut active_tab, &settings_tabs).line().changed()")
        .expect("Settings line tabs");
    let dispatch = settings
        .find("match self.settings_ui.active_tab {")
        .expect("Settings tab dispatch");
    assert!(
        header < tabs && tabs < dispatch,
        "tabs should render below the single page header and above tab content"
    );
    assert_eq!(
        settings.matches("ui.tabs(").count(),
        1,
        "Settings page should keep a single line tab bar"
    );

    let header_end = settings
        .find("let mut active_tab = self.settings_ui.active_tab;")
        .expect("header ends before tab state");
    let header = &settings[header..header_end];
    assert_eq!(
        header.matches("button_group(ui, |ui|").count(),
        1,
        "tab header actions should stay in one compact button group"
    );
    assert!(
        header.contains("match active_tab {"),
        "header actions should follow the active Settings tab"
    );
    for marker in [
        "SettingsAction::Save",
        "SettingsAction::Reload",
        "confirm-settings-discard",
        "AppearanceAction::Save",
        "AppearanceAction::Reload",
        "confirm-appearance-reload",
        "保存外观",
        "Save appearance",
        "AboutAction::Check",
        "检查更新",
        "Check for updates",
        "OpTag::McpStatus",
        "OpTag::McpPending",
    ] {
        assert!(
            header.contains(marker),
            "Settings tab-aware header missing {marker}"
        );
    }

    let appearance_start = src.find("pub(crate) fn page_appearance").unwrap();
    let about_start = src.find("pub(crate) fn page_about").unwrap();
    let appearance = &src[appearance_start..about_start];
    let about = &src[about_start..];
    assert!(
        !appearance.contains("page_header_with("),
        "Appearance tab must not render a second page header"
    );
    assert!(
        !about.contains("page_header_with("),
        "About tab must not render a second page header"
    );
    for marker in [
        "appearance_preview_card(ui, lang, &draft_visual, preview_dark);",
        "AppearanceAction::ImportWallpaper",
        "AppearanceAction::Reload",
        "AppearanceAction::Save",
        "begin_appearance_save",
        "confirm-appearance-reload",
    ] {
        assert!(appearance.contains(marker), "Appearance tab lost {marker}");
    }
    for marker in [
        "AboutAction::Check",
        "AboutAction::Download",
        "AboutAction::DownloadOverride",
        "AboutAction::HealthCheck",
        "AboutAction::RefreshUpdateStatus",
        "AboutAction::RequestClearHistory",
        "AboutAction::RequestRestoreBackup",
        "AboutAction::RequestDeleteBackup",
        "AboutAction::OpenUrl",
        "AboutAction::LaunchInstaller",
        "OpTag::UpdaterCheck",
        "OpTag::UpdaterDownload",
        "OpTag::UpdaterHealthCheck",
        "OpTag::UpdaterClearHistory",
        "OpTag::UpdaterRestoreBackup",
        "OpTag::UpdaterDeleteBackup",
        "OpTag::UpdaterLaunchInstaller",
        "confirm-updater-install",
        "confirm-updater-clear-history",
        "confirm-updater-restore-backup",
        "confirm-updater-delete-backup",
        "update_outcome_tone",
        "update_outcome_label",
        "skip_health_check: true",
    ] {
        assert!(about.contains(marker), "About tab lost {marker}");
    }
}

#[test]
fn about_tab_wires_update_management_state_and_bilingual_copy() {
    let src = crate::test_sources::pages_prefs_source();
    let about_start = src.find("pub(crate) fn page_about").unwrap();
    let about = &src[about_start..];
    for marker in [
        "更新前检查通过",
        "Pre-update health check passed",
        "更新前检查未通过",
        "Pre-update health check failed",
        "仍要下载（跳过检查）",
        "Download anyway (skip check)",
        "更新历史",
        "Update history",
        "清除历史",
        "Clear history",
        "更新前配置备份",
        "Pre-update config backups",
        "恢复备份",
        "Restore backup",
        "删除备份",
        "Delete backup",
        "可续传下载",
        "Resumable downloads",
        "已从断点续传",
        "Resumed from partial download",
        "更新已暂停，需手动处理",
        "Update paused; manual action needed",
        "上次更新失败，可重试",
        "Last update failed; retry available",
    ] {
        assert!(
            about.contains(marker),
            "About updater management lost {marker}"
        );
    }
    assert!(
        !about.contains("about.update_notice"),
        "About tab should render management sections rather than a single notice"
    );
}

#[test]
fn update_management_app_wiring_loads_and_operations() {
    let src = crate::test_sources::main_source();
    for marker in [
        "LoadKind::UpdateHistory",
        "LoadKind::UpdateBackups",
        "LoadKind::UpdatePartials",
        "LoadKind::UpdateRecovery",
        "OpTag::UpdaterHealthCheck",
        "OpTag::UpdaterClearHistory",
        "OpTag::UpdaterRestoreBackup",
        "OpTag::UpdaterDeleteBackup",
        "skip_health_check",
        "UpdateDownloadResult",
        "UpdateHealthCheckResult",
        "UpdateHistorySnapshot",
        "UpdateRestoreResult",
        "UpdateRecoverySnapshot",
    ] {
        assert!(src.contains(marker), "app wiring lost {marker}");
    }
}

#[test]
fn prefs_pages_keep_main_titles_without_descriptive_copy() {
    let src = crate::test_sources::pages_prefs_source();
    let production = src.split("#[cfg(test)]").next().expect("production code");
    for removed in [
        "偏好、外观与网络",
        "Preferences, appearance and network",
        "解析策略、上游服务器、域名规则与缓存",
        "Resolution policy, upstream servers, domain rules and cache",
        "材质、强调色、壁纸与高级 JSON",
        "Material, accent, wallpaper and advanced JSON",
        "产品信息与更新",
        "Product info and updates",
        "语言、更新与默认出口",
        "Language, updates and default outbound",
        "登录自启、托盘与关闭行为",
        "Sign-in autostart, tray and close behavior",
        "本地代理端口与 TUN 协议栈",
        "Local proxy ports and TUN stack",
        "代理 DNS 模式、解析策略、服务器与出口网卡",
        "Proxy DNS mode, resolution policy, servers and egress adapter",
        "按域名或后缀覆盖解析服务器",
        "Override upstream DNS per domain or suffix",
        "清理 Core 内存与持久缓存",
        "Clear Core in-memory and persistent cache",
        "缓存管理",
        "Cache management",
        "缓存清除说明",
        "Cache clear details",
        "解析与上游",
        "Resolution & upstreams",
        "最近实际解析的域名、IP 与 DNS 来源",
        "Recent domains, resolved IPs and the DNS source that answered",
        "保存后生效。",
        "Applies after saving.",
        "预览详情",
        "Preview details",
        "多网卡聚合与分流桌面客户端",
        "Multi-adapter aggregation and routing desktop client",
        "点击“检查更新”获取最新版本。",
        "Choose Check for updates to fetch the latest version.",
        "暂无规则，未命中域名使用上方 DNS 策略。",
        "No rules yet; unmatched domains use the DNS policy above.",
    ] {
        assert!(
            !production.contains(removed),
            "pages_prefs.rs still renders {removed}"
        );
    }
    assert_eq!(
        production.matches("page_header_with(").count(),
        2,
        "only Settings and DNS render page headers; merged tabs reuse the Settings header"
    );
    assert!(!production.contains("page_header_with_copy"));
    for marker in [
        "page_header_with(ui, lang, page, |ui| {",
        "section_header(ui, tr(lang, \"通用\", \"General\"));",
        "section_header(ui, tr(lang, \"启动\", \"Startup\"));",
        "section_header(ui, tr(lang, \"网络\", \"Network\"));",
        "section_header(ui, tr(lang, \"域名指定 DNS\", \"Domain-specific DNS\"));",
        "section_header(ui, tr(lang, \"解析记录\", \"DNS resolution history\"));",
        "section_header(ui, tr(lang, \"外观与材质\", \"Appearance & materials\"));",
        "更新通道说明",
        "Wails installers are never downloaded.",
        "未命中域名使用上方 DNS 策略。",
        "unmatched domains use the DNS policy above.",
    ] {
        assert!(production.contains(marker), "pages_prefs.rs lost {marker}");
    }
}

#[test]
fn dns_observability_helpers_format_counts_rates_and_states() {
    let mut status = DNSResolverStatus {
        policy: "auto".into(),
        strict: true,
        queries: 5,
        cache_hits: 1,
        ..Default::default()
    };
    assert_eq!(super::dns::dns_cache_hit_rate_label(Some(&status)), "20.0%");
    status.queries = 0;
    assert_eq!(super::dns::dns_cache_hit_rate_label(Some(&status)), "—");
    assert_eq!(super::dns::dns_cache_hit_rate_label(None), "—");
    assert_eq!(
        super::dns::dns_observability_policy_summary(Lang::Zh, Some(&status)),
        "自动 · 严格"
    );
    assert_eq!(
        super::dns::dns_observability_policy_summary(Lang::En, Some(&status)),
        "Auto · Strict"
    );
    status.strict = false;
    assert_eq!(
        super::dns::dns_observability_policy_summary(Lang::En, Some(&status)),
        "Auto · Non-strict"
    );
    assert_eq!(
        super::dns::dns_observability_policy_summary(Lang::Zh, None),
        "—"
    );

    let endpoint = DNSEndpoint {
        ip: "223.5.5.5".into(),
        host: "dns.alidns.com".into(),
        path: "/dns-query".into(),
        port: 443,
    };
    assert_eq!(
        super::dns::dns_endpoint_display(&endpoint, 443),
        "dns.alidns.com@223.5.5.5/dns-query"
    );
    let mut custom_port = endpoint.clone();
    custom_port.port = 8443;
    assert_eq!(
        super::dns::dns_endpoint_display(&custom_port, 443),
        "dns.alidns.com@223.5.5.5:8443/dns-query"
    );
    let (value, detail) =
        super::dns::dns_endpoints_summary(Lang::En, std::slice::from_ref(&endpoint), 443);
    assert_eq!(value, "1 endpoint · dns.alidns.com@223.5.5.5/dns-query");
    assert_eq!(detail, "1 endpoint\ndns.alidns.com@223.5.5.5/dns-query");
    let (zh_value, zh_detail) = super::dns::dns_endpoints_summary(Lang::Zh, &[], 443);
    assert_eq!(zh_value, "未配置");
    assert_eq!(zh_detail, "未配置");
    let (en_empty, _) = super::dns::dns_endpoints_summary(Lang::En, &[], 853);
    assert_eq!(en_empty, "Not configured");

    let servers = vec!["223.5.5.5".to_string(), "119.29.29.29".to_string()];
    let (legacy_value, legacy_detail) = super::dns::dns_legacy_servers_summary(Lang::Zh, &servers);
    assert_eq!(legacy_value, "2 个服务器 · 223.5.5.5");
    assert_eq!(legacy_detail, "2 个服务器\n223.5.5.5\n119.29.29.29");
    assert_eq!(
        super::dns::dns_legacy_servers_summary(Lang::En, &[]),
        ("Not configured".to_string(), "Not configured".to_string())
    );

    assert_eq!(
        super::dns::dns_observability_state_label(Lang::En, false, true, false, ""),
        ("Loading…".to_string(), Tone::Neutral)
    );
    assert_eq!(
        super::dns::dns_observability_state_label(Lang::En, false, false, true, ""),
        ("Read failed".to_string(), Tone::Danger)
    );
    assert_eq!(
        super::dns::dns_observability_state_label(Lang::En, true, false, false, "running"),
        ("Running".to_string(), Tone::Success)
    );
    assert_eq!(
        super::dns::dns_observability_state_label(Lang::Zh, true, false, false, "stopped"),
        ("已停止".to_string(), Tone::Neutral)
    );
    assert_eq!(
        super::dns::dns_observability_state_label(Lang::En, true, false, true, "running"),
        ("Read failed; showing last data".to_string(), Tone::Danger)
    );
    assert_eq!(
        super::dns::dns_observability_state_label(Lang::En, true, false, false, "starting"),
        ("Starting".to_string(), Tone::Warning)
    );
    assert_eq!(
        super::dns::dns_observability_state_label(Lang::En, true, false, false, "draining"),
        ("Transitioning · draining".to_string(), Tone::Warning)
    );

    assert_eq!(
        super::dns::dns_protocol_stat_text(Lang::Zh, "DoH", Some((2, 1))),
        (
            Some(("成功 2".to_string(), "失败 1".to_string())),
            "DoH · 成功 2 · 失败 1".to_string()
        )
    );
    assert_eq!(
        super::dns::dns_protocol_stat_text(Lang::En, "DoT", Some((1, 0))),
        (
            Some(("Success 1".to_string(), "Failed 0".to_string())),
            "DoT · Success 1 · Failed 0".to_string()
        )
    );
    assert_eq!(
        super::dns::dns_protocol_stat_text(Lang::Zh, "DoH", None),
        (None, "DoH · —".to_string())
    );
    assert_eq!(
        super::dns::dns_protocol_stat_text(Lang::En, "Legacy (UDP/TCP)", None),
        (None, "Legacy (UDP/TCP) · —".to_string())
    );
}

#[test]
fn dns_observability_section_uses_shared_surface_actions_and_states() {
    let src = crate::test_sources::pages_prefs_source();
    let dns_start = src.find("pub(crate) fn page_dns").unwrap();
    let dns_end = src.find("pub(crate) fn page_appearance").unwrap();
    let page = &src[dns_start..dns_end];
    let general_start = page.find("DnsTab::General => {").unwrap();
    let domain_start = page.find("DnsTab::DomainRules => {").unwrap();
    let general = &page[general_start..domain_start];
    for marker in [
        "section_header(ui, tr(lang, \"DNS 观测\", \"DNS observability\"));",
        "let status_ui = self.dns_status_ui.clone();",
        "dns_observability_state_label(",
        "dns_observability_metric_columns(ui.available_width())",
        "stat_tile(ui, tr(lang, \"总查询数\", \"Total queries\"), total_queries);",
        "stat_tile(ui, tr(lang, \"缓存命中率\", \"Cache hit rate\"), hit_rate);",
        "stat_tile(ui, tr(lang, \"缓存条目数\", \"Cache entries\"), cache_entries);",
        "stat_tile(ui, tr(lang, \"进行中查询\", \"In-flight\"), inflight);",
        "tr(lang, \"自动回退次数\", \"Automatic fallbacks\")",
        "dns_protocol_stat(",
        "ui.grid_cols(3).w_fill().gap(8)",
        "dns_observability_policy_summary",
        "dns_endpoints_summary",
        "dns_legacy_servers_summary",
        "DNS_OBSERVABILITY_ERROR_WIDTH",
        "tr(lang, \"查看解析记录\", \"View history\")",
        "DnsAction::OpenDnsHistory",
        "DnsAction::RefreshObservability",
        "dns_observability_phase_notice(",
        "loading_row(ui, lang, status_animations)",
        "empty_state(",
        "let retry_label = tr(lang, \"重试\", \"Retry\");",
        "if alert_error_action(",
        ".icon(IconName::Refresh)",
        ".icon_only()",
        ".tooltip(refresh_label)",
        ".aria_label(refresh_label)",
    ] {
        assert!(
            general.contains(marker),
            "DNS observability block missing {marker}"
        );
    }
    let helper_start = src
        .find("fn dns_protocol_stat_text(")
        .expect("dns_protocol_stat_text helper");
    let helper_end = src[helper_start..]
        .find("fn dns_protocol_stat(")
        .map(|offset| helper_start + offset)
        .expect("dns_protocol_stat boundary");
    let helper_fn = &src[helper_start..helper_end];
    for marker in [
        "tr(lang, \"成功\", \"Success\")",
        "tr(lang, \"失败\", \"Failed\")",
        "\"{protocol} · —\"",
    ] {
        assert!(
            helper_fn.contains(marker),
            "DNS protocol stat text helper missing {marker}"
        );
    }
    assert!(
        !helper_fn.contains("\"OK\""),
        "English protocol success label should match History's Success term"
    );
    let protocol_start = src
        .find("fn dns_protocol_stat(")
        .expect("dns_protocol_stat helper");
    let protocol_end = src[protocol_start..]
        .find("fn dns_test_result_view(")
        .map(|offset| protocol_start + offset)
        .expect("dns_test_result_view boundary");
    let protocol_fn = &src[protocol_start..protocol_end];
    for marker in [
        "let (texts, detail) = dns_protocol_stat_text(lang, protocol, stats);",
        "let failure_tone = match stats {",
        "Some((successes, failures)) if failures > 0 => {",
        "Tone::Warning",
        "Tone::Danger",
        "tone_color(&t, failure_tone)",
        "ui.text(\"—\")",
    ] {
        assert!(
            protocol_fn.contains(marker),
            "DNS protocol stat helper missing {marker}"
        );
    }
    assert!(
        general.contains(".take(3)"),
        "recent failures should be capped at three rows"
    );
    assert!(
        general.contains("record.error.trim()"),
        "recent failure rows should surface the resolver error"
    );
    let observability_start = general.find("DNS 观测").expect("DNS observability");
    let form_start = general
        .find("ui.grid_cols(2).w_fill().gap(10)")
        .expect("resolution settings grid");
    assert!(
        observability_start < form_start,
        "observability should render before the resolution settings form"
    );
    assert!(
        page.contains("self.dns_status_on_page_enter();"),
        "switching back to General should refresh DNS observability"
    );
    assert!(
        !page.contains("LINKPILOT_MOCK_DNS_STATUS"),
        "page code should not depend on mock fixtures"
    );
}
