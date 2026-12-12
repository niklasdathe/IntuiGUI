# Third-party notices

IntuiGUI is proprietary, all rights reserved (see [`LICENSE`](LICENSE)).

The repository currently contains no third-party code. The 2025 Python/QtVCP screen,
which contained files copied from or built on LinuxCNC QtVCP (GPL), was removed from
`main`; it remains in the git history (up to commit `3a306d2`) under the GNU General
Public License version 3, as section 4 of the licence says.

When Rust dependencies are added, this file lists each one that is built into IntuiGUI,
with its licence and copyright notice, generated from `cargo metadata` and checked in CI
(see `docs/roadmap.md`, "Licence and legal"). Only permissive licences on the roadmap's
allowlist are accepted.

## Programs IntuiGUI works with but does not contain

| Program | Licence | How IntuiGUI uses it |
| --- | --- | --- |
| LinuxCNC (incl. `linuxcncrsh`) | GPL-2.0 | Separate program; IntuiGUI talks to it over a local socket and never links it. |
| LinuxCNC HAL library (`liblinuxcnchal`) | LGPL-2.0 (`src/hal/hal_lib.c` header) | Loaded unmodified at run time from the LinuxCNC installation; not shipped with IntuiGUI. Source: https://github.com/LinuxCNC/linuxcnc |
