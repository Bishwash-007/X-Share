# Implementation Roadmap

**Planning estimate:** 10–12 weeks for a focused solo MVP; validate through prototypes.  
**Status:** Proposed

## Progress log

- **T-001 Workspace bootstrap — done (2026-12-21).** The monorepo, Cargo workspace (7 skeleton crates),
  Tauri desktop skeleton, Expo mobile skeleton (dev-client + prebuild/CNG), shared TS packages,
  lint/format tooling, and CI are in place. There is no transfer behavior.
- **T-002 Protocol primitives — done (2026-12-21).** The v1 framing, envelope, message registry and
  payloads, manifest and path rules, limits (Proposed), and error-code registry are specified in
  `docs/PROTOCOL.md` §10–§12 (ADR-007) and implemented in `crates/protocol`, with conformance fixtures.
  Pairing payloads and data-frame layout are reserved.
- **T-003 Streaming TCP prototype — done (2026-12-21).** Two CLI peers (`tools/xshare-cli`) transfer
  files over plain TCP on loopback. The prototype covers bounded streaming, SHA-256 verification,
  temp-write-then-finalize without overwriting, progress, cancellation, consent, and timeouts.
  A 1 GiB transfer peaked at 3.6 MB (sender) and 5.9 MB (receiver) RSS. Connections are not yet
  encrypted. Next: T-004 TLS and peer identity spike.
- **T-004 TLS and peer identity spike — done (2026-12-21).** Every CLI connection is now TLS 1.3 with
  mutual authentication using ECDSA P-256 device keys. The device ID is the key hash and is bound
  to `HELLO`. Peers pair by bilateral 6-digit comparison derived from the TLS exporter. Trusted,
  unknown, and blocked states are pinned in a trust store, and private keys are kept in the OS
  keychain (ADR-006, `docs/PROTOCOL.md` §10.8). The plaintext LAN opt-in was removed. Open items:
  post-quantum key exchange (the `ring` provider), mobile key storage, QR pairing, and an independent
  cryptographic review. Next: T-005 Discovery prototype.
- **T-005 Discovery prototype — done on one machine (2026-12-21).** `xshare-discovery` announces and
  browses `_xshare._tcp` via `mdns-sd` and strictly validates untrusted records (`docs/PROTOCOL.md`
  §3.1, ADR-005). It handles network changes, diagnoses missing networks and locally blocked
  multicast, and prints a manual `ip:port` fallback. The CLI gained `discover`, `send/pair --device`,
  and announce-while-listening, and rejects announcements whose TLS key does not match.
  **Two physical devices on a home LAN: verified 2026-12-22** (a Mac with `mdns-sd` and an
  Android phone with NSD, both directions; see T-011). **Blocked multicast seen in T-012:** the
  test router does not forward mDNS between its 2.4 GHz and 5 GHz bands, and Add by address
  worked as the fallback. Next: T-006 Transfer state machine.
- **T-006 Transfer state machine — done (2026-12-21).** Typed states with a validated
  per-direction transition table (`xshare-transfer::state`), a `Tracker` that the send/receive
  engines drive, and a `TransferRegistry` with snapshots, an event stream, incoming approval
  (`respond`), idempotent `cancel`, request expiry, and Proposed limits. v1 rules (no
  `Interrupted`; connection loss is `Failed`) are in `TRANSFER_STATE_MACHINE.md` §2.1.
  Next: T-007 Core API.
- **T-007 Core API — done (2026-12-21).** `xshare-core` exposes `XShareCore` with commands for
  discovery, receiving/announcing, manual connect, pairing, transfers, snapshots, and a typed
  event stream. All types serialize to camelCase JSON for bridges. A mock adapter drives two cores
  end to end without touching sockets. One TLS listener now serves both pairing and transfers
  (PROTOCOL §10.8). The deviations from the logical API are listed in `RUST_CORE_API.md` §10.
  Next: T-008 Desktop adapter.
- **T-008 Desktop adapter — done on macOS (2026-12-21).** The Tauri app calls `xshare-core` through
  thin commands over a Tauri-independent `DesktopState` adapter (no protocol logic in the shell);
  core events reach the webview as `xshare://event`. The UI has a device list (paired/nearby, add by
  address), numeric-code pairing, sending by file picker or drag-and-drop with an explicit
  confirmation for unpaired devices, an incoming-request dialog with a destination chooser, a
  transfer list (progress, cancel, send again, show in folder), and settings (name, receive folder,
  who can send, visibility, paired devices). The app is visible while open. The identity key is in
  the OS keychain and settings and trust are in the app-data folder; `XSHARE_PROFILE` selects a
  separate profile. Verified by driving two instances on one Mac: pairing (same code on both
  screens) and a 2-file, 3.5 MB transfer that arrived byte-identical. Windows and Linux are built
  in CI only, not run. Next: T-009.
- **T-009 Desktop platform matrix — partial (2026-12-21): macOS and Linux done, Windows not
  tested.** Linux was tested in an Ubuntu 24.04 container on the Mac (Docker), with a real Secret
  Service:
  - The whole workspace builds there, clippy is clean, and all 97 tests pass, including the
    desktop crate.
  - Files go macOS → Linux and Linux → macOS byte-identical, including a 20 MB file and a
    non-ASCII name.
  - The two OSes pair with the same code, and a transfer then succeeds under paired-only receive.
  - Script: `tests/interoperability/linux/cross-os.sh`, three clean runs in a row.
  - The macOS bundle now declares Local Network usage and the `_xshare._tcp` Bonjour service.
  - Firewall, permissions and packaging notes and known limits are in `PLATFORM_SUPPORT.md`
    ("Desktop status").
  - Still open: Windows (by decision, not tested yet); the Linux GUI and LAN discovery (the
    container has no display and mDNS does not cross into Docker); physical two-device tests.
- **T-010 React Native bridge spike — Android done (2026-12-22); iOS skipped by decision.**
  UniFFI bindings (`crates/ffi`) plus a local Expo module (`apps/mobile/modules/xshare-core`),
  ADR-003. Verified on a Samsung Galaxy A15 5G (SM-A156E) over USB:
  - The core starts inside the app and shows its fingerprint.
  - Start receiving returns a result, and the `receivingStarted` event reaches JavaScript.
  - The phone connected to a Mac over Wi-Fi with TLS and verified the Mac's key (same
    fingerprint on both sides).
  - Shut down, start again and JavaScript reloads all work without restarting the app process.
  - Errors reach JavaScript with the core's code (`CONNECTION_FAILED`).
  - A host test (`crates/ffi/tests/lifecycle.rs`) covers the same lifecycle in CI.
  - Limits are in `PLATFORM_SUPPORT.md` ("Mobile bridge status"). Next: T-011.
- **T-011 Mobile file flows — Android done (2026-12-22); iOS skipped by decision.**
  The mobile app's real screens, plus Keystore key storage, NSD discovery, the system file picker,
  share-in, and saving to `Download/XShare`. ADR-003 and ADR-005 updated. Verified on the same
  phone against a Mac running `xshare-cli`, with SHA-256 checks on both ends:
  - Discovery both ways: the phone lists the Mac, and the Mac (and macOS `dns-sd`) sees the phone.
  - Pairing with the 6-digit code (same code on both sides). The pairing and the phone's identity
    survive an app reinstall.
  - Mac → phone: two files (20 MB, and a Unicode name) accepted on the phone, saved to
    `Download/XShare`, hashes identical. The private incoming folder is empty afterwards.
  - Phone → Mac: an 8 MB file sent from the system picker, and again by sharing it from the Files
    app into XShare. Hashes identical.
  - Decline and cancel mid-transfer: the sender gets `REJECTED_BY_RECEIVER` / `CANCELLED`, and no
    partial file remains.
  - The identity key file on the phone is ciphertext (no PKCS#8 header).
  - Found and fixed during testing: a crash on JavaScript reload (a late NSD callback reached a
    closed executor), wrong "They declined" wording for incoming transfers, and a device page
    closing when the device briefly stopped announcing.
- **T-012 Interoperability and hardening — done for macOS, Linux and Android (2026-12-22);
  Windows and iOS not tested.** The matrix, device list and failure results are in
  `tests/interoperability/MATRIX.md`; scenario coverage is in `TESTING.md` §6.
  - Every tested platform was both sender and receiver: macOS, Linux (Docker), Android 14
    (Galaxy A15, 64-bit) and Android 10 (Redmi 9C, 32-bit). Every pass was checked by SHA-256 on
    both ends.
  - Large files: 4 GiB each way between the Mac and the A15 at ~23–25 MiB/s, with flat app memory.
  - Failures on real devices: Wi-Fi drop, app backgrounded, disk full before and during writing.
    Each failed clearly on both sides and left no partial file.
  - New automated tests: mutation fuzzing of protocol messages, frames, paths and discovery
    records (about 3 million cases with no failures), hostile peers (version 2 peer, full disk,
    unwritable folder, too many entries), same-size edits while sending, and 1,000 small files.
  - Fixed: silent corruption when a file was edited without changing size (`SOURCE_CHANGED`); no
    free-space check; no reply to a newer-version peer; the CLI receiver failing on the phone's
    key check; failed sends that didn't say what or to whom; random transfer order; stale
    "Nearby" entries; raw error text on phones; Xiaomi model-code names. Added 32-bit Android.

## Phase 0 — Decisions and documentation

- [ ] Confirm product name and MVP boundaries
- [ ] Confirm minimum OS versions
- [ ] Choose Rust-to-mobile bridge approach
- [x] Specify protocol state machine and message limits (message limits and error codes done in T-002; state machine done in T-006)
- [x] Specify identity, pairing, and TLS binding (T-004, ADR-006; cryptographic review pending)
- [ ] Create ADRs for major decisions

**Exit criteria:** architecture and protocol are detailed enough to build a two-peer prototype.

## Phase 1 — Rust transfer proof of concept

- [x] Rust workspace and core API (workspace and crate skeletons done in T-001; core API done in T-007)
- [x] Two peers connect over TCP (T-003)
- [x] TLS handshake (T-004)
- [x] Stream a file with bounded memory (T-003)
- [x] Progress and cancellation (T-003)
- [x] SHA-256 verification (T-003)
- [x] Safe temporary write and finalization (T-003)

**Exit criteria:** reliable file transfer between two command-line peers on one OS.

## Phase 2 — Discovery and protocol

- [ ] mDNS/DNS-SD discovery
- [ ] Device metadata and capability negotiation
- [ ] Transfer request and receiver consent
- [ ] Protocol versioning and error codes
- [ ] Manual connection fallback
- [ ] Protocol integration tests

**Exit criteria:** two devices discover, authenticate, request, accept, and transfer.

## Phase 3 — Desktop application

- [x] Tauri + React + TypeScript shell (wired to the core in T-008)
- [x] macOS integration (T-008; unsigned dev builds only)
- [ ] Windows integration
- [ ] Linux integration (core, keychain and cross-OS transfer tested in a container; GUI and LAN discovery not yet)
- [x] Drag-and-drop and file picker (files and folders)
- [x] Receive destination and conflict handling (auto-rename from T-003)
- [x] Transfer list and settings (basic settings; no theme or diagnostics yet)

**Exit criteria:** desktop-to-desktop interoperability across target desktop OSes.

## Phase 4 — Mobile integration

- [x] React Native app shell (Android, T-011)
- [x] Rust core bridge spike (Android; iOS pending)
- [x] Android file selection and sharing (T-011)
- [ ] iOS file selection and sharing
- [ ] Local network permission flows (Android needs none at runtime; iOS pending)
- [x] Receive approval and storage handling (Android, T-011)
- [x] Foreground transfer lifecycle (Android, T-011: screen kept awake; no background work)

**Exit criteria:** mobile-to-desktop and mobile-to-mobile transfer flows work within documented OS constraints.

## Phase 5 — Reliability and hardening

- [x] Large-file tests (T-012: 4 GiB each way, flat memory)
- [ ] Concurrent transfers
- [x] Interrupted connection behavior (T-012: fails clearly, cleans up; no resume)
- [ ] Resume design and implementation, if MVP scope includes it
- [x] Low-storage and permission failures (T-012)
- [x] Malformed-message and path-safety tests (T-012: fixtures and fuzzing)
- [ ] Cross-platform protocol compatibility suite (T-012: macOS, Linux, Android done; Windows and iOS open)

**Exit criteria:** no known data-corruption issues; failures are recoverable and clearly reported.

## Phase 6 — Beta and release

- [ ] App signing and packaging
- [ ] Install/update strategy
- [ ] Privacy and security review
- [ ] User documentation
- [ ] Beta feedback and crash/error triage
- [ ] Release checklist per OS

## Later features

- QR pairing (a QR _add code_ exists since the phone redesign; it finds a device but doesn't pair)
- Clipboard and text sharing
- Trusted-device shortcuts
- Transfer resume
- Internet relay (optional, never required for LAN transfer)
- Advanced folder options (empty folders, links, merge rules)

## Log: phone redesign, QR add code, transfer history (2026-12-22)

- Phone home: a "looking for devices" radar around this phone's avatar, with nearby and paired
  devices as avatars (key glyph, the same pattern as on desktop). A menu (tap "XShare") holds this
  device, Show my code, Transfers, save folder, paired devices, Theme and Clear history (there is
  no separate Settings page). **+** opens Add a device; the refresh button searches again.
- Add a device by scanning the QR add code (PROTOCOL.md §10.9), or by typing its address. A code
  for a different key is refused. Desktop shows its code in Settings › Your code.
- Transfer history kept across restarts (core, `transfer-history.json`, newest 500), grouped by
  device on both apps. Files have Open / Show in folder (desktop) and Open / Share / Show folder
  (phone), or "Moved or deleted". Clear all, or clear per device; files are never deleted.
- Themes (Light, Dark, Catppuccin Latte/Frappé/Macchiato/Mocha, System) and a choosable save
  folder on the phone.
- Transfers screen: All / Received / Sent filters, in-progress cards, finished transfers by day
  (Today, Yesterday, Earlier); tap a row for its files. Device page: In progress / Sent / Received
  tabs and a send bar (gallery, files, folder) at the bottom.
- Speed and time left on both apps (core averages the last 3 seconds of progress).
- Folder transfers on desktop and Android: subfolders kept, links and empty subfolders left out,
  at most 10,000 files. Folders shared in from other apps are not supported yet.
