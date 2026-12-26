//! Manual machining with the hand wheel: the machine page becomes a digital readout (issue
//! #196). Large positions that can be zeroed anywhere, what the wheel moves and by how much,
//! and in plain words what holds it.
//!
//! The limits are the controller's ([`intuigui_protocol::HandWheel`]); this page only shows and
//! sets them. Zeroing here changes the display alone, never a work offset. X reads as a
//! diameter, as everywhere on a lathe screen (ISO 841 axes, `G7`). What a readout offers
//! (work zero, own zero, preset) follows common practice; no standard
//! for readout screens was found.

use std::time::Duration;

use egui::{Align, Button, Frame, Layout, RichText, Ui};
use intuigui_protocol::{
    Axis, BarMaterial, BarState, Command, HandWheel, MachineStatus, OperatingMode, ProgramState,
    SpindleDirection, Stock, TailstockPlace, WheelHold, WheelSetting,
};
use intuigui_words::tr;

use crate::design::{self, Role, space, text};
use crate::machine::{card, choice, plain_button};
use crate::pad::{self, Clear, Keys, Side};

/// What the display changes by per click, mm.
const STEPS: [f64; 3] = [0.001, 0.01, 0.1];

/// How long the machine must have been idle before the page puts it back into manual mode after
/// a typed command (spindle, tool change).
const SETTLED: Duration = Duration::from_millis(500);

/// Commands with the words the messages name them by.
pub type Out = Vec<(String, Vec<Command>)>;

/// The page's own state: display zeros and what is being typed.
pub struct ByHand {
    /// The own zero counts, not the work's.
    own: bool,
    /// Own zero of X (as a diameter) and Z in the work's coordinates.
    zero: [f64; 2],
    preset: [String; 2],
    diameter: String,
    length: String,
    material: BarMaterial,
    tail: String,
    quill: String,
    tool: String,
    /// The fields hold what the controller has.
    filled: bool,
    /// The operator is asked whether safe mode shall really go off.
    asks: bool,
    /// What the page says about safe mode has just changed: scroll to it.
    bring: bool,
    idle_since: Option<web_time::Instant>,
}

impl Default for ByHand {
    fn default() -> Self {
        ByHand {
            own: false,
            zero: [0.0; 2],
            preset: Default::default(),
            diameter: String::new(),
            length: String::new(),
            material: BarMaterial::Steel,
            tail: String::new(),
            quill: String::new(),
            tool: String::new(),
            filled: false,
            asks: false,
            bring: false,
            idle_since: None,
        }
    }
}

/// What holds the wheel, in one sentence that says what to do.
pub fn hold_words(h: WheelHold) -> String {
    match h {
        WheelHold::NotReady => tr!("Not ready: switch on, home, shut the lid.").into(),
        WheelHold::NoBar => tr!("Enter the bar first.").into(),
        WheelHold::ToolUnknown => {
            tr!("This tool's shape or offset is not known. Measure it on the page Tools.").into()
        }
        WheelHold::EndOfTravel => tr!("End of the travel.").into(),
        WheelHold::Chuck => tr!("Stop: the chuck is next.").into(),
        WheelHold::Tailstock => tr!("Stop: the tailstock is next.").into(),
        WheelHold::NeighbourTool => tr!("Stop: the tool beside this one would touch.").into(),
        WheelHold::SpindleStopped => {
            tr!("The spindle does not turn forward. Start it to cut.").into()
        }
        WheelHold::TooDeep(mm) => tr!("Too deep: at most {mm:.1} mm in one cut."),
        WheelHold::TooFast(rpm) => {
            tr!("The spindle is too fast for this tool: at most {rpm:.0} rpm.")
        }
        WheelHold::Holder => tr!("Stop: the holder or the turret would touch the bar.").into(),
        WheelHold::CannotCut => tr!("This tool cannot cut in this direction.").into(),
        WheelHold::BarTooLong(mm) => {
            tr!("The bar stands out too far: at most {mm:.0} mm, or use the tailstock.")
        }
        WheelHold::Overload(percent) => {
            tr!("The spindle motor is over {percent:.0} %. Back out and cut less.")
        }
        WheelHold::FeedLimited(mm) => {
            tr!("Turning faster than it can cut: the feed is held at {mm:.3} mm per turn.")
        }
        WheelHold::Centre => tr!("Stop: this is the centre of the bar.").into(),
        WheelHold::TooHeavy => {
            tr!("Too heavy a cut for the motor or the bar. Cut less deep.").into()
        }
    }
}

fn material_words(m: BarMaterial) -> &'static str {
    match m {
        BarMaterial::Steel => tr!("Steel"),
        BarMaterial::Stainless => tr!("Stainless steel"),
        BarMaterial::Aluminium => tr!("Aluminium"),
        BarMaterial::Brass => tr!("Brass"),
        BarMaterial::Plastic => tr!("Plastic"),
    }
}

fn number(s: &str) -> Option<f64> {
    let v: f64 = s.trim().replace(',', ".").parse().ok()?;
    v.is_finite().then_some(v)
}

fn set(label: &str, setting: WheelSetting) -> (String, Vec<Command>) {
    (label.to_string(), vec![Command::SetWheel(setting)])
}

/// Starts manual machining.
pub fn start() -> Vec<Command> {
    vec![
        Command::SetMode(OperatingMode::Manual),
        Command::SetWheel(WheelSetting::On(true)),
    ]
}

impl ByHand {
    /// Work position as the readout shows it without own zero: X as a diameter.
    fn at(s: &MachineStatus, axis: Axis) -> Option<f64> {
        let (_, v) = s.work_position.iter().find(|(a, _)| *a == axis)?;
        Some(if axis == Axis::X { v * 2.0 } else { *v })
    }

    /// What has to be sent without the operator asking: back to manual mode once a spindle
    /// command or tool change is through, or the wheel would stay dead.
    pub fn follow(&mut self, s: &MachineStatus, out: &mut Out) {
        let waits = s.by_hand()
            && s.mode != OperatingMode::Manual
            && s.program_state == ProgramState::Idle
            && s.velocity.unwrap_or(0.0) == 0.0;
        if !waits {
            self.idle_since = None;
        } else if self
            .idle_since
            .get_or_insert_with(web_time::Instant::now)
            .elapsed()
            >= SETTLED
        {
            self.idle_since = None;
            out.push((
                tr!("Manual machining").into(),
                vec![Command::SetMode(OperatingMode::Manual)],
            ));
        }
        if !s.by_hand() {
            (self.filled, self.asks) = (false, false);
        }
    }

    /// What holds the wheel, positions, step and cut.
    pub fn readout(&mut self, ui: &mut Ui, s: &MachineStatus, w: &HandWheel, out: &mut Out) {
        // first, and always two lines high: it has to be seen, and the numbers must not jump
        let (role, words) = match (w.held, w.axis) {
            (Some(h), _) => (Role::Abnormal, hold_words(h)),
            (None, None) => (
                Role::Neutral,
                tr!("The switch beside the wheel is off. Turn it to X or Z.").to_string(),
            ),
            (None, Some(Axis::X)) => (Role::Normal, tr!("The wheel moves X.").to_string()),
            (None, Some(_)) => (Role::Normal, tr!("The wheel moves Z.").to_string()),
        };
        let shown = design::marked(ui, role, space::S, |ui, ink| {
            ui.set_width(ui.available_width());
            ui.set_min_height(2.0 * ui.fonts_mut(|f| f.row_height(&text::title())));
            ui.label(RichText::new(words).font(text::title()).color(ink));
        });
        pad::keep_clear(ui.ctx(), shown.response.rect, Clear::Shows);
        ui.add_space(space::S);
        for (i, axis) in [Axis::X, Axis::Z].into_iter().enumerate() {
            self.axis(ui, s, w, i, axis);
            ui.add_space(space::S);
        }
        let muted = design::palette(ui.ctx()).ink_muted;
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr!("One click")).color(muted));
            for step in STEPS {
                let now = (w.step - step).abs() < step / 10.0;
                if choice(ui, &format!("{step}"), now).clicked() {
                    out.push(set(tr!("Step"), WheelSetting::Step(step)));
                }
            }
            ui.label(RichText::new("mm").color(muted));
        });
        ui.horizontal_wrapped(|ui| {
            for (own, label) in [(false, tr!("Work zero")), (true, tr!("Own zero"))] {
                if choice(ui, label, self.own == own).clicked() {
                    self.own = own;
                }
            }
            let rpm = s.spindles.first().and_then(|p| p.actual_rpm);
            let rpm = rpm.unwrap_or(0.0).abs();
            let feed = match w.feed_per_turn {
                Some(f) => tr!("feed up to {f:.3} mm per turn"),
                None => tr!("not cutting").to_string(),
            };
            let cut = RichText::new(tr!("{rpm:.0} rpm, {feed}")).font(text::small());
            ui.label(cut.color(muted));
        });
    }

    fn axis(&mut self, ui: &mut Ui, s: &MachineStatus, w: &HandWheel, i: usize, axis: Axis) {
        let Some(at) = Self::at(s, axis) else { return };
        let name = if axis == Axis::X { "X Ø" } else { "Z" };
        let picked = w.axis == Some(axis);
        let p = design::palette(ui.ctx());
        let edge = if picked {
            egui::Stroke::new(3.0, design::selected(ui.ctx()).fill)
        } else {
            egui::Stroke::new(1.0, p.line)
        };
        let shown = Frame::new()
            .fill(p.surface)
            .stroke(edge)
            .inner_margin(egui::vec2(space::M, space::S))
            .corner_radius(6.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let ink = if picked { p.ink } else { p.ink_muted };
                    ui.label(RichText::new(name).font(text::readout()).color(ink));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let shown = at - if self.own { self.zero[i] } else { 0.0 };
                        // no "-0.000"
                        let shown = if shown.abs() < 0.0005 { 0.0 } else { shown };
                        let size = (ui.available_width() / 5.2).clamp(40.0, 56.0);
                        ui.label(
                            RichText::new(format!("{shown:.3}"))
                                .font(egui::FontId::new(size, text::readout().family)),
                        );
                    });
                });
                ui.horizontal(|ui| {
                    let letter = if axis == Axis::X { "X" } else { "Z" };
                    if ui
                        .add(
                            Button::new(tr!("Zero {letter}"))
                                .min_size(egui::vec2(96.0, design::TOUCH_MIN)),
                        )
                        .clicked()
                    {
                        (self.own, self.zero[i]) = (true, at);
                    }
                    ui.add_space(space::M);
                    let title = tr!("{letter} shall read");
                    let l = ui.label(RichText::new(title.as_str()).color(p.ink_muted));
                    pad::field(
                        ui,
                        &title,
                        &mut self.preset[i],
                        100.0,
                        Keys::Signed,
                        Side::Right,
                    )
                    .labelled_by(l.id);
                    let value = number(&self.preset[i]);
                    let b = Button::new(tr!("Set {letter}"))
                        .min_size(egui::vec2(96.0, design::TOUCH_MIN));
                    if ui.add_enabled(value.is_some(), b).clicked()
                        && let Some(v) = value
                    {
                        (self.own, self.zero[i]) = (true, at - v);
                        self.preset[i].clear();
                    }
                });
            });
        pad::keep_clear(ui.ctx(), shown.response.rect, Clear::Shows);
    }

    /// Tool, bar and tailstock.
    pub fn setup(&mut self, ui: &mut Ui, s: &MachineStatus, w: &HandWheel, out: &mut Out) {
        if !self.filled {
            self.filled = true;
            // 0: no bar was entered yet
            let d = w.stock.diameter;
            self.diameter = if d > 0.0 {
                d.to_string()
            } else {
                String::new()
            };
            self.length = w.stock.length.to_string();
            self.material = w.stock.material;
            self.tail = w.tailstock.position.to_string();
            self.quill = w.tailstock.quill.to_string();
        }
        let field = |ui: &mut Ui, name: &str, value: &mut String| {
            let l = ui.label(RichText::new(name).color(design::palette(ui.ctx()).ink_muted));
            pad::field(ui, name, value, 64.0, Keys::Number, Side::Left).labelled_by(l.id);
        };
        let title = match s.tool {
            Some(n) => tr!("Tool: T{n} is in place"),
            None => tr!("Tool: none").into(),
        };
        card(ui, &title, |ui| {
            ui.horizontal_wrapped(|ui| {
                field(ui, tr!("Tool number"), &mut self.tool);
                let n: Option<u32> = self.tool.trim().parse().ok().filter(|n| *n > 0);
                let still = s
                    .spindles
                    .first()
                    .is_none_or(|p| p.direction == SpindleDirection::Stopped);
                let b =
                    Button::new(tr!("Change tool")).min_size(egui::vec2(120.0, design::TOUCH_MIN));
                if ui.add_enabled(n.is_some() && still, b).clicked()
                    && let Some(n) = n
                {
                    out.push((
                        tr!("Change tool").into(),
                        vec![
                            Command::SetMode(OperatingMode::ManualDataInput),
                            Command::ManualDataInput(format!("T{n} M6 G43")),
                        ],
                    ));
                }
                if !still {
                    ui.label(RichText::new(tr!("Stop the spindle first.")).font(text::small()));
                }
            });
        });
        ui.add_space(space::S);
        let title = match w.bar {
            BarState::Known => tr!("Bar: Ø{} × {} mm", w.stock.diameter, w.stock.length),
            BarState::Unknown => tr!("Bar: measure it and enter it").into(),
            BarState::Doubtful => tr!("Bar: the lid was open. Is it still the same one?").into(),
        };
        card(ui, &title, |ui| {
            ui.horizontal_wrapped(|ui| {
                field(ui, "Ø", &mut self.diameter);
                field(ui, tr!("Sticks out"), &mut self.length);
            });
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().button_padding.x = 6.0;
                for m in BarMaterial::ALL {
                    if choice(ui, material_words(m), self.material == m).clicked() {
                        self.material = m;
                    }
                }
            });
            let stock = number(&self.diameter)
                .zip(number(&self.length))
                .filter(|(d, l)| *d > 0.0 && *l > 0.0)
                .map(|(diameter, length)| Stock {
                    diameter,
                    length,
                    material: self.material,
                });
            if w.bar == BarState::Doubtful
                && plain_button(ui, tr!("Same bar as before"), true).clicked()
            {
                out.push(set(tr!("Bar"), WheelSetting::SameBar));
            }
            if plain_button(ui, tr!("New bar, not turned yet"), stock.is_some()).clicked()
                && let Some(b) = stock
            {
                out.push(set(tr!("Bar"), WheelSetting::NewBar(b)));
            }
        });
        ui.add_space(space::S);
        let t = w.tailstock;
        let title = tr!("Tailstock: at {} mm, quill {} mm out", t.position, t.quill);
        card(ui, &title, |ui| {
            ui.horizontal_wrapped(|ui| {
                field(ui, tr!("On its scale"), &mut self.tail);
                field(ui, tr!("Quill out"), &mut self.quill);
                let place = number(&self.tail).zip(number(&self.quill));
                let b = Button::new(tr!("Moved")).min_size(egui::vec2(72.0, design::TOUCH_MIN));
                if ui.add_enabled(place.is_some(), b).clicked()
                    && let Some((position, quill)) = place
                {
                    out.push(set(
                        tr!("Tailstock"),
                        WheelSetting::Tailstock(TailstockPlace {
                            position,
                            quill,
                            ..t
                        }),
                    ));
                }
                if choice(ui, tr!("Centre in the bar"), t.centred).clicked() {
                    let place = TailstockPlace {
                        centred: !t.centred,
                        ..t
                    };
                    out.push(set(tr!("Tailstock"), WheelSetting::Tailstock(place)));
                }
            });
        });
    }

    /// Safe mode, and the way out of manual machining.
    pub fn safety(&mut self, ui: &mut Ui, w: &HandWheel, out: &mut Out) {
        if plain_button(ui, tr!("End manual machining"), true).clicked() {
            out.push(set(tr!("Manual machining"), WheelSetting::On(false)));
        }
        ui.add_space(space::S);
        if !w.safe {
            design::marked(ui, Role::Abnormal, space::M, |ui, ink| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(tr!(
                        "Safe mode is off. Only the ends of the travel stop the tool."
                    ))
                    .color(ink),
                );
            });
            let on = plain_button(ui, tr!("Safe mode on"), true);
            if std::mem::take(&mut self.bring) {
                on.scroll_to_me(None);
            }
            if on.clicked() {
                self.asks = false;
                out.push(set(tr!("Safe mode"), WheelSetting::Safe(true)));
            }
        } else if self.asks {
            design::marked(ui, Role::Abnormal, space::M, |ui, ink| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(tr!(
                        "Without safe mode the tool can run into chuck, tailstock and bar. Switch it off?"
                    ))
                    .color(ink),
                );
            });
            if plain_button(ui, tr!("Keep safe mode"), true).clicked() {
                self.asks = false;
            }
            let off = plain_button(ui, tr!("Switch safe mode off"), true);
            if std::mem::take(&mut self.bring) {
                off.scroll_to_me(None);
            }
            if off.clicked() {
                (self.asks, self.bring) = (false, true);
                out.push(set(tr!("Safe mode"), WheelSetting::Safe(false)));
            }
        } else if plain_button(ui, tr!("Safe mode is on"), true).clicked() {
            (self.asks, self.bring) = (true, true);
        }
        ui.add_space(space::S);
    }
}
