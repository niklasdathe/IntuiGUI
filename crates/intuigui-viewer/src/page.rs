//! What the phone shows. It is given the feed's events and the time, and gives nothing
//! back but which program text it needs.

use egui::{Align, Color32, Frame, Label, Layout, RichText, ScrollArea, Ui, vec2};
use intuigui_bridge::feed::{Machine3d, MessageKind, STALE_S, Snapshot, Update, shown_position};
use intuigui_protocol::{
    MachineStatus, OperatingMode, PROTOCOL_VERSION, ProgramState, SpindleDirection,
};
use intuigui_words::tr;

use crate::backplot::Backplot;
use crate::design::{self, Role, space, text};
use crate::machine3d::{self, Shapes};
use crate::progress::{Plan, about};
use crate::state;

/// From this width on the toolpath stands beside the values: a tablet or a computer.
pub const WIDE: f32 = 800.0;

/// At the foot of the page.
#[must_use]
pub fn only_watching() -> &'static str {
    tr!("Only watching. No control from here.")
}

/// The program whose text the page has.
struct Program {
    revision: u64,
    backplot: Backplot,
    text: String,
    /// For the machine named in the feed when it was made.
    plan: Option<Plan>,
    machine: Option<String>,
}

/// How much the page can say about the machine now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum News {
    /// Nothing has come yet.
    Waiting,
    /// What is shown is how it is.
    Live,
    /// What is shown is this many seconds old; the machine may have changed since.
    Old(f64),
    /// The lathe's screen speaks another version of the feed.
    OtherVersion,
    /// The key in this page's address is no longer the lathe's.
    OldCode,
}

/// The page.
#[derive(Default)]
pub struct ViewerPage {
    /// The last event and when it came, seconds.
    last: Option<(Update, f64)>,
    other_version: bool,
    old_code: bool,
    program: Option<Program>,
    /// The shapes of the 3D machine and their revision, or why they cannot be read.
    shapes: Option<(u64, Result<Shapes, String>)>,
    /// The finer shapes of this revision came, whether or not they can be read.
    fine: Option<u64>,
}

impl ViewerPage {
    /// Takes one event of the feed, received at `now` (seconds, any start).
    pub fn receive(&mut self, data: &str, now: f64) {
        match Update::parse(data) {
            Ok(u) if u.snapshot.version == PROTOCOL_VERSION => {
                self.other_version = false;
                if let (Ok(s), Some(p)) = (&u.snapshot.status, &mut self.program)
                    && u.snapshot.program.map(|f| f.revision) == Some(p.revision)
                {
                    p.backplot.observe(s);
                }
                self.last = Some((u, now));
            }
            // Another version may not even parse.
            _ => self.other_version = true,
        }
    }

    /// The server refuses this page's key: the lathe's screen has a new code by now.
    pub fn refused(&mut self) {
        self.old_code = true;
    }

    /// The revision of the program text the page needs, if it does not have it.
    pub fn wants_program(&self) -> Option<u64> {
        let wanted = self.snapshot()?.program?.revision;
        (self.program.as_ref().map(|p| p.revision) != Some(wanted)).then_some(wanted)
    }

    /// The program's text, for the revision asked for.
    pub fn set_program(&mut self, revision: u64, text: String) {
        let machine = self.snapshot().and_then(|s| s.machine.clone());
        self.program = Some(Program {
            revision,
            backplot: Backplot::read(&text),
            plan: Plan::new(&text, machine.as_deref()),
            text,
            machine,
        });
    }

    /// The revision of the 3D machine's shapes that the page needs, if it does not have them,
    /// and whether it needs the finer ones: only once somebody looks closely (issue #185).
    pub fn wants_shapes(&self) -> Option<(u64, bool)> {
        let now = self.snapshot()?.machine_3d.as_ref()?;
        let wanted = now.revision;
        match &self.shapes {
            Some((r, shapes)) if *r == wanted => {
                let close = shapes.as_ref().is_ok_and(Shapes::is_close);
                (close && now.fine && self.fine != Some(wanted)).then_some((wanted, true))
            }
            _ => Some((wanted, false)),
        }
    }

    /// The 3D machine's shapes, for the revision asked for.
    pub fn set_shapes(&mut self, revision: u64, fine: bool, file: &[u8]) {
        if fine {
            self.fine = Some(revision);
            let there = matches!(&self.shapes, Some((r, Ok(_))) if *r == revision);
            // shapes that are out of date, or no shapes at all: the first ones stay
            if !there || Shapes::read(file).is_err() {
                return;
            }
        }
        let mut shapes = Shapes::read(file);
        if let (Ok(new), Some((_, Ok(old)))) = (&mut shapes, &self.shapes) {
            new.look_like(old);
        }
        self.shapes = Some((revision, shapes));
    }

    /// The last snapshot.
    pub fn snapshot(&self) -> Option<&Snapshot> {
        self.last.as_ref().map(|(u, _)| &u.snapshot)
    }

    /// Whether what is shown can be relied on at `now`.
    pub fn news(&self, now: f64) -> News {
        if self.old_code {
            return News::OldCode;
        }
        if self.other_version {
            return News::OtherVersion;
        }
        let Some((u, received)) = &self.last else {
            return News::Waiting;
        };
        let age = u.age_s + (now - received).max(0.0);
        if age > STALE_S {
            News::Old(age)
        } else {
            News::Live
        }
    }

    /// Draws the page as it is at `now`.
    pub fn ui(&mut self, ui: &mut Ui, now: f64) {
        // Nothing here is touched, so rows need no finger's height.
        ui.spacing_mut().interact_size.y = 0.0;
        let news = self.news(now);
        let Some((update, _)) = &self.last else {
            state_bar(ui, news, None);
            return;
        };
        let snapshot = update.snapshot.clone();
        if let Some(p) = &mut self.program
            && p.machine != snapshot.machine
        {
            p.plan = Plan::new(&p.text, snapshot.machine.as_deref());
            p.machine.clone_from(&snapshot.machine);
        }
        egui::Panel::bottom("foot")
            .show_separator_line(false)
            .frame(Frame::new())
            .show(ui, |ui| {
                if let Some(n) = &snapshot.notice {
                    ui.label(RichText::new(n).font(text::small()));
                }
                ui.label(muted(ui, only_watching()));
            });
        state_bar(ui, news, Some(&snapshot));
        ui.add_space(space::S);
        // What is old is still worth seeing, but must not look like now.
        if news != News::Live {
            ui.multiply_opacity(0.45);
        }
        let status = match &snapshot.status {
            Ok(s) => s,
            Err(_) => {
                messages(ui, &snapshot);
                return;
            }
        };
        let shown = snapshot.program.map(|f| f.revision);
        let program = self
            .program
            .as_mut()
            .filter(|p| Some(p.revision) == shown && shown.is_some());
        let machine = snapshot.machine_3d.as_ref();
        let shapes = &mut self.shapes;
        if ui.available_width() >= WIDE {
            let height = ui.available_height();
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(
                    vec2(380.0, height),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ScrollArea::vertical().show(ui, |ui| {
                            values(ui, status, program.as_deref());
                            messages(ui, &snapshot);
                        });
                    },
                );
                ui.add_space(space::S);
                ui.vertical(|ui| {
                    if let Some(now) = machine {
                        let half = (ui.available_height() - space::S) / 2.0;
                        in_height(ui, half, |ui| machine_3d(ui, now, shapes));
                        ui.add_space(space::S);
                    }
                    toolpath(ui, status, program);
                });
            });
        } else {
            // The machine and the messages lie under the toolpath; a phone scrolls to them.
            ScrollArea::vertical().show(ui, |ui| {
                let room = ui.available_height();
                let top = ui.cursor().top();
                values(ui, status, program.as_deref());
                let left = room - (ui.cursor().top() - top) - space::S;
                let below = if machine.is_some() {
                    // enough of the machine to see that there is more below
                    100.0
                } else if snapshot.messages.is_empty() {
                    0.0
                } else {
                    110.0
                };
                ui.allocate_ui(
                    vec2(ui.available_width(), (left - below).max(200.0)),
                    |ui| toolpath(ui, status, program),
                );
                ui.add_space(space::S);
                if let Some(now) = machine {
                    in_height(ui, MACHINE_HEIGHT, |ui| machine_3d(ui, now, shapes));
                    ui.add_space(space::S);
                }
                messages(ui, &snapshot);
            });
        }
    }
}

fn muted(ui: &Ui, words: &str) -> RichText {
    RichText::new(words)
        .font(text::small())
        .color(design::palette(ui.ctx()).ink_muted)
}

/// The machine's state, or that it is not known.
fn state_bar(ui: &mut Ui, news: News, snapshot: Option<&Snapshot>) {
    let status = snapshot.map(|s| &s.status);
    let (role, title, detail) = match (news, status) {
        (News::OldCode, _) => (
            Role::Abnormal,
            tr!("Scan the code again"),
            tr!("The lathe's screen shows a new code every time watching is switched on.")
                .to_string(),
        ),
        (News::OtherVersion, _) => (
            Role::Abnormal,
            tr!("Load this page again"),
            tr!("IntuiGUI on the lathe has been updated.").to_string(),
        ),
        (News::Waiting, _) | (_, None) => (
            Role::Neutral,
            tr!("Looking for the lathe"),
            tr!("Is IntuiGUI running, and this phone in the same network?").to_string(),
        ),
        (News::Old(age), _) => (
            Role::Abnormal,
            tr!("No contact"),
            tr!("What you see is {age:.0} s old. The machine may have changed since."),
        ),
        (News::Live, Some(Err(e))) => (
            Role::Emergency,
            tr!("No contact with the machine"),
            e.clone(),
        ),
        (News::Live, Some(Ok(s))) => {
            let h = state::headline(s);
            let machine = snapshot.and_then(|s| s.machine.clone());
            (h.role, h.title, machine.unwrap_or_default())
        }
    };
    let show = |ui: &mut Ui, ink: Color32| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(title).font(text::title()).color(ink));
        if !detail.is_empty() {
            ui.add(Label::new(RichText::new(detail).font(text::small()).color(ink)).wrap());
        }
    };
    if role == Role::Emergency {
        design::alarm(ui, space::S, show);
    } else {
        design::marked(ui, role, space::S, show);
    }
}

fn card(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
    let p = design::palette(ui.ctx());
    Frame::new()
        .fill(p.surface)
        .stroke(egui::Stroke::new(1.0, p.line))
        .inner_margin(space::S)
        .corner_radius(6.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            body(ui);
        });
    ui.add_space(space::S);
}

fn row(ui: &mut Ui, name: RichText, value: RichText) {
    ui.horizontal(|ui| {
        ui.label(name);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(value);
        });
    });
}

fn values(ui: &mut Ui, s: &MachineStatus, program: Option<&Program>) {
    if let Some(name) = &s.program {
        card(ui, |ui| program_card(ui, name, s, program));
    }
    card(ui, |ui| {
        ui.label(muted(ui, tr!("Tool position (work, mm)")));
        for (axis, v) in &s.work_position {
            let name = if *axis == intuigui_protocol::Axis::X {
                "X Ø".to_string()
            } else {
                axis.letter().to_string()
            };
            let homed = s.homed.iter().any(|(a, h)| a == axis && *h);
            let name = if homed {
                name
            } else {
                tr!("{name}, not homed")
            };
            let value = format!("{:.3}", shown_position(*axis, *v));
            let ink = design::palette(ui.ctx()).ink_muted;
            row(
                ui,
                RichText::new(name).font(text::body()).color(ink),
                RichText::new(value).font(egui::FontId::new(36.0, text::readout().family)),
            );
        }
    });
    card(ui, |ui| {
        let spindle = s.spindles.first();
        let rpm = spindle.and_then(|sp| sp.actual_rpm);
        let turning = match spindle.map(|sp| sp.direction) {
            Some(SpindleDirection::Stopped) | None if rpm.unwrap_or(0.0).abs() < 1.0 => {
                tr!("stopped").into()
            }
            _ => rpm.map_or(tr!("turning").into(), |r| tr!("{:.0} rpm", r.abs())),
        };
        row(ui, muted(ui, tr!("Spindle")), RichText::new(turning));
        let tool = match s.tool {
            Some(t) if t > 0 => format!("T{t}"),
            _ => tr!("none").into(),
        };
        row(ui, muted(ui, tr!("Tool")), RichText::new(tool));
        row(
            ui,
            muted(ui, tr!("Feed")),
            RichText::new(format!("{:.0} %", s.feed_override_percent)),
        );
        if let Some(load) = spindle.and_then(|sp| sp.load_percent) {
            state::spindle_load(ui, load);
        }
    });
}

fn program_card(ui: &mut Ui, name: &str, s: &MachineStatus, program: Option<&Program>) {
    ui.add(Label::new(name).truncate());
    if s.program_state == ProgramState::Idle || s.mode != OperatingMode::Automatic {
        ui.label(muted(ui, tr!("Not running")));
        return;
    }
    let Some(p) = program
        .and_then(|p| p.plan.as_ref())
        .map(|p| p.at(s.program_line))
    else {
        ui.label(muted(ui, &tr!("Line {}", s.program_line)));
        return;
    };
    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), space::M), egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, 3.0, Role::Neutral.swatch(ui.ctx()).fill);
    #[allow(clippy::cast_possible_truncation)]
    let done = rect.width() * p.share.clamp(0.0, 1.0) as f32;
    ui.painter().rect_filled(
        egui::Rect::from_min_size(rect.min, vec2(done, rect.height())),
        3.0,
        Role::Normal.swatch(ui.ctx()).fill,
    );
    let words = tr!(
        "{:.0} %, {} left as planned, line {}",
        (p.share * 100.0).floor(),
        about(p.left_s),
        s.program_line
    );
    ui.label(muted(ui, &words));
}

fn toolpath(ui: &mut Ui, s: &MachineStatus, program: Option<&mut Program>) {
    match program {
        Some(p) => p.backplot.ui(ui, s.program_line),
        None => {
            let why = if s.program.is_some() {
                tr!("The toolpath shows when this program is open on the lathe's screen.")
            } else {
                tr!("No program is loaded.")
            };
            ui.label(muted(ui, why));
        }
    }
}

/// Room of the 3D machine on a phone, points: enough above and below it stays free to scroll
/// the page by, because a finger on the machine turns it.
const MACHINE_HEIGHT: f32 = 340.0;

fn in_height(ui: &mut Ui, height: f32, body: impl FnOnce(&mut Ui)) {
    let size = vec2(ui.available_width(), height);
    ui.allocate_ui(size, |ui| {
        ui.set_min_size(size);
        body(ui);
    });
}

fn machine_3d(ui: &mut Ui, now: &Machine3d, shapes: &mut Option<(u64, Result<Shapes, String>)>) {
    match shapes {
        Some((revision, Ok(s))) if *revision == now.revision => {
            machine3d::caption(ui, now);
            s.ui(ui, now);
        }
        Some((revision, Err(why))) if *revision == now.revision => {
            ui.label(muted(ui, &tr!("The 3D machine cannot be read: {why}")));
        }
        _ => {
            ui.label(muted(ui, tr!("Loading the 3D machine …")));
        }
    }
}

fn messages(ui: &mut Ui, snapshot: &Snapshot) {
    let started = snapshot.messages.first().map_or(0.0, |m| m.at_s);
    for m in &snapshot.messages {
        let (role, word) = match m.kind {
            MessageKind::Error => (Role::Emergency, tr!("Error")),
            MessageKind::Refused => (Role::Abnormal, tr!("Not done")),
            MessageKind::Message => (Role::Neutral, tr!("Message")),
        };
        let earlier = started - m.at_s;
        let when = if earlier >= 60.0 {
            tr!(", {:.0} min before the newest", earlier / 60.0)
        } else {
            String::new()
        };
        design::marked(ui, role, space::S, |ui, ink| {
            ui.set_width(ui.available_width());
            ui.label(muted(ui, &format!("{word}{when}")));
            ui.add(Label::new(RichText::new(&m.text).font(text::small()).color(ink)).wrap());
        });
        ui.add_space(space::S);
    }
}
