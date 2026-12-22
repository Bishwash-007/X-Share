# Phone home redesign, QR add, drawer, and transfer history — design

Status: draft for approval · 2026-12-22

## Intent

The phone app's home screen is a long settings-style list. The user wants it to feel like a
nearby-sharing app: open it, see devices appear, tap one. Adding a device should not mean typing
an IP address. Everything that is not "find a device" moves into a drawer. Received and sent
files should be findable later, grouped by the device they came from or went to, with a way to
open each file or get to its folder.

## Goals

1. **Home = searching.** A calm "ping" animation, nearby and paired devices as avatars, and a
   tap takes you to the device.
2. **Add by code.** A **+** in the top bar opens "Add a device". The phone scans the other
   device's QR code, and typing the address is only a fallback.
3. **Drawer.** Tapping **XShare** (top left) opens a drawer with this device, its code, paired
   devices, transfers, theme, and settings.
4. **History that survives restarts**, grouped by device, on the phone and the desktop.
5. **Per-file actions.**
   - Phone: Open, Share, Show folder.
   - Desktop: Open, Show in folder.

## Non-goals

- Pairing by QR. Scanning only finds and connects to the device. Trust still needs the 6-digit
  code comparison. (Decided with the user; SECURITY.md and IDENTITY_AND_PAIRING.md §41 say a
  code that only carries an address/ID is not secure pairing.)
- Scanning on the desktop. Desktops show their code; phones scan it. Phones show theirs too, so
  phone-to-phone works.
- Swipe-from-edge to open the drawer. It would need two new native libraries; tapping the title
  and the back button cover it.
- iOS, Windows. Unchanged from the roadmap.

## Anti-goals

- History is never sent anywhere. It is never shared with the peer and never put into logs.
- Clearing history never deletes the user's files.
- The QR code never contains anything secret. Anyone who sees it learns only what discovery
  already announces: name, device ID and address.

## Decisions

### Phone home

```
┌──────────────────────────────┐
│ ☰ XShare                 ＋ │   title opens the drawer; + opens Add a device
│                              │
│         ((  ◉  ))            │   ping rings around your own avatar
│   Looking for devices…       │   static rings when the phone's "reduce motion" is on
│                              │
│  [glyph]   [glyph]   [glyph] │   nearby + paired devices: key glyph avatar,
│  Mac      Redmi 9C   Laptop  │   name, platform icon; "Paired" mark on trusted ones
│                              │
│ ↑↓ 1 transfer in progress  › │   only while something runs
│ ● Visible to nearby devices  │   switch stays on home (it decides whether others see you)
└──────────────────────────────┘
```

- **Avatars** use the desktop's key glyph (`apps/desktop/src/ui/Glyph.tsx`), moved into
  `@xshare/design-system` so one device looks the same on both apps. This is a pure function of
  the device ID.
- **Empty state:** "No devices yet. Open XShare on another device, or tap + to add one."
- A paired device that is not nearby still shows, dimmed, under "Paired". Blocked devices don't
  show on home.

### Add a device (the **+** screen)

- The camera viewfinder comes first, with the hint "Scan the code shown in XShare on the other
  device".
- Below it: **Type an address instead**, the existing field.
- Camera permission is asked only when this screen opens. If it's denied, the screen says so
  plainly, offers the typed address, and links to app settings.
- After a scan: connect to the address(es) in the code. If the device that answers has a
  different device ID than the code, **refuse**: "This isn't the device in the code. Nothing was
  added." On success, open the device page, where Pair works as today.

### Show my code (drawer → "Show my code"; desktop Settings → "Show my code")

**QR payload**, decided here because PRD §125 leaves it open:

```
xshare://add?v=1&id=<64 hex device ID>&a=<ip:port>[&a=<ip:port>…]&n=<display name>
```

- `v` must be `1`. `id` must be 64 lowercase hex characters. There are 1–4 `a` entries, each a
  socket address. `n` is optional and display-only (shown as "Adding <n>…").
- Unknown parameters are ignored, so later versions can add some.
- Anything else is rejected with "This isn't an XShare code."
- The core gains `local_addresses()`: the LAN IPv4/IPv6 addresses it is listening on, without
  loopback or link-local, best first. The phone has nowhere to show its address today, so this
  is required.
- The screen also shows the address as text and the key fingerprint, so a person can compare it.
- Parsing and validating the payload live in Rust (`xshare-protocol` or core), so both apps use
  one implementation and fuzz tests cover it.

### Drawer (phone)

Built with React Native's `Modal` and `Animated`, so there's no new native dependency. It slides
in from the left over a dimmed background. When reduce motion is on, it appears without the
slide. It closes on a background tap, Back, or picking an item.

Contents, top to bottom:

- This device: avatar, name, fingerprint.
- Show my code.
- Transfers.
- Paired devices (avatars; tap opens the device page).
- Theme (shows the current one, opens Appearance).
- Settings.

### Transfer history (Rust core, both apps)

- **Where:** the core keeps finished transfers in `transfer-history.json` in `data_dir`. It is
  written atomically, like the trust store. With no `data_dir` it stays in memory, as tests do.
- **When:** each transfer is written once it ends: completed, failed, cancelled, rejected or
  expired. Active transfers are not persisted, since there's no resume.
- **What each record holds:**
  - transfer ID and direction
  - the peer's device ID, plus its name and platform at the time
  - the end time (Unix ms) and the final state
  - the error code, if any
  - the files, each with name and size, plus a `location` once known
- **Limit:** at most 500 transfers. The oldest are dropped first.
- **`location`:** an opaque platform string, filled in by the adapter after the file is saved.
  - Android: the content URI from MediaStore or the chosen folder.
  - Desktop: the final file path.
  - Sent files on the desktop get their source path. Sent files on the phone have no location,
    because picked URIs don't stay readable.
  - New core call: `record_file_locations(transfer_id, [(file name, location)])`.
- **Restart:** `list_transfers` returns live transfers plus history, newest first, so both apps
  show the past after a restart.
- **Clearing:**
  - `clear_history()` (Settings → "Clear transfer history", with a confirm).
  - `forget_history(device_id)` (device page → "Clear history with this device").
  - Neither deletes files.
- **Backups:** the history holds file names, so on Android it is kept out of cloud backup. The
  builder chooses the mechanism: backup rules, or the no-backup directory.

### Files grouped by device

- **Device page (both apps):** that device's transfers, newest first. Each one is a group with a
  header showing "Received" or "Sent", the time ("Today 13:24" / "22 Dec"), the status icon and
  the total size. The files are listed under it with their actions.
- **Transfers screen:** sections per device (avatar + name), each with its transfers.
  "In progress" stays at the top as today.

### Per-file actions

- **Phone, received file:**
  - **Open:** today's app chooser.
  - **Share:** Android's share sheet.
  - **Show folder:** opens the folder the file is in, in the Files app. If no app can open
    folders, it shows "Your Files app can't open folders directly. Look in <folder>."
- **Desktop:** **Open** (default app) and **Show in folder**, which reveals the file selected
  (`revealItemInDir`). These work for received files and for sent files that still exist.
- A file that was moved or deleted shows "Moved or deleted" instead of actions. It's checked
  when the group is shown.

## Approaches considered

| Area | Picked | Rejected, and why |
|---|---|---|
| Drawer | `Modal` + `Animated` | `@react-navigation/drawer` brings gesture-handler and reanimated native modules for the swipe alone. |
| History store | Rust core JSON next to the trust store | Per-app storage would duplicate logic in two UIs, against "React/RN are presentation only". |
| Scanner | `expo-camera`'s barcode scanning (SDK-matched) | A custom ML Kit module means more native code for the same result. |
| QR drawing | `react-native-qrcode-svg` (phone, uses the already-installed SVG), `qrcode` (desktop) | Drawing QR by hand is pointless. |
| QR meaning | Find and connect, with a key check | Pairing by QR: the user chose to keep the code comparison. |

## Constraints carried over

- Status words use text colours, and icons carry status colour (contrast contract).
- Every icon-only button has an accessible label.
- The user's save-folder choice and theme are respected everywhere a folder or colour appears.
- Nothing is committed. New native dependencies (expo-camera) need a rebuild and install on both
  phones.
- The rest of the previous plan's Task 7 (screenshot pass of all themes, docs) is folded into
  this work's final pass, since these screens change.

## Left to the builder

- Ring timing and sizes, avatar grid layout, and where "Paired" sits on an avatar.
- The exact history JSON field names (documented in RUST_CORE_API.md).
- How Android keeps the history out of backup.
- Whether `local_addresses` uses `if-addrs` or the OS's interface list, as long as it is tested.
