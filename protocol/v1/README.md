# LinkPilot engine protocol v1

## Experimental adaptive scheduling

`engine.hello.scheduling_strategies` advertises `round-robin`, `weighted`, and
`adaptive-throughput`. This is a separate optional field; `capabilities` remains
the RPC method list. Missing strategy support means legacy boolean scheduling only.

Both `engine.start` and `engine.scheduling` accept optional `strategy`. If omitted,
`weighted: true` means weighted and false means round-robin. An explicit strategy
is authoritative; unknown values fail validation. Returned scheduling configuration
includes the strategy and a normalized `weighted` flag for rollback. Clients must
not send adaptive mode to a Core that does not advertise it.

Adaptive TCP scheduling starts with uniform rotation, then slowly adjusts shares
using sustained observations and sufficient natural connection arrivals. Half of
the budget remains uniformly allocated across eligible adapters; share changes
are bounded to five percentage points per five valid samples. Marked aggregate
throughput drops trigger uniform rotation and a 30-second cooldown. The heuristic
does not estimate physical capacity or establish causality of speed changes.

`engine.telemetry.scheduling.strategy` retains the requested strategy;
`effective_tcp_strategy` is `adaptive-throughput` only while adjusting shares,
otherwise `round-robin`. States include `warming-up`, `insufficient-demand`,
`balanced`, `adapting` and `throughput-guard`. Per-link `allocation_share` is a new-connection
share, not a bandwidth guarantee. UDP remains round-robin and existing TCP
connections are not migrated. Decision counters and observed rates remain available.

See [design and implementation scope](../../docs/architecture/adaptive-scheduling-implementation.md).

## Optional Steam CDN optimization

`engine.start.steam_cdn_enabled` defaults to false in both `proxy` and
`tun_tcp_pool` modes. `engine.telemetry.steam_cdn` reports the runtime state,
verified per-adapter candidates, observed rates, replacements and dial fallbacks.

Check `engine.hello.capabilities` for `steam_cdn.configure` before using it.
Its optional `enabled` boolean changes the running pool; `reset: true` clears
learning. Omit `enabled` and use `reset: false` for a read-only snapshot.
Disabling cancels discovery and clears learning; existing streams continue.
With no pool, it returns an inactive empty snapshot and does not start an engine.
Preference persistence belongs to the desktop. DNS results additionally expose
optional `addresses` while retaining the existing `address` field semantics.

See [implementation plan and validation](../../docs/steam-cdn-optimization.md).

## Bounded telemetry history

`engine.telemetry` accepts additive optional booleans
`include_connections`, `include_closed_connections` and
`include_rate_history`. `include_closed_connections` returns up to the 500
newest completed connections for the current engine run in
`closed_connections`, including protocol/client/target/adapter attribution,
optional `pid` and `process` (client process identity captured when the
connection or UDP flow starts, omitted when unavailable), start/end timestamps,
duration and byte counters. Active `active_connections` rows expose the same
optional `pid`/`process` fields. `include_rate_history`
returns up to 120 one-second aggregate `download_bps`/`upload_bps` samples in
`rate_history` for the live Overview curve. Both history arrays are omitted or
empty unless requested so frequent status polls stay small, and they reset
when the engine stops.

This directory is the language-neutral contract shared by the Go engine and
the production Wails desktop client.

- `manifest.json` records the advertised methods, events, lifecycle states,
  error codes, and operational semantics.
- `fixtures/messages.json` contains canonical wire-message examples.

The fixture `message` objects are complete JSONL payloads without the trailing
newline. Fixture metadata such as `name`, `kind`, and `method` is not sent on
the wire.

Protocol v1 is additive. Existing fields keep their name, JSON type, and
meaning for the lifetime of v1. New optional fields, methods, events, and
error codes may be added. Removing a field, changing its type or meaning, or
changing lifecycle ordering requires a newly negotiated protocol version.

Timestamps are UTC RFC 3339 values. Durations are integer milliseconds and
byte counters are non-negative integers. Clients must use `engine.hello`
capabilities instead of assuming every v1 engine implements every method.

`engine.hello.modes` currently advertises `proxy` and `tun_tcp_pool`. The
latter is a named-channel local SOCKS pool. Clients must inspect the additive
`engine.hello.mode_features` map before assuming a mode supports a particular
transport. The current TUN pool reports `tcp_connect` and `udp_associate`.
Both proxy modes report `ipv6_egress` when additive adapter fields
`source_ipv6` and `ipv6_if_index` are supported. Live TUN activation remains
gated on development orchestration. Both modes report `adaptive_health` when
their schedulers share continuous adapter health, and ordinary `proxy` also
reports `domain_quarantine`. TUN does not claim domain awareness because
sing-box resolves its destinations before forwarding literal IP targets.

`managed_tun_lifecycle` indicates the two-phase TUN transaction. Clients first
prepare `tun_tcp_pool`, generate configuration from the returned endpoints,
then call `tun.activate`. The host validates configuration before network
mutation, owns the exact sing-box process tree, and guarantees that
`engine.stop` deactivates TUN before stopping the pool. `tun.status` is
read-only and `tun.deactivate` is safe to retry.

For a privileged Core, `tun.activate.executable` is only a compatibility
assertion: the Core launches the sing-box path pinned by installation policy
and rejects any different path. The desktop also sends `config_sha256` and,
when present, `ipv4_fallback_sha256`. The Core verifies those digests and
stages the exact bytes under a SYSTEM/Administrators-only directory before
sing-box reads them. Installed service policy failures use the additive
`security_policy_rejected` error code.

`dns.resolve` and `dns.status` are available while either `proxy` or
`tun_tcp_pool` is running. In TUN mode they are the authoritative
selected-adapter DNS preflight used to build the sing-box upstream plan; the
channel listeners still accept only already-resolved IP destinations.

`dns.configure` hot-swaps the running engine resolver policy, legacy/DoH/DoT
upstreams, DNS egress adapter, domain rules, hosts and rewrites without
restarting proxy/TUN listeners. Its params use the same JSON shape as the
`engine.start.dns` section. The call is atomic: invalid input returns
`dns_failed` and leaves the previous configuration and cache intact; success
clears cache/in-flight state while preserving history and counters, and
returns `{configured, policy, strict, legacy_servers, doh_endpoints?,
dot_endpoints?, egress_adapter?}`.

`dns.testResolve` accepts `{domain, record_type?, timeout_ms?}` and resolves
through the same resolver binding as the TUN DNS listener, including the
configured policy, upstreams, domain rules, per-rule address-family policy and
DNS egress adapter. `record_type` accepts `A`, `AAAA`, `TXT`, `SVCB` and
`HTTPS`; the non-address types are passed through from the upstream resolver
and report their raw wire answers on the TUN DNS listener without exposing
binary RDATA in the JSON result. An omitted `record_type` probes A and falls
back to AAAA as before; strict family rules only block the disallowed address
family and still return a successful empty answer with `blocked: true`. Resolution failures are returned in-band with
`success: false` and still appear in `dns.records`; the result reports policy,
adapter, transport, server, latency, cache state, history record attribution,
and the additive `matched_rule`, `address_family` (`auto` when unmatched) and
`blocked` fields. `dns.records` entries carry the same additive fields. A
stopped engine returns `invalid_state`.

`dns.records` accepts an additive optional params object for server-side
filtering and pagination: `{limit?, offset?, query?, record_type?, outcome?}`
(`max` is accepted as a legacy alias for `limit`; omitted/non-positive limit
requesting no limit keeps the legacy full-list behavior, bounded to the latest
300 retained records). `limit` is capped at 300 and `offset` is 0-based over the
newest-first filtered list. `query` is a trimmed, case-insensitive domain
substring (max 256 bytes); `record_type` is `all`/`a`/`aaaa`/`other`;
`outcome` is `all`/`success`/`cached`/`failed`. Negative or unknown filter
values return `invalid_params`. The result keeps `records` and adds `total`
(all retained records), `filtered_total` (matching records), `offset`, and the
effective `limit` (`0` when unbounded), so clients can page without receiving
every record.

Per-domain DNS rules accept an optional `address_family` of `auto` (default and
the canonical value for missing/empty input), `ipv4`, `ipv6`, `prefer_ipv4` or
`prefer_ipv6`. `ipv4`/`ipv6` are strict: the other family is blocked before
Hosts, cache and upstreams, forced for engine-internal dials, and reported with
`blocked: true`, transport `rule` and the matched rule name. `prefer_*` never
blocks a family; engine-internal connections try the preferred family first
and fall back when it is unavailable, empty or fails, subject to adapter
capability, health and NAT64. External applications and the system/browser stub
resolver may still query or use either family; engine rules cannot guarantee
query order outside the engine. A blank upstream is valid only when
`address_family` is not `auto` and means "use the configured global DNS
upstreams". Matching follows the domain rules' most-specific-first precedence;
`auto` keeps the existing global DNS policy.

`engine.start.dns.rewrites` accepts an additive list of
`{pattern, targets, enabled}` DNS rewrite / automatic Hosts rules. `pattern` is
an exact domain (`example.com`) or wildcard subdomain pattern
(`*.example.com`, with `.example.com` canonicalized to `*.example.com`);
global `*`, partial-label wildcards and regex are rejected. `targets` is one or
more usable unicast IPv4/IPv6 literals; `enabled` defaults to true when omitted
and is always serialized. The engine resolver validates and canonicalizes the
rules, then matches the single most-specific enabled rule: exact rules before
wildcard rules, longer wildcard suffixes before shorter ones, and equal-length
wildcards in add order. A matched rule is authoritative: A returns its IPv4
targets, AAAA returns its IPv6 targets, and a missing allowed-family target
returns a successful empty/NODATA answer rather than falling through. Hits are
recorded in `dns.records` and `dns.testResolve` with transport `hosts`, server
`hosts`, provider `Hosts`, `rewrite_rule`, `rewrite_mode` (`exact`/`wildcard`)
and `rewrite_targets` (the rule's full canonical target list), without caching.
Policy `system` keeps native/system DNS semantics and never applies rewrites;
TUN `system` bypasses the engine listener. Strict domain-rule `ipv4`/`ipv6`
blocking runs before rewrites, so a rewrite cannot bypass the family block and
only targets from the allowed family are returned.

`engine.start.dns.hosts` (legacy exact `{domain, ip}` mappings) remains accepted
and is merged as enabled exact rules; an explicit exact rewrite rule for the
same domain is authoritative. Desktop `AppSettings` persists the canonical
`dns_rewrites` list (always present, `[]` when empty) and keeps `dns_hosts` as a
derived projection of enabled exact rules. Settings without a `dns_rewrites`
key migrate legacy `dns_hosts` on load without losing mappings. Legacy
`dns_hosts` writes replace enabled exact rules while preserving wildcard and
disabled rules; when both fields are sent, canonical `dns_rewrites` wins.
DNS rewrite changes are baked into the TUN configuration, so the desktop
reports `restartRequired` with `restartReason` `dns_rewrites_changed` (after
`dns_domain_rules_changed` and before general rule/outbound changes) and
requires a TUN restart to apply. Non-`system` TUN configurations route matched
rewrite names to the engine DNS listener (including in FakeIP mode, before the
FakeIP catch-all) so matched names receive real rewrite targets or NODATA;
`system` policy validates rules but never applies them.

`dns.cacheEntries` accepts an optional `{max}` (bounded to the resolver limit,
default 500) and returns `{entries, total, sampled_at}` where each entry carries
`id`, `domain`, `record_type`, `address`/`addresses`, `adapter`, `policy`,
`transport`, `provider`, `server`, `doh_path`, `expires_at` and `ttl_seconds`.
`dns.deleteCacheEntry` accepts `{id}` from that snapshot and removes just that
resolver cache entry, returning `{deleted}` (idempotent when already gone).
Both require a running engine and return `invalid_state` when stopped.

The additive `engine.start.dns.dot_servers` field accepts up to 16
`tls://hostname[:port]` URLs. Policy `dot` requires at least one URL and uses
certificate-verified DNS over TLS, defaulting to port 853, without plaintext
fallback or compatibility restarts. Resolver-hostname bootstrap uses
source-bound traditional DNS; NAT64 discovery retains network DNS.
`dns.status` adds `dot_endpoints`,
`dot_successes`, and `dot_failures`; successful `dns.resolve` results report
transport `dot` and `server` as `hostname@IP:port` (IPv6 IPs are bracketed).

### Optional local loopback DoH

`engine.start.local_doh` is an additive optional object
`{listen_host?, port, path?, cert_file, key_file}`. `listen_host` is accepted
only as `127.0.0.1` (the only supported listener host; omitting it defaults to
`127.0.0.1`), `path` defaults to `/dns-query`, and `port` `0` requests an
ephemeral port. The engine serves HTTPS DoH (TLS 1.2+, ALPN `http/1.1`) with
`GET` (`?dns=`) and `POST` (`application/dns-message`) through the same
resolver/policy as `dns.testResolve` and the TUN DNS listener, including
domain rules, rewrites, Hosts, records, cache and egress binding. Concurrency
is bounded (64 in-flight requests; excess requests get `503`), requests have
a 10-second timeout and the DNS message size limit is enforced, and body
size/read limits apply. On success `engine.start` adds
`endpoints.local_doh: "https://127.0.0.1:<bound-port>/dns-query"` (omitted
when local DoH is disabled). `engine.stop`, startup rollback and failures
gracefully close the listener, release the port and clean up resources. The
engine does not generate certificates or write Chrome policies; the desktop
owns the local CA/leaf files, TLS health verification and current-user Chrome
policy lifecycle (registry access is routed through the privileged Core
Service as described below).

While the engine is running, `local_doh.configure` (advertised in
`engine.hello.capabilities`) accepts
`{enabled, listen_host?, port?, path?, cert_file?, key_file?}` and returns
`{endpoint?}`. Disabling closes the listener; enabling with the same endpoint
and new `cert_file`/`key_file` atomically reloads the TLS certificate for new
handshakes without dropping the listener; a port change binds the new listener
before closing the old one, so a bind failure leaves the previous endpoint
intact and returns an error. The call requires a running engine (`invalid_state`
when stopped). See [browser-doh.md](../../docs/browser-doh.md).

### Privileged legacy Chrome policy cleanup

`chrome_policy.manage` (advertised in `engine.hello.capabilities`) is only
served by an elevated Core Service session whose authenticated pipe client has
a valid user SID. Plain stdio cores and non-elevated sessions reject it with
`security_policy_rejected` / `elevation_required`; the client SID is read from
the connected desktop process token and is never trusted from request fields.
The request has the strict shape
`{operation, scope?, name?, value?, target_sid?}`:

- `operation`: `list`, `delete` or `user_hive_exists`. There is no write
  operation; `set` is rejected with `invalid_params`.
- `scope`: `user` (default for `user_hive_exists`), `machine` or
  `machine_wow6432`. User operations target `HKU\<caller SID>\Software\Policies\Google\Chrome`
  (never the service account's HKCU and never another user's hive). Every
  user-scope operation (`list`, `delete`, `user_hive_exists`) uses the
  authenticated caller SID; an optional `target_sid` is accepted only when it
  canonically equals that caller SID, and any other valid SID is rejected with
  `security_policy_rejected`. `user_hive_exists` reports `{exists}` for the
  caller's hive. Machine scopes are read-only and reject `target_sid`.
- `list` filters related `DnsOverHttps*` / `CACertificates*` values and returns
  `{values:[{name,data,is_string}]}`; non-string values are reported with empty
  `data` and `is_string:false` and are never coerced. `delete` accepts only
  related names and never writes.
- SID validation uses Windows' SID conversion API and canonical round-trip;
  local/domain account SIDs (`S-1-5-21-...`) and Microsoft Entra ID SIDs
  (`S-1-12-...`) are accepted, while malformed, non-canonical, path-like or
  non-user SIDs are rejected.
- Errors use `invalid_params`, `security_policy_rejected` or
  `chrome_policy_failed` with human-readable Chinese messages. `set`/`delete`
  on machine scopes, cross-user targets and arbitrary roots/paths/SIDs/names are
  rejected. The desktop uses this method only to read and delete legacy
  LinkPilot-owned Chrome policy values left by v0.1.18/v0.1.19; the elevated
  uninstall helper uses its own elevated direct registry access for a recorded
  owner hive. The service itself does not implement ownership policy beyond the
  narrow operation/value/scope authorization above.

### Live aggregation scheduling

`engine.scheduling` accepts `{weighted: boolean, adapters: Adapter[]}` while the
engine is running. The complete pool must contain 1–64 distinct valid adapters,
each with a weight of 1–100. The result is the previous scheduling configuration,
which the desktop can submit to roll back a failed settings save. Retrying sets
the same pool but returns the configuration immediately preceding that attempt.
Listeners, TUN, established TCP connections and UDP flows are retained. New
aggregation flows use the new pool; explicit NIC channels retain their bindings.
A NIC can join the pool even if it was not selected at startup. This does not
create new explicit NIC routing channels or change the TUN IPv6/DNS topology.
Clients must check the `engine.scheduling` capability before live updates.

### Live domain quarantine updates

`domain_quarantine.update` accepts `{expiry?: boolean, clear?: boolean,
remove?: [{adapter, domain}]}` and returns `{applied: boolean}`, which is false
when no engine has been started. Every `remove` item needs an adapter and a
domain. All fields apply to the current run only and are safe to retry.

`expiry` switches the automatic-expiry policy without a restart. Disabling it
makes confirmed quarantines permanent; enabling it limits them to the normal
30-minute lifetime from that moment. While expiry is disabled, a successful
connection no longer ends a confirmed quarantine, so it lasts until `remove` or
`clear`. `engine.telemetry` reports the current policy as
`domain_isolation_expiry`. Clients must check the `domain_quarantine.update`
capability before live updates.

### Read-only TUN inspection and stale-state recovery

`tun.inspect` (advertised in `engine.hello.capabilities`) is a read-only
request with no parameters. Like `engine.hotspot.inspect`, it is treated as a
slow read-only request and answered asynchronously out of order so Windows
adapter/device/route enumeration cannot stall other requests. It returns
`{supported, owned, adapters, devices, routes, active_route_count,
persistent_route_count, has_default_route}` where every listed item is selected
by the same strict ownership logic used by stale TUN cleanup (real PnP identity,
including legacy `sing-tun Tunnel` / `LinkPilot-Tun`). Unrelated VPN or Wintun
adapters and routes are never included. On non-Windows platforms it returns
`{supported:false}` with empty arrays. Inventory failures return
`tun_inspection_failed` with `{message}`.

`tun.recover` (advertised in the same capability list) removes stale
LinkPilot TUN state through the existing strict cleanup/recovery path and then
performs a verification inspection. It requires an elevated Core
(`elevation_required` otherwise), takes no parameters, and returns
`{recovered:true, inspection}`. It refuses with `engine_running` unless the
engine is `stopped` or `failed` and the proxy is not running, and with
`tun_running` unless the TUN session is stopped. A cleanup failure returns
`tun_recovery_failed`; a failure of the post-cleanup verification inspection
returns `tun_inspection_failed`; both carry `{message}`. See
[network self-check and stale-state repair](../../docs/network-diagnostics.md)
for the desktop `network.diagnose` / `network.repair` IPC methods and repair
invariants.
