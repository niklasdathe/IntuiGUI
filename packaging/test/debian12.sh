#!/usr/bin/env bash
# Installs the package on a clean Debian 12 machine and tries the control ports from a
# second computer, through restarts, an update and removal (roadmap 7.2, issue #78).
# Usage: packaging/test/debian12.sh PACKAGE.deb LINUXCNC.tar.gz LATHE_SIM_DIR OUTPUT_DIR
#
# References: Debian's own cloud image, unchanged, and LinuxCNC 2.10 (build-linuxcnc.sh). The truth
# is what the second computer (this host, on a virtual cable) can open with bash's
# /dev/tcp; before the package is installed it must reach both ports, so a "closed" later
# is the rule's work. systemctl(1) and stat(1) give the service state and file rights.
#
# Needs KVM, qemu-system-x86, genisoimage, curl and sudo without a password.
set -euo pipefail
deb="$(readlink -f "$1")"; lcnc="$(readlink -f "$2")"; sim="$(readlink -f "$3")"
out="$(mkdir -p "$4" && readlink -f "$4")"
image=https://cloud.debian.org/images/cloud/bookworm/latest/debian-12-genericcloud-amd64.qcow2
work="$(mktemp -d)"
# RFC 5737 TEST-NET-2: never used on a real network.
host=198.51.100.1; lathe=198.51.100.2

cleanup() {
  sudo kill "$(sudo cat "$work/qemu.pid" 2>/dev/null)" 2>/dev/null || true
  sudo ip link delete intuigui-tap 2>/dev/null || true
  cp "$work/serial.log" "$out/" 2>/dev/null || true
}
trap cleanup EXIT

step() { printf '\n== %s\n' "$*"; }
fail() {
  echo "FAILED: $*" >&2
  on 'systemctl status --no-pager -l lathe intuigui-firewall nftables
      sudo journalctl -b --no-pager -o cat -u lathe -u intuigui-firewall -u nftables | tail -60
      tail -n 60 /tmp/linuxcnc.debug.* /tmp/linuxcnc.print.* ~/linuxcnc_*.txt 2>/dev/null; ps axo user,args | grep -i [l]inuxcnc
      sudo nft list ruleset; ss -ltn' >&2 || true
  exit 1
}
on() { ssh -i "$work/key" -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null \
  -o LogLevel=ERROR -o ConnectTimeout=3 -o ServerAliveInterval=5 "lathe@$lathe" "$@"; }
to() { scp -q -r -i "$work/key" -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null \
  -o LogLevel=ERROR "$1" "lathe@$lathe:$2"; }
open_from_here() { timeout 3 bash -c "exec 3<>/dev/tcp/$lathe/$1" 2>/dev/null; }
open_there() { on "timeout 3 bash -c 'exec 3<>/dev/tcp/127.0.0.1/$1' 2>/dev/null"; }
until_true() { local t=$1; shift; for _ in $(seq "$t"); do "$@" && return; sleep 1; done; return 1; }
# LinuxCNC runs, and the second computer: `expect open|closed WHEN`.
expect() {
  until_true 60 open_there 5007 || fail "LinuxCNC did not start ($2)"
  for port in 5005 5007; do
    open_there "$port" || fail "port $port does not answer on the machine itself ($2)"
    if open_from_here "$port"; then now=open; else now=closed; fi
    echo "second computer, port $port: $now ($2)"
    [ "$now" = "$1" ] || fail "port $port is $now, expected $1 ($2)"
  done
}

step "A clean Debian 12 machine"
curl -fsSL --retry 3 -o "$work/disk.qcow2" "$image"
qemu-img resize -q "$work/disk.qcow2" 12G
ssh-keygen -q -t ed25519 -N '' -f "$work/key"
printf 'instance-id: lathe\nlocal-hostname: lathe\n' > "$work/meta-data"
cat > "$work/user-data" <<EOF
#cloud-config
users:
  - name: lathe
    shell: /bin/bash
    sudo: ALL=(ALL) NOPASSWD:ALL
    ssh_authorized_keys: ["$(cat "$work/key.pub")"]
EOF
cat > "$work/network-config" <<EOF
version: 2
ethernets:
  internet: {match: {macaddress: "52:54:00:00:00:01"}, dhcp4: true}
  workshop: {match: {macaddress: "52:54:00:00:00:02"}, addresses: [$lathe/24]}
EOF
(cd "$work" && genisoimage -quiet -output seed.iso -volid cidata -joliet -rock user-data meta-data network-config)
sudo ip tuntap add intuigui-tap mode tap
sudo ip addr add "$host/24" dev intuigui-tap
sudo ip link set intuigui-tap up
sudo qemu-system-x86_64 -enable-kvm -cpu host -smp 4 -m 6G -display none -daemonize \
  -pidfile "$work/qemu.pid" -serial "file:$work/serial.log" \
  -drive "file=$work/disk.qcow2,if=virtio" -drive "file=$work/seed.iso,media=cdrom" \
  -nic user,model=virtio-net-pci,mac=52:54:00:00:00:01 \
  -nic tap,ifname=intuigui-tap,script=no,downscript=no,model=virtio-net-pci,mac=52:54:00:00:00:02
until_true 120 on true || { cat "$work/serial.log"; exit 1; }
on 'cloud-init status --wait >/dev/null || true; . /etc/os-release; echo "$PRETTY_NAME, $(uname -r)"'

step "LinuxCNC 2.10 with the virtual ModuLathe v2, started with the machine"
to "$lcnc" /home/lathe/lcnc.tar.gz
to "$(dirname "$0")/linuxcnc-packages.txt" /home/lathe/packages.txt
to "$sim" /home/lathe/sim
on 'sudo apt-get update -qq
    (cat packages.txt; echo xvfb xauth imagemagick) | DEBIAN_FRONTEND=noninteractive xargs sudo -E apt-get install -y -qq --no-install-recommends >/dev/null
    sudo tar -C /opt -xzf lcnc.tar.gz && cat /opt/lcnc/VERSION && mkdir "my lathe"'
on 'python3 - ' <<'EOF'
import shutil, sys
sys.path.insert(0, "/home/lathe/sim/runner")
import run_headless
src, dst = "/home/lathe/sim/configs/modulathe_v2/", "/home/lathe/my lathe/"
shutil.copy(src + "tool.tbl", dst + "tool.tbl")
open(dst + "lathe.var", "w").close()
run_headless.stage_headless_ini(src + "modulathe_v2_headless.ini", dst + "lathe.ini",
    display_cmd="linuxcncrsh", param_file=dst + "lathe.var", tool_table=dst + "tool.tbl")
EOF
on 'sudo tee /etc/systemd/system/lathe.service >/dev/null' <<'EOF'
[Unit]
Description=Test only: a screen and LinuxCNC on it at every start
[Service]
User=lathe
Environment=HOME=/home/lathe PATH=/opt/lcnc/bin:/opt/lcnc/scripts:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin
Environment=LD_LIBRARY_PATH=/opt/lcnc/lib PYTHONPATH=/opt/lcnc/lib/python
ExecStart=/usr/bin/xvfb-run -a -s "-screen 0 1280x800x24" /opt/lcnc/scripts/linuxcnc "/home/lathe/my lathe/lathe.ini"
[Install]
WantedBy=multi-user.target
EOF
on 'sudo systemctl daemon-reload && sudo systemctl enable -q --now lathe'
expect open "without IntuiGUI"

step "Install"
to "$deb" /home/lathe/intuigui.deb
on 'sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -qq ./intuigui.deb >/dev/null; intuigui --version'
expect closed "right after the installation, LinuxCNC still running"

step "Prepare the machine's configuration and restart the computer"
on 'intuigui --setup "my lathe/lathe.ini" && stat -c "%a %U %n" "my lathe/lathe.ini"
    [ "$(stat -c "%a %U" "my lathe/lathe.ini")" = "600 lathe" ]' || fail setup
on 'sudo systemctl reboot' || true
until_true 30 bash -c "! ping -c1 -W1 $lathe >/dev/null" || fail "no restart"
# The second computer keeps trying from the first moment the network is up.
tries=0
until on 'sudo systemctl is-active -q lathe' 2>/dev/null; do
  for port in 5005 5007; do
    if open_from_here "$port"; then fail "port $port was open while starting"; fi
  done
  tries=$((tries + 1)); [ "$tries" -lt 300 ] || fail "no start"; sleep 0.2
done
echo "closed at each of $tries tries while starting"
expect closed "after the restart"
on 'systemctl is-active intuigui-firewall && systemctl show -p ActiveEnterTimestampMonotonic intuigui-firewall network.target
    a=$(systemctl show --value -p ActiveEnterTimestampMonotonic intuigui-firewall)
    b=$(systemctl show --value -p ActiveEnterTimestampMonotonic network.target)
    [ "$a" -gt 0 ] && [ "$a" -lt "$b" ]' || fail "the rule was not loaded before the network"

step "The passwords stay with the machine's user"
on 'w="$(sed -n "s/^DISPLAY = linuxcncrsh --connectpw \([^ ]*\) .*/\1/p" "my lathe/lathe.ini")"
    [ "${#w}" = 15 ] || exit 1
    ls -la "my lathe"
    ! sudo -u nobody grep -rlF "$w" "/home/lathe/my lathe" /tmp /var/tmp 2>/dev/null | grep . ' \
  || fail "another user can read the passwords"

step "IntuiGUI, opened by LinuxCNC"
until_true 60 on 'pgrep -xa intuigui' || fail "LinuxCNC did not open IntuiGUI"
sleep 8
on 'export DISPLAY="$(tr "\0" "\n" < /proc/$(pgrep -x intuigui)/environ | sed -n "s/^DISPLAY=//p")"
    export XAUTHORITY="$(tr "\0" "\n" < /proc/$(pgrep -x intuigui)/environ | sed -n "s/^XAUTHORITY=//p")"
    import -window root /tmp/screen.png'
on 'cat /tmp/screen.png' > "$out/installed-debian12.png"
# Also in the log, for whoever can read only that: `base64 -d` gives the picture.
echo "::group::Screenshot, 64 colours, base64"
on 'convert /tmp/screen.png -colors 64 PNG8:- | base64 -w 1000'
echo "::endgroup::"
on 'pgrep -x intuigui >/dev/null' || fail "IntuiGUI closed again"

step "Debian's own firewall service empties every table; the rule must come back"
for action in start reload restart stop; do
  on "sudo systemctl $action nftables"
  expect closed "after nftables $action"
done

step "Update"
on 'sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --reinstall ./intuigui.deb >/dev/null'
expect closed "after an update"

step "Remove"
on 'sudo DEBIAN_FRONTEND=noninteractive apt-get purge -y -qq intuigui >/dev/null
    ! sudo nft list table inet intuigui 2>/dev/null
    ! find / -xdev -name "*intuigui*" -not -path "/proc/*" -not -path "/home/lathe/*" 2>/dev/null | grep .' \
  || fail "something is left"
expect open "after the removal"
printf '\nAll steps passed.\n'
