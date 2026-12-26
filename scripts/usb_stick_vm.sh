#!/usr/bin/env bash
# Tries the USB sticks of the program page (issue #172) on a real Linux kernel: starts Ubuntu
# 24.04 with systemd and udisks2 in QEMU with USB devices plugged in, runs the test
# `sticks_of_this_machine` there and records the kernel's view of the devices for the test
# `sticks_are_found_among_the_devices_of_a_real_kernel`.
#
# The devices: INTUI (FAT32 in a partition), MY STICK (FAT32 without partitions, a space in
# its name) and one without a file system.
#
# Needs root on Ubuntu 24.04 and: qemu-system-x86 mmdebstrap dosfstools mtools fdisk.
# Usage: scripts/usb_stick_vm.sh WORK_FOLDER   (takes about 5 minutes the first time)
set -euo pipefail
repo=$(cd "$(dirname "$0")/.." && pwd)
work=$(mkdir -p "$1" && cd "$1" && pwd)
cd "$work"

[[ -d root ]] || mmdebstrap --variant=apt \
  --include=linux-image-virtual,systemd,systemd-sysv,udev,dbus,udisks2,libcom-err2,polkitd,kmod \
  noble root > /dev/null

bin=$(cd "$repo" && cargo test -p intuigui-app --lib --no-run 2>&1 |
  sed -n 's/.*Executable unittests src\/lib.rs (\(.*\))/\1/p')

strip -o root/usr/local/bin/sticks "$repo/$bin"
cat > root/usr/local/bin/record <<'SH'
#!/bin/bash
exec > /dev/ttyS0 2>&1
cd /
sticks --ignored --nocapture sticks_of_this_machine
systemctl status --no-pager --full udisks2
echo "== mountinfo"
cat /proc/self/mountinfo
echo "== sysfs"
for link in /sys/class/block/sd*; do
  echo "${link#/sys/} -> $(readlink "$link")"
  real=$(readlink -f "$link")
  for f in dev size partition device/model; do
    [[ -f $real/$f ]] && echo "${real#/sys/}/$f = $(cat "$real/$f")"
  done
done
echo "== end"
systemctl poweroff --force --force
SH
chmod +x root/usr/local/bin/record
cat > root/etc/systemd/system/record.service <<'UNIT'
[Unit]
After=multi-user.target udisks2.service
[Service]
ExecStart=/usr/local/bin/record
[Install]
WantedBy=graphical.target multi-user.target
UNIT
mkdir -p root/etc/systemd/system/multi-user.target.wants
ln -sf ../record.service root/etc/systemd/system/multi-user.target.wants/record.service
# a login on the serial line would hang up on the record
ln -sf /dev/null root/etc/systemd/system/serial-getty@ttyS0.service
echo '/dev/vda / ext4 defaults 0 1' > root/etc/fstab
rm -f disk.img && truncate -s 2G disk.img && mkfs.ext4 -q -d root disk.img
cp root/boot/vmlinuz-* vmlinuz

printf 'G21 G18 G8 G95\nT1 M6\nG0 X20 Z2\nM30\n' > shaft.ngc
rm -f usb*.img
truncate -s 64M usb1.img usb2.img usb3.img
printf 'start=2048, type=c\n' | sfdisk -q usb1.img
mkfs.vfat -F 32 -s 1 -n INTUI --offset 2048 usb1.img 64512 > /dev/null
mcopy -i usb1.img@@1M shaft.ngc ::shaft.ngc
mkfs.vfat -F 32 -s 1 -n 'MY STICK' usb2.img > /dev/null

accel=tcg; [[ -w /dev/kvm ]] && accel=kvm
stick() { echo "-drive if=none,id=u$1,format=raw,file=usb$1.img -device usb-storage,drive=u$1,removable=on"; }
# shellcheck disable=SC2046
timeout 600 qemu-system-x86_64 -accel "$accel" -m 1024 -smp 2 -nographic -no-reboot \
  -kernel vmlinuz -append 'root=/dev/vda rw console=ttyS0 quiet' \
  -drive file=disk.img,format=raw,if=virtio -device qemu-xhci \
  $(stick 1) $(stick 2) $(stick 3) \
  < /dev/null | tr -d '\r' > console.log || true
grep -a 'sticks: \|test result' console.log
out="$repo/crates/intuigui-app/tests/reference/usb"
mkdir -p "$out"
sed -n '/^== mountinfo$/,/^== sysfs$/p' console.log | grep -v '^==' > "$out/sticks.mountinfo"
sed -n '/^== sysfs$/,/^== end$/p' console.log | grep -v '^==' > "$out/sticks.sysfs"
grep -aq 'test result: ok. 1 passed' console.log
