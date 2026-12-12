//! IntuiGUI's messages between the bridge, the screen and read-only viewers.
//!
//! No I/O, no threads, no clocks: this crate builds for `wasm32-unknown-unknown`, so
//! the phone and browser viewer can use it unchanged (roadmap phase 8).
//!
//! Field names will follow LinuxCNC's documented Python status interface
//! (`linuxcnc.stat`), so that every field can be compared one-to-one with that
//! interface and with linuxcnc-grpc on the simulator (roadmap phase 1.3). The types are
//! added in phase 1, together with those comparisons.

/// Version of the message format. Raised on every incompatible change, so that a
/// screen and a bridge of different versions refuse each other instead of
/// misreading fields.
pub const PROTOCOL_VERSION: u32 = 0;
