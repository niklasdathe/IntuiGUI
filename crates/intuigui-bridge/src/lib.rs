//! IntuiGUI's own bridge to LinuxCNC (roadmap phase 1).
//!
//! Task status and commands go through LinuxCNC's documented `linuxcncrsh` protocol
//! (`linuxcncrsh(1)`) on `127.0.0.1`; fast values come from HAL pins of IntuiGUI's own
//! userspace component (`intuigui-hal`). LinuxCNC's GPL libraries are never linked
//! (roadmap, "Licence and legal").
