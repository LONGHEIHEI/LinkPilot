# CPUI DNS features: cache clear, Redir-Host and domain-specific DNS

This note covers the CPUI dedicated DNS page integration (moved out of
Settings) layered on top of the
backend commits `45d9fac` (DNS cache clear), `ab85d2e` (Redir-Host DNS mode) and
`e49e800` (domain-specific DNS). The page lives at `Page::Dns` / `LINKPILOT_UI_PAGE=dns`
in the sidebar Network & Tools group; Settings no longer contains DNS controls.

## Dedicated DNS page

- **Proxy DNS mode** — compact select (`FakeIP` / `Redir-Host (real IP)`) in
  the Resolution & upstreams group. The tooltip explains the difference and
  that TUN must restart for a change to take effect. Saved through the normal
  settings draft and dirty-field path (`dns_mode`).
- **Domain-specific DNS** — inside the same flat DNS grouping surface:
  - existing rules show `domain → server` rows with a compact icon-only delete
    button (tooltip + text label for accessibility);
  - add row: domain/suffix input, DNS server input, and an `Add` button in one
    wrapping row;
  - client-side validation mirrors the backend: ASCII/punycode labels (IDNA
    input is rejected rather than converted locally), exact/subdomain/suffix
    forms, IP literals only, UDP/TCP/DoT/DoH-IP canonicalization, max 64 rules;
  - later duplicates replace the server in the first slot, rules sort most
    specific first, ties keep input order;
  - `dns_domain_rules` is part of the settings draft, dirty-field detection and
    `SETTINGS_FIELDS` merge/copy logic, so Save/Discard/Reload behave like other
    settings;
  - long explanations (match order, mode differences, restart requirement) live
    in an `info_tip`, keeping the surface compact.
- **DNS cache** — compact row at the bottom of the DNS group with a
  `Clear DNS cache` button (busy/spinner while the RPC runs). Details live in an
  `info_tip`. Success shows one short status line (memory entries cleared,
  persistent cache deleted, or deferred until TUN stops); failures show the
  error below the row. Invokes `dns.clearCache` via `OpTag::DnsClearCache`;
  state resets on disconnect.

## DNS page groups

The dedicated DNS page keeps three flat single-layer groups (no nested cards):
Resolution & upstreams (mode, policy, default/upstream servers, egress),
Domain-specific DNS (rule list + add row, validated/deduped/sorted as before),
and DNS cache (clear button, status/error line). Save/Reload/Discard in the
page header operate on the shared settings draft with the same dirty-field and
confirmation flow as Settings.

## Validation and tests

- `cargo fmt --check`, `cargo check -p linkpilot-ui`, and
  `cargo test -p linkpilot-ui` (81 UI tests; DNS page key/nav, control placement
  and cache state tests included) pass.
- Unit tests cover DNS mode/domain-rule validation, normalization, dedupe
  and ordering, canonical server forms, max-rule limit, dirty-field/copy
  behavior, DNS page vs Settings control placement, cache result copy in both
  languages, and DNS cache result/error/reset state handling.

## Not yet verified

- Visual screenshot matrix (including the 940×620 settings layout with sample
  rules) and resource measurements were not rerun in this pass.
- Real TUN DNS behavior for Redir-Host/FakeIP and domain rules, real upstream
  UDP/DoT/DoH queries, and Windows system DNS effects remain unverified on the
  cloud RDP host; they need local desktop acceptance.
