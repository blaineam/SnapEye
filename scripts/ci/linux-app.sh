#!/usr/bin/env bash
# Starts the real tray app in a real X session, with and without a tray on the desktop, and uses
# it: the tray icon registers, the settings window really draws, a global shortcut (sent as real
# key events) makes the app save a screenshot. Run inside xvfb-run and dbus-run-session.
set -euo pipefail
cargo build --locked -p snapeye-app -p snapeye-cli
app=$PWD/target/debug/SnapEye
cli=$PWD/target/debug/snapeye-cli
out=$(mktemp -d)

run_app() { # fresh home each time
  export HOME=$out/home-$1 XDG_CONFIG_HOME=$out/home-$1/.config XDG_DATA_HOME=$out/home-$1/.local/share
  rm -rf "$HOME"; mkdir -p "$HOME"
  "$app" --show-settings > "$out/app-$1.out" 2>&1 &
  app_pid=$!
}
wait_for() { # description, command...
  local what=$1; shift
  for _ in $(seq 1 100); do "$@" && return 0; sleep 0.3; done
  echo "timed out waiting for: $what"; tail -20 "$out"/app-*.out || true; return 1
}
applog() { cat "$XDG_CONFIG_HOME/SnapEye/app.log" 2>/dev/null; }

echo "== desktop with a tray"
python3 -I scripts/ci/fake_tray_host.py "$out/tray-items" &
host_pid=$!
wait_for "tray host" test -e "$out/tray-items"
run_app tray
wait_for "tray built" bash -c "grep -q 'setup: tray built' '$XDG_CONFIG_HOME/SnapEye/app.log'"
wait_for "tray icon registered with the desktop" test -s "$out/tray-items"
cat "$out/tray-items"
wait_for "settings window" xdotool search --name "SnapEye Settings"
sleep 1
"$cli" shot -o "$out/settings.png"
mean=$(convert "$out/settings.png" -colorspace Gray -format '%[fx:mean]' info:)
echo "screen brightness with the settings window open: $mean"
awk -v m="$mean" 'BEGIN{exit !(m > 0.05)}'

echo "== global shortcut makes the app save a screenshot"
rm -rf "$HOME/Desktop"
xdotool key --clearmodifiers ctrl+shift+3
wait_for "a screenshot on the Desktop" bash -c "ls '$HOME'/Desktop/SnapEye*.png"
file "$HOME"/Desktop/SnapEye*.png | grep -q PNG
kill "$app_pid" 2>/dev/null || true; wait "$app_pid" 2>/dev/null || true
kill "$host_pid"; wait "$host_pid" 2>/dev/null || true

echo "== desktop with no tray (GNOME without the extension): a normal window"
run_app notray
wait_for "fallback window" xdotool search --name "SnapEye Settings"
applog | grep -q "no tray on this desktop"
kill "$app_pid" 2>/dev/null || true; wait "$app_pid" 2>/dev/null || true
echo ok
