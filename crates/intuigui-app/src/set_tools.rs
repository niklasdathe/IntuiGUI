//! Setting all tools with light cuts on a scrap bar (issue #116), the third task of the
//! tools page beside touching off and typing values.
//!
//! IntuiCAM plans the cuts and calculates the offsets ([`intuicam_project::tool_setting`]);
//! this page walks the operator through it: choose, cut, measure, look, store. A cut is
//! measured by IntuiSCAN (its file in the program folder) or typed from a caliper or
//! micrometer. No offset is stored before the operator has seen it and pressed the button.
//!
//! It sees only the protocol: [`Command::OpenProgram`], [`Command::Run`],
//! [`Command::Abort`] and [`Command::SetTool`].

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use egui::{RichText, Ui};
use intuicam_geom::Zr;
use intuicam_project::scan::MeasuredProfile;
use intuicam_project::tool_setting::{
    HandReading, Mark, MarkKind, Outcome, Round, SettingKind, SettingTool, Stub, ToolReading,
    ToolSetting,
};
use intuicam_tooling::ToolLibrary;
use intuigui_protocol::{
    Axis, Command, MachineStatus, OperatingMode, ProgramState, ToolEntry, ToolValues,
};
use intuigui_words::tr;

use crate::design::{self, space, text};
use crate::tools::{Out, SAME, button, card, choice, field, note, number, show, value};

/// Uncertainty of a caliper with a 0.01 mm display (mm, k = 2). Assumed: 0.02 to 0.03 mm is
/// what makers state for 150 mm calipers; no standard value.
const CALIPER: f64 = 0.03;

/// How many scans of the folder are offered, newest first.
const SCANS: usize = 4;

/// Where the operator is.
#[derive(Debug, Clone, PartialEq)]
enum Step {
    Choose,
    /// A round is planned; the tools stand still.
    Cut(Round),
    /// The program was started. `seen` once the controller said that it runs.
    Cutting {
        round: Round,
        seen: bool,
    },
    Measure(Round),
    /// The offsets of a round, to look at before they are stored.
    Look {
        round: Round,
        found: Vec<Outcome>,
    },
    Done,
}

/// What is typed for one mark.
#[derive(Debug, Clone, Default, PartialEq)]
struct Typed {
    diameter: String,
    front: String,
    back: String,
}

/// The page's state.
pub(crate) struct SetTools {
    /// Folder for the programs and the scans; `None` in the browser.
    dir: Option<PathBuf>,
    libraries: Vec<ToolLibrary>,
    chosen: Option<BTreeSet<u32>>,
    diameter: String,
    free: String,
    step: Step,
    setting: Option<ToolSetting>,
    /// The state before the last reading, for measuring again.
    before: Option<ToolSetting>,
    /// Offsets the plan counts on: those of the table at the start and all stored since.
    now: BTreeMap<u32, Zr>,
    typed: BTreeMap<u32, Typed>,
    /// How the first round was measured. Distances by hand and a scan count from
    /// different places, so it stays the same to the end.
    by_scan: Option<bool>,
    refused: Vec<(u32, String)>,
    error: Option<String>,
}

impl SetTools {
    pub(crate) fn new() -> SetTools {
        SetTools {
            dir: None,
            libraries: ToolLibrary::builtin(),
            chosen: None,
            diameter: "22".into(),
            free: "60".into(),
            step: Step::Choose,
            setting: None,
            before: None,
            now: BTreeMap::new(),
            typed: BTreeMap::new(),
            by_scan: None,
            refused: Vec::new(),
            error: None,
        }
    }

    pub(crate) fn set_dir(&mut self, dir: PathBuf) {
        self.dir = Some(dir);
    }

    /// The tools of the table that one of IntuiCAM's tool sets describes, with what setting
    /// them needs. A tool counts as known only when number and name agree: a wrong shape
    /// here would crash. Of tools that share a turret station only the one that normally
    /// stands there.
    fn known(&self, table: &[ToolEntry]) -> Vec<(SettingTool, String)> {
        table
            .iter()
            .filter_map(|e| {
                self.libraries.iter().find_map(|l| {
                    let t = l
                        .tools
                        .iter()
                        .find(|t| t.number == e.number && same_name(&e.comment, &t.name))?;
                    let swap = l
                        .station_of(t.number)
                        .and_then(|p| l.at_station(p).next())
                        .is_some_and(|first| first.number != t.number);
                    let s = SettingTool::of(t, Zr::new(e.z_offset, e.x_offset))?;
                    (!swap).then(|| (s, e.comment.clone()))
                })
            })
            .collect()
    }

    /// Draws the page's step. `why_not` says why nothing can be set or run now.
    pub(crate) fn ui(
        &mut self,
        ui: &mut Ui,
        s: &MachineStatus,
        table: &[ToolEntry],
        why_not: Option<&str>,
        out: &mut Out,
    ) {
        self.follow(s);
        steps(ui, &self.step);
        ui.add_space(space::S);
        if let Some(e) = &self.error {
            note(ui, e);
            ui.add_space(space::S);
        }
        match self.step.clone() {
            Step::Choose => self.choose(ui, s, table, why_not.is_none()),
            Step::Cut(round) => self.cut(ui, s, table, round, why_not.is_none(), out),
            Step::Cutting { round, .. } => {
                card(ui, &tr!("Cutting, round {}", round.number), |ui| {
                    ui.label(tr!("Wait until the spindle stands still."));
                    let running = s.program_state != ProgramState::Idle;
                    if button(ui, tr!("Stop the program"), false, running).clicked() {
                        out.push((tr!("Stop").into(), vec![Command::Abort]));
                    }
                    if !running
                        && button(ui, tr!("Back to the start of this round"), false, true).clicked()
                    {
                        self.step = Step::Cut(round.clone());
                    }
                });
            }
            Step::Measure(round) => self.measure(ui, &round),
            Step::Look { round, found } => {
                self.look(ui, s, table, round, &found, why_not.is_none(), out);
            }
            Step::Done => self.done(ui),
        }
        if self.step != Step::Choose && self.step != Step::Done {
            ui.add_space(space::S);
            let still = s.program_state == ProgramState::Idle;
            if button(ui, tr!("Give up setting the tools"), false, still).clicked() {
                self.start_over();
            }
        }
    }

    /// From cutting to measuring once the program has run.
    fn follow(&mut self, s: &MachineStatus) {
        if let Step::Cutting { round, seen } = &mut self.step {
            if s.program_state != ProgramState::Idle {
                *seen = true;
            } else if *seen {
                self.typed.clear();
                self.step = Step::Measure(round.clone());
            }
        }
    }

    fn start_over(&mut self) {
        let dir = self.dir.take();
        let (chosen, diameter, free) = (
            self.chosen.take(),
            std::mem::take(&mut self.diameter),
            std::mem::take(&mut self.free),
        );
        *self = SetTools {
            dir,
            chosen,
            diameter,
            free,
            ..SetTools::new()
        };
    }

    /// Step 1: which tools, which bar.
    fn choose(&mut self, ui: &mut Ui, s: &MachineStatus, table: &[ToolEntry], can: bool) {
        let known = self.known(table);
        if known.is_empty() {
            card(ui, tr!("Set all tools with test cuts"), |ui| {
                ui.label(tr!(
                    "IntuiGUI does not know the shape of any tool in the tool table, so it \
                     cannot plan cuts for them. Touch them off one by one."
                ));
            });
            return;
        }
        let mut chosen = self
            .chosen
            .take()
            .unwrap_or_else(|| known.iter().map(|(t, _)| t.number).collect());
        let mut plan = false;
        ui.columns(2, |cols| {
            // egui's columns justify their text
            let start = egui::Layout::top_down(egui::Align::Min);
            cols[0].with_layout(start, |ui| {
                card(ui, tr!("Tools to set"), |ui| {
                    for (t, name) in &known {
                        let on = chosen.contains(&t.number);
                        let label = format!("T{}  {}", t.number, words(t.kind));
                        let r = choice(ui, &label, on, ui.available_width());
                        if r.on_hover_text(name).clicked() {
                            if on {
                                chosen.remove(&t.number);
                            } else {
                                chosen.insert(t.number);
                            }
                        }
                    }
                });
            });
            cols[1].with_layout(start, |ui| {
            card(ui, tr!("Scrap bar"), |ui| {
                field(ui, tr!("Diameter"), &mut self.diameter, true);
                field(ui, tr!("Length outside"), &mut self.free, true);
            });
            ui.add_space(space::S);
            card(ui, tr!("Before you start"), |ui| {
                for line in [
                    tr!("Z zero is on the bar's front face (within 1 mm)."),
                    tr!("The offsets are right to 0.5 mm: bars to 0.2 mm in X, drills to 1 mm in Z."),
                    tr!("The turret stands where it can turn freely. Tools are changed there."),
                ] {
                    ui.label(RichText::new(format!("•  {line}")).font(text::small()));
                }
                let x = value(&s.work_offset, Axis::X);
                let off = x.abs() >= SAME;
                if off {
                    note(
                        ui,
                        &tr!("X zero is {} mm off the spindle axis.", show(x)),
                    );
                }
                if button(ui, tr!("Plan the cuts"), true, can && !off).clicked() {
                    plan = true;
                }
            });
            });
        });
        self.chosen = Some(chosen);
        if plan {
            self.error = self.plan(s, &known).err();
        }
    }

    fn plan(&mut self, s: &MachineStatus, known: &[(SettingTool, String)]) -> Result<(), String> {
        let chosen = self.chosen.clone().unwrap_or_default();
        let tools: Vec<SettingTool> = known
            .iter()
            .filter(|(t, _)| chosen.contains(&t.number))
            .map(|(t, _)| t.clone())
            .collect();
        let positive = |typed: &str, what: &str| {
            number(typed)
                .filter(|v| *v > 0.0)
                .ok_or(tr!("The {what} is not a number above zero."))
        };
        let work = |a| value(&s.machine_position, a) - value(&s.work_offset, a);
        let stub = Stub {
            diameter: positive(&self.diameter, tr!("diameter"))?,
            front: 0.0,
            free: positive(&self.free, tr!("free length"))?,
            // light cuts in free-cutting or structural steel with carbide, drills in HSS;
            // careful values, own choice. The feed leaves Ra 0.8 µm with a corner of 0.4 mm
            // (f² / 32 r)
            vc: 80.0,
            vc_drill: 20.0,
            feed: 0.1,
            feed_drill: 0.1,
            hole: None,
            max_rpm: 2500.0,
            change: Zr::new(
                value(&s.machine_position, Axis::Z),
                value(&s.machine_position, Axis::X),
            ),
        };
        // the longest tool must not reach the bar while the turret turns: its tip stands at
        // machine position less zero less offset
        for t in &tools {
            let z = work(Axis::Z) - t.offset.z - t.unsure_z;
            let r = work(Axis::X) - t.offset.r - t.unsure_x;
            if z < CLEAR && r < stub.diameter / 2.0 + CLEAR {
                return Err(tr!(
                    "T{} would touch the bar here when the turret turns. Move the turret away first.",
                    t.number
                ));
            }
        }
        self.now = tools.iter().map(|t| (t.number, t.offset)).collect();
        self.by_scan = None;
        self.refused.clear();
        self.setting = Some(ToolSetting::new(stub, tools, None).map_err(|e| sentence(&e))?);
        self.next();
        Ok(())
    }

    fn next(&mut self) {
        self.step = match self.setting.as_mut().and_then(ToolSetting::next_round) {
            Some(round) => Step::Cut(round),
            None => Step::Done,
        };
    }

    /// Step 2: what will be cut, and the button that starts it.
    fn cut(
        &mut self,
        ui: &mut Ui,
        s: &MachineStatus,
        table: &[ToolEntry],
        round: Round,
        can: bool,
        out: &mut Out,
    ) {
        sketch(ui, &round);
        ui.add_space(space::S);
        card(ui, &tr!("Round {}", round.number), |ui| {
            for m in &round.marks {
                ui.label(format!("T{}: {}", m.tool, cut_words(m)));
            }
            // the plan counts on the offsets of its start
            let changed = round.marks.iter().find(|m| {
                let (Some(o), Some(e)) = (
                    self.now.get(&m.tool),
                    table.iter().find(|e| e.number == m.tool),
                ) else {
                    return true;
                };
                (o.r - e.x_offset).abs() > SAME || (o.z - e.z_offset).abs() > SAME
            });
            if let Some(m) = changed {
                note(
                    ui,
                    &tr!("The offsets of T{} were changed. Start again.", m.tool),
                );
                return;
            }
            note(ui, tr!("The machine moves now. Close the hood first."));
            if button(ui, tr!("Start the cuts"), true, can).clicked() {
                match self.write(&round) {
                    Ok(path) => {
                        self.error = None;
                        let mut commands = Vec::new();
                        if s.mode != OperatingMode::Automatic {
                            commands.push(Command::SetMode(OperatingMode::Automatic));
                        }
                        commands.push(Command::OpenProgram(path));
                        commands.push(Command::Run { from_line: None });
                        out.push((tr!("Test cuts, round {}", round.number), commands));
                        self.step = Step::Cutting {
                            round: round.clone(),
                            seen: false,
                        };
                    }
                    Err(e) => self.error = Some(e),
                }
            }
        });
    }

    /// Writes the round's program into the program folder. The name differs for every round, so
    /// a controller never takes an earlier one for it.
    fn write(&self, round: &Round) -> Result<String, String> {
        let dir = self.dir.as_ref().ok_or(tr!(
            "There is no folder for programs here, so the cuts cannot run."
        ))?;
        let path = dir.join(format!("set-tools-{}.ngc", round.number));
        std::fs::write(&path, &round.program).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(path.display().to_string())
    }

    /// Step 3: the scanner's file or typed values.
    fn measure(&mut self, ui: &mut Ui, round: &Round) {
        sketch(ui, round);
        ui.add_space(space::S);
        let mut read: Option<Vec<Outcome>> = None;
        if self.by_scan != Some(true) {
            card(ui, tr!("Typed from a caliper or micrometer"), |ui| {
                if round.marks.iter().any(|m| wants(m, round).1.is_some()) {
                    ui.label(
                        RichText::new(tr!("Distances count from shoulder A.")).font(text::small()),
                    );
                }
                for m in &round.marks {
                    let t = self.typed.entry(m.tool).or_default();
                    let (d, z) = wants(m, round);
                    if let Some(d) = d {
                        field(ui, &format!("T{} {d}", m.tool), &mut t.diameter, true);
                    }
                    if let Some(z) = z {
                        field(ui, &format!("T{} {z}", m.tool), &mut t.back, true);
                    }
                    if m.kind == SettingKind::Thread {
                        field(
                            ui,
                            &tr!("T{} A to its end on the tailstock side", m.tool),
                            &mut t.front,
                            true,
                        );
                    }
                }
                let readings = self.readings(round);
                if button(ui, tr!("Calculate the offsets"), true, readings.is_some()).clicked()
                    && let (Some(r), Some(set)) = (readings, &mut self.setting)
                {
                    self.before = Some(set.clone());
                    self.by_scan = Some(false);
                    read = Some(set.read_by_hand(round, &r));
                }
            });
        }
        ui.add_space(space::S);
        if self.by_scan != Some(false) {
            card(ui, tr!("From the scanner"), |ui| {
                let [front, back] = round.scan;
                ui.label(tr!(
                    "Scan the bar from Z {front:.0} to Z {back:.0} into the program folder."
                ));
                for (name, path) in self.scans() {
                    if button(ui, &tr!("Use {name}"), false, true).clicked() {
                        let profile = std::fs::read_to_string(&path)
                            .map_err(|e| e.to_string())
                            .and_then(|t| {
                                MeasuredProfile::from_json(&t).map_err(|e| e.to_string())
                            });
                        match (profile, &mut self.setting) {
                            (Ok(p), Some(set)) => {
                                self.before = Some(set.clone());
                                self.by_scan = Some(true);
                                read = Some(set.read(round, &p));
                            }
                            (Err(e), _) => self.error = Some(format!("{name}: {e}")),
                            _ => {}
                        }
                    }
                }
            });
            ui.add_space(space::S);
        }
        if button(ui, tr!("The cuts did not finish: cut again"), false, true).clicked() {
            self.step = Step::Cut(round.clone());
        }
        if let Some(found) = read {
            self.error = None;
            self.step = Step::Look {
                round: round.clone(),
                found,
            };
        }
    }

    /// The scans in the folder, newest first.
    fn scans(&self) -> Vec<(String, PathBuf)> {
        let Some(dir) = &self.dir else {
            return Vec::new();
        };
        let mut v: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| crate::scan::is_scan(p))
            .filter_map(|p| Some((p.metadata().ok()?.modified().ok()?, p)))
            .collect();
        v.sort_by(|a, b| b.cmp(a));
        v.truncate(SCANS);
        v.into_iter()
            .filter_map(|(_, p)| Some((p.file_name()?.to_str()?.to_string(), p.clone())))
            .collect()
    }

    /// What was typed, once it is all there.
    fn readings(&self, round: &Round) -> Option<Vec<HandReading>> {
        round
            .marks
            .iter()
            .map(|m| {
                let t = self.typed.get(&m.tool)?;
                let (d, z) = wants(m, round);
                let z = match z {
                    Some(_) => Some(number(&t.back)?),
                    None => None,
                };
                let ends_in_front = m.kind.axial() || m.read == MarkKind::Face;
                Some(HandReading {
                    tool: m.tool,
                    diameter: match d {
                        Some(_) => number(&t.diameter).filter(|d| *d > 0.0)?,
                        None => 0.0,
                    },
                    front: if m.kind == SettingKind::Thread {
                        Some(number(&t.front)?)
                    } else {
                        z.filter(|_| ends_in_front)
                    },
                    back: z.filter(|_| !ends_in_front),
                    u_diameter: CALIPER,
                    u_distance: CALIPER,
                })
            })
            .collect()
    }

    /// Step 4: the new offsets, stored only when the operator says so.
    #[allow(clippy::too_many_arguments)]
    fn look(
        &mut self,
        ui: &mut Ui,
        s: &MachineStatus,
        table: &[ToolEntry],
        round: Round,
        found: &[Outcome],
        can: bool,
        out: &mut Out,
    ) {
        card(ui, tr!("New offsets"), |ui| {
            let mut store: Vec<ToolReading> = Vec::new();
            for o in found {
                match o {
                    Outcome::Set(r) | Outcome::Half(r) => {
                        result(ui, r, self.now.get(&r.tool).copied());
                        if matches!(o, Outcome::Half(_)) {
                            ui.label(
                                RichText::new(tr!("Its Z follows with the next cut."))
                                    .font(text::small()),
                            );
                        }
                        store.push(*r);
                    }
                    Outcome::Refused(e) => note(ui, &sentence(e)),
                }
            }
            if store.is_empty() {
                ui.label(tr!("Nothing to store."));
            }
            let entries: Option<Vec<&ToolEntry>> = store
                .iter()
                .map(|r| table.iter().find(|e| e.number == r.tool))
                .collect();
            let label = match store.len() {
                0 => tr!("Go on without them").to_string(),
                1 => tr!("Store this offset").to_string(),
                _ => tr!("Store these offsets").to_string(),
            };
            let ready = can && entries.is_some();
            if button(ui, &label, true, ready).clicked()
                && let Some(entries) = entries
            {
                let mut commands = Vec::new();
                if s.mode != OperatingMode::ManualDataInput && !store.is_empty() {
                    commands.push(Command::SetMode(OperatingMode::ManualDataInput));
                }
                for (r, e) in store.iter().zip(entries) {
                    self.now.insert(r.tool, r.offset);
                    commands.push(Command::SetTool(ToolValues {
                        number: r.tool,
                        x_offset: r.offset.r,
                        z_offset: r.offset.z,
                        // the test cut measured the tip as it is
                        x_wear: 0.0,
                        z_wear: 0.0,
                        nose_radius: e.nose_radius,
                        orientation: e.orientation.unwrap_or(0),
                    }));
                }
                if !commands.is_empty() {
                    out.push((tr!("New tool offsets").into(), commands));
                }
                for o in found {
                    if let Outcome::Refused(e) = o {
                        let tool = refused_tool(e);
                        self.refused.push((tool, sentence(e)));
                    }
                }
                self.next();
            }
            if button(ui, tr!("Measure again"), false, true).clicked()
                && let Some(before) = self.before.take()
            {
                // the first round decides how it is measured; that is open again too
                if round.number == 1 {
                    self.by_scan = None;
                }
                self.setting = Some(before);
                self.step = Step::Measure(round.clone());
            }
        });
    }

    fn done(&mut self, ui: &mut Ui) {
        card(ui, tr!("Finished"), |ui| {
            let set: Vec<String> = self
                .setting
                .iter()
                .flat_map(ToolSetting::found)
                .map(|r| format!("T{}", r.tool))
                .collect();
            if set.is_empty() {
                ui.label(tr!("No tool was set."));
            } else {
                ui.label(tr!("Set: {}", set.join(", ")));
                ui.label(tr!(
                    "Measure the first part anyway: a deeper cut bends the tool more."
                ));
            }
            for (_, why) in &self.refused {
                note(ui, why);
            }
            if button(ui, tr!("Set tools again"), false, true).clicked() {
                self.start_over();
            }
        });
    }
}

/// Clearance (mm) of a turning turret from the bar.
const CLEAR: f64 = 5.0;

/// The five steps with the present one marked.
fn steps(ui: &mut Ui, now: &Step) {
    let at = match now {
        Step::Choose => 0,
        Step::Cut(_) | Step::Cutting { .. } => 1,
        Step::Measure(_) => 2,
        Step::Look { .. } => 3,
        Step::Done => 4,
    };
    ui.horizontal(|ui| {
        for (i, name) in [
            tr!("Choose"),
            tr!("Cut"),
            tr!("Measure"),
            tr!("Store"),
            tr!("Done"),
        ]
        .iter()
        .enumerate()
        {
            let words = format!("{}  {name}", i + 1);
            let (ink, quiet) = (
                design::palette(ui.ctx()).ink,
                design::palette(ui.ctx()).ink_muted,
            );
            ui.label(if i == at {
                RichText::new(words).strong().color(ink).underline()
            } else {
                RichText::new(words).color(quiet)
            });
            ui.add_space(space::S);
        }
        if (1..4).contains(&at) {
            ui.label(
                RichText::new(tr!("until every tool is set"))
                    .font(text::small())
                    .color(design::palette(ui.ctx()).ink_muted),
            );
        }
    });
}

/// Whether a tool table's comment names the library tool `name`. LinuxCNC keeps about 40
/// characters of a comment (observed), so a shortened one counts too.
pub(crate) fn same_name(comment: &str, name: &str) -> bool {
    let c = comment.trim();
    // a comment in a program or table has no Ø and no brackets of its own (ISO 6983)
    let name = name.replace('Ø', "D").replace('(', "<").replace(')', ">");
    c.len() >= 8 && name.starts_with(c)
}

fn words(kind: SettingKind) -> &'static str {
    match kind {
        SettingKind::Outside { .. } => tr!("Turning tool"),
        SettingKind::Bar { .. } => tr!("Boring bar"),
        SettingKind::Thread => tr!("Threading tool"),
        SettingKind::ThreadBar => tr!("Inside threading bar"),
        SettingKind::Blade { .. } => tr!("Grooving blade"),
        SettingKind::Drill { .. } => tr!("Drill bit"),
        SettingKind::Centre { .. } => tr!("Centre drill bit"),
    }
}

/// What a tool does in the round.
fn cut_words(m: &Mark) -> &'static str {
    match (m.read, m.kind) {
        (MarkKind::Bore, _) => tr!("bores into a cone turned on the front"),
        (MarkKind::Face, _) => tr!("faces the front from the hole outwards"),
        (MarkKind::Rim, _) => tr!("drills into a thin nose on the front"),
        (_, SettingKind::Blade { .. }) => tr!("cuts a shallow groove"),
        (_, SettingKind::Thread) => tr!("turns a shallow land"),
        _ => tr!("turns the bar to a shoulder"),
    }
}

/// The diameter and the distance to measure for a mark, in words that follow `T3 `.
fn wants(m: &Mark, round: &Round) -> (Option<&'static str>, Option<&'static str>) {
    // the first round is the first turning tool alone; its shoulder is A
    let first = round.number == 1;
    match (m.read, m.kind) {
        (MarkKind::Bore, _) => (Some(tr!("bore Ø")), None),
        (MarkKind::Face, _) => (None, Some(tr!("A to the front end"))),
        (MarkKind::Rim, _) => (Some(tr!("nose Ø")), Some(tr!("A to the front rim"))),
        (_, SettingKind::Blade { .. }) => (
            Some(tr!("groove Ø")),
            Some(tr!("A to its wall on the chuck side")),
        ),
        (_, SettingKind::Thread) => (
            Some(tr!("land Ø")),
            Some(tr!("A to its end on the chuck side")),
        ),
        _ if first => (Some(tr!("turned Ø")), None),
        _ => (Some(tr!("turned Ø")), Some(tr!("A to its shoulder"))),
    }
}

/// One tool's old and new offsets.
fn result(ui: &mut Ui, r: &ToolReading, before: Option<Zr>) {
    let old = before.unwrap_or(r.offset);
    ui.label(RichText::new(format!("T{}", r.tool)).strong());
    let mut line = |name: &str, old: f64, new: f64, u: Option<f64>| {
        let sure = u.map_or(String::new(), |u| format!(", ±{}", show(u)));
        ui.label(
            RichText::new(tr!(
                "{name} offset: {} now, will be {}{sure}",
                show(old),
                show(new)
            ))
            .font(text::small()),
        );
    };
    if r.u_x.is_some() {
        line("X", old.r, r.offset.r, r.u_x);
    }
    if r.u_z.is_some() {
        line("Z", old.z, r.offset.z, r.u_z);
    }
}

fn refused_tool(e: &intuicam_project::tool_setting::ReadingError) -> u32 {
    use intuicam_project::tool_setting::ReadingError as E;
    match e {
        E::NotSeen(tool) | E::NeverCut(tool) | E::TooFar { tool, .. } => *tool,
    }
}

/// IntuiCAM's reason as a sentence.
fn sentence(e: &impl ToString) -> String {
    let e = e.to_string();
    let mut c = e.chars();
    let mut s: String = c
        .next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default();
    if !s.ends_with('.') {
        s.push('.');
    }
    s
}

/// The bar with the places of this round's cuts, chuck on the left (ISO 841: Z+ to the
/// right), and shoulder A that distances count from.
fn sketch(ui: &mut Ui, round: &Round) {
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), 150.0),
        egui::Sense::hover(),
    );
    let p = design::palette(ui.ctx());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 6.0, p.surface);
    let [front, back] = round.scan;
    let a = back + 2.0;
    let (z0, z1) = (a - 8.0, front + 6.0);
    let axis = rect.bottom() - 14.0;
    let scale = (f64::from(rect.width()) / (z1 - z0)).min(f64::from(rect.height() - 44.0) / 12.0);
    let margin = (f64::from(rect.width()) - (z1 - z0) * scale) / 2.0;
    #[allow(clippy::cast_possible_truncation)]
    let at = |z: f64, r: f64| {
        egui::pos2(
            rect.left() + (margin + (z - z0) * scale) as f32,
            axis - (r * scale) as f32,
        )
    };
    let outside = round
        .marks
        .iter()
        .map(|m| m.before)
        .fold(0.0_f64, f64::max)
        .max(9.0);
    let stock = p.line;
    painter.rect_filled(
        egui::Rect::from_two_pos(at(z0, outside + 1.0), at(a, 0.0)),
        0.0,
        stock,
    );
    painter.rect_filled(
        egui::Rect::from_two_pos(at(a, outside), at(0.0, 0.0)),
        0.0,
        stock,
    );
    painter.line_segment(
        [at(z0, 0.0), at(z1, 0.0)],
        egui::Stroke::new(1.0, p.ink_muted),
    );
    let ink = design::selected(ui.ctx()).text;
    for m in &round.marks {
        let (za, zb, lo, hi) = match m.read {
            MarkKind::Outside => (m.back, m.front.min(0.0), m.radius, outside),
            MarkKind::Rim => (m.front, 0.0, 0.0, m.radius),
            MarkKind::Bore => (m.back, m.front, m.before - 1.0, m.radius),
            MarkKind::Face => (m.back, m.front, m.before - 1.0, m.radius),
        };
        let r = egui::Rect::from_two_pos(at(za, hi.max(lo + 0.6)), at(zb.max(za + 0.4), lo));
        painter.rect_filled(r, 0.0, ink);
        painter.text(
            egui::pos2(r.center().x, at(0.0, outside + 1.0).y - 4.0),
            egui::Align2::CENTER_BOTTOM,
            format!("T{}", m.tool),
            text::small(),
            p.ink,
        );
    }
    painter.text(
        at(a, outside + 1.0) - egui::vec2(0.0, 4.0),
        egui::Align2::CENTER_BOTTOM,
        "A",
        text::small(),
        p.ink,
    );
}

/// A tool's wear, and correcting it when the part is not to size: typed diameters, or the
/// measured one from a scan of the part. The tool's own offset stays as it is (issue #137).
#[derive(Debug, Default)]
pub(crate) struct Correction {
    wanted: String,
    measured: String,
    /// Scan read last, with the diameters of its cylinders.
    scan: Option<(PathBuf, std::time::SystemTime, Vec<f64>)>,
}

/// The X wear (radius) that brings `measured` to `wanted` (diameters) with the next part.
/// Reference: closed form, `o' = o + c − t` with the commanded and the true radius, and the
/// tool's own share of the offset `o` unchanged.
pub(crate) fn corrected(wear: f64, wanted: f64, measured: f64) -> f64 {
    wear + (wanted - measured) / 2.0
}

/// A larger difference (mm of diameter, or of length) is no wear: it is a wrong tool or a
/// wrong number. IntuiGUI's own limit, no outside reference.
pub(crate) const MOST_WEAR: f64 = 0.5;

/// Whether a wear (`x` as a radius) is more than wear can be.
pub(crate) fn too_worn(x: f64, z: f64) -> bool {
    2.0 * x.abs() > MOST_WEAR + 1e-9 || z.abs() > MOST_WEAR + 1e-9
}

/// The tool's values with another wear and its own offsets.
pub(crate) fn with_wear(t: &ToolEntry, x_wear: f64, z_wear: f64) -> ToolValues {
    ToolValues {
        number: t.number,
        x_offset: t.own_offset(Axis::X) + x_wear,
        z_offset: t.own_offset(Axis::Z) + z_wear,
        x_wear,
        z_wear,
        nose_radius: t.nose_radius,
        orientation: t.orientation.unwrap_or(0),
    }
}

impl Correction {
    pub(crate) fn clear(&mut self) {
        self.measured.clear();
        self.wanted.clear();
    }

    /// The scanned diameter nearest to `wanted`, from the newest scan in the folder.
    fn scanned(&mut self, dir: Option<&PathBuf>, wanted: f64) -> Option<(String, f64)> {
        let newest = std::fs::read_dir(dir?)
            .ok()?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| crate::scan::is_scan(p))
            .filter_map(|p| Some((p.metadata().ok()?.modified().ok()?, p)))
            .max()?;
        let fresh =
            |s: &(PathBuf, std::time::SystemTime, Vec<f64>)| s.0 == newest.1 && s.1 == newest.0;
        if !self.scan.as_ref().is_some_and(fresh) {
            let text = std::fs::read_to_string(&newest.1).ok()?;
            let profile = MeasuredProfile::from_json(&text).ok()?;
            let diameters = intuicam_project::scan_part::ScannedPart::from_profile(&profile)
                .map(|p| {
                    p.features
                        .iter()
                        .filter(|f| (f.d_front - f.d_back).abs() < 0.02 && f.depth <= 0.0)
                        .filter(|f| f.measured.is_some())
                        .map(|f| f64::midpoint(f.d_front, f.d_back))
                        .collect()
                })
                .unwrap_or_default();
            self.scan = Some((newest.1, newest.0, diameters));
        }
        let (path, _, diameters) = self.scan.as_ref()?;
        let d = diameters
            .iter()
            .copied()
            .filter(|d| (d - wanted).abs() <= MOST_WEAR)
            .min_by(|a, b| (a - wanted).abs().total_cmp(&(b - wanted).abs()))?;
        Some((path.file_name()?.to_str()?.to_string(), d))
    }

    /// The card. Gives the tool's new values when the operator presses the button.
    pub(crate) fn ui(
        &mut self,
        ui: &mut Ui,
        t: &ToolEntry,
        dir: Option<&PathBuf>,
        can: bool,
    ) -> Option<ToolValues> {
        let mut set = None;
        card(ui, tr!("Part not to size? Correct X"), |ui| {
            field(ui, tr!("Wanted Ø"), &mut self.wanted, can);
            let wanted = number(&self.wanted).filter(|d| *d > 0.0);
            if let Some(w) = wanted
                && let Some((name, d)) = self.scanned(dir, w)
                && button(ui, &format!("{name}: Ø {}", show(d)), false, can).clicked()
            {
                self.measured = show(d);
            }
            field(ui, tr!("Part's Ø"), &mut self.measured, can);
            let new = wanted
                .zip(number(&self.measured).filter(|d| *d > 0.0))
                .map(|(w, m)| (corrected(t.x_wear, w, m), (w - m).abs() <= MOST_WEAR));
            if let Some((v, true)) = new
                && too_worn(v, 0.0)
            {
                note(
                    ui,
                    &tr!(
                        "The wear would come to more than {MOST_WEAR} mm. Fit a new insert and \
                         touch the tool off."
                    ),
                );
            }
            if let Some((_, false)) = new {
                note(
                    ui,
                    &tr!("More than {MOST_WEAR} mm off. Check the tool and touch it off again."),
                );
            }
            let new = new
                .filter(|(v, ok)| *ok && !too_worn(*v, 0.0))
                .map(|(v, _)| v);
            crate::tools::preview_of(ui, tr!("X wear"), t.x_wear, new);
            if t.z_wear != 0.0 {
                crate::tools::preview_of(ui, tr!("Z wear"), t.z_wear, None);
            }
            if button(ui, tr!("Correct the tool"), false, can && new.is_some()).clicked()
                && let Some(x) = new
            {
                set = Some(with_wear(t, x, t.z_wear));
                self.clear();
            }
            if (t.x_wear != 0.0 || t.z_wear != 0.0)
                && button(ui, tr!("New insert: no wear"), false, can).clicked()
            {
                set = Some(with_wear(t, 0.0, 0.0));
            }
        });
        set
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reference: closed form. The tool stands at machine position m = r + o (zero on the
    // axis); it cut 24.10 when sent to 24.00, so its true offset is m − 12.05.
    #[test]
    fn a_part_too_thick_brings_the_tip_nearer_to_the_axis() {
        let offset = 6.1;
        let machine = 12.0 + offset;
        assert!((corrected(offset, 24.0, 24.1) - (machine - 12.05)).abs() < 1e-12);
    }
}
