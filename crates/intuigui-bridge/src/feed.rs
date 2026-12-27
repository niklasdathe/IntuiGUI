//! What a viewer gets to see. No I/O, so the viewer's page uses the same types in the
//! browser.

use intuigui_protocol::{Axis, MachineStatus, PROTOCOL_VERSION};
use serde::{Deserialize, Serialize};

/// Where the server sends the snapshots, as server-sent events (WHATWG HTML,
/// "Server-sent events"): a stream from the server to the browser, with no way back. As
/// the other paths, relative to the page, whose address holds the key.
pub const FEED_PATH: &str = "feed";

/// Where the text of the program is, see [`ProgramFile`].
pub const PROGRAM_PATH: &str = "program";

/// Where the machine's shapes are, see [`Machine3d`]: a file of its own for each revision, so
/// that shapes and placements always belong together. `fine`: the same shapes made of more and
/// smaller triangles, for a view that comes close ([`Machine3d::fine`]).
pub fn model_path(revision: u64, fine: bool) -> String {
    let fine = if fine { "-fine" } else { "" };
    format!("machine-{revision}{fine}.glb")
}

/// How often the server sends at least, seconds, also when nothing changes.
pub const HEARTBEAT_S: f64 = 1.0;

/// How old the news may be, seconds, before a viewer has to say so: three heartbeats.
pub const STALE_S: f64 = 3.0 * HEARTBEAT_S;

/// How many messages a viewer gets.
pub const MESSAGES: usize = 5;

/// What kind of message it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MessageKind {
    /// The controller reports an error.
    Error,
    /// A message for the operator.
    Message,
    /// The controller refused something pressed on the lathe's screen.
    Refused,
}

/// A message from the lathe's screen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    /// When, seconds since the lathe's screen started.
    pub at_s: f64,
    /// What it is.
    pub kind: MessageKind,
    /// The text, as the controller gave it.
    pub text: String,
}

/// The program the controller has loaded, when the lathe's screen has its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgramFile {
    /// Changes with every other text. The text is at [`PROGRAM_PATH`].
    pub revision: u64,
}

/// The machine in 3D as it stands now. Its shapes are a file at [`model_path`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Machine3d {
    /// Changes with every other file of shapes.
    pub revision: u64,
    /// Where each group of the file stands, in its order: turn and stretch by columns, then
    /// the shift, mm.
    pub moves: Vec<[f64; 12]>,
    /// The machine's direction that points up in the view.
    pub up: [f64; 3],
    /// Where the view looks, mm.
    pub centre: [f64; 3],
    /// What fills the view, mm.
    pub radius: f64,
    /// Diameter of the uncut bar drawn in the chuck, mm.
    pub bar_diameter: u32,
    /// Boxes and discs instead of the machine's own shapes.
    pub simplified: bool,
    /// The turret station at the work, where the tool table gives it.
    pub station: Option<u32>,
    /// There are finer shapes too. The server says it when it has them.
    #[serde(default)]
    pub fine: bool,
}

/// What the lathe's screen shows, for viewers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    /// [`PROTOCOL_VERSION`] of the sender; a page of another version has to be loaded again.
    pub version: u32,
    /// The machine's name, if the controller has one.
    pub machine: Option<String>,
    /// The machine's status, or why the lathe's screen has none.
    pub status: Result<MachineStatus, String>,
    /// The loaded program's text, if the lathe's screen has it.
    pub program: Option<ProgramFile>,
    /// The machine in 3D, where the lathe's screen has a model of it.
    pub machine_3d: Option<Machine3d>,
    /// The newest messages, newest first, [`MESSAGES`] at most.
    pub messages: Vec<Message>,
    /// A notice that goes with everything shown, such as the demo's "no real machine".
    pub notice: Option<String>,
}

impl Snapshot {
    /// A snapshot of `status`. Of the program's path only the file name is passed on: the
    /// folders of the lathe's computer are nobody's business on the network.
    pub fn new(status: Result<MachineStatus, String>) -> Snapshot {
        Snapshot {
            version: PROTOCOL_VERSION,
            machine: None,
            status: status.map(|mut s| {
                s.program = s.program.map(|p| {
                    let name = p.rsplit(['/', '\\']).next().unwrap_or_default();
                    name.to_string()
                });
                s
            }),
            program: None,
            machine_3d: None,
            messages: Vec::new(),
            notice: None,
        }
    }
}

/// One event of the feed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Update {
    /// How long ago the lathe's screen last reported, seconds. It grows when that screen
    /// hangs while the server still runs.
    pub age_s: f64,
    /// What it reported.
    pub snapshot: Snapshot,
}

impl Update {
    /// Reads an event's data.
    pub fn parse(data: &str) -> Result<Update, String> {
        serde_json::from_str(data).map_err(|e| e.to_string())
    }
}

/// Position along `axis` as the screens show it: X as a diameter (lathe G-code X).
pub fn shown_position(axis: Axis, value: f64) -> f64 {
    if axis == Axis::X { value * 2.0 } else { value }
}
