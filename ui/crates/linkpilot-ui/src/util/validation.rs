//! Hostname/filter validation helpers.

pub fn contains_ignore_case(haystack: &str, needle: &str) -> bool {
    let needle = needle.trim().to_lowercase();
    needle.is_empty() || haystack.to_lowercase().contains(&needle)
}

/// Validates a blocked-domain hostname locally before calling the backend.
pub fn validate_domain_input(value: &str) -> Result<String, String> {
    let trimmed = value.trim().trim_end_matches('.').to_lowercase();
    if trimmed.is_empty() {
        return Err("domain is required".into());
    }
    if trimmed.len() > 253 {
        return Err("domain is too long".into());
    }
    if trimmed.contains("://") || trimmed.contains('/') || trimmed.contains(' ') {
        return Err("enter a bare hostname such as example.com".into());
    }
    for label in trimmed.split('.') {
        if label.is_empty() || label.len() > 63 {
            return Err("domain label is empty or too long".into());
        }
        if !label
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        {
            return Err("domain contains an invalid character".into());
        }
    }
    Ok(trimmed)
}
