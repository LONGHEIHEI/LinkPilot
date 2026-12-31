# LinkPilot Plugin Protocol v1 (`linkpilot-plugin-v1`)

This document is the language-independent wire contract between the LinkPilot
host and out-of-process plugin executables. The Go host implementation lives in
`desktop/internal/plugins`; plugin-side SDKs live in `plugins/sdk/go` and
`plugins/sdk/rust` (zero-dependency Rust crate with the same protocol
semantics). High-level product and security documentation is in
`docs/plugins.md`.

## Transport and framing

- Plugin executables are started by the host with `stdin`/`stdout`/`stderr`
  pipes. `stdout` carries only protocol messages; diagnostics go to `stderr`
  (pumped into the plugin log with a `[stderr]` prefix) or `host/log`.
- Each message is one UTF-8 JSON object followed by `\n` (LF; CRLF input is
  tolerated).
- JSON-RPC 2.0 envelope. Requests carry `jsonrpc: "2.0"`, an `id`, a `method`
  and optional `params`. Responses carry `jsonrpc: "2.0"`, the matching `id`,
  and exactly one of `result` or `error` (`{ "code": <int>, "message": <string> }`).
- Maximum message line length: **1 MiB**. A longer line is a protocol
  violation; the host terminates the process.
- Invalid JSON, wrong `jsonrpc` version, missing `id` on a response, missing
  `result`/`error`, or malformed `error` are protocol violations.

## Handshake and lifecycle

On process start the host sends a request:

### `plugin.initialize`

Request params:

```json
{
  "protocol": "linkpilot-plugin-v1",
  "host_api": "1.1.0",
  "plugin": {
    "id": "linkpilot.docker-registry-rules",
    "version": "1.0.0",
    "permissions": []
  },
  "config": { "include_docker_hub": true },
  "host_methods": ["host/log"]
}
```

Response result: `{}` on success, or an `error` describing why initialization
failed. The host waits up to 10 seconds; failure or timeout terminates the
process and the plugin remains disabled/not running.

### `plugin.shutdown`

Request params: `{}`. The plugin responds with `result: {}` and should exit.
The host waits up to 2 seconds for the response, then closes stdin and waits up
to 3 seconds for process exit before forcing termination. Plugins must treat
stdin EOF as a shutdown signal as well.

## Hooks

Declared in `plugin.json` under `capabilities` with `kind: "hook"`, a known
hook `name`, and the fixed method name. Known hooks in host API `1.1.0` are
`routing.rules` (`hooks/routing.rules`) and `config.files`
(`hooks/config.files`). Declaring `config.files` also requires the
`config_files` permission in `plugin.json`; validation fails otherwise. The
hook timeout comes from `timeout_ms` (100–30000, default 5000); on timeout the
host kills the process and reports a timeout error.

### `routing.rules` → method `hooks/routing.rules`

Request params:

```json
{
  "config": { "include_docker_hub": true, "include_ghcr": true, "extra_domains": [] },
  "context": {}
}
```

`config` is the host-validated, default-applied configuration object.

Response result (strict schema; unknown fields are rejected by the host):

```json
{
  "rules": [
    { "match_type": "domain", "value": "docker.io" },
    { "match_type": "ip", "value": "192.0.2.0/24" }
  ]
}
```

Rules:

- `rules` must be present and an array; a missing array is invalid. An empty
  array is valid.
- Each rule has only `match_type` and `value` (no `outbound`, `disabled`,
  `priority`, or other keys). Allowed match types: `domain` (aliases
  `domain_suffix`) and `ip` (alias `ip_cidr`). `process`/`process_name` is
  rejected.
- Maximum 256 rules and 256 KiB raw result JSON. Duplicate rules (by canonical
  match type + lower-cased normalized value) are deduplicated and the rule
  list is sorted by the host's canonical routing order.
- Values are validated and canonicalized by the host's canonical routing parser
  (`normalizeRule`): domains are lower-cased, trailing dot/wildcard prefix
  stripped and IDNA-converted; IPs are normalized to CIDR network form. Invalid
  values fail the entire output.
- The host assigns the target outbound; plugins never choose outbound or mutate
  saved routing state.

Example transcript:

```json
{"jsonrpc":"2.0","id":1,"method":"plugin.initialize","params":{"protocol":"linkpilot-plugin-v1","host_api":"1.1.0","plugin":{"id":"linkpilot.docker-registry-rules","version":"1.0.0","permissions":[]},"config":{"include_docker_hub":true},"host_methods":["host/log"]}}
{"jsonrpc":"2.0","id":1,"result":{}}
{"jsonrpc":"2.0","id":2,"method":"hooks/routing.rules","params":{"config":{"include_docker_hub":true},"context":{}}}
{"jsonrpc":"2.0","id":2,"result":{"rules":[{"match_type":"domain","value":"docker.io"}]}}
{"jsonrpc":"2.0","id":3,"method":"plugin.shutdown","params":{}}
{"jsonrpc":"2.0","id":3,"result":{}}
```

### `config.files` → method `hooks/config.files`

Requires host API `1.1.0` or later, capability `config.files`, and permission
`config_files`. Request params are identical in shape to `routing.rules`:

```json
{
  "config": { "registry": "npmmirror", "manage_npmrc": true },
  "context": {}
}
```

Response result (strict schema; unknown fields are rejected by the host):

```json
{
  "files": [
    {
      "target": "npmrc",
      "content": "registry=https://registry.npmmirror.com/\n"
    }
  ]
}
```

Rules:

- `files` must be present and an array; an empty array is valid (the plugin
  proposes no config files for the current configuration).
- Each item has only `target` (string) and `content` (string). Plugins never
  provide filesystem paths, commands, or arbitrary configuration targets.
- `target` must be unique within the response, match
  `^[a-z][a-z0-9_]{1,31}$`, and be one of the host allowlist:
  `npmrc` (`~/.npmrc`), `pip_conf` (pip config file), `uv_toml` (uv config
  file), `cargo_config` (`~/.cargo/config.toml`). Exact platform paths and the
  isolated `--config-root` mapping are host-owned (see `docs/plugins.md` §9.4).
- `content` must be non-empty valid UTF-8 text of at most 64 KiB. Control
  characters are rejected except `\n`, `\r`, and `\t`. At most 16 files and
  128 KiB of raw result JSON are accepted.
- Output is only a proposal. The host never writes user files from
  `plugin.initialize`, `hooks/config.files` itself, or `plugin.configure`;
  users explicitly invoke preview, then apply or restore. The host performs
  preview (read-only, never returns existing user file content), first-time
  backups, atomic writes, drift/conflict detection, rollback and restore under
  its own lock. See `docs/plugins.md` §9.4 for full lifecycle semantics and
  data layout.
- Example transcript fragment:

```json
{"jsonrpc":"2.0","id":4,"method":"hooks/config.files","params":{"config":{"registry":"npmmirror","manage_npmrc":true},"context":{}}}
{"jsonrpc":"2.0","id":4,"result":{"files":[{"target":"npmrc","content":"registry=https://registry.npmmirror.com/\n"}]}}
```

## Host reverse methods

The plugin may send requests to the host on the same stdio channel while
handling a hook. `host_methods` in `plugin.initialize` lists the methods the
plugin is allowed to call.

| Method | Permission | Params | Result |
| --- | --- | --- | --- |
| `host/log` | none | `{ "level": "debug"\|"info"\|"warn"\|"warning"\|"error"\|"", "message": "<non-empty, <=4096 bytes, valid UTF-8>" }` | `{}`; message is written to the plugin log with `[log]` prefix |
| `host/storage.get` | `storage` | `{ "key": "<^[A-Za-z0-9._-]{1,128}$>" }` | `{ "value": <JSON> }`; missing keys return `{"value":null}` |
| `host/storage.set` | `storage` | `{ "key": "<^[A-Za-z0-9._-]{1,128}$>", "value": <valid JSON> }` | `{}`; value <= 64 KiB, per-plugin storage file <= 256 KiB |

Params are decoded strictly (unknown fields rejected). Without the `storage`
permission, storage methods fail with `code: -32003` and a message starting
with `permission_denied:`. Standard JSON-RPC error codes used by the host:

- `-32601`: unknown host method or method not exported.
- `-32602`: invalid params / malformed log or storage input.
- `-32003`: permission denied (`storage`).
- `-32000`: plugin-side application error or storage I/O failure.

Plugins may send notifications (a `method` without an `id`); they are logged
and otherwise ignored in v1. Unknown host methods return `-32601`.

## Errors, restarts and limits

- An `error` response from the plugin for a hook is an application error: the
  process stays alive and the host reports `插件执行失败：<message>`.
- Protocol violations (malformed JSON, oversized line, missing response
  fields, invalid reverse request) kill the plugin process and are recorded in
  the plugin log and `last_error`.
- Unexpected process exit is isolated. The host restarts the plugin lazily on
  the next hook call, allowing at most 3 starts in a rolling 60-second window.
  After that the plugin reports `插件多次异常退出，已暂停自动重启；请禁用后重新启用`
  until explicitly disabled and re-enabled.
- Enabled plugins must be explicitly disabled/uninstalled or stopped via
  manager shutdown; the host waits and then force-terminates leftover
  processes so no orphan plugin process remains.

## Compatibility and evolution

- `protocol` is `linkpilot-plugin-v1`. `host_api` uses SemVer 2.0 constraints
  (`>=`, `<=`, `>`, `<`, `=`, whitespace/comma separated). The current host
  implements `1.1.0`.
- Host API version history (additive within `linkpilot-plugin-v1`):
  - `1.0.0`: `routing.rules` hook (`routing.rules` capability) and `storage`
    permission with `host/storage.get` / `host/storage.set`; `host/log`.
  - `1.1.0`: adds `config.files` hook (`config.files` capability) and
    `config_files` permission; requires `config_files` when the hook is
    declared. Existing `1.0.0` plugins remain compatible and need no changes
    unless they use the new hook; plugins that require the new hook should
    declare e.g. `host_api: ">=1.1.0 <2.0.0"`.
- Within `linkpilot-plugin-v1`, existing methods, required fields and semantics
  are not removed or changed. New optional fields/hooks/permissions may be
  added in a minor host API release; plugins declare compatibility via
  `plugin.json`'s `host_api`. The host rejects `host_api` constraints that do
  not include its implemented version at install and enable time.
- Breaking changes require a new major `HostAPIVersion` (and a new protocol
  identifier if the framing/wire contract changes) plus updated protocol
  fixtures, Go host, Go and Rust SDKs, CLI/UI surfaces and contract tests.
