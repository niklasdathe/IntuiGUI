//! Manual machining with a hand wheel: what the controller says about it and what the
//! operator can set.
//!
//! The limits are the controller's: it stands between the wheel and the slides, so they hold
//! without the screen too. The states are those of the Intui lathe (`linuxcnc-lathe-sim`,
//! README, "Manual machining with the hand wheel of the Intui lathe"); no standard names them.

use serde::{Deserialize, Serialize};

use crate::Axis;

/// What the hand wheel does now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HandWheel {
    /// Manual machining: only the wheel moves the slides; programs and typed moves are held.
    pub on: bool,
    /// Safe mode: the controller stops the tool before it meets anything, and keeps cuts to
    /// what the machine and the bar bear.
    pub safe: bool,
    /// The axis its switch picks; `None` with the switch off.
    pub axis: Option<Axis>,
    /// What the position on the display changes by per click, mm (`X` as a diameter).
    pub step: f64,
    /// What holds the wheel, or keeps it back.
    pub held: Option<WheelHold>,
    /// Highest feed the controller allows in the cut that is on, mm per turn.
    pub feed_per_turn: Option<f64>,
    /// Whether the controller knows the bar.
    pub bar: BarState,
    /// The bar as it was entered last.
    pub stock: Stock,
    /// Where the operator said the tailstock is.
    pub tailstock: TailstockPlace,
}

/// Whether the controller knows the bar in the chuck.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BarState {
    /// None entered.
    Unknown,
    /// Known, with the shape the wheel has turned.
    Known,
    /// The lid was open since: it may be the same bar ([`WheelSetting::SameBar`]) or another.
    Doubtful,
}

/// A round bar in the chuck, mm.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Stock {
    /// Diameter.
    pub diameter: f64,
    /// Length in front of the jaws.
    pub length: f64,
    /// Material.
    pub material: BarMaterial,
}

/// Materials the controller has cutting values for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BarMaterial {
    /// Unalloyed and alloyed steel.
    Steel,
    /// Stainless steel.
    Stainless,
    /// Aluminium.
    Aluminium,
    /// Brass.
    Brass,
    /// Plastic.
    Plastic,
}

impl BarMaterial {
    /// All of them.
    pub const ALL: [BarMaterial; 5] = [
        BarMaterial::Steel,
        BarMaterial::Stainless,
        BarMaterial::Aluminium,
        BarMaterial::Brass,
        BarMaterial::Plastic,
    ];
}

/// Place of a tailstock without a sensor, mm.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TailstockPlace {
    /// Front of its head on the scale of the machine.
    pub position: f64,
    /// How far the quill stands out.
    pub quill: f64,
    /// Its centre is in the bar.
    pub centred: bool,
}

/// Why the slide does not follow the wheel.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum WheelHold {
    /// The machine is off, not homed, not in manual mode, or its lid is open.
    NotReady,
    /// Safe mode needs the bar first.
    NoBar,
    /// The tool's shape or offset is not known.
    ToolUnknown,
    /// End of the travel.
    EndOfTravel,
    /// The chuck or its jaws are next.
    Chuck,
    /// The tailstock is next.
    Tailstock,
    /// Another tool of the turret would touch.
    NeighbourTool,
    /// The spindle stands or turns the wrong way.
    SpindleStopped,
    /// Deeper than this many mm.
    TooDeep(f64),
    /// The spindle is faster than this many rpm.
    TooFast(f64),
    /// Holder or turret would touch the bar.
    Holder,
    /// This tool cannot cut that way.
    CannotCut,
    /// The bar stands out further than this many mm without a centre.
    BarTooLong(f64),
    /// The measured spindle load is over this many percent.
    Overload(f64),
    /// Not held, but no faster than this feed, mm per turn.
    FeedLimited(f64),
    /// At the centre of the bar.
    Centre,
    /// More than the motor or the bar bears.
    TooHeavy,
}

/// One thing the operator sets for the wheel.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum WheelSetting {
    /// Manual machining on or off. It needs an idle machine.
    On(bool),
    /// Safe mode on or off.
    Safe(bool),
    /// The step per click, mm.
    Step(f64),
    /// Another bar is in the chuck, not turned yet.
    NewBar(Stock),
    /// The bar from before the lid was opened is still there, as it was turned.
    SameBar,
    /// The tailstock was moved.
    Tailstock(TailstockPlace),
}
