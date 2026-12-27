//! IntuiGUI's screen logic without a UI toolkit: screen state machines, command gating
//! (what may be pressed in which machine state) and units. Unit-testable without a
//! display or LinuxCNC. Filled in from roadmap phases U and 3; [`job`] gates the start of a
//! program on IntuiCAM's checks, [`readback`] on what a plain program would do.

pub use intuigui_protocol::PROTOCOL_VERSION;

pub mod crash;
pub mod holder;
pub mod intuicam;
pub mod job;
pub mod readback;
