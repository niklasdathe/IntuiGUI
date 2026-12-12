# IntuiGUI

IntuiGUI is the operator screen for LinuxCNC lathes in the Intui toolchain: it shows the
machine, runs the program and sets up the job, on a touchscreen at the machine. It is
being rewritten from scratch in Rust, on the same 3D viewport, machine twin and program
reader as [IntuiCAM](https://github.com/niklasdathe/IntuiCAM), and tested against the
virtual lathes of [linuxcnc-lathe-sim](https://github.com/niklasdathe/linuxcnc-lathe-sim).

> **Status:** no usable code yet. The plan and its order are in
> [`docs/roadmap.md`](docs/roadmap.md); the framework assessment is in
> [`docs/frameworks.md`](docs/frameworks.md). The 2025 Python/QtVCP screen was removed
> and is kept only in the git history.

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
