//! A part from its CAD file on the program page (roadmap phase 5, issue #127): say what the
//! file cannot (material, machine, bar, finish, threads), let IntuiCAM plan it, look at the
//! operations, hold the bar, set the zero and run.
//!
//! Reading, planning, posting and checking are IntuiCAM's (`intuicam-io`,
//! `intuicam_project::Job`). The programs and the job file are those of
//! [`Job::machine_files`], which IntuiCAM's command line writes for the same choices.
//!
//! IntuiCAM works on a thread of its own, so the screen and its stop button never wait for
//! it. The browser demo has no STEP reader (it would multiply the download): there no file
//! is taken for a part.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use egui::{Align2, Color32, Pos2, RichText, ScrollArea, Sense, Shape, Stroke, Ui, Vec2};
use intuicam_analysis::FeatureKind;
use intuicam_analysis::features::Side as Surface;
use intuicam_cam::Plan;
use intuicam_cam::simulate::remove;
use intuicam_geom::lathe::Zr;
use intuicam_project::{
    FitRequest, Job, OperationOverride, PlanOverrides, Settings, SetupStrategy, ThreadRequest,
};
use intuicam_tooling::fits::{
    FIRST_CHOICE_HOLES, FIRST_CHOICE_SHAFTS, GENERAL_HOLES, GENERAL_SHAFTS, ToleranceClass,
};
use intuicam_tooling::thread::MetricThread;
use intuicam_tooling::{
    JawType, MachineProfile, Material, StatedMaterial, TailstockUse, ToolKind, ToolLibrary,
    builtin_materials, material_from_file,
};
use intuicam_view::lathe::{MaterialCache, PlaybackFrame, Scene, View2, triangulate};
use intuigui_core::intuicam::say;
use intuigui_protocol::{
    Axis, Command, MachineState, MachineStatus, ProgramState, ToolEntry, WORK_OFFSETS,
};
use intuigui_words::tr;
use serde::{Deserialize, Serialize};

use crate::design::{self, Role, space, text};
use crate::pad::{self, Keys};
use crate::scan::{
    MENU, action, button, choice, choice_of, error_note, field, mm, muted, number, sentence,
};
use crate::tools;
use intuigui_core::holder::same_name;

/// Files the page opens as parts: STEP (ISO 10303-21) and STL.
const EXTENSIONS: [&str; 4] = ["step", "stp", "p21", "stl"];

/// Height of the step under the drawing before it was ever drawn, px.
const STEP: f32 = 200.0;

/// A field for a short number, three beside each other, px.
const SHORT: f32 = 76.0;

/// The least the drawing shrinks to, px.
const DRAWING: f32 = 110.0;

/// Width of the labels in front of the menus, px.
const LABEL: f32 = 64.0;

/// Width of the button that goes back to the set-up, px.
const CHANGE: f32 = 180.0;

const SAVED_FORMAT: &str = "intuigui-part-setup";
const SAVED_VERSION: u32 = 1;

/// Where the choices for the part at `path` are saved: beside it, under its whole name, since
/// a STEP and an STL file of one name are two parts.
pub fn saved_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".setup.json");
    name.into()
}

/// The choices for a part as saved when it is planned (issue #129).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Saved {
    format: String,
    version: u32,
    part_sha256: String,
    material: String,
    lathe: String,
    /// The set of tools, if one was picked by hand.
    tool_set: Option<String>,
    bar_mm: Option<f64>,
    finish_ra_um: f64,
    turned_round: bool,
    threads: Vec<MetricThread>,
    fits: Vec<FitRequest>,
    /// Files from before there was a choice (issue #132) leave it parked.
    #[serde(default)]
    tailstock: TailstockUse,
    /// Files from before there was a choice (issue #188) set the bar by measuring.
    #[serde(default)]
    bar_stop: bool,
    /// Whether parting off is a program of its own; `None` where nobody chose.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    part_off_apart: Option<bool>,
    first_side: PlanOverrides,
    second_side: PlanOverrides,
}

impl Saved {
    /// Reads the choices, if they were made for the part with this content.
    fn read(text: &str, sha256: &str) -> Result<Saved, String> {
        let s: Saved = serde_json::from_str(text)
            .map_err(|_| tr!("The saved set-up cannot be read and is not used."))?;
        if s.format != SAVED_FORMAT || s.version != SAVED_VERSION {
            return Err(tr!("A set-up saved by another version of IntuiGUI is not used.").into());
        }
        if s.part_sha256 != sha256 {
            return Err(tr!("The part's file has changed. Its earlier set-up is not used.").into());
        }
        Ok(s)
    }
}

/// Whether the file at `path` is a part this page can open.
pub fn is_part(path: &Path) -> bool {
    cfg!(not(target_arch = "wasm32"))
        && path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// A part as read from its file.
struct Read {
    job: Job,
    /// The threads of ISO 261 that fit a cylinder of the part.
    threads: Vec<MetricThread>,
    /// What the file holds and IntuiCAM does not use.
    notes: Vec<String>,
    /// The materials the file states.
    materials: Vec<StatedMaterial>,
}

/// One side of the part as planned.
struct Side {
    plan: Plan,
    /// How the part is held for it.
    hold: String,
    /// Where the tailstock stands, if the operator has to know.
    tailstock: Option<String>,
    /// The part is too slender for the chuck alone.
    slender: Option<String>,
}

impl Side {
    fn new(plan: Plan, hold: String, s: &Settings) -> Side {
        let slender = if s.tailstock.wanted() {
            chuck_only(&plan)
        } else {
            slender(&plan)
        };
        Side {
            tailstock: tailstock(&plan, s),
            slender,
            plan,
            hold,
        }
    }
}

/// A planned part.
struct Planned {
    sides: Vec<Side>,
    /// Parting off, where it is a program of its own (IntuiCAM issue 552). Only a part made in
    /// one set-up has it.
    parting: Option<Side>,
    /// The programs, one for each side and one for parting off, and the job file; or why there
    /// are none.
    files: Result<Vec<(String, String)>, String>,
    /// The part turned round, when IntuiCAM took its other end.
    turned: Option<Box<Job>>,
}

/// What IntuiCAM hands back.
enum Done {
    Read(Result<Box<Read>, String>),
    Planned(Result<Box<Planned>, String>),
}

/// Runs `f` beside the screen.
fn beside(f: impl FnOnce() -> Done + Send + 'static) -> Receiver<Done> {
    let (tx, rx) = channel();
    let run = move || {
        // the page may be gone by then
        let _ = tx.send(f());
    };
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::spawn(run);
    #[cfg(target_arch = "wasm32")]
    run();
    rx
}

/// Reads a part as IntuiCAM's command line does, with the ISO 286 classes the file gives
/// its diameters.
#[cfg(not(target_arch = "wasm32"))]
fn read(stem: &str, file: &str, bytes: &[u8], saved: Option<Saved>) -> Result<Box<Read>, String> {
    let model = intuicam_io::read_model(file, bytes).map_err(|e| e.to_string())?;
    let mut job = Job::new(Settings::for_new_part());
    let (fits, left_out, hints) =
        intuicam_project::FitRequest::from_linked_callouts(&model.callouts, &model.faces);
    job.settings.fits = fits;
    job.settings.post.program_name = stem.to_ascii_uppercase();
    job.set_part_with_faces(stem, model.merged(), model.faces);
    job.set_callouts(model.callouts);
    job.set_gdt(model.gdt);
    if let Some(saved) = saved {
        let s = &mut job.settings;
        s.analysis.flip = saved.turned_round;
        s.fits = saved.fits;
        s.overrides = saved.first_side;
        s.op2_overrides = saved.second_side;
    }
    job.analysis().map_err(|e| e.to_string())?;
    let threads = threads_on(&job);
    let mut notes: Vec<String> = model.warnings.iter().map(|w| sentence(w)).collect();
    notes.extend(
        left_out
            .iter()
            .map(|w| tr!("Tolerance in the file not used: {}", say(w))),
    );
    notes.extend(hints.iter().map(|h| sentence(h)));
    Ok(Box::new(Read {
        job,
        threads,
        notes,
        materials: model.materials,
    }))
}

#[cfg(target_arch = "wasm32")]
fn read(_: &str, _: &str, _: &[u8], _: Option<Saved>) -> Result<Box<Read>, String> {
    Err(tr!("parts are not read in the browser").into())
}

/// The threads of ISO 261 for which the part has a cylinder, as IntuiCAM finds it: a file
/// draws a thread as a plain cylinder, so which one it is has to be said.
#[cfg(not(target_arch = "wasm32"))]
fn threads_on(job: &Job) -> Vec<MetricThread> {
    use intuicam_tooling::thread::{COARSE, FINE};
    let sizes = COARSE.iter().copied();
    let fine = FINE.iter().flat_map(|(d, ps)| ps.iter().map(|p| (*d, *p)));
    let all: Vec<MetricThread> = sizes
        .chain(fine)
        .flat_map(|(d, p)| [false, true].map(|inside| MetricThread::new(d, p, inside)))
        .collect();
    let mut job = job.clone();
    job.settings.threads = all.iter().map(|t| request(*t)).collect();
    let mut v: Vec<MetricThread> = job.thread_zones().map_or_else(
        |_| Vec::new(),
        |zones| {
            let found = all.iter().zip(zones);
            found.filter_map(|(t, z)| z.map(|_| *t)).collect()
        },
    );
    v.sort_by(|a, b| {
        let by_size = b.diameter.total_cmp(&a.diameter);
        by_size.then(b.pitch.total_cmp(&a.pitch))
    });
    v
}

fn request(thread: MetricThread) -> ThreadRequest {
    ThreadRequest {
        thread,
        length: None,
    }
}

/// Whether a tool of the set cuts the thread.
fn cuts(tools: &ToolLibrary, thread: &MetricThread) -> bool {
    tools.tools.iter().any(|t| match t.kind {
        ToolKind::Threading {
            min_pitch,
            max_pitch,
            internal,
            ..
        } => {
            internal == thread.internal
                && (min_pitch - 1e-9..=max_pitch + 1e-9).contains(&thread.pitch)
        }
        _ => false,
    })
}

/// Plans the part in as many set-ups as it needs and posts its programs. With `choose_end` it
/// starts from the end that leaves less undone, as IntuiCAM's command line does.
fn plan(mut job: Job, stem: &str, choose_end: bool) -> Result<Box<Planned>, String> {
    let turned = choose_end && {
        // a part made in one set-up is not turned round into one that needs two
        let strategy = job.settings.setup_strategy;
        if !job.has_second_setup() {
            job.settings.setup_strategy = SetupStrategy::SingleSetup;
        }
        let turned = job.turn_to_better_end();
        job.settings.setup_strategy = strategy;
        turned
    };
    let settings = job.settings.clone();
    let mut parting = None;
    let sides = if job.has_second_setup() {
        let m = job.setups().map_err(|e| e.to_string())?;
        let grip = m.datum_transfer.as_ref().map_or_else(
            || tr!("Turn the part round.").to_string(),
            |d| {
                tr!(
                    "Turn the part round and grip Ø{} over {} mm{}.",
                    mm(d.radial_datum_diameter_mm),
                    mm(d.op2_grip_length_mm),
                    match d.jaw_type {
                        JawType::SoftBored { .. } => tr!(" in soft jaws bored to that size"),
                        JawType::Collet => tr!(" in a collet"),
                        _ => "",
                    }
                )
            },
        );
        let first = Side::new(m.op1.plan.clone(), bar(&m.op1.plan), &settings);
        let second = m.op2.as_ref();
        let second = second.map(|s| Side::new(s.plan.clone(), grip, &settings));
        std::iter::once(first).chain(second).collect()
    } else {
        // with a finding that stops the programs the whole plan is shown, as `files` says why
        let whole = job.plan().map_err(|e| e.to_string())?.clone();
        let mut plans = job
            .step_programs()
            .map(|steps| steps.into_iter().map(|s| s.plan).collect::<Vec<_>>())
            .unwrap_or_default()
            .into_iter();
        let plan = plans.next().unwrap_or(whole);
        parting = plans.next().map(|p| {
            let hold = tr!("Leave the part in the chuck, just as it was turned.").to_string();
            Side::new(p, hold, &settings)
        });
        let hold = bar(&plan);
        vec![Side::new(plan, hold, &settings)]
    };
    let files = job.machine_files(stem).map_err(|e| e.to_string());
    Ok(Box::new(Planned {
        sides,
        parting,
        files,
        turned: turned.then(|| Box::new(job)),
    }))
}

/// How the bar is held, from the plan it was made for.
fn bar(p: &Plan) -> String {
    let w = &p.workpiece;
    let out = w.stock_front - w.chuck_face;
    if let Some(b) = &p.bar_stop {
        return tr!(
            "Bar Ø{} × {} mm: let it stand out at most {} mm from the jaws. The program stops \
             for you to pull it out to {} mm.",
            mm(2.0 * w.stock_radius),
            mm(out + w.grip_length),
            mm(b.loose_stick_out()),
            mm(out)
        );
    }
    tr!(
        "Bar Ø{} × {} mm: let it stand out {} mm from the jaws.",
        mm(2.0 * w.stock_radius),
        mm(out + w.grip_length),
        mm(out)
    )
}

/// The bar as the plan's program leaves it, for the drawing.
fn turned_bar(p: &Plan) -> Arc<Vec<[Zr; 3]>> {
    let cuts: Vec<_> = p
        .operations
        .iter()
        .map(|o| (o.outline.clone(), o.path.clone()))
        .collect();
    Arc::new(triangulate(&remove(&p.workpiece.stock(), &cuts)))
}

/// Where the tailstock has to stand, on the scale of its rail. IntuiCAM's program stops for
/// each move of it, but one has to know before the bar is in the chuck.
fn tailstock(p: &Plan, s: &Settings) -> Option<String> {
    let known = s.machine.tailstock.as_ref();
    match p.tailstock {
        // the stops themselves say in full what to do, with these numbers
        Some(at) if at.supports => Some(tr!(
            "Tailstock: park it at {} on its scale. After a stop, it holds the part at {}, \
             quill {} mm out.",
            tenth(known.map_or(at.reading, |t| t.parked)),
            tenth(at.reading),
            tenth(at.quill_out)
        )),
        Some(at) if known.is_some_and(|t| (t.parked - at.reading).abs() < 0.05) => Some(tr!(
            "Tailstock: leave it parked at {}, quill back.",
            tenth(at.reading)
        )),
        Some(at) => Some(tr!(
            "Tailstock: put it at {} on its scale, quill back.",
            tenth(at.reading)
        )),
        // where it stands is not known on this lathe, only that it holds the part
        None => p.workpiece.centre_hole.is_some().then(|| {
            tr!(
                "Tailstock: keep it clear. The program stops when its centre has to hold the part, \
             and when it has to go back."
            )
            .to_string()
        }),
    }
}

fn tenth(v: f64) -> String {
    mm((v * 10.0).round() / 10.0)
}

/// What the page says of a part that needs more than the chuck. IntuiCAM's findings have no
/// kind of their own, so they are told by how they begin (`slenderness_findings`).
fn slender(p: &Plan) -> Option<String> {
    let mut all = p.warnings.iter();
    // turned in sections it holds without the tailstock, as long as IntuiCAM has no doubt
    let holds = |f: &intuicam_cam::Finding| {
        !f.is_critical() && f.message.starts_with("slender part: turned in ")
    };
    all.any(|f| f.message.starts_with("slender part: ") && !holds(f))
        .then(|| {
            tr!(
                "The part is long and thin, so it may bend away from the tool. The tailstock can \
             hold it: change the set-up."
            )
            .to_string()
        })
}

/// What the part's file says of its material, beside the one `chosen`, and whether it needs a
/// look.
fn of_material(stated: &[StatedMaterial], chosen: Option<&Material>) -> Option<(String, bool)> {
    // its density is held against a chosen material only
    let Some(chosen) = chosen else {
        let names = |s: &StatedMaterial| StatedMaterial {
            names: s.names.clone(),
            density: None,
        };
        let names: Vec<_> = stated.iter().map(names).collect();
        let usual = builtin_materials().into_iter().next()?;
        return material_from_file(&names, &usual).map(|m| (sentence(&m.note), m.check));
    };
    let [one] = stated else { return None };
    let said = material_from_file(stated, chosen)?;
    let same = said.material.as_ref().is_some_and(|m| m.id == chosen.id);
    if same {
        return Some((sentence(&said.note), said.check));
    }
    // another one was chosen by hand: only a density that does not fit it is worth a word
    let density = StatedMaterial {
        names: Vec::new(),
        density: one.density,
    };
    material_from_file(&[density], chosen).map(|m| (sentence(&m.note), m.check))
}

/// Why IntuiCAM planned without the tailstock although it was asked for.
fn chuck_only(p: &Plan) -> Option<String> {
    let mut all = p.warnings.iter().map(|f| f.message.as_str());
    let why = all.find_map(|m| m.strip_prefix("tailstock centre: "))?;
    let why = say(why);
    Some(tr!("The tailstock does not hold the part: {why}."))
}

/// What the page shows of a planned part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Show {
    Part,
    Operations,
    Toolpath,
}

/// The cylinders of one diameter (mm) and side of the part.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Cylinder {
    diameter: f64,
    hole: bool,
}

impl Cylinder {
    fn name(self) -> String {
        let what = if self.hole { tr!(" hole") } else { "" };
        format!("Ø{}{what}", mm(self.diameter))
    }

    /// Whether a fit is on it. Limits given without a class count on either side, as in
    /// IntuiCAM's command line.
    fn has(self, f: &FitRequest) -> bool {
        let side = if self.hole {
            Surface::Inner
        } else {
            Surface::Outer
        };
        (f.diameter() - self.diameter).abs() < 5e-4 && f.side().is_none_or(|s| s == side)
    }
}

/// A choice of the set-up that has a page of its own.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Detail {
    /// The fits: for the cylinder tapped, or none yet.
    Fits(Option<Cylinder>),
    Tailstock,
}

/// The numbers of an operation as typed; empty is IntuiCAM's choice.
struct OpForm {
    /// The operation as edited so far.
    edit: OperationOverride,
    speed: String,
    feed: String,
    depth: String,
}

/// A part open on the program page.
pub struct OpenPart {
    /// The file's content, to tell a changed file of the same name from this one.
    sha256: String,
    stem: String,
    /// What runs beside the screen.
    working: Option<Receiver<Done>>,
    read: Option<Read>,
    error: Option<String>,

    material: Option<usize>,
    machine: usize,
    /// `None`: the set that is most like the machine's tool table, or else the machine's.
    tools: Option<usize>,
    /// The set that is most like the machine's tool table.
    in_table: Option<usize>,
    libraries: Vec<ToolLibrary>,
    machines: Vec<MachineProfile>,
    /// Diameter of the bar, as typed; empty is the next standard size.
    bar: String,
    /// Roughness Ra, as typed.
    finish: String,
    threads: Vec<MetricThread>,
    tailstock: TailstockUse,
    /// Where the tailstock stands on its scale, as typed.
    reading: String,
    /// The program begins with pulling the bar out against the turret's stop.
    bar_stop: bool,
    /// Whether parting off is a program of its own; `None`: it is on a lathe with a scanner,
    /// which can only see a part that is still on its bar.
    apart: Option<bool>,
    has_scanner: bool,
    /// The choice whose own page is open.
    detail: Option<Detail>,
    /// What became of the saved choices.
    note: String,
    /// The choices to be saved.
    save: Option<String>,
    /// The choices the last plan was made with.
    choices: Option<Saved>,
    /// Which end comes first is settled: by hand, by the last time, or by the first plan.
    end_chosen: bool,
    /// What the operator should know about tools and the machine's tool table.
    of_tools: Option<String>,

    planned: Option<Planned>,
    /// The programs changed, and the page has not taken the new ones yet.
    changed: bool,
    side: usize,
    /// The program that parts off is shown, not the one that turns.
    parting: bool,
    /// Whether the part was said to be held as asked, for each program ([`Self::at`]).
    held: [bool; 2],
    /// The program shown was seen running.
    ran: bool,
    /// The part is turned and waits in the chuck to be parted off (issue #192).
    turned: bool,
    /// A new bar is put in although a turned part waited.
    new_bar: bool,
    show: Show,
    form: Option<OpForm>,
    picked_op: Option<usize>,
    view: View2,
    cache: MaterialCache,
    /// What the program shown leaves of the bar, triangulated.
    left: Option<Arc<Vec<[Zr; 3]>>>,
    /// Height the current step took in the last frame, px.
    step_height: f32,
}

impl OpenPart {
    /// Starts to read the part `bytes` of the file `file`, for the lathe named `lathe` if
    /// IntuiCAM knows it, else for IntuiCAM's usual one. `saved` are the choices saved for it
    /// earlier ([`saved_path`]).
    pub fn open(file: &str, bytes: Vec<u8>, lathe: Option<&str>, saved: Option<&str>) -> OpenPart {
        let stem = Path::new(file)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(tr!("part"))
            .to_string();
        let machines: Vec<MachineProfile> = MachineProfile::builtin()
            .into_iter()
            .filter(|m| m.post == "linuxcnc")
            .collect();
        let usual = Settings::for_new_part();
        let here = machines.iter().position(|m| Some(m.name.as_str()) == lathe);
        let sha256 = intuicam_job::sha256_hex(&bytes);
        let (saved, note) = match saved.map(|t| Saved::read(t, &sha256)) {
            Some(Ok(s)) => (Some(s), tr!("Set up as the last time.").to_string()),
            Some(Err(why)) => (None, why),
            None => (None, String::new()),
        };
        let was = |id: &str| machines.iter().position(|m| m.id == id);
        let machine = here
            .or_else(|| was(&saved.as_ref()?.lathe))
            .or_else(|| machines.iter().position(|m| m.id == usual.machine.id));
        let (name, title) = (file.to_string(), stem.clone());
        let libraries = ToolLibrary::builtin();
        let last = saved.clone();
        let of_last = last.as_ref();
        let material =
            of_last.and_then(|s| builtin_materials().iter().position(|m| m.id == s.material));
        let tools = of_last.and_then(|s| {
            let id = s.tool_set.as_ref()?;
            libraries.iter().position(|l| l.id == *id)
        });
        let finish = of_last.map_or(usual.quality.roughness_ra_um, |s| s.finish_ra_um);
        let bar = of_last.and_then(|s| s.bar_mm).map_or_else(String::new, mm);
        let threads = of_last.map_or_else(Vec::new, |s| s.threads.clone());
        let tailstock = of_last.map_or(TailstockUse::Off, |s| s.tailstock);
        let reading = match tailstock {
            TailstockUse::At(at) => mm(at),
            _ => String::new(),
        };
        OpenPart {
            sha256,
            stem,
            working: Some(beside(move || {
                Done::Read(read(&title, &name, &bytes, saved))
            })),
            read: None,
            error: None,
            material,
            machine: machine.unwrap_or(0),
            tools,
            in_table: None,
            libraries,
            machines,
            bar,
            finish: mm(finish),
            threads,
            tailstock,
            reading,
            bar_stop: of_last.is_some_and(|s| s.bar_stop),
            apart: of_last.and_then(|s| s.part_off_apart),
            has_scanner: false,
            detail: None,
            note,
            save: None,
            choices: None,
            end_chosen: last.is_some(),
            of_tools: None,
            planned: None,
            changed: false,
            side: 0,
            parting: false,
            held: [false; 2],
            ran: false,
            turned: false,
            new_bar: false,
            show: Show::Part,
            form: None,
            picked_op: None,
            view: View2::default(),
            cache: MaterialCache::default(),
            left: None,
            step_height: STEP,
        }
    }

    /// Whether this was read from the same file content.
    pub fn is_of(&self, bytes: &[u8]) -> bool {
        self.sha256 == intuicam_job::sha256_hex(bytes)
    }

    /// Takes what IntuiCAM has finished.
    pub fn poll(&mut self) {
        let Some(rx) = &self.working else { return };
        let done = match rx.try_recv() {
            Ok(d) => d,
            Err(TryRecvError::Empty) => return,
            // it ended without an answer
            Err(TryRecvError::Disconnected) => {
                self.working = None;
                self.error = Some(tr!("IntuiCAM stopped while it worked on this part.").into());
                return;
            }
        };
        self.working = None;
        match done {
            Done::Read(Ok(r)) => {
                // what was chosen by hand, now or the last time, stays
                if self.material.is_none() {
                    let named = material_from_file(&r.materials, &r.job.settings.material);
                    let named = named.and_then(|m| m.material);
                    let is = |m: &Material| named.as_ref().is_some_and(|n| n.id == m.id);
                    self.material = builtin_materials().iter().position(is);
                }
                self.read = Some(*r);
            }
            Done::Planned(Ok(mut p)) => {
                self.end_chosen = true;
                if let (Some(job), Some(r)) = (p.turned.take(), &mut self.read) {
                    r.job = *job;
                    self.note = tr!("Turned round: less is left to do from this end.").into();
                    if let Some(c) = &mut self.choices {
                        c.turned_round = r.job.settings.analysis.flip;
                        self.save = serde_json::to_string_pretty(c).ok();
                    }
                }
                self.error = p.files.as_ref().err().map(|e| sentence(e));
                self.planned = Some(*p);
                self.changed = true;
                self.look_at(0);
                self.show = if self.error.is_some() {
                    Show::Operations
                } else {
                    Show::Part
                };
            }
            Done::Read(Err(e)) | Done::Planned(Err(e)) => self.error = Some(sentence(&e)),
        }
    }

    fn look_at(&mut self, side: usize) {
        self.side = side;
        self.parting = false;
        self.ran = false;
        self.picked_op = None;
        self.form = None;
        self.view = View2::default();
        self.cache.clear();
        self.left = None;
    }

    /// Whether the programs changed since this was last asked.
    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// The programs and the job file, once planned and released.
    pub fn files(&self) -> Option<&[(String, String)]> {
        self.planned.as_ref()?.files.as_deref().ok()
    }

    /// The place of the program shown among the programs. A part has two sides or a program
    /// that parts off, never both.
    fn at(&self) -> usize {
        self.side + usize::from(self.parting)
    }

    /// The side shown, or its parting off.
    fn shown(&self) -> Option<&Side> {
        let p = self.planned.as_ref()?;
        if self.parting {
            p.parting.as_ref()
        } else {
            p.sides.get(self.side)
        }
    }

    /// Takes whether the lathe has a scanner.
    pub fn sees_scanner(&mut self, there: bool) {
        self.has_scanner = there;
    }

    fn parts_off_apart(&self) -> bool {
        self.apart.unwrap_or(self.has_scanner)
    }

    /// Goes on to the program that parts off, once the one before it has run to its end: the
    /// part is still held as it was turned, so nothing is asked again.
    pub fn go_and_part_off(&mut self) {
        self.show_parting(true);
        self.held[self.at()] = true;
    }

    /// The part stays as it is held and is turned once more, with a corrected tool.
    pub fn turn_again(&mut self) {
        self.turned = false;
        self.held[self.at()] = true;
        self.show = Show::Part;
    }

    /// Takes whether the program shown has turned the part and another one parts it off. Returns
    /// whether the operator has put a new bar in instead, once.
    pub fn sees_turned(&mut self, turned: bool) -> bool {
        self.turned = turned;
        std::mem::take(&mut self.new_bar)
    }

    /// The part is off its bar: the next one starts with a bar in the chuck.
    pub fn is_off(&mut self) {
        if self.parting {
            self.show_parting(false);
            self.held = [false; 2];
            self.note = tr!("Take the part off the machine. For the next one, start here.").into();
        }
    }

    fn show_parting(&mut self, parting: bool) {
        self.look_at(self.side);
        self.parting = parting;
        self.show = Show::Part;
        self.changed = true;
    }

    /// The program shown, by its file name.
    pub fn program(&self) -> Option<&str> {
        // the job file comes last
        let (_, programs) = self.files()?.split_last()?;
        programs.get(self.at()).map(|(name, _)| name.as_str())
    }

    /// Whether the program may not start yet although there is one.
    pub fn holds_back(&self) -> bool {
        !self.held[self.at()]
    }

    /// What has to be done next before the program can run.
    pub fn next_step(&self) -> &'static str {
        if self.working.is_some() {
            tr!("Wait for IntuiCAM.")
        } else if self.read.is_none() {
            tr!("Pick another part.")
        } else if self.planned.is_none() {
            if self.material.is_none() {
                tr!("Choose the material.")
            } else {
                tr!("Plan the part.")
            }
        } else if self.files().is_none() {
            tr!("Change the plan.")
        } else if self.parting {
            tr!("Turn the part first.")
        } else if self.side == 0 {
            tr!("Put the bar in the chuck.")
        } else {
            tr!("Turn the part round.")
        }
    }

    /// The part as the program of the side shown leaves it in the chuck, for a scan.
    ///
    /// # Errors
    ///
    /// Why it cannot be scanned there.
    pub fn as_made(&self) -> Result<crate::scan_cycle::Made, &'static str> {
        let (Some(r), Some(side)) = (&self.read, self.shown()) else {
            return Err(tr!("The part is not planned."));
        };
        crate::scan_cycle::Made::of(&r.job, &side.plan, self.side > 0)
    }

    /// The name of the part's file without its extension.
    pub fn stem(&self) -> &str {
        &self.stem
    }

    /// The work offset of the side shown, where the plan gives it one.
    pub fn offset(&self) -> Option<u8> {
        let two = self.planned.as_ref().is_some_and(|p| p.sides.len() > 1);
        two.then(|| u8::try_from(self.side + 1).unwrap_or(1))
    }

    /// What the part is made of and on, once planned.
    pub fn material(&self) -> Option<String> {
        self.planned.as_ref()?;
        Some(format!(
            "{}, {}",
            say(&builtin_materials().get(self.material?)?.name),
            self.machines.get(self.machine)?.name
        ))
    }

    /// Watches the program of the side shown: when it has ended, the bar is no longer as it
    /// was, so the next start asks for it again.
    pub fn observe(&mut self, runs: bool) {
        if runs {
            self.ran = true;
        } else if self.ran {
            self.ran = false;
            let at = self.at();
            self.held[at] = false;
            self.show = Show::Part;
        }
    }

    /// The toolpath comes up when the program starts.
    pub fn starts(&mut self) {
        self.show = Show::Toolpath;
    }

    /// The choices to be saved ([`saved_path`]), once each time the part is planned.
    pub fn take_save(&mut self) -> Option<String> {
        self.save.take()
    }

    /// Says that the choices could not be saved.
    pub fn not_saved(&mut self, why: &str) {
        self.note = tr!("The set-up is not saved: {why}.");
    }

    /// Takes what IntuiCAM's check finds wrong with the program's tools in the machine's tool
    /// table. That check holds the program back by itself; here it is said in full.
    pub fn sees_problems(&mut self, problems: Vec<String>, table: &[ToolEntry]) {
        let mut say = problems;
        if !say.is_empty() {
            say.push(tr!("Set them right on the Tools page.").into());
        }
        say.extend(self.stop_not_set(table));
        say.extend(self.other_names(table));
        self.of_tools = (!say.is_empty()).then(|| say.join(" "));
    }

    /// The bar stop has no length in the tool table. The bar is pulled out to it, so a wrong
    /// length is a wrong stick-out. It is said and does not hold the program back, because 0 is
    /// right where the others are measured against the stop.
    fn stop_not_set(&self, table: &[ToolEntry]) -> Option<String> {
        let number = self.shown()?.plan.bar_stop.as_ref()?.stop.tool;
        let there = table.iter().find(|e| e.number == number)?;
        (there.z_offset == 0.0)
            .then(|| tr!("The bar stop T{number} has the length 0. Was it set on the Tools page?"))
    }

    /// Tools of the side shown that have another name in the machine's tool table. The names
    /// are for people, so this is said and does not hold the program back.
    fn other_names(&self, table: &[ToolEntry]) -> Vec<String> {
        let (Some(r), Some(side)) = (&self.read, self.shown()) else {
            return Vec::new();
        };
        let used = |n: u32| side.plan.operations.iter().any(|o| o.tool_number == n);
        let library = r.job.settings.tools.tools.iter();
        library
            .filter(|t| used(t.number))
            .filter_map(|t| {
                let there = table.iter().find(|e| e.number == t.number)?;
                let name = there.comment.trim();
                (!name.is_empty() && !same_name(name, &t.name)).then(|| {
                    tr!(
                        "T{} is \"{name}\" in the machine's tool table, IntuiCAM planned with \
                         {}.",
                        t.number,
                        t.name
                    )
                })
            })
            .collect()
    }

    /// Takes the machine's tool table, to suggest the set of tools that is most like it.
    pub fn sees_table(&mut self, table: &[ToolEntry]) {
        let alike = |l: &ToolLibrary| {
            let there = |e: &&ToolEntry| {
                l.tools
                    .iter()
                    .any(|t| t.number == e.number && same_name(&e.comment, &t.name))
            };
            table.iter().filter(there).count()
        };
        let counted = self.libraries.iter().map(alike).enumerate();
        // of sets that are equally like it, the first
        let best = counted.rev().max_by_key(|(_, n)| *n);
        self.in_table = best.filter(|(_, n)| *n > 0).map(|(i, _)| i);
    }

    /// Which set of tools is used: the one chosen, else the one in the machine's table, else
    /// the Intui lathe's own on that lathe and IntuiCAM's usual one on others.
    fn tool_set(&self) -> usize {
        let own = || {
            let made_for = |l: &ToolLibrary| l.id == "intui-standard";
            let intui = self.machines[self.machine].id == "intui-lathe";
            self.libraries.iter().position(|l| intui && made_for(l))
        };
        self.tools.or(self.in_table).or_else(own).unwrap_or(0)
    }

    fn library(&self) -> &ToolLibrary {
        &self.libraries[self.tool_set()]
    }

    /// The bar's diameter as typed: `Some(None)` leaves it to IntuiCAM, `None` is no number.
    fn bar_diameter(&self) -> Option<Option<f64>> {
        match self.bar.trim() {
            "" => Some(None),
            t => number(t).filter(|d| *d > 0.0).map(Some),
        }
    }

    /// What to do with the tailstock, or `None` while its place is no reading of the scale.
    /// A place can only be said for a lathe whose tailstock IntuiCAM knows.
    fn tailstock_use(&self) -> Option<TailstockUse> {
        let known = self.machines[self.machine].tailstock.as_ref();
        match (self.tailstock, known) {
            (TailstockUse::At(_), Some(t)) => number(&self.reading)
                .filter(|v| (t.travel[0]..=t.travel[1]).contains(v))
                .map(TailstockUse::At),
            (TailstockUse::At(_), None) => Some(TailstockUse::Auto),
            (other, _) => Some(other),
        }
    }

    /// Starts to plan the part with what was chosen.
    fn start_plan(&mut self) {
        let material = self
            .material
            .and_then(|i| builtin_materials().get(i).cloned());
        let finish = number(&self.finish).filter(|v| *v > 0.0);
        let (Some(material), Some(finish), Some(bar), Some(tailstock)) =
            (material, finish, self.bar_diameter(), self.tailstock_use())
        else {
            return;
        };
        let tools = self.library().clone();
        let machine = self.machines[self.machine].clone();
        let threads = self.threads.iter().map(|t| request(*t)).collect();
        let bar_stop = self.bar_stop && machine.bar_stop.is_some();
        let apart = self.parts_off_apart();
        let picked = self.tools.map(|i| self.libraries[i].id.clone());
        let Some(r) = &mut self.read else { return };
        let s = &mut r.job.settings;
        s.material = material;
        s.tools = tools;
        s.machine = machine;
        s.quality.roughness_ra_um = finish;
        s.analysis.stock.diameter = bar;
        s.threads = threads;
        s.tailstock = tailstock;
        s.bar_stop = bar_stop;
        s.part_off_separately = apart;
        let saved = Saved {
            format: SAVED_FORMAT.into(),
            version: SAVED_VERSION,
            part_sha256: self.sha256.clone(),
            material: s.material.id.clone(),
            lathe: s.machine.id.clone(),
            tool_set: picked,
            bar_mm: bar,
            finish_ra_um: finish,
            turned_round: s.analysis.flip,
            threads: self.threads.clone(),
            fits: s.fits.clone(),
            tailstock,
            bar_stop,
            part_off_apart: self.apart,
            first_side: s.overrides.clone(),
            second_side: s.op2_overrides.clone(),
        };
        self.save = serde_json::to_string_pretty(&saved).ok();
        self.choices = Some(saved);
        self.note.clear();
        let (job, stem) = (r.job.clone(), self.stem.clone());
        self.forget_plan();
        let choose_end = !self.end_chosen;
        self.working = Some(beside(move || Done::Planned(plan(job, &stem, choose_end))));
    }

    fn forget_plan(&mut self) {
        self.changed |= self.planned.is_some();
        self.planned = None;
        self.error = None;
        self.held = [false; 2];
        self.look_at(0);
    }

    /// The other end of the part to the front, or back again.
    fn turn_round(&mut self) {
        let Some(mut r) = self.read.take() else {
            return;
        };
        self.end_chosen = true;
        r.job.settings.analysis.flip ^= true;
        r.job.settings.overrides = PlanOverrides::default();
        r.job.settings.op2_overrides = PlanOverrides::default();
        self.error = None;
        self.working = Some(beside(move || {
            let seen = r.job.analysis().map(|_| ()).map_err(|e| e.to_string());
            Done::Read(seen.map(|()| Box::new(r)))
        }));
    }

    /// Draws the part and its next step. `true` when the page is to draw the toolpath and
    /// the program under the buttons instead. Every entry of `out` is a list of commands for the
    /// controller, typed ones ([`intuigui_protocol::OperatingMode::ManualDataInput`]).
    pub fn ui(&mut self, ui: &mut Ui, status: &MachineStatus, out: &mut Vec<Vec<Command>>) -> bool {
        let idle = status.program_state == ProgramState::Idle;
        if self.working.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(if self.read.is_some() {
                    tr!("IntuiCAM plans the part and checks its program.")
                } else {
                    tr!("IntuiCAM reads the part.")
                });
            });
            return false;
        }
        if self.planned.is_some() {
            self.tabs(ui, idle);
            if self.show == Show::Toolpath && self.files().is_some() {
                return true;
            }
        }
        // the button that goes on stays in sight below what scrolls
        let main = if self.read.is_none() || !idle {
            None
        } else if self.detail.is_some() {
            Some(tr!("Back to the set-up"))
        } else if self.planned.is_none() {
            Some(tr!("Plan the part"))
        } else if self.show == Show::Part && self.turned {
            Some(tr!("Put a new bar in"))
        } else if self.show == Show::Part && !self.held[self.at()] {
            Some(if self.parting {
                tr!("It is turned and still in the chuck")
            } else {
                tr!("It is held like this and the zero is set")
            })
        } else {
            None
        };
        // a plan that is refused is changed from wherever it is looked at
        let change = idle
            && self.form.is_none()
            && self.planned.is_some()
            && (self.show == Show::Part || self.files().is_none());
        let below = if main.is_some() || change {
            design::TOUCH_MIN + space::S
        } else {
            0.0
        };
        let step = self.step_height.max(DRAWING);
        let h = (ui.available_height() - step - below - 3.0 * space::S).max(DRAWING);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::hover());
        self.drawing(&mut ui.new_child(egui::UiBuilder::new().max_rect(rect)));
        ui.add_space(space::S);
        let shown = ScrollArea::vertical()
            .id_salt("part-step")
            .max_height(ui.available_height() - below - space::S)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let mut ready = false;
                if self.read.is_none() {
                    error_note(ui, self.error.as_deref(), "");
                } else if !idle {
                    ui.label(tr!(
                        "The plan can be changed again when the program has ended."
                    ));
                } else if let Some(detail) = self.detail {
                    ready = match detail {
                        Detail::Fits(at) => {
                            self.fits(ui, at);
                            true
                        }
                        Detail::Tailstock => self.tailstock_choice(ui),
                    };
                } else if self.planned.is_none() {
                    ready = self.set_up(ui);
                } else if self.show == Show::Operations {
                    self.operations(ui);
                } else {
                    ready = self.hold(ui, status, out);
                }
                ready
            });
        // an empty row would still take the height of a button
        let (go, change) = if main.is_none() && !change {
            (false, false)
        } else {
            ui.horizontal(|ui| {
                let change =
                    change && button(ui, tr!("Change the set-up"), Role::Neutral, CHANGE, true);
                (main.is_some_and(|l| action(ui, l, shown.inner)), change)
            })
            .inner
        };
        if change {
            self.forget_plan();
        } else if go {
            if self.detail.take().is_some() {
                // back to the set-up
            } else if self.planned.is_none() {
                self.start_plan();
            } else if self.turned {
                (self.turned, self.new_bar) = (false, true);
            } else {
                let at = self.at();
                self.held[at] = true;
            }
        }
        if (shown.content_size.y - self.step_height).abs() > 0.5 {
            // the drawing gives way in the next frame, down to its least
            self.step_height = shown.content_size.y.min((h + step - DRAWING).max(DRAWING));
            ui.ctx().request_repaint();
        }
        false
    }

    fn tabs(&mut self, ui: &mut Ui, idle: bool) {
        let sides = self.planned.as_ref().map_or(1, |p| p.sides.len());
        let parts_off = self.planned.as_ref().is_some_and(|p| p.parting.is_some());
        ui.horizontal(|ui| {
            for (show, label) in [
                (Show::Part, tr!("Set-up")),
                (Show::Operations, tr!("Operations")),
                (Show::Toolpath, tr!("Toolpath")),
            ] {
                if show == Show::Toolpath && self.files().is_none() {
                    continue;
                }
                if choice(ui, label, self.show == show) {
                    self.show = show;
                    self.form = None;
                    self.picked_op = None;
                }
            }
            if sides > 1 {
                ui.add_space(space::M);
                ui.add_enabled_ui(idle, |ui| {
                    for (i, label) in [tr!("Side 1"), tr!("Side 2")].into_iter().enumerate() {
                        if choice_of(ui, label, self.side == i, SHORT) && self.side != i {
                            self.look_at(i);
                            self.changed = true;
                        }
                    }
                });
            }
            if parts_off {
                ui.add_space(space::M);
                ui.add_enabled_ui(idle, |ui| {
                    if choice(ui, tr!("Parting off"), self.parting) {
                        let show = self.show;
                        self.show_parting(!self.parting);
                        self.show = show;
                    }
                });
            }
        });
    }

    fn drawing(&mut self, ui: &mut Ui) {
        if let Some(p) = &self.planned {
            let shown = if self.parting {
                p.parting.as_ref()
            } else {
                p.sides.get(self.side)
            };
            if let Some(s) = shown {
                let left = &mut self.left;
                let turned = self.turned && self.show == Show::Part;
                let playback = turned.then(|| PlaybackFrame {
                    material: left.get_or_insert_with(|| turned_bar(&s.plan)).clone(),
                    operation: None,
                    tool_at: s.plan.tool_change,
                    readout: Vec::new(),
                });
                let scene = Scene {
                    plan: &s.plan,
                    selected: self.picked_op,
                    scrub: 1.0,
                    playback,
                    language: intuigui_core::intuicam::language(),
                };
                intuicam_view::lathe::show(ui, &mut self.view, &mut self.cache, &scene);
            }
        } else if let Some(r) = &mut self.read
            && let Ok(a) = r.job.analysis()
        {
            let p = &a.profile;
            section(ui, &p.outer, &[&p.inner, &p.back_inner]);
        }
    }

    /// Step 1: what the file does not say. Returns whether it can be planned like that.
    fn set_up(&mut self, ui: &mut Ui) -> bool {
        let Some((size, flip, fits)) = self.read.as_mut().and_then(|r| {
            let s = &r.job.settings;
            let fits: Vec<String> = s.fits.iter().map(ToString::to_string).collect();
            let flip = s.analysis.flip;
            let p = &r.job.analysis().ok()?.profile;
            Some(((2.0 * p.max_radius, p.length), flip, fits.join(", ")))
        }) else {
            return false;
        };
        let about = format!("Ø{} × {} mm. {}", mm(size.0), mm(size.1), self.note);
        let apart = self.parts_off_apart();
        let wide = ui.available_width();
        ui.allocate_ui_with_layout(
            Vec2::new(wide, design::TOUCH_MIN),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                if choice(ui, tr!("Measure, then part off"), apart) {
                    self.apart = Some(!apart);
                }
                if choice(ui, tr!("Turn round"), flip) {
                    self.turn_round();
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(egui::Label::new(about.trim_end()).wrap());
                });
            },
        );
        if self.read.is_none() {
            return false; // being turned round
        }
        let notes = self
            .read
            .as_ref()
            .map_or_else(String::new, |r| r.notes.join(" "));
        error_note(ui, self.error.as_deref(), &notes);

        let materials = builtin_materials();
        let chosen = self.material.and_then(|i| materials.get(i));
        let chosen = chosen.map_or(tr!("Choose it").into(), |m| say(&m.name));
        let names = materials.iter().map(|m| say(&m.name));
        let centre = match self.tailstock_use() {
            Some(TailstockUse::Off) => tr!("Not used").to_string(),
            Some(TailstockUse::Auto) => tr!("Where it fits").to_string(),
            Some(TailstockUse::At(at)) => tr!("At {}", tenth(at)),
            None => tr!("Say where").to_string(),
        };
        let material = ui.columns(2, |two| {
            if labelled(&mut two[1], tr!("Tailstock"), &centre) {
                self.detail = Some(Detail::Tailstock);
            }
            menu(&mut two[0], tr!("Material"), &chosen, self.material, names)
        });
        if let Some(i) = material {
            self.material = Some(i);
        }
        let stated = self.read.as_ref().map_or(&[][..], |r| &r.materials);
        let chosen = self.material.and_then(|i| materials.get(i));
        match of_material(stated, chosen) {
            Some((note, true)) => error_note(ui, Some(&note), ""),
            Some((note, false)) => error_note(ui, None, &note),
            None => {}
        }
        let on = self.tool_set();
        let (machine, tools) = ui.columns(2, |two| {
            let names = self.machines.iter().map(|m| m.name.as_str());
            let now = self.machines[self.machine].name.as_str();
            let machine = menu(&mut two[0], tr!("Lathe"), now, Some(self.machine), names);
            let names = self.libraries.iter().map(|l| l.name.as_str());
            let now = self.libraries[on].name.as_str();
            (
                machine,
                menu(&mut two[1], tr!("Tool set"), now, Some(on), names),
            )
        });
        if let Some(i) = machine {
            self.machine = i;
        }
        if let Some(i) = tools {
            self.tools = Some(i);
            let l = &self.libraries[i];
            self.threads.retain(|t| cuts(l, t));
        }
        ui.columns(2, |two| {
            self.thread_menu(&mut two[0]);
            let now = if fits.is_empty() { tr!("None") } else { &fits };
            if labelled(&mut two[1], tr!("Fits"), now) {
                self.detail = Some(Detail::Fits(None));
            }
        });
        ui.horizontal(|ui| {
            field(ui, tr!("Bar Ø"), &mut self.bar, "mm", Keys::Number);
            ui.add_space(space::S);
            field(ui, tr!("Finish Ra"), &mut self.finish, "µm", Keys::Number);
            ui.add_space(space::S);
            if self.machines[self.machine].bar_stop.is_some()
                && choice(ui, tr!("Bar stop"), self.bar_stop)
            {
                self.bar_stop ^= true;
            }
        });
        let bar = self.bar_diameter();
        // a bar thinner than the part is a slip, not a wish
        let thin = bar.flatten().is_some_and(|d| d < size.0);
        muted(
            ui,
            &if thin {
                tr!("The part is Ø{}, so the bar has to be thicker.", mm(size.0))
            } else {
                tr!("Without a bar size, IntuiCAM takes the next one of EN 10060.").into()
            },
        );
        let finish = number(&self.finish).is_some_and(|v| v > 0.0);
        let placed = self.tailstock_use().is_some();
        self.material.is_some() && bar.is_some() && !thin && finish && placed
    }

    /// What to do with the tailstock. Returns whether that can be planned.
    fn tailstock_choice(&mut self, ui: &mut Ui) -> bool {
        let known = self.machines[self.machine].tailstock.as_ref();
        let known = known.map(|t| (t.travel, t.parked));
        ui.label(RichText::new(tr!("Tailstock")).strong());
        let on = self.tailstock;
        let at = matches!(on, TailstockUse::At(_));
        ui.horizontal(|ui| {
            if choice(ui, tr!("Not used"), on == TailstockUse::Off) {
                self.tailstock = TailstockUse::Off;
            }
            // a place chosen for another lathe does not count on one without a scale
            let fits = on == TailstockUse::Auto || (at && known.is_none());
            if choice(ui, tr!("Where it fits"), fits) {
                self.tailstock = TailstockUse::Auto;
            }
            if let Some((_, parked)) = known
                && choice(ui, tr!("It stands at"), at)
                && !at
            {
                self.tailstock = TailstockUse::At(parked);
                self.reading = mm(parked);
            }
        });
        match (self.tailstock, known) {
            (TailstockUse::Off, _) => {
                muted(ui, tr!("It stands parked. The chuck alone holds the part."));
            }
            (TailstockUse::At(_), Some(([near, far], _))) => {
                ui.horizontal(|ui| {
                    field(
                        ui,
                        tr!("On its scale"),
                        &mut self.reading,
                        "mm",
                        Keys::Number,
                    );
                });
                muted(
                    ui,
                    &tr!(
                        "Its scale goes from {} to {}. A long, thin part is held there. For any \
                         other part, the tools keep clear of it.",
                        mm(near),
                        mm(far)
                    ),
                );
            }
            _ => {
                muted(
                    ui,
                    tr!(
                        "Holds a long, thin part at its front end. IntuiCAM drills a centre hole \
                     there, which stays in the part, and the program stops for you to move the \
                     tailstock."
                    ),
                );
            }
        }
        self.tailstock_use().is_some()
    }

    fn thread_menu(&mut self, ui: &mut Ui) {
        let offered: Vec<MetricThread> = self.read.as_ref().map_or_else(Vec::new, |r| {
            let mine = r.threads.iter().filter(|t| cuts(self.library(), t));
            mine.copied().collect()
        });
        let now: Vec<String> = self.threads.iter().map(MetricThread::designation).collect();
        let now = if now.is_empty() {
            tr!("None").to_string()
        } else {
            now.join(", ")
        };
        let names: Vec<String> = offered.iter().map(MetricThread::designation).collect();
        let names = names.iter().map(String::as_str);
        // a part without a cylinder for one has no thread to choose
        let taken = ui
            .add_enabled_ui(!offered.is_empty(), |ui| {
                menu(ui, tr!("Threads"), &now, None, names)
            })
            .inner;
        if let Some(t) = taken.map(|i| offered[i]) {
            // the same one again takes it off; one cylinder has one thread
            let there = self.threads.contains(&t);
            self.threads
                .retain(|o| o.internal != t.internal || (o.diameter - t.diameter).abs() > 1e-9);
            if !there {
                self.threads.push(t);
            }
        }
    }

    /// The fits of the part's cylinders: a list of them, then the classes of ISO 286 for the
    /// one tapped.
    fn fits(&mut self, ui: &mut Ui, at: Option<Cylinder>) {
        let Some(r) = &mut self.read else { return };
        let Some(c) = at else {
            let mut all: Vec<Cylinder> = Vec::new();
            if let Ok(a) = r.job.analysis() {
                let round = a
                    .features
                    .iter()
                    .filter(|f| f.kind == FeatureKind::Diameter);
                for f in round {
                    let hole = f.side == Surface::Inner;
                    let diameter = (f.d_front * 1000.0).round() / 1000.0;
                    let c = Cylinder { diameter, hole };
                    if !all.contains(&c) {
                        all.push(c);
                    }
                }
            }
            muted(ui, tr!("Tap a diameter to give it a fit (ISO 286)."));
            for c in all {
                let fit = r.job.settings.fits.iter().find(|f| c.has(f));
                let data = fit.map_or_else(
                    || tr!("none").to_string(),
                    |f| {
                        let zone = f.to_string();
                        let zone = zone.split_once(' ').map_or("", |(_, z)| z);
                        let from = if f.faces.is_empty() {
                            ""
                        } else {
                            tr!("  ·  from the file")
                        };
                        format!("{zone}{from}")
                    },
                );
                if row(ui, &c.name(), &data) {
                    self.detail = Some(Detail::Fits(Some(c)));
                }
            }
            return;
        };
        let (first, all): (&[&str], &[&str]) = if c.hole {
            (&FIRST_CHOICE_HOLES, &GENERAL_HOLES)
        } else {
            (&FIRST_CHOICE_SHAFTS, &GENERAL_SHAFTS)
        };
        let fits = &mut r.job.settings.fits;
        let now = fits.iter().find(|f| c.has(f)).cloned();
        let on = now
            .as_ref()
            .and_then(|f| Some(f.class.as_ref()?.to_string()));
        ui.label(RichText::new(c.name()).strong());
        let mut taken: Option<Option<FitRequest>> = None;
        let rest: Vec<&str> = all.iter().copied().filter(|n| !first.contains(n)).collect();
        for (first_choice, title, names) in [
            (true, tr!("First choice of ISO 286-1"), first),
            (false, tr!("Others"), &rest),
        ] {
            muted(ui, title);
            ui.horizontal_wrapped(|ui| {
                if first_choice && choice_of(ui, tr!("None"), now.is_none(), SHORT) {
                    taken = Some(None);
                }
                for n in names {
                    // not every class is given at every size
                    let fit = ToleranceClass::parse(n).and_then(|t| FitRequest::new(c.diameter, t));
                    if let Some(fit) = fit
                        && choice_of(ui, n, on.as_deref() == Some(*n), SHORT)
                    {
                        taken = Some(Some(fit));
                    }
                }
            });
        }
        if let Some(fit) = taken {
            // a class given here takes the place of the file's, as on IntuiCAM's command line
            fits.retain(|f| !c.has(f));
            fits.extend(fit);
            self.detail = Some(Detail::Fits(None));
        }
    }

    /// Step 2: the bar in the chuck, and the zero. Returns whether there is a program to run.
    fn hold(&mut self, ui: &mut Ui, status: &MachineStatus, out: &mut Vec<Vec<Command>>) -> bool {
        let Some(side) = self.shown() else {
            return false;
        };
        if self.turned {
            ui.label(tr!(
                "The part is turned. Leave it in the chuck, just as it is, until it is parted off."
            ));
            return true;
        }
        error_note(ui, self.error.as_deref(), &self.note);
        error_note(ui, self.of_tools.as_deref(), "");
        error_note(ui, side.slender.as_deref(), "");
        ui.label(&side.hold);
        if let Some(t) = &side.tailstock {
            ui.label(t);
        }
        if self.parting {
            muted(
                ui,
                if self.held[self.at()] {
                    tr!("The program can run. It cuts the part off its bar.")
                } else {
                    tr!("First run the program that turns the part. This one only cuts it off.")
                },
            );
            return self.files().is_some();
        }
        let two = self.planned.as_ref().is_some_and(|p| p.sides.len() > 1);
        // a part made in two set-ups names its offsets, G54 and G55
        let offset = if two {
            u8::try_from(self.side + 1).unwrap_or(1)
        } else {
            status.work_offset_number().unwrap_or(1)
        };
        let word = WORK_OFFSETS
            .get(usize::from(offset) - 1)
            .copied()
            .unwrap_or(tr!("The zero"));
        // where the front end is to stand is not known before the bar is pulled out, but where
        // the jaws are is
        let to_stop = side.plan.bar_stop.is_some();
        let w = &side.plan.workpiece;
        let touched = if to_stop { w.chuck_face } else { w.stock_front };
        let place = if to_stop {
            tr!("{word} is zero {} mm in front of the jaws", mm(-touched))
        } else if touched.abs() < 5e-4 {
            tr!("{word} is zero on the front end")
        } else {
            tr!("{word} is zero {} mm behind the front end", mm(touched))
        };
        let now = (status.work_offset_number() == Some(offset)).then(|| {
            let z = tools::value(&status.work_offset, Axis::Z);
            tr!(", now at machine Z {}", tools::show(z))
        });
        ui.label(place + now.as_deref().unwrap_or("") + ".");
        let homed = !status.homed.is_empty() && status.homed.iter().all(|(_, h)| *h);
        let can = status.state == MachineState::On && homed && status.tool.is_some_and(|t| t > 0);
        muted(
            ui,
            if can && to_stop {
                tr!("To set it, touch the jaws' front with the tool in place, then press.")
            } else if can {
                tr!("To set it, touch the front end with the tool in place, then press.")
            } else {
                tr!("To set it, the machine has to be on and homed with a tool in place.")
            },
        );
        let held = self.held[self.at()];
        let w = ui.available_width() - space::S;
        if !crate::lock::gate(ui, w)
            && button(
                ui,
                tr!("The tool touches it: set zero"),
                Role::Neutral,
                w,
                can,
            )
        {
            let mut commands = Vec::new();
            if status.work_offset_number() != Some(offset) {
                commands.push(Command::SelectWorkOffset(offset));
            }
            commands.push(Command::TouchOffWork {
                axis: Axis::Z,
                position: touched,
            });
            out.push(commands);
        }
        if held {
            muted(ui, tr!("Held and zero set. The program can run."));
        }
        self.files().is_some()
    }

    fn edits(&mut self) -> Option<&mut PlanOverrides> {
        let s = &mut self.read.as_mut()?.job.settings;
        Some(if self.side == 0 {
            &mut s.overrides
        } else {
            &mut s.op2_overrides
        })
    }

    /// The operations of the side shown. A tap on one opens its cutting data.
    fn operations(&mut self, ui: &mut Ui) {
        if let Some(form) = self.form.take() {
            self.operation(ui, form);
            return;
        }
        error_note(ui, self.error.as_deref(), "");
        let edits = self.edits().cloned().unwrap_or_default();
        let Some(side) = self.shown() else {
            return;
        };
        muted(
            ui,
            &tr!(
                "{} operations, about {}. Tap one to change it.",
                side.plan.operations.len(),
                minutes(side.plan.cycle_time_s)
            ),
        );
        let mut taken = None;
        for (i, o) in side.plan.operations.iter().enumerate() {
            let c = &o.cutting;
            let data = tr!(
                "T{}  ·  {:.0} m/min  ·  {} mm/rev{}",
                o.tool_number,
                c.cutting_speed,
                mm(c.feed_per_rev),
                if o.edited { tr!("  ·  changed") } else { "" }
            );
            if row(
                ui,
                &format!("{}  {}", i + 1, crate::words::operation(o.kind)),
                &data,
            ) {
                taken = Some((
                    Some(i),
                    edits.for_kind(o.kind).cloned().unwrap_or(blank(o.kind)),
                ));
            }
        }
        for e in edits.operations.iter().filter(|e| !e.enabled) {
            if row(ui, crate::words::operation(e.kind), tr!("left out")) {
                taken = Some((None, e.clone()));
            }
        }
        if let Some((i, edit)) = taken {
            let shown = |v: Option<f64>| v.map_or_else(String::new, mm);
            self.picked_op = i;
            self.form = Some(OpForm {
                speed: shown(edit.cutting_speed),
                feed: shown(edit.feed_per_rev),
                depth: shown(edit.depth_of_cut),
                edit,
            });
        }
    }

    /// The cutting data of one kind of operation. IntuiCAM plans, posts and checks again
    /// with it.
    fn operation(&mut self, ui: &mut Ui, mut form: OpForm) {
        let planned = self.shown().and_then(|s| {
            let o = &s.plan.operations;
            Some(o.get(self.picked_op?)?.cutting)
        });
        ui.label(RichText::new(crate::words::operation(form.edit.kind)).strong());
        muted(
            ui,
            &planned.map_or_else(
                || tr!("This operation is left out.").to_string(),
                |c| {
                    tr!(
                        "Now {:.0} m/min, {} mm/rev{}. An empty field is IntuiCAM's choice.",
                        c.cutting_speed,
                        mm(c.feed_per_rev),
                        if c.depth_of_cut > 0.0 {
                            tr!(", {} mm deep", mm(c.depth_of_cut))
                        } else {
                            String::new()
                        }
                    )
                },
            ),
        );
        if let Some(c) = planned {
            let field = |ui: &mut Ui, label: &str, value: &mut String, unit: &str| {
                let l = muted(ui, label);
                pad::field(ui, label, value, SHORT, Keys::Number, pad::Side::Left)
                    .labelled_by(l.id);
                muted(ui, unit);
            };
            ui.horizontal(|ui| {
                field(ui, tr!("Speed"), &mut form.speed, "m/min");
                field(ui, tr!("Feed"), &mut form.feed, tr!("mm/rev"));
                // a drill has no depth of cut to choose
                if c.depth_of_cut > 0.0 {
                    field(ui, tr!("Depth"), &mut form.depth, "mm");
                }
            });
        }
        // `None`: something is typed that is no usable number
        let value = |t: &str| match t.trim() {
            "" => Some(None),
            t => number(t).filter(|v| *v > 0.0).map(Some),
        };
        let typed = value(&form.speed)
            .zip(value(&form.feed))
            .zip(value(&form.depth));
        let mut new = None;
        let mut back = false;
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 3.0 * space::S) / 3.0;
            let edit =
                typed.map(
                    |((cutting_speed, feed_per_rev), depth_of_cut)| OperationOverride {
                        enabled: true,
                        cutting_speed,
                        feed_per_rev,
                        depth_of_cut,
                        ..form.edit.clone()
                    },
                );
            // out of the range IntuiCAM takes, a value would be passed over in silence
            let fits = edit.as_ref().is_some_and(|e| {
                e.vc().is_some() == e.cutting_speed.is_some()
                    && e.feed().is_some() == e.feed_per_rev.is_some()
                    && e.ap().is_some() == e.depth_of_cut.is_some()
            });
            let label = if planned.is_some() {
                tr!("Plan it like this")
            } else {
                tr!("Put it back")
            };
            if button(ui, label, Role::Mandatory, w, fits) {
                new = edit;
            }
            if planned.is_some() && button(ui, tr!("Leave it out"), Role::Neutral, w, true) {
                new = Some(OperationOverride {
                    enabled: false,
                    ..form.edit.clone()
                });
            }
            back = button(ui, tr!("Back"), Role::Neutral, w, true);
        });
        if let Some(e) = new {
            if let Some(edits) = self.edits() {
                edits.operations.retain(|o| o.kind != e.kind);
                if e != blank(e.kind) {
                    edits.operations.push(e);
                }
            }
            self.start_plan();
        } else if back {
            self.picked_op = None;
        } else {
            self.form = Some(form);
        }
    }
}

fn blank(kind: intuicam_cam::OperationKind) -> OperationOverride {
    OperationOverride {
        kind,
        ..OperationOverride::default()
    }
}

/// `4 min 10 s`.
fn minutes(s: f64) -> String {
    let s = s.round().max(0.0);
    let (m, s) = ((s / 60.0).floor(), s % 60.0);
    if m > 0.0 {
        format!("{m:.0} min {s:.0} s")
    } else {
        format!("{s:.0} s")
    }
}

/// A button with its label in front that shows what is chosen, over the whole width.
fn labelled(ui: &mut Ui, label: &str, chosen: &str) -> bool {
    let name = format!("{label}: {chosen}");
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(LABEL, design::TOUCH_MIN),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(LABEL);
                muted(ui, label);
            },
        );
        let size = Vec2::new(ui.available_width() - space::S, design::TOUCH_MIN);
        let look = design::unselected(ui.ctx());
        let chosen = RichText::new(chosen).font(text::body()).color(look.text);
        let b = egui::Button::new(chosen).fill(look.fill).truncate();
        let r = ui.add_sized(size, b);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
        r.clicked()
    })
    .inner
}

/// A menu with its label in front, over the whole width; the number of the entry tapped.
fn menu<N: Into<egui::WidgetText>>(
    ui: &mut Ui,
    label: &str,
    chosen: &str,
    on: Option<usize>,
    names: impl Iterator<Item = N>,
) -> Option<usize> {
    let mut taken = None;
    ui.horizontal(|ui| {
        let l = ui
            .allocate_ui_with_layout(
                Vec2::new(LABEL, design::TOUCH_MIN),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_min_width(LABEL);
                    muted(ui, label)
                },
            )
            .inner;
        // a box of its own: a long name is cut off there instead of widening the page
        let room = Vec2::new(ui.available_width() - space::S, design::TOUCH_MIN);
        let row = egui::Layout::left_to_right(egui::Align::Center);
        ui.allocate_ui_with_layout(room, row, |ui| {
            egui::ComboBox::from_id_salt((tr!("part"), label))
                .selected_text(chosen)
                .width(room.x)
                .height(MENU)
                .truncate()
                .show_ui(ui, |ui| {
                    for (i, n) in names.enumerate() {
                        if ui.selectable_label(on == Some(i), n).clicked() {
                            taken = Some(i);
                        }
                    }
                })
                .response
                .labelled_by(l.id);
        });
    });
    taken
}

/// An entry of a list over the whole width: what it is, and its data at the right.
fn row(ui: &mut Ui, what: &str, data: &str) -> bool {
    let look = design::unselected(ui.ctx());
    let size = Vec2::new(ui.available_width() - space::S, design::TOUCH_MIN);
    let r = ui.add(egui::Button::new("").fill(look.fill).min_size(size));
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, what));
    let mid = r.rect.shrink(space::M);
    let p = ui.painter_at(r.rect);
    p.text(
        mid.left_center(),
        Align2::LEFT_CENTER,
        what,
        text::body(),
        look.text,
    );
    p.text(
        mid.right_center(),
        Align2::RIGHT_CENTER,
        data,
        text::small(),
        look.text,
    );
    r.clicked()
}

/// The finished part before it is planned: its half section, the front at the right
/// (ISO 841: Z+ away from the chuck).
fn section(ui: &mut Ui, outer: &[Zr], bores: &[&[Zr]]) {
    let rect = ui.available_rect_before_wrap();
    let th = intuicam_theme::current(ui.ctx()).view;
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 0.0, th.background.c());
    let back = outer.iter().map(|q| q.z).fold(0.0, f64::min);
    let top = outer.iter().map(|q| q.r).fold(1.0, f64::max);
    let area = rect.shrink(24.0);
    let k = (area.width() / (-back).max(1.0) as f32).min(area.height() / top as f32);
    let right = area.center().x + (-back) as f32 * k / 2.0;
    let at = |q: &Zr| Pos2::new(right + q.z as f32 * k, area.bottom() - q.r as f32 * k);
    let solid = |c: &[Zr], fill: Color32| {
        let mut m = egui::Mesh::default();
        for q in c {
            let n = m.vertices.len() as u32;
            m.colored_vertex(at(&Zr::new(q.z, 0.0)), fill);
            m.colored_vertex(at(q), fill);
            if n > 0 {
                m.add_triangle(n - 2, n - 1, n);
                m.add_triangle(n - 1, n, n + 1);
            }
        }
        p.add(Shape::mesh(m));
    };
    let line = |c: &[Zr]| {
        let edge = Stroke::new(1.5, th.section.c());
        p.add(Shape::line(c.iter().map(at).collect(), edge));
    };
    solid(outer, th.stock.c());
    line(outer);
    for b in bores {
        solid(b, th.background.c());
        line(b);
    }
    let axis = area.bottom();
    let ends = [Pos2::new(rect.left(), axis), Pos2::new(rect.right(), axis)];
    p.add(Shape::dashed_line(
        &ends,
        Stroke::new(1.0, th.axis.c()),
        8.0,
        4.0,
    ));
    p.text(
        Pos2::new(right, axis + 3.0),
        Align2::RIGHT_TOP,
        tr!("front end"),
        text::small(),
        th.caption.c(),
    );
}
