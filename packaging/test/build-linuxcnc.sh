#!/usr/bin/env bash
# Builds LinuxCNC 2.10 in /opt/lcnc on Debian 12 and packs it to linuxcnc-debian12.tar.gz, as
# the test tool of debian12.sh; it is never shipped. Same options as in ci.yml.
# Usage (as root, packages of linuxcnc-packages.txt installed): build-linuxcnc.sh COMMIT
set -euo pipefail
out="$PWD/linuxcnc-debian12.tar.gz"
git init -q /opt/lcnc
cd /opt/lcnc
git fetch -q --depth 1 https://github.com/LinuxCNC/linuxcnc.git "$1"
git checkout -q FETCH_HEAD
cd src
./autogen.sh
./configure --with-realtime=uspace --disable-gtk --disable-gui --without-libusb-1.0 \
  --disable-check-runtime-deps --disable-build-documentation
make -j"$(nproc)"
tar -C /opt -czf "$out" --exclude=lcnc/.git --exclude=lcnc/src/objects lcnc
