# Platform Support Matrix

**Status:** Planning matrix below; what has been tested so far is in "Desktop status".

| Capability          | macOS                               | Windows                       | Linux                          | Android                                       | iOS                                            |
| ------------------- | ----------------------------------- | ----------------------------- | ------------------------------ | --------------------------------------------- | ---------------------------------------------- |
| Desktop/mobile UI   | Tauri                               | Tauri                         | Tauri                          | React Native                                  | React Native                                   |
| LAN discovery       | mDNS + permissions/network checks   | mDNS + firewall checks        | mDNS + firewall checks         | Native bridge + local network                 | Local network permission + native integration  |
| File selection      | Native dialog                       | Native dialog                 | Native dialog                  | Storage Access Framework                      | Files/document picker                          |
| Save destination    | User-selected folder                | User-selected folder          | User-selected folder           | SAF / app storage                             | Document picker / app storage                  |
| Share integration   | Drag/drop, open/share support       | Drag/drop, shell integration  | Drag/drop, desktop integration | Share intents                                 | Share sheet                                    |
| Background receiver | Feasible with desktop service       | Feasible with desktop service | Feasible with desktop service  | OS-limited; validate foreground service needs | Strongly constrained; validate supported modes |
| Notifications       | Native notifications                | Native notifications          | Desktop environment dependent  | Native notifications                          | Native notifications                           |
| Packaging           | App bundle / signing / notarization | Installer / signing           | AppImage/deb/rpm strategy      | APK/AAB                                       | Xcode signing / App Store                      |

## Desktop status (T-009, 2026-12-21)

What has actually been run. "Tested" means executed and passed, not just compiled.

| Check                                                   | macOS 15 (arm64)                   | Linux (Ubuntu 24.04 arm64, Docker)           | Windows                         |
| ------------------------------------------------------- | ---------------------------------- | -------------------------------------------- | ------------------------------- |
| Workspace build, clippy, all Rust tests (97)            | Tested                             | Tested                                       | CI configured, never run        |
| Desktop crate (Tauri + adapter tests) builds and passes | Tested                             | Tested (headless; window not opened)         | CI configured, never run        |
| Desktop app UI: pair, send, receive                     | Tested (two instances, one Mac)    | Not tested (no display in the container)     | Not tested                      |
| OS keychain identity persists                           | Tested (Keychain)                  | Tested (Secret Service via gnome-keyring)    | Not tested (Credential Manager) |
| Cross-OS send and receive (TLS, SHA-256 checked)        | Tested with Linux, both directions | Tested with macOS, both directions           | Not tested                      |
| Cross-OS pairing (same code on both sides)              | Tested with Linux                  | Tested with macOS                            | Not tested                      |
| LAN discovery (mDNS)                                    | Tested on one machine              | Not tested (mDNS does not cross into Docker) | Not tested                      |
| Physical two-device LAN                                 | Pending (T-005)                    | Pending                                      | Pending                         |

The cross-OS checks are scripted in `tests/interoperability/linux/cross-os.sh`; peers connect by
address there, which is the documented fallback when discovery is unavailable. Windows is not
covered by this round of testing; it is not supported until it is.

### Firewall and permissions

- **macOS.**
  - XShare listens on TCP 47800 (or a random port if that one is busy) and uses mDNS (UDP 5353).
  - With the application firewall on, an unsigned build may be blocked from incoming connections
    until the user allows it. (Signed builds have not been tried yet.)
  - macOS 15 asks for **Local Network** access the first time XShare browses, announces or
    connects on the LAN. The bundle declares `NSLocalNetworkUsageDescription` and
    `NSBonjourServices` (`_xshare._tcp`) in `apps/desktop/src-tauri/Info.plist`, so the prompt
    explains itself and browsing is allowed once granted.
  - A rebuilt or re-signed binary can trigger a Keychain "allow access" prompt at launch. The app
    waits until it is answered.
- **Linux.**
  - If a host firewall is enabled (ufw, firewalld), allow TCP 47800 inbound and UDP 5353 for mDNS,
    or use manual addresses.
  - Discovery also needs multicast to be permitted on the network.
  - The device key needs a running Secret Service provider (GNOME Keyring, KWallet, or another
    implementation) with an unlocked collection.
  - Without one, the CLI fails with a keychain error (`--ephemeral-identity` is the test-only
    workaround). From the code, the desktop app will also fail to start without one (not tried yet); this is a known limitation.
- **Windows (untested).**
  - Windows Defender Firewall asks on the first listen; the user must allow Private networks.
  - The installer should add an inbound rule for the app.
  - Discovery may not work on networks marked Public.

### Packaging notes

- **macOS.**
  - `pnpm build:desktop` produces an `.app`/`.dmg`.
  - Distribution needs a Developer ID signature and notarization, which is not set up. Unsigned
    builds trip Gatekeeper.
- **Linux.**
  - Tauri builds `.deb`, `.rpm` and AppImage.
  - Runtime needs WebKitGTK 4.1, plus a Secret Service provider (not declared as a package
    dependency yet).
  - Building the whole workspace with tests needs about 4 GB of RAM at 4 parallel jobs. In a 4 GB
    VM the linker can run out of memory; use `CARGO_BUILD_JOBS=2`.
- **Windows (untested).**
  - Tauri builds MSI/NSIS installers.
  - WebView2 is required (Tauri can bundle the bootstrapper).
  - Code signing is not set up.

### Known limitations

- Manual addresses must be an IP and port (`192.168.1.20:47800`), not a host name.
- Folders are sent with everything inside them, subfolders included. Empty subfolders and links
  are left out.
- The desktop app keeps receiving only while it is open; there is no background service or tray.

## Platform-specific risks

### macOS

- Local Network privacy permission. Signed bundles must declare `_xshare._tcp` in `NSBonjourServices` (ADR-005).
- Application firewall: unsigned builds may be blocked from multicast and incoming connections until allowed
- App sandbox and file access scope
- Code signing and notarization
- Sleep and network interface changes

### Windows

- Windows Defender Firewall prompts/rules
- Network profile differences
- Installer and signing
- Interface and adapter changes

### Linux

- Firewall configuration differences
- mDNS daemon availability and configuration
- Desktop environment variation
- Package formats and filesystem permissions

## Mobile bridge status (T-010, 2026-12-22)

Android only; iOS is not built yet. Tested on a Samsung Galaxy A15 5G (Android, arm64) with a
debug development build. How the bridge works is in ADR-003.

**Verified on the phone:**

- The core starts.
- Commands return results, and core events reach JavaScript.
- A TLS connection to a Mac over Wi-Fi works, with key verification.
- Shutdown, restart and JavaScript reload all work.
- Errors keep the core's error codes.

**Build:**

- Needs the Android SDK with API 37, Build-Tools 37.0.0, NDK 27.1.12297006 and CMake 3.22.1
  (Gradle installs CMake itself).
- Run `scripts/build-android-core.sh` first, then `expo run:android`.
- Gradle 9.4.1 ran on the JDK 25 bundled with IntelliJ IDEA (`JAVA_HOME`). JDK 17 was not tried.
- The first build took about 17 minutes.

The spike limits listed at T-010 (memory-only identity, no discovery, no pairing or transfers)
are resolved by T-011 below.

## Android app status (T-011, 2026-12-22)

Same phone and build setup as above. Design details are in ADR-003 and ADR-005; the test log is in
`ROADMAP.md` (T-011).

**Works on the phone:**

- Discovery both ways with desktop, through Android NSD.
- Pairing by 6-digit code. Identity and pairings persist across restarts and reinstalls (until the
  app's data is cleared).
- Sending from the system file picker, or by sharing files into XShare from any app.
- Receiving with an accept/decline dialog. Accepted files land in `Download/XShare`.
- Progress, cancel, decline, and clear failure messages.

**Added with the phone redesign (2026-12-22):**

- **Save folder.** Received files go to `Download/XShare` unless the user chooses a folder (Android
  folder picker, permission kept across restarts). If that folder is deleted or its permission
  revoked, files go to `Download/XShare` and the user is told.
- **Transfer history** is kept in app storage across restarts. App data is excluded from Android
  cloud backup (`allowBackup=false`), so history and the key file never leave the phone.
- **Camera** is used only on the Add a device screen, to scan an add code. It is asked for on
  first use there. If it's refused, typing the address still works. No microphone permission.
- **Show folder** opens the folder in the Files app where the phone allows it. Otherwise XShare
  names the folder to look in.
- **Building** the Android app needs JDK 17 (Gradle 9.4.1 rejects newer class files, and
  IntelliJ's bundled runtime lacks `jlink`).

**Limits:**

- **Foreground only.** XShare keeps the screen awake while a transfer runs. If the user leaves the
  app and Android suspends it, the transfer fails and must be sent again. Background transfer is
  not supported and not claimed.
- **Visible only while open.** The phone announces itself and accepts connections only while the
  app is open and "Visible" is on.
- **ARM only.** `arm64-v8a` and 32-bit `armeabi-v7a` are built (32-bit added in T-012 and tested
  on a Redmi 9C running Android 10). x86 emulators are not supported.
- **Android 9 and older** save to the app's own external Downloads folder, not the shared one
  (no MediaStore Downloads there). Not tested: the test phone runs Android 14.
- **Received files briefly need double space** while they are copied to Downloads.
- **Clearing app data or reinstalling with data removed** creates a new identity; peers must pair
  again.
- **Providers that hide file size** (rare) are copied to the app cache before sending.
- **A Rust panic crashes the app.** The release profile uses `panic = "abort"`, so a panic ends the
  app instead of becoming an error. Panics are bugs, but this is worth revisiting before beta.
- **Folders.** A folder picked with the folder icon is sent with its subfolders. Received
  folders are recreated inside Downloads/XShare (or the chosen save folder). Files shared into
  XShare from other apps are still files only.
- **Gallery.** The photo icon opens Android's photo picker on Android 13 and later. Older versions
  open the document picker limited to photos and videos.
- **Phone to phone works** (T-012): Galaxy A15 (Android 14) ↔ Redmi 9C (Android 10), both
  directions, paired. Other vendors and Android 9 and older are not tested.
- **Discovery can fail across Wi-Fi bands.** On the test router, devices on the 2.4 GHz and 5 GHz
  networks of the same Wi-Fi name did not see each other (mDNS was not forwarded between bands);
  direct connections worked. **Add by address** is the fallback. This is a router behaviour, so
  XShare cannot fix it.
- **A phone that receives a pairing does not learn the sender's address.** To send back, it has
  to add the other device by address, unless discovery finds it.
- **MIUI (Xiaomi)** blocks app installs over USB until "Install via USB" is turned on in Developer
  options; this only affects development builds.
- **Names appear only after a session.** A device added by address shows as "Unknown device" until
  pairing or a transfer exchanges names. This is the core's behaviour on desktop too.

### Android

- Nearby/local network and Wi-Fi permissions vary by API level
- Discovery through `NsdManager`, or a `MulticastLock` for raw mDNS (ADR-005)
- Storage Access Framework and scoped storage
- Background execution limits
- Foreground service requirements for sustained transfers
- OEM battery optimization behavior

### iOS

- Local network privacy prompt and Bonjour service declarations
- Raw multicast needs the `com.apple.developer.networking.multicast` entitlement. Use Bonjour (`NWBrowser`) through the platform adapter (ADR-005)
- App lifecycle and background execution limits
- Security-scoped document access
- App Store signing and distribution constraints
- Receiver availability may require app to remain active

## Release rule

A platform is supported only after its permissions, discovery, send, receive, interruption, storage, and packaging paths have been tested on real hardware or a representative OS environment.
