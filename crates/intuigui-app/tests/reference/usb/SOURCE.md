# USB sticks as Linux shows them

`sticks.mountinfo` is `/proc/self/mountinfo` and `sticks.sysfs` the entries of
`/sys/class/block/sd*`, both recorded on 2026-12-26 on Ubuntu 24.04 (Linux 6.8, udisks2
2.10.1) in QEMU 8.2 with three USB sticks plugged in, by `scripts/usb_stick_vm.sh`, which
also says what is on each stick. `a -> b` is a link, `a = b` a file with its content.
Our own recording; no third-party text.
