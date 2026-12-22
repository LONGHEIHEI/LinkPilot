//! Settings, autostart, engine and adapter RPC helpers.

use super::*;

impl BackendClient {
    pub fn settings_update(
        &self,
        settings: &AppSettings,
        fields: &[&str],
    ) -> Result<SettingsSnapshot, IpcError> {
        self.phase1(
            "settings.update",
            json!({"settings": settings, "fields": fields}),
            None,
        )
    }

    pub fn settings_set_autostart(&self, enabled: bool) -> Result<SettingsSnapshot, IpcError> {
        self.phase1("settings.setAutostart", json!({"enabled": enabled}), None)
    }

    pub fn settings_set_auto_start_engine(
        &self,
        enabled: bool,
    ) -> Result<SettingsSnapshot, IpcError> {
        self.phase1(
            "settings.setAutoStartEngine",
            json!({"enabled": enabled}),
            None,
        )
    }

    pub fn autostart_get(&self) -> Result<AutostartStatus, IpcError> {
        self.phase1("autostart.get", json!({}), None)
    }

    pub fn autostart_set(&self, enabled: bool) -> Result<SettingsSnapshot, IpcError> {
        self.phase1("autostart.set", json!({"enabled": enabled}), None)
    }

    // Engine.

    pub fn engine_start(&self, mode: Option<&str>) -> Result<EngineSnapshot, IpcError> {
        let params = match mode {
            Some(mode) => json!({"mode": mode}),
            None => json!({}),
        };
        self.phase1("engine.start", params, Some(Duration::from_secs(30)))
    }

    pub fn engine_stop(&self) -> Result<EngineSnapshot, IpcError> {
        self.phase1("engine.stop", json!({}), Some(Duration::from_secs(30)))
    }

    pub fn engine_restart(&self) -> Result<EngineSnapshot, IpcError> {
        self.phase1("engine.restart", json!({}), Some(Duration::from_secs(115)))
    }

    pub fn engine_connections(&self) -> Result<Value, IpcError> {
        self.phase1_ok(
            "engine.connections",
            json!({}),
            Some(Duration::from_secs(20)),
        )
    }

    /// Reads bounded session/day traffic totals, rankings, recent completed
    /// connections and recent rate history (`engine.trafficStats`).
    pub fn engine_traffic_stats(&self) -> Result<TrafficStatsSnapshot, IpcError> {
        self.phase1(
            "engine.trafficStats",
            json!({}),
            Some(Duration::from_secs(20)),
        )
    }

    pub fn engine_tray_status(&self) -> Result<Value, IpcError> {
        self.phase1_ok(
            "engine.trayStatus",
            json!({}),
            Some(Duration::from_secs(20)),
        )
    }

    pub fn engine_save_scheduling(
        &self,
        mode: &str,
        strategy: Option<&str>,
        adapters: &[AdapterView],
    ) -> Result<Vec<AdapterView>, IpcError> {
        let params = json!({
            "mode": mode,
            "strategy": strategy.unwrap_or(""),
            "adapters": adapters,
        });
        let result: AdapterListResult = self.phase1(
            "engine.saveScheduling",
            params,
            Some(Duration::from_secs(20)),
        )?;
        Ok(result.adapters)
    }

    // Adapters.

    pub fn adapter_refresh(&self) -> Result<Vec<AdapterView>, IpcError> {
        let result: AdapterListResult =
            self.phase1("adapter.refresh", json!({}), Some(Duration::from_secs(20)))?;
        Ok(result.adapters)
    }

    pub fn adapter_save_selection(
        &self,
        mode: &str,
        weighted: bool,
        strategy: Option<&str>,
        adapters: &[AdapterView],
    ) -> Result<Vec<AdapterView>, IpcError> {
        let mut params = json!({
            "mode": mode,
            "weighted": weighted,
            "adapters": adapters,
        });
        if let Some(strategy) = strategy {
            params["strategy"] = json!(strategy);
        }
        let result: AdapterListResult = self.phase1(
            "adapter.saveSelection",
            params,
            Some(Duration::from_secs(20)),
        )?;
        Ok(result.adapters)
    }

    // Blocked domains.
}
