# IntuiGUI

IntuiGUI is the operator screen for LinuxCNC lathes in the Intui toolchain: it shows the
machine, runs the program and sets up the job, on a touchscreen at the machine. It is
being rewritten from scratch in Rust, on the same 3D viewport, machine twin and program
reader as [IntuiCAM](https://github.com/niklasdathe/IntuiCAM), and tested against the
virtual lathes of [linuxcnc-lathe-sim](https://github.com/niklasdathe/linuxcnc-lathe-sim).

![IntuiGUI machine page, light](docs/images/machine-page-ready.png)

![IntuiGUI machine page, dark](docs/images/machine-page-ready-dark.png)

*The machine page in the light and the dark variant of the Intui theme it shares with
IntuiCAM (pick one at the foot of the page; [design system](docs/design-system.md)),
rendered by the page test on the mock controller after it pressed the buttons and checked
each result. On top, the machine state in its IEC 60073 colour; left, the tool position (X as a
diameter) and jogging laid out as the axes lie on the lathe; middle, the next step,
spindle, coolant and overrides; right, typed G-code with its history.*

> **Status:** early. The controller interface is done and tested: our own LinuxCNC
> backend is checked live against LinuxCNC (`linuxcnc.stat`) and linuxcnc-grpc on the
> virtual lathes. The machine page (jog, typed commands, spindle, coolant, overrides) is a prototype for
> the usability tests, written after the [task analysis](docs/usability/task-analysis.md). The plan and its
> order are in [`docs/roadmap.md`](docs/roadmap.md), the design rules in
> [`docs/design-system.md`](docs/design-system.md). The 2025 Python/QtVCP screen was
> removed and is kept only in the git history.

## Try it

```sh
cargo run -p intuigui-app              # on the mock controller
cargo run -p intuigui-app -- --linuxcnc   # on a running LinuxCNC (linuxcncrsh on port 5007)
```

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
