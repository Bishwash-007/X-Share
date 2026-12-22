# ADR-005: Discovery: mDNS/DNS-SD and fallback strategy

- Status: Accepted. Desktop (`mdns-sd`) and Android (NSD, T-011) verified against each other on one
  LAN on 2026-12-22. iOS (Bonjour) is not built yet.
- Date: 2026-12-21

## Context
The PRD needs nearby devices to appear without setup, and discovery must never count as trust
(`docs/SECURITY.md`). `docs/PROTOCOL.md` §3 left the service type and record format open.
`docs/SYSTEM_DESIGN.md` notes that discovery fails on guest Wi-Fi, client-isolated networks, VPNs,
and networks that block multicast. Mobile platforms restrict raw multicast:
- iOS needs the `com.apple.developer.networking.multicast` entitlement, or else Bonjour via
  `NWBrowser` / `NWListener`.
- Android needs a `WifiManager.MulticastLock`, or else `NsdManager`.

## Decision
- **Mechanism:** mDNS/DNS-SD.
  - Desktop uses the pure-Rust `mdns-sd` daemon inside `xshare-discovery`.
  - Mobile uses native Bonjour (iOS, not built yet) and NSD (Android) behind a platform adapter
    and feeds raw records into the same Rust validator (`xshare_discovery::record::parse`). Only the
    radio part is per-platform; validation, filtering, and trust checks stay shared.
  - Android (T-011, `NsdDiscovery.kt`): on Android 14+ each found service is followed with
    `registerServiceInfoCallback`, which also reports address changes. Older versions resolve one
    service at a time with `resolveService`. No multicast lock is needed, because NSD runs in the
    system service.
  - Android publishes with `NsdManager.registerService`, using the instance name and TXT entries
    that the core builds, only while the app is visible and open.
- **Service type:** `_xshare._tcp`. Not yet registered with IANA (follow-up).
- **Record:** the instance name is `xshare-<first 16 hex of device ID>`, and SRV carries the TLS
  port. TXT keys: `txtvers=1`, `id` (full 64-hex device ID), `name`, `pf`, `pv`. See `PROTOCOL.md`
  §3.1.
- **Device ID is announced.** This lets the UI mark paired or blocked devices before connecting
  and skip itself. The cost is that a device can be recognized across visits on the same LAN.
- **Visibility:** a device announces only while ready to receive (`receive`, `pair --listen`;
  later an app "visible" toggle). Browsing never announces. The announcement is withdrawn (mDNS
  goodbye) as soon as a peer connects or the command ends.
- **Discovery is a hint, never trust.** Records are strictly validated. After connecting, the
  TLS-derived device ID must equal the announced ID, or the client abandons the connection as
  spoofed or stale.
- **Fallback:** a manual `ip:port` connection. The receiver prints its endpoints and fingerprint.
  The connection is still TLS and key-authenticated, so the user compares the fingerprint or pairs
  first. QR codes (Phase 6) will carry the same endpoint and fingerprint.
- **Diagnostics:** `NetworkHealth` distinguishes a machine with no network, a machine where
  multicast is blocked locally (socket or join failures, with OS detail), and a machine that is
  ready. A network that silently drops multicast cannot be detected locally. "Ready, but nobody
  answered" yields a message that lists the usual causes and the manual fallback.

## Alternatives
- *`mdns-sd` on every platform:* likely blocked on iOS without the multicast entitlement, and
  needs a multicast lock on Android.
- *Native APIs everywhere* (Bonjour, Windows DNS-SD, Avahi, NSD): best OS integration, but five
  integrations, and Linux would depend on the Avahi daemon.
- *Not announcing the device ID:* better privacy, but trust status would be unknown until
  connecting, and duplicate names would be ambiguous.
- *`_xshare-v1._tcp`:* puts the version in the type. Rejected because `pv` already carries the
  version, and incompatible devices are better shown as "incompatible" than made invisible.

## Consequences
- `PROTOCOL.md` §3 proposed announcing the protocol minor version and capabilities. They are left
  out: both are negotiated after connecting (`HELLO`/`CAPABILITIES`), and TXT space is small.
- The macOS application firewall and the Local Network privacy prompt can block unsigned builds
  from receiving multicast or incoming connections until the user allows them. Signed app bundles
  must declare `_xshare._tcp` (`NSBonjourServices`) and a usage string on Apple platforms.
- The spoof check (TLS ID must equal announced ID) currently lives in the dev CLI and must move
  into `xshare-core` in T-007.
- Interface changes are handled by `mdns-sd`, which re-checks interfaces every 5 s, updates its own
  addresses, and re-queries. The app sees a `NetworkChanged` event.

## Validation
- Unit tests: record round-trip, name truncation, and rejection of hostile records (missing keys,
  bad ID, mismatched instance, bidi/control characters, invalid UTF-8, unusable addresses).
- Live tests (`crates/discovery/tests/live_mdns.rs`, ignored by default): announce, browse and
  withdraw; skip own announcement; disabled interfaces reported as `NoNetwork`.
- Manual: `receive` → `discover` → `send --device` on one Mac.
- **Pending:** two physical devices on a representative LAN (the T-005 acceptance criterion) and a
  network with multicast blocked.
