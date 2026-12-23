# CPUI parity audit

Reference (historical): the legacy HypoMux Wails frontend (removed in the legacy frontend cleanup) + `desktop/internal/services`.
Scope of this pass: three primary operational pages moved to fresh CPUI parity
renderers in `ui/crates/linkpilot-ui/src/pages_parity.rs`. Style follows the
CPUI desktop shell (flat hairline sections, compact form rows, horizontal
button groups, no nested cards); functionality, validation, IPC calls and data
flow mirror the legacy pages.

## Connections — `page_connections`

Status: parity landed.

| Legacy feature | CPUI status |
| --- | --- |
| Load error banner + retry | done |
| Summary metrics (active / process count / adapters / traffic) | done |
| Filter by process, host, destination, adapter, outbound, protocol | done |
| Outbound filter including built-ins | done |
| Sort by columns (process, host, destination, outbound, adapter, traffic, duration, protocol, start) | done |
| Group by process / adapter, collapsible groups | done |
| Pagination 25 rows/page | done |
| Per-row destination, remote IP, actual egress adapter, policy, traffic, duration | done |
| Row context menu: quick-add routing rule | done |
| Quick-rule preview dialog (duplicate / conflict / invalid states, save) | done |
| Adapter group traffic placeholder (adapter throughput not in model yet) | degraded: 0 B/s placeholder |

## Routing — `page_routing`

Status: parity landed.

| Legacy feature | CPUI status |
| --- | --- |
| Header: reload, status, save | done |
| Manual rules vs rule-set subscription tabs | done |
| TUN-only / restart-required / hot-reload notices | done |
| Match type tabs with counts (left side of the match-order row) | done |
| Match order selector + hint (right side of the same row; wraps below tabs on narrow widths) | done |
| Add rule row (type / value / outbound), Enter submits | done |
| Batch add dialog: textarea, max 2000 values, preview, conflicts/invalid issues, submit | done |
| Running-process picker dialog (search, refresh, multi-select) | done |
| Filter, counts, disable-unavailable, delete selected, import/export | done |
| Select-all + rule table (enable switch, value, outbound, status) | done |
| Delete confirmation, reload confirmation | done |
| Import preview dialog with conflict handling | done |
| Import/export path dialogs with `validate_path` | done |

## Rule Sets — `page_rulesets` / `rule_sets_panel`

Status: parity landed.

| Legacy feature | CPUI status |
| --- | --- |
| Subscriptions panel heading + restart hint | done |
| Notice banner + load error | done |
| Add subscription form (name, URL, outbound, priority validation) | done |
| Subscription list: status, URL, metadata, last error, enable/update/delete | done |
| Selected set entry search + status/counts | done |
| Entry loading / error / empty states | done |
| Entry table + pagination 100 rows/page | done |
| Delete confirmation dialog | done |

## Owner-requested DNS features

| Feature | CPUI status |
| --- | --- |
| Clear DNS cache button + result/error line on the DNS page | done |
| Proxy DNS mode (`FakeIP` / `Redir-Host`) select on the DNS page | done |
| Domain-specific DNS rule list + add row + delete + validation on the DNS page | done |
| Dedicated `Page::Dns` (`dns`) in the sidebar (now ungrouped, label `域名解析` / `DNS Resolver`); Settings DNS controls removed | done |
| New settings fields in dirty/save/discard/reload flow | done |
| Remove desktop pet section/code from CPUI and PoC (no pet/Live2D deps in `ui/`) | done |
| Visual screenshots of updated DNS page | not yet run |

## Remaining pages (next batches)

Not yet audited in depth against legacy; each needs the same feature table and
targeted fixes:

- Overview / blocked domains
- Diagnostics and health checks (TUN preflight, WFP repair flow)
- MTU detection
- Aggregation
- Settings and outbound editors
- Appearance
- About / update
- Shell: tray, theme, i18n copy, keyboard/accessibility

## Verification notes

- `cargo fmt --check`, `cargo check -p linkpilot-ui`, and
  `cargo test -p linkpilot-ui` (76 tests) pass.
- Visual screenshots for the three parity pages have not yet been produced.
- Real TUN / DNS / route / proxy / system integrations remain unverified on the
  cloud RDP host and must be tested locally.
