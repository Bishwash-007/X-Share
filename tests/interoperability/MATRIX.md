# Interoperability matrix (T-012)

Each cell is the **sender → receiver** pair. Every pass was checked by comparing SHA-256 hashes on
both ends, and on the receiver by checking the folder for extra or partial files. Tests ran on
2026-12-21 and 2026-12-22, on one home LAN.

| Sender ↓ / Receiver → | macOS              | Linux              | Android (64-bit)       | Android (32-bit)  | Windows    | iOS       |
| --------------------- | ------------------ | ------------------ | ---------------------- | ----------------- | ---------- | --------- |
| **macOS**             | ✅ loopback, tests | ✅ 3 files, paired | ✅ 4 GiB, 200 MB, more | —                 | not tested | not built |
| **Linux**             | ✅ 3 files         | ✅ CI tests        | ✅ 200 MB              | —                 | not tested | not built |
| **Android (64-bit)**  | ✅ 4 GiB, more     | ✅ 200 MB          | —                      | ✅ 200 MB, paired | not tested | not built |
| **Android (32-bit)**  | —                  | —                  | ✅ 200 MB, paired      | —                 | not tested | not built |
| **Windows**           | not tested         | not tested         | not tested             | not tested        | not tested | not built |
| **iOS**               | not built          | not built          | not built              | not built         | not built  | not built |

"—" means not run as a separate pair. The same code path is already covered by a neighbouring
cell; for example, 32-bit Android ↔ macOS uses the same core as 64-bit Android ↔ macOS.

**Every platform that was tested has been both a sender and a receiver.** Windows was skipped by
decision (T-009), and iOS has not been built (T-010).

## Devices

| Role           | Device                                                   | Network                  |
| -------------- | -------------------------------------------------------- | ------------------------ |
| macOS          | Mac, macOS 15 (Darwin 24.6), `xshare-cli` and app        | Wi-Fi 5 GHz              |
| Linux          | Ubuntu 24.04 in Docker Desktop on that Mac, `xshare-cli` | via the Mac (by address) |
| Android 64-bit | Samsung Galaxy A15 5G (SM-A156E), Android 14, One UI     | Wi-Fi 5 GHz              |
| Android 32-bit | Xiaomi Redmi 9C (M2006C3MG), Android 10, MIUI 12, armv7  | Wi-Fi 2.4 GHz            |

## Results in detail

| Pair                    | What                                          | Result                                                                |
| ----------------------- | --------------------------------------------- | --------------------------------------------------------------------- |
| macOS → Android 64      | 4 GiB file, unpaired, CLI to app              | ✅ 163 s, ~25 MiB/s; app memory flat (~330 MB PSS); hash matches      |
| Android 64 → macOS      | 4 GiB file from the system picker             | ✅ ~183 s, ~23 MiB/s; app memory flat (~360 MB PSS); hash matches     |
| Linux → Android 64      | 200 MB, unpaired                              | ✅ hash matches                                                       |
| Android 64 → Linux      | 200 MB, device added by address               | ✅ hash matches (after the fixes below)                               |
| macOS ↔ Linux           | 3 files each way; pairing; paired-only send   | ✅ `linux/cross-os.sh`, rerun 2026-12-22                              |
| Android 64 ↔ Android 32 | pairing by address, 6-digit code              | ✅ same code on both (590 019); survives restart and reinstall        |
| Android 64 → Android 32 | 200 MB, paired                                | ✅ ~41 s including the copy to Downloads (2.4 GHz link); hash matches |
| Android 32 → Android 64 | 200 MB, paired; same name already on receiver | ✅ saved as `linux-200m (1).bin`, original untouched; hash matches    |

## Failure cases on real devices

| Case                                             | Result                                                                                     |
| ------------------------------------------------ | ------------------------------------------------------------------------------------------ |
| Wi-Fi off on the receiving phone (Mac → A15)     | ✅ Mac: `TIMEOUT` after 30 s. Phone: "The connection dropped…". No partial file            |
| Wi-Fi off on the receiving phone (A15 → Redmi)   | ✅ both show "The connection dropped…" (sender fixed, see below). No partial file anywhere |
| Receiving app sent to the background             | ✅ Mac: `CONNECTION_LOST` within 15 s. Phone: explains Android paused it. No partial file  |
| Linux receiver, offer larger than free space     | ✅ refused before any byte: `INSUFFICIENT_SPACE`, folder empty                             |
| Linux receiver, disk fills mid-write (3 at once) | ✅ all three fail with `INSUFFICIENT_SPACE` ("No space left on device"); folder empty      |
| Phone and Redmi on different Wi-Fi bands         | ⚠️ discovery does not cross bands on this router; **Add by address** works (see below)     |

## Found and fixed during T-012

Each fix has an automated test that fails without it.

- A file edited while being sent without changing its size was reported as a success, with mixed
  old and new content. Now `SOURCE_CHANGED`.
- No free-space check before receiving. Now refused up front with 32 MiB headroom.
- A receiver gave no reply to a newer-version peer. Now answers `UNSUPPORTED_VERSION`, on both the
  CLI path and the apps' path (`accept_inbound`).
- "Add by address" on the phone closed its key-check connection without a TLS close, and the CLI
  receiver treated that as its one transfer and failed. The phone now closes cleanly, and the CLI
  keeps listening after connections that never ask to transfer.
- A send that failed while connecting showed "files · 0 B · unknown device". It now names the
  files, size and device.
- The transfer list was in random order. Now newest first.
- Unpaired devices that went offline stayed in "Nearby". Now removed.
- A phone sender showed raw engine text ("timed out after 30s"). Now a plain sentence; also added
  messages for `PERMISSION_DENIED` and `UNSUPPORTED_VERSION`.
- Xiaomi phones were named by model code ("M2006C3MG"). Now "Redmi 9C" (from the Bluetooth name).
- 32-bit Android phones could not run XShare. The core is now built for `armeabi-v7a` too.

## Known gaps

- **Windows and iOS:** not tested.
- **Discovery across Wi-Fi bands:** this router does not forward mDNS between its 2.4 GHz and
  5 GHz networks, so the Redmi (2.4 GHz only) and the A15 (5 GHz) do not see each other. Direct
  connections work. Users need **Add by address** in this case.
- **A phone that receives a pairing does not learn the sender's address.** The Redmi listed the
  A15 as "Not seen on this network" until it added the A15 by address.
- **An offline paired device shows "Device"** instead of its platform.
- **CLI `--device` needs the exact display name.**
- **Android 9 and older**, and other Android vendors, are untested.
