//! The hand wheel with its safe mode: the HAL component `wheel` of `linuxcnc-lathe-sim` (its
//! README, "Manual machining with the hand wheel of the Intui lathe", names its pins and
//! states). It stands between the wheel and LinuxCNC, so its limits hold without this screen.

use intuigui_controller::CommandError;
use intuigui_protocol::{
    Axis, BarMaterial, BarState, HandWheel, Stock, TailstockPlace, WheelHold, WheelSetting,
};

use crate::hal::HalCmd;

const PINS: [&str; 16] = [
    "wheel.on",
    "wheel.safe",
    "wheel.on-x",
    "wheel.on-z",
    "wheel.bar-known",
    "wheel.bar-lost",
    "wheel.centred",
    "wheel.state",
    "wheel.limit",
    "wheel.feed",
    "wheel.step",
    "wheel.bar-diameter",
    "wheel.bar-length",
    "wheel.bar-material",
    "wheel.tail",
    "wheel.quill",
];

/// How long a button of the component is held: it looks every 4 ms.
const PRESS: std::time::Duration = std::time::Duration::from_millis(50);

/// `wheel.state` with `wheel.limit`.
fn hold(state: i64, limit: f64) -> Option<WheelHold> {
    Some(match state {
        2 => WheelHold::NotReady,
        3 => WheelHold::NoBar,
        4 => WheelHold::ToolUnknown,
        5 => WheelHold::EndOfTravel,
        6 => WheelHold::Chuck,
        7 => WheelHold::Tailstock,
        8 => WheelHold::NeighbourTool,
        9 => WheelHold::SpindleStopped,
        10 => WheelHold::TooDeep(limit),
        11 => WheelHold::TooFast(limit),
        12 => WheelHold::Holder,
        13 => WheelHold::CannotCut,
        14 => WheelHold::BarTooLong(limit),
        15 => WheelHold::Overload(limit),
        16 => WheelHold::FeedLimited(limit),
        17 => WheelHold::Centre,
        18 => WheelHold::TooHeavy,
        _ => return None,
    })
}

/// The number of a material: `wheel.bar-material`.
fn number(m: BarMaterial) -> usize {
    BarMaterial::ALL.iter().position(|b| *b == m).unwrap_or(0)
}

fn from_pins(pins: &[Option<String>]) -> Option<HandWheel> {
    let bit = |i: usize| pins.get(i).and_then(Option::as_deref).map(|v| v == "TRUE");
    let value = |i: usize| -> Option<f64> { pins.get(i)?.as_deref()?.parse().ok() };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let whole = |i: usize| value(i).map(|v| v as i64);
    Some(HandWheel {
        on: bit(0)?,
        safe: bit(1)?,
        axis: match (bit(2)?, bit(3)?) {
            (true, false) => Some(Axis::X),
            (false, true) => Some(Axis::Z),
            _ => None,
        },
        step: value(10)?,
        held: hold(whole(7)?, value(8)?),
        feed_per_turn: value(9).filter(|f| *f > 0.0),
        bar: match (bit(4)?, bit(5)?) {
            (true, _) => BarState::Known,
            (_, true) => BarState::Doubtful,
            _ => BarState::Unknown,
        },
        stock: Stock {
            diameter: value(11)?,
            length: value(12)?,
            material: whole(13)
                .and_then(|m| usize::try_from(m).ok())
                .and_then(|m| BarMaterial::ALL.get(m).copied())?,
        },
        tailstock: TailstockPlace {
            position: value(14)?,
            quill: value(15)?,
            centred: bit(6)?,
        },
    })
}

/// The wheel as it is now; `None` where the machine has no such component.
pub fn read(hal: &mut HalCmd) -> Result<Option<HandWheel>, String> {
    Ok(from_pins(&hal.getp(&PINS)?))
}

/// Sets one thing. The machine is in manual mode already where `On` needs it.
pub fn set(hal: &mut HalCmd, setting: &WheelSetting) -> Result<(), CommandError> {
    let mut put = |name: &str, value: String| {
        hal.setp(&format!("wheel.{name}"), &value)
            .map_err(CommandError::Refused)
    };
    let bit = |on: bool| String::from(if on { "1" } else { "0" });
    match setting {
        WheelSetting::On(on) => put("on", bit(*on)),
        WheelSetting::Safe(on) => put("safe", bit(*on)),
        WheelSetting::Step(mm) => put("step", mm.to_string()),
        WheelSetting::Tailstock(t) => {
            put("tail", t.position.to_string())?;
            put("quill", t.quill.to_string())?;
            put("centred", bit(t.centred))
        }
        WheelSetting::NewBar(_) | WheelSetting::SameBar => {
            let button = if let WheelSetting::NewBar(b) = setting {
                put("bar-diameter", b.diameter.to_string())?;
                put("bar-length", b.length.to_string())?;
                put("bar-material", number(b.material).to_string())?;
                "bar-new"
            } else {
                "bar-same"
            };
            put(button, bit(true))?;
            std::thread::sleep(PRESS);
            put(button, bit(false))?;
            std::thread::sleep(PRESS / 2);
            let known = hal
                .getp(&["wheel.bar-known"])
                .map_err(CommandError::Refused)?;
            if known.first().and_then(Option::as_deref) == Some("TRUE") {
                Ok(())
            } else {
                Err(CommandError::Refused(
                    intuigui_words::tr!("the lathe cannot hold such a bar").into(),
                ))
            }
        }
    }
}
