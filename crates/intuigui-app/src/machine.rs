//! The machine page, first prototype (roadmap phases U.2 and 3.1–3.2): what the machine
//! is doing, where the tool is, and the one obvious next step.
//!
//! It sees only the `Controller` trait and protocol types, so it runs unchanged on the
//! mock backend and on LinuxCNC. Words are plain language, not controller jargon
//! (roadmap, "Intuitive by design"); colours carry their IEC 60073 meaning only.

use egui::{Align, Button, Frame, Layout, RichText, Ui};
use intuigui_controller::Controller;
use intuigui_protocol::{
    Axis, Command, Event, HandWheel, Lid, MachineState, MachineStatus, OperatingMode, ProgramState,
    SpindleDirection, TopSpeed,
};
use intuigui_words::tr;

use crate::design::{self, Role, space, text};
use crate::layout;
use crate::log::Kind;
use crate::pad::{self, Clear, Keys, Side};
use intuigui_viewer::state::all_homed;
pub(crate) use intuigui_viewer::state::spindle_load;
pub use intuigui_viewer::state::{Headline, headline};

/// An action the operator can take now.
#[derive(Debug, Clone, PartialEq)]
pub struct Action {
    /// Button text.
    pub label: &'static str,
    /// Commands sent, in order.
    pub commands: Vec<Command>,
}

/// Opens the latch of the lid.
pub(crate) fn unlock_lid() -> Action {
    Action {
        label: tr!("Unlock lid"),
        commands: vec![Command::UnlockLid],
    }
}

/// The one obvious next step, if there is one.
pub fn next_step(s: &MachineStatus) -> Option<Action> {
    let a = |label, commands| Some(Action { label, commands });
    match s.lid {
        Some(Lid::TestNeeded | Lid::Fault) => return Some(unlock_lid()),
        // the hand at the lid comes first; the banner says so
        _ if !s.lid_shut() => return None,
        _ => {}
    }
    match (s.state, s.program_state) {
        (MachineState::EmergencyStop, _) => a(
            tr!("Reset emergency stop"),
            vec![Command::ResetEmergencyStop],
        ),
        (MachineState::Off, _) => a(tr!("Switch on"), vec![Command::PowerOn]),
        (MachineState::On, ProgramState::Running) => a(tr!("Pause"), vec![Command::Pause]),
        (MachineState::On, ProgramState::Paused) => a(tr!("Continue"), vec![Command::Resume]),
        (MachineState::On, ProgramState::Idle) if !all_homed(s) => a(
            tr!("Home all axes"),
            vec![Command::SetMode(OperatingMode::Manual), Command::HomeAll],
        ),
        (MachineState::On, ProgramState::Idle) => None,
    }
}

/// Whether nothing is left to do on the machine itself before a part can be made.
fn is_ready(s: &MachineStatus) -> bool {
    s.state == MachineState::On
        && s.program_state == ProgramState::Idle
        && all_homed(s)
        && s.lid_shut()
        && !s.by_hand()
}

/// Other actions that fit the state, less prominent than the next step.
pub fn other_actions(s: &MachineStatus) -> Vec<Action> {
    let mut actions = match (s.state, s.program_state) {
        (MachineState::On, ProgramState::Paused | ProgramState::Running) => vec![Action {
            label: tr!("Stop program"),
            commands: vec![Command::Abort],
        }],
        (MachineState::On, ProgramState::Idle) => vec![Action {
            label: tr!("Switch off"),
            commands: vec![Command::PowerOff],
        }],
        _ => Vec::new(),
    };
    if s.lid == Some(Lid::Locked) && s.program_state != ProgramState::Running {
        actions.push(unlock_lid());
    }
    actions
}

/// The operating mode in plain words.
pub fn mode_words(m: OperatingMode) -> &'static str {
    match m {
        OperatingMode::Manual => tr!("Manual"),
        OperatingMode::Automatic => tr!("Program"),
        OperatingMode::ManualDataInput => tr!("Commands"),
    }
}

/// Jog step choices, mm; `None` is continuous (press and hold).
pub const JOG_STEPS: [Option<f64>; 5] = [None, Some(1.0), Some(0.1), Some(0.01), Some(0.001)];
/// Jog speed choices, mm/s.
pub const JOG_SPEEDS: [f64; 3] = [1.0, 5.0, 20.0];
/// How many typed commands the history keeps.
pub const HISTORY: usize = 8;

/// How often the program page reads the controller's tool table.
const TOOL_TABLE_EVERY: std::time::Duration = std::time::Duration::from_secs(1);
/// The same for the tools page, where a touch-off has to show at once.
const TOOL_TABLE_EVERY_ON_TOOLS: std::time::Duration = std::time::Duration::from_millis(200);

/// What the operator may do now, and if not, why.
#[derive(Debug, Clone, PartialEq)]
pub struct Allowed {
    /// Jogging (the machine is on and nothing else moves).
    pub jog: Result<(), &'static str>,
    /// Typed commands and the spindle (also homed).
    pub commands: Result<(), &'static str>,
}

/// What is allowed in a state. LinuxCNC refuses jogging while a program runs and MDI
/// before homing (observed on the sim); the page says so before the operator tries.
pub fn allowed(s: &MachineStatus) -> Allowed {
    let jog = match (s.state, s.program_state) {
        (MachineState::On, ProgramState::Idle) => Ok(()),
        (MachineState::On, _) => Err(tr!("Not while a program runs.")),
        _ => Err(tr!("Switch the machine on first.")),
    };
    let jog = if s.lid_shut() {
        jog
    } else {
        Err(tr!("Shut the lid first."))
    };
    let ready = jog;
    let jog = match ready {
        Ok(()) if s.by_hand() => Err(tr!("Only the hand wheel moves the tool.")),
        r => r,
    };
    let commands = match ready {
        Err(e) => Err(e),
        Ok(()) if !all_homed(s) => Err(tr!("Home the machine first.")),
        Ok(()) => Ok(()),
    };
    Allowed { jog, commands }
}

/// The spindle's top speed in words, beside the speed field.
fn top_speed_words(top: &TopSpeed) -> String {
    if (top.forward - top.reverse).abs() < 0.5 {
        tr!("up to {:.0}", top.forward)
    } else {
        tr!("up to {:.0}, reverse {:.0}", top.forward, top.reverse)
    }
}

/// The command to send when a continuous-jog button changes from `was` held to `now`
/// held (press and hold: start on press, stop on release, so a stray touch cannot leave
/// the axis moving).
pub fn jog_hold(was: Option<(Axis, f64)>, now: Option<(Axis, f64)>) -> Vec<Command> {
    match (was, now) {
        (None, Some((axis, velocity))) => vec![Command::JogContinuous { axis, velocity }],
        (Some((a, _)), None) => vec![Command::JogStop(a)],
        (Some((a, _)), Some((b, v))) if a != b => vec![
            Command::JogStop(a),
            Command::JogContinuous {
                axis: b,
                velocity: v,
            },
        ],
        _ => Vec::new(),
    }
}

/// Width of a page tab, px: all of them and the demo's notice fit beside each other at 1280.
/// On a narrow screen the tabs share its width.
const TAB: f32 = 120.0;

/// The machine page and the controller it drives.
pub struct MachinePage {
    controller: Box<dyn Controller>,
    status: Result<MachineStatus, String>,
    log: crate::log::Log,
    // `web_time`: `std::time::Instant` panics in the browser.
    started: web_time::Instant,
    /// When the controller's tool table was last read for the program and tools pages.
    tools_read: Option<web_time::Instant>,
    jog_step: Option<f64>,
    jog_speed: f64,
    jog_held: Option<(Axis, f64)>,
    /// The tip open at the bottom right, if any.
    tip: Option<crate::tips::ScreenTip>,
    rpm: String,
    command: String,
    history: Vec<String>,
    view: View,
    /// Whether the status was asked for at least once.
    polled: bool,
    /// Whether typed commands and the lines of a program show.
    expert: bool,
    twin: crate::twin::Twin,
    /// Whether phones can watch the 3D twin while another page shows.
    watched: bool,
    program: crate::program::ProgramPage,
    cycles: crate::cycles::CyclesPage,
    tools: crate::tools::ToolsPage,
    stop: crate::stop::StopWatch,
    by_hand: crate::by_hand::ByHand,
    bar_pull: crate::stop::BarPull,
    /// The code for tools, zero points and settings.
    pub lock: crate::lock::Lock,
    /// A note at the end of the page tabs on every page, such as the browser demo's
    /// "not a machine" line.
    pub notice: Option<fn() -> &'static str>,
}

/// The page shown below the state banner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// Position, jog, spindle, typed commands.
    Machine,
    /// Open and run a program.
    Program,
    /// Make a program from a form.
    Cycles,
    /// The tool table, touch-off and the zero point.
    Tools,
    /// Every error and message, newest first.
    Messages,
    /// Read-only 3D model of the machine driven by the latest status.
    Twin,
    /// The screen's own settings; [`crate::IntuiGui`] draws them, because it keeps them.
    Settings,
}

impl MachinePage {
    /// A page for a controller.
    pub fn new(controller: Box<dyn Controller>) -> MachinePage {
        MachinePage {
            status: Err(tr!("not read yet").into()),
            log: crate::log::Log::default(),
            started: web_time::Instant::now(),
            tools_read: None,
            notice: None,
            jog_step: Some(1.0),
            jog_speed: 5.0,
            jog_held: None,
            tip: None,
            rpm: "800".into(),
            command: String::new(),
            history: Vec::new(),
            view: View::Machine,
            polled: false,
            expert: false,
            twin: crate::twin::Twin::of(controller.capabilities().machine.as_deref()),
            watched: false,
            program: crate::program::ProgramPage::new(None),
            cycles: crate::cycles::CyclesPage::default(),
            tools: crate::tools::ToolsPage::default(),
            stop: crate::stop::StopWatch::default(),
            by_hand: crate::by_hand::ByHand::default(),
            bar_pull: crate::stop::BarPull::default(),
            lock: crate::lock::Lock::default(),
            controller,
        }
    }

    /// The program page.
    pub fn program_page(&self) -> &crate::program::ProgramPage {
        &self.program
    }

    /// Where the program page lists programs from.
    pub fn set_program_dir(&mut self, dir: std::path::PathBuf) {
        // absolute, so that the controller finds the programs written there
        let dir = std::fs::canonicalize(&dir).unwrap_or(dir);
        self.tools.set_dir(dir.clone());
        self.cycles.set_dir(&dir);
        let last = self.program.take_last();
        self.program = crate::program::ProgramPage::new(Some(dir));
        self.program.set_last(last);
    }

    /// The file to open again on the program page, from before a restart.
    pub fn set_last_file(&mut self, file: Option<std::path::PathBuf>) {
        self.program.set_last(file);
    }

    /// Offers the programs on these USB sticks on the program page. Goes after
    /// [`set_program_dir`](Self::set_program_dir).
    pub fn set_sticks(&mut self, sticks: crate::stick::Sticks) {
        self.program.set_sticks(sticks);
    }

    /// Draws the machine in 3D from its own model in `folder` (a `linuxcnc-lathe-sim`
    /// checkout: `machines.json` names each machine's model), read in the background.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn set_model_folder(&mut self, folder: std::path::PathBuf) {
        self.twin.set_model_folder(folder);
    }

    /// The 3D twin for phones, as [`crate::phone`] sends it; `None` until it is ready.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn twin_to_phones(&mut self) -> Option<crate::phone::ToPhones> {
        self.twin.for_phones(self.status.as_ref().ok()?)
    }

    /// Keeps what the 3D twin needs up to date while phones can watch it.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn set_watched(&mut self, watched: bool) {
        self.watched = watched;
    }

    /// Whether the machine's own 3D model is still being read.
    pub fn reading_model(&self) -> bool {
        self.twin.reading()
    }

    /// The lathe has a profile scanner; without one the program page offers no scan.
    pub fn set_scanner(&mut self, scanner: crate::scan_cycle::Scanner) {
        self.program.set_scanner(scanner);
    }

    /// List programs held in memory on the program page, as the folder `dir` (see
    /// [`crate::program::ProgramPage::in_memory`]).
    pub fn set_programs_in_memory(
        &mut self,
        dir: std::path::PathBuf,
        programs: Vec<(std::path::PathBuf, String)>,
        hand_over: crate::program::HandOver,
    ) {
        self.program = crate::program::ProgramPage::in_memory(dir, programs, hand_over);
    }

    /// The page shown.
    pub fn view(&self) -> View {
        self.view
    }

    /// Whether the controller does not answer.
    pub(crate) fn lost(&self) -> bool {
        self.polled && self.status.is_err()
    }

    /// Whether typed commands and the lines of a program show.
    pub fn expert(&self) -> bool {
        self.expert
    }

    /// Shows typed commands and the lines of a program, or keeps them out of the way: whoever
    /// only wants a part needs neither (issue #222).
    pub fn set_expert(&mut self, expert: bool) {
        self.expert = expert;
    }

    /// The last status read.
    pub fn status(&self) -> Option<&MachineStatus> {
        self.status.as_ref().ok()
    }

    /// The machine's name, if its controller gives one.
    pub fn machine_name(&self) -> Option<&str> {
        self.controller.capabilities().machine.as_deref()
    }

    /// The controller, for tests that advance a mock's clock.
    pub fn controller_mut(&mut self) -> &mut dyn Controller {
        self.controller.as_mut()
    }

    /// Every error and message so far.
    pub fn log(&self) -> &crate::log::Log {
        &self.log
    }

    /// Typed commands sent so far, newest first.
    pub fn history(&self) -> &[String] {
        &self.history
    }

    /// Says something to the operator on the messages page.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn note(&mut self, text: &str) {
        let at = self.started.elapsed();
        self.log.push(at, crate::log::Kind::Message, text);
    }

    /// Offers the commands typed before the last restart, newest first.
    pub fn set_history(&mut self, mut commands: Vec<String>) {
        commands.truncate(HISTORY);
        self.history = commands;
    }

    /// Read status and events from the controller.
    pub fn poll(&mut self) {
        self.status = self.controller.status().map_err(|e| e.to_string());
        self.polled = true;
        self.program
            .set_capabilities(self.controller.capabilities());
        self.cycles
            .set_machine(self.controller.capabilities().machine.as_deref());
        if let Ok(s) = &self.status {
            self.program.observe(s);
            self.stop.observe(s);
        }
        // The program page compares the job's tools with the controller's table and the
        // tools page shows it; read it while one of them shows (a G10 L1 or an edited file
        // shows up).
        let every = if self.view == View::Tools {
            TOOL_TABLE_EVERY_ON_TOOLS
        } else {
            TOOL_TABLE_EVERY
        };
        let wanted = matches!(
            self.view,
            View::Program | View::Cycles | View::Tools | View::Twin
        );
        if (wanted || self.watched) && self.tools_read.is_none_or(|t| t.elapsed() >= every) {
            self.tools_read = Some(web_time::Instant::now());
            let table = self.controller.tool_table().map_err(|e| e.to_string());
            self.twin
                .set_tool_table(table.as_deref().unwrap_or_default());
            self.program.set_tool_table(table.clone());
            if let Ok(t) = &table {
                self.cycles.set_tool_table(t);
            }
            self.tools.set_tool_table(table);
        }
        if let Ok(events) = self.controller.events() {
            let at = self.started.elapsed();
            for e in events {
                match e {
                    Event::Error(m) => self.log.push(at, Kind::Error, m),
                    Event::Message(m) => self.log.push(at, Kind::Message, m),
                }
            }
        }
    }

    pub(crate) fn send_all(&mut self, label: &str, commands: &[Command]) {
        for c in commands {
            let refused = (self.program.refuses(c))
                .or(self.bar_pull.refuses(c))
                .or(self.lock.refuses(c));
            if let Some(why) = refused {
                let text = format!("{label}: {why}.");
                self.log.push(self.started.elapsed(), Kind::Refused, text);
                break;
            }
            let sent = self.controller.command(c);
            if sent.is_ok() {
                self.stop.sent(c);
            }
            if let Err(e) = sent {
                self.log.push(
                    self.started.elapsed(),
                    Kind::Refused,
                    format!("{label}: {e}"),
                );
                break;
            }
        }
        self.poll();
    }

    /// Runs a program of the screen's own.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn run_made(&mut self, label: &str, file: &str, text: &str) -> Result<(), String> {
        let name = self.program.make(file, text)?;
        let run = vec![Command::OpenProgram(name), Command::Run { from_line: None }];
        let commands = self.in_mode(OperatingMode::Automatic, run);
        self.send_all(label, &commands);
        Ok(())
    }

    /// Commands that put the controller in `mode` first, when it is not there yet (the
    /// operator never picks a mode; the page does, from what was pressed).
    fn in_mode(&self, mode: OperatingMode, then: Vec<Command>) -> Vec<Command> {
        let now = self.status().map(|s| s.mode);
        let mut v = Vec::new();
        if now != Some(mode) {
            v.push(Command::SetMode(mode));
        }
        v.extend(then);
        v
    }

    /// Send a typed command (and keep it in the history).
    pub fn run_command(&mut self, block: &str) {
        let block = block.trim().to_string();
        // a typed block can write any offset
        if block.is_empty() || self.lock.is_locked() {
            return;
        }
        let cmds = self.in_mode(
            OperatingMode::ManualDataInput,
            vec![Command::ManualDataInput(block.clone())],
        );
        self.send_all(tr!("Command"), &cmds);
        self.history.retain(|h| *h != block);
        self.history.insert(0, block);
        self.history.truncate(HISTORY);
    }

    /// Draw the page (polls first).
    pub fn ui(&mut self, ui: &mut Ui) {
        self.poll();
        self.lock.begin(ui.ctx());
        let status = match &self.status {
            Ok(s) => s.clone(),
            Err(e) => {
                let e = e.clone();
                banner(
                    ui,
                    &Headline {
                        role: Role::Emergency,
                        title: tr!("No connection"),
                        detail: tr!("IntuiGUI cannot reach the controller."),
                    },
                    None,
                    &self.controller.capabilities().controller.clone(),
                );
                ui.label(RichText::new(e).font(text::small()));
                ui.add_space(space::M);
                self.log.ui(ui);
                return;
            }
        };
        let caps = self.controller.capabilities().controller.clone();
        let asks = self
            .program
            .running(&status)
            .and_then(|p| self.stop.asks(&status, p));
        let led = self.bar_pull.step(asks.as_deref(), &status);
        let asks = led.or_else(|| asks.map(crate::stop::in_words));
        self.program.set_stuck(self.bar_pull.is_pushed());
        let asks = asks.or_else(|| {
            is_ready(&status)
                .then(|| self.program.next_words(&status))
                .flatten()
        });
        banner(
            ui,
            &headline(&status),
            asks.as_deref(),
            &format!("{} · {caps}", mode_words(status.mode)),
        );
        ui.add_space(space::S);
        let mut beside = true;
        ui.horizontal(|ui| {
            let gaps = 6.0 * ui.spacing().item_spacing.x;
            let tab = TAB.min((ui.available_width() - gaps - design::TOUCH_MIN) / 6.0);
            ui.spacing_mut().button_padding.x = 4.0;
            for (v, label) in [
                (View::Machine, tr!("Machine")),
                (View::Program, tr!("Program")),
                (View::Cycles, tr!("Cycles")),
                (View::Tools, tr!("Tools")),
                (View::Messages, tr!("Messages")),
                (View::Twin, tr!("3D twin")),
            ] {
                let r =
                    ui.add(
                        Button::new(RichText::new(label).font(text::body()).color(
                            if self.view == v {
                                design::selected(ui.ctx()).text
                            } else {
                                design::unselected(ui.ctx()).text
                            },
                        ))
                        .fill(if self.view == v {
                            design::selected(ui.ctx()).fill
                        } else {
                            design::unselected(ui.ctx()).fill
                        })
                        .min_size(egui::vec2(tab, design::TOUCH_MIN)),
                    );
                if r.clicked() {
                    self.view = v;
                }
            }
            if settings_tab(ui, self.view == View::Settings).clicked() {
                self.view = View::Settings;
            }
            let unseen = self.log.unseen_errors();
            if unseen > 0 && self.view != View::Messages {
                let s = Role::Emergency.swatch(ui.ctx());
                Frame::new()
                    .fill(s.fill)
                    .inner_margin(space::S)
                    .corner_radius(4.0)
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(match unseen {
                                1 => tr!("1 new error").to_string(),
                                n => tr!("{n} new errors"),
                            })
                            .color(s.text),
                        );
                    });
            }
            if let Some(n) = self.notice.map(|n| n()) {
                // Beside the tabs where it fits; never over them.
                beside = notice_width(ui, n) + ui.spacing().item_spacing.x <= ui.available_width();
                if beside {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        notice(ui, n);
                    });
                }
            }
        });
        if let Some(n) = self.notice.filter(|_| !beside).map(|n| n()) {
            ui.add_space(space::S);
            notice(ui, n);
        }
        ui.add_space(space::S);
        let allow = allowed(&status);
        let mut out: Vec<(String, Vec<Command>)> = Vec::new();
        self.by_hand.follow(&status, &mut out);
        if self.view == View::Messages {
            self.log.ui(ui);
        } else if self.view == View::Twin {
            self.twin.show(ui, &status);
        } else if self.view == View::Program {
            let mode = self.in_mode(OperatingMode::Automatic, Vec::new());
            self.program.ui(ui, &status, mode, self.expert, &mut out);
        } else if self.view == View::Cycles {
            let idle = status.program_state == ProgramState::Idle;
            if let Some(files) = self.cycles.ui(ui, idle)
                && self.program.take_files("intuigui-cycles", &files)
            {
                self.view = View::Program;
            }
        } else if self.view == View::Tools {
            let mode = self.in_mode(OperatingMode::ManualDataInput, Vec::new());
            let locked = tr!("Tools and zero points are locked.");
            let why_not = (self.lock.is_locked().then_some(locked)).or(allow.commands.err());
            self.tools.ui(ui, &status, why_not, mode, &mut out);
        } else if self.view != View::Settings {
            // In a window too short for the three columns (a 1280 × 720 panel), the page
            // scrolls, so every control stays reachable (issue #50). Jog buttons take
            // drags themselves, so a held jog never scrolls the page under the finger.
            egui::ScrollArea::vertical()
                .id_salt("machine view")
                .auto_shrink([false, false])
                .show(ui, |ui| match status.wheel.as_ref().filter(|w| w.on) {
                    Some(w) => self.by_hand_view(ui, &status, w, &allow, &mut out),
                    None => self.machine_view(ui, &status, &allow, &mut out),
                });
        }
        // a tip belongs to the machine view's settings; another page closes it
        if self.view == View::Machine {
            let (step, speed) = (self.jog_step, self.jog_speed);
            crate::tips::show(ui.ctx(), &mut self.tip, |t| match t {
                crate::tips::ScreenTip::JogStep => crate::tips::jog_step(step, speed),
            });
        } else {
            self.tip = None;
        }
        for (label, cmds) in out {
            self.send_all(&label, &cmds);
        }
        self.lock.ui(ui.ctx());
    }

    /// The machine view's three columns: position and jog; next step, spindle and
    /// overrides; typed commands and machine values.
    fn machine_view(
        &mut self,
        ui: &mut Ui,
        status: &MachineStatus,
        allow: &Allowed,
        out: &mut Vec<(String, Vec<Command>)>,
    ) {
        // room on the right for the scroll bar, which floats over the content
        let bar = ui.spacing().scroll.allocated_width().max(space::S);
        let mut area = ui.available_rect_before_wrap();
        let whole = area;
        area.max.x -= bar;
        let upright = layout::upright(ui.ctx());
        let mut cols: Vec<Ui> = Vec::new();
        let places = if upright {
            // the row of jog steps needs the wider one
            layout::columns(area, [0.52, 0.48]).to_vec()
        } else {
            layout::columns(area, [0.36, 0.32, 0.32]).to_vec()
        };
        for (i, rect) in places.into_iter().enumerate() {
            cols.push(layout::part(ui, ("column", i), rect));
        }
        {
            // Left: where the tool is, and moving it.
            positions(&mut cols[0], status);
            cols[0].add_space(space::M);
            let held = self.jog_panel(&mut cols[0], allow, out);
            let hold = jog_hold(self.jog_held, held);
            if !hold.is_empty() {
                let mut cmds = Vec::new();
                if held.is_some() && self.jog_held.is_none() {
                    cmds = self.in_mode(OperatingMode::Manual, Vec::new());
                }
                cmds.extend(hold);
                out.push((tr!("Jog").into(), cmds));
            }
            self.jog_held = held;

            // Middle: the next step, the spindle, coolant and overrides.
            let page = &mut *ui;
            let ui = &mut cols[1];
            // from a pushed bar stop only Stop program leads on
            let on = |a: &Action| {
                let refused = |c| self.bar_pull.refuses(c).is_some();
                !a.commands.iter().any(refused)
            };
            if let Some(a) = next_step(status).filter(on) {
                let r = motion_button(ui, a.label, Role::Mandatory);
                if a.commands == [Command::Pause] {
                    pad::keep_clear(ui.ctx(), r.rect, Clear::Stops);
                }
                if r.clicked() {
                    out.push((a.label.into(), a.commands));
                }
                ui.add_space(space::S);
            }
            if is_ready(status) {
                let label = match self.program.selected_program() {
                    Some(_) => tr!("Go to the program"),
                    None => tr!("Choose a part"),
                };
                if motion_button(ui, label, Role::Mandatory).clicked() {
                    self.view = View::Program;
                }
                ui.add_space(space::S);
            }
            for a in other_actions(status) {
                let r = plain_button(ui, a.label, true);
                if a.commands == [Command::Abort] {
                    pad::keep_clear(ui.ctx(), r.rect, Clear::Stops);
                }
                if r.clicked() {
                    out.push((a.label.into(), a.commands));
                }
            }
            if status.wheel.is_some()
                && plain_button(ui, tr!("Manual machining"), allow.commands.is_ok()).clicked()
            {
                out.push((tr!("Manual machining").into(), crate::by_hand::start()));
            }
            if status.lid == Some(Lid::WaitsForStandstill) {
                ui.label(
                    RichText::new(tr!("The lid opens as soon as the chuck stands."))
                        .color(design::palette(ui.ctx()).ink_muted),
                );
            }
            ui.add_space(space::M);
            self.spindle_panel(ui, status, allow, out);

            // Right: the overrides, first so that they never move or leave the screen, standing warnings about the machine's setup (not its state, so not in
            // the banner), typed commands and messages. The warnings sit here so that the
            // jog buttons on the left stay where they are.
            if upright {
                // under the other two, over the full width
                let under = cols.iter().map(|c| c.min_rect().bottom());
                let mut rect = area;
                rect.min.y = under.fold(area.top(), f32::max) + space::M;
                rect.max.y = rect.max.y.max(rect.min.y);
                cols.push(layout::part(page, ("column", 2), rect));
            }
            overrides(&mut cols[2], status, out);
            cols[2].add_space(space::M);
            for w in self.controller.warnings() {
                let ui = &mut cols[2];
                design::marked(ui, Role::Abnormal, space::S, |ui, ink| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(w).font(text::small()).color(ink));
                });
                ui.add_space(space::M);
            }
            if self.expert {
                self.command_panel(&mut cols[2], allow);
                cols[2].add_space(space::M);
            }
            machine_values(&mut cols[2], status);
            if !self.log.entries().is_empty() {
                let ui = &mut cols[2];
                ui.add_space(space::L);
                ui.label(
                    RichText::new(tr!("Latest messages"))
                        .font(text::small())
                        .color(design::palette(ui.ctx()).ink_muted),
                );
                self.log.latest_ui(ui, 3);
            }
        }
        let bottom = cols
            .iter()
            .map(|c| c.min_rect().bottom())
            .fold(whole.top(), f32::max);
        ui.allocate_rect(
            egui::Rect::from_min_max(whole.min, egui::pos2(whole.right(), bottom)),
            egui::Sense::hover(),
        );
    }

    /// Manual machining: a digital readout with what the hand wheel needs.
    fn by_hand_view(
        &mut self,
        ui: &mut Ui,
        status: &MachineStatus,
        wheel: &HandWheel,
        allow: &Allowed,
        out: &mut Vec<(String, Vec<Command>)>,
    ) {
        let bar = ui.spacing().scroll.allocated_width().max(space::S);
        let whole = ui.available_rect_before_wrap();
        let mut area = whole;
        area.max.x -= bar;
        let upright = layout::upright(ui.ctx());
        let mut parts = Vec::new();
        if upright {
            parts.push(layout::part(ui, ("by hand", 0), area));
            self.by_hand.readout(&mut parts[0], status, wheel, out);
            area.min.y = parts[0].min_rect().bottom() + space::S;
            area.max.y = area.max.y.max(area.min.y);
            for (i, r) in layout::columns(area, [0.5, 0.5]).into_iter().enumerate() {
                parts.push(layout::part(ui, ("by hand", i + 1), r));
            }
            self.by_hand.setup(&mut parts[1], status, wheel, out);
        } else {
            for (i, r) in layout::columns(area, [0.415, 0.30, 0.285])
                .into_iter()
                .enumerate()
            {
                parts.push(layout::part(ui, ("by hand", i), r));
            }
            self.by_hand.readout(&mut parts[0], status, wheel, out);
            self.by_hand.setup(&mut parts[1], status, wheel, out);
        }
        let side = &mut parts[2];
        for a in next_step(status).into_iter().chain(other_actions(status)) {
            // stops and the lid stay at hand; the rest waits until manual machining ends
            if (status.lid != Some(Lid::Locked) || a.commands == [Command::UnlockLid])
                && plain_button(side, a.label, true).clicked()
            {
                out.push((a.label.into(), a.commands));
            }
        }
        self.spindle_panel(side, status, allow, out);
        side.add_space(space::S);
        self.by_hand.safety(side, wheel, out);
        if !self.log.entries().is_empty() {
            side.add_space(space::S);
            self.log.latest_ui(side, 2);
        }
        let bottom = parts.iter().map(|c| c.min_rect().bottom());
        let bottom = bottom.fold(whole.top(), f32::max);
        ui.allocate_rect(
            egui::Rect::from_min_max(whole.min, egui::pos2(whole.right(), bottom)),
            egui::Sense::hover(),
        );
    }

    /// Step and speed choices and the four jog buttons, laid out as the axes lie on a
    /// lathe seen from the operator's side (ISO 841: Z+ towards the tailstock, to the
    /// right; X+ away from the axis, up). Returns the continuous jog held now.
    fn jog_panel(
        &mut self,
        ui: &mut Ui,
        allow: &Allowed,
        out: &mut Vec<(String, Vec<Command>)>,
    ) -> Option<(Axis, f64)> {
        let title = match allow.jog {
            Ok(()) => tr!("Move the tool (X is radial: Ø changes by twice the step)").to_string(),
            Err(why) => tr!("Move the tool: {why}"),
        };
        card(ui, &title, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().button_padding = egui::vec2(4.0, space::S);
                for step in JOG_STEPS {
                    let label = match step {
                        None => tr!("Hold").to_string(),
                        Some(s) => format!("{s}"),
                    };
                    if choice(ui, &label, self.jog_step == step).clicked() {
                        self.jog_step = step;
                    }
                }
                ui.label(RichText::new("mm").color(design::palette(ui.ctx()).ink_muted));
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().button_padding = egui::vec2(4.0, space::S);
                for v in JOG_SPEEDS {
                    if choice(ui, &format!("{v}"), self.jog_speed == v).clicked() {
                        self.jog_speed = v;
                    }
                }
                ui.label(RichText::new("mm/s").color(design::palette(ui.ctx()).ink_muted));
                // on the shorter row: the row of steps fills the upright panel's column
                crate::tips::button(ui, &mut self.tip, crate::tips::ScreenTip::JogStep);
            });

            let enabled = allow.jog.is_ok();
            // after a typed command or a touch-off the controller is still in that mode
            let to_manual = self.in_mode(OperatingMode::Manual, Vec::new());
            let mut held = None;
            let w = (ui.available_width() - 2.0 * space::S) / 3.0;
            let gap = ui.spacing().item_spacing.y;
            let mut jog_button = |ui: &mut Ui, label: &str, axis: Axis, sign: f64, height: f32| {
                // takes drags too: a finger that slides while holding a jog does not
                // scroll the page (issue #50)
                let b = Button::new(RichText::new(label).font(text::title()))
                    .fill(Role::Neutral.swatch(ui.ctx()).fill)
                    .min_size(egui::vec2(w, height))
                    .sense(egui::Sense::click_and_drag());
                let r = ui.add_enabled(enabled, b);
                match self.jog_step {
                    None if r.is_pointer_button_down_on() => {
                        held = Some((axis, sign * self.jog_speed));
                    }
                    Some(step) if r.clicked() => {
                        let mut commands = to_manual.clone();
                        commands.push(Command::JogIncrement {
                            axis,
                            velocity: self.jog_speed,
                            distance: sign * step,
                        });
                        out.push((tr!("Jog {label}"), commands));
                    }
                    _ => {}
                }
            };
            // X+ over X-, between Z- and Z+: two rows, so that all four are on the screen
            // without scrolling (issue #219)
            let one = design::TOUCH_MOTION;
            let both = 2.0 * one + gap;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = space::S;
                jog_button(ui, "Z-", Axis::Z, -1.0, both);
                ui.allocate_ui_with_layout(
                    egui::vec2(w, both),
                    Layout::top_down(Align::Center),
                    |ui| {
                        jog_button(ui, "X+", Axis::X, 1.0, one);
                        jog_button(ui, "X-", Axis::X, -1.0, one);
                    },
                );
                jog_button(ui, "Z+", Axis::Z, 1.0, both);
            });
            held
        })
    }

    /// Spindle speed and direction, sent as ISO 6983 words (`S`, `M3`/`M4`/`M5`).
    fn spindle_panel(
        &mut self,
        ui: &mut Ui,
        status: &MachineStatus,
        allow: &Allowed,
        out: &mut Vec<(String, Vec<Command>)>,
    ) {
        let top = self.controller.capabilities().top_speed;
        let rpm: Option<f64> = self.rpm.trim().parse().ok().filter(|r: &f64| *r >= 0.0);
        let below = |limit: fn(&TopSpeed) -> f64| {
            rpm.is_some_and(|r| top.as_ref().is_none_or(|t| r <= limit(t)))
        };
        let (forward, reverse) = (below(|t| t.forward), below(|t| t.reverse));
        let title = match (allow.commands, &top) {
            (Err(why), _) => tr!("Spindle: {why}"),
            (Ok(()), Some(top)) if rpm.is_some() && !(forward && reverse) => {
                tr!("Spindle: it turns only {} rpm.", top_speed_words(top))
            }
            (Ok(()), _) => tr!("Spindle").to_string(),
        };
        card(ui, &title, |ui| {
            // the top speed goes under the field where it has no room beside it
            ui.horizontal_wrapped(|ui| {
                let l = ui
                    .label(RichText::new(tr!("Speed")).color(design::palette(ui.ctx()).ink_muted));
                // over the typed commands, clear of Stop
                pad::field(
                    ui,
                    tr!("Speed"),
                    &mut self.rpm,
                    100.0,
                    Keys::Number,
                    Side::Right,
                )
                .labelled_by(l.id);
                ui.label(tr!("rpm"));
                if let Some(top) = &top {
                    let words = RichText::new(top_speed_words(top))
                        .color(design::palette(ui.ctx()).ink_muted);
                    ui.add(egui::Label::new(words).extend());
                }
            });
            let enabled = allow.commands.is_ok();
            let turning = status
                .spindles
                .first()
                .is_some_and(|s| s.direction != SpindleDirection::Stopped);
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 2.0 * space::S) / 3.0;
                ui.spacing_mut().button_padding.x = 4.0;
                for (label, word, ok) in [
                    (tr!("Forward"), "M3", forward),
                    (tr!("Reverse"), "M4", reverse),
                    (tr!("Stop"), "M5", turning),
                ] {
                    let b = Button::new(RichText::new(label))
                        .min_size(egui::vec2(w, design::TOUCH_MIN));
                    let r = ui.add_enabled(enabled && ok, b);
                    if word == "M5" {
                        pad::keep_clear(ui.ctx(), r.rect, Clear::Stops);
                    }
                    if r.clicked() {
                        let block = match (word, rpm) {
                            ("M5", _) => "M5".to_string(),
                            (_, Some(r)) => format!("S{r} {word}"),
                            _ => continue,
                        };
                        let cmds = self.in_mode(
                            OperatingMode::ManualDataInput,
                            vec![Command::ManualDataInput(block)],
                        );
                        out.push((tr!("Spindle {label}"), cmds));
                    }
                }
            });
            if let Some(load) = status.spindles.first().and_then(|s| s.load_percent) {
                spindle_load(ui, load);
            }
            ui.horizontal(|ui| {
                let flood = status.flood;
                let b = Button::new(if flood {
                    tr!("Coolant off")
                } else {
                    tr!("Coolant on")
                })
                .min_size(egui::vec2(ui.available_width(), design::TOUCH_MIN));
                if ui.add_enabled(allow.commands.is_ok(), b).clicked() {
                    out.push((tr!("Coolant").into(), vec![Command::Flood(!flood)]));
                }
            });
        });
    }

    fn command_panel(&mut self, ui: &mut Ui, allow: &Allowed) {
        let title = match allow.commands {
            Ok(()) => tr!("Type a command (G-code)").to_string(),
            Err(why) => tr!("Type a command: {why}"),
        };
        card(ui, &title, |ui| {
            let wide = ui.available_width();
            if crate::lock::gate(ui, wide) {
                return;
            }
            let enabled = allow.commands.is_ok();
            let title_id = ui.label(tr!("Command")).id;
            let r = ui
                .add_enabled(enabled, |ui: &mut Ui| {
                    let width = ui.available_width();
                    let keys = Keys::Command;
                    pad::field(
                        ui,
                        tr!("Command"),
                        &mut self.command,
                        width,
                        keys,
                        Side::Left,
                    )
                })
                .labelled_by(title_id);
            let entered = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let run = Button::new(RichText::new(tr!("Run command")).font(text::body()))
                .min_size(egui::vec2(ui.available_width(), design::TOUCH_MIN));
            if (ui.add_enabled(enabled, run).clicked() || entered) && enabled {
                let c = std::mem::take(&mut self.command);
                self.run_command(&c);
            }
            if !self.history.is_empty() {
                ui.label(
                    RichText::new(tr!("Earlier (tap to run again)"))
                        .font(text::small())
                        .color(design::palette(ui.ctx()).ink_muted),
                );
                let mut again = None;
                for h in &self.history {
                    let b = Button::new(RichText::new(h).font(text::body()))
                        .min_size(egui::vec2(ui.available_width(), design::TOUCH_MIN));
                    if ui.add_enabled(enabled, b).clicked() {
                        again = Some(h.clone());
                    }
                }
                if let Some(h) = again {
                    self.run_command(&h);
                }
            }
        });
    }
}

/// The tab of the screen's settings: a gear wheel, as wide as a finger. (Not checked against
/// ISO 7000 or IEC 60417, see issue #208.)
fn settings_tab(ui: &mut Ui, open: bool) -> egui::Response {
    let look = if open {
        design::selected(ui.ctx())
    } else {
        design::unselected(ui.ctx())
    };
    let size = egui::Vec2::splat(design::TOUCH_MIN);
    let r = ui.add(Button::new("").fill(look.fill).min_size(size));
    let (c, stroke) = (r.rect.center(), egui::Stroke::new(3.5, look.text));
    ui.painter().circle_stroke(c, 7.0, stroke);
    for tooth in 0..8u8 {
        let to = egui::Vec2::angled(f32::from(tooth) * std::f32::consts::FRAC_PI_4);
        ui.painter()
            .line_segment([c + to * 8.0, c + to * 12.0], stroke);
    }
    r.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::Button,
            true,
            open,
            tr!("Settings of this screen"),
        )
    });
    r
}

/// Feed and spindle override sliders (percent).
fn overrides(ui: &mut Ui, s: &MachineStatus, out: &mut Vec<(String, Vec<Command>)>) {
    card(ui, tr!("Overrides"), |ui| {
        let mut feed = s.feed_override_percent;
        ui.spacing_mut().slider_width = (ui.available_width() - 200.0).max(80.0);
        let r = ui.add(
            egui::Slider::new(&mut feed, 0.0..=120.0)
                .step_by(5.0)
                .suffix(" %")
                .text(tr!("Feed")),
        );
        if r.changed() {
            out.push((
                tr!("Feed override").into(),
                vec![Command::SetFeedOverride(feed)],
            ));
        }
        let mut sp = s
            .spindles
            .first()
            .map(|s| s.override_percent)
            .unwrap_or(100.0);
        let r = ui.add(
            egui::Slider::new(&mut sp, 50.0..=120.0)
                .step_by(5.0)
                .suffix(" %")
                .text(tr!("Spindle")),
        );
        if r.changed() {
            out.push((
                tr!("Spindle override").into(),
                vec![Command::SetSpindleOverride {
                    spindle: 0,
                    percent: sp,
                }],
            ));
        }
    });
}

pub(crate) fn card<R>(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .fill(design::palette(ui.ctx()).surface)
        .stroke(egui::Stroke::new(1.0, design::palette(ui.ctx()).line))
        .inner_margin(space::M)
        .corner_radius(6.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(title)
                    .font(text::small())
                    .color(design::palette(ui.ctx()).ink_muted),
            );
            body(ui)
        })
        .inner
}

fn motion_button(ui: &mut Ui, label: &str, role: Role) -> egui::Response {
    let (s, stroke) = design::button_look(ui.ctx(), role);
    let b = Button::new(RichText::new(label).color(s.text).font(text::body()))
        .fill(s.fill)
        .stroke(stroke)
        .min_size(egui::vec2(ui.available_width(), design::TOUCH_MOTION));
    ui.add(b)
}

pub(crate) fn plain_button(ui: &mut Ui, label: &str, enabled: bool) -> egui::Response {
    let b = Button::new(RichText::new(label).font(text::body()))
        .fill(design::palette(ui.ctx()).surface)
        .min_size(egui::vec2(ui.available_width(), design::TOUCH_MIN));
    ui.add_enabled(enabled, b)
}

pub(crate) fn choice(ui: &mut Ui, label: &str, selected: bool) -> egui::Response {
    let s = if selected {
        design::selected(ui.ctx())
    } else {
        design::unselected(ui.ctx())
    };
    let (fill, color) = (s.fill, s.text);
    ui.add(
        Button::new(RichText::new(label).color(color))
            .fill(fill)
            .min_size(egui::vec2(design::TOUCH_MIN, design::TOUCH_MIN)),
    )
}

/// The always-visible machine state.
/// In IntuiCAM's quiet style: a page-coloured bar with the state's IEC 60073 colour
/// as a stripe on the left; only an emergency fills the whole bar red.
/// The state bar. `asks` is what the program asks for where it stopped, in place of the
/// headline's own sentence.
fn banner(ui: &mut Ui, h: &Headline, asks: Option<&str>, right: &str) {
    let show = |ui: &mut Ui, ink: egui::Color32| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new(h.title).font(text::title()).color(ink));
            ui.add_space(space::M);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(right).font(text::small()).color(ink));
                ui.add_space(space::M);
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let t = RichText::new(asks.unwrap_or(h.detail)).color(ink);
                    ui.add(egui::Label::new(t).wrap());
                });
            });
        });
    };
    let shown = if h.role == Role::Emergency {
        design::alarm(ui, space::M, show)
    } else {
        design::marked(ui, h.role, space::M, show)
    };
    pad::keep_clear(ui.ctx(), shown.response.rect, Clear::Shows);
}

/// Tool position in work coordinates; X as a diameter (ISO 841 axes; lathe G-code X is a
/// diameter, LinuxCNC "Lathe user information", G7).
fn positions(ui: &mut Ui, s: &MachineStatus) {
    let shown = Frame::new()
        .fill(design::palette(ui.ctx()).surface)
        .stroke(egui::Stroke::new(1.0, design::palette(ui.ctx()).line))
        .inner_margin(space::M)
        .corner_radius(6.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(tr!("Tool position (work, mm)"))
                    .font(text::small())
                    .color(design::palette(ui.ctx()).ink_muted),
            );
            for (axis, v) in &s.work_position {
                let (name, value) = match axis {
                    Axis::X => ("X Ø", v * 2.0),
                    a => (axis_name(*a), *v),
                };
                let homed = s.homed.iter().any(|(a, h)| a == axis && *h);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(name)
                            .font(text::title())
                            .color(design::palette(ui.ctx()).ink_muted),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(format!("{value:9.3}")).font(text::readout()));
                        if !homed {
                            // warning text, as IntuiCAM writes its warnings
                            ui.label(
                                RichText::new(tr!("not homed"))
                                    .font(text::small())
                                    .color(intuicam_theme::current(ui.ctx()).ui.warning.c()),
                            );
                        }
                    });
                });
            }
        });
    pad::keep_clear(ui.ctx(), shown.response.rect, Clear::Shows);
}

fn axis_name(a: Axis) -> &'static str {
    match a {
        Axis::X => "X",
        Axis::Y => "Y",
        Axis::Z => "Z",
        Axis::A => "A",
        Axis::B => "B",
        Axis::C => "C",
        Axis::U => "U",
        Axis::V => "V",
        Axis::W => "W",
    }
}

fn machine_values(ui: &mut Ui, s: &MachineStatus) {
    let row = |ui: &mut Ui, k: &str, v: String| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(k).color(design::palette(ui.ctx()).ink_muted));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(v);
            });
        });
    };
    let spindle = s.spindles.first();
    let turning = match spindle.map(|sp| sp.direction) {
        Some(SpindleDirection::Clockwise) => tr!("turning (M3)"),
        Some(SpindleDirection::CounterClockwise) => tr!("turning (M4)"),
        // Still turning down after M5 (the sim's spindle has a ramp).
        _ if spindle
            .and_then(|sp| sp.actual_rpm)
            .is_some_and(|r| r.abs() >= 1.0) =>
        {
            tr!("stopping")
        }
        _ => tr!("stopped"),
    };
    let rpm = spindle
        .and_then(|sp| sp.actual_rpm)
        .map(|r| tr!(", {r:.0} rpm"))
        .unwrap_or_default();
    row(ui, tr!("Spindle"), format!("{turning}{rpm}"));
    row(
        ui,
        tr!("Tool"),
        match s.tool {
            Some(t) if t > 0 => format!("T{t}"),
            _ => tr!("none").to_string(),
        },
    );
    if let Some(p) = &s.program {
        let name = p.rsplit('/').next().unwrap_or(p);
        row(ui, tr!("Program"), tr!("{name}, line {}", s.program_line));
    }
}

/// Width of [`notice`] with `text` on one line.
fn notice_width(ui: &Ui, text: &str) -> f32 {
    let text =
        ui.painter()
            .layout_no_wrap(text.to_string(), text::small(), egui::Color32::PLACEHOLDER);
    text.size().x + 2.0 * space::S
}

/// A notice: information, so the neutral role of IEC 60073 (unverified clause), not a
/// warning colour.
fn notice(ui: &mut Ui, text: &str) {
    let sw = Role::Neutral.swatch(ui.ctx());
    Frame::new()
        .fill(sw.fill)
        .corner_radius(4.0)
        .inner_margin(space::S)
        .show(ui, |ui| {
            ui.label(RichText::new(text).font(text::small()).color(sw.text));
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use intuigui_backend_mock::{MockConfig, MockLathe};

    fn status_after(cmds: &[Command]) -> MachineStatus {
        let mut m = MockLathe::with_manual_clock(MockConfig::modulathe_v2());
        for c in cmds {
            let _ = m.command(c);
        }
        m.advance(std::time::Duration::from_secs(1));
        m.status().unwrap_or_else(|e| panic!("{e}"))
    }

    // Reference: the start-up sequence LinuxCNC enforces and the conformance recording
    // shows (E-stop reset, then drives on, then homing); the mock reproduces it. The next
    // step offered must be the one LinuxCNC accepts next.
    #[test]
    fn next_step_follows_the_start_up_sequence() {
        let s = status_after(&[]);
        assert_eq!(
            next_step(&s).map(|a| a.commands),
            Some(vec![Command::ResetEmergencyStop])
        );
        let s = status_after(&[Command::ResetEmergencyStop]);
        assert_eq!(
            next_step(&s).map(|a| a.commands),
            Some(vec![Command::PowerOn])
        );
        let s = status_after(&[Command::ResetEmergencyStop, Command::PowerOn]);
        let home = next_step(&s).map(|a| a.commands).unwrap_or_default();
        assert_eq!(home.last(), Some(&Command::HomeAll));
        let s = status_after(&[
            Command::ResetEmergencyStop,
            Command::PowerOn,
            Command::HomeAll,
        ]);
        assert_eq!(next_step(&s), None);
        assert_eq!(headline(&s).title, "Ready");
    }

    // Reference: IEC 60073 meanings (clause unverified): emergency stop red, not homed
    // and paused yellow (abnormal), ready green.
    #[test]
    fn headline_colours_keep_their_meaning() {
        assert_eq!(headline(&status_after(&[])).role, Role::Emergency);
        let s = status_after(&[Command::ResetEmergencyStop, Command::PowerOn]);
        assert_eq!(headline(&s).role, Role::Abnormal);
        let s = status_after(&[
            Command::ResetEmergencyStop,
            Command::PowerOn,
            Command::HomeAll,
        ]);
        assert_eq!(headline(&s).role, Role::Normal);
    }

    // Reference: in single block LinuxCNC reads paused (`stat.paused`) also while the
    // stepped line moves (observed, issue #39); IEC 60073 (clause unverified): a
    // machine doing what it was told is normal (green), a held one abnormal (yellow).
    #[test]
    fn a_moving_single_step_is_not_shown_as_held() {
        let mut s = status_after(&[
            Command::ResetEmergencyStop,
            Command::PowerOn,
            Command::HomeAll,
        ]);
        s.program_state = ProgramState::Paused;
        s.velocity = Some(0.0);
        assert_eq!(
            (headline(&s).title, headline(&s).role),
            ("Paused", Role::Abnormal)
        );
        s.velocity = Some(2.0);
        assert_eq!(
            (headline(&s).title, headline(&s).role),
            ("Running one line", Role::Normal)
        );
    }
}
