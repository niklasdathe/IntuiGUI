//! IntuiGUI's own binding to LinuxCNC's HAL C API (roadmap phase 1.2).
//!
//! Written from the documented API (`hal(3)` man pages: `hal_init`, `hal_pin_*_new`,
//! `hal_ready`, `hal_exit`), not from LinuxCNC's source. The library
//! (`liblinuxcnchal.so`, LGPL) is loaded at run time, unmodified, from the LinuxCNC
//! installation, so IntuiGUI builds and ships without it.
