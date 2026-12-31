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

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(validate_plugin_config_target("a").is_err());
        assert!(validate_plugin_config_target("Bad").is_err());
        assert!(validate_plugin_config_target("../npmrc").is_err());
        assert!(validate_plugin_config_target("npm-rc").is_err());
        assert!(validate_plugin_config_target(&"a".repeat(33)).is_err());
        assert!(validate_plugin_config(&serde_json::json!([])).is_err());
        assert!(validate_plugin_config(&serde_json::json!("text")).is_err());
        let oversized = serde_json::json!({"blob": "x".repeat(PLUGIN_CONFIG_MAX_BYTES)});
        assert!(validate_plugin_config(&oversized).is_err());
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
}
