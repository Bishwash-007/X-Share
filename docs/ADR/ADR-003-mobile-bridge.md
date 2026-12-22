# ADR-003: Shared Rust core and mobile bridge strategy

- Status: Accepted. Android used by the mobile app (T-010 spike, extended in T-011). iOS is not
  built yet.
- Date: 2026-12-21 (T-011 update: 2026-12-22)

## Context

The mobile app is React Native (Expo SDK 58, development builds). The guardrails require that
desktop and mobile use the same Rust protocol implementation, and that React Native is only a
presentation layer. So the app must call `xshare-core` in-process. Options considered:

- **Hand-written JNI (Android) plus a C ABI and Swift glue (iOS).** Full control, no generator. The
  cost is `unsafe` code on both sides and two separate glue layers to keep in step with the core.
- **UniFFI** (Mozilla). Generates type-safe Kotlin and Swift from one annotated Rust interface,
  including async functions and callback interfaces, and it is used in shipping apps.
- **A JS-facing binding (JSI/C++, or a React Native Rust module generator).** This removes a hop,
  but it ties the core to React Native internals that change between React Native versions.

## Decision

- **UniFFI 0.33** in a new crate, `crates/ffi` (`xshare-ffi`, `cdylib` → `libxshare_ffi.so`).
  - The crate is an adapter only: it forwards to `XShareCore` and owns no protocol logic.
  - UniFFI's generated code passes the workspace's `unsafe_code = "deny"` lint unchanged. One
    hand-written `unsafe` exception exists (T-011, see "Files from the platform" below).
- **A local Expo module** (`apps/mobile/modules/xshare-core`, Kotlin) wraps the generated bindings
  and exposes `AsyncFunction`s plus an `onCoreEvent` event to JS. It holds no logic beyond
  converting errors and the module lifecycle, plus platform file and UI services. Later
  additions:
  - `setTheme`, `pickSaveFolder`, `resetSaveFolder`
  - `connectFromCode`, `myAddCode`, `localAddresses`
  - `clearHistory`, `forgetHistory`
  - `fileExists`, `shareFile`, `showFolder`
  - After saving received files, the module reports their final URIs to the core with
    `recordFileLocations`, so history can open them later.
- **One JSON contract.** Results and events cross the bridge as the core's camelCase JSON, exactly
  what the Tauri bridge sends. The app reuses `@xshare/types`, so there is no second hand-kept
  model to drift. Errors arrive as JS errors whose `code` is the core's error code.
- **Threading.**
  - The bridge owns a 2-worker Tokio runtime. Async calls run there and Kotlin awaits them as
    `suspend` functions, so UniFFI's async runtime feature is not used.
  - Events reach Kotlin on a bridge thread, never the UI thread.
  - The constructor blocks while the core starts, and the Expo module calls it off the UI thread.
- **Bindings are generated from the built library** (UniFFI library mode, `tools/uniffi-bindgen`)
  by `scripts/build-android-core.sh`, so they always match the `.so`. Both are build outputs and
  are not committed.
- **ABI scope:** arm64-v8a and armeabi-v7a (32-bit ARM, added in T-012), minSdk 24. No x86.
- **Keys (T-011).** The core asks the platform for secrets through a `SecretStorage` callback
  interface (load/store/delete of named byte blobs). On Android it is `KeystoreSecretStorage`:
  - A non-exportable AES-256-GCM key lives in Android Keystore (hardware-backed where the device
    has it), alias `dev.xshare.secret-wrap.v1`.
  - Each secret is stored as `IV || ciphertext` in the app's no-backup folder
    (`noBackupFilesDir/xshare-secrets`), written via a temp file and rename. The PKCS#8 identity
    key is never on disk in plaintext.
  - Error messages from the store never include exception text, so key material cannot leak into
    logs or the UI.
  - Uninstalling the app, or clearing its data, deletes the Keystore key, so the device gets a new
    identity and must be paired again.
- **Files from the platform (T-011).** Android hands out `content://` URIs, not paths. Kotlin opens
  each one read-only and passes the raw file descriptor (`ParcelFileDescriptor.detachFd`) with its
  display name. Rust adopts it with `OwnedFd::from_raw_fd`.
  - This is the crate's only `unsafe` block: `adopt_fd` in `crates/ffi/src/lib.rs`, allowed with
    `#[allow(unsafe_code)]` and a SAFETY comment. The contract is that Kotlin transfers ownership
    of a valid, open descriptor exactly once.
  - Descriptors are adopted before any validation fails, so none leak on errors.
  - The core streams from the descriptor (`SourceLocation::Opened`), never reading the whole file
    into memory. Display names pass the same path-safety checks as received names.
  - A provider that reports no size (`statSize < 0`) is copied to the app cache first and the copy
    is unlinked while open.
- **Received files (T-011).** The core receives into app-private storage
  (`filesDir/received/incoming/<transfer id>`). Only after the core verifies and finalizes a
  transfer does the bridge call `onFilesReceived`. Kotlin then copies the files to
  `Download/XShare` through MediaStore (`IS_PENDING` until written) and removes the private copy.
  Failed, cancelled, and declined transfers are deleted. Leftovers from a crash are swept at start.
- **Discovery (T-011).** The bridge never starts `mdns-sd` on mobile. Android's NSD browses and
  publishes, and reports raw records to the core (`reportDiscovered` / `reportLost`), which
  validates them with the same parser as desktop (ADR-005). The core builds the announcement
  (`announcement(port)`) so its TXT record matches desktop exactly.

## Consequences

- **iOS** reuses the same Rust interface with UniFFI's Swift output. It needs an XCFramework build
  step and a Swift version of the Expo module.
- **iOS** will need its own `SecretStorage` (Keychain), Bonjour reporting, and security-scoped file
  access. The Rust side needs no change for that.
- **Saving costs space twice, briefly:** each received file exists in app storage and in Downloads
  until the copy completes.
- **Android 9 and older** (API < 29) have no MediaStore Downloads collection; files go to the
  app's own external Downloads folder instead, visible over USB but not in every file app.
- **Release builds use `panic = "abort"`**, so a Rust panic ends the app rather than unwinding
  into Kotlin.
- **App size:** the app ships JNA (about 1 MB) and the Rust library.
- **API scope (T-011):** lifecycle, receiving, discovery reporting, manual connect, pairing,
  sending opened files, and accepting, rejecting, and cancelling transfers.
