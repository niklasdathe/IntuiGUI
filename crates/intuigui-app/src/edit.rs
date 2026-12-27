//! Changing a program at the machine (issue #200): lines are changed, added and taken out with
//! the pad or a keyboard, and the result is saved under a new name. What is on the page is
//! read and checked after every change, as a program from the folder is; the file it came from
//! is never written.

use egui::{RichText, ScrollArea, Ui};
use intuigui_words::tr;

use crate::design::{self, Role, space, text};
use crate::pad::{self, Keys, Side};
use crate::scan::{button, error_note, muted};

/// How many changes can be taken back.
const UNDO: usize = 100;

/// Width of the short buttons, px.
const SHORT: f32 = 104.0;

/// What the operator did on the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Did {
    /// Nothing the page has to know.
    Nothing,
    /// The program reads differently now.
    Changed,
    /// It is to be saved under this file name.
    Save(String),
    /// Back to the program as it is on the disk.
    Close,
}

/// A program while it is changed.
pub struct Editor {
    lines: Vec<String>,
    /// The line picked, from 0.
    at: usize,
    /// What was there before each change, the last one at the end.
    before: Vec<(Vec<String>, usize)>,
    /// The line whose typing already has its step to go back to.
    typing: Option<usize>,
    /// The new name without its extension.
    name: String,
    extension: String,
    /// The name is being asked for.
    naming: bool,
    /// IntuiCAM had checked the program as it was.
    released: bool,
    error: Option<String>,
    /// Bring the picked line into view.
    follow: bool,
}

impl Editor {
    /// For the program `lines` of the file `file`. `released`: IntuiCAM has checked it.
    pub fn new(file: &str, lines: Vec<String>, released: bool) -> Editor {
        let (stem, extension) = file.rsplit_once('.').unwrap_or((file, "ngc"));
        Editor {
            lines: match lines.is_empty() {
                true => vec![String::new()],
                false => lines,
            },
            at: 0,
            before: Vec::new(),
            typing: None,
            name: format!("{stem}_2"),
            extension: extension.into(),
            naming: false,
            released,
            error: None,
            follow: false,
        }
    }

    /// The program as it reads now.
    pub fn text(&self) -> String {
        let mut text = self.lines.join("\n");
        text.push('\n');
        text
    }

    /// Whether anything is changed.
    pub fn is_changed(&self) -> bool {
        !self.before.is_empty()
    }

    /// The line picked, as the controller counts, from 1.
    pub fn line(&self) -> usize {
        self.at + 1
    }

    /// Says why it could not be saved.
    pub fn failed(&mut self, why: String) {
        self.error = Some(why);
    }

    fn pick(&mut self, at: usize) {
        self.at = at.min(self.lines.len() - 1);
        self.typing = None;
        self.follow = true;
    }

    fn remember(&mut self) {
        if self.before.len() == UNDO {
            self.before.remove(0);
        }
        self.before.push((self.lines.clone(), self.at));
    }

    /// The picked line reads `line` now. Typing on in one line is one change.
    fn write(&mut self, line: String) {
        if self.typing != Some(self.at) {
            self.remember();
            self.typing = Some(self.at);
        }
        self.lines[self.at] = line;
    }

    /// An empty line under the picked one.
    fn add(&mut self) {
        self.remember();
        self.lines.insert(self.at + 1, String::new());
        self.pick(self.at + 1);
        // what is typed into it belongs to it
        self.typing = Some(self.at);
    }

    fn take_out(&mut self) {
        self.remember();
        self.lines.remove(self.at);
        if self.lines.is_empty() {
            self.lines.push(String::new());
        }
        self.pick(self.at);
    }

    fn undo(&mut self) {
        if let Some((lines, at)) = self.before.pop() {
            self.lines = lines;
            self.pick(at);
        }
    }

    /// The file name as typed, or why it is none.
    fn file(&self) -> Result<String, &'static str> {
        let name = self.name.trim();
        if name.is_empty() || name.starts_with('.') {
            return Err(tr!("Type a name."));
        }
        // the characters no file name has on Linux or Windows
        if name.contains(|c: char| c.is_control() || r#"/\:*?"<>|"#.contains(c)) {
            return Err(tr!("A name has no / \\ : * ? \" < > |"));
        }
        Ok(format!("{name}.{}", self.extension))
    }

    /// Draws the lines and what can be done with them.
    pub fn ui(&mut self, ui: &mut Ui) -> Did {
        if self.naming {
            return self.ask_name(ui);
        }
        let mut did = Did::Nothing;
        ui.horizontal(|ui| {
            muted(ui, &tr!("Line {}", self.line()));
            let mut line = self.lines[self.at].clone();
            let width = ui.available_width() - space::S;
            let title = tr!("Line");
            let r = pad::field(ui, title, &mut line, width, Keys::Command, Side::Left);
            if line != self.lines[self.at] {
                self.write(line);
                did = Did::Changed;
            }
            r
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().button_padding.x = 4.0;
            if button(ui, tr!("New line"), Role::Neutral, SHORT, true) {
                self.add();
                did = Did::Changed;
            }
            if button(ui, tr!("Delete line"), Role::Neutral, SHORT, true) {
                self.take_out();
                did = Did::Changed;
            }
            if button(ui, tr!("Undo"), Role::Neutral, SHORT, self.is_changed()) {
                self.undo();
                did = Did::Changed;
            }
            if button(
                ui,
                tr!("Save as"),
                Role::Mandatory,
                SHORT,
                self.is_changed(),
            ) {
                self.naming = true;
            }
            let close = match self.is_changed() {
                true => tr!("Discard"),
                false => tr!("Close"),
            };
            if button(ui, close, Role::Neutral, SHORT, true) {
                did = Did::Close;
            }
        });
        if self.released && self.is_changed() {
            muted(
                ui,
                tr!("IntuiCAM's check does not hold for a changed program."),
            );
        }
        if let Some(at) = self.list(ui) {
            self.pick(at);
        }
        did
    }

    /// The lines; returns the one tapped.
    fn list(&mut self, ui: &mut Ui) -> Option<usize> {
        let mut tapped = None;
        let row = design::TOUCH_MIN;
        ui.spacing_mut().item_spacing.y = 0.0;
        let height = ui.available_height() - space::M;
        let mut area = ScrollArea::vertical()
            .id_salt("program-edit")
            .max_height(height)
            .auto_shrink([false, false]);
        if std::mem::take(&mut self.follow) {
            let middle = self.at as f32 * row - (height - row) / 2.0;
            area = area.vertical_scroll_offset(middle.max(0.0));
        }
        let left = egui::Layout::top_down_justified(egui::Align::LEFT);
        area.show_rows(ui, row, self.lines.len(), |ui, rows| {
            ui.with_layout(left, |ui| {
                for i in rows {
                    let on = i == self.at;
                    let look = design::selected(ui.ctx());
                    let ink = match on {
                        true => look.text,
                        false => design::palette(ui.ctx()).ink,
                    };
                    let line = format!("{:>5}   {}", i + 1, self.lines[i]);
                    let b = egui::Button::new(RichText::new(line).font(text::body()).color(ink))
                        .fill(if on {
                            look.fill
                        } else {
                            egui::Color32::TRANSPARENT
                        })
                        .truncate()
                        .min_size(egui::vec2(ui.available_width(), row));
                    if ui.add(b).clicked() {
                        tapped = Some(i);
                    }
                }
            });
        });
        tapped
    }

    fn ask_name(&mut self, ui: &mut Ui) -> Did {
        ui.label(tr!(
            "The program is saved as a new file. The one it came from stays as it is."
        ));
        ui.horizontal(|ui| {
            crate::scan::field(ui, tr!("Name"), &mut self.name, "", Keys::Words);
        });
        let file = self.file();
        let why = file.as_ref().err().copied().unwrap_or("");
        error_note(ui, self.error.as_deref(), why);
        let mut did = Did::Nothing;
        ui.horizontal(|ui| {
            if button(ui, tr!("Save"), Role::Mandatory, SHORT, file.is_ok()) {
                self.error = None;
                did = file.map_or(Did::Nothing, Did::Save);
            }
            if button(ui, tr!("Back"), Role::Neutral, SHORT, true) {
                self.error = None;
                self.naming = false;
            }
        });
        did
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // No outside reference: every change can be taken back, one at a time, and typing in one
    // line is one change.
    #[test]
    fn changes_are_taken_back_in_their_order() {
        let lines = ["G0 X10", "G1 Z-5", "M2"].map(String::from).to_vec();
        let mut e = Editor::new("pin.ngc", lines, false);
        let first = e.text();
        assert_eq!(first, "G0 X10\nG1 Z-5\nM2\n");
        e.pick(1);
        for typed in ["G1 Z-", "G1 Z-6"] {
            e.write(typed.into());
        }
        let second = e.text();
        assert_eq!(second, "G0 X10\nG1 Z-6\nM2\n");
        e.add();
        e.write("G4 P1".into());
        assert_eq!((e.line(), e.text().lines().nth(2)), (3, Some("G4 P1")));
        e.pick(0);
        e.take_out();
        assert_eq!(e.text(), "G1 Z-6\nG4 P1\nM2\n");
        e.undo();
        e.undo();
        assert_eq!(e.text(), second);
        e.undo();
        assert_eq!(e.text(), first);
        assert!(!e.is_changed());
        for _ in 0..4 {
            e.take_out();
        }
        assert_eq!(e.text(), "\n");
    }

    // Reference: the characters Windows reserves in file names (Microsoft, "Naming Files,
    // Paths, and Namespaces"); Linux reserves only `/`.
    #[test]
    fn the_new_name_is_a_file_name() {
        let mut e = Editor::new("pin.v1.nc", Vec::new(), false);
        assert_eq!(e.file(), Ok("pin.v1_2.nc".into()));
        for bad in ["", "  ", "../pin", "a:b", ".hidden", "what?"] {
            e.name = bad.into();
            assert!(e.file().is_err(), "{bad}");
        }
    }
}
