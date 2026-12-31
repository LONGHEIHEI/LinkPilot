# LinkPilot Plugin SDK for Rust

`linkpilot-plugin-sdk` 实现 [LinkPilot 插件协议 v1](../../../protocol/plugins/v1/README.md)（`linkpilot-plugin-v1`）的插件侧：在 stdin/stdout 上读写每行一个 JSON-RPC 2.0 消息，处理 `plugin.initialize`、`hooks/<name>`、`plugin.shutdown`，并提供 `HostClient` 调用宿主反向方法。

- **零外部依赖**：crate 只使用 `std`，内置小型 JSON 解析/序列化器（`JsonValue`），可离线构建；不需要 crates.io 或 vendored 依赖。
- **与 Go SDK 语义一致**：协议版本校验、方法名、错误码（`-32602` 参数无效、`-32601` 未知方法、`-32000` 插件初始化/钩子/宿主调用错误）、结果形状、1 MiB 行限制、忽略空白/无效 JSON 行、宿主调用超时 5 秒均与 [`plugins/sdk/go`](../go/sdk.go) 对齐。
- **宿主调用**：`host.log`、`host.storage.get`、`host.storage.set`（存储需要清单声明 `"permissions": ["storage"]`）。宿主拒绝时错误信息原样作为 `PluginError` 返回。
- **标准输出只写协议**：SDK 自己只向 stdout 写 JSON-RPC 消息；诊断写 stderr。插件代码不得向 stdout 打印日志或调试文本。

## 最小示例

```rust
use linkpilot_plugin_sdk::{
    serve_or_exit, HostClient, HookParams, InitializeParams, JsonValue, Plugin, PluginError,
};

struct MyPlugin;

impl Plugin for MyPlugin {
    fn initialize(
        &self,
        host: &HostClient,
        params: &InitializeParams,
    ) -> Result<(), PluginError> {
        if params.plugin.id.is_empty() {
            return Err(PluginError::new("缺少插件 ID"));
        }
        host.log("info", "my-plugin 已初始化")?;
        Ok(())
    }

    fn handle(
        &self,
        _host: &HostClient,
        hook: &str,
        params: &HookParams,
    ) -> Result<JsonValue, PluginError> {
        if hook != "routing.rules" {
            return Err(PluginError::new(format!("不支持的钩子：{hook}")));
        }
        let domain = params
            .config
            .get("domain")
            .and_then(JsonValue::as_str)
            .unwrap_or("example.com");
        Ok(JsonValue::object([(
            "rules",
            JsonValue::Array(vec![JsonValue::object([
                ("match_type", JsonValue::from("domain")),
                ("value", JsonValue::from(domain)),
            ])]),
        )]))
    }

    fn shutdown(&self, _host: &HostClient) -> Result<(), PluginError> {
        Ok(())
    }
}

fn main() {
    serve_or_exit(MyPlugin);
}
```

`HandlerFuncs::new(|host, hook, params| ...)` 提供无需定义 struct 的闭包适配器，可通过 `with_initialize` / `with_shutdown` 追加回调；`serve_io(plugin, reader, writer)` 可在测试或嵌入场景中替换 stdin/stdout。

## 使用宿主能力

```rust
use linkpilot_plugin_sdk::{HostClient, JsonValue, PluginError};

fn read_counter(host: &HostClient) -> Result<i64, PluginError> {
    let value = host.storage_get("counter")?;
    Ok(value.as_i64().unwrap_or(0))
}

fn save_counter(host: &HostClient, value: i64) -> Result<(), PluginError> {
    host.storage_set("counter", &JsonValue::from(value))
}
```

`host.log(level, message)` 写入宿主管理的插件日志；`storage_get` 对不存在的键返回 `JsonValue::Null`。存储键与值大小由宿主校验。

## 行为细节

- 输入每行必须是 UTF-8 JSON 对象；空白行、无效 JSON 行会被忽略并在 stderr 记录，不终止进程（与 Go SDK 一致）。
- 单行超过 1 MiB 时 `serve` 返回错误；`serve_or_exit` 打印错误并以状态码 1 退出。
- `plugin.initialize` 先校验 `protocol == "linkpilot-plugin-v1"`，否则返回 `-32000`；参数解码失败返回 `-32602`。
- `hooks/<hook>` 参数为 `{ "config": {...}, "context": ... }`；处理器返回 `Err` 时响应 `-32000` 且进程保持运行；返回 `JsonValue::Null` 时按 `{}` 处理。
- `plugin.shutdown` 先调用 `Plugin::shutdown`，写出响应后结束协议循环；stdin EOF 也结束循环（不调用 `shutdown` 回调，与 Go SDK 一致）。
- 宿主按 `plugin.json` 的 `timeout_ms` 执行超时终止；v1 没有插件侧取消通知，进程被宿主终止即取消。
- 反向宿主调用使用字符串 id `sdk-<n>`，等待响应超时 5 秒。

## 构建与测试

```powershell
cd plugins/sdk/rust
cargo test --offline
cargo fmt -- --check
cargo clippy --offline --all-targets -- -D warnings
```

完整示例见 [`plugins/examples/rust-routing-rules`](../../examples/rust-routing-rules)。
