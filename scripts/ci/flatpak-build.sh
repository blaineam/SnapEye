#!/usr/bin/env bash
# Build the Flatpak from this checkout (needs flatpak, flatpak-builder, python3 with aiohttp and
# tomlkit for the cargo source generator, and the GNOME 47 runtime and Rust extension):
#   flatpak install --user flathub org.gnome.Platform//49 org.gnome.Sdk//49 org.freedesktop.Sdk.Extension.rust-stable//25.08
set -euo pipefail
cd "$(dirname "$0")/../.."
dir=packaging/linux/flatpak
# Pinned: commits are content-addressed, so these are as good as a checksum.
shared_modules=34add58f536223b780a3c9f077980cdaa51fc81f
generator=9d86d336a39b9af38b86f114b6ce5820fe260f91
[ -d $dir/shared-modules ] || {
  git clone -q https://github.com/flathub/shared-modules.git $dir/shared-modules
  git -C $dir/shared-modules checkout -q $shared_modules
}
[ -f $dir/flatpak-cargo-generator.py ] || curl -fsSL \
  "https://raw.githubusercontent.com/flatpak/flatpak-builder-tools/$generator/cargo/flatpak-cargo-generator.py" \
  -o $dir/flatpak-cargo-generator.py
python3 $dir/flatpak-cargo-generator.py Cargo.lock -o $dir/cargo-sources.json
flatpak-builder --user --force-clean --install-deps-from=flathub --repo="${FLATPAK_REPO:-repo}" \
  --install "${FLATPAK_BUILD_DIR:-flatpak-build}" $dir/io.github.blaineam.SnapEye.yml
