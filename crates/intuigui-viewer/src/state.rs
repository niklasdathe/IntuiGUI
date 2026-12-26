//! The machine's state in words and colours, drawn the same on the lathe's screen and on
//! the viewer's page.

use egui::{RichText, Ui};
use intuigui_protocol::{Lid, MachineState, MachineStatus, OperatingMode, ProgramState};
use intuigui_words::tr;

use crate::design::{self, Role, space, text};

/// How the machine is, in the operator's words.
#[derive(Debug, Clone, PartialEq)]
pub struct Headline {
    /// IEC 60073 meaning.
    pub role: Role,
    /// One or two words.
    pub title: &'static str,
    /// One sentence on what it means.
    pub detail: &'static str,
}

/// Whether every axis is homed.
pub fn all_homed(s: &MachineStatus) -> bool {
    !s.homed.is_empty() && s.homed.iter().all(|(_, h)| *h)
}

/// What the lid says that comes before everything else.
fn lid_headline(s: &MachineStatus) -> Option<Headline> {
    let on = s.state == MachineState::On;
    let h = |role, title, detail| {
        Some(Headline {
            role,
            title,
            detail,
        })
    };
    match s.lid? {
        Lid::Fault => h(
            Role::Emergency,
            tr!("Check the lid"),
            tr!(
                "A sensor says shut although it is open. Look for a magnet there, then unlock again."
            ),
        ),
        Lid::CameOpen => h(
            Role::Emergency,
            tr!("Lid came open"),
            tr!("The lathe switched itself off. Shut the lid, then reset."),
        ),
        Lid::TestNeeded => h(
            Role::Abnormal,
            tr!("Try the lid"),
            tr!("Unlock it once and shut it again. This checks its sensors."),
        ),
        Lid::Open if on => h(
            Role::Abnormal,
            tr!("Lid open"),
            tr!("Nothing turns or moves. Shut the lid to go on."),
        ),
        Lid::Unlocked if on => h(
            Role::Abnormal,
            tr!("Lid not shut"),
            tr!("Its latch is open. Press the lid shut to go on."),
        ),
        Lid::Open | Lid::Unlocked => h(
            if s.state == MachineState::EmergencyStop {
                Role::Emergency
            } else {
                Role::Abnormal
            },
            if s.state == MachineState::EmergencyStop {
                tr!("Emergency stop")
            } else {
                tr!("Switched off")
            },
            tr!("Shut the lid first, then switch on again."),
        ),
        Lid::Locked | Lid::WaitsForStandstill => None,
    }
}

/// The headline for a status.
pub fn headline(s: &MachineStatus) -> Headline {
    if let Some(h) = lid_headline(s) {
        return h;
    }
    match (s.state, s.program_state) {
        (MachineState::EmergencyStop, _) => Headline {
            role: Role::Emergency,
            title: tr!("Emergency stop"),
            detail: tr!("Release the emergency stop button, then reset."),
        },
        (MachineState::Off, _) => Headline {
            role: Role::Neutral,
            title: tr!("Switched off"),
            detail: tr!("The drives are off. Switch on to move the machine."),
        },
        (MachineState::On, ProgramState::Running) => Headline {
            role: Role::Normal,
            title: if s.mode == OperatingMode::Automatic {
                tr!("Running program")
            } else {
                tr!("Moving")
            },
            detail: tr!("The machine is working."),
        },
        // Single block: held, but running the one line it was given (issue #39).
        (MachineState::On, ProgramState::Paused) if s.velocity.unwrap_or(0.0) > 0.0 => Headline {
            role: Role::Normal,
            title: tr!("Running one line"),
            detail: tr!("Holds again at the end of the line."),
        },
        (MachineState::On, ProgramState::Paused) => Headline {
            role: Role::Abnormal,
            title: tr!("Paused"),
            detail: tr!("Motion is held. Continue, or stop the program."),
        },
        (MachineState::On, ProgramState::Idle) if !all_homed(s) => Headline {
            role: Role::Abnormal,
            title: tr!("Not homed"),
            detail: tr!("The machine does not know where it is yet. Home all axes."),
        },
        (MachineState::On, _) if s.by_hand() => {
            let safe = s.wheel.as_ref().is_some_and(|w| w.safe);
            Headline {
                role: if safe { Role::Normal } else { Role::Abnormal },
                title: tr!("Manual machining"),
                detail: if safe {
                    tr!("Only the hand wheel moves the tool. Safe mode is on.")
                } else {
                    tr!("Safe mode is off: nothing stops the tool before the chuck.")
                },
            }
        }
        (MachineState::On, ProgramState::Idle) => Headline {
            role: Role::Normal,
            title: tr!("Ready"),
            detail: tr!("Switched on and homed."),
        },
    }
}

/// The load on the spindle motor, percent of what it holds for ever: words, and a bar that
/// ends at twice that, with a mark at 100 %. Above the mark it is an abnormal state (IEC
/// 60073 yellow, clause **unverified**): the drive holds it for a short time only.
pub fn spindle_load(ui: &mut Ui, percent: f64) {
    let over = percent > 100.0;
    let p = design::palette(ui.ctx());
    let words = if over {
        tr!("Spindle load {percent:.0} %: too much for long")
    } else {
        tr!("Spindle load {percent:.0} %")
    };
    let text = RichText::new(words.as_str()).font(text::small());
    ui.label(if over { text } else { text.color(p.ink_muted) });
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), space::M),
        egui::Sense::hover(),
    );
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 3.0, Role::Neutral.swatch(ui.ctx()).fill);
    #[allow(clippy::cast_possible_truncation)]
    let share = (percent / 200.0).clamp(0.0, 1.0) as f32;
    let filled = egui::Rect::from_min_size(rect.min, egui::vec2(rect.width() * share, space::M));
    let role = if over {
        Role::Abnormal
    } else {
        Role::Mandatory
    };
    painter.rect_filled(filled, 3.0, role.swatch(ui.ctx()).fill);
    painter.vline(
        rect.center().x,
        rect.y_range(),
        egui::Stroke::new(2.0, p.ink),
    );
}
