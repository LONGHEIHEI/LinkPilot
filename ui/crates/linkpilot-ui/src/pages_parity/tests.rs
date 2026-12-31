//! Unit tests for parity renderers and source guards.

use super::connections::*;
use super::connections_rows::connection_created_label;
use super::connections_stats::*;
use crate::util::{format_duration_ms, format_local_time_ms, parse_rfc3339_seconds, Lang};
use linkpilot_ipc::{Outbound, TrafficClosedConnection, TrafficRankItem, TrafficRuleAttribution};

#[test]
fn routing_tabs_and_match_order_share_one_wrapping_row() {
    let src = crate::test_sources::pages_parity_source();
    let routing = src
        .split("pub(crate) fn page_routing(")
        .nth(1)
        .expect("page_routing exists")
        .split("let outbound_options = routing_outbound_options")
        .next()
        .expect("add-rule form follows tabs/order row");
    let header = routing
        .split("let mut type_tab_changed = false;")
        .nth(1)
        .expect("combined tab/order row exists")
        .split("if match_order != self.routing_ui.match_order")
        .next()
        .expect("match order wiring follows row");
    let normalized = header.split_whitespace().collect::<Vec<_>>().join(" ");
    // Type tabs stay on the left and the match-order group (label,
    // select, tooltip) sits on the right of the same wrapping row.
    assert!(normalized.contains(
            "ui.row() .w_fill() .items_center() .justify_between() .gap(12) .flex_wrap() .children(|ui| { if ui.tabs(&mut active_type, &type_tabs).line().changed() { type_tab_changed = true; } ui.row().items_center().gap(8).flex_wrap().children(|ui| {"
        ));
    assert_eq!(header.matches("ui.tabs(").count(), 1);
    let tabs = header
        .find("ui.tabs(&mut active_type, &type_tabs).line()")
        .expect("type tabs");
    let order_label = header
        .find("field_label(ui, tr(lang, \"匹配顺序\", \"Match order\"))")
        .expect("match order label");
    let order_select = header
        .find("ui.select(&mut match_order, &options)")
        .expect("match order select");
    let order_tooltip = header
        .find("同时命中多类规则时，按从左到右的顺序优先匹配。")
        .expect("match order tooltip");
    assert!(tabs < order_label && order_label < order_select && order_select < order_tooltip);
    assert!(!header.contains("tr(lang, \"从左到右优先\", \"Leftmost first\")"));
    assert_eq!(
        header
            .matches("field_label(ui, tr(lang, \"匹配顺序\", \"Match order\"))")
            .count(),
        1
    );
    // Accessibility label and disabled state are preserved before the tooltip.
    assert!(normalized.contains(
            "ui.select(&mut match_order, &options) .aria_label(tr(lang, \"匹配顺序\", \"Match order\")) .disabled(loading || saving || batch_applying) .tooltip(tr("
        ));
    assert!(normalized.contains("\"When multiple rule types match, the leftmost type wins.\""));
    assert!(normalized.contains(".changed();"));
    // Tab switching still updates the active type and clears selection.
    assert!(normalized.contains(
            "if type_tab_changed && active_type != self.routing_ui.active_type { self.routing_ui.active_type = active_type.clone(); self.routing_ui.selected.clear(); }"
        ));
    // Match-order changes still flow through the existing setter.
    let tail = routing
        .split("if match_order != self.routing_ui.match_order")
        .nth(1)
        .expect("match order wiring exists");
    assert!(tail.contains("self.routing_set_match_order(&match_order);"));
}

#[test]
fn routing_toolbar_keeps_one_primary_and_outline_danger_delete() {
    let src = crate::test_sources::pages_parity_source();
    let routing = src
        .split("pub(crate) fn page_routing(")
        .nth(1)
        .expect("page_routing exists")
        .split("pub(super) fn routing_dialogs(")
        .next()
        .expect("routing_dialogs follows page_routing");
    let add_form = routing
        .split("let mut add_clicked = false;")
        .nth(1)
        .expect("add-rule form exists")
        .split("let mut new_filter = filter.clone();")
        .next()
        .expect("rule toolbar follows add-rule form");
    let add_flat = add_form.split_whitespace().collect::<Vec<_>>().join(" ");
    assert_eq!(
        add_form.matches(".primary()").count(),
        1,
        "only Add Rule should be primary in the add-rule form"
    );
    assert_eq!(add_form.matches(".outline()").count(), 0);
    assert_eq!(
        add_form.matches(".ghost()").count(),
        2,
        "Batch add and Select Running Process should be tertiary ghost actions"
    );
    for marker in [
        ".button(tr(lang, \"添加规则\", \"Add Rule\")) .primary() .icon(IconName::Plus)",
        ".button(tr(lang, \"批量添加\", \"Batch add\")) .ghost() .icon(IconName::Plus)",
        ".button(tr(lang, \"选择运行中进程\", \"Select Running Process\")) .ghost() .icon(IconName::Modules)",
    ] {
        assert!(add_flat.contains(marker), "add-rule form missing {marker}");
    }
    let toolbar = routing
        .split("let mut new_filter = filter.clone();")
        .nth(1)
        .expect("rule toolbar exists")
        .split("if new_filter != self.routing_ui.filter")
        .next()
        .expect("rule toolbar wiring follows toolbar");
    let toolbar_flat = toolbar.split_whitespace().collect::<Vec<_>>().join(" ");
    assert_eq!(toolbar.matches(".primary()").count(), 0);
    assert_eq!(toolbar.matches(".outline()").count(), 1);
    assert_eq!(toolbar.matches(".ghost()").count(), 3);
    for marker in [
        "tr(lang, \"一键禁用无效规则\", \"Disable unavailable rules\")",
        "tr(lang, \"导入备份\", \"Import backup\")",
        "tr(lang, \"导出 / 分享\", \"Export / Share\")",
    ] {
        assert!(toolbar.contains(marker), "rule toolbar missing {marker}");
    }
    let disable = toolbar.find("一键禁用无效规则").expect("disable button");
    let disable_ghost = toolbar[disable..]
        .find(".ghost()")
        .map(|index| disable + index)
        .expect("disable button ghost style");
    let import = toolbar.find("导入备份").expect("import button");
    let import_ghost = toolbar[import..]
        .find(".ghost()")
        .map(|index| import + index)
        .expect("import button ghost style");
    let export = toolbar.find("导出 / 分享").expect("export button");
    let export_ghost = toolbar[export..]
        .find(".ghost()")
        .map(|index| export + index)
        .expect("export button ghost style");
    let delete = toolbar.find("删除选中").expect("delete button");
    let delete_outline = toolbar[delete..]
        .find(".outline()")
        .map(|index| delete + index)
        .expect("delete button outline style");
    let trash = toolbar.find("IconName::Trash").expect("delete icon");
    assert!(disable < disable_ghost);
    assert!(import < import_ghost);
    assert!(export < export_ghost);
    assert!(delete < delete_outline && delete_outline < trash);
    assert!(
        !toolbar_flat.contains(".ghost() .icon(IconName::Trash)"),
        "selection delete keeps its dangerous outline treatment"
    );
}

#[test]
fn routing_page_hides_rule_set_subscriptions_and_view_tabs() {
    let src = crate::test_sources::pages_parity_source();
    let routing = src
        .split("pub(crate) fn page_routing(")
        .nth(1)
        .expect("page_routing exists")
        .split("pub(super) fn routing_dialogs(")
        .next()
        .expect("routing_dialogs follows page_routing");
    for removed in [
        "view_tabs",
        "view_sets",
        "规则集订阅",
        "规则订阅",
        "Rule set subscriptions",
        "Rule Set Subscriptions",
        "Rule Subscriptions",
        "rule_sets_panel",
    ] {
        assert!(
            !routing.contains(removed),
            "routing page still exposes removed rule-set view marker {removed}"
        );
    }
    for marker in [
        r#"tr(lang, "重新载入", "Reload")"#,
        r#"tr(lang, "保存更改", "Save changes")"#,
        r#"tr(lang, "测试匹配", "Test match")"#,
        r#"tr(lang, "仅 TUN 模式生效", "TUN mode only")"#,
        r#"tr(lang, "分流规则生效范围", "Routing rule scope")"#,
        "self.routing_reload();",
        "self.routing_save_manual();",
        "self.routing_test_ui.open = true;",
        "ui.tabs(&mut active_type, &type_tabs).line().changed()",
        "routing_set_match_order(&match_order)",
        "self.routing_dialogs(ui);",
    ] {
        assert!(routing.contains(marker), "routing page missing {marker}");
    }
    assert_eq!(
        routing.matches("ui.tabs(").count(),
        1,
        "only the rule-type tabs should remain on the routing page"
    );
    assert!(src.contains("pub(crate) fn page_rulesets("));
    assert!(src.contains("pub(crate) fn rule_sets_panel("));
}

#[test]
fn closed_connections_page_bounds_clamp_and_slice() {
    let empty = closed_connections_page_bounds(0, 3);
    assert_eq!(
        (empty.page, empty.pages, empty.start, empty.end),
        (0, 0, 0, 0)
    );
    let first = closed_connections_page_bounds(15, 4);
    assert_eq!(first.page, 0);
    assert_eq!(first.pages, 1);
    assert_eq!((first.start, first.end), (0, 15));
    let second = closed_connections_page_bounds(16, 1);
    assert_eq!(second.page, 1);
    assert_eq!(second.pages, 2);
    assert_eq!((second.start, second.end), (15, 16));
    let clamped = closed_connections_page_bounds(31, usize::MAX);
    assert_eq!(clamped.page, 2);
    assert_eq!(clamped.pages, 3);
    assert_eq!((clamped.start, clamped.end), (30, 31));
}

#[test]
fn traffic_rank_labels_and_tooltips_cover_known_and_unknown_values() {
    assert_eq!(
        traffic_outbound_label(Lang::Zh, "aggregation", "Ethernet"),
        "多网卡聚合 · Ethernet"
    );
    assert_eq!(
        traffic_outbound_label(Lang::En, "aggregation", "Ethernet"),
        "Multi-NIC Aggregation · Ethernet"
    );
    assert_eq!(traffic_outbound_label(Lang::En, "direct", ""), "Direct");
    assert_eq!(
        traffic_outbound_label(Lang::En, "adapter", "Wi-Fi"),
        "Single-NIC routing · Wi-Fi"
    );
    assert_eq!(traffic_outbound_label(Lang::En, "", ""), "Unknown egress");
    assert_eq!(traffic_outbound_label(Lang::En, "", "Wi-Fi"), "Wi-Fi");

    assert_eq!(traffic_rule_label(Lang::En, "default", ""), "Default rule");
    assert_eq!(
        traffic_rule_label(Lang::En, "rule", "DOMAIN-SUFFIX example.com"),
        "Rule DOMAIN-SUFFIX example.com"
    );
    assert_eq!(
        traffic_rule_label(Lang::En, "rule_set", "Ads"),
        "Rule set Ads"
    );

    let domain = TrafficRankItem {
        key: String::new(),
        connections: 2,
        upload_bytes: 100,
        download_bytes: 200,
        ..Default::default()
    };
    assert_eq!(
        traffic_rank_primary(Lang::En, TrafficRankKind::Domain, &domain),
        "Unknown domain"
    );
    assert_eq!(
        traffic_rank_primary(Lang::Zh, TrafficRankKind::Process, &domain),
        "未知进程"
    );
    assert_eq!(traffic_rank_total(&domain), 300);
    let tooltip = traffic_rank_tooltip(
        Lang::En,
        TrafficRankKind::Domain,
        &domain,
        "Unknown domain",
        "",
    );
    assert!(tooltip.contains("2 connections"));
    assert!(tooltip.contains("Up"));
    assert!(tooltip.contains("Down"));
    assert!(tooltip.contains("Total"));

    let outbound = TrafficRankItem {
        key: "adapter".into(),
        detail: "Wi-Fi".into(),
        ..Default::default()
    };
    assert_eq!(
        traffic_rank_primary(Lang::En, TrafficRankKind::Outbound, &outbound),
        "Single-NIC routing · Wi-Fi"
    );
    assert_eq!(
        traffic_rank_detail(Lang::En, TrafficRankKind::Outbound, &outbound),
        ""
    );

    let rule = TrafficRankItem {
        key: "rule_set".into(),
        label: "RuleSet Ads".into(),
        ..Default::default()
    };
    assert_eq!(
        traffic_rank_primary(Lang::En, TrafficRankKind::Rule, &rule),
        "RuleSet Ads"
    );
    assert_eq!(
        traffic_rank_detail(Lang::En, TrafficRankKind::Rule, &rule),
        "Rule set"
    );
    let default_rule = TrafficRankItem {
        key: "default".into(),
        ..Default::default()
    };
    assert_eq!(
        traffic_rank_primary(Lang::En, TrafficRankKind::Rule, &default_rule),
        "Default rule"
    );
    assert_eq!(
        traffic_rank_detail(Lang::En, TrafficRankKind::Rule, &default_rule),
        ""
    );
}

#[test]
fn closed_connection_labels_handle_destinations_clients_and_timing() {
    assert_eq!(format_duration_ms(0), "0:00");
    assert_eq!(format_duration_ms(61_000), "1:01");
    assert_eq!(format_duration_ms(3_661_000), "1:01:01");
    assert_eq!(format_duration_ms(-5), "0:00");

    let mut connection = TrafficClosedConnection {
        process: "curl.exe".into(),
        protocol: "tcp".into(),
        client: "curl".into(),
        domain: "example.com".into(),
        remote_ip: "203.0.113.7".into(),
        remote_port: "443".into(),
        started_at: "2026-12-22T01:02:03Z".into(),
        ended_at: "2026-12-22T01:02:13Z".into(),
        duration_ms: 0,
        ..Default::default()
    };
    let (primary, secondary) = traffic_closed_destination(Lang::En, &connection);
    assert_eq!(primary, "example.com");
    assert_eq!(secondary, "203.0.113.7:443");
    assert_eq!(traffic_closed_client_label(&connection), "TCP · curl");
    let (duration, range, full) = traffic_closed_time_range(&connection, Lang::En);
    assert_eq!(duration, "0:10");
    let (_, zh_range, _) = traffic_closed_time_range(&connection, Lang::Zh);
    assert_eq!(range, zh_range);
    assert!(!range.contains("AM") && !range.contains("PM"));
    assert!(range.contains('→'));
    assert!(full.contains('→'));

    connection.process = " ".into();
    connection.protocol.clear();
    connection.client.clear();
    connection.domain.clear();
    connection.remote_ip.clear();
    connection.remote_port.clear();
    connection.target = "https://example.com/path".into();
    let (primary, secondary) = traffic_closed_destination(Lang::Zh, &connection);
    assert_eq!(primary, "https://example.com/path");
    assert!(secondary.is_empty());
    assert!(traffic_closed_client_label(&connection).is_empty());

    let unknown = TrafficClosedConnection::default();
    let (primary, secondary) = traffic_closed_destination(Lang::En, &unknown);
    assert_eq!(primary, "Unknown destination");
    assert!(secondary.is_empty());
    let (duration, range, full) = traffic_closed_time_range(&unknown, Lang::En);
    assert_eq!(duration, "—");
    assert_eq!(range, "—");
    assert_eq!(full, "—");
}

#[test]
fn routing_page_exposes_test_match_dialog_and_entry() {
    let src = crate::test_sources::pages_parity_source();
    let routing = src
        .split("pub(crate) fn page_routing(")
        .nth(1)
        .expect("page_routing exists")
        .split("let outbound_options = routing_outbound_options")
        .next()
        .expect("page_routing body");
    for marker in [
        "tr(lang, \"测试匹配\", \"Test match\")",
        "self.routing_test_ui.open = true;",
    ] {
        assert!(routing.contains(marker), "routing page missing {marker}");
    }
    let dialogs_entry = src
        .split("pub(super) fn routing_dialogs(")
        .nth(1)
        .expect("routing dialogs exist")
        .split("pub(super) fn routing_test_match_dialog(")
        .next()
        .expect("routing_dialogs precedes routing_test_match_dialog");
    assert!(dialogs_entry.contains("self.routing_test_match_dialog(ui);"));
    let dialogs = src
        .split("pub(super) fn routing_test_match_dialog(")
        .nth(1)
        .expect("test match dialog exists")
        .split("fn routing_test_match_result_view(")
        .next()
        .expect("dialog body");
    for marker in [
        "routing-test-match",
        "Test Match",
        "start_routing_test_match",
        "routing_test_match_result_view",
        "example.com",
        "203.0.113.7",
        "chrome.exe",
        "443",
        "Test match failed",
    ] {
        assert!(
            dialogs.contains(marker),
            "test match dialog missing {marker}"
        );
    }
    let result = src
        .split("fn routing_test_match_result_view(")
        .nth(1)
        .expect("result view exists");
    for marker in [
        "routing_outbound_display(",
        "routing_test_source_label(",
        "routing_test_reason_label(",
        "routing_test_issue_reason_label(",
        "unavailable_rule_sets",
        "summary_cell(",
        "tooltip(",
    ] {
        assert!(result.contains(marker), "result view missing {marker}");
    }
    assert!(!src.contains("\u{5b9e}\u{65f6}\u{901f}\u{7387}"));
}

#[test]
fn connections_group_children_indent_below_flush_header() {
    let src = crate::test_sources::pages_parity_source();
    assert!((12.0..=28.0).contains(&CONNECTION_CHILD_INDENT));
    let row = src
        .split("fn connection_row(")
        .nth(1)
        .expect("connection_row exists")
        .split("#[allow(clippy::too_many_arguments)]")
        .next()
        .expect("process group renderer follows connection row");
    assert!(row.contains(".px(8)"));
    assert!(row.contains(".pl(8.0 + indent)"));
    assert!(!row.contains("connection_row("));
    let render = src
        .split("fn render_process_group(")
        .nth(1)
        .expect("render_process_group exists")
        .split("fn routing_outbound_options(")
        .next()
        .expect("routing outbound helper follows process group");
    let header = render
        .split("if response.clicked() {")
        .next()
        .expect("group header precedes toggle");
    assert!(header.contains(".px(8)"));
    assert!(!header.contains(".pl("));
    assert!(!header.contains("CONNECTION_CHILD_INDENT"));
    let expanded = render
        .rsplit("if is_expanded {")
        .next()
        .expect("expanded branch exists");
    assert!(expanded.contains("CONNECTION_CHILD_INDENT"));
    let connections = src
        .split("pub(crate) fn page_connections(")
        .nth(1)
        .expect("page_connections exists")
        .split("fn connections_quick_rule_dialog(")
        .next()
        .expect("quick rule dialog follows connections page");
    let adapter_children = connections
        .split("for connection in &group.connections {")
        .nth(1)
        .expect("adapter group child rows exist");
    assert!(adapter_children.contains("CONNECTION_CHILD_INDENT"));
    // Ungrouped top-level connection rows stay flush.
    assert!(connections.contains("connection_row(ui, lang, connection, now, &mut quick_add, 0.0);"));
}

#[test]
fn connections_use_up_down_labels_and_distinct_direction_colors() {
    let src = crate::test_sources::pages_parity_source();
    assert!(!src.contains("tr(lang, \"上传\", \"uploaded\")"));
    assert!(!src.contains("tr(lang, \"下载\", \"downloaded\")"));
    assert!(src.contains("tr(lang, \"上行\", \"Up\")"));
    assert!(src.contains("tr(lang, \"下行\", \"Down\")"));
    assert!(src.contains("traffic_up_color(&t)"));
    assert!(src.contains("traffic_down_color(&t)"));
    let connections = src
        .split("pub(crate) fn page_connections(")
        .nth(1)
        .expect("page_connections exists")
        .split("fn connections_quick_rule_dialog(")
        .next()
        .expect("quick rule dialog follows connections page");
    assert!(connections.contains("let up_color = traffic_up_color(&t);"));
    assert!(connections.contains("let down_color = traffic_down_color(&t);"));
    let summary = connections
        .split("let mut total_up: i64 = 0;")
        .nth(1)
        .expect("connections summary totals exist")
        .split("if load_error {")
        .next()
        .expect("summary precedes load error");
    assert_eq!(summary.matches("text_color(up_color)").count(), 3);
    assert_eq!(summary.matches("text_color(down_color)").count(), 3);
    let up_value = summary
        .split("format_connection_bytes(total_up))")
        .nth(1)
        .expect("summary up total text exists")
        .split(';')
        .next()
        .expect("summary up total text chain ends");
    assert!(up_value.contains(".text_color(up_color)"));
    let down_value = summary
        .split("format_connection_bytes(total_down))")
        .nth(1)
        .expect("summary down total text exists")
        .split(';')
        .next()
        .expect("summary down total text chain ends");
    assert!(down_value.contains(".text_color(down_color)"));
    let adapter_group = connections
        .split("for group in group_connections_by_adapter(&page_items, &[]) {")
        .nth(1)
        .expect("adapter-grouped connections exist")
        .split("if group_processes {")
        .next()
        .expect("adapter group speeds precede children");
    assert_eq!(adapter_group.matches("text_color(up_color)").count(), 2);
    assert_eq!(adapter_group.matches("text_color(down_color)").count(), 2);
    let row = src
        .split("fn connection_row(")
        .nth(1)
        .expect("connection_row exists")
        .split("#[allow(clippy::too_many_arguments)]")
        .next()
        .expect("process group renderer follows connection row");
    assert!(row.contains("let up_color = traffic_up_color(&t);"));
    assert!(row.contains("let down_color = traffic_down_color(&t);"));
    assert_eq!(row.matches("text_color(up_color)").count(), 2);
    assert_eq!(row.matches("text_color(down_color)").count(), 2);
    let render = src
        .split("fn render_process_group(")
        .nth(1)
        .expect("render_process_group exists")
        .split("fn routing_outbound_options(")
        .next()
        .expect("routing outbound helper follows process group");
    assert!(render.contains("let up_color = traffic_up_color(&t);"));
    assert!(render.contains("let down_color = traffic_down_color(&t);"));
    assert_eq!(render.matches("text_color(up_color)").count(), 2);
    assert_eq!(render.matches("text_color(down_color)").count(), 2);
}

#[test]
fn parity_pages_keep_main_titles_without_explanatory_copy() {
    let src = crate::test_sources::pages_parity_source();
    let production = src.split("#[cfg(test)]").next().expect("production code");
    assert!(!production.contains("page_header_with_copy"));
    for removed in [
            "当前加速会话的实时网络流",
            "Live network flows in this acceleration session",
            "按进程查看目标域名、远端 IP、实际出口网卡、分流策略与会话流量。",
            "Inspect destination domains, remote IPs, actual egress adapters, routing policy, and session traffic by process.",
            "高级分流规则",
            "Advanced Split Rules",
            "决定每类流量从哪条链路离开",
            "Choose the exit path for each type of traffic",
            "按进程、域名或 IP 指定出口；同时命中多类规则时，按所选匹配顺序处理。",
            "Choose an egress by process, domain or IP. When multiple types match, the selected order decides which takes precedence.",
            "规则保存后会自动热更新；已有连接保持当前路径，新连接使用新规则。",
            "Saved rules are hot-reloaded automatically. Existing connections keep their current path; new connections use the updated rules.",
            "订阅类似 Clash / sing-box 的域名分类列表，把一整类网络一键指定到某个出口，无需逐条填写域名。",
            "Subscribe to Clash / sing-box style domain category lists and route a whole category through one outbound without typing domains one by one.",
            "已下载并解析的条目；实际出口还受手动规则和优先级影响。",
            "Downloaded entries; manual rules and priorities also affect routing.",
            "tr(lang, \"从左到右优先\", \"Leftmost first\")",
            "来自当前活动连接",
            "From the active connection",
            "保存后自动热更新；已有连接保持当前路径，新连接使用新规则。",
            "Rules hot-reload after saving; existing connections keep their path and new connections use the new rule.",
            "每行输入一个进程名，名称中的空格与标点会完整保留。",
            "Enter one process per line; spaces and punctuation are preserved.",
            "每行输入一项，也支持逗号、分号或空格分隔。",
            "Enter one value per line, or separate values with commas, semicolons, or spaces.",
            "进程名中的空格和标点会保留；请使用换行或 Tab 分隔。",
            "Spaces and punctuation in process names are preserved; use line breaks or tabs as separators.",
            "域名和 IP 也可使用空格或 Tab 分隔；单次最多 2000 条。",
            "Domains and IPs may also be separated by spaces or tabs; up to 2,000 values per batch.",
            "还没有规则集；在下方添加订阅地址即可按类别分流。",
            "No rule sets yet; add a subscription below to route by category.",
            "订阅地址已保存，尚无本地规则内容。点击「立即更新」下载后即可查看。",
            "Subscription saved, but no local rules are available. Choose Update now to download them.",
        ] {
            assert!(
                !production.contains(removed),
                "pages_parity.rs still renders {removed}"
            );
        }
    assert!(production.contains("page_header_with(ui, lang, Page::Connections"));
    assert!(production.contains("page_header_with(ui, lang, Page::Routing"));
    assert!(production.contains("page_header_with(ui, lang, Page::RuleSets"));
    assert!(production
        .contains("section_header(ui, tr(lang, \"订阅管理\", \"Subscription management\"));"));
    assert!(production.contains("保存后热更新；已有连接保持原路径，新连接使用新规则。"));
    assert!(production.contains("Rules hot-reload on save; existing connections keep their path, new connections use the new rule."));
    assert!(production.contains("每行一个进程名；空格与标点完整保留，也可用 Tab 分隔。"));
    assert!(production.contains("尚无本地规则"));
    assert!(production.contains("No local rules yet"));
}

#[test]
fn traffic_attribution_labels_and_fallbacks_cover_structured_connections() {
    let outbounds = vec![Outbound {
        id: "proxy".into(),
        label: "Proxy".into(),
    }];
    let manual = TrafficRuleAttribution {
        matched_by: "rule".into(),
        rule_key: "manual:domain:example.com".into(),
        rule_index: 2,
        match_type: "domain".into(),
        value: "example.com".into(),
        description: "#2 domain example.com -> proxy".into(),
        outbound: "proxy".into(),
        ..Default::default()
    };
    assert_eq!(
        traffic_attribution_label(Lang::En, &manual),
        "Manual rule #2"
    );
    assert_eq!(traffic_attribution_label(Lang::Zh, &manual), "手动规则 #2");
    assert_eq!(
        traffic_attribution_detail(Lang::En, &manual, &outbounds),
        "Domain example.com · Proxy"
    );
    let manual_tooltip = traffic_attribution_tooltip(Lang::En, &manual);
    assert!(manual_tooltip.contains("Manual rule #2"));
    assert!(manual_tooltip.contains("Domain example.com"));

    let set = TrafficRuleAttribution {
        matched_by: "rule_set".into(),
        rule_set_id: "ads".into(),
        rule_set_name: "Ads".into(),
        rule_set_entry_kind: "domain_suffix".into(),
        rule_set_entry_value: "ads.example".into(),
        outbound: "reject".into(),
        ..Default::default()
    };
    assert_eq!(
        traffic_attribution_label(Lang::En, &set),
        "Rule set \"Ads\""
    );
    assert_eq!(
        traffic_attribution_detail(Lang::En, &set, &outbounds),
        "domain suffix ads.example · Reject connection"
    );
    assert!(traffic_attribution_tooltip(Lang::Zh, &set).contains("域名后缀 ads.example"));

    let default = TrafficRuleAttribution {
        matched_by: "default".into(),
        outbound: "direct".into(),
        ..Default::default()
    };
    assert_eq!(
        traffic_attribution_label(Lang::En, &default),
        "Default rule"
    );
    assert_eq!(
        traffic_attribution_detail(Lang::En, &default, &outbounds),
        "Direct"
    );

    let legacy = TrafficClosedConnection {
        matched_by: "rule".into(),
        matched_rule: "DOMAIN legacy.example".into(),
        ..Default::default()
    };
    assert_eq!(
        traffic_closed_rule_label(Lang::En, &legacy),
        "Rule DOMAIN legacy.example"
    );
    let structured = TrafficClosedConnection {
        matched_by: "rule".into(),
        matched_rule: "DOMAIN legacy.example".into(),
        rule_attribution: Some(set),
        ..Default::default()
    };
    assert_eq!(
        traffic_closed_rule_label(Lang::En, &structured),
        "Rule set \"Ads\""
    );
    let empty_attr = TrafficClosedConnection {
        matched_by: "default".into(),
        rule_attribution: Some(TrafficRuleAttribution::default()),
        ..Default::default()
    };
    assert_eq!(
        traffic_closed_rule_label(Lang::En, &empty_attr),
        "Default rule"
    );
}

#[test]
fn connections_rows_show_local_created_time_and_created_sort_controls() {
    let src = crate::test_sources::pages_parity_source();
    assert!(src.contains("ConnectionSortKey::Created => tr(lang, \"创建时间\", \"Created\")"));
    let created_helper = src
        .split("fn connection_created_label(")
        .nth(1)
        .expect("connection_created_label exists")
        .split("pub(super) fn connection_row(")
        .next()
        .expect("connection_row follows created helper");
    assert!(created_helper.contains(
        "let started_ms = parse_rfc3339_seconds(started_at).map(|seconds| seconds * 1000);"
    ));
    assert!(created_helper.contains("format_local_time_ms(started_ms, lang)"));
    assert!(created_helper.contains("format_created_at_label(lang, &started_label)"));
    let rows = src
        .split("pub(super) fn connection_row(")
        .nth(1)
        .expect("connection_row exists")
        .split("fn routing_outbound_options(")
        .next()
        .expect("routing outbound helper follows process group");
    assert!(rows.contains("connection_created_label(lang, &connection.started_at)"));
    assert!(rows.contains("format_connection_duration(&connection.started_at, now)"));
    let group_header = rows
        .split("fn render_process_group(")
        .nth(1)
        .expect("render_process_group exists")
        .split("if response.clicked() {")
        .next()
        .expect("group header precedes toggle");
    assert!(group_header.contains("connection_created_label(lang, &group.summary.started_at)"));
    assert!(!group_header.contains("\"最长连接\""));
    assert!(!group_header.contains("\"Longest\""));
    assert!(group_header.contains("\"最长连接的创建时间\""));
    assert!(group_header.contains("\"Created time of the longest connection\""));
    let connections = src
        .split("pub(crate) fn page_connections(")
        .nth(1)
        .expect("page_connections exists")
        .split("fn connections_quick_rule_dialog(")
        .next()
        .expect("quick rule dialog follows connections page");
    assert!(connections
        .contains("for key in [ConnectionSortKey::Duration, ConnectionSortKey::Created]"));
    assert!(connections.contains("connection_sort_button(ui, lang, key, sort, 0.0)"));
    assert!(connections.contains("connection_sort_button(ui, lang, key, sort, width)"));
    assert!(connections.contains("Search connections"));
    assert!(connections.contains("Search process, domain, IP, or adapter"));
    assert!(connections.contains(".w(260.0)"));
}

#[test]
fn connections_created_label_handles_fractional_offsets_and_missing_values() {
    let fractional = "2026-12-22T01:02:03.987654321Z";
    let seconds = parse_rfc3339_seconds(fractional).expect("Go RFC3339Nano timestamp");
    let en_expected = format_local_time_ms(Some(seconds * 1000), Lang::En);
    let zh_expected = format_local_time_ms(Some(seconds * 1000), Lang::Zh);
    assert_eq!(
        connection_created_label(Lang::En, fractional),
        format!("Created {}", en_expected)
    );
    assert_eq!(
        connection_created_label(Lang::Zh, fractional),
        format!("创建于 {}", zh_expected)
    );
    let offset = "2026-12-22T09:02:03.5+08:00";
    assert_eq!(parse_rfc3339_seconds(offset), Some(seconds));
    assert_eq!(
        connection_created_label(Lang::En, offset),
        connection_created_label(Lang::En, fractional)
    );
    assert_eq!(connection_created_label(Lang::En, ""), "Created —");
    assert_eq!(
        connection_created_label(Lang::Zh, "not-a-timestamp"),
        "创建于 —"
    );
}

#[test]
fn traffic_page_source_keeps_tabs_rankings_trend_states_and_export_dialog() {
    let src = crate::test_sources::pages_parity_source();
    let traffic = src
        .split("pub(crate) fn page_traffic(")
        .nth(1)
        .expect("page_traffic exists");
    for marker in [
        "traffic_live_tab(",
        "traffic_trend_tab(",
        "traffic_details_tab(",
        "traffic_export_dialog(",
        "TRAFFIC_RANK_DEFAULT_LIMIT",
        "traffic_trend_summary(",
        "traffic_trend_chart_view(",
        "traffic_closed_filter_values(",
        "connections_closed_row(",
        "form_row(ui",
        "button_group(ui",
        "traffic-export",
        "导出流量明细",
        "Export traffic details",
        "后端仅保留约 2 分钟（120 个 1 秒采样）",
        "Only about 2 minutes (120 one-second samples) are kept, which cannot cover the selected range; showing the available {span} of data below.",
        "Search process or domain",
        "Search process, domain, target, or egress",
        "Exports up to 300 rows at once",
        "Page::Traffic",
    ] {
        assert!(traffic.contains(marker), "Traffic page missing {marker}");
    }
    assert!(!traffic.contains("top_connections"));
    assert!(traffic.contains("self.traffic_ui.ranks_expanded = !expanded;"));
    assert!(traffic.contains("self.traffic_ui.tab"));
    assert!(traffic.contains("self.traffic_ui.trend_range"));
    assert!(traffic.contains("self.traffic_ui.detail_page = page;"));
    let live = traffic
        .split("fn traffic_live_tab(")
        .nth(1)
        .expect("traffic_live_tab exists")
        .split("fn traffic_trend_tab(")
        .next()
        .expect("traffic_trend_tab follows traffic_live_tab");
    for marker in [
        "connections_rank_group(",
        "采样于",
        "Sampled",
        "等待 Core 遥测",
        "Waiting for Core telemetry",
    ] {
        assert!(live.contains(marker), "Live tab missing {marker}");
    }
    for removed in ["metric_cell(", "条活动连接", "tag_selectable("] {
        assert!(
            !live.contains(removed),
            "Live tab still renders duplicate status card marker {removed}"
        );
    }
    let chart = src
        .split("fn traffic_trend_chart_view(")
        .nth(1)
        .expect("traffic_trend_chart_view exists")
        .split("impl UiApp")
        .next()
        .expect("impl UiApp follows traffic_trend_chart_view");
    for marker in [
        ".canvas(Sizing::FILL, height)",
        "TRAFFIC_TREND_PLOT_INSET",
        "Rect::new(plot_left, 0.0, plot_width, height)",
        "流量趋势曲线",
        "Traffic trend curve",
        "ui.tooltip(&response, detail.to_string())",
    ] {
        assert!(
            chart.contains(marker),
            "Traffic trend chart missing {marker}"
        );
    }
    for removed in ["ui.available_width()", "Rect::new(0.0, 0.0, width, height)"] {
        assert!(
            !chart.contains(removed),
            "Traffic trend chart still overflows canvas marker {removed}"
        );
    }
}

#[test]
fn connections_page_has_no_embedded_traffic_statistics_view() {
    let src = crate::test_sources::pages_parity_source();
    let connections = src
        .split("pub(crate) fn page_connections(")
        .nth(1)
        .expect("page_connections exists")
        .split("fn connections_quick_rule_dialog(")
        .next()
        .expect("quick rule dialog follows connections page");
    for marker in [
        "view_tabs",
        "ConnectionsView",
        "connections_set_view",
        "connections_statistics_view",
        "规则命中",
        "Rule hits",
        "流量统计",
        "Statistics",
    ] {
        assert!(
            !connections.contains(marker),
            "Connections page still contains embedded statistics marker {marker}"
        );
    }
    for marker in [
        "traffic_phase_display",
        "traffic_closed_rule_label",
        "traffic_attribution_label",
        "connections_closed_row(",
        "connections_rank_group(",
        "connections_totals_block(",
        "closed_connections_page_bounds(",
    ] {
        assert!(
            src.contains(marker),
            "shared Traffic helpers missing {marker}"
        );
    }
    for removed in [
        "ConnectionsView",
        "TrafficRuleScope",
        "TrafficRuleSort",
        "connections_statistics_view",
        "connections_rule_group",
        "traffic_rule_stat_order",
        "traffic_rule_stat_status_label",
        "traffic_rule_stat_primary",
        "traffic_rule_stat_detail",
        "traffic_rule_metrics",
        "traffic_rule_metric_total",
    ] {
        assert!(
            !src.contains(removed),
            "removed embedded Connections statistics helper still present: {removed}"
        );
    }
}

#[test]
fn routing_tools_panel_exposes_analysis_diff_and_simulation() {
    let src = crate::test_sources::pages_parity_source();
    let routing = src
        .split("pub(crate) fn page_routing(")
        .nth(1)
        .expect("page_routing exists");
    let panel_pos = routing
        .find("self.routing_tools_panel(ui);")
        .expect("routing page renders the tools panel");
    let dialogs_pos = routing
        .find("self.routing_dialogs(ui);")
        .expect("routing page renders dialogs");
    assert!(
        panel_pos < dialogs_pos,
        "routing tools panel should render before dialogs"
    );

    let tools = src
        .split("//! Read-only routing analysis, diff and simulation panel.")
        .nth(1)
        .expect("routing tools panel source exists")
        .split("//! Rule Sets panel renderer")
        .next()
        .expect("routing tools source precedes rulesets");
    for marker in [
        "pub(super) fn routing_tools_panel(",
        "ui.collapsible(",
        ".open(&mut open)",
        "配置分析与规则测试",
        "Configuration analysis & rule testing",
        "冲突与优先级",
        "Conflicts & priority",
        "与已保存配置的差异",
        "Diff against saved configuration",
        "规则模拟",
        "Rule simulation",
        "域名或 URL（可选）",
        "Domain or URL (optional)",
        "进程名或路径（可选）",
        "Process name or path (optional)",
        "sim_domain",
        "sim_ip",
        "sim_process",
        "sim_port",
        "routing_analysis_view(",
        "routing_diff_view(",
        "routing_simulation_view(",
        "routing_conflicts_table(",
        "routing_diff_changes_table(",
        "routing_test_match_result_view(",
        "routing_tools_sim_input_changed(",
        "routing_config_source_label(",
        "routing_conflict_subject_label(",
        "routing_diff_change_label(",
        "routing_simulation_step_target_label(",
        "loading_row(",
        "loading_spinner(",
        "notice_auto(",
        "empty_state(",
        "info_tip(",
        "field_label(",
        "summary_cell(",
        "tag_selectable(",
        "status_text(",
    ] {
        assert!(
            tools.contains(marker),
            "routing tools panel missing {marker}"
        );
    }
    for removed in [
        "view_tabs",
        "view_sets",
        "规则集订阅",
        "规则订阅",
        "rule_sets_panel",
        "\u{5b9e}\u{65f6}\u{901f}\u{7387}",
    ] {
        assert!(
            !tools.contains(removed),
            "routing tools panel exposes removed marker {removed}"
        );
    }
}
