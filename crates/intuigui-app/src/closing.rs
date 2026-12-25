//! Closing IntuiGUI together with the controller it drives (issue #87).
//!
//! A controller such as LinuxCNC keeps running without its screen, and the screen keeps
//! running without it. So closing the window asks whether to end the controller too, and
//! the window closes by itself some seconds after the controller has ended.

use std::time::Duration;

use egui::{Button, Key, Modal, RichText, Ui, ViewportCommand};
use intuigui_protocol::{MachineStatus, ProgramState};
use intuigui_words::tr;
use web_time::Instant;

use crate::design::{self, Role, space, text};
use crate::machine::MachinePage;

/// How long the window stays after the controller has ended, so that the operator can read
/// why and keep it open for the messages.
pub const STAYS_FOR: Duration = Duration::from_secs(5);

/// How long the controller may take to end before the question comes back.
const LONGEST_END: Duration = Duration::from_secs(20);

#[derive(Debug, Default)]
enum Step {
    /// The window is in use.
    #[default]
    Open,
    /// The question is shown, with the reason why an earlier answer did not work.
    Asking(Option<String>),
    /// The controller was asked to end.
    Ending(Instant),
    /// The controller has ended by itself or from elsewhere.
    Ended(Instant),
    /// The operator keeps the window open without a controller.
    Kept,
    /// The window closes; the next close request goes through.
    Leaving,
}

/// Where closing the window stands.
#[derive(Debug, Default)]
pub struct Closing(Step);

/// The controller's name without the part in brackets.
fn name(page: &mut MachinePage) -> String {
    let all = &page.controller_mut().capabilities().controller;
    all.split(" (").next().unwrap_or(all).to_string()
}

/// Why the controller cannot be ended now, in the operator's words.
fn why_not(s: &MachineStatus) -> Option<&'static str> {
    if s.at_rest() {
        None
    } else if s.program_state != ProgramState::Idle {
        Some(tr!(
            "A program or a command is still running. Stop it first."
        ))
    } else if s.velocity.unwrap_or(0.0) != 0.0 {
        Some(tr!("The machine is still moving. Wait until it stands."))
    } else {
        Some(tr!(
            "The spindle is still turning. Stop it, then wait until it stands."
        ))
    }
}

impl Closing {
    /// Draw what belongs on top of the page. Call it after the page has read the status.
    pub fn ui(&mut self, ui: &mut Ui, page: &mut MachinePage) {
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.viewport().close_requested()) {
            // Without a connection, or with a controller that does not end with its
            // screen, there is nothing to ask.
            let ask = page.status().is_some() && page.controller_mut().capabilities().shut_down;
            if ask && !matches!(self.0, Step::Leaving) {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                if matches!(self.0, Step::Open) {
                    self.0 = Step::Asking(None);
                }
            }
        }
        let ended = page.status().is_none()
            && !matches!(self.0, Step::Ended(_) | Step::Kept | Step::Leaving)
            && page.controller_mut().ended();
        if ended {
            self.0 = match self.0 {
                Step::Ending(_) => leave(&ctx),
                _ => Step::Ended(Instant::now()),
            };
        }
        let next = match &self.0 {
            Step::Open | Step::Kept | Step::Leaving => None,
            Step::Asking(problem) => ask(&ctx, page, problem.as_deref()),
            Step::Ending(since) => {
                let name = name(page);
                dialog(&ctx, &tr!("Ending {name} …"), |_| ());
                (since.elapsed() > LONGEST_END)
                    .then(|| Step::Asking(Some(tr!("{name} has not ended."))))
            }
            Step::Ended(since) => ended_note(&ctx, page, since.elapsed()),
        };
        if let Some(next) = next {
            self.0 = next;
        }
    }
}

fn leave(ctx: &egui::Context) -> Step {
    ctx.send_viewport_cmd(ViewportCommand::Close);
    Step::Leaving
}

fn dialog<R>(ctx: &egui::Context, title: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let frame = egui::Frame::popup(&ctx.global_style()).inner_margin(space::L);
    Modal::new(egui::Id::unique("closing"))
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(480.0);
            ui.spacing_mut().item_spacing.y = space::S;
            ui.label(RichText::new(title).heading());
            add(ui)
        })
        .inner
}

fn wide(ui: &mut Ui, enabled: bool, label: &str) -> bool {
    let size = egui::vec2(ui.available_width(), design::TOUCH_MIN);
    let button = Button::new(RichText::new(label).font(text::body()));
    ui.add_enabled_ui(enabled, |ui| ui.add_sized(size, button).clicked())
        .inner
}

fn ask(ctx: &egui::Context, page: &mut MachinePage, problem: Option<&str>) -> Option<Step> {
    let name = name(page);
    let why_not = page.status().and_then(why_not);
    dialog(ctx, &tr!("Close IntuiGUI and end {name}?"), |ui| {
        ui.label(tr!(
            "If only IntuiGUI closes, {name} keeps running and the machine has no screen."
        ));
        for note in problem.into_iter().chain(why_not) {
            design::marked(ui, Role::Abnormal, space::S, |ui, ink| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(note).color(ink));
            });
        }
        let end = wide(ui, why_not.is_none(), &tr!("End {name} and close"));
        let only = wide(ui, true, tr!("Close only IntuiGUI"));
        let back =
            wide(ui, true, tr!("Back to the machine")) || ui.input(|i| i.key_pressed(Key::Escape));
        if end {
            Some(match page.controller_mut().shut_down() {
                Ok(()) => Step::Ending(Instant::now()),
                Err(e) => Step::Asking(Some(tr!("{name} did not end: {e}."))),
            })
        } else if only {
            Some(leave(ctx))
        } else {
            back.then_some(Step::Open)
        }
    })
}

fn ended_note(ctx: &egui::Context, page: &mut MachinePage, since: Duration) -> Option<Step> {
    let left = STAYS_FOR.saturating_sub(since);
    if left.is_zero() {
        return Some(leave(ctx));
    }
    dialog(ctx, &tr!("{} has ended", name(page)), |ui| {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let seconds = left.as_secs_f64().ceil() as u32;
        let unit = if seconds == 1 {
            tr!("second")
        } else {
            tr!("seconds")
        };
        ui.label(tr!("IntuiGUI closes in {seconds} {unit}."));
        if wide(ui, true, tr!("Close now")) {
            Some(leave(ctx))
        } else {
            wide(ui, true, tr!("Keep it open to read the messages")).then_some(Step::Kept)
        }
    })
}
