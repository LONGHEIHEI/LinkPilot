# CPUI DNS features: DNS rewrites, cache inspection, history export, Redir-Host and domain-specific DNS

This note covers the CPUI dedicated DNS page integration (moved out of
Settings) layered on top of the
backend commits `45d9fac` (DNS cache clear), `ab85d2e` (Redir-Host DNS mode) and
`e49e800` (domain-specific DNS), plus the DNS custom Hosts, cache inspection,
history export and DNS rewrite/automatic Hosts follow-ups. The page lives at
`Page::Dns` / `LINKPILOT_UI_PAGE=dns` in the ungrouped sidebar (label
`域名解析` / `DNS Resolver`); Settings no longer contains DNS controls.

## Dedicated DNS page

- **Proxy DNS mode** — compact select (`FakeIP` / `Redir-Host (real IP)`) in
  the Resolution & upstreams group. The tooltip explains the difference and
  that TUN must restart for a change to take effect. Saved through the normal
  settings draft and dirty-field path (`dns_mode`).
- **Domain-specific DNS** — inside the same flat DNS grouping surface:
  - existing rules show `domain → server` rows (or a localized "Default
    upstream" label when the upstream is blank) with a compact per-rule
    address-family select (`Auto`, `IPv4 only`, `IPv6 only`, `Prefer IPv4`,
    `Prefer IPv6`), help tooltip, and a compact icon-only delete button
    (tooltip + text label for accessibility);
  - add row: domain/suffix input, DNS server input (optional for non-Auto
    families), address-family select defaulting to `Auto`, and an `Add` button
    in one wrapping row; the selector resets to `Auto` after a successful add
    or reload/discard;
  - client-side validation mirrors the backend: ASCII/punycode labels (IDNA
    input is rejected rather than converted locally), exact/subdomain/suffix
    forms, IP literals only, UDP/TCP/DoT/DoH-IP canonicalization, max 64 rules,
    address family normalized to `auto` when blank or `auto` (unknown values
    rejected), blank upstream rejected only for `Auto`, and duplicate rules
    replace both server and address family in the first slot;
  - rules sort most specific first, ties keep input order; matching semantics
    and the address-family behavior are explained in the tooltip/detail:
    strict families block the other family, preference applies to
    engine-internal connections, while external apps and system/browser query
    order are not guaranteed;
  - `dns_domain_rules` is part of the settings draft, dirty-field detection and
    `SETTINGS_FIELDS` merge/copy logic, so Save/Discard/Reload behave like other
    settings; canonical comparison includes `address_family`;
  - DNS records and `dns.testResolve` results show the matched rule, address
    family and blocked state (blocked records use a warning tag and localized
    "Blocked by policy" status; details include matched rule/address
    family/blocked);
  - long explanations (match order, mode differences, restart requirement) live
    in an `info_tip`, keeping the surface compact.
- **DNS rewrites / automatic Hosts (`dns_rewrites`)** — flat rule list inside
  the DNS page:
  - each saved rule is one compact row: enabled switch, domain pattern editor,
    mode chip (`Exact` / `Wildcard subdomains`), target chips with a per-target
    remove button, an inline per-rule add-target input/button and a delete
    button (all icon-only buttons carry tooltips and accessible names). Rules
    keep their order, and the add-rule form accepts a pattern plus multiple
    comma/semicolon/whitespace-separated IPv4/IPv6 targets;
  - patterns: exact `example.com` matches only itself; `*.example.com` (and its
    alias `.example.com`) matches subdomains at any depth but not the apex;
    global `*`, partial-label wildcards, IP literals, regex/invalid labels and
    >512 rules are rejected with bilingual inline errors. Targets must be
    usable unicast IPv4/IPv6 literals; empty, invalid, non-unicast and duplicate
    targets in one rule, and duplicate canonical patterns, are rejected;
  - priority and matching: exact rules before wildcards, longer wildcard suffix
    before shorter, equal-length wildcards keep add order; only the single
    most-specific enabled matching rule's full target list applies. A returns
    its IPv4 targets, AAAA its IPv6 targets; a matched rule with no target in
    the requested family returns successful NODATA and never falls through to
    cache or upstream. Hits are uncached and recorded/displayed with source
    `Hosts`/`hosts`, `rewrite_rule`, `rewrite_mode`, `rewrite_targets` and a
    `No data (NODATA)` status when empty;
  - context and help tooltips explain the wildcard/priority rules, that strict
    per-domain `ipv4`/`ipv6` policies block the other family before rewrites,
    that the `system` DNS policy bypasses engine resolution and never applies
    rewrites, and that changes hot-reload in Redir-Host mode while FakeIP needs
    a TUN restart;
  - legacy `dns_hosts` exact mappings stay valid: on load without a
    `dns_rewrites` key the desktop migrates them into enabled exact rules; the
    UI also falls back to converting legacy `draft.dns_hosts` when
    `draft.dns_rewrites` is empty. Edits always write canonical `dns_rewrites`
    and keep `dns_hosts` as the derived projection of enabled exact rules;
    legacy `dns_hosts` updates preserve wildcard/disabled rules, and canonical
    `dns_rewrites` wins when both are supplied;
  - `dns_rewrites` is part of the settings draft, dirty-field detection,
    canonical comparison (pattern case/trailing dot, sorted targets, enabled
    state) and `SETTINGS_FIELDS` merge/copy, so Save/Discard/Reload behave like
    other settings;
  - engine resolver checks the matched rewrite before cache/inflight/upstream
    for every policy except explicit `system` (including proxy-internal
    lookups, `dns.testResolve` and the TUN loopback DNS listener). TUN
    configuration routes enabled rewrite patterns to the engine listener before
    the FakeIP catch-all so matched names get real targets/NODATA in both
    Redir-Host and FakeIP modes; non-`system` TUN without the engine listener
    rejects rewrite rules, while `system` validates rules but emits none.
    Manifest `dns_rewrites_hash` tracks enabled canonical rules and, in FakeIP
    mode, changes surface `restartReason="dns_rewrites_changed"` after
    `dns_domain_rules_changed`; Redir-Host edits hot-reload instead.
- **Pending DNS restart notice** — while TUN is running (`running`/`degraded`,
  mode `tun`) and the backend reports `restartRequired` with a restart-only DNS
  reason (`dns_mode_changed`, `dns_policy_changed`, `dns_egress_changed`,
  FakeIP `dns_domain_rules_changed`/`dns_rewrites_changed`, or
  `enable_fakeip`), the DNS page shows a persistent bilingual warning notice
  above the tabs with a `Restart TUN` outline button. The button carries a
  tooltip and accessible name, shows the restart busy spinner, and is disabled
  while the engine is busy or disconnected. `settings.update` now returns
  additive `hot_applied`, `restart_required`, optional `restart_reason`, and
  always-present `applied_fields`; the UI trusts this metadata instead of
  guessing from field names. Hot-applied DNS saves show a bilingual success
  toast (“DNS 设置已生效” / “DNS settings applied”), restart-required saves show
  the warning toast and refresh rule-set metadata, and normal saves keep the
  standard saved toast. Engine start/stop/restart replies sync routing
  phase/mode, refresh rule-set metadata, and clear the notice after restart.
- **Test DNS resolution dialog** — a compact `Test DNS` header action opens a
  modal dialog with the domain input (default `example.com`, monospace,
  clearable, autofocused, Enter submits), a loading-disabled `Test resolution`
  button, the same result view (rule/family/block/source/latency/cache/history),
  inline validation/engine errors and concise help. Closing via Close, Escape
  or the scrim preserves the last input and result and does not cancel the
  in-flight reply; reopening restores it. The page no longer renders the inline
  test section.
- **DNS cache inspection and clear** — `Clear DNS cache` (busy/spinner while the
  RPC runs) and `View cache` actions live in the DNS page header so they stay
  visible across tabs. `View cache` opens the shared wide modal, 820 px centered
  and capped to the window margins, with header count/refresh, domain search, a
  scrollable list up to 500 px tall that shrinks on the compact 940×620 layout,
  fixed source/TTL columns and per-entry delete; truncated values carry
  tooltips. Cache details and errors appear in the dialog and status toasts.
  Success shows one short status line (memory entries cleared, persistent cache
  deleted, or deferred until TUN stops); failures show the error below the row.
  Invokes `dns.clearCache`, `dns.cacheEntries` and `dns.deleteCacheEntry` via
  `OpTag` handlers; state resets on disconnect. Cache entry IDs are the first
  16 bytes of the SHA-256 over cache-key fields as hex (16-byte IDs), expired
  entries are pruned before listing/deleting, and the snapshot default limit is
  500 (max 1000).
- **DNS observability (`dns.status`)** — the headless backend exposes
  `dns.status` (whitelisted in handshake) as the CPUI observability source. It
  reuses the engine `dns.status` RPC and wraps its complete resolver status in
  the existing snapshot style (`phase`/`mode`/`sampled_at`):
  `{phase, mode, sampled_at, status, local_doh?}`. `mode` mirrors the saved
  engine mode and `sampled_at` is RFC3339. `local_doh` is an additive optional
  snapshot-level block present when local DoH is enabled or has an error/state:
  `{enabled, running, port, url?, policy_applied, error?}` (`url` is
  `https://127.0.0.1:<port>/dns-query` while running). It is intentionally
  separate from `status` so the engine resolver status keeps its exact field
  contract. While the engine is running, `status` preserves all
  engine fields: `policy`, `strict`, `legacy_servers`, `doh_endpoints`,
  `dot_endpoints`, `cache_entries`, `inflight`, `queries`, `cache_hits`,
  `doh_successes`, `doh_failures`, `dot_successes`, `dot_failures`,
  `legacy_successes`, `legacy_failures` and `automatic_fallbacks` (missing
  endpoint/server lists are returned as empty arrays). Example:
  `{"phase":"running","mode":"proxy","sampled_at":"2026-12-24T01:02:03Z","status":{"policy":"auto","strict":false,"legacy_servers":["223.5.5.5"],"doh_endpoints":[],"dot_endpoints":[],"cache_entries":7,"inflight":2,"queries":100,"cache_hits":40,"doh_successes":50,"doh_failures":5,"dot_successes":30,"dot_failures":3,"legacy_successes":8,"legacy_failures":4,"automatic_fallbacks":6},"local_doh":{"enabled":true,"running":true,"port":20853,"url":"https://127.0.0.1:20853/dns-query","policy_applied":true}}`.
  When the engine is stopped or transitioning, the call succeeds with
  `{"phase":"stopped","mode":"proxy","sampled_at":"...","status":null}`
  (engine transition phases such as `starting`/`stopping` are surfaced
  directly). An unavailable Core follows the existing DNS RPC error contract
  (`service_error`, path-redacted) rather than crashing. The RPC is read-only
  and does not change proxy/TUN/DNS state.
- **DNS history filters, pagination and export** — lookup records can be
  filtered by domain substring, record type (All/A/AAAA/Other) and
  success/cache-hit state, with a friendly no-match state. `dns.records` accepts
  additive filtering/pagination params (`limit`, `offset`, `query`,
  `record_type`, `outcome`; `max` remains the legacy limit alias) and returns
  the `records` window plus `total`, `filtered_total`, `offset` and effective
  `limit`; omitted/non-positive limits keep the legacy all-retained behavior
  (bounded to 300). The History tab requests 20 records per page from the
  backend, shows the filtered range and page count, and uses the shared CPUI
  pagination control (prev/next, numbered pages, first/last) so the page stays
  compact; changing the domain/type/outcome filter resets to page 1, manual
  refresh/clear resets to page 1, live polling preserves the current page, and
  stale replies or a shrunken filtered range are discarded/reloaded with the
  clamped page. Export uses the same shared wide modal width and writes the
  filtered or full list as JSON or CSV through a validated absolute path with a
  timestamped default filename, bounded to 300 records. With server pagination
  the export action fetches the full filtered/all window before writing (while
  legacy snapshots keep their synchronous sample export path). JSON format is
  `{format:"linkpilot-dns-records", exported_at, count, records}`; CSV has 18
  columns (including `rewrite_rule`, `rewrite_mode`, `rewrite_targets`).
  Success/failure toasts are bilingual and reuse the diagnostics export pattern.

## DNS page groups

The dedicated DNS page uses the routing page's horizontal line tab pattern
(`ui.tabs(...).line()`) directly below the header and renders only the active
tab. Each tab keeps flat single-layer groups (no nested cards):

- **General** (default): DNS takeover overview, Resolution & upstreams (mode,
  policy, default/upstream servers, egress mode/adapter) and Chrome local DoH
  (opt-in switch, port 1-65534 default 20853, consent/risk dialog on first
  enable, live status/URL and inline policy-conflict errors).
- **Domain rules**: Domain-specific DNS rule list and add row, validated,
  deduped, sorted and address-family-aware as before.
- **Rewrites**: DNS Rewrites / Automatic Hosts compact rule rows and
  multi-target add row.
- **History**: DNS lookup history filters, export and records.

The active tab lives in `dns_ui.active_tab`, survives snapshot refreshes and
resets with backend state. Switching tabs preserves all unsaved per-group
drafts and editor inputs (basic config, domain rules/address family, rewrite
rules/target inputs, history filters). Header Save/Reload/Discard/Test DNS/
View cache/Clear DNS cache stay visible across tabs and dialogs remain shared
modals. Save/Reload/Discard operate on the whole shared settings draft with the
same dirty-field and confirmation flow as Settings; validation covers every
group, and saving with an error in a hidden tab switches to that tab and shows
the error toast instead of failing silently.

## Browser Secure DNS guidance and Chrome local DoH

Chrome may fail to open some sites (for example `linux.do`) when its own
Secure DNS is off: Chrome then uses the Windows system resolver, which only
returns A/AAAA and never exposes the HTTPS RR/ECH that LinkPilot's engine
already passes through. The General tab of the DNS page includes a restrained
"Sites fail to open in your browser?" / “浏览器无法访问部分站点？” help entry
with a tooltip explaining how to enable Chrome Secure DNS (Settings → Privacy
and security → Security → Use secure DNS → Custom) and its boundaries: the
browser's own Secure DNS must be enabled, and direct browser DoH bypasses
LinkPilot domain rules, rewrites, hosts, query records, cache and egress
adapter binding.

The same tab also provides an opt-in **Chrome local DoH** section (default
off): “让 LinkPilot 接管 Chrome DNS（本地 DoH）” / “Let LinkPilot handle Chrome
DNS (local DoH)”, port `local_doh_port` (default `20853`, valid 1-65534 and
distinct from SOCKS5/HTTP ports), a first-enable consent/risk dialog, status
(URL `https://127.0.0.1:<port>/dns-query`, running/policy-applied/waiting),
and inline policy-conflict errors. `local_doh_enabled` and `local_doh_port`
are persisted settings fields; changing the port while the engine is running
hot-rebinds the listener via `local_doh.configure` and updates the policy to
the actual port (a bind failure rolls settings back and preserves the old
endpoint/policy), while disabling first cleans the LinkPilot-owned policy
through the privileged service, then closes the listener and removes the
persistent certificate chain (a policy-cleanup failure keeps the listener,
certificate files and ownership state for retry). The backend owns the loopback
HTTPS endpoint wiring, per-install local CA/leaf files (never the Windows
certificate store) with periodic renewal/rotation hot-reloading the running
listener, regenerating/repairing missing or unreadable persisted certificates,
and rolling back to the previous chain if a root-policy update fails so the
engine certificate and Chrome policy stay consistent (without a valid snapshot,
a post-configure failure disables the listener and removes owned policy
instead), health check before policy application, current-user Chrome policy
values with `CACertificatesWithConstraints` written via the authenticated
privileged `LinkPilotCore` service IPC (`chrome_policy.manage`) to
`HKU\<user SID>\Software\Policies\Google\Chrome` (caller SID from the
authenticated process token and enforced as the only user target, so `target_sid`
must equal the caller and cross-user requests are rejected; Entra ID
`S-1-12-...` SIDs supported via Windows SID validation; restricted value
names/types; no arbitrary path/SID/generic registry RPC; no UAC prompt; machine
scopes read-only), per-value ownership (pre-existing matching
values are compatible but never owned/deleted), case-insensitive value-name
matching, conflict detection against user and machine-wide
`HKLM\Software\Policies\Google\Chrome` (including WOW6432Node) policies, and
cleanup on disable/stop/exit/startup/uninstall scoped to owned values and the
recorded `OwnerSID` (retaining state if the owner hive is unavailable).
Persistent certificate files are kept across normal stop/restart while the
feature stays enabled and removed on disable, failed initial activation,
disabled startup recovery and uninstall; stop/activation policy cleanup is
ordered before stopping the listener so a cleanup failure aborts the stop and
never leaves Chrome pointing at a dead endpoint. The
uninstall helper detects the invoking interactive user when elevated (with
optional `--data-dir`/`--owner-sid`), restricts any cross-user ownership/ACL
takeover before deletion to the LinkPilot local_doh certificate directory,
verifies policy cleanup before removing generated certificates, logs a warning
and still exits 0 if only certificate removal fails after verified policy
cleanup (leaving harmless untrusted residual files), returns nonzero on policy
cleanup failure, and is surfaced by the NSIS uninstaller as error level `80`
plus a warning. Chrome 132+ is required. See
[browser-doh.md](browser-doh.md) for the full explanation, caveats and cleanup
rules.

## Validation and tests

- `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets
  --offline -- -D warnings`, and `cargo test -p linkpilot-ui --offline
  --bin linkpilot-ui` pass (173 UI tests at the last full UI run).
- Go targeted tests cover DNS rewrite validation/normalization, exact/wildcard
  matching and priority, multi-target family filtering, NODATA, uncached
  history attribution, legacy Hosts merge/migration, per-rule address-family
  normalization/strict blocking/preference, TUN rewrite rule generation
  (Redir-Host/FakeIP, `system` bypass, non-system listener requirement),
  manifest hash/restart reason, settings persistence/projection, cache
  snapshot/delete, history export JSON/CSV and headless RPC
  handlers/validation; IPC client/mock tests cover rewrite rule defaults and
  round-trips, records/testResolve `rewrite_rule`/`rewrite_mode`/
  `rewrite_targets` metadata, cache entries, delete and export round-trips and
  input validation.
- Unit tests cover DNS mode/domain-rule validation, normalization, dedupe,
  ordering, per-rule address-family selection/reset/help, canonical server forms,
  max-rule limit, dirty-field/copy behavior (including address family and
  rewrites), DNS rewrite validation/projection/legacy migration, multi-target
  parsing and duplicate detection, rewrite mode/target/NODATA formatting,
  DNS page vs Settings control placement, DNS line tabs/default tab, per-tab
  content exclusion, cross-tab draft preservation and save-validation tab
  routing, active-tab snapshot persistence, records/testResolve attribution
  and blocked/NODATA display in both languages, cache result copy, cache
  snapshot/delete state, history filters/export, DNS cache result/error/
  reset state handling, backend-metadata-driven hot-applied success and
  restart warning toasts (not field-name heuristics), pending DNS restart
  notice/button rendering and reasons (including `dns_policy_changed`/
  `dns_egress_changed`), Redir-Host hot vs FakeIP restart copy, and the
  `engine.restart` operation plus routing phase/mode sync after engine
  operations.

## Not yet verified

- Visual screenshot matrix (including the 940×620 settings layout with sample
  rules/hosts) and resource measurements were not rerun in the DNS follow-up.
- Real TUN DNS behavior for Redir-Host/FakeIP, per-domain address-family strict
  blocking/preference (including FakeIP resolve strategy and TUN DNS hijack),
  DNS rewrites/automatic Hosts under TUN/loopback hijack and FakeIP
  route-resolution, real upstream UDP/DoT/DoH queries, and Windows system DNS
  effects remain unverified on the cloud RDP host; they need local desktop
  acceptance. Engine-internal address-family selection, resolver
  blocking/rewrite records and proxy dialing were verified by unit tests only;
  real TUN and system/browser address-family selection are explicitly not
  guaranteed.
