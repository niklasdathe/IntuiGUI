# IntuiGUI

IntuiGUI is the operator screen for LinuxCNC lathes in the Intui toolchain: it shows the
machine, runs the program and sets up the job, on a touchscreen at the machine. It is
being rewritten from scratch in Rust, on the same 3D viewport, machine twin and program
reader as [IntuiCAM](https://github.com/niklasdathe/IntuiCAM), and tested against the
virtual lathes of [linuxcnc-lathe-sim](https://github.com/niklasdathe/linuxcnc-lathe-sim).

**[Try the IntuiGUI demo in your browser](https://niklasdathe.github.io/IntuiGUI/)**
(WebAssembly, runs locally in your browser). The demo drives IntuiGUI's mock controller,
a stand-in lathe: it is not connected to LinuxCNC or to any machine, and nothing leaves
the page. Two demo programs are on the program page.

![IntuiGUI machine page, light](docs/images/machine-page-ready.png)

![IntuiGUI machine page, dark](docs/images/machine-page-ready-dark.png)

*The machine page in the light and the dark variant of the Intui theme it shares with
IntuiCAM (pick one behind the gear wheel; [design system](docs/design-system.md)),
rendered by the page test on the mock controller after it pressed the buttons and checked
each result. On top, the machine state in its IEC 60073 colour; left, the tool position (X as a
diameter) and jogging laid out as the axes lie on the lathe; middle, the next step,
spindle and coolant; right, the overrides and, once G-code is switched on behind the gear
wheel, typed commands with their history.*

![IntuiGUI program page](docs/images/program-page.png)

*The program page, paused in `turn.ngc` by the page test: the programs of a folder, the
program text with the line the controller reports highlighted, and Continue, One line and
Stop. The live test does the same on LinuxCNC and checks state, file and line against
`linuxcnc.stat` ([render on LinuxCNC](docs/images/program-page-linuxcnc.png)).*

![IntuiGUI program page drawing the toolpath while LinuxCNC runs it](docs/images/program-toolpath.png)

*The program page on LinuxCNC during the second turning pass of `turn.ngc`. Above the
text is the toolpath, read with IntuiCAM's G-code reader: red dashed rapids, blue
feeds, the moves already done faded, and the current line in bold. The tool's trace
from the status is drawn in grey, and the ring marks where the tool is now. Every move
drawn is checked against LinuxCNC's own interpreter (`rs274`) to within 1 µm. The
recorded trace is checked against the sim's `trace_check.py` and stays within 2 µm of
LinuxCNC's path.*

![IntuiGUI program page with a STEP part held in the chuck](docs/images/part-hold.png)

*A STEP file on the program page, without a computer beside the machine: choose the
material, let IntuiCAM plan and check the part, hold the bar as drawn, set the zero, and
run it. Each operation can be changed or left out
([operations](docs/images/part-operations.png)). The program is byte for byte the one
IntuiCAM's command line writes.*

![IntuiGUI program page with an IntuiCAM project](docs/images/project-page.png)

*An IntuiCAM project opened on the program page: the part, the bar and the chuck in
IntuiCAM's own lathe view (shared crate `intuicam-view`). Toolpath switches to the
posted program's toolpath. The program IntuiGUI posts from
the project is checked to equal the one IntuiCAM posts, byte for byte.*

![A scanned part changed on the program page](docs/images/scan-changed.png)

*An existing part changed without a drawing: its scan opened on the program page, two
diameters made smaller and a groove added by tapping the surfaces. Red is cut away, every
other surface stays. The scan is simulated: neither the scanner nor the lathe has been
built. The program is checked to equal the one IntuiCAM posts for the same changes, byte
for byte.*

![A thread on the cycles page](docs/images/cycles-thread.png)

*Turning, drilling and threading without a drawing: each step is a short form, and the page
draws the result. IntuiCAM plans, simulates and reads back the program before it can be run.
Checked against LinuxCNC's own cycles and run on the simulated LinuxCNC lathe; not tried on
metal.*

![IntuiGUI tools page on LinuxCNC](docs/images/tools-page-linuxcnc.png)

*The tools page on LinuxCNC after the live test touched off T1: the part's front face is the
zero point, and a measured diameter of 24.8 mm gave the tool its X offset. LinuxCNC's own
status and tool table hold the same values.*

![IntuiGUI messages page on LinuxCNC](docs/images/messages-page-linuxcnc.png)

*The messages page on LinuxCNC after the live test ran four faulty programs from the
program page: every error and operator message the sim's own runner reports for them is in
the log, newest first. Errors also show as a "new error" badge on the other pages.*

![The viewer in a phone-sized browser: live, without contact, live again](docs/images/viewer-in-browser.png)

*The lathe on a phone, only to look at: press "Watch on a phone" behind the gear wheel
of IntuiGUI and [point the phone's camera at the code](docs/images/viewer-switch.png). Left, a
program running on the mock lathe; middle, IntuiGUI was frozen for six seconds, so the page
says that its values are old; right, live again. Taken in Chromium at the size and
sharpness of a phone; not tried on a real phone yet. Nothing on the page controls the
machine, and the server behind it has no way to.*

> **Status:** early. The controller interface is done and tested: our own LinuxCNC
> backend is checked live against LinuxCNC (`linuxcnc.stat`) and linuxcnc-grpc on the
> virtual lathes. The machine page (jog, typed commands, spindle, coolant, overrides) and the program page
> (pick, run, pause, one line, stop, line highlight) are prototypes for the usability tests,
> and a messages page logs every LinuxCNC error and operator message (IntuiGUI must be
> the only error reader on the machine), written after the [task analysis](docs/usability/task-analysis.md). The plan and its
> order are in [`docs/roadmap.md`](docs/roadmap.md), the design rules in
> [`docs/design-system.md`](docs/design-system.md). The 2025 Python/QtVCP screen was
> removed and is kept only in the git history.

## Install on the machine

The Debian package is for the Linux computer that runs LinuxCNC: Debian 12 or newer and
Raspberry Pi OS from 2023 on (`amd64` or `arm64`). It is built by the
[`Package` workflow](https://github.com/niklasdathe/IntuiGUI/actions/workflows/package.yml)
(artifacts of each run; [releases](https://github.com/niklasdathe/IntuiGUI/releases) once a
version is tagged).

```sh
sudo apt install ./intuigui_*_amd64.deb   # on a Raspberry Pi: _arm64.deb
intuigui --setup ~/linuxcnc/configs/my-lathe/my-lathe.ini
linuxcnc ~/linuxcnc/configs/my-lathe/my-lathe.ini   # opens IntuiGUI
```

- The package loads IntuiGUI's firewall rule at every start of the computer, before the
  network, so other computers cannot reach LinuxCNC's control ports.
- `--setup` gives LinuxCNC its own passwords on this machine, makes it open IntuiGUI and
  lets only the file's owner read the file. It adds one marked block at the top of the INI
  file and changes nothing else; delete the block to go back to the old screen.
- IntuiGUI works **only with LinuxCNC 2.10**, see below. Debian 12's own package is 2.9, which
  it refuses with a message.
- Closing IntuiGUI asks whether to end LinuxCNC too, once the machine stands still. When
  LinuxCNC ends, IntuiGUI closes after five seconds.
- `sudo apt remove intuigui` takes the firewall rule away again.

![IntuiGUI on a clean Debian 12 machine, opened by LinuxCNC](docs/images/issues/78/installed-debian12.png)

*The installed package on a clean Debian 12 machine after a restart: LinuxCNC 2.10 on the
virtual ModuLathe v2 opened it, and the ports are closed, so there is no warning (64 colours).*

CI installs the package on a clean Debian 12 machine and checks from a second computer that
the ports stay closed through restarts, an update and restarts of Debian's own firewall. A
Raspberry Pi has not been tried yet.

### Getting LinuxCNC 2.10

LinuxCNC's download page still offers 2.9 (checked 2026-12-23), so 2.10 has to be built on the
machine's computer or on another one with the same Debian version and processor. LinuxCNC's
manual describes it in [Building LinuxCNC](https://linuxcnc.org/docs/devel/html/code/building-linuxcnc.html);
in short, at the commit IntuiGUI is tested with:

```sh
sudo apt install git dpkg-dev
git clone https://github.com/LinuxCNC/linuxcnc.git linuxcnc-dev
cd linuxcnc-dev
git checkout f6d2c4efbe7be7a5d8fd3aef4f9cd42fc2ee022f
./debian/configure no-docs
sudo apt build-dep .
DEB_BUILD_OPTIONS=nocheck dpkg-buildpackage -b -uc
sudo apt install ../linuxcnc-uspace_2.10*.deb
```

Copy your machine's configuration folder first. IntuiGUI's CI builds this commit on Debian 12
without the packaging step ([`build-linuxcnc.sh`](packaging/test/build-linuxcnc.sh)); making the
package, and a Raspberry Pi, have not been tried here.

![IntuiGUI refuses LinuxCNC 2.9](docs/images/no-controller.png)

## Watch from a phone or another computer

![A program running, on the phone's page: state, position and toolpath, and scrolled down to the machine in 3D](docs/images/viewer-machine.png)

![The code on the lathe's screen, the phone's page, and the page after watching was switched off and on](docs/images/viewer-key.png)

Press the gear wheel, **Watch on a phone**, then **Show on phones**, and scan the
code. It shows the machine's state, how far the program is, the tool position, spindle,
toolpath, the machine in 3D and the last messages. It is off after every start; `intuigui --viewer` switches it
on by itself.

- **It cannot control the machine.** The feed goes one way, the server refuses everything
  but reading and is built without the controller interface (checked in CI).
- **Only someone with the code can watch.** The code holds a random key that changes every time
  watching is switched on, so old links stop working and the page then asks to scan again.
  Without the key the lathe's computer shows nothing. The connection is not encrypted:
  somebody who records the network could still read along. Computers outside the local
  network get no answer.
- The 3D machine is the one of the lathe's 3D twin page: same shapes, same view, moved ten
  times a second. A finger turns it, two fingers zoom, a double tap puts it back. The bar is
  drawn uncut. The Intui lathe's own shapes are 16 MB, sent once per visit.
- The time left is IntuiCAM's estimate at 100 % feed. It is missing for machines
  IntuiCAM does not know and for programs with loops.
- "Add to Home Screen" works as far as the phone allows it for a page without HTTPS, and only
  until the code changes.
- If the page says "No contact" although IntuiGUI runs, look whether the computer's own
  firewall lets port 8080 through (`--viewer-port` takes another one).

## Try it

```sh
cargo run -p intuigui-app              # on the mock controller
cargo run -p intuigui-app -- --linuxcnc   # on a running LinuxCNC (linuxcncrsh on port 5007)
cargo run -p intuigui-app -- --linuxcnc --ini lathe.ini   # port and passwords from LinuxCNC's INI file
cargo run -p intuigui-app -- --programs ~/nc_files   # folder listed on the program page
cargo run -p intuigui-app -- --models ../linuxcnc-lathe-sim   # the lathe's own 3D model on the 3D twin page
cargo run -p intuigui-app -- --linuxcnc --scans ~/scans   # folder the scanner writes its profiles to
cargo run -p intuigui-app -- --linuxcnc --simulated-scanner   # try the scan without a scanner
```

With a scanner, the program page scans the finished part and makes its measurement report
([how it works](docs/roadmap.md#backlog-8-scan-edit-machine)). `--beam-ahead` is the distance
from the tools to the scanner's beam in mm; 109 is the design value of the Intui lathe and has to
be measured on a real one.

The browser demo is the same app built for WebAssembly with
[trunk](https://trunkrs.dev): `cd crates/intuigui-app && trunk serve` (needs
`rustup target add wasm32-unknown-unknown`). The `Pages` workflow deploys it to
[niklasdathe.github.io/IntuiGUI](https://niklasdathe.github.io/IntuiGUI/) on every push to
`main`.

IntuiGUI must be the only program that reads LinuxCNC's errors. LinuxCNC keeps one
error queue and each reader takes the errors it reads, so do not run AXIS, another
`linuxcncrsh` client that sends `get error`, or linuxcnc-grpc with its error channel on
alongside it, or IntuiGUI will miss errors (issue #18). Status-only clients are fine.

LinuxCNC's control ports (5005 and 5007) are open to every computer on the network, and
port 5005 has no password. The package closes them (above). Without it, load the rule by
hand after each start: `sudo nft -f packaging/firewall/intuigui.nft`. The machine page warns
while the ports are open. `intuigui --setup` sets own `linuxcncrsh` passwords, but don't rely
on passwords alone: port 5005 has none, and other users of the same computer can see them
in the list of running programs (issue #78).

From the source, build the phone's page once with `cd crates/intuigui-viewer && trunk build
--release`, then `cargo run -p intuigui-app -- --viewer --viewer-files crates/intuigui-viewer/dist`.

Screenshots are regenerated with `INTUIGUI_SCREENSHOTS=1 cargo test -p intuigui-app`.

## Principles

- **Intuitive to use**, verified by usability tests, not assumed.
- **Our own implementations**, in Rust, each tested against a proven implementation
  (LinuxCNC itself, `rs274`, `halcmd`, linuxcnc-grpc).
- **Never in the safety chain**: E-stop, feed hold and limits stay in LinuxCNC and the
  hardware.
- **Clean room**: no code is copied from other projects; LinuxCNC is used as a separate
  program and never linked.

## Safety

Experimental software that is meant to drive machine tools. Do not use it on a real
machine. Any use is at your own risk.

## Licence

Proprietary, all rights reserved: see [`LICENSE`](LICENSE). No permission is given to use,
copy, modify or distribute IntuiGUI without the copyright holder's written permission.
Third-party notices: [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md). Versions
published before 12 December 2026 under GPL-3.0 stay available under that licence.
