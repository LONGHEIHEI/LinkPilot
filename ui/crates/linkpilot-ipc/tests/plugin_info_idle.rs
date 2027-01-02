use linkpilot_ipc::PluginInfo;
use serde_json::json;

#[test]
fn plugin_info_deserializes_idle_fields_with_legacy_default() {
    let idle: PluginInfo = serde_json::from_value(json!({
        "status": "idle",
        "idle_since": "2027-01-02T03:04:05Z",
        "pid": 0
    }))
    .expect("decode idle plugin info");
    assert_eq!(idle.status, "idle");
    assert_eq!(idle.idle_since, "2027-01-02T03:04:05Z");
    assert_eq!(idle.pid, 0);

    let legacy: PluginInfo =
        serde_json::from_value(json!({ "status": "running" })).expect("decode legacy plugin info");
    assert_eq!(legacy.status, "running");
    assert_eq!(legacy.idle_since, "");
}
