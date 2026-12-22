# CPUI DNS features: custom Hosts, cache inspection, history export, Redir-Host and domain-specific DNS

This note covers the CPUI dedicated DNS page integration (moved out of
Settings) layered on top of the
backend commits `45d9fac` (DNS cache clear), `ab85d2e` (Redir-Host DNS mode) and
`e49e800` (domain-specific DNS), plus the DNS custom Hosts, cache inspection and
history export follow-up. The page lives at `Page::Dns` / `LINKPILOT_UI_PAGE=dns`
in the sidebar Network & Tools group; Settings no longer contains DNS controls.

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
- **Custom Hosts (`hosts`)** — domain → IPv4/IPv6 mappings inside the DNS page:
  - multiple mappings per domain are allowed; add/delete rows with domain and IP
    validation, dedupe, conflict hints and persistence through the shared
    settings draft (`settings.update`);
  - engine resolver checks Hosts before cache/inflight/upstream for every policy
    except explicit `system`; matching family only (A→IPv4, AAAA→IPv6); Hosts
    answers are uncached, returned with `Transport:"hosts"`, `Server:"hosts"`,
    `Provider:"Hosts"`, and recorded in history with `Cached:false` and source
    `Hosts` without being counted as remote cache hits;
  - `off`/`system` semantic rules are preserved; TUN/loopback DNS reuse the same
    engine resolver path.
- **DNS cache inspection and clear** — compact row at the bottom of the DNS
  group with a `Clear DNS cache` button (busy/spinner while the RPC runs),
  `View cache` (opens a compact dialog listing bounded entries with expiry/TTL
  and per-entry delete) and clear-all behavior. Details live in an `info_tip`.
  Success shows one short status line (memory entries cleared, persistent cache
  deleted, or deferred until TUN stops); failures show the error below the row.
  Invokes `dns.clearCache`, `dns.cacheEntries` and `dns.deleteCacheEntry` via
  `OpTag` handlers; state resets on disconnect. Cache entry IDs are the first
  16 bytes of the SHA-256 over cache-key fields as hex (16-byte IDs), expired
  entries are pruned before listing/deleting, and the snapshot default limit is
  500 (max 1000).
- **DNS history filters and export** — lookup records can be filtered by domain
  substring, record type (All/A/AAAA/Other) and success/cache-hit state, with a
  friendly no-match state. Export writes the filtered or full list as JSON or
  CSV through a validated absolute path with a timestamped default filename,
  bounded to 300 records. JSON format is
  `{format:"linkpilot-dns-records", exported_at, count, records}`; CSV has 15
  columns. Success/failure toasts are bilingual and reuse the diagnostics export
  pattern.

## DNS page groups

The dedicated DNS page keeps flat single-layer groups (no nested cards):
Resolution & upstreams (mode, policy, default/upstream servers, egress),
Domain-specific DNS (rule list + add row, validated/deduped/sorted as before),
Custom Hosts (mapping rows + add row), DNS cache (view/clear actions,
status/error line), and DNS lookup history (filters, export, records). Save/
Reload/Discard in the page header operate on the shared settings draft with the
same dirty-field and confirmation flow as Settings.

## Validation and tests

- `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets
  --offline --locked -- -D warnings`, and `cargo test -p linkpilot-ui --offline
  --locked` pass (150 UI tests at the last full UI run).
- Go targeted tests cover Hosts validation/normalization/precedence, per-rule
  address-family normalization/strict blocking/preference/TUN configuration,
  cache snapshot/delete, history export JSON/CSV and headless RPC
  handlers/validation; IPC client/mock tests cover domain-rule `address_family`
  defaults/round-trips, records/testResolve `matched_rule`/`address_family`/
  `blocked`, cache entries, delete and export round-trips and input validation.
- Unit tests cover DNS mode/domain-rule validation, normalization, dedupe,
  ordering, per-rule address-family selection/reset/help, canonical server forms,
  max-rule limit, dirty-field/copy behavior (including address family), custom
  Hosts UI validation/dedupe/conflict hints, DNS page vs Settings control
  placement, records/testResolve attribution and blocked display in both
  languages, cache result copy, cache snapshot/delete state, history
  filters/export, and DNS cache result/error/reset state handling.

## Not yet verified

- Visual screenshot matrix (including the 940×620 settings layout with sample
  rules/hosts) and resource measurements were not rerun in the DNS follow-up.
- Real TUN DNS behavior for Redir-Host/FakeIP, per-domain address-family strict
  blocking/preference (including FakeIP resolve strategy and TUN DNS hijack),
  custom Hosts under TUN/loopback hijack, real upstream UDP/DoT/DoH queries, and
  Windows system DNS effects remain unverified on the cloud RDP host; they need
  local desktop acceptance. Engine-internal address-family selection, resolver
  blocking/records and proxy dialing were verified by unit tests only; real TUN
  and system/browser address-family selection are explicitly not guaranteed.
