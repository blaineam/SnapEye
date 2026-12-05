#!/usr/bin/env bash
# Screen recording on Wayland, the way a user gets it: headless Sway, PipeWire, xdg-desktop-portal
# with the wlroots backend (which shares the screen without asking), then the real command-line tool.
set -euo pipefail
cargo build --locked -p snapeye-cli -p snapeye-gst-record
cli=$PWD/target/debug/snapeye-cli
out=$(mktemp -d)
export out
export XDG_RUNTIME_DIR=$out/run
mkdir -m 700 "$XDG_RUNTIME_DIR"
export WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman
export XDG_CURRENT_DESKTOP=sway XDG_SESSION_TYPE=wayland
unset DISPLAY
export HOME=$out/home XDG_CONFIG_HOME=$out/home/.config
mkdir -p "$XDG_CONFIG_HOME/xdg-desktop-portal-wlr" "$XDG_CONFIG_HOME/xdg-desktop-portal"
printf '[screencast]\nchooser_type=none\noutput_name=HEADLESS-1\n' > "$XDG_CONFIG_HOME/xdg-desktop-portal-wlr/config"
printf '[preferred]\ndefault=wlr\n' > "$XDG_CONFIG_HOME/xdg-desktop-portal/sway-portals.conf"
cat > "$out/sway.conf" <<CONF
xwayland disable
output HEADLESS-1 mode 1280x720
output * bg #ff0000 solid_color
CONF
sway -c "$out/sway.conf" > "$out/sway.log" 2>&1 &
for _ in $(seq 1 50); do [ -S "$XDG_RUNTIME_DIR/wayland-1" ] && break; sleep 0.2; done
[ -S "$XDG_RUNTIME_DIR/wayland-1" ] || { cat "$out/sway.log"; exit 1; }
export WAYLAND_DISPLAY=wayland-1

# shellcheck source=scripts/ci/linux-sound.sh
source scripts/ci/linux-sound.sh

# `ls` of two paths exits 2 when one is absent, which pipefail would turn into a failure.
first_existing() { for p in "$@"; do [ -x "$p" ] && { echo "$p"; return; }; done; return 1; }
portal_bin=$(first_existing /usr/libexec/xdg-desktop-portal /usr/lib/xdg-desktop-portal)
wlr_bin=$(first_existing /usr/libexec/xdg-desktop-portal-wlr /usr/lib/xdg-desktop-portal-wlr)
# Ubuntu 24.04's backend (0.7.1) answers sway's screen-copy offer with "unable to receive a valid
# format" (grim, which uses the same protocol, is fine). Build the current release there.
if [ "$(. /etc/os-release; echo "$VERSION_ID")" = 24.04 ]; then
  sudo apt-get install -y --no-install-recommends meson ninja-build gcc pkg-config scdoc libpipewire-0.3-dev libspa-0.2-dev \
    libinih-dev libdrm-dev libgbm-dev libsystemd-dev libwayland-dev wayland-protocols libwayland-bin > /dev/null
  src=$(mktemp -d)
  for v in 0.8.1 0.8.0; do
    curl --proto '=https' --tlsv1.2 -fsSL "https://github.com/emersion/xdg-desktop-portal-wlr/releases/download/v$v/xdg-desktop-portal-wlr-$v.tar.gz" -o "$src/x.tgz" && break
  done
  tar -xzf "$src/x.tgz" -C "$src" --strip-components=1
  meson setup "$src/build" "$src" -Dwerror=false -Dc_args=-include\ unistd.h > "$src/meson.log" 2>&1 || { tail -n 30 "$src/meson.log"; exit 1; }
  ninja -C "$src/build" > "$src/ninja.log" 2>&1 || { tail -n 30 "$src/ninja.log"; exit 1; }
  wlr_bin=$src/build/xdg-desktop-portal-wlr
  echo "using $wlr_bin, built from source"
fi
# Services the session bus starts on demand inherit the bus daemon's environment, which has no
# Wayland socket yet: hand it ours before anything is activated.
dbus-update-activation-environment WAYLAND_DISPLAY XDG_CURRENT_DESKTOP XDG_RUNTIME_DIR XDG_SESSION_TYPE HOME XDG_CONFIG_HOME \
  || echo "::warning::dbus-update-activation-environment failed"
# sway must be serving its output before the wlr backend looks for it. Its IPC socket is named
# after its pid, so find it instead of relying on the variable sway only sets for its own children.
for _ in $(seq 1 50); do
  SWAYSOCK=$(ls "$XDG_RUNTIME_DIR"/sway-ipc.*.sock 2> /dev/null | head -n 1 || true)
  [ -n "$SWAYSOCK" ] && break
  sleep 0.2
done
[ -n "${SWAYSOCK:-}" ] || { echo "sway has no IPC socket"; ls -la "$XDG_RUNTIME_DIR"; cat "$out/sway.log"; exit 1; }
export SWAYSOCK
for _ in $(seq 1 25); do swaymsg -t get_outputs 2> /dev/null | grep HEADLESS-1 > /dev/null && break; sleep 0.2; done
swaymsg -t get_outputs | grep -E "name|current_mode" | head -n 4 || { cat "$out/sway.log"; exit 1; }
# The wlr backend runs in the foreground of this script's background, logging to a file; wait until it
# owns its bus name, and only then start the frontend (which would otherwise activate its own copy).
WAYLAND_DEBUG=1 "$wlr_bin" -l TRACE > "$out/portal-wlr.log" 2>&1 &
wlr_pid=$!
for _ in $(seq 1 50); do
  busctl --user list 2> /dev/null | grep "org.freedesktop.impl.portal.desktop.wlr" | grep -v activatable > /dev/null && break
  kill -0 "$wlr_pid" 2> /dev/null || { echo "xdg-desktop-portal-wlr exited"; cat "$out/portal-wlr.log"; exit 1; }
  sleep 0.2
done
# A plain screen-copy client first: it tells a compositor that cannot copy its screen from a portal
# backend that cannot use what the compositor offers.
if WAYLAND_DEBUG=1 grim "$out/grim.png" 2> "$out/grim.err"; then echo "grim (wlr-screencopy) works: $(stat -c %s "$out/grim.png") bytes"; else echo "grim failed: $(tail -n 5 "$out/grim.err")"; fi
grep -E "screencopy_frame_v1.*(buffer|linux_dmabuf)" "$out/grim.err" | cut -c1-200 | head -n 6
"$portal_bin" -r > "$out/portal.log" 2>&1 &
sleep 2

# The portal needs a while to start its backends: ask until it answers (at most 40 s).
for _ in $(seq 1 20); do
  "$cli" doctor > "$out/doctor.txt" 2>&1 || true
  grep -q "video *yes" "$out/doctor.txt" && break
  sleep 2
done
cat "$out/doctor.txt"
grep -q "video *yes" "$out/doctor.txt" || {
  gst-inspect-1.0 pipewiresrc | head -3 || true
  busctl --user list 2>/dev/null | grep -i portal || true
  tail -n 40 "$out/portal.log" "$out/portal-wlr.log" "$out/sway.log"; exit 1; }

# The desktop is still, so the portal stream sends nothing: Stop must still return within seconds.
export SNAPEYE_RECORDER_LOG="$out/recorder.log" GST_DEBUG="pipewiresrc:6,videorate:5"
t0=$(date +%s.%N)
# The wlroots portal backend sometimes has no screen-copy format yet right after it starts
# ("unable to receive a valid format from wlr_screencopy"): try again a few times.
ok=0
for attempt in 1 2 3 4; do
  if "$cli" record --seconds 4 --fps 30 --audio none -o "$out/wl.mp4" 2>&1 | tee "$out/wl.txt" && ! grep -q "permission denied or dismissed" "$out/wl.txt"; then ok=1; break; fi
  echo "attempt $attempt did not start a recording; trying again"; sleep 3
done
if [ "$ok" != 1 ]; then
  echo "FAIL: the portal never started a recording"
  echo "== the backend log (first lines)"; head -n 25 "$out/portal-wlr.log" | cut -c1-200; busctl --user list 2>/dev/null | grep -i portal || true
  grep -E "screencopy_frame_v1.*(buffer|linux_dmabuf)" "$out/portal-wlr.log" | cut -c1-200 | head -n 12; grep -iE "format|shm" "$out/portal-wlr.log" | grep -v "interface to register" | cut -c1-200 | head -n 20; dpkg -l | grep -E "wlroots|xdg-desktop-portal-wlr|sway |pipewire " | cut -c1-110 || true; n=$(grep -n "start: found matching session" "$out/portal-wlr.log" | head -n 1 | cut -d: -f1); sed -n "$((n-2)),$((n+30))p" "$out/portal-wlr.log" | cut -c1-200
  tail -n 40 "$out/portal.log" "$out/portal-wlr.log" "$out/sway.log"; exit 1
fi
took=$(python3 -c "import time,sys; print(round(time.time() - float(sys.argv[1]), 1))" "$t0")
echo "a 4 s recording of a still desktop took $took s in all"
if grep -e "stopped by force" -e "no end of stream" "$out/wl.txt"; then
  echo "FAIL: the recorder had to be killed on Stop"; exit 1
fi
if python3 -c "import sys; sys.exit(0 if float(sys.argv[1]) > 7 else 1)" "$took"; then echo "FAIL: Stop took too long"; exit 1; fi
python3 -I scripts/ci/check_media.py "$out/wl.mp4" --frames 80-160 --audio 0 --size 1280x720 || {
  echo "== the recorder log"; grep -v "^$" "$out/recorder.log" | cut -c1-260 | sed 's/gstpipewiresrc.c://' > "$out/rl.txt"; wc -l "$out/rl.txt"; grep -v "on_add_buffer" "$out/rl.txt" | sed -n '40,90p'; echo ...; tail -n 60 "$out/rl.txt"; exit 1; }
unset GST_DEBUG
ffmpeg -nostats -loglevel error -ss 2 -i "$out/wl.mp4" -frames:v 1 -vf "signalstats,metadata=print:file=$out/stats.txt" -f null -
y=$(sed -n 's/.*YAVG=\(.*\)/\1/p' "$out/stats.txt" | head -1)
echo "average luma of the recorded desktop: $y (red is about 80, black 16)"
awk -v y="$y" 'BEGIN{exit !(y > 50)}'

echo "== a region of it"
"$cli" record --seconds 3 --fps 30 --audio none --region 100,100,400,300 -o "$out/wl-region.mp4"
python3 -I scripts/ci/check_media.py "$out/wl-region.mp4" --size 400x300
echo ok
