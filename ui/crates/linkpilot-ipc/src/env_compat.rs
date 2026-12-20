//! Canonical LinkPilot environment lookup with read-only legacy fallback.

use std::ffi::OsString;

const PREFIX: &str = "LINKPILOT_";
const LEGACY_PREFIX: &str = "HYPOMUX_";

/// Resolves `LINKPILOT_<suffix>` first, then `HYPOMUX_<suffix>`.
///
/// The canonical variable wins whenever it is present, even when empty, so a
/// stale legacy value can never override an explicit new configuration.
pub fn env_var(suffix: &str) -> Option<OsString> {
    std::env::var_os(format!("{PREFIX}{suffix}"))
        .or_else(|| std::env::var_os(format!("{LEGACY_PREFIX}{suffix}")))
}

/// UTF-8 variant of [`env_var`]; non-Unicode values are ignored.
pub fn env_var_string(suffix: &str) -> Option<String> {
    env_var(suffix).and_then(|value| value.into_string().ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn canonical_name_wins_and_legacy_is_fallback_only() {
        let _guard = ENV_LOCK.lock().unwrap();
        std::env::set_var("LINKPILOT_IPC_ENVCOMPAT_TEST", "new");
        std::env::set_var("HYPOMUX_IPC_ENVCOMPAT_TEST", "legacy");
        assert_eq!(env_var_string("IPC_ENVCOMPAT_TEST").as_deref(), Some("new"));
        std::env::remove_var("LINKPILOT_IPC_ENVCOMPAT_TEST");
        assert_eq!(
            env_var_string("IPC_ENVCOMPAT_TEST").as_deref(),
            Some("legacy")
        );
        std::env::set_var("LINKPILOT_IPC_ENVCOMPAT_TEST", "");
        assert_eq!(env_var_string("IPC_ENVCOMPAT_TEST").as_deref(), Some(""));
        std::env::remove_var("LINKPILOT_IPC_ENVCOMPAT_TEST");
        std::env::remove_var("HYPOMUX_IPC_ENVCOMPAT_TEST");
        assert_eq!(env_var("IPC_ENVCOMPAT_TEST"), None);
    }
}
