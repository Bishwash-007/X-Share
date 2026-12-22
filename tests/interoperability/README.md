# tests/interoperability

Cross-platform sender/receiver checks (macOS, Windows, Linux, Android, iOS) and protocol fixture
compatibility across versions. See `docs/TESTING.md` and `docs/PLATFORM_SUPPORT.md`.

## Linux (from a macOS host, with Docker)

`linux/` is an Ubuntu 24.04 test bed with the Tauri build dependencies and a real Secret Service
(gnome-keyring), so the OS-keychain identity path runs as on a desktop session. The checkout is
mounted read-only and copied inside, so Linux builds never write to it.

```sh
docker build -t xshare-linux-test tests/interoperability/linux

# Full workspace on Linux: clippy and every test, including the desktop crate
docker run --rm -v "$PWD":/repo:ro -v xshare-linux-target:/target \
  -e CARGO_TARGET_DIR=/target -e CARGO_BUILD_JOBS=2 xshare-linux-test \
  /repo/tests/interoperability/linux/run.sh bash -c \
  'cargo clippy --locked --workspace --all-targets -- -D warnings && cargo test --locked --workspace'

# macOS <-> Linux: both send directions, cross-OS pairing, paired-only transfer
tests/interoperability/linux/cross-os.sh
```

`cross-os.sh` checks every received file by SHA-256 and checks that both sides showed the same
pairing code. Peers connect by address, because mDNS does not cross into Docker Desktop's VM. On
the Mac it creates one throwaway keychain key (service `dev.xshare.cli`, profile
`t009-interop-<pid>`) and deletes it on exit. It warns if that deletion fails.

Windows is not covered yet.

## Results

`MATRIX.md` lists every sender/receiver pair tested so far (macOS, Linux, 64-bit and 32-bit
Android), the failure cases run on real devices, and the known gaps.

## Phones

The phone checks are manual: the app is driven over `adb`, and SHA-256 hashes are compared on both
ends with `adb shell sha256sum`. When phones are on different Wi-Fi bands, or discovery is blocked,
use **Add by address** with the address shown on the other device.
