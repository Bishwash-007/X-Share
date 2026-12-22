# Phone home redesign, QR add, drawer, and history — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A searching-style phone home with device avatars, a drawer, adding devices by QR,
transfer history grouped by device on both apps, and per-file Open / Share / Show folder actions.

**Architecture:**
- Rust owns everything that isn't drawing:
  - the QR payload (parse and format)
  - the local addresses
  - connect-from-code with the key check
  - the persisted history
  - received-file locations on the desktop
- The FFI and Tauri layers only expose these.
- The phone UI moves to a drawer + home layout made of React Native primitives, plus two
  libraries: `expo-camera` to scan and `react-native-qrcode-svg` to draw codes.
- The desktop draws its code with `qrcode`.

**Tech Stack:** Rust (core, protocol, ffi/UniFFI), Tauri 2 + React, Expo SDK 58 / React Native,
Kotlin.

**Spec:** `docs/superpowers/specs/2026-12-22-phone-home-qr-history-design.md`

## Global Constraints

- QR payload: `xshare://add?v=1&id=<64 lowercase hex>&a=<ip:port>` (1–4 `a`), optional `n`.
  Unknown params are ignored. Anything else gets "This isn't an XShare code."
- Scanning never pairs. A device-ID mismatch is refused with "This isn't the device in the code.
  Nothing was added."
- History: `transfer-history.json` in `data_dir`, written atomically, terminal transfers only,
  500 max (oldest dropped), never sent or logged. Clearing never deletes files.
- Exact copy:
  - "No devices yet. Open XShare on another device, or tap + to add one."
  - "Scan the code shown in XShare on the other device"
  - "Your Files app can't open folders directly. Look in <folder>."
  - "Moved or deleted"
- Status words use text colours, icons carry colour, and every icon-only button has a label.
- Reduce motion: the ping rings are static and the drawer appears without sliding.
- Nothing is committed. New npm/crate dependencies only as named here.
- Android builds use `JAVA_HOME=~/.gradle/jdks/eclipse_adoptium-17-aarch64-os_x.2/jdk-17.0.21.1+2/Contents/Home`.

## Review Focus

1. A QR string with extra or odd params, IPv6 addresses, a name with `&` or `%`, or more than 4
   addresses: parse it strictly and never panic (unit tests + proptest in Task 1).
2. The history file is corrupt or written by a newer version: start with empty history and keep
   the bad file aside instead of crashing (Task 2 test).
3. A transfer ends while the app is closing: the history write is atomic, so there's never a
   half file (Task 2 test via the temp+rename path).
4. A history file whose location no longer exists: show "Moved or deleted" instead of a dead
   button (Tasks 5 and 7).
5. Camera permission denied or no camera: the typed address still works (Task 7 device check).

---

### Task 1: QR payload and local addresses (Rust)

**Files:** Create `crates/protocol/src/add_code.rs` (export from `lib.rs`). Modify
`crates/core/src/core.rs`, `crates/core/Cargo.toml` and the workspace `Cargo.toml`: `if-addrs`
at the version already in `Cargo.lock` (0.15.0, so no new download).

**Interfaces (produces):**
- `pub struct AddCode { pub device_id: String, pub addresses: Vec<SocketAddr>, pub name: Option<String> }`
- `AddCode::parse(s: &str) -> Result<AddCode, AddCodeError>` and `AddCode::to_uri(&self) -> String`.
  `to_uri` percent-encodes `n`. The input is at most 1024 bytes. The name is validated with
  `validate_display_name`.
- `XShareCore::local_addresses(&self) -> Vec<String>`: listening-port socket addresses on
  non-loopback, non-link-local interfaces, IPv4 first. Empty when not receiving.
- `XShareCore::my_add_code(&self) -> Result<String, CoreError>`: `InvalidInput` "Turn on
  visibility to show your code" when not receiving.
- `XShareCore::connect_from_code(&self, code: &str) -> Result<DeviceSummary, CoreError>`:
  parse (`InvalidInput` "This isn't an XShare code."), then `connect_manual` on each address in
  order until one answers, then compare IDs (`AuthenticationFailed` with the spec text).

- [ ] Tests first, in `add_code.rs` and a new `crates/core/tests/add_code.rs`:
  round-trip; IPv6 `[::1]:47800`; name with `&`/`%`/emoji; reject a wrong scheme, `v=2`, a short
  id, uppercase hex, 0 or 5 addresses, and >1024 bytes; unknown param ignored; proptest
  `parse` never panics. Core: `connect_from_code` with a matching code connects (two in-process
  cores, as in `mock_adapter.rs`), and with another device's ID it's refused and nothing is added.
  `my_add_code` fails before `start_receiving`, then succeeds and parses back to our ID.
- [ ] Run `cargo test -p xshare-protocol add_code && cargo test -p xshare-core --test add_code`.
  Expected: FAIL (missing).
- [ ] Implement, then run the same. Expected: PASS. Then clippy with `-D warnings`.

### Task 2: Persisted history (Rust core)

**Files:** Create `crates/core/src/history.rs`. Modify `core.rs`, `types.rs`, `lib.rs`, and
`docs/RUST_CORE_API.md`.

**Interfaces (produces):**
- `types.rs`: `TransferSnapshot.ended_at_ms: Option<u64>` and `FileSummary.location: Option<String>`.
  Both are serde camelCase, skipped when `None`.
- `history.rs`:
  - `HistoryStore::open(path) / in_memory()`
  - `record(&TransferSnapshot)`: inserts, or replaces the same ID
  - `set_locations(id, &[FileLocation])`
  - `list() -> Vec<TransferSnapshot>` (newest first)
  - `clear()` and `forget(device_id)`
  - On-disk form: `{ "version": 1, "transfers": [...] }`, with a 500 cap.
- Core:
  - The event pump records each transfer on a terminal `StateChanged`, with `ended_at_ms` = now.
  - A successful receive sets each file's location to its saved path (from `ReceiveOutcome.files`).
  - `create_transfer(paths)` keeps the source paths and records them as locations for sends.
  - `list_transfers` merges the registry (live, which wins) with history, deduplicated by ID,
    newest first, and fills locations from history.
  - `record_file_locations(transfer_id, Vec<FileLocation { name, location }>)`
  - `clear_history()` and `forget_history(device_id)`
- A corrupt or unknown-version file is renamed to `transfer-history.json.bad` and history starts
  empty, with a `CoreWarning`.

- [ ] Tests first, in `crates/core/tests/history.rs`:
  - a finished loopback transfer appears in `list_transfers` after shutting down and
    re-initializing with the same `data_dir`, including its receive locations
  - the 501st entry drops the oldest
  - `forget_history` removes only that device
  - `clear_history` empties it, and the files still exist
  - corrupt JSON gives empty history plus a `.bad` file
  - `record_file_locations` replaces the locations
  - no `.tmp` is left after a write
- [ ] Run `cargo test -p xshare-core --test history`. Expected: FAIL. Implement. Then PASS, and
  `cargo test --workspace` stays green.

### Task 3: Bridges and shared types

**Files:**
- `crates/ffi/src/lib.rs`
- `packages/types/src/*`: `endedAtMs?`, `FileSummary.location?`
- `apps/desktop/src-tauri/src/commands.rs` plus registration in `lib.rs`
- `apps/desktop/src/platform/*` (bridge)
- `apps/mobile/modules/xshare-core/index.ts` and the Kotlin module
- `scripts/build-android-core.sh` output: regenerated bindings

**Interfaces (produces), on both bridges:**
- `localAddresses(): string[]`
- `myAddCode(): string`
- `connectFromCode(code): DeviceSummary`
- `recordFileLocations(id, [{name, location}])`
- `clearHistory()`
- `forgetHistory(deviceId)`
- Desktop only: `openPath(path)`, via the opener plugin (`openPath`).
- Phone only:
  - `shareFile(uri)` (ACTION_SEND chooser)
  - `showFolder(uri)`: ACTION_VIEW on the parent document/tree URI with
    `vnd.android.document/directory`. It returns `false` when no app handles it, and never throws.
  - `fileExists(uri)`
- Kotlin calls `recordFileLocations` after each export, with the URIs from `SavedFile`.
- `app.json`: `android.allowBackup: false`. This keeps history and the key blob out of cloud
  backup.

- [ ] Run typecheck in all packages, `cargo test --workspace`, and the desktop vitest (the mock
  bridge gains the new functions). Expected: clean.

### Task 4: Shared avatar glyph

**Files:** Move the pattern from `apps/desktop/src/ui/Glyph.tsx` to
`packages/design-system/src/glyph.ts`. Desktop `Glyph.tsx` renders from it. Create
`apps/mobile/src/Avatar.tsx` (react-native-svg).

**Interfaces:** `glyphCells(deviceId: string): { cells: boolean[][]; hue: number }`. It must give
exactly the desktop's current output. The existing desktop test "draws the same pattern for the
same key and a mirrored grid" moves to design-system, plus a fixed-ID snapshot taken before the move.

- [ ] Snapshot test first (written against the old desktop code), then move, then all tests green.

### Task 5: Desktop UI

**Files:**
- `SettingsView.tsx`: "Your code" with a QR SVG from `qrcode` (new dependency), the addresses
  as text, and "Clear transfer history" with a confirm.
- `DevicePanel.tsx`: history groups, plus "Clear history with this device".
- `ActivityView.tsx`: grouped by device.
- New `FileActions.tsx`: Open / Show in folder, or "Moved or deleted".

- [ ] Tests first (vitest):
  - the QR renders an `<svg>` for `myAddCode`
  - a finished transfer with a location shows Open and Show in folder, which call
    `openPath` / `showFolder` with that path
  - without a location: no buttons
  - Activity groups two devices under their names
  - Clear history asks first, then calls `clearHistory`
- [ ] Run them: FAIL. Implement: PASS. Then typecheck, lint and format.

### Task 6: Phone drawer, home and add screen

**Files:**
- `app/_layout.tsx`: the header title is a button that opens the drawer, and the right side is a
  **+** `IconButton` labelled "Add a device".
- `src/Drawer.tsx`
- `app/index.tsx`: the redesign
- `src/Radar.tsx`: rings, using `AccessibilityInfo.isReduceMotionEnabled`
- `app/add.tsx`: the scanner, using `expo-camera` `CameraView` with
  `barcodeScannerSettings={{ barcodeTypes: ["qr"] }}`, plus the typed fallback
- `app/my-code.tsx`: `react-native-qrcode-svg`
- `app.json`: the expo-camera plugin with the permission text "XShare uses the camera only to
  scan another device's code."
- Install with `npx expo install expo-camera react-native-qrcode-svg`.

- [ ] Checks: typecheck, lint, and `expo export` bundles.
- [ ] Rebuild and install on the A15 (and the Redmi if connected).
- [ ] Device checks:
  - the drawer opens from the title and closes on background tap and Back
  - the Mac's code (desktop Settings) scans and adds the Mac
  - scanning a code whose ID was edited is refused
  - camera denied leads to the typed address
  - the A15 shows its code, and the Redmi scans it (if connected)
  - with reduce motion on, the rings are static

### Task 7: Phone history and file actions

**Files:**
- `src/TransferRow.tsx`, which becomes a transfer group with file rows
- `app/activity.tsx`, grouped by device
- `app/device/[id].tsx`: history plus "Clear history with this device"
- `app/settings.tsx`: "Clear transfer history" with a confirm
- `src/FileActions.tsx`: Open / Share / Show folder, or "Moved or deleted" via `fileExists`

- [ ] Checks: typecheck and lint. Device checks:
  - receive 2 files, kill and restart the app: both are listed under the device with Open,
    Share and Show folder working
  - delete one in the Files app: it shows "Moved or deleted"
  - Clear history with that device: it's gone, and the files still exist
  - Clear all history works

### Task 8: Final pass

- [ ] Visual pass:
  - 7 themes × home, drawer, device, transfers on the A15, combined into contact sheets
  - Light and Mocha on the Redmi
  - System follows dark mode live
  - the desktop in 3 themes
  - The previous plan's Task 7 is folded in here.
- [ ] Docs:
  - `docs/PROTOCOL.md`: the QR payload
  - `docs/IDENTITY_AND_PAIRING.md`: the QR is decided, and it doesn't pair
  - `docs/RUST_CORE_API.md`
  - `docs/PLATFORM_SUPPORT.md`: save folder, history, camera, JDK 17 note
  - `docs/ADR/ADR-003-mobile-bridge.md`: new functions
  - `README.md` and `docs/ROADMAP.md`
- [ ] Full checks: `cargo test --workspace`, clippy, fmt, design-system and desktop vitest,
  typecheck, lint, format:check, and the Android unit tests.
- [ ] Cleanup:
  - test files and folders on the phones, and their media rows
  - stop Metro and any dev servers
  - restore the user's theme and save-folder choice
  - leave everything uncommitted
