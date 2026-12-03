#!/usr/bin/env bash
# Installs the v4l2loopback kernel module on a hosted Ubuntu runner and loads nothing yet.
# The azure kernel's linux-modules-extra package is not always published, so each package is tried
# on its own and the module is built with DKMS when no prebuilt one exists.
# Usage: install-v4l2loopback.sh [extra apt packages...]
set -uo pipefail
sudo apt-get update
sudo apt-get install -y --no-install-recommends "$@" v4l-utils || true
k=$(uname -r)
echo "kernel $k"
if modinfo v4l2loopback > /dev/null 2>&1; then echo "v4l2loopback already available"; exit 0; fi
for p in "linux-modules-extra-$k" v4l2loopback-modules "linux-modules-extra-azure"; do
  sudo apt-get install -y --no-install-recommends "$p" 2>&1 | tail -2 || true
  modinfo v4l2loopback > /dev/null 2>&1 && { echo "v4l2loopback from $p"; exit 0; }
done
sudo apt-get install -y --no-install-recommends dkms "linux-headers-$k" v4l2loopback-dkms 2>&1 | tail -15 || true
if modinfo v4l2loopback > /dev/null 2>&1; then echo "v4l2loopback built with DKMS"; exit 0; fi
dkms status || true
echo "::error::no v4l2loopback module could be installed for kernel $k"
exit 1
