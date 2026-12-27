//! One code for everything that sets up the lathe (issue #202, roadmap backlog 2): tools, zero
//! points, typed commands and the screen's settings. Running a program, stopping and the lid
//! stay free for everybody.
//!
//! It guards against a wrong tap in a shared workshop. It is no safety function and no
//! protection against somebody who can open the lathe's files: the code is in `intuigui.json`
//! ([`crate::settings`]), and whoever forgot it takes it out there. What a program itself
//! writes (`G10`) is not looked at.
//!
//! The pages ask [`gate`] where something is set, so that a locked control says so before
//! anything is typed. [`Lock::refuses`] is the net under them: a command that gets past the
//! pages is not sent.
//!
//! No outside reference for what is locked: the owner decided it.

use std::ops::RangeInclusive;
use std::time::Duration;

use egui::{Context, Event, Id, Key, Modal, RichText, Ui, Vec2};
use intuigui_protocol::Command;
use intuigui_words::tr;
use web_time::Instant;

use crate::design::{self, Role, space, text};
use crate::scan::button;

/// How many digits a code has, as a bank card's PIN (ISO 9564-1; clause **unverified**).
pub const DIGITS: RangeInclusive<usize> = 4..=12;

/// How long nobody touches the screen before it locks itself again. Own choice.
pub const LOCKS_AFTER: Duration = Duration::from_secs(5 * 60);

/// What the code is typed for.
#[derive(Debug, Clone, PartialEq, Eq)]
enum For {
    /// To set something.
    Unlock,
    /// A new code.
    New,
    /// The new code once more.
    Again(String),
}

#[derive(Debug)]
struct Dialog {
    what: For,
    typed: String,
    /// What was wrong with the code typed last.
    wrong: Option<&'static str>,
}

impl Dialog {
    fn new(what: For) -> Dialog {
        Dialog {
            what,
            typed: String::new(),
            wrong: None,
        }
    }
}

/// The lock: without a code everything is open.
#[derive(Debug, Default)]
pub struct Lock {
    code: Option<String>,
    /// When the screen was touched last, while it is unlocked.
    open: Option<Instant>,
    dialog: Option<Dialog>,
}

fn locked_id() -> Id {
    Id::unique("intuigui-locked")
}

fn asked_id() -> Id {
    Id::unique("intuigui-asks-for-code")
}

/// Where something is set: nothing while it is open, otherwise the button that asks for the
/// code, to stand in place of the control. Says whether it is locked.
pub(crate) fn gate(ui: &mut Ui, width: f32) -> bool {
    let locked = ui
        .ctx()
        .data(|d| d.get_temp(locked_id()))
        .unwrap_or_default();
    if locked && button(ui, tr!("Unlock with the code"), Role::Neutral, width, true) {
        ui.ctx().data_mut(|d| d.insert_temp(asked_id(), true));
        ui.ctx().request_repaint();
    }
    locked
}

impl Lock {
    /// The code, if there is one.
    #[must_use]
    pub fn code(&self) -> Option<&str> {
        self.code.as_deref()
    }

    /// Takes the code kept from the last start, and locks.
    pub fn set_code(&mut self, code: Option<String>) {
        self.code = code;
        self.open = None;
    }

    /// Whether the code is needed now.
    #[must_use]
    pub fn is_locked(&self) -> bool {
        self.code.is_some() && self.open.is_none()
    }

    /// Why `command` must not be sent now. Choosing a zero point is not among them, because a
    /// scan chooses the one of its part.
    #[must_use]
    pub fn refuses(&self, command: &Command) -> Option<&'static str> {
        let sets = matches!(
            command,
            Command::SetTool(_)
                | Command::TouchOffTool { .. }
                | Command::TouchOffWork { .. }
                | Command::AddTool { .. }
                | Command::RemoveTool(_)
                | Command::RenameTool { .. }
        );
        (sets && self.is_locked()).then_some(tr!("it is locked with a code"))
    }

    fn unlock(&mut self, now: Instant) {
        self.open = Some(now);
    }

    /// Locks again once nobody `touched` the screen for [`LOCKS_AFTER`].
    fn follow(&mut self, now: Instant, touched: bool) {
        if let Some(last) = self.open {
            if now.duration_since(last) >= LOCKS_AFTER {
                self.open = None;
            } else if touched {
                self.open = Some(now);
            }
        }
    }

    /// Tells the pages of this frame whether they are locked.
    pub(crate) fn begin(&mut self, ctx: &Context) {
        let touched = ctx.input(|i| !i.events.is_empty() || i.pointer.any_down());
        self.follow(Instant::now(), touched);
        let locked = self.is_locked();
        ctx.data_mut(|d| d.insert_temp(locked_id(), locked));
        let asked = ctx.data_mut(|d| d.remove_temp::<bool>(asked_id()));
        if asked.is_some() && locked {
            self.dialog = Some(Dialog::new(For::Unlock));
        }
    }

    /// The card on the settings page: set, change or take away the code, lock again.
    pub(crate) fn settings(&mut self, ui: &mut Ui) {
        ui.label(
            RichText::new(if self.code.is_none() {
                tr!("With a code, tools, zero points and settings are locked. Programs run without it.")
            } else if self.is_locked() {
                tr!("Tools, zero points and settings are locked. Programs run without the code.")
            } else {
                tr!("Unlocked. It locks itself after 5 minutes without a touch.")
            })
            .font(text::small())
            .color(design::palette(ui.ctx()).ink_muted),
        );
        let wide = ui.available_width();
        if gate(ui, wide) {
            return;
        }
        if self.code.is_none() {
            if button(ui, tr!("Set a code"), Role::Neutral, wide, true) {
                self.dialog = Some(Dialog::new(For::New));
            }
            return;
        }
        if button(ui, tr!("Lock now"), Role::Neutral, wide, true) {
            self.open = None;
        }
        ui.horizontal(|ui| {
            let half = (ui.available_width() - ui.spacing().item_spacing.x) / 2.0;
            if button(ui, tr!("Change the code"), Role::Neutral, half, true) {
                self.dialog = Some(Dialog::new(For::New));
            }
            if button(ui, tr!("Remove the code"), Role::Neutral, half, true) {
                self.set_code(None);
            }
        });
    }

    /// The digits typed are the code: does what they were asked for, or says what is wrong.
    fn typed(&mut self, now: Instant) {
        let Some(d) = &mut self.dialog else {
            return;
        };
        let typed = std::mem::take(&mut d.typed);
        match &d.what {
            For::Unlock if self.code.as_ref() == Some(&typed) => {
                self.dialog = None;
                self.unlock(now);
            }
            For::Unlock => d.wrong = Some(tr!("That is not the code.")),
            For::New => *d = Dialog::new(For::Again(typed)),
            For::Again(first) if *first == typed => {
                self.dialog = None;
                self.code = Some(typed);
                self.unlock(now);
            }
            For::Again(_) => {
                *d = Dialog::new(For::New);
                d.wrong = Some(tr!("The two codes differ. Type the new code again."));
            }
        }
    }

    /// The dialog for the code, over the page.
    pub(crate) fn ui(&mut self, ctx: &Context) {
        let Some(d) = &mut self.dialog else {
            return;
        };
        const KEY: f32 = 88.0;
        let across = 3.0 * KEY + 2.0 * space::S;
        let title = match d.what {
            For::Unlock => tr!("Type the code"),
            For::New => tr!("Type a new code"),
            For::Again(_) => tr!("Type the new code once more"),
        };
        let (mut digit, mut delete, mut done, mut cancel) = (None, false, false, false);
        ctx.input(|i| {
            for e in &i.events {
                if let Event::Text(t) = e {
                    digit = t.chars().find(char::is_ascii_digit).or(digit);
                }
            }
            delete |= i.key_pressed(Key::Backspace);
            done |= i.key_pressed(Key::Enter);
            cancel |= i.key_pressed(Key::Escape);
        });
        let frame = egui::Frame::popup(&ctx.global_style()).inner_margin(space::L);
        Modal::new(Id::unique("code")).frame(frame).show(ctx, |ui| {
            ui.set_width(across);
            ui.spacing_mut().item_spacing = Vec2::splat(space::S);
            ui.label(RichText::new(title).font(text::title()));
            let dots = "•".repeat(d.typed.len());
            ui.label(RichText::new(if dots.is_empty() { " " } else { &dots }).font(text::title()));
            ui.label(
                RichText::new(match d.what {
                    For::Unlock => " ".into(),
                    _ => tr!("{} to {} digits", DIGITS.start(), DIGITS.end()),
                })
                .font(text::small())
                .color(design::palette(ui.ctx()).ink_muted),
            );
            if let Some(wrong) = d.wrong {
                crate::tools::note(ui, wrong);
            }
            // as on the number pad (`crate::pad`)
            for row in ["789", "456", "123"] {
                ui.horizontal(|ui| {
                    for c in row.chars() {
                        if key(ui, c, KEY) {
                            digit = Some(c);
                        }
                    }
                });
            }
            ui.horizontal(|ui| {
                ui.add_space(KEY + space::S);
                if key(ui, '0', KEY) {
                    digit = Some('0');
                }
                delete |= button(ui, tr!("Delete"), Role::Neutral, KEY, true);
            });
            ui.horizontal(|ui| {
                let half = (across - space::S) / 2.0;
                cancel |= button(ui, tr!("Cancel"), Role::Neutral, half, true);
                let enough = DIGITS.contains(&d.typed.len());
                done |= button(ui, tr!("Done"), Role::Mandatory, half, enough);
            });
        });
        if let Some(c) = digit
            && d.typed.len() < *DIGITS.end()
        {
            d.typed.push(c);
            d.wrong = None;
        }
        if delete {
            d.typed.pop();
        }
        if cancel {
            self.dialog = None;
        } else if done && DIGITS.contains(&d.typed.len()) {
            self.typed(Instant::now());
        }
    }
}

/// A digit, named as the pad names its keys.
fn key(ui: &mut Ui, c: char, width: f32) -> bool {
    let (look, stroke) = design::button_look(ui.ctx(), Role::Neutral);
    let words = RichText::new(c).font(text::body()).color(look.text);
    let b = egui::Button::new(words)
        .fill(look.fill)
        .stroke(stroke)
        .min_size(Vec2::new(width, design::TOUCH_MIN));
    let r = ui.add(b);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr!("Key {c}")));
    r.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    // No outside reference (regression): the five minutes are our own choice.
    #[test]
    fn it_locks_itself_when_nobody_is_there() {
        let mut l = Lock::default();
        let start = Instant::now();
        l.follow(start + LOCKS_AFTER, false);
        assert!(!l.is_locked(), "without a code nothing locks");
        l.set_code(Some("2468".into()));
        assert!(l.is_locked(), "locked after a start");
        l.unlock(start);
        let nearly = LOCKS_AFTER - Duration::from_secs(1);
        l.follow(start + nearly, true);
        l.follow(start + 2 * nearly, false);
        assert!(!l.is_locked(), "a touch starts the time again");
        l.follow(start + nearly + LOCKS_AFTER, true);
        assert!(
            l.is_locked(),
            "the touch that comes too late does not open it"
        );
    }
}
