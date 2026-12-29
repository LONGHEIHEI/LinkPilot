# Browser Secure DNS guidance for HTTPS RR / ECH sites

Some sites (for example `linux.do`) fail to open in Chrome while LinkPilot is
running in TUN mode even though their A/AAAA records resolve correctly. The
cause is usually that Chrome's own Secure DNS (DNS-over-HTTPS) is disabled.
This note explains why and gives the manual Chrome workaround.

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

## Enable Chrome Secure DNS (custom DoH provider)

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
- **Browser DoH bypasses LinkPilot DNS semantics.** Queries sent directly by
  Chrome to an external DoH endpoint do not pass through LinkPilot's domain
  rules (`dns_domain_rules`), DNS rewrites/automatic Hosts (`dns_rewrites`),
  query records, resolver cache, or egress adapter binding. Those rules only
  apply to queries that go through the LinkPilot resolver.
- **Local DoH is not implemented yet.** If you need browser DoH to keep using
  LinkPilot's domain rules, rewrites, hosts, records, cache and egress binding,
  that requires the optional local DoH feature (loopback HTTPS endpoint with
  explicit user-approved local CA). It is not part of this release.
- **Not fixable by other local layers.** Turning on Windows 11 system DoH,
  using LinkPilot's local HTTP/SOCKS proxy, or relying on Chrome automatic
  upgrades does not fix the Secure DNS-off case; the browser must query DoH
  itself.
- This guidance does not change LinkPilot protocol, backend, router, DNS
  settings, certificates, or system network configuration.
