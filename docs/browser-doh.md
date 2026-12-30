# Browser Secure DNS guidance for HTTPS RR / ECH sites

Some sites (for example `linux.do`) fail to open in Chrome while LinkPilot is
running in TUN mode even though their A/AAAA records resolve correctly. The
cause is usually that Chrome's own Secure DNS (DNS-over-HTTPS) is disabled.
This note explains why and gives two ways to fix it: the recommended LinkPilot
local loopback DoH takeover for Chrome 132+, or a manual Chrome Secure DNS
provider.

## Why Chrome fails with Secure DNS off

- LinkPilot's engine already passes `HTTPS` (type 65), `SVCB` (type 64) and
  `TXT` records through its DNS resolver, and TUN DNS returns the `HTTPS` RR
  (including the `ECHConfigList`) for sites that need Encrypted Client Hello.
- When Chrome's own Secure DNS is off, Chrome asks Windows to resolve names
  through the system resolver (`getaddrinfo` / `HOST_RESOLVER_SYSTEM_TASK`).
  Windows only returns A/AAAA addresses, so Chrome never receives the HTTPS RR
  or ECH configuration. Its TLS ClientHello then carries the plaintext SNI, and
  the upstream path can reset the connection (`ERR_CONNECTION_CLOSED` / TLS
  reset).
- Chrome can only obtain ECH configuration through its own DoH queries. No
  LinkPilot local proxy, local DNS listener, TUN, or Windows 11 system DoH
  setting can inject ECH into Chrome's system-resolver path.

## Recommended: LinkPilot local loopback DoH (Chrome 132+)

The DNS page's **General** tab has an opt-in switch
“让 LinkPilot 接管 Chrome DNS（本地 DoH）” / “Let LinkPilot handle Chrome DNS
(local DoH)”. It is **off by default**. Turning it on opens a consent/risk
dialog first; nothing is written until the user confirms and the engine is
started.

When enabled, LinkPilot:

1. Serves HTTPS DoH on the loopback interface only (`127.0.0.1:<port>`,
   default port `20853`, path `/dns-query`, GET and POST) using the same engine
   resolver as the rest of LinkPilot. Queries therefore keep LinkPilot's
   domain rules, rewrites, Hosts, records, cache and egress adapter binding,
   including `HTTPS`/`SVCB` answers for ECH.
2. Generates a per-install root CA and a leaf certificate for IP `127.0.0.1`
   and DNS `localhost` with the proper EKU/KeyUsage extensions. Persistent
   files live under LinkPilot's user data directory (`local_doh/`), are
   restricted to the current user (DPAPI-protected private keys), and are
   rotated before expiry (root valid 5 years with 30-day early rotation; leaf
   valid 90 days with 14-day early rotation). The persistent chain is retained
   across a normal engine stop/restart while the feature remains enabled so it
   can be reused; it is removed on explicit disable, failed initial activation
   (after policy cleanup succeeds), disabled startup recovery, and uninstall.
   If policy cleanup fails, certificate files and ownership state are retained
   for retry. While the engine runs, a periodic
   check (every 30 minutes, injectable clock in tests) reloads a renewed leaf on
   the same listener without restarting the engine; when the root CA rotates it
   also updates the Chrome policy certificate and ownership record. Before a
   renewal mutates a valid persistent chain LinkPilot snapshots the previous
   root/leaf; if loading the renewed certificate, health-checking it or updating
   the Chrome policy fails, it restores and reloads the previous chain so the
   running listener still matches the active Chrome policy. Missing, unreadable
   or corrupt persisted files do not block renewal: the chain is regenerated to
   repair the listener and policy, and if a post-configure step then fails with
   no valid snapshot to roll back to, LinkPilot disables the listener and
   removes only its owned Chrome policy. The temporary plaintext runtime
   certificate/key directory is removed after activation/renewal. LinkPilot
   **never** installs anything into the Windows certificate store.
3. Waits until the local DoH endpoint is actually healthy (real TLS handshake
   verified against the generated root CA) and then writes current-user Chrome
   policies through the authenticated privileged `LinkPilotCore` service
   (IPC `chrome_policy.manage`) to
   `HKU\<user SID>\Software\Policies\Google\Chrome`. The service derives the
   caller SID from the authenticated desktop process token (never from a
   requested path or arbitrary SID), binds all user-scope operations to that
   SID (any different `target_sid` is rejected with an authorization error),
   validates SIDs through Windows including Entra ID `S-1-12-...` identities,
   accepts only the restricted LinkPilot DoH value names/types below, and
   exposes only read-only checks for the machine scopes; the desktop itself
   does not write the `Policies` key directly and normal operation never
   prompts for UAC. If the service is unavailable or outdated, activation/cleanup
   fails cleanly with an actionable error; there is no insecure fallback:
   - `DnsOverHttpsMode` = `secure`
   - `DnsOverHttpsTemplates` = `https://127.0.0.1:<port>/dns-query`
   - `CACertificatesWithConstraints` =
     `[{"certificate":"<base64 DER>","constraints":{"permitted_cidrs":["127.0.0.1/32"],"permitted_dns_names":["localhost"]}}]`
   Ownership is tracked per value (actual registry value name plus value
   string), case-insensitively by value name. A pre-existing value that already
   equals the desired value is compatible and left untouched, but is **never**
   recorded as owned and is never deleted later. Only values LinkPilot actually
   wrote are owned/removed. The service also refuses to set pre-existing
   unrelated or conflicting values through this path; conflict/ownership logic
   remains in the desktop proxy.
4. Reports local DoH status and URL in the DNS page. Policy application is
   gated on health; failures show a clear error instead of leaving a broken
   policy behind.
5. While the engine is running, changing the port hot-rebinds the local DoH
   listener (the new listener starts before the old one is closed, so a bind
   failure preserves the previous endpoint, policy and state) and updates the
   Chrome policy to the actual listener. Disabling while running first removes
   owned policy values while the listener is still alive, then closes the
   listener, and finally removes the persistent certificate chain. If policy
   cleanup fails, disabling fails and keeps the listener, Chrome policy
   ownership state and certificate files intact for retry, so Chrome never
   points at a dead endpoint. If listener close fails after policy cleanup,
   policy is restored from the persisted CA for the still-running listener.
   The engine RPC `local_doh.configure` performs the same-certificate reload,
   hot port change and disable; it is advertised in
   `engine.hello.capabilities`.

Requirements and caveats:

- **Chrome 132 or newer** is required for `CACertificatesWithConstraints`.
  Older Chrome versions ignore that policy and the local certificate is not
  trusted. Other Chromium browsers, Edge, Firefox and non-browser applications
  are not covered; they keep using their own resolver/settings.
- Policies are per Windows user (the current user's `HKU\<SID>` hive); the
  installed `LinkPilotCore` service performs the privileged registry access
  without a UAC prompt from the UI. Unrelated Chrome policies are preserved.
- If existing `DnsOverHttps*` or `CACertificates*` policies conflict, LinkPilot
  does not overwrite them and surfaces a clear conflict error. This includes
  machine-wide policies under
  `HKLM\Software\Policies\Google\Chrome` (and the WOW6432Node/32-bit view),
  covering any value whose case-insensitive name starts with `DnsOverHttps` or
  `CACertificates` (for example `DnsOverHttpsMode`, `DnsOverHttpsTemplates`,
  `DnsOverHttpsTemplatesWithIdentifiers`, `CACertificates` and
  `CACertificatesWithConstraints`). Enabling is refused with an actionable
  error until the conflicting policy is removed. Value-name matching is
  case-insensitive for scan, ownership, conflict detection, update and delete
  while preserving actual registry names.
- The constrained CA only permits `127.0.0.1/32` and `localhost`, limiting its
  trust scope to the local DoH endpoint.
- Restart Chrome after policy changes so it reloads the policy.
- Cleanup is automatic and only removes values LinkPilot actually wrote and
  that still match its exact ownership record: disabling the feature, stopping
  the engine (policy is removed before the listener stops; normal stop/restart
  while enabled keeps the persistent certificate chain), exiting the app,
  stale-policy cleanup on startup (which also removes the plaintext runtime
  certificate directory and, when the feature is disabled, the persistent
  certificate chain), failed initial activation, and uninstall cleanup
  (`--cleanup-local-doh`, also run by the installer, which logs the helper exit
  status, tries the backend then desktop entrypoint and surfaces failure as
  exit code `80` plus a warning unless silent). An elevated uninstaller cleanup
  helper detects the interactive desktop (Explorer) user; if it differs from
  the elevated account it targets that invoking user's profile data directory
  and `HKU\<SID>` hive instead of the elevated profile. Callers may also pass
  `--data-dir`/`--owner-sid` explicitly. Cleanup first removes and verifies the
  owned Chrome policy values and only then removes generated certificates; on
  policy cleanup/verification failure it returns nonzero, retains certificates
  and ownership state, and the next start under the original user retries
  cleanup. If the target owner SID differs from the elevated helper's account
  (recovering the owner from the ownership state when only `--data-dir` is
  supplied), the helper first tries to take ownership and grant controlled
  access only on that user's LinkPilot `<data-dir>\local_doh` certificate
  directory and its descendants via Windows security APIs (elevated current
  SID, SYSTEM and the original owner only; reparse points are rejected). If
  certificate deletion still fails after policy cleanup has been verified, the
  helper logs a clear warning and exits 0: Chrome policy/trust is removed and
  the leftover `local_doh` certificate files are harmless, untrusted residuals
  that can be removed manually or retried on the next start as that user. Only
  policy cleanup/verification failure returns nonzero and retains certificates
  and state. Ownership records `OwnerSID`: normal cleanup targets the same
  authenticated user's hive through the Core Service, while the elevated
  uninstall helper may directly target `HKU\<OwnerSID>` when the hive is
  loaded/available. Cross-user requests through the Core Service are rejected;
  if the owner's hive is unavailable or belongs to another user it fails safely,
  retains the ownership state and retries on the next start as that user. Residual limit: if the owner SID differs, the hive is never
  loaded, and LinkPilot is never started again as that user, owned HKCU values
  may remain until removed manually or the hive is loaded; machine-wide
  policies (HKLM) are never written by LinkPilot and never deleted. Windows
  certificate stores, system DNS, routes and proxy settings are never modified.
- Because owned policy is removed before the engine/listener stops, Chrome
  falls back to its normal Secure DNS behavior instead of pointing at a dead
  loopback endpoint. If policy cleanup fails during stop, the stop is aborted
  and the running listener is kept so cleanup can be retried from the UI.

## Manual: enable Chrome Secure DNS (custom DoH provider)

Use this when you cannot use the local DoH takeover (for example Chrome older
than 132, or you prefer a direct external DoH provider). Be aware that direct
browser DoH bypasses LinkPilot DNS semantics (see below).

1. Open Chrome **Settings** (`chrome://settings/security`).
2. Go to **Privacy and security → Security**
   (中文界面：**设置 → 隐私和安全 → 安全**).
3. Under **Use secure DNS** (中文：**使用安全 DNS**), select **With**
   (中文：**自定义** if your UI uses the custom-provider label; choose the
   custom/with-provider option rather than Off or Automatic).
4. Choose **Add custom provider** / **Custom** and fill in a working DoH
   template from your provider, for example:

   ```text
   https://edge.1molchuan.top/<your-doh-path>
   ```

   `edge.1molchuan.top` is only an illustrative host; use the complete HTTPS
   template (including path/query if any) supplied by your DoH provider. Never
   paste credentials or secret tokens into this document or screenshots.
   Chrome requires an `https://` template; plain `http://` templates are
   rejected.
5. Reload the site. If the template is accepted, Chrome sends its own DoH
   queries (including `HTTPS`) and can build an ECH ClientHello.

The same setting is per Chrome profile. Other browsers (Edge, Firefox) use
their own Secure DNS settings and have not been verified here.

## Boundaries and caveats

- **Only effective with the browser's own Secure DNS enabled.** With Secure
  DNS off (or if the custom provider cannot be reached), Chrome falls back to
  the Windows system resolver and still cannot get HTTPS RR / ECH. Chrome's
  custom secure DNS is fail-closed when the provider is unreachable.
- **The manual external provider bypasses LinkPilot DNS semantics.** Queries
  sent directly by Chrome to an external DoH endpoint do not pass through
  LinkPilot's domain rules (`dns_domain_rules`), DNS rewrites/automatic Hosts
  (`dns_rewrites`), query records, resolver cache, or egress adapter binding.
  The local loopback DoH takeover exists specifically to keep those rules while
  letting Chrome use DoH; it requires the feature to be enabled and the engine
  to be running.
- **Not fixable by other local layers.** Turning on Windows 11 system DoH,
  using LinkPilot's local HTTP/SOCKS proxy, or relying on Chrome automatic
  upgrades does not fix the Secure DNS-off case; the browser must query DoH
  itself.
- Chrome policy loading behavior can vary with Chrome version or managed
  environments; if the policy is not picked up, restart Chrome and check
  `chrome://policy`. Live Chrome 132+ end-to-end acceptance still needs to be
  performed on a desktop host.
- This guidance does not change LinkPilot protocol, backend, router, DNS
  settings, certificates, or system network configuration.
