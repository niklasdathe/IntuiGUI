//! IntuiGUI controller backend for LinuxCNC (roadmap phase 1.3–1.4).
//!
//! Task status and commands go through LinuxCNC's documented `linuxcncrsh` text protocol
//! (`linuxcncrsh(1)`) on `127.0.0.1`; fast values and I/O through `halcmd`'s documented
//! command mode (`halcmd(1)`, `-f` reading commands from standard input) in one
//! long-running process. Both are separate GPL programs used at arm's length; LinuxCNC's
//! libraries are never linked (roadmap, "Licence and legal"). Reply formats come from
//! observing the running programs, recorded in `docs/bridge/linuxcnc-observed.md`.

#![forbid(unsafe_code)]
