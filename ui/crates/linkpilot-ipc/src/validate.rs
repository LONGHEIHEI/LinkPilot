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
}
