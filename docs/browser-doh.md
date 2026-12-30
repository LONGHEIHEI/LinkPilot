# Browser Secure DNS guidance for HTTPS RR / ECH sites

Some sites (for example `linux.do`) fail to open in Chrome while LinkPilot is
running in TUN mode even though their A/AAAA records resolve correctly. The
cause is usually that Chrome's own Secure DNS (DNS-over-HTTPS) is disabled.
This note explains why and gives two ways to fix it: the LinkPilot **Local DoH**
loopback server combined with manual Chrome configuration, or a manual Chrome
Secure DNS provider.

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

## Local DoH (server only; configure Chrome manually)

The DNS page's **General** tab has a **本地 DoH** / **Local DoH** section with a
“启动本地 DoH” / “Start local DoH” switch. It is **off by default**. Turning it
on opens a consent dialog that describes only starting the local DoH server;
nothing is written to Chrome configuration until the user confirms and the
engine is started.

LinkPilot acts only as a loopback DoH server:

1. It serves HTTPS DoH on the loopback interface only (`127.0.0.1:<port>`,
   default port `20853`, path `/dns-query`, GET and POST) using the same engine
   resolver as the rest of LinkPilot. Queries therefore keep LinkPilot's
   domain rules, rewrites, Hosts, records, cache and egress adapter binding,
   including `HTTPS`/`SVCB` answers for ECH.
2. It generates a per-install root CA and a leaf certificate for IP `127.0.0.1`
   and DNS `localhost` with the proper EKU/KeyUsage extensions. Persistent
   files live under LinkPilot's user data directory (`<data-dir>/local_doh/`),
   are restricted to the current user (DPAPI-protected private keys), and are
   rotated before expiry (root valid 5 years with 30-day early rotation; leaf
   valid 90 days with 14-day early rotation). The public root CA is exported as
   `<data-dir>/local_doh/root_ca.der` for manual trust configuration. The
   persistent chain is retained across a normal engine stop/restart while the
   feature remains enabled so it can be reused; it is removed on explicit
   disable, failed initial activation, disabled startup recovery, and uninstall.
   While the engine runs, a periodic check (every 30 minutes, injectable clock
   in tests) reloads a renewed leaf on the same listener without restarting the
   engine; when the root CA rotates it also updates `root_ca.der`. Before a
   renewal mutates a valid persistent chain LinkPilot snapshots the previous
   root/leaf; if loading the renewed certificate or health-checking it fails,
   it restores and reloads the previous chain. Missing, unreadable or corrupt
   persisted files do not block renewal: the chain is regenerated to repair the
   listener, and if a post-configure step then fails with no valid snapshot to
   roll back to, LinkPilot disables the listener and removes the generated
   certificates. The temporary plaintext runtime certificate/key directory is
   removed after activation/renewal.
3. It **never** configures Chrome automatically, never writes Chrome policy
   values during enable/restart/disable, and **never** installs anything into
   the Windows certificate store, system DNS, routes or proxy settings. The
   user must configure Chrome manually:
   - Open Chrome **Settings → Privacy and security → Security → Use secure DNS**
     (中文界面：**设置 → 隐私和安全 → 安全 → 使用安全 DNS**).
   - Choose **Custom** / **Custom provider** and enter the local DoH URL shown
     on the DNS page:

     ```text
     https://127.0.0.1:<port>/dns-query
     ```

   - Manually trust the local root CA certificate at
     `<data-dir>/local_doh/root_ca.der` (for example by importing it into the
     user's trusted root certificate store through Windows/Chrome's manual
     certificate UI). LinkPilot does not install it for you. Because the root
     CA is a per-install certificate, keep the protected private key files
     private and remove the trust entry when you disable the feature. If the
     root CA rotates, re-import the updated `root_ca.der`.
4. It reports local DoH status, URL and CA certificate path (`ca_cert_path`) on
   the DNS page. Failures show a clear error.
5. While the engine is running, changing the port hot-rebinds the local DoH
   listener (the new listener starts before the old one is closed, so a bind
   failure preserves the previous endpoint and state). Disabling closes the
   listener and removes the persistent certificate chain. The engine RPC
   `local_doh.configure` performs the same-certificate reload, hot port change
   and disable; it is advertised in `engine.hello.capabilities`.

Manual trust and Chrome configuration are the user's responsibility; Chrome
and Windows versions differ in where a custom root CA must be imported. Live
Chrome/Windows trust-store behavior has not been verified end-to-end on the
cloud host.

## Legacy Chrome policy cleanup (v0.1.18 / v0.1.19)

Earlier LinkPilot releases (v0.1.18/v0.1.19) could write Chrome DoH policy values
(`DnsOverHttpsMode`, `DnsOverHttpsTemplates`, `CACertificatesWithConstraints`)
to the current user's Chrome policy key and recorded exactly which values it
had created. Current LinkPilot is server-only and never creates or updates
Chrome policies:

- On startup recovery, feature enable, disable, stop, cleanup and uninstall,
  LinkPilot attempts a best-effort, idempotent cleanup of **only** values
  recorded as LinkPilot-owned that still match the ownership record.
  Pre-existing, user-owned and unrelated Chrome policies are preserved.
- Legacy cleanup is never required for the listener or certificate lifecycle:
  enabling, restarting and disabling succeed even if cleanup fails. Failures
  retain the ownership state for a later retry; ownership state is removed once
  all recorded values are gone.
- The privileged `LinkPilotCore` service IPC `chrome_policy.manage` exposes only
  `list`, `delete` and `user_hive_exists`; there is no write/`set` operation.
  User-scope operations target `HKU\<caller SID>\Software\Policies\Google\Chrome`
  using the SID from the authenticated desktop process token (never from
  request fields), accept only restricted `DnsOverHttps*` / `CACertificates*`
  names, reject cross-user targets with an authorization error, support Entra
  ID `S-1-12-...` SIDs via Windows SID validation, and expose machine scopes
  read-only. Normal operation never prompts for UAC.
- Uninstall cleanup (`--cleanup-local-doh`, also run by the installer, which
  logs the helper exit status and surfaces failure as exit code `80` plus a
  warning unless silent) verifies cleanup of owned legacy Chrome policy values
  before removing generated certificates. On legacy policy cleanup failure it
  returns nonzero and retains certificates and ownership state for retry on
  the next start under the original user. If only certificate deletion fails
  after policy cleanup has been verified, it logs a warning and exits 0: the
  leftover `local_doh` certificate files are no longer pointed at by a Chrome
  policy and can be removed manually or retried. The elevated helper detects
  the interactive desktop (Explorer) user; if it differs from the elevated
  account it targets that invoking user's profile data directory and
  `HKU\<SID>` hive instead of the elevated profile. Callers may also pass
  `--data-dir`/`--owner-sid` explicitly. Cross-user cleanup is restricted to
  the target user's LinkPilot `<data-dir>\local_doh` certificate directory via
  Windows security APIs (elevated current SID, SYSTEM and original owner only;
  reparse points rejected). Machine-wide policies (HKLM) were never written by
  LinkPilot and are never deleted. Residual limit: if the owner SID differs,
  the hive is never loaded, and LinkPilot is never started again as that user,
  owned HKCU values may remain until removed manually or the hive is loaded.
  Windows certificate stores and unrelated Chrome policies are never modified.

## Manual: enable Chrome Secure DNS (custom DoH provider)

Use this if you prefer a direct external DoH provider instead of the LinkPilot
local DoH server, or if you want to configure the local server manually. Be
aware that a direct external provider bypasses LinkPilot DNS semantics (see
below), while the local server keeps them.

1. Open Chrome **Settings** (`chrome://settings/security`).
2. Go to **Privacy and security → Security**
   (中文界面：**设置 → 隐私和安全 → 安全**).
3. Under **Use secure DNS** (中文：**使用安全 DNS**), select **With**
   (中文：**自定义** if your UI uses the custom-provider label; choose the
   custom/with-provider option rather than Off or Automatic).
4. Choose **Add custom provider** / **Custom** and fill in a working DoH
   template. For LinkPilot local DoH use the URL displayed on the DNS page:

   ```text
   https://127.0.0.1:<port>/dns-query
   ```

   and manually trust `<data-dir>/local_doh/root_ca.der` as described above.
   For an external provider use a complete template from your provider, for
   example:

   ```text
   https://edge.1molchuan.top/<your-doh-path>
   ```

   `edge.1molchuan.top` is only an illustrative host; use the complete HTTPS
   template (including path/query if any) supplied by your DoH provider. Never
   paste credentials or secret tokens into this document or screenshots.
   Chrome requires an `https://` template; plain `http://` templates are
   rejected.
5. Reload the site. If the template is accepted and (for local DoH) the local
   certificate is trusted, Chrome sends its own DoH queries (including
   `HTTPS`) and can build an ECH ClientHello.

The same setting is per Chrome profile. Other browsers (Edge, Firefox) use
their own Secure DNS settings and have not been verified here.

## Boundaries and caveats

- **Only effective with the browser's own Secure DNS enabled.** With Secure
  DNS off (or if the configured provider cannot be reached), Chrome falls back
  to the Windows system resolver and still cannot get HTTPS RR / ECH. Chrome's
  custom secure DNS is fail-closed when the provider is unreachable.
- **The manual external provider bypasses LinkPilot DNS semantics.** Queries
  sent directly by Chrome to an external DoH endpoint do not pass through
  LinkPilot's domain rules (`dns_domain_rules`), DNS rewrites/automatic Hosts
  (`dns_rewrites`), query records, resolver cache, or egress adapter binding.
  The LinkPilot local DoH server exists specifically to keep those rules while
  letting Chrome use DoH; it requires the feature to be enabled, the engine to
  be running, and Chrome to be configured manually with the local URL and
  trusted local CA.
- **Manual root CA trust has no loopback-only constraint.** Trusting
  `root_ca.der` directly means the OS/browser trusts that per-install CA as a
  root; LinkPilot's private keys are DPAPI-protected and ACL-restricted to the
  current user. Remove the trust entry and disable/remove the certificate files
  when you stop using local DoH.
- **Not fixable by other local layers.** Turning on Windows 11 system DoH,
  using LinkPilot's local HTTP/SOCKS proxy, or relying on Chrome automatic
  upgrades does not fix the Secure DNS-off case; the browser must query DoH
  itself.
- **Not live-verified on this host.** Manual Chrome custom DoH/CA trust
  behavior can vary with Chrome version, Windows trust-store policy and managed
  environments; a desktop acceptance pass is still needed.
- This guidance does not change LinkPilot protocol, backend, router, DNS
  settings, certificates, or system network configuration.
