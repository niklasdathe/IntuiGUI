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
    pub fn of(text: &str, reach: Option<f64>) -> Hold {
        let to_stop = text.lines().any(|l| l.starts_with("(BAR STOP"));
        Hold {
            held: false,
            front: match to_stop {
                true => String::new(),
                false => mm(allowance(text).unwrap_or(0.0)),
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
        ui.label(blank(check.blank()));
        let offset = check
            .work_offset()
            .and_then(|w| WORK_OFFSETS.iter().position(|o| *o == w))
            .and_then(|i| u8::try_from(i + 1).ok())
            .or(status.work_offset_number())
            .unwrap_or(1);
        let word = WORK_OFFSETS[usize::from(offset) - 1];
        let reach = self
            .reach
            .filter(|z| *z < 0.0)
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
            if !crate::lock::gate(ui, TOUCH)
                && button(ui, &tr!("Set {word} here"), Role::Neutral, TOUCH, can)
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

/// What goes into the chuck, from the job file's words.
fn blank(words: Option<&str>) -> String {
    let Some(words) = words.filter(|w| !w.is_empty()) else {
        return tr!("Put the bar in the chuck.").into();
    };
    let bar = words
        .strip_prefix('Ø')
        .and_then(|w| w.strip_suffix(" mm long"))
        .and_then(|w| w.split_once(" mm bar, part "));
    match bar {
        Some((diameter, long)) => {
            tr!("Put the bar in the chuck: Ø{diameter} mm, long enough for a part of {long} mm.")
        }
        None => tr!("Put the part in the chuck. {}", say(words)),
    }
}

/// How far the raw front end stands before the finished one, from the comment of the facing
/// step, `(OP1 Facing - facing_rough - 1.00 mm face allowance in passes …)`.
fn allowance(text: &str) -> Option<f64> {
    let line = text
        .lines()
        .find(|l| l.starts_with("(OP") && l.contains(" mm face allowance"))?;
    let (before, _) = line.split_once(" mm face allowance")?;
    before.rsplit(' ').next()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reference: the project the program was posted from
    // (`tests/programs/jobs/SOURCE.md`): IntuiCAM's plan has the raw front end 1 mm before
    // the finished one, and its manifest writes the bar in these words
    // (`intuicam_project::handoff::bar_blank`).
    #[test]
    fn the_bar_and_its_front_end_are_those_of_the_job() {
        let text = include_str!("../tests/programs/jobs/collar.ngc");
        assert_eq!(allowance(text), Some(1.0));
        assert_eq!(number(&Hold::of(text, None).front), Some(1.0));
        assert_eq!(
            blank(Some("Ø32.0 mm bar, part 60.0 mm long")),
            "Put the bar in the chuck: Ø32.0 mm, long enough for a part of 60.0 mm."
        );
    }

    // No outside reference: a program by hand says nothing about its blank, so zero is taken
    // to be on the front end. Where the program pulls the bar to a stop, nothing is offered.
    #[test]
    fn a_program_by_hand_starts_at_its_front_end() {
        assert_eq!(number(&Hold::of("G0 X10 Z2\n", None).front), Some(0.0));
        assert_eq!(
            number(&Hold::of("(BAR STOP - T9 stop)\n", None).front),
            None
        );
        assert_eq!(blank(None), "Put the bar in the chuck.");
    }
}
