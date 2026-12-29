#!/usr/bin/env bash
set -euo pipefail
ulimit -c 0
test_bin=$(cargo test --lib --locked --release --no-run --message-format=json | jq -r 'select(.profile.test and .executable) | .executable')
if [[ ${LEDGERAHEAD_DESKTOP_TEST:-0} == 1 ]]; then
  native=$(cargo build --example desktop --features desktop-test --release --locked --message-format=json | jq -r 'select(.target.name=="desktop" and .executable) | .executable')
fi
test_home=$(mktemp -d)
cleanup() {
  for _ in {1..40}; do
    if ! mountpoint -q "$test_home/gvfs" && ! mountpoint -q "$test_home/doc"; then
      rm -rf --one-file-system -- "$test_home"
      return
    fi
    sleep .1
  done
  echo "Leaving mounted test home at $test_home" >&2
}
trap cleanup EXIT
if [[ ${WAYLAND_DISPLAY:-} != /* && -n ${WAYLAND_DISPLAY:-} ]]; then export WAYLAND_DISPLAY="$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY"; fi
HOME="$test_home" XDG_RUNTIME_DIR="$test_home" XDG_DATA_HOME="$test_home/data" XDG_CONFIG_HOME="$test_home/config" dbus-run-session -- bash -ec '
  unset GNOME_KEYRING_CONTROL
  export LEDGERAHEAD_TEST_BUS="$DBUS_SESSION_BUS_ADDRESS"
  printf fixture | gnome-keyring-daemon --unlock --components=secrets >/dev/null
  "$1" isolated_keyring_roundtrip --ignored --nocapture
  if [[ ${LEDGERAHEAD_DESKTOP_TEST:-0} == 1 ]]; then GTK_A11Y=none "$2"; fi
' bash "$test_bin" "${native:-}"
