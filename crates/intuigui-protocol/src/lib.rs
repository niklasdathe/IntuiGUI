//! The controller interface's data: what IntuiGUI knows about a machine and what it can
//! ask of it, independent of which controller runs the machine (roadmap: "Controller-
//! agnostic"). LinuxCNC is the first backend; a future Rust controller or a serial
//! controller plugs in behind the same types.
//!
//! No I/O, no threads, no clocks: this crate builds for `wasm32-unknown-unknown`, so the
//! phone and browser viewer can use it unchanged (roadmap phase 8).
//!
//! Words are controller-neutral and follow the standards: axis letters and directions
//! per ISO 841:2001 (machine coordinate system, axis letters `X Y Z A B C U V W`),
//! program terms per ISO 6983-1:2009 (program, block, manual data input). Each backend
//! documents how its controller's own values map onto these.

#![forbid(unsafe_code)]

use intuigui_words::tr;
use serde::{Deserialize, Serialize};

mod wheel;

pub use wheel::{BarMaterial, BarState, HandWheel, Stock, TailstockPlace, WheelHold, WheelSetting};

/// Version of the message format. Raised on every incompatible change, so that a screen
/// and a bridge of different versions refuse each other instead of misreading fields.
///
/// 2: tools and work offsets can be set ([`Command::ToolInPlace`] and the commands after it).
///
/// 3: [`Capabilities`] has the spindle's top speed and whether the screen can end the controller.
///
/// 4: tools can be added, removed and renamed ([`Command::AddTool`] and so on).
///
/// 5: tools have wear ([`ToolEntry::x_wear`], [`ToolValues::x_wear`]).
///
/// 6: [`Capabilities`] has the axes' limits.
///
/// 7: manual machining with a hand wheel ([`MachineStatus::wheel`], [`Command::SetWheel`]).
pub const PROTOCOL_VERSION: u32 = 7;

/// A machine axis, by its ISO 841 letter.
///
/// Reference: ISO 841:2001 (identical to DIN 66217): `X`, `Y`, `Z` linear, `A`, `B`, `C`
/// rotary about them, `U`, `V`, `W` secondary linear axes parallel to `X`, `Y`, `Z`. On a
/// lathe `Z` runs along the spindle and `X` is radial.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Axis {
    /// Primary linear axis; radial on a lathe.
    X,
    /// Primary linear axis.
    Y,
    /// Primary linear axis; along the spindle on a lathe.
    Z,
    /// Rotary about `X`.
    A,
    /// Rotary about `Y`.
    B,
    /// Rotary about `Z`.
    C,
    /// Secondary linear, parallel to `X`.
    U,
    /// Secondary linear, parallel to `Y`.
    V,
    /// Secondary linear, parallel to `Z`.
    W,
}

impl Axis {
    /// All axes in ISO 841 order.
    pub const ALL: [Axis; 9] = [
        Axis::X,
        Axis::Y,
        Axis::Z,
        Axis::A,
        Axis::B,
        Axis::C,
        Axis::U,
        Axis::V,
        Axis::W,
    ];

    /// The axis letter.
    pub fn letter(self) -> char {
        match self {
            Axis::X => 'X',
            Axis::Y => 'Y',
            Axis::Z => 'Z',
            Axis::A => 'A',
            Axis::B => 'B',
            Axis::C => 'C',
            Axis::U => 'U',
            Axis::V => 'V',
            Axis::W => 'W',
        }
    }

    /// The axis for a letter, either case.
    pub fn from_letter(c: char) -> Option<Axis> {
        Axis::ALL
            .into_iter()
            .find(|a| a.letter() == c.to_ascii_uppercase())
    }

    /// Whether the axis is rotary (degrees) rather than linear (millimetres).
    pub fn is_rotary(self) -> bool {
        matches!(self, Axis::A | Axis::B | Axis::C)
    }
}

/// One value per configured axis, in ISO 841 order. Linear axes in millimetres, rotary
/// axes in degrees. `X` is a radius here, in the machine's own frame; the screen shows a
/// diameter where the program is in diameter mode.
pub type AxisValues = Vec<(Axis, f64)>;

/// Whether the machine may move.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MachineState {
    /// Emergency stop is active (ISO 13850). Nothing moves until it is reset.
    EmergencyStop,
    /// Emergency stop reset, drives off.
    Off,
    /// Drives on; the machine can move.
    On,
}

/// How commands reach the axes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OperatingMode {
    /// Jogging, homing, handwheel.
    Manual,
    /// Running a stored program.
    Automatic,
    /// Manual data input: single blocks typed by the operator (ISO 6983-1 term).
    ManualDataInput,
}

/// Where the program interpreter is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProgramState {
    /// Nothing running.
    Idle,
    /// A program or MDI block is executing.
    Running,
    /// Execution is held and can be resumed.
    Paused,
}

/// Spindle rotation as commanded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpindleDirection {
    /// Stopped.
    Stopped,
    /// Clockwise, as `M03` (ISO 6983-1). The viewing direction is the controller's
    /// convention; **unverified** against the ISO 841 text.
    Clockwise,
    /// Counter-clockwise (`M04`, ISO 6983-1).
    CounterClockwise,
}

/// One spindle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpindleStatus {
    /// Commanded direction.
    pub direction: SpindleDirection,
    /// Commanded speed in revolutions per minute, if the controller reports it.
    pub commanded_rpm: Option<f64>,
    /// Measured speed in revolutions per minute, if there is feedback.
    pub actual_rpm: Option<f64>,
    /// Spindle revolutions counted since start, if there is an encoder (drives the twin's
    /// spindle angle).
    pub revolutions: Option<f64>,
    /// Speed override in percent (100 = as programmed).
    pub override_percent: f64,
    /// Load on the spindle motor in percent of the torque it holds for ever at this speed,
    /// if the controller knows it. Above 100 the motor holds it only for a short time.
    pub load_percent: Option<f64>,
}

/// The lid (guard) of a machine whose control watches it and holds its latch: interlocking
/// with guard locking after ISO 14119.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Lid {
    /// Shut and held by its latch: the machine may work.
    Locked,
    /// Shut and held; it was asked to open and waits until nothing turns or moves.
    WaitsForStandstill,
    /// Not quite shut: the latch is open.
    Unlocked,
    /// Open.
    Open,
    /// Shut and held, but its sensors have to be tried once before the machine switches on:
    /// unlock the lid and shut it again.
    TestNeeded,
    /// A sensor still says shut although the latch was opened. The machine stays off until
    /// the lid was unlocked again and every sensor changed.
    Fault,
    /// The lid came open, or a sensor lost its signal, without being asked.
    CameOpen,
}

/// A snapshot of the machine, as one controller reports it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MachineStatus {
    /// Whether the machine may move.
    pub state: MachineState,
    /// Operating mode.
    pub mode: OperatingMode,
    /// Interpreter state.
    pub program_state: ProgramState,
    /// Homed per axis.
    pub homed: Vec<(Axis, bool)>,
    /// Actual position in the machine coordinate system.
    pub machine_position: AxisValues,
    /// Actual position in the active work coordinate system (machine position minus
    /// work offset and tool offset).
    pub work_position: AxisValues,
    /// The active work offset (`G54` … `G59` and similar), as values.
    pub work_offset: AxisValues,
    /// Path velocity in millimetres per second, if reported.
    pub velocity: Option<f64>,
    /// Feed override in percent.
    pub feed_override_percent: f64,
    /// Rapid override in percent, if the controller has one.
    pub rapid_override_percent: Option<f64>,
    /// Spindles, first is the main spindle.
    pub spindles: Vec<SpindleStatus>,
    /// Flood coolant on.
    pub flood: bool,
    /// Mist coolant on.
    pub mist: bool,
    /// The lid, if the controller watches one.
    pub lid: Option<Lid>,
    /// The hand wheel, if the controller has one that it watches over.
    pub wheel: Option<HandWheel>,
    /// Tool number in use, `None` for no tool.
    pub tool: Option<u32>,
    /// Loaded program file, if any.
    pub program: Option<String>,
    /// Program line being executed (1-based; 0 before the first block).
    pub program_line: u32,
    /// Active modal codes as words, e.g. `G18`, `G21`, `G54`, `F100`, `S500`.
    pub active_codes: Vec<String>,
}

impl MachineStatus {
    /// Which work offset is active, from [`MachineStatus::active_codes`]: 1 for `G54` to 6
    /// for `G59` (ISO 6983-1), 7 to 9 for `G59.1` to `G59.3`, where a controller has them.
    pub fn work_offset_number(&self) -> Option<u8> {
        self.active_codes.iter().find_map(|c| {
            let i = WORK_OFFSETS
                .iter()
                .position(|w| w.eq_ignore_ascii_case(c))?;
            u8::try_from(i + 1).ok()
        })
    }

    /// Whether the lid lets the machine work: shut and locked, or none that is watched.
    pub fn lid_shut(&self) -> bool {
        matches!(self.lid, None | Some(Lid::Locked | Lid::WaitsForStandstill))
    }

    /// Whether only the hand wheel may move the slides now.
    pub fn by_hand(&self) -> bool {
        self.wheel.as_ref().is_some_and(|w| w.on)
    }

    /// Whether nothing moves or turns and no program is under way. A spindle that still
    /// runs down after its stop command turns.
    pub fn at_rest(&self) -> bool {
        self.program_state == ProgramState::Idle
            && self.velocity.unwrap_or(0.0) == 0.0
            && self.spindles.iter().all(|s| {
                s.direction == SpindleDirection::Stopped && s.actual_rpm.unwrap_or(0.0).abs() < 1.0
            })
    }
}

/// The words of the work offsets, in the order of their numbers (from 1): `G54` to `G59`
/// of ISO 6983-1, and `G59.1` to `G59.3` as LinuxCNC adds them (LinuxCNC G-code reference,
/// "G54-G59.3 Select Coordinate System").
pub const WORK_OFFSETS: [&str; 9] = [
    "G54", "G55", "G56", "G57", "G58", "G59", "G59.1", "G59.2", "G59.3",
];

/// A request to the controller. Every command either takes effect or comes back as a
/// [`CommandError`]; none is silently dropped.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Command {
    /// Activate the emergency stop.
    EmergencyStop,
    /// Reset the emergency stop (the machine stays off).
    ResetEmergencyStop,
    /// Drives on.
    PowerOn,
    /// Drives off.
    PowerOff,
    /// Change the operating mode.
    SetMode(OperatingMode),
    /// Home every axis in the controller's configured order.
    HomeAll,
    /// Home one axis.
    Home(Axis),
    /// Move an axis until [`Command::JogStop`], at a signed velocity in mm/s (deg/s).
    JogContinuous {
        /// Axis to move.
        axis: Axis,
        /// Signed velocity; the sign is the ISO 841 direction.
        velocity: f64,
    },
    /// Move an axis by a signed distance at a velocity.
    JogIncrement {
        /// Axis to move.
        axis: Axis,
        /// Velocity in mm/s (deg/s), positive.
        velocity: f64,
        /// Signed distance in mm (deg).
        distance: f64,
    },
    /// Stop a jog.
    JogStop(Axis),
    /// Execute one block typed by the operator.
    ManualDataInput(String),
    /// Load a program file.
    OpenProgram(String),
    /// Run the loaded program, from a line (1-based) or from the start.
    Run {
        /// Start line, `None` for the start of the program.
        from_line: Option<u32>,
    },
    /// Hold execution.
    Pause,
    /// Continue after a hold.
    Resume,
    /// Execute one block, then hold.
    Step,
    /// Stop execution and motion.
    Abort,
    /// Feed override in percent.
    SetFeedOverride(f64),
    /// Rapid override in percent (only if the controller has one).
    SetRapidOverride(f64),
    /// Spindle speed override in percent, for one spindle (0 = main).
    SetSpindleOverride {
        /// Spindle index.
        spindle: u8,
        /// Override in percent.
        percent: f64,
    },
    /// Spindle direction for one spindle (0 = main).
    Spindle {
        /// Spindle index.
        spindle: u8,
        /// Direction; `Stopped` stops it.
        direction: SpindleDirection,
    },
    /// Flood coolant on or off.
    Flood(bool),
    /// Mist coolant on or off.
    Mist(bool),
    /// Open the latch of the lid, for a machine that has one ([`MachineStatus::lid`]). The
    /// controller does it once nothing turns or moves; it holds a shut lid by itself again.
    UnlockLid,
    /// Set something for the hand wheel, for a machine that has one ([`MachineStatus::wheel`]).
    SetWheel(WheelSetting),
    /// The operator has put this tool in place (0: none): the controller takes it as the
    /// tool in use and applies its offsets. Nothing moves and no tool change runs.
    ///
    /// This and the commands below need [`OperatingMode::ManualDataInput`] and a machine
    /// that is on, homed and idle. A tool or value the controller does not take is
    /// refused, reported as [`Event::Error`], or both.
    ToolInPlace(u32),
    /// Write a tool's values into the tool table, its wear included. The offsets of the
    /// tool in use take effect at once.
    SetTool(ToolValues),
    /// Touch off the tool in use: set its offset in the tool table so that the present
    /// position along `axis` reads `position` in the active work coordinate system, and
    /// apply it. The tip is measured as it is now, so its wear along `axis` starts again
    /// from 0.
    TouchOffTool {
        /// Axis that touches.
        axis: Axis,
        /// What the position shall read, mm; `X` as a radius, like every [`AxisValues`].
        position: f64,
    },
    /// Make a work offset the active one, by its number (1 = `G54`, see [`WORK_OFFSETS`]).
    SelectWorkOffset(u8),
    /// Set the active work offset so that the present position along `axis` reads
    /// `position`, with the offsets of the tool in use applied.
    TouchOffWork {
        /// Axis that touches.
        axis: Axis,
        /// What the position shall read, mm; `X` as a radius.
        position: f64,
    },
    /// Put a new tool into the tool table, with offsets, nose radius and orientation 0.
    /// The number must be free ([`HIGHEST_TOOL`] at most).
    ///
    /// This and the two commands below need a machine that is on and idle.
    AddTool {
        /// Tool number.
        number: u32,
        /// The table's remark for the tool, one line.
        name: String,
    },
    /// Take a tool out of the tool table, with its offsets. Not the tool in use.
    RemoveTool(u32),
    /// Give a tool another name.
    RenameTool {
        /// Tool number, one the table holds.
        number: u32,
        /// The table's new remark for the tool, one line.
        name: String,
    },
}

/// The highest tool number, as LinuxCNC's documentation gives it ("Tool Table Format").
pub const HIGHEST_TOOL: u32 = 99_999;

/// Why a command did not take effect.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CommandError {
    /// Not allowed in the machine's present state (e.g. jogging while a program runs).
    NotAllowed(String),
    /// The controller refused it, with its own reason.
    Refused(String),
    /// This controller does not have the function (see [`Capabilities`]).
    Unsupported,
    /// The controller cannot be reached.
    Disconnected(String),
}

impl core::fmt::Display for CommandError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            CommandError::NotAllowed(r) => f.write_str(&tr!("not allowed now: {r}")),
            CommandError::Refused(r) => f.write_str(&tr!("refused by the controller: {r}")),
            CommandError::Unsupported => f.write_str(tr!("not supported by this controller")),
            CommandError::Disconnected(r) => f.write_str(&tr!("controller not reachable: {r}")),
        }
    }
}

impl std::error::Error for CommandError {}

/// Something the controller tells the operator.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Event {
    /// An error: something failed or was refused.
    Error(String),
    /// A message for the operator (e.g. from the program).
    Message(String),
}

/// The value of a named I/O signal (a HAL pin or signal on LinuxCNC, a port on another
/// controller).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum IoValue {
    /// On or off.
    Bit(bool),
    /// A number.
    Float(f64),
    /// A signed integer.
    Signed(i64),
    /// An unsigned integer.
    Unsigned(u64),
}

/// One tool the controller knows, as its tool table holds it. Lengths in millimetres.
///
/// The offsets are the ones the controller applies, so they include the wear: what a
/// correction has added since the tool was last touched off. The tool's own offset is the
/// rest, [`ToolEntry::own_offset`]. No standard for wear offsets was found; keeping the two
/// apart is common practice on turning controls.
///
/// The fields are those a lathe needs: ISO 841 axes (X radial, Z along the spindle) for
/// the offsets, the cutting edge's nose radius (ISO 13399 `RE`) and the tool tip's
/// orientation, numbered as LinuxCNC's lathe tool orientations 0–9 (LinuxCNC
/// documentation, "Lathe User Information", "Tool Orientation"), the numbering IntuiCAM
/// writes into its job file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolEntry {
    /// Tool number (`T` word, ISO 6983-1).
    pub number: u32,
    /// Pocket or turret station, if the controller keeps one.
    pub pocket: Option<u32>,
    /// Length offset along X (radial), wear included, mm.
    pub x_offset: f64,
    /// Length offset along Z, wear included, mm.
    pub z_offset: f64,
    /// The part of `x_offset` that is wear, mm (radial).
    pub x_wear: f64,
    /// The part of `z_offset` that is wear, mm.
    pub z_wear: f64,
    /// Nose radius, mm.
    pub nose_radius: f64,
    /// Tip orientation 0–9, if the controller keeps one.
    pub orientation: Option<u8>,
    /// The table's remark for the tool.
    pub comment: String,
}

impl ToolEntry {
    /// The tool's own offset along `axis`, without its wear; 0 for other axes than `X` and `Z`.
    pub fn own_offset(&self, axis: Axis) -> f64 {
        match axis {
            Axis::X => self.x_offset - self.x_wear,
            Axis::Z => self.z_offset - self.z_wear,
            _ => 0.0,
        }
    }
}

/// The values of a tool that [`Command::SetTool`] writes; as in [`ToolEntry`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ToolValues {
    /// Tool number, one the table holds.
    pub number: u32,
    /// Length offset along X (radial), wear included, mm.
    pub x_offset: f64,
    /// Length offset along Z, wear included, mm.
    pub z_offset: f64,
    /// The part of `x_offset` that is wear, mm (radial).
    pub x_wear: f64,
    /// The part of `z_offset` that is wear, mm.
    pub z_wear: f64,
    /// Nose radius, mm.
    pub nose_radius: f64,
    /// Tip orientation 0–9.
    pub orientation: u8,
}

/// How tools are changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolChanger {
    /// By hand; the controller waits for the operator to confirm.
    Manual,
    /// A turret or changer with this many stations.
    Automatic {
        /// Number of stations.
        stations: u16,
    },
}

/// The highest speeds a spindle may turn at, in rpm. The controller holds higher values
/// back by itself; the screen refuses them, so that the operator knows.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TopSpeed {
    /// Clockwise (`M3`).
    pub forward: f64,
    /// Counter-clockwise (`M4`), a positive number.
    pub reverse: f64,
}

/// How far an axis may go, in machine coordinates (mm, degrees for a rotary axis; `X` as a
/// radius). The controller refuses to move past it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AxisLimit {
    /// The axis.
    pub axis: Axis,
    /// Lowest position.
    pub min: f64,
    /// Highest position.
    pub max: f64,
}

/// What a controller can do, so the screen shows only what works.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Capabilities {
    /// Controller name and version, for the about screen and logs.
    pub controller: String,
    /// The machine's name as its configuration gives it, if there is one. The screen finds
    /// its picture of the machine by it.
    pub machine: Option<String>,
    /// Configured axes, ISO 841 order.
    pub axes: Vec<Axis>,
    /// Limits of the axes, as far as the controller gives them.
    pub limits: Vec<AxisLimit>,
    /// Number of spindles.
    pub spindles: u8,
    /// Top speed of the first spindle, if the controller knows one.
    pub top_speed: Option<TopSpeed>,
    /// Whether rapid override exists.
    pub rapid_override: bool,
    /// Whether the controller has a probe input.
    pub probe: bool,
    /// Tool changer kind.
    pub tool_changer: ToolChanger,
    /// Whether a program can be started from a given line.
    pub run_from_line: bool,
    /// Whether the screen can end the controller (`Controller::shut_down`).
    pub shut_down: bool,
}

/// A message on the wire between bridge and screen: one envelope type, versioned.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Envelope {
    /// First message each way: the protocol version and, from the bridge, what the
    /// controller can do.
    Hello {
        /// [`PROTOCOL_VERSION`] of the sender.
        version: u32,
        /// The controller's capabilities (from the bridge only).
        capabilities: Option<Capabilities>,
    },
    /// A status snapshot.
    Status(MachineStatus),
    /// A command, with an id the result refers to.
    Command {
        /// Id chosen by the screen.
        id: u64,
        /// The command.
        command: Command,
    },
    /// The result of a command.
    CommandResult {
        /// Id of the command.
        id: u64,
        /// `Ok` or why not.
        result: Result<(), CommandError>,
    },
    /// An error or message from the controller.
    Event(Event),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axis_letters_follow_iso_841() {
        // Reference: ISO 841:2001 axis designation: linear X, Y, Z; rotary A, B, C about
        // them; secondary linear U, V, W parallel to X, Y, Z.
        let letters: String = Axis::ALL.iter().map(|a| a.letter()).collect();
        assert_eq!(letters, "XYZABCUVW");
        assert!(Axis::A.is_rotary() && Axis::B.is_rotary() && Axis::C.is_rotary());
        assert!(!Axis::X.is_rotary() && !Axis::U.is_rotary());
        assert_eq!(Axis::from_letter('z'), Some(Axis::Z));
        assert_eq!(Axis::from_letter('Q'), None);
    }

    // Reference: ISO 6983-1 (`G54` to `G59`) and the LinuxCNC G-code reference, "G54-G59.3
    // Select Coordinate System": system 1 is G54, 6 is G59, 9 is G59.3.
    #[test]
    fn work_offsets_are_numbered_from_g54() {
        assert_eq!(WORK_OFFSETS[0], "G54");
        assert_eq!(WORK_OFFSETS[5], "G59");
        assert_eq!(WORK_OFFSETS[8], "G59.3");
    }

    #[test]
    fn envelope_round_trips_through_json() {
        // No outside reference: a regression test that every envelope survives the wire.
        let status = MachineStatus {
            state: MachineState::On,
            mode: OperatingMode::ManualDataInput,
            program_state: ProgramState::Idle,
            homed: vec![(Axis::X, true), (Axis::Z, true)],
            machine_position: vec![(Axis::X, 10.0), (Axis::Z, -5.0)],
            work_position: vec![(Axis::X, 10.0), (Axis::Z, -5.0)],
            work_offset: vec![(Axis::X, 0.0), (Axis::Z, 0.0)],
            velocity: Some(0.0),
            feed_override_percent: 100.0,
            rapid_override_percent: None,
            spindles: vec![SpindleStatus {
                direction: SpindleDirection::Stopped,
                commanded_rpm: Some(0.0),
                actual_rpm: Some(0.0),
                revolutions: Some(0.0),
                override_percent: 100.0,
                load_percent: Some(80.0),
            }],
            flood: false,
            mist: false,
            lid: None,
            wheel: None,
            tool: None,
            program: None,
            program_line: 0,
            active_codes: vec!["G18".into(), "G21".into()],
        };
        assert_eq!(status.work_offset_number(), None);
        let msgs = vec![
            Envelope::Hello {
                version: PROTOCOL_VERSION,
                capabilities: None,
            },
            Envelope::Status(status),
            Envelope::Command {
                id: 7,
                command: Command::JogIncrement {
                    axis: Axis::Z,
                    velocity: 5.0,
                    distance: -0.1,
                },
            },
            Envelope::Command {
                id: 8,
                command: Command::SetTool(ToolValues {
                    number: 2,
                    x_offset: -1.5,
                    z_offset: 4.0,
                    x_wear: 0.02,
                    z_wear: 0.0,
                    nose_radius: 0.4,
                    orientation: 2,
                }),
            },
            Envelope::CommandResult {
                id: 7,
                result: Err(CommandError::NotAllowed("program running".into())),
            },
            Envelope::Event(Event::Error("soft limit".into())),
        ];
        for m in msgs {
            let json = serde_json::to_string(&m).unwrap_or_default();
            let back: Envelope = serde_json::from_str(&json).unwrap_or(Envelope::Hello {
                version: 0,
                capabilities: None,
            });
            assert_eq!(back, m, "{json}");
        }
    }
}
