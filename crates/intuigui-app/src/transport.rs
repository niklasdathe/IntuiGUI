//! The red bar that locks both slides of the Intui lathe while it travels (issue #181).
//!
//! The lathe is shipped with it between chuck and turret. A motor that starts against it
//! pushes the slides, the chuck and the bar into each other, so on the first start this page
//! stands in place of all others until somebody says that the bar is out. The same page leads
//! through putting it in again.
//!
//! What to do and where the lathe is parked is IntuiLATHE's (`mechanics/design/README.md`,
//! "Transport lock of the slides" and "Unpacking"; `mechanics/design/transport.py`), checked
//! there on the model of the lathe with the lathe's own tools. Nothing has been built.

use std::time::{Duration, Instant};

use egui::{Button, RichText, TextureHandle, Ui, Vec2};
use intuicam_tooling::MachineProfile;
use intuigui_protocol::{Axis, Command, Lid, MachineState, MachineStatus, ProgramState};
use intuigui_words::tr;

use crate::design::{self, Role, space, text};
use crate::machine::MachinePage;

/// The turret's station that holds the bar.
const STATION: u32 = 8;

/// Where the bore of that station stands on the spindle axis (machine X, radius, mm).
const X: f64 = -32.0;

/// The jaws' face, machine Z.
const JAWS: f64 = intuicam_nc::MachineKinematics::INTUI_LATHE_SIM.jaw_face_z_mm;

/// How far the tool plane stands in front of the jaws (mm).
const AHEAD: f64 = 40.0;

/// Where the bar goes into the disc (mm in front of the jaws). It is 120 mm long and comes from
/// the chuck's side, and the disc's face stands 8 mm behind the tool plane, so at [`AHEAD`]
/// there is no room for it. The longest tool that fits (90 mm) passes in front of the chuck
/// here too.
const LOADS: f64 = 150.0;

/// How long LinuxCNC may take to start the program.
const STARTS_WITHIN: Duration = Duration::from_secs(5);

/// How near the slides have to come (mm).
const THERE: f64 = 0.05;

/// The lathe with the bar in it: IntuiLATHE's `mechanics/design/photo_transport.png`.
const PICTURE: &[u8] = include_bytes!("../assets/transport_bar.png");

#[derive(Default)]
enum Step {
    /// The pages of the machine are shown.
    #[default]
    Closed,
    /// Before the slides go to the parking place, with why they did not get there.
    Prepare(Option<String>),
    /// On the way to a place in front of the jaws (mm).
    Moving { to: f64, since: Instant, ran: bool },
    /// They stand where the bar goes into the disc, with why they did not get further.
    Load(Option<String>),
    /// The bar stands in the open chuck.
    Clamp,
}

/// Where taking out and putting in the bar stands.
#[derive(Default)]
pub(crate) struct Transport {
    step: Step,
    picture: Option<TextureHandle>,
}

fn lathe() -> MachineProfile {
    MachineProfile::intui_lathe()
}

/// Whether the machine is the lathe that travels with this bar.
pub(crate) fn has_bar(page: &MachinePage) -> bool {
    page.machine_name() == Some(lathe().name.as_str())
}

/// To where the bar goes in: the turret goes out, turns to `tool` and crosses to the spindle
/// axis well in front of the chuck.
fn go_and_load(lathe: &MachineProfile, tool: u32) -> String {
    let out = lathe.travel.and_then(|t| t.x_limits).map_or(0.0, |x| x.max);
    format!(
        "%\n(INTUIGUI PLACE FOR THE TRANSPORT BAR)\nG7 G18 G21 G40 G49 G80 G90 G94\nM05\nM09\n\
         G00 G53 X{}\nG00 G53 Z{}\nT{tool} M06\nG00 G53 X{}\nM02\n%\n",
        2.0 * out,
        JAWS + LOADS,
        2.0 * X,
    )
}

/// From there to the parking place, slowly: the bar goes into the open chuck.
fn park() -> String {
    format!(
        "%\n(INTUIGUI PARK FOR TRANSPORT)\nG7 G18 G21 G40 G49 G80 G90 G94\nM05\nM09\n\
         G01 G53 Z{} F300\nM02\n%\n",
        JAWS + AHEAD,
    )
}

fn stands(s: &MachineStatus, ahead: f64) -> bool {
    (at(s, Axis::X) - X).abs() < THERE && (at(s, Axis::Z) - JAWS - ahead).abs() < THERE
}

/// Why the slides must not move now.
fn why_not(status: Option<&MachineStatus>) -> Option<&'static str> {
    let Some(s) = status else {
        return Some(tr!("IntuiGUI cannot reach the controller."));
    };
    if s.state != MachineState::On || !s.homed.iter().all(|(_, h)| *h) {
        Some(tr!("Switch the machine on and home it first."))
    } else if s.program_state != ProgramState::Idle {
        Some(tr!("Wait until the running program has ended."))
    } else if s.lid.is_some_and(|l| l != Lid::Locked) {
        Some(tr!("The lid is not shut."))
    } else {
        None
    }
}

fn at(s: &MachineStatus, axis: Axis) -> f64 {
    let found = s.machine_position.iter().find(|(a, _)| *a == axis);
    found.map_or(f64::NAN, |(_, v)| *v)
}

fn wide(ui: &mut Ui, label: &str, role: Role, enabled: bool) -> bool {
    let (s, stroke) = design::button_look(ui.ctx(), role);
    let b = Button::new(RichText::new(label).font(text::body()).color(s.text))
        .fill(s.fill)
        .stroke(stroke)
        .min_size(Vec2::new(ui.available_width(), design::TOUCH_MOTION));
    ui.add_enabled(enabled, b).clicked()
}

fn note(ui: &mut Ui, role: Role, words: &str) {
    design::marked(ui, role, space::S, |ui, ink| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(words).color(ink));
    });
}

fn numbered(ui: &mut Ui, steps: &[&str]) {
    for (i, s) in steps.iter().enumerate() {
        ui.horizontal_top(|ui| {
            ui.label(format!("{}.", i + 1));
            ui.vertical(|ui| ui.label(*s));
        });
    }
}

impl Transport {
    /// Whether this page is shown; `first`: nobody has said yet that the bar is out.
    pub(crate) fn asks(&self, first: bool, page: &MachinePage) -> bool {
        self.is_open() || (first && has_bar(page))
    }

    pub(crate) fn is_open(&self) -> bool {
        !matches!(self.step, Step::Closed)
    }

    /// Opens the way to put the bar in.
    pub(crate) fn pack(&mut self) {
        self.step = Step::Prepare(None);
    }

    /// Draws the page. Returns whether the bar is out, once that is said.
    pub(crate) fn ui(&mut self, ui: &mut Ui, page: &mut MachinePage) -> Option<bool> {
        page.poll();
        let picture = self.picture.get_or_insert_with(|| {
            let image = image::load_from_memory(PICTURE)
                .map(|i| i.to_rgba8())
                .unwrap_or_default();
            let size = [image.width() as usize, image.height() as usize];
            let image = egui::ColorImage::from_rgba_unmultiplied(size, &image);
            let how = egui::TextureOptions::LINEAR;
            ui.ctx().load_texture("transport bar", image, how)
        });
        let picture = egui::Image::new(&*picture);
        let room = ui.available_size();
        let upright = room.y > room.x;
        let mut said = None;
        if upright {
            ui.add(picture.max_width(room.x));
            ui.add_space(space::M);
            said = self.words(ui, page);
        } else {
            ui.horizontal_top(|ui| {
                ui.add(picture.max_width(room.x * 0.48));
                ui.add_space(space::M);
                ui.vertical(|ui| said = self.words(ui, page));
            });
        }
        said
    }

    fn words(&mut self, ui: &mut Ui, page: &mut MachinePage) -> Option<bool> {
        ui.spacing_mut().item_spacing.y = space::S;
        let status = page.status().cloned();
        match self.step {
            Step::Closed => take_out(ui, page, status.as_ref()).then_some(true),
            Step::Prepare(_) => {
                self.prepare(ui, page, status.as_ref());
                None
            }
            Step::Moving { .. } => {
                self.moving(ui, page, status.as_ref());
                None
            }
            Step::Load(_) => {
                self.load(ui, page, status.as_ref());
                None
            }
            Step::Clamp => {
                let done = clamp(ui, page, status.as_ref())?;
                self.step = Step::Closed;
                if done {
                    page.send_all(tr!("Transport"), &[Command::PowerOff]);
                }
                done.then_some(false)
            }
        }
    }

    /// Runs `text`, which ends `to` mm in front of the jaws.
    fn go(&mut self, page: &mut MachinePage, to: f64, text: &str) {
        self.step = match page.run_made(tr!("Transport"), "transport-bar.ngc", text) {
            Ok(()) => Step::Moving {
                to,
                since: Instant::now(),
                ran: false,
            },
            Err(e) => Step::Prepare(Some(e)),
        };
    }

    fn prepare(&mut self, ui: &mut Ui, page: &mut MachinePage, status: Option<&MachineStatus>) {
        ui.label(RichText::new(tr!("Pack the lathe for transport")).heading());
        ui.label(tr!(
            "The red bar goes through station {STATION} of the turret into the chuck and locks \
             both slides. The turret goes to the place for it by itself."
        ));
        numbered(
            ui,
            &[
                tr!("Take the work out of the chuck."),
                &tr!("Take the tool and its sleeve out of station {STATION}."),
                tr!("Push the tailstock to its end, away from the chuck."),
                tr!("Shut the lid."),
            ],
        );
        let table = page.controller_mut().tool_table().unwrap_or_default();
        let tool = table.iter().find(|t| t.pocket == Some(STATION));
        let why_not = why_not(status).map(String::from).or_else(|| {
            tool.is_none().then(|| {
                tr!(
                    "The tool table has no tool in station {STATION}, so the turret cannot be \
                     turned to it."
                )
            })
        });
        if let Step::Prepare(Some(e)) = &self.step {
            note(ui, Role::Abnormal, e);
        }
        if let Some(w) = &why_not {
            note(ui, Role::Abnormal, w);
        }
        ui.add_space(space::S);
        if wide(
            ui,
            tr!("Go to the place for the bar"),
            Role::Mandatory,
            why_not.is_none(),
        ) && let Some(tool) = tool
        {
            self.go(page, LOADS, &go_and_load(&lathe(), tool.number));
        }
        if wide(ui, tr!("Back to the machine"), Role::Neutral, true) {
            self.step = Step::Closed;
        }
    }

    /// With station 8 on the spindle axis: the bar goes into the disc, then into the chuck.
    fn load(&mut self, ui: &mut Ui, page: &mut MachinePage, status: Option<&MachineStatus>) {
        ui.label(RichText::new(tr!("Put the red bar in")).heading());
        numbered(
            ui,
            &[
                tr!("Open the lid."),
                &tr!(
                    "Push the bar from the chuck's side into station {STATION}, until it is \
                     level with the back of the disc."
                ),
                tr!("Tighten the two set screws of the station."),
                tr!("Open the chuck wide enough for the bar. Take the key out."),
                tr!("Shut the lid."),
            ],
        );
        if let Step::Load(Some(e)) = &self.step {
            note(ui, Role::Abnormal, e);
        }
        lid(ui, page, status);
        let why_not = why_not(status);
        if let Some(w) = why_not {
            note(ui, Role::Abnormal, w);
        }
        ui.add_space(space::S);
        let label = tr!("Move the bar into the chuck");
        if wide(ui, label, Role::Mandatory, why_not.is_none()) {
            self.go(page, AHEAD, &park());
        }
        if wide(ui, tr!("Back to the machine"), Role::Neutral, true) {
            self.step = Step::Closed;
        }
    }

    fn moving(&mut self, ui: &mut Ui, page: &mut MachinePage, status: Option<&MachineStatus>) {
        ui.label(RichText::new(tr!("The slides move")).heading());
        ui.label(tr!("Watch it. Stop ends the way there."));
        ui.add_space(space::S);
        if wide(ui, tr!("Stop program"), Role::Neutral, true) {
            page.send_all(tr!("Stop program"), &[Command::Abort]);
        }
        let Step::Moving { to, since, ran } = &mut self.step else {
            return;
        };
        let Some(s) = status else { return };
        let runs = s.program_state != ProgramState::Idle;
        *ran |= runs;
        if runs || (!*ran && since.elapsed() < STARTS_WITHIN) {
            return;
        }
        let late = || {
            Some(
                tr!(
                    "The turret has not got there. If the machine said why, it stands on the \
                     Messages page."
                )
                .into(),
            )
        };
        let loading = (*to - LOADS).abs() < THERE;
        self.step = match (stands(s, *to), loading) {
            (true, true) => Step::Load(None),
            (true, false) => Step::Clamp,
            // the bar stands in the disc already
            (false, false) => Step::Load(late()),
            (false, true) => Step::Prepare(late()),
        };
    }
}

/// Opens the lid where that takes the machine's leave.
fn lid(ui: &mut Ui, page: &mut MachinePage, status: Option<&MachineStatus>) {
    if status.is_some_and(|s| s.lid == Some(Lid::Locked) && s.at_rest()) {
        let a = crate::machine::unlock_lid();
        if wide(ui, a.label, Role::Neutral, true) {
            page.send_all(a.label, &a.commands);
        }
    }
}

/// Before the first start. Returns whether the bar is out.
fn take_out(ui: &mut Ui, page: &mut MachinePage, status: Option<&MachineStatus>) -> bool {
    ui.label(RichText::new(tr!("Is the red transport bar out?")).heading());
    ui.label(tr!(
        "The lathe travels with a red bar between chuck and turret that locks both slides. The \
         motors must not start against it."
    ));
    numbered(
        ui,
        &[
            tr!("Open the lid."),
            tr!("Open the chuck with its key."),
            tr!("Push the slide slowly to the right by hand, until the bar is out of the chuck."),
            tr!("Loosen the two set screws of station {STATION} and pull the bar out to the left.")
                .as_str(),
            tr!("Take the chuck key out and shut the lid. Keep the bar for the next move."),
        ],
    );
    if status.is_some_and(|s| s.state == MachineState::On) {
        note(
            ui,
            Role::Abnormal,
            tr!("The machine is switched on. Switch it off before you reach in."),
        );
        if wide(ui, tr!("Switch off"), Role::Neutral, true) {
            page.send_all(tr!("Switch off"), &[Command::PowerOff]);
        }
    }
    lid(ui, page, status);
    ui.add_space(space::S);
    wide(ui, tr!("The bar is out"), Role::Mandatory, true)
}

/// With the bar in the open chuck. Returns `true` when it is clamped, `false` to go back.
fn clamp(ui: &mut Ui, page: &mut MachinePage, status: Option<&MachineStatus>) -> Option<bool> {
    ui.label(RichText::new(tr!("Close the chuck on the bar")).heading());
    numbered(
        ui,
        &[
            tr!("Open the lid."),
            tr!("Close the chuck on it and take the key out."),
            tr!("Shut the lid."),
        ],
    );
    lid(ui, page, status);
    ui.add_space(space::S);
    if wide(
        ui,
        tr!("The bar is in, switch the machine off"),
        Role::Mandatory,
        true,
    ) {
        return Some(true);
    }
    wide(ui, tr!("Back to the machine"), Role::Neutral, true).then_some(false)
}
