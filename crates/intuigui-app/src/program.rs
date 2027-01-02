//! The program page (roadmap phase 3.3): pick a program, see it, run it, and see which
//! line the machine is on.
//!
//! Controller-agnostic like the machine page: it sends `OpenProgram`, `Run`, `Pause`,
//! `Resume`, `Step` and `Abort` and reads the program line from the status.
//!
//! When IntuiCAM posted the program, its job file (`<name>.intuijob`) lies in the same
//! folder; the page shows what IntuiCAM's checks found and does not start the program
//! while they block it ([`intuigui_core::job`], issue #53).
//!
//! A scan of an existing part (IntuiSCAN's profile) opens here too: see [`crate::scan`].
//! So does a part from its STEP or STL file, which is planned here: see [`crate::part`].

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use egui::{Button, Frame, RichText, ScrollArea, Ui};
use intuicam_job::Finding;
use intuicam_tooling::MachineProfile;
use intuigui_core::intuicam::say;
use intuigui_core::job::{self, JobCheck, ToolProblem};
use intuigui_core::readback::{self, Plain};
use intuigui_protocol::{
    Axis, AxisValues, Capabilities, Command, Lid, MachineState, MachineStatus, OperatingMode,
    ProgramState, ToolEntry, WORK_OFFSETS,
};
use intuigui_words::tr;

use crate::design::{self, Role, space, text};
use crate::edit::{Did, Editor};
use crate::files::Files;
use crate::growing::Growing;
use crate::layout::{self, Main};
use crate::pad::{self, Clear};
use crate::part::{self, OpenPart};
use crate::scan::{self, CutEnd, Made, OpenScan};
use crate::scan_cycle::{self, Ask, ScanCycle, Scanner, Subject};
use crate::stop::Stops;
use crate::tools;

/// Beside the programs while the scanner stands in front.
const IN_FRONT: &str = ".scanner-in-front";

/// Program files the page lists (ISO 6983 programs by their usual extensions).
pub const EXTENSIONS: [&str; 4] = ["ngc", "nc", "tap", "gcode"];

/// IntuiCAM projects (`.intuicam`): the part, its plan and the program posted from it.
pub const PROJECTS: [&str; 1] = ["intuicam"];

/// An IntuiCAM project opened on the page (roadmap phase 2.1): the job and the shared
/// lathe view of IntuiCAM (`intuicam-view`).
pub struct OpenProject {
    job: Box<intuicam_project::Job>,
    view: intuicam_view::lathe::View2,
    cache: intuicam_view::lathe::MaterialCache,
    /// Show IntuiCAM's plan view; otherwise the toolpath.
    show_plan: bool,
    /// The plan of its first program: without parting off, where that has its own.
    turned: Option<intuicam_cam::Plan>,
}

impl OpenProject {
    fn new(mut job: intuicam_project::Job) -> OpenProject {
        let steps = job.step_programs().ok();
        OpenProject {
            turned: steps.and_then(|s| s.into_iter().next()).map(|s| s.plan),
            job: Box::new(job),
            view: intuicam_view::lathe::View2::default(),
            cache: intuicam_view::lathe::MaterialCache::default(),
            show_plan: true,
        }
    }

    /// The job, as IntuiCAM plans it.
    pub fn job_mut(&mut self) -> &mut intuicam_project::Job {
        &mut self.job
    }
}

/// Open an IntuiCAM project: plan it and post its program for the controller, as
/// IntuiCAM does (`Job::program`, the machine's own dialect). Returns the job and the
/// program text.
pub fn open_project(text: &str) -> Result<(intuicam_project::Job, String), String> {
    let project =
        intuicam_project::Project::from_json(text).map_err(|e| say(&e.to_string()).into_owned())?;
    let mut job = intuicam_project::Job::from_project(project);
    let program = job
        .program()
        .map_err(|e| say(&e.to_string()).into_owned())?
        .text
        .clone();
    Ok((job, program))
}

/// Gives the controller a program made here, as `(path, text)`, where the two share no
/// file system (the browser demo).
pub type HandOver = Box<dyn FnMut(&str, &str)>;

/// Width of the line-number column, px.
const LINE_NUMBER_WIDTH: f32 = 40.0;

/// The program page's own state.
pub struct ProgramPage {
    files: Files,
    selected: Option<(PathBuf, Vec<String>)>,
    /// IntuiCAM's check of the selected program.
    check: JobCheck,
    /// The selected program, which is read back here: whole when no job file names it (issue
    /// #148), else for the machine's travel (#150).
    plain: Option<Plain>,
    /// Where a program with a job file leaves the machine's travel.
    travel: Vec<Finding>,
    /// The machine as it is set up now, which the program is held against.
    setup: readback::Setup,
    /// The file picked in the list (a project's program is run from another path).
    picked: Option<PathBuf>,
    /// The file open before the last restart, offered again once.
    last: Option<PathBuf>,
    /// A file was opened by itself, or the operator had something else in mind.
    offered: bool,
    project: Option<OpenProject>,
    /// The scanned part being changed, and the manifest of the program made from it.
    scan: Option<(OpenScan, String)>,
    /// Changed scans left for another file, so their changes are there on return.
    parked: Vec<OpenScan>,
    /// The part being planned from its CAD file (issue #127).
    part: Option<OpenPart>,
    /// Parts left for another file, as they were.
    parked_parts: Vec<OpenPart>,
    error: Option<String>,
    /// Programs held in memory, read before the file system (the browser demo).
    memory: Vec<(PathBuf, String)>,
    /// Set where there is no file system: files are written to `memory`, and programs
    /// made here go to the controller this way.
    hand_over: Option<HandOver>,
    /// The picked program's toolpath and the live trace (roadmap 2.3).
    backplot: Option<crate::backplot::Backplot>,
    /// The work it cuts, when its job file has the shapes (issue #226).
    growing: Option<Growing>,
    /// Its steps by name and its planned time.
    steps: Option<crate::steps::Steps>,
    /// The blank and the zero of the program picked.
    hold: crate::hold::Hold,
    hold_for: Option<PathBuf>,
    /// The program is being changed.
    editor: Option<Editor>,
    /// The controller's tool table as last read (issue #59); `None` before the first
    /// read.
    tool_table: Option<Result<Vec<ToolEntry>, String>>,
    /// The machine's name, which picks the lathe a new part is planned for.
    machine: Option<String>,
    /// IntuiCAM's notes stand in the middle column, in place of the program (issue #98).
    show_notes: bool,
    /// The program that is cutting the scanned part now.
    cutting: Option<PathBuf>,
    /// The lathe's profile scanner, if it has one (issue #75).
    scanner: Option<Scanner>,
    /// The scan under way or being looked at.
    cycle: Option<ScanCycle>,
    /// Whether the scanner stands in front, for a long part.
    in_front: bool,
    /// The picked program runs, or ran to its last move.
    ran: Ran,
    /// When it started, and how long the run to its end took.
    began: Option<web_time::Instant>,
    took: std::time::Duration,
    /// The part that the picked program only parts off is turned and still in the chuck
    /// (issue #193). A planned part keeps that itself ([`OpenPart::holds_back`]).
    turned: bool,
    /// Where the picked program stops for the operator.
    stops: Stops,
    /// The program has ended to be started again, and the lid was not opened yet.
    waits_for_lid: bool,
    /// Why the program refused to go on, in words, until it runs again.
    refused: Option<String>,
    /// Height the run controls took last, for the upright layout.
    controls_height: f32,
}

/// What the picked program has done since it was picked.
#[derive(Debug, Clone, PartialEq)]
enum Ran {
    No,
    Now,
    /// It has ended to be started again: what it said, and where the slides stand.
    UntilStart {
        says: String,
        at: AxisValues,
    },
    ToItsEnd,
}

/// Whether `path` is G-code by its name.
pub(crate) fn is_program(path: &Path) -> bool {
    let e = path.extension().and_then(|e| e.to_str());
    e.is_some_and(|e| EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// List the program files, IntuiCAM projects, parts and scans of a folder, sorted by name.
pub fn list_programs(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| {
                    p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                        let e = e.to_ascii_lowercase();
                        EXTENSIONS.contains(&e.as_str()) || PROJECTS.contains(&e.as_str())
                    }) || part::is_part(p)
                        || scan::is_scan(p)
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

/// What the run controls may do now.
#[derive(Debug, Clone, PartialEq)]
pub struct RunControls {
    /// Start the selected program from its start.
    pub run: bool,
    /// Hold motion.
    pub pause: bool,
    /// Continue after a hold.
    pub resume: bool,
    /// One block, then hold.
    pub step: bool,
    /// Stop the program.
    pub stop: bool,
    /// Why Run is not possible, if it is not.
    pub why_not: Option<String>,
}

/// Why nothing can run before a program is picked.
fn pick() -> &'static str {
    tr!("Pick a program.")
}

/// The run controls for a state and IntuiCAM's check of the picked program. Reference
/// for the order: LinuxCNC refuses to run a program before homing and while not in a
/// running-capable state (observed on the sim). A program IntuiCAM's check blocks does
/// not start, neither with Run nor with One line; once running, it can still be held,
/// continued, stepped and stopped.
pub fn run_controls(s: &MachineStatus, has_program: bool, check: &JobCheck) -> RunControls {
    let on = s.state == MachineState::On;
    let homed = !s.homed.is_empty() && s.homed.iter().all(|(_, h)| *h);
    let idle = s.program_state == ProgramState::Idle;
    let shut = s.lid_shut();
    let machine_not = if !shut {
        Some(tr!("Shut the lid first."))
    } else if s.by_hand() {
        Some(tr!("End manual machining first."))
    } else if !on {
        Some(tr!("Switch the machine on first."))
    } else if !homed {
        Some(tr!("Home the machine first."))
    } else if !has_program {
        Some(pick())
    } else {
        None
    };
    let why_not = machine_not
        .map(str::to_string)
        .or_else(|| check.why_not().map(|w| say(w).into_owned()));
    RunControls {
        run: idle && why_not.is_none(),
        pause: s.program_state == ProgramState::Running,
        resume: s.program_state == ProgramState::Paused && shut,
        // A running program can be switched to single block too (LinuxCNC accepts
        // `set step` while running, observed); from idle, One line starts it.
        step: machine_not.is_none() && (!idle || check.may_start()),
        stop: s.program_state != ProgramState::Idle,
        why_not,
    }
}

/// Whether the slides have left the place `from` where a program ended to be started again, by
/// more than a push on the bar: as far as IntuiCAM's program looks for itself there.
fn has_left(from: &AxisValues, now: &AxisValues) -> bool {
    let by = |a: Axis| {
        let of = |v: &AxisValues| v.iter().find(|(x, _)| *x == a).map_or(0.0, |(_, v)| *v);
        (of(now) - of(from)).abs()
    };
    by(Axis::Z) >= MachineProfile::BAR_STOP_BACK_OFF - 1.0 || by(Axis::X) >= 1.0
}

/// Whether the axes can be moved to touch something.
fn on_and_homed(s: &MachineStatus) -> bool {
    s.state == MachineState::On && !s.homed.is_empty() && s.homed.iter().all(|(_, h)| *h)
}

impl ProgramPage {
    /// A page listing programs from `dir` (none: nothing listed).
    pub fn new(dir: Option<PathBuf>) -> ProgramPage {
        // Absolute paths, so the file the controller reports can be matched to the list.
        let dir = dir.map(|d| std::fs::canonicalize(&d).unwrap_or(d));
        let mut page = ProgramPage::with_files(Files::new(dir), Vec::new(), None);
        page.in_front = page.in_front_file().is_some_and(|f| f.exists());
        page
    }

    fn with_files(
        files: Files,
        memory: Vec<(PathBuf, String)>,
        hand_over: Option<HandOver>,
    ) -> ProgramPage {
        ProgramPage {
            files,
            selected: None,
            check: JobCheck::NotChecked,
            plain: None,
            travel: Vec::new(),
            setup: readback::Setup::default(),
            picked: None,
            last: None,
            offered: false,
            project: None,
            scan: None,
            parked: Vec::new(),
            part: None,
            parked_parts: Vec::new(),
            error: None,
            memory,
            hand_over,
            backplot: None,
            growing: None,
            steps: None,
            tool_table: None,
            machine: None,
            show_notes: false,
            cutting: None,
            scanner: None,
            cycle: None,
            ran: Ran::No,
            began: None,
            took: std::time::Duration::ZERO,
            turned: false,
            hold: crate::hold::Hold::default(),
            hold_for: None,
            editor: None,
            stops: Stops::default(),
            waits_for_lid: false,
            refused: None,
            in_front: false,
            controls_height: 0.0,
        }
    }

    /// A page listing programs held in memory as if they were the folder `dir`, for
    /// the browser, which has no file system. The controller must hold the same
    /// programs under the same paths (the mock's `add_program`), and takes the programs
    /// made here through `hand_over`.
    pub fn in_memory(
        dir: PathBuf,
        programs: Vec<(PathBuf, String)>,
        hand_over: HandOver,
    ) -> ProgramPage {
        let files = programs
            .iter()
            .map(|(p, _)| p.clone())
            .filter(|p| !is_job_file(p))
            .collect();
        let files = Files::in_memory(dir, files);
        let mut page = ProgramPage::with_files(files, programs, Some(hand_over));
        page.glance_at_memory();
        page
    }

    /// Reads the programs held in memory for their pictures in the list.
    fn glance_at_memory(&mut self) {
        let jobs = self.memory.iter().filter(|(p, _)| is_job_file(p));
        let materials: Vec<_> = jobs
            .flat_map(|(_, t)| crate::glance::materials(t))
            .collect();
        for (p, text) in &self.memory {
            let named = |(file, _): &&(String, String)| p.ends_with(file);
            let material = materials.iter().find(named).map(|(_, m)| m.as_str());
            self.files.glances().take(p, text, material);
        }
    }

    /// Offers the programs on these USB sticks.
    pub fn set_sticks(&mut self, sticks: crate::stick::Sticks) {
        self.files.set_sticks(sticks);
    }

    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        match self.memory.iter().find(|(p, _)| p == path) {
            Some((_, t)) => Ok(t.clone().into_bytes()),
            None => std::fs::read(path),
        }
    }

    fn read_text(&self, path: &Path) -> Result<String, String> {
        let bytes = self.read(path).map_err(|e| e.to_string())?;
        String::from_utf8(bytes).map_err(|e| e.to_string())
    }

    /// Writes a file. On a disk the old one stays whole until the new one is.
    fn write(&mut self, path: &Path, text: &str) -> std::io::Result<()> {
        if self.hand_over.is_some() {
            self.memory.retain(|(p, _)| p != path);
            self.memory.push((path.to_path_buf(), text.to_string()));
            self.files.glances().take(path, text, None);
            return Ok(());
        }
        Self::replace(path, text.as_bytes())
    }

    /// Writes a file to the disk: the old one stays whole until the new one is.
    fn replace(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut part = path.as_os_str().to_owned();
        // a name of its own: two writers of one file (a second IntuiGUI) must not empty each
        // other's copy just before it takes its place
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        part.push(format!(".{}-{n}.part", std::process::id()));
        std::fs::write(&part, bytes)?;
        std::fs::rename(&part, path)
    }

    /// Closes the file picked; changed scans and planned parts are kept as they were left.
    fn put_away(&mut self) {
        self.editor = None;
        self.picked = None;
        self.cycle = None;
        self.ran = Ran::No;
        self.refused = None;
        self.plain = None;
        self.project = None;
        if let Some((s, _)) = self.scan.take() {
            self.parked.push(s);
        }
        self.parked_parts.extend(self.part.take());
    }

    /// Reads `path` (a program, or an IntuiCAM project posted here) and IntuiCAM's
    /// check of it; `false` when it cannot be read.
    fn select(&mut self, path: &Path) -> bool {
        if self.picked.as_deref() != Some(path) {
            self.show_notes = false;
            self.turned = false;
        }
        self.put_away();
        self.picked = Some(path.to_path_buf());
        let is_project = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| PROJECTS.contains(&e.to_ascii_lowercase().as_str()));
        if is_project {
            return self.select_project(path);
        }
        let held = self.memory.iter().find(|(p, _)| p == path);
        if held.map_or_else(|| scan::is_scan(path), |(p, t)| scan::is_scan_text(p, t)) {
            return self.select_scan(path);
        }
        if part::is_part(path) {
            return self.select_part(path);
        }
        self.load(path)
    }

    /// Reads the program at `path` and IntuiCAM's check of it.
    fn load(&mut self, path: &Path) -> bool {
        match self.read(path) {
            Ok(bytes) => {
                let text = String::from_utf8_lossy(&bytes);
                self.selected =
                    Some((path.to_path_buf(), text.lines().map(String::from).collect()));
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                self.check = job::check_program(name, &bytes, &self.job_files(path));
                self.draw(&text);
                self.plain = Some(Plain::new(&text));
                self.read_back();
                self.error = None;
                true
            }
            Err(e) => {
                self.selected = None;
                self.plain = None;
                self.check = JobCheck::NotChecked;
                self.error = Some(format!("{}: {e}", path.display()));
                false
            }
        }
    }

    /// Holds the program against the machine as it is set up now.
    fn read_back(&mut self) {
        self.travel.clear();
        let Some(p) = &self.plain else { return };
        let read = p.read(&self.setup);
        if matches!(self.check, JobCheck::NotChecked | JobCheck::ReadBack(_)) {
            self.check = JobCheck::ReadBack(readback::check(&read, &self.setup));
            if let Some(b) = &mut self.backplot {
                b.show(read.map(|p| p.program));
            }
        } else {
            self.travel = readback::check_travel(&read, &self.setup);
        }
    }

    /// Takes a change of the machine's set-up.
    fn set_up(&mut self, change: impl FnOnce(&mut readback::Setup)) {
        let before = self.setup.clone();
        change(&mut self.setup);
        if self.setup != before {
            self.read_back();
        }
    }

    /// The job files beside `program`, as `(file name, text)`.
    fn job_files(&self, program: &Path) -> Vec<(String, String)> {
        let dir = program.parent();
        let name = |p: &Path| {
            p.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string()
        };
        let mut v: Vec<(String, String)> = self
            .memory
            .iter()
            .filter(|(p, _)| is_job_file(p) && p.parent() == dir)
            .map(|(p, t)| (name(p), t.clone()))
            .collect();
        if let Some(d) = dir
            && let Ok(rd) = std::fs::read_dir(d)
        {
            let mut paths: Vec<PathBuf> = rd
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| is_job_file(p))
                .collect();
            paths.sort();
            for p in paths {
                match std::fs::read_to_string(&p) {
                    Ok(t) => v.push((name(&p), t)),
                    // unreadable: blocks the program if it names it (as job::check_program)
                    Err(e) => v.push((name(&p), tr!("unreadable: {e}"))),
                }
            }
        }
        v
    }

    /// Opens the scan at `path`: there is no program until something is changed.
    fn select_scan(&mut self, path: &Path) -> bool {
        self.no_program();
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(tr!("scan"));
        let saved = self.read_text(&scan::saved_path(path));
        let read =
            self.read_text(path)
                .and_then(|t| match self.parked.iter().position(|s| s.is_of(&t)) {
                    Some(i) => Ok(self.parked.remove(i)),
                    None => OpenScan::read(stem, &t).map(|mut s| {
                        if let Ok(saved) = &saved {
                            s.offer(saved);
                        }
                        s
                    }),
                });
        match read {
            Ok(mut s) => {
                self.error = None;
                let made = s.remake();
                self.scan = Some((s, String::new()));
                self.take_made(made);
                true
            }
            Err(e) => {
                self.error = Some(format!("{}: {e}", path.display()));
                false
            }
        }
    }

    /// Opens the part at `path`: there is no program until it is planned.
    fn select_part(&mut self, path: &Path) -> bool {
        self.no_program();
        let saved = self.read_text(&part::saved_path(path)).ok();
        match self.read(path) {
            Ok(bytes) => {
                self.error = None;
                let parked = self.parked_parts.iter().position(|p| p.is_of(&bytes));
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(tr!("part"));
                self.part = Some(match parked {
                    Some(i) => self.parked_parts.remove(i),
                    None => OpenPart::open(name, bytes, self.machine.as_deref(), saved.as_deref()),
                });
                self.take_planned();
                true
            }
            Err(e) => {
                self.error = Some(format!("{}: {e}", path.display()));
                false
            }
        }
    }

    /// Takes the programs of the planned part. The controller runs files, so they are
    /// written, with their job file, to a folder of their own in the temporary folder. It is
    /// named after their content, so a controller that holds an earlier version is never
    /// taken to hold this one.
    fn take_planned(&mut self) {
        self.no_program();
        let Some((files, program)) = self
            .part
            .as_ref()
            .and_then(|p| Some((p.files()?.to_vec(), p.program()?.to_string())))
        else {
            return;
        };
        let all: String = files.iter().map(|(_, t)| t.as_str()).collect();
        let dir = std::env::temp_dir()
            .join("intuigui-parts")
            .join(&intuicam_job::sha256_hex(all.as_bytes())[..12]);
        for (name, text) in &files {
            if let Err(e) = self.write(&dir.join(name), text) {
                self.error = Some(format!("{}: {e}", dir.join(name).display()));
                return;
            }
        }
        self.load(&dir.join(program));
    }

    /// Takes a program made on another page, first in `files`, with its job file, and picks
    /// it. As for a planned part, the files go into a folder named after their content, in
    /// `under` in the temporary folder; where there are no files they are handed over.
    /// `false` when that failed.
    pub fn take_files(&mut self, under: &str, files: &[(String, String)]) -> bool {
        let all: String = files.iter().map(|(_, t)| t.as_str()).collect();
        let base = match (&self.hand_over, self.files.root()) {
            (Some(_), Some(d)) => d.to_path_buf(),
            _ => std::env::temp_dir(),
        };
        let dir = base
            .join(under)
            .join(&intuicam_job::sha256_hex(all.as_bytes())[..12]);
        for (name, text) in files {
            let path = dir.join(name);
            if let Err(e) = self.write(&path, text) {
                self.error = Some(format!("{}: {e}", path.display()));
                return false;
            }
            if let Some(give) = &mut self.hand_over {
                give(&path.display().to_string(), text);
            }
        }
        files
            .first()
            .is_some_and(|(name, _)| self.select(&dir.join(name)))
    }

    /// The part being planned, if one was picked.
    pub fn part(&self) -> Option<&OpenPart> {
        self.part.as_ref()
    }

    fn no_program(&mut self) {
        self.ran = Ran::No;
        self.plain = None;
        self.selected = None;
        self.check = JobCheck::NotChecked;
        self.backplot = None;
        self.growing = None;
        self.steps = None;
    }

    /// Reads the toolpath, the steps, the planned time and the work of `text`, whose check is
    /// known.
    fn draw(&mut self, text: &str) {
        self.backplot = Some(crate::backplot::Backplot::read(text));
        self.stops = Stops::of(text);
        let machine = self.machine.as_deref();
        self.steps = Some(crate::steps::Steps::read(text, machine));
        self.growing = Growing::new(&self.check, text, machine);
        // the same file read again is for the same blank
        let path = self.picked.clone();
        let held = self.hold.is_held() && path == self.hold_for;
        let hold = crate::hold::Hold::of(&self.check, self.reach());
        let before = std::mem::replace(&mut self.hold, hold);
        if path == self.hold_for {
            self.hold.keep_bar(before);
        }
        self.hold.set_held(held);
        self.hold_for = path;
    }

    /// Takes the program made from a changed scan (`None`: every change was taken back).
    /// The controller runs files, so it is written to the temporary folder, or handed over
    /// where there are no files.
    fn take_made(&mut self, made: Option<Made>) {
        self.no_program();
        let Some(m) = made else { return };
        let path = self.made_dir().join(&m.file);
        if let Err(e) = self.write(&path, &m.text) {
            self.error = Some(format!("{}: {e}", path.display()));
            return;
        }
        if let Some(give) = &mut self.hand_over {
            give(&path.display().to_string(), &m.text);
        }
        self.error = None;
        self.check = check_made(&m.file, m.text.as_bytes(), &m.manifest);
        self.plain = Some(Plain::new(&m.text));
        self.read_back();
        self.draw(&m.text);
        self.selected = Some((path, m.text.lines().map(String::from).collect()));
        if let Some((_, manifest)) = &mut self.scan {
            *manifest = m.manifest;
        }
    }

    /// Saves the choices for a part beside it, when it was planned.
    fn save_part(&mut self) {
        let (Some(path), Some(text)) = (
            self.picked.clone(),
            self.part.as_mut().and_then(OpenPart::take_save),
        ) else {
            return;
        };
        if let Err(e) = self.write(&part::saved_path(&path), &text)
            && let Some(p) = &mut self.part
        {
            p.not_saved(&e.to_string());
        }
    }

    /// Saves the changes beside the scan.
    fn save_changes(&mut self) {
        let (Some(path), Some(text)) = (&self.picked, self.scan().and_then(OpenScan::saved)) else {
            return;
        };
        let to = scan::saved_path(path);
        if let Err(e) = self.write(&to, &text) {
            self.error = Some(tr!("The changes are not saved: {}: {e}", to.display()));
        }
    }

    /// The program that would run: the picked file, or the one made from it.
    pub fn selected_program(&self) -> Option<&Path> {
        self.selected.as_ref().map(|(p, _)| p.as_path())
    }

    /// The scanned part being changed, if a scan was picked.
    pub fn scan(&self) -> Option<&OpenScan> {
        self.scan.as_ref().map(|(s, _)| s)
    }

    /// Reads the picked program again just before it starts, so a file changed since it
    /// was picked is checked as it is now. `false` when it may not start.
    fn recheck(&mut self) -> bool {
        let (ran, before) = (self.ran.clone(), self.selected.clone());
        let may = self.read_again();
        // the same program goes on where it ended
        if matches!(ran, Ran::UntilStart { .. }) && self.selected == before {
            self.ran = ran;
        }
        may
    }

    fn read_again(&mut self) -> bool {
        let Some(path) = self.picked.clone() else {
            return false;
        };
        if let (Some((_, manifest)), Some((made, _))) = (&self.scan, &self.selected) {
            // the changes stay; only the program made from them is read again
            let name = made.file_name().and_then(|n| n.to_str()).unwrap_or("");
            match self.read(made) {
                Ok(bytes) => self.check = check_made(name, &bytes, manifest),
                Err(e) => {
                    self.error = Some(format!("{}: {e}", made.display()));
                    return false;
                }
            }
        } else if let (Some(_), Some((made, _))) = (&self.part, &self.selected) {
            // the plan stays; only its program is read again
            if !self.load(&made.clone()) {
                return false;
            }
        } else if let (Some(_), Some(_), Some((made, _))) =
            (&self.project, self.check.after(), &self.selected)
        {
            // the part in the chuck was turned with the project as it was then
            if !self.load(&made.clone()) {
                return false;
            }
        } else if !self.select(&path) {
            return false;
        }
        if let Some(why) = self.effective_check().why_not() {
            self.error = Some(say(why).into_owned());
            return false;
        }
        true
    }

    /// Takes the machine's name, to plan new parts for it, and its limits, to hold plain
    /// programs against them.
    pub fn set_capabilities(&mut self, c: &Capabilities) {
        if self.machine != c.machine {
            self.machine.clone_from(&c.machine);
            self.files.glances().set_machine(c.machine.as_deref());
            self.glance_at_memory();
        }
        self.set_up(|s| {
            s.limits.clone_from(&c.limits);
            s.top_speed = c.top_speed;
            s.chuck_radius = chuck_radius(c.machine.as_deref());
        });
    }

    /// Takes the controller's tool table, read by the machine page.
    pub fn set_tool_table(&mut self, table: Result<Vec<ToolEntry>, String>) {
        self.set_up(|s| s.take_tools(table.as_deref().ok()));
        self.tool_table = Some(table);
    }

    fn table(&self) -> Option<&[ToolEntry]> {
        self.tool_table.as_ref()?.as_deref().ok()
    }

    /// The commands that give the work offset the `Z` in `to` (mm).
    fn set_zero(&self, status: &MachineStatus, to: f64) -> Vec<Command> {
        let mut v = Vec::new();
        if status.mode != OperatingMode::ManualDataInput {
            v.push(Command::SetMode(OperatingMode::ManualDataInput));
        }
        let table = self.table().unwrap_or_default();
        let tool = status
            .tool
            .and_then(|n| table.iter().find(|t| t.number == n));
        v.push(Command::TouchOffWork {
            axis: Axis::Z,
            position: tools::new_work_offset(status, tool, Axis::Z, to),
        });
        v
    }

    /// What is wrong with the job's tools in the controller's table (roadmap 5.2,
    /// issue #59): nothing for a program without a job, or before the table was read.
    pub fn tool_problems(&self) -> Vec<ToolProblem> {
        let tools = self.check.tools();
        if tools.is_empty() {
            return Vec::new();
        }
        match &self.tool_table {
            None => Vec::new(),
            Some(Ok(table)) => job::check_tools(tools, table),
            Some(Err(e)) => vec![ToolProblem::NoTable(e.clone())],
        }
    }

    /// Whether the zero point of the part on the page is still to be set, or its program to
    /// be made again: until then the travel says nothing.
    fn zero_is_open(&self) -> bool {
        self.part.as_ref().is_some_and(OpenPart::holds_back)
            || self.scan.as_ref().is_some_and(|(s, _)| s.holds_back())
    }

    /// IntuiCAM's check, blocked as well when the job's tools are not in the
    /// controller's table as IntuiCAM planned them, or when the program leaves the
    /// machine's travel with the zero point as it is now (issue #150).
    fn effective_check(&self) -> JobCheck {
        let problems = self.tool_problems();
        match &self.check {
            JobCheck::Clear { job, findings, .. } if !problems.is_empty() => JobCheck::Blocked {
                job: job.clone(),
                reasons: vec![match problems.as_slice() {
                    [ToolProblem::NoTable(_)] | [_] => problems[0].to_string(),
                    _ => tr!(
                        "{} tools differ from the machine's tool table.",
                        problems.len()
                    ),
                }],
                findings: findings.clone(),
            },
            clear @ JobCheck::Clear { .. } if !self.zero_is_open() => {
                clear.clone().and_travel(&self.travel)
            }
            other => other.clone(),
        }
    }

    /// Writes the programs of a project that parts off in one of its own, with their job file,
    /// to a folder named after their content beside `out`. Returns the first, or `None` when
    /// there is only one or IntuiCAM does not release them.
    fn write_steps(&mut self, job: &mut intuicam_project::Job, out: &Path) -> Option<PathBuf> {
        let files = job.machine_files(out.file_stem()?.to_str()?).ok()?;
        if files.len() < 3 {
            return None;
        }
        let all: String = files.iter().map(|(_, t)| t.as_str()).collect();
        let dir = out.with_file_name(&intuicam_job::sha256_hex(all.as_bytes())[..12]);
        for (name, text) in &files {
            self.write(&dir.join(name), text).ok()?;
        }
        Some(dir.join(&files.first()?.0))
    }

    /// Posts the IntuiCAM project at `path` and checks the program as IntuiCAM's job
    /// hand-off would ([`intuicam_project::Job::manifest`], the same gate as a
    /// `.intuijob` beside a posted program).
    fn select_project(&mut self, path: &Path) -> bool {
        let opened = std::fs::read_to_string(path)
            .map_err(|e| e.to_string())
            .and_then(|t| open_project(&t))
            .and_then(|(job, program)| {
                // The controller runs files: the posted program goes next to the others
                // in the temporary folder, named after the project.
                let dir = std::env::temp_dir().join("intuigui-projects");
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                let stem = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("project");
                let out = dir.join(format!("{stem}.ngc"));
                std::fs::write(&out, &program).map_err(|e| e.to_string())?;
                Ok((job, program, out))
            });
        match opened {
            Ok((mut job, program, out)) => {
                if job.settings.part_off_separately
                    && let Some(first) = self.write_steps(&mut job, &out)
                {
                    let read = self.load(&first);
                    self.project = Some(OpenProject::new(job));
                    return read;
                }
                let name = out
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .to_string();
                self.check = match job.manifest(&name) {
                    Ok(m) => job::check_program(
                        &name,
                        program.as_bytes(),
                        &[(
                            path.file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("")
                                .to_string(),
                            m.to_json(),
                        )],
                    ),
                    Err(e) => JobCheck::Blocked {
                        job: name.clone(),
                        reasons: vec![tr!(
                            "IntuiCAM did not release this program: {}",
                            say(&e.to_string())
                        )],
                        findings: Vec::new(),
                    },
                };
                self.plain = Some(Plain::new(&program));
                self.read_back();
                self.draw(&program);
                self.selected = Some((out, program.lines().map(String::from).collect()));
                self.project = Some(OpenProject::new(job));
                self.error = None;
                true
            }
            Err(e) => {
                self.selected = None;
                self.check = JobCheck::NotChecked;
                self.backplot = None;
                self.error = Some(format!("{}: {e}", path.display()));
                false
            }
        }
    }

    /// The picked program's toolpath and trace.
    pub fn backplot(&self) -> Option<&crate::backplot::Backplot> {
        self.backplot.as_ref()
    }

    /// How much of the work's half section the program has left so far, mm², where its job
    /// file has the work.
    pub fn left_mm2(&mut self) -> Option<f64> {
        self.growing.as_mut().map(Growing::left_mm2)
    }

    /// The lines of the program the controller has open, and where it stops, if it is the one
    /// shown here.
    pub fn running(&self, status: &MachineStatus) -> Option<(&[String], &Stops)> {
        let (path, lines) = self.selected.as_ref()?;
        (status.program == Some(path.display().to_string())).then_some((lines, &self.stops))
    }

    /// What the program said when it ended to be started again, until it is.
    pub fn between_starts(&self) -> Option<&str> {
        match &self.ran {
            Ran::UntilStart { says, .. } => Some(says),
            _ => None,
        }
    }

    /// What to call a program that is not finished although nothing runs.
    pub fn unfinished(&self) -> Option<&'static str> {
        if self.refused.is_some() {
            return Some(tr!("Program stopped"));
        }
        self.between_starts().map(|_| tr!("Program waits"))
    }

    /// A command the controller accepted.
    pub(crate) fn sent(&mut self, c: &Command) {
        if matches!(c, Command::Run { .. } | Command::Step) {
            self.refused = None;
        }
    }

    /// The controller reports `error`: the picked program may have stopped itself with it.
    pub(crate) fn stopped_itself(&mut self, error: &str) {
        if let Some(why) = crate::stop::refused(error) {
            self.refused = Some(why);
            self.ran = Ran::No;
        }
    }

    /// Feed a status read to the toolpath's trace, while the picked program is the one
    /// the controller has loaded.
    pub fn observe(&mut self, status: &MachineStatus) {
        self.set_up(|s| s.observe(status));
        let picked = self.selected.as_ref().map(|(p, _)| p.display().to_string());
        if picked.is_some()
            && status.program == picked
            && let Some(b) = &mut self.backplot
        {
            b.observe(status);
            if let Some(g) = &mut self.growing {
                g.observe(status);
            }
        }
        self.observe_cut(status);
        self.observe_end(status);
        if self.ran == Ran::ToItsEnd
            && let Some(p) = &mut self.part
        {
            p.is_off();
        }
        if let Some(c) = &mut self.cycle {
            c.observe(status);
        }
        if picked.is_some()
            && status.program == picked
            && let Some(p) = &mut self.part
        {
            let runs = status.program_state != ProgramState::Idle
                && status.mode == OperatingMode::Automatic;
            // the bar stays in the chuck between two starts of one program
            p.observe(runs || matches!(self.ran, Ran::UntilStart { .. }));
        }
    }

    /// Records on the scanned part when a program cuts it, from its first cutting move on,
    /// and how it ended: a controller leaves the line at the last move when a program ends
    /// by itself, and reports 0 after a stop (`docs/bridge/linuxcnc-observed.md`).
    fn observe_cut(&mut self, status: &MachineStatus) {
        let runs = status.program_state != ProgramState::Idle;
        let here = self
            .selected
            .as_ref()
            .map(|(p, _)| p)
            .filter(|p| self.scan.is_some() && status.program == Some(p.display().to_string()));
        let line = status.program_line as usize;
        let lines = self.backplot.as_ref().and_then(|b| b.cutting_lines());
        if runs {
            let begins = self.cutting.is_none()
                && status.mode == OperatingMode::Automatic
                && lines.map_or(line > 0, |(first, _)| line >= first);
            if let Some(p) = here.filter(|_| begins).cloned()
                && let Some((s, _)) = &mut self.scan
            {
                let now = web_time::SystemTime::now()
                    .duration_since(web_time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs());
                s.cut_began(p.file_name().and_then(|n| n.to_str()).unwrap_or(""), now);
                self.cutting = Some(p);
                self.save_changes();
            }
        } else if let Some(p) = self.cutting.take() {
            // another file may have been picked meanwhile; then the end stays "not seen"
            if here == Some(&p)
                && let Some((s, _)) = &mut self.scan
            {
                let whole = lines.is_some_and(|(_, last)| line >= last);
                s.cut_ended(if whole {
                    CutEnd::Finished
                } else {
                    CutEnd::Stopped
                });
                s.show_part = true;
                self.save_changes();
            }
        }
    }

    /// Notes when the picked program has run to its last move, as [`Self::observe_cut`] does.
    fn observe_end(&mut self, status: &MachineStatus) {
        let picked = self.selected.as_ref().map(|(p, _)| p.display().to_string());
        let here = picked.is_some() && status.program == picked;
        let runs = status.program_state != ProgramState::Idle;
        // when a scan starts, LinuxCNC still names the program before it for a moment
        let scans = self.cycle.as_ref().is_some_and(|c| c.report().is_none());
        if here && runs && !scans && status.mode == OperatingMode::Automatic {
            if self.ran != Ran::Now {
                self.began = Some(web_time::Instant::now());
                // the time between two starts is the operator's
                if self.between_starts().is_none() {
                    self.took = std::time::Duration::ZERO;
                }
            }
            self.ran = Ran::Now;
        } else if !runs && self.ran == Ran::Now {
            let last = self.backplot.as_ref().and_then(|b| b.cutting_lines());
            let line = status.program_line as usize;
            let whole = here && last.is_some_and(|(_, l)| line >= l);
            let says = (self.selected.as_ref())
                .filter(|_| here && status.state == MachineState::On)
                .and_then(|(_, p)| self.stops.ended_at(p, line));
            self.took += self
                .began
                .take()
                .map_or_else(Default::default, |t| t.elapsed());
            if let Some(says) = says {
                let at = status.machine_position.clone();
                self.ran = Ran::UntilStart { says, at };
                return;
            }
            self.ran = if whole { Ran::ToItsEnd } else { Ran::No };
            // the part is off, or no longer as it was turned
            self.turned = false;
        } else if let Ran::UntilStart { at, .. } = &self.ran
            && on_and_homed(status)
            && has_left(at, &status.machine_position)
        {
            // it does not find itself there, and begins from its first line
            self.ran = Ran::No;
        }
    }

    /// The lathe has a profile scanner.
    pub fn set_scanner(&mut self, scanner: Scanner) {
        self.scanner = Some(scanner);
    }

    /// The scan under way or being looked at.
    pub fn cycle(&self) -> Option<&ScanCycle> {
        self.cycle.as_ref()
    }

    /// What can be scanned now, with the words for the button or why it cannot; `None` when
    /// there is nothing to say.
    fn scannable(&mut self) -> Option<Result<(&'static str, Subject), &'static str>> {
        self.scanner.as_ref()?;
        let ended = self.ran == Ran::ToItsEnd;
        let made = |m: Result<_, _>| m.map(|m| (tr!("Scan the finished part"), Subject::Made(m)));
        if let Some((s, _)) = &self.scan {
            if ended && let Some(w) = s.wanted() {
                return Some(Ok((tr!("Scan it again"), Subject::Changed(Box::new(w)))));
            }
            return (s.edits().is_empty() || s.is_outdated())
                .then_some(Ok((tr!("Scan a part"), Subject::Unknown)));
        }
        if let Some(p) = &self.part {
            return ended.then(|| made(p.as_made()));
        }
        if let Some(p) = &mut self.project {
            if !ended {
                return None;
            }
            // the program that parts off comes last
            if self.check.after().is_some() {
                return None;
            }
            let plan = p.turned.clone()?;
            return Some(made(scan_cycle::Made::of(&p.job, &plan, false)));
        }
        self.selected
            .is_none()
            .then_some(Ok((tr!("Scan a part"), Subject::Unknown)))
    }

    /// Whether the picked program has turned a part that another program parts off, so that one
    /// is next.
    fn waits_for_parting(&self) -> bool {
        self.ran == Ran::ToItsEnd && self.check.parted_off_by().is_some()
    }

    /// Whether the picked program has run to its end and what it made is still in the chuck, so
    /// that it would cut air or the finished part if it started again (issue #218). A planned
    /// part and a scanned one ask for the next bar themselves.
    fn is_done(&self, status: &MachineStatus) -> bool {
        self.ran == Ran::ToItsEnd
            && status.program_state == ProgramState::Idle
            && self.part.is_none()
            && self.scan.is_none()
    }

    /// Whether the picked program is a file whose lines can be changed here.
    fn can_edit(&self) -> bool {
        self.selected.is_some()
            && self.part.is_none()
            && self.scan.is_none()
            && self.project.is_none()
            && self.cycle.is_none()
    }

    fn edit(&mut self) {
        let Some((path, lines)) = &self.selected else {
            return;
        };
        let file = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let released = matches!(
            self.check,
            JobCheck::Clear { .. } | JobCheck::Blocked { .. }
        );
        self.show_notes = false;
        self.editor = Some(Editor::new(file, lines.clone(), released));
    }

    /// Follows what was done in the editor.
    fn edited(&mut self, did: Did) {
        match did {
            Did::Nothing => {}
            Did::Changed => {
                let Some(text) = self.editor.as_ref().map(Editor::text) else {
                    return;
                };
                // no job file is for it any more
                self.check = JobCheck::NotChecked;
                self.draw(&text);
                self.plain = Some(Plain::new(&text));
                self.read_back();
            }
            Did::Save(name) => match self.save_as(&name) {
                Ok(path) => {
                    self.files.added(&path);
                    self.select(&path);
                }
                Err(why) => {
                    if let Some(e) = &mut self.editor {
                        e.failed(why);
                    }
                }
            },
            Did::Close => {
                if let Some(path) = self.picked.clone() {
                    self.select(&path);
                }
            }
        }
    }

    /// Writes the program in the editor beside the one it came from, never over another file.
    fn save_as(&mut self, name: &str) -> Result<PathBuf, String> {
        let from = self.picked.as_ref().ok_or_else(String::new)?;
        let path = from.with_file_name(name);
        if path.exists() || self.memory.iter().any(|(p, _)| *p == path) {
            return Err(tr!("There is already a {name}. Take another name."));
        }
        let text = self.editor.as_ref().map(Editor::text).unwrap_or_default();
        self.write(&path, &text)
            .map_err(|e| tr!("{name} is not saved: {e}"))?;
        if let Some(give) = &mut self.hand_over {
            give(&path.display().to_string(), &text);
        }
        Ok(path)
    }

    /// The lowest `Z` the program goes to.
    fn reach(&self) -> Option<f64> {
        let moves = self.backplot.as_ref()?.motions().ok()?;
        moves.iter().map(|m| m.to.z).reduce(f64::min)
    }

    /// Whether nobody has said yet that the blank of this program is in the chuck and its zero
    /// is right. A planned part, a scanned one and one that is only parted off ask it their own
    /// way, and a program that may not run at all does not ask.
    fn waits_for_bar(&self, status: &MachineStatus) -> bool {
        (!self.hold.is_held() || self.hold.bar().is_some() && self.check.why_not().is_some())
            && self.selected.is_some()
            && self.part.is_none()
            && self.scan.is_none()
            && self.cycle.is_none()
            && self.editor.is_none()
            && self.check.after().is_none()
            && !matches!(self.check, JobCheck::Blocked { .. })
            && status.program_state == ProgramState::Idle
            && !self.is_done(status)
    }

    /// Another bar is in the chuck: back to the first program of the part.
    fn begin_again(&mut self) {
        if let Some(g) = &mut self.growing {
            g.begin_again();
        }
        self.hold.set_held(false);
        self.ran = Ran::No;
        self.cycle = None;
        let first = self.selected_program().zip(self.check.after());
        if let Some(first) = first.map(|(p, file)| p.with_file_name(file)) {
            if self.project.is_some() {
                self.load(&first);
            } else {
                self.select(&first);
            }
        }
    }

    /// What comes next, for the state bar of a machine that is ready.
    pub fn next_words(&self, status: &MachineStatus) -> Option<String> {
        if self.refused.is_some() {
            return self.refused.clone();
        }
        if self.is_done(status) {
            let s = self.took.as_secs();
            let time = format!("{}:{:02}", s / 60, s % 60);
            return Some(match self.waits_for_parting() {
                true => tr!("Turned in {time} min. Next: part it off."),
                false => tr!("Finished in {time} min. Take the part out."),
            });
        }
        self.picked
            .is_none()
            .then(|| tr!("Next: choose a part.").to_string())
    }

    /// Opens a file by itself when the page comes up empty: the one open before the restart, else
    /// the newest (issue #220). Nothing starts by it.
    fn offer(&mut self) {
        if self.offered || self.picked.is_some() || self.selected.is_some() {
            return;
        }
        let there = self.last.take().filter(|p| self.files.show(p));
        if let Some(file) = there.or_else(|| self.files.newest()) {
            self.offered = true;
            self.select(&file);
        }
    }

    /// The file picked in the list.
    pub fn picked(&self) -> Option<&Path> {
        self.picked.as_deref()
    }

    /// The file to open again, from before a restart.
    pub fn set_last(&mut self, last: Option<PathBuf>) {
        self.last = last;
    }

    pub(crate) fn take_last(&mut self) -> Option<PathBuf> {
        self.last.take()
    }

    /// Whether a part nobody has a file for can be scanned from here, although a file is open.
    fn scans_another(&mut self) -> bool {
        self.scanner.is_some()
            && self.cycle.is_none()
            && self.picked.is_some()
            && self.ran != Ran::ToItsEnd
            && !matches!(self.scannable(), Some(Ok((_, Subject::Unknown))))
    }

    /// Goes on to the program that parts off what the picked one has turned.
    fn go_and_part_off(&mut self) {
        let next = self.selected_program().zip(self.check.parted_off_by());
        let Some(next) = next.map(|(p, file)| p.with_file_name(file)) else {
            return;
        };
        self.cycle = None;
        self.ran = Ran::No;
        if let Some(p) = &mut self.part {
            p.go_and_part_off();
        } else if self.project.is_some() {
            self.load(&next);
        } else {
            self.select(&next);
        }
        self.turned = true;
    }

    /// The program of a part turned by another one, which nobody has said is in the chuck.
    /// Without that the blade would cut an unturned piece off a raw bar.
    fn waits_for_turned(&self) -> bool {
        self.part.is_none() && self.check.after().is_some() && !self.turned
    }

    /// Takes whether the lid has to be opened before the program is started again.
    pub fn set_waits_for_lid(&mut self, waits: bool) {
        self.waits_for_lid = waits;
    }

    /// Opens the set-up of a scan. Returns the work offset the part has, if it is not the
    /// active one.
    fn open_scan(&mut self, subject: Subject, status: &MachineStatus) -> Option<u8> {
        let now = status.work_offset_number().unwrap_or(1);
        let of_job = match &self.check {
            JobCheck::Clear { work_offset, .. } => work_offset.as_deref().and_then(|w| {
                let i = WORK_OFFSETS.iter().position(|o| *o == w)?;
                u8::try_from(i + 1).ok()
            }),
            _ => None,
        };
        let offset = self
            .part
            .as_ref()
            .and_then(OpenPart::offset)
            .or(of_job)
            .unwrap_or(now);
        let name = match (&self.part, &mut self.project, &self.picked) {
            (Some(p), ..) => p.stem().to_string(),
            (_, Some(p), _) => p.job.part_name().to_string(),
            (.., Some(p)) => p
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(tr!("part"))
                .to_string(),
            _ => tr!("part").into(),
        };
        let scanner = self.scanner.clone()?;
        let header = match self.report_header() {
            Ok(h) => h,
            Err(e) => {
                self.error = Some(e);
                return None;
            }
        };
        let lathe = self.machine.clone();
        match ScanCycle::new(scanner, subject, &name, lathe.as_deref(), offset, header) {
            Ok(mut c) => {
                c.in_front = self.in_front;
                self.error = None;
                self.show_notes = false;
                self.cycle = Some(c);
                (offset != now).then_some(offset)
            }
            Err(e) => {
                self.error = Some(e);
                None
            }
        }
    }

    /// The file that says that the scanner stands in front. The lathe has no switch for it, so
    /// this is all that knows it after a restart.
    fn in_front_file(&self) -> Option<PathBuf> {
        let dir = self.files.root().filter(|_| self.hand_over.is_none())?;
        Some(dir.join(IN_FRONT))
    }

    fn set_in_front(&mut self, front: bool) {
        self.in_front = front;
        if let Some(c) = &mut self.cycle {
            c.in_front = front;
        }
        let Some(file) = self.in_front_file() else {
            return;
        };
        let kept = if front {
            std::fs::write(
                &file,
                "The scanner stands in front, nearer to the turret.\n",
            )
        } else {
            std::fs::remove_file(&file)
        };
        if let Err(e) = kept {
            self.error = Some(format!("{}: {e}", file.display()));
        }
    }

    /// Why `command` must not be sent now: with the scanner in front the turret must not turn,
    /// so nothing runs but the scan.
    pub fn refuses(&self, command: &Command) -> Option<&'static str> {
        let turns = matches!(
            command,
            Command::Run { .. } | Command::Step | Command::ManualDataInput(_)
        );
        let scans = self.cycle.as_ref().is_some_and(ScanCycle::is_running);
        (self.in_front && turns && !scans).then_some(tr!(
            "the scanner stands in front. Push it back and say so on the Program page"
        ))
    }

    /// Who, when and where for the measurement report: `report.toml` beside the programs, as
    /// IntuiCAM's `measurement-report --header` reads it. Without the file nothing is given.
    fn report_header(&self) -> Result<intuicam_report::Header, String> {
        let Some(path) = self.files.root().map(|d| d.join("report.toml")) else {
            return Ok(intuicam_report::Header::default());
        };
        match self.read_text(&path) {
            Ok(t) => toml::from_str(&t).map_err(|e| format!("report.toml: {e}")),
            Err(_) => Ok(intuicam_report::Header::default()),
        }
    }

    /// Does what the scan asks for. Returns the commands to run its program.
    fn scan_asks(
        &mut self,
        ask: Ask,
        mode: OperatingMode,
        to_auto: &[Command],
    ) -> Option<Vec<Command>> {
        match ask {
            Ask::None => {}
            Ask::Close => self.cycle = None,
            Ask::InFront => self.set_in_front(true),
            Ask::Correct { tools, again } => {
                if again {
                    self.cycle = None;
                    self.ran = Ran::No;
                    if let Some(p) = &mut self.part {
                        p.turn_again();
                    }
                } else {
                    self.cycle.as_mut()?.corrected = true;
                }
                let mdi = OperatingMode::ManualDataInput;
                let first = (mode != mdi).then_some(Command::SetMode(mdi));
                let set = tools.into_iter().map(Command::SetTool);
                return Some(first.into_iter().chain(set).collect());
            }
            Ask::Run { file, text } => {
                let made = self.make(&file, &text);
                let c = self.cycle.as_mut()?;
                let name = match made {
                    Ok(name) => name,
                    Err(e) => {
                        c.failed(e);
                        return None;
                    }
                };
                c.started(name.clone());
                let mut v = to_auto.to_vec();
                v.extend([Command::OpenProgram(name), Command::Run { from_line: None }]);
                return Some(v);
            }
            Ask::Save {
                stem,
                json,
                pdf,
                open,
            } => {
                let dir = self.files.root().unwrap_or(Path::new("")).to_path_buf();
                // a scan to change is listed with the programs, a report has its own folder
                let dir = if open { dir } else { dir.join("scans") };
                let free = |n: u32| {
                    let name = if n == 1 {
                        format!("{stem}.json")
                    } else {
                        format!("{stem}-{n}.json")
                    };
                    let p = dir.join(name);
                    let held = self.memory.iter().any(|(m, _)| *m == p);
                    (!held && !p.exists()).then_some(p)
                };
                let path = (1..1000).find_map(free)?;
                let saved = self.write(&path, &json).and_then(|()| match &pdf {
                    Some(b) => Self::replace(&path.with_extension("pdf"), b),
                    None => Ok(()),
                });
                let c = self.cycle.as_mut()?;
                if let Err(e) = saved {
                    c.failed(tr!("The scan is not saved: {}: {e}.", path.display()));
                    return None;
                }
                c.saved = Some(path.clone());
                if open {
                    let jaws = c.stands_out();
                    self.files.added(&path);
                    self.select(&path);
                    if let (Some((s, _)), Some(j)) = (&mut self.scan, jaws) {
                        s.stands_out(j);
                    }
                }
            }
            Ask::ShowReport => {
                let c = self.cycle.as_mut()?;
                let pdf = c.saved.as_ref()?.with_extension("pdf");
                if let Err(e) = show_file(&pdf) {
                    c.failed(tr!("{} is saved. It does not open: {e}.", pdf.display()));
                }
            }
        }
        None
    }

    /// Where programs made here go: the controller reads files, or is handed the text.
    fn made_dir(&self) -> PathBuf {
        match (&self.hand_over, self.files.root()) {
            (Some(_), Some(d)) => d.to_path_buf(),
            _ => std::env::temp_dir().join("intuigui-scans"),
        }
    }

    /// Writes a program of the screen's own where the controller can open it. Returns its path.
    pub(crate) fn make(&mut self, file: &str, text: &str) -> Result<String, String> {
        let path = self.made_dir().join(file);
        let name = path.display().to_string();
        (self.write(&path, text)).map_err(|e| format!("{name}: {e}"))?;
        if let Some(give) = &mut self.hand_over {
            give(&name, text);
        }
        Ok(name)
    }

    /// The open IntuiCAM project, if a project was picked.
    pub fn project_mut(&mut self) -> Option<&mut OpenProject> {
        self.project.as_mut()
    }

    /// Draw the page. `to_auto` are the commands that put the controller into its
    /// program mode first (empty when it is there already). Without `expert` the lines of the
    /// program and One line stay out of the way.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        status: &MachineStatus,
        to_auto: Vec<Command>,
        expert: bool,
        out: &mut Vec<(String, Vec<Command>)>,
    ) {
        if status.program_state == ProgramState::Idle {
            self.offer();
        }
        // without the table the tool's length is not known, and nothing can be set
        let sees = self.table().map(|_| scan::Zero {
            number: status.work_offset_number().unwrap_or(1),
            z: tools::value(&status.work_offset, Axis::Z),
        });
        if let Some((s, _)) = &mut self.scan
            && s.sees_zero(sees)
        {
            self.save_changes();
        }
        self.save_part();
        let scans = self.scanner.is_some();
        let turned = self.waits_for_parting();
        if let Some(p) = &mut self.part {
            if p.sees_turned(turned) {
                self.ran = Ran::No;
            }
            p.sees_scanner(scans);
            p.poll();
            if let Some(Ok(table)) = &self.tool_table {
                p.sees_table(table);
            }
            if p.take_changed() {
                self.take_planned();
            }
        }
        let problems = self.tool_problems();
        let problems = problems.iter().map(ToString::to_string).collect();
        if let (Some(p), Some(Ok(table))) = (&mut self.part, &self.tool_table) {
            p.sees_problems(problems, table);
        }
        let loaded = status.program.as_deref();
        let selected_path = self.selected.as_ref().map(|(p, _)| p.display().to_string());
        let check = self.effective_check();
        let idle = status.program_state == ProgramState::Idle;
        let mut controls = run_controls(status, self.selected.is_some(), &check);
        if self.selected.is_none()
            && let Some((s, _)) = &self.scan
            && controls.why_not.as_deref() == Some(pick())
        {
            controls.why_not = Some(s.next_step().to_string());
        }
        if self.in_front {
            (controls.run, controls.step) = (false, false);
        }
        let done = self.is_done(status);
        let asks_turned = self.waits_for_turned() && idle && !done;
        if asks_turned {
            (controls.run, controls.step) = (false, false);
        }
        if done {
            (controls.run, controls.step) = (false, false);
            controls.why_not = None;
        }
        // before that it has to be switched on and homed
        let asks_bar = (controls.run || check.why_not().is_some() && on_and_homed(status))
            && self.waits_for_bar(status);
        if asks_bar {
            (controls.run, controls.step) = (false, false);
            controls.why_not = controls
                .why_not
                .or_else(|| Some(tr!("Put the bar in the chuck.").into()));
        }
        if self.editor.is_some() {
            (controls.run, controls.step) = (false, false);
            controls.why_not = Some(tr!("Save the program or close it first.").into());
        }
        let can_edit = expert && idle && self.can_edit();
        if self.waits_for_lid {
            (controls.run, controls.step) = (false, false);
            controls.why_not = controls.why_not.or_else(|| {
                Some(tr!("Open the lid first, the program waits for your hand.").into())
            });
        }
        if let Some((s, _)) = &self.scan
            && s.holds_back()
            && status.program_state == ProgramState::Idle
        {
            (controls.run, controls.step) = (false, false);
            controls.why_not = controls.why_not.or(Some(s.next_step().to_string()));
        }
        if let Some(p) = &self.part
            && status.program_state == ProgramState::Idle
            && (self.selected.is_none() || p.holds_back())
        {
            (controls.run, controls.step) = (false, false);
            if controls.why_not.is_none() || controls.why_not.as_deref() == Some(pick()) {
                controls.why_not = Some(p.next_step().to_string());
            }
        }
        if self.waits_for_parting() && self.part.is_some() && controls.why_not.is_some() {
            controls.why_not = Some(tr!("Measure the part, then part it off.").into());
        }
        if self.cycle.is_some() {
            (controls.run, controls.step) = (false, false);
            controls.why_not = None;
        }
        // upright: the list and the run controls over the part and the program
        let upright = layout::upright(ui.ctx());
        let area = ui.available_rect_before_wrap();
        // as high as the run controls were in the last frame
        let share = (self.controls_height / area.height()).clamp(0.34, 0.5);
        let parts = layout::three(area, upright, [0.24, 0.50, 0.26], Main::Below(share));
        let mut cols = [0, 1, 2].map(|i| layout::part(ui, ("program-column", i), parts[i]));

        let mut made = None;
        // Left: the programs in the folder, and under them the changes to a scanned part.
        let changes = self
            .scan
            .as_ref()
            .is_some_and(|(s, _)| !s.edits().is_empty());
        let height = parts[0].height();
        let another = idle && self.scans_another();
        let room = if another {
            design::TOUCH_MIN + space::S
        } else {
            0.0
        };
        let list_h = if changes { height * 0.45 } else { height } - 120.0 - room;
        card(&mut cols[0], tr!("Programs"), |ui| {
            let picked = self.picked.as_deref();
            let pick = self.files.ui(ui, list_h.max(96.0), picked, idle);
            // the list waits while the scanner moves
            if let Some(f) = pick
                && !self.cycle.as_ref().is_some_and(ScanCycle::is_running)
                // nor are changes dropped by a tap; beside Run it says what to do first
                && !self.editor.as_ref().is_some_and(Editor::is_changed)
            {
                self.select(&f);
            }
        });
        let mut scan_another = false;
        if another {
            cols[0].add_space(space::S);
            let label = tr!("Scan a part");
            scan_another = crate::machine::plain_button(&mut cols[0], label, true).clicked();
        }
        if let Some((s, _)) = self.scan.as_mut().filter(|(s, _)| !s.edits().is_empty()) {
            cols[0].add_space(space::S);
            card(&mut cols[0], tr!("Changes"), |ui| {
                ScrollArea::vertical()
                    .id_salt("scan-changes")
                    .max_height((ui.available_height() - space::M).max(96.0))
                    .show(ui, |ui| made = s.changes(ui, idle));
            });
        }

        // Middle: the toolpath (or the project's plan) above, the program text below,
        // the machine's line highlighted in both.
        let line = status.program_line as usize;
        let running_this = loaded.is_some() && loaded == selected_path.as_deref();
        let title = if self.scan.is_some() {
            tr!("Scanned part")
        } else if self.part.is_some() {
            tr!("Part")
        } else if self.project.is_some() {
            tr!("Part and program")
        } else {
            tr!("Program")
        };
        self.show_notes &= self.selected.is_some();
        let problems = self.tool_problems();
        let show_notes = &mut self.show_notes;
        let tools = self.check.tools();
        let project = &mut self.project;
        let backplot = &mut self.backplot;
        let growing = &mut self.growing;
        let steps = &self.steps;
        let (hold, raw) = (&mut self.hold, &self.check);
        let editor = &mut self.editor;
        let (mut edit, mut did) = (false, Did::Nothing);
        let scan = &mut self.scan;
        let part = &mut self.part;
        let mut orders = Vec::new();
        let title = if *show_notes {
            check_title(&check)
        } else {
            title
        };
        let cycle = &mut self.cycle;
        let table = self.tool_table.as_ref().and_then(|t| t.as_deref().ok());
        let title = if cycle.is_some() { tr!("Scan") } else { title };
        let mut ask = Ask::None;
        card(&mut cols[1], title, |ui| {
            if let Some(c) = cycle {
                ask = c.ui(ui, status, table);
                return;
            }
            if *show_notes {
                if notes_page(ui, &check, tools, &problems) {
                    *show_notes = false;
                }
                return;
            }
            if let Some((s, _)) = scan {
                if self.selected.is_some() {
                    two_views(ui, &mut s.show_part, tr!("Part"), |_| {});
                } else {
                    s.show_part = true;
                }
                if s.show_part {
                    made = made.take().or(s.ui(ui, idle));
                    return;
                }
            }
            if let Some(p) = part
                && !p.ui(ui, status, &mut orders)
            {
                return;
            }
            let Some((path, lines)) = &self.selected else {
                ui.label(tr!("Pick a program on the left."));
                return;
            };
            if let Some(e) = editor {
                let size = egui::vec2(ui.available_width(), ui.available_height() * 0.3);
                let rect = egui::Rect::from_min_size(ui.cursor().min, size);
                ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                    if let Some(b) = backplot {
                        b.set_work(None);
                        b.set_cuts_only(false);
                        b.ui(ui, u32::try_from(e.line()).unwrap_or(0));
                    }
                });
                ui.add_space(space::S);
                did = e.ui(ui);
                return;
            }
            let caption = match can_edit {
                true => design::TOUCH_MIN + space::M,
                false => ui.text_style_height(&egui::TextStyle::Body) + 2.0 * space::M,
            };
            let step =
                crate::hold::Hold::height(ui.available_width(), crate::hold::Hold::asks_size(raw));
            let share = |ui: &Ui| match expert {
                _ if asks_bar => ui.available_height() - caption - step,
                true => ui.available_height() * 0.55,
                false => ui.available_height() - caption,
            };
            if let Some(p) = project {
                let name = p.job.part_name().to_string();
                let what = match p.job.plan() {
                    Ok(plan) => tr!("{name}  ·  {} operations", plan.operations.len()),
                    Err(e) => say(&e.to_string()).into_owned(),
                };
                two_views(ui, &mut p.show_plan, tr!("Plan"), |ui| {
                    ui.label(
                        RichText::new(what)
                            .font(text::small())
                            .color(design::palette(ui.ctx()).ink_muted),
                    );
                });
            }
            let view_rect = egui::Rect::from_min_size(
                ui.cursor().min,
                egui::vec2(ui.available_width(), share(ui).max(160.0)),
            );
            ui.scope_builder(
                egui::UiBuilder::new().max_rect(view_rect),
                |ui| match project.as_mut().filter(|p| p.show_plan) {
                    Some(p) => {
                        if let Ok(plan) = p.job.plan() {
                            intuicam_view::lathe::show(
                                ui,
                                &mut p.view,
                                &mut p.cache,
                                &intuicam_view::lathe::Scene {
                                    plan,
                                    selected: None,
                                    scrub: 0.0,
                                    playback: None,
                                    language: intuigui_core::intuicam::language(),
                                },
                            );
                        }
                    }
                    None => {
                        if let Some(b) = backplot {
                            b.set_work(growing.as_mut().map(Growing::work));
                            b.set_cuts_only(!expert);
                            b.ui(ui, if running_this { line as u32 } else { 0 });
                        }
                    }
                },
            );
            ui.add_space(space::S);
            let file = path.file_name().and_then(|n| n.to_str()).unwrap_or("?");
            let at = if running_this && !idle { line } else { 0 };
            let mut said = vec![file.to_string()];
            said.extend(steps.as_ref().map(|s| s.at(at)).filter(|s| !s.is_empty()));
            if expert {
                said.push(match at {
                    0 => tr!("{} lines", lines.len()),
                    _ => tr!("line {line} of {}", lines.len()),
                });
            }
            let said = RichText::new(said.join("  ·  "))
                .font(text::small())
                .color(design::palette(ui.ctx()).ink_muted);
            if can_edit {
                let size = egui::vec2(ui.available_width(), design::TOUCH_MIN);
                let right = egui::Layout::right_to_left(egui::Align::Center);
                ui.allocate_ui_with_layout(size, right, |ui| {
                    edit = crate::scan::button(ui, tr!("Change"), Role::Neutral, 96.0, true);
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(egui::Label::new(said).truncate());
                    });
                });
            } else {
                ui.label(said);
            }
            if asks_bar {
                orders.extend(hold.ui(ui, status, raw));
                return;
            }
            if !expert {
                return;
            }
            ScrollArea::vertical()
                .id_salt("program-text")
                .max_height(ui.available_height() - space::M)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let row_h = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
                    // Text rows, not touch targets: no 48 px minimum height here.
                    ui.spacing_mut().interact_size.y = row_h;
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for (i, l) in lines.iter().enumerate() {
                        let n = i + 1;
                        let current = running_this && n == line;
                        let (fill, ink, muted) = if current {
                            let s = design::selected(ui.ctx());
                            (s.fill, s.text, s.text)
                        } else {
                            (
                                egui::Color32::TRANSPARENT,
                                design::palette(ui.ctx()).ink,
                                design::palette(ui.ctx()).ink_muted,
                            )
                        };
                        let r = Frame::new()
                            .fill(fill)
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.add_sized(
                                        [LINE_NUMBER_WIDTH, row_h],
                                        egui::Label::new(
                                            RichText::new(n.to_string())
                                                .font(text::small())
                                                .color(muted),
                                        ),
                                    );
                                    ui.add_space(space::S);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(l).font(text::body()).color(ink),
                                        )
                                        .truncate(),
                                    );
                                });
                            })
                            .response;
                        if current && status.program_state != ProgramState::Idle {
                            r.scroll_to_me(Some(egui::Align::Center));
                        }
                    }
                });
        });

        if edit {
            self.edit();
        }
        self.edited(did);

        if let Some(commands) = self.scan_asks(ask, status.mode, &to_auto) {
            out.push((tr!("Scan").into(), commands));
        }

        if let Some(m) = made {
            self.cycle = None;
            self.take_made(m);
            self.save_changes();
        }

        if let Some(to) = self.scan.as_mut().and_then(|(s, _)| s.take_zero()) {
            out.push((tr!("Zero point").into(), self.set_zero(status, to)));
        }

        // what was typed about the bar counts from the next frame on
        let bar = self.hold.bar();
        self.set_up(|s| s.bar = bar);

        for mut commands in orders {
            if status.mode != OperatingMode::ManualDataInput {
                commands.insert(0, Command::SetMode(OperatingMode::ManualDataInput));
            }
            out.push((tr!("Zero point").into(), commands));
        }

        // Right: run controls.
        let ui = &mut cols[2];
        let sel = self.selected.as_ref().map(|(p, _)| p.display().to_string());
        let open_first = |sel: &Option<String>| -> Vec<Command> {
            let mut v = to_auto.clone();
            if let Some(p) = sel
                && loaded != Some(p.as_str())
            {
                v.push(Command::OpenProgram(p.clone()));
            }
            v
        };
        // for a planned part the part's own page says it
        if let Some(first) = check
            .after()
            .filter(|_| self.part.is_none() && idle && !done)
        {
            ui.label(tr!(
                "Run {first} first. This program only cuts the turned part off."
            ));
            if asks_turned {
                let label = tr!("It is turned and still in the chuck");
                if big(ui, label, Role::Neutral, self.cycle.is_none()).clicked() {
                    self.turned = true;
                }
                ui.add_space(space::S);
            }
        }
        // A block by IntuiCAM's check is said in the check card below.
        if let Some(why) = &controls.why_not
            && check.why_not().map(say).as_deref() != Some(why.as_str())
        {
            ui.label(RichText::new(why).color(design::palette(ui.ctx()).ink_muted));
        }
        let of_scan = self.scan.as_ref().and_then(|(s, _)| s.material());
        let of_part = self.part.as_ref().and_then(OpenPart::material);
        if let Some(m) = of_scan.map(|m| say(m).into_owned()).or(of_part) {
            let m = RichText::new(m)
                .font(text::small())
                .color(design::palette(ui.ctx()).ink);
            ui.add(egui::Label::new(m).truncate());
        }
        if status.program_state == ProgramState::Paused {
            if big(ui, tr!("Continue"), Role::Mandatory, controls.resume).clicked() {
                out.push((tr!("Continue").into(), vec![Command::Resume]));
            }
        } else if controls.pause {
            let r = big(ui, tr!("Pause"), Role::Mandatory, true);
            pad::keep_clear(ui.ctx(), r.rect, Clear::Stops);
            if r.clicked() {
                out.push((tr!("Pause").into(), vec![Command::Pause]));
            }
        } else if done {
            let running = self.cycle.as_ref().is_some_and(ScanCycle::is_running);
            let role = match self.waits_for_parting() {
                true => Role::Neutral,
                false => Role::Mandatory,
            };
            let label = tr!("A new bar is in");
            if big(ui, label, role, !running && !self.in_front).clicked() {
                self.begin_again();
            }
        } else if big(ui, tr!("Run program"), Role::Mandatory, controls.run).clicked()
            && self.recheck()
        {
            let mut v = open_first(&sel);
            v.push(Command::Run { from_line: None });
            if let Some((s, _)) = &mut self.scan {
                s.show_part = false;
            }
            if let Some(p) = &mut self.part {
                p.starts();
            }
            self.show_notes = false;
            out.push((tr!("Run program").into(), v));
        }
        ui.add_space(space::S);
        let mut one = false;
        let stop = if upright && expert {
            let w = (ui.available_width() - ui.spacing().item_spacing.x) / 2.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().button_padding.x = 4.0;
                one = sized(ui, tr!("One line"), Role::Neutral, controls.step, w).clicked();
                sized(ui, tr!("Stop program"), Role::Neutral, controls.stop, w)
            })
            .inner
        } else {
            if expert {
                one = big(ui, tr!("One line"), Role::Neutral, controls.step).clicked();
                ui.add_space(space::S);
            }
            big(ui, tr!("Stop program"), Role::Neutral, controls.stop)
        };
        if one && (!idle || self.recheck()) {
            let mut v = if idle { open_first(&sel) } else { Vec::new() };
            v.push(Command::Step);
            out.push((tr!("One line").into(), v));
        }
        pad::keep_clear(ui.ctx(), stop.rect, Clear::Stops);
        if stop.clicked() {
            out.push((tr!("Stop program").into(), vec![Command::Abort]));
        }
        // At a stop of the program the operator changes a tool or turns the part around.
        if status.lid == Some(Lid::Locked) && !controls.pause {
            ui.add_space(space::S);
            let a = crate::machine::unlock_lid();
            if big(ui, a.label, Role::Neutral, true).clicked() {
                out.push((a.label.into(), a.commands));
            }
        }
        // not while the next step is to scan
        let over = |c: &ScanCycle| c.report().is_some();
        if idle && self.in_front && self.cycle.as_ref().is_none_or(over) {
            ui.add_space(space::S);
            if scan_cycle::push_back(ui) {
                self.set_in_front(false);
            }
        }
        if scan_another {
            self.put_away();
            self.no_program();
        }
        if idle
            && self.cycle.is_none()
            && let Some(what) = self.scannable()
        {
            ui.add_space(space::S);
            let label = what.as_ref().map(|(l, _)| *l).map_err(|e| *e);
            if (scan_cycle::offer(ui, label) || scan_another)
                && let Ok((_, subject)) = what
                && let Some(n) = self.open_scan(subject, status)
            {
                let mut v = vec![Command::SelectWorkOffset(n)];
                if status.mode != OperatingMode::ManualDataInput {
                    v.insert(0, Command::SetMode(OperatingMode::ManualDataInput));
                }
                out.push((tr!("Scan").into(), v));
            }
        }
        if idle
            && self.waits_for_parting()
            && self.cycle.as_ref().is_none_or(over)
            && !self.in_front
        {
            ui.add_space(space::S);
            if big(ui, tr!("Part it off"), Role::Neutral, true).clicked() {
                self.go_and_part_off();
            }
        }
        if let Some(load) = status.spindles.first().and_then(|s| s.load_percent)
            && !idle
        {
            ui.add_space(space::S);
            crate::machine::spindle_load(ui, load);
        }
        if let Some(e) = &self.error {
            ui.add_space(space::M);
            ui.label(RichText::new(e).color(Role::Emergency.swatch(ui.ctx()).fill));
        }
        // the two offers above take the room of the notes on a program that is done, and so does
        // the question whether the part is turned
        let done = self.waits_for_parting() && self.cycle.is_none() && !controls.run;
        if self.selected.is_some() && !done && !asks_turned {
            ui.add_space(space::S);
            let tools = self.check.tools();
            check_card(ui, &check, tools, &mut self.show_notes);
        }
        let took = ui.min_rect().height();
        if (took - self.controls_height).abs() > 0.5 {
            self.controls_height = took;
            ui.ctx().request_repaint();
        }
    }
}

/// Opens a file with the program the computer has for it.
#[cfg(not(target_arch = "wasm32"))]
fn show_file(path: &Path) -> std::io::Result<()> {
    let program = if cfg!(target_os = "windows") {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(program)
        .arg(path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
}

#[cfg(target_arch = "wasm32")]
fn show_file(_: &Path) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

/// IntuiCAM's check of a program made from a scan, against its own manifest.
fn check_made(file: &str, program: &[u8], manifest: &str) -> JobCheck {
    let job = Path::new(file).with_extension(job::EXTENSION);
    let job = job.display().to_string();
    job::check_program(file, program, &[(job, manifest.to_string())])
}

/// Two buttons that switch between a first view (`first` true) and the toolpath, with
/// room for more beside them.
fn two_views(ui: &mut Ui, first: &mut bool, label: &str, beside: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        for (value, label) in [(true, label), (false, tr!("Toolpath"))] {
            let s = if *first == value {
                design::selected(ui.ctx())
            } else {
                Role::Neutral.swatch(ui.ctx())
            };
            let b = Button::new(RichText::new(label).font(text::body()).color(s.text))
                .fill(s.fill)
                .min_size(egui::vec2(140.0, design::TOUCH_MIN));
            if ui.add(b).clicked() {
                *first = value;
            }
        }
        beside(ui);
    });
}

pub(crate) fn is_job_file(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(job::EXTENSION))
}

/// Whose check the card shows.
fn check_title(check: &JobCheck) -> &'static str {
    match check {
        JobCheck::ReadBack(_) => tr!("Program check"),
        _ => tr!("IntuiCAM check"),
    }
}

/// The radius of the chuck of the lathe with this name, mm, if IntuiCAM knows the lathe.
fn chuck_radius(machine: Option<&str>) -> Option<f64> {
    use intuicam_tooling::MachineProfile;
    static LATHES: std::sync::OnceLock<Vec<MachineProfile>> = std::sync::OnceLock::new();
    let lathes = LATHES.get_or_init(MachineProfile::builtin);
    let chuck = &lathes
        .iter()
        .find(|m| Some(m.name.as_str()) == machine)?
        .chuck;
    let r = chuck.body.iter().map(|p| p.r).fold(0.0, f64::max);
    (r > 0.0).then_some(r)
}

/// What a plain program says when it is read back. Grey when nothing was found: that is less
/// than IntuiCAM's check, which knows the bar and the tools.
fn read_back_verdict(c: &readback::Checked) -> (Role, String) {
    use intuicam_job::Severity;
    if let Some(why) = c.why_not().map(say) {
        return (Role::Emergency, tr!("Blocked: {why}"));
    }
    if let Some(why) = &c.unread {
        return (
            Role::Abnormal,
            tr!("This program could not be checked. {why}"),
        );
    }
    match c.count(Severity::Quality) {
        0 if c.followed == readback::Followed::Holders => (
            Role::Neutral,
            tr!("No problem found with the bar and the jaws.").into(),
        ),
        0 if c.followed == readback::Followed::Tips => (
            Role::Neutral,
            tr!("No problem found. Not every holder is checked.").into(),
        ),
        0 => (
            Role::Neutral,
            tr!("No problem found. Collisions are not checked.").into(),
        ),
        1 => (
            Role::Abnormal,
            tr!("1 warning: read it before you start").into(),
        ),
        n => (
            Role::Abnormal,
            tr!("{n} warnings: read them before you start"),
        ),
    }
}

/// What IntuiCAM's check says, in IEC 60073 colours: red when it blocks the start
/// (a hazard), yellow with the worst note itself when parts of the job will not be as modelled,
/// green when there is nothing to mind, grey for a program IntuiCAM did not check.
fn verdict(check: &JobCheck) -> (Role, String, &[intuicam_job::Finding]) {
    use intuicam_job::Severity;
    match check {
        JobCheck::NotChecked => (Role::Neutral, tr!("Not checked by IntuiCAM").into(), &[]),
        JobCheck::ReadBack(c) => {
            let (role, headline) = read_back_verdict(c);
            // the headline of a program with nothing found says what the one note says
            let only_note = role == Role::Neutral && c.findings.len() == 1;
            (role, headline, if only_note { &[] } else { &c.findings })
        }
        JobCheck::Blocked {
            reasons, findings, ..
        } => (
            Role::Emergency,
            tr!("Blocked: {}", reasons.join(" ")),
            findings,
        ),
        JobCheck::Clear {
            worst, findings, ..
        } => {
            // what is wrong with the part itself stands on the button page, not behind it
            let worst_said = findings
                .iter()
                .filter(|f| Some(f.severity) == *worst)
                .map(|f| say(&f.message).into_owned())
                .next();
            match (worst, worst_said) {
                (Some(Severity::Incomplete), Some(what)) => (
                    Role::Abnormal,
                    tr!("Can run, but the part is not finished by it: {what}"),
                    findings,
                ),
                (Some(Severity::Quality), Some(what)) => {
                    (Role::Abnormal, tr!("Can run. Mind this: {what}"), findings)
                }
                _ => (Role::Normal, tr!("Checked: fine to run").into(), findings),
            }
        }
    }
}

/// The check under the run controls: its verdict, and a button that opens the notes in the
/// middle column (issues #98 and #223).
fn check_card(ui: &mut Ui, check: &JobCheck, tools: &[intuicam_job::Tool], show_notes: &mut bool) {
    let (role, headline, findings) = verdict(check);
    let nothing = findings.is_empty() && tools.is_empty();
    if nothing {
        card(ui, check_title(check), |ui| {
            marked_verdict(ui, role, &headline, None);
        });
        return;
    }
    let upright = layout::upright(ui.ctx());
    // Two lines of the verdict above the button need about 154 px; it takes more where there
    // is room, so that it is not cut off (issue #198). Upright the controls grow with it.
    let row = ui.fonts_mut(|f| f.row_height(&text::body()));
    let rows = if upright {
        4
    } else {
        let more = ((ui.available_height() - 156.0) / row).floor() as i32;
        usize::try_from((2 + more).clamp(1, 6)).unwrap_or(1)
    };
    card_frame(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        marked_verdict(ui, role, &headline, Some(rows));
        let label = match (*show_notes, findings.len()) {
            (true, _) => tr!("Close the notes").to_string(),
            (false, 0) => tr!("Check the tools").to_string(),
            (false, 1) => tr!("Read 1 note").to_string(),
            (false, n) => tr!("Read {n} notes"),
        };
        let look = design::unselected(ui.ctx());
        let b = Button::new(RichText::new(label).font(text::body()).color(look.text))
            .fill(look.fill)
            .min_size(egui::vec2(ui.available_width(), design::TOUCH_MIN));
        if ui.add(b).clicked() {
            *show_notes = !*show_notes;
        }
    });
}

/// The notes in the middle column; `true` when they are closed.
fn notes_page(
    ui: &mut Ui,
    check: &JobCheck,
    tools: &[intuicam_job::Tool],
    problems: &[ToolProblem],
) -> bool {
    let (role, headline, findings) = verdict(check);
    let headline = match check {
        JobCheck::Clear {
            setup, work_offset, ..
        } => {
            let at = work_offset.as_deref().map(|w| format!(", {w}"));
            let at = at.unwrap_or_default();
            tr!("Checked by IntuiCAM (setup {setup}{at})")
        }
        _ => headline,
    };
    marked_verdict(ui, role, &headline, None);
    let list = (ui.available_height() - design::TOUCH_MIN - space::M - space::S).max(24.0);
    ui.allocate_ui(egui::vec2(ui.available_width(), list), |ui| {
        ui.set_min_height(list);
        notes(ui, check, findings, tools, problems);
    });
    let look = design::unselected(ui.ctx());
    let b = Button::new(
        RichText::new(tr!("Back to the program"))
            .font(text::body())
            .color(look.text),
    )
    .fill(look.fill)
    .min_size(egui::vec2(ui.available_width(), design::TOUCH_MIN));
    ui.add(b).clicked()
}

/// The verdict in its colour, cut off after `rows` lines.
fn marked_verdict(ui: &mut Ui, role: Role, headline: &str, rows: Option<usize>) {
    design::marked(ui, role, space::S, |ui, ink| {
        ui.set_width(ui.available_width());
        let mut job = egui::text::LayoutJob::simple(
            headline.to_string(),
            text::body(),
            ink,
            ui.available_width(),
        );
        job.wrap.max_rows = rows.unwrap_or(usize::MAX);
        ui.label(job);
    });
}

/// IntuiCAM's findings, the worst first, and the job's tools, scrolling together so that
/// they end with the card. Tools that differ from the machine's table come first.
fn notes(
    ui: &mut Ui,
    check: &JobCheck,
    findings: &[intuicam_job::Finding],
    tools: &[intuicam_job::Tool],
    problems: &[ToolProblem],
) {
    use intuicam_job::Severity;
    let mut sorted: Vec<&intuicam_job::Finding> = findings.iter().collect();
    sorted.sort_by_key(|f| std::cmp::Reverse(f.severity));
    let tools = |ui: &mut Ui| {
        if !tools.is_empty() {
            tools_list(ui, tools, problems);
        }
    };
    ScrollArea::vertical()
        .id_salt("job-findings")
        .min_scrolled_height(24.0)
        .max_height((ui.available_height() - space::M).max(24.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if !problems.is_empty() {
                tools(ui);
            }
            for f in sorted {
                let colour = match f.severity {
                    Severity::Critical => Role::Emergency.swatch(ui.ctx()).fill,
                    _ => design::palette(ui.ctx()).ink,
                };
                // of a plain program nobody knows what the part should be: it has no quality
                let label = match (check, f.severity) {
                    (JobCheck::ReadBack(_), Severity::Quality) => tr!("warning"),
                    (_, s) => crate::words::severity(s),
                };
                ui.add_space(space::S);
                ui.label(
                    RichText::new(label.to_uppercase())
                        .font(text::small())
                        .color(colour),
                );
                ui.label(
                    RichText::new(say(&f.message))
                        .font(text::small())
                        .color(design::palette(ui.ctx()).ink),
                );
            }
            if problems.is_empty() {
                tools(ui);
            }
        });
}

/// The job's tools beside the controller's table: each in the table as planned, or what
/// differs, in IEC 60073 red.
fn tools_list(ui: &mut Ui, tools: &[intuicam_job::Tool], problems: &[ToolProblem]) {
    ui.add_space(space::S);
    ui.label(
        RichText::new(tr!("TOOLS IN THE MACHINE'S TABLE"))
            .font(text::small())
            .color(design::palette(ui.ctx()).ink_muted),
    );
    if let Some(e) = problems
        .iter()
        .find(|p| matches!(p, ToolProblem::NoTable(_)))
    {
        ui.label(
            RichText::new(e.to_string())
                .font(text::small())
                .color(Role::Emergency.swatch(ui.ctx()).fill),
        );
        return;
    }
    for t in tools {
        let own: Vec<&ToolProblem> = problems
            .iter()
            .filter(|p| match p {
                ToolProblem::Missing { number, .. }
                | ToolProblem::Radius { number, .. }
                | ToolProblem::Orientation { number, .. } => *number == t.number,
                ToolProblem::NoTable(_) => false,
            })
            .collect();
        let head = tr!(
            "T{}  r {} mm, orientation {}  {}",
            t.number,
            t.nose_radius_mm,
            t.orientation,
            t.name
        );
        if own.is_empty() {
            ui.label(
                RichText::new(tr!("{head}: as planned"))
                    .font(text::small())
                    .color(design::palette(ui.ctx()).ink),
            );
        } else {
            for p in own {
                ui.label(
                    RichText::new(p.to_string())
                        .font(text::small())
                        .color(Role::Emergency.swatch(ui.ctx()).fill),
                );
            }
        }
    }
}

fn big(ui: &mut Ui, label: &str, role: Role, enabled: bool) -> egui::Response {
    let width = ui.available_width();
    sized(ui, label, role, enabled, width)
}

fn sized(ui: &mut Ui, label: &str, role: Role, enabled: bool, width: f32) -> egui::Response {
    let (s, stroke) = design::button_look(ui.ctx(), role);
    let b = Button::new(RichText::new(label).font(text::body()).color(s.text))
        .fill(s.fill)
        .stroke(stroke)
        .min_size(egui::vec2(width, design::TOUCH_MOTION));
    ui.add_enabled(enabled, b)
}

fn card_frame(ui: &Ui) -> Frame {
    Frame::new()
        .fill(design::palette(ui.ctx()).surface)
        .stroke(egui::Stroke::new(1.0, design::palette(ui.ctx()).line))
        .inner_margin(space::M)
        .corner_radius(6.0)
}

fn card(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui)) {
    card_frame(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(
            RichText::new(title)
                .font(text::small())
                .color(design::palette(ui.ctx()).ink_muted),
        );
        body(ui);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reference: none outside; closed form: every writer writes the same text, so a reader
    // never sees another one.
    #[test]
    fn writers_of_the_same_file_do_not_disturb_each_other() {
        let dir = std::env::temp_dir().join(format!("intuigui-write-{}", std::process::id()));
        let path = dir.join("same.ngc");
        let text = "G1 X1\n".repeat(20_000);
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| {
                    let mut page = ProgramPage::new(Some(dir.clone()));
                    for _ in 0..100 {
                        assert!(page.write(&path, &text).is_ok());
                        assert!(page.read_text(&path).as_ref() == Ok(&text));
                    }
                });
            }
        });
        let left = std::fs::read_dir(&dir).map(Iterator::count);
        assert_eq!(left.ok(), Some(1), "only the file itself is left");
    }
    use intuigui_protocol::{Axis, OperatingMode};

    fn status(state: MachineState, homed: bool, ps: ProgramState) -> MachineStatus {
        MachineStatus {
            state,
            mode: OperatingMode::Automatic,
            program_state: ps,
            homed: vec![(Axis::X, homed), (Axis::Z, homed)],
            machine_position: Vec::new(),
            work_position: Vec::new(),
            work_offset: Vec::new(),
            velocity: None,
            feed_override_percent: 100.0,
            rapid_override_percent: None,
            spindles: Vec::new(),
            flood: false,
            mist: false,
            lid: None,
            wheel: None,
            tool: None,
            program: None,
            program_line: 0,
            active_codes: Vec::new(),
        }
    }

    // Reference: LinuxCNC refuses `run` before homing ("all joints must be homed",
    // observed on the sim) and while not on; the page must not offer it then.
    #[test]
    fn run_only_when_on_homed_and_picked() {
        let ok = JobCheck::NotChecked;
        let s = status(MachineState::On, false, ProgramState::Idle);
        assert!(!run_controls(&s, true, &ok).run);
        let s = status(MachineState::Off, true, ProgramState::Idle);
        assert!(!run_controls(&s, true, &ok).run);
        let s = status(MachineState::On, true, ProgramState::Idle);
        assert!(!run_controls(&s, false, &ok).run);
        assert!(run_controls(&s, true, &ok).run);
        let s = status(MachineState::On, true, ProgramState::Running);
        let c = run_controls(&s, true, &ok);
        assert!(!c.run && c.pause && c.stop && c.step);
    }

    // Reference: IntuiCAM's release gate (roadmap 3.3, "cycle start blocked on critical
    // readback findings"): a blocked program does not start by Run or One line, but a
    // run already going can still be held, stepped and stopped.
    #[test]
    fn a_blocked_program_does_not_start() {
        let blocked = JobCheck::Blocked {
            job: "p.intuijob".into(),
            reasons: vec!["IntuiCAM found a critical problem in this program.".into()],
            findings: Vec::new(),
        };
        let s = status(MachineState::On, true, ProgramState::Idle);
        let c = run_controls(&s, true, &blocked);
        assert!(!c.run && !c.step);
        assert_eq!(
            c.why_not.as_deref(),
            Some("IntuiCAM found a critical problem in this program.")
        );
        let s = status(MachineState::On, true, ProgramState::Paused);
        let c = run_controls(&s, true, &blocked);
        assert!(c.resume && c.step && c.stop);
    }

    // Reference: ISO 6983 program files by their usual extensions; regression test of
    // the filter.
    #[test]
    fn lists_program_files_only() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../intuigui-controller/tests/reference/conformance");
        let names: Vec<String> = list_programs(&dir)
            .iter()
            .filter_map(|p| p.file_name().and_then(|n| n.to_str()).map(String::from))
            .collect();
        assert_eq!(names, vec!["turn.ngc".to_string()]);
    }
}
