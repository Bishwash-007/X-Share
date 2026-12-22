#!/usr/bin/env bash
# T-009 cross-OS check: macOS host <-> Linux container, real TLS over TCP.
#
#   1. macOS sends to Linux    (unpaired, explicit consent flags)
#   2. Linux sends to macOS    (unpaired, explicit consent flags)
#   3. Pairing across the OSes (6-digit code, both confirm), with the Linux key
#      in a real Secret Service, then a transfer Linux accepts only because the
#      Mac is paired (--trusted-only).
#
# Every received file is checked by SHA-256 against the original. Discovery is
# not part of this test: mDNS does not cross into Docker Desktop's VM, so peers
# are reached by address (the documented fallback).
#
# Usage (from the repo root, on macOS with Docker running):
#   docker build -t xshare-linux-test tests/interoperability/linux
#   tests/interoperability/linux/cross-os.sh
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
IMAGE=xshare-linux-test
PROFILE="t009-interop-$$"
WORK="$(mktemp -d "${TMPDIR:-/tmp}/xshare-cross-os.XXXXXX")"
MAC_CLI="$ROOT/target/debug/xshare-cli"
PORT_LINUX=47911 # Linux listens; published to the Mac's loopback
PORT_MAC=47912   # Mac listens on loopback; the container reaches it via host.docker.internal
CONTAINER="xshare-cross-os-$$"

export XSHARE_CLI_HOME="$WORK/mac-home"

MAC_RX=""
cleanup() {
  [ -n "$MAC_RX" ] && kill "$MAC_RX" 2>/dev/null || true
  docker rm -f "$CONTAINER" >/dev/null 2>&1 || true
  # The only keychain item this script creates (scenario 3's Mac identity).
  "$MAC_CLI" --profile "$PROFILE" identity reset --yes >/dev/null 2>&1 || true
  if security find-generic-password -s dev.xshare.cli -a "identity-key-v1/$PROFILE" >/dev/null 2>&1; then
    echo "WARNING: test key identity-key-v1/$PROFILE is still in the keychain" >&2
  fi
  rm -rf "$WORK"
}
trap cleanup EXIT

step() { printf '\n== %s\n' "$*"; }
fail() { printf 'FAIL: %s\n' "$*" >&2; exit 1; }

linux() { # linux <docker run options...> -- <command>
  local opts=()
  while [ "$1" != "--" ]; do opts+=("$1"); shift; done
  shift
  docker run "${opts[@]}" -v "$ROOT":/repo:ro -v xshare-linux-target:/target \
    -v xshare-linux-cargo:/opt/cargo/registry -v "$WORK/shared":/shared \
    -e CARGO_TARGET_DIR=/target -e CARGO_BUILD_JOBS=2 -e XSHARE_CLI_HOME=/shared/linux-home \
    "$IMAGE" /repo/tests/interoperability/linux/run.sh bash -c "$*"
}

check_same() { # check_same <dir-a> <dir-b>
  (cd "$1" && shasum -a 256 -- * | sort) > "$WORK/a.sum"
  (cd "$2" && shasum -a 256 -- * | sort) > "$WORK/b.sum"
  diff -u "$WORK/a.sum" "$WORK/b.sum" || fail "files differ between $1 and $2"
  echo "identical: $(wc -l < "$WORK/a.sum" | tr -d ' ') files"
}

wait_linux_listening() { # wait_linux_listening <count>: Docker's port proxy
  # accepts before the process inside listens, so wait for the CLI's own line.
  for _ in $(seq 1 240); do
    [ "$(docker logs "$CONTAINER" 2>&1 | grep -c '^listening on')" -ge "$1" ] && return 0
    [ "$(docker inspect -f '{{.State.Running}}' "$CONTAINER" 2>/dev/null)" = true ] \
      || { docker logs "$CONTAINER" 2>&1 | tail -20; fail "Linux side stopped early"; }
    sleep 0.5
  done
  fail "Linux side never started listening"
}

wait_port() { # wait_port <host> <port>
  for _ in $(seq 1 120); do nc -z "$1" "$2" 2>/dev/null && return 0; sleep 0.5; done
  fail "nothing listening on $1:$2"
}

for port in "$PORT_LINUX" "$PORT_MAC"; do
  nc -z 127.0.0.1 "$port" 2>/dev/null && fail "port $port is already in use; stop whatever holds it"
done

step "build (macOS host, then Linux in the container)"
cargo build -q -p xshare-cli --manifest-path "$ROOT/Cargo.toml"
mkdir -p "$WORK/shared" "$WORK/mac-in" "$WORK/mac-out"
linux --rm -- 'cargo build -q --locked -p xshare-cli && cp /target/debug/xshare-cli /shared/xshare-cli && uname -sm'

# Test payload: text, a 20 MB random file (many chunks), a non-ASCII name.
printf 'Quarterly numbers, final.\n' > "$WORK/mac-out/report.txt"
head -c 20000000 /dev/urandom > "$WORK/mac-out/photo.raw"
printf 'unicode name\n' > "$WORK/mac-out/résumé 名前.txt"

step "1. macOS -> Linux"
mkdir -p "$WORK/shared/linux-in-1"
linux -d --name "$CONTAINER" -p "127.0.0.1:$PORT_LINUX:$PORT_LINUX" -- \
  "/shared/xshare-cli --ephemeral-identity --name 'Linux box' receive --dir /shared/linux-in-1 \
     --listen 0.0.0.0:$PORT_LINUX --no-announce --dev-auto-accept" >/dev/null
wait_linux_listening 1
"$MAC_CLI" --ephemeral-identity --name 'Mac' send --to "127.0.0.1:$PORT_LINUX" --allow-unverified \
  "$WORK/mac-out/report.txt" "$WORK/mac-out/photo.raw" "$WORK/mac-out/résumé 名前.txt"
[ "$(docker wait "$CONTAINER")" = 0 ] || { docker logs "$CONTAINER"; fail "Linux receiver exited with an error"; }
docker rm "$CONTAINER" >/dev/null
check_same "$WORK/mac-out" "$WORK/shared/linux-in-1"

step "2. Linux -> macOS"
mkdir -p "$WORK/shared/linux-out"
cp "$WORK/mac-out/"* "$WORK/shared/linux-out/"
"$MAC_CLI" --ephemeral-identity --name 'Mac' receive --dir "$WORK/mac-in" \
  --listen "127.0.0.1:$PORT_MAC" --no-announce --dev-auto-accept &
MAC_RX=$!
wait_port 127.0.0.1 "$PORT_MAC"
linux --rm --add-host=host.docker.internal:host-gateway -- \
  "/shared/xshare-cli --ephemeral-identity --name 'Linux box' send --to \$(getent ahostsv4 host.docker.internal | awk 'NR==1{print \$1}'):$PORT_MAC \
     --allow-unverified /shared/linux-out/*"
wait "$MAC_RX" || fail "macOS receiver exited with an error"
MAC_RX=""
check_same "$WORK/shared/linux-out" "$WORK/mac-in"

step "3. pairing across the OSes, then a paired-only transfer (Linux key in Secret Service)"
mkdir -p "$WORK/shared/linux-in-3"
# One container session: the keyring lives only as long as its D-Bus session.
linux -d --name "$CONTAINER" -p "127.0.0.1:$PORT_LINUX:$PORT_LINUX" -- "
  set -e
  id1=\$(/shared/xshare-cli --name 'Linux box' identity show)
  id2=\$(/shared/xshare-cli --name 'Linux box' identity show)
  [ \"\$id1\" = \"\$id2\" ] || { echo 'identity not persisted in Secret Service'; exit 1; }
  secret-tool search --all service dev.xshare.cli 2>/dev/null | grep -q dev.xshare.cli \
    || { echo 'no key found in Secret Service'; exit 1; }
  echo \"Linux identity (Secret Service): \$id1\"
  echo y | /shared/xshare-cli --name 'Linux box' pair --listen 0.0.0.0:$PORT_LINUX --no-announce
  /shared/xshare-cli --name 'Linux box' receive --dir /shared/linux-in-3 \
    --listen 0.0.0.0:$PORT_LINUX --no-announce --trusted-only --dev-auto-accept
" >/dev/null
wait_linux_listening 1
echo y | "$MAC_CLI" --profile "$PROFILE" --name 'Mac' pair --to "127.0.0.1:$PORT_LINUX" 2>&1 | tee "$WORK/pair-mac.out"
# No --allow-unverified: this only goes through because the devices are paired.
wait_linux_listening 2 # the receive listener, after pairing
sent=no
for _ in $(seq 1 20); do
  if "$MAC_CLI" --profile "$PROFILE" --name 'Mac' send --to "127.0.0.1:$PORT_LINUX" \
       "$WORK/mac-out/report.txt" 2>"$WORK/send3.err"; then sent=yes; break; fi
  grep -qiE "refused|reset|connect" "$WORK/send3.err" || { cat "$WORK/send3.err"; break; }
  sleep 0.5
done
[ "$sent" = yes ] || fail "paired send failed"
[ "$(docker wait "$CONTAINER")" = 0 ] || { docker logs "$CONTAINER"; fail "Linux side of scenario 3 failed"; }
docker logs "$CONTAINER" 2>&1 | grep -E "Linux identity" || true
code_of() { grep -oE 'Code: +[0-9]{3} [0-9]{3}' | head -1 || true; }
mac_code=$(code_of < "$WORK/pair-mac.out")
linux_code=$(docker logs "$CONTAINER" 2>&1 | code_of)
[ -n "$mac_code" ] && [ "$mac_code" = "$linux_code" ] \
  || fail "pairing codes differ: macOS '$mac_code', Linux '$linux_code'"
echo "both screens showed the same code ($mac_code)"
docker rm "$CONTAINER" >/dev/null
cmp "$WORK/mac-out/report.txt" "$WORK/shared/linux-in-3/report.txt" || fail "paired transfer differs"
echo "identical: paired transfer"

printf '\nALL CROSS-OS CHECKS PASSED\n'
