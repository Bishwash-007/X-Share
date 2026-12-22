#!/usr/bin/env bash
# Runs inside the Linux container (see README.md). Starts a session bus and an
# unlocked gnome-keyring, then runs the given command, so code using the OS
# keychain behaves as on a desktop Linux session.
set -euo pipefail
# The checkout is mounted read-only at /repo; build from a private copy so the
# Linux build (Tauri writes generated schemas next to its config) never
# touches the host's files.
if [ -d /repo ] && [ ! -f /src/Cargo.toml ]; then
  mkdir -p /src
  tar -C /repo --exclude=./target --exclude='*/node_modules' --exclude=./node_modules -cf - . | tar -C /src -xf -
fi
cd /src
exec dbus-run-session -- bash -c '
  printf "test-only-keyring\n" | gnome-keyring-daemon --unlock --components=secrets >/dev/null
  "$@"
' bash "$@"
