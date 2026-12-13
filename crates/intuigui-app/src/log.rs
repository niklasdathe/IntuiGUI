//! The messages page (roadmap phase 3.4): every error and message from the controller
//! and every refused command, newest first, with the time since IntuiGUI started.
//!
//! IntuiGUI must be the only reader of LinuxCNC's error queue: each read takes the
//! error away from every other reader (issue #18, `docs/bridge/linuxcnc-observed.md`).

use std::time::Duration;

use egui::{Frame, RichText, ScrollArea, Ui};

use crate::design::{self, Role, space, text};

/// Entries kept; older ones are dropped.
pub const CAPACITY: usize = 500;

/// What an entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The controller reports an error (LinuxCNC: `NML_ERROR`, `OPERATOR_ERROR`).
    Error,
    /// A message for the operator (LinuxCNC: `(MSG, …)`, `OPERATOR_DISPLAY`/`TEXT`).
    Message,
    /// The controller refused something pressed on the screen.
    Refused,
}

impl Kind {
    /// The IEC 60073 role it is shown in (clause unverified): errors emergency red,
    /// refusals abnormal yellow, messages neutral.
    pub fn role(self) -> Role {
        match self {
            Kind::Error => Role::Emergency,
            Kind::Refused => Role::Abnormal,
            Kind::Message => Role::Neutral,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Kind::Error => "Error",
            Kind::Refused => "Not done",
            Kind::Message => "Message",
        }
    }
}

/// One entry.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// Time since IntuiGUI started.
    pub at: Duration,
    /// What it is.
    pub kind: Kind,
    /// The text, as the controller gave it.
    pub text: String,
}

/// The log.
#[derive(Debug, Default)]
pub struct Log {
    entries: Vec<Entry>,
    unseen_errors: usize,
}

/// `h:mm:ss` of a time since start.
pub fn clock(at: Duration) -> String {
    let s = at.as_secs();
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

impl Log {
    /// Add an entry.
    pub fn push(&mut self, at: Duration, kind: Kind, text: impl Into<String>) {
        if kind == Kind::Error {
            self.unseen_errors += 1;
        }
        self.entries.push(Entry {
            at,
            kind,
            text: text.into(),
        });
        if self.entries.len() > CAPACITY {
            let n = self.entries.len() - CAPACITY;
            self.entries.drain(..n);
        }
    }

    /// All entries, oldest first.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Errors added since the page was last shown.
    pub fn unseen_errors(&self) -> usize {
        self.unseen_errors
    }

    /// Draw the whole log, newest first; marks the errors seen.
    pub fn ui(&mut self, ui: &mut Ui) {
        self.unseen_errors = 0;
        if self.entries.is_empty() {
            ui.label(RichText::new("No messages yet.").color(design::palette(ui.ctx()).ink_muted));
            return;
        }
        ui.label(
            RichText::new("Newest first. Time since IntuiGUI started.")
                .font(text::small())
                .color(design::palette(ui.ctx()).ink_muted),
        );
        ui.add_space(space::S);
        ScrollArea::vertical()
            .id_salt("log")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for e in self.entries.iter().rev() {
                    entry(ui, e);
                    ui.add_space(space::S);
                }
            });
    }

    /// The newest `n` entries, newest first, for a short list on another page.
    pub fn latest_ui(&self, ui: &mut Ui, n: usize) {
        for e in self.entries.iter().rev().take(n) {
            entry(ui, e);
            ui.add_space(space::S);
        }
    }
}

fn entry(ui: &mut Ui, e: &Entry) {
    let s = e.kind.role().swatch(ui.ctx());
    Frame::new()
        .fill(s.fill)
        .inner_margin(space::S)
        .corner_radius(4.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!("{}  {}", clock(e.at), e.kind.word()))
                        .font(text::small())
                        .color(s.text),
                );
                ui.label(RichText::new(&e.text).color(s.text));
            });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    // No outside reference: the log's own bookkeeping. Regression test.
    #[test]
    fn keeps_the_newest_and_counts_unseen_errors() {
        let mut log = Log::default();
        for i in 0..CAPACITY + 5 {
            log.push(
                Duration::from_secs(i as u64),
                Kind::Message,
                format!("m{i}"),
            );
        }
        assert_eq!(log.entries().len(), CAPACITY);
        assert_eq!(log.entries()[0].text, "m5");
        log.push(Duration::from_secs(3725), Kind::Error, "e");
        assert_eq!(log.unseen_errors(), 1);
        assert_eq!(clock(Duration::from_secs(3725)), "1:02:05");
    }
}
