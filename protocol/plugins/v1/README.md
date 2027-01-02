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
  "host_api": "1.2.0",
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
to 3 seconds for process exit before forcing termination of the whole process
tree. Plugins must treat stdin EOF as a shutdown signal as well.

### Idle auto-stop

Enabled plugins have an idle auto-stop timer (default 120 seconds, configurable
by the host; `0` disables it). Protocol activity (hook responses, host reverse
calls, notifications) resets the timer, and the host never stops a process while
a hook call or reverse request is in flight. An idle stop uses the same graceful
`plugin.shutdown` sequence above and is reported as host status `idle` (with an
optional RFC3339 UTC `idle_since` timestamp), not as a crash or restart: it does
not increment `restarts` or set `last_error`. The next hook call starts a fresh
process and sends `plugin.initialize` again.

## Hooks

Declared in `plugin.json` under `capabilities` with `kind: "hook"`, a known
hook `name`, and the fixed method name. Known hooks in host API `1.2.0` are
`routing.rules` (`hooks/routing.rules`), `config.files`
(`hooks/config.files`), and `url.rewrites` (`hooks/url.rewrites`). Declaring
`config.files` also requires the `config_files` permission in `plugin.json`;
validation fails otherwise. The hook timeout comes from `timeout_ms`
(100–30000, default 5000); on timeout the host kills the process and reports a
timeout error.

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
  file), `cargo_config` (`~/.cargo/config.toml`), and `git_config`
  (`~/.gitconfig`, host API `1.2.0`+). Exact platform paths and the isolated
  `--config-root` mapping are host-owned (see `docs/plugins.md` §9.4).
- `content` must be non-empty valid UTF-8 text of at most 64 KiB. Control
  characters are rejected except `\n`, `\r`, and `\t`. At most 16 files and
  128 KiB of raw result JSON are accepted.
- For every target, `content` is the plugin-owned managed block body only,
  never the whole file. The host wraps it in markers keyed by plugin ID:

  ```text
  # >>> LinkPilot managed block: <plugin-id> >>>
  # Do not edit this block manually; LinkPilot may replace or remove it.
  <plugin content>
  # <<< LinkPilot managed block: <plugin-id> <<<
  ```

  Bodies containing lines starting with `# >>> LinkPilot managed block: ` or
  `# <<< LinkPilot managed block: ` are rejected for all five targets.
  Non-git bodies are also validated structurally before preview/apply:
  `npmrc` lines must be `key=value` (comments/blank lines allowed), `pip_conf`
  must be valid INI sections/options, and `uv_toml`/`cargo_config` must be
  valid TOML (tables, array tables, keys, strings, arrays, inline tables,
  comments). On preview the host returns only the wrapped block in `content`
  plus optional `conflicts`/`warnings` diagnostics (conflict messages never
  echo existing user values). On apply the host merges the block into the
  existing file using format-aware rules:
  - `npmrc`: conflicting value for an existing user key is an error; the same
    value produces a warning and keeps the user line; user lines are never
    altered.
  - `pip_conf`: a duplicate `[section]` against existing user content is a
    conflict; duplicate sections/options or malformed INI in the plugin body
    or existing file are structural errors.
  - `uv_toml`/`cargo_config`: duplicate normal tables, duplicate normal keys,
    normal-table/array-table clashes, and a second `default = true` in the
    same array table (for example `[[index]]`) are conflicts; repeated
    `[[array]]` tables are allowed. The merged document is re-validated before
    writing.
  - Format conflicts block apply even with `force=true`; warnings do not.
    Other plugins' managed blocks are preserved and excluded from user-content
    conflict checks. Existing bytes outside the plugin block (including CRLF
    and absence of a trailing newline) are preserved; inserted blocks use the
    file's newline style.
- `git_config` shares the same markers and block-removal rules, but keeps its
  original whole-file digest drift detection and LF preview wrapping. A plugin
  such as `linkpilot.git-clone` uses it to propose `[url "<prefix>"]`
  `insteadOf` entries for clone/fetch and `[url "https://<host>/"]`
  `pushInsteadOf` entries that keep pushes direct.
- On restore the host removes only this plugin's managed block, preserving
  user edits outside the block and other plugin blocks. A file created by the
  plugin is deleted only when the remaining content is whitespace-only.
  `restored_original` is true when the resulting bytes equal the original
  backup (or, for `git_config`, when the original file existed and was
  restored). Tampering with or deleting the managed block requires
  `force=true`; legacy whole-file records without `managed_block` continue to
  restore/delete the whole file as before. Malformed, nested, unterminated,
  orphaned, mismatched or duplicated markers fail the operation.
- Output is only a proposal. The host never writes user files from
  `plugin.initialize`, `hooks/config.files` itself, or `plugin.configure`;
  users explicitly invoke preview, then apply or restore. The host performs
  preview (read-only, never returns existing user file content), first-time
  backups, atomic writes, drift/format-conflict detection, rollback and
  restore under its own lock. See `docs/plugins.md` §9.4 for full lifecycle
  semantics and data layout.
- Example transcript fragment:

```json
{"jsonrpc":"2.0","id":4,"method":"hooks/config.files","params":{"config":{"registry":"npmmirror","manage_npmrc":true},"context":{}}}
{"jsonrpc":"2.0","id":4,"result":{"files":[{"target":"npmrc","content":"registry=https://registry.npmmirror.com/\n"}]}}
```

### `url.rewrites` → method `hooks/url.rewrites`

Requires host API `1.2.0` or later, capability `url.rewrites`, and no
permission. Request params carry the user-supplied URL in `context`:

```json
{
  "config": { "acceleration_prefix": "https://proxy.example/", "accelerate_archives": true },
  "context": { "url": "https://github.com/owner/repo/archive/main.zip" }
}
```

Response result (strict schema; unknown fields, missing `rewrites`, trailing
content and raw result JSON over 64 KiB are rejected by the host):

```json
{
  "rewrites": [
    {
      "id": "github-archive",
      "category": "archives",
      "label": "GitHub archive download",
      "description": "Download the archive via the trusted acceleration prefix.",
      "accelerated_url": "https://proxy.example/https://github.com/owner/repo/archive/main.zip"
    }
  ]
}
```

Rules:

- `rewrites` must be present and an array; an empty array is valid and means
  the plugin does not rewrite this URL.
- At most 16 rewrites per hook call. Each item has exactly `id`, `category`,
  `label`, `description`, `accelerated_url`:
  - `id`: `^[a-z0-9][a-z0-9._-]{0,63}$`, unique within the response.
  - `category`: `^[a-z][a-z0-9._-]{0,31}$`.
  - `label`: non-empty valid UTF-8, at most 120 bytes, no control characters.
  - `description`: valid UTF-8, at most 300 bytes, no control characters.
  - `accelerated_url`: valid UTF-8, at most 4096 bytes, no whitespace,
    control characters, quotes (`"`, `'`, `<`, `>`, `\`, `` ` ``) or fragment
    (`#`); must differ from the input URL (case-insensitively too).
- Input URL validation (host-owned, performed before any plugin is called):
  maximum 2048 bytes; `http` or `https` with a hostname; no userinfo, no `#`
  fragment, no whitespace/control characters/quotes, and no `.` or `..` path
  segments.
- `accelerated_url` must be either:
  1. Prefix rewrite: `<prefix><input URL>`, where `<prefix>` is at most 1024
     bytes, `http`/`https` with a hostname, starts with a scheme and authority,
     ends with `/`, contains no `?`, `#`, userinfo, whitespace, control
     characters, quotes or `.`/`..` path segments; or
  2. Host swap: an `http`/`https` URL whose `EscapedPath`, query and
     force-query match the input exactly (typically only the host changes),
     with no userinfo, fragment or `.`/`..` path segments.
- The host calls every enabled plugin that declares `url.rewrites` in plugin-ID
  order, fills `plugin_id` and `plugin_name`, de-duplicates results by
  `accelerated_url`, and returns a read-only preview (`PluginURLRewritePreview`).
  Any hook error or invalid output fails the whole preview with a user-facing
  error naming the plugin.
- `url.rewrites` is strictly read-only. The host never navigates a browser,
  changes system proxy/routing state or rewrites application updater downloads
  from this hook; consumers are the CLI (`rewrite-url`), headless IPC
  (`plugins.previewUrlRewrite`) and the CPUI accelerated-link tool. See
  `docs/plugins.md` §9.9.
- Example transcript fragment:

```json
{"jsonrpc":"2.0","id":5,"method":"hooks/url.rewrites","params":{"config":{"acceleration_prefix":"https://proxy.example/"},"context":{"url":"https://github.com/owner/repo/archive/main.zip"}}}
{"jsonrpc":"2.0","id":5,"result":{"rewrites":[{"id":"github-archive","category":"archives","label":"GitHub archive download","description":"Download the archive via the trusted acceleration prefix.","accelerated_url":"https://proxy.example/https://github.com/owner/repo/archive/main.zip"}]}}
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
  the next hook call, allowing at most 3 starts in a rolling 60-second window
  by default (hosts may override via `MaxRestartsPerWindow` /
  `RestartWindow` or `LINKPILOT_PLUGIN_MAX_RESTARTS` /
  `LINKPILOT_PLUGIN_RESTART_WINDOW_SECONDS`). After that the plugin reports
  `插件多次异常退出，已暂停自动重启；请禁用后重新启用` until explicitly
  disabled and re-enabled.
- The host supervises the whole process tree. On Windows each plugin runs in a
  Job Object with `KILL_ON_JOB_CLOSE`, a per-job and per-process committed
  memory limit (default 256 MiB, configurable 16–4096 MiB via `MemoryLimitMB` /
  `LINKPILOT_PLUGIN_MEMORY_LIMIT_MB`) and an active-process limit of 8; the
  process is created suspended until it is assigned to the job, and
  assignment failure aborts startup. On non-Windows platforms the plugin runs
  in its own process group and the group is killed on stop, timeout, crash or
  manager close; memory and active-process limits are Windows-only, and group
  cleanup relies on normal host stop/close (a forcibly terminated host process
  does not reap plugin process groups, whereas Windows kills the job on handle
  close). The memory limit is a resource guard, not a security sandbox.
- Idle auto-stop (default 120 seconds, configurable via `IdleTimeout` /
  `LINKPILOT_PLUGIN_IDLE_TIMEOUT_SECONDS`, `0` disables) stops idle enabled
  processes with the graceful shutdown sequence above, reports status `idle`
  with optional `idle_since`, and does not count as a crash or restart.
- Enabled plugins must be explicitly disabled/uninstalled or stopped via
  manager shutdown; the host waits and then force-terminates leftover process
  trees so no orphan plugin process remains.

## Compatibility and evolution

- `protocol` is `linkpilot-plugin-v1`. `host_api` uses SemVer 2.0 constraints
  (`>=`, `<=`, `>`, `<`, `=`, whitespace/comma separated). The current host
  implements `1.2.0`.
- Host API version history (additive within `linkpilot-plugin-v1`):
  - `1.0.0`: `routing.rules` hook (`routing.rules` capability) and `storage`
    permission with `host/storage.get` / `host/storage.set`; `host/log`.
  - `1.1.0`: adds `config.files` hook (`config.files` capability) and
    `config_files` permission; requires `config_files` when the hook is
    declared. Existing `1.0.0` plugins remain compatible and need no changes
    unless they use the new hook; plugins that require the new hook should
    declare e.g. `host_api: ">=1.1.0 <2.0.0"`.
  - `1.2.0`: adds `url.rewrites` hook (`url.rewrites` capability, no new
    permission) and the host-managed `git_config` target to `config.files`
    (uses the existing `config_files` permission). Existing `1.0.0` and
    `1.1.0` plugins remain compatible; plugins that require either addition
    should declare e.g. `host_api: ">=1.2.0 <2.0.0"`.
- Within `linkpilot-plugin-v1`, existing methods, required fields and semantics
  are not removed or changed. New optional fields/hooks/permissions may be
  added in a minor host API release; plugins declare compatibility via
  `plugin.json`'s `host_api`. The host rejects `host_api` constraints that do
  not include its implemented version at install and enable time.
- Breaking changes require a new major `HostAPIVersion` (and a new protocol
  identifier if the framing/wire contract changes) plus updated protocol
  fixtures, Go host, Go and Rust SDKs, CLI/UI surfaces and contract tests.

## Plugin repositories (`linkpilot-plugin-repository-v1`)

Out of scope of the plugin executable transport, but part of the v1 product
contract, the host can consume static JSON plugin repositories. This section is
the language-independent contract for repository indexes and the uninstall
restore RPC payloads.

### Repository index schema

The index is a single UTF-8 JSON object no larger than 2 MiB; unknown fields are
rejected at every level. Example:

```json
{
  "schema_version": 1,
  "schema": "linkpilot-plugin-repository-v1",
  "metadata": {
    "id": "official",
    "name": "LinkPilot Official Plugins",
    "description": "Official LinkPilot plugin packages.",
    "homepage": "https://github.com/LONGHEIHEI/LinkPilot",
    "maintainer": "LinkPilot",
    "updated_at": "2027-01-01T00:00:00Z"
  },
  "plugins": [
    {
      "id": "linkpilot.pkg-mirrors",
      "name": "Package Mirrors",
      "description": "pip/uv/cargo mirror configuration suggestions.",
      "homepage": "https://github.com/LONGHEIHEI/LinkPilot",
      "versions": [
        {
          "version": "1.1.0",
          "host_api": ">=1.1.0 <2.0.0",
          "published_at": "2027-01-01T00:00:00Z",
          "changelog": "Optional release notes.",
          "yanked": false,
          "packages": [
            {
              "os": "windows",
              "arch": "amd64",
              "url": "linkpilot-plugin-linkpilot.pkg-mirrors-1.1.0-windows-amd64.zip",
              "sha256": "<64 lowercase hex>",
              "size_bytes": 123456,
              "signature": {
                "key_id": "linkpilot-release",
                "algorithm": "ed25519",
                "signature": "<standard/raw base64 or hex of 64-byte Ed25519 signature>"
              }
            }
          ]
        }
      ]
    }
  ]
}
```

Validation and limits:

- `schema_version` must be `1` and `schema` must be
  `linkpilot-plugin-repository-v1`.
- `metadata.id`: 3–64 chars matching
  `^[a-z0-9]([a-z0-9._-]{0,62}[a-z0-9])?$` and no `..`; `name` and
  `maintainer` required (<=120 bytes); `description` <=1000 bytes; optional
  `homepage` must be an absolute http(s) URL; `updated_at` required RFC3339.
  Text fields must be valid UTF-8 without control characters.
- At most 256 plugins per index; plugin IDs follow the host plugin ID rule
  (`^[a-z0-9]([a-z0-9._-]{1,62}[a-z0-9])?$`, 3–64 chars, no `..`), unique
  within an index; plugin `name` required (<=120 bytes), `description` <=1000
  bytes, optional `homepage`.
- Each plugin has 1–64 versions; `version` is strict SemVer and unique within
  the plugin; `host_api` is a valid SemVer constraint; optional `published_at`
  is RFC3339; optional `changelog` <=4096 bytes; optional `yanked` defaults to
  false. Parsed versions are sorted newest-first and plugins by ID ascending.
- Each version has 1–16 platform packages. `os` allows `windows`, `linux`,
  `darwin`, `any`; `arch` allows `amd64`, `arm64`, `386`, `arm`, `any`; an
  `os/arch` pair must be unique within the version. `sha256` is 64 lowercase
  hex chars; `size_bytes` is 1..134217728 (128 MiB). `url` is resolved against
  the index URL (after redirects) and then follows the repository URL policy.
  Optional `signature` requires `algorithm: "ed25519"`, a valid `key_id`, and
  a non-empty signature encoded as standard base64, raw base64, or hex of 64
  Ed25519 bytes.

### URL and network policy

- Repository and package URLs must be absolute `http`/`https` URLs up to 2048
  bytes. `http` is allowed only for loopback hosts (`localhost`, `127.0.0.1`,
  `::1`, other loopback IPs); all other hosts require `https`. Embedded
  credentials, fragments, scheme-relative URLs, whitespace/backslashes and
  `.`/`..` path segments are rejected.
- Index fetches use a 30-second timeout with conditional GET
  (`If-None-Match` / `If-Modified-Since`; `304` reuses the cached index and
  updates metadata). Package downloads use a 5-minute timeout. Redirects are
  limited to 5 hops; every hop is validated and an `https` to non-loopback
  `http` downgrade is rejected. Failures never replace the last good cache;
  refreshing is explicit and there is no background polling.

### Package verification and install/upgrade

- A repository package `packages[].signature` is a detached Ed25519 signature
  over the exact bytes `"linkpilot-plugin-package-v1\n" + <lowercase zip
  SHA-256 hex>`. The signer `key_id` must exist in the host trust store or be
  the host's built-in official release key (`linkpilot-release`, embedded in
  the application and not listed/removable in the user trust store); other
  unknown signers always fail. The package's embedded `signature.json` (if
  present) keeps its existing `linkpilot-plugin-v1\n<content digest>`
  semantics (see the package signature section above).
- The host downloads to an isolated temporary file under the plugin data root,
  enforces the declared size limit, verifies exact byte size and SHA-256, then
  verifies the detached signature when present (or requires one when
  `LINKPILOT_PLUGIN_REQUIRE_SIGNATURE` is enabled). The unpacked
  `plugin.json` must match the catalog plugin ID, version and `host_api`
  constraint. Existing zip-slip, entry count, uncompressed-size and permission
  checks still apply; any failure cleans up temporary state and rolls back a
  started upgrade.
- `plugins.installFromRepository` selects the newest non-yanked version with a
  compatible `host_api` and a package for the current platform unless a
  version is specified. New installs remain disabled unless explicitly enabled;
  no config or rules are applied automatically.
- `plugins.checkUpdates` / `plugins.upgradeFromRepository` never auto-downgrade.
  A candidate must be strictly newer SemVer, compatible with the running host
  API, non-yanked, and have a current-platform package; otherwise the update
  entry reports `upgradeable: false` with one of `no_catalog_entry`,
  `no_newer_version`, `yanked`, `host_api_incompatible`,
  `platform_unavailable`, or `invalid_installed_version`. Upgrading an enabled
  plugin starts and verifies the new version before committing, preserves
  config/state/data/managed-block records, and rolls back to the previous
  version and running state on failure. Disabled plugins remain disabled.
  Local-zip-installed plugins upgrade by matching plugin ID.

### Uninstall preview and config restore contract

- `plugins.previewUninstall` (`{ "id" }`) returns
  `{ "plugin_id", "targets": [ { "target", "display_path", "applied", "status",
  "backup_available", "restorable", "managed_block", "reason"? } ],
  "restorable" }` and is read-only.
- `plugins.uninstall` accepts `{ "id", "restore_config"?, "restoreConfig"? }`
  (`restore_config` defaults to `false`; `restoreConfig` is a legacy boolean
  alias). It always returns `{ "id", "uninstalled", "restored_targets":
  [PluginConfigRestoreFile...], "failed_targets": [ { "target",
  "display_path"?, "reason" }... ] }` with non-null arrays.
- With `restore_config: false` the plugin is uninstalled directly and arrays
  are empty. With `restore_config: true` every managed config target (the same
  whitelist as `plugins.restoreConfig`, including all managed blocks for
  `npmrc`/`pip_conf`/`uv_toml`/`cargo_config`/`git_config`, and legacy
  whole-file records) is restored before uninstall using the shared restore
  implementation, removing only this plugin's block while preserving user
  edits and other blocks. If any
  target fails, the plugin remains installed, records and backups are kept for
  retry, and the response has `uninstalled: false` with failure details while
  still reporting any targets that were restored.
- Repository management RPCs (`plugins.repositories`, `plugins.repositoryAdd`,
  `plugins.repositoryRemove`, `plugins.refreshRepositories`,
  `plugins.catalog`, `plugins.installFromRepository`,
  `plugins.upgradeFromRepository`, `plugins.checkUpdates`) are documented with
  their request/response fields in `docs/plugins.md` §11.1 and §12. The
  official repository ID `official` is reserved and always listed first;
  merged catalogs resolve conflicts official-first, then in user-added order.
