#!/bin/sh
# Run inside a container (or VM) after installing a package: the command-line tool can see a
# screen and take a picture, and the tray app starts. Needs Xvfb and dbus-run-session.
# usage: smoke.sh [snapeye-cli command] [snapeye command]
set -eu
cli=${1:-snapeye-cli}
app=${2:-snapeye}
out=$(mktemp -d)
export HOME=$out/home XDG_CONFIG_HOME=$out/home/.config
mkdir -p "$HOME"

cat > "$out/inner.sh" <<INNER
set -eu
$cli doctor | tee "$out/doctor.txt"
grep -q "backend: linux (X11)" "$out/doctor.txt"
grep -q "screen *yes" "$out/doctor.txt"
# A short recording, when the caller asks for one (the packages' declared dependencies must be
# enough for it: the CI installs without recommended packages and sets SMOKE_RECORD=1).
if [ "\${SMOKE_RECORD:-}" = 1 ]; then
  # (No sound: a clean container has no audio server; this tests the codec packages, not the sound card.)
  $cli record --seconds 2 --audio none -o "$out/rec.mp4"
  test "\$(wc -c < "$out/rec.mp4")" -gt 2000
  file "$out/rec.mp4" | grep -qi "MP4\|ISO Media"
fi
$cli shot -o "$out/shot.png"
file "$out/shot.png" | tee "$out/shot.txt"
grep -q "PNG image data, 1280 x 720" "$out/shot.txt" || { echo "the picture is not the whole 1280x720 screen"; exit 1; }
$cli shot --region 10,10,300,200 -o "$out/region.png"
file "$out/region.png" | grep -q "300 x 200"
# The app starts and builds its tray (or the no-tray window) without crashing.
$app --show-settings > "$out/app.out" 2>&1 &
pid=\$!
for i in \$(seq 1 60); do
  grep -qE "tray built|no tray on this desktop" "\$XDG_CONFIG_HOME/SnapEye/app.log" 2>/dev/null && break
  kill -0 \$pid 2>/dev/null || { cat "$out/app.out"; echo "the app exited"; exit 1; }
  sleep 0.5
done
grep -qE "tray built|no tray on this desktop" "\$XDG_CONFIG_HOME/SnapEye/app.log" || { cat "$out/app.out"; echo "the app did not start"; exit 1; }
kill \$pid
echo SMOKE-OK
INNER
if ! command -v Xvfb > /dev/null; then
  # Rocky 10 and RHEL 10 dropped the X server: all the package can show there is that it
  # installs, its libraries resolve and the tool runs and reports honestly.
  $cli doctor
  command -v "$app" > /dev/null
  if ldd "$(command -v "$app")" | grep "not found"; then exit 1; fi
  echo "SMOKE-PARTIAL (no X server in this image: installed, linked, ran doctor)"
  exit 0
fi
# Xvfb itself, not xvfb-run: that wrapper is each distribution's own, and Arch's (26.1.0) started a
# server of the default size (1280x1024) whatever it was asked for. The server picks a free display
# and writes its number once it answers.
mkfifo "$out/display"
Xvfb -displayfd 3 -screen 0 1280x720x24 -nolisten tcp 3> "$out/display" 2> "$out/xvfb.txt" &
xvfb=$!
trap 'kill $xvfb 2>/dev/null || true' EXIT
read -r number < "$out/display" || { cat "$out/xvfb.txt"; echo "Xvfb did not start"; exit 1; }
DISPLAY=:$number dbus-run-session -- sh "$out/inner.sh"
