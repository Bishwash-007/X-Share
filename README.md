# XShare

Local-first, cross-platform peer-to-peer file sharing for macOS, Windows, Linux,
Android, and iOS. Devices discover each other on the local network and transfer
files directly: no accounts, no cloud.

> **Status:** T-001 through T-008 are complete. T-009 is done for macOS and Linux; Windows is not
> tested yet. T-010 and T-011 are done for Android; iOS is not built yet. T-012 (interoperability
> and hardening) is done for macOS, Linux and Android, including phone-to-phone and 32-bit Android;
> see `tests/interoperability/MATRIX.md`.
>
> - Two command-line peers can find each other on the LAN (mDNS), pair with a 6-digit code, and
>   transfer files over mutually authenticated TLS 1.3, with streaming, SHA-256 verification,
>   consent, progress, and cancellation.
> - Each transfer follows a typed, validated state machine with snapshots and events.
> - `xshare-core` is the platform-neutral API (commands, events, snapshots) that the apps will call.
> - The desktop app (macOS verified) pairs, sends and receives through the core.
> - The Android app runs the same Rust core through UniFFI. It discovers, pairs, sends (file
>   picker or share-in) and receives (to `Download/XShare`) with a Mac, verified on a phone, in
>   the foreground only. iOS is not built.
> - Both apps send whole folders (subfolders included), show speed and time left, keep a
>   transfer history grouped by device, and add devices by QR code. Both have seven colour themes
>   (System, Light, Dark and four Catppuccin flavours) and a choosable save folder.
>
> Specifications live in [`docs/`](docs/README.md). Progress is tracked in
> [`docs/ROADMAP.md`](docs/ROADMAP.md).

## Repository layout

```text
apps/
  desktop/          Tauri 2 + React + TypeScript + Vite   (@xshare/desktop)
    src/            UI; src/platform/ is the only place allowed to import Tauri APIs
    src-tauri/      Tauri shell + desktop adapter          (crate: xshare-desktop)
  mobile/           Expo (React Native) + Expo Router      (@xshare/mobile)
    app/            routes
    src/            app-level logic and components
    modules/        local Expo native modules (Rust core bridge, ADR-003)
crates/             shared Rust core (Cargo workspace)
  core/             xshare-core       platform-neutral API façade
  protocol/         xshare-protocol   versioned wire protocol
  discovery/        xshare-discovery  mDNS/DNS-SD + manual fallback
  identity/         xshare-identity   device identity, pairing, trust
  transport/        xshare-transport  TCP + TLS 1.3
  transfer/         xshare-transfer   streaming engine, state machine, integrity
  storage/          xshare-storage    safe paths, temp writes, finalization
packages/
  types/            @xshare/types          shared app-level TS types
  schemas/          @xshare/schemas        protocol schemas/fixtures (derived from Rust)
  design-system/    @xshare/design-system  design tokens / primitives
tools/
  xshare-cli/       dev-only CLI peers for exercising the core (not shipped)
tests/              integration, interoperability, security, performance (placeholders)
docs/               product + engineering specifications, ADRs
```

See [`docs/REPOSITORY.md`](docs/REPOSITORY.md) for module rules.

## Architectural boundaries

1. Rust owns all networking, protocol, identity, transfer, and safe-storage logic.
2. React (desktop) and React Native (mobile) are presentation/application layers only.
   They never open sockets or implement the protocol.
3. Desktop and mobile use the same Rust implementation via platform adapters
   (`apps/desktop/src-tauri`, `apps/mobile/modules`).
4. No backend or cloud service is required for local transfers.
5. Files are streamed with bounded memory. Discovery metadata is never identity proof.
   Private keys are never stored in plaintext.
6. No transfer resume without an approved spec. Mobile background transfer is never guaranteed.
7. Architectural changes require an ADR (`docs/ADR/`).

## Prerequisites

| Tool              | Version                                                                                               | Notes                                                                                |
| ----------------- | ----------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------ |
| Rust              | 1.100.1 (pinned in `rust-toolchain.toml`)                                                             | install via [rustup](https://rustup.rs). The pinned toolchain auto-installs          |
| Node.js           | ≥ 22 (developed on 26.5)                                                                              |                                                                                      |
| pnpm              | 12.x (`packageManager` field)                                                                         | `npm i -g pnpm` (corepack is not bundled with Node ≥ 25)                             |
| Tauri system deps | see [Tauri prerequisites](https://tauri.app/start/prerequisites/)                                     | macOS: Xcode Command Line Tools. Linux: webkit2gtk-4.1 etc. Windows: WebView2 + MSVC |
| Android (mobile)  | JDK 17+, Android SDK + NDK 27.1, `rustup target add aarch64-linux-android`, `cargo install cargo-ndk` | needed only to build/run Android                                                     |
| iOS (mobile)      | full Xcode + CocoaPods (macOS only)                                                                   | needed only to build/run iOS                                                         |

## Install

```sh
pnpm install
```

## Development

```sh
pnpm dev:desktop        # tauri dev: Vite on :1420 + native window
pnpm dev:mobile         # Expo dev server for a custom development build (--dev-client)
```

The desktop app is visible on the LAN while it is open and keeps its identity key in the OS
keychain (service `dev.xshare.desktop`). To try two copies on one machine, give each its own
profile, which gets its own key, settings and paired devices:

```sh
XSHARE_PROFILE=alice target/debug/xshare-desktop
XSHARE_PROFILE=bob   target/debug/xshare-desktop
```

On macOS, a rebuilt or re-signed binary may trigger a keychain "allow access" prompt at launch;
until you answer it, the app waits before showing devices.

### Mobile: development builds and native projects

The mobile app is set up for **custom development builds** (`expo-dev-client`),
not Expo Go. Expo Go cannot load the Rust bridge.

On Android, build the Rust core and its Kotlin bindings before the app. Run this again after any
Rust change:

```sh
export ANDROID_HOME=~/Library/Android/sdk ANDROID_NDK_HOME=~/Library/Android/sdk/ndk/27.1.12297006
./scripts/build-android-core.sh
```

Native `android/` and `ios/` folders use **Continuous Native Generation**: they are
generated by Expo Prebuild and are git-ignored. Configure native behavior in
`apps/mobile/app.json` or config plugins, never by hand-editing generated folders.

```sh
pnpm prebuild:mobile                         # expo prebuild → apps/mobile/android, apps/mobile/ios
pnpm --filter @xshare/mobile android         # expo run:android (needs JDK + Android SDK)
pnpm --filter @xshare/mobile ios             # expo run:ios (needs Xcode + CocoaPods)
pnpm --filter @xshare/mobile doctor          # expo-doctor
```

### Try the dev CLI

Connections use TLS 1.3 with mutual key authentication. Each `--profile` has its own device key,
stored in the OS keychain, and its own list of paired devices (`~/.xshare-cli/<profile>/`). The
CLI is a development tool and has not had a security review.

```sh
# 1. pair once: both terminals show the same 6-digit code; answer y on both
cargo run -p xshare-cli -- --profile alice --name Alice pair --listen        # announces on the LAN
cargo run -p xshare-cli -- --profile bob   --name Bob   pair --device Alice

# 2. transfer
cargo run -p xshare-cli -- --profile alice receive --dir ~/Downloads/xshare-test --trusted-only
cargo run -p xshare-cli -- --profile bob   discover                          # list nearby devices
cargo run -p xshare-cli -- --profile bob   send --device Alice ./some-file.pdf
# no discovery (guest Wi-Fi, VPN, firewall)? use the address the receiver prints:
cargo run -p xshare-cli -- --profile bob   send --to 192.168.1.20:47800 ./some-file.pdf

# manage trust
cargo run -p xshare-cli -- --profile alice peers list      # also: peers forget|block <id-prefix>
cargo run -p xshare-cli -- --profile alice identity show   # also: identity reset --yes
```

- Receivers listen on `0.0.0.0:47800` and announce themselves over mDNS only while waiting.
  `--no-announce` turns that off, and `--listen 127.0.0.1:47800` keeps the receiver local-only.
  macOS may ask to allow incoming connections.
- Discovery is only a hint: a device whose TLS key differs from its announcement is refused.
- Unpaired devices are always shown as **UNVERIFIED** and need explicit confirmation.
- `--trusted-only` refuses unpaired devices outright.
- Ctrl-C cancels on either side.
- Existing files are never overwritten: the receiver saves a second copy as `name (1).ext`.
- `--ephemeral-identity` uses a throwaway in-memory key, for machines without a keychain.

## Build

```sh
pnpm --filter @xshare/desktop build          # typecheck + Vite production build
pnpm build:desktop                           # tauri build (release bundle for the host OS)
pnpm --filter @xshare/desktop tauri build --debug --no-bundle   # quick native debug binary
```

## Quality checks

```sh
# TypeScript
pnpm typecheck          # tsc in every workspace package
pnpm lint               # ESLint (root config + eslint-config-expo for mobile)
pnpm format:check       # Prettier (pnpm format to fix)
pnpm --filter @xshare/desktop test   # desktop UI tests (Vitest, mocked bridge)

# Rust
pnpm rust:fmt           # cargo fmt --all -- --check
pnpm rust:clippy        # cargo clippy --workspace --all-targets -- -D warnings
pnpm rust:check         # cargo check --workspace --all-targets
pnpm rust:test          # cargo test --workspace
```

CI (`.github/workflows/ci.yml`) runs the Rust checks on Linux, macOS, and Windows,
plus the TypeScript checks, the desktop frontend build, and expo-doctor.

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
