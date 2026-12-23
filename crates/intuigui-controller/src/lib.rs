//! The controller interface IntuiGUI talks to (roadmap: "Controller-agnostic").
//!
//! Every controller backend (LinuxCNC first; later a serial controller or our own Rust
//! controller) implements [`Controller`]. The screens and the bridge only see this
//! trait and the types of `intuigui-protocol`, so a backend can be replaced without
//! touching them.
//!
//! The conformance suite (roadmap phase 1.2) lives here too: one scripted scenario with
//! the states every backend must reach, recorded from LinuxCNC on the simulator, so that
//! LinuxCNC is the reference every other backend is held to.

#![forbid(unsafe_code)]

pub mod conformance;

pub use intuigui_protocol::{
    Axis, Capabilities, Command, CommandError, Event, IoValue, MachineStatus, ToolEntry, ToolValues,
};

/// A machine controller, as IntuiGUI sees it.
///
/// Calls are synchronous: a backend does its own I/O and the bridge calls it from its own
/// loop. A call never blocks for longer than the backend's documented timeout.
pub trait Controller {
    /// What the controller can do. Fixed for the life of the connection.
    fn capabilities(&self) -> &Capabilities;

    /// A fresh status snapshot.
    fn status(&mut self) -> Result<MachineStatus, CommandError>;

    /// Send one command. Returns once the controller has accepted it, not once motion
    /// has finished; completion shows in later status snapshots.
    fn command(&mut self, command: &Command) -> Result<(), CommandError>;

    /// Errors and operator messages since the last call, oldest first.
    fn events(&mut self) -> Result<Vec<Event>, CommandError>;

    /// Standing warnings about how the controller is set up, in the operator's words, for
    /// as long as they hold (unlike [`Controller::events`], which happen once).
    fn warnings(&mut self) -> Vec<String> {
        Vec::new()
    }

    /// Read named I/O signals (HAL pins on LinuxCNC). One result per name.
    fn read_io(&mut self, names: &[&str]) -> Result<Vec<IoValue>, CommandError>;

    /// Write a named I/O signal the controller allows writing.
    fn write_io(&mut self, name: &str, value: &IoValue) -> Result<(), CommandError>;

    /// The tools the controller knows (its tool table), in the controller's order.
    fn tool_table(&mut self) -> Result<Vec<ToolEntry>, CommandError>;

    /// End the controller, so that the machine is not left without a screen. Refused while
    /// the machine is not [at rest](MachineStatus::at_rest). Only where
    /// [`Capabilities::shut_down`] says so; [`Controller::ended`] tells when it is done.
    fn shut_down(&mut self) -> Result<(), CommandError> {
        Err(CommandError::Unsupported)
    }

    /// Whether the controller has ended. Asked once [`Controller::status`] fails, to tell
    /// an ended controller from a disturbed connection.
    fn ended(&mut self) -> bool {
        false
    }
}
