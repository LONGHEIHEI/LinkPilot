//! Client-side mirrors of the backend's input validation.
//!
//! The Go headless handlers validate every request independently; these
//! helpers let the UI reject obviously bad input before sending it and keep
//! parity between both ends of the protocol (see `phase1Handlers` in
//! `desktop/internal/headless/handlers.go`).

/// Maximum accepted path length in bytes on both ends.
pub const MAX_PATH_LEN: usize = 4096;
/// Maximum accepted URL length in bytes.
pub const MAX_URL_LEN: usize = 2048;
/// Maximum routing rules accepted by the read-only routing tools, matching
/// `services.RoutingToolsMaxRules`.
pub const MAX_ROUTING_RULES: usize = 2000;
/// Maximum external rule sets accepted in a routing tools config, matching
/// `services.RuleSetMaxCount`.
pub const MAX_ROUTING_RULE_SETS: usize = 16;
/// Maximum draft rule id length in bytes accepted by `routing.diff`.
pub const MAX_ROUTING_DIFF_RULE_ID_LEN: usize = 128;

use std::net::IpAddr;

use crate::types::{RoutingConfigInput, RoutingDiffConfigInput, RoutingRule, RoutingRuleSetInput};

/// Validates a file/directory path exchanged with the headless backend.
///
/// Rules shared with the Go handlers: trimmed value must be non-empty, must
/// not contain NUL, and must be at most [`MAX_PATH_LEN`] bytes.
pub fn validate_path(path: &str) -> Result<(), String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("path is required".into());
    }
    if trimmed.len() > MAX_PATH_LEN {
        return Err(format!("path is longer than {MAX_PATH_LEN} bytes"));
    }
    if trimmed.contains('\0') {
        return Err("path must not contain NUL".into());
    }
    Ok(())
}

/// Validates an absolute directory path for `host.openDirectory`.
pub fn validate_directory_path(path: &str) -> Result<(), String> {
    validate_path(path)?;
    let trimmed = path.trim();
    let absolute = trimmed.starts_with('/')
        || trimmed.starts_with('\\')
        || (trimmed.len() >= 3
            && trimmed.as_bytes()[1] == b':'
            && (trimmed.as_bytes()[2] == b'\\' || trimmed.as_bytes()[2] == b'/'));
    if !absolute {
        return Err("path must be an absolute directory path".into());
    }
    Ok(())
}

/// Validates an http(s) URL for `host.openURL`.
///
/// Rules mirror the Go handler: non-empty, at most [`MAX_URL_LEN`] bytes, no
/// whitespace or control characters, scheme `http` or `https`, a host, and no
/// embedded credentials (`user:pass@host`).
pub fn validate_url(url: &str) -> Result<(), String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("url is required".into());
    }
    if trimmed.len() > MAX_URL_LEN {
        return Err(format!("url is longer than {MAX_URL_LEN} bytes"));
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("url contains invalid characters".into());
    }
    let rest = if trimmed.len() >= 7 && trimmed[..7].eq_ignore_ascii_case("http://") {
        &trimmed[7..]
    } else if trimmed.len() >= 8 && trimmed[..8].eq_ignore_ascii_case("https://") {
        &trimmed[8..]
    } else {
        return Err("url must be an http(s) URL".into());
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.is_empty() {
        return Err("url must include a host".into());
    }
    if authority.contains('@') {
        return Err("url must not include credentials".into());
    }
    Ok(())
}

/// Validates a TCP/UDP port entered in the UI.
pub fn validate_port(port: u16) -> Result<(), String> {
    if port == 0 {
        return Err("port must be between 1 and 65535".into());
    }
    Ok(())
}

/// Validates the optional connection context for `routing.testMatch`.
///
/// Mirrors `normalizeRoutingTestInput` in
/// `desktop/internal/services/routing_test_match.go`: at least one of domain,
/// IP or process name must be present; each supplied field must be valid on its
/// own. The port is accepted only to report that routing rules ignore it.
pub fn validate_routing_test_input(
    domain: &str,
    ip: &str,
    process_name: &str,
    port: Option<u16>,
) -> Result<(), String> {
    let domain = domain.trim();
    let ip = ip.trim();
    let process_name = process_name.trim();
    if domain.is_empty() && ip.is_empty() && process_name.is_empty() {
        return Err("at least one of domain, ip or process_name is required".into());
    }
    if !domain.is_empty() {
        let value = domain.trim_end_matches('.').to_ascii_lowercase();
        if value.is_empty()
            || value.len() > 253
            || value
                .chars()
                .any(|c| c.is_control() || c.is_whitespace() || "/\\:?#@*".contains(c))
            || value.parse::<std::net::IpAddr>().is_ok()
        {
            return Err("domain is invalid".into());
        }
        for label in value.split('.') {
            if label.is_empty()
                || label.len() > 63
                || label.starts_with('-')
                || label.ends_with('-')
            {
                return Err("domain label is invalid".into());
            }
        }
    }
    if !ip.is_empty() && ip.parse::<std::net::IpAddr>().is_err() {
        return Err("ip must be a single valid IP address".into());
    }
    if !process_name.is_empty()
        && (process_name.len() > 260
            || process_name.contains(['/', '\\', ':'])
            || process_name.chars().any(|c| c.is_control()))
    {
        return Err("process_name must be a bare process name".into());
    }
    if let Some(port) = port {
        validate_port(port)?;
    }
    Ok(())
}

fn routing_outbound_valid(value: &str) -> bool {
    value == "aggregation"
        || value == "direct"
        || value == "reject"
        || value == "nic_ethernet"
        || value == "nic_wifi"
        || (value.starts_with("nic_") && value.len() > 4)
}

fn canonical_routing_match_type(value: &str) -> Option<&'static str> {
    match value.trim().to_ascii_lowercase().as_str() {
        "process" | "process_name" => Some("process"),
        "domain" | "domain_suffix" => Some("domain"),
        "ip" | "ip_cidr" => Some("ip"),
        _ => None,
    }
}

fn validate_routing_match_order(order: &[String]) -> Result<(), String> {
    if order.len() != 3 {
        return Err("match_order must contain process, domain and ip".into());
    }
    let mut seen = [false; 3];
    for kind in order {
        let slot = match kind.as_str() {
            "process" => 0,
            "domain" => 1,
            "ip" => 2,
            _ => return Err(format!("match_order contains unknown kind: {kind}")),
        };
        if seen[slot] {
            return Err("match_order must not contain duplicates".into());
        }
        seen[slot] = true;
    }
    Ok(())
}

fn validate_routing_default_outbound(value: &str) -> Result<(), String> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(());
    }
    if !routing_outbound_valid(value)
        || value.len() > 260
        || value.contains(['\0', '\r', '\n', '\t'])
    {
        return Err("default_outbound is invalid".into());
    }
    Ok(())
}

fn validate_routing_rule_set_url(value: &str) -> Result<(), String> {
    let value = value.trim();
    if value.is_empty() {
        return Err("rule set url is required".into());
    }
    if value.len() > MAX_URL_LEN {
        return Err(format!("rule set url is longer than {MAX_URL_LEN} bytes"));
    }
    if value.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("rule set url must not contain whitespace or control characters".into());
    }
    let scheme_ok = value
        .get(..8)
        .map(|prefix| prefix.eq_ignore_ascii_case("https://"));
    if scheme_ok != Some(true) {
        return Err("rule set url must use https".into());
    }
    let rest = value.get(8..).unwrap_or("");
    if rest.is_empty() || rest.contains('#') {
        return Err("rule set url must be a clean https address without fragment".into());
    }
    let authority = rest.split(['/', '?']).next().unwrap_or("");
    if authority.is_empty() {
        return Err("rule set url is missing a host".into());
    }
    if authority.contains('@') {
        return Err("rule set url must not contain credentials".into());
    }
    let (host, port) = if let Some(after_bracket) = authority.strip_prefix('[') {
        let Some((host, tail)) = after_bracket.split_once(']') else {
            return Err("rule set url host is invalid".into());
        };
        if host.is_empty() {
            return Err("rule set url is missing a host".into());
        }
        if tail.is_empty() {
            (host, None)
        } else if let Some(port) = tail.strip_prefix(':') {
            (host, Some(port))
        } else {
            return Err("rule set url host is invalid".into());
        }
    } else if let Some((host, port)) = authority.split_once(':') {
        if port.contains(':') {
            return Err("rule set url host is invalid".into());
        }
        (host, Some(port))
    } else {
        (authority, None)
    };
    if host.is_empty() {
        return Err("rule set url is missing a host".into());
    }
    if let Some(port) = port {
        let valid = !port.is_empty()
            && port.chars().all(|c| c.is_ascii_digit())
            && port.parse::<u16>().map(|p| p > 0).unwrap_or(false);
        if !valid {
            return Err("rule set url port is invalid".into());
        }
    }
    Ok(())
}

fn validate_routing_rule_sets(sets: &[RoutingRuleSetInput]) -> Result<(), String> {
    if sets.len() > MAX_ROUTING_RULE_SETS {
        return Err(format!(
            "at most {MAX_ROUTING_RULE_SETS} rule sets are supported"
        ));
    }
    let mut seen = std::collections::HashSet::new();
    for set in sets {
        let id = set.id.trim();
        if id.is_empty() {
            return Err("rule set id is required".into());
        }
        if !seen.insert(id) {
            return Err(format!("duplicate rule set id: {id}"));
        }
        let name = set.name.trim();
        if name.is_empty() || name.chars().count() > 64 {
            return Err("rule set name must be 1-64 characters".into());
        }
        validate_routing_rule_set_url(&set.url)?;
        if !routing_outbound_valid(&set.outbound) {
            return Err(format!("unknown outbound for rule set {name}"));
        }
        if !(0..=999).contains(&set.priority) {
            return Err("rule set priority must be between 0 and 999".into());
        }
    }
    Ok(())
}

fn validate_routing_domain_value(value: &str) -> Result<(), String> {
    if value.is_empty()
        || value.len() > 253
        || value.parse::<IpAddr>().is_ok()
        || value
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || "/\\:?#@*".contains(c))
    {
        return Err("domain value is invalid".into());
    }
    for label in value.split('.') {
        if label.is_empty() || label.len() > 63 || label.starts_with('-') || label.ends_with('-') {
            return Err("domain label is invalid".into());
        }
    }
    Ok(())
}

fn validate_routing_ip_value(value: &str) -> Result<(), String> {
    if value.is_empty() || value.len() > 64 {
        return Err("ip value must be a valid IP address or CIDR".into());
    }
    let (address, prefix) = match value.split_once('/') {
        Some((address, prefix)) => (address, Some(prefix)),
        None => (value, None),
    };
    let address = address
        .parse::<IpAddr>()
        .map_err(|_| "ip value must be a valid IP address or CIDR".to_string())?;
    if let Some(prefix) = prefix {
        let max = match address {
            IpAddr::V4(_) => 32,
            IpAddr::V6(_) => 128,
        };
        let digits_ok = !prefix.is_empty()
            && prefix.chars().all(|c| c.is_ascii_digit())
            && (prefix.len() == 1 || !prefix.starts_with('0'));
        let parsed = prefix.parse::<u32>().ok().filter(|p| *p <= max);
        if !digits_ok || parsed.is_none() {
            return Err("ip CIDR prefix is invalid".into());
        }
    }
    Ok(())
}

fn validate_routing_rule_fields(
    match_type: &str,
    value: &str,
    outbound: &str,
    priority: i32,
) -> Result<(), String> {
    if !(0..=999).contains(&priority) {
        return Err("rule priority must be between 0 and 999".into());
    }
    let kind = canonical_routing_match_type(match_type)
        .ok_or_else(|| format!("unsupported match type: {match_type}"))?;
    let outbound = outbound.trim();
    if !routing_outbound_valid(outbound) {
        return Err("unknown rule outbound".into());
    }
    let raw = value.trim();
    match kind {
        "process" => {
            if raw.is_empty() || raw.len() > 260 || raw.contains(['/', '\\', ':', '\0']) {
                return Err("process rule value must be a bare process name".into());
            }
        }
        "domain" => {
            let mut domain = raw.to_ascii_lowercase();
            if domain.ends_with('.') {
                domain.pop();
            }
            if let Some(rest) = domain.strip_prefix("*.") {
                domain = rest.to_string();
            }
            if let Some(rest) = domain.strip_prefix('.') {
                domain = rest.to_string();
            }
            validate_routing_domain_value(&domain)?;
        }
        "ip" => validate_routing_ip_value(raw)?,
        _ => unreachable!(),
    }
    Ok(())
}

fn validate_routing_rules_config(
    rules: Option<&[RoutingRule]>,
    match_order: Option<&[String]>,
    default_outbound: Option<&str>,
    rule_sets: Option<&[RoutingRuleSetInput]>,
) -> Result<(), String> {
    if let Some(rules) = rules {
        if rules.len() > MAX_ROUTING_RULES {
            return Err(format!(
                "at most {MAX_ROUTING_RULES} routing rules are supported"
            ));
        }
        for rule in rules {
            validate_routing_rule_fields(
                &rule.match_type,
                &rule.value,
                &rule.outbound,
                rule.priority,
            )?;
        }
    }
    if let Some(order) = match_order {
        validate_routing_match_order(order)?;
    }
    if let Some(outbound) = default_outbound {
        validate_routing_default_outbound(outbound)?;
    }
    if let Some(sets) = rule_sets {
        validate_routing_rule_sets(sets)?;
    }
    Ok(())
}

/// Validates the optional draft configuration for `routing.analyze` and
/// `routing.simulate`. Mirrors the Go service validation before the request is
/// sent; the backend still validates independently.
pub fn validate_routing_config_input(config: &RoutingConfigInput) -> Result<(), String> {
    validate_routing_rules_config(
        config.rules.as_deref(),
        config.match_order.as_deref(),
        config.default_outbound.as_deref(),
        config.rule_sets.as_deref(),
    )
}

fn validate_routing_diff_config_input(config: &RoutingDiffConfigInput) -> Result<(), String> {
    if let Some(rules) = config.rules.as_deref() {
        if rules.len() > MAX_ROUTING_RULES {
            return Err(format!(
                "at most {MAX_ROUTING_RULES} routing rules are supported"
            ));
        }
        let mut seen_ids = std::collections::HashSet::new();
        for rule in rules {
            validate_diff_rule_id(&rule.id)?;
            if !rule.id.is_empty() && !seen_ids.insert(rule.id.as_str()) {
                return Err(format!("duplicate routing rule id: {}", rule.id));
            }
            validate_routing_rule_fields(
                &rule.match_type,
                &rule.value,
                &rule.outbound,
                rule.priority,
            )?;
        }
    }
    if let Some(order) = config.match_order.as_deref() {
        validate_routing_match_order(order)?;
    }
    if let Some(outbound) = config.default_outbound.as_deref() {
        validate_routing_default_outbound(outbound)?;
    }
    if let Some(sets) = config.rule_sets.as_deref() {
        validate_routing_rule_sets(sets)?;
    }
    Ok(())
}

fn validate_diff_rule_id(id: &str) -> Result<(), String> {
    if id.len() > MAX_ROUTING_DIFF_RULE_ID_LEN
        || id.chars().any(|c| (c as u32) < 0x20 || c as u32 == 0x7f)
    {
        return Err("routing rule id is invalid".into());
    }
    Ok(())
}

/// Validates the `before`/`after` configurations for `routing.diff`. `after`
/// is required by the protocol and cannot be absent.
pub fn validate_routing_diff_config(config: &RoutingDiffConfigInput) -> Result<(), String> {
    validate_routing_diff_config_input(config)
}

/// Validates both sides of a `routing.diff` request.
pub fn validate_routing_diff_input(
    before: Option<&RoutingDiffConfigInput>,
    after: &RoutingDiffConfigInput,
) -> Result<(), String> {
    if let Some(before) = before {
        validate_routing_diff_config_input(before)?;
    }
    validate_routing_diff_config_input(after)
}

/// Normalizes a simulation process field exactly like
/// `normalizeRoutingSimulationInput` in `desktop/internal/services/routing_tools.go`:
/// full paths are reduced to the basename and trailing directory separators or
/// control characters are rejected before the standard process-name checks.
fn normalize_routing_simulation_process(raw: &str) -> Result<String, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(String::new());
    }
    if raw.len() > 4096 || raw.chars().any(|c| (c as u32) < 0x20 || c as u32 == 0x7f) {
        return Err("process name or path contains control characters or is too long".into());
    }
    let mut name = raw;
    if name.contains(['/', '\\']) {
        if name.ends_with('/') || name.ends_with('\\') {
            return Err("process path must point to an executable file".into());
        }
        let index = name
            .char_indices()
            .filter(|(_, c)| *c == '/' || *c == '\\')
            .map(|(index, _)| index)
            .next_back()
            .unwrap_or(0);
        name = &name[index + 1..];
        if name.is_empty() {
            return Err("process path is missing a process name".into());
        }
    }
    if name.len() > 260
        || name.contains(['/', '\\', ':', '\0'])
        || name.chars().any(|c| (c as u32) < 0x20 || c as u32 == 0x7f)
    {
        return Err("process_name must be a bare process name".into());
    }
    Ok(name.to_string())
}

struct ParsedSimulationUrl {
    host: String,
    port: Option<u16>,
}

fn parse_routing_simulation_url(raw: &str) -> Result<ParsedSimulationUrl, String> {
    if raw.len() > MAX_URL_LEN {
        return Err(format!("url is longer than {MAX_URL_LEN} bytes"));
    }
    if raw.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("url must not contain whitespace or control characters".into());
    }
    let Some((scheme, rest)) = raw.split_once("://") else {
        return Err("url is invalid".into());
    };
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return Err("only http or https urls are supported".into());
    }
    if rest.is_empty() {
        return Err("url is missing a host".into());
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() {
        return Err("url is missing a host".into());
    }
    if authority.contains('@') {
        return Err("url must not contain credentials".into());
    }
    let (host, port_text) = if let Some(after_bracket) = authority.strip_prefix('[') {
        let Some((host, tail)) = after_bracket.split_once(']') else {
            return Err("url host is invalid".into());
        };
        if host.is_empty() {
            return Err("url is missing a host".into());
        }
        if tail.is_empty() {
            (host, None)
        } else if let Some(port) = tail.strip_prefix(':') {
            (host, Some(port))
        } else {
            return Err("url host is invalid".into());
        }
    } else if let Some((host, port)) = authority.split_once(':') {
        if port.contains(':') {
            return Err("url host is invalid".into());
        }
        (host, Some(port))
    } else {
        (authority, None)
    };
    if host.is_empty() {
        return Err("url is missing a host".into());
    }
    let port = match port_text {
        Some(port) => {
            let digits_ok = !port.is_empty() && port.chars().all(|c| c.is_ascii_digit());
            let parsed = port.parse::<u16>().ok().filter(|p| *p > 0);
            match (digits_ok, parsed) {
                (true, Some(port)) => Some(port),
                _ => return Err("url port must be between 1 and 65535".into()),
            }
        }
        None => None,
    };
    Ok(ParsedSimulationUrl {
        host: host.to_string(),
        port,
    })
}

fn ip_matches(left: IpAddr, right: IpAddr) -> bool {
    if left == right {
        return true;
    }
    match (left, right) {
        (IpAddr::V6(left), IpAddr::V4(right)) => left.to_ipv4_mapped() == Some(right),
        (IpAddr::V4(left), IpAddr::V6(right)) => right.to_ipv4_mapped() == Some(left),
        _ => false,
    }
}

/// Validates a `routing.simulate` connection input, mirroring
/// `normalizeRoutingSimulationInput` plus `normalizeRoutingTestInput` in the
/// Go services. Accepts an http(s) URL in the domain field, reduces a full
/// process path to its basename, and checks URL ports/IPs against explicit
/// fields.
pub fn validate_routing_simulate_input(
    domain: &str,
    ip: &str,
    process_name: &str,
    port: Option<u16>,
) -> Result<(), String> {
    let raw_domain = domain.trim();
    let raw_ip = ip.trim();
    let raw_process = process_name.trim();
    if let Some(port) = port {
        validate_port(port)?;
    }
    let process = normalize_routing_simulation_process(raw_process)?;

    let mut effective_domain = raw_domain.to_string();
    let mut effective_ip = raw_ip.to_string();
    let mut effective_port = port;

    if !raw_domain.is_empty() && raw_domain.contains("://") {
        let parsed = parse_routing_simulation_url(raw_domain)?;
        if let Some(url_port) = parsed.port {
            if let Some(explicit) = port {
                if explicit != url_port {
                    return Err("url port does not match the port field".into());
                }
            } else {
                effective_port = Some(url_port);
            }
        }
        if let Ok(host_ip) = parsed.host.parse::<IpAddr>() {
            if !raw_ip.is_empty() {
                let existing = raw_ip
                    .parse::<IpAddr>()
                    .map_err(|_| "ip must be a single valid IP address".to_string())?;
                if !ip_matches(existing, host_ip) {
                    return Err("url host IP does not match the ip field".into());
                }
            } else {
                effective_ip = parsed.host.clone();
            }
            effective_domain.clear();
        } else {
            effective_domain = parsed.host.clone();
        }
    }

    if effective_domain.is_empty() && effective_ip.is_empty() && process.is_empty() {
        return Err("at least one of domain, ip or process_name is required".into());
    }
    if !effective_domain.is_empty() {
        let value = effective_domain
            .trim()
            .trim_end_matches('.')
            .to_ascii_lowercase();
        validate_routing_domain_value(&value)?;
    }
    if !effective_ip.is_empty() && effective_ip.parse::<IpAddr>().is_err() {
        return Err("ip must be a single valid IP address".into());
    }
    if let Some(port) = effective_port {
        validate_port(port)?;
    }
    Ok(())
}

/// Validates a non-empty name/label field.
pub fn validate_required(field: &str, value: &str) -> Result<(), String> {
    if value.trim().is_empty() {
        return Err(format!("{field} is required"));
    }
    Ok(())
}

/// Maximum DNS history records accepted by `dns.exportRecords`.
pub const MAX_DNS_EXPORT_RECORDS: usize = 300;
/// Maximum accepted pre-update backup identifier length in bytes.
///
/// Mirrors Go's `^backup-[A-Za-z0-9][A-Za-z0-9._-]{0,88}$`.
pub const MAX_UPDATE_BACKUP_ID_LEN: usize = 96;
/// Maximum accepted release tag length in bytes for updater downloads.
pub const MAX_UPDATE_TAG_LEN: usize = 128;

/// Validates an allowlisted pre-update configuration backup identifier.
pub fn validate_update_backup_id(id: &str) -> Result<(), String> {
    let trimmed = id.trim();
    if trimmed.is_empty() {
        return Err("id is required".into());
    }
    if trimmed.len() > MAX_UPDATE_BACKUP_ID_LEN {
        return Err(format!(
            "backup id is longer than {MAX_UPDATE_BACKUP_ID_LEN} bytes"
        ));
    }
    let Some(rest) = trimmed.strip_prefix("backup-") else {
        return Err("backup id must start with backup-".into());
    };
    let bytes = rest.as_bytes();
    if bytes.is_empty() {
        return Err("backup id is invalid".into());
    }
    let valid_tail = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-');
    if !bytes[0].is_ascii_alphanumeric() || !bytes[1..].iter().copied().all(valid_tail) {
        return Err("backup id is invalid".into());
    }
    Ok(())
}

/// Validates a release tag before requesting `updater.download` so unsafe tags
/// never become partial-download directory names or reach the backend.
pub fn validate_update_release_tag(tag: &str) -> Result<(), String> {
    let trimmed = tag.trim();
    if trimmed.is_empty() {
        return Err("release is required".into());
    }
    if trimmed.len() > MAX_UPDATE_TAG_LEN {
        return Err(format!(
            "release tag is longer than {MAX_UPDATE_TAG_LEN} bytes"
        ));
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '/' | '\\' | ':' | '\0'))
    {
        return Err("release tag is invalid".into());
    }
    Ok(())
}

/// Maximum accepted DNS history filter substring length in bytes.
pub const MAX_DNS_RECORDS_QUERY_LEN: usize = 256;
/// Maximum traffic rows accepted by `engine.exportTrafficStats`.
pub const MAX_TRAFFIC_EXPORT_RECORDS: usize = 300;
/// Maximum accepted DNS cache entry id length.
pub const MAX_DNS_CACHE_ENTRY_ID_LEN: usize = 128;

/// Validates the optional `dns.records` filter/page values.
pub fn validate_dns_records_query(
    limit: usize,
    query: &str,
    record_type: &str,
    outcome: &str,
) -> Result<(), String> {
    if limit > MAX_DNS_EXPORT_RECORDS {
        return Err(format!("limit must be at most {MAX_DNS_EXPORT_RECORDS}"));
    }
    let query = query.trim();
    if query.len() > MAX_DNS_RECORDS_QUERY_LEN {
        return Err(format!(
            "query is longer than {MAX_DNS_RECORDS_QUERY_LEN} bytes"
        ));
    }
    if query.contains('\0') {
        return Err("query must not contain NUL".into());
    }
    let record_type = record_type.trim().to_ascii_lowercase();
    if !matches!(record_type.as_str(), "" | "all" | "a" | "aaaa" | "other") {
        return Err("record_type must be all, a, aaaa or other".into());
    }
    let outcome = outcome.trim().to_ascii_lowercase();
    if !matches!(
        outcome.as_str(),
        "" | "all" | "success" | "cached" | "failed"
    ) {
        return Err("outcome must be all, success, cached or failed".into());
    }
    Ok(())
}

/// Validates a DNS cache entry id for `dns.deleteCacheEntry`.
pub fn validate_dns_cache_entry_id(id: &str) -> Result<(), String> {
    let trimmed = id.trim();
    if trimmed.is_empty() {
        return Err("cache entry id is required".into());
    }
    if trimmed.len() > MAX_DNS_CACHE_ENTRY_ID_LEN {
        return Err(format!(
            "cache entry id is longer than {MAX_DNS_CACHE_ENTRY_ID_LEN} bytes"
        ));
    }
    if trimmed.contains('\0') {
        return Err("cache entry id must not contain NUL".into());
    }
    Ok(())
}

/// Validates the format and record count for `dns.exportRecords`.
pub fn validate_dns_export(format: &str, count: usize) -> Result<(), String> {
    let format = format.trim().to_ascii_lowercase();
    if format != "json" && format != "csv" {
        return Err("format must be json or csv".into());
    }
    if count > MAX_DNS_EXPORT_RECORDS {
        return Err(format!(
            "at most {MAX_DNS_EXPORT_RECORDS} DNS records can be exported"
        ));
    }
    Ok(())
}

/// Default tail size for `plugins.logs`.
pub const PLUGIN_LOG_TAIL_DEFAULT: usize = 64 * 1024;
/// Maximum tail size accepted by `plugins.logs`.
pub const PLUGIN_LOG_TAIL_MAX: usize = 4 * 1024 * 1024;
/// Maximum serialized size of a plugin configuration object.
pub const PLUGIN_CONFIG_MAX_BYTES: usize = 1024 * 1024;

/// Validates a plugin ID: 3-64 chars of lowercase ASCII letters, digits, `.`,
/// `-`, `_`, starting and ending with an alphanumeric, and no `..`.
pub fn validate_plugin_id(id: &str) -> Result<(), String> {
    let id = id.trim();
    if id.len() < 3 || id.len() > 64 {
        return Err("plugin id must be 3-64 characters".into());
    }
    let bytes = id.as_bytes();
    let alnum = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    if !alnum(bytes[0]) || !alnum(bytes[bytes.len() - 1]) {
        return Err("plugin id must start and end with a letter or digit".into());
    }
    if !bytes
        .iter()
        .all(|b| alnum(*b) || matches!(*b, b'.' | b'-' | b'_'))
    {
        return Err(
            "plugin id may only contain lowercase letters, digits, '.', '-' and '_'".into(),
        );
    }
    if id.contains("..") {
        return Err("plugin id must not contain '..'".into());
    }
    Ok(())
}

/// Validates a trusted signing key ID (1-64 chars, alphanumeric start).
pub fn validate_plugin_key_id(key_id: &str) -> Result<(), String> {
    let key_id = key_id.trim();
    if key_id.is_empty() || key_id.len() > 64 {
        return Err("key_id must be 1-64 characters".into());
    }
    let bytes = key_id.as_bytes();
    if !bytes[0].is_ascii_alphanumeric() {
        return Err("key_id must start with a letter or digit".into());
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || matches!(*b, b'.' | b'-' | b'_'))
    {
        return Err("key_id may only contain letters, digits, '.', '-' and '_'".into());
    }
    Ok(())
}

/// Validates a target outbound for plugin routing preview/apply.
pub fn validate_plugin_outbound(outbound: &str) -> Result<(), String> {
    let outbound = outbound.trim();
    if outbound.is_empty() {
        return Err("outbound is required".into());
    }
    if outbound.len() > 128 {
        return Err("outbound is too long".into());
    }
    if outbound.chars().any(|c| c.is_control()) {
        return Err("outbound contains control characters".into());
    }
    Ok(())
}

/// Validates `tail_bytes` for `plugins.logs`; `None` means the default tail.
pub fn validate_plugin_log_tail(tail_bytes: Option<usize>) -> Result<usize, String> {
    match tail_bytes {
        None => Ok(PLUGIN_LOG_TAIL_DEFAULT),
        Some(0) => Err("tail_bytes must be between 1 and 4194304".into()),
        Some(value) if value > PLUGIN_LOG_TAIL_MAX => {
            Err("tail_bytes must be between 1 and 4194304".into())
        }
        Some(value) => Ok(value),
    }
}

/// Validates a plugin configuration payload; it must be a JSON object within
/// the same 1 MiB limit enforced by the headless handler.
pub fn validate_plugin_config(config: &serde_json::Value) -> Result<(), String> {
    if !config.is_object() {
        return Err("config must be a JSON object".into());
    }
    let serialized =
        serde_json::to_vec(config).map_err(|error| format!("config is invalid: {error}"))?;
    if serialized.len() > PLUGIN_CONFIG_MAX_BYTES {
        return Err("config exceeds 1 MiB limit".into());
    }
    Ok(())
}

/// Validates an optional plugin config target ID (`^[a-z][a-z0-9_]{1,31}$`).
/// An empty string means "all targets" for restore and is accepted here.
pub fn validate_plugin_config_target(target: &str) -> Result<(), String> {
    let target = target.trim();
    if target.is_empty() {
        return Ok(());
    }
    let bytes = target.as_bytes();
    if !(2..=32).contains(&bytes.len())
        || !bytes[0].is_ascii_lowercase()
        || !bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_')
    {
        return Err("invalid config target".into());
    }
    Ok(())
}

/// Validates the input URL for `plugins.previewUrlRewrite`, mirroring the
/// headless validation: absolute http(s), no credentials, fragment, unsafe
/// characters or `.`/`..` path segments, within the shared URL length limit.
pub fn validate_plugin_url_rewrite_input(url: &str) -> Result<(), String> {
    if url.chars().any(char::is_control) {
        return Err("url contains control characters".into());
    }
    validate_url(url)?;
    let trimmed = url.trim();
    if trimmed
        .chars()
        .any(|c| matches!(c, '"' | '\'' | '<' | '>' | '\\' | '`'))
    {
        return Err("url contains invalid characters".into());
    }
    if trimmed.contains('#') {
        return Err("url must not include a fragment".into());
    }
    let scheme_len = if trimmed
        .get(..8)
        .map(|prefix| prefix.eq_ignore_ascii_case("https://"))
        .unwrap_or(false)
    {
        8
    } else if trimmed
        .get(..7)
        .map(|prefix| prefix.eq_ignore_ascii_case("http://"))
        .unwrap_or(false)
    {
        7
    } else {
        return Err("url must be an http(s) URL".into());
    };
    let rest = &trimmed[scheme_len..];
    let path = rest
        .split('?')
        .next()
        .unwrap_or(rest)
        .split_once('/')
        .map(|(_, path)| path)
        .unwrap_or("");
    if path
        .split('/')
        .any(|segment| segment == "." || segment == "..")
    {
        return Err("url path must not contain . or .. segments".into());
    }
    Ok(())
}

/// Validates a base64-encoded raw 32-byte Ed25519 public key.
pub fn validate_plugin_public_key(encoded: &str) -> Result<(), String> {
    let trimmed = encoded.trim();
    if trimmed.is_empty() {
        return Err("public_key is required".into());
    }
    let mut decoded = Vec::with_capacity(32);
    let bytes = trimmed.as_bytes();
    if bytes.len() % 4 != 0 {
        return Err("public_key must be standard base64".into());
    }
    let mut index = 0;
    while index < bytes.len() {
        let chunk = &bytes[index..index + 4];
        let mut values = [0u8; 4];
        let mut padding = 0;
        for (position, byte) in chunk.iter().enumerate() {
            values[position] = match byte {
                b'A'..=b'Z' => byte - b'A',
                b'a'..=b'z' => byte - b'a' + 26,
                b'0'..=b'9' => byte - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                b'=' => {
                    if position < 2 || index + 4 != bytes.len() {
                        return Err("public_key must be standard base64".into());
                    }
                    padding += 1;
                    0
                }
                _ => return Err("public_key must be standard base64".into()),
            };
            if padding > 0 && *byte != b'=' {
                return Err("public_key must be standard base64".into());
            }
        }
        if padding > 2 {
            return Err("public_key must be standard base64".into());
        }
        decoded.push((values[0] << 2) | (values[1] >> 4));
        if padding < 2 {
            decoded.push((values[1] << 4) | (values[2] >> 2));
        }
        if padding < 1 {
            decoded.push((values[2] << 6) | values[3]);
        }
        index += 4;
    }
    if decoded.len() != 32 {
        return Err("public_key must decode to 32 bytes".into());
    }
    Ok(())
}

/// Validates the format and row count for `engine.exportTrafficStats`.
pub fn validate_traffic_export(format: &str, count: usize) -> Result<(), String> {
    let format = format.trim().to_ascii_lowercase();
    if format != "json" && format != "csv" {
        return Err("format must be json or csv".into());
    }
    if count > MAX_TRAFFIC_EXPORT_RECORDS {
        return Err(format!(
            "at most {MAX_TRAFFIC_EXPORT_RECORDS} traffic rows can be exported"
        ));
    }
    Ok(())
}

/// Validates a repository ID: 1-64 chars matching Go's repository pattern,
/// with no `..` path sequence.
pub fn validate_plugin_repository_id(id: &str) -> Result<(), String> {
    let id = id.trim();
    if id.is_empty() || id.len() > 64 {
        return Err("repository id must be 1-64 characters".into());
    }
    let bytes = id.as_bytes();
    let alnum = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    if !alnum(bytes[0]) || !alnum(bytes[bytes.len() - 1]) {
        return Err("repository id must start and end with a lowercase letter or digit".into());
    }
    if !bytes
        .iter()
        .all(|b| alnum(*b) || matches!(*b, b'.' | b'-' | b'_'))
    {
        return Err(
            "repository id may only contain lowercase letters, digits, '.', '-' and '_'".into(),
        );
    }
    if id.contains("..") {
        return Err("repository id must not contain '..'".into());
    }
    Ok(())
}

/// Validates a display name for a repository: at most 120 bytes and no NUL,
/// CR or LF characters (empty names let the index metadata provide one).
pub fn validate_plugin_repository_name(name: &str) -> Result<(), String> {
    let name = name.trim();
    if name.len() > 120 {
        return Err("repository name is too long".into());
    }
    if name.contains(['\0', '\r', '\n']) {
        return Err("repository name contains invalid characters".into());
    }
    Ok(())
}

fn is_loopback_repository_host(host: &str) -> bool {
    let host = host
        .trim_matches(|c| c == '[' || c == ']')
        .to_ascii_lowercase();
    if host == "localhost" {
        return true;
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        return ip.is_loopback();
    }
    false
}

/// Validates a repository index URL, mirroring the Go policy: absolute http(s)
/// URL, https required except for loopback hosts, no embedded credentials,
/// fragments, whitespace, backslashes or `..` path segments.
pub fn validate_plugin_repository_url(raw: &str) -> Result<(), String> {
    let value = raw.trim();
    if value.is_empty() || value.len() > MAX_URL_LEN {
        return Err("repository url must be 1-2048 characters".into());
    }
    if value
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return Err("repository url contains whitespace or invalid characters".into());
    }
    if value.contains('#') {
        return Err("repository url must not include a fragment".into());
    }
    let lower = value.to_ascii_lowercase();
    let (scheme, rest) = if let Some(rest) = lower.strip_prefix("https://") {
        ("https", &value[value.len() - rest.len()..])
    } else if let Some(rest) = lower.strip_prefix("http://") {
        ("http", &value[value.len() - rest.len()..])
    } else {
        return Err("repository url must be an http(s) URL".into());
    };
    if rest.is_empty() {
        return Err("repository url must include a host".into());
    }
    let authority = rest.split(['/', '?']).next().unwrap_or("");
    if authority.is_empty() {
        return Err("repository url must include a host".into());
    }
    if authority.contains('@') {
        return Err("repository url must not include credentials".into());
    }
    let (host, port) = if let Some(stripped) = authority.strip_prefix('[') {
        let Some((host, tail)) = stripped.split_once(']') else {
            return Err("repository url host is invalid".into());
        };
        let port = if let Some(port) = tail.strip_prefix(':') {
            if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
                return Err("repository url port is invalid".into());
            }
            Some(port)
        } else if tail.is_empty() {
            None
        } else {
            return Err("repository url host is invalid".into());
        };
        (host, port)
    } else {
        match authority.rsplit_once(':') {
            Some((host, port)) => {
                if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
                    return Err("repository url port is invalid".into());
                }
                (host, Some(port))
            }
            None => (authority, None),
        }
    };
    if host.is_empty() {
        return Err("repository url must include a host".into());
    }
    let _ = port;
    let path_and_query = &rest[authority.len()..];
    let path = path_and_query.split('?').next().unwrap_or(path_and_query);
    if path.split('/').any(|segment| segment == "..") {
        return Err("repository url path must not contain '..'".into());
    }
    if scheme == "http" && !is_loopback_repository_host(host) {
        return Err("repository url must use https for non-loopback hosts".into());
    }
    Ok(())
}

fn valid_semver_identifiers(value: &str, reject_leading_zero: bool) -> bool {
    if value.is_empty() {
        return false;
    }
    for part in value.split('.') {
        if part.is_empty() {
            return false;
        }
        let mut numeric = true;
        for b in part.bytes() {
            match b {
                b'0'..=b'9' => {}
                b'a'..=b'z' | b'A'..=b'Z' | b'-' => numeric = false,
                _ => return false,
            }
        }
        if reject_leading_zero && numeric && part.len() > 1 && part.starts_with('0') {
            return false;
        }
    }
    true
}

/// Validates a strict semantic version (major.minor.patch with optional
/// prerelease/build metadata), matching `plugins.ParseVersion`.
pub fn validate_plugin_version(version: &str) -> Result<(), String> {
    let value = version.trim();
    if value.is_empty() || value.len() > 64 {
        return Err("version must be a non-empty semantic version".into());
    }
    if value.starts_with(['v', 'V']) {
        return Err("version must not use a v prefix".into());
    }
    let mut core = value;
    if let Some(index) = core.find('+') {
        let build = &core[index + 1..];
        core = &core[..index];
        if !valid_semver_identifiers(build, false) {
            return Err("version build metadata is invalid".into());
        }
    }
    if let Some(index) = core.find('-') {
        let pre = &core[index + 1..];
        core = &core[..index];
        if !valid_semver_identifiers(pre, true) {
            return Err("version prerelease identifiers are invalid".into());
        }
    }
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() != 3 {
        return Err("version must be major.minor.patch".into());
    }
    for part in parts {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return Err("version numeric segment is invalid".into());
        }
        if part.len() > 1 && part.starts_with('0') {
            return Err("version numeric segment must not have leading zeros".into());
        }
        if part.parse::<u64>().is_err() {
            return Err("version numeric segment is out of range".into());
        }
    }
    Ok(())
}

/// Validates and normalizes `network.diagnose#scope`. An empty scope means
/// `all`; only `all`, `local` and `connectivity` are accepted.
pub fn validate_network_scope(scope: &str) -> Result<String, String> {
    let normalized = scope.trim().to_ascii_lowercase();
    match normalized.as_str() {
        "" | "all" => Ok("all".into()),
        "local" => Ok("local".into()),
        "connectivity" => Ok("connectivity".into()),
        _ => Err("scope must be one of: all, local, connectivity".into()),
    }
}

/// Validates `network.repair` params and returns the requested actions in
/// canonical order. Empty actions default to the full allowlist; non-dry-run
/// repairs require explicit confirmation.
pub fn validate_network_repair_actions(
    actions: &[String],
    confirm: bool,
    dry_run: bool,
) -> Result<Vec<String>, String> {
    let allowlist = crate::types::NETWORK_REPAIR_ACTIONS;
    let requested: Vec<&str> = if actions.is_empty() {
        allowlist.to_vec()
    } else {
        actions.iter().map(|action| action.trim()).collect()
    };
    let mut seen = vec![false; allowlist.len()];
    for action in &requested {
        if action.is_empty() {
            return Err("repair action must not be empty".into());
        }
        let Some(index) = allowlist.iter().position(|candidate| candidate == action) else {
            return Err(format!("unsupported repair action: {action}"));
        };
        if seen[index] {
            return Err(format!("duplicate repair action: {action}"));
        }
        seen[index] = true;
    }
    if !dry_run && !confirm {
        return Err("confirm=true is required to run repair actions".into());
    }
    Ok(allowlist
        .iter()
        .enumerate()
        .filter(|(index, _)| seen[*index])
        .map(|(_, action)| (*action).to_string())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::RoutingDiffRule;

    #[test]
    fn network_scope_and_repair_actions_validate_allowlist_and_confirmation() {
        assert_eq!(validate_network_scope("").unwrap(), "all");
        assert_eq!(validate_network_scope(" ALL ").unwrap(), "all");
        assert_eq!(validate_network_scope("local").unwrap(), "local");
        assert_eq!(
            validate_network_scope("connectivity").unwrap(),
            "connectivity"
        );
        assert!(validate_network_scope("tun").is_err());

        let defaults = validate_network_repair_actions(&[], false, true).unwrap();
        assert_eq!(
            defaults,
            vec![
                "tun.cleanup_stale".to_string(),
                "system_proxy.restore".to_string()
            ]
        );
        assert!(validate_network_repair_actions(&[], false, false).is_err());
        let ordered = validate_network_repair_actions(
            &[
                " system_proxy.restore ".to_string(),
                "tun.cleanup_stale".to_string(),
            ],
            true,
            false,
        )
        .unwrap();
        assert_eq!(
            ordered,
            vec![
                "tun.cleanup_stale".to_string(),
                "system_proxy.restore".to_string()
            ]
        );
        assert!(validate_network_repair_actions(&["unknown".into()], true, false).is_err());
        assert!(validate_network_repair_actions(&[" ".into()], true, false).is_err());
        assert!(validate_network_repair_actions(
            &[
                "tun.cleanup_stale".to_string(),
                "tun.cleanup_stale".to_string()
            ],
            true,
            false
        )
        .is_err());
    }

    #[test]
    fn paths_reject_empty_nul_and_oversize() {
        assert!(validate_path("").is_err());
        assert!(validate_path("   ").is_err());
        assert!(validate_path("C:\\data\\settings.json").is_ok());
        assert!(validate_path("C:\\bad\0path").is_err());
        assert!(validate_path(&"a".repeat(MAX_PATH_LEN + 1)).is_err());
        assert!(validate_path(&"a".repeat(MAX_PATH_LEN)).is_ok());
    }

    #[test]
    fn directory_paths_must_be_absolute() {
        assert!(validate_directory_path("C:\\Users\\me").is_ok());
        assert!(validate_directory_path("/home/me").is_ok());
        assert!(validate_directory_path("relative\\dir").is_err());
        assert!(validate_directory_path("").is_err());
    }

    #[test]
    fn urls_allow_only_http_and_https_without_credentials() {
        assert!(validate_url("https://linkpilot.com").is_ok());
        assert!(validate_url("http://127.0.0.1:8080/path?q=1#x").is_ok());
        assert!(validate_url("ftp://example.com").is_err());
        assert!(validate_url("file:///C:/Windows").is_err());
        let credentials = format!("https://user:{}@example.com", "pw");
        assert!(validate_url(&credentials).is_err());
        assert!(validate_url("https://example.com/a b").is_err());
        assert!(validate_url("https://").is_err());
        assert!(validate_url("").is_err());
        assert!(validate_url(&format!("https://example.com/{}", "a".repeat(MAX_URL_LEN))).is_err());
    }

    #[test]
    fn routing_test_input_requires_one_target_and_valid_fields() {
        assert!(validate_routing_test_input("", "", "", None).is_err());
        assert!(validate_routing_test_input("  ", " ", " ", None).is_err());
        assert!(validate_routing_test_input("Example.COM.", "", "", Some(443)).is_ok());
        assert!(validate_routing_test_input("", "203.0.113.7", "", None).is_ok());
        assert!(validate_routing_test_input("", "", "chrome.exe", None).is_ok());
        assert!(validate_routing_test_input("bad domain", "", "", None).is_err());
        assert!(validate_routing_test_input("https://example.com", "", "", None).is_err());
        assert!(validate_routing_test_input("", "203.0.113.0/24", "", None).is_err());
        assert!(validate_routing_test_input("", "not-an-ip", "", None).is_err());
        assert!(validate_routing_test_input("", "", "C:\\chrome.exe", None).is_err());
        assert!(validate_routing_test_input("example.com", "", "", Some(0)).is_err());
    }

    #[test]
    fn ports_and_required_fields() {
        assert!(validate_port(0).is_err());
        assert!(validate_port(7890).is_ok());
        assert!(validate_required("name", "").is_err());
        assert!(validate_required("name", "  ").is_err());
        assert!(validate_required("name", "proxy").is_ok());
    }

    #[test]
    fn dns_cache_id_and_export_validation() {
        assert!(validate_dns_cache_entry_id("abc123").is_ok());
        assert!(validate_dns_cache_entry_id("").is_err());
        assert!(validate_dns_cache_entry_id("   ").is_err());
        assert!(validate_dns_cache_entry_id("a\0b").is_err());
        assert!(validate_dns_cache_entry_id(&"a".repeat(MAX_DNS_CACHE_ENTRY_ID_LEN)).is_ok());
        assert!(validate_dns_cache_entry_id(&"a".repeat(MAX_DNS_CACHE_ENTRY_ID_LEN + 1)).is_err());

        assert!(validate_dns_export("json", 0).is_ok());
        assert!(validate_dns_export(" CSV ", MAX_DNS_EXPORT_RECORDS).is_ok());
        assert!(validate_dns_export("xml", 1).is_err());
        assert!(validate_dns_export("", 1).is_err());
        assert!(validate_dns_export("json", MAX_DNS_EXPORT_RECORDS + 1).is_err());
        assert!(validate_traffic_export("json", 0).is_ok());
        assert!(validate_traffic_export(" CSV ", MAX_TRAFFIC_EXPORT_RECORDS).is_ok());
        assert!(validate_traffic_export("xml", 1).is_err());
        assert!(validate_traffic_export("", 1).is_err());
        assert!(validate_traffic_export("json", MAX_TRAFFIC_EXPORT_RECORDS + 1).is_err());
    }

    #[test]
    fn plugin_ids_keys_and_outbounds_follow_contract() {
        assert!(validate_plugin_id("linkpilot.reference").is_ok());
        assert!(validate_plugin_id("abc").is_ok());
        assert!(validate_plugin_id(&"a".repeat(64)).is_ok());
        assert!(validate_plugin_id("ab").is_err());
        assert!(validate_plugin_id(&"a".repeat(65)).is_err());
        assert!(validate_plugin_id("Bad-Id").is_err());
        assert!(validate_plugin_id("-leading").is_err());
        assert!(validate_plugin_id("trailing-").is_err());
        assert!(validate_plugin_id("a..b").is_err());
        assert!(validate_plugin_id("a/b").is_err());
        assert!(validate_plugin_id("").is_err());

        assert!(validate_plugin_key_id("release-key_1.0").is_ok());
        assert!(validate_plugin_key_id("-bad").is_err());
        assert!(validate_plugin_key_id("bad key").is_err());
        assert!(validate_plugin_key_id("").is_err());
        assert!(validate_plugin_key_id(&"k".repeat(65)).is_err());

        assert!(validate_plugin_outbound("proxy-a").is_ok());
        assert!(validate_plugin_outbound("").is_err());
        assert!(validate_plugin_outbound("   ").is_err());
        assert!(validate_plugin_outbound(&"o".repeat(129)).is_err());
        assert!(validate_plugin_outbound("bad\noutbound").is_err());
    }

    #[test]
    fn plugin_log_tail_and_config_limits() {
        assert_eq!(validate_plugin_log_tail(None), Ok(PLUGIN_LOG_TAIL_DEFAULT));
        assert_eq!(validate_plugin_log_tail(Some(1)), Ok(1));
        assert_eq!(
            validate_plugin_log_tail(Some(PLUGIN_LOG_TAIL_MAX)),
            Ok(PLUGIN_LOG_TAIL_MAX)
        );
        assert!(validate_plugin_log_tail(Some(0)).is_err());
        assert!(validate_plugin_log_tail(Some(PLUGIN_LOG_TAIL_MAX + 1)).is_err());

        assert!(validate_plugin_config(&serde_json::json!({"a": 1})).is_ok());
        assert!(validate_plugin_config(&serde_json::json!({})).is_ok());
        assert!(validate_plugin_config_target("").is_ok());
        assert!(validate_plugin_config_target("npmrc").is_ok());
        assert!(validate_plugin_config_target("cargo_config").is_ok());
        assert!(validate_plugin_config_target("pip_conf").is_ok());
        assert!(validate_plugin_config_target("uv_toml").is_ok());
        assert!(validate_plugin_config_target("git_config").is_ok());
        assert!(validate_plugin_config_target("a").is_err());
        assert!(validate_plugin_config_target("Bad").is_err());
        assert!(validate_plugin_config_target("../npmrc").is_err());
        assert!(validate_plugin_config_target("npm-rc").is_err());
        assert!(validate_plugin_config_target(&"a".repeat(33)).is_err());
        assert!(validate_plugin_config(&serde_json::json!([])).is_err());
        assert!(validate_plugin_config(&serde_json::json!("text")).is_err());
        let oversized = serde_json::json!({"blob": "x".repeat(PLUGIN_CONFIG_MAX_BYTES)});
        assert!(validate_plugin_config(&oversized).is_err());

        assert!(
            validate_plugin_url_rewrite_input("https://github.com/o/r/archive/main.zip").is_ok()
        );
        assert!(validate_plugin_url_rewrite_input("  http://example.com/file?token=abc  ").is_ok());
        assert!(validate_plugin_url_rewrite_input("https://example.com").is_ok());
        assert!(validate_plugin_url_rewrite_input("").is_err());
        assert!(validate_plugin_url_rewrite_input("ftp://example.com/file").is_err());
        assert!(validate_plugin_url_rewrite_input("https:///path").is_err());
        assert!(validate_plugin_url_rewrite_input("https://user:pw@example.com/file").is_err());
        assert!(validate_plugin_url_rewrite_input("https://example.com/file#frag").is_err());
        assert!(validate_plugin_url_rewrite_input("https://example.com/file#").is_err());
        assert!(validate_plugin_url_rewrite_input("https://example.com/a/../b").is_err());
        assert!(validate_plugin_url_rewrite_input("https://example.com/a/./b").is_err());
        assert!(validate_plugin_url_rewrite_input("https://example.com/a b").is_err());
        assert!(validate_plugin_url_rewrite_input("https://example.com/a\"b").is_err());
        assert!(validate_plugin_url_rewrite_input("https://example.com/path\n").is_err());
        assert!(validate_plugin_url_rewrite_input(&format!(
            "https://example.com/{}",
            "a".repeat(MAX_URL_LEN)
        ))
        .is_err());
    }

    #[test]
    fn plugin_public_keys_must_be_base64_ed25519() {
        let valid = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
        assert!(validate_plugin_public_key(valid).is_ok());
        assert!(validate_plugin_public_key("   ").is_err());
        assert!(validate_plugin_public_key("not base64!").is_err());
        assert!(validate_plugin_public_key("AAAA").is_err());
        // Invalid padding positions / characters.
        assert!(validate_plugin_public_key("A=AAA").is_err());
        assert!(validate_plugin_public_key(valid.trim_end_matches('=')).is_err());
    }

    fn sample_rule(match_type: &str, value: &str, outbound: &str) -> RoutingRule {
        RoutingRule {
            disabled: false,
            priority: 0,
            match_type: match_type.into(),
            value: value.into(),
            outbound: outbound.into(),
        }
    }

    #[test]
    fn routing_config_input_validates_rules_order_and_rule_sets() {
        let valid = RoutingConfigInput {
            rules: Some(vec![
                sample_rule("process", "chrome.exe", "aggregation"),
                sample_rule("domain", "*.Example.COM.", "direct"),
                sample_rule("ip", "203.0.113.0/24", "reject"),
            ]),
            match_order: Some(vec!["domain".into(), "process".into(), "ip".into()]),
            default_outbound: Some("direct".into()),
            rule_sets: Some(vec![RoutingRuleSetInput {
                id: "ads".into(),
                name: "Ads".into(),
                url: "https://example.com/ads.srs".into(),
                outbound: "reject".into(),
                priority: 10,
                disabled: false,
            }]),
        };
        assert!(validate_routing_config_input(&valid).is_ok());

        let mut bad = valid.clone();
        bad.rules = Some(vec![sample_rule("unsupported", "x", "direct")]);
        assert!(validate_routing_config_input(&bad).is_err());
        bad.rules = Some(vec![sample_rule("process", "C:\\chrome.exe", "direct")]);
        assert!(validate_routing_config_input(&bad).is_err());
        bad.rules = Some(vec![sample_rule("domain", "bad domain", "direct")]);
        assert!(validate_routing_config_input(&bad).is_err());
        bad.rules = Some(vec![sample_rule("ip", "203.0.113.0/33", "direct")]);
        assert!(validate_routing_config_input(&bad).is_err());
        bad.rules = Some(vec![sample_rule("ip", "not-an-ip", "direct")]);
        assert!(validate_routing_config_input(&bad).is_err());
        bad.rules = Some(vec![sample_rule("domain", "example.com", "unknown")]);
        assert!(validate_routing_config_input(&bad).is_err());
        let mut priority = sample_rule("domain", "example.com", "direct");
        priority.priority = 1000;
        bad.rules = Some(vec![priority]);
        assert!(validate_routing_config_input(&bad).is_err());
        bad.rules = Some(vec![sample_rule("domain", "example.com", "direct")]);
        bad.match_order = Some(vec!["process".into(), "process".into(), "ip".into()]);
        assert!(validate_routing_config_input(&bad).is_err());
        bad.match_order = Some(vec!["process".into(), "domain".into()]);
        assert!(validate_routing_config_input(&bad).is_err());
        bad.match_order = Some(vec!["process".into(), "domain".into(), "ip".into()]);
        bad.default_outbound = Some("bad outbound".into());
        assert!(validate_routing_config_input(&bad).is_err());
        bad.default_outbound = Some("direct".into());
        bad.rule_sets = Some(vec![RoutingRuleSetInput {
            id: "ads".into(),
            name: "Ads".into(),
            url: "http://example.com/ads.srs".into(),
            outbound: "reject".into(),
            priority: 10,
            disabled: false,
        }]);
        assert!(validate_routing_config_input(&bad).is_err());
        bad.rule_sets = Some(vec![RoutingRuleSetInput {
            id: "ads".into(),
            name: "Ads".into(),
            url: "https://user:demo-password@example.com/ads.srs".into(),
            outbound: "reject".into(),
            priority: 10,
            disabled: false,
        }]);
        assert!(validate_routing_config_input(&bad).is_err());
        let duplicate = RoutingRuleSetInput {
            id: "ads".into(),
            name: "Ads".into(),
            url: "https://example.com/ads.srs".into(),
            outbound: "reject".into(),
            priority: 10,
            disabled: false,
        };
        bad.rule_sets = Some(vec![duplicate.clone(), duplicate]);
        assert!(validate_routing_config_input(&bad).is_err());
        bad.rule_sets = None;
        bad.rules = Some(vec![
            sample_rule("domain", "example.com", "direct");
            MAX_ROUTING_RULES + 1
        ]);
        assert!(validate_routing_config_input(&bad).is_err());
    }

    #[test]
    fn routing_simulate_input_normalizes_url_and_process_path() {
        assert!(validate_routing_simulate_input("www.example.com", "", "", Some(443)).is_ok());
        assert!(validate_routing_simulate_input("", "203.0.113.9", "", None).is_ok());
        assert!(validate_routing_simulate_input("", "", "chrome.exe", None).is_ok());
        assert!(validate_routing_simulate_input(
            "",
            "",
            "C:\\Program Files\\Chrome\\chrome.exe",
            None
        )
        .is_ok());
        assert!(validate_routing_simulate_input(
            "https://www.example.com:8443/path",
            "",
            "",
            Some(8443)
        )
        .is_ok());
        assert!(validate_routing_simulate_input(
            "https://203.0.113.9/path",
            "::ffff:203.0.113.9",
            "",
            None
        )
        .is_ok());

        assert!(validate_routing_simulate_input("", "", "", None).is_err());
        assert!(validate_routing_simulate_input("ftp://example.com", "", "", None).is_err());
        assert!(validate_routing_simulate_input(
            "https://user:demo-password@example.com",
            "",
            "",
            None
        )
        .is_err());
        assert!(
            validate_routing_simulate_input("https://example.com:8443", "", "", Some(443)).is_err()
        );
        assert!(
            validate_routing_simulate_input("https://203.0.113.9", "203.0.113.10", "", None)
                .is_err()
        );
        assert!(validate_routing_simulate_input("", "", "C:\\tools\\", None).is_err());
        assert!(validate_routing_simulate_input("", "", "C:\\tool.exe", None).is_ok());
        assert!(validate_routing_simulate_input("", "", "bad:name.exe", None).is_err());
        assert!(validate_routing_simulate_input("example.com", "", "", Some(0)).is_err());
    }

    #[test]
    fn routing_diff_input_validates_ids_and_configs() {
        let make = |rules: Vec<RoutingDiffRule>| RoutingDiffConfigInput {
            rules: Some(rules),
            match_order: None,
            default_outbound: None,
            rule_sets: None,
        };
        let before = make(vec![RoutingDiffRule {
            id: "a".into(),
            disabled: false,
            priority: 0,
            match_type: "domain".into(),
            value: "example.com".into(),
            outbound: "direct".into(),
        }]);
        let after = make(vec![RoutingDiffRule {
            id: "a".into(),
            disabled: false,
            priority: 0,
            match_type: "domain".into(),
            value: "example.org".into(),
            outbound: "aggregation".into(),
        }]);
        assert!(validate_routing_diff_input(Some(&before), &after).is_ok());
        assert!(validate_routing_diff_config(&after).is_ok());

        let duplicate = make(vec![
            RoutingDiffRule {
                id: "dup".into(),
                disabled: false,
                priority: 0,
                match_type: "domain".into(),
                value: "example.com".into(),
                outbound: "direct".into(),
            },
            RoutingDiffRule {
                id: "dup".into(),
                disabled: false,
                priority: 0,
                match_type: "domain".into(),
                value: "example.org".into(),
                outbound: "direct".into(),
            },
        ]);
        assert!(validate_routing_diff_config(&duplicate).is_err());

        let bad_id = make(vec![RoutingDiffRule {
            id: "a".repeat(MAX_ROUTING_DIFF_RULE_ID_LEN + 1),
            disabled: false,
            priority: 0,
            match_type: "domain".into(),
            value: "example.com".into(),
            outbound: "direct".into(),
        }]);
        assert!(validate_routing_diff_config(&bad_id).is_err());
        let control_id = make(vec![RoutingDiffRule {
            id: "bad\nid".into(),
            disabled: false,
            priority: 0,
            match_type: "domain".into(),
            value: "example.com".into(),
            outbound: "direct".into(),
        }]);
        assert!(validate_routing_diff_config(&control_id).is_err());

        let mut bad_after = after.clone();
        bad_after.rules = Some(vec![RoutingDiffRule {
            id: "a".into(),
            disabled: false,
            priority: 0,
            match_type: "ip".into(),
            value: "not-a-cidr".into(),
            outbound: "direct".into(),
        }]);
        assert!(validate_routing_diff_input(Some(&before), &bad_after).is_err());
    }

    #[test]
    fn repository_url_id_name_and_version_follow_policy() {
        assert!(validate_plugin_repository_id("official").is_ok());
        assert!(validate_plugin_repository_id("team-beta_1").is_ok());
        assert!(validate_plugin_repository_id("bad/id").is_err());
        assert!(validate_plugin_repository_id("a..b").is_err());
        assert!(validate_plugin_repository_id("").is_err());
        assert!(validate_plugin_repository_id(&"a".repeat(65)).is_err());

        assert!(validate_plugin_repository_name("").is_ok());
        assert!(validate_plugin_repository_name("Team Repo").is_ok());
        assert!(validate_plugin_repository_name("bad\nname").is_err());
        assert!(validate_plugin_repository_name(&"n".repeat(121)).is_err());

        assert!(validate_plugin_repository_url("https://example.com/index.json").is_ok());
        assert!(validate_plugin_repository_url("http://127.0.0.1:8080/index.json").is_ok());
        assert!(validate_plugin_repository_url("http://localhost:9000/repo/").is_ok());
        assert!(validate_plugin_repository_url("http://[::1]:9000/index.json").is_ok());
        assert!(validate_plugin_repository_url("http://example.com/index.json").is_err());
        assert!(validate_plugin_repository_url("ftp://example.com/index.json").is_err());
        assert!(validate_plugin_repository_url("https://user@example.com/i.json").is_err());
        assert!(validate_plugin_repository_url("https://example.com/i.json#frag").is_err());
        assert!(validate_plugin_repository_url("https://example.com/../i.json").is_err());
        assert!(validate_plugin_repository_url("https://example.com/a b").is_err());
        assert!(validate_plugin_repository_url("").is_err());

        assert!(validate_plugin_version("1.2.3").is_ok());
        assert!(validate_plugin_version("1.2.3-beta.1+build.5").is_ok());
        assert!(validate_plugin_version("v1.2.3").is_err());
        assert!(validate_plugin_version("1.2").is_err());
        assert!(validate_plugin_version("01.2.3").is_err());
        assert!(validate_plugin_version("1.2.3-01").is_err());
        assert!(validate_plugin_version("").is_err());
    }
}
