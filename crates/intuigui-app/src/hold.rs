//! Before a program runs: the bar goes into the chuck and the zero onto its front end
//! (issue #221). A planned part and a scanned one ask for this themselves; here it is asked
//! for every other program, once for each blank.

use egui::Ui;
use intuigui_core::crash::Bar;
use intuigui_core::intuicam::say;
use intuigui_core::job::JobCheck;
use intuigui_protocol::{Axis, Command, MachineStatus, WORK_OFFSETS};
use intuigui_words::tr;

use crate::design::{self, Role, space};
use crate::pad::Keys;
use crate::scan::{action, button, error_note, field, mm, muted, number};
use crate::tools;

/// Width of the button that sets the zero, px.
const TOUCH: f32 = 260.0;

/// The blank of the picked program, until somebody says that it is in the chuck.
#[derive(Default)]
pub struct Hold {
    held: bool,
    /// What the front end is to read, as typed.
    front: String,
    /// The program pulls the bar out to a stop, so there is no front end to touch yet.
    to_stop: bool,
    /// The lowest `Z` the program goes to.
    reach: Option<f64>,
    /// The bar's diameter and how far it stands out of the jaws, as typed, for a program
    /// that does not say it (issue #197).
    diameter: String,
    out: String,
}

impl Hold {
    /// For a program that was just picked: nothing is in the chuck yet.
    pub fn of(check: &JobCheck, reach: Option<f64>) -> Hold {
        let clamping = check.clamping();
        let to_stop = clamping.is_some_and(|c| c.stop.is_some());
        Hold {
            held: false,
            front: match to_stop {
                true => String::new(),
                false => mm(clamping.map_or(0.0, |c| c.front_z_mm)),
            },
            to_stop,
            reach,
            ..Hold::default()
        }
    }

    /// Whether the blank is in the chuck and the zero is right for it.
    pub fn is_held(&self) -> bool {
        self.held
    }

    /// Takes that it is held as the program wants it, or that it is no longer.
    pub fn set_held(&mut self, held: bool) {
        self.held = held;
    }

    /// Keeps the bar that was typed for `before`, the same program read earlier.
    pub fn keep_bar(&mut self, before: Hold) {
        (self.diameter, self.out) = (before.diameter, before.out);
    }

    /// The bar in the chuck, once all of it is known.
    pub fn bar(&self) -> Option<Bar> {
        let size = |s: &str| number(s).filter(|v| *v > 0.0);
        Some(Bar {
            diameter: size(&self.diameter)?,
            out: size(&self.out)?,
            front: number(&self.front)?,
        })
    }

    /// Whether the step asks for the size of the bar.
    pub fn asks_size(check: &JobCheck) -> bool {
        matches!(check, JobCheck::ReadBack(c) if c.unread.is_none())
    }

    /// Draws the step. Returns the commands that set the zero, typed ones.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        status: &MachineStatus,
        check: &JobCheck,
    ) -> Option<Vec<Command>> {
        let mut out = None;
        ui.label(blank(check));
        let offset = check
            .work_offset()
            .and_then(|w| WORK_OFFSETS.iter().position(|o| *o == w))
            .and_then(|i| u8::try_from(i + 1).ok())
            .or(status.work_offset_number())
            .unwrap_or(1);
        let word = WORK_OFFSETS[usize::from(offset) - 1];
        let reach = self
            .reach
            .filter(|z| *z < 0.0 && check.clamping().is_none())
            .map(|z| tr!("The tool goes to Z {}: keep the jaws behind that.", mm(z)));
        let now = (status.work_offset_number() == Some(offset)).then(|| {
            let z = tools::show(tools::value(&status.work_offset, Axis::Z));
            tr!("{word} is at machine Z {z}.")
        });
        let said: Vec<String> = reach.into_iter().chain(now).collect();
        muted(ui, &said.join(" "));
        let has_tool = status.tool.is_some_and(|t| t > 0);
        let hint = if self.to_stop {
            tr!("The program stops for you to pull the bar out. Set the zero where it was planned.")
        } else if has_tool {
            tr!("Touch the front end with the tool in place, then set the zero.")
        } else {
            tr!("To set the zero, put a tool in place and touch the front end with it.")
        };
        error_note(ui, None, hint);
        ui.horizontal_wrapped(|ui| {
            field(
                ui,
                tr!("Z of the front end"),
                &mut self.front,
                "mm",
                Keys::Number,
            );
            let front = number(&self.front);
            let can = has_tool && front.is_some();
            if button(ui, &tr!("Set {word} here"), Role::Neutral, TOUCH, can)
                && let Some(position) = front
            {
                let mut commands = Vec::new();
                if status.work_offset_number() != Some(offset) {
                    commands.push(Command::SelectWorkOffset(offset));
                }
                commands.push(Command::TouchOffWork {
                    axis: Axis::Z,
                    position,
                });
                out = Some(commands);
            }
        });
        if Hold::asks_size(check) {
            ui.horizontal_wrapped(|ui| {
                let size = [
                    (tr!("Bar Ø"), &mut self.diameter),
                    (tr!("Stands out of the jaws"), &mut self.out),
                ];
                for (label, value) in size {
                    field(ui, label, value, "mm", Keys::Number);
                }
            });
            muted(
                ui,
                tr!("With both sizes the moves are checked against the bar and the jaws."),
            );
        }
        ui.add_space(space::S);
        if action(ui, tr!("It is held like this and the zero is set"), true) {
            self.held = true;
        }
        out
    }

    /// The height [`Hold::ui`] needs, px: two or three lines, the row of the zero, which may
    /// wrap once, the button, and for a program by hand the size of the bar.
    pub fn height(width: f32, size: bool) -> f32 {
        let wraps = if width < 560.0 { 1.0 } else { 0.0 };
        let (rows, text) = match size {
            true => (3.0 + 2.0 * wraps, 5.0),
            false => (2.0 + wraps, 4.0),
        };
        rows * (design::TOUCH_MIN + space::S) + text * 24.0
    }
}

/// What goes into the chuck and how far it stands out, from the job file.
fn blank(check: &JobCheck) -> String {
    let Some(c) = check.clamping() else {
        return tr!("Put the bar in the chuck.").into();
    };
    let (out, across) = (mm(c.stick_out_mm), mm(c.diameter_mm));
    if matches!(check, JobCheck::Clear { setup: 2.., .. }) {
        let what = say(check.blank().unwrap_or_default());
        return tr!("Put the part in the chuck, {out} mm out of the jaws. {what}");
    }
    if let Some(stop) = c.stop {
        let most = mm(stop.loose_stick_out_mm);
        return tr!("Put the bar in the chuck: Ø{across} mm, at most {most} mm out of the jaws.");
    }
    tr!("Put the bar in the chuck: Ø{across} mm, {out} mm out of the jaws.")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collar(change: impl FnOnce(&mut intuicam_job::Setup)) -> JobCheck {
        let program = include_bytes!("../tests/programs/jobs/collar.ngc");
        let job = include_str!("../tests/programs/jobs/collar.intuijob");
        let mut m = intuicam_job::Manifest::from_json(job).unwrap_or_else(|e| panic!("{e}"));
        change(&mut m.setups[0]);
        let jobs = [("collar.intuijob".to_string(), m.to_json())];
        intuigui_core::job::check_program("collar.ngc", program, &jobs)
    }

    // Reference: closed form, the collar shaft on its Ø32 bar (`tests/programs/jobs/SOURCE.md`):
    // 1 mm to face off, 60 mm of part, 3.5 mm for the blade as measured (IntuiCAM
    // `assets/tools/solidcraft/measurements`) and its room before the jaws, which begin at
    // Z-68: 69 mm.
    #[test]
    fn the_bar_and_its_front_end_are_those_of_the_job() {
        let job = collar(|_| {});
        assert_eq!(number(&Hold::of(&job, None).front), Some(1.0));
        assert_eq!(
            blank(&job),
            "Put the bar in the chuck: Ø32 mm, 69 mm out of the jaws."
        );
        let turned = collar(|s| {
            s.number = 2;
            s.blank = "Turned round.".into();
        });
        assert_eq!(
            blank(&turned),
            "Put the part in the chuck, 69 mm out of the jaws. Turned round."
        );
    }

    // No outside reference: a program by hand says nothing about its blank, so zero is taken
    // to be on the front end. Where the program pulls the bar to a stop, nothing is offered.
    #[test]
    fn a_program_by_hand_starts_at_its_front_end() {
        let by_hand = JobCheck::NotChecked;
        assert_eq!(number(&Hold::of(&by_hand, None).front), Some(0.0));
        assert_eq!(blank(&by_hand), "Put the bar in the chuck.");
        let to_stop = collar(|s| {
            s.clamping.stop = Some(intuicam_job::Stop {
                tool: 9,
                loose_stick_out_mm: 40.0,
            });
        });
        assert_eq!(number(&Hold::of(&to_stop, None).front), None);
        assert_eq!(
            blank(&to_stop),
            "Put the bar in the chuck: Ø32 mm, at most 40 mm out of the jaws."
        );
    }
}
