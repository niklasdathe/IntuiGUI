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
IntuiCAM (pick one at the foot of the page; [design system](docs/design-system.md)),
rendered by the page test on the mock controller after it pressed the buttons and checked
each result. On top, the machine state in its IEC 60073 colour; left, the tool position (X as a
diameter) and jogging laid out as the axes lie on the lathe; middle, the next step,
spindle, coolant and overrides; right, typed G-code with its history.*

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

![IntuiGUI messages page on LinuxCNC](docs/images/messages-page-linuxcnc.png)

*The messages page on LinuxCNC after the live test ran four faulty programs from the
program page: every error and operator message the sim's own runner reports for them is in
the log, newest first. Errors also show as a "new error" badge on the other pages.*

> **Status:** early. The controller interface is done and tested: our own LinuxCNC
> backend is checked live against LinuxCNC (`linuxcnc.stat`) and linuxcnc-grpc on the
> virtual lathes. The machine page (jog, typed commands, spindle, coolant, overrides) and the program page
> (pick, run, pause, one line, stop, line highlight) are prototypes for the usability tests,
> and a messages page logs every LinuxCNC error and operator message (IntuiGUI must be
> the only error reader on the machine), written after the [task analysis](docs/usability/task-analysis.md). The plan and its
> order are in [`docs/roadmap.md`](docs/roadmap.md), the design rules in
> [`docs/design-system.md`](docs/design-system.md). The 2025 Python/QtVCP screen was
> removed and is kept only in the git history.

## Try it

```sh
cargo run -p intuigui-app              # on the mock controller
cargo run -p intuigui-app -- --linuxcnc   # on a running LinuxCNC (linuxcncrsh on port 5007)
cargo run -p intuigui-app -- --linuxcnc --ini lathe.ini   # port and passwords from LinuxCNC's INI file
cargo run -p intuigui-app -- --programs ~/nc_files   # folder listed on the program page
```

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
port 5005 has no password. On a machine connected to a network, load IntuiGUI's firewall
rule: `sudo nft -f packaging/firewall/intuigui.nft` (until the next restart; the packages of
roadmap phase 7.2 will load it at every start). The machine page warns while the ports are
open. Own `linuxcncrsh` passwords go into LinuxCNC's INI file,
`DISPLAY = linuxcncrsh --connectpw … --enablepw …`, which `--ini` reads; keep that file
readable for the machine's user only, and don't rely on passwords alone (issue #78).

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
