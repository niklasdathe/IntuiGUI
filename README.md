# IntuiGUI

IntuiGUI is the operator screen for LinuxCNC lathes in the Intui toolchain: it shows the
machine, runs the program and sets up the job, on a touchscreen at the machine. It is
being rewritten from scratch in Rust, on the same 3D viewport, machine twin and program
reader as [IntuiCAM](https://github.com/niklasdathe/IntuiCAM), and tested against the
virtual lathes of [linuxcnc-lathe-sim](https://github.com/niklasdathe/linuxcnc-lathe-sim).

![IntuiGUI machine page on LinuxCNC](docs/images/machine-page-linuxcnc.png)

*The machine page on LinuxCNC 2.10 (the ModuLathe v2 of linuxcnc-lathe-sim), rendered by
the live test after it pressed the buttons and checked each result against LinuxCNC's own
status. On top, the machine state in its IEC 60073 colour; left, the tool position (X as a
diameter) and jogging laid out as the axes lie on the lathe; middle, the next step,
spindle, coolant and overrides; right, typed G-code with its history.*

![IntuiGUI program page on LinuxCNC](docs/images/program-page-linuxcnc.png)

*The program page on the same LinuxCNC, paused in `turn.ngc` by the live test: the
programs of a folder, the program text with the line LinuxCNC reports highlighted, and
Continue, One line and Stop. State, file and line were checked against `linuxcnc.stat`.*

> **Status:** early. The controller interface is done and tested: our own LinuxCNC
> backend is checked live against LinuxCNC (`linuxcnc.stat`) and linuxcnc-grpc on the
> virtual lathes. The machine page (jog, typed commands, spindle, coolant, overrides) and the program page
> (pick, run, pause, one line, stop, line highlight) are prototypes for the usability tests, written after the [task analysis](docs/usability/task-analysis.md). The plan and its
> order are in [`docs/roadmap.md`](docs/roadmap.md), the design rules in
> [`docs/design-system.md`](docs/design-system.md). The 2025 Python/QtVCP screen was
> removed and is kept only in the git history.

## Try it

```sh
cargo run -p intuigui-app              # on the mock controller
cargo run -p intuigui-app -- --linuxcnc   # on a running LinuxCNC (linuxcncrsh on port 5007)
cargo run -p intuigui-app -- --programs ~/nc_files   # folder listed on the program page
```

IntuiGUI must be the only program that reads LinuxCNC's errors. LinuxCNC keeps one
error queue and each reader takes the errors it reads, so do not run AXIS, another
`linuxcncrsh` client that sends `get error`, or linuxcnc-grpc with its error channel on
alongside it, or IntuiGUI will miss errors (issue #18). Status-only clients are fine.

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
