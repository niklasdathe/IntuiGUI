//! The hand wheel of the stand-in Intui lathe. The real rules are in the component `wheel` of
//! `linuxcnc-lathe-sim`; here are only the few a screen test needs: no bar, a bar at rest, a
//! cut that is too deep, the end of the travel. The tool is a point at the slides' position.

use intuigui_protocol::{
    Axis, BarMaterial, BarState, CommandError, HandWheel, SpindleDirection, Stock, TailstockPlace,
    WheelHold, WheelSetting,
};

use crate::MockLathe;

/// Front of the jaws in machine Z, mm (`linuxcnc-lathe-sim`, `[TAILSTOCK] JAW_Z`).
const JAW_Z: f64 = -100.0;
/// Deepest cut, mm (`[WHEEL] DEPTH`).
const DEPTH: f64 = 1.0;

pub(crate) fn at_start() -> HandWheel {
    HandWheel {
        on: false,
        safe: true,
        axis: None,
        step: 0.01,
        held: None,
        feed_per_turn: None,
        bar: BarState::Unknown,
        stock: Stock {
            diameter: 30.0,
            length: 50.0,
            material: BarMaterial::Steel,
        },
        tailstock: TailstockPlace {
            position: 440.0,
            quill: 4.0,
            centred: false,
        },
    }
}

impl MockLathe {
    /// Turns the switch beside the wheel.
    pub fn pick_axis(&mut self, axis: Option<Axis>) {
        if let Some(w) = &mut self.wheel {
            w.axis = axis;
            w.held = None;
        }
    }

    /// Turns the wheel by so many clicks; positive away from the chuck or the axis.
    pub fn turn_wheel(&mut self, clicks: i32) {
        self.step();
        for _ in 0..clicks.abs() {
            let held = self.click(f64::from(clicks.signum()));
            if let Some(w) = &mut self.wheel {
                w.held = held;
            }
            if held.is_some() {
                break;
            }
        }
    }

    fn click(&mut self, sign: f64) -> Option<WheelHold> {
        let w = self.wheel.clone().filter(|w| w.on)?;
        let i = self.axis_index(w.axis?).ok()?;
        if self.require_on().is_err() || !self.homed {
            return Some(WheelHold::NotReady);
        }
        if w.safe && w.bar != BarState::Known {
            return Some(WheelHold::NoBar);
        }
        let mut target = self.position.clone();
        target[i] += sign * w.step / if w.axis == Some(Axis::X) { 2.0 } else { 1.0 };
        if target[i] < self.cfg.axes[i].min || target[i] > self.cfg.axes[i].max {
            return Some(WheelHold::EndOfTravel);
        }
        let at = |axis| self.axis_index(axis).map_or(0.0, |k| target[k]);
        let deep = w.stock.diameter / 2.0 - at(Axis::X);
        if w.safe && deep > 1e-9 && at(Axis::Z) < JAW_Z + w.stock.length {
            if self.spindle.direction != SpindleDirection::Clockwise {
                return Some(WheelHold::SpindleStopped);
            }
            if deep > DEPTH + 1e-9 {
                return Some(WheelHold::TooDeep(DEPTH));
            }
        }
        self.position = target;
        None
    }

    pub(crate) fn doubt_bar(&mut self) {
        if let Some(w) = self.wheel.as_mut().filter(|w| w.bar == BarState::Known) {
            w.bar = BarState::Doubtful;
        }
    }

    pub(crate) fn require_no_wheel(&self) -> Result<(), CommandError> {
        if self.wheel.as_ref().is_some_and(|w| w.on) {
            return Err(CommandError::NotAllowed(
                "only the hand wheel moves the slides".into(),
            ));
        }
        Ok(())
    }

    pub(crate) fn set_wheel(&mut self, setting: &WheelSetting) -> Result<(), CommandError> {
        if *setting == WheelSetting::On(true) {
            self.require_idle()?;
        }
        let w = self.wheel.as_mut().ok_or(CommandError::Unsupported)?;
        match setting {
            WheelSetting::On(on) => w.on = *on,
            WheelSetting::Safe(on) => w.safe = *on,
            WheelSetting::Step(mm) => w.step = *mm,
            WheelSetting::NewBar(b) => {
                if !(b.diameter > 0.0 && b.diameter <= 100.0 && b.length > 0.0 && b.length <= 200.0)
                {
                    w.bar = BarState::Unknown;
                    return Err(CommandError::Refused("no such bar".into()));
                }
                (w.stock, w.bar) = (*b, BarState::Known);
            }
            WheelSetting::SameBar if w.bar == BarState::Doubtful => w.bar = BarState::Known,
            WheelSetting::SameBar => {}
            WheelSetting::Tailstock(t) => w.tailstock = *t,
        }
        w.held = None;
        Ok(())
    }
}
