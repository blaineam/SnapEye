#!/usr/bin/env bash
# Package the release binaries (target/release/SnapEye, target/release/snapeye-cli) as .deb, .rpm,
# a slim AppImage and a tarball, into dist/. Run from the repository root after
#   cargo build --release -p snapeye-app -p snapeye-cli -p snapeye-gst-record
# usage: make-packages.sh [version]
set -euo pipefail
cd "$(dirname "$0")/../.."
version=${1:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)}
machine=$(uname -m)
case $machine in
  x86_64) debarch=amd64; rpmarch=x86_64 ;;
  aarch64) debarch=arm64; rpmarch=aarch64 ;;
  *) echo "unsupported machine $machine"; exit 1 ;;
esac
dist=$PWD/dist; rm -rf "$dist"; mkdir -p "$dist"
root=$(mktemp -d)/root
here=packaging/linux
id=io.github.blaineam.SnapEye

# The files, laid out as they are installed.
install -Dm755 target/release/SnapEye "$root/usr/bin/snapeye"
install -Dm755 target/release/snapeye-cli "$root/usr/bin/snapeye-cli"
install -Dm755 target/release/snapeye-gst-record "$root/usr/bin/snapeye-gst-record"
install -Dm644 $here/$id.desktop "$root/usr/share/applications/$id.desktop"
install -Dm644 $here/$id.metainfo.xml "$root/usr/share/metainfo/$id.metainfo.xml"
for size in 32 128 256; do
  install -Dm644 crates/snapeye-app/icons/${size}x${size}.png "$root/usr/share/icons/hicolor/${size}x${size}/apps/$id.png"
done
install -Dm644 LICENSE "$root/usr/share/licenses/snapeye/LICENSE"
install -Dm644 THIRD-PARTY-NOTICES.txt "$root/usr/share/licenses/snapeye/THIRD-PARTY-NOTICES.txt"
strip --strip-unneeded "$root/usr/bin/snapeye" "$root/usr/bin/snapeye-cli" "$root/usr/bin/snapeye-gst-record" || true

# .deb
deb=$(mktemp -d)
cp -a "$root/." "$deb/"
mkdir -p "$deb/DEBIAN" "$deb/usr/share/doc/snapeye"
install -m644 LICENSE "$deb/usr/share/doc/snapeye/copyright"
install -m644 THIRD-PARTY-NOTICES.txt "$deb/usr/share/doc/snapeye/THIRD-PARTY-NOTICES.txt"
size_kb=$(du -sk "$root" | cut -f1)
cat > "$deb/DEBIAN/control" <<CONTROL
Package: snapeye
Version: $version
Architecture: $debarch
Maintainer: SnapEye contributors <https://github.com/blaineam/SnapEye/issues>
Installed-Size: $size_kb
Section: graphics
Priority: optional
Homepage: https://github.com/blaineam/SnapEye
Depends: libc6, libwebkit2gtk-4.1-0, libgtk-3-0, libayatana-appindicator3-1 | libappindicator3-1, xdg-utils, gstreamer1.0-tools, gstreamer1.0-plugins-base-apps, gstreamer1.0-plugins-base, gstreamer1.0-plugins-good, gstreamer1.0-plugins-bad, gstreamer1.0-libav, gstreamer1.0-x
Recommends: xdg-desktop-portal, curl, libsecret-tools, gstreamer1.0-plugins-ugly, gstreamer1.0-pulseaudio, gstreamer1.0-pipewire, pipewire-pulse | pulseaudio, xclip, wl-clipboard, grim, fonts-noto-cjk
Suggests: xdg-desktop-portal-gnome | xdg-desktop-portal-kde | xdg-desktop-portal-wlr, gstreamer1.0-vaapi
Description: Screenshots and screen recording from the tray
 SnapEye takes screenshots and records the screen from a tray icon and global shortcuts, on
 Wayland (through the desktop portal) and on X11, with system sound, the microphone and a webcam
 overlay.
CONTROL
dpkg-deb --root-owner-group -Zxz --build "$deb" "$dist/snapeye_${version}_${debarch}.deb"

# .rpm (rpmbuild runs fine on Debian and Ubuntu too)
if command -v rpmbuild >/dev/null; then
  topdir=$(mktemp -d)
  mkdir -p "$topdir"/{BUILD,RPMS,SPECS,SOURCES,SRPMS}
  sed -e "s|@VERSION@|$version|" -e "s|@RPMARCH@|$rpmarch|" -e "s|@ROOT@|$root|" $here/snapeye.spec.in > "$topdir/SPECS/snapeye.spec"
  rpmbuild --define "_topdir $topdir" --target "$rpmarch" -bb "$topdir/SPECS/snapeye.spec"
  cp "$topdir"/RPMS/*/snapeye-*.rpm "$dist/"
else
  echo "rpmbuild not installed: skipping the rpm"
fi

# Tarball of the install tree (also what the Arch and Nix packages are checked against).
tar -C "$root" --owner=0 --group=0 -czf "$dist/snapeye-${version}-linux-${machine}.tar.gz" usr

# AppImage: slim, it uses the system's WebKitGTK, GTK and GStreamer (a bundled WebKit would be
# several hundred megabytes and cannot follow the user's graphics stack).
if [ -n "${APPIMAGETOOL:-}" ]; then
  appdir=$(mktemp -d)/SnapEye.AppDir
  mkdir -p "$appdir/usr"
  cp -a "$root/usr/bin" "$root/usr/share" "$appdir/usr/"
  cp "$root/usr/share/applications/$id.desktop" "$appdir/"
  cp "$root/usr/share/icons/hicolor/256x256/apps/$id.png" "$appdir/"
  ln -s "$id.png" "$appdir/.DirIcon"
  cat > "$appdir/AppRun" <<'APPRUN'
#!/bin/sh
here=$(dirname "$(readlink -f "$0")")
export PATH="$here/usr/bin:$PATH"
case "${1:-}" in
  cli) shift; exec "$here/usr/bin/snapeye-cli" "$@" ;;
esac
exec "$here/usr/bin/snapeye" "$@"
APPRUN
  chmod +x "$appdir/AppRun"
  ARCH=$machine "$APPIMAGETOOL" --appimage-extract-and-run --no-appstream "$appdir" "$dist/SnapEye-${version}-${machine}.AppImage"
fi
ls -l "$dist"
